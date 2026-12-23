//! The cryptography of Chord's optional account, as the account design sets
//! it out: the account key and what is derived from it, the keyring of epoch
//! keys, the envelope every piece of content travels in, device certificates,
//! a new account key, pairing a new machine or a phone, and the relay's
//! handshake and sealing.
//!
//! Nothing here does I/O. Every function takes bytes and the wire types of
//! `chord-account-wire` and returns them; the network, the keychain and the
//! window live elsewhere. Every random value comes from the operating
//! system's generator.
//!
//! Secret keys are zeroized when dropped, and their `Debug` prints only the
//! type's name. None of them implements `Display`.

pub mod device;
pub mod envelope;
pub mod key;
pub mod keyring;
pub mod message;
pub mod pairing;
pub mod phone_pairing;
pub mod relay;
pub mod removals;
pub mod rotation;

mod bytes;
mod derive;
pub mod hybrid;
mod rng;

pub use chord_account_wire as wire;
pub use derive::{AccountSecrets, AccountSigningKey, Kek, ProjectIdKey};

use std::fmt;

/// Why something could not be sealed, opened or verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// An envelope or a seal did not open: the key, the place it was opened
    /// for, or the bytes themselves are not the ones it was sealed with.
    Open,
    /// Bytes that do not have the shape their format needs.
    Malformed(&'static str),
    /// A signature that does not verify against the key it must.
    Signature,
    /// A keyring whose newest epoch is below one this machine has seen.
    Rollback { latest: u32, seen: u32 },
    /// Content sealed under an epoch the keyring does not hold.
    UnknownEpoch(u32),
    /// A key that does not derive the account signing public key expected.
    WrongAccountKey,
    /// A kind or record id outside the forms the design allows.
    Name(&'static str),
    /// A rotation statement that does not follow from the one before it.
    Chain(&'static str),
    /// A certificate, statement or seal that names another account.
    OtherAccount,
    /// A certificate for another device than the one it is listed as.
    OtherDevice,
    /// The newest key sealed to this machine is older than the chain's end:
    /// a later rotation left this machine out.
    Removed,
    /// A signed time further from this machine's clock than the relay
    /// allows.
    Clock,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Open => f.write_str("the envelope does not open"),
            Error::Malformed(what) => write!(f, "malformed {what}"),
            Error::Signature => f.write_str("the signature does not verify"),
            Error::Rollback { latest, seen } => write!(
                f,
                "the keyring's newest epoch is {latest}, below epoch {seen} already seen"
            ),
            Error::UnknownEpoch(epoch) => write!(f, "no key for epoch {epoch}"),
            Error::WrongAccountKey => f.write_str("the key does not belong to this account"),
            Error::Name(what) => write!(f, "not a valid {what}"),
            Error::Chain(why) => write!(f, "the rotation chain breaks: {why}"),
            Error::OtherAccount => f.write_str("it belongs to another account"),
            Error::OtherDevice => f.write_str("the certificate is for another device"),
            Error::Removed => f.write_str("this machine was left out of a later account key"),
            Error::Clock => f.write_str("the time it was signed at is too far from this clock"),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
#[path = "account_crypto/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "account_crypto/known_answer_tests.rs"]
mod known_answer_tests;
