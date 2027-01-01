//! The phone's half: read a code, look it up, join, wait for the reveal and
//! the answer, finish, and finish again after a restart.
//!
//! Every call here takes no token: the client is
//! [`Api::without_sign_in`]. The phone reads one offer and makes one join
//! per code entered; a code entered again is a new [`Entered`] and a new
//! join. Until the answer is kept, everything is in memory.

use std::fmt;

use super::{unanswered, Error};
use crate::account_api::{self, Api};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::phone_pairing::{
    read_link, Answered, HandedProfile, LinkError, PhoneCode, PhoneJoiner, PhoneSelf, Reveal,
};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::{Id, PhonePairingSecret, PhonePairingState, Sha256};
use crate::account_store::{AccountStore, PhoneFinish, Profile};

/// A code the person scanned or typed. It is neither copied nor cloned:
/// one code gives one look up and one join, and [`look_up`] hands it back
/// only when it read no offer.
#[derive(Debug, PartialEq, Eq)]
pub struct Entered {
    code: PhoneCode,
    /// The commitment a scanned QR code carried.
    scanned: Option<Sha256>,
}

impl Entered {
    pub fn code(&self) -> &PhoneCode {
        &self.code
    }

    pub fn scanned(&self) -> bool {
        self.scanned.is_some()
    }
}

/// Reads what the camera saw or the person typed: a link, which must be on
/// `origin`, the account's this Chord was built for, or a code.
pub fn read_code(text: &str, origin: &str) -> Result<Entered, Error> {
    if text.contains("://") {
        return match read_link(text, origin) {
            Ok(scanned) => Ok(Entered {
                code: scanned.code,
                scanned: Some(scanned.commitment),
            }),
            Err(LinkError::OtherIssuer) => Err(Error::OtherIssuer),
            Err(LinkError::Malformed) => Err(Error::BadCode),
        };
    }
    let code = PhoneCode::parse(text).ok_or(Error::BadCode)?;
    Ok(Entered {
        code,
        scanned: None,
    })
}

/// What the phone shows while it waits.
#[derive(Clone, PartialEq, Eq)]
pub enum Status {
    /// Joined; the computer has not revealed yet.
    Waiting,
    /// The digits to type on the computer and its name.
    Compare { digits: String, desktop: String },
    /// The phone is a device of the account.
    Paired(Paired),
}

impl fmt::Debug for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Status::Waiting => f.write_str("Waiting"),
            Status::Compare { .. } => f.write_str("Compare(..)"),
            Status::Paired(paired) => write!(f, "Paired({paired:?})"),
        }
    }
}

/// A finished pairing.
#[derive(Clone, PartialEq, Eq)]
pub struct Paired {
    pub account: Id,
    pub device: Id,
    /// The account's login and picture, for naming it before the first
    /// sync. Empty when the computer had none.
    pub login: String,
    pub avatar: String,
}

impl fmt::Debug for Paired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paired")
            .field("account", &self.account)
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// A phone's pairing from its join until it has finished.
pub struct Joining {
    joiner: PhoneJoiner,
    /// Whether the API is known to hold this join.
    joined: bool,
    /// The first reveal read, opened.
    reveal: Option<Reveal>,
    /// The answer is kept in the store, so what is left is to finish.
    kept: bool,
}

impl fmt::Debug for Joining {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Joining")
            .field("pairing", self.joiner.pairing())
            .field("joined", &self.joined)
            .finish_non_exhaustive()
    }
}

/// A look up that made no join.
#[derive(Debug, PartialEq, Eq)]
pub struct LookUpError {
    pub error: Error,
    /// The code, handed back when no offer was read, so it can be looked
    /// up again. Once an offer was read it is used up.
    pub entered: Option<Entered>,
}

impl fmt::Display for LookUpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for LookUpError {}

/// Reads the offer of the code entered, once, before anything is sent,
/// and makes the join from it. A phone that `store` shows as a device of
/// an account can replace its pairing only while paused for setup.
/// A removed phone, which dropped its keys, pairs again. A scanned code's
/// commitment must be the offer's. `me` is what the phone says of itself.
pub fn look_up(
    api: &Api,
    store: &AccountStore,
    entered: Entered,
    me: &PhoneSelf,
) -> Result<Joining, LookUpError> {
    let unread = |error: Error, entered: Entered| LookUpError {
        error,
        entered: Some(entered),
    };
    match store.load() {
        Ok(Some(held))
            if !held.needs_setup()
                && held.device_keys().is_some()
                && held.phone_finish().is_none() =>
        {
            return Err(unread(Error::AlreadyPaired, entered))
        }
        Ok(_) => {}
        Err(error) => return Err(unread(error.into(), entered)),
    }
    let pairing = entered.code.pairing_id();
    let offer = match api.phone_pairing_offer(&pairing) {
        Ok(offer) => offer,
        Err(account_api::Error::NotFound) => return Err(unread(Error::UnknownCode, entered)),
        Err(account_api::Error::PairingClosed) => {
            return Err(unread(Error::AlreadyJoined, entered))
        }
        Err(error) => return Err(unread(error.into(), entered)),
    };
    let used = |error: Error| LookUpError {
        error,
        entered: None,
    };
    if entered
        .scanned
        .is_some_and(|commitment| commitment != offer.commitment)
    {
        return Err(used(Error::CommitmentMismatch));
    }
    let joiner = PhoneJoiner::join(pairing, &offer, me).map_err(|error| used(error.into()))?;
    Ok(Joining {
        joiner,
        joined: false,
        reveal: None,
        kept: false,
    })
}

impl Joining {
    /// Read the reveal as a phone would without advancing its poll state.
    #[cfg(test)]
    pub(super) fn preview_digits(&self, sealed: &[u8]) -> String {
        self.joiner.open_reveal(sealed).unwrap().digits.as_string()
    }

    pub fn pairing(&self) -> &Id {
        self.joiner.pairing()
    }

    /// Whether the desktop's answer is kept in the store: from then on the
    /// phone holds the account's key, and what is left is to finish.
    pub fn kept(&self) -> bool {
        self.kept
    }

    /// Sends the join, the same bytes on every call. A join refused as
    /// closed, or one whose answer never came, is settled by a poll, which
    /// reads the pairing only when this join is the one the API took.
    pub fn join(&mut self, api: &Api) -> Result<(), Error> {
        if self.joined {
            return Ok(());
        }
        let pairing = *self.joiner.pairing();
        let refusal = match api.join_phone_pairing(&pairing, self.joiner.request()) {
            Ok(()) => {
                self.joined = true;
                return Ok(());
            }
            Err(account_api::Error::NotFound) => return Err(Error::UnknownCode),
            Err(error @ account_api::Error::PairingClosed) => error,
            Err(error) if unanswered(&error) => error,
            Err(error) => return Err(error.into()),
        };
        match api.poll_phone_pairing(&pairing, &self.joiner.secret()) {
            Ok(_) => {
                self.joined = true;
                Ok(())
            }
            Err(account_api::Error::NotFound) if refusal == account_api::Error::PairingClosed => {
                Err(Error::AlreadyJoined)
            }
            Err(_) => Err(refusal.into()),
        }
    }

    /// Polls the pairing: waits for the reveal, which gives the digits, and
    /// on a later poll for the answer, which is opened, checked, kept in
    /// `store` and finished. A join not yet known to have arrived is sent first.
    pub fn poll(&mut self, api: &Api, store: &AccountStore) -> Result<Status, Error> {
        if self.kept {
            return resume(api, store)?
                .map(Status::Paired)
                .ok_or(Error::Store(crate::account_store::Error::UnknownAccount));
        }
        self.join(api)?;
        let pairing = *self.joiner.pairing();
        let status = match api.poll_phone_pairing(&pairing, &self.joiner.secret()) {
            Ok(status) => status,
            Err(account_api::Error::NotFound) => return Err(Error::Expired),
            Err(error) => return Err(error.into()),
        };
        match status.state {
            PhonePairingState::Open | PhonePairingState::Joined => return Ok(Status::Waiting),
            PhonePairingState::Revealed | PhonePairingState::Answered => {}
            PhonePairingState::Cancelled => return Err(Error::Cancelled),
            PhonePairingState::Expired | PhonePairingState::Unknown => return Err(Error::Expired),
        }
        let sealed = status
            .reveal
            .as_ref()
            .ok_or(account_api::Error::Invalid("a pairing without its reveal"))?;
        // The first poll that reads the reveal shows the digits, even when
        // the answer came with it: the answer is taken on a later poll.
        let reveal = match &self.reveal {
            Some(reveal) if reveal.sealed() != sealed.as_slice() => {
                return Err(Error::Message(
                    crate::account_crypto::phone_pairing::Error::Open,
                ))
            }
            Some(reveal) => reveal,
            None => {
                let reveal = self
                    .reveal
                    .insert(self.joiner.open_reveal(sealed.as_slice())?);
                return Ok(compare(reveal));
            }
        };
        let Some(answer) = status.answer.as_ref() else {
            return Ok(compare(reveal));
        };
        let answered = self.joiner.open_answer(reveal, answer)?;
        let account = reveal.account;
        keep(store, &account, &self.joiner, &answered)?;
        self.kept = true;
        let finish = PhoneFinish {
            pairing,
            poll_secret: zeroize::Zeroizing::new(*self.joiner.secret().poll_secret.as_bytes()),
            certificate: answered.certificate.clone(),
        };
        finish_kept(api, store, &account, &finish, &answered.profile).map(Status::Paired)
    }
}

fn compare(reveal: &Reveal) -> Status {
    Status::Compare {
        digits: reveal.digits.display(),
        desktop: reveal.desktop_name.clone(),
    }
}

/// Keeps what finishing takes, before it is called: the account key, the
/// chain end of the ASPK it derives at the epoch the answer carried, the
/// device id and keys, the profile, and the pairing with its poll secret
/// and certificate.
fn keep(
    store: &AccountStore,
    account: &Id,
    joiner: &PhoneJoiner,
    answered: &Answered,
) -> Result<(), Error> {
    let end = ChainEnd {
        epoch: answered.epoch,
        aspk: answered.secrets.aspk(),
    };
    prepare_account(store, account)?;
    store.enter(account)?;
    let device = answered.certificate.device_id;
    store.update_waiting(account, |record| {
        if record.needs_setup() {
            if record.device() == Some(&device) {
                return Err(Error::OtherJoin);
            }
            let same = record.trusted() == Some(&end)
                && record
                    .key()
                    .is_some_and(|key| key.as_bytes() == answered.account_key.as_bytes());
            if !same {
                if record.older_key(&end) {
                    return Err(Error::KeyRefused);
                }
                if end.epoch == 1 {
                    return Err(Error::AccountRestarted);
                }
                if end.epoch <= record.highest_seen() {
                    return Err(Error::KeyRefused);
                }
            }
            record.replace_phone(same);
        } else if record.device_keys().is_some() {
            return Err(Error::AlreadyPaired);
        }
        record.set_key(AccountKey::from_bytes(
            &mut answered.account_key.as_bytes().to_owned(),
        ));
        record.trust(end)?;
        record.set_device(device, joiner.device_keys().clone());
        record.set_profile(Profile {
            login: Some(answered.profile.login.clone()).filter(|login| !login.is_empty()),
            picture: Some(answered.profile.avatar.clone()).filter(|url| !url.is_empty()),
            name: None,
        });
        record.set_phone_finish(PhoneFinish {
            pairing: *joiner.pairing(),
            poll_secret: zeroize::Zeroizing::new(*joiner.secret().poll_secret.as_bytes()),
            certificate: answered.certificate.clone(),
        });
        Ok(crate::account_store::Change::Save(()))
    })?;
    Ok(())
}

pub(super) fn prepare_account(store: &AccountStore, account: &Id) -> Result<(), Error> {
    if store
        .load()?
        .is_some_and(|held| held.phone_finish().is_some())
    {
        abandon(store)?;
    }
    // Abandoning a replacement may have restored a different account.
    if let Some(held) = store.load()? {
        if held.needs_setup() {
            if held.id() != account {
                return Err(Error::OtherAccount);
            }
        } else if held.device_keys().is_some() {
            return Err(Error::AlreadyPaired);
        } else {
            store.wipe()?;
        }
    }
    Ok(())
}

/// Remove only the tentative registration, before restoring the old
/// device credentials. A retry after restoration cannot remove that device.
pub fn remove_replacement(
    client: &crate::account_signin::Client,
) -> Result<(), account_api::Error> {
    let Some(held) = client.store().load()?.filter(|r| r.replacing_phone()) else {
        return Ok(());
    };
    client.with_account_api(|api, session, this| {
        let signer = session.with_record(|record, _| {
            if !record.replacing_phone()
                || record.id() != held.id()
                || record.device() != held.device()
                || record.device() != Some(&this)
            {
                return Err(account_api::Error::SessionChanged);
            }
            Ok(crate::account_removals::Signer::of(
                record,
                &this,
                client.store().folder(),
            ))
        })?;
        crate::account_removals::remove_this(api, signer.as_ref(), session)
    })
}

fn abandon(store: &AccountStore) -> Result<(), Error> {
    if !store.finish_phone_replacement(false)? {
        store.wipe()?;
    }
    Ok(())
}

/// Calls finish for a pairing whose answer is kept. The device it creates
/// must carry the certificate the answer held. A refusal ends the attempt
/// and drops what was kept; a pairing not found may have been finished by
/// an earlier call, and is [`Error::FinishUnsettled`].
fn finish_kept(
    api: &Api,
    store: &AccountStore,
    account: &Id,
    finish: &PhoneFinish,
    profile: &HandedProfile,
) -> Result<Paired, Error> {
    let secret = PhonePairingSecret {
        poll_secret: (*finish.poll_secret).into(),
    };
    match api.finish_phone_pairing(&finish.pairing, &secret) {
        Ok(device) => {
            if device.id != finish.certificate.device_id || device.certificate != finish.certificate
            {
                return Err(
                    account_api::Error::Invalid("a device other than the one answered").into(),
                );
            }
            store.update(account, |record| {
                record.take_phone_finish();
                Ok(())
            })?;
            Ok(Paired {
                account: *account,
                device: device.id,
                login: profile.login.clone(),
                avatar: profile.avatar.clone(),
            })
        }
        Err(account_api::Error::NotFound) => Err(Error::FinishUnsettled),
        Err(account_api::Error::QuotaExceeded) => {
            abandon(store)?;
            Err(Error::DeviceLimit)
        }
        Err(account_api::Error::PairingClosed) => {
            let ended = match api.poll_phone_pairing(&finish.pairing, &secret) {
                Ok(status) if status.state == PhonePairingState::Cancelled => Error::Cancelled,
                Ok(status) if status.state == PhonePairingState::Expired => Error::Expired,
                Ok(_) => Error::Refused,
                Err(account_api::Error::NotFound) => return Err(Error::FinishUnsettled),
                Err(error) => return Err(error.into()),
            };
            abandon(store)?;
            Err(ended)
        }
        Err(error) => Err(error.into()),
    }
}

/// Finishes again a pairing whose answer the store keeps, as after a
/// restart or a finish whose reply was lost. `None` when there is none.
pub fn resume(api: &Api, store: &AccountStore) -> Result<Option<Paired>, Error> {
    let Some(record) = store.load()? else {
        return Ok(None);
    };
    let Some(finish) = record.phone_finish() else {
        return Ok(None);
    };
    // Without its device keys the phone could not use the device a finish
    // would create: it starts again with a new code.
    if record.device_keys().is_none() {
        abandon(store)?;
        return Err(Error::Refused);
    }
    let profile = record.profile().cloned().unwrap_or_default();
    let handed = HandedProfile {
        login: profile.login.unwrap_or_default(),
        avatar: profile.picture.unwrap_or_default(),
    };
    finish_kept(api, store, record.id(), finish, &handed).map(Some)
}

/// Settles an [`Error::FinishUnsettled`] of the pairing `pairing` by asking
/// for an access token with a device ticket through `client`, which must be
/// a phone's client of the same store. A token means this phone is a device;
/// the API's answer that the device is removed means it is not, which it
/// cannot tell from a device never made. Returns whether the phone is a
/// device. What was kept is settled only while it still holds the finish of
/// `pairing`: another pairing's, or none, is left as it is. Any other
/// failure leaves the phone unsettled, with everything it kept, and is
/// returned as [`Error::Ticket`].
pub fn settle_by_ticket(
    store: &AccountStore,
    client: &crate::account_signin::Client,
    pairing: &Id,
) -> Result<bool, Error> {
    use crate::account_signin::Error as Signin;
    let is_device = match client.access_token() {
        Ok(_) => true,
        Err(Signin::Refused(code)) if code == "device_revoked" => false,
        Err(error) => return Err(Error::Ticket(error)),
    };
    let held = store.load()?;
    if held
        .as_ref()
        .and_then(|record| record.phone_finish())
        .is_some_and(|finish| finish.pairing == *pairing)
    {
        settle(store, is_device)?;
    }
    Ok(is_device)
}

/// Settles an [`Error::FinishUnsettled`] once a device ticket has told
/// whether this phone is a device of the account: keeps what was saved,
/// without the pairing, or drops it all.
pub fn settle(store: &AccountStore, is_device: bool) -> Result<(), Error> {
    let Some(record) = store.load()? else {
        return Ok(());
    };
    if is_device {
        store.update(record.id(), |record| {
            record.take_phone_finish();
            Ok(())
        })?;
    } else if record.phone_finish().is_some() {
        abandon(store)?;
    }
    Ok(())
}
