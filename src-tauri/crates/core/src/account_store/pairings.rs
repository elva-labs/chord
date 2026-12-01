//! The pairings this machine started to join an account, which is what the
//! limit on failed pairings counts.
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
