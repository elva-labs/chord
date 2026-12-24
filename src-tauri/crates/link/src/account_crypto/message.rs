//! A message a phone leaves in the account for one of its computers: the
//! words sealed under the epoch key, and signed by the phone, since every
//! device of the account holds the epoch keys and the envelope alone does
//! not say who wrote it.

use std::fmt;

use rand_core::CryptoRng;
use sha2::{Digest, Sha256 as Hash};
use zeroize::Zeroizing;

use super::device::{unsigned, DeviceKeys};
use super::envelope::{
    open_message, open_part, open_refusal, seal_message_with, seal_part_with, seal_refusal_with,
    MessagePlace,
};
use super::hybrid::verify_hybrid;
use super::keyring::EpochKeys;
use super::rng;
use super::wire::{
    Bytes, DepositMessage, Id, Message, MessageContent, MessageContentVersion, MessageImage,
    RefusalContent, RefusalReason, Sha256, SigningPublicKey, TakeBackMessage, MESSAGE_BYTES,
    MESSAGE_CONTENT_VERSION, MESSAGE_ENVELOPE_BYTES, MESSAGE_IMAGES_VERSION, MESSAGE_PARTS,
    MESSAGE_PART_CONTENT_BYTES,
};
use super::Error;

/// An image of a message, as the person put it there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Image<'a> {
    /// Its media type, such as `image/png`.
    pub media_type: &'a str,
    pub bytes: &'a [u8],
}

/// Nothing of the image is printed.
impl fmt::Debug for Image<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image").finish_non_exhaustive()
    }
}

/// A message as it is deposited, with the envelopes its images are in. The
/// first is part 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub deposit: DepositMessage,
    pub parts: Vec<Vec<u8>>,
}

/// The SHA-256 of an envelope, by which a deposit names its parts.
pub fn digest(bytes: &[u8]) -> Sha256 {
    let digest: [u8; 32] = Hash::digest(bytes).into();
    Sha256::from(digest)
}

/// Seals and signs a message as the request that deposits it. The request
/// and the parts are kept and sent as they are until the message is there:
/// made again they have other bytes, which the account refuses under the
/// same id. `written` is in seconds. The version and the images of
/// `content` are set here, by `images`.
pub fn seal_message(
    keys: &EpochKeys,
    device: &DeviceKeys,
    place: &MessagePlace<'_>,
    written: u64,
    content: &MessageContent,
    images: &[Image<'_>],
) -> Result<Sealed, Error> {
    let os = &mut rng::os();
    let pieces = images.iter().flat_map(|image| pieces(image.bytes));
    // Before anything is sealed, since a message this large never is.
    if pieces.clone().count() > MESSAGE_PARTS {
        return Err(Error::Malformed("message length"));
    }
    let mut parts = Vec::new();
    for (piece, part) in pieces.zip(1..) {
        parts.push(seal_part_with(os, keys, place, part, piece)?);
    }
    let content = MessageContent {
        version: match images {
            [] => MESSAGE_CONTENT_VERSION,
            _ => MESSAGE_IMAGES_VERSION,
        },
        images: images.iter().map(described).collect::<Result<_, _>>()?,
        ..content.clone()
    };
    let json = serde_json::to_vec(&content).map_err(|_| Error::Malformed("message"))?;
    let sealed = seal_message_with(os, keys, place, &json)?;
    let whole = parts.iter().map(Vec::len).sum::<usize>() + sealed.len();
    if sealed.len() > MESSAGE_ENVELOPE_BYTES || whole as u64 > MESSAGE_BYTES {
        return Err(Error::Malformed("message length"));
    }
    let deposit = sign_deposit(os, device, place, written, sealed, &parts);
    Ok(Sealed { deposit, parts })
}

/// What each part of an image holds of it.
fn pieces(image: &[u8]) -> std::slice::Chunks<'_, u8> {
    image.chunks(MESSAGE_PART_CONTENT_BYTES)
}

fn described(image: &Image<'_>) -> Result<MessageImage, Error> {
    if image.bytes.is_empty() {
        return Err(Error::Malformed("image"));
    }
    Ok(MessageImage {
        media_type: image.media_type.into(),
        size: image.bytes.len() as u64,
        parts: u32::try_from(pieces(image.bytes).len()).map_err(|_| Error::Malformed("image"))?,
    })
}

fn sign_deposit(
    rng: &mut impl CryptoRng,
    device: &DeviceKeys,
    place: &MessagePlace<'_>,
    written: u64,
    sealed: Vec<u8>,
    parts: &[Vec<u8>],
) -> DepositMessage {
    let envelope = digest(&sealed);
    let mut deposit = DepositMessage {
        account_id: *place.account,
        id: *place.message,
        from: *place.from,
        to: *place.to,
        written,
        sealed: Bytes(sealed),
        parts: parts.iter().map(|part| digest(part)).collect(),
        part_sizes: parts.iter().map(|part| part.len() as u64).collect(),
        signature: unsigned(),
    };
    deposit.signature = device.sign_with(rng, &deposit.signing_bytes(&envelope));
    deposit
}

/// Signs the request that takes a message back.
pub fn sign_take_back(
    device: &DeviceKeys,
    place: &MessagePlace<'_>,
    written: u64,
) -> TakeBackMessage {
    sign_take_back_with(&mut rng::os(), device, place, written)
}

fn sign_take_back_with(
    rng: &mut impl CryptoRng,
    device: &DeviceKeys,
    place: &MessagePlace<'_>,
    written: u64,
) -> TakeBackMessage {
    let mut request = TakeBackMessage {
        account_id: *place.account,
        from: *place.from,
        to: *place.to,
        written,
        signature: unsigned(),
    };
    request.signature = device.sign_with(rng, &request.signing_bytes(place.message));
    request
}

/// Checks that the phone whose signing key is `phone` wrote `message` for
/// this account as it was listed. The certificate that names the key is the
/// caller's to check.
pub fn verify_message(
    account: &Id,
    phone: &SigningPublicKey,
    message: &Message,
) -> Result<(), Error> {
    let (Some(sealed), Some(signature)) = (&message.sealed, &message.signature) else {
        return Err(Error::Malformed("message"));
    };
    if message.parts.len() != message.part_sizes.len() {
        return Err(Error::Malformed("message parts"));
    }
    let signed = message.signing_bytes(account, &digest(sealed.as_slice()));
    verify_hybrid(phone, &signed, signature)
}

/// Opens the envelope of a message. One of a version this Chord does not
/// know is malformed.
pub fn open_content(
    keys: &EpochKeys,
    place: &MessagePlace<'_>,
    envelope: &[u8],
) -> Result<MessageContent, Error> {
    let json = open_message(keys, place, envelope)?;
    versioned(&json, MESSAGE_IMAGES_VERSION)?;
    serde_json::from_slice(&json).map_err(|_| Error::Malformed("message"))
}

/// Checks that the images `content` names can be in parts of `sizes` bytes,
/// all of them and no others.
pub fn check_parts(content: &MessageContent, sizes: &[u64]) -> Result<(), Error> {
    let mut left = sizes;
    for image in &content.images {
        let parts = usize::try_from(image.parts).unwrap_or(usize::MAX);
        let (own, rest) = left
            .split_at_checked(parts)
            .ok_or(Error::Malformed("message parts"))?;
        let holds = own
            .iter()
            .try_fold(0_u64, |sum, size| sum.checked_add(*size));
        if image.size == 0 || holds.is_none_or(|holds| image.size > holds) {
            return Err(Error::Malformed("message parts"));
        }
        left = rest;
    }
    match left {
        [] => Ok(()),
        _ => Err(Error::Malformed("message parts")),
    }
}

/// Opens the images `content` names from the envelopes of the message's
/// parts, all of them in their order.
pub fn open_images(
    keys: &EpochKeys,
    place: &MessagePlace<'_>,
    content: &MessageContent,
    parts: &[Vec<u8>],
) -> Result<Vec<Zeroizing<Vec<u8>>>, Error> {
    let sizes: Vec<u64> = parts.iter().map(|part| part.len() as u64).collect();
    check_parts(content, &sizes)?;
    let mut numbered = parts.iter().zip(1..);
    let mut images = Vec::new();
    for image in &content.images {
        let size = usize::try_from(image.size).map_err(|_| Error::Malformed("image"))?;
        // With room for all of it, so that no copy is left behind as it grows.
        let mut bytes = Zeroizing::new(Vec::with_capacity(size));
        for _ in 0..image.parts {
            let (part, number) = numbered.next().ok_or(Error::Malformed("message parts"))?;
            let piece = open_part(keys, place, number, part)?;
            if bytes.len() + piece.len() > size {
                return Err(Error::Malformed("image"));
            }
            bytes.extend_from_slice(&piece);
        }
        if bytes.len() != size {
            return Err(Error::Malformed("image"));
        }
        images.push(bytes);
    }
    Ok(images)
}

/// Checks that content says it is of a version up to `newest`.
fn versioned(json: &[u8], newest: u32) -> Result<(), Error> {
    let version: MessageContentVersion =
        serde_json::from_slice(json).map_err(|_| Error::Malformed("message"))?;
    if !(MESSAGE_CONTENT_VERSION..=newest).contains(&version.version) {
        return Err(Error::Malformed("message version"));
    }
    Ok(())
}

/// Why a computer refuses a message, as [`seal_reason`] seals it.
pub fn refusal(reason: RefusalReason, moved_to: Option<Id>) -> RefusalContent {
    RefusalContent {
        version: MESSAGE_CONTENT_VERSION,
        reason,
        moved_to,
    }
}

/// Seals why this computer refuses a message.
pub fn seal_reason(
    keys: &EpochKeys,
    account: &Id,
    message: &Id,
    computer: &Id,
    refusal: &RefusalContent,
) -> Result<Vec<u8>, Error> {
    seal_reason_with(&mut rng::os(), keys, account, message, computer, refusal)
}

fn seal_reason_with(
    rng: &mut impl CryptoRng,
    keys: &EpochKeys,
    account: &Id,
    message: &Id,
    computer: &Id,
    refusal: &RefusalContent,
) -> Result<Vec<u8>, Error> {
    let json = serde_json::to_vec(refusal).map_err(|_| Error::Malformed("refusal"))?;
    seal_refusal_with(rng, keys, account, message, computer, &json)
}

/// Opens why `computer` refused a message. Any device of the account can
/// have sealed it, so the machine it names is only where to look.
pub fn open_reason(
    keys: &EpochKeys,
    account: &Id,
    message: &Id,
    computer: &Id,
    envelope: &[u8],
) -> Result<RefusalContent, Error> {
    let json = open_refusal(keys, account, message, computer, envelope)?;
    versioned(&json, MESSAGE_CONTENT_VERSION)?;
    serde_json::from_slice(&json).map_err(|_| Error::Malformed("refusal"))
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
