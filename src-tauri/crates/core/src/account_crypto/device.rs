//! A device's own keys, and the certificate the account signing key gives
//! it. A machine trusts a device's keys only through a certificate that
//! verifies against the ASPK it trusts.

use std::fmt;

use ed25519_dalek::{SigningKey, VerifyingKey};
use rand_core::CryptoRng;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use super::derive::AccountSigningKey;
use super::wire::{DeviceCertificate, Id, Key, Signature};
use super::{rng, Error};

/// A device's two key pairs: the device signing key (DSK), Ed25519, and the
/// device exchange key (DXK), X25519, which a new account key is sealed to.
/// Both secrets are zeroized when dropped.
pub struct DeviceKeys {
    dsk: SigningKey,
    dxk: StaticSecret,
}

impl DeviceKeys {
    /// Fresh keys from the operating system's generator.
    pub fn generate() -> Self {
        Self::generate_with(&mut rng::os())
    }

    pub(crate) fn generate_with(rng: &mut impl CryptoRng) -> Self {
        let dsk = Zeroizing::new(rng::bytes(rng));
        let dxk = Zeroizing::new(rng::bytes(rng));
        Self::from_secret_bytes(&dsk, *dxk)
    }

    /// Keys from the secret halves kept in the keychain.
    pub fn from_secret_bytes(dsk: &[u8; 32], dxk: [u8; 32]) -> Self {
        DeviceKeys {
            dsk: SigningKey::from_bytes(dsk),
            dxk: StaticSecret::from(dxk),
        }
    }

    /// The secret halves, DSK seed then DXK scalar, for the keychain.
    pub fn secret_bytes(&self) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>) {
        (
            Zeroizing::new(self.dsk.to_bytes()),
            Zeroizing::new(self.dxk.to_bytes()),
        )
    }

    /// The public half of the DSK.
    pub fn dsk_public(&self) -> Key {
        Key::from(self.dsk.verifying_key().to_bytes())
    }

    /// The public half of the DXK.
    pub fn dxk_public(&self) -> Key {
        Key::from(PublicKey::from(&self.dxk).to_bytes())
    }

    pub(crate) fn dxk(&self) -> &StaticSecret {
        &self.dxk
    }
}

impl fmt::Debug for DeviceKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceKeys")
            .field("dsk", &self.dsk_public())
            .field("dxk", &self.dxk_public())
            .finish()
    }
}

/// A certificate for a device's public keys, signed with the account
/// signing key. `created` is the certificate's time in the units the API
/// uses for times.
pub fn certify(
    ask: &AccountSigningKey,
    account: &Id,
    device: &Id,
    dsk: &Key,
    dxk: &Key,
    created: u64,
) -> DeviceCertificate {
    let mut certificate = DeviceCertificate {
        account_id: *account,
        device_id: *device,
        dsk: *dsk,
        dxk: *dxk,
        created,
        signature: Signature::from([0; 64]),
    };
    certificate.signature = ask.sign(&certificate.signing_bytes());
    certificate
}

/// Checks that a certificate is for this account and for `device`, the
/// device it is listed as, and that its signature verifies, strictly,
/// against the ASPK this machine trusts.
pub fn verify_certificate(
    aspk: &Key,
    account: &Id,
    device: &Id,
    certificate: &DeviceCertificate,
) -> Result<(), Error> {
    if certificate.account_id != *account {
        return Err(Error::OtherAccount);
    }
    if certificate.device_id != *device {
        return Err(Error::OtherDevice);
    }
    verify_strict(aspk, &certificate.signing_bytes(), &certificate.signature)
}

/// Ed25519 `verify_strict`, which refuses small-order keys and
/// non-canonical signatures.
pub(crate) fn verify_strict(key: &Key, message: &[u8], signature: &Signature) -> Result<(), Error> {
    let key = VerifyingKey::from_bytes(key.as_bytes()).map_err(|_| Error::Signature)?;
    let signature = ed25519_dalek::Signature::from_bytes(signature.as_bytes());
    key.verify_strict(message, &signature)
        .map_err(|_| Error::Signature)
}
