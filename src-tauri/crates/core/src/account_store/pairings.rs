//! The pairings this machine took part in: those it started to join an
//! account, which is what the limit on failed pairings counts, and those it
//! answered for another machine.
//!
//! Every pairing this machine starts is noted, with when it started, before
//! it is posted, and the note goes when the pairing ends `joined`. So every
//! pairing that did not end `joined` counts: a mismatch, a decline, one that
//! ran out, and one a restart abandoned. While three of them started within
//! the last hour, the machine offers only typing the account key, until the
//! third most recent is an hour old. A pairing whose seal opened is marked
//! so in the same save that keeps the key, and is not counted.
//!
//! The notes are part of the account's record, so they outlast a dropped
//! session and a new sign-in to the same account, and go with a wipe. All
//! of the rule is here and the record holds only its bytes, so moving the
//! notes elsewhere touches this file and the record's one field.

use crate::account_crypto::wire::Id;

/// How long a started pairing counts, in seconds.
pub const WINDOW: u64 = 3600;
/// How many pairings that did not join, within [`WINDOW`], stop the next.
pub const LIMIT: usize = 3;

/// The length of one note in the record's bytes: the pairing id, when it
/// started, and whether its seal opened.
const NOTE: usize = 16 + 8 + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartedPairing {
    pub pairing: Id,
    /// Seconds since the Unix epoch, by the clock that started it.
    pub started: u64,
    /// The seal opened and the key is kept; telling the server `joined` may
    /// be left.
    pub opened: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartedPairings(Vec<StartedPairing>);

impl StartedPairings {
    fn counted(&self, now: u64) -> impl Iterator<Item = &StartedPairing> {
        self.0
            .iter()
            .filter(move |note| !note.opened && note.started.saturating_add(WINDOW) > now)
    }

    /// When the machine may start a pairing again, while [`LIMIT`] of those
    /// that did not join started within the last hour; `None` when it may
    /// now.
    pub fn blocked_until(&self, now: u64) -> Option<u64> {
        let mut starts: Vec<u64> = self.counted(now).map(|note| note.started).collect();
        if starts.len() < LIMIT {
            return None;
        }
        starts.sort_unstable_by(|a, b| b.cmp(a));
        Some(starts[LIMIT - 1].saturating_add(WINDOW))
    }

    /// Notes a pairing started at `now`, and forgets those that no longer
    /// count. `now` is this machine's clock, never a time the server gave:
    /// a clock set forward an hour clears the count for good.
    pub fn start(&mut self, pairing: Id, now: u64) {
        self.0
            .retain(|note| note.opened || note.started.saturating_add(WINDOW) > now);
        self.0.push(StartedPairing {
            pairing,
            started: now,
            opened: false,
        });
    }

    pub fn open(&mut self, pairing: &Id) {
        for note in self.0.iter_mut().filter(|note| note.pairing == *pairing) {
            note.opened = true;
        }
    }

    /// Forgets a pairing: it joined, or it was never posted.
    pub fn forget(&mut self, pairing: &Id) {
        self.0.retain(|note| note.pairing != *pairing);
    }

    /// The pairings whose seal opened and that are not yet known to have
    /// told the server `joined`.
    pub fn opened(&self) -> Vec<Id> {
        self.0
            .iter()
            .filter(|note| note.opened)
            .map(|note| note.pairing)
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(NOTE * self.0.len());
        for note in &self.0 {
            bytes.extend_from_slice(note.pairing.as_bytes());
            bytes.extend_from_slice(&note.started.to_be_bytes());
            bytes.push(u8::from(note.opened));
        }
        bytes
    }

    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (notes, rest) = bytes.as_chunks::<NOTE>();
        if !rest.is_empty() {
            return None;
        }
        notes
            .iter()
            .map(|note| {
                let opened = match note[24] {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                Some(StartedPairing {
                    pairing: Id::from(<[u8; 16]>::try_from(&note[..16]).ok()?),
                    started: u64::from_be_bytes(note[16..24].try_into().ok()?),
                    opened,
                })
            })
            .collect::<Option<Vec<_>>>()
            .map(StartedPairings)
    }
}

/// The length of one approval note: the pairing id, the joining device's
/// id, when it was answered, and whether this machine has seen it end.
const APPROVAL: usize = 16 + 16 + 8 + 1;

/// A pairing this machine answered, with the joining device it sealed the
/// key to. The device id is the one bound into the SPAKE2 identities and
/// the seal, and the one whose certificate the outcome is checked against.
///
/// A note is made only after the device list, read for the approval, showed
/// no certificate under that id that verifies: a joining device has none
/// until it opens the seal. So a certificate that verifies under it later
/// is the new machine's, not one that was there before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval {
    pub pairing: Id,
    pub joiner: Id,
    pub answered: u64,
    /// This machine has seen the pairing end, or declined it.
    pub ended: bool,
}

/// The pairings this machine answered. A note stays after the pairing ends,
/// so that the same pairing is never answered twice, and goes an hour after
/// its answer, when a pairing's ten minutes have long passed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Approvals(Vec<Approval>);

impl Approvals {
    pub fn add(&mut self, approval: Approval) {
        self.0.retain(|note| {
            note.pairing != approval.pairing
                && note.answered.saturating_add(WINDOW) > approval.answered
        });
        self.0.push(approval);
    }

    /// The note of a pairing this machine answered and has not seen end.
    pub fn get(&self, pairing: &Id) -> Option<&Approval> {
        self.0
            .iter()
            .find(|note| note.pairing == *pairing && !note.ended)
    }

    /// Whether this machine answered the pairing, ended or not.
    pub fn answered(&self, pairing: &Id) -> bool {
        self.0.iter().any(|note| note.pairing == *pairing)
    }

    pub fn end(&mut self, pairing: &Id) {
        for note in self.0.iter_mut().filter(|note| note.pairing == *pairing) {
            note.ended = true;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(APPROVAL * self.0.len());
        for note in &self.0 {
            bytes.extend_from_slice(note.pairing.as_bytes());
            bytes.extend_from_slice(note.joiner.as_bytes());
            bytes.extend_from_slice(&note.answered.to_be_bytes());
            bytes.push(u8::from(note.ended));
        }
        bytes
    }

    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (notes, rest) = bytes.as_chunks::<APPROVAL>();
        if !rest.is_empty() {
            return None;
        }
        notes
            .iter()
            .map(|note| {
                let ended = match note[40] {
                    0 => false,
                    1 => true,
                    _ => return None,
                };
                Some(Approval {
                    pairing: Id::from(<[u8; 16]>::try_from(&note[..16]).ok()?),
                    joiner: Id::from(<[u8; 16]>::try_from(&note[16..32]).ok()?),
                    answered: u64::from_be_bytes(note[32..40].try_into().ok()?),
                    ended,
                })
            })
            .collect::<Option<Vec<_>>>()
            .map(Approvals)
    }
}
