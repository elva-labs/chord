//! What a machine keeps for one account, and the rules a change to it holds
//! to.

use std::fmt;

use zeroize::Zeroizing;

use super::Error;
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::rotation::{ChainEnd, RemovedDevices};
use crate::account_crypto::wire::Id;

/// The tokens of a signed-in device. The two are saved together.
pub struct Tokens {
    access: Zeroizing<String>,
    access_expires: u64,
    refresh: Zeroizing<String>,
}

impl Tokens {
    /// `access_expires` is in seconds since the Unix epoch.
    pub fn new(access: Zeroizing<String>, access_expires: u64, refresh: Zeroizing<String>) -> Self {
        Tokens {
            access,
            access_expires,
            refresh,
        }
    }

    pub fn access(&self) -> &str {
        &self.access
    }

    pub fn access_expires(&self) -> u64 {
        self.access_expires
    }

    pub fn refresh(&self) -> &str {
        &self.refresh
    }
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tokens(expires {}, ..)", self.access_expires)
    }
}

/// Everything kept under one account's id. A part is `None` until it is
/// first saved.
pub struct Account {
    pub(super) id: Id,
    pub(super) key: Option<AccountKey>,
    pub(super) device: Option<Id>,
    pub(super) device_keys: Option<DeviceKeys>,
    pub(super) trusted: Option<ChainEnd>,
    pub(super) highest_seen: u32,
    pub(super) removed: RemovedDevices,
    pub(super) epoch_keys: Option<EpochKeys>,
    pub(super) tokens: Option<Tokens>,
    /// Fields a later version wrote, saved again as they were read.
    pub(super) unknown: Vec<(u8, Zeroizing<Vec<u8>>)>,
}

impl Account {
    pub(super) fn empty(id: Id) -> Self {
        Account {
            id,
            key: None,
            device: None,
            device_keys: None,
            trusted: None,
            highest_seen: 0,
            removed: RemovedDevices::default(),
            epoch_keys: None,
            tokens: None,
            unknown: Vec::new(),
        }
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn key(&self) -> Option<&AccountKey> {
        self.key.as_ref()
    }

    /// The id the issuer gave this machine at its last sign-in.
    pub fn device(&self) -> Option<&Id> {
        self.device.as_ref()
    }

    pub fn device_keys(&self) -> Option<&DeviceKeys> {
        self.device_keys.as_ref()
    }

    /// The ASPK this machine trusts and the epoch it was verified at.
    pub fn trusted(&self) -> Option<&ChainEnd> {
        self.trusted.as_ref()
    }

    /// The highest epoch this machine has held for the account, or 0 for
    /// none, as [`keyring::open`](crate::account_crypto::keyring::open)
    /// takes it.
    pub fn highest_seen(&self) -> u32 {
        self.highest_seen
    }

    pub fn removed(&self) -> &RemovedDevices {
        &self.removed
    }

    pub fn epoch_keys(&self) -> Option<&EpochKeys> {
        self.epoch_keys.as_ref()
    }

    pub fn tokens(&self) -> Option<&Tokens> {
        self.tokens.as_ref()
    }

    pub fn set_key(&mut self, key: AccountKey) {
        self.key = Some(key);
    }

    pub fn set_device(&mut self, device: Id, keys: DeviceKeys) {
        self.device = Some(device);
        self.device_keys = Some(keys);
    }

    /// Trusts the end of a verified chain. One below the highest epoch seen
    /// is refused.
    pub fn set_trusted(&mut self, end: ChainEnd) -> Result<(), Error> {
        self.see_epoch(end.epoch)?;
        self.trusted = Some(end);
        Ok(())
    }

    /// Replaces the epoch keys. Keys whose newest is below the highest epoch
    /// seen are refused.
    pub fn set_epoch_keys(&mut self, keys: EpochKeys) -> Result<(), Error> {
        self.see_epoch(keys.latest().epoch())?;
        self.epoch_keys = Some(keys);
        Ok(())
    }

    /// Raises the highest epoch seen. A lower one is refused.
    pub fn see_epoch(&mut self, epoch: u32) -> Result<(), Error> {
        if epoch < self.highest_seen {
            return Err(Error::Rollback {
                epoch,
                seen: self.highest_seen,
            });
        }
        self.highest_seen = epoch;
        Ok(())
    }

    /// Adds to the devices this machine removed. None is ever forgotten.
    pub fn remember_removed(&mut self, devices: &RemovedDevices) {
        for device in devices.iter() {
            self.removed.insert(*device);
        }
    }

    pub fn set_tokens(&mut self, tokens: Tokens) {
        self.tokens = Some(tokens);
    }

    /// What a machine does on finding itself removed or signed out: the
    /// tokens and device keys go, and everything else stays, the device id
    /// included so that the next sign-in can remove it.
    pub fn drop_session(&mut self) {
        self.tokens = None;
        self.device_keys = None;
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("id", &self.id)
            .field("key", &self.key)
            .field("device", &self.device)
            .field("device_keys", &self.device_keys)
            .field("trusted", &self.trusted)
            .field("highest_seen", &self.highest_seen)
            .field("removed", &self.removed)
            .field("epoch_keys", &self.epoch_keys)
            .field("tokens", &self.tokens)
            .finish_non_exhaustive()
    }
}
