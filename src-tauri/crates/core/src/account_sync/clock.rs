//! This machine's hybrid logical clock. It never issues a time lower than
//! one it has issued or seen within the margin, and it is kept with the
//! rest of the sync state, so it goes on from where it was after a restart.
//!
//! A time more than [`MARGIN_MS`] ahead of this machine's wall clock is
//! outside the margin. The clock does not move forward from such a time;
//! a field whose entry holds one is changed at that entry's time with the
//! counter one higher, and the clock stays where it was.

use serde::{Deserialize, Serialize};

use super::body::{Entry, Stamp};

/// How far ahead of this machine's wall clock a time may be and still move
/// the clock: ten minutes.
pub const MARGIN_MS: u64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Clock {
    /// The highest time issued or taken in.
    last: Stamp,
}

impl Clock {
    pub fn last(&self) -> Stamp {
        self.last
    }

    /// Whether `stamp` is more than the margin ahead of `now_ms`.
    pub fn outside_margin(stamp: Stamp, now_ms: u64) -> bool {
        stamp.ms > now_ms.saturating_add(MARGIN_MS)
    }

    /// A new time: the wall clock when it is ahead of every time issued or
    /// seen, otherwise the last time with the counter one higher.
    pub fn tick(&mut self, now_ms: u64) -> Stamp {
        let next = if now_ms > self.last.ms {
            Stamp::new(now_ms, 0)
        } else {
            self.last.next()
        };
        self.last = next.max(self.last);
        next
    }

    /// Takes in a time seen in a record, unless it is outside the margin.
    pub fn observe(&mut self, stamp: Stamp, now_ms: u64) {
        if !Self::outside_margin(stamp, now_ms) {
            self.last = self.last.max(stamp);
        }
    }

    /// The time to write a change to a field at, whose entry is `current`:
    /// one past an entry outside the margin, leaving the clock as it is,
    /// otherwise a tick after taking the entry's time in.
    pub fn stamp_over(&mut self, current: Option<&Entry>, now_ms: u64) -> Stamp {
        match current {
            Some(entry) if Self::outside_margin(entry.stamp, now_ms) => entry.stamp.next(),
            Some(entry) => {
                self.observe(entry.stamp, now_ms);
                self.tick(now_ms)
            }
            None => self.tick(now_ms),
        }
    }
}
