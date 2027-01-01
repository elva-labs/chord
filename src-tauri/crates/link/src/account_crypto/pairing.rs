//! Pairing a new machine: SPAKE2 over the Ed25519 group with a six-digit
//! code, combined with an X-Wing key of the joining machine's, and the
//! account key sealed under the key both sides derive from the two. Each
//! side is bytes in and bytes out; the server carries the messages.
//!
//! The joining machine is side A and holds a [`Joiner`] between posting
//! its message and reading the answer. The approving machine is side B and
//! answers in one call, [`approve`].

use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use curve25519_dalek::edwards::CompressedEdwardsY;
use rand_core::CryptoRng;
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use x_wing::{Decapsulate, Encapsulate};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::bytes::ByteString;
use super::derive::{hkdf32, AccountSecrets};
use super::device::exchange_public;
use super::key::AccountKey;
use super::rng::{self, Rng06};
use super::wire::{
    AnswerPairing, Bytes, Encapsulated, ExchangeKey, Fixed, Id, PairingOutcome, SigningPublicKey,
};

const CODE_DIGITS: usize = 6;
/// The largest multiple of 1,000,000 that fits in a u32; a draw at or
/// above it is drawn again so every code is equally likely.
const CODE_BOUND: u32 = 4_294_000_000;
/// A side byte and a compressed Edwards point.
const MESSAGE_LEN: usize = 33;
const SIDE_A: u8 = b'A';
const SIDE_B: u8 = b'B';
const NONCE: usize = 24;
/// The nonce, the 16-byte account key and the 16-byte tag.
const SEALED: usize = 56;

/// The six-digit code the joining machine shows and the user types on the
/// approving machine. It never leaves the joining machine.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PairingCode([u8; CODE_DIGITS]);

impl PairingCode {
    /// A new code from the operating system's generator.
    pub fn generate() -> Self {
        Self::generate_with(&mut rng::os())
    }

    pub(crate) fn generate_with(rng: &mut impl CryptoRng) -> Self {
        let mut value = rng.next_u32();
        while value >= CODE_BOUND {
            value = rng.next_u32();
        }
        let mut value = value % 1_000_000;
        let mut digits = [0u8; CODE_DIGITS];
        for digit in digits.iter_mut().rev() {
            *digit = b'0' + (value % 10) as u8;
            value /= 10;
        }
        PairingCode(digits)
    }

    /// Reads a code as the user typed it: six digits, with any white space
    /// between them dropped.
    pub fn parse(text: &str) -> Option<Self> {
        let mut digits = [0u8; CODE_DIGITS];
        let mut count = 0;
        for ch in text.chars() {
            if ch.is_whitespace() {
                continue;
            }
            if !ch.is_ascii_digit() || count == CODE_DIGITS {
                digits.zeroize();
                return None;
            }
            digits[count] = ch as u8;
            count += 1;
        }
        (count == CODE_DIGITS).then_some(PairingCode(digits))
    }

    /// The six digits, which are the SPAKE2 password.
    pub fn digits(&self) -> &str {
        std::str::from_utf8(&self.0).expect("ASCII digits")
    }

    /// The code as shown, two groups of three: `482 913`.
    pub fn display(&self) -> Zeroizing<String> {
        let digits = self.digits();
        Zeroizing::new(format!("{} {}", &digits[..3], &digits[3..]))
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingCode(..)")
    }
}

/// A new pairing id from the operating system's generator.
pub fn new_pairing_id() -> Id {
    Id::from(rng::bytes::<16>(&mut rng::os()))
}

/// The ids a pairing binds both sides to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairingIds {
    pub account: Id,
    pub pairing: Id,
    /// The device id the joining machine will register with.
    pub joiner: Id,
}

impl PairingIds {
    /// Identity A, which binds the joining machine's X-Wing key by its
    /// SHA-256 hash.
    fn identity_a(&self, xwing: &ExchangeKey) -> Identity {
        Identity::new(
            &ByteString::default()
                .lp(b"chord pairing v2 joiner")
                .lp(self.pairing.as_bytes())
                .lp(self.joiner.as_bytes())
                .lp(&Sha256::digest(xwing.as_bytes()))
                .finish(),
        )
    }

    fn identity_b(&self) -> Identity {
        Identity::new(
            &ByteString::default()
                .lp(b"chord pairing v1 approver")
                .lp(self.pairing.as_bytes())
                .lp(self.account.as_bytes())
                .finish(),
        )
    }

    fn seal_aad(&self, approver: &Id) -> Vec<u8> {
        ByteString::default()
            .lp(b"chord pairing v1 answer")
            .lp(self.account.as_bytes())
            .lp(self.pairing.as_bytes())
            .lp(self.joiner.as_bytes())
            .lp(approver.as_bytes())
            .finish()
    }

    /// `K`, from the SPAKE2 key and the pairing id.
    fn spake_seal_key(&self, spake_key: &[u8]) -> Zeroizing<[u8; 32]> {
        hkdf32(spake_key, self.pairing.as_bytes(), b"chord pairing v1 key")
    }

    /// `S`, the key the account key is sealed under, from `K` and the
    /// X-Wing shared secret.
    fn seal_key(&self, spake_key: &[u8], xwing_secret: &[u8]) -> Zeroizing<[u8; 32]> {
        let k = self.spake_seal_key(spake_key);
        let mut ikm = Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(&k[..]);
        ikm[32..].copy_from_slice(xwing_secret);
        hkdf32(&ikm[..], self.pairing.as_bytes(), b"chord pairing v2 key")
    }
}

/// Why a pairing did not give the joining machine the account key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingError {
    /// The other side's SPAKE2 message is not a valid one: wrong length,
    /// wrong side, not a canonical point, or a point of small order.
    BadMessage,
    /// The seal did not open, or opened to a key that is not the
    /// account's: the code was typed wrong or the answer came from a
    /// machine that did not know it.
    Mismatch,
}

impl PairingError {
    /// What the joining machine reports to `finish`.
    pub fn outcome(&self) -> PairingOutcome {
        PairingOutcome::Mismatch
    }
}

impl fmt::Display for PairingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PairingError::BadMessage => f.write_str("the pairing message is not valid"),
            PairingError::Mismatch => f.write_str("the code did not match"),
        }
    }
}

impl std::error::Error for PairingError {}

/// Checks a SPAKE2 message from the other side: 33 bytes, the side byte
/// expected, and a canonical encoding of a point that is not of small
/// order, the identity included.
fn check_message(message: &[u8], side: u8) -> Result<(), PairingError> {
    if message.len() != MESSAGE_LEN || message[0] != side {
        return Err(PairingError::BadMessage);
    }
    let bytes: [u8; 32] = message[1..].try_into().expect("32 bytes");
    let point = CompressedEdwardsY(bytes)
        .decompress()
        .ok_or(PairingError::BadMessage)?;
    if point.compress().to_bytes() != bytes || point.is_small_order() {
        return Err(PairingError::BadMessage);
    }
    Ok(())
}

/// The joining machine between posting its message and reading the
/// answer. The SPAKE2 state inside is the `spake2` crate's, which does not
/// zeroize it; the X-Wing key is zeroized when dropped. Neither is kept
/// anywhere but here, and dropping a `Joiner` ends the pairing.
pub struct Joiner {
    ids: PairingIds,
    spake: Spake2<Ed25519Group>,
    xwing: x_wing::DecapsulationKey,
}

impl fmt::Debug for Joiner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Joiner").field("ids", &self.ids).finish()
    }
}

/// What the joining machine posts in `StartPairing`: its SPAKE2 message and
/// the public half of its X-Wing key.
#[derive(Debug, Clone)]
pub struct JoinerStart {
    pub msg_a: Vec<u8>,
    pub xwing: ExchangeKey,
}

impl Joiner {
    /// Draws the code and an ephemeral X-Wing key, and starts SPAKE2 as
    /// side A. The message and the key go in `StartPairing`; the code is
    /// shown to the user.
    pub fn start(ids: PairingIds) -> (Joiner, PairingCode, JoinerStart) {
        Self::start_with(&mut rng::os(), ids)
    }

    /// Draws the code, then the X-Wing seed, then SPAKE2's scalar.
    pub(crate) fn start_with(
        rng: &mut impl CryptoRng,
        ids: PairingIds,
    ) -> (Joiner, PairingCode, JoinerStart) {
        let code = PairingCode::generate_with(rng);
        let xwing = x_wing::DecapsulationKey::from(*Zeroizing::new(rng::bytes::<32>(rng)));
        Self::begin(rng, ids, code, xwing)
    }

    /// A registered computer can receive a recovery answer only at the
    /// exchange key in its existing certificate.
    pub(crate) fn recover(
        ids: PairingIds,
        device: &super::device::DeviceKeys,
    ) -> (Joiner, PairingCode, JoinerStart) {
        let rng = &mut rng::os();
        let code = PairingCode::generate_with(rng);
        Self::begin(rng, ids, code, device.dxk().clone())
    }

    fn begin(
        rng: &mut impl CryptoRng,
        ids: PairingIds,
        code: PairingCode,
        xwing: x_wing::DecapsulationKey,
    ) -> (Joiner, PairingCode, JoinerStart) {
        let xwing_public = exchange_public(&xwing);
        let (spake, msg_a) = Spake2::<Ed25519Group>::start_a_with_rng(
            &Password::new(code.digits()),
            &ids.identity_a(&xwing_public),
            &ids.identity_b(),
            Rng06(&mut *rng),
        );
        let start = JoinerStart {
            msg_a,
            xwing: xwing_public,
        };
        (Joiner { ids, spake, xwing }, code, start)
    }

    /// Finishes SPAKE2 with the answer, decapsulates the answer's `enc`,
    /// opens the seal, and checks that the key in it derives the account's
    /// ASPK. `approver` is the device the answer says it came from.
    pub fn finish(
        self,
        aspk: &SigningPublicKey,
        approver: &Id,
        answer: &AnswerPairing,
    ) -> Result<(AccountKey, AccountSecrets), PairingError> {
        check_message(answer.msg_b.as_slice(), SIDE_B)?;
        let spake_key = Zeroizing::new(
            self.spake
                .finish(answer.msg_b.as_slice())
                .map_err(|_| PairingError::BadMessage)?,
        );
        let xwing_secret = Zeroizing::new(
            self.xwing
                .decapsulate(&x_wing::Ciphertext::from(*answer.enc.as_bytes())),
        );
        let key = self.ids.seal_key(&spake_key, &xwing_secret[..]);

        let sealed = answer.sealed.as_bytes();
        let nonce = XNonce::try_from(&sealed[..NONCE]).expect("24 bytes");
        let plaintext = Zeroizing::new(
            XChaCha20Poly1305::new(&(*key).into())
                .decrypt(
                    &nonce,
                    Payload {
                        msg: &sealed[NONCE..],
                        aad: &self.ids.seal_aad(approver),
                    },
                )
                .map_err(|_| PairingError::Mismatch)?,
        );
        let mut bytes: [u8; 16] = plaintext[..]
            .try_into()
            .map_err(|_| PairingError::Mismatch)?;
        let account_key = AccountKey::from_bytes(&mut bytes);
        let secrets = account_key
            .check(&self.ids.account, aspk)
            .map_err(|_| PairingError::Mismatch)?;
        Ok((account_key, secrets))
    }
}

/// The approving machine's answer: SPAKE2 as side B with the code the user
/// typed, an encapsulation to the joining machine's X-Wing key `xwing`, and
/// the account key sealed under `S`. `approver` is this machine's device id.
pub fn approve(
    account_key: &AccountKey,
    ids: &PairingIds,
    approver: &Id,
    code: &PairingCode,
    msg_a: &[u8],
    xwing: &ExchangeKey,
) -> Result<AnswerPairing, PairingError> {
    approve_with(
        &mut rng::os(),
        account_key,
        ids,
        approver,
        code,
        msg_a,
        xwing,
    )
}

/// Draws SPAKE2's scalar, then X-Wing's 64 bytes of encapsulation
/// randomness, then the seal's nonce.
pub(crate) fn approve_with(
    rng: &mut impl CryptoRng,
    account_key: &AccountKey,
    ids: &PairingIds,
    approver: &Id,
    code: &PairingCode,
    msg_a: &[u8],
    xwing: &ExchangeKey,
) -> Result<AnswerPairing, PairingError> {
    check_message(msg_a, SIDE_A)?;
    let recipient = x_wing::EncapsulationKey::try_from(&xwing.as_bytes()[..])
        .map_err(|_| PairingError::BadMessage)?;
    let (spake, msg_b) = Spake2::<Ed25519Group>::start_b_with_rng(
        &Password::new(code.digits()),
        &ids.identity_a(xwing),
        &ids.identity_b(),
        Rng06(&mut *rng),
    );
    let spake_key = Zeroizing::new(spake.finish(msg_a).map_err(|_| PairingError::BadMessage)?);
    let (enc, xwing_secret) = recipient.encapsulate_with_rng(rng);
    let xwing_secret = Zeroizing::new(xwing_secret);
    let key = ids.seal_key(&spake_key, &xwing_secret[..]);

    let nonce: [u8; NONCE] = rng::bytes(rng);
    let ciphertext = XChaCha20Poly1305::new(&(*key).into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: account_key.as_bytes(),
                aad: &ids.seal_aad(approver),
            },
        )
        .expect("XChaCha20-Poly1305 seals 16 bytes");
    let mut sealed = [0u8; SEALED];
    sealed[..NONCE].copy_from_slice(&nonce);
    sealed[NONCE..].copy_from_slice(&ciphertext);
    let enc: [u8; 1120] = enc.into();
    Ok(AnswerPairing {
        msg_b: Bytes::from(msg_b),
        enc: Encapsulated::from(enc),
        sealed: Fixed::from(sealed),
    })
}
