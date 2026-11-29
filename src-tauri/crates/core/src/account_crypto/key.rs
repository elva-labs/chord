//! The account key: 16 random bytes, written as `CHORD-` and seven groups of
//! four Crockford base32 characters that carry the key and a 12-bit checksum.

use std::fmt;

use rand_core::CryptoRng;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::rng;

/// Crockford's base32 alphabet: digits and letters without I, L, O and U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CHECKSUM_LABEL: &[u8] = b"chord account key v1";
const PREFIX: &str = "CHORD";
/// 128 bits of key and 12 of checksum, five to a character.
const CHARACTERS: usize = 28;

/// The one secret a person keeps.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct AccountKey([u8; 16]);

impl AccountKey {
    /// A new key from the operating system's generator.
    pub fn generate() -> Self {
        Self::generate_with(&mut rng::os())
    }

    pub(crate) fn generate_with(rng: &mut impl CryptoRng) -> Self {
        AccountKey(rng::bytes(rng))
    }

    /// A key from its 16 bytes, which are zeroized once copied.
    pub fn from_bytes(bytes: &mut [u8; 16]) -> Self {
        let key = AccountKey(*bytes);
        bytes.zeroize();
        key
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// The text form, `CHORD-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`.
    pub fn to_text(&self) -> Zeroizing<String> {
        let mut bits = Zeroizing::new([0u8; 18]);
        bits[..16].copy_from_slice(&self.0);
        let check = checksum(&self.0);
        bits[16] = (check >> 4) as u8;
        bits[17] = ((check & 0x0f) << 4) as u8;

        let mut text = Zeroizing::new(String::with_capacity(PREFIX.len() + 35));
        text.push_str(PREFIX);
        for index in 0..CHARACTERS {
            if index % 4 == 0 {
                text.push('-');
            }
            text.push(ALPHABET[usize::from(five_bits(&bits[..], index))] as char);
        }
        text
    }

    /// Reads a key back from what a person typed or pasted. Case is
    /// ignored, hyphens and white space are dropped, `I` and `L` read as
    /// `1`, `O` as `0`, and one leading `CHORD` is stripped unless the text is
    /// a bare key's 28 characters. The checksum is checked before the key is
    /// returned.
    pub fn parse(text: &str) -> Result<Self, KeyTextError> {
        let mut cleaned = Zeroizing::new(String::with_capacity(text.len()));
        for ch in text.chars() {
            if ch == '-' || ch.is_whitespace() {
                continue;
            }
            cleaned.push(ch.to_ascii_uppercase());
        }
        // A bare key can itself start with CHORD, so text that is already a
        // key's length keeps its first five characters.
        let body = match cleaned.strip_prefix(PREFIX) {
            Some(rest) if cleaned.chars().count() != CHARACTERS => rest,
            _ => &cleaned,
        };

        let count = body.chars().count();
        if count != CHARACTERS {
            return Err(KeyTextError::Length { found: count });
        }

        let mut bits = Zeroizing::new([0u8; 18]);
        for (index, ch) in body.chars().enumerate() {
            let value = decode(ch).ok_or(KeyTextError::Character { position: index })?;
            put_five_bits(&mut bits[..], index, value);
        }

        let mut key = [0u8; 16];
        key.copy_from_slice(&bits[..16]);
        let typed = (u16::from(bits[16]) << 4) | u16::from(bits[17] >> 4);
        let key = AccountKey(key);
        if typed != checksum(&key.0) {
            return Err(KeyTextError::Checksum);
        }
        Ok(key)
    }
}

impl fmt::Debug for AccountKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountKey(..)")
    }
}

/// Why typed text is not an account key.
///
/// [`KeyTextError::Checksum`] is a mistyped key: the text has the shape of
/// one, but a character is wrong. The other two are malformed: the text is
/// not shaped like a key at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyTextError {
    /// Not 28 characters once the prefix, hyphens and spaces are gone.
    Length { found: usize },
    /// A character outside Crockford's base32, counted from the first
    /// character after the prefix. The character itself is left out, since
    /// it may be part of the key.
    Character { position: usize },
    /// Well formed, but the checksum does not match: a character was
    /// mistyped.
    Checksum,
}

impl KeyTextError {
    /// Whether the text had the shape of a key and a character in it was
    /// wrong, as against not being shaped like a key.
    pub fn is_mistyped(&self) -> bool {
        matches!(self, KeyTextError::Checksum)
    }
}

impl fmt::Display for KeyTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyTextError::Length { found } => write!(
                f,
                "an account key has {CHARACTERS} characters after CHORD, this has {found}"
            ),
            KeyTextError::Character { position } => write!(
                f,
                "character {} is not one an account key uses",
                position + 1
            ),
            KeyTextError::Checksum => f.write_str("the account key has a mistyped character"),
        }
    }
}

impl std::error::Error for KeyTextError {}

/// The first 12 bits of SHA-256 over the label and the key.
fn checksum(key: &[u8; 16]) -> u16 {
    let hash = Sha256::new()
        .chain_update(CHECKSUM_LABEL)
        .chain_update(key)
        .finalize();
    (u16::from(hash[0]) << 4) | u16::from(hash[1] >> 4)
}

fn decode(ch: char) -> Option<u8> {
    let ch = match ch {
        'I' | 'L' => '1',
        'O' => '0',
        other => other,
    };
    ALPHABET
        .iter()
        .position(|&a| char::from(a) == ch)
        .map(|v| v as u8)
}

/// The five bits at character `index`, most significant first.
fn five_bits(bits: &[u8], index: usize) -> u8 {
    let mut value = 0u8;
    for offset in 0..5 {
        let bit = index * 5 + offset;
        let set = (bits[bit / 8] >> (7 - bit % 8)) & 1;
        value = (value << 1) | set;
    }
    value
}

fn put_five_bits(bits: &mut [u8], index: usize, value: u8) {
    for offset in 0..5 {
        let bit = index * 5 + offset;
        if (value >> (4 - offset)) & 1 == 1 {
            bits[bit / 8] |= 1 << (7 - bit % 8);
        }
    }
}
