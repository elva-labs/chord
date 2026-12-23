//! A connection's pace: under 80 publishes and 409,600 bytes in any
//! second, below what IoT allows a connection, so that the broker never
//! has to slow the sender down. A device that hosts on its client's
//! connection paces both sides with one pacer, each in turn.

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

/// One of the two sides that publish on a device's connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The device as a client: sessions it opened and what it answers.
    Client,
    /// The device's hosting: sessions opened to it.
    Host,
}

/// The pace of a connection the client and the hosting both publish on.
/// While both have a frame waiting they take turns, a frame each, so a
/// large transfer on one side holds the other back by one frame at most.
#[derive(Debug, Default)]
pub struct Turns {
    pacer: Pacer,
    /// Whose frame goes next while both have one waiting.
    next: Option<Side>,
}

impl Turns {
    #[cfg(any(test, feature = "test-support"))]
    pub fn limited(publishes: usize) -> Self {
        Self {
            pacer: Pacer::new(publishes, MAX_BYTES_PER_SECOND as usize),
            next: None,
        }
    }
    /// Which side's frame goes at `now`, noted as published, given the size
    /// of the frame each has waiting: `None` while neither may go.
    pub fn take(
        &mut self,
        now: Instant,
        client: Option<usize>,
        host: Option<usize>,
    ) -> Option<Side> {
        let (side, bytes) = self.first(client, host)?;
        if self.pacer.ready_at(now, bytes).is_some() {
            return None;
        }
        self.pacer.sent(now, bytes);
        self.next = Some(match side {
            Side::Client => Side::Host,
            Side::Host => Side::Client,
        });
        Some(side)
    }

    /// When the next frame of those waiting may go, as in [`Turns::take`].
    pub fn due(
        &mut self,
        now: Instant,
        client: Option<usize>,
        host: Option<usize>,
    ) -> Option<Instant> {
        let (_, bytes) = self.first(client, host)?;
        Some(self.pacer.due(now, bytes))
    }

    /// Charge the upload batch at broker receipt. A stalled writer can
    /// otherwise release several seconds of publishes in one burst.
    pub fn confirmed(&mut self, since: Instant, now: Instant) {
        for (at, _) in self
            .pacer
            .sent
            .iter_mut()
            .rev()
            .take_while(|(at, _)| *at >= since)
        {
            *at = now;
        }
    }

    /// Notes a publish of `bytes` at `now` that went without waiting.
    pub fn sent(&mut self, now: Instant, bytes: usize) {
        self.pacer.sent(now, bytes);
    }

    fn first(&self, client: Option<usize>, host: Option<usize>) -> Option<(Side, usize)> {
        match (client, host) {
            (Some(client), Some(host)) => Some(match self.next {
                Some(Side::Host) => (Side::Host, host),
                _ => (Side::Client, client),
            }),
            (Some(client), None) => Some((Side::Client, client)),
            (None, Some(host)) => Some((Side::Host, host)),
            (None, None) => None,
        }
    }
}
