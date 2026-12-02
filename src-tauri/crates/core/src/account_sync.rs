//! Syncing records between a person's machines through the account, as the
//! account design's records and merge sections set it out.
//!
//! Every record body is a map from field name to an entry holding the
//! value, a hybrid logical clock time and the device that wrote it; see
//! [`body`]. Two entries for a field are merged by taking the higher time,
//! the device id breaking a tie. The clock never issues a time lower than
//! one it has issued or seen within the margin; see [`clock`].
//!
//! What a machine keeps of its sync with an account, the mirror of each
//! record, its feed position, its clock and its switches, is in a folder of
//! that account's own; see [`state`].
//!
//! The [`Engine`] moves the look, key-chords and prefs records between the
//! settings and the account, [`join`] sets them up with an account and
//! holds the machine's switches, and a [`Runner`] keeps them in sync on a
//! thread of its own.
//!
//! A build against musl, which is the daemon's, has none of this.

pub mod body;
pub mod clock;
pub mod engine;
pub mod join;
pub mod kinds;
pub mod run;
pub mod state;

pub use engine::{Engine, Error, Local, Pulled, Skipped, Why};
pub use join::{Choice, Started};
pub use run::{Runner, Status, SystemClock, Time};

#[cfg(test)]
#[path = "account_sync/tests.rs"]
mod tests;
