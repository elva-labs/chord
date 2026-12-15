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
#[cfg(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "ios"
))]
pub mod mqtt;
pub mod order;
pub mod pace;
pub mod records;
pub mod session;

#[cfg(test)]
#[path = "relay/tests.rs"]
mod tests;

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
#[path = "relay/mqtt_tests.rs"]
mod mqtt_tests;

#[cfg(all(
    any(test, feature = "test-support"),
    any(target_os = "macos", target_os = "windows", target_os = "linux")
))]
#[path = "relay/fake_broker.rs"]
pub mod fake_broker;
