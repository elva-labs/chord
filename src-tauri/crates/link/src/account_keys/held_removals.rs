//! The signed removals this machine holds, read for a new account key,
//! which goes to no device they name and is not made while the server
//! withholds one, and for a removal this machine signs, which continues
//! them.
//!
//! The relay's client and a host on this machine each keep the removals
//! they took, with the heads other devices said they hold that the log had
//! not reached. They may run in another process than the one that reads
//! them here, so what they kept is read from the disk.

use std::collections::BTreeSet;
use std::path::Path;

use super::{not_held, Error};
use crate::account_api::{self as api, Api, ApiClient};
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::rotation::RemovedDevices;
use crate::account_crypto::wire::{DeviceList, Id, RemovalStatement, SigningPublicKey};
use crate::account_store::{self as store, AccountStore};
use crate::relay_client::{
    carried, chain_between, host_removals_path, load_removals, read_log_with_own, removals_path,
    KeptRemovals, Peers,
};

/// How many removals one request reads.
const PAGE: u32 = 100;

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
    Ok((!withheld).then(|| log.clone()))
}

/// What the relay's client and a host kept under `folder` for this machine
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
    for path in [removals_path(folder), host_removals_path(folder)] {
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
