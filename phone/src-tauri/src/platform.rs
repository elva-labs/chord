//! What the phone's operating system provides the app.
//!
//! The keystore that wraps the device's keys and the trust store TLS is
//! checked against, whether the phone is locked and has a screen lock at
//! all, the prompt that asks the person at it to prove who they are, the
//! shield that keeps the app's screen out of the recent apps, and the
//! network the phone is on. On Android each is the platform's own: the
//! Keystore, the system's certificate verifier, the keyguard, the biometric
//! prompt, the window's secure flag and the connectivity manager. The app
//! reaches all of them through [`Platform`], so its logic runs in the tests
//! against [`StandIn`].
//!
//! Keys pass through here only on their way into or out of the keystore,
//! held in [`Zeroizing`] buffers. Nothing here answers the page.

use std::fmt;
use std::sync::Arc;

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
    /// They put the prompt away, or the system did.
    Cancelled,
}

/// The network the phone is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Offline,
    /// Online, and whether the network charges by the byte.
    Online {
        metered: bool,
    },
}

/// Something the platform says changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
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
    /// Opens the keystore and the trust store. Nothing that needs either
    /// is called before this has answered `Ok`.
    fn open(&self) -> Result<(), PlatformError>;
    /// Wraps a device key with the keystore's key.
    fn wrap(&self, key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError>;
    /// The device key inside a wrapped one.
    fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError>;
    fn lock(&self) -> Lock;
    /// Whether the phone has a screen lock.
    fn secured(&self) -> bool;
    /// Whether the phone is locked and has a screen lock, asked together.
    fn standing(&self) -> Standing {
        Standing {
            lock: self.lock(),
            secured: self.secured(),
        }
    }
    /// Hides the app's screen from the recent apps and from screenshots,
    /// or shows it again.
    fn shield(&self, on: bool);
    /// Opens the system's settings where a screen lock is set.
    fn open_lock_settings(&self) -> Result<(), PlatformError>;
    /// Asks the person at the phone to prove who they are, with their
    /// fingerprint, face or the phone's code, saying `reason` as why.
    fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError>;
    fn network(&self) -> Network;
    /// Calls `heard` with each change from now on, on a thread of the
    /// platform's, or fails when the platform cannot report them. The
    /// platform reports to one follower, the app's lock, and a second takes
    /// its place: whatever else needs a change hears it from the lock.
    fn follow(&self, heard: Heard) -> Result<(), PlatformError>;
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
}

#[cfg(any(test, feature = "test-support"))]
pub use stand_in::StandIn;

#[cfg(any(test, feature = "test-support"))]
mod stand_in {
    use std::collections::HashMap;
    use std::sync::{Mutex, PoisonError};

    use super::*;

    /// A platform the tests set: whether its stores open, its lock, its
    /// screen lock, network and the prompt's next answers, and a keystore
    /// in memory. It keeps whether the app's screen is shielded. A wrapped
    /// key is a handle to the key it keeps, so a key wrapped by one
    /// stand-in is gone to another.
    pub struct StandIn {
        state: Mutex<State>,
    }

    struct State {
        opens: Result<(), PlatformError>,
        follows: Result<(), PlatformError>,
        lock: Lock,
        secured: bool,
        shielded: bool,
        settings_opened: u32,
        network: Network,
        answers: Vec<Result<Prompted, PlatformError>>,
        reasons: Vec<String>,
        keys: HashMap<Vec<u8>, Zeroizing<Vec<u8>>>,
        next: u64,
        heard: Vec<Heard>,
    }

    impl Default for StandIn {
        fn default() -> Self {
            Self {
                state: Mutex::new(State {
                    opens: Ok(()),
                    follows: Ok(()),
                    lock: Lock::Unlocked,
                    secured: true,
                    shielded: false,
                    settings_opened: 0,
                    network: Network::Online { metered: false },
                    answers: Vec::new(),
                    reasons: Vec::new(),
                    keys: HashMap::new(),
                    next: 0,
                    heard: Vec::new(),
                }),
            }
        }
    }

    impl StandIn {
        fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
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

        fn lock(&self) -> Lock {
            self.state().lock
        }

        fn secured(&self) -> bool {
            self.state().secured
        }

        fn shield(&self, on: bool) {
            self.state().shielded = on;
        }

        fn open_lock_settings(&self) -> Result<(), PlatformError> {
            self.state().settings_opened += 1;
            Ok(())
        }

        fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError> {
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
