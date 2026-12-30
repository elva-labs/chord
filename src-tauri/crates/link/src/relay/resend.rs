//! The frames of sessions a device published lately, to publish again
//! when a connection changes. A connection that takes a client id over is
//! subscribed only after the broker took it over, and what the broker had
//! for that client id meanwhile is dropped, as is what the connection it
//! replaced had yet to send. Frames published again are read once: the
//! receiver drops a frame it has delivered or holds, as it does a publish
//! the broker delivers twice.

use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::account_crypto::wire::{FrameHeader, FrameKind, Id, FRAME_HEADER_BYTES, NO_SESSION};

use super::pace::{BEHIND_BYTES, BEHIND_FRAMES};
use super::paths::{Paths, Stop};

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
    queued: Queued,
}

/// Replay and repair share a bounded prefix of the runner's outbox.
/// A peer and the sealed header identify a frame even after it ages
/// out of the replay cache.
#[derive(Debug, Default)]
struct Queued {
    keys: HashSet<(Id, [u8; FRAME_HEADER_BYTES])>,
    bytes: usize,
}

impl Queued {
    fn insert(&mut self, peer: Id, frame: &[u8]) -> bool {
        if self.keys.len() >= BEHIND_FRAMES || self.bytes + frame.len() > BEHIND_BYTES {
            return false;
        }
        let Some(header) = frame.first_chunk() else {
            return false;
        };
        if !self.keys.insert((peer, *header)) {
            return false;
        }
        self.bytes += frame.len();
        true
    }
}

#[derive(Debug)]
struct Kept {
    at: Instant,
    to: Id,
    session: Id,
    frame: Vec<u8>,
}

impl Sent {
    /// Both ready messages arrived. Transfer renewal to the session before
    /// either direction can use the link. Counter zero belongs to the handshake.
    pub fn join<T: Copy + Into<Option<Id>>>(
        &mut self,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        paths: &mut Paths,
        now: Instant,
    ) -> Result<bool, Stop> {
        let first = !paths.had_link();
        let joined = paths.join(now)?;
        if first && joined {
            let id = paths.id();
            let owned = |h: &FrameHeader| h.session == id && h.counter != 0;
            self.retain(|k| {
                k.session != id || !FrameHeader::parse(&k.frame).is_ok_and(|(h, _)| owned(&h))
            });
            let before = outbox.len();
            self.discard(outbox, owned);
            if outbox.len() < before {
                paths.renew(None);
            }
        }
        Ok(joined)
    }

    /// Take a paced slot for a negotiated session. Only publications before
    /// the first join enter the shared store.
    pub fn take_relay(&mut self, paths: &mut Paths, now: Instant) -> Result<Option<Vec<u8>>, Stop> {
        paths.submit_relay(now, self)
    }

    /// A replacement connection here (None) or at one peer. Each session
    /// has just one replay source, including during a failed link's replay.
    pub fn renew<'a, T: From<Id>>(
        &mut self,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        owners: impl IntoIterator<Item = &'a mut Paths>,
        to: Option<Id>,
        now: Instant,
    ) {
        for paths in owners {
            paths.renew(to);
        }
        for (peer, frame) in self.again(now, to).into_iter().rev() {
            outbox.push_front((peer.into(), frame));
        }
    }

    /// Drop all waiting frames of a session, including reserved copies.
    pub fn purge<T: Copy + Into<Option<Id>>>(
        &mut self,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        session: Id,
    ) {
        self.discard(outbox, |header| header.session == session);
    }

    fn discard<T: Copy + Into<Option<Id>>>(
        &mut self,
        outbox: &mut VecDeque<(T, Vec<u8>)>,
        remove: impl Fn(&FrameHeader) -> bool,
    ) {
        outbox.retain(|(to, frame)| {
            if FrameHeader::parse(frame).is_ok_and(|(header, _)| remove(&header)) {
                if let Some(peer) = (*to).into() {
                    self.discard_queued(peer, frame);
                }
                return false;
            }
            true
        });
    }

    #[cfg(test)]
    pub(super) fn has_reservations(&self) -> bool {
        !self.queued.keys.is_empty() || self.queued.bytes != 0
    }

    /// Reserve room for a requested frame, unless already queued or full.
    pub fn retry(&mut self, to: Id, frame: &[u8]) -> bool {
        self.queued.insert(to, frame)
    }

    pub(super) fn reserved(&self, peer: Id, frame: &[u8]) -> bool {
        frame
            .first_chunk()
            .is_some_and(|header| self.queued.keys.contains(&(peer, *header)))
    }

    /// Releases the reservation on publication or when a client leaves.
    pub fn discard_queued(&mut self, to: Id, frame: &[u8]) -> bool {
        if frame
            .first_chunk()
            .is_some_and(|header| self.queued.keys.remove(&(to, *header)))
        {
            self.queued.bytes -= frame.len();
            return true;
        }
        false
    }

    /// An original close carries no session content. A disconnect or a
    /// withheld read also preserves an original refusal (counter zero).
    /// Reserved copies belong to replay or repair and always go.
    pub fn keep_close(&mut self, peer: Id, frame: &[u8], allow_refusal: bool) -> bool {
        !self.discard_queued(peer, frame)
            && FrameHeader::parse(frame).is_ok_and(|(header, _)| {
                header.kind == FrameKind::Close && (allow_refusal || header.counter != 0)
            })
    }

    /// Notes a publication, keeping each original just once.
    pub fn sent(&mut self, now: Instant, to: Id, frame: &[u8]) {
        if self.discard_queued(to, frame) {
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
        frames
            .into_iter()
            .filter(|k| self.queued.insert(k.to, &k.frame))
            .map(|k| (k.to, k.frame.clone()))
            .collect()
    }

    /// A client can change connections again while replay is in flight.
    /// Keep a replayed frame and the suffix following it in their original
    /// order, without appending another copy.
    pub fn submitted(&mut self, now: Instant, to: Id, frame: &[u8]) {
        if !self.queued.keys.is_empty() {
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
    fn only_original_closes_and_refusals_survive_a_temporary_cut() {
        let peer = id(7);
        let mut sent = Sent::default();
        for counter in [0, 1] {
            let close = FrameHeader {
                kind: FrameKind::Close,
                session: id(8),
                counter,
            }
            .frame(&[1])
            .unwrap();
            assert!(sent.keep_close(peer, &close, true));
            assert!(sent.retry(peer, &close));
            assert!(!sent.keep_close(peer, &close, true));
            assert!(sent.retry(peer, &close));
        }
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
    fn reconnects_during_replay_only_requeue_frames_that_left() {
        let now = Instant::now();
        let mut sent = Sent::default();
        for n in 1..=80 {
            sent.sent(now, id(1), &frame(1, n, 1000));
        }
        let mut queue: VecDeque<_> = sent.again(now, None).into();
        for _ in 0..100 {
            let (to, first) = queue.pop_front().unwrap();
            sent.submitted(now, to, &first);
            let replay = sent.again(now, Some(to));
            assert_eq!(replay, [(to, first)]);
            queue.push_front(replay.into_iter().next().unwrap());
            assert!(sent.again(now, None).is_empty());
            assert_eq!(queue.len(), 80);
        }
        for (to, frame) in queue {
            assert!(!sent.retry(to, &frame));
            sent.sent(now, to, &frame);
        }
        assert_eq!(sent.queued.bytes, 0);
        assert_eq!(sent.frames.len(), 80);
    }

    #[test]
    fn queued_retries_remain_bounded_even_as_the_cache_turns_over() {
        for size in [1, 100_000] {
            let mut sent = Sent::default();
            let start = Instant::now();
            let limit = BEHIND_FRAMES.min(BEHIND_BYTES / frame(1, 1, size).len());
            for n in 1..=limit + 1 {
                let now = start + RESEND_WINDOW * n as u32;
                sent.sent(now, id(1), &frame(1, n as u64, size));
                assert_eq!(sent.again(now, None).len(), usize::from(n <= limit));
            }
            assert!(!sent.retry(id(2), &frame(2, 1, size)));
            assert!(sent.discard_queued(id(1), &frame(1, 1, size)));
            assert!(sent.retry(id(2), &frame(2, 1, size)));
        }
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
