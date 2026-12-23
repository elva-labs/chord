//! The frames of sessions a device published lately, to publish again
//! when a connection changes. A connection that takes a client id over is
//! subscribed only after the broker took it over, and what the broker had
//! for that client id meanwhile is dropped, as is what the connection it
//! replaced had yet to send. Frames published again are read once: the
//! receiver drops a frame it has delivered or holds, as it does a publish
//! the broker delivers twice.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::account_crypto::wire::{FrameHeader, Id, NO_SESSION};

use super::pace::{BEHIND_BYTES, BEHIND_FRAMES};

/// How long a frame published is kept to publish again: longer than a
/// connection made again takes to be subscribed and say it is here, and
/// short, as all of it goes ahead of what waits, at the connection's pace.
pub const RESEND_WINDOW: Duration = Duration::from_secs(3);

/// The frames of sessions published to single devices within
/// [`RESEND_WINDOW`], at most [`BEHIND_FRAMES`] of them and
/// [`BEHIND_BYTES`] together. A frame of no session, a `here`, is not
/// kept: one published again would name a connection gone by. It takes
/// the time from its caller and never reads a clock. The frames
/// [`Sent::again`] hands out are published ahead of any other.
#[derive(Debug, Default)]
pub struct Sent {
    frames: VecDeque<Kept>,
    bytes: usize,
    /// How many of the frames published next go again, and are kept
    /// already.
    again: usize,
}

#[derive(Debug)]
struct Kept {
    at: Instant,
    to: Id,
    session: Id,
    frame: Vec<u8>,
}

impl Sent {
    /// A requested frame precedes new traffic and is already in the session cache.
    pub fn retry(&mut self) {
        self.again += 1;
    }

    /// A frame at this zero-based position leaves the outbox without
    /// being published. Only the leading replay frames count toward `again`.
    pub fn discard_queued(&mut self, position: usize) {
        if position < self.again {
            self.again -= 1;
        }
    }

    /// Notes `frame`, published to `to` at `now`, unless it goes again.
    pub fn sent(&mut self, now: Instant, to: Id, frame: &[u8]) {
        if self.again > 0 {
            self.again -= 1;
            return;
        }
        self.forget_old(now);
        let Some(session) = FrameHeader::parse(frame)
            .ok()
            .map(|(header, _)| header.session)
            .filter(|session| *session != NO_SESSION)
        else {
            return;
        };
        self.frames.push_back(Kept {
            at: now,
            to,
            session,
            frame: frame.to_vec(),
        });
        self.bytes += frame.len();
        while self.frames.len() > BEHIND_FRAMES || self.bytes > BEHIND_BYTES {
            self.pop();
        }
    }

    /// On local takeover the socket can have a whole window of unsent
    /// frames, so drain in order. When a peer resubscribes, a short hole
    /// near the end can already be timed by a newer frame. Move the tail
    /// ahead of the middle, keeping each range in order. Start with enough
    /// of the prefix that the remaining replay fits the older receiver's
    /// two-second hold even when the entire window was lost.
    pub fn again(&mut self, now: Instant, to: Option<Id>) -> Vec<(Id, Vec<u8>)> {
        self.forget_old(now);
        let mut frames: Vec<_> = self
            .frames
            .iter()
            .filter(|k| to.is_none_or(|to| k.to == to))
            .collect();
        if to.is_some() {
            let prefix = frames.partition_point(|k| {
                now.saturating_duration_since(k.at) > Duration::from_millis(1900)
            });
            let tail = frames.partition_point(|k| {
                now.saturating_duration_since(k.at) > Duration::from_millis(650)
            });
            frames[prefix..].rotate_left(tail - prefix);
        }
        let again: Vec<_> = frames
            .into_iter()
            .map(|k| (k.to, k.frame.clone()))
            .collect();
        self.again += again.len();
        again
    }

    /// A client can change connections again while replay is in flight.
    /// Keep a replayed frame and the suffix following it in their original
    /// order, without appending another copy.
    pub fn submitted(&mut self, now: Instant, to: Id, frame: &[u8]) {
        if self.again > 0 {
            if let Some(kept) = self.frames.iter().find(|f| f.to == to && f.frame == frame) {
                self.retain_from(kept.at, now);
            }
        }
        self.sent(now, to, frame);
    }

    /// A batch still in transit starts its replay window when the broker
    /// answers the check behind it, or when the connection is replaced.
    pub fn retain_from(&mut self, since: Instant, now: Instant) {
        for kept in self.frames.iter_mut().rev().take_while(|k| k.at >= since) {
            kept.at = now;
        }
    }

    /// Forgets the frames older than [`RESEND_WINDOW`] at `now`.
    pub fn forget_old(&mut self, now: Instant) {
        while self
            .frames
            .front()
            .is_some_and(|kept| now.saturating_duration_since(kept.at) >= RESEND_WINDOW)
        {
            self.pop();
        }
    }

    /// Forgets the frames of `session`, which ended.
    pub fn forget_session(&mut self, session: Id) {
        self.retain(|kept| kept.session != session);
    }

    /// Keeps only the frames published to devices `keep` says.
    pub fn keep_devices(&mut self, keep: impl Fn(&Id) -> bool) {
        self.retain(|kept| keep(&kept.to));
    }

    fn retain(&mut self, keep: impl Fn(&Kept) -> bool) {
        self.frames.retain(|kept| keep(kept));
        self.bytes = self.frames.iter().map(|kept| kept.frame.len()).sum();
    }

    fn pop(&mut self) {
        if let Some(kept) = self.frames.pop_front() {
            self.bytes -= kept.frame.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account_crypto::wire::FrameKind;

    fn id(byte: u8) -> Id {
        Id::from([byte; 16])
    }

    /// The frame numbered `counter` of the session `session`, of `bytes`.
    fn frame(session: u8, counter: u64, bytes: usize) -> Vec<u8> {
        FrameHeader {
            kind: FrameKind::Data,
            session: id(session),
            counter,
        }
        .frame(&vec![0; bytes])
        .unwrap()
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
    fn frames_go_again_in_publication_order_to_the_device_asked_for() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        let (a, b, c, d) = (
            frame(1, 1, 1),
            frame(2, 1, 1),
            frame(1, 2, 1),
            frame(2, 2, 1),
        );
        sent.sent(t0, id(1), &a);
        sent.sent(t0, id(2), &b);
        sent.sent(t0 + Duration::from_millis(10), id(1), &c);
        assert_eq!(
            publish_again(&mut sent, t0, Some(id(1))),
            vec![(id(1), a.clone()), (id(1), c.clone())]
        );
        // Published again, they are not kept twice, and keep the order
        // they were first published in for another change of connection.
        sent.sent(t0, id(2), &d);
        assert_eq!(
            publish_again(&mut sent, t0, None),
            vec![(id(1), a), (id(2), b), (id(1), c), (id(2), d)]
        );
    }

    #[test]
    fn an_upload_can_outlive_the_replay_window_on_two_connections() {
        let start = Instant::now();
        let mut sent = Sent::default();
        let before = frame(1, 1, 1);
        let upload = frame(1, 2, 100_000);
        sent.submitted(start, id(1), &before);
        let mut now = start + Duration::from_secs(1);
        sent.submitted(now, id(1), &upload);
        for _ in 0..2 {
            let replaced = now + RESEND_WINDOW * 2;
            sent.retain_from(now, replaced);
            let replay = sent.again(replaced, None);
            assert_eq!(replay, [(id(1), upload.clone())]);
            now = replaced + Duration::from_millis(100);
            sent.submitted(now, id(1), &replay[0].1);
        }
        assert!(sent.again(now + RESEND_WINDOW, None).is_empty());
    }

    #[test]
    fn a_here_is_not_kept() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        let here = FrameHeader {
            kind: FrameKind::Here,
            session: NO_SESSION,
            counter: 7,
        }
        .frame(b"here")
        .unwrap();
        sent.sent(t0, id(1), &here);
        sent.sent(t0, id(1), b"not a frame");
        assert!(publish_again(&mut sent, t0, None).is_empty());
    }

    #[test]
    fn a_frame_older_than_the_window_is_not_sent_again() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        sent.sent(t0, id(1), &frame(1, 1, 1));
        let new = frame(1, 2, 1);
        sent.sent(t0 + Duration::from_secs(1), id(1), &new);
        let later = t0 + RESEND_WINDOW;
        assert_eq!(publish_again(&mut sent, later, None), vec![(id(1), new)]);
        assert!(publish_again(&mut sent, later + Duration::from_secs(1), None).is_empty());
    }

    #[test]
    fn the_frames_of_an_ended_session_or_a_device_let_go_are_forgotten() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        let (a, b, c) = (frame(1, 1, 1), frame(2, 1, 1), frame(3, 1, 1));
        sent.sent(t0, id(1), &a);
        sent.sent(t0, id(1), &b);
        sent.sent(t0, id(2), &c);
        sent.forget_session(id(1));
        sent.keep_devices(|device| *device != id(2));
        assert_eq!(publish_again(&mut sent, t0, None), vec![(id(1), b)]);
    }

    #[test]
    fn old_frames_are_forgotten_with_nothing_sent() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        sent.sent(t0, id(1), &frame(1, 1, 1));
        sent.forget_old(t0 + RESEND_WINDOW);
        assert!(sent.frames.is_empty());
        assert_eq!(sent.bytes, 0);
    }

    #[test]
    fn what_is_kept_is_bounded_by_frames_and_by_bytes() {
        let t0 = Instant::now();
        let mut sent = Sent::default();
        for n in 0..BEHIND_FRAMES + 5 {
            sent.sent(t0, id(1), &frame(1, n as u64 + 1, 1));
        }
        let again = publish_again(&mut sent, t0, None);
        assert_eq!(again.len(), BEHIND_FRAMES);
        assert_eq!(
            again.last().unwrap().1,
            frame(1, BEHIND_FRAMES as u64 + 5, 1)
        );

        let mut sent = Sent::default();
        let size = frame(1, 1, 100_000).len();
        for n in 0..BEHIND_BYTES / size + 5 {
            sent.sent(t0, id(1), &frame(1, n as u64 + 1, 100_000));
        }
        assert_eq!(
            publish_again(&mut sent, t0, None).len(),
            BEHIND_BYTES / size
        );
    }
}
