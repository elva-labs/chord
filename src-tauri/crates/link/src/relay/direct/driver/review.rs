//! Two drivers over loopback, with the relay carried by hand.
use super::*;
use crate::relay::records::{Incoming, Outgoing};
use crate::relay::session::Session;
use crate::relay::tests::session_keys;
use std::sync::mpsc;

struct End {
    driver: Driver,
    paths: Paths,
    sent: Sent,
    outbox: VecDeque<(Id, Vec<u8>)>,
    wakes: mpsc::Receiver<()>,
    pending: Arc<std::sync::atomic::AtomicBool>,
    net: TestNetwork,
}

impl End {
    fn new(session: Session) -> Self {
        let paths = Paths::new(session);
        let access = Access {
            local: Arc::new(crate::account_store::Access::new(
                paths.peer(),
                paths.peer(),
                Arc::new(|| {}),
            )),
            epoch: Default::default(),
            remaining: Arc::new(|| Some(Duration::from_secs(600))),
        };
        let (send, wakes) = mpsc::channel();
        let net = TestNetwork::default();
        let pending = Arc::new(std::sync::atomic::AtomicBool::new(false));
        Self {
            driver: Driver::testing(net.clone(), access, Arc::clone(&pending), move || {
                let _ = send.send(());
            }),
            paths,
            sent: Sent::default(),
            outbox: VecDeque::new(),
            wakes,
            pending,
            net,
        }
    }

    fn wait(&self) {
        if self.wakes.recv_timeout(Duration::from_millis(2)).is_ok() {
            self.pending.store(false, SeqCst);
        }
    }

    fn step(&mut self) -> Option<Received> {
        self.driver
            .step(&mut self.paths, &mut self.sent, &mut self.outbox, |_, _| {})
            .unwrap()
    }
}

fn carry(from: &mut End, to: &mut End) {
    let now = Instant::now();
    from.paths.poll(now, now).unwrap();
    while let Some(frame) = from.sent.take_relay(&mut from.paths, now).unwrap() {
        let (h, body) = FrameHeader::parse(&frame).unwrap();
        to.paths.frame(Path::Relay, &h, body, now).unwrap();
    }
}

fn greeted() -> (Session, Session) {
    let now = Instant::now();
    let (a, b) = session_keys();
    let (mut phone, mut mac) = (Session::new(a, now), Session::new(b, now));
    let hello = r#"{"method":"hello","params":{"can":["frameRepair","directPath"]}}"#;
    let reply = r#"{"result":{"protocol":4,"can":["frameRepair","directPath"]}}"#;
    for (line, up) in [(hello, true), (reply, false)] {
        let (from, to) = if up {
            (&mut phone, &mut mac)
        } else {
            (&mut mac, &mut phone)
        };
        for frame in from.send(&Outgoing::Message(line.into()), now).unwrap() {
            let (h, body) = FrameHeader::parse(&frame).unwrap();
            from.published(&h, &frame, now);
            to.receive(&h, body, now);
        }
    }
    (phone, mac)
}

fn linked() -> (End, End) {
    let (a, b) = greeted();
    let (mut phone, mut mac) = (End::new(a), End::new(b));
    phone.driver.select(phone.paths.id(), Instant::now());
    let start = Instant::now();
    let joined = |end: &End| {
        end.paths.direct()
            && end
                .driver
                .live
                .as_ref()
                .is_some_and(|live| live.write.is_none())
    };
    while !(joined(&phone) && joined(&mac)) {
        assert!(start.elapsed() < Duration::from_secs(20));
        phone.step();
        mac.step();
        carry(&mut phone, &mut mac);
        carry(&mut mac, &mut phone);
        mac.wait();
    }
    (phone, mac)
}

/// The runner consumes one wake per turn, even when both reader and writer
/// signal many times during that turn.
#[test]
fn a_flood_of_pings_does_not_outrun_a_busy_runner() {
    let (a, _) = greeted();
    let mac = End::new(a);
    for _ in 0..2 {
        for _ in 0..5_000 {
            mac.driver.wake.wake_by_ref();
        }
        assert_eq!(mac.wakes.try_iter().count(), 1);
        mac.pending.store(false, SeqCst);
    }
}

#[test]
fn a_flood_of_pings_does_not_pile_up_wakeups() {
    let (mut phone, mut mac) = linked();
    let live = phone.driver.live.take().unwrap();
    let (writer, mut reader) = (live.link.writer, live.link.reader);
    let drain = std::thread::spawn(move || while reader.incoming.blocking_recv().is_some() {});
    let flood = std::thread::spawn(move || {
        for n in 0..500 {
            let (done, wait) = oneshot::channel();
            writer.blocking_send((Message::Ping(n), done)).unwrap();
            wait.blocking_recv().unwrap();
        }
    });
    while !flood.is_finished() {
        if mac.wakes.recv_timeout(Duration::from_millis(50)).is_ok() {
            assert!(mac.wakes.try_recv().is_err());
            mac.pending.store(false, SeqCst);
            mac.step();
        }
    }
    flood.join().unwrap();
    mac.driver.cancel(Direct::Lost);
    drain.join().unwrap();
}

/// A change of who is allowed at any turn from the ask to the open link.
#[test]
fn nothing_is_delivered_or_sent_once_the_generation_is_retired() {
    for at in 0..40 {
        let (a, b) = greeted();
        let (mut phone, mut mac) = (End::new(a), End::new(b));
        phone.driver.select(phone.paths.id(), Instant::now());
        let mut removed = None;
        for turn in 0..60 {
            if turn == at {
                mac.driver.access.epoch.fetch_add(1, SeqCst);
                removed = Some(mac.net.submissions.load(SeqCst));
            }
            phone.step();
            let got = mac.step();
            if let Some(before) = removed {
                assert!(got.is_none(), "delivered after removal at {at}");
                assert_eq!(mac.net.submissions.load(SeqCst), before);
                assert!(mac.driver.live.is_none() && mac.driver.current.is_none());
            }
            carry(&mut phone, &mut mac);
            carry(&mut mac, &mut phone);
            let now = Instant::now();
            for end in [&mut phone, &mut mac] {
                end.paths.send(&Outgoing::Message("y".into()), now).unwrap();
            }
            mac.wait();
        }
        let start = Instant::now();
        while mac.net.workers.load(SeqCst) + mac.net.sockets.load(SeqCst) != 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "left behind at {at}"
            );
            std::thread::yield_now();
        }
    }
}

#[test]
fn a_peer_that_stops_reading_is_left_within_the_write_limit() {
    let (mut phone, mut mac) = linked();
    // The phone keeps the socket open and takes nothing from it.
    let _live = phone.driver.live.take().unwrap();
    let start = Instant::now();
    let mut state = 7u64;
    let mut left = 12;
    while mac.paths.linked() {
        let now = Instant::now();
        assert!(start.elapsed() < Duration::from_secs(30), "still linked");
        if left > 0 {
            left -= 1;
            let noise: String = (0..100_000)
                .map(|_| {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                    char::from(b'0' + (state >> 58) as u8)
                })
                .collect();
            mac.paths.send(&Outgoing::Message(noise), now).unwrap();
        }
        mac.paths.poll(now, now).unwrap();
        mac.step();
        mac.wait();
    }
    mac.step();
    while mac.net.workers.load(SeqCst) + mac.net.sockets.load(SeqCst) != 0 {
        assert!(start.elapsed() < Duration::from_secs(35), "left behind");
        std::thread::yield_now();
    }
}

/// A record that arrives in slow parts reaches the driver only when whole,
/// so until then the peer looks silent.
#[test]
fn a_peer_that_never_finishes_a_record_is_left() {
    let (mut phone, mut mac) = linked();
    let live = phone.driver.live.take().unwrap();
    let (_writer, mut reader) = (live.link.writer, live.link.reader);
    let drain = std::thread::spawn(move || while reader.incoming.blocking_recv().is_some() {});
    let start = Instant::now();
    while mac.paths.linked() {
        assert!(start.elapsed() < Duration::from_secs(30), "still linked");
        let now = Instant::now();
        mac.paths.poll(now, now).unwrap();
        mac.step();
        mac.wait();
    }
    mac.step();
    while mac.net.workers.load(SeqCst) + mac.net.sockets.load(SeqCst) != 0 {
        assert!(start.elapsed() < Duration::from_secs(35), "left behind");
        std::thread::yield_now();
    }
    drain.join().unwrap();
}

// Receipts and checks can precede data even after both senders have joined.
// Give those messages to the peer and stop at this line's own frame.
fn next_line(from: &mut Paths, to: &mut Paths, line: &str, now: Instant) -> Message {
    assert!(from.send(&Outgoing::Message(line.into()), now).unwrap());
    let number = from.session().last_number();
    loop {
        let message = from.take_link(now).unwrap().expect("a queued line");
        if let Message::Frame(bytes) = &message {
            if FrameHeader::parse(bytes).unwrap().0.counter == number {
                return message;
            }
        }
        let received = to.receive(Path::Link, message, now).unwrap();
        assert!(received.incoming.is_empty());
        from.written(now).unwrap();
    }
}

fn fail_write(mac: &mut End) -> tokio::sync::mpsc::Sender<Message> {
    let live = mac.driver.live.as_mut().unwrap();
    let (send, incoming) = tokio::sync::mpsc::channel(1);
    live.link.reader.incoming = incoming;
    let (failed, write) = oneshot::channel();
    live.write = Some(write);
    drop(failed);
    send
}

#[test]
fn a_failed_write_cannot_hide_a_last_incoming_line() {
    let (mut phone, mut mac) = linked();
    let now = Instant::now();
    // An answer makes the phone's receipt due before the next data frame.
    let answer = next_line(&mut mac.paths, &mut phone.paths, r#"{"id":1}"#, now);
    phone.paths.receive(Path::Link, answer, now).unwrap();
    mac.paths.written(now).unwrap();
    let message = next_line(&mut phone.paths, &mut mac.paths, "last", now);
    mac.paths.close(now).unwrap();
    let send = fail_write(&mut mac);
    send.try_send(message).unwrap();
    let received = mac.step().unwrap();
    assert_eq!(received.incoming, [Incoming::Line("last".into())]);
    assert_eq!(
        mac.paths.stopped(),
        Some(Stop::Finished { interrupted: false })
    );
}

#[test]
fn a_write_failure_before_the_read_preserves_the_line_on_replay() {
    let (mut phone, mut mac) = linked();
    let now = Instant::now();
    // The Mac is still waiting for its own last submission to be confirmed.
    let _lost = next_line(&mut mac.paths, &mut phone.paths, "outgoing", now);
    let last = next_line(&mut phone.paths, &mut mac.paths, "last", now);
    mac.paths.close(now).unwrap();
    let _send = fail_write(&mut mac);
    assert!(mac.step().is_none());
    assert!(!mac.paths.linked());
    assert!(mac.paths.stopped().is_none());

    phone.paths.failed(now).unwrap();
    let mut lines = Vec::new();
    while let Some(frame) = phone.sent.take_relay(&mut phone.paths, now).unwrap() {
        let message = Message::Frame(frame);
        let is_last = message == last;
        let received = mac.paths.receive(Path::Relay, message, now).unwrap();
        assert_eq!(!received.incoming.is_empty(), is_last);
        lines.extend(received.incoming);
    }
    assert_eq!(lines, [Incoming::Line("last".into())]);
}

#[test]
fn a_forced_end_cancels_the_detached_writers_last_frames() {
    for reason in 0..3 {
        let (_phone, mut mac) = linked();
        let id = mac.paths.id();
        let peer = mac.paths.peer();
        let (done, write) = oneshot::channel();
        let live = mac.driver.live.as_mut().unwrap();
        let stop = live.link.reader.stop.clone();
        live.write = Some(write);
        mac.paths.close(Instant::now()).unwrap();
        let now = Instant::now();
        assert_eq!(
            mac.paths.poll(now, now),
            Err(Stop::Finished { interrupted: false })
        );
        let tail = mac
            .paths
            .take_close()
            .unwrap()
            .filter_map(|(_, link)| link)
            .collect();
        mac.driver.finish(id, tail);
        mac.driver.detach(id);
        assert!(!mac.driver.live.as_ref().unwrap().tail.is_empty());
        assert!(!*stop.borrow());
        match reason {
            0 => mac.driver.revoke(peer),
            1 => mac.driver.invalidate(),
            _ => mac.driver.cancel(Direct::Lost),
        }
        assert!(*stop.borrow());
        assert!(done.send(()).is_err());
        mac.driver.drain();
        assert!(mac.driver.live.is_none());
    }
}

#[test]
fn shared_and_negotiated_turns_follow_the_last_submission() {
    let (a, _) = greeted();
    let mut end = End::new(a);
    let low = Id::from([1; 16]);
    let high = Id::from([2; 16]);
    for expected in [Some(low), Some(high), None, Some(low)] {
        let next = Driver::next_relay(
            Some(&end.driver),
            Some(7),
            [(high, 3), (low, 5)].into_iter(),
        );
        assert_eq!(next.unwrap().0, expected);
        end.driver.last_relay = expected;
    }
    assert_eq!(
        Driver::next_relay(Some(&end.driver), Some(7), [(low, 5)].into_iter()),
        Some((None, 7))
    );
    assert_eq!(
        Driver::next_relay(Some(&end.driver), None, [(low, 5)].into_iter()),
        Some((Some(low), 5))
    );
}

#[test]
fn no_negotiated_queue_changes_any_shared_frame_or_its_order() {
    use crate::relay::owner::Owner;
    let now = Instant::now();
    for host in [true, false] {
        let (a, b) = session_keys();
        let mut original = Session::new(if host { b.clone() } else { a.clone() }, now);
        let mut phone = Session::new(a, now);
        let mut mac = Session::new(b, now);
        let hello =
            Outgoing::Message(r#"{"method":"hello","params":{"can":["frameRepair"]}}"#.into());
        for frame in phone.send(&hello, now).unwrap() {
            let (h, body) = FrameHeader::parse(&frame).unwrap();
            mac.receive(&h, body, now);
            if host {
                original.receive(&h, body, now);
            } else {
                assert_eq!(original.send(&hello, now).unwrap(), [frame]);
            }
        }
        let session = if host { mac } else { phone };
        let mut driver = End::new(greeted().0).driver;
        driver.last_relay = Some(session.id());
        let mut owner = Owner::from(session);
        let mut expected = VecDeque::new();
        let mut shared = VecDeque::new();
        for n in 0..15 {
            let line = Outgoing::Message(format!(
                r#"{{"id":{n},"result":"{}"}}"#,
                "x".repeat(n * 24000)
            ));
            expected.extend(original.send(&line, now).unwrap());
            let frames = owner.send(&line, now).unwrap();
            shared.extend(frames);
        }
        assert!(shared.len() >= 15);
        while let Some(frame) = shared.front() {
            let ready = || {
                owner
                    .waiting(now)
                    .map(|size| (owner.session().id(), size))
                    .into_iter()
            };
            let next = Driver::next_relay(Some(&driver), Some(frame.len()), ready());
            assert_eq!(next, Driver::next_relay(None, Some(frame.len()), ready()));
            assert_eq!(next, Some((None, frame.len())));
            let frame = shared.pop_front().unwrap();
            let (h, _) = FrameHeader::parse(&frame).unwrap();
            owner.published(&h, &frame, now);
            let old = expected.pop_front().unwrap();
            let (header, _) = FrameHeader::parse(&old).unwrap();
            original.published(&header, &old, now);
            assert_eq!(frame, old);
            assert_eq!(original.deadline(), owner.deadline(now));
            driver.last_relay = None;
        }
        assert!(expected.is_empty());
    }
}

#[test]
fn an_unsupported_peer_is_recorded_only_on_the_greeting() {
    struct Unsupported;
    impl Network for Unsupported {
        fn accepts(&self, _: Option<crate::account_crypto::wire::Platform>) -> bool {
            false
        }
    }

    for (client, ordinary, greeting) in [
        (
            true,
            r#"{"method":"ping"}"#,
            r#"{"method":"hello","params":{"can":["frameRepair"]}}"#,
        ),
        (
            false,
            r#"{"result":{"ok":true}}"#,
            r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#,
        ),
    ] {
        let scratch = crate::scratch::Scratch::new("unsupported-peer");
        let log = scratch.path().join("relay-events.log");
        let mut end = End::new(greeted().0);
        end.driver.network = Box::new(Unsupported);
        end.driver
            .record_in(crate::relay::journal::Journal::new(scratch.path()));
        let send = |line| {
            assert!(end.driver.advertise(line, client, None).is_none());
        };
        for _ in 0..1000 {
            send(ordinary);
        }
        assert!(!log.exists());
        send(greeting);
        let text = std::fs::read_to_string(log).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.trim_end().ends_with(" direct-peer"));
    }
}

#[test]
fn a_pending_request_reports_expired_authority_only_once() {
    let mut end = End::new(greeted().0);
    end.driver.access.remaining = Arc::new(|| None);
    end.driver.select(end.paths.id(), Instant::now());
    let scratch = crate::scratch::Scratch::new("pending-authority");
    let log = scratch.path().join("relay-events.log");
    // A fresh journal on each turn excludes rate limiting from this check.
    for _ in 0..10 {
        end.driver
            .record_in(crate::relay::journal::Journal::new(scratch.path()));
        end.step();
    }
    let text = std::fs::read_to_string(log).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(text.trim_end().ends_with(" direct-authority"));
}

#[test]
fn only_regular_repair_greetings_gain_one_capability() {
    let end = End::new(greeted().0);
    for (client, line) in [
        (
            true,
            r#"{"method":"ping","params":{"can":["frameRepair"]}}"#,
        ),
        (true, r#"{"method":"hello","params":{"can":[]}}"#),
        (
            true,
            r#"{"method":"hello","params":{"watchHeld":true,"can":["frameRepair"]}}"#,
        ),
        (
            true,
            r#"{"method":"hello","params":{"update":true,"can":["frameRepair"]}}"#,
        ),
        (false, r#"{"result":{"can":["frameRepair"]}}"#),
        (false, r#"{"result":{"protocol":4,"can":[]}}"#),
    ] {
        assert!(end.driver.advertise(line, client, None).is_none());
    }
    for (client, line) in [
        (
            true,
            r#"{"method":"hello","params":{"can":["frameRepair"]}}"#,
        ),
        (false, r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#),
    ] {
        let offered = end.driver.advertise(line, client, None).unwrap();
        assert!(end.driver.advertise(&offered, client, None).is_none());
    }
}

#[test]
fn only_a_current_selected_foreground_session_can_ask() {
    let mut end = End::new(greeted().0);
    let id = end.paths.id();
    let other = Id::from([0xab; 16]);
    let now = Instant::now();
    end.driver.select(other, now);
    end.step();
    assert_eq!(end.net.asks.load(SeqCst), 0);
    end.driver.change(Change::Background, now);
    end.driver.select(id, now);
    end.step();
    assert!(end.driver.deadline().is_none());
    end.driver.change(Change::Foreground, now);
    end.driver.change(Change::Sleep, now);
    end.step();
    assert_eq!(end.net.asks.load(SeqCst), 0);
    end.driver.change(Change::Network, now);
    end.step();
    assert_eq!(end.net.asks.load(SeqCst), 1);
    end.driver.select(id, now);
    end.step();
    assert_eq!(end.net.asks.load(SeqCst), 1);
    end.driver.select(other, now);
    assert!(end.driver.current.is_none());
    assert!(end.driver.endpoint.ask.is_none());
    end.driver.detach(other);
    assert!(end.driver.deadline().is_none());
    end.driver.select(id, now);
    end.driver.access.remaining = Arc::new(|| None);
    end.step();
    assert!(end.driver.deadline().is_none());
    assert_eq!(end.net.asks.load(SeqCst), 1);
}

#[test]
fn returning_reopening_and_changing_network_share_the_listener_limit() {
    let mut end = End::new(greeted().0);
    let id = end.paths.id();
    let now = Instant::now();
    end.driver.select(id, now);
    end.step();
    let due = end.driver.next_ask().unwrap();
    end.driver.change(Change::Background, now);
    assert!(end.driver.deadline().is_none());
    end.driver.change(Change::Foreground, now);
    assert_eq!(end.driver.deadline(), Some(due));
    end.driver.detach(id);
    assert!(end.driver.deadline().is_none());
    end.driver.select(id, now);
    assert_eq!(end.driver.deadline(), Some(due));
    end.driver.change(Change::Network, now);
    assert_eq!(end.driver.deadline(), Some(due));
    end.net.advance.store(11, SeqCst);
    end.step();
    assert_eq!(end.net.asks.load(SeqCst), 2);
}

#[test]
fn granting_permission_replaces_the_spent_offer_once_after_the_listener_limit() {
    let mut end = End::new(greeted().0);
    let id = end.paths.id();
    let now = Instant::now();
    end.driver.select(id, now);
    end.step();
    let first = end.driver.endpoint.ask.as_ref().unwrap().id;
    end.driver.failed(now, Direct::Lost);
    end.driver.granted(now);
    end.driver.change(Change::Foreground, now);
    assert!(end.driver.request.unwrap() >= now + super::super::ASK_INTERVAL);
    assert!(end.driver.endpoint.ask.is_none());
    end.net.advance.store(11, SeqCst);
    end.step();
    assert_ne!(end.driver.endpoint.ask.as_ref().unwrap().id, first);
    end.driver.change(Change::Foreground, now);
    end.step();
    assert_eq!(end.net.asks.load(SeqCst), 2);
}

#[test]
fn a_long_lived_link_resets_backoff_and_a_new_selection_leaves_in_order() {
    let (mut phone, _mac) = linked();
    let now = Instant::now();
    phone.driver.delay = Duration::from_secs(80);
    phone.driver.select(Id::from([0xab; 16]), now);
    while phone.net.finishes.load(SeqCst) == 0 {
        assert!(now.elapsed() < Duration::from_secs(10));
        phone.step();
        phone.wait();
    }
    phone
        .driver
        .failed(now + Duration::from_secs(300), Direct::Lost);
    assert_eq!(phone.driver.retry, Some(now + Duration::from_secs(310)));
}

#[test]
fn a_draining_writer_stops_on_lease_expiry_or_its_own_deadline() {
    for expire in [true, false] {
        let (_phone, mut mac) = linked();
        let (done, write) = oneshot::channel();
        mac.driver.live.as_mut().unwrap().write = Some(write);
        let id = mac.paths.id();
        mac.driver.finish(id, VecDeque::from([Message::Finish]));
        mac.driver.detach(id);
        mac.driver.revoke(Id::from([0xab; 16]));
        assert!(mac.driver.live.is_some());
        if expire {
            mac.driver.endpoint.lease.as_mut().unwrap().access.remaining = Arc::new(|| None);
        } else {
            mac.driver.until = Some(Instant::now());
        }
        mac.driver.drain();
        assert!(mac.driver.live.is_none());
        assert!(done.send(()).is_err());
    }
}

#[test]
fn ready_rechecks_session_cancellation_and_authority_before_join() {
    for case in ["other session", "cancelled", "expired", "valid"] {
        let (a, _) = greeted();
        let mut end = End::new(a);
        end.driver.begin(&end.paths, Instant::now());
        let mut ends = end.driver.current.unwrap();
        if case == "other session" {
            ends.session = Id::from([0xab; 16]);
        }
        if case == "expired" {
            end.driver.endpoint.lease.as_mut().unwrap().access.remaining = Arc::new(|| None);
        }
        let (_cancel, stop) = tokio::sync::watch::channel(case == "cancelled");
        let (send, result) = oneshot::channel();
        let (_tx, incoming) = tokio::sync::mpsc::channel(1);
        let (writer, _rx) = tokio::sync::mpsc::channel(1);
        let reader = super::super::Reader {
            incoming,
            stop: stop.clone(),
        };
        assert!(send
            .send(Link {
                ends,
                reader,
                writer
            })
            .is_ok());
        end.driver.ready = Some(Ready { result, stop });
        // What the relay has due goes before the join, as in the runner.
        let started = Instant::now();
        while end.driver.ready.is_some() {
            assert!(started.elapsed() < Duration::from_secs(10), "{case}");
            let now = Instant::now();
            end.paths.poll(now, now).unwrap();
            end.step();
        }
        assert_eq!(end.paths.had_link(), case == "valid", "{case}");
    }
}

#[test]
fn revoked_lease_rejects_input_and_output_after_the_runner_check() {
    for reading in [true, false] {
        let (_phone, mut mac) = linked();
        let live = mac.driver.live.as_mut().unwrap();
        let (send, incoming) = tokio::sync::mpsc::channel(1);
        live.link.reader.incoming = incoming;
        if reading {
            send.try_send(Message::Ping(7)).unwrap();
        } else {
            mac.paths
                .send(&Outgoing::Message("blocked".into()), Instant::now())
                .unwrap();
        }
        let before = mac.net.submissions.load(SeqCst);
        mac.driver.endpoint.lease.as_mut().unwrap().access.remaining = Arc::new(|| None);
        assert!(mac.step().is_none());
        assert_eq!(mac.net.submissions.load(SeqCst), before);
        assert!(mac.driver.live.is_none());
    }
}

#[test]
fn cellular_network_lookup_never_runs_on_the_session_thread() {
    let (a, b) = greeted();
    let (mut phone, mut mac) = (End::new(a), End::new(b));
    let (send, read) = mpsc::channel();
    let (release, blocked) = mpsc::channel();
    let blocked = std::sync::Mutex::new(blocked);
    let runner = std::thread::current().id();
    let setup = Setup::phone(
        move || {
            let id = std::thread::current().id();
            send.send(id).unwrap();
            if id != runner {
                let _ = blocked.lock().unwrap().recv();
            }
            None
        },
        |_| unreachable!(),
    );
    let wake = phone.driver.wake.clone();
    phone.driver = setup.install(phone.driver.access.clone(), Default::default(), move || {
        wake.wake_by_ref()
    });
    phone.driver.select(phone.paths.id(), Instant::now());
    phone.step();
    assert_ne!(read.recv_timeout(Duration::from_secs(30)).unwrap(), runner);
    phone
        .paths
        .send(
            &Outgoing::Message(r#"{"method":"sessions_held","id":1}"#.into()),
            Instant::now(),
        )
        .unwrap();
    let now = Instant::now();
    phone.paths.poll(now, now).unwrap();
    let mut delivered = false;
    while let Some(frame) = phone.sent.take_relay(&mut phone.paths, now).unwrap() {
        let (header, body) = FrameHeader::parse(&frame).unwrap();
        let received = mac.paths.frame(Path::Relay, &header, body, now).unwrap();
        delivered |= received
            .incoming
            .iter()
            .any(|line| matches!(line, Incoming::Line(line) if line.contains("sessions_held")));
    }
    assert!(delivered);
    assert!(!phone.paths.linked());
    release.send(()).unwrap();
    phone.wakes.recv_timeout(Duration::from_secs(30)).unwrap();
    phone.step();
    assert!(phone.driver.current.is_none());
    assert!(!phone.paths.take_failure());
}
