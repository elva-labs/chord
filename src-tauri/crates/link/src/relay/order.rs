//! Putting one direction of a session back in order. IoT may deliver
//! publishes out of order and may deliver one twice; each direction counts
//! its frames from 1, and the receiver delivers them in counter order,
//! drops what it has delivered or holds, and holds a frame that arrives
//! early until the gap before it fills.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The most frames held while a gap is open.
pub const HOLD_FRAMES: usize = 256;

/// How long the next missing counter may stay missing.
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
    advanced: Option<Instant>,
    /// Frames that arrived early, each with when it arrived.
    held: BTreeMap<u64, (Instant, T)>,
}

impl<T> Default for Reorder<T> {
    fn default() -> Self {
        Reorder {
            next: 1,
            advanced: None,
            held: BTreeMap::new(),
        }
    }
}

impl<T> Reorder<T> {
    /// Takes the frame of `counter` and returns the frames now due, in
    /// order: none when it is early or one already seen.
    pub fn receive(&mut self, counter: u64, frame: T, now: Instant) -> Result<Vec<T>, Gap> {
        let held = self.held.len();
        let due = self.receive_pending(counter, frame, now)?;
        if self.held.len() > held {
            self.check(now)?;
        }
        Ok(due)
    }

    /// During an inbox drain, only the space limit applies. The owner
    /// checks the age of any remaining gap after processing queued input.
    pub(super) fn receive_pending(
        &mut self,
        counter: u64,
        frame: T,
        now: Instant,
    ) -> Result<Vec<T>, Gap> {
        if self.seen(counter) {
            return Ok(Vec::new());
        }
        if counter > self.next {
            if self.held.len() >= HOLD_FRAMES {
                return Err(Gap);
            }
            self.held.insert(counter, (now, frame));
            return Ok(Vec::new());
        }
        let mut due = vec![frame];
        self.next += 1;
        while let Some((_, frame)) = self.held.remove(&self.next) {
            due.push(frame);
            self.next += 1;
        }
        self.advanced = (!self.held.is_empty()).then_some(now);
        Ok(due)
    }

    /// Only delivery of the missing counter buys time. A held frame
    /// cannot keep a session waiting for more than two hold intervals.
    pub fn check(&self, now: Instant) -> Result<(), Gap> {
        if self.deadline().is_some_and(|due| now >= due) {
            Err(Gap)
        } else {
            Ok(())
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        let oldest = self.held.values().map(|(at, _)| *at).min()?;
        let progress = self.advanced.unwrap_or(oldest).max(oldest);
        Some((progress + HOLD_TIME).min(oldest + 2 * HOLD_TIME))
    }

    pub(super) fn seen(&self, counter: u64) -> bool {
        counter < self.next || self.held.contains_key(&counter)
    }

    /// The counter of the next frame to deliver.
    pub fn next(&self) -> u64 {
        self.next
    }
}
