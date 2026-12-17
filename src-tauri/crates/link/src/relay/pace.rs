//! A connection's pace: under 80 publishes and 409,600 bytes in any
//! second, below what IoT allows a connection, so that the broker never
//! has to slow the sender down.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::account_crypto::wire::{MAX_BYTES_PER_SECOND, MAX_PUBLISHES_PER_SECOND};

const SECOND: Duration = Duration::from_secs(1);

/// The most frames a device keeps waiting in one place, unsent or unread:
/// ten seconds of a connection's publishes.
pub const BEHIND_FRAMES: usize = 800;

/// The most bytes a device keeps waiting in one place, unsent or unread:
/// ten seconds of a connection's bytes.
pub const BEHIND_BYTES: usize = 4_096_000;

/// The publishes of the last second. It takes the time from its caller and
/// never reads a clock.
#[derive(Debug)]
pub struct Pacer {
    publishes: usize,
    bytes: usize,
    sent: VecDeque<(Instant, usize)>,
    sent_bytes: usize,
}

impl Default for Pacer {
    fn default() -> Self {
        Self::new(
            usize::try_from(MAX_PUBLISHES_PER_SECOND).expect("80 fits"),
            usize::try_from(MAX_BYTES_PER_SECOND).expect("409,600 fits"),
        )
    }
}

impl Pacer {
    /// A pacer of at most `publishes` and `bytes` a second.
    pub fn new(publishes: usize, bytes: usize) -> Self {
        Pacer {
            publishes,
            bytes,
            sent: VecDeque::new(),
            sent_bytes: 0,
        }
    }

    /// When a publish of `bytes` may go: `None` when it may go at `now`,
    /// otherwise the first time it may.
    pub fn ready_at(&mut self, now: Instant, bytes: usize) -> Option<Instant> {
        self.forget_before(now);
        let mut count = self.sent.len();
        let mut total = self.sent_bytes;
        if count < self.publishes && total + bytes <= self.bytes {
            return None;
        }
        for &(at, size) in &self.sent {
            count -= 1;
            total -= size;
            if count < self.publishes && total + bytes <= self.bytes {
                return Some(at + SECOND);
            }
        }
        Some(now + SECOND)
    }

    /// When a publish of `bytes` is due: `now` when it may go at once,
    /// otherwise the first time it may.
    pub fn due(&mut self, now: Instant, bytes: usize) -> Instant {
        self.ready_at(now, bytes).unwrap_or(now)
    }

    /// Notes a publish of `bytes` at `now`.
    pub fn sent(&mut self, now: Instant, bytes: usize) {
        self.forget_before(now);
        self.sent.push_back((now, bytes));
        self.sent_bytes += bytes;
    }

    fn forget_before(&mut self, now: Instant) {
        while let Some(&(at, size)) = self.sent.front() {
            if now.duration_since(at) < SECOND {
                break;
            }
            self.sent.pop_front();
            self.sent_bytes -= size;
        }
    }
}
