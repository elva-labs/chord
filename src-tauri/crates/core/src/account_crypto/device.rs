//! A device's own keys, and the certificate the account signing key gives
//! it. A machine trusts a device's keys only through a certificate that
//! verifies against the ASPK it trusts.

use std::fmt;
use std::sync::Arc;

use rand_core::CryptoRng;
use subtle::ConstantTimeEq;
use x_wing::{Decapsulate, Decapsulator, KeyExport};
use zeroize::{Zeroize, Zeroizing};

use super::derive::AccountSigningKey;
use super::hybrid::{verify_hybrid, HybridSigningKey};
use super::wire::{
    DeviceCertificate, Encapsulated, ExchangeKey, Fixed, HybridSignature, Id, SigningPublicKey,
};
use super::{rng, Error};

/// The secrets of a device's keys as the keychain keeps them: the DSK's
/// Ed25519 seed, the DSK's ML-DSA-65 seed and the DXK's X-Wing
/// decapsulation seed, 32 bytes each.
pub struct DeviceSecrets {
    pub dsk_ed25519: Zeroizing<[u8; 32]>,
    pub dsk_ml_dsa: Zeroizing<[u8; 32]>,
    pub dxk: Zeroizing<[u8; 32]>,
}

#[cfg(test)]
impl DeviceSecrets {
    /// Secrets each filled with one byte.
    pub(crate) fn filled(dsk_ed25519: u8, dsk_ml_dsa: u8, dxk: u8) -> Self {
        DeviceSecrets {
            dsk_ed25519: Zeroizing::new([dsk_ed25519; 32]),
            dsk_ml_dsa: Zeroizing::new([dsk_ml_dsa; 32]),
            dxk: Zeroizing::new([dxk; 32]),
        }
    }

    /// The three seeds, in the order the keychain keeps them.
    pub(crate) fn seeds(&self) -> ([u8; 32], [u8; 32], [u8; 32]) {
        (*self.dsk_ed25519, *self.dsk_ml_dsa, *self.dxk)
    }
}

impl fmt::Debug for DeviceSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceSecrets(..)")
    }
}

/// A device's two keys: the device signing key (DSK), a hybrid of Ed25519
/// and ML-DSA-65, and the device exchange key (DXK), an X-Wing key, which a
/// new account key is sealed to.
///
/// Building them from their secrets expands the ML-DSA-65 and X-Wing keys,
/// which is costly, so a clone shares the built keys rather than building
/// them again. The secrets are zeroized when the last clone is dropped.
#[derive(Clone)]
pub struct DeviceKeys {
    built: Arc<Built>,
}

struct Built {
    dsk: HybridSigningKey,
    dxk: x_wing::DecapsulationKey,
}

#[cfg(test)]
thread_local! {
    static EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times keys have been built from their secrets on this thread.
#[cfg(test)]
pub(crate) fn expansions() -> usize {
    EXPANSIONS.with(std::cell::Cell::get)
}

impl DeviceKeys {
    /// Fresh keys from the operating system's generator.
    pub fn generate() -> Self {
        Self::generate_with(&mut rng::os())
    }

    /// Draws the DSK's Ed25519 seed, its ML-DSA-65 seed and the DXK's seed,
    /// in that order.
    pub(crate) fn generate_with(rng: &mut impl CryptoRng) -> Self {
        Self::from_secrets(&DeviceSecrets {
            dsk_ed25519: Zeroizing::new(rng::bytes(rng)),
            dsk_ml_dsa: Zeroizing::new(rng::bytes(rng)),
            dxk: Zeroizing::new(rng::bytes(rng)),
        })
    }

    /// Keys from the secrets kept in the keychain.
    pub fn from_secrets(secrets: &DeviceSecrets) -> Self {
        #[cfg(test)]
        EXPANSIONS.with(|count| count.set(count.get() + 1));
        DeviceKeys {
            built: Arc::new(Built {
                dsk: HybridSigningKey::from_seeds(&secrets.dsk_ed25519, &secrets.dsk_ml_dsa),
                dxk: x_wing::DecapsulationKey::from(*secrets.dxk),
            }),
        }
    }

    /// The secrets, for the keychain.
    pub fn secrets(&self) -> DeviceSecrets {
        let (dsk_ed25519, dsk_ml_dsa) = self.built.dsk.seeds();
        DeviceSecrets {
            dsk_ed25519,
            dsk_ml_dsa,
            dxk: Zeroizing::new(*self.built.dxk.as_bytes()),
        }
    }

    /// How many clones share these keys.
    #[cfg(test)]
    pub(crate) fn holders(&self) -> usize {
        Arc::strong_count(&self.built)
    }

    /// Whether these are the keys `secrets` build, compared in constant
    /// time.
    pub(crate) fn built_from(&self, secrets: &DeviceSecrets) -> bool {
        let own = self.secrets();
        let same = own.dsk_ed25519.ct_eq(&*secrets.dsk_ed25519)
            & own.dsk_ml_dsa.ct_eq(&*secrets.dsk_ml_dsa)
            & own.dxk.ct_eq(&*secrets.dxk);
        same.into()
    }

    /// The public half of the DSK.
    pub fn dsk_public(&self) -> SigningPublicKey {
        self.built.dsk.public()
    }

    /// The public half of the DXK.
    pub fn dxk_public(&self) -> ExchangeKey {
        exchange_public(&self.built.dxk)
    }

    pub(crate) fn dxk(&self) -> &x_wing::DecapsulationKey {
        &self.built.dxk
    }

    /// Both halves of the DSK over `message`, as a relay frame, a `here` or
    /// a removal statement is signed.
    pub fn sign(&self, message: &[u8]) -> HybridSignature {
        self.sign_with(&mut rng::os(), message)
    }

    pub(crate) fn sign_with(&self, rng: &mut impl CryptoRng, message: &[u8]) -> HybridSignature {
        self.built.dsk.sign_with(rng, message)
    }

    /// The shared secret of an X-Wing encapsulation to the DXK. X-Wing
    /// decapsulation is implicit: a ciphertext made for another key gives a
    /// secret no other side holds, which the key it derives then refuses.
    pub fn decapsulate(&self, ciphertext: &Encapsulated) -> Zeroizing<[u8; 32]> {
        let mut shared = self
            .built
            .dxk
            .decapsulate(&x_wing::Ciphertext::from(*ciphertext.as_bytes()));
        let secret = Zeroizing::new(shared.into());
        shared.zeroize();
        secret
    }
}

/// The 1,216-byte public half of an X-Wing key.
pub(crate) fn exchange_public(key: &x_wing::DecapsulationKey) -> ExchangeKey {
    let public: [u8; 1216] = key
        .encapsulation_key()
        .to_bytes()
        .as_slice()
        .try_into()
        .expect("an X-Wing public key is 1,216 bytes");
    Fixed::from(public)
}

impl fmt::Debug for DeviceKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceKeys")
            .field("dsk", &self.dsk_public().ed25519)
            .finish_non_exhaustive()
    }
}

/// A certificate for a device's public keys, signed with both halves of the
/// account signing key. `created` is the certificate's time in the units the
/// API uses for times.
pub fn certify(
    ask: &AccountSigningKey,
    account: &Id,
    device: &Id,
    dsk: &SigningPublicKey,
    dxk: &ExchangeKey,
    created: u64,
) -> DeviceCertificate {
    certify_with(&mut rng::os(), ask, account, device, dsk, dxk, created)
}

pub(crate) fn certify_with(
    rng: &mut impl CryptoRng,
    ask: &AccountSigningKey,
    account: &Id,
    device: &Id,
    dsk: &SigningPublicKey,
    dxk: &ExchangeKey,
    created: u64,
) -> DeviceCertificate {
    let mut certificate = DeviceCertificate {
        account_id: *account,
        device_id: *device,
        dsk: dsk.clone(),
        dxk: *dxk,
        created,
        signature: unsigned(),
    };
    certificate.signature = ask.sign_with(rng, &certificate.signing_bytes());
    certificate
}

/// The placeholder a certificate or statement carries while its signing
/// bytes are made; the signing bytes do not include the signature.
pub(crate) fn unsigned() -> HybridSignature {
    HybridSignature {
        ed25519: Fixed::from([0; 64]),
        ml_dsa_65: Fixed::from([0; 3309]),
    }
}

/// Checks that a certificate is for this account and for `device`, the
/// device it is listed as, and that both halves of its signature verify
/// against the ASPK this machine trusts.
pub fn verify_certificate(
    aspk: &SigningPublicKey,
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
    verify_hybrid(aspk, &certificate.signing_bytes(), &certificate.signature)
}
