//! A new account key: made on one machine, taken up on the others.
//!
//! # Making it
//!
//! [`plan`] reads the device list and works out which machines keep the
//! key: every one whose certificate verifies against the ASPK this machine
//! trusts and that this machine has not removed. It names each machine by
//! its label and the time in its certificate, which the server cannot
//! change, for the user to confirm. [`make`] takes out the machines the
//! user took out, generates the key, the epoch key one higher and the
//! request, and sends it with the devices version the list was read at.
//! Nothing is kept before the request succeeds: on `409 devices_changed`
//! everything generated is dropped and the plan is made again from a fresh
//! list. Once it succeeds the new key, its chain end, the epoch keys and
//! the machines left out, now removed, are saved together, with the key
//! marked to be shown once, as the first key is; see [`super::show`].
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

use super::{Error, Keys};
use crate::account_api::{self as api, Api};
use crate::account_crypto::envelope::{open_label, seal_label};
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::{self, ChainEnd, LeftOut, RemovedDevices, RotationPlan};
use crate::account_crypto::wire::{AccountKeys, Bytes, Id, UpdateDevice};
use crate::account_join;
use crate::account_signin::Client;
use crate::account_store::{self as store, AccountStore, Change};

/// The machines a new key goes to, as the user confirms them.
#[derive(Debug, Clone)]
pub struct Plan {
    account: Id,
    plan: RotationPlan,
    pub machines: Vec<PlanMachine>,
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
}

impl std::fmt::Debug for PlanMachine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlanMachine")
            .field("id", &self.id)
            .field("added", &self.added)
            .field("current", &self.current)
            .field("left_out", &self.left_out)
            .finish_non_exhaustive()
    }
}

/// The machine is not registered with the keys it holds, so it cannot
/// make a new key.
fn not_held() -> Error {
    Error::Api(api::Error::Invalid(
        "this machine does not hold the account's keys",
    ))
}

/// Steps 1 to 4 of a new key: the device list read, each certificate
/// verified, the machines this one removed left out. This machine must be
/// among those kept.
pub fn plan(client: &Client) -> Result<Plan, Error> {
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    let trusted = record.trusted().ok_or_else(not_held)?;
    let keys = record.epoch_keys().ok_or_else(not_held)?;
    if record.key().is_none() || record.device() != Some(&this) {
        return Err(not_held());
    }
    let list = api.devices()?;
    let plan = rotation::plan(&trusted.aspk, &account, &list, record.removed());
    if !plan.keep().iter().any(|cert| cert.device_id == this) {
        return Err(not_held());
    }
    let machines = list
        .devices
        .iter()
        .map(|device| PlanMachine {
            id: device.id,
            label: open_label(keys, &account, &device.id, device.label.as_slice())
                .ok()
                .map(Zeroizing::new),
            added: device.certificate.created,
            current: device.id == this,
            left_out: plan
                .left_out()
                .iter()
                .find(|(id, _)| *id == device.id)
                .map(|(_, why)| *why),
        })
        .collect();
    Ok(Plan {
        account,
        plan,
        machines,
    })
}

/// Steps 5 to 10 of a new key, once the user confirmed `plan` with the
/// machines in `take_out` taken out. This machine cannot be taken out.
/// `now` is the time of the statement, in seconds since the Unix epoch.
pub fn make(client: &Client, plan: &Plan, take_out: &[Id], now: u64) -> Result<(), Error> {
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    if account != plan.account {
        return Err(api::Error::SessionChanged.into());
    }
    if record.pending_keys().is_some() || record.device() != Some(&this) {
        return Err(not_held());
    }
    let key = record.key().ok_or_else(not_held)?;
    let trusted = *record.trusted().ok_or_else(not_held)?;
    let keys = record.epoch_keys().ok_or_else(not_held)?;
    let mut confirmed = plan.plan.clone();
    for device in take_out.iter().filter(|device| **device != this) {
        confirmed.leave_out(device);
    }
    let made = rotation::rotate(
        &confirmed,
        &key.derive(&account),
        keys,
        &trusted,
        &this,
        now,
    )?;
    drop(record);
    let answer = api.rotate_account_keys(&made.request)?;
    let aspk = made.secrets.aspk();
    if answer.aspk != aspk || answer.keyring.latest != made.request.statement.to_epoch {
        return Err(api::Error::Invalid("keys other than the ones sent").into());
    }
    let end = ChainEnd {
        epoch: made.request.statement.to_epoch,
        aspk,
    };
    let mut removed = RemovedDevices::default();
    for device in &made.left_out {
        removed.insert(*device);
    }
    let rotation::Rotation { key, keys, .. } = made;
    let new_keys = keys.clone();
    client.store().update_waiting(&account, |record| {
        record.set_key(key);
        record.set_chain(end, keys)?;
        record.remember_removed(&removed);
        super::show::mark_unshown(record);
        Ok::<_, Error>(Change::Save(()))
    })?;
    relabel(&api, &account, &this, &new_keys);
    Ok(())
}

/// Takes up the newer keys the account holds when a chain of statements
/// leads to them from the ASPK this machine trusts: answers [`Keys::Held`]
/// once they are kept, and `None` when `keys` are not such keys. A machine
/// a later rotation left out answers that it was removed.
pub(super) fn take_up(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    keys: &AccountKeys,
) -> Result<Option<Keys>, Error> {
    let record = store
        .account(account)?
        .ok_or(store::Error::UnknownAccount)?;
    let (Some(trusted), Some(device), Some(device_keys)) =
        (record.trusted(), record.device(), record.device_keys())
    else {
        return Ok(None);
    };
    if record.key().is_none() || record.pending_keys().is_some() {
        return Ok(None);
    }
    let Ok(end) = account_join::trusted_end(&record, account, keys) else {
        return Ok(None);
    };
    if end.epoch <= trusted.epoch {
        return Ok(None);
    }
    let before = *trusted;
    let device = *device;
    let sealed = api.sealed_account_key()?;
    let (key, secrets) =
        match rotation::open_sealed_key(device_keys, account, &device, &end, &sealed) {
            Ok(opened) => opened,
            Err(crate::account_crypto::Error::Removed) => {
                return Err(api::Error::DeviceRemoved.into())
            }
            Err(error) => return Err(error.into()),
        };
    let epochs = keyring::open(&secrets.kek, account, &keys.keyring, record.highest_seen())?;
    drop(record);
    let new_keys = epochs.clone();
    let (taken, _) = store.update_waiting(account, |record| {
        if record.trusted() != Some(&before) {
            return Ok::<_, Error>(Change::Leave(false));
        }
        record.set_key(key);
        record.set_chain(end, epochs)?;
        Ok(Change::Save(true))
    })?;
    if taken {
        relabel(api, account, &device, &new_keys);
    }
    Ok(Some(Keys::Held))
}

/// Writes this machine's label again under the newest epoch, best effort:
/// until it does, others read the one it wrote before, which the keyring
/// still opens.
fn relabel(api: &Api, account: &Id, device: &Id, keys: &EpochKeys) {
    let Ok(list) = api.devices() else {
        return;
    };
    let Some(this) = list.devices.iter().find(|listed| listed.id == *device) else {
        return;
    };
    let Ok(name) = open_label(keys, account, device, this.label.as_slice()) else {
        return;
    };
    let name = Zeroizing::new(name);
    let update = UpdateDevice {
        chord_version: None,
        label: Some(Bytes::from(seal_label(keys, account, device, &name))),
    };
    let _ = api.update_this_device(&update);
}

#[cfg(test)]
#[path = "new_key_tests.rs"]
mod tests;
