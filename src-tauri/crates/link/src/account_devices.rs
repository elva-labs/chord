//! Account machine operations. Listings use a record snapshot; mutations
//! hold the keychain lock across each bounded call and its interpretation. Nothing here starts pairing,
//! syncing, or account key rotation; those remain caller-owned steps.
//!
//! Every removal goes with a statement signed by this machine, where one may
//! be signed, which the account's other devices verify (see [`crate::account_removals`]).
//!
//! Removal intent is saved even if the request fails or its answer is lost.
//! Rotation must exclude every id in that set, whatever the server lists.
//! Removing this machine is sign-out, which also deletes its account key.

use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

use crate::account_api::{self, Api, CHORD_VERSION};
use crate::account_crypto::{
    self,
    device::{certify, DeviceKeys},
    envelope::{open_label, seal_label},
    rotation::RemovedDevices,
    wire::{Bytes, Id, Platform, RegisterDevice, UpdateDevice},
};
use crate::account_phone::keys;
use crate::account_removals::{self, Signer};
use crate::account_signin::Client;
use crate::account_store;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Api(account_api::Error),
    Store(account_store::Error),
    Crypto(account_crypto::Error),
    /// This operation needs the account key and opened epoch keys.
    KeysNotHeld,
    /// This phone has no epoch keys, and asking for them gave none.
    Phone(keys::Error),
    /// Removing the current token's device is signing out.
    ThisMachine,
    /// The registration's keys were no longer pending once it was answered:
    /// a dropped session, retired keys or a newer registration took them,
    /// and kept the device id for the next registration to delete.
    Overtaken,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api(e) => e.fmt(f),
            Self::Store(e) => e.fmt(f),
            Self::Crypto(e) => e.fmt(f),
            Self::KeysNotHeld => f.write_str("this machine does not hold the account's keys"),
            Self::Phone(e) => e.fmt(f),
            Self::ThisMachine => f.write_str("sign out to remove this machine"),
            Self::Overtaken => f.write_str("this machine's registration was overtaken"),
        }
    }
}
impl std::error::Error for Error {}
impl From<account_api::Error> for Error {
    fn from(e: account_api::Error) -> Self {
        Self::Api(e)
    }
}
impl From<account_store::Error> for Error {
    fn from(e: account_store::Error) -> Self {
        Self::Store(e)
    }
}
impl From<account_crypto::Error> for Error {
    fn from(e: account_crypto::Error) -> Self {
        Self::Crypto(e)
    }
}

impl From<keys::Error> for Error {
    fn from(e: keys::Error) -> Self {
        Self::Phone(e)
    }
}

/// One machine as listed. A label that does not open is an error on that
/// machine alone; the rest of the list stays usable. Debug omits the label.
pub struct Machine {
    pub id: Id,
    pub label: Result<Zeroizing<String>, account_crypto::Error>,
    pub platform: Platform,
    pub chord_version: String,
    pub registered: u64,
    pub last_seen: u64,
    /// Compared with the token's `did`, rather than the server's claim.
    pub current: bool,
    /// The device that added it, for a phone, as the server says.
    pub added_by: Option<Id>,
    /// Whether it collects the messages phones leave for it.
    pub collects_messages: bool,
    /// Whether it also collects those with images.
    pub collects_parts: bool,
}
impl fmt::Debug for Machine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Machine")
            .field("id", &self.id)
            .field("platform", &self.platform)
            .field("current", &self.current)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Machines {
    pub devices: Vec<Machine>,
    pub version: u64,
}

pub(crate) fn signers(
    snapshot: &account_store::Account,
    list: &account_crypto::wire::DeviceList,
) -> Option<std::collections::BTreeMap<Id, account_crypto::wire::SigningPublicKey>> {
    let end = snapshot.trusted()?;
    let this = snapshot.device()?;
    let keys = snapshot.device_keys()?;
    let account = snapshot.id();
    let valid = |d: &account_crypto::wire::Device| {
        !snapshot.removed().contains(&d.id)
            && account_crypto::device::verify_certificate(&end.aspk, account, &d.id, &d.certificate)
                .is_ok()
    };
    if snapshot.needs_setup()
        || !list
            .devices
            .iter()
            .any(|d| d.id == *this && d.certificate.dsk == keys.dsk_public() && valid(d))
    {
        return None;
    }
    let mut known = snapshot.known.clone();
    if known.is_empty() || snapshot.refresh_signers {
        known.clear();
        for d in list.devices.iter().filter(|d| valid(d)) {
            known
                .entry(d.id)
                .or_insert_with(|| d.certificate.dsk.clone());
        }
    } else {
        known.retain(|id, _| list.devices.iter().any(|d| d.id == *id));
    }
    known.insert(*this, keys.dsk_public());
    Some(known)
}

/// Bootstrap once from the verified roster, including our own certificate.
/// A later list signed by a compromised account key cannot introduce a
/// rotation signer. A device missing from the list loses its authority.
pub(crate) fn remember(
    client: &Client,
    snapshot: &account_store::Account,
    list: &account_crypto::wire::DeviceList,
) -> Result<(), account_store::Error> {
    use account_store::Change;
    let Some(known) = signers(snapshot, list) else {
        return Ok(());
    };
    let account = snapshot.id();
    if known == snapshot.known && !snapshot.refresh_signers {
        return Ok(());
    }
    client.store().update_waiting(account, |record| {
        if record.needs_setup()
            || record.trusted() != snapshot.trusted()
            || record.device() != snapshot.device()
            || record.refresh_signers != snapshot.refresh_signers
            || record.known != snapshot.known
        {
            return Ok::<_, account_store::Error>(Change::Leave(()));
        }
        record.refresh_signers = false;
        record.known = known;
        Ok(Change::Save(()))
    })?;
    Ok(())
}

/// Lists labels under the keys this machine holds. These are display
/// names; certificates must be verified before trusting any device key.
pub fn list(client: &Client) -> Result<Machines, Error> {
    let (record, api, this) = client.account_snapshot()?;
    let keys = record.epoch_keys().ok_or(Error::KeysNotHeld)?;
    let list = api.devices()?;
    remember(client, &record, &list)?;
    Ok(Machines {
        version: list.version,
        devices: list
            .devices
            .into_iter()
            .map(|d| Machine {
                label: open_label(keys, record.id(), &d.id, &d.label.0).map(Zeroizing::new),
                current: d.id == this,
                id: d.id,
                platform: d.platform,
                chord_version: d.chord_version,
                registered: d.registered,
                last_seen: d.last_seen,
                added_by: d.added_by,
                collects_messages: d.collects_messages,
                collects_parts: d.collects_messages && d.collects_parts,
            })
            .collect(),
    })
}

/// Tells the account the version this machine runs, when the account
/// holds another for it. Returns whether it was sent. A machine the
/// account does not list is left alone. A version sent alone says that the
/// machine collects no messages, so the marks it has go with it.
pub fn announce_version(client: &Client) -> Result<bool, Error> {
    let _writing = writing_mark();
    let (record, api, this) = client.account_snapshot()?;
    let list = api.devices()?;
    remember(client, &record, &list)?;
    let Some(held) = list.devices.iter().find(|device| device.id == this) else {
        return Ok(false);
    };
    if held.chord_version == CHORD_VERSION {
        return Ok(false);
    }
    api.update_this_device(&UpdateDevice {
        chord_version: Some(CHORD_VERSION.to_string()),
        label: None,
        collects_messages: held.collects_messages.then_some(true),
        collects_parts: held.collects_parts.then_some(true),
    })?;
    Ok(true)
}

/// What a computer collects of the messages phones leave for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collects {
    Nothing,
    /// Those without images.
    Words,
    All,
}

/// Has the account say what this machine collects of the messages phones
/// leave for it, where it says otherwise. A machine the account does not
/// list is left alone. The two marks go together, since the account takes
/// one that is left out for a no.
pub(crate) fn mark_collects(
    api: &Api,
    this: &Id,
    collects: Collects,
) -> Result<(), account_api::Error> {
    let _writing = writing_mark();
    let list = api.devices()?;
    let held = list.devices.iter().find(|device| device.id == *this);
    let messages = collects != Collects::Nothing;
    let parts = collects == Collects::All;
    if held.is_some_and(|held| (held.collects_messages, held.collects_parts) != (messages, parts)) {
        api.update_this_device(&UpdateDevice {
            collects_messages: Some(messages),
            collects_parts: Some(parts),
            ..UpdateDevice::default()
        })?;
    }
    Ok(())
}

/// Held while this device's marks of collecting messages are read and
/// written again, which its version is written with.
static MARK: Mutex<()> = Mutex::new(());

fn writing_mark() -> MutexGuard<'static, ()> {
    MARK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Held while this device's label is read and written again, so that a new
/// account key taken up meanwhile does not put back the name a rename
/// replaced.
static LABEL: Mutex<()> = Mutex::new(());

pub(crate) fn writing_label() -> MutexGuard<'static, ()> {
    LABEL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Renames a device of the account, this one where `device` is none or its
/// own id, for every device of the account: its label is sealed again under
/// the newest epoch, bound to that device's id. Returns the name as the
/// others read it, without the space around it and cut to what a label
/// holds. A phone that has no epoch keys yet, as right after its pairing,
/// takes them up first. Another device that is gone answers
/// [`account_api::Error::NotFound`].
pub fn rename(
    client: &Client,
    device: Option<&Id>,
    name: &str,
) -> Result<Zeroizing<String>, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(account_api::Error::NotSent("a device without a name").into());
    }
    // Before the label is held: taking up a new key writes it too.
    if client.is_phone() && keys::held(client)?.epoch_keys().is_none() {
        keys::take_up(client)?;
    }
    let _writing = writing_label();
    let (record, api, this) = client.account_snapshot()?;
    let keys = record.epoch_keys().ok_or(Error::KeysNotHeld)?;
    let device = device.copied().unwrap_or(this);
    let label = seal_label(keys, record.id(), &device, name);
    let kept = open_label(keys, record.id(), &device, &label)?;
    let update = UpdateDevice {
        chord_version: None,
        label: Some(Bytes::from(label)),
        collects_messages: None,
        collects_parts: None,
    };
    if device == this {
        api.update_this_device(&update)?;
    } else {
        api.update_device(&device, &update)?;
    }
    Ok(Zeroizing::new(kept))
}

/// Writes `name` as this device's label where the label the account holds
/// for it opens under no key this machine holds, nor one it is yet to take
/// up: a label sealed under a newer epoch than its newest is left for the
/// keys to arrive. Answers whether it wrote.
pub fn mend_label(client: &Client, name: &str) -> Result<bool, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(false);
    }
    let _writing = writing_label();
    let (record, api, this) = client.account_snapshot()?;
    let keys = record.epoch_keys().ok_or(Error::KeysNotHeld)?;
    let list = api.devices()?;
    let Some(held) = list.devices.iter().find(|device| device.id == this) else {
        return Ok(false);
    };
    match open_label(keys, record.id(), &this, held.label.as_slice()) {
        Ok(_) => return Ok(false),
        Err(account_crypto::Error::UnknownEpoch(epoch)) if epoch > keys.latest().epoch() => {
            return Ok(false)
        }
        Err(_) => {}
    }
    api.update_this_device(&UpdateDevice {
        chord_version: None,
        label: Some(Bytes::from(seal_label(keys, record.id(), &this, name))),
        collects_messages: None,
        collects_parts: None,
    })?;
    Ok(true)
}

/// Removes another machine and remembers the intent, even on an uncertain
/// network outcome. A missing target is already removed. The caller may
/// offer a new account key for a lost machine; no rotation starts here.
/// Says whether the removal is signed: one that is not reaches the other
/// machines through the device list alone.
pub fn remove(client: &Client, device: &Id) -> Result<bool, Error> {
    client.with_account_api(|api, session, this| {
        let signer = session.with_record(|record, save| {
            if *device == this || record.device() == Some(device) {
                return Err(Error::ThisMachine);
            }
            let mut removed = RemovedDevices::default();
            removed.insert(*device);
            record.remember_removed(&removed);
            save(record)?;
            Signer::of(record, &this, client.store().folder()).ok_or(Error::KeysNotHeld)
        })?;
        Ok(account_removals::remove(api, &signer, session, device)?)
    })
}

/// Registers the current token's id with the held account key, then
/// removes the preceding id. Calling again after an uncertain answer is
/// safe: registration replaces this id's certificate, and a missing old
/// id counts as removed. No pairing is needed.
///
/// The record keeps its preceding id until both requests succeed, so an
/// interrupted run knows which id to remove. A pending registration for
/// another id than the token's, which may have succeeded with its answer
/// lost, is remembered as removed when it is replaced, its session dropped
/// or its keys retired, and deleted together with the preceding id, or on
/// the next call when this id is registered already. A later call can also
/// restore device keys dropped with a refused refresh. Names are never kept
/// here.
///
/// The record decides whether the answered registration stands: it does
/// only while its keys are still the pending ones, and otherwise the
/// answer is [`Error::Overtaken`] and the record stays as it was left.
/// `answer` must be the result of `ask` for this sign-in, `Held` or `Made`.
pub fn register_again(
    client: &Client,
    answer: &crate::account_keys::Keys,
    name: &str,
    platform: Platform,
) -> Result<(), Error> {
    if !matches!(
        answer,
        crate::account_keys::Keys::Held | crate::account_keys::Keys::Made
    ) {
        return Err(Error::KeysNotHeld);
    }
    client.with_account_api(|api, session, this| {
        let registration = session.with_record(|record, save| {
            if record.device() == Some(&this)
                && record.device_keys().is_some()
                && record.pending_device.is_none()
            {
                return Ok(None);
            }
            let key = record.key().ok_or(Error::KeysNotHeld)?;
            if record.epoch_keys().is_none() {
                return Err(Error::KeysNotHeld);
            }
            let trusted = record.trusted().ok_or(Error::KeysNotHeld)?;
            let secrets = key.derive(record.id());
            if secrets.aspk() != trusted.aspk {
                return Err(Error::KeysNotHeld);
            }
            let keys = match &record.pending_device {
                Some(pending) if pending.device == this => pending.keys.clone(),
                _ => {
                    record.supersede_pending();
                    let keys = record
                        .device_keys()
                        .map_or_else(DeviceKeys::generate, Clone::clone);
                    record.pending_device = Some(account_store::PendingDevice {
                        device: this,
                        keys: keys.clone(),
                    });
                    save(record)?;
                    keys
                }
            };
            let epochs = record.epoch_keys().ok_or(Error::KeysNotHeld)?;
            let registration = RegisterDevice {
                certificate: certify(
                    &secrets.ask,
                    record.id(),
                    &this,
                    &keys.dsk_public(),
                    &keys.dxk_public(),
                    crate::account_signin::now(),
                ),
                platform,
                chord_version: CHORD_VERSION.to_string(),
                label: Bytes::from(seal_label(epochs, record.id(), &this, name)),
                collects_messages: false,
                collects_parts: false,
            };
            Ok::<_, Error>(Some(registration))
        })?;
        // Deletes the preceding id and every replaced registration, a
        // missing one counting as deleted. This id is registered by then,
        // so it signs the removals.
        let remove = |old: Option<Id>| -> Result<(), Error> {
            let (superseded, signer) = session.with_record(|record, _| {
                (
                    record.superseded.clone(),
                    Signer::of(record, &this, client.store().folder()),
                )
            });
            let signer = signer.ok_or(Error::Overtaken)?;
            for gone in old.iter().chain(&superseded).filter(|gone| **gone != this) {
                account_removals::remove(api, &signer, session, gone)?;
            }
            Ok(())
        };
        let Some(registration) = registration else {
            // Registered already, perhaps by the build before, which keeps
            // the replaced registrations without deleting them.
            if session.with_record(|record, _| !record.superseded.is_empty()) {
                remove(None)?;
                session.with_record(|record, _| record.superseded.clear());
            }
            return Ok(());
        };
        let registered = api.register_device(&registration)?;
        if registered.id != this || registered.certificate != registration.certificate {
            return Err(
                account_api::Error::Invalid("a device other than the one registered").into(),
            );
        }
        let old = session.with_record(|record, save| {
            let old = record.device().copied().filter(|old| *old != this);
            if let Some(old) = old {
                let mut removed = RemovedDevices::default();
                removed.insert(old);
                record.remember_removed(&removed);
                save(record)?;
            }
            Ok::<_, Error>(old)
        })?;
        remove(old)?;
        session.with_record(|record, _| match record.pending_device.take() {
            Some(pending) if pending.device == this => {
                if !record.known.is_empty() {
                    record.known.insert(this, pending.keys.dsk_public());
                }
                record.set_device(this, pending.keys);
                record.superseded.clear();
                Ok(())
            }
            other => {
                record.pending_device = other;
                Err(Error::Overtaken)
            }
        })
    })
}

#[cfg(test)]
mod tests;
