//! The mailbox of the fake API, answering as the design's section "Requests
//! about a message" describes. A test shapes it with the fields of
//! [`Mailbox`].

use std::collections::{BTreeMap, BTreeSet};

use super::server::{json, query_value, refuse, State};
use super::{Method, Scripted, Sent, BASE};
use crate::account_crypto::hybrid::verify_hybrid;
use crate::account_crypto::wire::{
    ClaimMessage, DepositMessage, Download, ErrorBody, ErrorCode, HybridSignature, Id, Message,
    MessagePage, MessageState, MessagesCapability, MessagesState, PartUpload, Platform,
    RefuseMessage, Sha256, TakeBackMessage, Upload, MESSAGE_BYTES, MESSAGE_ENVELOPE_BYTES,
    MESSAGE_PAGE_MESSAGES, MESSAGE_PARTS, MESSAGE_PART_BYTES, MESSAGE_SECONDS,
    REFUSAL_ENVELOPE_BYTES,
};

/// How long the account knows how a message ended, in seconds.
const MESSAGE_RECORD_SECONDS: u64 = 30 * 24 * 60 * 60;

/// How far ahead of the service's clock a message may say it was written.
const AHEAD_SECONDS: u64 = 24 * 60 * 60;

/// How long before its time runs out a message can no more than expire, in
/// seconds.
const CLOSING_SECONDS: u64 = 75;

/// The bytes of an envelope around its ciphertext.
const ENVELOPE_OVERHEAD: usize = 45;

/// How long an address to put a part to works, and one to read it from, in
/// seconds.
const PUT_SECONDS: u64 = 15 * 60;
const READ_SECONDS: u64 = 2 * 60;

/// What the fake keeps of messages.
#[derive(Default)]
pub struct Mailbox {
    /// What `GET /v1/account` says of the mailbox: nothing, as a service
    /// without one does, unless a test sets it.
    pub state: Option<MessagesState>,
    /// Whether it takes messages with parts.
    pub parts: bool,
    /// The messages held. One that arrives or waits has its envelope,
    /// signature and parts.
    pub held: BTreeMap<Id, Message>,
    /// The digest of what each deposit held signed, as long as the message is
    /// known. One that ended before it was deposited has none.
    digests: BTreeMap<Id, [u8; 32]>,
    /// Those asked back whose computer was told so, which are listed no
    /// more.
    pub told_back: BTreeSet<Id>,
    /// The next this many deposits are refused by a limit.
    pub full: u32,
    /// The next this many deposits of a message that arrives, sent again,
    /// are refused by a limit.
    pub repeated: u32,
    /// The seconds a limit names to wait.
    pub retry_after: Option<u64>,
    /// The parts in the storage, by the message and the number of the part.
    /// A test takes one out or changes it.
    pub objects: BTreeMap<(Id, u32), Vec<u8>>,
    /// Whether a read of the change feed says that something waits.
    pub told: bool,
    /// The most messages in a page, or the API's own where it is 0.
    pub page: usize,
}

impl Mailbox {
    pub(super) fn capability(&self) -> Option<MessagesCapability> {
        let parts = self.parts;
        self.state.map(|state| MessagesCapability { state, parts })
    }

    /// Ends what waited too long by `now`, and forgets what ended long ago.
    fn goes_by(&mut self, now: u64) {
        self.held.retain(|_, message| {
            if is_open(message) && now >= message.expires {
                let over = message.expires;
                end(message, MessageState::Expired, over);
            }
            now < message.expires
        });
        self.digests.retain(|id, _| self.held.contains_key(id));
        self.clear();
    }

    /// Deletes the parts of messages that ended.
    fn clear(&mut self) {
        let held = &self.held;
        self.objects
            .retain(|(id, _), _| held.get(id).is_some_and(is_open));
    }

    /// The numbers of the parts of `message` that are not in the storage.
    fn missing(&self, message: &Message) -> Vec<u32> {
        (1..)
            .zip(&message.parts)
            .map(|(part, _)| part)
            .filter(|part| !self.objects.contains_key(&(message.id, *part)))
            .collect()
    }

    /// Lets each message wait whose parts are all there, as the service does
    /// by itself after a while.
    pub fn look(&mut self) {
        let all: Vec<Id> = (self.held.values())
            .filter(|message| message.state == MessageState::Arriving)
            .filter(|message| self.missing(message).is_empty())
            .map(|message| message.id)
            .collect();
        for id in all {
            self.held.get_mut(&id).expect("listed above").state = MessageState::Waiting;
        }
    }

    fn limited(&self) -> Scripted {
        let mut body = ErrorBody::new(ErrorCode::RateLimited, "");
        body.retry_after = self.retry_after;
        json(ErrorCode::RateLimited.status(), &body)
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
        parts: vec![],
        part_sizes: vec![],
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
            (Method::Get, ["messages", id, "parts", part]) => Some(self.part(did, id, part)),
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
            part_sizes: vec![],
            uploads: vec![],
            reason: None,
        }
    }

    /// The storage's side of an address handed out for a part.
    pub(super) fn part_object(
        &mut self,
        sent: &Sent,
        parts: &[&str],
        query: &str,
    ) -> Option<Scripted> {
        let ["", "parts", id, part] = parts else {
            return None;
        };
        let (Ok(id), Ok(part)) = (id.parse::<Id>(), part.parse::<u32>()) else {
            return Some(Ok((400, vec![])));
        };
        let until = query_value(query, "until").and_then(|until| until.parse().ok());
        if until.is_none_or(|until: u64| self.now >= until) {
            return Some(Ok((403, vec![])));
        }
        Some(match sent.method {
            Method::Get => match self.mailbox.objects.get(&(id, part)) {
                Some(bytes) => Ok((200, bytes.clone())),
                None => Ok((404, vec![])),
            },
            Method::Put => {
                let body = sent.body.clone().unwrap_or_default();
                let signed = sent.header("x-amz-checksum-sha256");
                if signed != Some(&Sha256::from(digest(&body)).to_string()) {
                    return Some(Ok((400, vec![])));
                }
                // One that comes after the message ended is deleted again.
                if self.mailbox.held.get(&id).is_some_and(is_open) {
                    self.mailbox.objects.insert((id, part), body);
                }
                Ok((200, vec![]))
            }
            _ => Ok((405, vec![])),
        })
    }

    /// An arriving message with an address for each part that is missing.
    fn with_uploads(&self, message: &Message) -> Message {
        let uploads = self.mailbox.missing(message).into_iter().map(|part| {
            let at = part as usize - 1;
            let headers = [
                (
                    "content-length".to_owned(),
                    message.part_sizes[at].to_string(),
                ),
                (
                    "x-amz-checksum-sha256".to_owned(),
                    message.parts[at].to_string(),
                ),
            ];
            let expires = self.now + PUT_SECONDS;
            let upload = Upload {
                url: format!("{BASE}/parts/{}/{part}?until={expires}", message.id),
                headers: headers.into(),
                expires,
            };
            PartUpload { part, upload }
        });
        Message {
            uploads: uploads.collect(),
            ..bare(message)
        }
    }

    fn part(&self, did: Id, id: &str, part: &str) -> Scripted {
        let named = id.parse::<Id>().ok().zip(part.parse::<usize>().ok());
        let found = named.and_then(|(id, part)| {
            let message = self.mailbox.held.get(&id)?;
            let known = message.to == did && self.devices.contains_key(&message.from);
            let waits = known && message.state == MessageState::Waiting;
            (waits && (1..=message.parts.len()).contains(&part)).then_some((id, part))
        });
        let Some((id, part)) = found else {
            return refuse(ErrorCode::NotFound);
        };
        let expires = self.now + READ_SECONDS;
        let url = format!("{BASE}/parts/{id}/{part}?until={expires}");
        json(200, &Download { url, expires })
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
        if let Some(code) = unfit(&request, self.mailbox.parts) {
            return refuse(code);
        }
        let signed = request.signing_bytes(&Sha256::from(digest(request.sealed.as_slice())));
        if let Some(code) = self.between(&request.from, &request.to, &signed, &request.signature) {
            return refuse(code);
        }
        let digest = digest(&signed);
        if let Some(held) = self.mailbox.held.get_mut(&request.id) {
            let same = (held.from, held.to, held.written)
                == (request.from, request.to, request.written)
                && (self.mailbox.digests.get(&request.id)).is_none_or(|held| *held == digest);
            if !same {
                return refuse(ErrorCode::BadRequest);
            }
            if held.state != MessageState::Arriving {
                return json(201, &bare(held));
            }
            if is_closing(held, self.now) {
                finish(held, MessageState::Expired, self.now);
                let answer = json(201, &bare(held));
                self.mailbox.clear();
                return answer;
            }
            if self.mailbox.repeated > 0 {
                self.mailbox.repeated -= 1;
                return self.mailbox.limited();
            }
            let held = self.mailbox.held[&request.id].clone();
            if self.mailbox.missing(&held).is_empty() {
                self.mailbox.look();
                return json(201, &bare(&self.mailbox.held[&request.id]));
            }
            return json(201, &self.with_uploads(&held));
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
        let mut message = self.new_message(id, from, to, written, MessageState::Waiting);
        if is_closing(&message, self.now) {
            finish(&mut message, MessageState::Expired, self.now);
            let answer = json(201, &message);
            self.mailbox.held.insert(id, message);
            return answer;
        }
        if self.mailbox.full > 0 {
            self.mailbox.full -= 1;
            return self.mailbox.limited();
        }
        message.sealed = Some(request.sealed);
        message.signature = Some(request.signature);
        let answer = if request.parts.is_empty() {
            json(201, &bare(&message))
        } else {
            message.state = MessageState::Arriving;
            message.parts = request.parts;
            message.part_sizes = request.part_sizes;
            json(201, &self.with_uploads(&message))
        };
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
            let message = self.new_message(id, from, to, written, MessageState::Waiting);
            self.mailbox.held.insert(id, message);
        }
        let message = self.mailbox.held.get_mut(&id).expect("put above");
        match message.state {
            MessageState::Arriving | MessageState::Waiting => {
                finish(message, MessageState::TakenBack, self.now)
            }
            MessageState::Taken => message.take_back = true,
            _ => {}
        }
        let answer = json(200, &bare(message));
        self.mailbox.clear();
        answer
    }

    fn claim(&mut self, sent: &Sent, did: Id, id: &str) -> Scripted {
        let (Some(request), Ok(id)) = (read::<ClaimMessage>(sent), id.parse::<Id>()) else {
            return refuse(ErrorCode::BadRequest);
        };
        let ClaimMessage {
            from,
            written,
            parts_read,
        } = request;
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
            let message = self.new_message(id, from, did, written, MessageState::Waiting);
            self.mailbox.held.insert(id, message);
        }
        let message = self.mailbox.held.get_mut(&id).expect("put above");
        if (message.from, message.to, message.written) != (from, did, written) {
            return refuse(ErrorCode::BadRequest);
        }
        // One whose computer has not read its parts stays as it is.
        let unread = !message.parts.is_empty() && !parts_read;
        if is_open(message) && (!unread || is_closing(message, self.now)) {
            finish(message, MessageState::Taken, self.now);
        }
        let answer = bare(message);
        if message.take_back {
            self.mailbox.told_back.insert(id);
        }
        self.mailbox.clear();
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
        if is_open(message) {
            finish(message, MessageState::Refused, self.now);
            message.reason = (message.state == MessageState::Refused).then_some(request.reason);
        }
        let answer = json(200, &bare(message));
        self.mailbox.clear();
        answer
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
        let collects_parts = (self.devices.get(&did))
            .is_some_and(|device| device.collects_messages && device.collects_parts);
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
            .filter(|message| message.parts.is_empty() || collects_parts)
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
    message.parts.clear();
    message.part_sizes.clear();
}

fn is_open(message: &Message) -> bool {
    matches!(
        message.state,
        MessageState::Arriving | MessageState::Waiting
    )
}

fn is_closing(message: &Message, now: u64) -> bool {
    is_open(message) && now + CLOSING_SECONDS >= message.expires
}

/// Ends an open message as `state`, or as expired where its time is about to
/// run out.
fn finish(message: &mut Message, state: MessageState, now: u64) {
    if is_closing(message, now) {
        return end(message, MessageState::Expired, message.expires);
    }
    end(message, state, now);
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

/// Why the envelopes of a deposit are none the service takes.
fn unfit(request: &DepositMessage, takes_parts: bool) -> Option<ErrorCode> {
    let (hashes, sizes) = (&request.parts, &request.part_sizes);
    let sealed = request.sealed.as_slice().len();
    if sealed > MESSAGE_ENVELOPE_BYTES {
        return Some(ErrorCode::TooLarge);
    }
    if hashes.len() != sizes.len() || (!takes_parts && !hashes.is_empty()) {
        return Some(ErrorCode::BadRequest);
    }
    if hashes.len() > MESSAGE_PARTS || sizes.iter().any(|size| *size > MESSAGE_PART_BYTES) {
        return Some(ErrorCode::TooLarge);
    }
    if sizes.iter().any(|size| *size < ENVELOPE_OVERHEAD as u64) {
        return Some(ErrorCode::BadRequest);
    }
    let whole = sizes.iter().sum::<u64>() + sealed as u64;
    (whole > MESSAGE_BYTES).then_some(ErrorCode::TooLarge)
}
