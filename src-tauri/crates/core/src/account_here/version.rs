//! Keeping the version the account holds for this machine current.

use std::sync::Arc;

use super::{account_devices, Inner};

/// Whether the account holds this machine's running version, for the
/// runner that is running.
#[derive(Debug, Clone, Default)]
pub(super) struct Version {
    /// The account holds the running version.
    pub done: bool,
    /// A check is under way.
    pub checking: bool,
    /// The runner's passes when the last check failed; the next is made
    /// after a later pass.
    pub failed_at: Option<u64>,
}

impl Inner {
    /// Checks, on a thread of its own, the version the account holds for
    /// this machine, and sends the running one when they differ. A check
    /// that fails is made again after the runner's next pass.
    pub(super) fn announce_version_if_due(self: &Arc<Self>) {
        let Ok(wiring) = self.wiring().cloned() else {
            return;
        };
        {
            let mut slot = self.slot();
            let Some(passes) = slot.runner.as_ref().map(|runner| runner.passes()) else {
                return;
            };
            let version = &mut slot.version;
            if version.done || version.checking || version.failed_at.is_some_and(|at| passes <= at)
            {
                return;
            }
            version.checking = true;
        }
        let inner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("account-version".into())
            .spawn(move || {
                let sent = account_devices::announce_version(&wiring.client);
                let mut slot = inner.slot();
                let passes = slot.runner.as_ref().map(|runner| runner.passes());
                slot.version.checking = false;
                match sent {
                    Ok(true) => {
                        slot.version.done = true;
                        slot.poked = true;
                        drop(slot);
                        inner.poked.notify_all();
                    }
                    Ok(false) => slot.version.done = true,
                    Err(_) => slot.version.failed_at = passes,
                }
            });
        if spawned.is_err() {
            self.slot().version.checking = false;
        }
    }
}
