use super::{Backoff, HostAccount, Id, Instant, RelayConfig, RelayState, Unready};

/// Broker retries can succeed while the account service is down. Space
/// failed lookups independently, even when a short-lived connection resets
/// the broker backoff. The jittered wait grows to 150–300 seconds.
#[derive(Default)]
pub(in crate::relay_host) struct Lookup {
    device: Option<Id>,
    saved: Option<RelayConfig>,
    retry: Option<(Instant, Unready)>,
    backoff: Backoff,
}

impl Lookup {
    pub(in crate::relay_host) fn read(
        &mut self,
        device: Id,
        now: Instant,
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
        if let Some((due, error)) = &self.retry {
            if now < *due {
                return current
                    .or(self.saved.as_ref())
                    .cloned()
                    .ok_or_else(|| error.clone());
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
                self.retry = Some((now + self.backoff.wait(random()) * 5, error.clone()));
                current.or(self.saved.as_ref()).cloned().ok_or(error)
            }
        }
    }
}
