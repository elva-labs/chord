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
    fn remaining(&self, now: Instant) -> Duration {
        // Some monotonic clocks pause in sleep. Wall time can only shorten reuse.
        let age = now
            .saturating_duration_since(self.received)
            .max(self.wall.elapsed().unwrap_or_default());
        self.renew_after.saturating_sub(age)
    }
}

pub struct Renewal {
    pub seq: u64,
    pub config: Result<RelayConfig, Unready>,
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
    fn check(&self, now: Instant) -> Result<(), Unready> {
        if let Some(after) = self
            .unavailable
            .and_then(|due| due.checked_duration_since(now))
            .filter(|d| !d.is_zero())
        {
            return Err(Unready::RelayUnavailable(after));
        }
        Ok(())
    }

    fn usable(&self, now: Instant) -> Option<&Arc<Endpoint>> {
        self.saved.as_ref().filter(|endpoint| {
            endpoint
                .ticket
                .as_ref()
                .is_none_or(|t| !t.remaining(now).is_zero())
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
        let mut cache = lock(&self.cache);
        if cache.device != Some(device) {
            *cache = Cache {
                device: Some(device),
                ..Cache::default()
            };
        }
        cache.check(now())?;
        cache.unavailable = None;
        let fallback = |cache: &Cache| {
            // Renewing with the same ticket buys no time. Keep serving and retry.
            cache
                .usable(now())
                .filter(|s| current.is_none() || s.ticket.is_none())
                .map(|s| s.config.clone())
        };
        if let Some(due) = cache.retry.filter(|due| *due > now()) {
            return fallback(&cache)
                .ok_or_else(|| Unready::RelayUnavailable(due.saturating_duration_since(now())));
        }
        drop(cache);
        let answer = account.relay();
        let mut cache = lock(&self.cache);
        match answer {
            Ok(mut config) => {
                let ticket = config.ticket.take().map(|password| Ticket {
                    password: Zeroizing::new(password),
                    received: now(),
                    wall: SystemTime::now(),
                    // Jitter the two-minute safety margin by another 1–15 seconds.
                    renew_after: Duration::from_secs(
                        15 * 60 - 2 * 60 - 1 - u64::from(random() % 15),
                    ),
                });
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
                if !cache.saved.as_ref().is_some_and(|s| s.ticket.is_some()) {
                    cache.saved = None;
                }
                cache.retry = None;
                cache.unavailable = now().checked_add(after);
                Err(Unready::RelayUnavailable(after))
            }
            Err(error) => {
                cache.saved.as_ref().ok_or(error)?;
                let delay = cache.backoff.wait(random()) * 5;
                cache.retry = Some(now() + delay);
                fallback(&cache).ok_or(Unready::RelayUnavailable(delay))
            }
        }
    }

    /// Every MQTT attempt takes its address and password from one answer.
    pub fn connect(
        &self,
        api: &dyn HostAccount,
        account: Id,
        device: Id,
        carrier: Carrier,
        number: u64,
        stale: Option<&str>,
    ) -> Result<Opened, Unready> {
        let now = || api.relay_now();
        let mut retried = false;
        let mut discovered = false;
        loop {
            let endpoint = {
                let cache = lock(&self.cache);
                cache.check(now())?;
                if cache.device == Some(device) && cache.unavailable.is_none() {
                    cache.usable(now()).cloned()
                } else {
                    None
                }
            };
            let endpoint = match endpoint {
                Some(endpoint) => endpoint,
                None => {
                    self.read(device, now, api, None, super::run::random)?;
                    discovered = true;
                    lock(&self.cache)
                        .usable(now())
                        .cloned()
                        .ok_or_else(|| Unready::Failed("the relay is not available".into()))?
                }
            };
            let config = endpoint.config.clone();
            let (password, renew_at, access) = if let Some(ticket) = &endpoint.ticket {
                let received = now();
                let left = ticket.remaining(received);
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
            match Connection::connect(&options) {
                Ok(connection) => {
                    return Ok(Opened {
                        connection,
                        config,
                        renew_at,
                        access,
                        discovered,
                    })
                }
                Err(ConnectError::NotAuthorized) => {
                    self.refused();
                    if let Some(access) = access {
                        let _ = api.token(Some(&access));
                    } else if !retried {
                        retried = true;
                        continue;
                    }
                    return Err(Unready::Failed("the relay refused the connection".into()));
                }
                Err(error) => return Err(Unready::Failed(error.to_string())),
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
