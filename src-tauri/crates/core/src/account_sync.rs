//! Syncing records between a person's machines through the account, as the
//! account design's records and merge sections set it out.
//!
//! Every record body is a map from field name to an entry holding the
//! value, a hybrid logical clock time and the device that wrote it; see
//! [`body`]. Two entries for a field are merged by taking the higher time,
//! the device id breaking a tie. The clock never issues a time lower than
//! one it has issued or seen within the margin; see [`clock`].
//!
//! A build against musl, which is the daemon's, has none of this.

pub mod body;
pub mod clock;

#[cfg(test)]
#[path = "account_sync/tests.rs"]
mod tests;
