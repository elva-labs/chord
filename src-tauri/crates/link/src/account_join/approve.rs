//! Approving a pairing: the side of a machine that holds the account key.
//!
//! The caller hands over a pairing it saw, from the change feed or
//! `GET /v1/pairings`; nothing here reads the feed. [`Request::of`] says
//! what to show of it. [`approve`] runs SPAKE2 as side B with the code the
//! user typed, seals the account key under `K` and posts the answer;
//! [`not_me`] declines it. After an approval, [`outcome`] reads how the
//! pairing ended, and says the new machine joined only once its
//! certificate verifies against the ASPK this machine trusts.
//!
//! Every field of a pairing comes from the server and is checked before it
//! is used. A registered device can recover through its certified exchange
//! key. A request naming a registered device is never declined because
//! declining removes it. The joining device's id is
//! noted with the approval, under the store's lock, before the answer is
//! sent: it is the id bound into the SPAKE2 identities and the seal, and the
//! outcome is judged against the note, not against what the server says
//! later. A pairing is answered once whatever state the server reports, and
//! a device this machine removed is never answered.

use super::Error;
use crate::account_api;
use crate::account_crypto::device::verify_certificate;
use crate::account_crypto::pairing::{self, PairingCode, PairingIds};
use crate::account_crypto::rotation::RemovedDevices;
use crate::account_crypto::wire::{DeclinePairing, Id, Pairing, PairingState, Platform};
use crate::account_devices;
use crate::account_removals::{self, Signer};
use crate::account_signin::Client;
use crate::account_store::pairings::Approval;
use crate::account_store::Change;

/// The longest Chord version a pairing may carry, as the API limits it.
const VERSION_LIMIT: usize = 64;

/// What to show of a pairing waiting for approval: the joining machine's
/// platform, its Chord version, and when the pairing started. Its name is
/// not known, and is not asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub pairing: Id,
    pub joiner: Id,
    pub platform: Platform,
    pub chord_version: String,
    /// Seconds since the Unix epoch, as the server says.
    pub created: u64,
    pub expires: u64,
}

impl Request {
    /// What to show of `pairing`, or `None` for one that is not waiting
    /// for an answer or carries a field past its limit.
    pub fn of(pairing: &Pairing) -> Option<Request> {
        let waiting = pairing.state == PairingState::Pending;
        let printable = pairing.chord_version.len() <= VERSION_LIMIT
            && pairing.chord_version.chars().all(|c| c.is_ascii_graphic());
        (waiting && printable).then(|| Request {
            pairing: pairing.id,
            joiner: pairing.joiner_device_id,
            platform: pairing.platform,
            chord_version: pairing.chord_version.clone(),
            created: pairing.created,
            expires: pairing.expires,
        })
    }
}

/// Only an approval bound to the certified exchange key can name
/// another registered machine. This machine cannot approve itself.
fn check_joiner(
    api: &account_api::Api,
    record: &crate::account_store::Account,
    this: &Id,
    joiner: &Id,
    recovery: Option<&crate::account_crypto::wire::ExchangeKey>,
) -> Result<(), Error> {
    if joiner == this || record.device() == Some(joiner) {
        return Err(Error::KnownJoiner);
    }
    let trusted = record
        .trusted()
        .ok_or(account_devices::Error::KeysNotHeld)?
        .aspk
        .clone();
    let listed = api.devices()?.devices.iter().any(|device| {
        device.id == *joiner
            && verify_certificate(&trusted, record.id(), joiner, &device.certificate).is_ok()
            && recovery != Some(&device.certificate.dxk)
    });
    if listed {
        return Err(Error::KnownJoiner);
    }
    Ok(())
}

/// Answers `pairing` with the code the user typed: SPAKE2 as side B, the
/// account key sealed under `K`, posted. `now`, this machine's clock, is
/// noted as when it was answered, and a pairing whose time has passed by it
/// is not answered. A code typed wrong is not found here; the joining
/// machine finds it, and [`outcome`] then says [`Outcome::Mismatch`].
pub fn approve(client: &Client, pairing: &Pairing, code: &str, now: u64) -> Result<(), Error> {
    let code = PairingCode::parse(code).ok_or(Error::BadCode)?;
    let joiner = pairing.joiner_device_id;
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    if pairing.state != PairingState::Pending || pairing.expires <= now {
        return Err(account_api::Error::PairingClosed.into());
    }
    if record.needs_setup() || record.device() != Some(&this) {
        return Err(account_devices::Error::KeysNotHeld.into());
    }
    if record.approvals().answered(&pairing.id) {
        return Err(Error::AlreadyAnswered);
    }
    if record.removed().contains(&joiner) {
        return Err(Error::Removed);
    }
    check_joiner(&api, &record, &this, &joiner, Some(&pairing.xwing))?;
    let key = record.key().ok_or(account_devices::Error::KeysNotHeld)?;
    let ids = PairingIds {
        account,
        pairing: pairing.id,
        joiner,
    };
    let answer = pairing::approve(
        key,
        &ids,
        &this,
        &code,
        pairing.msg_a.as_slice(),
        &pairing.xwing,
    )
    .map_err(|_| account_api::Error::Invalid("a pairing message that is not valid"))?;
    drop(record);
    client.store().update_waiting(&account, |record| {
        if record.needs_setup() {
            return Err(account_devices::Error::KeysNotHeld.into());
        }
        if record.removed().contains(&joiner) {
            return Err(Error::Removed);
        }
        if record.approvals().answered(&pairing.id) {
            return Err(Error::AlreadyAnswered);
        }
        record.approvals_mut().add(Approval {
            pairing: pairing.id,
            joiner,
            answered: now,
            ended: false,
        });
        Ok(Change::Save(()))
    })?;
    api.answer_pairing(&pairing.id, &answer)?;
    Ok(())
}

/// How a pairing this machine answered ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Not ended yet.
    Waiting,
    /// The new machine joined: it is registered with a certificate that
    /// verifies against the ASPK this machine trusts.
    Joined,
    /// The server says it joined, and no certificate for the device the
    /// key was sealed to verifies. The new machine is not said to have
    /// joined.
    Unverified,
    /// The code did not match.
    Mismatch,
    Declined,
    Expired,
}

/// Reads how a pairing this machine answered ended. An end other than
/// [`Outcome::Waiting`] and [`Outcome::Unverified`] marks the approval
/// ended, after which this answers [`Error::NotApproved`].
pub fn outcome(client: &Client, pairing: &Id) -> Result<Outcome, Error> {
    for _ in 0..3 {
        let (record, api, _) = client.account_snapshot()?;
        let account = *record.id();
        let approval = *record.approvals().get(pairing).ok_or(Error::NotApproved)?;
        let trusted = record
            .trusted()
            .ok_or(account_devices::Error::KeysNotHeld)?
            .aspk
            .clone();
        let revision = record.revision();
        drop(record);
        let read = api.pairing(pairing)?;
        if read.id != *pairing || read.joiner_device_id != approval.joiner {
            return Err(
                account_api::Error::Invalid("a pairing other than the one answered").into(),
            );
        }
        let outcome = match read.state {
            PairingState::Pending | PairingState::Answered | PairingState::Unknown => {
                return Ok(Outcome::Waiting)
            }
            PairingState::Mismatch => Outcome::Mismatch,
            PairingState::Declined => Outcome::Declined,
            PairingState::Expired => Outcome::Expired,
            PairingState::Joined => {
                let verified = api.devices()?.devices.into_iter().find(|device| {
                    device.id == approval.joiner
                        && verify_certificate(
                            &trusted,
                            &account,
                            &approval.joiner,
                            &device.certificate,
                        )
                        .is_ok()
                });
                if verified.is_none() {
                    return Ok(Outcome::Unverified);
                };
                // The pairing authenticates the exchange, but does not bind
                // the signing key in the certificate returned by the service.
                Outcome::Joined
            }
        };
        let (judged, _) = client.store().update_waiting(&account, |record| {
            if record.revision() != revision {
                return Ok::<_, Error>(Change::Leave(None));
            }
            record.approvals_mut().end(pairing);
            Ok(Change::Save(Some(outcome)))
        })?;
        if let Some(outcome) = judged {
            return Ok(outcome);
        }
    }
    Err(account_api::Error::SessionChanged.into())
}

/// What "Not me" did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotMe {
    /// The pairing may have been answered, so the machine that started it
    /// may hold the account key: a new account key should be suggested.
    pub suggest_new_key: bool,
}

/// "Not me": declines `pairing`, which also has the server mark the joining
/// device removed, with a signed removal of it where one may be signed, and remembers that device as
/// one this machine removed, before the decline is sent and whatever its
/// answer. A pairing naming a device already in the account is
/// [`Error::KnownJoiner`]: declining it would have the server remove that
/// device, so nothing is sent.
pub fn not_me(client: &Client, pairing: &Pairing) -> Result<NotMe, Error> {
    let joiner = pairing.joiner_device_id;
    let (record, api, this) = client.account_snapshot()?;
    let account = *record.id();
    check_joiner(&api, &record, &this, &joiner, None)?;
    let signer = Signer::of(&record, &this, client.store().folder())
        .ok_or(account_devices::Error::KeysNotHeld)?;
    drop(record);
    let (answered_here, _) = client.store().update_waiting(&account, |record| {
        if joiner == this || record.device() == Some(&joiner) {
            return Err(Error::KnownJoiner);
        }
        let mut removed = RemovedDevices::default();
        removed.insert(joiner);
        record.remember_removed(&removed);
        let answered = record.approvals().answered(&pairing.id);
        record.approvals_mut().end(&pairing.id);
        Ok::<_, Error>(Change::Save(answered))
    })?;
    let answered_before = answered_here || pairing.state != PairingState::Pending;
    // A joiner that was not answered holds no certificate, and one that was
    // may hold the account key, for which a new one is suggested: whether
    // the removal was signed changes neither.
    let declined = account_removals::with_removal(
        &api,
        &signer,
        &(client.store(), account),
        &joiner,
        |_| match api.pairing(&pairing.id) {
            Ok(read) => Ok(matches!(
                read.state,
                PairingState::Pending | PairingState::Answered
            )),
            Err(account_api::Error::NotFound) => Ok(false),
            Err(error) => Err(error),
        },
        |removal| api.decline_pairing(&pairing.id, &DeclinePairing { removal }),
    );
    match declined {
        Ok((declined, _)) => Ok(NotMe {
            suggest_new_key: answered_before || declined.approver_device_id.is_some(),
        }),
        // Over already, perhaps joined: the key may have gone.
        Err(account_api::Error::PairingClosed) => Ok(NotMe {
            suggest_new_key: true,
        }),
        Err(error) => Err(error.into()),
    }
}
