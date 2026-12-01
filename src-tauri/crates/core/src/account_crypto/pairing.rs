//! Pairing a new machine: SPAKE2 over the Ed25519 group with a six-digit
//! code, and the account key sealed under the key both sides derive. Each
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
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::bytes::ByteString;
use super::derive::{hkdf32, AccountSecrets};
use super::key::AccountKey;
use super::rng::{self, Rng06};
use super::wire::{AnswerPairing, Bytes, Id, Key, PairingOutcome};

const CODE_DIGITS: usize = 6;
/// The largest multiple of 1,000,000 that fits in a u32; a draw at or
/// above it is drawn again so every code is equally likely.
const CODE_BOUND: u32 = 4_294_000_000;
/// A side byte and a compressed Edwards point.
const MESSAGE_LEN: usize = 33;
const SIDE_A: u8 = b'A';
const SIDE_B: u8 = b'B';
const NONCE: usize = 24;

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
    fn identity_a(&self) -> Identity {
        Identity::new(
            &ByteString::default()
                .lp(b"chord pairing v1 joiner")
                .lp(self.pairing.as_bytes())
                .lp(self.joiner.as_bytes())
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
    fn seal_key(&self, spake_key: &[u8]) -> Zeroizing<[u8; 32]> {
        hkdf32(spake_key, self.pairing.as_bytes(), b"chord pairing v1 key")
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
/// zeroize it; dropping a `Joiner` ends the pairing.
pub struct Joiner {
    ids: PairingIds,
    spake: Spake2<Ed25519Group>,
}

impl fmt::Debug for Joiner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Joiner").field("ids", &self.ids).finish()
    }
}

impl Joiner {
    /// Draws the code and starts SPAKE2 as side A. The message goes in
    /// `StartPairing`; the code is shown to the user.
    pub fn start(ids: PairingIds) -> (Joiner, PairingCode, Vec<u8>) {
        Self::start_with(&mut rng::os(), ids)
    }

    pub(crate) fn start_with(
        rng: &mut impl CryptoRng,
        ids: PairingIds,
    ) -> (Joiner, PairingCode, Vec<u8>) {
        let code = PairingCode::generate_with(rng);
        let (spake, message) = Spake2::<Ed25519Group>::start_a_with_rng(
            &Password::new(code.digits()),
            &ids.identity_a(),
            &ids.identity_b(),
            Rng06(&mut *rng),
        );
        (Joiner { ids, spake }, code, message)
    }

    /// Finishes SPAKE2 with the answer, opens the seal, and checks that the
    /// key in it derives the account's ASPK. `approver` is the device the
    /// answer says it came from.
    pub fn finish(
        self,
        aspk: &Key,
        approver: &Id,
        answer: &AnswerPairing,
    ) -> Result<(AccountKey, AccountSecrets), PairingError> {
        check_message(answer.msg_b.as_slice(), SIDE_B)?;
        let spake_key = Zeroizing::new(
            self.spake
                .finish(answer.msg_b.as_slice())
                .map_err(|_| PairingError::BadMessage)?,
        );
        let key = self.ids.seal_key(&spake_key);

        let sealed = answer.sealed.as_slice();
        if sealed.len() < NONCE {
            return Err(PairingError::Mismatch);
        }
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
/// typed, and the account key sealed under `K`. `approver` is this
/// machine's device id.
pub fn approve(
    account_key: &AccountKey,
    ids: &PairingIds,
    approver: &Id,
    code: &PairingCode,
    msg_a: &[u8],
) -> Result<AnswerPairing, PairingError> {
    approve_with(&mut rng::os(), account_key, ids, approver, code, msg_a)
}

pub(crate) fn approve_with(
    rng: &mut impl CryptoRng,
    account_key: &AccountKey,
    ids: &PairingIds,
    approver: &Id,
    code: &PairingCode,
    msg_a: &[u8],
) -> Result<AnswerPairing, PairingError> {
    check_message(msg_a, SIDE_A)?;
    let (spake, msg_b) = Spake2::<Ed25519Group>::start_b_with_rng(
        &Password::new(code.digits()),
        &ids.identity_a(),
        &ids.identity_b(),
        Rng06(&mut *rng),
    );
    let spake_key = Zeroizing::new(spake.finish(msg_a).map_err(|_| PairingError::BadMessage)?);
    let key = ids.seal_key(&spake_key);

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
    let mut sealed = Vec::with_capacity(NONCE + ciphertext.len());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    Ok(AnswerPairing {
        msg_b: Bytes::from(msg_b),
        sealed: Bytes::from(sealed),
    })
}
