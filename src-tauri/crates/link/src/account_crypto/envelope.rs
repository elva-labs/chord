//! The envelope every piece of content travels in:
//! `0x01 || epoch (u32) || nonce (24) || ciphertext and tag`, sealed with
//! XChaCha20-Poly1305 under a content key derived from the epoch key, with
//! associated data that names the place the content is stored.

use std::io::Read;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::CryptoRng;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::bytes::ByteString;
use super::derive::hkdf32;
use super::keyring::{EpochKey, EpochKeys};
use super::rng;
use super::wire::{is_valid_kind, is_valid_record_id, Id, REFUSAL_PADDED_BYTES};
use super::Error;

/// The envelope's version byte, which also opens its associated data.
pub const VERSION: u8 = 0x01;
const NONCE: usize = 24;
const TAG: usize = 16;
const HEADER: usize = 1 + 4 + NONCE;
/// A device label's padded size.
pub const LABEL_SIZE: usize = 64;
/// The zstd level transcript segments are compressed at.
pub const SEGMENT_ZSTD_LEVEL: i32 = 3;
/// The largest archive a segment holds once decompressed: 64 MiB.
pub const MAX_ARCHIVE: usize = 64 * 1024 * 1024;
/// The largest zstd window a segment may ask for, 2^26 bytes, which is
/// `MAX_ARCHIVE`.
const SEGMENT_WINDOW_LOG_MAX: u32 = 26;

/// The epoch an envelope says its content key comes from.
pub fn epoch_of(envelope: &[u8]) -> Result<u32, Error> {
    if envelope.len() < HEADER + TAG {
        return Err(Error::Malformed("envelope"));
    }
    if envelope[0] != VERSION {
        return Err(Error::Malformed("envelope version"));
    }
    Ok(u32::from_be_bytes(
        envelope[1..5].try_into().expect("four bytes"),
    ))
}

/// Seals under `key` with a fresh nonce. The associated data is the
/// version byte followed by `place`.
pub(crate) fn seal_with_key(
    rng: &mut impl CryptoRng,
    key: &[u8; 32],
    epoch: u32,
    place: &[u8],
    plaintext: &[u8],
) -> Vec<u8> {
    let nonce: [u8; NONCE] = rng::bytes(rng);
    let aad = ByteString::default().u8(VERSION).raw(place).finish();
    let ciphertext = XChaCha20Poly1305::new(&(*key).into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .expect("XChaCha20-Poly1305 seals any plaintext of this size");
    ByteString::default()
        .u8(VERSION)
        .u32(epoch)
        .raw(&nonce)
        .raw(&ciphertext)
        .finish()
}

/// Opens an envelope sealed under `key` for `place`.
pub(crate) fn open_with_key(
    key: &[u8; 32],
    place: &[u8],
    envelope: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    epoch_of(envelope)?;
    let nonce = XNonce::try_from(&envelope[5..HEADER]).expect("24 bytes");
    let aad = ByteString::default().u8(VERSION).raw(place).finish();
    XChaCha20Poly1305::new(&(*key).into())
        .decrypt(
            &nonce,
            Payload {
                msg: &envelope[HEADER..],
                aad: &aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Open)
}

/// What a content key is derived for, with the place it binds.
enum Content<'a> {
    Notification {
        event: &'a Id,
        host: &'a Id,
    },
    Message {
        message: &'a Id,
        from: &'a Id,
        to: &'a Id,
    },
    /// One sealed part of a message's images, by its number from 1.
    MessagePart {
        message: &'a Id,
        from: &'a Id,
        to: &'a Id,
        part: u32,
    },
    /// Why a computer refused a message.
    Refusal {
        message: &'a Id,
        computer: &'a Id,
    },
    Record {
        kind: &'a str,
        id: &'a str,
        version: u64,
        schema: u32,
    },
    /// A record's deletion, under the record's own content key.
    Tombstone {
        kind: &'a str,
        id: &'a str,
        version: u64,
        schema: u32,
    },
    Label {
        device: &'a Id,
    },
    Segment {
        session: &'a Id,
        seq: u32,
        base: bool,
    },
    Asset {
        asset: &'a Id,
    },
}

impl Content<'_> {
    fn info(&self) -> Vec<u8> {
        match self {
            Content::Record { kind, .. } | Content::Tombstone { kind, .. } => ByteString::default()
                .raw(b"chord record v1 ")
                .raw(kind.as_bytes()),
            Content::Notification { .. } => ByteString::default().raw(b"chord notification v1"),
            Content::Message { .. } => ByteString::default().raw(b"chord message v1"),
            Content::MessagePart { .. } => ByteString::default().raw(b"chord message part v1"),
            Content::Refusal { .. } => ByteString::default().raw(b"chord message refused v1"),
            Content::Label { .. } => ByteString::default().raw(b"chord device label v1"),
            Content::Segment { .. } => ByteString::default().raw(b"chord transcript v1"),
            Content::Asset { .. } => ByteString::default().raw(b"chord asset v1"),
        }
        .finish()
    }

    /// The associated data after the version byte.
    fn place(&self, account: &Id, epoch: u32) -> Vec<u8> {
        let account = account.as_bytes();
        match self {
            Content::Record {
                kind,
                id,
                version,
                schema,
            } => ByteString::default()
                .lp(b"chord record v1")
                .lp(account)
                .lp(kind.as_bytes())
                .lp(id.as_bytes())
                .u64(*version)
                .u32(epoch)
                .u32(*schema),
            Content::Tombstone {
                kind,
                id,
                version,
                schema,
            } => ByteString::default()
                .lp(b"chord tombstone v1")
                .lp(account)
                .lp(kind.as_bytes())
                .lp(id.as_bytes())
                .u64(*version)
                .u32(epoch)
                .u32(*schema),
            Content::Notification { event, host } => ByteString::default()
                .lp(b"chord notification v1")
                .lp(account)
                .lp(event.as_bytes())
                .lp(host.as_bytes())
                .u32(epoch),
            Content::Message { message, from, to } => ByteString::default()
                .lp(b"chord message v1")
                .lp(account)
                .lp(message.as_bytes())
                .lp(from.as_bytes())
                .lp(to.as_bytes())
                .u32(epoch),
            Content::MessagePart {
                message,
                from,
                to,
                part,
            } => ByteString::default()
                .lp(b"chord message part v1")
                .lp(account)
                .lp(message.as_bytes())
                .lp(from.as_bytes())
                .lp(to.as_bytes())
                .u32(*part)
                .u32(epoch),
            Content::Refusal { message, computer } => ByteString::default()
                .lp(b"chord message refused v1")
                .lp(account)
                .lp(message.as_bytes())
                .lp(computer.as_bytes())
                .u32(epoch),
            Content::Label { device } => ByteString::default()
                .lp(b"chord device label v1")
                .lp(account)
                .lp(device.as_bytes())
                .u32(epoch),
            Content::Segment { session, seq, base } => ByteString::default()
                .lp(b"chord transcript v1")
                .lp(account)
                .lp(session.as_bytes())
                .u32(*seq)
                .u32(epoch)
                .u8(u8::from(*base)),
            Content::Asset { asset } => ByteString::default()
                .lp(b"chord asset v1")
                .lp(account)
                .lp(asset.as_bytes())
                .u32(epoch),
        }
        .finish()
    }

    fn check_names(&self) -> Result<(), Error> {
        if let Content::Record { kind, id, .. } | Content::Tombstone { kind, id, .. } = self {
            if !is_valid_kind(kind) {
                return Err(Error::Name("kind"));
            }
            if !is_valid_record_id(id) {
                return Err(Error::Name("record id"));
            }
        }
        Ok(())
    }
}

pub(crate) fn content_key(epoch_key: &EpochKey, account: &Id, info: &[u8]) -> Zeroizing<[u8; 32]> {
    hkdf32(epoch_key.as_bytes(), account.as_bytes(), info)
}

fn seal_content(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    content: &Content<'_>,
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    content.check_names()?;
    let epoch_key = keys.latest();
    let key = content_key(epoch_key, account, &content.info());
    let place = content.place(account, epoch_key.epoch());
    Ok(seal_with_key(
        rng,
        &key,
        epoch_key.epoch(),
        &place,
        plaintext,
    ))
}

fn open_content(
    keys: &EpochKeys,
    account: &Id,
    content: &Content<'_>,
    envelope: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    content.check_names()?;
    let epoch = epoch_of(envelope)?;
    let epoch_key = keys.get(epoch).ok_or(Error::UnknownEpoch(epoch))?;
    let key = content_key(epoch_key, account, &content.info());
    open_with_key(&key, &content.place(account, epoch), envelope)
}

/// Where a record is stored, which its envelope is bound to.
#[derive(Debug, Clone, Copy)]
pub struct RecordPlace<'a> {
    pub account: &'a Id,
    pub kind: &'a str,
    pub id: &'a str,
    /// The version the server gives the record once written: the one it
    /// replaces plus one.
    pub version: u64,
    pub schema: u32,
}

impl<'a> RecordPlace<'a> {
    fn content(&self) -> Content<'a> {
        Content::Record {
            kind: self.kind,
            id: self.id,
            version: self.version,
            schema: self.schema,
        }
    }

    fn tombstone(&self) -> Content<'a> {
        Content::Tombstone {
            kind: self.kind,
            id: self.id,
            version: self.version,
            schema: self.schema,
        }
    }
}

/// Seals a record's JSON under the newest epoch, padded to its Padmé length.
pub fn seal_record(
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    json: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_record_with(&mut rng::os(), keys, place, json)
}

pub(crate) fn seal_record_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    json: &[u8],
) -> Result<Vec<u8>, Error> {
    let padded = pad_record(json);
    seal_content(rng, keys, place.account, &place.content(), &padded)
}

/// Opens a record's envelope and strips its padding.
pub fn open_record(
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    envelope: &[u8],
) -> Result<Vec<u8>, Error> {
    let padded = open_content(keys, place.account, &place.content(), envelope)?;
    unpad_record(&padded).map(<[u8]>::to_vec)
}

/// Seals a record's tombstone JSON under the newest epoch, with the
/// record's content key, bound to `place`: the deleted record's version
/// and the tombstone's schema. Padded as a record is.
pub fn seal_tombstone(
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    json: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_tombstone_with(&mut rng::os(), keys, place, json)
}

pub(crate) fn seal_tombstone_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    json: &[u8],
) -> Result<Vec<u8>, Error> {
    let padded = pad_record(json);
    seal_content(rng, keys, place.account, &place.tombstone(), &padded)
}

/// Opens a record's tombstone and strips its padding. A record's body
/// never opens as a tombstone, nor a tombstone as a body.
pub fn open_tombstone(
    keys: &EpochKeys,
    place: &RecordPlace<'_>,
    envelope: &[u8],
) -> Result<Vec<u8>, Error> {
    let padded = open_content(keys, place.account, &place.tombstone(), envelope)?;
    unpad_record(&padded).map(<[u8]>::to_vec)
}

/// The message an envelope is bound to: its id, the phone that wrote it and
/// the computer it is for.
#[derive(Debug, Clone, Copy)]
pub struct MessagePlace<'a> {
    pub account: &'a Id,
    pub message: &'a Id,
    pub from: &'a Id,
    pub to: &'a Id,
}

impl<'a> MessagePlace<'a> {
    fn content(&self) -> Content<'a> {
        Content::Message {
            message: self.message,
            from: self.from,
            to: self.to,
        }
    }

    fn part(&self, part: u32) -> Content<'a> {
        Content::MessagePart {
            message: self.message,
            from: self.from,
            to: self.to,
            part,
        }
    }
}

/// Seals a message's JSON under the newest epoch, padded as a record is.
pub(super) fn seal_message_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    place: &MessagePlace<'_>,
    json: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_content(
        rng,
        keys,
        place.account,
        &place.content(),
        &pad_record(json),
    )
}

/// Opens a message's envelope and strips its padding.
pub(super) fn open_message(
    keys: &EpochKeys,
    place: &MessagePlace<'_>,
    envelope: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let padded = open_content(keys, place.account, &place.content(), envelope)?;
    unpad_record(&padded).map(|json| Zeroizing::new(json.to_vec()))
}

/// Seals the piece of an image that is the message's part `part`, padded as
/// a record is.
pub(super) fn seal_part_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    place: &MessagePlace<'_>,
    part: u32,
    piece: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_content(
        rng,
        keys,
        place.account,
        &place.part(part),
        &pad_record(piece),
    )
}

/// Opens the message's part `part` and strips its padding.
pub(super) fn open_part(
    keys: &EpochKeys,
    place: &MessagePlace<'_>,
    part: u32,
    envelope: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let padded = open_content(keys, place.account, &place.part(part), envelope)?;
    unpad_record(&padded).map(|piece| Zeroizing::new(piece.to_vec()))
}

/// Seals the JSON of why `computer` refused `message`, padded to a fixed
/// size so that the length says nothing of the reason.
pub(super) fn seal_refusal_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    message: &Id,
    computer: &Id,
    json: &[u8],
) -> Result<Vec<u8>, Error> {
    if json.len() >= REFUSAL_PADDED_BYTES {
        return Err(Error::Malformed("refusal length"));
    }
    let mut padded = Zeroizing::new(json.to_vec());
    padded.push(0x80);
    padded.resize(REFUSAL_PADDED_BYTES, 0);
    let content = Content::Refusal { message, computer };
    seal_content(rng, keys, account, &content, &padded)
}

/// Opens why `computer` refused `message`.
pub(super) fn open_refusal(
    keys: &EpochKeys,
    account: &Id,
    message: &Id,
    computer: &Id,
    envelope: &[u8],
) -> Result<Vec<u8>, Error> {
    let content = Content::Refusal { message, computer };
    let padded = open_content(keys, account, &content, envelope)?;
    unpad_record(&padded).map(<[u8]>::to_vec)
}

/// Seals a device's name, padded to 64 bytes, under the newest epoch.
pub fn seal_label(keys: &EpochKeys, account: &Id, device: &Id, name: &str) -> Vec<u8> {
    seal_label_with(&mut rng::os(), keys, account, device, name)
}

pub(crate) fn seal_label_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    device: &Id,
    name: &str,
) -> Vec<u8> {
    seal_content(
        rng,
        keys,
        account,
        &Content::Label { device },
        &pad_label(name),
    )
    .expect("a label has no names to check")
}

pub fn open_label(
    keys: &EpochKeys,
    account: &Id,
    device: &Id,
    envelope: &[u8],
) -> Result<String, Error> {
    let padded = open_content(keys, account, &Content::Label { device }, envelope)?;
    unpad_label(&padded)
}

/// Where a transcript segment is stored.
#[derive(Debug, Clone, Copy)]
pub struct SegmentPlace<'a> {
    pub account: &'a Id,
    pub session: &'a Id,
    pub seq: u32,
    /// Whether the segment is part of a base.
    pub base: bool,
}

impl<'a> SegmentPlace<'a> {
    fn content(&self) -> Content<'a> {
        Content::Segment {
            session: self.session,
            seq: self.seq,
            base: self.base,
        }
    }
}

/// Compresses a segment's archive with zstd and seals it under the newest
/// epoch. An archive above `MAX_ARCHIVE` is refused, since no reader would
/// open it.
pub fn seal_segment(
    keys: &EpochKeys,
    place: &SegmentPlace<'_>,
    archive: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_segment_with(&mut rng::os(), keys, place, archive)
}

pub(crate) fn seal_segment_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    place: &SegmentPlace<'_>,
    archive: &[u8],
) -> Result<Vec<u8>, Error> {
    if archive.len() > MAX_ARCHIVE {
        return Err(Error::Malformed("segment too large"));
    }
    let compressed = Zeroizing::new(
        zstd::encode_all(archive, SEGMENT_ZSTD_LEVEL).expect("compressing from memory succeeds"),
    );
    seal_compressed_segment_with(rng, keys, place, &compressed)
}

/// Seals bytes that are already a zstd frame as a segment under the newest
/// epoch.
pub fn seal_compressed_segment(
    keys: &EpochKeys,
    place: &SegmentPlace<'_>,
    compressed: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_compressed_segment_with(&mut rng::os(), keys, place, compressed)
}

/// Seals bytes that are already a zstd frame as a segment.
pub(crate) fn seal_compressed_segment_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    place: &SegmentPlace<'_>,
    compressed: &[u8],
) -> Result<Vec<u8>, Error> {
    seal_content(rng, keys, place.account, &place.content(), compressed)
}

/// Opens a segment's envelope and decompresses its archive, refusing one
/// that decompresses past `MAX_ARCHIVE` or asks for a larger window.
pub fn open_segment(
    keys: &EpochKeys,
    place: &SegmentPlace<'_>,
    envelope: &[u8],
) -> Result<Vec<u8>, Error> {
    let compressed = open_content(keys, place.account, &place.content(), envelope)?;
    decompress_archive(&compressed)
}

fn decompress_archive(compressed: &[u8]) -> Result<Vec<u8>, Error> {
    let malformed = |_| Error::Malformed("segment compression");
    let mut decoder = zstd::stream::read::Decoder::new(compressed).map_err(malformed)?;
    decoder
        .window_log_max(SEGMENT_WINDOW_LOG_MAX)
        .map_err(malformed)?;
    let mut archive = Vec::new();
    decoder
        .take(MAX_ARCHIVE as u64 + 1)
        .read_to_end(&mut archive)
        .map_err(malformed)?;
    if archive.len() > MAX_ARCHIVE {
        return Err(Error::Malformed("segment too large"));
    }
    Ok(archive)
}

/// Seals an asset's bytes, unpadded, under the newest epoch.
pub fn seal_asset(keys: &EpochKeys, account: &Id, asset: &Id, bytes: &[u8]) -> Vec<u8> {
    seal_asset_with(&mut rng::os(), keys, account, asset, bytes)
}

pub(crate) fn seal_asset_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    asset: &Id,
    bytes: &[u8],
) -> Vec<u8> {
    seal_content(rng, keys, account, &Content::Asset { asset }, bytes)
        .expect("an asset has no names to check")
}

pub fn open_asset(
    keys: &EpochKeys,
    account: &Id,
    asset: &Id,
    envelope: &[u8],
) -> Result<Vec<u8>, Error> {
    open_content(keys, account, &Content::Asset { asset }, envelope).map(|b| b.to_vec())
}

/// The SHA-256 of a segment as uploaded: over its whole envelope.
pub fn segment_sha256(envelope: &[u8]) -> [u8; 32] {
    Sha256::digest(envelope).into()
}

/// The transcript head over the segments from the first of the newest
/// complete base to the last, each given as its number and its SHA-256.
pub fn transcript_head(
    session: &Id,
    segments: impl IntoIterator<Item = (u32, [u8; 32])>,
) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(
        ByteString::default()
            .lp(b"chord transcript head v1")
            .lp(session.as_bytes())
            .finish(),
    );
    for (seq, sha256) in segments {
        hash.update(seq.to_be_bytes());
        hash.update(sha256);
    }
    hash.finalize().into()
}

/// The head [`transcript_head`] answers for each leading run of
/// `segments`: the first answer is over the first segment, the last over
/// all of them.
pub fn transcript_heads(
    session: &Id,
    segments: impl IntoIterator<Item = (u32, [u8; 32])>,
) -> Vec<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(
        ByteString::default()
            .lp(b"chord transcript head v1")
            .lp(session.as_bytes())
            .finish(),
    );
    segments
        .into_iter()
        .map(|(seq, sha256)| {
            hash.update(seq.to_be_bytes());
            hash.update(sha256);
            hash.clone().finalize().into()
        })
        .collect()
}

/// The Padmé length of `len` (Nikitin et al., 2019).
pub fn padme(len: usize) -> usize {
    if len < 2 {
        return len;
    }
    let bits = |n: usize| (usize::BITS - n.leading_zeros()) as usize;
    let e = bits(len) - 1;
    let s = bits(e);
    let mask = (1usize << (e - s)) - 1;
    (len + mask) & !mask
}

/// The length of a record's envelope around a plaintext of `len` bytes.
pub fn sealed_record_len(len: usize) -> usize {
    HEADER + padme(len + 1) + TAG
}

/// The plaintext followed by `0x80` and zeros up to the Padmé length of the
/// two together.
pub(crate) fn pad_record(plaintext: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut padded = Zeroizing::new(Vec::with_capacity(padme(plaintext.len() + 1)));
    padded.extend_from_slice(plaintext);
    padded.push(0x80);
    padded.resize(padme(plaintext.len() + 1), 0);
    padded
}

/// Strips the trailing zeros and the `0x80` before them.
pub(crate) fn unpad_record(padded: &[u8]) -> Result<&[u8], Error> {
    let end = padded
        .iter()
        .rposition(|&b| b != 0)
        .ok_or(Error::Malformed("record padding"))?;
    if padded[end] != 0x80 {
        return Err(Error::Malformed("record padding"));
    }
    Ok(&padded[..end])
}

/// The name cut at a character boundary to at most 63 bytes, `0x80`, and
/// zeros up to 64.
pub(crate) fn pad_label(name: &str) -> Zeroizing<Vec<u8>> {
    let mut cut = name.len().min(LABEL_SIZE - 1);
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut padded = Zeroizing::new(Vec::with_capacity(LABEL_SIZE));
    padded.extend_from_slice(&name.as_bytes()[..cut]);
    padded.push(0x80);
    padded.resize(LABEL_SIZE, 0);
    padded
}

/// Reads a label back, refusing one that is not 64 bytes of UTF-8,
/// `0x80` and zeros.
pub(crate) fn unpad_label(padded: &[u8]) -> Result<String, Error> {
    if padded.len() != LABEL_SIZE {
        return Err(Error::Malformed("label padding"));
    }
    let name = unpad_record(padded).map_err(|_| Error::Malformed("label padding"))?;
    std::str::from_utf8(name)
        .map(str::to_owned)
        .map_err(|_| Error::Malformed("label text"))
}

use super::wire::{NotificationContent, NOTIFICATION_PADDED_BYTES};

/// A fixed-size envelope bound to the creating device and opaque event id.
pub fn seal_notification(
    keys: &EpochKeys,
    account: &Id,
    event: &Id,
    body: &NotificationContent,
) -> Result<Vec<u8>, Error> {
    seal_notification_with(&mut rng::os(), keys, account, event, body)
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedNotification {
    #[serde(flatten)]
    pub body: NotificationContent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presentation: Option<serde_json::Value>,
}
pub fn seal_named(
    keys: &EpochKeys,
    account: &Id,
    event: &Id,
    body: &NamedNotification,
) -> Result<Vec<u8>, Error> {
    seal_named_with(&mut rng::os(), keys, account, event, body)
}
fn seal_notification_with(
    random: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    event: &Id,
    body: &NotificationContent,
) -> Result<Vec<u8>, Error> {
    seal_named_with(
        random,
        keys,
        account,
        event,
        &NamedNotification {
            body: body.clone(),
            project_name: None,
            harness: None,
            presentation: None,
        },
    )
}
fn seal_named_with(
    random: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    event: &Id,
    body: &NamedNotification,
) -> Result<Vec<u8>, Error> {
    let mut bytes =
        Zeroizing::new(serde_json::to_vec(body).map_err(|_| Error::Malformed("notification"))?);
    if bytes.len() >= NOTIFICATION_PADDED_BYTES {
        return Err(Error::Malformed("notification length"));
    }
    bytes.push(0x80);
    bytes.resize(NOTIFICATION_PADDED_BYTES, 0);
    seal_content(
        random,
        keys,
        account,
        &Content::Notification {
            event,
            host: &body.body.host,
        },
        &bytes,
    )
}

#[test]
fn notification_matches_wire_vector() {
    use super::keyring::EpochKey;
    let v: serde_json::Value =
        serde_json::from_str(include_str!("notification-vector.json")).unwrap();
    let bytes = |field: &str| hex::decode(v[field].as_str().unwrap()).unwrap();
    let keys = EpochKeys::from_keys(vec![
        EpochKey::from_bytes(1, &mut [1; 32]),
        EpochKey::from_bytes(2, &mut [0x22; 32]),
    ])
    .unwrap();
    let body = serde_json::from_slice(&bytes("content")).unwrap();
    let sealed = seal_notification_with(
        &mut rng::Fixed::new(&bytes("nonce")),
        &keys,
        &Id::from([0xa0; 16]),
        &Id::from([0xe7; 16]),
        &body,
    )
    .unwrap();
    assert_eq!(sealed, bytes("envelope"));
}

/// Opens a queued host envelope for sealing under a newer epoch.
pub fn open_notification(
    keys: &EpochKeys,
    account: &Id,
    event: &Id,
    host: &Id,
    sealed: &[u8],
) -> Result<NotificationContent, Error> {
    Ok(open_named(keys, account, event, host, sealed)?.body)
}
pub fn open_named(
    keys: &EpochKeys,
    account: &Id,
    event: &Id,
    host: &Id,
    sealed: &[u8],
) -> Result<NamedNotification, Error> {
    let bytes = open_content(
        keys,
        account,
        &Content::Notification { event, host },
        sealed,
    )?;
    let end = bytes.iter().rposition(|b| *b != 0).ok_or(Error::Open)?;
    if bytes.len() != NOTIFICATION_PADDED_BYTES || bytes[end] != 0x80 {
        return Err(Error::Open);
    }
    serde_json::from_slice(&bytes[..end]).map_err(|_| Error::Open)
}
