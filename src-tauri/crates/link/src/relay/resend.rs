//! The frames a device published lately, to publish again when a
//! connection changes. A connection that takes a client id over is
//! subscribed only after the broker took it over, and what the broker had
//! for that client id meanwhile is dropped, as is what the connection it
//! replaced had yet to send. Frames published again are read once: the
//! receiver drops a frame it has delivered or holds, as it does a publish
//! the broker delivers twice.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::account_crypto::wire::Id;

use super::pace::{BEHIND_BYTES, BEHIND_FRAMES};

/// How long a frame published is kept to publish again: longer than a
/// connection made again takes to be subscribed.
pub const RESEND_WINDOW: Duration = Duration::from_secs(10);

/// The frames published to single devices within [`RESEND_WINDOW`], at
/// most [`BEHIND_FRAMES`] of them and [`BEHIND_BYTES`] together. It takes
/// the time from its caller and never reads a clock. The frames
/// [`Sent::again`] hands out are published ahead of any other.
#[derive(Debug, Default)]
pub struct Sent {
    frames: VecDeque<(Instant, Id, Vec<u8>)>,
    bytes: usize,
    /// How many of the frames published next go again, and are kept
    /// already.
    again: usize,
}

impl Sent {
    /// Notes `frame`, published to `to` at `now`, unless it goes again.
    pub fn sent(&mut self, now: Instant, to: Id, frame: &[u8]) {
        if self.again > 0 {
            self.again -= 1;
            return;
        }
        self.forget_before(now);
        self.frames.push_back((now, to, frame.to_vec()));
        self.bytes += frame.len();
        while self.frames.len() > BEHIND_FRAMES || self.bytes > BEHIND_BYTES {
            self.pop();
        }
    }

    /// The frames to publish again at `now`, to `to` or to every device,
    /// the latest first: the frames a change of connection lost are the
    /// last ones published before it.
    pub fn again(&mut self, now: Instant, to: Option<Id>) -> Vec<(Id, Vec<u8>)> {
        self.forget_before(now);
        let again: Vec<(Id, Vec<u8>)> = self
            .frames
            .iter()
            .rev()
            .filter(|(_, device, _)| to.is_none_or(|to| to == *device))
            .map(|(_, device, frame)| (*device, frame.clone()))
            .collect();
        self.again += again.len();
        again
    }

    fn forget_before(&mut self, now: Instant) {
        while self
            .frames
            .front()
            .is_some_and(|(at, _, _)| now.saturating_duration_since(*at) >= RESEND_WINDOW)
        {
            self.pop();
        }
    }

    fn pop(&mut self) {
        if let Some((_, _, frame)) = self.frames.pop_front() {
            self.bytes -= frame.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(byte: u8) -> Id {
        Id::from([byte; 16])
    }

    /// Publishes again what `sent` hands out, as its runner does.
    fn publish_again(sent: &mut Sent, now: Instant, to: Option<Id>) -> Vec<(Id, Vec<u8>)> {
        let again = sent.again(now, to);
        for (to, frame) in &again {
            sent.sent(now, *to, frame);
        }
        again
    }

    #[test]
    fn frames_go_again_the_latest_first_to_the_device_asked_for() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        sent.sent(t0, id(1), b"a");
        sent.sent(t0, id(2), b"b");
        sent.sent(t0 + Duration::from_millis(10), id(1), b"c");
        assert_eq!(
            publish_again(&mut sent, t0, Some(id(1))),
            vec![(id(1), b"c".to_vec()), (id(1), b"a".to_vec())]
        );
        // Published again, they are not kept twice, and keep the order
        // they were first published in for another change of connection.
        sent.sent(t0, id(2), b"d");
        assert_eq!(
            publish_again(&mut sent, t0, None),
            vec![
                (id(2), b"d".to_vec()),
                (id(1), b"c".to_vec()),
                (id(2), b"b".to_vec()),
                (id(1), b"a".to_vec())
            ]
        );
    }

    #[test]
    fn a_frame_older_than_the_window_is_not_sent_again() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        sent.sent(t0, id(1), b"old");
        sent.sent(t0 + Duration::from_secs(1), id(1), b"new");
        let later = t0 + RESEND_WINDOW;
        assert_eq!(
            publish_again(&mut sent, later, None),
            vec![(id(1), b"new".to_vec())]
        );
        assert!(publish_again(&mut sent, later + Duration::from_secs(1), None).is_empty());
    }

    #[test]
    fn what_is_kept_is_bounded_by_frames_and_by_bytes() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        for n in 0..BEHIND_FRAMES + 5 {
            sent.sent(t0, id(1), &n.to_le_bytes());
        }
        let again = publish_again(&mut sent, t0, None);
        assert_eq!(again.len(), BEHIND_FRAMES);
        assert_eq!(again[0].1, (BEHIND_FRAMES + 4).to_le_bytes());

        let mut sent = Sent::default();
        let big = vec![0u8; BEHIND_BYTES / 2 + 1];
        sent.sent(t0, id(1), &big);
        sent.sent(t0, id(1), &big);
        assert_eq!(publish_again(&mut sent, t0, None).len(), 1);
    }
}
