//! Local revocations for one signed-in device. The relay can be busy
//! publishing when another thread saves a removal or signs out.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::{Account, Id};

/// One relay identity, observed until its runner drops the watch.
pub struct Access {
    account: Id,
    device: Id,
    state: Mutex<State>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct State {
    ended: bool,
    removed: BTreeSet<Id>,
}

impl Access {
    pub(crate) fn new(account: Id, device: Id, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            account,
            device,
            state: Mutex::default(),
            wake,
        }
    }

    pub(crate) fn matches(&self, account: Id, device: Id) -> bool {
        (self.account, self.device) == (account, device)
    }

    /// The writer accepts one submission under the same lock as a
    /// revocation. No account lock is held during the write itself.
    pub(crate) fn submit<T>(&self, to: Option<Id>, write: impl FnOnce() -> T) -> Option<T> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.ended || to.is_some_and(|id| state.removed.contains(&id)) {
            return None;
        }
        let result = write();
        drop(state);
        Some(result)
    }

    pub(crate) fn removed(&self) -> Option<BTreeSet<Id>> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        (!state.ended).then(|| state.removed.clone())
    }

    fn observe(&self, record: Option<&Account>) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.ended {
            return;
        }
        if let Some(record) = record.filter(|record| {
            !record.needs_setup()
                && record.device() == Some(&self.device)
                && record.device_keys().is_some()
        }) {
            let before = state.removed.len();
            state.removed.extend(record.removed().iter().copied());
            if state.removed.len() == before {
                return;
            }
        } else {
            state.ended = true;
        }
        drop(state);
        (self.wake)();
    }
}

#[derive(Default)]
pub(super) struct Watches(Mutex<Vec<Weak<Access>>>);

impl Watches {
    pub(super) fn add(&self, access: &Arc<Access>) {
        let mut watches = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        watches.retain(|watch| watch.strong_count() != 0);
        watches.push(Arc::downgrade(access));
    }

    pub(super) fn current(&self, current: Option<Id>) {
        for watch in self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(Weak::upgrade)
        {
            if current != Some(watch.account) {
                watch.observe(None);
            }
        }
    }

    pub(super) fn record(&self, account: &Account) {
        for watch in self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter_map(Weak::upgrade)
        {
            if watch.account == *account.id() {
                watch.observe(Some(account));
            }
        }
    }
}

#[test]
fn the_writer_takes_the_frame_under_the_revocation_lock() {
    let access = Access::new(Id::from([1; 16]), Id::from([2; 16]), Arc::new(|| {}));
    access
        .submit(None, || {
            assert!(matches!(
                access.state.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ));
        })
        .unwrap();
}
