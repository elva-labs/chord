//! The bytes of the account store's items. Each starts with a four-byte
//! mark saying what it is, a version, and the length of what follows, which
//! is a run of fields: a tag, a 4-byte length and the bytes. Integers are
//! big-endian.
//!
//! A new field takes a new tag under the same version: a build that does not
//! know it keeps it as it is. The version goes up only for a change an
//! earlier build must not read.
//!
//! An account's record is at version 2, which holds the hybrid keys: the
//! ML-DSA-65 seed of the device signing key beside its Ed25519 seed, the
//! X-Wing seed of the device exchange key, and both halves of a trusted
//! account signing public key. A version 1 record holds the keys of an
//! account the server no longer serves, so it is read as an empty record:
//! the machine is signed out of that account, and the next save replaces
//! it. The list of accounts and the pointer to a record's parts hold no
//! keys and stay at version 1.

use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::account::{
    Account, PendingKeys, PendingRotation, PhoneFinish, Profile, RetiredKeys, Tokens,
};
use super::pairings::{Approvals, StartedPairings};
use crate::account_crypto::device::{DeviceKeys, DeviceSecrets};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{EpochKey, EpochKeys};
use crate::account_crypto::rotation::{ChainEnd, RemovedDevices};
use crate::account_crypto::wire::{
    DeviceCertificate, Fixed, HybridSignature, Id, SigningPublicKey,
};

/// The version of the list of accounts and of a pointer to parts.
pub(super) const VERSION: u8 = 1;
/// The version of an account's record.
pub(super) const ACCOUNT_VERSION: u8 = 2;
/// The account record's version whose keys are no longer the account's.
const ACCOUNT_RETIRED_VERSION: u8 = 1;
/// The mark, the version and the length.
const HEADER: usize = 9;

const INDEX: &[u8; 4] = b"CHIX";
const ACCOUNT: &[u8; 4] = b"CHAC";
const PARTS: &[u8; 4] = b"CHPT";

mod index_tag {
    pub const CURRENT: u8 = 1;
    pub const ACCOUNTS: u8 = 2;
}

mod tag {
    pub const ID: u8 = 1;
    pub const KEY: u8 = 2;
    pub const DEVICE: u8 = 3;
    pub const DEVICE_KEYS: u8 = 4;
    pub const TRUSTED: u8 = 5;
    pub const HIGHEST_SEEN: u8 = 6;
    pub const REMOVED: u8 = 7;
    pub const EPOCH_KEYS: u8 = 8;
    pub const TOKENS: u8 = 9;
    /// The login and the picture, each length-prefixed, empty for none.
    pub const PROFILE: u8 = 10;
    /// Present, and empty, while the account key waits to be shown.
    pub const KEY_UNSHOWN: u8 = 11;
    /// The account key, the epoch and key of the first epoch, the device's
    /// secrets and the device id, of keys made here and not yet known to be
    /// the account's.
    pub const PENDING_KEYS: u8 = 12;
    pub const PENDING_DEVICE: u8 = 13;
    /// The pairings started here to join, each its id, when it started
    /// (u64) and a byte that is 1 once its seal opened. Absent for none.
    pub const STARTED_PAIRINGS: u8 = 14;
    /// The pairings answered here, each its id, the joining device's id and
    /// when it was answered (u64). Absent for none.
    pub const APPROVALS: u8 = 15;
    /// Keys set aside for resets the user confirmed, one after another,
    /// each a byte of flags (1: a key is kept, 2: it was unshown), the key
    /// or 16 zero bytes, the trusted epoch and ASPK, the highest epoch
    /// seen, and a count of epoch keys followed by each epoch and key.
    /// Absent for none.
    pub const RETIRED: u8 = 16;
    /// The device ids of pending registrations a later one replaced, still
    /// to be deleted. Absent for none.
    pub const SUPERSEDED: u8 = 17;
    /// The display name of the profile, beside [`PROFILE`]. Absent for
    /// none.
    pub const PROFILE_NAME: u8 = 18;
    /// A new account key made here and not yet known to be the account's:
    /// the key, the new epoch and its key, a count of the devices left out
    /// (u32) followed by their ids, and the request's body. Absent for
    /// none.
    pub const PENDING_ROTATION: u8 = 19;
    /// The epoch (u32) records are still to be written again under after
    /// a new key made here. Absent for none.
    pub const REWRITE: u8 = 20;
    /// The last time (u64) the device signed a device ticket request with.
    /// Absent for none.
    pub const TICKET_TIME: u8 = 21;
    /// A phone's pairing it holds the answer to and has not finished: the
    /// pairing id, the poll secret, and the certificate the answer held,
    /// its account id, device id, DSK, DXK, time (u64) and both halves of
    /// its signature. Absent for none.
    pub const PHONE_FINISH: u8 = 22;
    /// The removals this machine signed, as JSON: the last one the account
    /// took and those not known to be taken. Absent for none.
    pub const SIGNED_REMOVALS: u8 = 23;
    /// Device ids and their first verified signing keys, in id order.
    pub const KNOWN: u8 = 24;
    pub const SETUP_EPOCH: u8 = 25;
    pub const PREVIOUS: u8 = 26;
    pub const PAUSED_PHONE: u8 = 27;
    pub const REFRESH_SIGNERS: u8 = 28;
}

/// An account signing public key: the Ed25519 key and then the ML-DSA-65
/// key.
const ASPK_LENGTH: usize = 32 + 1952;

/// A device's secrets: the DSK's Ed25519 seed, the DSK's ML-DSA-65 seed and
/// the DXK's X-Wing seed.
const DEVICE_SECRETS_LENGTH: usize = 32 + 32 + 32;

/// The length of a retired entry before its epoch keys.
const RETIRED_HEAD: usize = 1 + 16 + 4 + ASPK_LENGTH + 4 + 4;

/// The length of a phone's unfinished pairing: the pairing id, the poll
/// secret and the certificate.
const PHONE_FINISH_LENGTH: usize = 16 + 32 + 16 + 16 + ASPK_LENGTH + 1216 + 8 + 64 + 3309;

/// The length of the pending keys' field.
const PENDING_LENGTH: usize = 16 + 4 + 32 + DEVICE_SECRETS_LENGTH + 16;

mod parts_tag {
    pub const SLOT: u8 = 1;
    pub const COUNT: u8 = 2;
    pub const DIGEST: u8 = 3;
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unreadable {
    Corrupt,
    Newer(u8),
}

/// The device's secrets, as kept.
fn device_secrets(keys: &DeviceKeys) -> Zeroizing<Vec<u8>> {
    let secrets = keys.secrets();
    let mut value = Zeroizing::new(Vec::with_capacity(DEVICE_SECRETS_LENGTH));
    value.extend_from_slice(&*secrets.dsk_ed25519);
    value.extend_from_slice(&*secrets.dsk_ml_dsa);
    value.extend_from_slice(&*secrets.dxk);
    value
}

/// Builds device keys from their secrets, or finds them built already.
pub(super) type Build<'a> = dyn FnMut(&DeviceSecrets) -> DeviceKeys + 'a;

fn take_device_keys(bytes: &mut &[u8], build: &mut Build) -> Result<DeviceKeys, Unreadable> {
    let secrets = DeviceSecrets {
        dsk_ed25519: Zeroizing::new(array::<32>(take(bytes, 32)?)?),
        dsk_ml_dsa: Zeroizing::new(array::<32>(take(bytes, 32)?)?),
        dxk: Zeroizing::new(array::<32>(take(bytes, 32)?)?),
    };
    Ok(build(&secrets))
}

fn push_aspk(value: &mut Vec<u8>, aspk: &SigningPublicKey) {
    value.extend_from_slice(aspk.ed25519.as_bytes());
    value.extend_from_slice(aspk.ml_dsa_65.as_bytes());
}

fn encode_phone_finish(finish: &PhoneFinish) -> Zeroizing<Vec<u8>> {
    let certificate = &finish.certificate;
    let mut value = Zeroizing::new(Vec::with_capacity(PHONE_FINISH_LENGTH));
    value.extend_from_slice(finish.pairing.as_bytes());
    value.extend_from_slice(&finish.poll_secret[..]);
    value.extend_from_slice(certificate.account_id.as_bytes());
    value.extend_from_slice(certificate.device_id.as_bytes());
    push_aspk(&mut value, &certificate.dsk);
    value.extend_from_slice(certificate.dxk.as_bytes());
    value.extend_from_slice(&certificate.created.to_be_bytes());
    value.extend_from_slice(certificate.signature.ed25519.as_bytes());
    value.extend_from_slice(certificate.signature.ml_dsa_65.as_bytes());
    value
}

fn decode_phone_finish(value: &[u8]) -> Result<PhoneFinish, Unreadable> {
    if value.len() != PHONE_FINISH_LENGTH {
        return Err(Unreadable::Corrupt);
    }
    let mut rest = value;
    let pairing = id(take(&mut rest, 16)?)?;
    let poll_secret = Zeroizing::new(array::<32>(take(&mut rest, 32)?)?);
    let account_id = id(take(&mut rest, 16)?)?;
    let device_id = id(take(&mut rest, 16)?)?;
    let dsk = take_aspk(&mut rest)?;
    let dxk = Fixed::from(array::<1216>(take(&mut rest, 1216)?)?);
    let created = u64::from_be_bytes(array(take(&mut rest, 8)?)?);
    let signature = HybridSignature {
        ed25519: Fixed::from(array::<64>(take(&mut rest, 64)?)?),
        ml_dsa_65: Fixed::from(array::<3309>(take(&mut rest, 3309)?)?),
    };
    Ok(PhoneFinish {
        pairing,
        poll_secret,
        certificate: DeviceCertificate {
            account_id,
            device_id,
            dsk,
            dxk,
            created,
            signature,
        },
    })
}

fn take_aspk(bytes: &mut &[u8]) -> Result<SigningPublicKey, Unreadable> {
    Ok(SigningPublicKey {
        ed25519: Fixed::from(array::<32>(take(bytes, 32)?)?),
        ml_dsa_65: Fixed::from(array::<1952>(take(bytes, 1952)?)?),
    })
}

type Fields = Vec<(u8, Zeroizing<Vec<u8>>)>;

fn secret(bytes: &[u8]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(bytes.to_vec())
}

/// Allocates once, so that no copy of a secret is left behind by a buffer
/// that grew.
fn encode(mark: &[u8; 4], version: u8, fields: &Fields) -> Zeroizing<Vec<u8>> {
    let body: usize = fields.iter().map(|(_, value)| 5 + value.len()).sum();
    let length = |len: usize| u32::try_from(len).expect("a record fits in a u32 length");
    let mut out = Zeroizing::new(Vec::with_capacity(HEADER + body));
    out.extend_from_slice(mark);
    out.push(version);
    out.extend_from_slice(&length(body).to_be_bytes());
    for (tag, value) in fields {
        out.push(*tag);
        out.extend_from_slice(&length(value.len()).to_be_bytes());
        out.extend_from_slice(value);
    }
    out
}

fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Result<&'a [u8], Unreadable> {
    let (head, rest) = bytes.split_at_checked(len).ok_or(Unreadable::Corrupt)?;
    *bytes = rest;
    Ok(head)
}

fn array<const N: usize>(bytes: &[u8]) -> Result<[u8; N], Unreadable> {
    bytes.try_into().map_err(|_| Unreadable::Corrupt)
}

fn take_u32(bytes: &mut &[u8]) -> Result<u32, Unreadable> {
    Ok(u32::from_be_bytes(array(take(bytes, 4)?)?))
}

fn take_lp<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], Unreadable> {
    let len = take_u32(bytes)? as usize;
    take(bytes, len)
}

/// The version of an item with this mark.
fn version_of(mark: &[u8; 4], mut bytes: &[u8]) -> Result<u8, Unreadable> {
    if take(&mut bytes, 4)? != mark {
        return Err(Unreadable::Corrupt);
    }
    Ok(take(&mut bytes, 1)?[0])
}

/// The fields of an item with this mark and version, no tag twice.
fn decode<'a>(
    mark: &[u8; 4],
    expected: u8,
    mut bytes: &'a [u8],
) -> Result<Vec<(u8, &'a [u8])>, Unreadable> {
    if take(&mut bytes, 4)? != mark {
        return Err(Unreadable::Corrupt);
    }
    let version = take(&mut bytes, 1)?[0];
    if version > expected {
        return Err(Unreadable::Newer(version));
    }
    if version != expected || take_u32(&mut bytes)? as usize != bytes.len() {
        return Err(Unreadable::Corrupt);
    }
    let mut fields: Vec<(u8, &[u8])> = Vec::new();
    while !bytes.is_empty() {
        let tag = take(&mut bytes, 1)?[0];
        let value = take_lp(&mut bytes)?;
        if fields.iter().any(|(seen, _)| *seen == tag) {
            return Err(Unreadable::Corrupt);
        }
        fields.push((tag, value));
    }
    Ok(fields)
}

fn id(bytes: &[u8]) -> Result<Id, Unreadable> {
    Ok(Id::from(array::<16>(bytes)?))
}

/// Which accounts have items, and which one the machine is in.
#[derive(Default)]
pub(super) struct Index {
    pub current: Option<Id>,
    pub accounts: Vec<Id>,
}

impl Index {
    pub fn encode(&self) -> Zeroizing<Vec<u8>> {
        let mut fields = Fields::new();
        if let Some(current) = &self.current {
            fields.push((index_tag::CURRENT, secret(current.as_bytes())));
        }
        let accounts: Vec<u8> = self
            .accounts
            .iter()
            .flat_map(|id| id.as_bytes().to_vec())
            .collect();
        fields.push((index_tag::ACCOUNTS, Zeroizing::new(accounts)));
        encode(INDEX, VERSION, &fields)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Unreadable> {
        let mut index = Index::default();
        let mut listed = false;
        for (tag, value) in decode(INDEX, VERSION, bytes)? {
            match tag {
                index_tag::CURRENT => index.current = Some(id(value)?),
                index_tag::ACCOUNTS => {
                    let (ids, rest) = value.as_chunks::<16>();
                    if !rest.is_empty() {
                        return Err(Unreadable::Corrupt);
                    }
                    index.accounts = ids.iter().map(|id| Id::from(*id)).collect();
                    listed = true;
                }
                _ => {}
            }
        }
        let stray = index
            .current
            .is_some_and(|current| !index.accounts.contains(&current));
        if !listed || stray {
            return Err(Unreadable::Corrupt);
        }
        Ok(index)
    }
}

/// The tags and values of an account's record, in the order written.
#[cfg(test)]
pub(super) fn fields(bytes: &[u8]) -> Vec<(u8, &[u8])> {
    decode(ACCOUNT, ACCOUNT_VERSION, bytes).expect("a record this version wrote")
}

pub(super) fn encode_account(account: &Account) -> Zeroizing<Vec<u8>> {
    let mut fields = Fields::new();
    fields.push((tag::ID, secret(account.id.as_bytes())));
    if let Some(key) = &account.key {
        fields.push((tag::KEY, secret(key.as_bytes())));
    }
    if let Some(device) = &account.device {
        fields.push((tag::DEVICE, secret(device.as_bytes())));
    }
    if let Some(keys) = &account.device_keys {
        fields.push((tag::DEVICE_KEYS, device_secrets(keys)));
    }
    if let Some(end) = &account.trusted {
        let mut value = Zeroizing::new(Vec::with_capacity(4 + ASPK_LENGTH));
        value.extend_from_slice(&end.epoch.to_be_bytes());
        push_aspk(&mut value, &end.aspk);
        fields.push((tag::TRUSTED, value));
    }
    fields.push((
        tag::HIGHEST_SEEN,
        secret(&account.highest_seen.to_be_bytes()),
    ));
    fields.push((tag::REMOVED, Zeroizing::new(account.removed.to_bytes())));
    if let Some(keys) = &account.epoch_keys {
        let mut value = Zeroizing::new(Vec::with_capacity(36 * keys.iter().count()));
        for key in keys.iter() {
            value.extend_from_slice(&key.epoch().to_be_bytes());
            value.extend_from_slice(key.as_bytes());
        }
        fields.push((tag::EPOCH_KEYS, value));
    }
    if let Some(tokens) = &account.tokens {
        let (access, refresh) = (tokens.access().as_bytes(), tokens.refresh().as_bytes());
        let mut value = Zeroizing::new(Vec::with_capacity(16 + access.len() + refresh.len()));
        value.extend_from_slice(&tokens.access_expires().to_be_bytes());
        for token in [access, refresh] {
            let len = u32::try_from(token.len()).expect("a token fits in a u32 length");
            value.extend_from_slice(&len.to_be_bytes());
            value.extend_from_slice(token);
        }
        fields.push((tag::TOKENS, value));
    }
    if let Some(profile) = &account.profile {
        let parts = [&profile.login, &profile.picture].map(|part| part.as_deref().unwrap_or(""));
        let mut value = Zeroizing::new(Vec::with_capacity(
            8 + parts.iter().map(|p| p.len()).sum::<usize>(),
        ));
        for part in parts {
            let len = u32::try_from(part.len()).expect("a profile fits in a u32 length");
            value.extend_from_slice(&len.to_be_bytes());
            value.extend_from_slice(part.as_bytes());
        }
        fields.push((tag::PROFILE, value));
        if let Some(name) = profile.name.as_deref().filter(|name| !name.is_empty()) {
            fields.push((tag::PROFILE_NAME, Zeroizing::new(name.as_bytes().to_vec())));
        }
    }
    if account.key_unshown {
        fields.push((tag::KEY_UNSHOWN, Zeroizing::new(Vec::new())));
    }
    if let Some(pending) = &account.pending {
        let mut value = Zeroizing::new(Vec::with_capacity(PENDING_LENGTH));
        value.extend_from_slice(pending.key.as_bytes());
        value.extend_from_slice(&pending.epoch_key.epoch().to_be_bytes());
        value.extend_from_slice(pending.epoch_key.as_bytes());
        value.extend_from_slice(&device_secrets(&pending.device_keys));
        value.extend_from_slice(pending.device.as_bytes());
        fields.push((tag::PENDING_KEYS, value));
    }
    if let Some(rotation) = &account.pending_rotation {
        let count = u32::try_from(rotation.left_out.len()).expect("devices fit in a u32 count");
        let mut value = Zeroizing::new(Vec::with_capacity(
            56 + 16 * rotation.left_out.len() + rotation.request.len(),
        ));
        value.extend_from_slice(rotation.key.as_bytes());
        value.extend_from_slice(&rotation.epoch_key.epoch().to_be_bytes());
        value.extend_from_slice(rotation.epoch_key.as_bytes());
        value.extend_from_slice(&count.to_be_bytes());
        for device in &rotation.left_out {
            value.extend_from_slice(device.as_bytes());
        }
        value.extend_from_slice(&rotation.request);
        fields.push((tag::PENDING_ROTATION, value));
    }
    if let Some(epoch) = account.rewrite {
        fields.push((tag::REWRITE, secret(&epoch.to_be_bytes())));
    }
    if let Some(pending) = &account.pending_device {
        let mut bytes = Zeroizing::new(Vec::with_capacity(16 + DEVICE_SECRETS_LENGTH));
        bytes.extend_from_slice(pending.device.as_bytes());
        bytes.extend_from_slice(&device_secrets(&pending.keys));
        fields.push((tag::PENDING_DEVICE, bytes));
    }
    if !account.started_pairings.is_empty() {
        fields.push((
            tag::STARTED_PAIRINGS,
            Zeroizing::new(account.started_pairings.to_bytes()),
        ));
    }
    if !account.approvals.is_empty() {
        fields.push((tag::APPROVALS, Zeroizing::new(account.approvals.to_bytes())));
    }
    if let Some(time) = account.ticket_time {
        fields.push((tag::TICKET_TIME, secret(&time.to_be_bytes())));
    }
    if !account.retired.is_empty() {
        fields.push((tag::RETIRED, encode_retired(&account.retired)));
    }
    if !account.superseded.is_empty() {
        let ids: Vec<u8> = account
            .superseded
            .iter()
            .flat_map(|id| id.as_bytes().to_vec())
            .collect();
        fields.push((tag::SUPERSEDED, Zeroizing::new(ids)));
    }
    if let Some(finish) = &account.phone_finish {
        fields.push((tag::PHONE_FINISH, encode_phone_finish(finish)));
    }
    if !account.signed_removals.is_empty() {
        let value = serde_json::to_vec(&account.signed_removals).expect("statements serialize");
        fields.push((tag::SIGNED_REMOVALS, Zeroizing::new(value)));
    }
    if account.refresh_signers {
        fields.push((tag::REFRESH_SIGNERS, secret(&[])));
    }
    if let Some(paused) = &account.paused_phone {
        fields.push((tag::PAUSED_PHONE, secret(paused)));
    }
    if !account.previous.is_empty() {
        fields.push((tag::PREVIOUS, secret(account.previous.as_flattened())));
    }
    if let Some(epoch) = account.setup_epoch {
        fields.push((tag::SETUP_EPOCH, secret(&epoch.to_be_bytes())));
    }
    if !account.known.is_empty() {
        let mut known = Zeroizing::new(Vec::new());
        for (device, key) in &account.known {
            known.extend_from_slice(device.as_bytes());
            push_aspk(&mut known, key);
        }
        fields.push((tag::KNOWN, known));
    }
    for (tag, value) in &account.unknown {
        fields.push((*tag, secret(value)));
    }
    encode(ACCOUNT, ACCOUNT_VERSION, &fields)
}

/// Reads an account's record. A version 1 record reads as an empty one.
pub(super) fn decode_account(expected: &Id, bytes: &[u8]) -> Result<Account, Unreadable> {
    decode_account_with(expected, bytes, &mut DeviceKeys::from_secrets)
}

/// Reads an account's record, with `build` making its device keys.
pub(super) fn decode_account_with(
    expected: &Id,
    bytes: &[u8],
    build: &mut Build,
) -> Result<Account, Unreadable> {
    if version_of(ACCOUNT, bytes)? == ACCOUNT_RETIRED_VERSION {
        return Ok(Account::empty(*expected));
    }
    let mut account = Account::empty(*expected);
    let (mut named, mut seen) = (false, false);
    let mut profile_name = None;
    for (tag, value) in decode(ACCOUNT, ACCOUNT_VERSION, bytes)? {
        match tag {
            tag::PENDING_DEVICE => {
                let mut rest = value;
                let device = id(take(&mut rest, 16)?)?;
                let keys = take_device_keys(&mut rest, build)?;
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.pending_device = Some(super::PendingDevice { device, keys });
            }
            tag::ID => {
                if id(value)? != *expected {
                    return Err(Unreadable::Corrupt);
                }
                named = true;
            }
            tag::KEY => {
                let mut key = array::<16>(value)?;
                account.key = Some(AccountKey::from_bytes(&mut key));
            }
            tag::DEVICE => account.device = Some(id(value)?),
            tag::DEVICE_KEYS => {
                let mut rest = value;
                let keys = take_device_keys(&mut rest, build)?;
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.device_keys = Some(keys);
            }
            tag::TRUSTED => {
                let mut rest = value;
                let epoch = take_u32(&mut rest)?;
                let aspk = take_aspk(&mut rest)?;
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.trusted = Some(Box::new(ChainEnd { epoch, aspk }));
            }
            tag::HIGHEST_SEEN => {
                account.highest_seen = u32::from_be_bytes(array(value)?);
                seen = true;
            }
            tag::REMOVED => {
                account.removed =
                    RemovedDevices::from_bytes(value).map_err(|_| Unreadable::Corrupt)?;
            }
            tag::EPOCH_KEYS => {
                let (chunks, rest) = value.as_chunks::<36>();
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                let mut keys = Vec::with_capacity(chunks.len());
                for chunk in chunks {
                    let mut rest = &chunk[..];
                    let epoch = take_u32(&mut rest)?;
                    let mut key = array::<32>(rest)?;
                    keys.push(EpochKey::from_bytes(epoch, &mut key));
                }
                account.epoch_keys =
                    Some(EpochKeys::from_keys(keys).map_err(|_| Unreadable::Corrupt)?);
            }
            tag::TOKENS => {
                let mut rest = value;
                let expires = u64::from_be_bytes(array(take(&mut rest, 8)?)?);
                let access = text(take_lp(&mut rest)?)?;
                let refresh = text(take_lp(&mut rest)?)?;
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.tokens = Some(Tokens::new(access, expires, refresh));
            }
            tag::PROFILE => {
                let mut rest = value;
                let mut part = || -> Result<Option<String>, Unreadable> {
                    let text = std::str::from_utf8(take_lp(&mut rest)?)
                        .map_err(|_| Unreadable::Corrupt)?;
                    Ok((!text.is_empty()).then(|| text.to_string()))
                };
                let (login, picture) = (part()?, part()?);
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.profile = Some(Profile {
                    login,
                    picture,
                    name: None,
                });
            }
            tag::PROFILE_NAME => {
                let name = std::str::from_utf8(value).map_err(|_| Unreadable::Corrupt)?;
                profile_name = (!name.is_empty()).then(|| name.to_string());
            }
            tag::KEY_UNSHOWN => {
                if !value.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.key_unshown = true;
            }
            tag::PENDING_KEYS => {
                if value.len() != PENDING_LENGTH {
                    return Err(Unreadable::Corrupt);
                }
                let mut rest = value;
                let key = AccountKey::from_bytes(&mut array::<16>(take(&mut rest, 16)?)?);
                let epoch = take_u32(&mut rest)?;
                let epoch_key =
                    EpochKey::from_bytes(epoch, &mut array::<32>(take(&mut rest, 32)?)?);
                let device_keys = take_device_keys(&mut rest, build)?;
                let device = id(rest)?;
                account.pending = Some(PendingKeys {
                    key,
                    epoch_key,
                    device_keys,
                    device,
                });
            }
            tag::STARTED_PAIRINGS => {
                account.started_pairings =
                    StartedPairings::from_bytes(value).ok_or(Unreadable::Corrupt)?;
            }
            tag::APPROVALS => {
                account.approvals = Approvals::from_bytes(value).ok_or(Unreadable::Corrupt)?;
            }
            tag::RETIRED => account.retired = decode_retired(value)?,
            tag::PENDING_ROTATION => {
                let mut rest = value;
                let key = AccountKey::from_bytes(&mut array::<16>(take(&mut rest, 16)?)?);
                let epoch = take_u32(&mut rest)?;
                let epoch_key =
                    EpochKey::from_bytes(epoch, &mut array::<32>(take(&mut rest, 32)?)?);
                let count = take_u32(&mut rest)? as usize;
                let ids = take(&mut rest, count.checked_mul(16).ok_or(Unreadable::Corrupt)?)?;
                let left_out = ids
                    .as_chunks::<16>()
                    .0
                    .iter()
                    .map(|id| Id::from(*id))
                    .collect();
                if rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.pending_rotation = Some(PendingRotation {
                    key,
                    epoch_key,
                    left_out,
                    request: rest.to_vec(),
                });
            }
            tag::REWRITE => account.rewrite = Some(u32::from_be_bytes(array(value)?)),
            tag::TICKET_TIME => account.ticket_time = Some(u64::from_be_bytes(array(value)?)),
            tag::SUPERSEDED => {
                let (ids, rest) = value.as_chunks::<16>();
                if !rest.is_empty() {
                    return Err(Unreadable::Corrupt);
                }
                account.superseded = ids.iter().map(|id| Id::from(*id)).collect();
            }
            tag::PHONE_FINISH => account.set_phone_finish(decode_phone_finish(value)?),
            tag::SIGNED_REMOVALS => {
                account.signed_removals =
                    serde_json::from_slice(value).map_err(|_| Unreadable::Corrupt)?;
            }
            tag::REFRESH_SIGNERS => account.refresh_signers = true,
            tag::PAUSED_PHONE => account.paused_phone = Some(secret(value)),
            tag::PREVIOUS => {
                account.previous = value.chunks(32).map(array).collect::<Result<_, _>>()?;
            }
            tag::SETUP_EPOCH => account.setup_epoch = Some(u32::from_be_bytes(array(value)?)),
            tag::KNOWN => {
                let mut rest = value;
                while !rest.is_empty() {
                    let device = id(take(&mut rest, 16)?)?;
                    account.known.insert(device, take_aspk(&mut rest)?);
                }
            }
            other => account.unknown.push((other, secret(value))),
        }
    }
    if let Some(profile) = &mut account.profile {
        profile.name = profile_name;
    }
    let newest = [
        account.trusted.as_ref().map(|end| end.epoch),
        account.epoch_keys.as_ref().map(|k| k.latest().epoch()),
    ];
    let above = newest
        .into_iter()
        .flatten()
        .any(|e| e > account.highest_seen);
    // Where both are kept, they and the highest epoch seen are one epoch.
    let apart = match newest {
        [Some(trusted), Some(keys)] => trusted != keys || keys != account.highest_seen,
        _ => false,
    };
    if !named || !seen || above || apart {
        return Err(Unreadable::Corrupt);
    }
    Ok(account)
}

fn encode_retired(retired: &[RetiredKeys]) -> Zeroizing<Vec<u8>> {
    let epochs = |entry: &RetiredKeys| entry.epoch_keys.iter().flat_map(|k| k.iter()).count();
    let length = retired
        .iter()
        .map(|entry| RETIRED_HEAD + 36 * epochs(entry))
        .sum();
    let mut value = Zeroizing::new(Vec::with_capacity(length));
    for entry in retired {
        value.push(u8::from(entry.key.is_some()) | (u8::from(entry.unshown) << 1));
        match &entry.key {
            Some(key) => value.extend_from_slice(key.as_bytes()),
            None => value.extend_from_slice(&[0; 16]),
        }
        value.extend_from_slice(&entry.trusted.epoch.to_be_bytes());
        push_aspk(&mut value, &entry.trusted.aspk);
        value.extend_from_slice(&entry.highest_seen.to_be_bytes());
        let count = u32::try_from(epochs(entry)).expect("epoch keys fit in a u32 count");
        value.extend_from_slice(&count.to_be_bytes());
        for key in entry.epoch_keys.iter().flat_map(|k| k.iter()) {
            value.extend_from_slice(&key.epoch().to_be_bytes());
            value.extend_from_slice(key.as_bytes());
        }
    }
    value
}

fn decode_retired(mut rest: &[u8]) -> Result<Vec<RetiredKeys>, Unreadable> {
    let mut retired = Vec::new();
    while !rest.is_empty() {
        let flags = take(&mut rest, 1)?[0];
        if flags > 3 {
            return Err(Unreadable::Corrupt);
        }
        let mut key = array::<16>(take(&mut rest, 16)?)?;
        let key = if flags & 1 == 1 {
            Some(AccountKey::from_bytes(&mut key))
        } else {
            key.zeroize();
            None
        };
        let epoch = take_u32(&mut rest)?;
        let aspk = take_aspk(&mut rest)?;
        let highest_seen = take_u32(&mut rest)?;
        let count = take_u32(&mut rest)? as usize;
        let mut keys = Vec::new();
        for _ in 0..count {
            let epoch = take_u32(&mut rest)?;
            let mut key = array::<32>(take(&mut rest, 32)?)?;
            keys.push(EpochKey::from_bytes(epoch, &mut key));
        }
        let epoch_keys = match keys.is_empty() {
            true => None,
            false => Some(EpochKeys::from_keys(keys).map_err(|_| Unreadable::Corrupt)?),
        };
        retired.push(RetiredKeys {
            key,
            unshown: flags & 2 == 2,
            trusted: ChainEnd { epoch, aspk },
            epoch_keys,
            highest_seen,
        });
    }
    Ok(retired)
}

fn text(bytes: &[u8]) -> Result<Zeroizing<String>, Unreadable> {
    let text = std::str::from_utf8(bytes).map_err(|_| Unreadable::Corrupt)?;
    Ok(Zeroizing::new(text.to_string()))
}

/// Where a record too long for one item is: `count` items in one of two
/// slots, which together have this digest.
pub(super) struct Parts {
    pub slot: u8,
    pub count: u32,
    pub digest: [u8; 32],
}

impl Parts {
    /// Whether an account's head item points to parts, rather than holding
    /// the record itself.
    pub fn is_pointer(head: &[u8]) -> bool {
        head.starts_with(PARTS)
    }

    pub fn digest_of(record: &[u8]) -> [u8; 32] {
        Sha256::digest(record).into()
    }

    pub fn encode(&self) -> Zeroizing<Vec<u8>> {
        encode(
            PARTS,
            VERSION,
            &vec![
                (parts_tag::SLOT, secret(&[self.slot])),
                (parts_tag::COUNT, secret(&self.count.to_be_bytes())),
                (parts_tag::DIGEST, secret(&self.digest)),
            ],
        )
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Unreadable> {
        let (mut slot, mut count, mut digest) = (None, None, None);
        for (tag, value) in decode(PARTS, VERSION, bytes)? {
            match tag {
                parts_tag::SLOT => slot = Some(array::<1>(value)?[0]),
                parts_tag::COUNT => count = Some(u32::from_be_bytes(array(value)?)),
                parts_tag::DIGEST => digest = Some(array(value)?),
                _ => {}
            }
        }
        match (slot, count, digest) {
            (Some(slot @ 0..=1), Some(count), Some(digest)) => Ok(Parts {
                slot,
                count,
                digest,
            }),
            _ => Err(Unreadable::Corrupt),
        }
    }
}
