//! What is derived with HKDF-SHA256: the key-encryption key and the account
//! signing key from the account key, the two wrap keys of the keyring, and
//! the content key of each kind of envelope.

use std::fmt;

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use rand_core::CryptoRng;

use super::hybrid::HybridSigningKey;
use super::key::AccountKey;
use super::wire::{HybridSignature, Id, SigningPublicKey};
use super::Error;

const KEK_INFO: &[u8] = b"chord account v1 kek";
const SIGNING_INFO: &[u8] = b"chord account v1 signing";
const SIGNING_ML_DSA_INFO: &[u8] = b"chord account v1 signing ml-dsa-65";
pub(crate) const PROJECT_ID_INFO: &[u8] = b"chord account v1 project id";
pub(crate) const WRAP_LATEST_INFO: &[u8] = b"chord account v1 keyring";
pub(crate) const WRAP_OLDER_INFO: &[u8] = b"chord account v1 keyring older";

/// 32 bytes of HKDF-SHA256 output.
pub(crate) fn hkdf32(ikm: &[u8], salt: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut okm = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(salt), ikm)
        .expand(info, &mut okm[..])
        .expect("32 bytes is a valid HKDF-SHA256 length");
    okm
}

/// The key-encryption key, which wraps the newest epoch key.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct Kek([u8; 32]);

impl Kek {
    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for Kek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Kek(..)")
    }
}

/// The account signing key, which signs device certificates and the
/// statement that brings a new account key. It is a hybrid key, Ed25519 and
/// ML-DSA-65, and its public half is the ASPK the server holds.
pub struct AccountSigningKey(HybridSigningKey);

impl AccountSigningKey {
    pub(crate) fn from_seeds(ed25519: &[u8; 32], ml_dsa: &[u8; 32]) -> Self {
        AccountSigningKey(HybridSigningKey::from_seeds(ed25519, ml_dsa))
    }

    /// The account signing public key.
    pub fn public(&self) -> SigningPublicKey {
        self.0.public()
    }

    pub(crate) fn sign_with(&self, rng: &mut impl CryptoRng, message: &[u8]) -> HybridSignature {
        self.0.sign_with(rng, message)
    }
}

impl fmt::Debug for AccountSigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AccountSigningKey({})", self.public().ed25519)
    }
}

/// The two keys an account key derives for one account.
#[derive(Debug)]
pub struct AccountSecrets {
    pub kek: Kek,
    pub ask: AccountSigningKey,
}

impl AccountSecrets {
    /// The account signing public key.
    pub fn aspk(&self) -> SigningPublicKey {
        self.ask.public()
    }
}

impl AccountKey {
    /// The KEK and the ASK of this key for the account.
    pub fn derive(&self, account: &Id) -> AccountSecrets {
        let salt = account.as_bytes();
        let kek = Kek(*hkdf32(self.as_bytes(), salt, KEK_INFO));
        let ed25519 = hkdf32(self.as_bytes(), salt, SIGNING_INFO);
        let ml_dsa = hkdf32(self.as_bytes(), salt, SIGNING_ML_DSA_INFO);
        let ask = AccountSigningKey::from_seeds(&ed25519, &ml_dsa);
        AccountSecrets { kek, ask }
    }

    /// Derives this key's secrets and checks them against the account
    /// signing public key the server holds, both halves. A key that derives
    /// another public key is not this account's.
    pub fn check(&self, account: &Id, aspk: &SigningPublicKey) -> Result<AccountSecrets, Error> {
        let secrets = self.derive(account);
        if secrets.aspk() == *aspk {
            Ok(secrets)
        } else {
            Err(Error::WrongAccountKey)
        }
    }
}

/// The wrap key of the keyring's `wrapped` slot.
pub(crate) fn wrap_key_latest(kek: &Kek, account: &Id) -> Zeroizing<[u8; 32]> {
    hkdf32(kek.as_bytes(), account.as_bytes(), WRAP_LATEST_INFO)
}

/// The wrap key of the keyring's `older` entries, from the newest epoch key.
pub(crate) fn wrap_key_older(newest: &[u8; 32], account: &Id) -> Zeroizing<[u8; 32]> {
    hkdf32(newest, account.as_bytes(), WRAP_OLDER_INFO)
}

/// The key that hashes a project's identity into its record id, derived
/// from the account key for one account so two machines arrive at the same
/// id without talking and the server never sees the remote.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct ProjectIdKey([u8; 32]);

impl ProjectIdKey {
    /// Derives the project id key from `account_key` for `account`.
    pub fn derive(account_key: &AccountKey, account: &Id) -> Self {
        ProjectIdKey(*hkdf32(
            account_key.as_bytes(),
            account.as_bytes(),
            PROJECT_ID_INFO,
        ))
    }

    /// The 16-byte keyed hash of a length-delimited project identity encoding,
    /// as 32 lowercase hex digits: the first 16 bytes of HMAC-SHA256 under this
    /// key.
    pub fn id(&self, identity: &crate::project::ProjectIdentity) -> String {
        self.id_bytes(&identity.hash_input())
    }

    /// The 16-byte keyed hash of raw encoded identity bytes, as 32 lowercase
    /// hex digits: the first 16 bytes of HMAC-SHA256 under this key.
    pub fn id_bytes(&self, bytes: &[u8]) -> String {
        let mac = hmac_sha256(&self.0, bytes);
        mac[..16].iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl fmt::Debug for ProjectIdKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProjectIdKey(..)")
    }
}

impl AccountKey {
    /// The key that hashes project identities for `account`.
    pub fn project_id_key(&self, account: &Id) -> ProjectIdKey {
        ProjectIdKey::derive(self, account)
    }

    /// The `project` record id for `identity` under `account`.
    pub fn project_id(&self, account: &Id, identity: &crate::project::ProjectIdentity) -> String {
        self.project_id_key(account).id(identity)
    }
}

/// HMAC-SHA256 per RFC 2104 using the `hmac` crate.
pub(crate) fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}
