//! What any device needs to read the records a person's machines sync
//! through the account, as the account design's records and merge
//! sections set them out.
//!
//! Every record body is a map from field name to an entry holding the
//! value, a hybrid logical clock time and the device that wrote it; see
//! [`body`]. Two entries for a field are merged by taking the higher time,
//! the device id breaking a tie. The clock never issues a time lower than
//! one it has issued or seen within the margin; see [`clock`].
//!
//! A record is sealed under the account's epoch keys at its place, its
//! account, kind, id, version and schema; [`open_body`] opens one and reads
//! its body. A `session` record's fields are read in [`session`], and which
//! project a `project` record is of in [`project`]. A record's id is checked
//! against what it was drawn from with [`ids`]. What the other kinds of
//! record hold, and keeping a machine's own records in sync, are the
//! desktop's.

pub mod body;
pub mod clock;
pub mod ids;
pub mod project;
pub mod session;

use std::fmt;

use crate::account_crypto;
use crate::account_crypto::envelope::{open_record, RecordPlace};
use crate::account_crypto::keyring::EpochKeys;

use body::Body;

/// Why a record's envelope gave no body.
#[derive(Debug)]
pub enum Unopened {
    /// The envelope does not open with the keys at its place.
    Sealed(account_crypto::Error),
    /// It opens to something that is not a body.
    NotABody,
}

impl fmt::Display for Unopened {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unopened::Sealed(error) => write!(f, "the record does not open: {error}"),
            Unopened::NotABody => f.write_str("the record is not a body"),
        }
    }
}

/// Opens the record `envelope` sealed at `place` with `keys`, and reads
/// its body.
pub fn open_body(
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    envelope: &[u8],
) -> Result<Body, Unopened> {
    let json = open_record(keys, place, envelope).map_err(Unopened::Sealed)?;
    Body::read(&json).map_err(|_| Unopened::NotABody)
}

#[cfg(test)]
#[path = "account_sync/tests.rs"]
mod tests;
