//! What a machine keeps for one account, and the rules a change to it holds
//! to.

use std::collections::BTreeMap;
use std::fmt;

use zeroize::Zeroizing;

use super::Error;
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{EpochKey, EpochKeys};
use crate::account_crypto::rotation::{ChainEnd, RemovedDevices};
use crate::account_crypto::wire::{DeviceCertificate, Id, SigningPublicKey};

use super::pairings::{Approvals, StartedPairings};
use super::signed::SignedRemovals;

/// The tokens of a signed-in device. The two are saved together.
#[derive(Clone)]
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

/// Who the account's user is, as the issuer named them at the last sign-in,
/// for showing. No part is secret, and none is trusted for anything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    /// The user's login, such as a GitHub handle.
    pub login: Option<String>,
    /// The address of the user's avatar.
    pub picture: Option<String>,
    /// The user's display name, when the issuer gives one.
    pub name: Option<String>,
}

/// A phone's pairing whose answer it opened and kept, and has not yet
/// finished: what calling finish again after a restart takes.
pub struct PhoneFinish {
    pub pairing: Id,
    pub poll_secret: Zeroizing<[u8; 32]>,
    /// The certificate the answer held, which the device finish creates
    /// must carry.
    pub certificate: DeviceCertificate,
}

impl fmt::Debug for PhoneFinish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneFinish")
            .field("pairing", &self.pairing)
            .field("device", &self.certificate.device_id)
            .finish_non_exhaustive()
    }
}

/// Keys this machine made for an account that had none, kept before they are
/// sent so that the account key exists here whatever becomes of the request.
/// They are not the account's keys until the account is found to hold them.
pub struct PendingKeys {
    pub key: AccountKey,
    /// The first epoch key.
    pub epoch_key: EpochKey,
    pub device_keys: DeviceKeys,
    /// The device id the keys were last sent under, the `did` of the token
    /// that sent them.
    pub device: Id,
}

impl fmt::Debug for PendingKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingKeys")
            .field("device_keys", &self.device_keys)
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// A new account key made here, kept before its request is sent so that
/// the key exists here whatever becomes of the request. It is not the
/// account's key until the account is found to hold it.
pub struct PendingRotation {
    pub key: AccountKey,
    /// The new epoch's key, one above the epoch trusted when it was made.
    pub epoch_key: EpochKey,
    /// The devices the new key leaves out, removed once it is taken.
    pub left_out: Vec<Id>,
    /// The request as sent, `POST /v1/account/keys/rotate`'s body, to send
    /// again while the account still holds the keys it replaces.
    pub request: Vec<u8>,
}

impl fmt::Debug for PendingRotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingRotation")
            .field("epoch", &self.epoch_key.epoch())
            .field("left_out", &self.left_out)
            .finish_non_exhaustive()
    }
}

/// Keys set aside during an account reset or replacement phone pairing.
/// Their signing keys cannot name a later epoch during setup.
pub struct RetiredKeys {
    /// `None` for a machine that trusted the account's ASPK without
    /// holding its key.
    pub key: Option<AccountKey>,
    /// Whether the key was still waiting to be shown to the user.
    pub unshown: bool,
    pub trusted: ChainEnd,
    pub epoch_keys: Option<EpochKeys>,
    pub highest_seen: u32,
}

impl fmt::Debug for RetiredKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RetiredKeys")
            .field("trusted", &self.trusted)
            .field("highest_seen", &self.highest_seen)
            .finish_non_exhaustive()
    }
}

/// Device keys saved before their registration request is sent.
pub(crate) struct PendingDevice {
    pub device: Id,
    pub keys: DeviceKeys,
}

/// Everything kept under one account's id. A part is `None` until first saved.
pub struct Account {
    pub(super) id: Id,
    pub(super) key: Option<AccountKey>,
    pub(super) device: Option<Id>,
    pub(super) device_keys: Option<DeviceKeys>,
    pub(super) trusted: Option<Box<ChainEnd>>,
    pub(super) highest_seen: u32,
    pub(crate) setup_epoch: Option<u32>,
    // A replacement phone pairing may be declined even after finish.
    pub(super) paused_phone: Option<Zeroizing<Vec<u8>>>,
    pub(super) previous: Vec<[u8; 32]>,
    pub(crate) refresh_signers: bool,
    pub(crate) known: BTreeMap<Id, SigningPublicKey>,
    pub(super) removed: RemovedDevices,
    pub(super) epoch_keys: Option<EpochKeys>,
    pub(super) tokens: Option<Tokens>,
    pub(super) profile: Option<Profile>,
    pub(super) pending: Option<PendingKeys>,
    pub(super) key_unshown: bool,
    pub(super) pending_rotation: Option<PendingRotation>,
    /// The epoch this machine made by a new key, while records written
    /// under older epochs are still to be written again under it.
    pub(super) rewrite: Option<u32>,
    pub(crate) pending_device: Option<PendingDevice>,
    pub(super) started_pairings: StartedPairings,
    pub(super) approvals: Approvals,
    /// For a phone, the last time, in seconds, it signed a device ticket
    /// request with, whether or not an answer came.
    pub(super) ticket_time: Option<u64>,
    /// Keys set aside for resets the user confirmed, oldest first.
    pub(super) retired: Vec<RetiredKeys>,
    /// Device ids of pending registrations a later one replaced. Each may
    /// have registered with its answer lost, so each is deleted once the
    /// device that replaced it is registered.
    pub(crate) superseded: Vec<Id>,
    /// A phone's pairing it holds the answer to and has not finished.
    pub(super) phone_finish: Option<Box<PhoneFinish>>,
    /// The removals this machine signed.
    pub(super) signed_removals: SignedRemovals,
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
            setup_epoch: None,
            paused_phone: None,
            previous: Vec::new(),
            refresh_signers: false,
            known: BTreeMap::new(),
            removed: RemovedDevices::default(),
            epoch_keys: None,
            tokens: None,
            profile: None,
            pending: None,
            key_unshown: false,
            pending_rotation: None,
            rewrite: None,
            unknown: Vec::new(),
            pending_device: None,
            started_pairings: StartedPairings::default(),
            approvals: Approvals::default(),
            ticket_time: None,
            retired: Vec::new(),
            superseded: Vec::new(),
            phone_finish: None,
            signed_removals: SignedRemovals::default(),
        }
    }

    /// A comparison stamp for an answer read without holding the store lock.
    /// It is never persisted or exposed outside the link.
    pub(crate) fn revision(&self) -> [u8; 32] {
        super::record::Parts::digest_of(&super::record::encode_account(self))
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn key(&self) -> Option<&AccountKey> {
        self.key.as_ref()
    }

    /// The device id this machine's device keys were registered under. A
    /// sign-in brings a new device id in its tokens and leaves this one, so
    /// that the device it names can be removed.
    pub fn device(&self) -> Option<&Id> {
        self.device.as_ref()
    }

    /// Whether device keys are saved whose registration request has not
    /// yet been answered.
    pub fn device_pending(&self) -> bool {
        self.pending_device.is_some()
    }

    pub fn device_keys(&self) -> Option<&DeviceKeys> {
        self.device_keys.as_ref()
    }

    /// Every set of device keys the record holds: the device's own, and
    /// those of keys and a registration still pending.
    pub(super) fn all_device_keys(&self) -> impl Iterator<Item = &DeviceKeys> {
        self.device_keys
            .iter()
            .chain(self.pending.iter().map(|pending| &pending.device_keys))
            .chain(self.pending_device.iter().map(|pending| &pending.keys))
    }

    /// The ASPK this machine trusts and the epoch it was verified at.
    pub fn trusted(&self) -> Option<&ChainEnd> {
        self.trusted.as_deref()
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

    pub fn profile(&self) -> Option<&Profile> {
        self.profile.as_ref()
    }

    /// Keys made here and not yet known to be the account's.
    pub fn pending_keys(&self) -> Option<&PendingKeys> {
        self.pending.as_ref()
    }

    /// Whether the account key is waiting to be shown to the user for the
    /// first time. A record without the mark reads as shown.
    pub fn key_unshown(&self) -> bool {
        self.key_unshown
    }

    /// Whether the account key may exist nowhere but this record: it waits
    /// to be shown, or keys made here are pending and may be the account's.
    pub fn key_only_here(&self) -> bool {
        self.key_unshown || self.pending.is_some() || self.pending_rotation.is_some()
    }

    /// A new account key made here and not yet known to be the account's.
    pub fn pending_rotation(&self) -> Option<&PendingRotation> {
        self.pending_rotation.as_ref()
    }

    pub fn set_pending_rotation(&mut self, rotation: PendingRotation) {
        self.pending_rotation = Some(rotation);
    }

    pub fn take_pending_rotation(&mut self) -> Option<PendingRotation> {
        self.pending_rotation.take()
    }

    /// The epoch records are still to be written again under, after a new
    /// key made here.
    pub fn rewrite(&self) -> Option<u32> {
        self.rewrite
    }

    pub fn set_rewrite(&mut self, epoch: Option<u32>) {
        self.rewrite = epoch;
    }

    /// The pairings this machine started to join the account, which the
    /// limit on failed pairings counts. A dropped session keeps them.
    pub fn started_pairings(&self) -> &StartedPairings {
        &self.started_pairings
    }

    pub fn started_pairings_mut(&mut self) -> &mut StartedPairings {
        &mut self.started_pairings
    }

    /// The pairings this machine answered and has not seen end.
    pub fn approvals(&self) -> &Approvals {
        &self.approvals
    }

    pub fn approvals_mut(&mut self) -> &mut Approvals {
        &mut self.approvals
    }

    /// The phone's pairing it holds the answer to and has not finished.
    pub fn phone_finish(&self) -> Option<&PhoneFinish> {
        self.phone_finish.as_deref()
    }

    pub fn set_phone_finish(&mut self, finish: PhoneFinish) {
        self.phone_finish = Some(Box::new(finish));
    }

    pub fn take_phone_finish(&mut self) -> Option<PhoneFinish> {
        self.phone_finish.take().map(|finish| *finish)
    }

    /// The removals this machine signed. A reset empties the account's log,
    /// so confirming one drops them.
    pub fn signed_removals(&self) -> &SignedRemovals {
        &self.signed_removals
    }

    pub fn signed_removals_mut(&mut self) -> &mut SignedRemovals {
        &mut self.signed_removals
    }

    pub fn set_key(&mut self, key: AccountKey) {
        self.key = Some(key);
    }

    /// The last time this device signed a device ticket request with. The
    /// API takes each device's times in order, so the next one is later.
    pub fn ticket_time(&self) -> Option<u64> {
        self.ticket_time
    }

    pub fn set_ticket_time(&mut self, time: Option<u64>) {
        self.ticket_time = time;
    }

    pub(crate) fn replacing_phone(&self) -> bool {
        self.paused_phone.is_some()
    }

    pub(crate) fn replace_phone(&mut self, same_key: bool) {
        self.paused_phone = Some(super::record::encode_account(self));
        self.drop_session();
        if same_key {
            self.setup_epoch = None;
        } else {
            self.retire_keys();
        }
    }

    pub fn set_device(&mut self, device: Id, keys: DeviceKeys) {
        if self.device != Some(device) {
            self.ticket_time = None;
        }
        self.device = Some(device);
        self.device_keys = Some(keys);
    }

    /// Replacing any earlier epoch would orphan local work and change
    /// the record ids this machine syncs under.
    pub(crate) fn keeps_epochs(&self, next: &EpochKeys) -> bool {
        self.epoch_keys().is_none_or(|held| {
            held.iter().all(|old| {
                next.get(old.epoch())
                    .is_some_and(|k| k.as_bytes() == old.as_bytes())
            })
        })
    }

    /// A newer key was seen without proof from a trusted device.
    pub fn needs_setup(&self) -> bool {
        self.setup_epoch().is_some()
    }

    pub fn setup_epoch(&self) -> Option<u32> {
        self.setup_epoch.filter(|epoch| self.highest_seen < *epoch)
    }

    fn fingerprint(key: &SigningPublicKey) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::new()
            .chain_update(key.ed25519.as_bytes())
            .chain_update(key.ml_dsa_65.as_bytes())
            .finalize()
            .into()
    }

    pub(crate) fn older_key(&self, end: &ChainEnd) -> bool {
        self.trusted()
            .is_some_and(|held| held.epoch < end.epoch && held.aspk == end.aspk)
            || self.previous.contains(&Self::fingerprint(&end.aspk))
            || self.retired.iter().any(|old| old.trusted.aspk == end.aspk)
    }

    /// Even an intermediate signing key seen only in a verified chain
    /// must never be accepted again as a later key during setup.
    pub(crate) fn remember_previous(&mut self, key: &SigningPublicKey) {
        self.previous.push(Self::fingerprint(key));
    }

    /// Trusts the end of a verified chain and keeps the epoch keys opened
    /// at it, which also makes its epoch the highest seen. Refused as
    /// [`Account::trust`] refuses, and when the keys' newest epoch is
    /// another.
    pub fn set_chain(&mut self, end: ChainEnd, keys: EpochKeys) -> Result<(), Error> {
        self.check_end(&end, Some(keys.latest().epoch()))?;
        if let Some(held) = self.trusted.as_deref().filter(|held| held.aspk != end.aspk) {
            self.previous.push(Self::fingerprint(&held.aspk));
        }
        if self.trusted.as_deref() != Some(&end) {
            self.refresh_signers = false;
        }
        self.setup_epoch = None;
        self.highest_seen = end.epoch;
        self.trusted = Some(Box::new(end));
        self.epoch_keys = Some(keys);
        Ok(())
    }

    /// Trusts a chain end before any epoch keys are opened at it, as a
    /// phone does from the answer that paired it, which also makes its
    /// epoch the highest seen. Refused are epoch 0, an epoch below the
    /// highest seen, another signing key at the epoch already trusted, and
    /// an epoch other than that of the epoch keys already kept.
    pub fn trust(&mut self, end: ChainEnd) -> Result<(), Error> {
        let kept = self.epoch_keys.as_ref().map(|keys| keys.latest().epoch());
        self.check_end(&end, kept)?;
        self.highest_seen = end.epoch;
        self.trusted = Some(Box::new(end));
        Ok(())
    }

    /// What both ways of trusting a chain end refuse. `keys` is the newest
    /// epoch of the epoch keys that would be kept beside it.
    fn check_end(&self, end: &ChainEnd, keys: Option<u32>) -> Result<(), Error> {
        if end.epoch == 0 {
            return Err(Error::NoEpoch);
        }
        if let Some(newest) = keys.filter(|newest| *newest != end.epoch) {
            return Err(Error::Mismatch {
                trusted: end.epoch,
                keys: newest,
            });
        }
        if end.epoch < self.highest_seen {
            return Err(Error::Rollback {
                epoch: end.epoch,
                seen: self.highest_seen,
            });
        }
        if self
            .trusted
            .as_ref()
            .is_some_and(|held| held.epoch == end.epoch && held.aspk != end.aspk)
        {
            return Err(Error::OtherKey { epoch: end.epoch });
        }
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

    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = Some(profile);
    }

    pub fn set_pending_keys(&mut self, keys: PendingKeys) {
        self.pending = Some(keys);
    }

    pub fn take_pending_keys(&mut self) -> Option<PendingKeys> {
        self.pending.take()
    }

    pub fn set_key_unshown(&mut self, unshown: bool) {
        self.key_unshown = unshown;
    }

    /// Keys set aside for resets the user confirmed, oldest first.
    pub fn retired(&self) -> &[RetiredKeys] {
        &self.retired
    }

    /// Moves the account key, the trusted chain end, the epoch keys and the
    /// highest epoch seen into [`RetiredKeys`], for an account the user
    /// confirmed was reset, so that keys can be made or taken afresh. The
    /// device keys the retired key certified are dropped, so that the
    /// machine registers again with new ones. Everything else stays, the
    /// device id among it. A record that trusts no chain end is left as it
    /// is.
    pub(crate) fn retire_keys(&mut self) {
        let Some(trusted) = self.trusted.take() else {
            return;
        };
        self.refresh_signers = false;
        self.setup_epoch = None;
        self.known.clear();
        self.retired.push(RetiredKeys {
            key: self.key.take(),
            unshown: std::mem::take(&mut self.key_unshown),
            trusted: *trusted,
            epoch_keys: self.epoch_keys.take(),
            highest_seen: std::mem::take(&mut self.highest_seen),
        });
        self.device_keys = None;
        self.pending_rotation = None;
        self.rewrite = None;
        self.signed_removals = SignedRemovals::default();
        self.supersede_pending();
    }

    /// Drops a pending registration, which may have succeeded with its
    /// answer lost: its id is remembered as removed, and kept to be deleted
    /// once a device is registered.
    pub(crate) fn supersede_pending(&mut self) {
        if let Some(pending) = self.pending_device.take() {
            let mut removed = crate::account_crypto::rotation::RemovedDevices::default();
            removed.insert(pending.device);
            self.remember_removed(&removed);
            if !self.superseded.contains(&pending.device) {
                self.superseded.push(pending.device);
            }
        }
    }

    /// What a machine does on finding itself removed or signed out: the
    /// tokens and device keys go, and everything else stays, the device id
    /// included so that the next sign-in can remove it, and the profile so
    /// that the user can be told whose account to sign in to again.
    pub fn drop_session(&mut self) {
        self.supersede_pending();
        self.tokens = None;
        self.device_keys = None;
    }

    /// What a phone does on finding itself removed or signed out: as
    /// [`Account::drop_session`], and the account key and the epoch keys go
    /// too. A phone can do nothing with them but hand them to whoever takes
    /// it, and comes back only by being paired again. The key the account
    /// is trusted under is public and stays.
    pub fn drop_phone_session(&mut self) {
        self.drop_session();
        self.key = None;
        self.epoch_keys = None;
        self.key_unshown = false;
        self.pending = None;
        self.pending_rotation = None;
        self.rewrite = None;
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
            .field("profile", &self.profile)
            .field("pending", &self.pending)
            .field("key_unshown", &self.key_unshown)
            .field("pending_rotation", &self.pending_rotation)
            .field("rewrite", &self.rewrite)
            .field("started_pairings", &self.started_pairings)
            .field("approvals", &self.approvals)
            .field("retired", &self.retired)
            .field("superseded", &self.superseded)
            .finish_non_exhaustive()
    }
}
