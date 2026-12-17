//! When a session's sender makes a frame. A request, an answer, and the
//! first streamed record after a quiet spell go at once; other streamed
//! records wait up to 100 ms after the last frame, or until they fill a
//! frame, so that a reply streaming in many small deltas costs a few frames
//! rather than one each.

use std::time::{Duration, Instant};

use super::records::{Outgoing, Packer};

/// How long streamed records wait for others after the session's last
/// frame.
pub const BATCH_WINDOW: Duration = Duration::from_millis(100);

/// A session's records on their way into frames. It takes the time from
/// its caller and never reads a clock.
#[derive(Debug, Default)]
pub struct Batcher {
    packer: Packer,
    last_frame: Option<Instant>,
    /// When the oldest record waiting arrived.
    waiting_since: Option<Instant>,
}

impl Batcher {
    /// Takes a record and returns the frames' records to send now, if any.
    pub fn push(&mut self, record: &Outgoing, now: Instant) -> Vec<Vec<u8>> {
        self.push_encoded(&record.encode(), record.streamed(), now)
    }

    pub(crate) fn push_encoded(
        &mut self,
        record: &[u8],
        streamed: bool,
        now: Instant,
    ) -> Vec<Vec<u8>> {
        let quiet = self
            .last_frame
            .is_none_or(|last| now.duration_since(last) >= BATCH_WINDOW);
        if self.packer.is_empty() {
            self.waiting_since = Some(now);
        }
        self.packer.push(record);
        if !streamed || quiet {
            return self.take(now, true);
        }
        self.take(now, false)
    }

    /// When the records waiting are due, if any wait.
    pub fn deadline(&self) -> Option<Instant> {
        if self.packer.is_empty() {
            return None;
        }
        match self.last_frame {
            Some(last) => Some(last + BATCH_WINDOW),
            None => self.waiting_since,
        }
    }

    /// The frames' records due at `now`.
    pub fn poll(&mut self, now: Instant) -> Vec<Vec<u8>> {
        match self.deadline() {
            Some(due) if now >= due => self.take(now, true),
            _ => Vec::new(),
        }
    }

    /// Every record waiting, whatever the time.
    pub fn flush(&mut self, now: Instant) -> Vec<Vec<u8>> {
        self.take(now, true)
    }

    fn take(&mut self, now: Instant, all: bool) -> Vec<Vec<u8>> {
        let frames = if all {
            self.packer.take_all()
        } else {
            self.packer.take_full()
        };
        if !frames.is_empty() {
            self.last_frame = Some(now);
        }
        if self.packer.is_empty() {
            self.waiting_since = None;
        }
        frames
    }
}
