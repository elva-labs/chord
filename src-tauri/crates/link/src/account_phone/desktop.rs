//! The desktop's half: open, poll, add, not me and cancel.
//!
//! The pairing is held in memory only, in a [`DesktopPairing`]. Every call
//! takes the sign-in and reads the record afresh, so a pairing outlives a
//! closed Settings but not a quit.

use std::fmt;
use subtle::ConstantTimeEq;

use super::Error;
use crate::account_api::{self, Api};
use crate::account_crypto::device::certify;
use crate::account_crypto::envelope::seal_label;
use crate::account_crypto::phone_pairing::{
    aspk_hash, new_device_id, DesktopIds, DesktopOffer, HandedProfile, Revealed,
};
use crate::account_crypto::wire::{
    AnswerPhonePairing, Bytes, Id, PhonePairing, PhonePairingState, Platform, RegisterDevice,
};
use crate::account_devices;
use crate::account_signin::Client;
use crate::account_store::Account;

/// How many codes are drawn when the API says the id is in use.
const DRAWS: usize = 3;

/// What the desktop shows of its pairing.
#[derive(Clone, PartialEq, Eq)]
pub enum Status {
    /// The code is shown and no phone has joined.
    Open {
        /// The code as shown, `HX4F 9KQ2`.
        code: String,
        /// The link the QR code holds.
        link: String,
        /// When the code stops working, by the API's clock.
        expires: u64,
    },
    /// A phone joined: its name, platform and version.
    Request {
        name: String,
        platform: Platform,
        chord_version: String,
        /// When the time to press Add runs out, by the API's clock.
        expires: u64,
    },
    /// Add was pressed and the answer sent; the phone has yet to finish.
    Adding {
        phone: Id,
    },
    /// The phone finished and is a device of the account.
    Added {
        phone: Id,
    },
    Expired,
    Cancelled,
}

impl fmt::Debug for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Status::Open { expires, .. } => write!(f, "Open(expires {expires})"),
            Status::Request {
                platform, expires, ..
            } => write!(f, "Request({platform:?}, expires {expires}, ..)"),
            Status::Adding { phone } => write!(f, "Adding({phone})"),
            Status::Added { phone } => write!(f, "Added({phone})"),
            Status::Expired => f.write_str("Expired"),
            Status::Cancelled => f.write_str("Cancelled"),
        }
    }
}

/// What Not me did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotMe {
    /// The phone may hold the account key: Add was pressed. A new account
    /// key is suggested.
    pub suggest_new_key: bool,
    /// The phone had finished, and was removed.
    pub removed: Option<Id>,
}

enum Stage {
    Open,
    /// The join taken and the reveal made, sent once `sent`.
    Revealed {
        revealed: Box<Revealed>,
        sent: bool,
    },
    /// The answer made, sent once `sent`.
    Answered {
        revealed: Box<Revealed>,
        phone: Id,
        answer: Box<AnswerPhonePairing>,
        sent: bool,
    },
    Added {
        phone: Id,
    },
    /// Over. `phone` is the device id drawn for the phone once an answer
    /// was made: the phone may hold the account key, and Not me still
    /// removes it.
    Ended {
        cancelled: bool,
        phone: Option<Id>,
    },
}

/// A phone pairing this desktop opened.
pub struct DesktopPairing {
    offer: DesktopOffer,
    /// This desktop's name, which the reveal carries.
    name: String,
    link: String,
    /// When it was opened, by the API's clock.
    created: u64,
    expires: u64,
    stage: Stage,
}

impl fmt::Debug for DesktopPairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopPairing")
            .field("pairing", self.offer.pairing())
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

/// The record, the API and this device, for a desktop registered with the
/// account's keys.
fn holder(client: &Client) -> Result<(Account, Api, Id), Error> {
    let (record, api, this) = client.account_snapshot()?;
    if record.needs_setup() || record.device() != Some(&this) || record.epoch_keys().is_none() {
        return Err(Error::KeysNotHeld);
    }
    let key = record.key().ok_or(Error::KeysNotHeld)?;
    let trusted = record.trusted().ok_or(Error::KeysNotHeld)?;
    if key.derive(record.id()).aspk() != trusted.aspk {
        return Err(Error::KeysNotHeld);
    }
    Ok((record, api, this))
}

/// Opens a phone pairing: draws the code, `r` and `E_D`, and posts the
/// commitment. `name` is this desktop's, which the phone shows. A code
/// whose id is in use is drawn again.
pub fn open(client: &Client, name: &str) -> Result<DesktopPairing, Error> {
    let (record, api, this) = holder(client)?;
    let trusted = record.trusted().ok_or(Error::KeysNotHeld)?;
    let ids = DesktopIds {
        account: *record.id(),
        desktop: this,
        aspk_hash: aspk_hash(&trusted.aspk),
    };
    let mut draws = 0;
    loop {
        draws += 1;
        let offer = DesktopOffer::open(ids);
        match api.open_phone_pairing(&offer.request()) {
            Ok(pairing) => {
                if pairing.id != *offer.pairing() {
                    return Err(account_api::Error::Invalid("another pairing").into());
                }
                return Ok(DesktopPairing {
                    link: offer.link(api.base()),
                    offer,
                    name: name.to_string(),
                    created: pairing.created,
                    expires: pairing.expires,
                    stage: Stage::Open,
                });
            }
            Err(account_api::Error::PairingClosed) if draws < DRAWS => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

impl DesktopPairing {
    pub fn pairing(&self) -> &Id {
        self.offer.pairing()
    }

    /// When it was opened, by the API's clock, which a caller compares with
    /// its own to count down the times in [`Status`].
    pub fn created(&self) -> u64 {
        self.created
    }

    /// What to show, without a call.
    pub fn status(&self) -> Status {
        match &self.stage {
            Stage::Open => Status::Open {
                code: self.offer.code().display(),
                link: self.link.clone(),
                expires: self.expires,
            },
            Stage::Revealed { revealed, .. } => Status::Request {
                name: revealed.phone.name.clone(),
                platform: revealed.phone.platform,
                chord_version: revealed.phone.chord_version.clone(),
                expires: self.expires,
            },
            Stage::Answered { phone, .. } => Status::Adding { phone: *phone },
            Stage::Added { phone } => Status::Added { phone: *phone },
            Stage::Ended {
                cancelled: true, ..
            } => Status::Cancelled,
            Stage::Ended {
                cancelled: false, ..
            } => Status::Expired,
        }
    }

    /// Reads the pairing and moves on from what it says: takes the first
    /// join, reveals to it, resends a reveal or an answer whose reply was
    /// lost, and sees the phone arrive in the device list.
    pub fn poll(&mut self, client: &Client) -> Result<Status, Error> {
        if matches!(self.stage, Stage::Added { .. } | Stage::Ended { .. }) {
            return Ok(self.status());
        }
        let (record, api, this) = holder(client)?;
        let changed = self.changed(&record, &this);
        self.send_unsent(&api, changed)?;
        let pairing = match api.phone_pairing(self.offer.pairing()) {
            Ok(pairing) => pairing,
            Err(account_api::Error::NotFound) => return self.gone(&api),
            Err(error) => return Err(error.into()),
        };
        self.expires = pairing.expires;
        self.check_join(&pairing)?;
        match pairing.state {
            PhonePairingState::Open => {}
            PhonePairingState::Joined
            | PhonePairingState::Revealed
            | PhonePairingState::Answered => {
                if matches!(self.stage, Stage::Open) {
                    let join = pairing
                        .join
                        .as_ref()
                        .ok_or(account_api::Error::Invalid("a join that is not there"))?;
                    self.take(&api, join)?;
                    self.send_unsent(&api, changed)?;
                }
            }
            PhonePairingState::Cancelled => self.end(true),
            PhonePairingState::Expired | PhonePairingState::Unknown => self.end(false),
        }
        Ok(self.status())
    }

    /// Opens the first join read and makes the reveal. A join that does not
    /// open ends the pairing: it is cancelled, and the person starts again.
    fn take(
        &mut self,
        api: &Api,
        join: &crate::account_crypto::wire::JoinPhonePairing,
    ) -> Result<(), Error> {
        match self.offer.reveal(join, &self.name) {
            Ok(revealed) => {
                self.stage = Stage::Revealed {
                    revealed: Box::new(revealed),
                    sent: false,
                };
                Ok(())
            }
            Err(error) => {
                let _ = api.cancel_phone_pairing(self.offer.pairing());
                self.end(true);
                Err(error.into())
            }
        }
    }

    /// The join the pairing names must be the one taken.
    fn check_join(&mut self, pairing: &PhonePairing) -> Result<(), Error> {
        let taken = match &self.stage {
            Stage::Revealed { revealed, .. } | Stage::Answered { revealed, .. } => revealed.join(),
            _ => return Ok(()),
        };
        if pairing.join.as_ref().is_some_and(|join| join != taken) {
            return Err(Error::OtherJoin);
        }
        Ok(())
    }

    /// Whether the account, this desktop's device or the ASPK it trusts is
    /// no longer the one the reveal named.
    fn changed(&self, record: &Account, this: &Id) -> bool {
        let ids = self.offer.ids();
        ids.account != *record.id()
            || ids.desktop != *this
            || record
                .trusted()
                .is_none_or(|trusted| ids.aspk_hash != aspk_hash(&trusted.aspk))
    }

    /// Cancels and ends a pairing whose desktop changed since the reveal.
    fn end_changed<T>(&mut self, api: &Api) -> Result<T, Error> {
        let _ = api.cancel_phone_pairing(self.offer.pairing());
        self.end(true);
        Err(Error::Changed)
    }

    /// Sends the reveal or the answer not yet known to have arrived, the
    /// same bytes as before. An answer the account refuses while this
    /// desktop has `changed` since the reveal never arrived and never
    /// will: the pairing ends.
    fn send_unsent(&mut self, api: &Api, changed: bool) -> Result<(), Error> {
        let pairing = *self.offer.pairing();
        let answering = matches!(self.stage, Stage::Answered { .. });
        let sent = match &mut self.stage {
            Stage::Revealed { revealed, sent } if !*sent => api
                .reveal_phone_pairing(&pairing, &revealed.reveal)
                .map(|answer| (answer, sent)),
            Stage::Answered { answer, sent, .. } if !*sent => api
                .answer_phone_pairing(&pairing, answer)
                .map(|answer| (answer, sent)),
            _ => return Ok(()),
        };
        match sent {
            Ok((answer, sent)) => {
                *sent = true;
                self.expires = answer.expires;
                self.check_join(&answer)
            }
            // The phone finished and the pairing is gone; the poll's read
            // finds the device.
            Err(account_api::Error::NotFound) => Ok(()),
            Err(account_api::Error::PairingClosed) => {
                // The pairing moved on without this call: read how it ended.
                match api.phone_pairing(&pairing) {
                    Ok(read) if read.state == PhonePairingState::Cancelled => self.end(true),
                    Ok(_) | Err(account_api::Error::NotFound) => self.end(false),
                    Err(error) => return Err(error.into()),
                }
                Ok(())
            }
            Err(account_api::Error::BadRequest) if changed && answering => self.end_changed(api),
            Err(error) => Err(error.into()),
        }
    }

    /// The pairing is not there: the phone finished, or it ran out and the
    /// API no longer keeps it.
    fn gone(&mut self, api: &Api) -> Result<Status, Error> {
        if let Stage::Answered { phone, answer, .. } = &self.stage {
            let phone = *phone;
            let listed = api.devices()?.devices.into_iter().any(|device| {
                device.id == phone && device.certificate == answer.device.certificate
            });
            if listed {
                self.stage = Stage::Added { phone };
                return Ok(self.status());
            }
        }
        self.end(false);
        Ok(self.status())
    }

    /// The device id drawn for the phone, once an answer was made.
    fn answered(&self) -> Option<Id> {
        match &self.stage {
            Stage::Answered { phone, .. }
            | Stage::Added { phone }
            | Stage::Ended {
                phone: Some(phone), ..
            } => Some(*phone),
            _ => None,
        }
    }

    fn end(&mut self, cancelled: bool) {
        self.stage = Stage::Ended {
            cancelled,
            phone: self.answered(),
        };
    }

    /// Add, once the person typed the digits and the window asked for
    /// the operating system's password or Touch ID. Draws the phone's
    /// device id, signs its certificate, seals its name as a label under
    /// the newest epoch key, seals the account key and the profile to it,
    /// and posts the answer. The answer is made once; calling again only
    /// sends it again. When the account, this desktop's device or the ASPK
    /// it trusts is no longer the one the reveal named, no answer is made:
    /// the pairing is cancelled and ended instead. Once made, an answer is
    /// settled by sending it and by the poll.
    pub fn add(&mut self, client: &Client, digits: &str) -> Result<Status, Error> {
        if let Stage::Revealed { revealed, .. } = &self.stage {
            let expected = revealed.digits.as_string();
            if !bool::from(expected.as_bytes().ct_eq(digits.as_bytes())) {
                // Consume the attempt even when cancellation cannot reach the service.
                self.end(true);
                if let Ok((_, api, _)) = holder(client) {
                    let _ = api.cancel_phone_pairing(self.offer.pairing());
                }
                return Err(Error::WrongDigits);
            }
        }
        let (record, api, this) = holder(client)?;
        let changed = self.changed(&record, &this);
        if matches!(self.stage, Stage::Revealed { .. }) && changed {
            // The reveal named another account, device or key than this
            // desktop holds now: an answer would not match it.
            return self.end_changed(&api);
        }
        if let Stage::Revealed { revealed, sent } = &mut self.stage {
            if !*sent {
                return Err(Error::NotNow);
            }
            let key = record.key().ok_or(Error::KeysNotHeld)?;
            let epochs = record.epoch_keys().ok_or(Error::KeysNotHeld)?;
            let account = record.id();
            let secrets = key.derive(account);
            let phone = new_device_id();
            let join = &revealed.phone;
            let certificate = certify(
                &secrets.ask,
                account,
                &phone,
                &join.dsk,
                &join.dxk,
                crate::account_signin::now(),
            );
            let profile = record.profile().cloned().unwrap_or_default();
            let handed = HandedProfile {
                login: profile.login.unwrap_or_default(),
                avatar: profile.picture.unwrap_or_default(),
            };
            let epoch = record.trusted().ok_or(Error::KeysNotHeld)?.epoch;
            let (enc, sealed) = self.offer.answer(revealed, key, epoch, &phone, &handed)?;
            let answer = AnswerPhonePairing {
                enc,
                sealed,
                device: RegisterDevice {
                    certificate,
                    platform: join.platform,
                    chord_version: join.chord_version.clone(),
                    label: Bytes::from(seal_label(epochs, account, &phone, &join.name)),
                    collects_messages: false,
                    collects_parts: false,
                },
            };
            let Stage::Revealed { revealed, .. } = std::mem::replace(
                &mut self.stage,
                Stage::Ended {
                    cancelled: false,
                    phone: None,
                },
            ) else {
                unreachable!("matched above");
            };
            self.stage = Stage::Answered {
                revealed,
                phone,
                answer: Box::new(answer),
                sent: false,
            };
        }
        if !matches!(self.stage, Stage::Answered { .. }) {
            return Err(Error::NotNow);
        }
        self.send_unsent(&api, changed)?;
        Ok(self.status())
    }

    /// Hide: cancels a pairing nobody has pressed Add on. After Add it is
    /// [`Error::NotNow`], and Not me is what ends it.
    pub fn cancel(&mut self, client: &Client) -> Result<(), Error> {
        if self.answered().is_some() {
            return Err(Error::NotNow);
        }
        self.not_me(client).map(drop)
    }

    /// Not me: cancels the pairing. Before Add nothing was handed over.
    /// Once an answer was made the phone may hold the account key, even
    /// when the pairing was cancelled or ran out since, so a new one is
    /// suggested, and a phone that finished is removed as Remove does. The
    /// pairing ends only once all of it went through, so a call that
    /// failed can be made again.
    pub fn not_me(&mut self, client: &Client) -> Result<NotMe, Error> {
        let (_, api, _) = holder(client)?;
        let phone = self.answered();
        let cancelled = match api.cancel_phone_pairing(self.offer.pairing()) {
            Ok(_) => true,
            Err(account_api::Error::NotFound) => false,
            Err(account_api::Error::PairingClosed) => true,
            Err(error) => return Err(error.into()),
        };
        let Some(phone) = phone else {
            self.end(true);
            return Ok(NotMe {
                suggest_new_key: false,
                removed: None,
            });
        };
        let mut removed = None;
        if !cancelled && api.devices()?.devices.iter().any(|d| d.id == phone) {
            account_devices::remove(client, &phone)?;
            removed = Some(phone);
        }
        self.end(true);
        Ok(NotMe {
            suggest_new_key: true,
            removed,
        })
    }
}
