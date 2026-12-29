//! What the phone's operating system provides the app.
//!
//! The keystore that wraps the device's keys and keeps the account's
//! record, the trust store TLS is checked against, whether the phone is
//! locked and has a screen lock at all, the prompt that asks the person at
//! it to prove who they are, the shield that keeps the app's screen out of
//! the recent apps, the network the phone is on, the phone's name, and the
//! camera that scans a pairing code. On Android each is the platform's own:
//! the Keystore, the system's certificate verifier, the keyguard, the
//! biometric prompt, the window's secure flag, the connectivity manager,
//! the device name in the settings and the barcode scanner. On an iPhone
//! they are the keychain, the system's trust evaluation, protected data and
//! the scene's life, the prompt for Face ID or the passcode, a cover over
//! the page and the network path monitor. The app reaches all of them
//! through [`Platform`], so its logic runs in the tests against [`StandIn`].
//!
//! Keys pass through here only on their way into or out of the keystore,
//! and a scanned code only on its way to the pairing, each held in
//! [`Zeroizing`] buffers. Nothing here answers the page.

use std::fmt;
use std::sync::Arc;

use chord_link::account_store::Keychain;
use zeroize::Zeroizing;

/// A device key wrapped by a key the platform's keystore holds and never
/// lets out. It can be stored anywhere, and is useless off this phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrapped(pub Vec<u8>);

/// Whether the phone is locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    Locked,
    Unlocked,
}

/// Whether the phone is locked and has a screen lock, as it said at one
/// moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub lock: Lock,
    pub secured: bool,
}

/// How the person at the phone answered the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompted {
    /// They proved who they are.
    Passed,
    /// They tried and the platform did not take it, as often as it allows.
    Failed,
    /// They put the prompt away.
    Cancelled,
    /// The system put it away, or never showed it, as when the app is not
    /// on the screen.
    Interrupted,
}

/// The network the phone is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Offline,
    /// Online, and whether the network charges by the byte.
    Online {
        metered: bool,
        identity: u64,
    },
}

/// Whether the phone can scan a code with its camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camera {
    Ready,
    /// The phone has no camera.
    Missing,
    /// The phone has no Google services, which the scanner needs.
    NoServices,
}

/// How a scan ended.
#[derive(PartialEq, Eq)]
pub enum Scanned {
    /// What the code the camera saw holds.
    Read(Zeroizing<String>),
    /// The scan was put away before the camera saw a code.
    Cancelled,
}

impl fmt::Debug for Scanned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Scanned::Read(_) => f.write_str("Read(..)"),
            Scanned::Cancelled => f.write_str("Cancelled"),
        }
    }
}

/// Something the platform says changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Foreground(bool),
    Lock(Lock),
    /// Whether the phone has a screen lock, a PIN, pattern or password.
    Secured(bool),
    Network(Network),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    /// This phone, or this build, does not provide it.
    Unavailable,
    /// The keystore no longer holds the key a wrapped key needs, as after
    /// the phone's lock screen was removed or its biometrics changed.
    KeyGone,
    /// The platform refused, in its own words, which never hold a key.
    Refused(String),
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlatformError::Unavailable => f.write_str("this phone or build does not provide it"),
            PlatformError::KeyGone => f.write_str("the keystore no longer holds the key"),
            PlatformError::Refused(why) => f.write_str(why),
        }
    }
}

/// Called with each change the platform reports.
pub type Heard = Arc<dyn Fn(Change) + Send + Sync>;

/// What the phone's operating system provides. A call that waits on the
/// person at the phone, as [`Platform::prompt`] does, blocks the thread it
/// is called on, so none is made on the main thread.
pub trait Platform: Send + Sync {
    fn open(&self) -> Result<(), PlatformError>;
    /// App-private storage excluded from backup and device transfer.
    fn no_backup_folder(&self) -> Result<std::path::PathBuf, PlatformError> {
        Err(PlatformError::Unavailable)
    }
    /// Wraps a device key with the keystore's key.
    fn wrap(&self, key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError>;
    /// The device key inside a wrapped one.
    fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError>;
    fn lock(&self) -> Lock;
    /// Whether the phone has a screen lock.
    fn secured(&self) -> bool;
    /// Whether a platform query certainly established the screen lock state.
    fn known_secured(&self) -> Option<bool> {
        Some(self.secured())
    }
    /// Whether the phone is locked and has a screen lock, asked together. A
    /// phone that does not say whether it has one reads as locked.
    fn standing(&self) -> Standing {
        let secured = self.known_secured();
        Standing {
            lock: secured.map_or(Lock::Locked, |_| self.lock()),
            secured: secured.unwrap_or(true),
        }
    }
    /// Whether the phone was reported locked, or without a screen lock, and
    /// whoever follows has yet to hear of it. It asks the phone nothing and
    /// waits on no lock, so it may be called on any thread.
    fn lock_unheard(&self) -> bool {
        false
    }
    /// Hides the app's screen from the recent apps and from screenshots,
    /// or shows it again. An iPhone hides it from the app switcher at all
    /// times and from screenshots never.
    fn shield(&self, on: bool);
    /// Opens the system's settings where a screen lock is set.
    fn open_lock_settings(&self) -> Result<(), PlatformError>;
    /// Waits until the prompt can be shown, and says whether it had to.
    fn wait_to_prompt(&self) -> Result<bool, PlatformError> {
        Ok(false)
    }
    /// Asks the person at the phone to prove who they are, with their
    /// fingerprint, face or the phone's code, saying `reason` as why.
    fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError>;
    fn network(&self) -> Network;
    /// Calls `heard` with each change from now on, on a thread of the
    /// platform's, or fails when the platform cannot report them. The
    /// platform reports to one follower, the app's lock, and a second takes
    /// its place: whatever else needs a change hears it from the lock.
    fn follow(&self, heard: Heard) -> Result<(), PlatformError>;
    /// The keychain the account's record is kept in, sealed by the
    /// keystore. Only once [`Platform::open`] has answered `Ok`.
    fn keychain(&self) -> Result<Arc<dyn Keychain>, PlatformError>;
    /// The phone's name, as the person at it set it, or else its model.
    fn name(&self) -> String;
    /// Whether the phone can scan a code.
    fn camera(&self) -> Camera;
    /// Asks for the camera when the app may not use it yet, and answers
    /// whether it may. It blocks while the system asks the person at the
    /// phone, so it is not called on the main thread.
    fn allow_camera(&self) -> Result<bool, PlatformError>;
    /// Shows the camera behind the page, which draws its frame over it,
    /// until it sees a code or [`Platform::cancel_scan`] puts it away. It
    /// blocks until then, so it is not called on the main thread.
    fn scan(&self) -> Result<Scanned, PlatformError>;
    /// Puts the camera away, ending a scan under way as cancelled. A cancel
    /// that comes before the camera is up may be lost.
    fn cancel_scan(&self);
    /// Waits until pending native setup cannot bind, then dismantles again.
    fn settle_scan(&self) -> Result<(), PlatformError> {
        Ok(())
    }
}

/// A platform that provides nothing. It says the phone is locked and
/// offline, so nothing that needs either goes ahead.
pub struct Unprovided;

impl Platform for Unprovided {
    fn open(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn wrap(&self, _key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn unwrap(&self, _wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn lock(&self) -> Lock {
        Lock::Locked
    }

    fn secured(&self) -> bool {
        false
    }

    fn shield(&self, _on: bool) {}

    fn open_lock_settings(&self) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn prompt(&self, _reason: &str) -> Result<Prompted, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn network(&self) -> Network {
        Network::Offline
    }

    fn follow(&self, _heard: Heard) -> Result<(), PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn keychain(&self) -> Result<Arc<dyn Keychain>, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn name(&self) -> String {
        "Phone".to_string()
    }

    fn camera(&self) -> Camera {
        Camera::Missing
    }

    fn allow_camera(&self) -> Result<bool, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn scan(&self) -> Result<Scanned, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn cancel_scan(&self) {}
}

#[cfg(any(test, feature = "test-support"))]
pub use stand_in::StandIn;

#[cfg(any(test, feature = "test-support"))]
mod stand_in {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex, PoisonError};

    use chord_link::account_store::keychain::MemoryKeychain;

    use super::*;

    /// A platform the tests set: whether its stores open, its lock, its
    /// screen lock, network, camera and the prompt's and the scan's next
    /// answers, and a keystore and a keychain in memory. It keeps whether
    /// the app's screen is shielded. A wrapped key is a handle to the key
    /// it keeps, so a key wrapped by one stand-in is gone to another. A scan
    /// with no answer waiting blocks until one is given or it is cancelled.
    /// The camera is allowed at once unless the tests hold its prompt, and
    /// is up at once unless they have it bind late, when a cancel before
    /// [`StandIn::bind`] is lost.
    pub struct StandIn {
        state: Mutex<State>,
        scanned: Condvar,
        keychain: MemoryKeychain,
        folder: chord_link::scratch::Scratch,
        unheard: AtomicBool,
    }

    struct State {
        opens: Result<(), PlatformError>,
        follows: Result<(), PlatformError>,
        lock: Lock,
        secured: bool,
        security_known: bool,
        shielded: bool,
        settings_opened: u32,
        network: Network,
        answers: Vec<Result<Prompted, PlatformError>>,
        reasons: Vec<String>,
        keys: HashMap<Vec<u8>, Zeroizing<Vec<u8>>>,
        next: u64,
        heard: Vec<Heard>,
        while_asked: Option<Box<dyn FnOnce() + Send>>,
        before_unheard: Option<Box<dyn FnOnce() + Send>>,
        away: Option<Box<dyn FnOnce() + Send>>,
        prompting: Option<Box<dyn FnOnce() + Send>>,
        camera: Camera,
        scans: Vec<Result<Scanned, PlatformError>>,
        scanning: u32,
        scans_started: u32,
        scans_cancelled: u32,
        holds_prompt: bool,
        allows: Vec<Result<bool, PlatformError>>,
        asking: u32,
        rejects_early: bool,
        settling: bool,
        settlement_fails: bool,
        settlement_held: bool,
        settlements: u32,
        binds_late: bool,
        bound: bool,
    }

    impl Default for StandIn {
        fn default() -> Self {
            Self {
                state: Mutex::new(State {
                    opens: Ok(()),
                    follows: Ok(()),
                    lock: Lock::Unlocked,
                    secured: true,
                    security_known: true,
                    shielded: false,
                    settings_opened: 0,
                    network: Network::Online {
                        metered: false,
                        identity: 0,
                    },
                    answers: Vec::new(),
                    reasons: Vec::new(),
                    keys: HashMap::new(),
                    next: 0,
                    heard: Vec::new(),
                    while_asked: None,
                    before_unheard: None,
                    away: None,
                    prompting: None,
                    camera: Camera::Ready,
                    scans: Vec::new(),
                    scanning: 0,
                    scans_started: 0,
                    scans_cancelled: 0,
                    holds_prompt: false,
                    allows: Vec::new(),
                    asking: 0,
                    rejects_early: false,
                    settling: false,
                    settlement_fails: false,
                    settlement_held: false,
                    settlements: 0,
                    binds_late: false,
                    bound: true,
                }),
                scanned: Condvar::new(),
                keychain: MemoryKeychain::default(),
                folder: chord_link::scratch::Scratch::new("phone-no-backup"),
                unheard: AtomicBool::new(false),
            }
        }
    }

    impl StandIn {
        fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        /// Makes a security query answer unknown without reporting lock removal.
        pub fn security_known(&self, known: bool) {
            self.state().security_known = known;
        }

        /// Locks or unlocks the phone, and tells whoever follows.
        pub fn set_lock(&self, lock: Lock) {
            let heard = {
                let mut state = self.state();
                state.lock = lock;
                state.heard.clone()
            };
            heard.iter().for_each(|heard| heard(Change::Lock(lock)));
        }

        /// What opening the stores answers from now on.
        pub fn set_opens(&self, opens: Result<(), PlatformError>) {
            self.state().opens = opens;
        }

        /// What following the platform's changes answers from now on.
        pub fn set_follows(&self, follows: Result<(), PlatformError>) {
            self.state().follows = follows;
        }

        /// Locks or unlocks the phone and tells no one, as when the
        /// platform's word of it is lost.
        pub fn set_lock_unheard(&self, lock: Lock) {
            self.state().lock = lock;
        }

        /// The phone was reported locked and whoever follows has yet to hear
        /// of it, until [`StandIn::hear_lock`].
        pub fn report_lock(&self) {
            self.unheard.store(true, Ordering::SeqCst);
        }

        /// Tells whoever follows of the lock reported before.
        pub fn hear_lock(&self) {
            self.set_lock(Lock::Locked);
            self.unheard.store(false, Ordering::SeqCst);
        }

        /// Runs `then` once, as soon as the phone has next answered whether
        /// it is locked, before whoever asked has the answer.
        pub fn after_next_lock_answer(&self, then: impl FnOnce() + Send + 'static) {
            self.state().while_asked = Some(Box::new(then));
        }

        /// Runs `then` once, as a prompt after the first waits for the app
        /// to be back on the screen.
        pub fn before_second_prompt(&self, then: impl FnOnce() + Send + 'static) {
            self.state().away = Some(Box::new(then));
        }

        /// Runs `then` once, while the next prompt is up.
        pub fn during_next_prompt(&self, then: impl FnOnce() + Send + 'static) {
            self.state().prompting = Some(Box::new(then));
        }

        /// Runs `then` once, just before the next answer to whether a lock
        /// is unheard.
        pub fn before_next_unheard_answer(&self, then: impl FnOnce() + Send + 'static) {
            self.state().before_unheard = Some(Box::new(then));
        }

        /// Sets or removes the phone's screen lock, and tells whoever
        /// follows.
        pub fn set_secured(&self, secured: bool) {
            let heard = {
                let mut state = self.state();
                state.secured = secured;
                state.heard.clone()
            };
            heard
                .iter()
                .for_each(|heard| heard(Change::Secured(secured)));
        }

        /// Sets or removes the phone's screen lock and tells no one, as
        /// before the platform's word of it arrives.
        pub fn set_secured_unheard(&self, secured: bool) {
            self.state().secured = secured;
        }

        /// Whether the app's screen is shielded now.
        pub fn shielded(&self) -> bool {
            self.state().shielded
        }

        /// How often the screen lock's settings were opened.
        pub fn settings_opened(&self) -> u32 {
            self.state().settings_opened
        }

        /// Moves the phone to another network, and tells whoever follows.
        pub fn set_network(&self, network: Network) {
            let heard = {
                let mut state = self.state();
                state.network = network;
                state.heard.clone()
            };
            heard
                .iter()
                .for_each(|heard| heard(Change::Network(network)));
        }

        /// The answer the next prompt gets. Prompts with none waiting are
        /// cancelled.
        pub fn answer(&self, answer: Result<Prompted, PlatformError>) {
            self.state().answers.push(answer);
        }

        /// The reasons the prompts were asked with, in order.
        pub fn reasons(&self) -> Vec<String> {
            self.state().reasons.clone()
        }

        /// Forgets every key the keystore holds, as Android does when the
        /// phone's lock screen is removed.
        pub fn forget_keys(&self) {
            self.state().keys.clear();
        }

        /// The keychain the account's record is kept in.
        pub fn kept(&self) -> MemoryKeychain {
            self.keychain.clone()
        }

        /// Whether the phone can scan from now on.
        pub fn set_camera(&self, camera: Camera) {
            self.state().camera = camera;
        }

        /// The answer the next scan gets, or the one waiting now.
        pub fn scan_answer(&self, answer: Result<Scanned, PlatformError>) {
            self.state().scans.push(answer);
            self.scanned.notify_all();
        }

        /// How many scans are waiting for a code now.
        pub fn scanning(&self) -> u32 {
            self.state().scanning
        }

        /// How often the camera was put away.
        pub fn scans_cancelled(&self) -> u32 {
            self.state().scans_cancelled
        }

        /// How many scans showed the camera.
        pub fn scans_started(&self) -> u32 {
            self.state().scans_started
        }

        /// The camera's prompt waits for [`StandIn::allow`] from now on.
        pub fn hold_prompt(&self) {
            self.state().holds_prompt = true;
        }

        /// The person's answer to the camera's prompt.
        pub fn allow(&self, answer: Result<bool, PlatformError>) {
            self.state().allows.push(answer);
            self.scanned.notify_all();
        }

        /// How many prompts for the camera wait for an answer now.
        pub fn asking(&self) -> u32 {
            self.state().asking
        }

        /// Each scan from now on has its camera up only at
        /// [`StandIn::bind`], and loses a cancel before.
        pub fn reject_before_binding(&self) {
            let mut state = self.state();
            state.binds_late = true;
            state.rejects_early = true;
        }

        pub fn settlements(&self) -> u32 {
            self.state().settlements
        }

        pub fn fail_settlement(&self, fails: bool) {
            self.state().settlement_fails = fails;
        }

        /// Each settlement from now on waits for its answer until this is
        /// called with false. A held one that fails was failing when it began.
        pub fn hold_settlement(&self, held: bool) {
            self.state().settlement_held = held;
            self.scanned.notify_all();
        }

        pub fn settling(&self) -> bool {
            self.state().settling
        }

        pub fn bind_late(&self) {
            self.state().binds_late = true;
        }

        /// The camera of the scan under way is up.
        pub fn bind(&self) {
            self.state().bound = true;
            self.scanned.notify_all();
        }
    }

    impl Platform for StandIn {
        fn open(&self) -> Result<(), PlatformError> {
            self.state().opens.clone()
        }

        fn wrap(&self, key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError> {
            let mut state = self.state();
            state.next += 1;
            let handle = state.next.to_be_bytes().to_vec();
            state.keys.insert(handle.clone(), key.clone());
            Ok(Wrapped(handle))
        }

        fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
            self.state()
                .keys
                .get(&wrapped.0)
                .cloned()
                .ok_or(PlatformError::KeyGone)
        }

        fn no_backup_folder(&self) -> Result<std::path::PathBuf, PlatformError> {
            Ok(self.folder.path().to_path_buf())
        }

        fn lock(&self) -> Lock {
            let (lock, then) = {
                let mut state = self.state();
                (state.lock, state.while_asked.take())
            };
            if let Some(then) = then {
                then();
            }
            lock
        }

        fn lock_unheard(&self) -> bool {
            let then = self.state().before_unheard.take();
            if let Some(then) = then {
                then();
            }
            self.unheard.load(Ordering::SeqCst)
        }

        fn secured(&self) -> bool {
            self.state().secured
        }

        fn known_secured(&self) -> Option<bool> {
            let state = self.state();
            state.security_known.then_some(state.secured)
        }

        fn shield(&self, on: bool) {
            self.state().shielded = on;
        }

        fn open_lock_settings(&self) -> Result<(), PlatformError> {
            self.state().settings_opened += 1;
            Ok(())
        }

        fn wait_to_prompt(&self) -> Result<bool, PlatformError> {
            let then = {
                let mut state = self.state();
                if state.reasons.is_empty() {
                    None
                } else {
                    state.away.take()
                }
            };
            let waited = then.is_some();
            if let Some(then) = then {
                then();
            }
            Ok(waited)
        }

        fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError> {
            let then = self.state().prompting.take();
            if let Some(then) = then {
                then();
            }
            let mut state = self.state();
            state.reasons.push(reason.to_string());
            if state.answers.is_empty() {
                Ok(Prompted::Cancelled)
            } else {
                state.answers.remove(0)
            }
        }

        fn network(&self) -> Network {
            self.state().network
        }

        fn follow(&self, heard: Heard) -> Result<(), PlatformError> {
            let mut state = self.state();
            state.follows.clone()?;
            state.heard.push(heard);
            Ok(())
        }

        fn keychain(&self) -> Result<Arc<dyn Keychain>, PlatformError> {
            self.state().opens.clone()?;
            Ok(Arc::new(self.keychain.clone()))
        }

        fn name(&self) -> String {
            "Pixel 9".to_string()
        }

        fn camera(&self) -> Camera {
            self.state().camera
        }

        fn allow_camera(&self) -> Result<bool, PlatformError> {
            let mut state = self.state();
            if !state.holds_prompt && state.allows.is_empty() {
                return Ok(true);
            }
            state.asking += 1;
            while state.allows.is_empty() {
                state = self
                    .scanned
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            state.asking -= 1;
            state.allows.remove(0)
        }

        fn scan(&self) -> Result<Scanned, PlatformError> {
            let mut state = self.state();
            let cancelled = state.scans_cancelled;
            state.bound = !state.binds_late;
            state.scanning += 1;
            state.scans_started += 1;
            loop {
                if !state.scans.is_empty() {
                    state.scanning -= 1;
                    return state.scans.remove(0);
                }
                if state.scans_cancelled != cancelled {
                    state.scanning -= 1;
                    return Ok(Scanned::Cancelled);
                }
                state = self
                    .scanned
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }

        fn settle_scan(&self) -> Result<(), PlatformError> {
            let mut state = self.state();
            state.settlements += 1;
            if state.settlement_fails {
                state.settling = true;
                while state.settlement_held {
                    state = self
                        .scanned
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                state.settling = false;
                return Err(PlatformError::Unavailable);
            }
            if state.rejects_early {
                state.settling = true;
                while !state.bound {
                    state = self
                        .scanned
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                state.bound = false;
            }
            Ok(())
        }

        fn cancel_scan(&self) {
            let mut state = self.state();
            if state.scanning > 0 && !state.bound && !state.rejects_early {
                return;
            }
            state.scans_cancelled += 1;
            self.scanned.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn key(bytes: &[u8]) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(bytes.to_vec())
    }

    #[test]
    fn a_wrapped_key_unwraps_on_the_platform_that_wrapped_it() {
        let platform = StandIn::default();
        let wrapped = platform.wrap(&key(b"device key")).unwrap();
        assert_ne!(wrapped.0, b"device key".to_vec());
        assert_eq!(*platform.unwrap(&wrapped).unwrap(), b"device key".to_vec());
        assert_eq!(
            StandIn::default().unwrap(&wrapped),
            Err(PlatformError::KeyGone)
        );
    }

    #[test]
    fn a_key_the_keystore_forgot_is_gone() {
        let platform = StandIn::default();
        let wrapped = platform.wrap(&key(b"device key")).unwrap();
        platform.forget_keys();
        assert_eq!(platform.unwrap(&wrapped), Err(PlatformError::KeyGone));
    }

    #[test]
    fn the_prompt_takes_the_answers_in_order_and_then_is_cancelled() {
        let platform = StandIn::default();
        platform.answer(Ok(Prompted::Failed));
        platform.answer(Ok(Prompted::Passed));
        assert_eq!(platform.prompt("Unlock Chord"), Ok(Prompted::Failed));
        assert_eq!(platform.prompt("Unlock Chord"), Ok(Prompted::Passed));
        assert_eq!(platform.prompt("Unlock Chord"), Ok(Prompted::Cancelled));
        assert_eq!(platform.reasons(), vec!["Unlock Chord"; 3]);
    }

    #[test]
    fn whoever_follows_hears_the_lock_and_the_network_change() {
        let platform = StandIn::default();
        let changes = Arc::new(Mutex::new(Vec::new()));
        let kept = changes.clone();
        platform
            .follow(Arc::new(move |change| kept.lock().unwrap().push(change)))
            .unwrap();

        platform.set_lock(Lock::Locked);
        platform.set_secured(false);
        platform.set_network(Network::Offline);
        assert_eq!(platform.lock(), Lock::Locked);
        assert!(!platform.secured());
        assert_eq!(platform.network(), Network::Offline);
        assert_eq!(
            *changes.lock().unwrap(),
            vec![
                Change::Lock(Lock::Locked),
                Change::Secured(false),
                Change::Network(Network::Offline)
            ]
        );
    }

    #[test]
    fn a_platform_that_provides_nothing_lets_nothing_go_ahead() {
        let platform = Unprovided;
        assert_eq!(platform.open(), Err(PlatformError::Unavailable));
        assert!(!platform.secured());
        assert_eq!(
            platform.open_lock_settings(),
            Err(PlatformError::Unavailable)
        );
        assert_eq!(
            platform.wrap(&key(b"device key")),
            Err(PlatformError::Unavailable)
        );
        assert_eq!(
            platform.unwrap(&Wrapped(vec![1])),
            Err(PlatformError::Unavailable)
        );
        assert_eq!(
            platform.prompt("Unlock Chord"),
            Err(PlatformError::Unavailable)
        );
        assert_eq!(platform.lock(), Lock::Locked);
        assert_eq!(platform.network(), Network::Offline);
        assert_eq!(
            platform.follow(Arc::new(|_| {})),
            Err(PlatformError::Unavailable)
        );
    }
}
