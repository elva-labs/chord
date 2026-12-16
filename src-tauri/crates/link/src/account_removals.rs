//! Writing the account's signed removals: every device this one removes is
//! named in a statement signed with its DSK, which goes to the API with the
//! removal itself and which every other device verifies, as
//! [`RemovalLog`](crate::account_crypto::removals::RemovalLog) does.
//!
//! A statement continues the log this machine holds, read on from what it
//! kept. The API refuses one that does not continue its own log with
//! `409 devices_changed` and removes nothing, so the log is read again and
//! the statement signed again.
//!
//! Where the server's log is not the one this machine holds, or leaves out
//! a removal another device holds, nothing is signed: a second statement
//! that verifies at the same place would fork the log of every device that
//! took it, and a server can bring that about by showing an earlier head.
//! The removal is then asked for without a statement, so a machine whose
//! log forked can still remove a device, and the others learn of it from
//! the device list.

use std::path::{Path, PathBuf};

use crate::account_api::{ApiClient, Error};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::removals::{sign_removal, statement_hash};
use crate::account_crypto::wire::{
    DeviceList, Id, RemovalHead, RemovalStatement, RemoveDevice, SignOutEverywhere,
};
use crate::account_keys::held_removals::{self, Reader};
use crate::account_signin::now;
use crate::account_store::Account;

/// How many times a removal is tried at most, each time with the log read
/// again.
const ATTEMPTS: u32 = 3;

/// The device that signs: the one the caller's token is for, the keys it is
/// registered with, and what it reads the log by.
pub struct Signer {
    keys: DeviceKeys,
    reader: Reader,
    /// The app's folder, where the removals this machine holds are kept.
    folder: PathBuf,
}

impl Signer {
    /// The signer of `record`, kept in `folder`, as `this`, the token's
    /// device, or `None` when the record holds no keys for it or trusts no
    /// account key. A registration whose answer is still out may have gone
    /// through, so its keys count.
    pub fn of(record: &Account, this: &Id, folder: &Path) -> Option<Self> {
        let keys = match &record.pending_device {
            Some(pending) if pending.device == *this => &pending.keys,
            _ if record.device() == Some(this) => record.device_keys()?,
            _ => return None,
        };
        Some(Signer {
            keys: keys.clone(),
            reader: Reader {
                account: *record.id(),
                device: *this,
                aspk: record.trusted()?.aspk.clone(),
                removed_here: record.removed().iter().copied().collect(),
            },
            folder: folder.to_path_buf(),
        })
    }

    /// The head to sign the removal of `removing` after: that of the log
    /// this machine holds, when it is the server's as `list` gives it.
    /// `None` when they differ, while a removal is withheld, and when a
    /// removal names this machine, whose statements do not count then.
    fn head(
        &self,
        api: &ApiClient<'_>,
        list: &DeviceList,
        removing: &[Id],
    ) -> Result<Option<RemovalHead>, Error> {
        let mut reader = self.reader.clone();
        reader.removed_here.extend(removing);
        let log =
            held_removals::read(api, &self.folder, &reader, list).map_err(|error| match error {
                // Not to be read as the device to remove being gone.
                Error::NotFound => Error::Invalid("no removal log"),
                error => error,
            })?;
        Ok(log
            .filter(|log| log.head() == list.removals && !log.removes(&reader.device))
            .map(|log| log.head()))
    }

    fn sign(&self, head: &RemovalHead, removed: &Id) -> RemovalStatement {
        sign_removal(
            &self.keys,
            &self.reader.account,
            head,
            removed,
            &self.reader.device,
            now(),
        )
    }

    /// Statements that this device removes each of `devices`, the first
    /// after `head` and each after the one before it. This device is
    /// removed last, since a removed device's statements do not count.
    fn sign_all(&self, head: &RemovalHead, devices: &[Id]) -> Vec<RemovalStatement> {
        let (this, others): (Vec<Id>, Vec<Id>) = devices
            .iter()
            .partition(|device| **device == self.reader.device);
        let mut head = *head;
        others
            .iter()
            .chain(&this)
            .map(|device| {
                let statement = self.sign(&head, device);
                head = statement.head(statement_hash(&self.reader.account, &statement));
                statement
            })
            .collect()
    }
}

/// Signs the removal of `device` after the log's head and has `send` make
/// the request that carries it, or the request without a statement when
/// none is to be signed.
pub fn with_removal<T>(
    api: &ApiClient<'_>,
    signer: &Signer,
    device: &Id,
    send: impl Fn(Option<RemovalStatement>) -> Result<T, Error>,
) -> Result<T, Error> {
    let api = api.asking_once();
    until_taken(
        || {
            let list = api.devices()?;
            let head = signer.head(&api, &list, &[*device])?;
            Ok(head.map(|head| signer.sign(&head, device)))
        },
        send,
    )
}

/// Removes `device`, another than the signer's, with a signed removal where one
/// may be signed.
pub fn remove(api: &ApiClient<'_>, signer: &Signer, device: &Id) -> Result<(), Error> {
    with_removal(api, signer, device, |removal| {
        api.remove_device(device, &RemoveDevice { removal })
    })
}

/// Removes the caller's own device, with a signed removal when `signer`
/// holds its keys. The machine forgets its keys and tokens whatever comes
/// of this, so a removal the API did not take signed is asked for once more
/// without the statement: the device is better gone with no statement than
/// left registered. A server that was not reached is not asked again.
pub fn remove_this(api: &ApiClient<'_>, signer: Option<&Signer>) -> Result<(), Error> {
    if let Some(signer) = signer {
        let signed = with_removal(api, signer, &signer.reader.device, |removal| {
            api.remove_this_device(&RemoveDevice { removal })
        });
        match signed {
            Err(
                Error::DevicesChanged
                | Error::DeviceRequired
                | Error::BadRequest
                | Error::Invalid(_)
                | Error::Server(_)
                | Error::Status(_),
            ) => {}
            settled => return settled,
        }
    }
    api.remove_this_device(&RemoveDevice::default())
}

/// Signs every device out, with a signed removal of each device listed when
/// `signer` holds this device's keys.
pub fn sign_out_everywhere(api: &ApiClient<'_>, signer: Option<&Signer>) -> Result<(), Error> {
    let Some(signer) = signer else {
        return api.sign_out_everywhere(&SignOutEverywhere::default());
    };
    until_taken(
        || {
            let list = api.devices()?;
            let devices: Vec<Id> = list.devices.iter().map(|device| device.id).collect();
            let head = signer.head(api, &list, &[])?;
            Ok(head.map(|head| signer.sign_all(&head, &devices)))
        },
        |removals| {
            api.sign_out_everywhere(&SignOutEverywhere {
                removals: removals.unwrap_or_default(),
            })
        },
    )
}

/// Has `send` make the request with what `sign` signs, again while the API
/// says the log or the devices moved since they were read, at most
/// [`ATTEMPTS`] times. Where `sign` signs nothing at the last of them
/// either, the request goes without a statement. A log that moved between
/// the two reads of one attempt signs nothing too, and is read again.
fn until_taken<S, T>(
    sign: impl Fn() -> Result<Option<S>, Error>,
    send: impl Fn(Option<S>) -> Result<T, Error>,
) -> Result<T, Error> {
    for _ in 1..ATTEMPTS {
        let Some(signed) = sign()? else { continue };
        match send(Some(signed)) {
            Err(Error::DevicesChanged) => {}
            settled => return settled,
        }
    }
    send(sign()?)
}

#[cfg(test)]
mod tests;
