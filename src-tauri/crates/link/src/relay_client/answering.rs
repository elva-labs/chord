//! What a device answers when another device of the account opens a
//! session to it: every device answers a check of record versions, as the
//! account design's check of a record against another machine sets it out,
//! and only a device that hosts takes a session of Chord's protocol.
//!
//! A check is a session of purpose 2. Its first record is the question,
//! `{"check": 1, "records": [{"kind", "id"}, ...]}`, and the device answers
//! it with one record that names each record asked about with the highest
//! version it has read from the account, 0 where it follows the kind and
//! holds no such record, and no version where it does not follow the kind.
//! It then closes the session with reason 1.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use crate::account_crypto::relay::{accept, ProtocolRange, SessionEnds, SessionKeys};
use crate::account_crypto::wire::{CloseReason, FrameHeader, FrameKind, Id, Purpose};
use crate::account_records::{Reader, Version};
use crate::relay::records::{Incoming, Outgoing};
use crate::relay::session::{handshake_frame, End, Received, SeenOpens, Session};

use super::{Identity, Peers};

/// The most records one check asks about.
pub const CHECK_RECORDS: usize = 100;

/// What a device has read of the account's records, which it answers a
/// check from.
pub trait RecordVersions: Send + Sync {
    /// For each record of `records`, named by kind and id, the highest
    /// version this device has read from the account, a deleted one's too,
    /// with version 0 where it follows the kind and holds no such record,
    /// and `None` where it does not follow the kind. One answer per record,
    /// in the order asked. A check asks about all its records at once.
    fn versions(&self, records: &[(&str, &str)]) -> Vec<Option<Version>>;
}

/// A device that follows no kind of record: it answers every check with
/// no version.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoRecords;

impl RecordVersions for NoRecords {
    fn versions(&self, records: &[(&str, &str)]) -> Vec<Option<Version>> {
        vec![None; records.len()]
    }
}

/// A phone answers from its reader: the kinds the reader keeps, with no
/// version for the rest, and none at all while the reader cannot say, as
/// when the phone no longer holds its keys.
impl RecordVersions for Reader {
    fn versions(&self, records: &[(&str, &str)]) -> Vec<Option<Version>> {
        Reader::versions(self, records).unwrap_or_else(|_| vec![None; records.len()])
    }
}

/// The answer to a check's question with at most [`CHECK_RECORDS`]
/// records, each named back with the version `versions` gives it. `None`
/// for a question that does not read.
pub fn check_answer(question: &str, versions: &dyn RecordVersions) -> Option<String> {
    let value: Value = serde_json::from_str(question).ok()?;
    if value["check"] != 1 {
        return None;
    }
    let asked = value["records"].as_array()?;
    if asked.len() > CHECK_RECORDS {
        return None;
    }
    let named = asked
        .iter()
        .map(|record| Some((record["kind"].as_str()?, record["id"].as_str()?)))
        .collect::<Option<Vec<_>>>()?;
    let records: Vec<Value> = named
        .iter()
        .zip(versions.versions(&named))
        .map(|(&(kind, id), version)| match version {
            Some(held) => json!({
                "kind": kind, "id": id, "version": held.version, "deleted": held.deleted,
            }),
            None => json!({ "kind": kind, "id": id }),
        })
        .collect();
    Some(json!({ "check": 1, "records": records }).to_string())
}

/// An `open` this device took.
pub struct Accepted {
    pub keys: SessionKeys,
    /// The session is a check of record versions rather than a session of
    /// Chord's protocol.
    pub check: bool,
    /// The `accept` frame to send back.
    pub frame: Vec<u8>,
}

/// What this device answers to an `open` from `from` for `session`.
#[derive(Clone, Copy)]
pub struct Opening<'a> {
    pub me: &'a Identity,
    pub peers: &'a Peers,
    /// A device said it holds removals the server does not give this one:
    /// nothing is accepted until the log is read that far.
    pub withheld: bool,
    pub protocol: ProtocolRange,
    pub chord_version: &'a str,
}

impl Opening<'_> {
    /// Takes the `open` `body` from `from` for `session` when `from` may
    /// open this device, the handshake verifies and the session id is new
    /// from it, and says why not otherwise: a device whose removal this one
    /// holds is told only that it is not allowed.
    pub fn take(
        &self,
        seen: &mut SeenOpens,
        from: Id,
        session: Id,
        body: &[u8],
        now: Instant,
        unix: u64,
    ) -> Result<Accepted, CloseReason> {
        let certificate = match self.peers.allowed(&from) {
            Ok(_) if self.withheld => return Err(CloseReason::NotAllowed),
            Ok(certificate) => certificate,
            Err(CloseReason::Removed) => return Err(CloseReason::NotAllowed),
            Err(other) => return Err(other),
        };
        if !seen.first(from, session, now) {
            return Err(CloseReason::HandshakeFailed);
        }
        let ends = SessionEnds {
            account: self.me.account,
            client: from,
            host: self.me.device,
            session,
        };
        let (keys, opened, answer) = accept(
            &self.me.keys,
            &ends,
            &certificate.dsk,
            body,
            unix,
            self.protocol,
            self.chord_version,
        )
        .map_err(|_| CloseReason::HandshakeFailed)?;
        let check = match opened.purpose {
            Purpose::Session => false,
            Purpose::Check => true,
            Purpose::Unknown(_) => return Err(CloseReason::NotAllowed),
        };
        Ok(Accepted {
            keys,
            check,
            frame: handshake_frame(FrameKind::Accept, session, &answer),
        })
    }
}

/// One check this device holds, and the device that opened it.
struct Held {
    peer: Id,
    session: Session,
}

/// The checks a device holds, each answered once from what it has read of
/// the account and then closed. Every call answers with the frames to send,
/// each with the device it goes to.
pub struct Checks {
    versions: Arc<dyn RecordVersions>,
    held: HashMap<Id, Held>,
}

impl Checks {
    pub fn new(versions: Arc<dyn RecordVersions>) -> Self {
        Checks {
            versions,
            held: HashMap::new(),
        }
    }

    /// Holds the check `peer` opened as `session`, once its `open` was
    /// taken with `keys`.
    pub fn take(&mut self, peer: Id, session: Id, keys: SessionKeys, now: Instant) {
        self.held.insert(
            session,
            Held {
                peer,
                session: Session::new(keys, now),
            },
        );
    }

    /// Whether `session` is a check held here.
    pub fn holds(&self, session: &Id) -> bool {
        self.held.contains_key(session)
    }

    /// A `data` or `close` frame of a check from `from`. The first record
    /// is the question: it is answered and the check closed with reason 1,
    /// and a question that does not read closes it as unreadable.
    pub fn heard(
        &mut self,
        from: Id,
        header: &FrameHeader,
        body: &[u8],
        now: Instant,
    ) -> Vec<(Id, Vec<u8>)> {
        let Some(held) = self.held.get_mut(&header.session) else {
            return Vec::new();
        };
        if held.peer != from {
            return Vec::new();
        }
        let received = held.session.receive(header, body, now);
        self.answer(header.session, received, now)
    }

    /// What is due at `now`: gaps that did not fill and checks at their day.
    pub fn poll(&mut self, now: Instant) -> Vec<(Id, Vec<u8>)> {
        let ids: Vec<Id> = self.held.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            let Some(held) = self.held.get_mut(&id) else {
                continue;
            };
            let peer = held.peer;
            match held.session.poll(now) {
                Ok(frames) => out.extend(frames.into_iter().map(|frame| (peer, frame))),
                Err(end) => out.extend(self.end(id, end)),
            }
        }
        out
    }

    /// When [`Checks::poll`] next has something to do.
    pub fn deadline(&self) -> Option<Instant> {
        self.held
            .values()
            .filter_map(|held| held.session.deadline())
            .min()
    }

    /// Closes every check whose device `reason` gives a reason for.
    pub fn close(&mut self, reason: impl Fn(&Id) -> Option<CloseReason>) -> Vec<(Id, Vec<u8>)> {
        let ending: Vec<(Id, CloseReason)> = self
            .held
            .iter()
            .filter_map(|(id, held)| reason(&held.peer).map(|reason| (*id, reason)))
            .collect();
        let mut out = Vec::new();
        for (id, reason) in ending {
            out.extend(self.end(id, End::Close(reason)));
        }
        out
    }

    /// Lets go of every check without a word, as when the connection
    /// dropped.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    fn answer(&mut self, session: Id, received: Received, now: Instant) -> Vec<(Id, Vec<u8>)> {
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
        let Some(answer) = check_answer(&question, &*self.versions) else {
            return self.end(session, End::Close(CloseReason::Unreadable));
        };
        let Some(held) = self.held.get_mut(&session) else {
            return Vec::new();
        };
        let peer = held.peer;
        match held.session.send(&Outgoing::Message(answer), now) {
            Ok(frames) => {
                let mut out: Vec<_> = frames.into_iter().map(|frame| (peer, frame)).collect();
                out.extend(self.end(session, End::Close(CloseReason::Done)));
                out
            }
            Err(end) => self.end(session, end),
        }
    }

    /// Ends a check: a `close` goes when this side ends it.
    fn end(&mut self, session: Id, end: End) -> Vec<(Id, Vec<u8>)> {
        let Some(mut held) = self.held.remove(&session) else {
            return Vec::new();
        };
        match end {
            End::Close(reason) => vec![(held.peer, held.session.close(reason))],
            End::Closed(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
#[path = "answering/tests.rs"]
mod tests;
