//! Which client of a daemon a request came from.
//!
//! Several Chord apps, each on a computer of its own, may be connected to
//! one machine's daemon at once. The hub knows each by what its hello said,
//! and runs each request with that client as the caller. What a request
//! does in the core is said to every client as events; those that report
//! an action of the user's, a message, an answer, a stop, carry the caller
//! as `by`, so a window can say an action came from another computer.
//!
//! The caller holds for the request's own call on the thread it runs on.
//! What a hello says of a client is the client's own word. For one that came
//! over the account's relay, [`device`] is the device its connection was
//! accepted for, which the relay's handshake proved.
//!
//! The desktop's own core, which has one window, runs with none, and its
//! events carry no `by`.

use std::cell::RefCell;

use serde::{Deserialize, Serialize};

use crate::account_crypto::wire::{Id, Platform};

/// The peer authenticated by the relay host and its listed platform.
/// A missing platform still identifies a relay connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayDevice {
    pub id: Id,
    pub platform: Option<Platform>,
}

impl RelayDevice {
    pub(crate) fn is_phone(self) -> bool {
        matches!(self.platform, Some(Platform::Android | Platform::Ios))
    }

    pub(crate) fn is_computer(self) -> bool {
        matches!(
            self.platform,
            Some(Platform::Linux | Platform::Macos | Platform::Windows)
        )
    }
}

pub(crate) fn phone() -> bool {
    DEVICE.with(|device| device.borrow().is_some_and(RelayDevice::is_phone))
}

/// Local callers have no relay device. Only listed computers may call
/// this method over the relay.
pub fn computer_only(method: &str) -> Result<(), String> {
    if DEVICE.with(|device| device.borrow().is_none_or(RelayDevice::is_computer)) {
        return Ok(());
    }
    Err(format!(
        "Only a computer on your account can call {method}."
    ))
}

/// A client of the daemon as its hello named it: an id it keeps across its
/// runs, and the name of the computer it runs on. Both are empty for a
/// client whose hello named neither.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct By {
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub label: String,
}

impl By {
    /// Who a hello's `client` and `label` say the client is, each empty
    /// where it is missing.
    pub fn from_hello(params: &serde_json::Value) -> By {
        let field = |name: &str| {
            params
                .get(name)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        By {
            client: field("client"),
            label: field("label"),
        }
    }
}

thread_local! {
    static CONNECTION: std::cell::Cell<Option<crate::hub::ClientId>> = const { std::cell::Cell::new(None) };
    static CALLER: RefCell<Option<By>> = const { RefCell::new(None) };
    static DEVICE: RefCell<Option<RelayDevice>> = const { RefCell::new(None) };
}

/// The socket that made the request, even when two hellos give the same id.
pub(crate) fn connection() -> Option<crate::hub::ClientId> {
    CONNECTION.get()
}

pub(crate) fn connected<R>(id: crate::hub::ClientId, call: impl FnOnce() -> R) -> R {
    struct Restore(Option<crate::hub::ClientId>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CONNECTION.set(self.0);
        }
    }
    let _restore = Restore(CONNECTION.replace(Some(id)));
    call()
}

/// Runs `call` with `by` as the caller on this thread, and puts back the
/// caller there was once it returns.
pub fn acting<R>(by: Option<By>, call: impl FnOnce() -> R) -> R {
    struct Restore(Option<By>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            CALLER.with(|caller| *caller.borrow_mut() = before);
        }
    }
    let before = CALLER.with(|caller| caller.replace(by));
    let _restore = Restore(before);
    call()
}

/// The client whose request runs on this thread, if one does.
pub fn current() -> Option<By> {
    CALLER.with(|caller| caller.borrow().clone())
}

/// Whether `device` may call `method` here. A phone, and a device not
/// listed as a computer, has [`PHONE_METHODS`](chord_link::protocol::PHONE_METHODS)
/// and no others, whatever its app sends.
pub(crate) fn may_call(device: Option<RelayDevice>, method: &str) -> bool {
    device.is_none_or(RelayDevice::is_computer) || crate::protocol::PHONE_METHODS.contains(&method)
}

/// Runs `call` as asked by the account's device `device`, or by a client
/// that did not come by the account where there is none.
pub fn from_device<R>(device: Option<RelayDevice>, call: impl FnOnce() -> R) -> R {
    struct Restore(Option<RelayDevice>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            DEVICE.with(|device| *device.borrow_mut() = before);
        }
    }
    let _restore = Restore(DEVICE.with(|now| now.replace(device)));
    call()
}

/// The device of the account whose own connection the request running on
/// this thread came over.
pub fn device() -> Option<String> {
    DEVICE.with(|device| device.borrow().map(|peer| peer.id.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn studio() -> By {
        By {
            client: "c-1".into(),
            label: "studio".into(),
        }
    }

    #[test]
    fn the_caller_holds_for_the_call_and_is_put_back_after() {
        assert_eq!(current(), None);
        let inside = acting(Some(studio()), || {
            let nested = acting(None, current);
            (current(), nested)
        });
        assert_eq!(inside, (Some(studio()), None));
        assert_eq!(current(), None);
    }

    #[test]
    fn the_caller_is_put_back_when_the_call_panics() {
        let caught = std::panic::catch_unwind(|| acting(Some(studio()), || panic!("boom")));
        assert!(caught.is_err());
        assert_eq!(current(), None);
    }

    #[test]
    fn another_thread_has_no_caller() {
        acting(Some(studio()), || {
            let there = std::thread::spawn(current).join().unwrap();
            assert_eq!(there, None);
        });
    }
}
