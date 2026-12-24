//! The fake API's phone pairings: the mailbox between a desktop and a phone,
//! with the states, times and refusals the account design gives them.

use sha2::{Digest, Sha256};

use super::{json, refuse, Scripted, State};
use crate::account_crypto::device::verify_certificate;
use crate::account_crypto::phone_pairing::{ANSWER_SEALED_LIMIT, JOIN_SEALED_LIMIT, REVEAL_SEALED};
use crate::account_crypto::wire::{
    AnswerPhonePairing, Bytes, Device, ErrorCode, Id, JoinPhonePairing, OpenPhonePairing,
    PhonePairing, PhonePairingAnswer, PhonePairingOffer, PhonePairingSecret, PhonePairingState,
    PhonePairingStatus, Platform, RevealPhonePairing,
};
use crate::account_signin::http::Method;

/// How long the code works, in seconds.
pub const CODE_LIFETIME: u64 = 300;
/// How long the person has from the join to press Add.
pub const JOIN_LIFETIME: u64 = 300;
/// How long the phone has from the answer to finish.
pub const ANSWER_LIFETIME: u64 = 600;
/// Phone pairings an account may open in an hour.
pub const OPENS_AN_HOUR: u64 = 10;
/// Registered devices an account may hold.
pub const DEVICE_LIMIT: usize = 20;

/// One phone pairing as the API keeps it.
#[derive(Debug, Clone)]
pub struct FakePhonePairing {
    /// The device that opened it.
    pub opener: Id,
    pub open: OpenPhonePairing,
    /// The state as written, before its time is judged.
    pub state: PhonePairingState,
    pub created: u64,
    pub expires: u64,
    pub join: Option<JoinPhonePairing>,
    pub reveal: Option<Bytes>,
    pub answer: Option<AnswerPhonePairing>,
    /// The newest epoch when the answer came.
    pub answer_epoch: u32,
}

impl FakePhonePairing {
    /// The state as read at `now`: any of the first four reads expired once
    /// its time has passed.
    pub fn state_at(&self, now: u64) -> PhonePairingState {
        let live = matches!(
            self.state,
            PhonePairingState::Open
                | PhonePairingState::Joined
                | PhonePairingState::Revealed
                | PhonePairingState::Answered
        );
        if live && now >= self.expires {
            PhonePairingState::Expired
        } else {
            self.state
        }
    }

    fn to_wire(&self, now: u64) -> PhonePairing {
        PhonePairing {
            id: self.open.pairing_id,
            state: self.state_at(now),
            created: self.created,
            expires: self.expires,
            join: self.join.clone(),
        }
    }
}

fn body<T: serde::de::DeserializeOwned>(sent: &super::Sent) -> Option<T> {
    serde_json::from_slice(sent.body.as_ref()?).ok()
}

impl State {
    /// The newest epoch of the account's keys, 0 without keys.
    fn newest_epoch(&self) -> u32 {
        self.keys.as_ref().map_or(0, |keys| keys.keyring.latest)
    }

    /// The phone's side, which takes no token: `None` for any other route.
    pub(super) fn phone_side(&mut self, sent: &super::Sent, parts: &[&str]) -> Option<Scripted> {
        let (method, ["phone-pairings", id, action]) = (sent.method, parts) else {
            return None;
        };
        let answer = match (method, *action) {
            (Method::Get, "offer") => self.offer(id),
            (Method::Post, "join") => self.join_phone(sent, id),
            (Method::Post, "poll") => self.poll_phone(sent, id),
            (Method::Post, "finish") => self.finish_phone(sent, id),
            _ => return None,
        };
        Some(answer)
    }

    /// The desktop's side, with the `did` of its token: `None` for any
    /// other route.
    pub(super) fn desktop_side(
        &mut self,
        sent: &super::Sent,
        did: Id,
        parts: &[&str],
    ) -> Option<Scripted> {
        let answer = match (sent.method, parts) {
            (Method::Post, ["phone-pairings"]) => self.open_phone(sent, did),
            (Method::Get, ["phone-pairings", id]) => match self.opened_by(id, did) {
                Some(pairing) => json(200, &pairing.to_wire(self.now)),
                None => refuse(ErrorCode::NotFound),
            },
            (Method::Post, ["phone-pairings", id, "reveal"]) => self.reveal_phone(sent, did, id),
            (Method::Post, ["phone-pairings", id, "answer"]) => self.answer_phone(sent, did, id),
            (Method::Post, ["phone-pairings", id, "cancel"]) => self.cancel_phone(did, id),
            _ => return None,
        };
        Some(answer)
    }

    fn opened_by(&self, id: &str, did: Id) -> Option<&FakePhonePairing> {
        let pairing = self.phone_pairings.get(&id.parse().ok()?)?;
        (pairing.opener == did).then_some(pairing)
    }

    fn open_phone(&mut self, sent: &super::Sent, did: Id) -> Scripted {
        if !self.devices.contains_key(&did) {
            return refuse(ErrorCode::DeviceRequired);
        }
        let Some(open) = body::<OpenPhonePairing>(sent) else {
            return refuse(ErrorCode::BadRequest);
        };
        let hour = self.now / 3600;
        let opened = self.phone_opens.entry(hour).or_default();
        if *opened >= OPENS_AN_HOUR {
            return refuse(ErrorCode::RateLimited);
        }
        *opened += 1;
        if self.phone_pairings.contains_key(&open.pairing_id) {
            return refuse(ErrorCode::PairingClosed);
        }
        let pairing = FakePhonePairing {
            opener: did,
            open,
            state: PhonePairingState::Open,
            created: self.now,
            expires: self.now + CODE_LIFETIME,
            join: None,
            reveal: None,
            answer: None,
            answer_epoch: 0,
        };
        let wire = pairing.to_wire(self.now);
        self.phone_pairings.insert(wire.id, pairing);
        json(201, &wire)
    }

    fn offer(&self, id: &str) -> Scripted {
        let Some(pairing) = id.parse().ok().and_then(|id| self.phone_pairings.get(&id)) else {
            return refuse(ErrorCode::NotFound);
        };
        match pairing.state_at(self.now) {
            PhonePairingState::Open => json(
                200,
                &PhonePairingOffer {
                    commitment: pairing.open.commitment,
                    xwing: pairing.open.xwing,
                    expires: pairing.expires,
                },
            ),
            PhonePairingState::Joined
            | PhonePairingState::Revealed
            | PhonePairingState::Answered => refuse(ErrorCode::PairingClosed),
            _ => refuse(ErrorCode::NotFound),
        }
    }

    fn join_phone(&mut self, sent: &super::Sent, id: &str) -> Scripted {
        let Some(join) = body::<JoinPhonePairing>(sent) else {
            return refuse(ErrorCode::BadRequest);
        };
        if join.sealed.as_slice().len() > JOIN_SEALED_LIMIT {
            return refuse(ErrorCode::TooLarge);
        }
        let now = self.now;
        let Some(pairing) = id
            .parse()
            .ok()
            .and_then(|id: Id| self.phone_pairings.get_mut(&id))
        else {
            return refuse(ErrorCode::NotFound);
        };
        match pairing.state_at(now) {
            PhonePairingState::Open => {
                pairing.state = PhonePairingState::Joined;
                pairing.join = Some(join);
                pairing.expires = now + JOIN_LIFETIME;
                json(204, &())
            }
            PhonePairingState::Joined
            | PhonePairingState::Revealed
            | PhonePairingState::Answered
                if pairing.join.as_ref() == Some(&join) =>
            {
                json(204, &())
            }
            PhonePairingState::Expired => refuse(ErrorCode::NotFound),
            _ => refuse(ErrorCode::PairingClosed),
        }
    }

    /// The pairing whose join carried the SHA-256 of the poll secret sent.
    fn by_secret(&self, sent: &super::Sent, id: &str) -> Option<Id> {
        let secret = body::<PhonePairingSecret>(sent)?;
        let id: Id = id.parse().ok()?;
        let hash: [u8; 32] = Sha256::digest(secret.poll_secret.as_bytes()).into();
        let join = self.phone_pairings.get(&id)?.join.as_ref()?;
        (join.poll_hash.as_bytes() == &hash).then_some(id)
    }

    fn poll_phone(&self, sent: &super::Sent, id: &str) -> Scripted {
        let Some(id) = self.by_secret(sent, id) else {
            return refuse(ErrorCode::NotFound);
        };
        let pairing = &self.phone_pairings[&id];
        let state = pairing.state_at(self.now);
        let live = matches!(
            state,
            PhonePairingState::Revealed | PhonePairingState::Answered
        );
        let answer = pairing
            .answer
            .as_ref()
            .filter(|_| state == PhonePairingState::Answered)
            .map(|answer| PhonePairingAnswer {
                enc: answer.enc,
                sealed: answer.sealed.clone(),
                certificate: answer.device.certificate.clone(),
            });
        json(
            200,
            &PhonePairingStatus {
                state,
                expires: pairing.expires,
                reveal: pairing.reveal.clone().filter(|_| live),
                answer,
            },
        )
    }

    fn reveal_phone(&mut self, sent: &super::Sent, did: Id, id: &str) -> Scripted {
        let Some(reveal) = body::<RevealPhonePairing>(sent) else {
            return refuse(ErrorCode::BadRequest);
        };
        if reveal.sealed.as_slice().len() != REVEAL_SEALED {
            return refuse(ErrorCode::BadRequest);
        }
        let now = self.now;
        let Some(pairing) = id
            .parse()
            .ok()
            .and_then(|id: Id| self.phone_pairings.get_mut(&id))
            .filter(|pairing| pairing.opener == did)
        else {
            return refuse(ErrorCode::NotFound);
        };
        match pairing.state_at(now) {
            PhonePairingState::Joined => {
                pairing.state = PhonePairingState::Revealed;
                pairing.reveal = Some(reveal.sealed);
            }
            PhonePairingState::Revealed | PhonePairingState::Answered
                if pairing.reveal.as_ref() == Some(&reveal.sealed) => {}
            _ => return refuse(ErrorCode::PairingClosed),
        }
        json(200, &pairing.to_wire(now))
    }

    fn answer_phone(&mut self, sent: &super::Sent, did: Id, id: &str) -> Scripted {
        let Some(answer) = body::<AnswerPhonePairing>(sent) else {
            return refuse(ErrorCode::BadRequest);
        };
        if answer.sealed.as_slice().len() > ANSWER_SEALED_LIMIT {
            return refuse(ErrorCode::TooLarge);
        }
        let Some(id) = id
            .parse::<Id>()
            .ok()
            .filter(|id| self.phone_pairings.get(id).is_some_and(|p| p.opener == did))
        else {
            return refuse(ErrorCode::NotFound);
        };
        let now = self.now;
        let state = self.phone_pairings[&id].state_at(now);
        match state {
            PhonePairingState::Revealed => {
                if let Some(refusal) = self.refuse_phone_device(&answer, did) {
                    return refusal;
                }
                let epoch = self.newest_epoch();
                let pairing = self.phone_pairings.get_mut(&id).expect("found above");
                pairing.state = PhonePairingState::Answered;
                pairing.answer = Some(answer);
                pairing.answer_epoch = epoch;
                pairing.expires = now + ANSWER_LIFETIME;
            }
            PhonePairingState::Answered
                if self.phone_pairings[&id].answer.as_ref() == Some(&answer) => {}
            _ => return refuse(ErrorCode::PairingClosed),
        }
        json(200, &self.phone_pairings[&id].to_wire(now))
    }

    /// Checks the device an answer would create as a registration is
    /// checked.
    fn refuse_phone_device(&self, answer: &AnswerPhonePairing, did: Id) -> Option<Scripted> {
        let Some(keys) = &self.keys else {
            return Some(refuse(ErrorCode::NoKeys));
        };
        let certificate = &answer.device.certificate;
        let account = self.devices[&did].certificate.account_id;
        let device = certificate.device_id;
        let verifies = verify_certificate(&keys.aspk, &account, &device, certificate).is_ok();
        let phone = matches!(answer.device.platform, Platform::Android | Platform::Ios);
        let free = !self.devices.contains_key(&device) && !self.removed.contains(&device);
        if !verifies || !phone || !free {
            return Some(refuse(ErrorCode::BadRequest));
        }
        if self.devices.len() >= DEVICE_LIMIT {
            return Some(refuse(ErrorCode::QuotaExceeded));
        }
        None
    }

    fn cancel_phone(&mut self, did: Id, id: &str) -> Scripted {
        let now = self.now;
        let Some(pairing) = id
            .parse()
            .ok()
            .and_then(|id: Id| self.phone_pairings.get_mut(&id))
            .filter(|pairing| pairing.opener == did)
        else {
            return refuse(ErrorCode::NotFound);
        };
        match pairing.state_at(now) {
            PhonePairingState::Open
            | PhonePairingState::Joined
            | PhonePairingState::Revealed
            | PhonePairingState::Answered => {
                pairing.state = PhonePairingState::Cancelled;
                pairing.expires = now;
                json(200, &pairing.to_wire(now))
            }
            _ => refuse(ErrorCode::PairingClosed),
        }
    }

    /// Creates the device and deletes the pairing, in one step, while the
    /// pairing is still answered, the device id still free, the account
    /// under its device limit, its newest epoch the answer's, and the
    /// desktop that answered still registered.
    fn finish_phone(&mut self, sent: &super::Sent, id: &str) -> Scripted {
        let Some(id) = self.by_secret(sent, id) else {
            return refuse(ErrorCode::NotFound);
        };
        let pairing = &self.phone_pairings[&id];
        if pairing.state_at(self.now) != PhonePairingState::Answered {
            return refuse(ErrorCode::PairingClosed);
        }
        let answer = pairing.answer.clone().expect("an answered pairing");
        let device = answer.device.certificate.device_id;
        if self.devices.contains_key(&device) || self.removed.contains(&device) {
            return refuse(ErrorCode::PairingClosed);
        }
        if self.devices.len() >= DEVICE_LIMIT {
            return refuse(ErrorCode::QuotaExceeded);
        }
        if pairing.answer_epoch != self.newest_epoch()
            || !self.devices.contains_key(&pairing.opener)
        {
            return refuse(ErrorCode::PairingClosed);
        }
        let created = Device {
            id: device,
            certificate: answer.device.certificate,
            platform: answer.device.platform,
            chord_version: answer.device.chord_version,
            label: answer.device.label,
            registered: self.now,
            last_seen: self.now,
            current: false,
            added_by: Some(pairing.opener),
            collects_messages: false,
            collects_parts: false,
        };
        self.phone_pairings.remove(&id);
        self.devices.insert(device, created.clone());
        self.devices_version += 1;
        json(201, &created)
    }
}
