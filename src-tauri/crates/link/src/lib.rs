//! Chord link.
//!
//! What any of the account's devices needs to be one: the account's
//! cryptography, its keys kept in the platform's keychain, signing in and
//! the devices it holds, the relay that carries a session between two of
//! its machines and the client that opens one, the messages of the protocol
//! a window speaks to a core over it, and the connection that speaks them
//! and picks up where it was after a drop. It holds nothing of the
//! desktop, no terminals, git, file watching or databases, so that a phone
//! can build on it alone.
//!
//! Nothing here initialises the platform at load. On Android the keychain
//! and the trust store each need the app to have given them its context
//! first.

#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_api;
pub mod account_crypto;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_devices;
pub mod account_hints;
pub mod account_inbox;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_join;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_keys;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_mail;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_phone;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_records;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_removals;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod account_signin;
pub mod account_store;
pub mod account_sync;
pub mod connection;
pub mod protocol;
pub mod relay;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod relay_client;
#[cfg(any(test, feature = "test-support"))]
pub mod scratch;
pub mod wait_line;
