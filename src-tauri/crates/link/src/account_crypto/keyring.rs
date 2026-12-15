//! Epoch keys and the keyring the server holds for them. The newest epoch
//! key is wrapped under a key derived from the KEK, and every older one
//! under a key derived from the newest, so the account key opens the
//! newest and the newest opens the rest.

use std::collections::BTreeSet;
use std::fmt;

use rand_core::CryptoRng;
use zeroize::{Zeroize, ZeroizeOnDrop};

use super::bytes::ByteString;
use super::derive::{wrap_key_latest, wrap_key_older, Kek};
use super::envelope::{epoch_of, open_with_key, seal_with_key};
use super::wire::{Bytes, Id, Keyring, OlderKey};
use super::{rng, Error};

/// One epoch's key, from which every content key of that epoch is derived.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct EpochKey {
    #[zeroize(skip)]
    epoch: u32,
    key: [u8; 32],
}

impl EpochKey {
    /// A key the caller already holds, such as one kept in the keychain,
    /// from its 32 bytes, which are zeroized once copied.
    pub fn from_bytes(epoch: u32, bytes: &mut [u8; 32]) -> Self {
        let key = EpochKey { epoch, key: *bytes };
        bytes.zeroize();
        key
    }

    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.key
    }

    fn generate_with(rng: &mut impl CryptoRng, epoch: u32) -> Self {
        EpochKey {
            epoch,
            key: rng::bytes(rng),
        }
    }
}

impl fmt::Debug for EpochKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "EpochKey({}, ..)", self.epoch)
    }
}

/// Every epoch key of an account: the newest, which new content is sealed
/// under, and the older ones still needed to open what was sealed before.
#[derive(Clone, Debug)]
pub struct EpochKeys {
    latest: EpochKey,
    /// Ascending by epoch, each below `latest`.
    older: Vec<EpochKey>,
}

impl EpochKeys {
    /// The keys of a new account: one fresh key for epoch 1.
    pub fn first() -> Self {
        Self::first_with(&mut rng::os())
    }

    pub(crate) fn first_with(rng: &mut impl CryptoRng) -> Self {
        EpochKeys {
            latest: EpochKey::generate_with(rng, 1),
            older: Vec::new(),
        }
    }

    /// These keys with one more: a fresh key for the next epoch, which
    /// becomes the newest, and the current newest kept among the older.
    pub fn next(&self) -> Self {
        self.next_with(&mut rng::os())
    }

    pub(crate) fn next_with(&self, rng: &mut impl CryptoRng) -> Self {
        let epoch = self
            .latest
            .epoch
            .checked_add(1)
            .expect("an account does not run out of epochs");
        let mut older = self.older.clone();
        older.push(self.latest.clone());
        EpochKeys {
            latest: EpochKey::generate_with(rng, epoch),
            older,
        }
    }

    /// Keys the caller already holds. The newest is the one with the
    /// highest epoch; no two may share an epoch.
    pub fn from_keys(keys: Vec<EpochKey>) -> Result<Self, Error> {
        let mut keys = keys;
        keys.sort_by_key(EpochKey::epoch);
        let latest = keys.pop().ok_or(Error::Malformed("no epoch keys"))?;
        let older = keys;
        check_epochs(latest.epoch, older.iter().map(EpochKey::epoch))?;
        Ok(EpochKeys { latest, older })
    }

    /// The newest key, which new content is sealed under.
    pub fn latest(&self) -> &EpochKey {
        &self.latest
    }

    /// The key of `epoch`, if these keys hold it.
    pub fn get(&self, epoch: u32) -> Option<&EpochKey> {
        if epoch == self.latest.epoch {
            return Some(&self.latest);
        }
        self.older.iter().find(|key| key.epoch == epoch)
    }

    /// Every key, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &EpochKey> {
        self.older.iter().chain(std::iter::once(&self.latest))
    }
}

fn check_epochs(latest: u32, older: impl Iterator<Item = u32>) -> Result<(), Error> {
    if latest == 0 {
        return Err(Error::Malformed("keyring epoch 0"));
    }
    let mut seen = BTreeSet::new();
    for epoch in older {
        if epoch == 0 || epoch >= latest {
            return Err(Error::Malformed("keyring older epoch"));
        }
        if !seen.insert(epoch) {
            return Err(Error::Malformed("keyring repeats an epoch"));
        }
    }
    Ok(())
}

/// The associated data, after the version byte, of the `wrapped` slot.
fn latest_place(account: &Id, latest: u32) -> Vec<u8> {
    ByteString::default()
        .lp(b"chord keyring v1")
        .lp(account.as_bytes())
        .u32(latest)
        .finish()
}

/// The associated data, after the version byte, of an `older` entry.
fn older_place(account: &Id, epoch: u32) -> Vec<u8> {
    ByteString::default()
        .lp(b"chord keyring v1 older")
        .lp(account.as_bytes())
        .u32(epoch)
        .finish()
}

/// The keyring that holds `keys` for the account, the newest wrapped under
/// the KEK's wrap key and the older ones, ascending, under the newest's.
pub fn seal(kek: &Kek, account: &Id, keys: &EpochKeys) -> Keyring {
    seal_with(&mut rng::os(), kek, account, keys)
}

pub(crate) fn seal_with(
    rng: &mut impl CryptoRng,
    kek: &Kek,
    account: &Id,
    keys: &EpochKeys,
) -> Keyring {
    let latest = keys.latest();
    let wrapped = seal_with_key(
        rng,
        &wrap_key_latest(kek, account),
        latest.epoch,
        &latest_place(account, latest.epoch),
        latest.as_bytes(),
    );
    let older_key = wrap_key_older(latest.as_bytes(), account);
    let older = keys
        .older
        .iter()
        .map(|key| OlderKey {
            epoch: key.epoch,
            wrapped: Bytes::from(seal_with_key(
                rng,
                &older_key,
                key.epoch,
                &older_place(account, key.epoch),
                key.as_bytes(),
            )),
        })
        .collect();
    Keyring {
        latest: latest.epoch,
        wrapped: Bytes::from(wrapped),
        older,
    }
}

/// Opens a keyring with the account's KEK.
///
/// `highest_seen` is the highest epoch this machine has held for the
/// account, or 0 for none; a keyring whose newest epoch is below it is
/// refused as a rollback. Each wrapped key must say the epoch its slot
/// names.
pub fn open(
    kek: &Kek,
    account: &Id,
    keyring: &Keyring,
    highest_seen: u32,
) -> Result<EpochKeys, Error> {
    check_epochs(keyring.latest, keyring.older.iter().map(|o| o.epoch))?;
    if keyring.latest < highest_seen {
        return Err(Error::Rollback {
            latest: keyring.latest,
            seen: highest_seen,
        });
    }

    let latest = unwrap(
        &wrap_key_latest(kek, account),
        keyring.latest,
        &latest_place(account, keyring.latest),
        keyring.wrapped.as_slice(),
    )?;
    let older_key = wrap_key_older(latest.as_bytes(), account);
    let mut older = keyring
        .older
        .iter()
        .map(|entry| {
            unwrap(
                &older_key,
                entry.epoch,
                &older_place(account, entry.epoch),
                entry.wrapped.as_slice(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    older.sort_by_key(EpochKey::epoch);
    Ok(EpochKeys { latest, older })
}

fn unwrap(key: &[u8; 32], epoch: u32, place: &[u8], envelope: &[u8]) -> Result<EpochKey, Error> {
    if epoch_of(envelope)? != epoch {
        return Err(Error::Malformed("keyring slot epoch"));
    }
    let plaintext = open_with_key(key, place, envelope)?;
    let key: [u8; 32] = plaintext[..]
        .try_into()
        .map_err(|_| Error::Malformed("epoch key length"))?;
    Ok(EpochKey { epoch, key })
}
