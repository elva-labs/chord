//! The account's keys on a phone, once it is paired: the epoch keys opened
//! the first time, and a new account key taken up when another device made
//! one.
//!
//! A phone gets a new key as a computer does, through
//! [`account_keys::ask`]: the chain of rotation statements is verified from
//! the key the phone trusts, the key sealed to this phone is opened, and its
//! name is written again under the new epoch. It differs in what it does
//! when it was left out. A phone has no sign-in to come back with, so it
//! deletes its keys, as it does when the account refuses it as removed.

use std::fmt;

use crate::account_api;
use crate::account_keys::{self, Keys};
use crate::account_signin::Client;
use crate::account_store;

/// Why a phone has no keys to go on with. None of it holds a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The phone is in no account, or its pairing is still to be settled.
    NotPaired,
    /// The phone was removed from the account, and its keys are deleted. It
    /// comes back by being paired again.
    Removed,
    /// The account holds keys that nothing this phone trusts leads to, or
    /// none: it was reset, or the server is lying. The phone keeps its own.
    OtherKeys,
    SetupNeeded,
    /// The keys could not be read now. Nothing changed, and asking again may
    /// succeed.
    Keys(account_keys::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotPaired => f.write_str("this phone is in no account"),
            Error::Removed => f.write_str("this phone was removed from the account"),
            Error::SetupNeeded => f.write_str("Your account got a new key. Add this phone again."),
            Error::OtherKeys => {
                f.write_str("the account holds other keys than the ones this phone was given")
            }
            Error::Keys(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<account_store::Error> for Error {
    fn from(error: account_store::Error) -> Self {
        Error::Keys(error.into())
    }
}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        Error::Keys(error.into())
    }
}

/// The record of the account the phone is in, with its account key.
pub(crate) fn held(client: &Client) -> Result<account_store::Account, Error> {
    let record = client.store().load()?.ok_or(Error::NotPaired)?;
    if record.phone_finish().is_some() {
        return Err(Error::NotPaired);
    }
    if record.key().is_none() {
        return Err(Error::Removed);
    }
    Ok(record)
}

/// Asks for the account's keys through `client`, which must be a phone's,
/// and keeps the newest this phone is given. Called after pairing, before
/// anything the epoch keys open, and whenever the account has a newer epoch.
pub fn take_up(client: &Client) -> Result<(), Error> {
    let account = *held(client)?.id();
    // A refusal on the way may have dropped the phone's keys.
    let removed_or = |error: Error| match held(client) {
        Err(gone @ (Error::Removed | Error::NotPaired)) => gone,
        _ => error,
    };
    let (_, api, device) = client
        .account_snapshot()
        .map_err(|error| removed_or(error.into()))?;
    match account_keys::ask(&api, client.store(), &account) {
        Ok(Keys::Held | Keys::Made) => {
            let record = held(client)?;
            if record.known.is_empty() || record.refresh_signers {
                if let Ok(list) = api.devices() {
                    crate::account_devices::remember(client, &record, &list)?;
                }
            }
            Ok(())
        }
        Ok(Keys::NotHeld(_)) if held(client)?.needs_setup() => Err(Error::SetupNeeded),
        Ok(Keys::None | Keys::Gone | Keys::NotHeld(_)) => Err(removed_or(Error::OtherKeys)),
        Err(error) => {
            if error == account_keys::Error::Api(account_api::Error::DeviceRemoved) {
                client.left_out(&account, &device)?;
            }
            Err(removed_or(Error::Keys(error)))
        }
    }
}

/// Only confirmation queues the previous registration. A failed removal
/// stays queued for the next refresh without holding up record sync.
pub(crate) fn remove_replaced(client: &Client) {
    let Ok(record) = held(client) else {
        return;
    };
    if record.needs_setup() {
        return;
    }
    for old in &record.superseded {
        if crate::account_devices::remove(client, old).is_ok() {
            let _ = client.store().update(record.id(), |current| {
                current.superseded.retain(|id| id != old);
                Ok(())
            });
        }
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
