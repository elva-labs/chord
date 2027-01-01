//! The next machine: one that signs in to an account with keys and holds
//! none of them, which is what [`crate::account_keys::Keys::NotHeld`] says.
//! It gets the account key in one of two ways: the user types it, see
//! [`join_with_key`], or another machine approves it through a pairing, see
//! [`start_pairing`] and [`poll_pairing`]. The other side of a pairing, a
//! machine that holds the key approving it, is [`approve`].
//!
//! # Taking a key
//!
//! However the key arrives, it is kept only once it derives the ASPK of the
//! account's keys as the caller read them, and only while that ASPK is one
//! this machine may trust. Explicit setup can establish a later epoch
//! when the new keyring preserves every epoch key already held. Any
//! other ASPK is [`Error::Reset`]: the account was reset on another machine
//! or the server is lying, and the user is asked before anything is kept;
//! see [`crate::account_keys::retire`]. The key, the chain end and the
//! epoch keys it opens are saved together under the store's lock, judged
//! against the record as it is then, with no network call in between.
//!
//! No key is taken in while the record holds pending keys, the keys this
//! machine made and may have sent as the first machine or after a reset:
//! that is [`Error::KeysPending`]. Only settling them against the
//! account's keys drops them, so keys the account holds always have their
//! account key on some machine. It mirrors a reset, which is refused while
//! this machine holds or is making a key.
//!
//! After the key is kept, this machine registers under the `did` of its
//! tokens through [`crate::account_devices::register_again`], which can be
//! called again after a registration whose answer was lost.
//!
//! # Pairing, the joining side
//!
//! [`start_pairing`] draws the code, starts SPAKE2 as side A and posts the
//! pairing, and hands back a [`Joining`] that holds the code to show and the
//! SPAKE2 state. The caller calls [`poll_pairing`] with it, every three
//! seconds as the design has it, until it reports an end. When the pairing
//! is answered, that call finishes SPAKE2, opens the seal, checks the key
//! against the ASPK, keeps it, registers, and tells the server `joined`; or
//! tells it `mismatch`. Each call is told the time, which judges the
//! pairing's ten minutes from when it started here.
//!
//! Every pairing started here counts until it ends `joined`, and three in
//! an hour stop the next; see [`crate::account_store::pairings`] and
//! [`pairing_blocked_until`]. The count is noted and saved under the
//! store's lock before the pairing is posted.
//!
//! The SPAKE2 state lives only in the [`Joining`], in memory, and a restart
//! ends the pairing: the user is shown a new code. The `spake2` crate gives
//! no way to save its state, and keeping the code and the generator's draws
//! in the keychain instead would put a secret at rest that guards a guess
//! at the account key, for a pairing that lives ten minutes. The pairing
//! left behind expires on the server, and counts. A pairing whose seal
//! opened is marked so with the key it gave, in one save; after a restart
//! [`finish_opened`] registers and tells the server `joined`.
//!
//! Nothing here starts a loop or a timer.

pub mod approve;

use std::fmt;

use zeroize::Zeroizing;

use crate::account_api::{self, CHORD_VERSION};
use crate::account_crypto::key::{AccountKey, KeyTextError};
use crate::account_crypto::keyring;
use crate::account_crypto::pairing::{new_pairing_id, Joiner, PairingCode, PairingIds};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{
    AccountKeys, AnswerPairing, Bytes, FinishPairing, Id, PairingOutcome, PairingState, Platform,
    StartPairing,
};
use crate::account_crypto::{self as crypto};
use crate::account_devices;
use crate::account_keys::Keys;
use crate::account_signin::Client;
use crate::account_store::{self as store, Account, AccountStore, Change};

/// Why joining did not go through. None of it holds a key, a code or a
/// name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Api(account_api::Error),
    Store(store::Error),
    /// The account's keys did not open under a key that derives their
    /// ASPK: a keyring the server made up or damaged.
    Crypto(crypto::Error),
    /// Registering this machine failed for a reason that is not the API's,
    /// the store's or the keys'.
    Devices(account_devices::Error),
    /// Typed text that is not an account key: not shaped like one, or, for
    /// [`KeyTextError::Checksum`], with a mistyped character. Nothing was
    /// sent and nothing kept.
    Malformed(KeyTextError),
    /// A well-formed account key that is not this account's. Nothing was
    /// kept.
    WrongKey,
    OlderKey,
    /// The account's ASPK does not follow from the one this machine
    /// trusts. Nothing was kept.
    Reset,
    /// This machine has made keys for the account, as the first machine
    /// or after a reset, and has not yet seen whether the account holds
    /// them. No key is taken in while they are pending; asking for the
    /// account's keys again settles them. Nothing was kept.
    KeysPending,
    /// The pairing has ended; a new one has a new code.
    PairingOver,
    /// Three pairings started here in the last hour did not join. Until
    /// this time, in seconds since the Unix epoch, only typing the account
    /// key is offered.
    TooManyPairings {
        until: u64,
    },
    /// A pairing code that is not six digits.
    BadCode,
    /// The pairing was started by a device this machine removed.
    Removed,
    /// This machine did not answer that pairing, or has seen it end.
    NotApproved,
    /// The pairing names as its joining device this machine, or a device
    /// listed with a certificate that verifies. A joining device has none
    /// until it opens the seal, so the server is not telling the truth.
    /// Nothing was sent and nothing remembered.
    KnownJoiner,
    /// This machine answered that pairing before, and answers a pairing
    /// once.
    AlreadyAnswered,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Crypto(error) => write!(f, "the account's keys do not open: {error}"),
            Error::Devices(error) => error.fmt(f),
            Error::Malformed(error) => error.fmt(f),
            Error::OlderKey => {
                f.write_str("This is an older account key. Use the newest account key.")
            }
            Error::WrongKey => f.write_str("that is not this account's key"),
            Error::Reset => f.write_str(
                "the account's keys are not the ones this machine trusts: \
                 it may have been reset on another machine",
            ),
            Error::KeysPending => f.write_str("this machine is setting up the account's keys"),
            Error::PairingOver => f.write_str("the pairing is over"),
            Error::BadCode => f.write_str("a pairing code is six digits"),
            Error::Removed => f.write_str("that machine was removed from the account"),
            Error::NotApproved => f.write_str("this machine did not approve that pairing"),
            Error::KnownJoiner => {
                f.write_str("that pairing names a machine already in the account")
            }
            Error::AlreadyAnswered => f.write_str("this machine already answered that pairing"),
            Error::TooManyPairings { .. } => {
                f.write_str("too many pairings did not go through; type the account key instead")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        Error::Api(error)
    }
}

impl From<store::Error> for Error {
    fn from(error: store::Error) -> Self {
        Error::Store(error)
    }
}

impl From<crypto::Error> for Error {
    fn from(error: crypto::Error) -> Self {
        Error::Crypto(error)
    }
}

impl From<account_devices::Error> for Error {
    fn from(error: account_devices::Error) -> Self {
        match error {
            account_devices::Error::Api(error) => Error::Api(error),
            account_devices::Error::Store(error) => Error::Store(error),
            account_devices::Error::Crypto(error) => Error::Crypto(error),
            other => Error::Devices(other),
        }
    }
}

/// Joins with the account key the user typed: checks it against `keys`,
/// the account's keys as [`Keys::NotHeld`] carried them, keeps it, and
/// registers this machine. A key that checks is kept even when the
/// registration then fails, and calling again, or
/// [`account_devices::register_again`], finishes it.
pub fn join_with_key(
    client: &Client,
    typed: &str,
    keys: &AccountKeys,
    name: &str,
    platform: Platform,
) -> Result<(), Error> {
    let key = AccountKey::parse(typed).map_err(Error::Malformed)?;
    let (record, _, _) = client.account_snapshot()?;
    take_key(client.store(), record.id(), key, keys, |_| {})?;
    register(client, name, platform)
}

/// Registers this machine with the key the record holds.
fn register(client: &Client, name: &str, platform: Platform) -> Result<(), Error> {
    account_devices::register_again(client, &Keys::Held, name, platform)?;
    Ok(())
}

/// How long a pairing lives after it starts, in seconds.
pub const PAIRING_LIFETIME: u64 = 600;

/// A pairing this machine started, between showing the code and the end.
/// It holds the code and the SPAKE2 state, and dropping it ends the
/// pairing. Its `Debug` shows neither.
pub struct Joining {
    ids: PairingIds,
    keys: AccountKeys,
    code: PairingCode,
    started: u64,
    stage: Stage,
}

enum Stage {
    /// Posted, and waiting for an answer.
    Waiting(Box<Joiner>),
    /// The seal opened. The key is here until the record holds it; then
    /// registering and telling the server `joined` are left.
    Opened(Option<AccountKey>),
    Over,
}

impl Joining {
    /// The code to show, as two groups of three digits.
    pub fn code(&self) -> Zeroizing<String> {
        self.code.display()
    }

    pub fn pairing(&self) -> &Id {
        &self.ids.pairing
    }

    /// When the pairing runs out, by the clock that started it.
    pub fn expires(&self) -> u64 {
        self.started.saturating_add(PAIRING_LIFETIME)
    }

    /// Whether the seal opened, so that the code was taken and only
    /// registering is left.
    pub fn opened(&self) -> bool {
        matches!(self.stage, Stage::Opened(_))
    }
}

impl fmt::Debug for Joining {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Joining")
            .field("ids", &self.ids)
            .field("started", &self.started)
            .finish_non_exhaustive()
    }
}

/// Where a pairing this machine started stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Not answered yet.
    Waiting,
    /// This machine holds the account key and is registered.
    Joined,
    /// The code did not match, or the answer did not come from a machine
    /// that knew it. The pairing is over.
    Mismatch,
    /// Another machine declined it. Which one is not known. The decline
    /// marks this device removed, so its tokens have been dropped and it
    /// signs in again before anything else.
    Declined,
    /// Its ten minutes passed.
    Expired,
}

/// Starts a pairing to join with: draws the code, starts SPAKE2 as side A
/// and posts the pairing. `keys` are the account's keys as
/// [`Keys::NotHeld`] carried them, which the key that comes back must
/// derive; `now` is the time in seconds since the Unix epoch.
pub fn start_pairing(
    client: &Client,
    keys: &AccountKeys,
    platform: Platform,
    now: u64,
) -> Result<Joining, Error> {
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    trusted_end(&record, keys)?;
    let ids = PairingIds {
        account,
        pairing: new_pairing_id(),
        joiner: this,
    };
    client.store().update_waiting(&account, |record| {
        let notes = record.started_pairings_mut();
        if let Some(until) = notes.blocked_until(now) {
            return Err(Error::TooManyPairings { until });
        }
        notes.start(ids.pairing, now);
        Ok(Change::Save(()))
    })?;
    let (joiner, code, start) = match record.device_keys() {
        Some(device)
            if record.device() == Some(&this)
                && record
                    .trusted()
                    .is_some_and(|end| end.epoch < keys.keyring.latest) =>
        {
            Joiner::recover(ids, device)
        }
        _ => Joiner::start(ids),
    };
    let started = api.start_pairing(&StartPairing {
        pairing_id: ids.pairing,
        msg_a: Bytes::from(start.msg_a),
        xwing: start.xwing,
        platform,
        chord_version: CHORD_VERSION.to_string(),
    });
    let pairing = match started {
        Ok(pairing) => pairing,
        // A start that may have reached the server counts. A refusal means
        // it never started. An answer that could not be read may follow one
        // the server took, but the SPAKE2 state goes with this call, so no
        // answer to that pairing can be taken, and it is not counted either.
        Err(
            error @ (account_api::Error::Unreachable(_)
            | account_api::Error::Server(_)
            | account_api::Error::Status(_)),
        ) => return Err(error.into()),
        Err(error) => {
            forget_started(client.store(), &account, &ids.pairing)?;
            return Err(error.into());
        }
    };
    if pairing.id != ids.pairing || pairing.joiner_device_id != this {
        return Err(account_api::Error::Invalid("a pairing other than the one started").into());
    }
    Ok(Joining {
        ids,
        keys: keys.clone(),
        code,
        started: now,
        stage: Stage::Waiting(Box::new(joiner)),
    })
}

/// Reads the pairing once and goes on from what it says. Called again
/// after an error, it picks up where that call stopped; once it has
/// reported an end other than [`Status::Waiting`], it answers
/// [`Error::PairingOver`].
pub fn poll_pairing(
    client: &Client,
    joining: &mut Joining,
    name: &str,
    platform: Platform,
    now: u64,
) -> Result<Status, Error> {
    match &joining.stage {
        Stage::Over => return Err(Error::PairingOver),
        Stage::Opened(_) => return finish_joined(client, joining, name, platform),
        Stage::Waiting(_) => {}
    }
    if now >= joining.expires() {
        joining.stage = Stage::Over;
        return Ok(Status::Expired);
    }
    let (record, api, this) = client.account_snapshot()?;
    if this != joining.ids.joiner || *record.id() != joining.ids.account {
        return Err(account_api::Error::SessionChanged.into());
    }
    let pairing = match api.pairing(&joining.ids.pairing) {
        Ok(pairing) => pairing,
        // A decline marks the joining device removed, so the pairing's
        // state cannot be read after it.
        Err(account_api::Error::DeviceRemoved) => {
            joining.stage = Stage::Over;
            return Ok(Status::Declined);
        }
        Err(error) => return Err(error.into()),
    };
    if pairing.id != joining.ids.pairing || pairing.joiner_device_id != joining.ids.joiner {
        return Err(account_api::Error::Invalid("a pairing other than this machine's").into());
    }
    let ended = match pairing.state {
        PairingState::Pending | PairingState::Unknown => return Ok(Status::Waiting),
        PairingState::Answered => None,
        PairingState::Declined => Some(Status::Declined),
        PairingState::Expired => Some(Status::Expired),
        // Ended without this machine saying so.
        PairingState::Joined | PairingState::Mismatch => Some(Status::Mismatch),
    };
    let Stage::Waiting(joiner) = std::mem::replace(&mut joining.stage, Stage::Over) else {
        unreachable!("the stage was waiting");
    };
    if let Some(ended) = ended {
        return Ok(ended);
    }
    let opened = match (
        pairing.approver_device_id,
        pairing.msg_b,
        pairing.enc,
        pairing.sealed,
    ) {
        (Some(approver), Some(msg_b), Some(enc), Some(sealed)) => joiner
            .finish(
                &joining.keys.aspk,
                &approver,
                &AnswerPairing { msg_b, enc, sealed },
            )
            .ok(),
        _ => None,
    };
    let Some((key, _)) = opened else {
        // The pairing is over here whether or not the server hears of it;
        // unheard, it expires there.
        let mismatch = FinishPairing {
            outcome: PairingOutcome::Mismatch,
        };
        let _ = api.finish_pairing(&joining.ids.pairing, &mismatch);
        return Ok(Status::Mismatch);
    };
    joining.stage = Stage::Opened(Some(key));
    finish_joined(client, joining, name, platform)
}

/// Keeps the opened key, registers, and tells the server `joined`.
fn finish_joined(
    client: &Client,
    joining: &mut Joining,
    name: &str,
    platform: Platform,
) -> Result<Status, Error> {
    if let Stage::Opened(slot) = &mut joining.stage {
        if let Some(key) = slot.take() {
            let copy = AccountKey::from_bytes(&mut key.as_bytes().clone());
            let pairing = joining.ids.pairing;
            let opened = take_key(
                client.store(),
                &joining.ids.account,
                key,
                &joining.keys,
                |record| record.started_pairings_mut().open(&pairing),
            );
            if let Err(error) = opened {
                *slot = Some(copy);
                return Err(error);
            }
        }
    }
    tell_joined(
        client,
        &joining.ids.account,
        &joining.ids.pairing,
        name,
        platform,
    )?;
    joining.stage = Stage::Over;
    Ok(Status::Joined)
}

/// Registers with the key the record holds, tells the server the pairing
/// `joined`, and forgets it from the count.
fn tell_joined(
    client: &Client,
    account: &Id,
    pairing: &Id,
    name: &str,
    platform: Platform,
) -> Result<(), Error> {
    register(client, name, platform)?;
    let (_, api, _) = client.account_snapshot()?;
    let joined = FinishPairing {
        outcome: PairingOutcome::Joined,
    };
    match api.finish_pairing(pairing, &joined) {
        // A pairing that ran out meanwhile still leaves this machine joined.
        Ok(_) | Err(account_api::Error::PairingClosed) => {}
        Err(error) => return Err(error.into()),
    }
    forget_started(client.store(), account, pairing)
}

fn forget_started(store: &AccountStore, account: &Id, pairing: &Id) -> Result<(), Error> {
    store.update(account, |record| {
        record.started_pairings_mut().forget(pairing);
        Ok(())
    })?;
    Ok(())
}

/// When this machine may start a pairing again; `None` when it may now.
/// While it may not, only typing the account key is offered.
pub fn pairing_blocked_until(client: &Client, now: u64) -> Result<Option<u64>, Error> {
    let record = client
        .store()
        .load()?
        .ok_or(account_api::Error::NotSignedIn)?;
    Ok(record.started_pairings().blocked_until(now))
}

/// Finishes the pairings whose seal opened here before a restart: the key
/// is kept, so this registers and tells the server `joined`. Answers
/// whether there were any.
pub fn finish_opened(client: &Client, name: &str, platform: Platform) -> Result<bool, Error> {
    let record = client
        .store()
        .load()?
        .ok_or(account_api::Error::NotSignedIn)?;
    let opened = record.started_pairings().opened();
    for pairing in &opened {
        tell_joined(client, record.id(), pairing, name, platform)?;
    }
    Ok(!opened.is_empty())
}

/// Keeps `key` as the account's when it derives the ASPK of `keys` and that
/// ASPK is one this machine may trust, with the chain end and the epoch
/// keys it opens, and `also` changes the record in the same save. A record
/// that already holds a key deriving that ASPK keeps it, with `also`. A
/// record with pending keys is refused with [`Error::KeysPending`], so that
/// keys this machine may have sent never lose their account key.
pub(crate) fn take_key(
    store: &AccountStore,
    account: &Id,
    key: AccountKey,
    keys: &AccountKeys,
    also: impl FnOnce(&mut Account),
) -> Result<(), Error> {
    let secrets = key.derive(account);
    let supplied = ChainEnd {
        epoch: keys.keyring.latest,
        aspk: secrets.aspk(),
    };
    store.update_waiting(account, |record| {
        if record.older_key(&supplied) {
            return Err(Error::OlderKey);
        }
        if supplied.aspk != keys.aspk {
            return Err(Error::WrongKey);
        }
        if record.pending_keys().is_some() {
            return Err(Error::KeysPending);
        }
        let held = record
            .key()
            .is_some_and(|held| held.check(account, &keys.aspk).is_ok());
        if held
            && !record.needs_setup()
            && record
                .trusted()
                .is_some_and(|end| end.epoch == keys.keyring.latest && end.aspk == keys.aspk)
        {
            also(record);
            return Ok(Change::Save(()));
        }
        let end = trusted_end(record, keys)?;
        let epochs = keyring::open(&secrets.kek, account, &keys.keyring, record.highest_seen())?;
        if !record.keeps_epochs(&epochs) {
            return Err(Error::Reset);
        }
        // The next verified device list starts from this explicit trust.
        if record.trusted() != Some(&end) {
            record.known.clear();
        }
        record.set_key(key);
        record.set_key_unshown(false);
        record.set_chain(end, epochs)?;
        also(record);
        Ok::<_, Error>(Change::Save(()))
    })?;
    Ok(())
}

/// Explicit setup authenticates the current key through the typed secret
/// or the pairing. It cannot replace a key at or below a trusted epoch.
fn trusted_end(record: &Account, keys: &AccountKeys) -> Result<ChainEnd, Error> {
    if record.trusted().is_some_and(|held| {
        keys.keyring.latest < held.epoch
            || (keys.keyring.latest == held.epoch && keys.aspk != held.aspk)
    }) {
        return Err(Error::Reset);
    }
    let end = ChainEnd {
        epoch: keys.keyring.latest,
        aspk: keys.aspk.clone(),
    };
    if record.older_key(&end) {
        return Err(Error::OlderKey);
    }
    Ok(end)
}

#[cfg(test)]
#[path = "account_join/tests.rs"]
mod tests;
