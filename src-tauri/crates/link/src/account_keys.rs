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
//! Only settling drops pending keys, when the account is seen to hold
//! others. A key typed or opened from a pairing while they are pending is
//! refused, see [`crate::account_join`], so the record never holds a key
//! and pending keys at once.
//!
//! When the keys are taken as made here the record is marked so that the
//! account key is shown once; see [`show`].
//!
//! # What follows, elsewhere
//!
//! - [`Keys::NotHeld`]: joining as the next machine, by typing the account
//!   key or through a pairing.
//! - [`Keys::Held`] and [`Keys::Made`]: [`crate::account_devices::register_again`]
//!   registers the new token id and removes the previous one.
//! - [`Keys::Gone`], or keys whose ASPK does not follow from the trusted one
//!   (which joining answers with `account_join::Error::Reset`): the account
//!   was reset on another machine, or the server is lying, and the user is
//!   asked before anything goes on. Once they confirm, [`set_up_again`]
//!   makes new keys as the first machine and [`join_instead`] joins the
//!   keys that are there; both first [`forget`] the record's account key,
//!   chain end, epoch keys and highest epoch seen, which the store and
//!   [`keyring::open`] would otherwise refuse to go below.
//! - A lost key: [`reset`] resets the account from a machine that holds no
//!   key, and goes on as the first machine.
//! - [`Keys::Made`]: the first machine uploads what it syncs.
//! - Showing the account key: the window's account key view asks the
//!   operating system for the user's password or Touch ID before each
//!   showing, the first included, and hides the key again after a minute;
//!   see [`show`].
//!
//! - A new account key, made here or taken up from another machine: see
//!   [`new_key`]. Asking for the keys takes up newer ones whose chain
//!   leads from the ASPK this machine trusts.
//!
//! Device registration after a new sign-in and device removal live in
//! [`crate::account_devices`].
//! Signing out refuses, unless told to go ahead, while the account key may
//! exist nowhere but this machine's record.

pub(crate) mod held_removals;
pub mod new_key;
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
    /// Resetting the account from a machine that holds its key, which
    /// would throw away what the key still opens.
    KeyHeld,
    /// A new key made here before, and pending, turned out to be the
    /// account's, and it left out other machines than the ones confirmed.
    /// The plan is to be made again from the list as it now stands.
    MadeBefore,
    /// The server withholds a removal this machine or another device of the
    /// account holds, so no new key is made: it could go to the device
    /// removed.
    RemovalWithheld,
    /// A signed removal names this machine, so it makes no new key. Signing
    /// in again registers it as another device.
    Removed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Crypto(error) => write!(f, "the account's keys do not open: {error}"),
            Error::KeyHeld => f.write_str("this machine holds the account key"),
            Error::MadeBefore => {
                f.write_str("a new key made before left out other machines than the ones confirmed")
            }
            Error::Removed => f.write_str(
                "this machine was removed from your account, so sign out and sign in again before making a new key",
            ),
            Error::RemovalWithheld => f.write_str(
                "the account's server leaves out a removal one of your machines holds, so no new key is made until it gives it",
            ),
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

/// The machine is not registered with the keys it holds, so it cannot
/// make a new key.
fn not_held() -> Error {
    Error::Api(api::Error::Invalid(
        "this machine does not hold the account's keys",
    ))
}

/// The platform this build runs on.
pub fn this_platform() -> Platform {
    platform_of(std::env::consts::OS)
}

/// The platform of an operating system as Rust names it. Anything that is
/// not one of the others is Linux, which is what the daemon runs on besides.
pub(crate) fn platform_of(os: &str) -> Platform {
    match os {
        "macos" => Platform::Macos,
        "windows" => Platform::Windows,
        "android" => Platform::Android,
        "ios" => Platform::Ios,
        _ => Platform::Linux,
    }
}

/// Reads the account's keys and says what they are to this machine. Keys
/// made here and sent before, the first ones or a new key, are settled on
/// the way: taken as the account's when it holds them, dropped when it
/// holds others.
pub fn ask(api: &Api, store: &AccountStore, account: &Id) -> Result<Keys, Error> {
    for _ in 0..3 {
        let before = store
            .account(account)?
            .ok_or(store::Error::UnknownAccount)?;
        let revision = before.revision();
        match api.account_keys(None) {
            Ok(keys) => {
                if new_key::settle_read(api, store, account, &keys)? {
                    continue;
                }
                return match settle(store, account, keys)? {
                    Keys::NotHeld(keys) => match new_key::take_up(api, store, account, &keys)? {
                        new_key::TakenUp::Held => Ok(Keys::Held),
                        new_key::TakenUp::NotSuch => Ok(Keys::NotHeld(keys)),
                        new_key::TakenUp::Moved => continue,
                    },
                    answer => Ok(answer),
                };
            }
            Err(api::Error::NoKeys) => {
                let (answer, _) = store.update_waiting(account, |record| {
                    if record.revision() != revision {
                        return Ok::<_, Error>(Change::Leave(None));
                    }
                    if record.key().is_some() {
                        Ok(Change::Leave(Some(Keys::Gone)))
                    } else {
                        Ok(Change::Leave(Some(Keys::None)))
                    }
                })?;
                if let Some(answer) = answer {
                    return Ok(answer);
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    Err(api::Error::SessionChanged.into())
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

/// Sets aside the record's account key, trusted chain end, epoch keys and
/// highest epoch seen, once the user has confirmed that the account was
/// reset, so that new keys can be made or taken; see
/// [`store::RetiredKeys`], which keeps them until this machine signs out.
/// `confirmed` is the chain end the user was asked about, the record's
/// [`Account::trusted`] then; a record that has since come to trust another
/// is left as it is, and answers [`store::Error::OtherKey`].
///
/// It drops the device keys, which the retired key certified, so that the
/// machine registers again with new ones. What it keeps in place: the
/// device id, so that the next registration removes the old id; the tokens
/// and the profile, so the machine stays signed in; the removed devices,
/// which a rotation must still leave out; the pairing notes, so the count
/// of failed pairings is not cleared; keys made here and not yet sent; and
/// fields a later version wrote.
pub fn retire(store: &AccountStore, account: &Id, confirmed: &ChainEnd) -> Result<(), Error> {
    store.retire_keys(account, confirmed)?;
    Ok(())
}

/// The user chose to set the reset account up again from this machine:
/// [`retire`], then [`set_up`]. An account that holds keys again by then
/// answers [`Keys::NotHeld`], and [`reset`] is what clears them.
pub fn set_up_again(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    device: &ThisDevice<'_>,
    confirmed: &ChainEnd,
) -> Result<Keys, Error> {
    retire(store, account, confirmed)?;
    set_up(api, store, account, device)
}

/// The user chose to join the keys the reset account holds now: [`retire`],
/// then [`ask`], which answers [`Keys::NotHeld`] with the keys to join by
/// typing the key or through a pairing, or [`Keys::None`] when there are
/// none to join.
pub fn join_instead(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    confirmed: &ChainEnd,
) -> Result<Keys, Error> {
    retire(store, account, confirmed)?;
    ask(api, store, account)
}

/// "I have lost my key": resets the account, which deletes its keys, every
/// device but this one, and every record, transcript and asset, and keeps
/// the account, then goes on as the first machine through [`set_up`] with
/// `api`, which must be `client`'s. A paused machine retires its previous
/// key only after the account accepts the reset.
///
/// The check and `POST /v1/account/reset` run under the store's lock, so a
/// key typed or paired in meanwhile, here or in another process, is either
/// seen and refused with [`Error::KeyHeld`], or taken after the reset and
/// judged against the keys there are then. The request is not retried, so
/// at worst the lock is held 180 seconds: discovery, the first refresh and
/// up to four calls for the one request, each bounded by 30 seconds. The
/// API allows two resets an hour.
pub fn reset(
    api: &Api,
    client: &crate::account_signin::Client,
    device: &ThisDevice<'_>,
) -> Result<Keys, Error> {
    let account = client.with_account_api(|api, session, _| {
        let (account, held) = session.with_record(|record, _| {
            let held = (record.key().is_some() && !record.needs_setup())
                || record.pending_keys().is_some();
            (*record.id(), held)
        });
        if held {
            return Err(Error::KeyHeld);
        }
        api.reset_account()?;
        session.with_record(|record, _| {
            if record.needs_setup() {
                record.retire_keys();
            }
        });
        Ok(account)
    })?;
    set_up(api, client.store(), &account, device)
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
            collects_messages: false,
            collects_parts: false,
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
        // A failure below saves nothing, so the keys taken stay pending.
        let Some(pending) = record.take_pending_keys() else {
            if record.needs_setup() {
                if let (Some(key), Some(end)) = (record.key(), record.trusted()) {
                    if end.epoch == keys.keyring.latest && end.aspk == keys.aspk {
                        let secrets = key.check(account, &end.aspk)?;
                        let epochs = keyring::open(
                            &secrets.kek,
                            account,
                            &keys.keyring,
                            record.highest_seen(),
                        )?;
                        if record.keeps_epochs(&epochs) {
                            record.set_chain(end.clone(), epochs)?;
                            return Ok(Change::Save(Keys::Held));
                        }
                    }
                }
            }
            let answer = held_or_not(record, account, &keys);
            // A phone trusts its chain end from the answer that paired it,
            // and opens the epoch keys at its first read of the keys.
            if matches!(answer, Keys::Held) && record.epoch_keys().is_none() {
                if let (Some(key), Some(trusted)) = (record.key(), record.trusted().cloned()) {
                    let kek = key.derive(account).kek;
                    let epochs =
                        keyring::open(&kek, account, &keys.keyring, record.highest_seen())?;
                    record.set_chain(trusted, epochs)?;
                    return Ok(Change::Save(answer));
                }
            }
            return Ok(Change::Leave(answer));
        };
        let secrets = pending.key.derive(account);
        if secrets.aspk() != keys.aspk {
            return Ok(Change::Save(held_or_not(record, account, &keys)));
        }
        let epoch_keys =
            keyring::open(&secrets.kek, account, &keys.keyring, record.highest_seen())?;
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
    if held
        && !record.needs_setup()
        && record
            .trusted()
            .is_none_or(|end| end.epoch == keys.keyring.latest)
    {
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
