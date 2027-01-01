//! The signed removals this machine holds, read for a new account key,
//! which goes to no device they name and is not made while the server
//! withholds one, and for a removal this machine signs, which continues
//! them.
//!
//! The relay's client and a host on this machine each keep the removals
//! they took, with the heads other devices said they hold that the log had
//! not reached. The collector of messages keeps those it read. They may run in another process than the one that reads
//! them here, so what they kept is read from the disk.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

use super::{not_held, Error};
use crate::account_api::{self as api, Api, ApiClient};
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::rotation::RemovedDevices;
use crate::account_crypto::wire::{DeviceList, Id, RemovalStatement, SigningPublicKey};
use crate::account_store::{self as store, AccountStore};
use crate::relay_client::{
    carried, chain_between, host_removals_path, load_removals, mail_removals_path,
    read_log_with_own, removals_path, save_removals, KeptRemovals, Peers,
};

/// How many removals one request reads.
const PAGE: u32 = 100;

/// Include removals from every local reader, even the unverifiable
/// prefix a machine that joined after a rotation may hold.
pub(super) fn seen(store: &AccountStore, record: &store::Account) -> RemovedDevices {
    let mut removed = record.removed().clone();
    for path in [removals_path, host_removals_path, mail_removals_path] {
        if let Some(kept) = load_removals(&path(store.folder()), record.id()) {
            for id in kept.log.removed() {
                removed.insert(*id);
            }
        }
    }
    removed
}

/// The devices a new account key leaves out, whatever the device list says.
pub(super) struct Removed {
    pub devices: RemovedDevices,
    /// Those of `devices` only a removal this machine cannot verify names.
    pub unverified: BTreeSet<Id>,
}

/// The device that reads the log, and what it reads it under.
#[derive(Clone)]
pub(crate) struct Reader {
    pub account: Id,
    /// The device this machine is now: what was kept for another is left
    /// aside.
    pub device: Id,
    /// The ASPK this machine trusts.
    pub aspk: SigningPublicKey,
    /// The devices this machine removed itself, whose word on the log does
    /// not count.
    pub removed_here: BTreeSet<Id>,
    /// The last removal this machine signed that the account took.
    pub own: Option<RemovalStatement>,
}

/// Every device a new account key leaves out whatever `list` says: those
/// this machine removed itself and those a signed removal names, in the
/// account's log read past what this machine holds of it.
///
/// [`Error::RemovalWithheld`] when that log does not reach a head this
/// machine kept, or one that a device of `list` said it holds.
pub(super) fn removed(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    list: &DeviceList,
) -> Result<Removed, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    let device = *record.device().ok_or_else(not_held)?;
    let reader = Reader {
        account: *account,
        device,
        aspk: record.trusted().ok_or_else(not_held)?.aspk.clone(),
        removed_here: record.removed().iter().copied().collect(),
        own: record.signed_removals().taken(&device).cloned(),
    };
    let log = read(api, store.folder(), &reader, list)?.ok_or(Error::RemovalWithheld)?;
    let here = record.removed();
    let mut devices = here.clone();
    for device in log.removed() {
        devices.insert(*device);
    }
    let unverified = log.unverified().copied();
    Ok(Removed {
        devices,
        unverified: unverified.filter(|device| !here.contains(device)).collect(),
    })
}

/// The account's log read past what this machine holds of it under
/// `folder`, or `None` while a removal is withheld: the log the server
/// gives does not reach a head this machine kept, the last removal it
/// signed, or a head that a device of `list` said it holds.
pub(crate) fn read(
    api: &ApiClient<'_>,
    folder: &Path,
    reader: &Reader,
    list: &DeviceList,
) -> Result<Option<RemovalLog>, api::Error> {
    Ok(read_under(api, folder, reader, list)?.map(|(log, _)| log))
}

/// [`read`], with the log kept under `folder` before it is answered, so that
/// no later answer of the server's takes back a removal seen once.
pub(crate) fn read_and_keep(
    api: &ApiClient<'_>,
    folder: &Path,
    reader: &Reader,
    list: &DeviceList,
) -> Result<Option<RemovalLog>, api::Error> {
    let Some((log, aspks)) = read_under(api, folder, reader, list)? else {
        return Ok(None);
    };
    keep(folder, reader, &log, aspks)
        .map_err(|_| api::Error::Invalid("the removals could not be kept"))?;
    Ok(Some(log))
}

/// Keeps `log` with what the collector kept before: the longer of the two
/// where one goes on from the other, and every device either removed.
fn keep(
    folder: &Path,
    reader: &Reader,
    log: &RemovalLog,
    aspks: Vec<SigningPublicKey>,
) -> std::io::Result<()> {
    // Two visits of this process may have read different answers.
    static KEEPING: Mutex<()> = Mutex::new(());
    let _keeping = KEEPING.lock().unwrap_or_else(|e| e.into_inner());
    let path = mail_removals_path(folder);
    let before = load_removals(&path, &reader.account);
    let mut next = KeptRemovals {
        log: log.clone(),
        device: reader.device,
        aspks,
        wanted: Default::default(),
    };
    if let Some(before) = &before {
        let (longer, other) = match before.log.holds(&log.head()) {
            true if before.device == reader.device => (&before.log, log),
            _ => (log, &before.log),
        };
        // One this log does not have stands under keys that no longer do.
        let others = other.removed().filter(|device| !longer.removes(device));
        let others: Vec<Id> = others.copied().collect();
        let unverified = longer.unverified().chain(&others).copied();
        next.log = RemovalLog::from_parts(
            longer.hashes().to_vec(),
            longer.removed().chain(&others).copied(),
        )
        .with_unverified(unverified);
    }
    let nothing = before.is_none() && next.log == RemovalLog::default();
    if nothing || before.as_ref() == Some(&next) {
        return Ok(());
    }
    save_removals(&path, &reader.account, &next)
}

/// The log as [`read`] says, and the ASPKs it was read under.
fn read_under(
    api: &ApiClient<'_>,
    folder: &Path,
    reader: &Reader,
    list: &DeviceList,
) -> Result<Option<(RemovalLog, Vec<SigningPublicKey>)>, api::Error> {
    let kept = kept(api, folder, reader)?;
    let mut aspks = vec![reader.aspk.clone()];
    for earlier in kept.iter().flat_map(|kept| &kept.aspks) {
        if !aspks.contains(earlier) {
            aspks.push(earlier.clone());
        }
    }
    let mut log = kept
        .iter()
        .map(|kept| &kept.log)
        .max_by_key(|log| log.head().seq)
        .cloned()
        .unwrap_or_else(RemovalLog::default);
    let holds_own = read_log_with_own(
        |after| api.removals(after, Some(PAGE)),
        (&reader.account, &reader.device),
        &aspks,
        &mut log,
        list,
        reader.own.clone(),
    )?;

    let peers = Peers::new(
        &reader.account,
        &reader.aspk,
        list,
        log,
        reader.removed_here.iter().copied(),
    );
    let log = peers.removals();
    let withheld = !holds_own
        || kept.iter().any(|kept| {
            !log.holds(&kept.log.head())
                || kept
                    .wanted
                    .iter()
                    .any(|(from, head)| peers.counted(from).is_some() && !log.holds(head))
        });
    Ok((!withheld).then(|| (log.clone(), aspks)))
}

/// What the relay's client, a host and the collector of messages kept under `folder` for this machine
/// as the device it is now, where the ASPK they stand under leads to the
/// one trusted. Removals from before the account was reset or this machine
/// signed in again are left aside, as [`carried`] says.
fn kept(
    api: &ApiClient<'_>,
    folder: &Path,
    reader: &Reader,
) -> Result<Vec<KeptRemovals>, api::Error> {
    let (device, aspk) = (&reader.device, &reader.aspk);
    let mut standing = Vec::new();
    for path in [removals_path, host_removals_path, mail_removals_path].map(|path| path(folder)) {
        let Some(mut kept) = load_removals(&path, &reader.account) else {
            continue;
        };
        let newer = match kept.aspks.first() {
            Some(from) if from == aspk => Some(Vec::new()),
            Some(from) if kept.device == *device => {
                let keys = api.account_keys(None)?;
                chain_between(from, aspk, &reader.account, &keys.rotations)
            }
            _ => None,
        };
        if let Some(aspks) = carried((&kept.device, &kept.aspks), device, newer.as_deref()) {
            kept.aspks = aspks;
            standing.push(kept);
        }
    }
    Ok(standing)
}
