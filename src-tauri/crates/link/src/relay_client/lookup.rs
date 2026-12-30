//! Relay discovery shared by the client and the headless host.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use zeroize::Zeroizing;

use super::{lock, HostAccount, Unready};
use crate::account_crypto::wire::{Id, RelayConfig, RelayState};
use crate::relay::connect::{Backoff, TokenLife};
use crate::relay::mqtt::{Carrier, ConnectError, ConnectOptions, Connection};

/// A background answer also governs reconnects if its connection has dropped.
/// Serialize reads without holding the cache lock across the HTTP request.
#[derive(Clone, Default)]
pub struct Lookup {
    reads: Arc<Mutex<()>>,
    cache: Arc<Mutex<Cache>>,
}

#[derive(Default)]
struct Cache {
    device: Option<Id>,
    saved: Option<Arc<Endpoint>>,
    // A refusal clears the password, not the device's requirement for a ticket.
    ticket_only: bool,
    retry: Option<Instant>,
    unavailable: Option<Instant>,
    backoff: Backoff,
}

struct Endpoint {
    // The wire type prints every field. Strip the password before sharing it.
    config: RelayConfig,
    ticket: Option<Ticket>,
}

struct Ticket {
    password: Zeroizing<String>,
    received: Instant,
    wall: SystemTime,
    renew_after: Duration,
}

impl Ticket {
    fn remaining(&self, now: Instant, wall: SystemTime) -> Duration {
        // Some monotonic clocks pause in sleep. Wall time can only shorten reuse.
        let age = now
            .saturating_duration_since(self.received)
            .max(wall.duration_since(self.wall).unwrap_or_default());
        self.renew_after.saturating_sub(age)
    }
}

pub struct Renewal {
    pub seq: u64,
    pub config: Result<RelayConfig, Unready>,
}

pub struct Prepared {
    options: ConnectOptions,
    endpoint: Arc<Endpoint>,
    renew_at: Instant,
    pub(super) access: Option<Zeroizing<String>>,
    discovered: bool,
}

pub struct Opened {
    pub connection: Connection,
    pub config: RelayConfig,
    pub renew_at: Instant,
    pub access: Option<Zeroizing<String>>,
    /// The connection itself needed a fresh lookup.
    pub discovered: bool,
}

impl Cache {
    fn usable(&self, now: Instant, wall: SystemTime) -> Option<&Arc<Endpoint>> {
        self.saved.as_ref().filter(|endpoint| {
            endpoint
                .ticket
                .as_ref()
                .is_none_or(|t| !t.remaining(now, wall).is_zero())
        })
    }
}

impl Lookup {
    pub fn retry_now(&self) -> bool {
        lock(&self.cache).retry.take().is_some()
    }

    /// A broker refusal invalidates the password but cannot lift an account delay.
    pub fn refused(&self) {
        let mut cache = lock(&self.cache);
        cache.saved = None;
        cache.retry = None;
    }

    pub fn ticketed(&self) -> bool {
        lock(&self.cache)
            .saved
            .as_ref()
            .is_some_and(|s| s.ticket.is_some())
    }

    pub fn read(
        &self,
        device: Id,
        now: impl Fn() -> Instant,
        account: &dyn HostAccount,
        current: Option<&RelayConfig>,
        random: impl FnOnce() -> u32,
    ) -> Result<RelayConfig, Unready> {
        let _read = lock(&self.reads);
        self.read_locked(device, now, account, current, random)
    }

    fn read_locked(
        &self,
        device: Id,
        now: impl Fn() -> Instant,
        account: &dyn HostAccount,
        current: Option<&RelayConfig>,
        random: impl FnOnce() -> u32,
    ) -> Result<RelayConfig, Unready> {
        let mut cache = lock(&self.cache);
        if cache.device != Some(device) {
            *cache = Cache {
                device: Some(device),
                ..Cache::default()
            };
        }

        let fallback = |cache: &Cache| {
            // Renewing with the same ticket buys no time. Keep serving and retry.
            cache
                .usable(now(), account.relay_wall())
                .filter(|s| current.is_none() || s.ticket.is_none())
                .map(|s| s.config.clone())
        };
        if let Some(due) = cache.unavailable.or(cache.retry).filter(|due| *due > now()) {
            return fallback(&cache)
                .ok_or_else(|| Unready::RelayUnavailable(due.saturating_duration_since(now())));
        }
        cache.unavailable = None;
        drop(cache);
        let received = now();
        let wall = account.relay_wall();
        let answer = account.relay();
        let mut cache = lock(&self.cache);
        match answer {
            Ok(mut config) => {
                let ticket = config.ticket.take().map(|password| Ticket {
                    password: Zeroizing::new(password),
                    received,
                    wall,
                    // Jitter the two-minute safety margin by another 1–15 seconds.
                    renew_after: Duration::from_secs(
                        15 * 60 - 2 * 60 - 1 - u64::from(random() % 15),
                    ),
                });
                if config.state == RelayState::On {
                    cache.ticket_only = ticket.is_some();
                }
                cache.retry = None;
                cache.backoff.reset();
                cache.saved = (config.state == RelayState::On).then(|| {
                    Arc::new(Endpoint {
                        config: config.clone(),
                        ticket,
                    })
                });
                Ok(config)
            }
            Err(Unready::SignedOut) => {
                *cache = Cache::default();
                Err(Unready::SignedOut)
            }
            Err(Unready::RelayUnavailable(after)) => {
                cache.ticket_only = true;
                if !cache.saved.as_ref().is_some_and(|s| s.ticket.is_some()) {
                    cache.saved = None;
                }
                cache.retry = None;
                // Keep the service floor and spread retries over the remaining minute.
                let room = Duration::from_secs(60).saturating_sub(after);
                let after = after + room.mul_f64(cache.backoff.wait(random()).as_secs_f64() / 60.0);
                cache.unavailable = now().checked_add(after);
                if let Some(config) = fallback(&cache) {
                    return Ok(config);
                }
                Err(Unready::RelayUnavailable(after))
            }
            Err(error) => {
                if current.is_none() && cache.saved.is_none() {
                    return Err(error);
                }
                let wait = cache.backoff.wait(random());
                // A cached ticket can age out during this wait.
                let delay = if !cache.ticket_only && cache.saved.is_some() {
                    wait * 5
                } else {
                    wait
                };
                cache.retry = Some(now() + delay);
                fallback(&cache).ok_or(Unready::RelayUnavailable(delay))
            }
        }
    }

    pub(super) fn prepare(
        &self,
        api: &dyn HostAccount,
        account: Id,
        device: Id,
        carrier: Carrier,
        number: u64,
        stale: Option<&str>,
    ) -> Result<Prepared, Unready> {
        let now = || api.relay_now();
        let mut discovered = false;
        loop {
            let saved = || {
                let cache = lock(&self.cache);
                if cache.device != Some(device) {
                    return None;
                }
                cache.usable(now(), api.relay_wall()).cloned()
            };
            let endpoint = if let Some(endpoint) = saved() {
                endpoint
            } else {
                let _read = lock(&self.reads);
                discovered = true;
                // A background read may have finished while the takeover waited.
                if saved().is_none() {
                    self.read_locked(device, now, api, None, super::run::random)?;
                }
                saved().ok_or_else(|| Unready::Failed("the relay is not available".into()))?
            };
            let config = endpoint.config.clone();
            let (password, renew_at, access) = if let Some(ticket) = &endpoint.ticket {
                let me = api.identity()?;
                if me.account != account || me.device != device {
                    return Err(Unready::SignedOut);
                }
                let received = now();
                let left = ticket.remaining(received, api.relay_wall());
                if left.is_zero() {
                    continue;
                }
                (ticket.password.to_string(), received + left, None)
            } else {
                let mut token = api.token(stale)?;
                let received = now();
                if stale.is_none()
                    && !TokenLife::new(received, token.iat, token.exp).fit_to_connect(received)
                {
                    token = api.token(Some(&token.access))?;
                }
                let due = TokenLife::new(received, token.iat, token.exp).renew_at();
                (token.access.to_string(), due, Some(token.access))
            };
            // Token refresh can block while a background lookup changes the
            // broker, issues a ticket or requires a wait.
            if !lock(&self.cache)
                .saved
                .as_ref()
                .is_some_and(|saved| Arc::ptr_eq(saved, &endpoint))
            {
                continue;
            }
            let options = ConnectOptions {
                host: config.host.clone(),
                port: config.port,
                websocket_path: config.websocket_path.clone(),
                carrier,
                account,
                device,
                chord_version: env!("CARGO_PKG_VERSION").into(),
                token: password,
                connection: number,
                timeout: Duration::from_secs(30),
            };
            return Ok(Prepared {
                options,
                endpoint,
                renew_at,
                access,
                discovered,
            });
        }
    }

    /// A newer discovery answer can arrive while credentials wait in the
    /// runner's queue. In that case prepare again from the new answer.
    pub(super) fn finish(
        &self,
        prepared: Prepared,
        index: &mut usize,
    ) -> Result<Option<Opened>, ConnectError> {
        let Prepared {
            options,
            endpoint,
            renew_at,
            access,
            discovered,
        } = prepared;
        {
            let cache = lock(&self.cache);
            let Some(saved) = cache
                .saved
                .as_ref()
                .filter(|_| cache.device == Some(options.device))
            else {
                return Err(ConnectError::Network("the relay address changed".into()));
            };
            if !Arc::ptr_eq(saved, &endpoint) {
                return Ok(None);
            }
        }
        let connection = Connection::connect(&options).inspect_err(|error| {
            if matches!(error, ConnectError::NotAuthorized) {
                self.refused();
            } else {
                *index += 1;
            }
        })?;
        Ok(Some(Opened {
            connection,
            config: endpoint.config.clone(),
            renew_at,
            access,
            discovered,
        }))
    }

    /// Every MQTT attempt takes its address and password from one answer.
    pub fn connect(
        &self,
        api: &dyn HostAccount,
        account: Id,
        device: Id,
        (carriers, index): (&[Carrier], &mut usize),
        number: u64,
        stale: Option<&str>,
    ) -> Result<Opened, Unready> {
        let mut retried = false;
        loop {
            let prepared = self.prepare(
                api,
                account,
                device,
                carriers[*index % carriers.len()],
                number,
                stale,
            )?;
            let access = prepared.access.clone();
            match self.finish(prepared, index) {
                Ok(Some(opened)) => return Ok(opened),
                Ok(None) => continue,
                Err(ConnectError::NotAuthorized) => {
                    if let Some(access) = access {
                        let _ = api.token(Some(&access));
                    } else if !retried {
                        retried = true;
                        continue;
                    }
                    return Err(Unready::Failed("the relay refused the connection".into()));
                }
                Err(error) => {
                    return Err(Unready::Failed(error.to_string()));
                }
            }
        }
    }

    pub fn schedule(
        &self,
        seq: u64,
        device: Id,
        account: Arc<dyn HostAccount>,
        current: RelayConfig,
        done: impl FnOnce(Box<Renewal>) + Send + 'static,
    ) {
        let lookup = self.clone();
        std::thread::spawn(move || {
            let config = lookup.read(
                device,
                || account.relay_now(),
                &*account,
                Some(&current),
                super::run::random,
            );
            done(Box::new(Renewal { seq, config }));
        });
    }
}

impl Unready {
    pub fn renewal_delay(&self) -> Duration {
        match self {
            Self::RelayUnavailable(after) => *after,
            _ => Duration::from_secs(15),
        }
    }
}
