//! Pairing a phone with the account through a desktop that is in it, as
//! the account design's "A phone" sets it out. The messages themselves are
//! [`crate::account_crypto::phone_pairing`]; this is their order, the
//! calls that carry them, and what each side keeps.
//!
//! # The desktop
//!
//! [`desktop::open`] draws a code, commits and opens the pairing, and hands
//! back a [`desktop::DesktopPairing`] that holds it in memory. The caller
//! polls it every two seconds with [`desktop::DesktopPairing::poll`]. The
//! first join it reads is the one it takes, ever: it opens it, seals the
//! reveal and posts it, and from then on shows the phone's name and
//! platform. [`desktop::DesktopPairing::add`] signs the phone's
//! certificate and posts the answer only for matching digits.
//! [`desktop::DesktopPairing::not_me`] cancels, and after Add removes the
//! phone if it finished. The reveal and the answer are made once each, and
//! a call whose reply was lost sends the same bytes again.
//!
//! # The phone
//!
//! [`phone::read_code`] reads a scanned link or a typed code.
//! [`phone::look_up`] takes it, reads the offer once and makes the join
//! once; [`phone::Joining::join`] sends that join, the same bytes on every
//! try. [`phone::Joining::poll`] then waits for the reveal, which gives the
//! digits, and for the answer, which it checks, keeps in the store and
//! finishes. A finish whose reply was lost, or one cut short by a restart,
//! is called again by [`phone::resume`]. A finish that finds no pairing is
//! [`Error::FinishUnsettled`], which [`phone::settle_by_ticket`] settles by
//! asking for a device ticket.
//!
//! Before Add both sides hold the pairing in memory only, and quitting
//! either ends it. Nothing here starts a loop or a timer, and neither side
//! reads its own clock to judge the pairing: its times are the API's.

pub mod desktop;
pub mod keys;
pub mod phone;

use std::fmt;

use crate::account_api;
use crate::account_crypto::phone_pairing;
use crate::account_devices;
use crate::account_store as store;

/// Why a phone pairing did not go on. The variants from [`Error::BadCode`]
/// on are the answers a person can act on. None of it holds a key, a
/// secret or a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Api(account_api::Error),
    Store(store::Error),
    Devices(account_devices::Error),
    /// A message that did not open or check: the server, or something in
    /// its place, changed it. The pairing is over.
    Message(phone_pairing::Error),
    /// The desktop does not hold the account's keys, or is not registered.
    KeysNotHeld,
    /// The call does not fit the pairing's stage, such as Add before a
    /// phone has joined.
    NotNow,
    WrongDigits,
    /// The pairing named a join other than the one this desktop took.
    OtherJoin,
    /// The account, this desktop's device or the account's key changed
    /// since the reveal, so the pairing was ended.
    Changed,
    /// The phone already holds a device of an account.
    AlreadyPaired,
    /// The pairing cannot replace what the paused phone holds.
    KeyRefused,
    OtherAccount,
    AccountRestarted,
    /// Typed text that is not a code.
    BadCode,
    /// The code is unknown or has expired.
    UnknownCode,
    /// Another phone joined with this code first.
    AlreadyJoined,
    /// A link for another account service than the one this Chord is built
    /// for.
    OtherIssuer,
    /// The computer's commitment did not open, or the scanned one is not
    /// the one the API holds.
    CommitmentMismatch,
    /// The pairing was cancelled on the computer.
    Cancelled,
    /// The pairing ran out of time.
    Expired,
    /// The account has as many devices as it may.
    DeviceLimit,
    /// The account service needs a later Chord.
    TooOld {
        min_version: Option<String>,
    },
    /// The account refused the finish, as it does when the account's keys
    /// or the computer that added the phone changed meanwhile. The phone
    /// starts again with a new code.
    Refused,
    /// The finish found no pairing: an earlier call may have finished it
    /// with its reply lost. Asking for a device ticket tells whether this
    /// phone is a device; [`phone::settle`] then keeps or drops what it
    /// saved.
    FinishUnsettled,
    /// Asking for a device ticket to settle a finish failed other than by
    /// the API saying the device is not there, so the finish is still
    /// unsettled. A phone that had already finished and was removed gets
    /// this too, as the issuer signed it out instead.
    Ticket(crate::account_signin::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Devices(error) => error.fmt(f),
            Error::Message(error) => error.fmt(f),
            Error::KeysNotHeld => f.write_str("this computer does not hold the account's keys"),
            Error::WrongDigits => f.write_str("the digits did not match"),
            Error::NotNow => f.write_str("the pairing is not at that step"),
            Error::OtherJoin => f.write_str("the account showed another phone than the one shown"),
            Error::Changed => {
                f.write_str("this computer's account or key changed during the pairing")
            }
            Error::KeyRefused | Error::OtherAccount | Error::AccountRestarted => f.write_str(
                "This phone can't be added with what it still keeps. Reset it, then add it again.",
            ),
            Error::AlreadyPaired => f.write_str("this phone is already in an account"),
            Error::BadCode => f.write_str("a code is 8 letters and digits"),
            Error::UnknownCode => f.write_str("the code is unknown or has expired"),
            Error::AlreadyJoined => f.write_str("another phone already used this code"),
            Error::OtherIssuer => f.write_str("the code is for another account service"),
            Error::CommitmentMismatch => {
                f.write_str("the computer's answer does not match the code")
            }
            Error::Cancelled => f.write_str("the pairing was cancelled on the computer"),
            Error::Expired => f.write_str("the pairing ran out of time"),
            Error::DeviceLimit => f.write_str("the account has as many devices as it may"),
            Error::TooOld {
                min_version: Some(version),
            } => write!(f, "the account needs Chord {version} or later"),
            Error::TooOld { min_version: None } => f.write_str("the account needs a later Chord"),
            Error::Refused => f.write_str("the account refused the pairing; start again"),
            Error::FinishUnsettled => f.write_str("whether the pairing finished is not known yet"),
            Error::Ticket(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        match error {
            account_api::Error::UpgradeRequired { min_version } => Error::TooOld { min_version },
            account_api::Error::QuotaExceeded => Error::DeviceLimit,
            other => Error::Api(other),
        }
    }
}

impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        Error::Store(error)
    }
}

impl From<phone_pairing::Error> for Error {
    fn from(error: phone_pairing::Error) -> Self {
        match error {
            phone_pairing::Error::Commitment => Error::CommitmentMismatch,
            other => Error::Message(other),
        }
    }
}

impl From<account_devices::Error> for Error {
    fn from(error: account_devices::Error) -> Self {
        match error {
            account_devices::Error::Api(error) => error.into(),
            account_devices::Error::Store(error) => Error::Store(error),
            other => Error::Devices(other),
        }
    }
}

/// Whether a failed call may have reached the API: no reply, or a server
/// failure. Such a call is made again with the same bytes.
fn unanswered(error: &account_api::Error) -> bool {
    matches!(
        error,
        account_api::Error::Unreachable(_) | account_api::Error::Server(_)
    )
}

#[cfg(test)]
pub(crate) mod tests;
