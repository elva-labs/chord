//! A sealed session between two devices once the handshake is done: its
//! records go out batched into frames, sealed with the counter of their
//! direction, and come in opened, put back in order and read. It takes the
//! time from its caller and never reads a clock, so its timing is driven by
//! whoever runs it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::account_crypto::relay::{PendingOpen, Role, SessionKeys};
use crate::account_crypto::wire::{
    CloseReason, FrameHeader, FrameKind, Id, SigningPublicKey, MAX_RECORD_BYTES,
};

use super::batch::Batcher;
use super::order::Reorder;
use super::pace::{BEHIND_BYTES, BEHIND_FRAMES};
use super::records::{data_plaintext, Incoming, Outgoing, Unpacker};
use super::repair::{Repair, CONTROL};

// A caller can start a large upload as soon as its answer arrives.
// A receipt waiting behind that upload may miss the host's deadline.
fn is_answer(record: &Incoming) -> bool {
    #[derive(serde::Deserialize)]
    struct Answer {
        #[serde(rename = "id")]
        _id: serde::de::IgnoredAny,
    }
    matches!(record, Incoming::Line(line) if serde_json::from_str::<Answer>(line).is_ok())
}

/// How long a session lasts before the client must open another.
pub const SESSION_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// The most frames a direction of a session sends.
pub const SESSION_FRAMES: u64 = 1 << 32;

/// How long a client waits for the `accept` to its `open`.
pub const ACCEPT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a host remembers the session ids a device opened with.
pub const SEEN_OPENS: Duration = Duration::from_secs(4 * 60);

/// Why a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The other side closed it, for this reason.
    Closed(CloseReason),
    /// This side ends it, and sends [`Session::close`] with this reason.
    Close(CloseReason),
}

/// What a frame a session read delivered: whether it opened with the
/// session's keys, its records, and the session's end when the frames
/// delivered end it, after those records. A frame that opens may deliver
/// nothing, as one ahead of a gap or a part of a record split across
/// frames.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Received {
    pub opened: bool,
    pub fresh: bool,
    /// A sealed frame the peer requested again.
    pub retry: Option<Vec<u8>>,
    pub incoming: Vec<Incoming>,
    pub end: Option<End>,
}

impl Received {
    /// A numbered frame reached the ordered stream. Controls have a separate count.
    pub(crate) fn delivered(&self) -> bool {
        self.opened && self.fresh
    }
}

/// A session with its keys.
pub struct Session {
    keys: SessionKeys,
    started: Instant,
    /// The counter of the last frame sent.
    sent: u64,
    pub(super) repair: Repair,
    batcher: Batcher,
    reorder: Reorder<(FrameKind, Zeroizing<Vec<u8>>)>,
    unpacker: Unpacker,
    pub(super) direct: Option<super::direct::records::Record>,
    /// Whether a `data` frame from the other side has opened. A host sends
    /// nothing before, since its first frame could overtake the `accept`.
    heard: bool,
    /// Frames' records a host made before it heard from the client, at
    /// most [`BEHIND_FRAMES`] of them and [`BEHIND_BYTES`] together.
    held_back: Vec<Vec<u8>>,
    held_back_bytes: usize,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("keys", &self.keys)
            .field("sent", &self.sent)
            .finish_non_exhaustive()
    }
}

impl Session {
    pub fn new(keys: SessionKeys, now: Instant) -> Self {
        Session {
            keys,
            started: now,
            sent: 0,
            repair: Repair::default(),
            batcher: Batcher::default(),
            reorder: Reorder::default(),
            unpacker: Unpacker::default(),
            direct: None,
            heard: false,
            held_back: Vec::new(),
            held_back_bytes: 0,
        }
    }

    pub fn awaiting_local_greeting(&self) -> bool {
        self.repair
            .awaiting_greeting(self.keys.role() == Role::Client)
    }

    pub(crate) fn awaiting_direct_reply(&self) -> bool {
        self.repair.awaiting_direct_reply()
    }

    pub fn direct_outcome(&self) -> super::journal::Direct {
        use super::journal::Direct;
        if self.negotiated() {
            Direct::Negotiated
        } else if self.repairing() {
            Direct::NoPath
        } else {
            Direct::NoRepair
        }
    }

    pub fn negotiated(&self) -> bool {
        self.repair.direct()
    }

    pub(super) fn started(&self) -> Instant {
        self.started
    }

    pub fn last_number(&self) -> u64 {
        self.sent
    }

    pub fn id(&self) -> Id {
        self.keys.ends().session
    }

    /// A fixed diagnostic category containing no peer or record data.
    pub fn end_detail(&self, end: End, now: Instant) -> &'static str {
        match end {
            End::Close(CloseReason::Gap)
                if self.reorder.deadline().is_some_and(|due| now >= due) =>
            {
                "gap-deadline-2s"
            }
            End::Close(CloseReason::Gap) => "gap-limit-256-frames",
            End::Close(CloseReason::Expired) if now >= self.started + SESSION_LIFETIME => {
                "session-lifetime-24h"
            }
            End::Close(CloseReason::Expired) => "session-frame-limit",
            End::Close(CloseReason::TooLarge) => "record-or-frame-size-limit",
            End::Close(_) => "local-close",
            End::Closed(_) => "peer-close",
        }
    }

    pub fn keys(&self) -> &SessionKeys {
        &self.keys
    }

    /// Takes a record and returns the frames to publish now.
    pub fn send(&mut self, record: &Outgoing, now: Instant) -> Result<Vec<Vec<u8>>, End> {
        if let Outgoing::Message(line) = record {
            self.repair.greeting(self.keys.role() == Role::Client, line);
        }
        self.send_encoded(&record.encode(), record.streamed(), now)
    }

    pub(super) fn send_encoded(
        &mut self,
        encoded: &[u8],
        streamed: bool,
        now: Instant,
    ) -> Result<Vec<Vec<u8>>, End> {
        if encoded.len() > MAX_RECORD_BYTES {
            return Err(End::Close(CloseReason::TooLarge));
        }
        self.expire(now)?;
        let records = self.batcher.push_encoded(encoded, streamed, now);
        self.frames(records)
    }

    /// The frames due at `now`, or why the session ends: a gap that did
    /// not fill, or the session's day.
    pub fn poll(&mut self, now: Instant) -> Result<Vec<Vec<u8>>, End> {
        self.poll_through(now, now)
    }

    pub(crate) fn poll_through(
        &mut self,
        now: Instant,
        drained: Instant,
    ) -> Result<Vec<Vec<u8>>, End> {
        let mut frames = self.poll_data(now, drained)?;
        if let Some((counter, body)) = self.repair.poll(self.reorder.next(), now) {
            frames.push(self.seal_at(FrameKind::Data, counter, &body));
        }
        Ok(frames)
    }

    pub(super) fn poll_data(
        &mut self,
        now: Instant,
        drained: Instant,
    ) -> Result<Vec<Vec<u8>>, End> {
        self.expire(now)?;
        self.reorder
            .check(drained)
            .map_err(|_| End::Close(CloseReason::Gap))?;
        let records = self.batcher.poll(now);
        self.frames(records)
    }

    pub(super) fn flush(&mut self, now: Instant) -> Result<Vec<Vec<u8>>, End> {
        let records = self.batcher.flush(now);
        self.frames(records)
    }

    pub(super) fn next(&self) -> u64 {
        self.reorder.next()
    }

    pub(super) fn seen(&self, counter: u64) -> bool {
        self.reorder.seen(counter)
    }

    pub(crate) fn has_gap(&self) -> bool {
        self.reorder.deadline().is_some()
    }

    /// When [`Session::poll`] next has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        let deadline = self.data_deadline();
        Some(
            self.repair
                .deadline()
                .map_or(deadline, |at| deadline.min(at)),
        )
    }

    pub(super) fn data_deadline(&self) -> Instant {
        let mut deadline = self.started + SESSION_LIFETIME;
        if let Some(gap) = self.reorder.deadline() {
            deadline = deadline.min(gap);
        }
        if self.may_send() {
            if !self.held_back.is_empty() {
                return self.started;
            }
            if let Some(batch) = self.batcher.deadline() {
                deadline = deadline.min(batch);
            }
        }
        deadline
    }

    /// Reads a `data` or `close` frame of this session. A frame that does
    /// not open, one already delivered, and a `close` in clear are dropped
    /// without a word. The records delivered come with the session's end
    /// when the frames delivered end it.
    pub fn receive(&mut self, header: &FrameHeader, body: &[u8], now: Instant) -> Received {
        self.receive_inner(header, body, now, false)
    }

    pub(super) fn receive_pending(
        &mut self,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
    ) -> Received {
        self.receive_inner(header, body, now, true)
    }

    fn receive_inner(
        &mut self,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
        draining: bool,
    ) -> Received {
        let mut received = Received::default();
        if header.session != self.id() || header.counter == 0 {
            return received;
        }
        if !matches!(header.kind, FrameKind::Data | FrameKind::Close) {
            return received;
        }
        let Ok(plaintext) = self.keys.open(header, body) else {
            return received;
        };
        if header.counter & CONTROL != 0 {
            if header.kind == FrameKind::Data {
                let before = self.repair.received();
                received.retry = self.repair.receive(header.counter, &plaintext, now);
                received.fresh = self.repair.received() > before;
            }
            // Controls never count as a reply to a peer liveness probe.
            return received;
        }
        received.opened = true;
        let frame = (header.kind, plaintext);
        let ordered = if draining {
            self.reorder.receive_pending(header.counter, frame, now)
        } else {
            self.reorder.receive(header.counter, frame, now)
        };
        let due = match ordered {
            Ok(due) => due,
            Err(_) => {
                received.end = Some(End::Close(CloseReason::Gap));
                return received;
            }
        };
        // An upload can occupy the reverse queue ahead of its ACKs.
        // Only newly delivered counters prove progress.
        if !due.is_empty() {
            received.fresh = true;
            self.repair.progress(now);
        }
        for (kind, plaintext) in due {
            if kind == FrameKind::Close {
                let reason = plaintext
                    .first()
                    .copied()
                    .map_or(CloseReason::Done, CloseReason::from);
                received.end = Some(End::Closed(reason));
                break;
            }
            self.heard = true;
            let direct = (draining && self.repair.direct()).then_some(&mut self.direct);
            match self.unpacker.read_with(&plaintext, direct) {
                Ok(incoming) => received.incoming.extend(incoming),
                Err(reason) => {
                    received.end = Some(End::Close(reason));
                    break;
                }
            }
        }
        if let Some(Incoming::Line(line)) = received.incoming.first() {
            self.repair.greeting(self.keys.role() == Role::Host, line);
        }
        if header.kind == FrameKind::Data {
            self.repair
                .data(header.counter, header.counter >= self.reorder.next(), now);
            if self.keys.role() == Role::Client && received.incoming.iter().any(is_answer) {
                self.repair.ack_now(now);
            }
        }
        received
    }

    pub fn sibling_progress(&mut self, now: Instant) {
        self.repair.sibling(now);
    }

    pub fn reconnect(&mut self, now: Instant) {
        self.repair.reconnect(now);
    }

    pub fn cut(mut self) -> Cut {
        Cut {
            frame: self.close(CloseReason::Expired),
            until: self.started + SESSION_LIFETIME,
            keys: self.keys,
        }
    }

    /// Host publication limit while ordered data is unconfirmed.
    pub fn unanswered_deadline(&self) -> Option<Instant> {
        self.repair.unanswered()
    }

    pub fn has_budget(&self) -> bool {
        self.repair.has_budget()
    }

    pub(crate) fn repairing(&self) -> bool {
        self.repair.enabled()
    }

    /// Retain ciphertext from actual publication, after pacing. Retries and
    /// renewal duplicates do not occupy additional space.
    pub fn published(&mut self, header: &FrameHeader, frame: &[u8], now: Instant) {
        if header.session == self.id() && header.kind == FrameKind::Data {
            self.repair.published(header.counter, frame, now);
        }
    }

    /// The sealed `close` this side sends to end the session.
    pub fn close(&mut self, reason: CloseReason) -> Vec<u8> {
        self.sent += 1;
        self.seal(FrameKind::Close, &[reason.into()])
    }

    fn may_send(&self) -> bool {
        self.keys.role() == Role::Client || self.heard
    }

    pub(super) fn expire(&self, now: Instant) -> Result<(), End> {
        if now.duration_since(self.started) >= SESSION_LIFETIME {
            return Err(End::Close(CloseReason::Expired));
        }
        Ok(())
    }

    /// The frames of `records` and of those held back. A host that has not
    /// heard from the client holds them instead, and ends the session
    /// rather than hold more than [`BEHIND_FRAMES`] or [`BEHIND_BYTES`].
    fn frames(&mut self, records: Vec<Vec<u8>>) -> Result<Vec<Vec<u8>>, End> {
        self.held_back_bytes += records.iter().map(Vec::len).sum::<usize>();
        self.held_back.extend(records);
        if !self.may_send() {
            if self.held_back.len() > BEHIND_FRAMES || self.held_back_bytes > BEHIND_BYTES {
                self.held_back = Vec::new();
                self.held_back_bytes = 0;
                return Err(End::Close(CloseReason::TooLarge));
            }
            return Ok(Vec::new());
        }
        self.held_back_bytes = 0;
        let records = std::mem::take(&mut self.held_back);
        let mut frames = Vec::with_capacity(records.len());
        for records in records {
            // The last counter of a direction is kept for its `close`.
            if self.sent + 1 >= SESSION_FRAMES {
                return Err(End::Close(CloseReason::Expired));
            }
            self.sent += 1;
            frames.push(self.seal(FrameKind::Data, &data_plaintext(&records)));
        }
        Ok(frames)
    }

    fn seal(&self, kind: FrameKind, plaintext: &[u8]) -> Vec<u8> {
        self.seal_at(kind, self.sent, plaintext)
    }

    pub(super) fn seal_at(&self, kind: FrameKind, counter: u64, plaintext: &[u8]) -> Vec<u8> {
        let header = FrameHeader {
            kind,
            session: self.id(),
            counter,
        };
        header
            .frame(&self.keys.seal(&header, plaintext))
            .expect("a frame's records fit in a frame")
    }
}

/// A client's session between its `open` and the host's `accept`.
#[derive(Debug)]
pub struct Opening {
    pending: PendingOpen,
    sent_at: Instant,
}

impl Opening {
    pub fn new(pending: PendingOpen, sent_at: Instant) -> Self {
        Opening { pending, sent_at }
    }

    pub fn id(&self) -> Id {
        self.pending.ends().session
    }

    /// When the client gives the session up for want of an `accept`.
    pub fn deadline(&self) -> Instant {
        self.sent_at + ACCEPT_TIMEOUT
    }

    /// The session, from the host's `accept`, checked with the DSK in the
    /// host's verified certificate.
    pub fn finish(
        self,
        host_dsk: &SigningPublicKey,
        accept: &[u8],
        now: Instant,
    ) -> Result<(Session, crate::account_crypto::relay::Accepted), crate::account_crypto::Error>
    {
        let (keys, accepted) = self.pending.finish(host_dsk, accept)?;
        Ok((Session::new(keys, now), accepted))
    }
}

/// The frame of an `open` or an `accept`: counter 0, the session's id.
pub fn handshake_frame(kind: FrameKind, session: Id, body: &[u8]) -> Vec<u8> {
    FrameHeader {
        kind,
        session,
        counter: 0,
    }
    .frame(body)
    .expect("a handshake fits in a frame")
}

/// A host's refusal of an `open` before there are keys: a `close` with
/// counter 0 and the reason in clear. A client reads it as advice only.
pub fn refusal_frame(session: Id, reason: CloseReason) -> Vec<u8> {
    FrameHeader {
        kind: FrameKind::Close,
        session,
        counter: 0,
    }
    .frame(&[reason.into()])
    .expect("a refusal fits in a frame")
}

/// The session ids a host has taken an `open` with, per device, for
/// [`SEEN_OPENS`], so that an `open` sent again is refused.
#[derive(Debug, Default)]
pub struct SeenOpens {
    seen: HashMap<(Id, Id), Instant>,
}

impl SeenOpens {
    /// Notes `session` from `device`, and says whether it is new.
    pub fn first(&mut self, device: Id, session: Id, now: Instant) -> bool {
        self.seen
            .retain(|_, at| now.duration_since(*at) < SEEN_OPENS);
        match self.seen.entry((device, session)) {
            std::collections::hash_map::Entry::Occupied(_) => false,
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(now);
                true
            }
        }
    }
}

/// Only the sealed end and the keys to authenticate a returning peer survive.
pub struct Cut {
    pub frame: Vec<u8>,
    pub until: Instant,
    keys: SessionKeys,
}

impl Cut {
    pub fn id(&self) -> Id {
        self.keys.ends().session
    }

    pub fn authentic(&self, header: &FrameHeader, body: &[u8]) -> bool {
        header.session == self.id() && self.keys.open(header, body).is_ok()
    }
}
