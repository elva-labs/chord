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
//! A machine signs one statement for each place in the log. A second that
//! verifies would fork the log of every device that took it, and a server
//! can ask for one by showing an earlier head, or by dropping a statement
//! or the answer to it. So each is kept in the account's record before it
//! is sent, the same one is sent again while the log stands where it did,
//! and one the account took is part of the log this machine holds from then
//! on (see [`SignedRemovals`]).
//!
//! Where the server's log is not the one this machine holds, or leaves out
//! a removal another device holds, nothing is signed. The removal is then
//! asked for without a statement, so a machine whose log forked can still
//! remove a device, and the others learn of it from the device list.

use std::path::{Path, PathBuf};

use crate::account_api::{ApiClient, Error};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::removals::{sign_removal, RemovalLog};
use crate::account_crypto::wire::{
    DeviceList, Id, RemovalHead, RemovalStatement, RemoveDevice, SignOutEverywhere,
};
use crate::account_keys::held_removals::{self, Reader};
use crate::account_signin::now;
use crate::account_signin::session::Session;
use crate::account_store::signed::{head_after, SignedRemovals};
use crate::account_store::{Account, AccountStore, Change};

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
                own: None,
            },
            folder: folder.to_path_buf(),
        })
    }

    /// The log this machine holds, read on from what it kept, while it
    /// removes `removing`. `None` while a removal is withheld.
    fn held(
        &self,
        api: &ApiClient<'_>,
        ledger: &dyn Ledger,
        list: &DeviceList,
        removing: &[Id],
    ) -> Result<Option<RemovalLog>, Error> {
        let mut reader = self.reader.clone();
        reader.removed_here.extend(removing);
        ledger.with(&mut |signed| {
            reader.own = signed.taken(&reader.device).cloned();
            false
        })?;
        held_removals::read(api, &self.folder, &reader, list)
    }

    /// The log this machine holds, when the server's as `list` gives it is
    /// the same. `None` when they differ, while a removal is withheld, and
    /// when a removal names this machine, whose statements do not count
    /// then.
    fn log(
        &self,
        api: &ApiClient<'_>,
        ledger: &dyn Ledger,
        list: &DeviceList,
        removing: &[Id],
    ) -> Result<Option<RemovalLog>, Error> {
        let log = self.held(api, ledger, list, removing)?;
        Ok(log.filter(|log| log.head() == list.removals && !log.removes(&self.reader.device)))
    }

    /// Whether the log this machine holds has a verified removal of
    /// `device`.
    fn holds_removal(
        &self,
        api: &ApiClient<'_>,
        ledger: &dyn Ledger,
        device: &Id,
    ) -> Result<bool, Error> {
        let list = api.devices()?;
        let log = self.held(api, ledger, &list, &[*device])?;
        Ok(log.is_some_and(|log| log.removes_verified(device)))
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
                head = head_after(&self.reader.account, &statement);
                statement
            })
            .collect()
    }
}

/// Where the statements this machine signed are kept: the account's record,
/// which the caller may hold locked.
pub trait Ledger {
    /// Runs `act` on them, and saves them when it says they changed.
    fn with(&self, act: &mut dyn FnMut(&mut SignedRemovals) -> bool) -> Result<(), Error>;
}

/// The record of a session, whose lock is held.
impl Ledger for Session<'_> {
    fn with(&self, act: &mut dyn FnMut(&mut SignedRemovals) -> bool) -> Result<(), Error> {
        self.with_record(|record, save| {
            if act(record.signed_removals_mut()) {
                save(record)?;
            }
            Ok(())
        })
    }
}

/// The record of an account in the store, locked for each change.
impl Ledger for (&AccountStore, Id) {
    fn with(&self, act: &mut dyn FnMut(&mut SignedRemovals) -> bool) -> Result<(), Error> {
        let (store, account) = self;
        store.update_waiting(account, |record| {
            Ok::<_, Error>(if act(record.signed_removals_mut()) {
                Change::Save(())
            } else {
                Change::Leave(())
            })
        })?;
        Ok(())
    }
}

/// What one attempt came to sign.
enum Signed {
    /// These, kept and not yet sent.
    Statements(Vec<RemovalStatement>),
    /// Nothing, and the log may be another when it is read again.
    NotNow,
    /// Nothing, whatever the log is.
    Nothing,
    /// Nothing before this one, signed for the same place in the log for
    /// another device than those to remove now, is taken.
    After(Box<RemovalStatement>),
}

impl Signer {
    /// The statements that remove `removing` after the head of `log`, kept
    /// before they are returned: those signed for that place before, and
    /// new ones after them.
    fn next(
        &self,
        ledger: &dyn Ledger,
        log: &RemovalLog,
        removing: Option<&[Id]>,
    ) -> Result<Signed, Error> {
        let (account, this) = (&self.reader.account, &self.reader.device);
        let mut next = Signed::Nothing;
        ledger.with(&mut |signed| {
            let settled = signed.settle(account, this, log);
            let Some(removing) = removing else {
                return settled;
            };
            let before = signed.sent(this);
            if let (Some(first), [device]) = (before.first(), removing) {
                next = if first.removed == *device {
                    Signed::Statements(vec![first.clone()])
                } else {
                    Signed::After(Box::new(first.clone()))
                };
                return settled;
            }
            let left: Vec<Id> = removing
                .iter()
                .filter(|device| !before.iter().any(|signed| signed.removed == **device))
                .copied()
                .collect();
            let fits = before
                .iter()
                .all(|signed| removing.contains(&signed.removed))
                // This machine's own removal ends what it can sign.
                && (left.is_empty() || !before.iter().any(|signed| signed.removed == *this));
            if let (Some(first), false) = (before.first(), fits) {
                next = Signed::After(Box::new(first.clone()));
                return settled;
            }
            let head = before
                .last()
                .map_or(log.head(), |last| head_after(account, last));
            let mut statements = before.to_vec();
            statements.extend(self.sign_all(&head, &left));
            signed.keep(statements.clone());
            next = Signed::Statements(statements);
            true
        })?;
        Ok(next)
    }
}

/// Makes the request `send` makes, with a signed removal of each device
/// `pick` names from the device list, or with none when none may be signed.
/// `pick` answers `None` for a request the account would not take a
/// statement with. Says whether the request was signed.
///
/// It is made again while the API says the log or the devices moved since
/// they were read, at most [`ATTEMPTS`] times. A log that moved between the
/// two reads of one attempt signs nothing, and is read again.
fn request<T>(
    api: &ApiClient<'_>,
    signer: &Signer,
    ledger: &dyn Ledger,
    pick: impl Fn(&DeviceList) -> Result<Option<Vec<Id>>, Error>,
    send: impl Fn(Vec<RemovalStatement>) -> Result<T, Error>,
) -> Result<(T, bool), Error> {
    let sign = || {
        let list = api.devices()?;
        let removing = pick(&list)?;
        let log = signer.log(api, ledger, &list, removing.as_deref().unwrap_or_default())?;
        let Some(log) = log else {
            return Ok((list, Signed::NotNow));
        };
        // A statement that could not be kept is not sent.
        let next = signer
            .next(ledger, &log, removing.as_deref())
            .unwrap_or_else(|error| {
                eprintln!("keeping a signed removal: {error}");
                Signed::Nothing
            });
        Ok((list, next))
    };
    let mut moved = false;
    for _ in 0..ATTEMPTS {
        let (list, next) = sign().map_err(|error| match error {
            // Not to be read as the device to remove being gone.
            Error::NotFound => Error::Invalid("no device list or removal log"),
            error => error,
        })?;
        moved = false;
        match next {
            Signed::Statements(statements) => match send(statements.clone()) {
                Err(Error::DevicesChanged) => moved = true,
                Err(error) => return Err(error),
                Ok(answer) => {
                    took(ledger, &statements);
                    return Ok((answer, true));
                }
            },
            Signed::After(first) => {
                if !signer.finish(api, ledger, &list, &first) {
                    break;
                }
            }
            Signed::NotNow => {}
            Signed::Nothing => break,
        }
    }
    if moved {
        return Err(Error::DevicesChanged);
    }
    Ok((send(Vec::new())?, false))
}

fn took(ledger: &dyn Ledger, statements: &[RemovalStatement]) {
    let kept = ledger.with(&mut |signed| {
        signed.took(statements);
        true
    });
    if let Err(error) = kept {
        // It stays among those sent, and is settled against the log.
        eprintln!("keeping a removal the account took: {error}");
    }
}

impl Signer {
    /// Asks again for the removal `first` was signed for, which this machine
    /// was told to make and which is in the way of another. Says whether the
    /// log is to be read again.
    fn finish(
        &self,
        api: &ApiClient<'_>,
        ledger: &dyn Ledger,
        list: &DeviceList,
        first: &RemovalStatement,
    ) -> bool {
        let device = &first.removed;
        if *device == self.reader.device
            || !self.reader.removed_here.contains(device)
            || !list.devices.iter().any(|listed| listed.id == *device)
        {
            return false;
        }
        let removal = Some(first.clone());
        match api.remove_device(device, &RemoveDevice { removal }) {
            Ok(()) => {
                took(ledger, std::slice::from_ref(first));
                true
            }
            Err(error) => error == Error::DevicesChanged,
        }
    }
}

/// Has `send` make a request that removes `device`, with a signed removal of
/// it where one may be signed and `takes` says the account would take it.
/// Says whether it was signed.
pub fn with_removal<T>(
    api: &ApiClient<'_>,
    signer: &Signer,
    ledger: &dyn Ledger,
    device: &Id,
    takes: impl Fn(&DeviceList) -> Result<bool, Error>,
    send: impl Fn(Option<RemovalStatement>) -> Result<T, Error>,
) -> Result<(T, bool), Error> {
    request(
        &api.asking_once(),
        signer,
        ledger,
        |list| Ok(takes(list)?.then(|| vec![*device])),
        |statements| send(statements.into_iter().next()),
    )
}

/// Removes `device`, another than the signer's, with a signed removal where
/// one may be signed. Says whether the removal is signed. A device that is
/// not listed counts as removed, and as signed only when the log this
/// machine holds has a verified removal of it: the server may hide the
/// device, or have removed it unsigned with the answer lost.
pub fn remove(
    api: &ApiClient<'_>,
    signer: &Signer,
    ledger: &dyn Ledger,
    device: &Id,
) -> Result<bool, Error> {
    let answer = with_removal(
        api,
        signer,
        ledger,
        device,
        |list| Ok(list.devices.iter().any(|listed| listed.id == *device)),
        |removal| api.remove_device(device, &RemoveDevice { removal }),
    );
    match answer {
        Ok(((), signed)) => Ok(signed),
        Err(Error::NotFound) => Ok(signer
            .holds_removal(&api.asking_once(), ledger, device)
            .unwrap_or_else(|error| {
                eprintln!("reading whether a removal is signed: {error}");
                false
            })),
        Err(error) => Err(error),
    }
}

/// Removes the caller's own device, with a signed removal when `signer`
/// holds its keys and one may be signed. The machine forgets its keys and
/// tokens whatever comes of this, so a removal the API did not take signed
/// is asked for once more without the statement: the device is better gone
/// with no statement than left registered. A server that was not reached is
/// not asked again.
pub fn remove_this(
    api: &ApiClient<'_>,
    signer: Option<&Signer>,
    ledger: &dyn Ledger,
) -> Result<(), Error> {
    if let Some(signer) = signer {
        let signed = with_removal(
            api,
            signer,
            ledger,
            &signer.reader.device,
            |_| Ok(true),
            |removal| api.remove_this_device(&RemoveDevice { removal }),
        );
        match signed {
            Err(
                Error::DevicesChanged
                | Error::DeviceRequired
                | Error::BadRequest
                | Error::Invalid(_)
                | Error::Server(_)
                | Error::Status(_),
            ) => {}
            settled => return settled.map(drop),
        }
    }
    api.remove_this_device(&RemoveDevice::default())
}

/// Signs every device out, with a signed removal of each device listed when
/// `signer` holds this device's keys and they may be signed.
pub fn sign_out_everywhere(
    api: &ApiClient<'_>,
    signer: Option<&Signer>,
    ledger: &dyn Ledger,
) -> Result<(), Error> {
    let Some(signer) = signer else {
        return api.sign_out_everywhere(&SignOutEverywhere::default());
    };
    request(
        api,
        signer,
        ledger,
        |list| Ok(Some(list.devices.iter().map(|device| device.id).collect())),
        |removals| api.sign_out_everywhere(&SignOutEverywhere { removals }),
    )
    .map(drop)
}

#[cfg(test)]
mod tests;
