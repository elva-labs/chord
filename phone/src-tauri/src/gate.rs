//! The app's lock.
//!
//! The app starts closed. It opens its stores first: when the keystore or
//! the trust store cannot be opened it stays closed and says so. A phone
//! with no screen lock keeps it closed until one is set, and so does
//! removing the screen lock later. Otherwise it is locked until the person
//! at the phone passes the prompt once, with their fingerprint, face or the
//! phone's code, and then open until the phone locks, which on an iPhone
//! includes the app leaving the screen. While it is anything
//! but open, the app's screen is shielded from the recent apps, and every
//! command that answers the page with data is refused. A platform that
//! cannot report its changes keeps it closed, and each command that answers
//! with data asks the platform again whether the phone is unlocked and has
//! a screen lock, so a change whose word was lost still closes the app. A
//! lock the platform has reported keeps data from the page from then on,
//! though the app's lock has yet to hear of it.
//!
//! What the lock tells is told in the order it changed, whichever threads
//! changed it.
//!
//! The platform reports its changes to the lock alone, which passes on the
//! network it has no use for.
//!
//! The lock guards the app, not the keys: the keys stay wrapped by the
//! keystore whether the app is open or not.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use serde::Serialize;

use crate::edge::Failure;
use crate::platform::{Change, Lock, Network, Platform, Prompted, Standing};

/// What the prompt says it is for.
pub const REASON: &str = "Unlock Chord";
/// How often a prompt the system takes away is shown again, and the pause
/// before each.
const PROMPTS_AGAIN: u32 = 3;
const PROMPT_PAUSE: std::time::Duration = std::time::Duration::from_millis(300);

/// Where the app's lock stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// The stores are being opened.
    Starting,
    /// The keystore or the trust store could not be opened.
    Unavailable,
    /// The phone has no screen lock.
    NoScreenLock,
    /// Waiting for the person at the phone to pass the prompt.
    Locked,
    Open,
}

/// What the page is told of the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub state: State,
    /// The app has just started locked, or the phone was just unlocked
    /// while the app is locked: the page asks for the prompt.
    pub ask: bool,
}

/// How an unlock ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unlocked {
    Opened,
    /// The prompt did not take what the person at the phone gave it.
    Failed,
    /// The prompt was put away, or the phone locked while it was up.
    Cancelled,
    /// The prompt was passed, and the phone says it is locked all the same.
    StillLocked,
    /// The prompt could not be shown.
    Unavailable,
    /// The app was not locked, or a prompt was already up.
    NotLocked,
}

/// Called with each change of the lock, one at a time and in order. It must
/// not change the lock itself.
pub type Told = Arc<dyn Fn(View) + Send + Sync>;

/// Called with each network the platform reports.
pub type Moved = Arc<dyn Fn(Network) + Send + Sync>;

pub struct Gate {
    platform: Arc<dyn Platform>,
    inner: Mutex<Inner>,
    history: Mutex<Option<Arc<crate::history_cache::Cache>>>,
    history_io: Arc<Mutex<()>>,
    outgoing_io: Mutex<()>,
    /// Whether `inner` is open, read without its lock.
    open: AtomicBool,
    moved: OnceLock<Moved>,
    foreground: OnceLock<Arc<dyn Fn(bool) + Send + Sync>>,
    prompting: AtomicBool,
    told: Told,
    /// Held while telling. Taken without `inner`, which `told` may read.
    telling: Mutex<()>,
}

/// Where the history keeps Settings: no machine has an empty name.
const KEPT_SETTINGS: &str = "settings";

struct Inner {
    state: State,
    /// Counts the phone's locks and screen lock removals, so a prompt
    /// passed across one does not open the app.
    locks: u64,
    outgoing: Option<crate::outgoing::Words>,
    /// What is still to be told, in the order the lock changed.
    untold: VecDeque<View>,
}

impl Gate {
    /// A gate that is starting. It calls nothing of the platform until
    /// [`Gate::start`], since the platform may answer on the thread this is
    /// made on.
    pub fn new(platform: Arc<dyn Platform>, told: Told) -> Arc<Self> {
        Arc::new(Gate {
            platform,
            history: Mutex::new(None),
            history_io: Arc::new(Mutex::new(())),
            inner: Mutex::new(Inner {
                state: State::Starting,
                locks: 0,
                outgoing: None,
                untold: VecDeque::new(),
            }),
            outgoing_io: Mutex::new(()),
            open: AtomicBool::new(false),
            moved: OnceLock::new(),
            foreground: OnceLock::new(),
            prompting: AtomicBool::new(false),
            told,
            telling: Mutex::new(()),
        })
    }

    /// Binds file access to the account generation without an account lock.
    pub fn bind_outgoing(
        &self,
        generation: u64,
        account: chord_link::account_crypto::wire::Id,
    ) -> Result<(), Failure> {
        let mut inner = self.inner();
        let folder = self
            .platform
            .no_backup_folder()
            .map_err(|e| Failure::new(e.to_string()))?;
        let chain = self
            .platform
            .keychain()
            .map_err(|e| Failure::new(e.to_string()))?;
        let words = crate::outgoing::Words::new(generation, account, folder.clone(), chain);
        let mut history = self
            .history
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous) = history.take() {
            previous.revoke();
        }
        *history = Some(crate::history_cache::Cache::from_words(
            generation,
            account,
            folder,
            words.clone(),
            self.history_io.clone(),
        ));
        inner.outgoing = Some(words);
        Ok(())
    }

    /// Clones a worker handle without holding an account lock during IO.
    pub fn history(&self, generation: u64) -> Result<Arc<crate::history_cache::Cache>, Failure> {
        let inner = self.inner();
        if inner.state != State::Open {
            return Err(Failure::new("Chord is locked."));
        }
        self.bound_history(generation)
    }

    pub(crate) fn bound_history(
        &self,
        generation: u64,
    ) -> Result<Arc<crate::history_cache::Cache>, Failure> {
        self.history
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|cache| cache.generation == generation)
            .cloned()
            .ok_or_else(|| Failure::new("The account changed."))
    }

    /// Reads the outgoing words while unlocked and bound to this generation.
    pub fn outbox(&self, generation: u64) -> Result<Option<String>, Failure> {
        let _io = self.outgoing_io.lock().unwrap_or_else(|e| e.into_inner());
        let inner = self.inner();
        if inner.state != State::Open {
            return Err(Failure::new("Chord is locked."));
        }
        let words = inner
            .outgoing
            .as_ref()
            .filter(|words| words.generation == generation)
            .ok_or_else(|| Failure::new("The account changed."))?;
        let words = words.clone();
        drop(inner);
        words.read().map_err(Failure::new)
    }

    /// Saves across ordinary locking, serialized with key-first deletion.
    pub fn keep_outbox(&self, generation: u64, text: &str) -> Result<(), Failure> {
        if self.platform.known_secured() != Some(true) {
            if self.platform.known_secured() == Some(false) {
                self.heard(Change::Secured(false));
            }
            return Err(Failure::new("Chord is locked."));
        }
        let _io = self.outgoing_io.lock().unwrap_or_else(|e| e.into_inner());
        let inner = self.inner();
        if !matches!(inner.state, State::Open | State::Locked) {
            return Err(Failure::new("Chord is locked."));
        }
        let words = inner
            .outgoing
            .as_ref()
            .filter(|words| words.generation == generation)
            .ok_or_else(|| Failure::new("The account changed."))?;
        let words = words.clone();
        drop(inner);
        words.write(text).map_err(Failure::new)
    }

    /// Keeps what Settings shows beside the history, under the same key and
    /// account, serialized with key-first deletion.
    pub fn keep_settings(
        &self,
        generation: u64,
        settings: &serde_json::Value,
    ) -> Result<(), Failure> {
        let _io = self.outgoing_io.lock().unwrap_or_else(|e| e.into_inner());
        let inner = self.inner();
        if inner.state != State::Open {
            return Err(Failure::new("Chord is locked."));
        }
        let words = inner
            .outgoing
            .as_ref()
            .filter(|words| words.generation == generation)
            .ok_or_else(|| Failure::new("The account changed."))?
            .clone();
        drop(inner);
        words.key(true).map_err(Failure::new)?;
        self.bound_history(generation)?.save(
            String::new(),
            KEPT_SETTINGS.into(),
            serde_json::json!({ "items": [], "settings": settings }),
        );
        Ok(())
    }

    /// What Settings showed last for this account.
    pub fn kept_settings(&self, generation: u64) -> Result<Option<serde_json::Value>, Failure> {
        Ok(self
            .history(generation)?
            .read(String::new(), KEPT_SETTINGS.into())
            .map(|mut kept| kept["settings"].take()))
    }

    /// Revokes access before deleting the key and both saved copies.
    pub fn clear_outgoing(&self) -> Result<(), Failure> {
        let _io = self.outgoing_io.lock().unwrap_or_else(|e| e.into_inner());
        let mut inner = self.inner();
        inner.outgoing = None;
        drop(inner);
        self.erase_outgoing().map_err(Failure::new)
    }

    fn erase_outgoing(&self) -> Result<(), String> {
        self.erase_outgoing_with(crate::history_cache::clear_files)
    }

    fn erase_outgoing_with(
        &self,
        remove_history: impl FnOnce(&std::path::Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut history = self.history.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cache) = history.as_ref() {
            cache.disable();
        }
        let chain = self.platform.keychain().map_err(|e| e.to_string())?;
        chain
            .delete(crate::outgoing::KEY)
            .map_err(|e| e.to_string())?;
        if let Some(cache) = history.take() {
            cache.revoke();
        }
        let folder = self
            .platform
            .no_backup_folder()
            .map_err(|e| e.to_string())?;
        // A read replies before the worker persists the opening order. Wait
        // for any replacement already past its last revocation check.
        let _io = self.history_io.lock().unwrap_or_else(|e| e.into_inner());
        remove_history(&folder)?;
        drop(_io);
        drop(history);
        crate::outgoing::clear(chain.as_ref(), &folder)
    }

    /// Calls `moved` with each network the platform reports, whether the
    /// app is open or not. Set before [`Gate::start`]; a second is ignored.
    pub fn on_foreground(&self, foreground: Arc<dyn Fn(bool) + Send + Sync>) {
        let _ = self.foreground.set(foreground);
    }

    pub fn on_network(&self, moved: Moved) {
        let _ = self.moved.set(moved);
    }

    /// Identifies lock transitions, including a lock followed by an unlock.
    pub fn generation(&self) -> u64 {
        self.inner().locks
    }

    /// Whether the app is open and no lock the platform has reported is still
    /// to be heard. It asks the phone nothing and waits on no lock, so it
    /// answers on any thread and under any lock.
    pub fn is_open(&self) -> bool {
        // The app is closed before a lock counts as heard, so a lock no
        // longer waiting here shows in what is read after it.
        !self.platform.lock_unheard() && self.open.load(Ordering::SeqCst)
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Shields the app's screen, follows the platform's changes and opens
    /// the stores. It blocks while the stores open, so it is not called on
    /// the main thread.
    pub fn start(self: &Arc<Self>) {
        self.platform.shield(true);
        let gate: Weak<Gate> = Arc::downgrade(self);
        let followed = self.platform.follow(Arc::new(move |change| {
            if let Some(gate) = gate.upgrade() {
                gate.heard(change);
            }
        }));
        let opened = followed
            .map_err(|error| format!("the phone's changes cannot be followed: {error}"))
            .and_then(|()| {
                self.platform
                    .open()
                    .map_err(|error| format!("the stores did not open: {error}"))
            });
        let state = match opened {
            Err(why) => {
                eprintln!("chord-phone: {why}");
                State::Unavailable
            }
            Ok(()) if self.platform.known_secured() == Some(false) => match self.erase_outgoing() {
                Ok(()) => State::NoScreenLock,
                Err(_) => State::Unavailable,
            },
            Ok(()) => State::Locked,
        };
        {
            let mut inner = self.inner();
            if inner.state != State::Starting {
                return;
            }
            self.set(&mut inner, state, state == State::Locked);
        }
        self.tell();
    }

    /// Where the lock stands now.
    pub fn view(&self) -> View {
        View {
            state: self.inner().state,
            ask: false,
        }
    }

    /// Refuses unless the app is open and the phone, asked now, is
    /// unlocked and has a screen lock. A phone found otherwise closes the
    /// app as its change would have.
    pub fn require_open(&self) -> Result<(), Failure> {
        let locked = || Err(Failure::new("Chord is locked."));
        if self.inner().state != State::Open {
            return locked();
        }
        let standing = self.platform.standing();
        if !standing.secured {
            self.heard(Change::Secured(false));
            return locked();
        }
        if standing.lock != Lock::Unlocked {
            self.heard(Change::Lock(Lock::Locked));
            return locked();
        }
        // Asked after the phone, whose answer may be older than the report.
        if self.platform.lock_unheard() || self.inner().state != State::Open {
            return locked();
        }
        Ok(())
    }

    /// Shows the prompt and opens the app when the person at the phone
    /// passes it. It blocks until they answer, so it is not called on the
    /// main thread. A prompt the system took away is shown again once it
    /// can be, and given up on when that keeps happening.
    pub fn unlock(&self) -> Unlocked {
        if self.inner().state != State::Locked || self.prompting.swap(true, Ordering::SeqCst) {
            return Unlocked::NotLocked;
        }
        let mut again = PROMPTS_AGAIN;
        let unlocked = loop {
            match self.platform.wait_to_prompt() {
                // The app left the screen and came back.
                Ok(true) => again = PROMPTS_AGAIN,
                Ok(false) => {}
                Err(_) => break Unlocked::Unavailable,
            }
            match self.prompt() {
                Some(unlocked) => break unlocked,
                None if again == 0 => break Unlocked::Unavailable,
                None => again -= 1,
            }
            std::thread::sleep(PROMPT_PAUSE);
        };
        self.prompting.store(false, Ordering::SeqCst);
        unlocked
    }

    /// Shows the prompt once, or answers `None` when the system took it
    /// away.
    fn prompt(&self) -> Option<Unlocked> {
        let locks = {
            let inner = self.inner();
            if inner.state != State::Locked {
                return Some(Unlocked::NotLocked);
            }
            if self.platform.known_secured() != Some(true) {
                drop(inner);
                if self.platform.known_secured() == Some(false) {
                    self.heard(Change::Secured(false));
                }
                return Some(Unlocked::Unavailable);
            }
            inner.locks
        };
        match self.platform.prompt(REASON) {
            Ok(Prompted::Passed) => {}
            Ok(Prompted::Failed) => return Some(Unlocked::Failed),
            Ok(Prompted::Cancelled) => return Some(Unlocked::Cancelled),
            Ok(Prompted::Interrupted) => return None,
            Err(_) => return Some(Unlocked::Unavailable),
        }
        {
            let mut inner = self.inner();
            let unchanged = inner.locks == locks && inner.state == State::Locked;
            let passed = Standing {
                lock: Lock::Unlocked,
                secured: true,
            };
            // A lock is either counted in `locks` or still unheard, and one
            // reported after this is counted once `inner` is free, so it
            // closes the app again.
            let standing = self.platform.standing();
            if self.platform.lock_unheard() {
                return Some(Unlocked::Cancelled);
            }
            if standing != passed {
                let locked = unchanged && standing.secured;
                return Some(if locked {
                    Unlocked::StillLocked
                } else {
                    Unlocked::Cancelled
                });
            }
            if !unchanged {
                // The phone locked while the prompt was up, or Android said
                // so late, and is in use again: only a new prompt opens.
                return (inner.state != State::Locked).then_some(Unlocked::Cancelled);
            }
            self.set(&mut inner, State::Open, false);
        }
        self.tell();
        Some(Unlocked::Opened)
    }

    /// Opens the settings where a screen lock is set, when the phone has
    /// none.
    pub fn open_lock_settings(&self) -> Result<(), Failure> {
        if self.inner().state != State::NoScreenLock {
            return Err(Failure::new("The phone already has a screen lock."));
        }
        self.platform
            .open_lock_settings()
            .map_err(|_| Failure::new("Chord could not open the phone's settings."))
    }

    /// Takes in a change. Once a lock or a screen lock's removal returns, the
    /// app's being closed has been told, whichever thread closed it.
    fn heard(&self, change: Change) {
        let _io = matches!(change, Change::Secured(false))
            .then(|| self.outgoing_io.lock().unwrap_or_else(|e| e.into_inner()));
        {
            let mut inner = self.inner();
            let state = inner.state;
            match change {
                Change::Lock(Lock::Locked) => {
                    inner.locks += 1;
                    if state == State::Open {
                        self.set(&mut inner, State::Locked, false);
                    }
                }
                Change::Lock(Lock::Unlocked) => {
                    if state != State::Locked {
                        return;
                    }
                    inner.untold.push_back(View { state, ask: true });
                }
                Change::Secured(false) => {
                    inner.locks += 1;
                    if matches!(state, State::Locked | State::Open) {
                        let closed = match self.erase_outgoing() {
                            Ok(()) => State::NoScreenLock,
                            Err(_) => State::Unavailable,
                        };
                        self.set(&mut inner, closed, false);
                    }
                }
                Change::Secured(true) => {
                    if state != State::NoScreenLock {
                        return;
                    }
                    self.set(&mut inner, State::Locked, true);
                }
                Change::Foreground(foreground) => {
                    drop(inner);
                    if let Some(told) = self.foreground.get() {
                        told(foreground);
                    }
                    return;
                }
                Change::Network(network) => {
                    drop(inner);
                    if let Some(moved) = self.moved.get() {
                        moved(network);
                    }
                    return;
                }
            }
        }
        self.tell();
    }

    /// Tells what is still to be told. Once it returns, every change made
    /// before it was called has been told, by this thread or another.
    fn tell(&self) {
        let _telling = self.telling.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let next = self.inner().untold.pop_front();
            let Some(view) = next else { return };
            (self.told)(view);
        }
    }

    /// Moves to `state`, shielding the app's screen unless it is open, and
    /// leaves it to be told.
    fn set(&self, inner: &mut Inner, state: State, ask: bool) {
        self.open.store(state == State::Open, Ordering::SeqCst);
        if state != State::Open {
            self.platform.shield(true);
        }
        inner.state = state;
        if state == State::Open {
            self.platform.shield(false);
        }
        inner.untold.push_back(View { state, ask });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{PlatformError, StandIn};

    #[test]
    fn startup_without_a_screen_lock_deletes_key_and_files_without_a_bound_account() {
        let first = started(StandIn::default());
        first.platform.answer(Ok(Prompted::Passed));
        first.gate.unlock();
        first
            .gate
            .keep_outbox(1, r#"{"version":1,"boxes":[]}"#)
            .unwrap();
        first.platform.set_secured_unheard(false);
        let restarted = Gate::new(first.platform.clone(), Arc::new(|_| {}));
        restarted.start();
        assert_eq!(restarted.view().state, State::NoScreenLock);
        assert!(first
            .platform
            .keychain()
            .unwrap()
            .get(crate::outgoing::KEY)
            .unwrap()
            .is_none());
        assert!(!first
            .platform
            .no_backup_folder()
            .unwrap()
            .join(crate::outgoing::FILE)
            .exists());
        assert!(first
            .gate
            .keep_outbox(1, r#"{"version":1,"boxes":[]}"#)
            .is_err());
    }

    #[test]
    fn kept_settings_go_with_the_account() {
        let first = started(StandIn::default());
        first.platform.answer(Ok(Prompted::Passed));
        first.gate.unlock();
        let settings = serde_json::json!({"login": "sample"});
        // Nothing was written to a session, so this makes the key.
        first.gate.keep_settings(1, &settings).unwrap();
        assert_eq!(first.gate.kept_settings(1).unwrap(), Some(settings.clone()));
        assert!(first.gate.keep_settings(2, &settings).is_err());
        first.gate.clear_outgoing().unwrap();
        // A late answer keeps nothing.
        assert!(first.gate.keep_settings(1, &settings).is_err());
        assert!(first.gate.kept_settings(1).is_err());
        first
            .gate
            .bind_outgoing(2, chord_link::account_crypto::wire::Id::from([2; 16]))
            .unwrap();
        assert_eq!(first.gate.kept_settings(2).unwrap(), None);
    }

    #[test]
    fn history_handles_are_revoked_with_the_outgoing_key_and_bound_to_the_generation() {
        let first = started(StandIn::default());
        first.platform.answer(Ok(Prompted::Passed));
        first.gate.unlock();
        first
            .gate
            .keep_outbox(1, r#"{"version":1,"boxes":[]}"#)
            .unwrap();
        let cache = first.gate.history(1).unwrap();
        cache.save(
            "m".into(),
            "s".into(),
            serde_json::json!({"items":[],"cut":false}),
        );
        assert!(cache.read("m".into(), "s".into()).is_some());
        first.gate.clear_outgoing().unwrap();
        let folder = first.platform.no_backup_folder().unwrap();
        cache.save("m".into(), "s".into(), serde_json::json!({"items":[]}));
        crate::history_cache::tests::assert_stopped(&cache);
        assert!(!folder.join("history.sealed").try_exists().unwrap());
        assert!(!folder.join("history.partial").try_exists().unwrap());
        assert!(first
            .platform
            .keychain()
            .unwrap()
            .get(crate::outgoing::KEY)
            .unwrap()
            .is_none());
        assert!(cache.read("m".into(), "s".into()).is_none());
        assert!(first.gate.history(1).is_err());
        first
            .gate
            .bind_outgoing(2, chord_link::account_crypto::wire::Id::from([2; 16]))
            .unwrap();
        assert!(first.gate.history(1).is_err());
        assert!(first
            .gate
            .history(2)
            .unwrap()
            .read("m".into(), "s".into())
            .is_none());
    }

    #[test]
    fn history_removal_excludes_worker_io_even_with_older_handles() {
        let first = opened();
        let gate = &first.gate;
        gate.keep_outbox(1, r#"{"version":1,"boxes":[]}"#).unwrap();
        let old = gate.history(1).unwrap();
        old.save("m".into(), "s".into(), serde_json::json!({"items":[]}));
        crate::history_cache::tests::flush(&old);
        gate.bind_outgoing(2, chord_link::account_crypto::wire::Id::from([1; 16]))
            .unwrap();
        let current = gate.history(2).unwrap();
        crate::history_cache::tests::flush(&current);
        gate.erase_outgoing_with(|folder| {
            assert!(matches!(
                gate.history_io.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ));
            assert!(folder.join("history.sealed").try_exists().unwrap());
            crate::history_cache::clear_files(folder)
        })
        .unwrap();
        old.save("m".into(), "s".into(), serde_json::json!({"items":[]}));
        crate::history_cache::tests::assert_stopped(&old);
        crate::history_cache::tests::assert_stopped(&current);
        let folder = first.platform.no_backup_folder().unwrap();
        assert!(!folder.join("history.sealed").try_exists().unwrap());
        assert!(!folder.join("history.partial").try_exists().unwrap());
    }

    #[test]
    fn outgoing_io_does_not_hold_the_app_lock() {
        let first = opened();
        let _io = first.gate.outgoing_io.lock().unwrap();
        first.platform.set_lock(Lock::Locked);
        assert_eq!(first.gate.view().state, State::Locked);
        assert!(first.gate.inner.try_lock().is_ok());
    }

    #[test]
    fn locking_allows_a_last_save_but_account_clear_rejects_late_generations() {
        let first = started(StandIn::default());
        first.platform.answer(Ok(Prompted::Passed));
        first.gate.unlock();
        first.platform.set_lock(Lock::Locked);
        first
            .gate
            .keep_outbox(1, r#"{"version":1,"boxes":[]}"#)
            .unwrap();
        assert!(first.gate.outbox(1).is_err());
        first.platform.set_lock(Lock::Unlocked);
        first.platform.answer(Ok(Prompted::Passed));
        first.gate.unlock();
        assert!(first.gate.outbox(1).unwrap().is_some());
        first.gate.clear_outgoing().unwrap();
        first
            .gate
            .bind_outgoing(2, chord_link::account_crypto::wire::Id::from([2; 16]))
            .unwrap();
        assert!(first.gate.outbox(2).unwrap().is_none());
        assert!(first
            .gate
            .keep_outbox(1, r#"{"version":1,"boxes":[]}"#)
            .is_err());
        first
            .gate
            .keep_outbox(2, r#"{"version":1,"boxes":[]}"#)
            .unwrap();
    }

    #[test]
    fn unknown_security_retains_words_and_removal_revokes_generation() {
        let first = started(StandIn::default());
        first.platform.answer(Ok(Prompted::Passed));
        first.gate.unlock();
        let text = r#"{"version":1,"boxes":[]}"#;
        first.gate.keep_outbox(1, text).unwrap();
        first.platform.security_known(false);
        assert!(first.gate.keep_outbox(1, text).is_err());
        assert!(first
            .platform
            .keychain()
            .unwrap()
            .get(crate::outgoing::KEY)
            .unwrap()
            .is_some());
        first.platform.security_known(true);
        first.platform.set_secured(false);
        assert!(first
            .platform
            .keychain()
            .unwrap()
            .get(crate::outgoing::KEY)
            .unwrap()
            .is_none());
        assert!(!first
            .platform
            .no_backup_folder()
            .unwrap()
            .join(crate::outgoing::FILE)
            .exists());
        assert!(first.gate.keep_outbox(1, text).is_err());
    }

    #[test]
    fn the_network_is_passed_on_whether_the_app_is_open_or_not() {
        let platform = Arc::new(StandIn::default());
        let gate = Gate::new(platform.clone(), Arc::new(|_| {}));
        let heard = Arc::new(Mutex::new(Vec::new()));
        let kept = heard.clone();
        gate.on_network(Arc::new(move |network| kept.lock().unwrap().push(network)));
        gate.start();

        let cell = Network::Online {
            metered: true,
            identity: 0,
        };
        platform.set_network(Network::Offline);
        platform.answer(Ok(Prompted::Passed));
        assert_eq!(gate.unlock(), Unlocked::Opened);
        platform.set_network(cell);
        assert_eq!(*heard.lock().unwrap(), vec![Network::Offline, cell]);
    }

    #[test]
    fn whether_it_is_open_is_answered_under_the_gates_own_lock() {
        let started = started(StandIn::default());
        assert!(!started.gate.is_open());
        started.platform.answer(Ok(Prompted::Passed));
        started.gate.unlock();
        let inner = started.gate.inner();
        assert!(started.gate.is_open());
        drop(inner);
        started.platform.set_lock(Lock::Locked);
        assert!(!started.gate.is_open());
    }

    struct Started {
        platform: Arc<StandIn>,
        gate: Arc<Gate>,
        told: Arc<Mutex<Vec<View>>>,
    }

    impl Started {
        fn told(&self) -> Vec<View> {
            self.told.lock().unwrap().clone()
        }

        fn last(&self) -> View {
            *self.told().last().expect("the gate told nothing")
        }
    }

    fn started(platform: StandIn) -> Started {
        let platform = Arc::new(platform);
        let told = Arc::new(Mutex::new(Vec::new()));
        let kept = told.clone();
        let gate = Gate::new(
            platform.clone(),
            Arc::new(move |view| kept.lock().unwrap().push(view)),
        );
        gate.start();
        if gate.view().state == State::Locked {
            gate.bind_outgoing(1, chord_link::account_crypto::wire::Id::from([1; 16]))
                .unwrap();
        }
        Started {
            platform,
            gate,
            told,
        }
    }

    fn view(state: State, ask: bool) -> View {
        View { state, ask }
    }

    fn opened() -> Started {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Passed));
        assert_eq!(started.gate.unlock(), Unlocked::Opened);
        started
    }

    #[test]
    fn a_gate_not_started_refuses() {
        let platform = Arc::new(StandIn::default());
        let gate = Gate::new(platform.clone(), Arc::new(|_| {}));
        assert_eq!(gate.view(), view(State::Starting, false));
        assert!(gate.require_open().is_err());
        assert_eq!(gate.unlock(), Unlocked::NotLocked);
        assert!(platform.reasons().is_empty());
    }

    #[test]
    fn a_fresh_start_is_locked_and_asks() {
        let started = started(StandIn::default());
        assert_eq!(started.told(), vec![view(State::Locked, true)]);
        assert!(started.platform.shielded());
        assert!(started.platform.reasons().is_empty());
        assert_eq!(
            started.gate.require_open(),
            Err(Failure::new("Chord is locked."))
        );
    }

    #[test]
    fn stores_that_do_not_open_keep_it_closed_for_good() {
        let platform = StandIn::default();
        platform.set_opens(Err(PlatformError::Refused("no keystore".into())));
        let started = started(platform);
        assert_eq!(started.told(), vec![view(State::Unavailable, false)]);
        assert_eq!(started.gate.unlock(), Unlocked::NotLocked);
        started.platform.set_secured(true);
        started.platform.set_lock(Lock::Unlocked);
        assert_eq!(started.gate.view().state, State::Unavailable);
        assert!(started.platform.reasons().is_empty());
        assert!(started.platform.shielded());
    }

    #[test]
    fn a_platform_that_cannot_report_its_changes_keeps_it_closed() {
        let platform = StandIn::default();
        platform.set_follows(Err(PlatformError::Unavailable));
        let started = started(platform);
        assert_eq!(started.told(), vec![view(State::Unavailable, false)]);
        assert!(started.platform.shielded());
    }

    #[test]
    fn a_lock_whose_word_was_lost_still_closes_the_app() {
        let started = opened();
        started.platform.set_lock_unheard(Lock::Locked);
        assert!(started.gate.require_open().is_err());
        assert_eq!(started.last(), view(State::Locked, false));
        assert!(started.platform.shielded());
    }

    #[test]
    fn a_screen_lock_removal_whose_word_was_lost_still_closes_the_app() {
        let started = opened();
        started.platform.set_secured_unheard(false);
        assert!(started.gate.require_open().is_err());
        assert_eq!(started.last(), view(State::NoScreenLock, false));
        assert!(started.platform.shielded());
    }

    #[test]
    fn a_phone_with_no_screen_lock_is_asked_for_one_first() {
        let platform = StandIn::default();
        platform.set_secured(false);
        let started = started(platform);
        assert_eq!(started.told(), vec![view(State::NoScreenLock, false)]);
        assert_eq!(started.gate.unlock(), Unlocked::NotLocked);
        assert!(started.platform.reasons().is_empty());

        started.gate.open_lock_settings().unwrap();
        assert_eq!(started.platform.settings_opened(), 1);

        started.platform.set_secured(true);
        assert_eq!(started.last(), view(State::Locked, true));
        assert!(started.platform.shielded());
    }

    #[test]
    fn passing_the_prompt_opens_the_app_and_lifts_the_shield() {
        let started = opened();
        assert_eq!(started.last(), view(State::Open, false));
        assert_eq!(started.gate.require_open(), Ok(()));
        assert!(!started.platform.shielded());
        assert_eq!(started.platform.reasons(), vec![REASON]);
    }

    #[test]
    fn a_prompt_that_fails_or_is_put_away_leaves_it_locked() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Failed));
        assert_eq!(started.gate.unlock(), Unlocked::Failed);
        assert_eq!(started.gate.unlock(), Unlocked::Cancelled);
        started.platform.answer(Err(PlatformError::Unavailable));
        assert_eq!(started.gate.unlock(), Unlocked::Unavailable);
        assert_eq!(started.gate.view().state, State::Locked);
        assert!(started.gate.require_open().is_err());
        assert!(started.platform.shielded());
    }

    #[test]
    fn a_prompt_the_system_takes_away_is_shown_again() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Interrupted));
        started.platform.answer(Ok(Prompted::Passed));
        assert_eq!(started.gate.unlock(), Unlocked::Opened);
        assert_eq!(started.platform.reasons(), vec![REASON; 2]);
    }

    #[test]
    fn a_prompt_the_system_never_shows_is_given_up_on_and_said() {
        let started = started(StandIn::default());
        for _ in 0..=PROMPTS_AGAIN {
            started.platform.answer(Ok(Prompted::Interrupted));
        }
        assert_eq!(started.gate.unlock(), Unlocked::Unavailable);
        assert_eq!(started.gate.view().state, State::Locked);
        started.platform.answer(Ok(Prompted::Passed));
        assert_eq!(started.gate.unlock(), Unlocked::Opened);
    }

    #[test]
    fn a_phone_locked_during_a_prompt_the_system_took_away_can_still_open() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Interrupted));
        started.platform.answer(Ok(Prompted::Passed));
        let platform = started.platform.clone();
        // The app leaves the screen and is back before the next prompt.
        started.platform.before_second_prompt(move || {
            platform.set_lock(Lock::Locked);
            platform.set_lock(Lock::Unlocked);
        });
        assert_eq!(started.gate.unlock(), Unlocked::Opened);
    }

    #[test]
    fn the_phone_locking_locks_the_app_and_unlocking_it_asks() {
        let started = opened();
        started.platform.set_lock(Lock::Locked);
        assert_eq!(started.last(), view(State::Locked, false));
        assert!(started.platform.shielded());
        assert!(started.gate.require_open().is_err());

        started.platform.set_lock(Lock::Unlocked);
        assert_eq!(started.last(), view(State::Locked, true));
        assert!(started.gate.require_open().is_err());
    }

    #[test]
    fn a_prompt_passed_across_a_phone_lock_does_not_open_the_app() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Passed));
        let platform = started.platform.clone();
        started
            .platform
            .during_next_prompt(move || platform.set_lock(Lock::Locked));
        assert_eq!(started.gate.unlock(), Unlocked::Cancelled);
        assert_eq!(started.gate.view().state, State::Locked);
    }

    #[test]
    fn a_prompt_passed_while_the_phone_says_it_is_locked_says_so() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Passed));
        started.platform.set_lock_unheard(Lock::Locked);
        assert_eq!(started.gate.unlock(), Unlocked::StillLocked);
        assert_eq!(started.gate.view().state, State::Locked);
    }

    #[test]
    fn a_lock_heard_late_during_a_prompt_asks_again() {
        let started = started(StandIn::default());
        let platform = started.platform.clone();
        started.platform.answer(Ok(Prompted::Passed));
        started.platform.answer(Ok(Prompted::Passed));
        started.platform.during_next_prompt(move || {
            platform.set_lock(Lock::Locked);
            platform.set_lock(Lock::Unlocked);
        });
        assert_eq!(started.gate.unlock(), Unlocked::Opened);
        assert_eq!(started.platform.reasons(), vec![REASON; 2]);
    }

    #[test]
    fn a_prompt_passed_as_a_lock_is_reported_does_not_open_the_app() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Passed));
        let platform = started.platform.clone();
        started
            .platform
            .after_next_lock_answer(move || platform.report_lock());
        assert_eq!(started.gate.unlock(), Unlocked::Cancelled);
        assert_eq!(started.gate.view().state, State::Locked);
        assert_eq!(started.told(), vec![view(State::Locked, true)]);
    }

    #[test]
    fn a_reported_lock_refuses_before_the_app_has_heard_of_it() {
        let started = opened();
        started.platform.report_lock();
        assert!(!started.gate.is_open());
        assert!(started.gate.require_open().is_err());
        assert_eq!(started.last(), view(State::Open, false));
        started.platform.hear_lock();
        assert_eq!(started.last(), view(State::Locked, false));
    }

    #[test]
    fn a_lock_heard_as_the_gate_is_asked_leaves_it_closed() {
        let started = opened();
        started.platform.report_lock();
        let platform = started.platform.clone();
        started
            .platform
            .before_next_unheard_answer(move || platform.hear_lock());
        assert!(!started.gate.is_open());
    }

    #[test]
    fn a_lock_reported_while_a_command_asks_the_phone_refuses_it() {
        let started = opened();
        let platform = started.platform.clone();
        started
            .platform
            .after_next_lock_answer(move || platform.report_lock());
        assert!(started.gate.require_open().is_err());
    }

    #[test]
    fn a_lock_heard_while_opening_is_told_is_told_after_it() {
        use std::time::Duration;
        let platform = Arc::new(StandIn::default());
        let told = Arc::new(Mutex::new(Vec::new()));
        let gate: Arc<OnceLock<Arc<Gate>>> = Arc::default();
        let (locked, lock_told) = std::sync::mpsc::channel();
        let (locked, lock_told) = (Mutex::new(locked), Mutex::new(lock_told));
        let (kept, own, phone) = (told.clone(), gate.clone(), platform.clone());
        let made = Gate::new(
            platform.clone(),
            Arc::new(move |view| {
                if view.state == State::Open {
                    let phone = phone.clone();
                    std::thread::spawn(move || phone.set_lock(Lock::Locked));
                    while own.get().unwrap().view().state != State::Locked {
                        std::thread::yield_now();
                    }
                    // Time for a lock told at once to get ahead. One told in
                    // order cannot, however long this takes.
                    let ahead = lock_told
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_millis(200));
                    assert!(ahead.is_err(), "the lock was told first");
                }
                kept.lock().unwrap().push(view.state);
                if view.state == State::Locked && !view.ask {
                    let _ = locked.lock().unwrap().send(());
                }
            }),
        );
        let _ = gate.set(made.clone());
        made.start();
        platform.answer(Ok(Prompted::Passed));
        assert_eq!(made.unlock(), Unlocked::Opened);
        // Tells whatever the other thread has left, or waits for it.
        made.tell();
        assert_eq!(
            *told.lock().unwrap(),
            vec![State::Locked, State::Open, State::Locked]
        );
    }

    #[test]
    fn removing_the_screen_lock_closes_the_app_until_one_is_set() {
        let started = opened();
        started.platform.set_secured(false);
        assert_eq!(started.last(), view(State::NoScreenLock, false));
        assert!(started.platform.shielded());
        assert!(started.gate.require_open().is_err());
        started.platform.set_lock(Lock::Unlocked);
        assert_eq!(started.gate.view().state, State::NoScreenLock);
    }

    #[test]
    fn a_screen_lock_removed_before_its_change_arrives_closes_the_app() {
        let started = started(StandIn::default());
        started.platform.answer(Ok(Prompted::Passed));
        started.platform.set_secured_unheard(false);
        assert_eq!(started.gate.unlock(), Unlocked::Unavailable);
        assert_eq!(started.last(), view(State::NoScreenLock, false));
        assert!(started.platform.reasons().is_empty());
    }

    #[test]
    fn the_page_is_told_the_state_and_nothing_more() {
        assert_eq!(
            serde_json::to_value(view(State::NoScreenLock, true)).unwrap(),
            serde_json::json!({ "state": "no-screen-lock", "ask": true })
        );
        assert_eq!(
            serde_json::to_value(Unlocked::NotLocked).unwrap(),
            serde_json::json!("not-locked")
        );
    }
    /// One refused read of the key as the account is bound must not leave the
    /// phone without its outgoing words until the app is started again.
    #[test]
    fn a_keychain_that_fails_once_at_binding_is_tried_again() {
        use chord_link::account_store::KeychainError;
        let first = opened();
        first
            .gate
            .keep_outbox(1, r#"{"version":1,"boxes":[]}"#)
            .unwrap();
        let chain = first.platform.kept();
        chain.refuse_item(
            crate::outgoing::KEY,
            Some(KeychainError::Failed("busy".into())),
        );
        let bound = first
            .gate
            .bind_outgoing(2, chord_link::account_crypto::wire::Id::from([1; 16]));
        eprintln!("bind: {:?}", bound.is_ok());
        chain.refuse_item(crate::outgoing::KEY, None);
        assert!(first.gate.outbox(2).is_ok());
        first
            .gate
            .keep_outbox(2, r#"{"version":1,"boxes":[]}"#)
            .unwrap();
    }

    /// The app view remains available while the worker waits on the keychain.
    #[test]
    fn the_app_lock_is_free_while_the_key_is_read() {
        let first = opened();
        let _ = first
            .gate
            .history(1)
            .unwrap()
            .read("unopened".into(), "session".into());
        let chain = first.platform.kept();
        let (asked, heard) = std::sync::mpsc::channel();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        chain.on_read(move |_| {
            let _ = asked.send(());
            let _ = wait
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(120));
        });
        let gate = first.gate.clone();
        let binding = std::thread::spawn(move || {
            let _ = gate.bind_outgoing(2, chord_link::account_crypto::wire::Id::from([1; 16]));
        });
        heard
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap();
        let gate = first.gate.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(gate.view());
        });
        let free = rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok();
        let _ = go.send(());
        binding.join().unwrap();
        assert!(free, "the app lock was held while the keychain was read");
    }
    #[test]
    fn history_worker_only_reads_the_outgoing_key() {
        let first = opened();
        let cache = first.gate.history(1).unwrap();
        assert!(cache.read("m".into(), "s".into()).is_none());
        assert!(first
            .platform
            .keychain()
            .unwrap()
            .get(crate::outgoing::KEY)
            .unwrap()
            .is_none());
        let words = r#"{"version":1,"boxes":[]}"#;
        first.gate.keep_outbox(1, words).unwrap();
        let key = first
            .platform
            .keychain()
            .unwrap()
            .get(crate::outgoing::KEY)
            .unwrap()
            .unwrap();
        cache.save(
            "m".into(),
            "s".into(),
            serde_json::json!({"items":[],"cut":false}),
        );
        assert!(cache.read("m".into(), "s".into()).is_some());
        assert_eq!(first.gate.outbox(1).unwrap().as_deref(), Some(words));
        assert_eq!(
            first
                .platform
                .keychain()
                .unwrap()
                .get(crate::outgoing::KEY)
                .unwrap()
                .unwrap(),
            key
        );
    }
}
