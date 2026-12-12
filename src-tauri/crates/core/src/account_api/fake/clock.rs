//! A clock for tests that never sleeps: each wait is noted and moves the
//! time on by its length, after running what the test set to happen then.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::account_signin::device::Clock;
use crate::account_signin::Cancel;

/// Runs at each wait, with the time the wait began at, before the time
/// moves on.
type OnWait = Box<dyn FnMut(u64) + Send>;

/// A clock whose time moves only by the waits made on it. Clones share it.
#[derive(Clone)]
pub(crate) struct FakeClock(Arc<Mutex<State>>);

struct State {
    now: u64,
    waits: Vec<Duration>,
    on_wait: Option<OnWait>,
}

impl FakeClock {
    /// A clock that starts at `now`, in seconds since the Unix epoch.
    pub(crate) fn at(now: u64) -> Self {
        FakeClock(Arc::new(Mutex::new(State {
            now,
            waits: Vec::new(),
            on_wait: None,
        })))
    }

    /// A clock that starts at the system's time, so that tokens it dates
    /// are fresh by the system's clock too.
    pub(crate) fn from_system() -> Self {
        Self::at(crate::account_signin::now())
    }

    /// Every wait made so far, in order.
    pub(crate) fn waits(&self) -> Vec<Duration> {
        self.0.lock().unwrap().waits.clone()
    }

    /// Runs `action` at each wait, in place of whatever ran before.
    pub(crate) fn on_wait(&self, action: impl FnMut(u64) + Send + 'static) {
        self.0.lock().unwrap().on_wait = Some(Box::new(action));
    }
}

impl Clock for FakeClock {
    fn now(&self) -> u64 {
        self.0.lock().unwrap().now
    }

    fn wait(&self, duration: Duration, _cancel: &Cancel) {
        let (began, action) = {
            let mut state = self.0.lock().unwrap();
            state.waits.push(duration);
            (state.now, state.on_wait.take())
        };
        // Run with no lock held, so that the action may read the clock.
        let action = action.map(|mut action| {
            action(began);
            action
        });
        let mut state = self.0.lock().unwrap();
        if state.on_wait.is_none() {
            state.on_wait = action;
        }
        state.now = began + duration.as_secs();
    }
}
