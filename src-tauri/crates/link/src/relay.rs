//! The relay: how one of the account's machines reaches another through
//! the broker, as the account design's relay section sets it out. The
//! frames a session sends, the records in them, when they go and in what
//! order they are read are here; the handshake and the sealing are the
//! account's cryptography; the connection to the broker is MQTT.
//!
//! Nothing here reads a clock: every function that depends on time takes
//! the time from its caller.

pub mod batch;
pub mod connect;
pub mod direct;
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod journal;
pub mod mqtt;
pub mod order;
pub mod owner;
pub mod pace;
pub mod records;
mod repair;
pub use repair::paths;
pub mod resend;
pub mod scheduling;
pub mod session;

use std::io::{Read, Write};
use std::sync::Arc;

/// A stream that carries one opening: the lines the far end sends, where
/// this end's lines go, what ends it, and what it says of why it ended, for
/// an error.
pub struct Carried {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    /// Ends the stream; the reader then reaches its end.
    pub end: Box<dyn FnOnce() + Send>,
    /// Why the stream ended, or nothing while it has not.
    pub said: Arc<dyn Fn() -> String + Send + Sync>,
}

#[cfg(test)]
#[path = "relay/tests.rs"]
pub(crate) mod tests;

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
#[path = "relay/mqtt_tests.rs"]
mod mqtt_tests;

#[cfg(all(
    any(test, feature = "test-support"),
    any(
        target_os = "macos",
        target_os = "windows",
        target_os = "linux",
        target_os = "ios"
    )
))]
#[path = "relay/fake_broker.rs"]
pub mod fake_broker;

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
#[path = "relay/large_tests.rs"]
mod large_tests;
