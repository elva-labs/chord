//! The relay's cryptography, as the account design's relay section sets it
//! out: the signed `here` a device says it is connected with, the handshake
//! that gives a session its two keys, and the sealing of a session's
//! `data` and `close` frames.
//!
//! Every key a device uses here comes from a certificate the caller has
//! verified; the functions take the keys from it and trust them. Nothing
//! here does I/O or keeps state between calls: the session id a host has
//! seen, the counters and the session's age are the session's to keep.

use std::fmt;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use rand_core::CryptoRng;
use sha2::{Digest, Sha256};
use x_wing::{Decapsulate, Encapsulate};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::bytes::ByteString;
use super::device::{exchange_public, DeviceKeys};
use super::hybrid::verify_hybrid;
use super::rng;
use super::wire::{
    Encapsulated, ExchangeKey, FrameHeader, HybridSignature, Id, Purpose, RemovalHead,
    SigningPublicKey, FRAME_HEADER_BYTES,
};
use super::Error;

const OPEN_LABEL: &[u8] = b"chord relay open v1";
const ACCEPT_LABEL: &[u8] = b"chord relay accept v1";
const HERE_LABEL: &[u8] = b"chord relay here v1";
const DATA_LABEL: &[u8] = b"chord relay data v1";
const KEYS_INFO: &[u8] = b"chord relay v1 keys";

/// How far, in seconds, the time in an `open` or a `here` may be from the
/// receiver's own clock.
pub const CLOCK_SKEW_SECONDS: u64 = 120;

const ED25519_SIGNATURE: usize = 64;
const ML_DSA_SIGNATURE: usize = 3309;
const SIGNATURE: usize = ED25519_SIGNATURE + ML_DSA_SIGNATURE;
const EXCHANGE_KEY: usize = 1216;
const CIPHERTEXT: usize = 1120;
const TAG: usize = 16;

/// The bytes of an `open`'s body: time, purpose, the protocol range, `e`,
/// `ct1` and the signature.
pub const OPEN_BODY_BYTES: usize = 8 + 1 + 4 + 4 + EXCHANGE_KEY + CIPHERTEXT + SIGNATURE;

/// The bytes the tag adds to a sealed frame's plaintext.
pub const SEAL_OVERHEAD: usize = TAG;

/// The versions of Chord's own protocol a side speaks, oldest and newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolRange {
    pub oldest: u32,
    pub newest: u32,
}

/// The two devices of a session and the session's id. Both sides name it
/// the same way, so the bytes they sign and seal over agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionEnds {
    pub account: Id,
    /// The device that opens the session.
    pub client: Id,
    /// The device it opens.
    pub host: Id,
    pub session: Id,
}

/// Which end of a session this device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Client,
    Host,
}

/// What an `open` says, once its signature has verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub time: u64,
    pub purpose: Purpose,
    pub protocol: ProtocolRange,
}

/// What an `accept` says, once its signature has verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub protocol: ProtocolRange,
    pub chord_version: String,
}

/// The client between sending its `open` and reading the `accept`. The
/// ephemeral X-Wing key and the first shared secret are zeroized when it
/// is dropped, which gives the handshake up.
pub struct PendingOpen {
    ends: SessionEnds,
    ephemeral: x_wing::DecapsulationKey,
    ss1: Zeroizing<[u8; 32]>,
    open_signed: Vec<u8>,
}

impl fmt::Debug for PendingOpen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingOpen")
            .field("ends", &self.ends)
            .finish_non_exhaustive()
    }
}

/// The client's `open` to the host: an ephemeral X-Wing key and an
/// encapsulation to the DXK in the host's certificate, signed with the
/// client's DSK. `host_dxk` comes from a certificate the caller verified.
/// Returns the state to finish with and the frame's body.
pub fn open(
    keys: &DeviceKeys,
    ends: &SessionEnds,
    host_dxk: &ExchangeKey,
    time: u64,
    purpose: Purpose,
    protocol: ProtocolRange,
) -> Result<(PendingOpen, Vec<u8>), Error> {
    open_with(
        &mut rng::os(),
        keys,
        ends,
        host_dxk,
        time,
        purpose,
        protocol,
    )
}

/// Draws the ephemeral key's 32-byte seed, then the encapsulation's 64
/// bytes, then ML-DSA's 32-byte `rnd`.
pub(crate) fn open_with(
    rng: &mut impl CryptoRng,
    keys: &DeviceKeys,
    ends: &SessionEnds,
    host_dxk: &ExchangeKey,
    time: u64,
    purpose: Purpose,
    protocol: ProtocolRange,
) -> Result<(PendingOpen, Vec<u8>), Error> {
    let recipient = x_wing::EncapsulationKey::try_from(&host_dxk.as_bytes()[..])
        .map_err(|_| Error::Malformed("device DXK"))?;
    let ephemeral = x_wing::DecapsulationKey::from(*Zeroizing::new(rng::bytes::<32>(rng)));
    let e_public = exchange_public(&ephemeral);
    let (ct1, ss1) = recipient.encapsulate_with_rng(rng);
    let ss1 = secret(ss1);
    let ct1: [u8; CIPHERTEXT] = ct1.into();

    let fields = ByteString::default()
        .u64(time)
        .u8(purpose.into())
        .u32(protocol.oldest)
        .u32(protocol.newest)
        .raw(e_public.as_bytes())
        .raw(&ct1)
        .finish();
    let open_signed = open_signing_bytes(ends, &fields);
    let signature = keys.sign_with(rng, &open_signed);
    let mut body = fields;
    push_signature(&mut body, &signature);
    debug_assert_eq!(body.len(), OPEN_BODY_BYTES);
    let pending = PendingOpen {
        ends: *ends,
        ephemeral,
        ss1,
        open_signed,
    };
    Ok((pending, body))
}

impl PendingOpen {
    pub fn ends(&self) -> &SessionEnds {
        &self.ends
    }

    /// Checks the host's `accept` with the DSK from the host's verified
    /// certificate, decapsulates `ct2` with the ephemeral key, which is
    /// then dropped, and derives the session's keys.
    pub fn finish(
        self,
        host_dsk: &SigningPublicKey,
        accept: &[u8],
    ) -> Result<(SessionKeys, Accepted), Error> {
        let (fields, signature) = split_signature(accept, "accept")?;
        let mut reader = Reader::new(fields, "accept");
        let ct2: [u8; CIPHERTEXT] = reader.array()?;
        let protocol = ProtocolRange {
            oldest: reader.u32()?,
            newest: reader.u32()?,
        };
        let chord_version = reader.lp_text()?;
        reader.end()?;

        let accept_signed = accept_signing_bytes(&self.open_signed, fields);
        verify_hybrid(host_dsk, &accept_signed, &signature)?;
        let ss2 = secret(self.ephemeral.decapsulate(&x_wing::Ciphertext::from(ct2)));
        let keys = SessionKeys::derive(
            Role::Client,
            &self.ends,
            &self.ss1,
            &ss2,
            &self.open_signed,
            &accept_signed,
        );
        Ok((
            keys,
            Accepted {
                protocol,
                chord_version,
            },
        ))
    }
}

/// The host's answer to an `open`: checks the client's signature with the
/// DSK from the client's verified certificate and the time against `now`,
/// decapsulates `ct1` with this device's DXK, encapsulates to the client's
/// ephemeral key, and signs the `accept`. Whether the client may open this
/// host, and whether its session id was seen before, are the caller's to
/// check. Returns the session's keys, what the `open` said, and the
/// `accept`'s body.
pub fn accept(
    keys: &DeviceKeys,
    ends: &SessionEnds,
    client_dsk: &SigningPublicKey,
    open: &[u8],
    now: u64,
    protocol: ProtocolRange,
    chord_version: &str,
) -> Result<(SessionKeys, Opened, Vec<u8>), Error> {
    accept_with(
        &mut rng::os(),
        keys,
        ends,
        client_dsk,
        open,
        now,
        protocol,
        chord_version,
    )
}

/// Draws the encapsulation's 64 bytes, then ML-DSA's 32-byte `rnd`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn accept_with(
    rng: &mut impl CryptoRng,
    keys: &DeviceKeys,
    ends: &SessionEnds,
    client_dsk: &SigningPublicKey,
    open: &[u8],
    now: u64,
    protocol: ProtocolRange,
    chord_version: &str,
) -> Result<(SessionKeys, Opened, Vec<u8>), Error> {
    if open.len() != OPEN_BODY_BYTES {
        return Err(Error::Malformed("open"));
    }
    let (fields, signature) = split_signature(open, "open")?;
    let mut reader = Reader::new(fields, "open");
    let time = reader.u64()?;
    let purpose = Purpose::from(reader.u8()?);
    let client_protocol = ProtocolRange {
        oldest: reader.u32()?,
        newest: reader.u32()?,
    };
    let e_public: [u8; EXCHANGE_KEY] = reader.array()?;
    let ct1: [u8; CIPHERTEXT] = reader.array()?;
    reader.end()?;

    let open_signed = open_signing_bytes(ends, fields);
    verify_hybrid(client_dsk, &open_signed, &signature)?;
    if time.abs_diff(now) > CLOCK_SKEW_SECONDS {
        return Err(Error::Clock);
    }
    let ephemeral =
        x_wing::EncapsulationKey::try_from(&e_public[..]).map_err(|_| Error::Malformed("open"))?;
    let ss1 = keys.decapsulate(&Encapsulated::from(ct1));
    let (ct2, ss2) = ephemeral.encapsulate_with_rng(rng);
    let ss2 = secret(ss2);
    let ct2: [u8; CIPHERTEXT] = ct2.into();

    let accept_fields = ByteString::default()
        .raw(&ct2)
        .u32(protocol.oldest)
        .u32(protocol.newest)
        .lp(chord_version.as_bytes())
        .finish();
    let accept_signed = accept_signing_bytes(&open_signed, &accept_fields);
    let signature = keys.sign_with(rng, &accept_signed);
    let mut body = accept_fields;
    push_signature(&mut body, &signature);

    let session = SessionKeys::derive(Role::Host, ends, &ss1, &ss2, &open_signed, &accept_signed);
    let opened = Opened {
        time,
        purpose,
        protocol: client_protocol,
    };
    Ok((session, opened, body))
}

/// An X-Wing shared secret as 32 bytes, the original zeroized.
fn secret(mut shared: x_wing::SharedKey) -> Zeroizing<[u8; 32]> {
    let bytes = Zeroizing::new(shared.into());
    shared.zeroize();
    bytes
}

fn open_signing_bytes(ends: &SessionEnds, fields: &[u8]) -> Vec<u8> {
    ByteString::default()
        .lp(OPEN_LABEL)
        .lp(ends.account.as_bytes())
        .lp(ends.client.as_bytes())
        .lp(ends.host.as_bytes())
        .lp(ends.session.as_bytes())
        .raw(fields)
        .finish()
}

fn accept_signing_bytes(open_signed: &[u8], fields: &[u8]) -> Vec<u8> {
    ByteString::default()
        .lp(ACCEPT_LABEL)
        .raw(&Sha256::digest(open_signed))
        .raw(fields)
        .finish()
}

/// A session's two keys, one for each direction, and the ends they seal
/// between. Both are zeroized when dropped.
#[derive(Zeroize, ZeroizeOnDrop)]
#[cfg_attr(test, derive(Clone))]
pub struct SessionKeys {
    #[zeroize(skip)]
    role: Role,
    #[zeroize(skip)]
    ends: SessionEnds,
    to_host: [u8; 32],
    to_client: [u8; 32],
}

impl fmt::Debug for SessionKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionKeys")
            .field("role", &self.role)
            .field("ends", &self.ends)
            .finish_non_exhaustive()
    }
}

impl SessionKeys {
    /// HKDF-SHA256 with `ss1 || ss2` as input, the session id as salt, and
    /// the label and the hash of both signed messages as info: 64 bytes,
    /// the key from client to host and then the key from host to client.
    fn derive(
        role: Role,
        ends: &SessionEnds,
        ss1: &[u8; 32],
        ss2: &[u8; 32],
        open_signed: &[u8],
        accept_signed: &[u8],
    ) -> Self {
        let mut ikm = Zeroizing::new([0u8; 64]);
        ikm[..32].copy_from_slice(ss1);
        ikm[32..].copy_from_slice(ss2);
        let transcript = Sha256::new()
            .chain_update(open_signed)
            .chain_update(accept_signed)
            .finalize();
        let info = ByteString::default()
            .raw(KEYS_INFO)
            .raw(&transcript)
            .finish();
        let mut okm = Zeroizing::new([0u8; 64]);
        Hkdf::<Sha256>::new(Some(ends.session.as_bytes()), &ikm[..])
            .expand(&info, &mut okm[..])
            .expect("64 bytes is a valid HKDF-SHA256 length");
        let mut keys = SessionKeys {
            role,
            ends: *ends,
            to_host: [0; 32],
            to_client: [0; 32],
        };
        keys.to_host.copy_from_slice(&okm[..32]);
        keys.to_client.copy_from_slice(&okm[32..]);
        keys
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn ends(&self) -> &SessionEnds {
        &self.ends
    }

    /// Seals a frame this device sends: ChaCha20-Poly1305 with the key of
    /// its direction, the nonce four zero bytes and the header's counter,
    /// and the label, the account, both devices and the header as
    /// associated data. Returns the body, ciphertext and tag.
    pub fn seal(&self, header: &FrameHeader, plaintext: &[u8]) -> Vec<u8> {
        let (key, from, to) = self.sending();
        ChaCha20Poly1305::new(&(*key).into())
            .encrypt(
                &nonce(header.counter),
                Payload {
                    msg: plaintext,
                    aad: &self.associated_data(header, from, to),
                },
            )
            .expect("ChaCha20-Poly1305 seals any frame's plaintext")
    }

    /// Opens a frame the other side sent.
    pub fn open(&self, header: &FrameHeader, body: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let (key, from, to) = self.receiving();
        ChaCha20Poly1305::new(&(*key).into())
            .decrypt(
                &nonce(header.counter),
                Payload {
                    msg: body,
                    aad: &self.associated_data(header, from, to),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Error::Open)
    }

    fn sending(&self) -> (&[u8; 32], &Id, &Id) {
        match self.role {
            Role::Client => (&self.to_host, &self.ends.client, &self.ends.host),
            Role::Host => (&self.to_client, &self.ends.host, &self.ends.client),
        }
    }

    fn receiving(&self) -> (&[u8; 32], &Id, &Id) {
        match self.role {
            Role::Client => (&self.to_client, &self.ends.host, &self.ends.client),
            Role::Host => (&self.to_host, &self.ends.client, &self.ends.host),
        }
    }

    fn associated_data(&self, header: &FrameHeader, from: &Id, to: &Id) -> Vec<u8> {
        let header: [u8; FRAME_HEADER_BYTES] = header.to_bytes();
        ByteString::default()
            .lp(DATA_LABEL)
            .lp(self.ends.account.as_bytes())
            .lp(from.as_bytes())
            .lp(to.as_bytes())
            .raw(&header)
            .finish()
    }

    #[cfg(test)]
    pub(crate) fn key_bytes(&self) -> ([u8; 32], [u8; 32]) {
        (self.to_host, self.to_client)
    }
}

fn nonce(counter: u64) -> Nonce {
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&counter.to_be_bytes());
    Nonce::from(nonce)
}

/// What a `here` says of the device that sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Here {
    /// The bits of `here_flags`.
    pub flags: u8,
    /// The frame versions the device reads, oldest and newest.
    pub frames_oldest: u8,
    pub frames_newest: u8,
    pub protocol: ProtocolRange,
    pub chord_version: String,
    pub time: u64,
    /// The head of the removal log the device holds.
    pub removals: RemovalHead,
}

/// The body of this device's `here`, signed with its DSK. `connection` is
/// the connection's number, the frame's counter, which the signature binds.
pub fn sign_here(
    keys: &DeviceKeys,
    account: &Id,
    device: &Id,
    connection: u64,
    here: &Here,
) -> Vec<u8> {
    sign_here_with(&mut rng::os(), keys, account, device, connection, here)
}

/// Draws ML-DSA's 32-byte `rnd`.
pub(crate) fn sign_here_with(
    rng: &mut impl CryptoRng,
    keys: &DeviceKeys,
    account: &Id,
    device: &Id,
    connection: u64,
    here: &Here,
) -> Vec<u8> {
    let fields = ByteString::default()
        .u8(here.flags)
        .u8(here.frames_oldest)
        .u8(here.frames_newest)
        .u32(here.protocol.oldest)
        .u32(here.protocol.newest)
        .lp(here.chord_version.as_bytes())
        .u64(here.time)
        .u32(here.removals.seq)
        .raw(here.removals.hash.as_bytes())
        .finish();
    let signature = keys.sign_with(
        rng,
        &here_signing_bytes(account, device, connection, &fields),
    );
    let mut body = fields;
    push_signature(&mut body, &signature);
    body
}

/// Reads a `here` from `device`, checking its signature with the DSK from
/// the device's verified certificate and its time against `now`.
/// `connection` is the frame's counter.
pub fn verify_here(
    dsk: &SigningPublicKey,
    account: &Id,
    device: &Id,
    connection: u64,
    body: &[u8],
    now: u64,
) -> Result<Here, Error> {
    let (fields, signature) = split_signature(body, "here")?;
    let mut reader = Reader::new(fields, "here");
    let flags = reader.u8()?;
    let frames_oldest = reader.u8()?;
    let frames_newest = reader.u8()?;
    let protocol = ProtocolRange {
        oldest: reader.u32()?,
        newest: reader.u32()?,
    };
    let chord_version = reader.lp_text()?;
    let time = reader.u64()?;
    let seq = reader.u32()?;
    let hash: [u8; 32] = reader.array()?;
    reader.end()?;
    verify_hybrid(
        dsk,
        &here_signing_bytes(account, device, connection, fields),
        &signature,
    )?;
    if time.abs_diff(now) > CLOCK_SKEW_SECONDS {
        return Err(Error::Clock);
    }
    Ok(Here {
        flags,
        frames_oldest,
        frames_newest,
        protocol,
        chord_version,
        time,
        removals: RemovalHead {
            seq,
            hash: hash.into(),
        },
    })
}

fn here_signing_bytes(account: &Id, device: &Id, connection: u64, fields: &[u8]) -> Vec<u8> {
    ByteString::default()
        .lp(HERE_LABEL)
        .lp(account.as_bytes())
        .lp(device.as_bytes())
        .u64(connection)
        .raw(fields)
        .finish()
}

fn push_signature(body: &mut Vec<u8>, signature: &HybridSignature) {
    body.extend_from_slice(signature.ed25519.as_bytes());
    body.extend_from_slice(signature.ml_dsa_65.as_bytes());
}

/// Splits a signed body into its fields and the signature at its end.
fn split_signature<'a>(
    body: &'a [u8],
    what: &'static str,
) -> Result<(&'a [u8], HybridSignature), Error> {
    let fields_len = body
        .len()
        .checked_sub(SIGNATURE)
        .ok_or(Error::Malformed(what))?;
    let (fields, signature) = body.split_at(fields_len);
    let (ed25519, ml_dsa) = signature.split_at(ED25519_SIGNATURE);
    let signature = HybridSignature {
        ed25519: <[u8; ED25519_SIGNATURE]>::try_from(ed25519)
            .expect("64 bytes")
            .into(),
        ml_dsa_65: <[u8; ML_DSA_SIGNATURE]>::try_from(ml_dsa)
            .expect("3,309 bytes")
            .into(),
    };
    Ok((fields, signature))
}

/// Reads the fields of a signed body in order, refusing a body that ends
/// early or runs on.
struct Reader<'a> {
    rest: &'a [u8],
    what: &'static str,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8], what: &'static str) -> Self {
        Reader { rest: bytes, what }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.rest.len() < n {
            return Err(Error::Malformed(self.what));
        }
        let (taken, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().expect("N bytes"))
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn lp_text(&mut self) -> Result<String, Error> {
        let len = usize::try_from(self.u32()?).map_err(|_| Error::Malformed(self.what))?;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::Malformed(self.what))
    }

    fn end(&self) -> Result<(), Error> {
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(Error::Malformed(self.what))
        }
    }
}
