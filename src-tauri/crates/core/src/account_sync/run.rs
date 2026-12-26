//! Keeping the records in sync on a thread of their own while the
//! machine is signed in with the account's key.
//!
//! The [`Runner`] sets the records up with [`Engine::start`] and then, in
//! each pass, stamps local changes, reads the feed when it is due, and
//! writes the records whose debounce has passed. The feed is due every
//! [`FEED_EVERY_MS`], after each of the runner's own writes, and when the
//! app's window gains focus, at most once in [`FOCUS_EVERY_MS`]. A record
//! that fails to write does not keep the feed from being read. A pass
//! that fails is tried again after a wait that doubles from
//! [`FIRST_BACKOFF_MS`] up to [`MOST_BACKOFF_MS`], and is at least the
//! server's `retry_after` when it gives one. The first pass once the
//! records are set up takes in what an older build left alone; see
//! [`Engine::catch_up`]. After a new account key made here, each pass
//! writes the records again under the new epoch until none is left (see
//! [`Engine::rewrite`]), looking again after [`FIRST_BACKOFF_MS`] while
//! some were written meanwhile elsewhere. The runner stops for good when
//! the machine is signed out, removed from the account, or no longer
//! holds its keys, and when [`Runner::stop`] is called or it is dropped.
//!
//! While the records wait for the user's choice, the differences are
//! listed again whenever this machine's settings change, and once nothing
//! differs the records are set up without asking.
//!
//! While the account store says the system is asleep, the runner runs no
//! pass: it stamps local changes and waits to be woken, and looks at the
//! store again every [`ASLEEP_LOOK_MS`]. What was due is done in the first
//! pass once the system wakes fully. A pass that fails because the system
//! went to sleep under it is not reported as a failure and adds no wait.
//!
//! A pass that fails because the session changed during one of its calls
//! is run again at once, under the session as it is now, and waits only
//! when the session changes again under that pass too.
//!
//! A pass that ends with [`Error::NewKeys`] waits as any failed pass does;
//! whoever fetches the account's new keys wakes the runner after.
//!
//! Time comes from a [`Time`], so the tests drive it.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::account_api;
use crate::settings::Store;

use super::engine::{Engine, Error};
use super::join::{Differences, Started};
use super::state::{self, Setup};

/// How often the feed is read when nothing else asks for it.
pub const FEED_EVERY_MS: u64 = 5 * 60 * 1000;
/// The least time between two reads of the feed asked for by focus.
pub const FOCUS_EVERY_MS: u64 = 5_000;
/// The wait after the first pass that fails.
pub const FIRST_BACKOFF_MS: u64 = 5_000;
/// The longest wait after passes that fail.
pub const MOST_BACKOFF_MS: u64 = 5 * 60 * 1000;
/// The longest the thread sleeps before it looks at the time again, so a
/// machine waking from sleep catches up.
const LONGEST_SLEEP: Duration = Duration::from_secs(60);
/// How often the runner looks whether the system has woken while the
/// account store says it is asleep.
#[cfg(not(test))]
pub const ASLEEP_LOOK_MS: u64 = 60_000;
#[cfg(test)]
pub const ASLEEP_LOOK_MS: u64 = 50;

/// The time in milliseconds since the Unix epoch.
pub trait Time: Send + Sync {
    fn now(&self) -> u64;
}

/// The system's clock.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Time for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Where the runner stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    /// It has not finished its first pass.
    #[default]
    Starting,
    /// The account's records differ from this machine's, and nothing
    /// syncs until the user chooses with [`Engine::choose`] and the runner
    /// is woken.
    Choosing(Differences),
    /// Records move both ways.
    Running,
    /// A pass failed, and the next is tried at `until`.
    Waiting { until: u64, error: Error },
    /// The runner has stopped for good: with the error that stopped it, or
    /// none when it was asked to.
    Stopped(Option<Error>),
}

/// The thread that keeps one account's records in sync.
pub struct Runner {
    engine: Arc<Engine>,
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// The settings store listened to, and the listener's number there.
    listening: Mutex<Option<(Weak<Store>, u64)>>,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    poked: Condvar,
}

#[derive(Default)]
struct Inbox {
    /// The settings changed on this machine.
    changed: bool,
    /// Read the feed in the next pass.
    feed: bool,
    /// Look at the time again.
    woken: bool,
    stop: bool,
    status: Status,
    /// When the feed was last read.
    last_feed: Option<u64>,
    /// Passes ended, for the tests to wait on.
    passes: u64,
}

impl Shared {
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        self.inbox
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn poke(&self, poke: impl FnOnce(&mut Inbox)) {
        poke(&mut self.inbox());
        self.poked.notify_all();
    }
}

impl Runner {
    /// Starts keeping the engine's account in sync, when the machine holds
    /// the account's key, its device id and the epoch keys.
    pub fn start(engine: Arc<Engine>, time: Arc<dyn Time>) -> Result<Runner, Error> {
        engine.know_this_device()?;
        engine.resume();
        let shared = Arc::new(Shared::default());
        shared.inbox().changed = true;
        let looping = Looping {
            engine: engine.clone(),
            shared: shared.clone(),
            time,
            next_feed: 0,
            backoff: 0,
            retry_at: 0,
            retirement_wait: (0, 0),
            feed_owed: false,
            caught_up: false,
            reran: false,
        };
        let thread = thread::Builder::new()
            .name("account-sync".into())
            .spawn(move || looping.run())
            .map_err(|error| Error::State(state::Error::Io(error.to_string())))?;
        Ok(Runner {
            engine,
            shared,
            thread: Mutex::new(Some(thread)),
            listening: Mutex::new(None),
        })
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    pub fn status(&self) -> Status {
        self.shared.inbox().status.clone()
    }

    /// Stamps the settings' changes in the next pass. Returns at once.
    pub fn changed(&self) {
        self.shared.poke(|inbox| inbox.changed = true);
    }

    /// Tells the runner of every change to `settings` and the style
    /// sheet, until it stops.
    pub fn listen(&self, settings: &Arc<Store>) {
        let shared: Weak<Shared> = Arc::downgrade(&self.shared);
        let number = settings.listen(Arc::new(move || {
            if let Some(shared) = shared.upgrade() {
                shared.poke(|inbox| inbox.changed = true);
            }
        }));
        let before = self
            .listening
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replace((Arc::downgrade(settings), number));
        if let Some((store, number)) = before {
            if let Some(store) = store.upgrade() {
                store.unlisten(number);
            }
        }
    }

    /// The app's window gained focus: the feed is read unless it was read
    /// in the last [`FOCUS_EVERY_MS`], by the time `now`.
    pub fn focused(&self, now: u64) {
        self.shared.poke(|inbox| {
            if inbox
                .last_feed
                .is_none_or(|last| now.saturating_sub(last) >= FOCUS_EVERY_MS)
            {
                inbox.feed = true;
            }
        });
    }

    /// Makes the runner look at the time and the account's state again, as
    /// after the user chose with [`Engine::choose`] or turned a switch.
    pub fn wake(&self) {
        self.shared.poke(|inbox| inbox.woken = true);
    }

    /// Stops the runner and waits for its thread to end, which is at the
    /// next page of the feed or attempt of a write, once the call to the
    /// account under way has ended. It waits for the settings' write lock
    /// when the thread is laying a record over the settings, so it must
    /// not be called, nor the runner dropped, from a settings listener or
    /// while the settings are being written.
    pub fn stop(&self) {
        let listening = self
            .listening
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some((store, number)) = listening {
            if let Some(store) = store.upgrade() {
                store.unlisten(number);
            }
        }
        self.shared.poke(|inbox| inbox.stop = true);
        self.engine.halt();
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }

    /// How many passes the runner has ended, which moves each time it may
    /// have taken something in or written something out.
    pub fn passes(&self) -> u64 {
        self.shared.inbox().passes
    }

    /// When the runner last read the account's feed, in milliseconds, none
    /// before its first reading.
    pub fn last_synced(&self) -> Option<u64> {
        self.shared.inbox().last_feed
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Whether `error` ends syncing for good rather than for a while.
pub fn stops(error: &Error) -> bool {
    match error {
        Error::KeysNotHeld
        | Error::Removed
        | Error::Halted
        | Error::State(state::Error::Newer(_)) => true,
        Error::Api(error) => matches!(
            error,
            account_api::Error::NotSignedIn
                | account_api::Error::SignedOut
                | account_api::Error::Unauthorized
                | account_api::Error::SignedOutEverywhere
                | account_api::Error::DeviceRemoved
                | account_api::Error::NoKeys
                | account_api::Error::UpgradeRequired { .. }
        ),
        _ => false,
    }
}

pub(super) fn retry(now: u64, wait: u64, error: &Error) -> (u64, u64) {
    let delay = wait
        .saturating_mul(2)
        .clamp(FIRST_BACKOFF_MS, MOST_BACKOFF_MS);
    let delay = match error {
        Error::Api(account_api::Error::RateLimited {
            retry_after: Some(after),
        }) => delay.max(u64::try_from(after.as_millis()).unwrap_or(u64::MAX)),
        _ => delay,
    };
    (now.saturating_add(delay), delay)
}

/// The thread's side of the runner.
struct Looping {
    engine: Arc<Engine>,
    shared: Arc<Shared>,
    time: Arc<dyn Time>,
    /// When the feed is next read regardless.
    next_feed: u64,
    /// The wait after the last pass that failed, zero after one that did
    /// not.
    backoff: u64,
    /// No pass that reaches the account runs before this.
    retry_at: u64,
    retirement_wait: (u64, u64),
    /// A read of the feed was asked for and has not been made.
    feed_owed: bool,
    /// What an older build left alone was taken in.
    caught_up: bool,
    /// The last pass ended because the session changed under it, and the
    /// one after ran at once.
    reran: bool,
}

impl Looping {
    fn run(mut self) {
        loop {
            let (changed, feed) = {
                let mut inbox = self.shared.inbox();
                if inbox.stop {
                    inbox.status = Status::Stopped(None);
                    return;
                }
                inbox.woken = false;
                (
                    std::mem::take(&mut inbox.changed),
                    std::mem::take(&mut inbox.feed),
                )
            };
            self.feed_owed |= feed;
            let now = self.time.now();
            let wake_at = if self.engine.store().asleep() {
                if changed {
                    let _ = self.engine.note_local(now);
                }
                Some(now.saturating_add(ASLEEP_LOOK_MS))
            } else if now < self.retry_at {
                if changed {
                    // Stamping reaches only this machine.
                    let _ = self.engine.note_local(now);
                }
                Some(self.retry_at)
            } else {
                let passed = self.pass(now, changed);
                let session_changed =
                    matches!(passed, Err(Error::Api(account_api::Error::SessionChanged)));
                let rerun = session_changed && !self.reran;
                self.reran = rerun;
                match passed {
                    Ok(wake_at) => {
                        self.backoff = 0;
                        wake_at
                    }
                    // The session changed during a call, so the next pass
                    // runs at once under the session as it is now: one that
                    // was dropped stops the runner there.
                    Err(_) if rerun => Some(now),
                    Err(error) if stops(&error) => {
                        let mut inbox = self.shared.inbox();
                        inbox.status = Status::Stopped(match error {
                            Error::Halted => None,
                            error => Some(error),
                        });
                        inbox.passes += 1;
                        return;
                    }
                    Err(_) if self.engine.store().asleep() => {
                        Some(now.saturating_add(ASLEEP_LOOK_MS))
                    }
                    Err(error) => {
                        (self.retry_at, self.backoff) = retry(now, self.backoff, &error);
                        self.shared.inbox().status = Status::Waiting {
                            until: self.retry_at,
                            error,
                        };
                        Some(self.retry_at)
                    }
                }
            };
            self.sleep(wake_at);
        }
    }

    /// One pass. Answers when the next is due, if anything makes one due.
    fn pass(&mut self, now: u64, changed: bool) -> Result<Option<u64>, Error> {
        let state = self.engine.folder().peek()?;
        match state.setup {
            Setup::Done => {}
            Setup::Choosing
                if !changed && matches!(self.shared.inbox().status, Status::Choosing(_)) =>
            {
                return Ok(None);
            }
            Setup::Fresh | Setup::Choosing => match self.engine.start(now)? {
                Started::Ready => self.next_feed = now,
                Started::Choose(differences) => {
                    self.shared.inbox().status = Status::Choosing(differences);
                    return Ok(None);
                }
            },
        }
        if !self.caught_up {
            self.engine.catch_up(now)?;
            self.caught_up = true;
        }
        // A reading of the feed, as at focus and every few minutes, first
        // stamps what changed here unheard, such as a harness manifest
        // edited by hand.
        if changed || self.feed_owed || now >= self.next_feed {
            self.engine.note_local(now)?;
        }
        let flushed = self.engine.flush(now, false);
        if let Err(error) = &flushed {
            if stops(error) {
                return Err(error.clone());
            }
        }
        let wrote = flushed.as_ref().map_or(true, |written| !written.is_empty());
        if self.feed_owed || now >= self.next_feed || wrote {
            self.engine.pull(now)?;
            self.feed_owed = false;
            self.next_feed = now.saturating_add(FEED_EVERY_MS);
            self.shared.inbox().last_feed = Some(now);
        }
        flushed?;
        let retirement = self.retirement(now);
        let rewritten = self.engine.rewrite()?;
        self.shared.inbox().status = Status::Running;
        let next_write = self.engine.next_write()?;
        let next = next_write.map_or(self.next_feed, |at| at.min(self.next_feed));
        let next = retirement.map_or(next, |at| next.min(at));
        Ok(Some(if rewritten {
            next
        } else {
            next.min(now.saturating_add(FIRST_BACKOFF_MS))
        }))
    }

    /// Listing or connection failures delay cleanup alone. Individual record
    /// retries survive restarts in the account state.
    fn retirement(&mut self, now: u64) -> Option<u64> {
        if self.retirement_wait.0 > now {
            return Some(self.retirement_wait.0);
        }
        match self.engine.retire_copies(now) {
            Ok(next) => {
                self.retirement_wait = (0, 0);
                next
            }
            Err(error) => {
                self.retirement_wait = retry(now, self.retirement_wait.1, &error);
                Some(self.retirement_wait.0)
            }
        }
    }

    /// Sleeps until `wake_at`, or until poked.
    fn sleep(&self, wake_at: Option<u64>) {
        let mut inbox = self.shared.inbox();
        inbox.passes += 1;
        loop {
            if inbox.stop || inbox.changed || inbox.woken || inbox.feed {
                return;
            }
            let now = self.time.now();
            let sleep = match wake_at {
                Some(at) if at <= now => return,
                Some(at) => Duration::from_millis(at - now).min(LONGEST_SLEEP),
                None => LONGEST_SLEEP,
            };
            let (next, timeout) = self
                .shared
                .poked
                .wait_timeout(inbox, sleep)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            inbox = next;
            if timeout.timed_out() && wake_at.is_some() {
                return;
            }
        }
    }
}
