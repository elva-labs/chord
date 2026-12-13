//! A host's side of the relay while it is connected: who may open it, the
//! `here` it answers with, the handshake it accepts, and the sealed
//! sessions it holds. It takes every time from its caller and does no I/O:
//! what it hears goes in, and what to publish and what to hand the hub
//! come out, so its runner and its tests drive it alike.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::time::Instant;

use crate::account_crypto::device::{verify_certificate, DeviceKeys};
use crate::account_crypto::relay::{
    accept, sign_here, verify_here, Here, ProtocolRange, SessionEnds,
};
use crate::account_crypto::removals::RemovalLog;
use crate::account_crypto::wire::{
    here_flags, CloseReason, DeviceCertificate, DeviceList, FrameHeader, FrameKind, Id, Purpose,
    RemovalHead, SigningPublicKey, Topic, NO_SESSION,
};
use crate::relay::pace::Pacer;
use crate::relay::records::{Incoming, Outgoing};
use crate::relay::session::{handshake_frame, refusal_frame, End, Received, SeenOpens, Session};

use super::bridge::{incoming_line, outgoing};

/// Who this host is: its account, its device and the device's keys.
pub struct Identity {
    pub account: Id,
    pub device: Id,
    pub keys: DeviceKeys,
    /// The ASPK this machine trusts, first, then those before it in the
    /// chain it verified.
    pub aspks: Vec<SigningPublicKey>,
}

/// The devices that may open this host: those the device list shows whose
/// certificate verifies against the ASPK this machine trusts, less every
/// device a verified removal names and every device this machine removed.
#[derive(Debug, Clone, Default)]
pub struct Peers {
    certificates: HashMap<Id, DeviceCertificate>,
    removals: RemovalLog,
    removed_here: BTreeSet<Id>,
}

impl Peers {
    /// The peers of `list`, read under `account` against `aspk`.
    pub fn new(
        account: &Id,
        aspk: &SigningPublicKey,
        list: &DeviceList,
        removals: RemovalLog,
        removed_here: impl IntoIterator<Item = Id>,
    ) -> Self {
        let certificates = list
            .devices
            .iter()
            .filter(|device| {
                verify_certificate(aspk, account, &device.id, &device.certificate).is_ok()
            })
            .map(|device| (device.id, device.certificate.clone()))
            .collect();
        Peers {
            certificates,
            removals,
            removed_here: removed_here.into_iter().collect(),
        }
    }

    /// The verified certificate of `device` when it may open this host, or
    /// why not: [`CloseReason::Removed`] for a device with a removal this
    /// machine holds, [`CloseReason::NotAllowed`] for any other.
    pub fn allowed(&self, device: &Id) -> Result<&DeviceCertificate, CloseReason> {
        if self.removals.removes(device) || self.removed_here.contains(device) {
            return Err(CloseReason::Removed);
        }
        self.certificates.get(device).ok_or(CloseReason::NotAllowed)
    }

    /// The head of the removal log these peers were read with.
    pub fn removals(&self) -> &RemovalLog {
        &self.removals
    }
}

/// What the host asks its runner to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// Publish a frame to one device, or to every device of the account.
    Publish { to: Option<Id>, frame: Vec<u8> },
    /// A session was accepted: join a client of the hub for it.
    Attach { peer: Id, session: Id },
    /// Lines of Chord's protocol from the session's client, for the hub.
    Lines { session: Id, lines: Vec<String> },
    /// The session ended: the hub's client for it leaves.
    Detach { session: Id },
    /// A device said, in a `here` that verified, that it holds a head of
    /// the removal log this host does not: one beyond this host's, or one
    /// whose hash is not that of this host's statement at its `seq`. Read
    /// the log again, wanting that head.
    ReadRemovals { from: Id, head: RemovalHead },
    /// The API nudged: read the device list and the removals again.
    ReadDevices,
}

/// One session the host holds, and the device at its other end.
struct Held {
    peer: Id,
    session: Session,
    /// A check of record versions, which the host answers itself; a
    /// session of Chord's protocol is a client of the hub.
    check: bool,
}

/// The most records one check asks about.
pub const CHECK_RECORDS: usize = 100;

/// The host's state for one run of its connection and the sessions that
/// outlast a change of connection.
pub struct Host {
    me: Identity,
    peers: Peers,
    protocol: ProtocolRange,
    chord_version: String,
    /// The connection's number, which its `here` carries.
    connection: u64,
    sessions: HashMap<Id, Held>,
    seen: SeenOpens,
    pacer: Pacer,
    outbox: VecDeque<(Option<Id>, Vec<u8>)>,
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
            sessions: HashMap::new(),
            seen: SeenOpens::default(),
            pacer: Pacer::default(),
            outbox: VecDeque::new(),
            withheld: false,
        }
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

    /// The devices with a session open here, with how many each has.
    pub fn attached(&self) -> Vec<(Id, usize)> {
        let mut counts: HashMap<Id, usize> = HashMap::new();
        for held in self.sessions.values().filter(|held| !held.check) {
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

    /// A new connection is up with this number: say so to every device,
    /// asking each to answer unless `renewing`, when the connection before
    /// it was still open and nothing was missed.
    pub fn connected(
        &mut self,
        connection: u64,
        unix: u64,
        renewing: bool,
        now: Instant,
    ) -> Vec<Out> {
        self.connection = connection;
        let frame = self.here_frame(unix, !renewing);
        self.queue(None, frame);
        self.flush(now)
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
        self.peers = peers;
        self.withheld = withheld;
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
        out.extend(self.flush(now));
        out
    }

    /// The removal log the peers were read with.
    pub fn removals(&self) -> &RemovalLog {
        self.peers.removals()
    }

    /// A frame heard on `topic`, at `now` and the wall clock's `unix`
    /// seconds.
    pub fn heard(&mut self, topic: &Topic, frame: &[u8], now: Instant, unix: u64) -> Vec<Out> {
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
                out.extend(self.here(*from, header.counter, body, unix));
            }
            (Topic::Device { from, to, .. }, FrameKind::Open) if *to == self.me.device => {
                out.extend(self.open(*from, header.session, body, now, unix));
            }
            (Topic::Device { from, to, .. }, FrameKind::Data | FrameKind::Close)
                if *to == self.me.device =>
            {
                out.extend(self.session_frame(*from, &header, body, now));
            }
            _ => {}
        }
        out.extend(self.flush(now));
        out
    }

    /// A line the hub sent the session's client.
    pub fn send(&mut self, session: Id, line: &str, now: Instant) -> Vec<Out> {
        let Some(held) = self.sessions.get_mut(&session) else {
            return Vec::new();
        };
        let peer = held.peer;
        let mut out = Vec::new();
        match held.session.send(&outgoing(line), now) {
            Ok(frames) => {
                for frame in frames {
                    self.queue(Some(peer), frame);
                }
            }
            Err(end) => out.extend(self.end(session, end)),
        }
        out.extend(self.flush(now));
        out
    }

    /// The session's client left the hub, or was cut off: the session ends.
    pub fn client_gone(&mut self, session: Id, now: Instant) -> Vec<Out> {
        let mut out = self.end(session, End::Close(CloseReason::Done));
        out.extend(self.flush(now));
        out
    }

    /// Ends every session with `reason`, as when the daemon quits.
    pub fn close_all(&mut self, reason: CloseReason, now: Instant) -> Vec<Out> {
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            out.extend(self.end(id, End::Close(reason)));
        }
        out.extend(self.flush(now));
        out
    }

    /// Ends the sessions of `device` with `reason`, as when the person at
    /// this machine disconnects it. It may open a session again.
    pub fn close_device(&mut self, device: &Id, reason: CloseReason, now: Instant) -> Vec<Out> {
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
        out.extend(self.flush(now));
        out
    }

    /// Sends `line` to every session's client at once, outside the hub:
    /// news of this machine itself, such as its going to sleep, which a
    /// client resuming later has no use for.
    pub fn announce(&mut self, line: &str, now: Instant) -> Vec<Out> {
        let ids: Vec<Id> = self
            .sessions
            .iter()
            .filter(|(_, held)| !held.check)
            .map(|(id, _)| *id)
            .collect();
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
                Err(end) => out.extend(self.end(id, end)),
            }
        }
        out.extend(self.flush(now));
        out
    }

    /// What is due at `now`: batched records, gaps that did not fill,
    /// sessions at their day, and frames the pace held back.
    pub fn poll(&mut self, now: Instant) -> Vec<Out> {
        let ids: Vec<Id> = self.sessions.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            let Some(held) = self.sessions.get_mut(&id) else {
                continue;
            };
            let peer = held.peer;
            match held.session.poll(now) {
                Ok(frames) => {
                    for frame in frames {
                        self.queue(Some(peer), frame);
                    }
                }
                Err(end) => out.extend(self.end(id, end)),
            }
        }
        out.extend(self.flush(now));
        out
    }

    /// When [`Host::poll`] next has something to do.
    pub fn deadline(&mut self, now: Instant) -> Option<Instant> {
        let sessions = self
            .sessions
            .values()
            .filter_map(|held| held.session.deadline())
            .min();
        let paced = self
            .outbox
            .front()
            .and_then(|(_, frame)| self.pacer.ready_at(now, frame.len()));
        match (sessions, paced) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn here_frame(&self, unix: u64, ask: bool) -> Vec<u8> {
        let mut flags = here_flags::OPENABLE;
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

    /// A `here` from `from`: answered when it asks, and its removals head
    /// checked against the log this host holds.
    fn here(&mut self, from: Id, connection: u64, body: &[u8], unix: u64) -> Vec<Out> {
        let Ok(certificate) = self.peers.allowed(&from) else {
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
        let mut out = Vec::new();
        if !self.peers.removals().holds(&here.removals) {
            out.push(Out::ReadRemovals {
                from,
                head: here.removals,
            });
        }
        if here.flags & here_flags::ANSWER != 0 {
            let frame = self.here_frame(unix, false);
            self.queue(Some(from), frame);
        }
        out
    }

    /// An `open` from `from`: accepted when `from` may open this host, the
    /// handshake verifies and the session id is new from it; refused in
    /// clear otherwise.
    fn open(&mut self, from: Id, session: Id, body: &[u8], now: Instant, unix: u64) -> Vec<Out> {
        if self.sessions.contains_key(&session) {
            // The same `open` delivered twice.
            return Vec::new();
        }
        let certificate = match self.peers.allowed(&from) {
            Ok(certificate) if !self.withheld => certificate.clone(),
            Ok(_) => return self.refuse(from, session, CloseReason::NotAllowed),
            Err(reason) => {
                let reason = match reason {
                    CloseReason::Removed => CloseReason::NotAllowed,
                    other => other,
                };
                return self.refuse(from, session, reason);
            }
        };
        if !self.seen.first(from, session, now) {
            return self.refuse(from, session, CloseReason::HandshakeFailed);
        }
        let ends = SessionEnds {
            account: self.me.account,
            client: from,
            host: self.me.device,
            session,
        };
        let accepted = accept(
            &self.me.keys,
            &ends,
            &certificate.dsk,
            body,
            unix,
            self.protocol,
            &self.chord_version,
        );
        let (keys, opened, answer) = match accepted {
            Ok(accepted) => accepted,
            Err(_) => return self.refuse(from, session, CloseReason::HandshakeFailed),
        };
        let check = match opened.purpose {
            Purpose::Session => false,
            Purpose::Check => true,
            Purpose::Unknown(_) => return self.refuse(from, session, CloseReason::NotAllowed),
        };
        self.queue(
            Some(from),
            handshake_frame(FrameKind::Accept, session, &answer),
        );
        self.sessions.insert(
            session,
            Held {
                peer: from,
                session: Session::new(keys, now),
                check,
            },
        );
        if check {
            return Vec::new();
        }
        vec![Out::Attach {
            peer: from,
            session,
        }]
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
    ) -> Vec<Out> {
        let Some(held) = self.sessions.get_mut(&header.session) else {
            return Vec::new();
        };
        if held.peer != from {
            return Vec::new();
        }
        let received = held.session.receive(header, body, now);
        if held.check {
            return self.answer_check(header.session, received, now);
        }
        let mut out = Vec::new();
        let lines: Vec<String> = received.incoming.into_iter().map(incoming_line).collect();
        if !lines.is_empty() {
            out.push(Out::Lines {
                session: header.session,
                lines,
            });
        }
        if let Some(end) = received.end {
            out.extend(self.end(header.session, end));
        }
        out
    }

    /// Answers a check of record versions: the first record it carries is
    /// the question, and the answer names each record it asks about with no
    /// version, since this machine syncs no kind of record. The session
    /// then ends with reason 1. A question that does not read ends it as
    /// unreadable.
    fn answer_check(&mut self, session: Id, received: Received, now: Instant) -> Vec<Out> {
        let question = received
            .incoming
            .into_iter()
            .find_map(|incoming| match incoming {
                Incoming::Line(line) => Some(line),
                Incoming::Terminal { .. } => None,
            });
        let Some(question) = question else {
            return match received.end {
                Some(end) => self.end(session, end),
                None => Vec::new(),
            };
        };
        let Some(answer) = check_answer(&question) else {
            return self.end(session, End::Close(CloseReason::Unreadable));
        };
        let Some(held) = self.sessions.get_mut(&session) else {
            return Vec::new();
        };
        let peer = held.peer;
        match held.session.send(&Outgoing::Message(answer), now) {
            Ok(frames) => {
                for frame in frames {
                    self.queue(Some(peer), frame);
                }
                self.end(session, End::Close(CloseReason::Done))
            }
            Err(end) => self.end(session, end),
        }
    }

    /// Ends a session: a `close` goes when this side ends it, and the hub's
    /// client for it leaves either way. A check has no client.
    fn end(&mut self, session: Id, end: End) -> Vec<Out> {
        let Some(mut held) = self.sessions.remove(&session) else {
            return Vec::new();
        };
        if let End::Close(reason) = end {
            let frame = held.session.close(reason);
            self.queue(Some(held.peer), frame);
        }
        if held.check {
            return Vec::new();
        }
        vec![Out::Detach { session }]
    }

    fn queue(&mut self, to: Option<Id>, frame: Vec<u8>) {
        self.outbox.push_back((to, frame));
    }

    /// Publishes what the pace lets go at `now`, in order.
    fn flush(&mut self, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        while let Some((_, frame)) = self.outbox.front() {
            if self.pacer.ready_at(now, frame.len()).is_some() {
                break;
            }
            let (to, frame) = self.outbox.pop_front().expect("there is a front");
            self.pacer.sent(now, frame.len());
            out.push(Out::Publish { to, frame });
        }
        out
    }
}

/// The answer to a check's question, `{"check": 1, "records": [{"kind",
/// "id"}, ...]}` with at most [`CHECK_RECORDS`] records: each record named
/// back with no `version`, which says this machine does not sync its kind.
/// `None` for a question that does not read.
pub fn check_answer(question: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(question).ok()?;
    if value["check"] != 1 {
        return None;
    }
    let asked = value["records"].as_array()?;
    if asked.len() > CHECK_RECORDS {
        return None;
    }
    let records = asked
        .iter()
        .map(|record| {
            let kind = record["kind"].as_str()?;
            let id = record["id"].as_str()?;
            Some(serde_json::json!({ "kind": kind, "id": id }))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(serde_json::json!({ "check": 1, "records": records }).to_string())
}
