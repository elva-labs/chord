//! The hybrid signatures the account signing key and the device signing key
//! make: Ed25519 and ML-DSA-65 over the same bytes, each verified, and both
//! required.

use ed25519_dalek::Signer;
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, ExpandedSigningKey, MlDsa65};
use rand_core::CryptoRng;
use zeroize::Zeroizing;

use super::wire::{Fixed, HybridSignature, SigningPublicKey};
use super::Error;

/// A hybrid signing key: an Ed25519 key and an ML-DSA-65 key, each from a
/// 32-byte seed. Both are zeroized when dropped. The expanded ML-DSA-65 key
/// is some 35 KB, so it lives on the heap: an account record holds several
/// of these keys and moves through threads with small stacks.
pub(crate) struct HybridSigningKey {
    ed25519: ed25519_dalek::SigningKey,
    ml_dsa: Box<ExpandedSigningKey<MlDsa65>>,
    ml_dsa_seed: Zeroizing<[u8; 32]>,
}

impl HybridSigningKey {
    /// The key from its Ed25519 seed and its ML-DSA-65 seed ξ, which
    /// ML-DSA.KeyGen_internal of FIPS 204 expands.
    pub(crate) fn from_seeds(ed25519: &[u8; 32], ml_dsa: &[u8; 32]) -> Self {
        HybridSigningKey {
            ed25519: ed25519_dalek::SigningKey::from_bytes(ed25519),
            ml_dsa: Box::new(ExpandedSigningKey::from_seed(&(*ml_dsa).into())),
            ml_dsa_seed: Zeroizing::new(*ml_dsa),
        }
    }

    /// The Ed25519 seed and the ML-DSA-65 seed.
    pub(crate) fn seeds(&self) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>) {
        (
            Zeroizing::new(self.ed25519.to_bytes()),
            self.ml_dsa_seed.clone(),
        )
    }

    pub(crate) fn public(&self) -> SigningPublicKey {
        let ml_dsa: [u8; 1952] = self
            .ml_dsa
            .verifying_key()
            .encode()
            .as_slice()
            .try_into()
            .expect("an ML-DSA-65 public key is 1,952 bytes");
        SigningPublicKey {
            ed25519: Fixed::from(self.ed25519.verifying_key().to_bytes()),
            ml_dsa_65: Fixed::from(ml_dsa),
        }
    }

    /// Ed25519 over `message`, and ML-DSA.Sign over it with the empty
    /// context, hedged with 32 bytes of `rnd` drawn from `rng`.
    pub(crate) fn sign_with(&self, rng: &mut impl CryptoRng, message: &[u8]) -> HybridSignature {
        let ml_dsa: [u8; 3309] = self
            .ml_dsa
            .sign_randomized(message, b"", rng)
            .expect("ML-DSA-65 signs with an empty context")
            .encode()
            .as_slice()
            .try_into()
            .expect("an ML-DSA-65 signature is 3,309 bytes");
        HybridSignature {
            ed25519: Fixed::from(self.ed25519.sign(message).to_bytes()),
            ml_dsa_65: Fixed::from(ml_dsa),
        }
    }
}

/// Checks both halves of `signature` over `message` against the matching
/// halves of `key`: Ed25519 with `verify_strict`, which refuses small-order
/// keys and non-canonical signatures, and ML-DSA.Verify with the empty
/// context, which refuses a malformed encoding. Either failing refuses it.
/// Every length is fixed by the wire types, so a key or signature that
/// parsed has its exact length.
pub(crate) fn verify_hybrid(
    key: &SigningPublicKey,
    message: &[u8],
    signature: &HybridSignature,
) -> Result<(), Error> {
    let ed25519 = ed25519_dalek::VerifyingKey::from_bytes(key.ed25519.as_bytes())
        .map_err(|_| Error::Signature)?;
    let ed25519_signature = ed25519_dalek::Signature::from_bytes(signature.ed25519.as_bytes());
    ed25519
        .verify_strict(message, &ed25519_signature)
        .map_err(|_| Error::Signature)?;

    let ml_dsa_key = EncodedVerifyingKey::<MlDsa65>::try_from(&key.ml_dsa_65.as_bytes()[..])
        .map_err(|_| Error::Signature)?;
    let ml_dsa_key = ml_dsa::VerifyingKey::<MlDsa65>::decode(&ml_dsa_key);
    let ml_dsa_signature =
        EncodedSignature::<MlDsa65>::try_from(&signature.ml_dsa_65.as_bytes()[..])
            .map_err(|_| Error::Signature)?;
    let ml_dsa_signature =
        ml_dsa::Signature::<MlDsa65>::decode(&ml_dsa_signature).ok_or(Error::Signature)?;
    if ml_dsa_key.verify_with_context(message, b"", &ml_dsa_signature) {
        Ok(())
    } else {
        Err(Error::Signature)
    }
}
