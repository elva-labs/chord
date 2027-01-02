//! A new account key: made on one machine, taken up on the others.
//!
//! # Making it
//!
//! [`plan`] reads the device list and works out which machines keep the
//! key: every one whose certificate verifies against the ASPK this machine
//! trusts and that neither this machine nor a signed removal it holds
//! removed. No new key is made while the server withholds a removal (see
//! [`held_removals`]). It names each machine by
//! its label and the time in its certificate, which the server cannot
//! change, for the user to confirm. [`make`] takes out the machines the
//! user took out, generates the key, the epoch key one higher and the
//! request, and sends it with the devices version the list was read at.
//!
//! The new key, its epoch key, the machines left out and the request are
//! saved as a pending rotation before the request is sent, so that the key
//! is in the keychain whenever the account may hold it. The pending
//! rotation is settled, in one save, from the answer or from a later read
//! of the account's keys:
//!
//! - The account's chain has the statement this machine made: the new key,
//!   its chain end and the epoch keys are taken, the machines left out are
//!   remembered as removed, the key is marked to be shown once, as the
//!   first key is (see [`super::show`]), and the records are marked to be
//!   written again under the new epoch (see
//!   [`crate::account_sync::engine::Engine::rewrite`]).
//! - The account still holds the keys the rotation replaces: the request
//!   is sent again. Refused, as on `409 devices_changed`, and with the keys
//!   still the old ones when read after, it never applies, and the pending
//!   rotation is dropped; [`make`] then goes on with the plan confirmed.
//! - A removal names a machine the request seals the key to or certifies:
//!   the request is not sent again. The account's keys are read, and while
//!   they are still the ones it replaces the pending rotation is dropped.
//!   The removal moved the devices version, so a copy of the request still
//!   on its way is refused.
//! - The account holds other keys at the new epoch or past it: another
//!   machine made a new key first, and the pending rotation is dropped.
//!
//! A crash, a lost answer or a failed save after the account took the new
//! key so leaves the key pending in the keychain, and the next read of
//! the account's keys takes it.
//!
//! A read of the keys while [`make`] sends leaves the request to it. The
//! same request sent from another process beside it is applied once; the
//! one refused finds the rotation settled and the new key in the record,
//! and answers it as made.
//!
//! # Taking it up
//!
//! Every other machine learns of the new epoch from the feed or the next
//! time it asks for the account's keys. [`take_up`] verifies the chain of
//! statements from the ASPK the machine trusts, opens the key sealed to
//! its exchange key, checks that it derives the chain's last ASPK, and
//! keeps the key, the chain end and the epoch keys in one save. A key
//! sealed for an earlier epoch is a later rotation that left this machine
//! out: it reads as removed. Afterwards the machine writes its label again
//! under the new epoch; until then others read it under the older one.

use zeroize::Zeroizing;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::{held_removals, not_held, Error};
use crate::account_api::{self as api, Api};
use crate::account_crypto::envelope::{open_label, seal_label};
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::{self, ChainEnd, LeftOut, RemovedDevices, RotationPlan};
use crate::account_crypto::wire::{AccountKeys, Bytes, Id, RotateKeys, UpdateDevice};
use crate::account_devices;

use crate::account_signin::Client;
use crate::account_store::{self as store, AccountStore, Change, PendingRotation};

/// The machines a new key goes to, as the user confirms them.
#[derive(Debug, Clone)]
pub struct Plan {
    account: Id,
    plan: RotationPlan,
    pub machines: Vec<PlanMachine>,
    pub device_proof: bool,
}

impl Plan {
    /// The devices version of the list it was made from.
    pub fn devices_version(&self) -> u64 {
        self.plan.devices_version()
    }
}

/// One machine of the account, as the plan has it.
#[derive(Clone, PartialEq, Eq)]
pub struct PlanMachine {
    pub id: Id,
    /// Its name, none when its label does not open.
    pub label: Option<Zeroizing<String>>,
    /// The time in its certificate, in seconds since the Unix epoch.
    pub added: u64,
    pub current: bool,
    /// Why it gets no key, none when it keeps it.
    pub left_out: Option<LeftOut>,
    /// Whether it is left out for a removal this machine cannot verify.
    pub unverified: bool,
}

impl std::fmt::Debug for PlanMachine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanMachine")
            .field("id", &self.id)
            .field("added", &self.added)
            .field("current", &self.current)
            .field("left_out", &self.left_out)
            .field("unverified", &self.unverified)
            .finish_non_exhaustive()
    }
}

/// Steps 1 to 4 of a new key: the device list read, each certificate
/// verified, the machines this one removed and those a signed removal names
/// left out. This machine must be among those kept, and is told
/// [`Error::Removed`] when a removal names it.
pub fn plan(client: &Client) -> Result<Plan, Error> {
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    let trusted = record.trusted().ok_or_else(not_held)?;
    let keys = record.epoch_keys().ok_or_else(not_held)?;
    if record.needs_setup() || record.key().is_none() || record.device() != Some(&this) {
        return Err(not_held());
    }
    let list = api.devices()?;
    let device_proof = list.rotation_device_proof.unwrap_or_default();
    account_devices::remember(client, &record, &list)?;
    let removed = held_removals::removed(&api, client.store(), &account, &list)?;
    if removed.devices.contains(&this) {
        return Err(Error::Removed);
    }
    let plan = rotation::plan(&trusted.aspk, &account, &list, &removed.devices);
    if !plan.keep().iter().any(|cert| cert.device_id == this) {
        return Err(not_held());
    }
    let machines = list
        .devices
        .iter()
        .map(|device| {
            let left_out = plan
                .left_out()
                .iter()
                .find(|(id, _)| *id == device.id)
                .map(|(_, why)| *why);
            PlanMachine {
                id: device.id,
                label: open_label(keys, &account, &device.id, device.label.as_slice())
                    .ok()
                    .map(Zeroizing::new),
                added: device.certificate.created,
                current: device.id == this,
                left_out,
                unverified: left_out == Some(LeftOut::Removed)
                    && removed.unverified.contains(&device.id),
            }
        })
        .collect();
    Ok(Plan {
        account,
        plan,
        machines,
        device_proof,
    })
}

/// Steps 5 to 10 of a new key, once the user confirmed `plan` with the
/// machines in `take_out` taken out. This machine cannot be taken out.
/// `now` is the time of the statement, in seconds since the Unix epoch.
///
/// A new key made here before and still pending is settled first. When
/// the account turns out to hold it, that key is the one made: if it left
/// out the machines confirmed now, of those the plan lists, it is the
/// answer, and if not, the answer is [`Error::MadeBefore`], for the plan
/// to be made again. When the account never took it, it is dropped and
/// the plan is used.
///
/// The removals are read again before the key is made, and a machine of the
/// plan that one names by now is [`api::Error::DevicesChanged`].
pub fn make(client: &Client, plan: &Plan, take_out: &[Id], now: u64) -> Result<(), Error> {
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    if account != plan.account {
        return Err(api::Error::SessionChanged.into());
    }
    let mut confirmed = plan.plan.clone();
    for device in take_out.iter().filter(|device| **device != this) {
        confirmed.leave_out(device);
    }
    let _making = Making::start(client.store(), account);
    let record = match record.pending_rotation() {
        None => record,
        Some(pending) => {
            let before: BTreeSet<Id> = pending.left_out.iter().copied().collect();
            drop(record);
            match settle_pending(&api, client.store(), &account)? {
                Settled::Made => {
                    relabel_here(&api, client.store(), &account);
                    let listed: BTreeSet<Id> = plan.machines.iter().map(|m| m.id).collect();
                    let before: BTreeSet<Id> = before.intersection(&listed).copied().collect();
                    let now: BTreeSet<Id> =
                        confirmed.left_out().iter().map(|(id, _)| *id).collect();
                    return if before == now {
                        Ok(())
                    } else {
                        Err(Error::MadeBefore)
                    };
                }
                Settled::Dropped => client.account_snapshot()?.0,
                _ => return Err(api::Error::DevicesChanged.into()),
            }
        }
    };
    if record.needs_setup()
        || record.pending_rotation().is_some()
        || record.pending_keys().is_some()
        || record.device() != Some(&this)
    {
        return Err(not_held());
    }
    let removed = held_removals::removed(&api, client.store(), &account, &api.devices()?)?.devices;
    if removed.contains(&this) {
        return Err(Error::Removed);
    }
    if confirmed
        .keep()
        .iter()
        .any(|cert| removed.contains(&cert.device_id))
    {
        return Err(api::Error::DevicesChanged.into());
    }
    let key = record.key().ok_or_else(not_held)?;
    let trusted = record.trusted().ok_or_else(not_held)?.clone();
    let keys = record.epoch_keys().ok_or_else(not_held)?;
    let made = rotation::rotate(
        &confirmed,
        &key.derive(&account),
        keys,
        &trusted,
        &this,
        now,
    )?;
    let rotation::Rotation {
        key,
        keys,
        mut request,
        left_out,
        ..
    } = made;
    if plan.device_proof {
        rotation::approve(
            &mut request.statement,
            this,
            record.device_keys().ok_or_else(not_held)?,
        );
    }
    drop(record);
    let body = serde_json::to_vec(&request)
        .map_err(|_| api::Error::Invalid("a request that does not serialize"))?;
    let pending = PendingRotation {
        key,
        epoch_key: keys.latest().clone(),
        left_out,
        request: body,
    };
    let (kept, _) = client.store().update_waiting(&account, |record| {
        if record.needs_setup()
            || record.trusted() != Some(&trusted)
            || record.pending_rotation().is_some()
        {
            return Ok::<_, Error>(Change::Leave(false));
        }
        record.set_pending_rotation(pending);
        Ok(Change::Save(true))
    })?;
    if !kept {
        return Err(api::Error::SessionChanged.into());
    }
    match send(&api, client.store(), &account, &request)? {
        Settled::Made => {
            relabel_here(&api, client.store(), &account);
            Ok(())
        }
        _ => Err(api::Error::DevicesChanged.into()),
    }
}

/// The accounts, each with the folder of the store it is kept in, that a
/// [`make`] in this process is sending a new key for. A read of the keys
/// meanwhile leaves the pending rotation to it rather than sending the
/// same request beside it.
static MAKING: Mutex<Vec<(PathBuf, Id)>> = Mutex::new(Vec::new());

/// An account in [`MAKING`] for as long as it lives.
struct Making((PathBuf, Id));

impl Making {
    fn start(store: &AccountStore, account: Id) -> Self {
        let entry = (store.folder().to_path_buf(), account);
        MAKING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(entry.clone());
        Making(entry)
    }

    fn under_way(store: &AccountStore, account: &Id) -> bool {
        MAKING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|(folder, making)| making == account && folder == store.folder())
    }
}

impl Drop for Making {
    fn drop(&mut self) {
        let mut making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = making.iter().position(|entry| *entry == self.0) {
            making.swap_remove(at);
        }
    }
}

/// Where a pending rotation stands once settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Settled {
    /// There is none.
    None,
    /// The account still holds the keys it replaces.
    Waiting,
    /// The account holds it, and it was taken.
    Made,
    /// The account holds other keys, and it was dropped.
    Dropped,
}

/// Settles the pending rotation against the account's keys as read or as
/// the rotation answered.
pub(super) fn settle(
    store: &AccountStore,
    account: &Id,
    keys: &AccountKeys,
) -> Result<Settled, Error> {
    let (settled, _) = store.update_waiting(account, |record| {
        let Some(pending) = record.pending_rotation() else {
            return Ok::<_, Error>(Change::Leave(Settled::None));
        };
        let to = pending.epoch_key.epoch();
        let aspk = pending.key.derive(account).aspk();
        let ours = keys
            .rotations
            .iter()
            .any(|statement| statement.to_epoch == to && statement.aspk == aspk)
            || (keys.keyring.latest == to && keys.aspk == aspk);
        let follows = record
            .trusted()
            .is_some_and(|trusted| trusted.epoch.checked_add(1) == Some(to));
        if ours && follows {
            let Some(held) = record.epoch_keys() else {
                return Err(not_held());
            };
            let mut epochs: Vec<_> = held.iter().cloned().collect();
            let pending = record.take_pending_rotation().expect("looked at above");
            epochs.push(pending.epoch_key);
            let epochs = EpochKeys::from_keys(epochs)?;
            let mut removed = RemovedDevices::default();
            for device in &pending.left_out {
                removed.insert(*device);
            }
            // The request kept locally names the machines the person
            // confirmed, including when the response was lost.
            if let Ok(request) = serde_json::from_slice::<RotateKeys>(&pending.request) {
                record.known = request
                    .certificates
                    .into_iter()
                    .map(|cert| (cert.device_id, cert.dsk))
                    .collect();
            }
            record.set_key(pending.key);
            record.set_chain(ChainEnd { epoch: to, aspk }, epochs)?;
            record.remember_removed(&removed);
            record.set_rewrite(Some(to));
            super::show::mark_unshown(record);
            return Ok(Change::Save(Settled::Made));
        }
        if keys.keyring.latest >= to || !follows {
            record.take_pending_rotation();
            return Ok(Change::Save(Settled::Dropped));
        }
        Ok(Change::Leave(Settled::Waiting))
    })?;
    Ok(settled)
}

/// Sends `request`, the pending rotation's, and settles it from the
/// answer. A refusal settles it from the keys read again, and drops it
/// when they are still the ones it replaces. A failure to reach the
/// account keeps it pending. When the rotation was settled elsewhere
/// meanwhile, by the same request sent beside this one, it is
/// [`Settled::Made`] while the record's key derives the request's ASPK.
fn send(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    request: &RotateKeys,
) -> Result<Settled, Error> {
    let settled = match api.rotate_account_keys(request) {
        Ok(answer) => {
            if answer.keyring.latest != request.statement.to_epoch
                || answer.aspk != request.statement.aspk
            {
                return Err(api::Error::Invalid("keys other than the ones sent").into());
            }
            settle(store, account, &answer)?
        }
        Err(error) if kept_pending(&error) => return Err(error.into()),
        Err(refused) => {
            let keys = api.account_keys(None)?;
            match settle(store, account, &keys)? {
                Settled::Waiting => {
                    store.update_waiting(account, |record| {
                        record.take_pending_rotation();
                        Ok::<_, Error>(Change::Save(()))
                    })?;
                    return Err(refused.into());
                }
                Settled::None if !holds(store, account, request)? => return Err(refused.into()),
                settled => settled,
            }
        }
    };
    if settled == Settled::None && holds(store, account, request)? {
        return Ok(Settled::Made);
    }
    Ok(settled)
}

/// Whether the record's account key derives the ASPK `request` rotates to.
fn holds(store: &AccountStore, account: &Id, request: &RotateKeys) -> Result<bool, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    Ok(record
        .key()
        .is_some_and(|key| key.derive(account).aspk() == request.statement.aspk))
}

/// Whether a failed rotation request may still have been applied, or may
/// apply if sent again, so that it stays pending.
fn kept_pending(error: &api::Error) -> bool {
    matches!(
        error,
        api::Error::Unreachable(_)
            | api::Error::Server(_)
            | api::Error::Status(_)
            | api::Error::Invalid(_)
            | api::Error::RateLimited { .. }
            | api::Error::SessionChanged
            | api::Error::NotSignedIn
            | api::Error::SignIn(_)
            | api::Error::SignedOut
            | api::Error::Unauthorized
            | api::Error::SignedOutEverywhere
            | api::Error::DeviceRemoved
            | api::Error::UpgradeRequired { .. }
    )
}

/// Sends the pending rotation again, as kept, and settles it. It stays
/// pending, unsent, while the server withholds a removal and once a removal
/// names this machine. When one names another machine the request seals the
/// key to or certifies, it is not sent but settled, as [`settle_unsent`]
/// says.
pub(super) fn send_pending(
    api: &Api,
    store: &AccountStore,
    account: &Id,
) -> Result<Settled, Error> {
    let (body, this) = {
        let record = store
            .account(account)?
            .ok_or(store::Error::UnknownAccount)?;
        let Some(pending) = record.pending_rotation() else {
            return Ok(Settled::None);
        };
        (pending.request.clone(), record.device().copied())
    };
    let Ok(request) = serde_json::from_slice::<RotateKeys>(&body) else {
        store.update_waiting(account, |record| {
            record.take_pending_rotation();
            Ok::<_, Error>(Change::Save(()))
        })?;
        return Ok(Settled::Dropped);
    };
    let removed = held_removals::removed(api, store, account, &api.devices()?)?.devices;
    if this.is_some_and(|this| removed.contains(&this)) {
        return Err(Error::Removed);
    }
    let certified = request.certificates.iter().map(|cert| &cert.device_id);
    let sealed = request.sealed.iter().map(|sealed| &sealed.device_id);
    if certified
        .chain(sealed)
        .any(|device| removed.contains(device))
    {
        return settle_unsent(api, store, account, &request, &body);
    }
    send(api, store, account, &request)
}

/// Settles the pending rotation of `request`, kept as `body`, which is not
/// to be sent again since a removal names a machine it gives the key to. The
/// account may have taken it when it was sent before, and then it is the
/// account's key; while the account still holds the keys it replaces, it is
/// dropped.
fn settle_unsent(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    request: &RotateKeys,
    body: &[u8],
) -> Result<Settled, Error> {
    match settle(store, account, &api.account_keys(None)?)? {
        Settled::Waiting => {
            let (settled, _) = store.update_waiting(account, |record| {
                let same = record
                    .pending_rotation()
                    .is_some_and(|pending| pending.request == body);
                if !same {
                    return Ok::<_, Error>(Change::Leave(Settled::Waiting));
                }
                record.take_pending_rotation();
                Ok(Change::Save(Settled::Dropped))
            })?;
            Ok(settled)
        }
        Settled::None if holds(store, account, request)? => Ok(Settled::Made),
        Settled::None => Ok(Settled::Dropped),
        settled => Ok(settled),
    }
}

/// [`send_pending`] for [`make`]: a refusal that dropped the pending
/// rotation, the account still holding the keys it replaces, or one that
/// found it settled and dropped elsewhere, is [`Settled::Dropped`].
fn settle_pending(api: &Api, store: &AccountStore, account: &Id) -> Result<Settled, Error> {
    match send_pending(api, store, account) {
        Err(Error::Api(refused)) if !kept_pending(&refused) => {
            let record = store
                .account(account)?
                .ok_or(store::Error::UnknownAccount)?;
            if record.pending_rotation().is_some() {
                Err(refused.into())
            } else {
                Ok(Settled::Dropped)
            }
        }
        settled => settled,
    }
}

/// Settles the pending rotation against `keys`, read from the account,
/// sending it again while the account still holds the keys it replaces
/// and no [`make`] in this process is sending it. A failure to send
/// leaves it pending for the next read. Answers whether it was sent and
/// settled, so that `keys` are out of date.
pub(super) fn settle_read(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    keys: &AccountKeys,
) -> Result<bool, Error> {
    let (settled, sent) = match settle(store, account, keys)? {
        Settled::Waiting if Making::under_way(store, account) => (Settled::Waiting, false),
        Settled::Waiting => (
            send_pending(api, store, account).unwrap_or(Settled::Waiting),
            true,
        ),
        settled => (settled, false),
    };
    if settled == Settled::Made {
        relabel_here(api, store, account);
    }
    Ok(sent && settled != Settled::Waiting)
}

/// [`relabel`] for this machine under the keys the record holds.
fn relabel_here(api: &Api, store: &AccountStore, account: &Id) {
    let Ok(Some(record)) = store.account(account) else {
        return;
    };
    let (Some(device), Some(keys)) = (record.device().copied(), record.epoch_keys().cloned())
    else {
        return;
    };
    drop(record);
    relabel(api, account, &device, &keys);
}

/// What [`take_up`] did with the keys the account holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TakenUp {
    /// They are kept.
    Held,
    /// This machine needs explicit setup or the keys are not newer.
    NotSuch,
    /// The record moved on while they were opened, and nothing was kept;
    /// the keys are to be read again.
    Moved,
}

/// Takes up the newer keys the account holds when a chain of statements
/// leads to them from the ASPK this machine trusts. A machine a later
/// rotation left out answers that it was removed.
pub(super) fn take_up(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    keys: &AccountKeys,
) -> Result<TakenUp, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    let (Some(trusted), Some(device), Some(device_keys)) =
        (record.trusted(), record.device(), record.device_keys())
    else {
        return Ok(TakenUp::NotSuch);
    };
    if record.key().is_none()
        || record.pending_keys().is_some()
        || record.pending_rotation().is_some()
        || keys.keyring.latest <= trusted.epoch
    {
        return Ok(TakenUp::NotSuch);
    }
    let pause = || {
        let (answer, _) = store.update_waiting(account, |current| {
            if current.trusted() != Some(trusted) || current.pending_rotation().is_some() {
                return Ok::<_, Error>(Change::Leave(TakenUp::Moved));
            }
            current.setup_epoch = Some(keys.keyring.latest);
            Ok(Change::Save(TakenUp::NotSuch))
        })?;
        Ok(answer)
    };
    let mut after = keys.clone();
    after
        .rotations
        .retain(|statement| statement.to_epoch > trusted.epoch);
    let removed = held_removals::seen(store, &record);
    let Ok(end) = rotation::verify_chain(
        &trusted.aspk,
        account,
        trusted.epoch,
        &after,
        &record.known,
        &removed,
    ) else {
        return pause();
    };
    if record.older_key(&end) {
        return pause();
    }
    let sealed = api.sealed_account_key()?;
    if sealed.epoch > end.epoch {
        return Ok(TakenUp::Moved);
    }
    let (key, secrets) =
        match rotation::open_sealed_key(device_keys, account, device, &end, &sealed) {
            Ok(opened) => opened,
            Err(crate::account_crypto::Error::Removed) => {
                return Err(api::Error::DeviceRemoved.into())
            }
            Err(_) => return pause(),
        };
    let Ok(epochs) = keyring::open(&secrets.kek, account, &keys.keyring, record.highest_seen())
    else {
        return pause();
    };
    if !record.keeps_epochs(&epochs) {
        return pause();
    }
    // Only certificates under the verified successor can add signers.
    let roster = api.devices().ok();
    let snapshot = &record;
    let new_keys = epochs.clone();
    let (taken, _) = store.update_waiting(account, |record| {
        if record.known != snapshot.known
            || record.trusted() != Some(trusted)
            || record.device() != Some(device)
        {
            return Ok::<_, Error>(Change::Leave(false));
        }
        let removed = held_removals::seen(store, record);
        if after.rotations.iter().any(|statement| {
            statement
                .device_proof
                .as_ref()
                .is_none_or(|proof| removed.contains(&proof.device_id))
        }) {
            return Ok(Change::Leave(false));
        }
        record.set_key(key);
        for step in after.rotations.iter().filter(|s| s.to_epoch < end.epoch) {
            record.remember_previous(&step.aspk);
        }
        record.set_chain(end, epochs)?;
        // Keep surviving signers until a list under the successor is available.
        record.refresh_signers = true;
        record.known.retain(|id, _| !removed.contains(id));
        if let Some(mut known) = roster
            .as_ref()
            .and_then(|list| account_devices::signers(record, list))
        {
            known.retain(|id, _| !removed.contains(id));
            record.known = known;
            record.refresh_signers = false;
        }
        Ok(Change::Save(true))
    })?;
    if !taken {
        return Ok(TakenUp::Moved);
    }
    relabel(api, account, device, &new_keys);
    Ok(TakenUp::Held)
}

/// Writes this machine's label again under the newest epoch, best effort:
/// until it does, others read the one it wrote before, which the keyring
/// still opens. The account is read again just before the write, and a
/// label another device wrote in between is read and sealed again in its
/// place, so a rename made meanwhile is kept; one that keeps moving is left
/// as it is.
fn relabel(api: &Api, account: &Id, device: &Id, keys: &EpochKeys) {
    let _writing = account_devices::writing_label();
    let held = |api: &Api| {
        let list = api.devices().ok()?;
        list.devices
            .into_iter()
            .find(|listed| listed.id == *device)
            .map(|listed| listed.label)
    };
    let Some(mut label) = held(api) else {
        return;
    };
    for _ in 0..RELABEL_TRIES {
        let Ok(name) = open_label(keys, account, device, label.as_slice()) else {
            return;
        };
        let name = Zeroizing::new(name);
        let sealed = Bytes::from(seal_label(keys, account, device, &name));
        let Some(now) = held(api) else {
            return;
        };
        if now != label {
            label = now;
            continue;
        }
        let update = UpdateDevice {
            chord_version: None,
            label: Some(sealed),
            collects_messages: None,
            collects_parts: None,
        };
        let _ = api.update_this_device(&update);
        return;
    }
}

/// How many times [`relabel`] reads a label that moved under it before it
/// leaves the label as it is.
const RELABEL_TRIES: usize = 3;

#[cfg(test)]
#[path = "new_key_tests.rs"]
mod tests;
