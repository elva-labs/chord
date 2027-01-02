//! A new account key: the plan of which devices keep the key, the rotation
//! request that carries it to them, and, on every other device, the check
//! of the statements that lead to it and the opening of its sealed key.

use std::collections::BTreeSet;

use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};
use rand_core::CryptoRng;
use zeroize::Zeroizing;

use super::bytes::ByteString;
use super::derive::AccountSecrets;
use super::device::{certify_with, unsigned, verify_certificate, DeviceKeys};
use super::hybrid::verify_hybrid;
use super::key::AccountKey;
use super::keyring::{self, EpochKeys};
use super::wire::{
    AccountKeys, DeviceCertificate, DeviceList, ExchangeKey, Fixed, Id, RotateKeys,
    RotationStatement, SealedAccountKey, SealedKeyFor, SigningPublicKey,
};
use super::{rng, Error};

type PublicKey = <XWing as Kem>::PublicKey;
type PrivateKey = <XWing as Kem>::PrivateKey;
type EncappedKey = <XWing as Kem>::EncappedKey;

/// The ids of the devices this machine removed from the account: with
/// "Remove", with "Not me", and by leaving them out of a rotation. A
/// rotation never seals the key to one of them, whatever the list says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemovedDevices(BTreeSet<Id>);

impl RemovedDevices {
    pub fn insert(&mut self, device: Id) {
        self.0.insert(device);
    }

    pub fn contains(&self, device: &Id) -> bool {
        self.0.contains(device)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Id> {
        self.0.iter()
    }

    /// The ids, 16 bytes each, in ascending order, as kept under the
    /// account's id.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0
            .iter()
            .flat_map(|id| id.as_bytes().to_vec())
            .collect()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let (ids, rest) = bytes.as_chunks::<16>();
        if !rest.is_empty() {
            return Err(Error::Malformed("removed devices"));
        }
        Ok(RemovedDevices(ids.iter().map(|id| Id::from(*id)).collect()))
    }
}

/// Why a device in the list gets no new key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    /// Its certificate does not verify against the ASPK this machine
    /// trusts, or names another device or account.
    Certificate,
    /// It was removed before, by this machine or by a signed removal this
    /// machine holds.
    Removed,
    /// The user took it out of the list.
    ByUser,
}

/// The devices a new account key goes to, worked out from the device list
/// before anything is generated, for the user to confirm.
#[derive(Debug, Clone)]
pub struct RotationPlan {
    account: Id,
    keep: Vec<DeviceCertificate>,
    left_out: Vec<(Id, LeftOut)>,
    devices_version: u64,
}

impl RotationPlan {
    /// The certificates, verified, of the devices that will keep the key.
    pub fn keep(&self) -> &[DeviceCertificate] {
        &self.keep
    }

    /// The devices that will be left out, and so removed, with why.
    pub fn left_out(&self) -> &[(Id, LeftOut)] {
        &self.left_out
    }

    /// The devices version of the list the plan was made from.
    pub fn devices_version(&self) -> u64 {
        self.devices_version
    }

    /// Takes a device out of the list, as the user asked. Returns whether
    /// it was among those keeping the key.
    pub fn leave_out(&mut self, device: &Id) -> bool {
        let before = self.keep.len();
        self.keep.retain(|cert| cert.device_id != *device);
        let taken = self.keep.len() != before;
        if taken {
            self.left_out.push((*device, LeftOut::ByUser));
        }
        taken
    }
}

/// Steps 1 to 3 of a new account key: every device in the list whose
/// certificate verifies against `aspk`, names the device it is listed as,
/// and is not among `removed` keeps the key; the rest are left out.
pub fn plan(
    aspk: &SigningPublicKey,
    account: &Id,
    list: &DeviceList,
    removed: &RemovedDevices,
) -> RotationPlan {
    let mut keep = Vec::new();
    let mut left_out = Vec::new();
    for device in &list.devices {
        let cert = &device.certificate;
        if verify_certificate(aspk, account, &device.id, cert).is_err() {
            left_out.push((device.id, LeftOut::Certificate));
        } else if removed.contains(&device.id) {
            left_out.push((device.id, LeftOut::Removed));
        } else {
            keep.push(cert.clone());
        }
    }
    RotationPlan {
        account: *account,
        keep,
        left_out,
        devices_version: list.version,
    }
}

/// A new account key and everything made with it. Nothing here is stored
/// until the request succeeds; on `409 devices_changed` all of it is
/// dropped and the plan made again from a fresh list.
#[derive(Debug)]
pub struct Rotation {
    pub key: AccountKey,
    pub secrets: AccountSecrets,
    pub keys: EpochKeys,
    pub request: RotateKeys,
    /// The devices the rotation leaves out, to add to the removed devices
    /// once the request succeeds.
    pub left_out: Vec<Id>,
}

/// The HPKE info a new account key is sealed to a device with.
fn rekey_info(account: &Id, device: &Id, to: u32) -> Vec<u8> {
    ByteString::default()
        .lp(b"chord rekey v2")
        .lp(account.as_bytes())
        .lp(device.as_bytes())
        .u32(to)
        .finish()
}

/// Steps 5 to 9 of a new account key, once the user has confirmed the
/// plan. `old` are the secrets of the current key, `keys` the epoch keys it
/// holds, `trusted` the chain end this machine last verified, which `old`
/// and `keys` must match, `this_device` the rotating machine, which must be
/// among those kept, and `created` the time of the statement.
///
/// The new certificates keep each device's keys and the time of the
/// certificate they replace.
pub fn rotate(
    plan: &RotationPlan,
    old: &AccountSecrets,
    keys: &EpochKeys,
    trusted: &ChainEnd,
    this_device: &Id,
    created: u64,
) -> Result<Rotation, Error> {
    rotate_with(
        &mut rng::os(),
        plan,
        old,
        keys,
        trusted,
        this_device,
        created,
    )
}

pub(crate) fn rotate_with(
    rng: &mut impl CryptoRng,
    plan: &RotationPlan,
    old: &AccountSecrets,
    keys: &EpochKeys,
    trusted: &ChainEnd,
    this_device: &Id,
    created: u64,
) -> Result<Rotation, Error> {
    if old.aspk() != trusted.aspk {
        return Err(Error::Chain("the old key is not the trusted chain's"));
    }
    if keys.latest().epoch() != trusted.epoch {
        return Err(Error::Chain(
            "the epoch keys are not at the trusted chain's end",
        ));
    }
    if !plan.keep.iter().any(|cert| cert.device_id == *this_device) {
        return Err(Error::Malformed("the rotating device is not kept"));
    }
    let account = &plan.account;

    let key = AccountKey::generate_with(rng);
    let secrets = key.derive(account);
    let new_keys = keys.next_with(rng);
    let keyring = keyring::seal_with(rng, &secrets.kek, account, &new_keys);

    let from = keys.latest().epoch();
    let to = new_keys.latest().epoch();
    let mut statement = RotationStatement {
        device_proof: None,
        account_id: *account,
        from_epoch: from,
        to_epoch: to,
        aspk: secrets.aspk(),
        created,
        signature: unsigned(),
    };
    statement.signature = old.ask.sign_with(rng, &statement.signing_bytes());

    let certificates = plan
        .keep
        .iter()
        .map(|cert| {
            certify_with(
                rng,
                &secrets.ask,
                account,
                &cert.device_id,
                &cert.dsk,
                &cert.dxk,
                cert.created,
            )
        })
        .collect();

    let sealed = plan
        .keep
        .iter()
        .filter(|cert| cert.device_id != *this_device)
        .map(|cert| {
            Ok(SealedKeyFor {
                device_id: cert.device_id,
                key: seal_key(rng, &key, account, &cert.device_id, &cert.dxk, to)?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;

    Ok(Rotation {
        key,
        secrets,
        keys: new_keys,
        request: RotateKeys {
            statement,
            keyring,
            certificates,
            sealed,
            devices_version: plan.devices_version,
        },
        left_out: plan.left_out.iter().map(|(id, _)| *id).collect(),
    })
}

/// Seals the account key to a device's DXK with HPKE base mode, X-Wing,
/// HKDF-SHA256 and ChaCha20-Poly1305, and no associated data. The
/// plaintext is the key's 16 bytes. X-Wing draws its 64 bytes of
/// encapsulation randomness from `rng`.
fn seal_key(
    rng: &mut impl CryptoRng,
    key: &AccountKey,
    account: &Id,
    device: &Id,
    dxk: &ExchangeKey,
    to: u32,
) -> Result<SealedAccountKey, Error> {
    let (enc, ciphertext) = hpke_seal(
        rng,
        dxk.as_bytes(),
        &rekey_info(account, device, to),
        key.as_bytes(),
    )
    .ok_or(Error::Malformed("device DXK"))?;
    let enc: [u8; 1120] = enc
        .as_slice()
        .try_into()
        .expect("an X-Wing ciphertext is 1,120 bytes");
    let ciphertext: [u8; 32] = ciphertext
        .as_slice()
        .try_into()
        .expect("a sealed account key is 16 bytes and a 16-byte tag");
    Ok(SealedAccountKey {
        epoch: to,
        enc: Fixed::from(enc),
        ciphertext: Fixed::from(ciphertext),
    })
}

/// HPKE base mode with X-Wing, HKDF-SHA256 and ChaCha20-Poly1305, single
/// shot and with no associated data, to the X-Wing public key `recipient`:
/// the encapsulated key and the ciphertext. None when `recipient` is not
/// an X-Wing public key.
pub(super) fn hpke_seal(
    rng: &mut impl CryptoRng,
    recipient: &[u8],
    info: &[u8],
    plaintext: &[u8],
) -> Option<(Vec<u8>, Vec<u8>)> {
    let recipient = PublicKey::from_bytes(recipient).ok()?;
    let (enc, ciphertext) = hpke::single_shot_seal_with_rng::<ChaCha20Poly1305, HkdfSha256, XWing>(
        &OpModeS::Base,
        &recipient,
        info,
        plaintext,
        &[],
        rng,
    )
    .ok()?;
    Some((enc.to_bytes().to_vec(), ciphertext))
}

/// Opens what [`hpke_seal`] sealed, with the X-Wing private key
/// `recipient`, the 32-byte seed.
pub(super) fn hpke_open(
    recipient: &[u8],
    enc: &[u8],
    info: &[u8],
    ciphertext: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let recipient =
        PrivateKey::from_bytes(recipient).map_err(|_| Error::Malformed("device DXK"))?;
    let enc = EncappedKey::from_bytes(enc).map_err(|_| Error::Malformed("sealed key"))?;
    hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, XWing>(
        &OpModeR::Base,
        &recipient,
        &enc,
        info,
        ciphertext,
        &[],
    )
    .map(Zeroizing::new)
    .map_err(|_| Error::Open)
}

/// [`seal_key`] with the system's randomness, for tests that seal a key
/// of their own.
#[cfg(test)]
pub(crate) fn seal_key_to(
    key: &AccountKey,
    account: &Id,
    device: &Id,
    dxk: &ExchangeKey,
    to: u32,
) -> Result<SealedAccountKey, Error> {
    seal_key(&mut rng::os(), key, account, device, dxk, to)
}

/// Bind the rotating device to the same statement the old account key signs.
pub(crate) fn approve(statement: &mut RotationStatement, device_id: Id, keys: &DeviceKeys) {
    statement.device_proof = Some(super::wire::RotationDeviceProof {
        device_id,
        signature: keys.sign(&statement.device_signing_bytes(&device_id)),
    });
}

/// Where a verified chain of rotation statements ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainEnd {
    pub epoch: u32,
    pub aspk: SigningPublicKey,
}

/// Verifies the statements that lead from the ASPK this machine trusts,
/// at the epoch it holds, to the keys the server returned. Each statement
/// must be for this account, start at the epoch the one before ended at,
/// go up by one, and be signed by the previous account key and a device
/// known before this read that this machine has not seen removed. The
/// chain must end at the server's ASPK and its keyring's newest epoch.
pub fn verify_chain(
    trusted: &SigningPublicKey,
    account: &Id,
    held_epoch: u32,
    keys: &AccountKeys,
    known: &std::collections::BTreeMap<Id, SigningPublicKey>,
    removed: &RemovedDevices,
) -> Result<ChainEnd, Error> {
    if keys.keyring.latest < held_epoch {
        return Err(Error::Rollback {
            latest: keys.keyring.latest,
            seen: held_epoch,
        });
    }
    let mut end = ChainEnd {
        epoch: held_epoch,
        aspk: trusted.clone(),
    };
    for statement in &keys.rotations {
        if statement.account_id != *account {
            return Err(Error::OtherAccount);
        }
        if statement.from_epoch != end.epoch {
            return Err(Error::Chain("a statement starts at another epoch"));
        }
        if end.epoch.checked_add(1) != Some(statement.to_epoch) {
            return Err(Error::Chain("a statement skips an epoch"));
        }
        verify_hybrid(&end.aspk, &statement.signing_bytes(), &statement.signature)?;
        let proof = statement.device_proof.as_ref().ok_or(Error::Signature)?;
        let key = known
            .get(&proof.device_id)
            .filter(|_| !removed.contains(&proof.device_id))
            .ok_or(Error::Signature)?;
        verify_hybrid(
            key,
            &statement.device_signing_bytes(&proof.device_id),
            &proof.signature,
        )?;
        end = ChainEnd {
            epoch: statement.to_epoch,
            aspk: statement.aspk.clone(),
        };
    }
    if end.epoch != keys.keyring.latest {
        return Err(Error::Chain("the statements end below the keyring's epoch"));
    }
    if end.aspk != keys.aspk {
        return Err(Error::Chain("the statements end at another ASPK"));
    }
    Ok(end)
}

/// Opens the account key sealed to this device in the rotation that ended
/// the chain, and checks that it derives the chain's last ASPK. A key sealed
/// for an earlier epoch means a later rotation left this machine out, which
/// is [`Error::Removed`].
pub fn open_sealed_key(
    device_keys: &DeviceKeys,
    account: &Id,
    device: &Id,
    end: &ChainEnd,
    sealed: &SealedAccountKey,
) -> Result<(AccountKey, AccountSecrets), Error> {
    if sealed.epoch < end.epoch {
        return Err(Error::Removed);
    }
    if sealed.epoch != end.epoch {
        return Err(Error::Chain("the sealed key is for another epoch"));
    }
    let plaintext = hpke_open(
        device_keys.dxk().as_bytes(),
        sealed.enc.as_bytes(),
        &rekey_info(account, device, sealed.epoch),
        sealed.ciphertext.as_bytes(),
    )?;
    let mut bytes: [u8; 16] = plaintext[..]
        .try_into()
        .map_err(|_| Error::Malformed("sealed key length"))?;
    let key = AccountKey::from_bytes(&mut bytes);
    let secrets = key.check(account, &end.aspk)?;
    Ok((key, secrets))
}
