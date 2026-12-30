//! The device keys built from the secrets in each account's record, kept so
//! that reading the record again does not build them again.
//!
//! Building device keys expands an ML-DSA-65 signing key and an X-Wing
//! decapsulation key, and the record is read on almost every call to the
//! store. The keychain stays the source of truth: a read builds keys only
//! for secrets that differ from those of the keys kept, compared in constant
//! time, so a secret changed by another store or process builds anew.
//!
//! For each account, only the keys of the record as last read or written
//! are kept. Keys the record no longer holds, after a new device or a reset,
//! are let go then. A record that cannot be read lets its account's keys go,
//! and each read of the list of accounts lets go those of accounts it no
//! longer names, as after another store or process signs out. Each kept set of
//! keys is shared with the records handed out, and zeroized when the last of
//! them is dropped.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use super::account::Account;
use crate::account_crypto::device::{DeviceKeys, DeviceSecrets};
use crate::account_crypto::wire::Id;

type Watch = Box<dyn Fn(&Account) + Send + Sync>;

#[derive(Default)]
pub(super) struct BuiltKeys {
    pub(super) access: super::access::Watches,
    pub(super) watch: std::sync::OnceLock<Watch>,
    pub(super) session_changed: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    pub(super) without_tokens: Mutex<HashSet<Id>>,
    kept: Mutex<HashMap<Id, Vec<DeviceKeys>>>,
}

impl BuiltKeys {
    /// Reads an account's record with `read`, which builds its device keys
    /// with the builder it is given: that builder hands back the keys kept
    /// for the account when they were built from the same secrets, and
    /// builds the rest. What the record holds is kept after; a record that
    /// cannot be read keeps nothing.
    pub(super) fn read<E>(
        &self,
        id: &Id,
        read: impl FnOnce(&mut dyn FnMut(&DeviceSecrets) -> DeviceKeys) -> Result<Account, E>,
    ) -> Result<Account, E> {
        let kept = self.lock().remove(id).unwrap_or_default();
        let account = read(&mut |secrets| {
            kept.iter()
                .find(|keys| keys.built_from(secrets))
                .cloned()
                .unwrap_or_else(|| DeviceKeys::from_secrets(secrets))
        })?;
        self.keep(&account);
        Ok(account)
    }

    /// Keeps the device keys of `account` as saved, in place of those kept
    /// for it before.
    pub(super) fn keep(&self, account: &Account) {
        self.access.record(account);
        // A refusal can reach any account caller before the sync runner
        // next reads the record. A failed network call changes no tokens.
        let changed = {
            let mut absent = self
                .without_tokens
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if account.tokens().is_none() {
                absent.insert(*account.id())
            } else {
                absent.remove(account.id())
            }
        };
        if changed {
            if let Some(wake) = self.session_changed.get() {
                wake();
            }
        }
        if let Some(watch) = self.watch.get() {
            watch(account)
        }
        let keys: Vec<_> = account.all_device_keys().cloned().collect();
        let mut kept = self.lock();
        if keys.is_empty() {
            kept.remove(account.id());
        } else {
            kept.insert(*account.id(), keys);
        }
    }

    /// Lets go of the keys kept for an account whose items are deleted.
    pub(super) fn forget(&self, id: &Id) {
        self.lock().remove(id);
    }

    /// Lets go of the keys kept for every account but those in `accounts`,
    /// the accounts that still have a record.
    pub(super) fn keep_only(&self, accounts: &[Id]) {
        self.lock().retain(|id, _| accounts.contains(id));
    }

    /// Lets go of every account's keys.
    pub(super) fn clear(&self) {
        self.lock().clear();
    }

    /// How many sets of keys are kept for each account that has any.
    #[cfg(test)]
    pub(super) fn counts(&self) -> HashMap<Id, usize> {
        self.lock()
            .iter()
            .map(|(id, keys)| (*id, keys.len()))
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Id, Vec<DeviceKeys>>> {
        // Each change to the map is whole, so one left by a panic is sound.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
