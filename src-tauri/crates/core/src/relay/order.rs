//! Putting one direction of a session back in order. IoT may deliver
//! publishes out of order and may deliver one twice; each direction counts
//! its frames from 1, and the receiver delivers them in counter order,
//! drops what it has delivered or holds, and holds a frame that arrives
//! early until the gap before it fills.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The most frames held while a gap is open.
pub const HOLD_FRAMES: usize = 256;

/// How long a gap may stay open.
pub const HOLD_TIME: Duration = Duration::from_secs(2);

/// A gap did not fill: too many frames came after it, or it stayed open
/// too long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap;

/// One direction's frames, opened, on their way to being delivered. It
/// takes the time from its caller and never reads a clock.
#[derive(Debug)]
pub struct Reorder<T> {
    next: u64,
    /// Frames that arrived early, each with when it arrived.
    held: BTreeMap<u64, (Instant, T)>,
}

impl<T> Default for Reorder<T> {
    fn default() -> Self {
        Reorder {
            next: 1,
            held: BTreeMap::new(),
        }
    }
}

impl<T> Reorder<T> {
    /// Takes the frame of `counter` and returns the frames now due, in
    /// order: none when it is early or one already seen.
    pub fn receive(&mut self, counter: u64, frame: T, now: Instant) -> Result<Vec<T>, Gap> {
        if counter < self.next || self.held.contains_key(&counter) {
            return Ok(Vec::new());
        }
        if counter > self.next {
            if self.held.len() >= HOLD_FRAMES {
                return Err(Gap);
            }
            self.held.insert(counter, (now, frame));
            self.check(now)?;
            return Ok(Vec::new());
        }
        let mut due = vec![frame];
        self.next += 1;
        while let Some((_, frame)) = self.held.remove(&self.next) {
            due.push(frame);
            self.next += 1;
        }
        Ok(due)
    }

    /// Fails when a gap has been open for [`HOLD_TIME`].
    pub fn check(&self, now: Instant) -> Result<(), Gap> {
        match self.gap_since() {
            Some(since) if now.duration_since(since) >= HOLD_TIME => Err(Gap),
            _ => Ok(()),
        }
    }

    /// When the open gap must have filled, if one is open.
    pub fn deadline(&self) -> Option<Instant> {
        self.gap_since().map(|since| since + HOLD_TIME)
    }

    /// When the oldest frame held arrived: a gap has been open since then.
    fn gap_since(&self) -> Option<Instant> {
        self.held.values().map(|(at, _)| *at).min()
    }

    /// The counter of the next frame to deliver.
    pub fn next(&self) -> u64 {
        self.next
    }
}
