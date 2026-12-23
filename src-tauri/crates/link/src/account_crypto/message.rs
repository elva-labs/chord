//! A message a phone leaves in the account for one of its computers: the
//! words sealed under the epoch key, and signed by the phone, since every
//! device of the account holds the epoch keys and the envelope alone does
//! not say who wrote it.

use rand_core::CryptoRng;
use sha2::{Digest, Sha256 as Hash};

use super::device::{unsigned, DeviceKeys};
use super::envelope::{
    open_message, open_refusal, seal_message_with, seal_refusal_with, MessagePlace,
};
use super::hybrid::verify_hybrid;
use super::keyring::EpochKeys;
use super::rng;
use super::wire::{
    Bytes, DepositMessage, Id, Message, MessageContent, MessageContentVersion, RefusalContent,
    RefusalReason, Sha256, SigningPublicKey, TakeBackMessage, MESSAGE_CONTENT_VERSION,
    MESSAGE_ENVELOPE_BYTES,
};
use super::Error;

fn digest(bytes: &[u8]) -> Sha256 {
    let digest: [u8; 32] = Hash::digest(bytes).into();
    Sha256::from(digest)
}

/// Seals and signs a message as the request that deposits it. The request
/// is kept and sent as it is until it is answered: made again it has other
/// bytes, which the account refuses under the same id. `written` is in
/// seconds.
pub fn seal_message(
    keys: &EpochKeys,
    device: &DeviceKeys,
    place: &MessagePlace<'_>,
    written: u64,
    content: &MessageContent,
) -> Result<DepositMessage, Error> {
    let json = serde_json::to_vec(content).map_err(|_| Error::Malformed("message"))?;
    let os = &mut rng::os();
    let sealed = seal_message_with(os, keys, place, &json)?;
    if sealed.len() > MESSAGE_ENVELOPE_BYTES {
        return Err(Error::Malformed("message length"));
    }
    Ok(sign_deposit(os, device, place, written, sealed))
}

fn sign_deposit(
    rng: &mut impl CryptoRng,
    device: &DeviceKeys,
    place: &MessagePlace<'_>,
    written: u64,
    sealed: Vec<u8>,
) -> DepositMessage {
    let envelope = digest(&sealed);
    let mut deposit = DepositMessage {
        account_id: *place.account,
        id: *place.message,
        from: *place.from,
        to: *place.to,
        written,
        sealed: Bytes(sealed),
        parts: Vec::new(),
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
    versioned(&json)?;
    serde_json::from_slice(&json).map_err(|_| Error::Malformed("message"))
}

fn versioned(json: &[u8]) -> Result<(), Error> {
    let version: MessageContentVersion =
        serde_json::from_slice(json).map_err(|_| Error::Malformed("message"))?;
    if version.version != MESSAGE_CONTENT_VERSION {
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
    versioned(&json)?;
    serde_json::from_slice(&json).map_err(|_| Error::Malformed("refusal"))
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
