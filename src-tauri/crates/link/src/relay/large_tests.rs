//! Large replies through real MQTT sockets, with the session clock driven by tests.

use super::fake_broker::{id, large_history as history, Broker};
use super::mqtt::Connection;
use super::mqtt_tests::{heard, options, Heard};
use super::order::HOLD_TIME;
use super::records::{Incoming, Outgoing};
use super::session::{End, Session};
use crate::account_crypto::wire::{CloseReason, FrameHeader};

use std::time::{Duration, Instant};

struct Transfer {
    broker: Broker,
    sender: Connection,
    receiver: Connection,
    host: Session,
    client: Session,
    now: Instant,
}

impl Transfer {
    fn new() -> Self {
        let broker = Broker::start(false);
        broker.allow(id(0xa0), id(0xc1), "client");
        broker.allow(id(0xa0), id(0x40), "host");
        let receiver = Connection::connect(&options(
            &broker,
            super::mqtt::Carrier::PlainTcp,
            id(0xa0),
            id(0xc1),
            "client",
        ))
        .unwrap();
        let sender = Connection::connect(&options(
            &broker,
            super::mqtt::Carrier::PlainTcp,
            id(0xa0),
            id(0x40),
            "host",
        ))
        .unwrap();
        let now = Instant::now();
        let (client, host) = super::tests::session_keys();
        assert_eq!(client.ends().account, id(0xa0));
        assert_eq!(client.ends().client, id(0xc1));
        assert_eq!(client.ends().host, id(0x40));
        let (mut client, mut host) = (Session::new(client, now), Session::new(host, now));
        for frame in client
            .send(
                &Outgoing::Message("{\"id\":1,\"method\":\"history\"}".into()),
                now,
            )
            .unwrap()
        {
            receiver.publish(Some(id(0x40)), frame).unwrap();
            let Heard::Frame { frame, .. } = heard(&sender) else {
                panic!("request frame")
            };
            let (header, body) = FrameHeader::parse(&frame).unwrap();
            assert_eq!(host.receive(&header, body, now).end, None);
        }
        Self {
            broker,
            sender,
            receiver,
            client,
            host,
            now,
        }
    }

    fn take(&mut self, now: Instant) -> Vec<Incoming> {
        let frame = loop {
            let Heard::Frame { frame, .. } = heard(&self.receiver) else {
                panic!("answer frame")
            };
            if FrameHeader::parse(&frame).is_ok_and(|(header, _)| {
                header.session == self.client.id()
                    && matches!(
                        header.kind,
                        crate::account_crypto::wire::FrameKind::Data
                            | crate::account_crypto::wire::FrameKind::Close
                    )
            }) {
                break frame;
            }
        };
        let (header, body) = FrameHeader::parse(&frame).unwrap();
        let received = self.client.receive(&header, body, now);
        assert_eq!(received.end, None);
        received.incoming
    }
}

#[test]
fn a_four_megabyte_answer_and_calls_behind_it_survive_slow_ordered_delivery() {
    let mut t = Transfer::new();
    let answer = history();
    assert!((4_000_000..4_300_000).contains(&answer.len()));
    let mut frames = t
        .host
        .send(&Outgoing::Message(answer.clone()), t.now)
        .unwrap();
    let wire: usize = frames.iter().map(Vec::len).sum();
    eprintln!(
        "fixture: {} JSON bytes, {wire} wire bytes, {} frames",
        answer.len(),
        frames.len()
    );
    assert!((900_000..1_700_000).contains(&wire), "wire bytes {wire}");
    frames.extend(
        t.host
            .send(
                &Outgoing::Message("{\"id\":2,\"result\":\"pong\"}".into()),
                t.now,
            )
            .unwrap(),
    );
    let mut incoming = Vec::new();
    for (n, frame) in frames.into_iter().enumerate() {
        let at = t.now + Duration::from_secs(n as u64 * 3);
        assert!(t.client.poll(at).is_ok());
        t.sender.publish(Some(id(0xc1)), frame).unwrap();
        incoming.extend(t.take(at));
    }
    assert!(
        incoming
            == [
                Incoming::Line(answer),
                Incoming::Line("{\"id\":2,\"result\":\"pong\"}".into())
            ],
        "history and later reply arrive in order"
    );
    assert!(t.client.poll(t.now + Duration::from_secs(300)).is_ok());
}

#[test]
fn one_lost_frame_of_a_large_answer_ends_the_session_at_the_gap_deadline() {
    let mut t = Transfer::new();
    t.broker.fault_frame(id(0xc1), 2, false);
    let frames = t.host.send(&Outgoing::Message(history()), t.now).unwrap();
    let count = frames.len();
    for frame in frames {
        t.sender.publish(Some(id(0xc1)), frame).unwrap();
    }
    for _ in 0..count - 1 {
        assert!(t.take(t.now).is_empty());
    }
    assert_eq!(
        t.client.poll(t.now + HOLD_TIME),
        Err(End::Close(CloseReason::Gap))
    );
}

#[test]
fn a_frame_delayed_past_two_seconds_is_fatal_but_one_inside_the_window_is_not() {
    for late in [false, true] {
        let mut t = Transfer::new();
        t.broker.fault_frame(id(0xc1), 2, true);
        let answer = history();
        let frames = t
            .host
            .send(&Outgoing::Message(answer.clone()), t.now)
            .unwrap();
        let count = frames.len();
        for frame in frames {
            t.sender.publish(Some(id(0xc1)), frame).unwrap();
        }
        for _ in 0..count - 1 {
            assert!(t.take(t.now).is_empty());
        }
        let at = t.now + if late { HOLD_TIME } else { HOLD_TIME / 2 };
        if late {
            assert_eq!(t.client.poll(at), Err(End::Close(CloseReason::Gap)));
        } else {
            t.broker.release_delayed(id(0xc1));
            assert!(
                t.take(at) == [Incoming::Line(answer)],
                "complete delayed answer"
            );
            assert!(t.client.poll(at).is_ok());
        }
    }
}

#[test]
fn a_large_answer_survives_renewal_mid_transfer_without_loss_or_duplicates() {
    let mut t = Transfer::new();
    let answer = history();
    let frames = t
        .host
        .send(&Outgoing::Message(answer.clone()), t.now)
        .unwrap();
    let middle = frames.len() / 2;
    let mut incoming = Vec::new();
    for (n, frame) in frames.into_iter().enumerate() {
        if n == middle {
            t.sender = Connection::connect(&options(
                &t.broker,
                super::mqtt::Carrier::PlainTcp,
                id(0xa0),
                id(0x40),
                "host",
            ))
            .unwrap();
        }
        t.sender.publish(Some(id(0xc1)), frame).unwrap();
        incoming.extend(t.take(t.now + Duration::from_secs(n as u64)));
    }
    assert!(incoming == [Incoming::Line(answer)], "one complete answer");
    assert!(t.client.poll(t.now + Duration::from_secs(300)).is_ok());
}

#[test]
fn a_slow_phone_backpressures_at_both_queue_limits_without_losing_answer_frames() {
    for bytes_limit in [false, true] {
        let Transfer {
            broker: _broker,
            sender,
            receiver,
            mut client,
            mut host,
            now,
        } = Transfer::new();
        let record = if bytes_limit {
            history()
        } else {
            "{\"id\":2,\"result\":\"pong\"}".to_string()
        };
        let records = if bytes_limit {
            5
        } else {
            super::pace::BEHIND_FRAMES + 5
        };
        let mut frames = Vec::new();
        for _ in 0..records {
            frames.extend(host.send(&Outgoing::Message(record.clone()), now).unwrap());
        }
        let count = frames.len();
        let sending = std::thread::spawn(move || {
            for frame in frames {
                sender.publish(Some(id(0xc1)), frame).unwrap();
            }
            sender
        });
        let until = Instant::now() + super::fake_broker::PATIENCE;
        loop {
            let (_, _, discarded, paused) = receiver.buffered();
            if paused || discarded > 0 {
                break;
            }
            assert!(Instant::now() < until, "receive queue reached its bound");
            std::thread::yield_now();
        }
        let (held, bytes, discarded, _) = receiver.buffered();
        assert_eq!(
            discarded, 0,
            "the carrier must backpressure instead of making a gap"
        );
        assert!(held <= super::pace::BEHIND_FRAMES && bytes <= super::pace::BEHIND_BYTES);
        let mut delivered = 0;
        for n in 0..count {
            let Heard::Frame { frame, .. } = heard(&receiver) else {
                panic!("queued answer frame")
            };
            let (header, body) = FrameHeader::parse(&frame).unwrap();
            let at = now + Duration::from_secs(n as u64);
            let result = client.receive(&header, body, at);
            assert_eq!(result.end, None);
            for line in result.incoming {
                assert!(line == Incoming::Line(record.clone()), "answer contents");
                delivered += 1;
            }
            assert!(client.poll(at).is_ok());
        }
        let _sender = sending.join().unwrap();
        assert_eq!(delivered, records);
        assert_eq!(receiver.buffered().2, 0);
    }
}

#[test]
fn renewal_repairs_a_recent_loss_but_cannot_repair_an_expired_gap() {
    for seconds in [1, 4] {
        let mut t = Transfer::new();
        let answer = history();
        let frames = t
            .host
            .send(&Outgoing::Message(answer.clone()), t.now)
            .unwrap();
        let mut sent = super::resend::Sent::default();
        t.broker.fault_frame(id(0xc1), 2, false);
        for frame in &frames[..3] {
            sent.sent(t.now, id(0xc1), frame);
            t.sender.publish(Some(id(0xc1)), frame.clone()).unwrap();
        }
        assert!(t.take(t.now).is_empty());
        assert!(t.take(t.now).is_empty());
        let at = t.now + Duration::from_secs(seconds);
        let mut next = options(
            &t.broker,
            super::mqtt::Carrier::PlainTcp,
            id(0xa0),
            id(0x40),
            "host",
        );
        next.connection += 1;
        t.sender = Connection::connect(&next).unwrap();
        if seconds == 4 {
            assert_eq!(
                t.client.poll(t.now + HOLD_TIME),
                Err(End::Close(CloseReason::Gap))
            );
            assert!(
                sent.again(at, None).is_empty(),
                "the three-second renewal cache has expired"
            );
            continue;
        }
        let mut incoming = Vec::new();
        for (_, frame) in sent.again(at, None) {
            t.sender.publish(Some(id(0xc1)), frame).unwrap();
            incoming.extend(t.take(at));
        }
        for frame in &frames[3..] {
            t.sender.publish(Some(id(0xc1)), frame.clone()).unwrap();
            incoming.extend(t.take(at));
        }
        assert!(
            incoming == [Incoming::Line(answer)],
            "one repaired history answer"
        );
        assert!(t.client.poll(at).is_ok());
    }
}

/// The runner drains incoming frames and submits a whole pacer burst on
/// the same thread, even while the receive queue is full.
#[test]
fn a_reader_that_publishes_a_second_of_frames_is_not_stuck_behind_a_full_receive_queue() {
    let Transfer {
        broker: _broker,
        sender,
        receiver,
        mut host,
        now,
        ..
    } = Transfer::new();
    let mut frames = Vec::new();
    for _ in 0..super::pace::BEHIND_FRAMES + 100 {
        frames.extend(
            host.send(
                &Outgoing::Message("{\"id\":2,\"result\":\"pong\"}".into()),
                now,
            )
            .unwrap(),
        );
    }
    for frame in frames {
        sender.publish(Some(id(0xc1)), frame).unwrap();
    }
    // As while the runner waits on the account: nothing is read.
    let until = Instant::now() + super::fake_broker::PATIENCE;
    while !receiver.buffered().3 {
        assert!(
            Instant::now() < until,
            "the receive queue is paused at its bound"
        );
        std::thread::yield_now();
    }
    eprintln!("buffered {:?}", receiver.buffered());
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let frame = FrameHeader {
            kind: crate::account_crypto::wire::FrameKind::Data,
            session: id(0x5e),
            counter: 1,
        }
        .frame(b"x")
        .unwrap();
        for _ in 0..80 {
            receiver.publish(Some(id(0x40)), frame.clone()).unwrap();
        }
        done.send(()).unwrap();
    });
    assert!(
        ended.recv_timeout(Duration::from_secs(20)).is_ok(),
        "publish and read wait for each other"
    );
}
