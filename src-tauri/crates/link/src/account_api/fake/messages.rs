//! The mailbox of the fake API, answering as the design's section "Requests
//! about a message" describes. A test shapes it with the fields of
//! [`Mailbox`].

use std::collections::{BTreeMap, BTreeSet};

use super::server::{json, query_value, refuse, State};
use super::{Method, Scripted, Sent};
use crate::account_crypto::hybrid::verify_hybrid;
use crate::account_crypto::wire::{
    ClaimMessage, DepositMessage, ErrorBody, ErrorCode, HybridSignature, Id, Message, MessagePage,
    MessageState, MessagesCapability, MessagesState, Platform, RefuseMessage, Sha256,
    TakeBackMessage, MESSAGE_PAGE_MESSAGES, MESSAGE_SECONDS, REFUSAL_ENVELOPE_BYTES,
};

/// How long the account knows how a message ended, in seconds.
const MESSAGE_RECORD_SECONDS: u64 = 30 * 24 * 60 * 60;

/// How far ahead of the service's clock a message may say it was written.
const AHEAD_SECONDS: u64 = 24 * 60 * 60;

/// What the fake keeps of messages.
#[derive(Default)]
pub struct Mailbox {
    /// What `GET /v1/account` says of the mailbox: nothing, as a service
    /// without one does, unless a test sets it.
    pub state: Option<MessagesState>,
    /// The messages held. One that waits has its envelope and signature.
    pub held: BTreeMap<Id, Message>,
    /// The digest of what each deposit held signed, as long as the message is
    /// known. One that ended before it was deposited has none.
    digests: BTreeMap<Id, [u8; 32]>,
    /// Those asked back whose computer was told so, which are listed no
    /// more.
    pub told_back: BTreeSet<Id>,
    /// The next this many deposits are refused by a limit.
    pub full: u32,
    /// Whether a read of the change feed says that something waits.
    pub told: bool,
    /// The most messages in a page, or the API's own where it is 0.
    pub page: usize,
}

impl Mailbox {
    pub(super) fn capability(&self) -> Option<MessagesCapability> {
        self.state.map(|state| MessagesCapability { state })
    }

    /// Ends what waited too long by `now`, and forgets what ended long ago.
    fn goes_by(&mut self, now: u64) {
        self.held.retain(|_, message| {
            if message.state == MessageState::Waiting && now >= message.expires {
                let over = message.expires;
                end(message, MessageState::Expired, over);
            }
            now < message.expires
        });
        self.digests.retain(|id, _| self.held.contains_key(id));
    }

    fn on(&self) -> bool {
        self.state == Some(MessagesState::On)
    }
}

/// A message as every answer but a computer's listing has it.
fn bare(message: &Message) -> Message {
    Message {
        sealed: None,
        signature: None,
        ..message.clone()
    }
}

fn read<T: serde::de::DeserializeOwned>(sent: &Sent) -> Option<T> {
    serde_json::from_slice(sent.body.as_deref()?).ok()
}

impl State {
    /// The phone's requests, which carry no token.
    pub(super) fn message_without_token(
        &mut self,
        sent: &Sent,
        parts: &[&str],
    ) -> Option<Scripted> {
        self.mailbox.goes_by(self.now);
        match (sent.method, parts) {
            (Method::Post, ["messages"]) => Some(self.deposit(sent)),
            (Method::Post, ["messages", id, "take-back"]) => Some(self.take_back(sent, id)),
            _ => None,
        }
    }

    pub(super) fn message_with_token(
        &mut self,
        sent: &Sent,
        did: Id,
        parts: &[&str],
        query: &str,
    ) -> Option<Scripted> {
        self.mailbox.goes_by(self.now);
        match (sent.method, parts) {
            (Method::Get, ["messages"]) => Some(self.messages(did, query)),
            (Method::Post, ["messages", id, "claim"]) => Some(self.claim(sent, did, id)),
            (Method::Post, ["messages", id, "refuse"]) => Some(self.refuse_message(sent, did, id)),
            _ => None,
        }
    }

    fn signed(&self, from: &Id, signed: &[u8], signature: &HybridSignature) -> bool {
        self.devices
            .get(from)
            .filter(|device| matches!(device.platform, Platform::Android | Platform::Ios))
            .is_some_and(|d| verify_hybrid(&d.certificate.dsk, signed, signature).is_ok())
    }

    /// Refuses what no message of this phone to this computer can be.
    fn between(
        &self,
        from: &Id,
        to: &Id,
        signed: &[u8],
        signature: &HybridSignature,
    ) -> Option<ErrorCode> {
        if self.removed.contains(from) || !self.devices.contains_key(from) {
            return Some(ErrorCode::DeviceRevoked);
        }
        if !self.signed(from, signed, signature) {
            return Some(ErrorCode::Unauthorized);
        }
        (self.removed.contains(to) || !self.devices.contains_key(to))
            .then_some(ErrorCode::RecipientGone)
    }

    fn new_message(&self, id: Id, from: Id, to: Id, written: u64, state: MessageState) -> Message {
        Message {
            id,
            from,
            to,
            state,
            written,
            created: self.now,
            expires: written.min(self.now) + MESSAGE_SECONDS,
            take_back: false,
            sealed: None,
            signature: None,
            parts: vec![],
            reason: None,
        }
    }

    /// The answer to a message not held that is of no time it can be of: one
    /// too old has expired, of which nothing is kept, and one written too far
    /// ahead is refused.
    fn of_another_time(
        &self,
        status: u16,
        id: Id,
        from: Id,
        to: Id,
        written: u64,
    ) -> Option<Scripted> {
        if written > self.now + AHEAD_SECONDS {
            let mut body = ErrorBody::new(ErrorCode::ClockSkew, "");
            body.time = Some(self.now);
            return Some(json(400, &body));
        }
        let expired = self.new_message(id, from, to, written, MessageState::Expired);
        (self.now >= expired.expires).then(|| json(status, &expired))
    }

    fn deposit(&mut self, sent: &Sent) -> Scripted {
        let Some(request) = read::<DepositMessage>(sent) else {
            return refuse(ErrorCode::BadRequest);
        };
        if !self.mailbox.on() {
            return refuse(ErrorCode::NotFound);
        }
        let digest = |bytes: &[u8]| -> [u8; 32] {
            use sha2::Digest;
            sha2::Sha256::digest(bytes).into()
        };
        let signed = request.signing_bytes(&Sha256::from(digest(request.sealed.as_slice())));
        if let Some(code) = self.between(&request.from, &request.to, &signed, &request.signature) {
            return refuse(code);
        }
        let digest = digest(&signed);
        if let Some(held) = self.mailbox.held.get(&request.id) {
            let same = (held.from, held.to, held.written)
                == (request.from, request.to, request.written)
                && (self.mailbox.digests.get(&request.id)).is_none_or(|held| *held == digest);
            return match same {
                true => json(201, &bare(held)),
                false => refuse(ErrorCode::BadRequest),
            };
        }
        let DepositMessage {
            id,
            from,
            to,
            written,
            ..
        } = request;
        if let Some(answer) = self.of_another_time(201, id, from, to, written) {
            return answer;
        }
        if self.mailbox.full > 0 {
            self.mailbox.full -= 1;
            return refuse(ErrorCode::RateLimited);
        }
        let mut message = self.new_message(id, from, to, written, MessageState::Waiting);
        message.sealed = Some(request.sealed);
        message.signature = Some(request.signature);
        let answer = json(201, &bare(&message));
        self.mailbox.held.insert(id, message);
        self.mailbox.digests.insert(id, digest);
        answer
    }

    fn take_back(&mut self, sent: &Sent, id: &str) -> Scripted {
        let (Some(request), Ok(id)) = (read::<TakeBackMessage>(sent), id.parse::<Id>()) else {
            return refuse(ErrorCode::BadRequest);
        };
        let signed = request.signing_bytes(&id);
        if let Some(code) = self.between(&request.from, &request.to, &signed, &request.signature) {
            return refuse(code);
        }
        if !self.mailbox.held.contains_key(&id) {
            if !self.mailbox.on() {
                return refuse(ErrorCode::NotFound);
            }
            let TakeBackMessage {
                from, to, written, ..
            } = request;
            if let Some(answer) = self.of_another_time(200, id, from, to, written) {
                return answer;
            }
            let mut message = self.new_message(id, from, to, written, MessageState::TakenBack);
            end(&mut message, MessageState::TakenBack, self.now);
            self.mailbox.held.insert(id, message);
        }
        let message = self.mailbox.held.get_mut(&id).expect("put above");
        match message.state {
            MessageState::Waiting => end(message, MessageState::TakenBack, self.now),
            MessageState::Taken => message.take_back = true,
            _ => {}
        }
        json(200, &bare(message))
    }

    fn claim(&mut self, sent: &Sent, did: Id, id: &str) -> Scripted {
        let (Some(request), Ok(id)) = (read::<ClaimMessage>(sent), id.parse::<Id>()) else {
            return refuse(ErrorCode::BadRequest);
        };
        let ClaimMessage { from, written } = request;
        if self.removed.contains(&from) || !self.devices.contains_key(&from) {
            return refuse(ErrorCode::NotFound);
        }
        if !self.mailbox.held.contains_key(&id) {
            if !self.mailbox.on() {
                return refuse(ErrorCode::NotFound);
            }
            if let Some(answer) = self.of_another_time(200, id, from, did, written) {
                return answer;
            }
            let mut message = self.new_message(id, from, did, written, MessageState::Taken);
            end(&mut message, MessageState::Taken, self.now);
            self.mailbox.held.insert(id, message);
        }
        let message = self.mailbox.held.get_mut(&id).expect("put above");
        if (message.from, message.to, message.written) != (from, did, written) {
            return refuse(ErrorCode::BadRequest);
        }
        let answer = match message.state {
            MessageState::Waiting => {
                end(message, MessageState::Taken, self.now);
                bare(message)
            }
            _ => bare(message),
        };
        if message.take_back {
            self.mailbox.told_back.insert(id);
        }
        json(200, &answer)
    }

    fn refuse_message(&mut self, sent: &Sent, did: Id, id: &str) -> Scripted {
        let Some(request) = read::<RefuseMessage>(sent) else {
            return refuse(ErrorCode::BadRequest);
        };
        if request.reason.as_slice().len() != REFUSAL_ENVELOPE_BYTES {
            return refuse(ErrorCode::BadRequest);
        }
        let held = id
            .parse::<Id>()
            .ok()
            .and_then(|id| self.mailbox.held.get_mut(&id));
        let Some(message) = held.filter(|message| message.to == did) else {
            return refuse(ErrorCode::NotFound);
        };
        if message.state == MessageState::Waiting {
            end(message, MessageState::Refused, self.now);
            message.reason = Some(request.reason);
        }
        json(200, &bare(message))
    }

    fn messages(&self, did: Id, query: &str) -> Scripted {
        let phone = |id: &Id| {
            self.devices
                .get(id)
                .is_some_and(|d| matches!(d.platform, Platform::Android | Platform::Ios))
        };
        if phone(&did) {
            let ids = query_value(query, "ids").unwrap_or_default();
            let messages = ids
                .split(',')
                .filter_map(|id| self.mailbox.held.get(&id.parse::<Id>().ok()?))
                .filter(|message| message.from == did && self.devices.contains_key(&message.to))
                .map(bare)
                .collect();
            return json(
                200,
                &MessagePage {
                    messages,
                    next: None,
                },
            );
        }
        let after = query_value(query, "after").unwrap_or_default();
        let mut messages: Vec<Message> = self
            .mailbox
            .held
            .values()
            .filter(|message| message.to == did && message.id.to_string() > after)
            .filter(|message| self.devices.contains_key(&message.from))
            .filter(|message| {
                let asked_back = message.take_back && !self.mailbox.told_back.contains(&message.id);
                message.state == MessageState::Waiting || asked_back
            })
            .cloned()
            .collect();
        messages.sort_by_key(|message| message.id.to_string());
        let most = match self.mailbox.page {
            0 => MESSAGE_PAGE_MESSAGES,
            page => page,
        };
        let next = (messages.len() > most).then(|| messages[most - 1].id);
        messages.truncate(most);
        json(200, &MessagePage { messages, next })
    }
}

/// Ends a message at `now`, from when on it is known how it ended.
fn end(message: &mut Message, state: MessageState, now: u64) {
    message.state = state;
    message.expires = now.max(message.written) + MESSAGE_RECORD_SECONDS;
    message.sealed = None;
    message.signature = None;
}
