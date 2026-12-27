//! Relay discovery shared by the client and the headless host.
use std::sync::Arc;
use std::time::Instant;

use super::{HostAccount, Unready};
use crate::account_crypto::wire::{Id, RelayConfig, RelayState};
use crate::relay::connect::Backoff;

/// Broker retries continue during a lookup outage. Only a device with a
/// fallback skips reads, with a jittered wait growing to 150–300 seconds.
#[derive(Clone, Default)]
pub struct Lookup {
    device: Option<Id>,
    saved: Option<RelayConfig>,
    retry: Option<Instant>,
    backoff: Backoff,
}

/// The runner accepts a result only on the connection that requested it.
pub struct Renewal {
    pub seq: u64,
    pub lookup: Lookup,
    pub config: Result<RelayConfig, Unready>,
}

impl Lookup {
    /// A manual retry, wake or new network can end a failed lookup's wait.
    pub fn retry_now(&mut self) -> bool {
        self.retry.take().is_some()
    }

    pub fn read(
        &mut self,
        device: Id,
        now: impl Fn() -> Instant,
        account: &dyn HostAccount,
        current: Option<&RelayConfig>,
        random: impl FnOnce() -> u32,
    ) -> Result<RelayConfig, Unready> {
        if self.device != Some(device) {
            *self = Self {
                device: Some(device),
                ..Self::default()
            };
        }
        let fallback = current.or(self.saved.as_ref());
        if let Some(config) = fallback {
            if self.retry.is_some_and(|due| now() < due) {
                return Ok(config.clone());
            }
        }
        match account.relay() {
            Ok(config) => {
                self.retry = None;
                self.backoff.reset();
                self.saved = (config.state == RelayState::On).then(|| config.clone());
                Ok(config)
            }
            Err(Unready::SignedOut) => {
                *self = Self::default();
                Err(Unready::SignedOut)
            }
            Err(error) => {
                let config = fallback.ok_or(error)?;
                self.retry = Some(now() + self.backoff.wait(random()) * 5);
                Ok(config.clone())
            }
        }
    }

    /// Keep processing session traffic while the account service answers.
    pub fn schedule(
        &self,
        seq: u64,
        device: Id,
        account: Arc<dyn HostAccount>,
        current: RelayConfig,
        done: impl FnOnce(Box<Renewal>) + Send + 'static,
    ) {
        let mut lookup = self.clone();
        std::thread::spawn(move || {
            let config = lookup.read(
                device,
                Instant::now,
                &*account,
                Some(&current),
                super::run::random,
            );
            done(Box::new(Renewal {
                seq,
                lookup,
                config,
            }));
        });
    }
}
