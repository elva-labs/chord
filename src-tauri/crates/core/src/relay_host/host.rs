//! A host's side of the relay while it is connected: who may open it, the
//! `here` it answers with, the handshake it accepts, and the sealed
//! sessions it holds. It takes every time from its caller and does no I/O:
//! what it hears goes in, and what to publish and what to hand the hub
//! come out, so its runner and its tests drive it alike.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chord_link::relay_client::answering::{Checks, NoRecords, Opening};

use crate::account_crypto::relay::{sign_here, verify_here, Here, ProtocolRange};
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    here_flags, CloseReason, FrameHeader, FrameKind, Id, RemovalHead, SigningPublicKey, Topic,
    NO_SESSION,
};
use crate::relay::direct::driver::{Change, Driver};
use crate::relay::journal::{Direct, Event as Recorded};
use crate::relay::order::HOLD_FRAMES;
use crate::relay::owner::Owner;
use crate::relay::pace::{Pacer, BEHIND_BYTES};
use crate::relay::paths::{Path, Stop};
use crate::relay::records::Outgoing;
use crate::relay::resend::Sent;
use crate::relay::session::{refusal_frame, End, SeenOpens, Session};

use super::bridge::{incoming_line, outgoing};
use super::{Identity, Peers};

/// What the host asks its runner to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// Publish a frame to one device, or to every device of the account.
    Publish {
        to: Option<Id>,
        frame: Vec<u8>,
    },
    /// A session was accepted: join a client of the hub for it.
    Attach {
        peer: crate::caller::RelayDevice,
        session: Id,
    },
    /// Lines of Chord's protocol from the session's client, for the hub.
    Lines {
        session: Id,
        lines: Vec<String>,
    },
    /// The session ended: the hub's client for it leaves.
    Detach {
        session: Id,
        end: Recorded,
    },
    Silent(Id),
    /// A device said, in a `here` that verified, that it holds a head of
    /// the removal log this host does not: one beyond this host's, or one
    /// whose hash is not that of this host's statement at its `seq`. Read
    /// the log again, wanting that head.
    ReadRemovals {
        from: Id,
        head: RemovalHead,
    },
    /// The API nudged: read the device list and the removals again.
    ReadDevices,
}

/// A greeting or identity lookup has a short lifetime. An update can
/// take the caller's full five minutes before its answer goes out.
const GREETING_WAIT: Duration = Duration::from_secs(30);
const UPDATE_WAIT: Duration = Duration::from_secs(300);

enum Purpose {
    Pending(Instant),
    Client,
    Watch,
    Auxiliary(Instant),
}

impl Purpose {
    fn first_line(line: &str, now: Instant) -> Self {
        let until = now + GREETING_WAIT;
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            return Self::Auxiliary(until);
        };
        let params = &value["params"];
        // Desktop identity probes send only the protocol range.
        if value["method"] != "hello"
            || params
                .as_object()
                .is_some_and(|p| p.len() == 1 && p.contains_key("protocol"))
        {
            Self::Auxiliary(until)
        } else if params["watchHeld"] == true {
            Self::Watch
        } else if params["update"] == true {
            Self::Auxiliary(until + UPDATE_WAIT)
        } else {
            Self::Client
        }
    }

    fn deadline(&self) -> Option<Instant> {
        match self {
            Self::Pending(until) | Self::Auxiliary(until) => Some(*until),
            Self::Client | Self::Watch => None,
        }
    }

    fn expired(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|until| now >= until)
    }
}

struct Notice {
    peer: Id,
    cut: crate::relay::session::Cut,
    pending: bool,
    remaining: u8,
    next: Option<Instant>,
}

struct Held {
    purpose: Purpose,
    peer: Id,
    session: Owner,
}

/// The host's state for one run of its connection and the sessions that
/// outlast a change of connection.
pub struct Host {
    me: Identity,
    peers: Peers,
    protocol: ProtocolRange,
    chord_version: String,
    /// The connection's number, which its `here` carries.
    connection: u64,
    clock: Option<(Instant, u64)>,
    #[cfg(test)]
    pub(crate) announce_new_peers: bool,
    #[cfg(test)]
    pub(crate) unknown_here: usize,
    sessions: HashMap<Id, Held>,
    pub(crate) direct: Option<Driver>,
    notices: VecDeque<Notice>,
    offline_until: Option<Instant>,
    renewing: bool,
    /// The checks of record versions it holds, which it answers itself
    /// with no version, since a host follows no kind of record.
    checks: Checks,
    seen: SeenOpens,
    /// The pace of a connection the host has to itself. On a connection it
    /// shares with a client, whose runner paces both, it has none, and
    /// that runner takes what waits with [`Host::take_waiting`].
    pacer: Option<Pacer>,
    outbox: VecDeque<(Option<Id>, Vec<u8>)>,
    /// The frames published lately, to publish again when a connection
    /// changes.
    sent: Sent,
    /// The connection each device's last `here` came on.
    connections: HashMap<Id, u64>,
    /// A device said it holds removals the server does not give this
    /// host: nothing is accepted until the log is read that far.
    withheld: bool,
}

impl Host {
    pub fn new(me: Identity, peers: Peers, protocol: ProtocolRange, chord_version: &str) -> Self {
        Host {
            me,
            peers,
            protocol,
            chord_version: chord_version.to_string(),
            connection: 0,
            clock: None,
            #[cfg(test)]
            announce_new_peers: true,
            #[cfg(test)]
            unknown_here: 0,
            sessions: HashMap::new(),
            direct: None,
            notices: VecDeque::new(),
            offline_until: None,
            renewing: false,
            checks: Checks::new(Arc::new(NoRecords)),
            seen: SeenOpens::default(),
            pacer: Some(Pacer::default()),
            outbox: VecDeque::new(),
            sent: Sent::default(),
            connections: HashMap::new(),
            withheld: false,
        }
    }

    /// The host on a connection it shares with a client: it publishes
    /// nothing that waits by itself, and the client's runner takes it at
    /// the pace of the one connection, in turn with its own.
    pub fn on_shared_connection(mut self) -> Self {
        self.pacer = None;
        self
    }

    pub fn identity(&self) -> &Identity {
        &self.me
    }

    /// The ASPKs this machine trusts, the latest first, once it followed
    /// a new account key. Open sessions go on; peers read from now on are
    /// verified under the latest.
    pub fn set_aspks(&mut self, aspks: Vec<SigningPublicKey>) {
        self.me.aspks = aspks;
    }

    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Wait for the first line so a watcher never appears as attached.
    pub fn attached(&self) -> Vec<(Id, usize)> {
        let mut counts: HashMap<Id, usize> = HashMap::new();
        for held in self.sessions.values() {
            if matches!(held.purpose, Purpose::Pending(_) | Purpose::Watch) {
                continue;
            }
            *counts.entry(held.peer).or_default() += 1;
        }
        let mut attached: Vec<_> = counts.into_iter().collect();
        attached.sort();
        attached
    }

    /// Whether a removal is being withheld from this host.
    pub fn withheld(&self) -> bool {
        self.withheld
    }

    pub(crate) fn set_renewing(&mut self, renewing: bool) {
        self.renewing = renewing;
        for paths in self.sessions.values_mut().filter_map(|h| h.session.paths()) {
            paths.set_renewing(renewing);
        }
    }

    /// A new connection is up with this number: say so to every device,
    /// asking each to answer unless `renewing`, when the connection before
    /// it was still open and nothing was missed. The `here` goes at once,
    /// ahead of what waits: the devices publish again what the broker
    /// dropped for this one only once they hear it. What the connection
    /// before it published lately goes next, as it may not have reached
    /// the broker.
    pub fn connected(
        &mut self,
        connection: u64,
        unix: u64,
        renewing: bool,
        now: Instant,
    ) -> Vec<Out> {
        let mut out = self.limit_outage(now);
        self.offline_until = None;
        if self.connection != connection {
            for held in self.sessions.values_mut() {
                match &mut held.session {
                    Owner::Relay(session) => session.reconnect(now),
                    Owner::Negotiated(paths) => paths.reconnect(now),
                }
            }
        }
        if self.connection != 0 && self.connection != connection {
            self.send_again(None, now);
        }
        self.connection = connection;
        self.clock = Some((now, unix));
        let frame = self.here_frame(unix, !renewing);
        if let Some(pacer) = &mut self.pacer {
            pacer.sent(now, frame.len());
        }
        out.push(Out::Publish { to: None, frame });
        out.extend(self.flush(now));
        out
    }

    /// Accepts no session and closes those open, keeping the peers, as when
    /// a head another device holds could not be checked against the log.
    pub fn withhold(&mut self, now: Instant) -> Vec<Out> {
        let peers = self.peers.clone();
        self.set_peers(peers, true, now)
    }

    /// Takes in new peers, and closes the sessions of every device that may
    /// no longer open this host.
    pub fn set_peers(&mut self, peers: Peers, withheld: bool, now: Instant) -> Vec<Out> {
        let added = peers.newly_allowed(&self.peers);
        if let Some(driver) = &mut self.direct {
            if withheld || !added.is_empty() || !self.peers.newly_allowed(&peers).is_empty() {
                driver.stop_for(Direct::Authority);
            }
        }
        #[cfg(test)]
        let added = if self.announce_new_peers {
            added
        } else {
            Vec::new()
        };
        let before = std::mem::replace(&mut self.peers, peers);
        let already_withheld = std::mem::replace(&mut self.withheld, withheld);
        if !withheld && self.connection != 0 {
            for device in added {
                if device != self.me.device {
                    let (at, unix) = self.clock.expect("a connected host has a clock");
                    let frame =
                        self.here_frame(unix + now.saturating_duration_since(at).as_secs(), false);
                    self.queue(Some(device), frame);
                }
            }
        }
        let allowed = |device: &Id| !withheld && self.peers.allowed(device).is_ok();
        self.outbox.retain(|(to, frame)| {
            if let Some(peer) = to.as_ref().filter(|peer| !allowed(peer)) {
                return self.sent.keep_close(*peer, frame, withheld)
                    && (withheld || already_withheld || before.allowed(peer).is_err());
            }
            true
        });
        self.notices
            .retain(|n| allowed(&n.peer) && n.cut.until > now);
        self.sent.keep_devices(allowed);
        self.connections.retain(|device, _| allowed(device));
        let ending: Vec<(Id, CloseReason)> = self
            .sessions
            .iter()
            .filter_map(|(id, held)| {
                let reason = if self.withheld {
                    Some(CloseReason::NotAllowed)
                } else {
                    self.peers.allowed(&held.peer).err()
                };
                reason.map(|reason| (*id, reason))
            })
            .collect();
        let mut out = Vec::new();
        for (id, reason) in ending {
            out.extend(self.end(id, End::Close(reason)));
        }
        let (withheld, peers) = (self.withheld, &self.peers);
        let closed = self.checks.close(|peer| {
            if withheld {
                Some(CloseReason::NotAllowed)
            } else {
                peers.allowed(peer).err()
            }
        });
        self.queue_all(closed);
        out.extend(self.flush(now));
        out
    }

    #[cfg(unix)]
    pub(super) fn local_access(
        &mut self,
        authority: &chord_link::relay_client::Authority,
        now: Instant,
    ) -> Result<Vec<Out>, super::Unready> {
        let mut peers = self.peers.clone();
        authority.apply_local(&mut peers)?;
        Ok(self.set_peers(peers, self.withheld, now))
    }

    /// The removal log the peers were read with.
    pub fn removals(&self) -> &RemovalLog {
        self.peers.removals()
    }

    /// A frame heard on `topic`, at `now` and the wall clock's `unix`
    /// seconds.
    pub fn heard(&mut self, topic: &Topic, frame: &[u8], now: Instant, unix: u64) -> Vec<Out> {
        self.heard_reporting(topic, frame, now, unix, &mut None)
    }

    pub(crate) fn heard_reporting(
        &mut self,
        topic: &Topic,
        frame: &[u8],
        now: Instant,
        unix: u64,
        delivered: &mut Option<Id>,
    ) -> Vec<Out> {
        let Ok((header, body)) = FrameHeader::parse(frame) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Topic::All { from, .. } | Topic::Device { from, .. } = topic {
            // The broker delivers this host's own frames on `all` back to it.
            if *from == self.me.device {
                return out;
            }
        }
        match (topic, header.kind) {
            (Topic::Server { .. }, FrameKind::Feed) => out.push(Out::ReadDevices),
            (Topic::All { from, .. } | Topic::Device { from, .. }, FrameKind::Here) => {
                out.extend(self.here(*from, header.counter, body, now, unix));
            }
            (Topic::Device { from, to, .. }, FrameKind::Open) if *to == self.me.device => {
                out.extend(self.open(*from, header.session, body, now, unix));
            }
            (Topic::Device { from, to, .. }, FrameKind::Data | FrameKind::Close)
                if *to == self.me.device =>
            {
                out.extend(self.session_frame(*from, &header, body, now, delivered));
            }
            _ => {}
        }
        // An account read can revoke frames still waiting for publication.
        if !matches!(
            out.first(),
            Some(Out::ReadRemovals { .. } | Out::ReadDevices)
        ) {
            out.extend(self.flush(now));
        }
        out
    }

    /// A line the hub sent the session's client.
    pub fn send(&mut self, session: Id, line: &str, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        let Some(held) = self.sessions.get_mut(&session) else {
            return out;
        };
        let peer = held.peer;
        if held.purpose.expired(now) {
            out.extend(self.retire(session, CloseReason::Expired));
            out.extend(self.flush(now));
            return out;
        }
        let advertised = self
            .direct
            .as_ref()
            .filter(|_| {
                matches!(held.purpose, Purpose::Client)
                    && matches!(&held.session, Owner::Relay(s) if s.awaiting_local_greeting())
            })
            .and_then(|d| d.advertise(line, false, self.peers.platform(&peer)));
        match held
            .session
            .send(&outgoing(advertised.as_deref().unwrap_or(line)), now)
        {
            Ok(frames) => {
                if let Some(driver) = self.direct.as_ref().filter(|_| advertised.is_some()) {
                    driver.note(held.session.session().direct_outcome());
                }
                let promote = self.direct.is_some()
                    && matches!(held.purpose, Purpose::Client)
                    && matches!(&held.session, Owner::Relay(s) if s.negotiated());
                for frame in frames {
                    self.queue(Some(peer), frame);
                }
                if promote {
                    let mut held = self.sessions.remove(&session).unwrap();
                    held.session = held.session.promote(&mut self.outbox, &self.sent);
                    held.session.paths().unwrap().set_renewing(self.renewing);
                    self.sessions.insert(session, held);
                }
            }
            Err(stop) => out.extend(self.stopped(session, stop, now)),
        }
        out.extend(self.flush(now));
        out
    }

    /// The session's client left the hub, or was cut off: the session ends.
    pub fn client_gone(&mut self, session: Id, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        if let Some(paths) = self
            .sessions
            .get_mut(&session)
            .and_then(|h| h.session.paths())
        {
            if let Err(stop) = paths.close(now) {
                out.extend(self.stopped(session, stop, now));
            }
        } else {
            out.extend(self.end(session, End::Close(CloseReason::Done)));
        }
        out.extend(self.flush(now));
        out
    }

    /// Only the closes belong on the departing connection. Send them
    /// immediately and leave no queued frames to replay on the new broker.
    pub fn leave_broker(&mut self, now: Instant) -> Vec<Out> {
        self.outbox.clear();
        let pacer = self.pacer.take();
        let out = self.close_all(CloseReason::Expired, now);
        self.pacer = pacer;
        self.sent = Sent::default();
        out
    }

    /// Ends every session with `reason`, as when the daemon quits. On a
    /// shared connection the closes are published at once, ahead of what
    /// waits, since the hosting may stop before the runner takes what
    /// waits; they are few and small, and the runner counts them in its
    /// pace.
    pub fn close_all(&mut self, reason: CloseReason, now: Instant) -> Vec<Out> {
        if let Some(driver) = &mut self.direct {
            driver.invalidate();
        }
        if matches!(reason, CloseReason::Removed | CloseReason::NotAllowed) {
            self.outbox.clear();
            self.sent = Sent::default();
            self.withheld = true;
        }
        self.notices.clear();
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        let mut out = Vec::new();
        let waited = self.outbox.len();
        for id in ids {
            out.extend(self.end(id, End::Close(reason)));
        }
        let closed = self.checks.close(|_| Some(reason));
        self.queue_all(closed);
        if self.offline_until.is_some() {
            self.outbox.clear();
        } else if self.pacer.is_none() {
            for (to, frame) in self.outbox.split_off(waited) {
                if let Some(to) = to.filter(|to| !self.withheld && self.peers.allowed(to).is_ok()) {
                    self.sent.sent(now, to, &frame);
                }
                out.push(Out::Publish { to, frame });
            }
        }
        out.extend(self.flush(now));
        out
    }

    /// Ends the sessions of `device` with `reason`, as when the person at
    /// this machine disconnects it. It may open a session again.
    pub fn close_device(&mut self, device: &Id, reason: CloseReason, now: Instant) -> Vec<Out> {
        if let Some(driver) = &mut self.direct {
            driver.revoke(*device);
        }
        self.outbox.retain(|(to, frame)| {
            to.as_ref() != Some(device) || self.sent.keep_close(*device, frame, true)
        });
        self.sent.keep_devices(|to| to != device);
        self.notices.retain(|notice| notice.peer != *device);
        let ids: Vec<Id> = self
            .sessions
            .iter()
            .filter(|(_, held)| held.peer == *device)
            .map(|(id, _)| *id)
            .collect();
        let mut out = Vec::new();
        for id in ids {
            out.extend(self.end(id, End::Close(reason)));
        }
        let closed = self.checks.close(|peer| (peer == device).then_some(reason));
        self.queue_all(closed);
        out.extend(self.flush(now));
        out
    }

    /// Sends `line` to every session's client at once, outside the hub:
    /// news of this machine itself, such as its going to sleep, which a
    /// client resuming later has no use for.
    pub fn announce(&mut self, line: &str, now: Instant) -> Vec<Out> {
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            let peer = held.peer;
            match held.session.send(&Outgoing::Message(line.to_string()), now) {
                Ok(frames) => {
                    for frame in frames {
                        self.queue(Some(peer), frame);
                    }
                }
                Err(stop) => out.extend(self.stopped(id, stop, now)),
            }
        }
        out.extend(self.flush(now));
        out
    }

    /// What is due at `now`: batched records, gaps that did not fill,
    /// sessions at their day, and frames the pace held back.
    pub fn poll(&mut self, now: Instant) -> Vec<Out> {
        self.poll_through(now, now)
    }

    /// A busy runner may cross another silence deadline while draining
    /// events. Only receipts up to the marker have been handled for sure.
    pub(crate) fn poll_through(&mut self, now: Instant, drained: Instant) -> Vec<Out> {
        self.notices.retain(|n| n.cut.until > now);
        if self.offline_until.is_some() {
            return self.limit_outage(now);
        }
        let mut out = self.expire_silent(now, drained);
        let ids: Vec<Id> = self.sessions.keys().copied().collect();

        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            let peer = held.peer;
            if held.purpose.expired(now) {
                out.extend(self.retire(id, CloseReason::Expired));
                continue;
            }
            let through = if matches!(held.session, Owner::Relay(_)) {
                now
            } else {
                drained
            };
            match held.session.poll(now, through) {
                Ok(frames) => {
                    for frame in frames {
                        self.queue(Some(peer), frame);
                    }
                }
                Err(stop) => out.extend(self.stopped(id, stop, now)),
            }
        }
        let due = self.checks.poll(now);
        self.queue_all(due);
        self.sent.forget_old(now);
        out.extend(self.flush(now));
        out
    }

    /// When [`Host::poll`] next has something to do.
    pub fn deadline(&mut self, now: Instant) -> Option<Instant> {
        if let Some(until) = self.offline_until {
            return (!self.sessions.is_empty())
                .then_some(until)
                .into_iter()
                .chain(self.notices.iter().map(|n| n.cut.until))
                .min();
        }
        let sessions = self
            .sessions
            .values()
            .flat_map(|held| {
                held.session
                    .deadline(now)
                    .into_iter()
                    .chain(held.purpose.deadline())
                    .chain(held.session.unanswered_deadline())
            })
            .chain(self.notices.iter().map(|n| n.cut.until))
            .chain(self.checks.deadline())
            .chain(self.direct.as_ref().and_then(Driver::deadline))
            .min();
        let paced = match (self.waiting(now), &mut self.pacer) {
            (Some(bytes), Some(pacer)) => Some(pacer.due(now, bytes)),
            _ => None,
        };
        match (sessions, paced) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn here_frame(&self, unix: u64, ask: bool) -> Vec<u8> {
        let mut flags = here_flags::OPENABLE | chord_link::protocol::WATCH_HERE;
        if ask {
            flags |= here_flags::ANSWER;
        }
        let here = Here {
            flags,
            frames_oldest: 1,
            frames_newest: 1,
            protocol: self.protocol,
            chord_version: self.chord_version.clone(),
            time: unix,
            removals: self.peers.removals().head(),
        };
        let body = sign_here(
            &self.me.keys,
            &self.me.account,
            &self.me.device,
            self.connection,
            &here,
        );
        FrameHeader {
            kind: FrameKind::Here,
            session: NO_SESSION,
            counter: self.connection,
        }
        .frame(&body)
        .expect("a here fits in a frame")
    }

    /// A `here` from `from`: answered when it asks and `from` may open this
    /// host, and its removals head checked against the log this host holds.
    /// One on a new connection has what was published to `from` lately go
    /// again, as the broker may have dropped it while the connection was
    /// made.
    fn here(
        &mut self,
        from: Id,
        connection: u64,
        body: &[u8],
        now: Instant,
        unix: u64,
    ) -> Vec<Out> {
        let Some(certificate) = self.peers.counted(&from) else {
            #[cfg(test)]
            {
                self.unknown_here += 1;
            }
            return Vec::new();
        };
        let Ok(here) = verify_here(
            &certificate.dsk,
            &self.me.account,
            &from,
            connection,
            body,
            unix,
        ) else {
            return Vec::new();
        };
        self.returned(from, now);
        let before = self.connections.insert(from, connection);
        if before.is_some_and(|before| before != connection) {
            self.send_again(Some(from), now);
        }
        let mut out = Vec::new();
        if !self.peers.removals().holds(&here.removals) {
            out.push(Out::ReadRemovals {
                from,
                head: here.removals,
            });
        }
        if here.flags & here_flags::ANSWER != 0 && self.peers.allowed(&from).is_ok() {
            let frame = self.here_frame(unix, false);
            self.queue(Some(from), frame);
        }
        out
    }

    /// An `open` from `from`: accepted when `from` may open this host, the
    /// handshake verifies and the session id is new from it; refused in
    /// clear otherwise. A check is answered here; a session of Chord's
    /// protocol is a client of the hub.
    fn open(&mut self, from: Id, session: Id, body: &[u8], now: Instant, unix: u64) -> Vec<Out> {
        if self.sessions.contains_key(&session) || self.checks.holds(&session) {
            // The same `open` delivered twice.
            return Vec::new();
        }
        let opening = Opening {
            me: &self.me,
            peers: &self.peers,
            withheld: self.withheld,
            protocol: self.protocol,
            chord_version: &self.chord_version,
        };
        let accepted = match opening.take(&mut self.seen, from, session, body, now, unix) {
            Ok(accepted) => accepted,
            Err(reason) => return self.refuse(from, session, reason),
        };
        self.returned(from, now);
        self.queue(Some(from), accepted.frame);
        if accepted.check {
            self.checks.take(from, session, accepted.keys, now);
            return Vec::new();
        }
        self.sessions.insert(
            session,
            Held {
                purpose: Purpose::Pending(now + GREETING_WAIT),
                peer: from,
                session: Session::new(accepted.keys, now).into(),
            },
        );
        vec![Out::Attach {
            peer: crate::caller::RelayDevice {
                id: from,
                platform: self.peers.platform(&from),
            },
            session,
        }]
    }

    fn replace_client(&mut self, from: Id, current: Id, watch: bool) -> Vec<Out> {
        let previous: Vec<_> = self
            .sessions
            .iter()
            .filter_map(|(&id, held)| {
                (id != current
                    && held.peer == from
                    && matches!(
                        (&held.purpose, watch),
                        (Purpose::Client, false) | (Purpose::Watch, true)
                    ))
                .then_some(id)
            })
            .collect();
        let mut out = Vec::new();
        for old in previous {
            out.extend(self.retire(old, CloseReason::Done));
        }
        out
    }

    /// Retired clients leave no queued events or replay reservations.
    fn retire(&mut self, old: Id, reason: CloseReason) -> Vec<Out> {
        self.sent.purge(&mut self.outbox, old);
        self.end(old, End::Close(reason))
    }

    /// Repeated failed reconnects share the same outage deadline.
    pub fn disconnected(&mut self, now: Instant) {
        if let Some(driver) = &mut self.direct {
            driver.invalidate();
            for held in self.sessions.values_mut() {
                if let Some(paths) = held.session.paths() {
                    let _ = paths.failed(now);
                }
            }
        }
        self.offline_until
            .get_or_insert(now + Duration::from_secs(20));
    }

    fn limit_outage(&mut self, now: Instant) -> Vec<Out> {
        let Some(until) = self.offline_until else {
            return Vec::new();
        };
        let mut queued = HashMap::<Id, (usize, usize)>::new();
        for (_, frame) in &self.outbox {
            if let Ok((header, _)) = FrameHeader::parse(frame) {
                let (count, bytes) = queued.entry(header.session).or_default();
                *count += 1;
                *bytes += frame.len();
            }
        }
        let expired: Vec<_> = self
            .sessions
            .keys()
            .copied()
            .filter(|id| {
                now >= until
                    || queued
                        .get(id)
                        .is_some_and(|&(count, bytes)| count > HOLD_FRAMES || bytes > BEHIND_BYTES)
            })
            .collect();
        self.cut(expired, now)
    }

    // Notices bypass the replay cache. Coalesce arrivals while one waits.
    fn returned(&mut self, peer: Id, now: Instant) {
        for notice in &mut self.notices {
            if notice.peer == peer
                && notice.next.is_none_or(|at| now >= at)
                && now < notice.cut.until
            {
                notice.pending = true;
            }
        }
    }

    fn expire_silent(&mut self, now: Instant, drained: Instant) -> Vec<Out> {
        let expired: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, held)| {
                held.session
                    .unanswered_deadline()
                    .is_some_and(|due| drained >= due)
            })
            .map(|(id, _)| *id)
            .collect();
        self.cut(expired, now)
    }

    fn cut(&mut self, expired: Vec<Id>, now: Instant) -> Vec<Out> {
        expired
            .into_iter()
            .map(|session| {
                let held = self.sessions.remove(&session).unwrap();
                if let Some(driver) = &mut self.direct {
                    driver.detach(session);
                }
                let cut = held.session.into_session().cut();
                if now < cut.until {
                    if self.notices.len() == 64 {
                        self.notices.pop_front();
                    }
                    self.notices.push_back(Notice {
                        peer: held.peer,
                        cut,
                        pending: false,
                        remaining: 3,
                        next: None,
                    });
                }
                self.sent.forget_session(session);
                self.sent.purge(&mut self.outbox, session);
                Out::Silent(session)
            })
            .collect()
    }

    fn refuse(&mut self, to: Id, session: Id, reason: CloseReason) -> Vec<Out> {
        self.queue(Some(to), refusal_frame(session, reason));
        Vec::new()
    }

    fn session_frame(
        &mut self,
        from: Id,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
        delivered: &mut Option<Id>,
    ) -> Vec<Out> {
        if self.checks.holds(&header.session) {
            let answered = self.checks.heard(from, header, body, now);
            self.queue_all(answered);
            return Vec::new();
        }
        let Some(held) = self.sessions.get_mut(&header.session) else {
            if self
                .notices
                .iter()
                .any(|n| n.peer == from && now < n.cut.until && n.cut.authentic(header, body))
            {
                self.returned(from, now);
            }
            return Vec::new();
        };
        if held.peer != from {
            return Vec::new();
        }
        if held.purpose.expired(now) {
            return self.retire(header.session, CloseReason::Expired);
        }
        let received = match held.session.receive(Path::Relay, header, body, now) {
            Ok(received) => received,
            Err(stop) => return self.stopped(header.session, stop, now),
        };
        if received.opened && received.fresh {
            *delivered = Some(from);
        }
        self.deliver(from, header.session, received, now)
    }

    fn deliver(
        &mut self,
        from: Id,
        session: Id,
        received: crate::relay::session::Received,
        now: Instant,
    ) -> Vec<Out> {
        let held = self.sessions.get_mut(&session).unwrap();
        let stopped = held.session.paths().and_then(|p| p.stopped());
        if let Some(frame) = received.retry {
            if self.sent.retry(from, &frame) {
                self.outbox.push_front((Some(from), frame));
            } else if let Some(i) = self
                .outbox
                .iter()
                .position(|(to, f)| *to == Some(from) && f == &frame)
            {
                let requested = self.outbox.remove(i).unwrap();
                self.outbox.push_front(requested);
            }
        }
        let mut out = Vec::new();
        // Only the receiving host knows which path is in use.
        let direct = held.session.paths().is_some_and(|paths| paths.direct());
        let lines: Vec<String> = received
            .incoming
            .into_iter()
            .map(incoming_line)
            .map(|line| {
                if line.contains("phone_browser") || line.contains(r"\u") {
                    if let Ok(mut request) =
                        serde_json::from_str::<chord_link::protocol::Request>(&line)
                    {
                        if request.method == "phone_browser" && request.params.is_object() {
                            request.params["direct"] = direct.into();
                            return serde_json::to_string(&request).unwrap();
                        }
                    }
                }
                line
            })
            .collect();
        if let Some(first) = lines.first() {
            if matches!(held.purpose, Purpose::Pending(_)) {
                self.notices.retain(|n| n.peer != from);
                held.purpose = Purpose::first_line(first, now);
                if matches!(held.purpose, Purpose::Client | Purpose::Watch) {
                    let watch = matches!(held.purpose, Purpose::Watch);
                    out.extend(self.replace_client(from, session, watch));
                }
            }
            out.push(Out::Lines { session, lines });
        }
        if received.fresh {
            for (id, sibling) in &mut self.sessions {
                if *id != session && sibling.peer == from {
                    if let Owner::Relay(session) = &mut sibling.session {
                        session.sibling_progress(now);
                    }
                }
            }
        }
        if let Some(stop) = stopped {
            out.extend(self.stopped(session, stop, now));
        } else if let Some(end) = received.end {
            out.extend(self.end(session, end));
        }
        out
    }

    pub(crate) fn drive(&mut self, change: Option<Change>) -> Vec<Out> {
        let Some(driver) = &mut self.direct else {
            return Vec::new();
        };
        if let Some(change) = change {
            driver.change(change, Instant::now());
        }
        if self.withheld || self.offline_until.is_some() {
            driver.stop_for(if self.withheld {
                Direct::Authority
            } else {
                Direct::Relay
            });
            return Vec::new();
        }
        driver.drain();
        let mut out = Vec::new();
        let ids: Vec<_> = self
            .sessions
            .iter()
            .filter_map(|(&id, h)| matches!(h.session, Owner::Negotiated(_)).then_some(id))
            .collect();
        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            let peer = held.peer;
            if !matches!(held.purpose, Purpose::Client) || self.peers.allowed(&peer).is_err() {
                out.extend(self.retire(id, CloseReason::NotAllowed));
                continue;
            }
            let paths = held.session.paths().unwrap();
            let result = self.direct.as_mut().unwrap().step(
                paths,
                &mut self.sent,
                &mut self.outbox,
                |_, _| {},
            );
            paths.take_failure();
            match result {
                Ok(Some(received)) => out.extend(self.deliver(peer, id, received, Instant::now())),
                Err(stop) => out.extend(self.stopped(id, stop, Instant::now())),
                Ok(None) => {}
            }
        }
        out
    }

    fn stopped(&mut self, id: Id, stop: Stop, now: Instant) -> Vec<Out> {
        match stop {
            Stop::Silent => self.cut(vec![id], now),
            Stop::Session(end) => self.end(id, end),
            Stop::Finished { interrupted } => {
                let held = self.sessions.get_mut(&id).unwrap();
                let peer = held.peer;
                let close = held.session.paths().unwrap().take_close();
                let mut relay = Vec::new();
                let mut tail = VecDeque::new();
                for (frame, link) in close.into_iter().flatten() {
                    relay.push(frame);
                    tail.extend(link);
                }
                if let Some(driver) = &mut self.direct {
                    driver.finish(id, tail);
                }
                let reason = if interrupted {
                    CloseReason::Gap
                } else {
                    CloseReason::Done
                };
                let out = self.end(id, End::Closed(reason));
                for frame in relay {
                    self.queue(Some(peer), frame);
                }
                out
            }
        }
    }

    /// Ends a session: a `close` goes when this side ends it, and the hub's
    /// client for it leaves either way.
    fn end(&mut self, session: Id, end: End) -> Vec<Out> {
        let Some(held) = self.sessions.remove(&session) else {
            return Vec::new();
        };
        if let Some(driver) = &mut self.direct {
            driver.detach(session);
        }
        self.sent.forget_session(session);
        if matches!(held.session, Owner::Negotiated(_))
            || self.offline_until.is_some()
            || matches!(
                end,
                End::Closed(CloseReason::Removed | CloseReason::NotAllowed)
            )
        {
            self.sent.purge(&mut self.outbox, session);
        }
        let recorded = match held.session.finish_event() {
            Some(finish) => finish,
            _ if end == End::Closed(CloseReason::Done) => match held.purpose {
                Purpose::Pending(_) => Recorded::PeerBeforeHello,
                _ if held.session.session().last_number() == 0 => Recorded::PeerBeforeReply,
                Purpose::Watch => Recorded::PeerWatch,
                Purpose::Client => Recorded::PeerClient,
                Purpose::Auxiliary(_) => Recorded::PeerAuxiliary,
            },
            _ => Recorded::ended(end),
        };
        if let End::Close(reason) = end {
            let frame = held.session.into_session().close(reason);
            self.queue(Some(held.peer), frame);
        }
        vec![Out::Detach {
            session,
            end: recorded,
        }]
    }

    /// Publishes again, ahead of what waits, the frames lately published to
    /// `to`, or to every device.
    fn send_again(&mut self, to: Option<Id>, now: Instant) {
        self.sent.renew(
            &mut self.outbox,
            self.sessions.values_mut().filter_map(|h| h.session.paths()),
            to,
            now,
        );
    }

    fn queue(&mut self, to: Option<Id>, frame: Vec<u8>) {
        self.outbox.push_back((to, frame));
    }

    fn queue_all(&mut self, frames: Vec<(Id, Vec<u8>)>) {
        for (to, frame) in frames {
            self.queue(Some(to), frame);
        }
    }

    // A session waiting for credit or overdue for a poll must not block its neighbours.
    fn ready_index(&self, now: Instant) -> Option<usize> {
        // On a shared connection the runner owns the pace and stops taking
        // frames from both queues while disconnected.
        if self.pacer.is_some() && self.offline_until.is_some() {
            return None;
        }
        self.outbox.iter().position(|(_, frame)| {
            FrameHeader::parse(frame)
                .ok()
                .and_then(|(header, _)| self.sessions.get(&header.session))
                .is_none_or(|held| match &held.session {
                    Owner::Relay(s) => {
                        s.has_budget() && s.unanswered_deadline().is_none_or(|due| now < due)
                    }
                    Owner::Negotiated(p) => {
                        p.has_budget() && p.deadline(now).is_some_and(|due| now < due)
                    }
                })
        })
    }

    /// The size of the frame waiting to be published next.
    pub fn waiting(&self, now: Instant) -> Option<usize> {
        if let Some(n) = self.notices.iter().find(|n| n.pending && now < n.cut.until) {
            return Some(n.cut.frame.len());
        }
        self.next_relay(now, self.ready_index(now))
            .map(|(_, size)| size)
    }

    fn next_relay(&self, now: Instant, index: Option<usize>) -> Option<(Option<Id>, usize)> {
        Driver::next_relay(
            self.direct
                .as_ref()
                .filter(|_| self.offline_until.is_none()),
            index.map(|i| self.outbox[i].1.len()),
            self.sessions
                .iter()
                .filter_map(|(&id, held)| Some((id, held.session.waiting(now)?))),
        )
    }

    /// Takes the frame waiting to be published next, published at `now`,
    /// with the device it goes to, or `None` for every device.
    pub fn take_waiting(&mut self, now: Instant) -> Option<(Option<Id>, Vec<u8>)> {
        if let Some(i) = self
            .notices
            .iter()
            .position(|n| n.pending && now < n.cut.until)
        {
            let n = &mut self.notices[i];
            n.pending = false;
            n.next = Some(now + Duration::from_secs(30));
            n.remaining -= 1;
            let notice = (Some(n.peer), n.cut.frame.clone());
            if n.remaining == 0 {
                self.notices.remove(i);
            }
            return Some(notice);
        }
        let index = self.ready_index(now);
        if let (Some(id), _) = self.next_relay(now, index)? {
            let held = self.sessions.get_mut(&id)?;
            let frame = self.sent.take_relay(held.session.paths()?, now).ok()??;
            self.direct.as_mut()?.last_relay = Some(id);
            return Some((Some(held.peer), frame));
        }
        let index = index?;
        if let Some(driver) = &mut self.direct {
            driver.last_relay = None;
        }
        let (_, frame) = &self.outbox[index];
        if let Ok((header, _)) = FrameHeader::parse(frame) {
            if let Some(held) = self.sessions.get_mut(&header.session) {
                held.session.published(&header, frame, now);
            }
        }
        let (to, frame) = self.outbox.remove(index)?;
        if let Some(to) = to.filter(|to| !self.withheld && self.peers.allowed(to).is_ok()) {
            self.sent.sent(now, to, &frame);
        }
        Some((to, frame))
    }

    /// Publishes what the host's own pace lets go at `now`, in order, and
    /// nothing on a shared connection.
    fn flush(&mut self, now: Instant) -> Vec<Out> {
        if self.offline_until.is_some() {
            return self.limit_outage(now);
        }
        let mut out = Vec::new();
        while let (Some(bytes), Some(pacer)) = (self.waiting(now), &mut self.pacer) {
            if pacer.ready_at(now, bytes).is_some() {
                break;
            }
            pacer.sent(now, bytes);
            let Some((to, frame)) = self.take_waiting(now) else {
                break;
            };
            out.push(Out::Publish { to, frame });
        }
        out
    }
}
