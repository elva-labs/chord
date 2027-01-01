//! Pairing a phone through a desktop that is in the account: the code and
//! the QR code that carry it, the pairing id, the desktop's commitment, the
//! phone's join, the desktop's reveal, the six digits the phone shows, and the
//! answer that hands the phone the account key. Each is bytes in and bytes
//! out; the API carries the messages and the callers keep the order.
//!
//! The desktop holds a [`DesktopOffer`] from opening the pairing until it
//! ends, and the phone a [`PhoneJoiner`] from its join until it has the
//! answer. Both live in memory only. `E_D` and `E_P`, the one-time X-Wing
//! keys, are zeroized with them.
//!
//! Every message is bound into the digits and the answer's key: the
//! commitment, `E_D`, the join's bytes as posted, the reveal's seal and the
//! answer's encapsulation. A message the server replaced either does not
//! open or gives each side other digits.

use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::CryptoRng;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use x_wing::{Decapsulate, Encapsulate};
use zeroize::Zeroizing;

use super::bytes::ByteString;
use super::derive::{hkdf32, AccountSecrets};
use super::device::{exchange_public, verify_certificate, DeviceKeys};
use super::envelope::{pad_label, pad_record, unpad_label, unpad_record, LABEL_SIZE};
use super::key::AccountKey;
use super::rng;
use super::wire::{
    Bytes, DeviceCertificate, Encapsulated, ExchangeKey, Fixed, Id, JoinPhonePairing,
    OpenPhonePairing, PhonePairingAnswer, PhonePairingOffer, PhonePairingSecret, Platform,
    RevealPhonePairing, Sha256 as Sha256Hash, SigningPublicKey,
};

/// Crockford's base 32, the code's alphabet.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// The code's characters, 5 bits each.
pub const CODE_LENGTH: usize = 8;
/// The version of the QR code's format.
pub const LINK_VERSION: &str = "1";
/// The path the QR code's link names on the account's domain.
pub const LINK_PATH: &str = "/phone";
const NONCE: usize = 24;
const TAG: usize = 16;
/// The public keys at the head of the join's plaintext: the DSK's Ed25519
/// and ML-DSA-65 halves and the DXK.
const JOIN_KEYS: usize = 32 + 1952 + 1216;
/// `r`, the account id, the desktop's device id, `H(ASPK)` and the name.
const REVEAL_PLAINTEXT: usize = 32 + 16 + 16 + 32 + LABEL_SIZE;
/// The reveal's seal: the nonce, the plaintext and the tag.
pub const REVEAL_SEALED: usize = NONCE + REVEAL_PLAINTEXT + TAG;
/// The largest join seal the API takes.
pub const JOIN_SEALED_LIMIT: usize = 4096;
/// The largest answer seal the API takes.
pub const ANSWER_SEALED_LIMIT: usize = 2048;
/// The longest Chord version the API takes.
pub const VERSION_LIMIT: usize = 64;

const PAIRING_ID_LABEL: &[u8] = b"chord phone pairing v1";
const COMMIT_LABEL: &[u8] = b"chord phone commit v1";
const JOIN_LABEL: &[u8] = b"chord phone join v1";
const REVEAL_LABEL: &[u8] = b"chord phone reveal v1";
const DIGITS_LABEL: &[u8] = b"chord phone digits v1";
const ANSWER_LABEL: &[u8] = b"chord phone answer v1";

/// Why a phone pairing's message was refused. None of it holds a key, a
/// secret or a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Bytes without the shape their message needs.
    Malformed(&'static str),
    /// A seal that does not open under the key and place it is for: the
    /// message was not made by the other side of this pairing.
    Open,
    /// The reveal does not open the commitment the phone read.
    Commitment,
    /// The account key in the answer does not derive the ASPK the reveal
    /// named.
    WrongAccountKey,
    /// The certificate in the answer does not verify, is for another
    /// account, or holds keys other than the phone's own.
    Certificate,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Malformed(what) => write!(f, "malformed {what}"),
            Error::Open => f.write_str("the message was not sealed for this pairing"),
            Error::Commitment => f.write_str("the computer's message does not match its code"),
            Error::WrongAccountKey => f.write_str("the key handed over is not the account's"),
            Error::Certificate => f.write_str("the certificate handed over is not this phone's"),
        }
    }
}

impl std::error::Error for Error {}

/// The code the desktop shows and the phone scans or types: 40 bits as 8
/// characters of Crockford's base 32. It names the pairing and is not a
/// secret.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhoneCode([u8; CODE_LENGTH]);

impl PhoneCode {
    /// A new code from the operating system's generator.
    pub fn generate() -> Self {
        Self::generate_with(&mut rng::os())
    }

    /// Draws 5 bytes and writes their 40 bits, most significant first.
    pub(crate) fn generate_with(rng: &mut impl CryptoRng) -> Self {
        let drawn: [u8; 5] = rng::bytes(rng);
        let value = drawn
            .iter()
            .fold(0u64, |value, byte| (value << 8) | u64::from(*byte));
        let mut code = [0u8; CODE_LENGTH];
        for (i, char) in code.iter_mut().enumerate() {
            let shift = 5 * (CODE_LENGTH - 1 - i);
            *char = ALPHABET[((value >> shift) & 31) as usize];
        }
        PhoneCode(code)
    }

    /// Reads a code as a person typed it: case, white space and hyphens
    /// are ignored, `I` and `L` read as `1` and `O` as `0`, and what is
    /// left must be 8 characters of the alphabet.
    pub fn parse(text: &str) -> Option<Self> {
        let mut code = [0u8; CODE_LENGTH];
        let mut count = 0;
        for ch in text.chars() {
            if ch.is_whitespace() || ch == '-' {
                continue;
            }
            let ch = match ch.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                other => other,
            };
            if !ch.is_ascii() || !ALPHABET.contains(&(ch as u8)) || count == CODE_LENGTH {
                return None;
            }
            code[count] = ch as u8;
            count += 1;
        }
        (count == CODE_LENGTH).then_some(PhoneCode(code))
    }

    /// The 8 characters, uppercase.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("the alphabet is ASCII")
    }

    /// The code as shown, two groups of four: `HX4F 9KQ2`.
    pub fn display(&self) -> String {
        let code = self.as_str();
        format!("{} {}", &code[..4], &code[4..])
    }

    /// The pairing id the code names: the first 16 bytes of the SHA-256 of
    /// `chord phone pairing v1` followed by the code.
    pub fn pairing_id(&self) -> Id {
        let digest = Sha256::new()
            .chain_update(PAIRING_ID_LABEL)
            .chain_update(self.0)
            .finalize();
        Id::from(<[u8; 16]>::try_from(&digest[..16]).expect("16 bytes"))
    }
}

impl fmt::Debug for PhoneCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PhoneCode({})", self.as_str())
    }
}

/// The link the QR code holds: `https://<domain>/phone#1.<code>.<c>`, with
/// the commitment in base64url. `origin` is the account's, such as
/// `https://account.example`, without a path.
pub fn link(origin: &str, code: &PhoneCode, commitment: &Sha256Hash) -> String {
    format!(
        "{}{LINK_PATH}#{LINK_VERSION}.{}.{commitment}",
        origin.trim_end_matches('/'),
        code.as_str()
    )
}

/// What a QR code's link carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scanned {
    pub code: PhoneCode,
    pub commitment: Sha256Hash,
}

/// Why a link was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// Not a phone pairing link of a format this Chord reads.
    Malformed,
    /// A link to another domain than the account's this Chord was built
    /// for.
    OtherIssuer,
}

/// Reads a scanned link, which must be on `origin`, the account's this
/// Chord was built for, and carry a code in its canonical form.
pub fn read_link(text: &str, origin: &str) -> Result<Scanned, LinkError> {
    let url = url::Url::parse(text.trim()).map_err(|_| LinkError::Malformed)?;
    let expected = url::Url::parse(origin).map_err(|_| LinkError::OtherIssuer)?;
    if url.origin() != expected.origin() {
        return Err(LinkError::OtherIssuer);
    }
    if url.path() != LINK_PATH || url.query().is_some() {
        return Err(LinkError::Malformed);
    }
    let fragment = url.fragment().ok_or(LinkError::Malformed)?;
    let mut parts = fragment.split('.');
    let (Some(LINK_VERSION), Some(code), Some(commitment), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(LinkError::Malformed);
    };
    let parsed = PhoneCode::parse(code).ok_or(LinkError::Malformed)?;
    if parsed.as_str() != code {
        return Err(LinkError::Malformed);
    }
    let commitment = commitment.parse().map_err(|_| LinkError::Malformed)?;
    Ok(Scanned {
        code: parsed,
        commitment,
    })
}

/// A device id for the phone, which the desktop draws at Add, from the
/// operating system's generator.
pub fn new_device_id() -> Id {
    Id::from(rng::bytes::<16>(&mut rng::os()))
}

/// `H(ASPK)`: the SHA-256 of the ASPK's Ed25519 key followed by its
/// ML-DSA-65 key.
pub fn aspk_hash(aspk: &SigningPublicKey) -> [u8; 32] {
    Sha256::new()
        .chain_update(aspk.ed25519.as_bytes())
        .chain_update(aspk.ml_dsa_65.as_bytes())
        .finalize()
        .into()
}

/// What the desktop's commitment binds besides `E_D` and `r`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopIds {
    pub account: Id,
    /// The desktop's own device id.
    pub desktop: Id,
    /// `H(ASPK)` of the ASPK the desktop trusts.
    pub aspk_hash: [u8; 32],
}

/// `c`, the commitment.
pub fn commitment(pairing: &Id, ids: &DesktopIds, e_d: &ExchangeKey, r: &[u8; 32]) -> [u8; 32] {
    Sha256::digest(
        ByteString::default()
            .lp(COMMIT_LABEL)
            .lp(pairing.as_bytes())
            .lp(ids.account.as_bytes())
            .lp(ids.desktop.as_bytes())
            .lp(&ids.aspk_hash)
            .lp(e_d.as_bytes())
            .lp(r)
            .finish(),
    )
    .into()
}

/// The six digits both sides derive.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Digits(u32);

impl Digits {
    /// The first 8 bytes of the SHA-256 of the commitment, `r` and the
    /// join's SHA-256, as a big-endian u64, modulo 1,000,000.
    pub fn of(commitment: &[u8; 32], r: &[u8; 32], join_bytes: &[u8]) -> Self {
        let digest = Sha256::digest(
            ByteString::default()
                .lp(DIGITS_LABEL)
                .lp(commitment)
                .lp(r)
                .lp(&Sha256::digest(join_bytes))
                .finish(),
        );
        let head = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes"));
        Digits((head % 1_000_000) as u32)
    }

    /// Six digits, zero-padded.
    pub fn as_string(&self) -> String {
        format!("{:06}", self.0)
    }

    /// As shown, two groups of three: `482 913`.
    pub fn display(&self) -> String {
        let digits = self.as_string();
        format!("{} {}", &digits[..3], &digits[3..])
    }
}

impl fmt::Debug for Digits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digits({})", self.display())
    }
}

/// The ASCII name of a phone's platform, or `None` for one that is not a
/// phone's.
pub fn platform_name(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::Android => Some("android"),
        Platform::Ios => Some("ios"),
        _ => None,
    }
}

fn platform_of(name: &[u8]) -> Option<Platform> {
    match name {
        b"android" => Some(Platform::Android),
        b"ios" => Some(Platform::Ios),
        _ => None,
    }
}

/// Seals `plaintext` under `key` with a random nonce: the nonce, the
/// ciphertext and the tag.
fn seal(rng: &mut impl CryptoRng, key: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let nonce: [u8; NONCE] = rng::bytes(rng);
    let ciphertext = XChaCha20Poly1305::new(&(*key).into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("XChaCha20-Poly1305 seals any message this small");
    let mut sealed = Vec::with_capacity(NONCE + ciphertext.len());
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&ciphertext);
    sealed
}

fn open(key: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
    if sealed.len() < NONCE + TAG {
        return Err(Error::Malformed("seal"));
    }
    let nonce = XNonce::try_from(&sealed[..NONCE]).expect("24 bytes");
    XChaCha20Poly1305::new(&(*key).into())
        .decrypt(
            &nonce,
            Payload {
                msg: &sealed[NONCE..],
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Open)
}

/// Reads `lp(x)` from the front of `bytes`, at most `limit` long.
fn take_lp<'a>(bytes: &mut &'a [u8], limit: usize) -> Result<&'a [u8], Error> {
    if bytes.len() < 4 {
        return Err(Error::Malformed("length"));
    }
    let len = u32::from_be_bytes(bytes[..4].try_into().expect("4 bytes")) as usize;
    if len > limit || bytes.len() - 4 < len {
        return Err(Error::Malformed("length"));
    }
    let (field, rest) = bytes[4..].split_at(len);
    *bytes = rest;
    Ok(field)
}

fn join_key(ss1: &[u8; 32], pairing: &Id) -> Zeroizing<[u8; 32]> {
    hkdf32(ss1, pairing.as_bytes(), JOIN_LABEL)
}

fn join_aad(pairing: &Id, commitment: &[u8; 32], e_p: &ExchangeKey, poll_hash: &[u8]) -> Vec<u8> {
    ByteString::default()
        .lp(JOIN_LABEL)
        .lp(pairing.as_bytes())
        .raw(commitment)
        .raw(&Sha256::digest(e_p.as_bytes()))
        .raw(poll_hash)
        .finish()
}

fn reveal_key(ss1: &[u8; 32], pairing: &Id) -> Zeroizing<[u8; 32]> {
    hkdf32(ss1, pairing.as_bytes(), REVEAL_LABEL)
}

fn reveal_aad(pairing: &Id, join_bytes: &[u8]) -> Vec<u8> {
    ByteString::default()
        .lp(REVEAL_LABEL)
        .lp(pairing.as_bytes())
        .raw(&Sha256::digest(join_bytes))
        .finish()
}

/// Everything the answer's key is bound to.
struct Transcript<'a> {
    pairing: &'a Id,
    commitment: &'a [u8; 32],
    e_d: &'a ExchangeKey,
    join_bytes: &'a [u8],
    reveal: &'a [u8],
}

impl Transcript<'_> {
    /// The key the answer is sealed under, from `ss1` and `ss2`, bound to
    /// a hash of every message before it and of `enc2`.
    fn answer_key(&self, ss1: &[u8; 32], ss2: &[u8], enc2: &Encapsulated) -> Zeroizing<[u8; 32]> {
        let hash = Sha256::digest(
            ByteString::default()
                .lp(self.commitment)
                .lp(self.e_d.as_bytes())
                .lp(self.join_bytes)
                .lp(self.reveal)
                .lp(enc2.as_bytes())
                .finish(),
        );
        let mut ikm = Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(ss1);
        ikm[32..].copy_from_slice(ss2);
        let info = ByteString::default().raw(ANSWER_LABEL).raw(&hash).finish();
        hkdf32(&ikm[..], self.pairing.as_bytes(), &info)
    }
}

/// Who the answer is between.
struct AnswerIds<'a> {
    account: &'a Id,
    pairing: &'a Id,
    phone: &'a Id,
    desktop: &'a Id,
}

impl AnswerIds<'_> {
    fn aad(&self) -> Vec<u8> {
        ByteString::default()
            .lp(ANSWER_LABEL)
            .lp(self.account.as_bytes())
            .lp(self.pairing.as_bytes())
            .lp(self.phone.as_bytes())
            .lp(self.desktop.as_bytes())
            .finish()
    }
}

/// The profile the answer carries, so the phone can name the account
/// before its first sync. Empty for none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandedProfile {
    pub login: String,
    pub avatar: String,
}

/// The desktop's side, from opening the pairing until it ends.
pub struct DesktopOffer {
    code: PhoneCode,
    pairing: Id,
    ids: DesktopIds,
    r: Zeroizing<[u8; 32]>,
    e_d: x_wing::DecapsulationKey,
    e_d_public: ExchangeKey,
    commitment: [u8; 32],
}

impl fmt::Debug for DesktopOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopOffer")
            .field("code", &self.code)
            .field("pairing", &self.pairing)
            .finish_non_exhaustive()
    }
}

/// What the desktop read from a phone's join, opened.
#[derive(Clone, PartialEq, Eq)]
pub struct PhoneJoin {
    pub dsk: SigningPublicKey,
    pub dxk: ExchangeKey,
    pub platform: Platform,
    pub chord_version: String,
    /// The phone's name, as the phone gave it.
    pub name: String,
}

impl fmt::Debug for PhoneJoin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneJoin")
            .field("platform", &self.platform)
            .field("chord_version", &self.chord_version)
            .finish_non_exhaustive()
    }
}

/// The desktop's reveal of a join it took, and what the answer is later
/// sealed from.
pub struct Revealed {
    pub phone: PhoneJoin,
    pub reveal: RevealPhonePairing,
    pub digits: Digits,
    ss1: Zeroizing<[u8; 32]>,
    join: JoinPhonePairing,
}

impl fmt::Debug for Revealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Revealed")
            .field("phone", &self.phone)
            .field("digits", &self.digits)
            .finish_non_exhaustive()
    }
}

impl Revealed {
    /// The join this reveal answers, as the desktop took it.
    pub fn join(&self) -> &JoinPhonePairing {
        &self.join
    }
}

impl DesktopOffer {
    /// Draws the code, `r` and `E_D` from the operating system's
    /// generator.
    pub fn open(ids: DesktopIds) -> Self {
        Self::open_with(&mut rng::os(), ids)
    }

    /// Draws the code, then `r`, then `E_D`'s seed.
    pub(crate) fn open_with(rng: &mut impl CryptoRng, ids: DesktopIds) -> Self {
        let code = PhoneCode::generate_with(rng);
        let r = Zeroizing::new(rng::bytes::<32>(rng));
        let e_d = x_wing::DecapsulationKey::from(*Zeroizing::new(rng::bytes::<32>(rng)));
        let e_d_public = exchange_public(&e_d);
        let pairing = code.pairing_id();
        let commitment = commitment(&pairing, &ids, &e_d_public, &r);
        DesktopOffer {
            code,
            pairing,
            ids,
            r,
            e_d,
            e_d_public,
            commitment,
        }
    }

    pub fn code(&self) -> &PhoneCode {
        &self.code
    }

    pub fn pairing(&self) -> &Id {
        &self.pairing
    }

    pub fn ids(&self) -> &DesktopIds {
        &self.ids
    }

    pub fn commitment(&self) -> Sha256Hash {
        Fixed::from(self.commitment)
    }

    /// The link for the QR code, on `origin`.
    pub fn link(&self, origin: &str) -> String {
        link(origin, &self.code, &self.commitment())
    }

    /// `POST /v1/phone-pairings`.
    pub fn request(&self) -> OpenPhonePairing {
        OpenPhonePairing {
            pairing_id: self.pairing,
            commitment: self.commitment(),
            xwing: self.e_d_public,
        }
    }

    /// Opens the join the desktop took and seals the reveal to it, with
    /// `name`, the desktop's, padded as a label.
    pub fn reveal(&self, join: &JoinPhonePairing, name: &str) -> Result<Revealed, Error> {
        self.reveal_with(&mut rng::os(), join, name)
    }

    /// Draws the reveal's nonce.
    pub(crate) fn reveal_with(
        &self,
        rng: &mut impl CryptoRng,
        join: &JoinPhonePairing,
        name: &str,
    ) -> Result<Revealed, Error> {
        if join.sealed.as_slice().len() > JOIN_SEALED_LIMIT {
            return Err(Error::Malformed("join"));
        }
        let ss1 = Zeroizing::new(<[u8; 32]>::from(
            self.e_d
                .decapsulate(&x_wing::Ciphertext::from(*join.enc.as_bytes())),
        ));
        let plaintext = open(
            &join_key(&ss1, &self.pairing),
            &join_aad(
                &self.pairing,
                &self.commitment,
                &join.xwing,
                join.poll_hash.as_bytes(),
            ),
            join.sealed.as_slice(),
        )?;
        let phone = read_join(&plaintext)?;

        let join_bytes = join.join_bytes();
        let mut revealed = Zeroizing::new(Vec::with_capacity(REVEAL_PLAINTEXT));
        revealed.extend_from_slice(&self.r[..]);
        revealed.extend_from_slice(self.ids.account.as_bytes());
        revealed.extend_from_slice(self.ids.desktop.as_bytes());
        revealed.extend_from_slice(&self.ids.aspk_hash);
        revealed.extend_from_slice(&pad_label(name));
        let sealed = seal(
            rng,
            &reveal_key(&ss1, &self.pairing),
            &reveal_aad(&self.pairing, &join_bytes),
            &revealed,
        );
        Ok(Revealed {
            phone,
            reveal: RevealPhonePairing {
                sealed: Bytes::from(sealed),
            },
            digits: Digits::of(&self.commitment, &self.r, &join_bytes),
            ss1,
            join: join.clone(),
        })
    }

    /// The answer: the account key, the newest epoch and the profile,
    /// sealed to the phone under a key from `ss1` and an encapsulation to
    /// `E_P`. `epoch` is the one the desktop's chain end is at, and `phone`
    /// is the device id the desktop drew for it.
    pub fn answer(
        &self,
        revealed: &Revealed,
        account_key: &AccountKey,
        epoch: u32,
        phone: &Id,
        profile: &HandedProfile,
    ) -> Result<(Encapsulated, Bytes), Error> {
        self.answer_with(&mut rng::os(), revealed, account_key, epoch, phone, profile)
    }

    /// Draws X-Wing's 64 bytes of encapsulation randomness, then the
    /// seal's nonce.
    pub(crate) fn answer_with(
        &self,
        rng: &mut impl CryptoRng,
        revealed: &Revealed,
        account_key: &AccountKey,
        epoch: u32,
        phone: &Id,
        profile: &HandedProfile,
    ) -> Result<(Encapsulated, Bytes), Error> {
        let recipient = x_wing::EncapsulationKey::try_from(&revealed.join.xwing.as_bytes()[..])
            .map_err(|_| Error::Malformed("one-time key"))?;
        let (enc2, ss2) = recipient.encapsulate_with_rng(rng);
        let ss2 = Zeroizing::new(ss2);
        let enc2: [u8; 1120] = enc2.into();
        let enc2 = Encapsulated::from(enc2);
        let join_bytes = revealed.join.join_bytes();
        let key = Transcript {
            pairing: &self.pairing,
            commitment: &self.commitment,
            e_d: &self.e_d_public,
            join_bytes: &join_bytes,
            reveal: revealed.reveal.sealed.as_slice(),
        }
        .answer_key(&revealed.ss1, &ss2[..], &enc2);
        let aad = AnswerIds {
            account: &self.ids.account,
            pairing: &self.pairing,
            phone,
            desktop: &self.ids.desktop,
        }
        .aad();
        let key_bytes = account_key.as_bytes();
        let (login, avatar) = (profile.login.as_bytes(), profile.avatar.as_bytes());
        let mut plaintext = Zeroizing::new(Vec::with_capacity(
            key_bytes.len() + 4 + 4 + login.len() + 4 + avatar.len(),
        ));
        plaintext.extend_from_slice(key_bytes);
        plaintext.extend_from_slice(&epoch.to_be_bytes());
        for field in [login, avatar] {
            let len = u32::try_from(field.len()).expect("a field fits in a u32 length");
            plaintext.extend_from_slice(&len.to_be_bytes());
            plaintext.extend_from_slice(field);
        }
        let sealed = seal(rng, &key, &aad, &pad_record(&plaintext));
        if sealed.len() > ANSWER_SEALED_LIMIT {
            return Err(Error::Malformed("profile"));
        }
        Ok((enc2, Bytes::from(sealed)))
    }
}

/// Reads the join's plaintext: the DSK's two halves, the DXK, the platform,
/// the Chord version and the padded name, and nothing after.
fn read_join(plaintext: &[u8]) -> Result<PhoneJoin, Error> {
    if plaintext.len() < JOIN_KEYS {
        return Err(Error::Malformed("join"));
    }
    let (keys, mut rest) = plaintext.split_at(JOIN_KEYS);
    let ed25519: [u8; 32] = keys[..32].try_into().expect("32 bytes");
    let ml_dsa: [u8; 1952] = keys[32..32 + 1952].try_into().expect("1952 bytes");
    let dxk: [u8; 1216] = keys[32 + 1952..].try_into().expect("1216 bytes");
    let platform = take_lp(&mut rest, 16)?;
    let platform = platform_of(platform).ok_or(Error::Malformed("platform"))?;
    let version = take_lp(&mut rest, VERSION_LIMIT)?;
    let version = std::str::from_utf8(version)
        .ok()
        .filter(|version| !version.is_empty() && version.chars().all(|c| c.is_ascii_graphic()))
        .ok_or(Error::Malformed("Chord version"))?;
    let name = unpad_label(rest).map_err(|_| Error::Malformed("name"))?;
    Ok(PhoneJoin {
        dsk: SigningPublicKey {
            ed25519: Fixed::from(ed25519),
            ml_dsa_65: Fixed::from(ml_dsa),
        },
        dxk: Fixed::from(dxk),
        platform,
        chord_version: version.to_string(),
        name,
    })
}

/// The phone's side, from its join until it has the answer. It is made
/// once per code entered, from the first offer read for that code.
pub struct PhoneJoiner {
    pairing: Id,
    commitment: [u8; 32],
    e_d: ExchangeKey,
    keys: DeviceKeys,
    e_p: x_wing::DecapsulationKey,
    poll_secret: Zeroizing<[u8; 32]>,
    ss1: Zeroizing<[u8; 32]>,
    join: JoinPhonePairing,
}

impl fmt::Debug for PhoneJoiner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhoneJoiner")
            .field("pairing", &self.pairing)
            .finish_non_exhaustive()
    }
}

/// The desktop's reveal, opened by the phone and checked against the
/// commitment.
pub struct Reveal {
    pub account: Id,
    /// The desktop's device id.
    pub desktop: Id,
    pub aspk_hash: [u8; 32],
    /// The desktop's name, as it gave it.
    pub desktop_name: String,
    pub digits: Digits,
    sealed: Vec<u8>,
}

impl Reveal {
    /// The reveal's seal as it was read.
    pub fn sealed(&self) -> &[u8] {
        &self.sealed
    }
}

impl fmt::Debug for Reveal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reveal")
            .field("account", &self.account)
            .field("desktop", &self.desktop)
            .field("digits", &self.digits)
            .finish_non_exhaustive()
    }
}

/// The answer, opened and checked: what the phone keeps.
pub struct Answered {
    pub account_key: AccountKey,
    /// The newest epoch when the desktop answered: the epoch of the ASPK
    /// the account key derives, which the phone trusts from here.
    pub epoch: u32,
    pub secrets: AccountSecrets,
    pub certificate: DeviceCertificate,
    pub profile: HandedProfile,
}

impl fmt::Debug for Answered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answered")
            .field("device", &self.certificate.device_id)
            .finish_non_exhaustive()
    }
}

/// What the phone says of itself in its join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneSelf<'a> {
    pub platform: Platform,
    pub chord_version: &'a str,
    /// The phone's model, which the person can change after pairing.
    pub name: &'a str,
}

impl PhoneJoiner {
    /// Makes the phone's device keys, `E_P` and the poll secret, and seals
    /// the join to `E_D` of `offer`, read for the pairing `pairing`.
    pub fn join(pairing: Id, offer: &PhonePairingOffer, phone: &PhoneSelf) -> Result<Self, Error> {
        Self::join_with(&mut rng::os(), pairing, offer, phone)
    }

    /// Draws the three device key seeds, `E_P`'s seed, the poll secret,
    /// X-Wing's 64 bytes of encapsulation randomness and the seal's nonce,
    /// in that order.
    pub(crate) fn join_with(
        rng: &mut impl CryptoRng,
        pairing: Id,
        offer: &PhonePairingOffer,
        phone: &PhoneSelf,
    ) -> Result<Self, Error> {
        let platform = platform_name(phone.platform).ok_or(Error::Malformed("platform"))?;
        if phone.chord_version.is_empty()
            || phone.chord_version.len() > VERSION_LIMIT
            || !phone.chord_version.chars().all(|c| c.is_ascii_graphic())
        {
            return Err(Error::Malformed("Chord version"));
        }
        let recipient = x_wing::EncapsulationKey::try_from(&offer.xwing.as_bytes()[..])
            .map_err(|_| Error::Malformed("one-time key"))?;
        let keys = DeviceKeys::generate_with(rng);
        let e_p = x_wing::DecapsulationKey::from(*Zeroizing::new(rng::bytes::<32>(rng)));
        let e_p_public = exchange_public(&e_p);
        let poll_secret = Zeroizing::new(rng::bytes::<32>(rng));
        let poll_hash: [u8; 32] = Sha256::digest(&poll_secret[..]).into();
        let (enc1, ss1) = recipient.encapsulate_with_rng(rng);
        let ss1 = Zeroizing::new(<[u8; 32]>::from(ss1));
        let enc1: [u8; 1120] = enc1.into();

        let dsk = keys.dsk_public();
        let plaintext = Zeroizing::new(
            ByteString::default()
                .raw(dsk.ed25519.as_bytes())
                .raw(dsk.ml_dsa_65.as_bytes())
                .raw(keys.dxk_public().as_bytes())
                .lp(platform.as_bytes())
                .lp(phone.chord_version.as_bytes())
                .raw(&pad_label(phone.name))
                .finish(),
        );
        let commitment = *offer.commitment.as_bytes();
        let sealed = seal(
            rng,
            &join_key(&ss1, &pairing),
            &join_aad(&pairing, &commitment, &e_p_public, &poll_hash),
            &plaintext,
        );
        Ok(PhoneJoiner {
            pairing,
            commitment,
            e_d: offer.xwing,
            keys,
            e_p,
            poll_secret,
            ss1,
            join: JoinPhonePairing {
                xwing: e_p_public,
                enc: Encapsulated::from(enc1),
                poll_hash: Fixed::from(poll_hash),
                sealed: Bytes::from(sealed),
            },
        })
    }

    pub fn pairing(&self) -> &Id {
        &self.pairing
    }

    /// `POST /v1/phone-pairings/<id>/join`, the same bytes every time.
    pub fn request(&self) -> &JoinPhonePairing {
        &self.join
    }

    /// What polling and finishing send.
    pub fn secret(&self) -> PhonePairingSecret {
        PhonePairingSecret {
            poll_secret: Fixed::from(*self.poll_secret),
        }
    }

    pub fn device_keys(&self) -> &DeviceKeys {
        &self.keys
    }

    /// Opens the reveal and checks that its fields and `E_D` open the
    /// commitment.
    pub fn open_reveal(&self, sealed: &[u8]) -> Result<Reveal, Error> {
        if sealed.len() != REVEAL_SEALED {
            return Err(Error::Malformed("reveal"));
        }
        let join_bytes = self.join.join_bytes();
        let plaintext = open(
            &reveal_key(&self.ss1, &self.pairing),
            &reveal_aad(&self.pairing, &join_bytes),
            sealed,
        )?;
        let r: [u8; 32] = plaintext[..32].try_into().expect("32 bytes");
        let ids = DesktopIds {
            account: Id::from(<[u8; 16]>::try_from(&plaintext[32..48]).expect("16 bytes")),
            desktop: Id::from(<[u8; 16]>::try_from(&plaintext[48..64]).expect("16 bytes")),
            aspk_hash: plaintext[64..96].try_into().expect("32 bytes"),
        };
        let name = unpad_label(&plaintext[96..]).map_err(|_| Error::Malformed("name"))?;
        let opened = commitment(&self.pairing, &ids, &self.e_d, &r);
        if !bool::from(opened.ct_eq(&self.commitment)) {
            return Err(Error::Commitment);
        }
        Ok(Reveal {
            account: ids.account,
            desktop: ids.desktop,
            aspk_hash: ids.aspk_hash,
            desktop_name: name,
            digits: Digits::of(&self.commitment, &r, &join_bytes),
            sealed: sealed.to_vec(),
        })
    }

    /// Opens the answer and checks it: the account key derives the ASPK
    /// whose hash was revealed, and the certificate verifies against that
    /// ASPK, names the account revealed, and holds this phone's own keys.
    pub fn open_answer(
        &self,
        reveal: &Reveal,
        answer: &PhonePairingAnswer,
    ) -> Result<Answered, Error> {
        if answer.sealed.as_slice().len() > ANSWER_SEALED_LIMIT {
            return Err(Error::Malformed("answer"));
        }
        let ss2 = Zeroizing::new(
            self.e_p
                .decapsulate(&x_wing::Ciphertext::from(*answer.enc.as_bytes())),
        );
        let join_bytes = self.join.join_bytes();
        let key = Transcript {
            pairing: &self.pairing,
            commitment: &self.commitment,
            e_d: &self.e_d,
            join_bytes: &join_bytes,
            reveal: &reveal.sealed,
        }
        .answer_key(&self.ss1, &ss2[..], &answer.enc);
        let certificate = &answer.certificate;
        let aad = AnswerIds {
            account: &reveal.account,
            pairing: &self.pairing,
            phone: &certificate.device_id,
            desktop: &reveal.desktop,
        }
        .aad();
        let padded = open(&key, &aad, answer.sealed.as_slice())?;
        let plaintext = unpad_record(&padded).map_err(|_| Error::Malformed("answer"))?;
        if plaintext.len() < 16 + 4 {
            return Err(Error::Malformed("answer"));
        }
        let mut key_bytes = Zeroizing::new(<[u8; 16]>::try_from(&plaintext[..16]).expect("16"));
        let epoch = u32::from_be_bytes(plaintext[16..20].try_into().expect("4"));
        if epoch == 0 {
            return Err(Error::Malformed("epoch"));
        }
        let mut rest = &plaintext[20..];
        let login = take_lp(&mut rest, ANSWER_SEALED_LIMIT)?;
        let avatar = take_lp(&mut rest, ANSWER_SEALED_LIMIT)?;
        if !rest.is_empty() {
            return Err(Error::Malformed("answer"));
        }
        let text = |bytes: &[u8]| {
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| Error::Malformed("profile"))
        };
        let profile = HandedProfile {
            login: text(login)?,
            avatar: text(avatar)?,
        };

        let account_key = AccountKey::from_bytes(&mut key_bytes);
        let secrets = account_key.derive(&reveal.account);
        let aspk = secrets.aspk();
        if !bool::from(aspk_hash(&aspk).ct_eq(&reveal.aspk_hash)) {
            return Err(Error::WrongAccountKey);
        }
        verify_certificate(&aspk, &reveal.account, &certificate.device_id, certificate)
            .map_err(|_| Error::Certificate)?;
        if certificate.dsk != self.keys.dsk_public() || certificate.dxk != self.keys.dxk_public() {
            return Err(Error::Certificate);
        }
        Ok(Answered {
            account_key,
            epoch,
            secrets,
            certificate: certificate.clone(),
            profile,
        })
    }
}

#[cfg(test)]
#[path = "phone_pairing_tests.rs"]
mod tests;
