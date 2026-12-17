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
//! The [`Engine`] moves records between this machine and the account:
//! the single records (look, key chords, preferences, hooks on for every
//! project and which plugins are on) and the named ones (themes, the style
//! sheet, agents, teams and workflows); [`kinds`] lists them and [`items`]
//! says what each holds. [`approval`] keeps a change to what agents do,
//! turning a plugin on among them, from being applied before the user
//! approves it, [`join`] sets the records up
//! with an account and holds the machine's switches, and a [`Runner`] keeps
//! them in sync on a thread of its own.
//!
//! A build against musl, which is the daemon's, has none of this.

pub mod approval;
pub use chord_link::account_sync::{body, clock};
pub mod conversations;
pub mod dialog;
pub mod engine;
pub mod items;
pub mod join;
pub mod kinds;
pub mod moving;
mod projects;
pub mod run;
pub mod sessions;
pub mod state;

pub use approval::{Answered, Waiting};
pub use engine::{trusted_location, Engine, Error, Local, Pulled, Skipped, Why};
pub use items::{Plugin, ProjectRecord};
pub use join::{Choice, Clash, Differences, Keep, Names, Started};
pub use run::{Runner, Status, SystemClock, Time};
pub use state::Met;

#[cfg(test)]
#[path = "account_sync/tests.rs"]
mod tests;
