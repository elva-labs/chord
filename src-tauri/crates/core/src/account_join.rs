//! The next machine: one that signs in to an account with keys and holds
//! none of them, which is what [`crate::account_keys::Keys::NotHeld`] says.
//! It gets the account key by the user typing it, see [`join_with_key`].
//!
//! # Taking a key
//!
//! However the key arrives, it is kept only once it derives the ASPK of the
//! account's keys as the caller read them, and only while that ASPK is one
//! this machine may trust: any ASPK when the record trusts none, or one a
//! chain of rotation statements leads to from the ASPK it trusts. Any
//! other ASPK is [`Error::Reset`]: the account was reset on another machine
//! or the server is lying, and the user is asked before anything is kept;
//! see [`crate::account_keys::forget`]. The key, the chain end and the
//! epoch keys it opens are saved together under the store's lock, judged
//! against the record as it is then, with no network call in between.
//!
//! After the key is kept, this machine registers under the `did` of its
//! tokens through [`crate::account_devices::register_again`], which can be
//! called again after a registration whose answer was lost.
//!
//! Nothing here starts a loop or a timer. A build against musl, which is
//! the daemon's, has none of this.

use std::fmt;

use crate::account_api;
use crate::account_crypto::key::{AccountKey, KeyTextError};
use crate::account_crypto::keyring;
use crate::account_crypto::rotation::{verify_chain, ChainEnd};
use crate::account_crypto::wire::{AccountKeys, Id, Platform};
use crate::account_crypto::{self as crypto};
use crate::account_devices;
use crate::account_keys::Keys;
use crate::account_signin::Client;
use crate::account_store::{self as store, Account, AccountStore, Change};

/// Why joining did not go through. None of it holds a key, a code or a
/// name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Api(account_api::Error),
    Store(store::Error),
    /// The account's keys did not open under a key that derives their
    /// ASPK: a keyring the server made up or damaged.
    Crypto(crypto::Error),
    /// Registering this machine failed for a reason that is not the API's,
    /// the store's or the keys'.
    Devices(account_devices::Error),
    /// Typed text that is not an account key: not shaped like one, or, for
    /// [`KeyTextError::Checksum`], with a mistyped character. Nothing was
    /// sent and nothing kept.
    Malformed(KeyTextError),
    /// A well-formed account key that is not this account's. Nothing was
    /// kept.
    WrongKey,
    /// The account's ASPK does not follow from the one this machine
    /// trusts. Nothing was kept.
    Reset,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Crypto(error) => write!(f, "the account's keys do not open: {error}"),
            Error::Devices(error) => error.fmt(f),
            Error::Malformed(error) => error.fmt(f),
            Error::WrongKey => f.write_str("that is not this account's key"),
            Error::Reset => f.write_str(
                "the account's keys are not the ones this machine trusts: \
                 it may have been reset on another machine",
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        Error::Api(error)
    }
}

impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        Error::Store(error)
    }
}

impl From<crypto::Error> for Error {
    fn from(error: crypto::Error) -> Self {
        Error::Crypto(error)
    }
}

impl From<account_devices::Error> for Error {
    fn from(error: account_devices::Error) -> Self {
        match error {
            account_devices::Error::Api(error) => Error::Api(error),
            account_devices::Error::Store(error) => Error::Store(error),
            account_devices::Error::Crypto(error) => Error::Crypto(error),
            other => Error::Devices(other),
        }
    }
}

/// Joins with the account key the user typed: checks it against `keys`,
/// the account's keys as [`Keys::NotHeld`] carried them, keeps it, and
/// registers this machine. A key that checks is kept even when the
/// registration then fails, and calling again, or
/// [`account_devices::register_again`], finishes it.
pub fn join_with_key(
    client: &Client,
    typed: &str,
    keys: &AccountKeys,
    name: &str,
    platform: Platform,
) -> Result<(), Error> {
    let key = AccountKey::parse(typed).map_err(Error::Malformed)?;
    let (record, _, _) = client.account_snapshot()?;
    take_key(client.store(), record.id(), key, keys)?;
    register(client, name, platform)
}

/// Registers this machine with the key the record holds.
fn register(client: &Client, name: &str, platform: Platform) -> Result<(), Error> {
    account_devices::register_again(client, &Keys::Held, name, platform)?;
    Ok(())
}

/// Keeps `key` as the account's when it derives the ASPK of `keys` and that
/// ASPK is one this machine may trust, with the chain end and the epoch
/// keys it opens. A record that already holds a key deriving that ASPK is
/// left as it is.
pub(crate) fn take_key(
    store: &AccountStore,
    account: &Id,
    key: AccountKey,
    keys: &AccountKeys,
) -> Result<(), Error> {
    let secrets = key
        .check(account, &keys.aspk)
        .map_err(|_| Error::WrongKey)?;
    store.update_waiting(account, |record| {
        let held = record
            .key()
            .is_some_and(|held| held.check(account, &keys.aspk).is_ok());
        if held && record.trusted().is_some_and(|end| end.aspk == keys.aspk) {
            return Ok(Change::Leave(()));
        }
        let end = trusted_end(record, account, keys)?;
        let epochs = keyring::open(&secrets.kek, account, &keys.keyring, record.highest_seen())?;
        record.take_pending_keys();
        record.set_key(key);
        record.set_key_unshown(false);
        record.set_chain(end, epochs)?;
        Ok::<_, Error>(Change::Save(()))
    })?;
    Ok(())
}

/// The chain end `keys` would give this record: theirs when the record
/// trusts no ASPK, or the end of the statements that lead from the one it
/// trusts. [`Error::Reset`] when none do.
pub(crate) fn trusted_end(
    record: &Account,
    account: &Id,
    keys: &AccountKeys,
) -> Result<ChainEnd, Error> {
    let Some(trusted) = record.trusted() else {
        return Ok(ChainEnd {
            epoch: keys.keyring.latest,
            aspk: keys.aspk,
        });
    };
    let mut after = keys.clone();
    after
        .rotations
        .retain(|statement| statement.to_epoch > trusted.epoch);
    verify_chain(&trusted.aspk, account, trusted.epoch, &after).map_err(|_| Error::Reset)
}

#[cfg(test)]
#[path = "account_join/tests.rs"]
mod tests;
