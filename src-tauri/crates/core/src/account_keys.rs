//! What a machine does with the account's keys right after it signs in:
//! it asks the account for them and, when the account has none, makes them
//! and sends them in one request, `PUT /v1/account/keys`, which succeeds
//! only while the account has none.
//!
//! The keys made are the account key, the first epoch key and this
//! machine's device keys. The request carries the ASPK the account key
//! derives, the keyring holding the epoch key, and this device's
//! registration: its certificate, signed with the account signing key, its
//! platform, the Chord version and its name sealed as its label.
//!
//! # The keychain and the request
//!
//! The keys are saved to the account's record as pending keys before the
//! request is sent. They become the record's account key, device keys and
//! trusted chain only when the account is found to hold them: from the
//! answer to the request, or from a later read of the account's keys whose
//! ASPK the pending account key derives. So whenever the account holds
//! keys this machine made, their account key is in the keychain, and an
//! account key in the record is always one the account was seen to hold.
//!
//! Every run reads the account's keys before it sends anything, and so
//! sends only while the account has none. Each way a run can stop ends where
//! the next run goes on without the user:
//!
//! - Before the pending keys are saved: nothing was sent, and the next run
//!   starts afresh.
//! - After they are saved and before the request is applied, by a crash or a
//!   request that never arrived: the account still has none, and the next
//!   run sends the pending keys again.
//! - After the request is applied, with its answer lost or the record not
//!   saved after it: the next run reads keys whose ASPK the pending key
//!   derives, and takes them as made here.
//! - `409 keys_exist`: the keys are read again. Keys another machine made
//!   are not the pending ones, which are dropped from the record, and the
//!   answer is [`Keys::NotHeld`].
//!
//! Pending keys are saved only when the record holds none, under the
//! store's lock, so that two runs on one machine, in one process or two,
//! send the same keys. They are registered under the device id the caller
//! gives, the `did` of the tokens that send them, which is saved with them
//! before each request.
//!
//! When the keys are taken as made here the record is marked so that the
//! account key is shown once; see [`show`].
//!
//! # What follows, elsewhere
//!
//! - [`Keys::NotHeld`]: joining as the next machine, by typing the account
//!   key or through a pairing.
//! - [`Keys::Held`] and [`Keys::Made`]: a machine whose record names
//!   another device than the `did` of its tokens, because it signed in
//!   again, registers the new id and removes the one before.
//! - [`Keys::Gone`]: a machine that holds a key and finds the account without
//!   keys says the account was reset on another machine, and asks before it
//!   goes on. Going on as the first machine there starts from a record that
//!   has seen a higher epoch than the first, which both the store and
//!   [`keyring::open`] refuse to go below, so that record's epochs are
//!   cleared before the keys are made again.
//! - [`Keys::Made`]: the first machine uploads what it syncs.
//! - Showing the account key: the window's account key view asks the
//!   operating system for the user's password or Touch ID before each
//!   showing, the first included, and hides the key again after a minute;
//!   see [`show`].
//!
//! Removing the device on signing out and making a new account key are
//! not here either. Signing out refuses, unless told to go ahead, while the
//! account key may exist nowhere but this machine's record.
//!
//! A build against musl, which is the daemon's, has none of this.

pub mod show;

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::account_api::{self as api, Api, CHORD_VERSION};
use crate::account_crypto::device::{certify, DeviceKeys};
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{AccountKeys, Bytes, CreateKeys, Id, Platform, RegisterDevice};
use crate::account_crypto::{self as crypto};
use crate::account_store::{self as store, Account, AccountStore, Change, PendingKeys};

/// What the account's keys are to this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keys {
    /// The account has no keys, and this machine holds none that it made
    /// and sent. [`set_up`] makes them.
    None,
    /// The account holds keys this machine made. The account key waits to
    /// be shown. The record names the device they were registered under,
    /// which is not the `did` of the tokens when the machine signed in again
    /// after sending them; the device is then registered again as for
    /// [`Keys::Held`].
    Made,
    /// The account has keys, and this machine holds their account key. When
    /// the record names another device than the `did` of the tokens, the
    /// new device id is still to be registered.
    Held,
    /// The account has keys whose account key this machine does not hold:
    /// the next machine's path. These are the keys as the account answered.
    NotHeld(Box<AccountKeys>),
    /// The account has no keys, and this machine holds an account key the
    /// account held before.
    Gone,
}

/// This machine as it registers with the account.
#[derive(Clone, Copy)]
pub struct ThisDevice<'a> {
    /// The device id of the tokens the calls carry, the access token's
    /// `did`.
    pub id: Id,
    /// The machine's name, sealed as its label.
    pub name: &'a str,
    pub platform: Platform,
}

/// Its `Debug` leaves out the name, which is personal.
impl fmt::Debug for ThisDevice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThisDevice")
            .field("id", &self.id)
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

/// Why the keys could not be asked for or set up. None of it holds a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Api(api::Error),
    Store(store::Error),
    /// Keys that did not open or seal: a keyring under this machine's ASPK
    /// that its key does not open, or pending keys that are not a first
    /// epoch's.
    Crypto(crypto::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Crypto(error) => write!(f, "the account's keys do not open: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<api::Error> for Error {
    fn from(error: api::Error) -> Self {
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

/// The platform this build runs on.
pub fn this_platform() -> Platform {
    if cfg!(target_os = "macos") {
        Platform::Macos
    } else if cfg!(target_os = "windows") {
        Platform::Windows
    } else {
        Platform::Linux
    }
}

/// Reads the account's keys and says what they are to this machine. Keys
/// made here and sent before are settled on the way: taken as the
/// account's when it holds them, dropped when it holds others.
pub fn ask(api: &Api, store: &AccountStore, account: &Id) -> Result<Keys, Error> {
    match api.account_keys(None) {
        Ok(keys) => settle(store, account, keys),
        Err(api::Error::NoKeys) => {
            if !holds_key(store, account)? {
                return Ok(Keys::None);
            }
            // A key is in the record only once the account was seen to hold
            // its keys, so another run on this machine may have made them
            // between the read above and this one. The account is read again,
            // and has lost its keys only if it still answers that it has none.
            match api.account_keys(None) {
                Ok(keys) => settle(store, account, keys),
                Err(api::Error::NoKeys) => Ok(Keys::Gone),
                Err(error) => Err(error.into()),
            }
        }
        Err(error) => Err(error.into()),
    }
}

/// Whether the record holds an account key.
fn holds_key(store: &AccountStore, account: &Id) -> Result<bool, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    Ok(record.key().is_some())
}

/// Asks for the account's keys and, when it has none, makes them and sends
/// them. The answer is never [`Keys::None`] unless the account answered
/// `409 keys_exist` and then said it had no keys.
pub fn set_up(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    device: &ThisDevice<'_>,
) -> Result<Keys, Error> {
    match ask(api, store, account)? {
        Keys::None => {}
        answer => return Ok(answer),
    }
    let Some(request) = prepare(store, account, device)? else {
        // The record took an account key since it was read.
        return ask(api, store, account);
    };
    match api.create_account_keys(&request) {
        Ok(registered) => {
            if registered.id != request.device.certificate.device_id {
                return Err(api::Error::Invalid("a device other than the one registered").into());
            }
            let made = AccountKeys {
                aspk: request.aspk,
                keyring: request.keyring,
                rotations: Vec::new(),
            };
            settle_as(store, account, made, Some(registered.id))
        }
        Err(api::Error::KeysExist) => ask(api, store, account),
        Err(error) => Err(error.into()),
    }
}

/// Saves keys made here as pending, unless the record holds some already,
/// and builds the request that sends them under `device`. `None` when the
/// record holds an account key.
fn prepare(
    store: &AccountStore,
    account: &Id,
    device: &ThisDevice<'_>,
) -> Result<Option<CreateKeys>, Error> {
    let fresh = PendingKeys {
        key: AccountKey::generate(),
        epoch_key: EpochKeys::first().latest().clone(),
        device_keys: DeviceKeys::generate(),
        device: device.id,
    };
    let (request, _) = store.update_waiting(account, |record| {
        if record.key().is_some() {
            return Ok(Change::Leave(None));
        }
        let mut pending = record.take_pending_keys().unwrap_or(fresh);
        pending.device = device.id;
        let request = request(account, &pending, device);
        record.set_pending_keys(pending);
        Ok::<_, Error>(Change::Save(Some(request?)))
    })?;
    Ok(request)
}

/// The request that sends pending keys under `device`.
fn request(
    account: &Id,
    pending: &PendingKeys,
    device: &ThisDevice<'_>,
) -> Result<CreateKeys, Error> {
    let secrets = pending.key.derive(account);
    let keys = EpochKeys::from_keys(vec![pending.epoch_key.clone()])?;
    if keys.latest().epoch() != 1 {
        return Err(crypto::Error::Malformed("pending keys of an epoch after the first").into());
    }
    let certificate = certify(
        &secrets.ask,
        account,
        &device.id,
        &pending.device_keys.dsk_public(),
        &pending.device_keys.dxk_public(),
        now(),
    );
    Ok(CreateKeys {
        aspk: secrets.aspk(),
        keyring: keyring::seal(&secrets.kek, account, &keys),
        device: RegisterDevice {
            certificate,
            platform: device.platform,
            chord_version: CHORD_VERSION.to_string(),
            label: Bytes::from(seal_label(&keys, account, &device.id, device.name)),
        },
    })
}

/// What keys the account holds are to this machine, with pending keys
/// taken as the account's when they derive its ASPK, and dropped when they
/// do not.
fn settle(store: &AccountStore, account: &Id, keys: AccountKeys) -> Result<Keys, Error> {
    settle_as(store, account, keys, None)
}

/// [`settle`], with the device the account answered that it registered,
/// when it did, in place of the one the pending keys were last sent under.
fn settle_as(
    store: &AccountStore,
    account: &Id,
    keys: AccountKeys,
    registered: Option<Id>,
) -> Result<Keys, Error> {
    let (answer, _) = store.update_waiting(account, |record| {
        let Some(pending) = record.pending_keys() else {
            return Ok(Change::Leave(held_or_not(record, account, &keys)));
        };
        let secrets = pending.key.derive(account);
        if secrets.aspk() != keys.aspk {
            record.take_pending_keys();
            return Ok(Change::Save(held_or_not(record, account, &keys)));
        }
        let epoch_keys =
            keyring::open(&secrets.kek, account, &keys.keyring, record.highest_seen())?;
        let pending = record
            .take_pending_keys()
            .expect("the pending keys were there");
        debug_assert!(
            record.key().is_none(),
            "keys are pending only without a key"
        );
        record.set_key(pending.key);
        record.set_device(registered.unwrap_or(pending.device), pending.device_keys);
        record.set_chain(
            ChainEnd {
                epoch: keys.keyring.latest,
                aspk: keys.aspk,
            },
            epoch_keys,
        )?;
        show::mark_unshown(record);
        Ok::<_, Error>(Change::Save(Keys::Made))
    })?;
    Ok(answer)
}

fn held_or_not(record: &Account, account: &Id, keys: &AccountKeys) -> Keys {
    let held = record
        .key()
        .is_some_and(|key| key.check(account, &keys.aspk).is_ok());
    if held {
        Keys::Held
    } else {
        Keys::NotHeld(Box::new(keys.clone()))
    }
}

/// Seconds since the Unix epoch.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "account_keys/tests.rs"]
mod tests;
