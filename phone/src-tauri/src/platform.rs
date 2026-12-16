//! What the phone's operating system provides the app.
//!
//! The keystore that wraps the device's keys, whether the phone is locked,
//! the prompt that asks the person at it to prove who they are, and the
//! network the phone is on. On Android each is the platform's own: the
//! Keystore, the keyguard, the biometric prompt and the connectivity
//! manager. The app reaches all of them through [`Platform`], so its logic
//! runs in the tests against [`StandIn`].
//!
//! Keys pass through here only on their way into or out of the keystore,
//! held in [`Zeroizing`] buffers. Nothing here answers the page.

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

/// Called with each change the platform reports.
pub type Heard = Arc<dyn Fn(Change) + Send + Sync>;

/// What the phone's operating system provides. A call that waits on the
/// person at the phone, as [`Platform::prompt`] does, blocks the thread it
/// is called on, so none is made on the main thread.
pub trait Platform: Send + Sync {
    /// Wraps a device key with the keystore's key.
    fn wrap(&self, key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError>;
    /// The device key inside a wrapped one.
    fn unwrap(&self, wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError>;
    fn lock(&self) -> Lock;
    /// Asks the person at the phone to prove who they are, with their
    /// fingerprint, face or the phone's code, saying `reason` as why.
    fn prompt(&self, reason: &str) -> Result<Prompted, PlatformError>;
    fn network(&self) -> Network;
    /// Calls `heard` with each change from now on, on a thread of the
    /// platform's.
    fn follow(&self, heard: Heard);
}

/// A platform that provides nothing: a phone build before Android's own
/// is wired in. It says the phone is locked and offline, so nothing that
/// needs either goes ahead.
pub struct Unprovided;

impl Platform for Unprovided {
    fn wrap(&self, _key: &Zeroizing<Vec<u8>>) -> Result<Wrapped, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn unwrap(&self, _wrapped: &Wrapped) -> Result<Zeroizing<Vec<u8>>, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn lock(&self) -> Lock {
        Lock::Locked
    }

    fn prompt(&self, _reason: &str) -> Result<Prompted, PlatformError> {
        Err(PlatformError::Unavailable)
    }

    fn network(&self) -> Network {
        Network::Offline
    }

    fn follow(&self, _heard: Heard) {}
}

#[cfg(any(test, feature = "test-support"))]
pub use stand_in::StandIn;

#[cfg(any(test, feature = "test-support"))]
mod stand_in {
    use std::collections::HashMap;
    use std::sync::{Mutex, PoisonError};

    use super::*;

    /// A platform the tests set: its lock, network and the prompt's next
    /// answers, and a keystore in memory. A wrapped key is a handle to the
    /// key it keeps, so a key wrapped by one stand-in is gone to another.
    pub struct StandIn {
        state: Mutex<State>,
    }

    struct State {
        lock: Lock,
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
                    lock: Lock::Unlocked,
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

        fn follow(&self, heard: Heard) {
            self.state().heard.push(heard);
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
        platform.follow(Arc::new(move |change| kept.lock().unwrap().push(change)));

        platform.set_lock(Lock::Locked);
        platform.set_network(Network::Offline);
        assert_eq!(platform.lock(), Lock::Locked);
        assert_eq!(platform.network(), Network::Offline);
        assert_eq!(
            *changes.lock().unwrap(),
            vec![
                Change::Lock(Lock::Locked),
                Change::Network(Network::Offline)
            ]
        );
    }

    #[test]
    fn a_platform_that_provides_nothing_lets_nothing_go_ahead() {
        let platform = Unprovided;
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
    }
}
