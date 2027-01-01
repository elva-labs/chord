//! A session with negotiated direct paths. The owner polls on the deadline
//! even when neither writer is ready. Only a take hands bytes to a writer.
//! On failure cancel the link and, on the phone, queue a session probe.
//! On interruption discard the session and both writers' pending work.

use super::*;
use crate::account_crypto::relay::{Role, SEAL_OVERHEAD};
use crate::account_crypto::wire::{CloseReason, FrameHeader, FrameKind, Id, FRAME_HEADER_BYTES};
use crate::relay::direct::Message;
use crate::relay::journal::Direct;
use crate::relay::pace::BEHIND_FRAMES;
use crate::relay::records::Outgoing;
use crate::relay::resend::Sent;
use crate::relay::session::{End, Received, Session};

const CUT: Duration = Duration::from_secs(1);
const STALL: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_secs(15);
const HOST_WAIT: Duration = Duration::from_secs(30);
pub(crate) const QUIET: Duration = Duration::from_secs(15 * 60);
pub const PROBE_WAIT: Duration = Duration::from_secs(10);
const LINK_FRAMES: usize = 128;
const WAITING_BYTES: usize = 16 << 20;
const LINK_BYTES: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Path {
    Relay,
    Link,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    Silent,
    Session(End),
    /// A peer close can interrupt this end before it sends its own close.
    Finished {
        interrupted: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Joining,
    Direct,
    Leaving(Path),
    Finishing,
    Finished,
}

struct Link {
    phase: Phase,
    cut: Option<Instant>,
    peer_direct: bool,
    peer_finished: bool,
    writing: Option<Instant>,
    stalled: Option<Instant>,
    idle: Instant,
    ping: Option<(u64, Instant)>,
    pong: Option<u64>,
    reply: Option<Vec<u8>>,
}

impl Link {
    fn timeout(&self) -> Option<(Instant, Direct)> {
        [
            self.cut.map(|at| {
                (
                    at,
                    if self.phase == Phase::Joining {
                        Direct::Join
                    } else {
                        Direct::Leave
                    },
                )
            }),
            self.writing.map(|at| (at, Direct::Write)),
            self.stalled.map(|at| (at, Direct::Receipt)),
            self.ping.map(|(_, at)| (at, Direct::Pong)),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(at, _)| *at)
    }

    fn open(&self) -> bool {
        !matches!(self.phase, Phase::Finishing | Phase::Finished)
    }

    fn sending(&self) -> bool {
        matches!(self.phase, Phase::Direct | Phase::Leaving(Path::Link))
    }
}

#[derive(PartialEq, Eq)]
enum Retry {
    None,
    Queued,
    Sent,
}

struct RelayWait {
    since: Instant,
    due: Instant,
}

/// The queue has a submitted prefix in session repair and a waiting tail.
/// Replay walks the prefix in place. A requested copy takes priority over
/// that walk. There is only one possible first missing number at a time.
pub struct Paths {
    session: Session,
    waiting: VecDeque<Vec<u8>>,
    bytes: usize,
    replay: Option<u64>,
    retry: Retry,
    reply: Option<Vec<u8>>,
    link: Option<Link>,
    had_link: bool,
    last_numbered: Path,
    failed: Option<Direct>,
    ping: u64,
    uncertain: Option<Instant>,
    relay_wait: Option<RelayWait>,
    waiting_for_return: bool,
    renewing: bool,
    closing: Option<Instant>,
    close: Option<(Vec<Vec<u8>>, bool)>,
    stopped: Option<Stop>,
    // The runners drain both inboxes through a marker before allowing expiry.
    through: Option<Instant>,
}

impl Paths {
    /// Take ownership after both greetings, before queuing any more records.
    /// The caller checks directPath and hands off the greetings on the relay.
    pub fn new(session: Session) -> Self {
        assert!(session.repairing());
        Self {
            session,
            waiting: VecDeque::new(),
            bytes: 0,
            replay: None,
            retry: Retry::None,
            reply: None,
            link: None,
            had_link: false,
            last_numbered: Path::Relay,
            failed: None,
            ping: 0,
            uncertain: None,
            relay_wait: None,
            waiting_for_return: false,
            renewing: false,
            closing: None,
            close: None,
            stopped: None,
            through: None,
        }
    }

    /// Only originals waiting for their first writer move. Reservations stay
    /// with the shared replay store until both ready messages arrive.
    pub fn adopt<T: Copy + Into<Option<Id>>>(
        &mut self,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        sent: &Sent,
    ) {
        self.through = Some(self.session.started());
        outbox.retain_mut(|(to, frame)| {
            if (*to).into() == Some(self.peer())
                && FrameHeader::parse(frame).is_ok_and(|(header, _)| {
                    header.session == self.id()
                        && header.kind == FrameKind::Data
                        && header.counter & CONTROL == 0
                        && !sent.reserved(self.peer(), frame)
                })
            {
                self.bytes += frame.len();
                self.waiting.push_back(std::mem::take(frame));
                return false;
            }
            true
        });
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn take_record(&mut self) -> Option<crate::relay::direct::records::Record> {
        self.session.direct.take()
    }

    pub fn send_record(
        &mut self,
        record: &crate::relay::direct::records::Record,
        now: Instant,
    ) -> Result<(), Stop> {
        if let Some(bytes) = record.encode() {
            if self.admit(now)? {
                let frames = self.session.send_encoded(&bytes, false, now);
                self.enqueue(frames)?;
            }
        }
        Ok(())
    }

    /// Recover the session on stop for end details and a sealed close or cut.
    pub fn into_session(self) -> Session {
        self.session
    }

    fn host(&self) -> bool {
        self.session.keys().role() == Role::Host
    }

    pub fn had_link(&self) -> bool {
        self.had_link
    }

    pub fn linked(&self) -> bool {
        self.link.is_some()
    }

    pub fn failure_pending(&self) -> bool {
        self.failed.is_some()
    }

    pub(crate) fn failure_reason(&self) -> Option<Direct> {
        self.failed
    }

    pub fn direct(&self) -> bool {
        self.path() == Path::Link
    }

    pub fn take_failure(&mut self) -> bool {
        self.failed.take().is_some()
    }

    /// A missing tail is visible only once the peer checks its last number.
    /// The check already follows a second without confirmation.
    fn watch_relay(&mut self, now: Instant, progress: bool) {
        if self.host() || self.linked() {
            return;
        }
        let missing = self.session.next() <= self.session.repair.expected;
        if progress {
            self.relay_wait = None;
        }
        if missing || !self.confirmed() {
            let tail = missing && !progress && !self.session.has_gap();
            self.relay_wait.get_or_insert(RelayWait {
                since: now,
                due: now + if tail { STALL - CHECK_AFTER } else { STALL },
            });
        }
    }

    pub(crate) fn recovery_deadline(&self) -> Option<Instant> {
        self.relay_wait
            .as_ref()
            .filter(|_| !self.linked() && self.closing.is_none() && self.stopped.is_none())
            .map(|wait| wait.due)
    }

    pub(crate) fn take_stall(&mut self, drained: Instant) -> Option<Instant> {
        if drained < self.recovery_deadline()? {
            return None;
        }
        self.relay_wait.take().map(|wait| wait.since)
    }

    fn path(&self) -> Path {
        if self.link.as_ref().is_some_and(Link::sending) {
            Path::Link
        } else {
            Path::Relay
        }
    }

    fn limit(&self) -> Option<Instant> {
        if self.host() {
            // The old relay may go silent while the host gets credentials.
            // Keep a bound even if that read never finishes.
            self.session.unanswered_deadline().map(|due| {
                if self.renewing {
                    due - SILENCE + QUIET
                } else if self.had_link {
                    due - SILENCE + HOST_WAIT
                } else {
                    due
                }
            })
        } else {
            self.uncertain
        }
    }

    /// The owner drains ready writers separately. A due check waits for
    /// its own writer and need not wake a blocked connection repeatedly.
    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        let r = &self.session.repair;
        let mut due = self.session.data_deadline();
        if let Some(until) = self.closing {
            due = due.min(if self.drained() { now } else { until });
        }
        for at in [self.limit(), r.reply, r.check.filter(|at| *at > now)]
            .into_iter()
            .flatten()
        {
            due = due.min(at);
        }
        if let Some(link) = &self.link {
            if let Some((at, _)) = link.timeout() {
                due = due.min(at);
            }
            if link.ping.is_none() && link.idle > now {
                due = due.min(link.idle);
            }
        }
        self.stopped.is_none().then_some(due)
    }

    fn stop(&mut self, reason: Stop) -> Stop {
        self.stopped = Some(reason);
        self.link = None;
        self.reply = None;
        self.retry = Retry::None;
        self.replay = None;
        self.waiting.clear();
        self.bytes = 0;
        self.session.repair = Repair::default();
        reason
    }

    fn enqueue(&mut self, frames: Result<Vec<Vec<u8>>, End>) -> Result<(), Stop> {
        let frames = frames.map_err(|end| self.stop(Stop::Session(end)))?;
        self.bytes += frames.iter().map(Vec::len).sum::<usize>();
        self.waiting.extend(frames);
        Ok(())
    }

    /// False means the session is closing and did not accept the record.
    pub fn send(&mut self, record: &Outgoing, now: Instant) -> Result<bool, Stop> {
        if !self.admit(now)? {
            return Ok(false);
        }
        let frames = self.session.send(record, now);
        self.enqueue(frames)?;
        Ok(true)
    }

    fn admit(&mut self, now: Instant) -> Result<bool, Stop> {
        self.poll(now, self.through.unwrap_or(now))?;
        if self.closing.is_some() {
            return Ok(false);
        }
        // An accepted record can span many frames, including a final part
        // still in the batch. All of them must be allowed to drain.
        if self.waiting.len() > BEHIND_FRAMES || self.bytes > WAITING_BYTES {
            return Err(self.stop(Stop::Session(End::Close(CloseReason::TooLarge))));
        }
        Ok(true)
    }

    /// Stop accepting records and flush the last batch. Keep draining
    /// incoming frames and both writers until poll reports Finished.
    pub fn close(&mut self, now: Instant) -> Result<(), Stop> {
        self.poll(now, self.through.unwrap_or(now))?;
        if self.closing.is_none() {
            let frames = self.session.flush(now);
            self.enqueue(frames)?;
            self.closing = Some(now + CUT);
        }
        Ok(())
    }

    fn drained(&self) -> bool {
        self.waiting.is_empty() && self.confirmed()
    }

    /// Queue the pending receipt before the close on each open path. The
    /// relay close goes through the ordinary outbox and three-second store.
    /// A peer close that interrupted our drain leaves nothing to send.
    pub fn take_close(&mut self) -> Option<impl Iterator<Item = (Vec<u8>, Option<Message>)>> {
        let (frames, link) = self.close.take()?;
        Some(frames.into_iter().map(move |frame| {
            let copy = link.then(|| Message::Frame(frame.clone()));
            (frame, copy)
        }))
    }

    /// After delivering any final records, use this outcome for Received::end.
    pub fn stopped(&self) -> Option<Stop> {
        self.stopped
    }

    fn control(&mut self, kind: u8, number: u64) -> Vec<u8> {
        let (counter, body) = self.session.repair.control(kind, number);
        self.session.seal_at(FrameKind::Data, counter, &body)
    }

    /// Incoming events through `drained` have been handled. Only those
    /// deadlines can expire. Writer handoffs check against `now` itself.
    pub fn poll(&mut self, now: Instant, drained: Instant) -> Result<(), Stop> {
        if let Some(through) = &mut self.through {
            *through = drained;
        }
        if let Some(stop) = self.stopped {
            return Err(stop);
        }
        if self.limit().is_some_and(|at| drained >= at) {
            return Err(self.stop(Stop::Silent));
        }
        let frames = self.session.poll_data(now, drained);
        self.enqueue(frames)?;
        if let Some((at, reason)) = self.link.as_ref().and_then(Link::timeout) {
            if drained >= at {
                self.fail(reason);
            }
        }
        if let Some(until) = self.closing {
            let interrupted = !self.drained();
            if !interrupted || drained >= until {
                let link = self.link.as_ref().is_some_and(Link::open);
                let mut frames = Vec::new();
                let through = self.session.next() - 1;
                if through > 0
                    && (self.session.repair.reply.is_some()
                        || self.reply.is_some()
                        || self.link.as_ref().is_some_and(|l| l.reply.is_some()))
                {
                    frames.push(self.control(ACK, through));
                }
                frames.push(self.session.close(CloseReason::Done));
                self.close = Some((frames, link));
                return Err(self.stop(Stop::Finished { interrupted }));
            }
        }
        let next = self.session.next();
        let held = self.session.has_gap();
        if let Some((kind, n)) = self.session.repair.reply_due(next, now, held) {
            let frame = self.control(kind, n);
            // A newer reply supersedes any queued receipt or request.
            self.reply = None;
            if let Some(link) = &mut self.link {
                link.reply = None;
                if link.sending() || (kind == REQUEST && link.open()) {
                    link.reply = Some(frame.clone());
                }
            }
            // The peer can fall back before its first link frame reaches us.
            if kind == REQUEST || self.path() == Path::Relay || self.last_numbered == Path::Relay {
                self.reply = Some(frame);
            }
        }
        Ok(())
    }

    /// Both ready messages have arrived. Waiting frames stay put during
    /// the cut, including ones held back by a broker check.
    pub(in crate::relay) fn join(&mut self, now: Instant) -> Result<bool, Stop> {
        self.poll(now, now)?;
        if self.closing.is_some()
            || self.linked()
            || self.failure_pending()
            || self.replay.is_some()
        {
            return Ok(false);
        }
        self.relay_wait = None;
        self.had_link = true;
        self.link = Some(Link {
            phase: Phase::Joining,
            cut: Some(now + CUT),
            peer_direct: false,
            peer_finished: false,
            writing: None,
            stalled: None,
            idle: now + IDLE,
            ping: None,
            pong: None,
            reply: None,
        });
        if !self.confirmed() {
            self.session.repair.check = Some(now);
        }
        self.advance_cut();
        Ok(true)
    }

    fn confirmed(&self) -> bool {
        self.session.repair.retained.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn confirmed_through(&self) -> u64 {
        self.session.repair.confirmed
    }

    fn changed(&mut self) {
        let r = &mut self.session.repair;
        r.attempts = 0;
        r.last_retry = None;
    }

    fn advance_cut(&mut self) {
        if !self.confirmed() {
            return;
        }
        self.replay = None;
        if let Some(link) = &mut self.link {
            if link.phase == Phase::Joining {
                link.phase = Phase::Direct;
                link.cut = None;
                self.changed();
            }
        }
    }

    pub fn leave(&mut self, now: Instant) -> Result<(), Stop> {
        self.poll(now, self.through.unwrap_or(now))?;
        self.start_leave(now);
        Ok(())
    }

    fn start_leave(&mut self, now: Instant) {
        if let Some(link) = &mut self.link {
            if matches!(link.phase, Phase::Joining | Phase::Direct) {
                link.phase = Phase::Leaving(if link.sending() {
                    Path::Link
                } else {
                    Path::Relay
                });
                link.cut.get_or_insert(now + CUT);
                if !self.confirmed() {
                    self.session.repair.check = Some(now);
                }
            }
        }
    }

    /// Socket error, network change or sleep. A forced session end instead
    /// drops Paths altogether.
    pub fn failed(&mut self, now: Instant) -> Result<(), Stop> {
        self.poll(now, self.through.unwrap_or(now))?;
        self.fail(Direct::Lost);
        Ok(())
    }

    fn fail(&mut self, reason: Direct) {
        let Some(link) = self.link.take() else { return };
        self.failed = Some(reason);
        if !self.host() && !self.waiting_for_return {
            self.waiting_for_return = true;
            if let Some(at) = &mut self.uncertain {
                *at += QUIET - PROBE_WAIT;
            }
        }
        self.changed();
        if link.sending() {
            self.restart_replay();
        }
        let through = self.session.next() - 1;
        if through > 0 {
            self.reply = Some(self.control(ACK, through));
        }
    }

    fn restart_replay(&mut self) {
        self.retry = Retry::None;
        self.replay = self.session.repair.retained.front().map(|f| f.0);
    }

    pub fn peer(&self) -> Id {
        let ends = self.session.keys().ends();
        if self.host() {
            ends.client
        } else {
            ends.host
        }
    }

    pub fn id(&self) -> Id {
        self.session.id()
    }

    /// Only the first return can shorten a pending wait for confirmation.
    pub(crate) fn returned(&mut self, now: Instant) {
        self.waiting_for_return = false;
        if let Some(at) = &mut self.uncertain {
            *at = (*at).min(now + PROBE_WAIT);
        }
    }

    pub fn set_renewing(&mut self, renewing: bool) {
        self.renewing = renewing;
    }

    /// Only a new local host connection grants a fresh replay window.
    pub fn reconnect(&mut self, now: Instant) {
        self.session.reconnect(now);
    }

    /// Rewinding the cursor alone changes no deadlines or budgets.
    pub(in crate::relay) fn renew(&mut self, to: Option<Id>) {
        if !self.had_link || to.is_some_and(|peer| peer != self.peer()) {
            return;
        }
        if self.path() == Path::Relay {
            self.restart_replay();
        } else if self.retry == Retry::Sent {
            // Only a requested copy could have left on the old relay.
            self.retry = Retry::Queued;
        }
    }

    /// Accept frames from either path, even during a cut. The caller
    /// filters events by link generation and handles Received::end.
    pub fn receive(
        &mut self,
        path: Path,
        message: Message,
        now: Instant,
    ) -> Result<Received, Stop> {
        if let Some(stop) = self.stopped {
            return Err(stop);
        }
        self.session
            .expire(now)
            .map_err(|end| self.stop(Stop::Session(end)))?;
        let Message::Frame(frame) = message else {
            if path == Path::Link {
                self.link_control(message, now);
            }
            return Ok(Received::default());
        };
        let Ok((header, body)) = FrameHeader::parse(&frame) else {
            return Ok(Received::default());
        };
        self.frame(path, &header, body, now)
    }

    pub fn frame(
        &mut self,
        path: Path,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
    ) -> Result<Received, Stop> {
        if let Some(stop) = self.stopped {
            return Err(stop);
        }
        self.session
            .expire(now)
            .map_err(|end| self.stop(Stop::Session(end)))?;
        let seen = self.session.seen(header.counter);
        let before = self.session.repair.confirmed;
        let mut received = self.session.receive_pending(header, body, now);
        if received.opened {
            self.last_numbered = path;
        }
        if self.session.repair.confirmed > before {
            self.retry = Retry::None;
            self.uncertain = None;
            let outstanding = !self.confirmed();
            if outstanding {
                self.session.repair.restart_checks(now);
            }
            if let Some(link) = &mut self.link {
                link.stalled = (link.sending() && outstanding).then_some(now + STALL);
            }
            self.advance_cut();
        }
        self.watch_relay(
            now,
            received.delivered() || self.session.repair.confirmed > before,
        );
        if received.retry.take().is_some() {
            // A request confirms everything before the requested frame.
            let front = self.session.repair.retained.front().unwrap().0;
            if self.replay.is_none_or(|next| next > front) {
                self.retry = Retry::Queued;
            }
        }
        if received.opened && !seen {
            if let Some(link) = &mut self.link {
                if path == Path::Link {
                    link.peer_direct = true;
                } else if link.peer_direct && !link.peer_finished {
                    self.fail(Direct::Returned);
                }
            }
        }
        if let Some(end) = received.end {
            let stop = if matches!(end, End::Closed(_)) && self.closing.is_some() && !self.drained()
            {
                Stop::Finished { interrupted: true }
            } else {
                Stop::Session(end)
            };
            self.stop(stop);
        }
        Ok(received)
    }

    fn link_control(&mut self, message: Message, now: Instant) {
        let Some(link) = &mut self.link else { return };
        match message {
            Message::Ping(n) => link.pong = Some(n),
            Message::Pong(n) if link.ping.is_some_and(|p| p.0 == n) => link.ping = None,
            Message::Finish => {
                link.peer_finished = true;
                if link.phase == Phase::Finished {
                    self.link = None;
                } else {
                    self.start_leave(now);
                }
            }
            _ => {}
        }
    }

    /// The link writer finished the complete message. This does not
    /// confirm a numbered frame.
    pub fn written(&mut self, now: Instant) -> Result<(), Stop> {
        self.poll(now, self.through.unwrap_or(now))?;
        if let Some(link) = &mut self.link {
            link.writing = None;
            if link.phase == Phase::Finishing {
                link.phase = Phase::Finished;
                if link.peer_finished {
                    self.link = None;
                }
            }
        }
        Ok(())
    }

    fn next_frame(&self, path: Path, now: Instant) -> Option<Next> {
        let r = &self.session.repair;
        let reply = match path {
            Path::Relay => {
                if !self.has_budget() {
                    return None;
                }
                self.reply.as_ref()
            }
            Path::Link => self.link.as_ref()?.reply.as_ref(),
        };
        if let Some(reply) = reply {
            return Some(Next::Reply(reply.len()));
        }
        if path == self.path() && r.check.is_some_and(|at| now >= at) {
            return Some(Next::Check);
        }
        if path == Path::Relay {
            if self.retry == Retry::Queued {
                return Some(Next::Retry(r.retained.front()?.1.len()));
            }
            if let Some(n) = self.replay {
                let index = n.saturating_sub(r.retained.front()?.0) as usize;
                if let Some((_, frame)) = r.retained.get(index) {
                    return Some(Next::Replay(index, frame.len()));
                }
            }
        }
        if path != self.path()
            || self
                .link
                .as_ref()
                .is_some_and(|l| matches!(l.phase, Phase::Joining | Phase::Leaving(_)))
        {
            return None;
        }
        let size = self.waiting.front()?.len();
        let (frames, bytes) = match path {
            Path::Link => (LINK_FRAMES, LINK_BYTES),
            Path::Relay => (HOLD_FRAMES, BEHIND_BYTES),
        };
        (r.retained.len() < frames && r.bytes + size <= bytes).then_some(Next::Data(size))
    }

    /// After polling, check room for a pre-join renewal copy in the shared outbox.
    pub fn has_budget(&self) -> bool {
        !self.host() || self.session.has_budget()
    }

    /// Charge a shared copy at handoff. Its original is already retained.
    pub fn charge_copy(&mut self, frame: &[u8]) {
        self.session.repair.charge(frame);
    }

    /// Size for the pacer without expiring input still ahead of the poll marker.
    pub fn waiting(&self, now: Instant) -> Option<usize> {
        if self.deadline(now).is_none_or(|due| now >= due) {
            return None;
        }
        self.next_frame(Path::Relay, now).map(Next::size)
    }

    /// Only relay work enters the shared pacer.
    pub fn relay_waiting(&mut self, now: Instant) -> Result<Option<usize>, Stop> {
        self.poll(now, now)?;
        Ok(self.next_frame(Path::Relay, now).map(Next::size))
    }

    fn take_frame(&mut self, path: Path, now: Instant) -> Option<(Vec<u8>, Next)> {
        let next = self.next_frame(path, now)?;
        let r = &mut self.session.repair;
        let frame = match next {
            Next::Reply(_) => match path {
                Path::Relay => self.reply.take()?,
                Path::Link => self.link.as_mut()?.reply.take()?,
            },
            Next::Check => {
                let (kind, n) = r.check_due(now)?;
                if r.checks == 3 && self.had_link && !self.host() {
                    let wait = if self.waiting_for_return {
                        QUIET
                    } else {
                        PROBE_WAIT
                    };
                    self.uncertain.get_or_insert(now + wait);
                }
                self.control(kind, n)
            }
            Next::Retry(_) => {
                self.retry = Retry::Sent;
                r.retained.front()?.1.clone()
            }
            Next::Replay(index, _) => {
                let (n, frame) = &r.retained[index];
                self.replay = (*n < r.highest).then_some(n + 1);
                let frame = frame.clone();
                r.restart_checks(now);
                frame
            }
            Next::Data(size) => {
                let frame = self.waiting.pop_front()?;
                self.bytes -= size;
                let (header, _) = FrameHeader::parse(&frame).expect("a sealed session frame");
                r.submitted(header.counter, &frame, now);
                if path == Path::Link {
                    self.link.as_mut()?.stalled.get_or_insert(now + STALL);
                }
                frame
            }
        };
        if path == Path::Relay {
            self.session.repair.charge(&frame);
        }
        Some((frame, next))
    }

    /// Call only with a writer slot in hand. A failed or partial write
    /// still counts as a submission.
    pub(in crate::relay) fn submit_relay(
        &mut self,
        now: Instant,
        sent: &mut Sent,
    ) -> Result<Option<Vec<u8>>, Stop> {
        self.poll(now, now)?;
        let Some((frame, next)) = self.take_frame(Path::Relay, now) else {
            return Ok(None);
        };
        if matches!(next, Next::Data(_) | Next::Replay(..)) {
            self.watch_relay(now, false);
        }
        if !self.had_link && !matches!(next, Next::Retry(_)) {
            sent.sent(now, self.peer(), &frame);
        }
        Ok(Some(frame))
    }

    pub fn take_link(&mut self, now: Instant) -> Result<Option<Message>, Stop> {
        self.poll(now, now)?;
        let Some(link) = &mut self.link else {
            return Ok(None);
        };
        if link.writing.is_some() || !link.open() {
            return Ok(None);
        }
        let message =
            if matches!(link.phase, Phase::Leaving(_)) && self.session.repair.retained.is_empty() {
                link.phase = Phase::Finishing;
                if let Some(reply) = link.reply.take() {
                    self.reply = Some(reply);
                }
                self.changed();
                Message::Finish
            } else if let Some(n) = link.pong.take() {
                Message::Pong(n)
            } else if let Some((frame, _)) = self.take_frame(Path::Link, now) {
                Message::Frame(frame)
            } else {
                let link = self.link.as_mut().unwrap();
                if now < link.idle || link.ping.is_some() {
                    return Ok(None);
                }
                self.ping += 1;
                link.ping = Some((self.ping, now + STALL));
                Message::Ping(self.ping)
            };
        let link = self.link.as_mut().unwrap();
        link.idle = now + IDLE;
        link.writing = Some(now + STALL);
        Ok(Some(message))
    }
}

enum Next {
    Reply(usize),
    Check,
    Retry(usize),
    Replay(usize, usize),
    Data(usize),
}

impl Next {
    fn size(self) -> usize {
        match self {
            Self::Reply(n) | Self::Retry(n) | Self::Replay(_, n) | Self::Data(n) => n,
            Self::Check => FRAME_HEADER_BYTES + 9 + SEAL_OVERHEAD,
        }
    }
}

#[cfg(test)]
mod model;
#[cfg(test)]
mod review;
#[cfg(test)]
mod tests;
