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

fn phone_rows() -> String {
    use serde_json::json;
    let mut seed = 1029u64;
    let mut id = || {
        (0..4)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                format!("{:08x}", seed as u32)
            })
            .collect::<String>()
    };
    let parent = id();
    let rows = (0..1166).map(|i|json!({
        "token":if i==1000 {parent.clone()} else {id()}, "starter":(i>1000).then_some(&parent),
        "title":format!("Fix list issue {}",id()), "project":"/work/project","harness":"codex",
        "conversation":id(), "cwd":format!("/work/project/.worktrees/{}",id()),
        "lastTurn":1798000000000u64+i*12345, "run":(i==1000).then_some("live")
    })).collect::<Vec<_>>();
    json!({"id":2,"result":{"rows":rows}}).to_string()
}

#[test]
fn an_interrupted_list_needs_a_later_frame_to_expose_a_gap() {
    for tail in [false, true] {
        let mut t = Transfer::new();
        let frames = t
            .host
            .send(&Outgoing::Message(phone_rows()), t.now)
            .unwrap();
        let count = frames.len();
        assert!(count >= 3);
        let lost = if tail { count } else { count / 2 + 1 };
        t.broker.fault_frame(id(0xc1), lost as u64, false);
        for frame in frames {
            t.sender.publish(Some(id(0xc1)), frame).unwrap();
        }
        for _ in 1..count {
            assert!(t.take(t.now).is_empty());
        }
        if tail {
            assert_eq!(t.client.poll(t.now + Duration::from_secs(180)), Ok(vec![]));
        } else {
            assert_eq!(
                t.client.poll(t.now + HOLD_TIME),
                Err(End::Close(CloseReason::Gap))
            );
        }
    }
}

#[test]
fn a_missing_tail_is_requested_only_with_a_fresh_authenticated_control() {
    fn deliver(to: &mut Session, frame: &[u8], now: Instant) -> super::session::Received {
        let (header, body) = FrameHeader::parse(frame).unwrap();
        to.receive(&header, body, now)
    }
    let now = Instant::now();
    let (client, host) = super::tests::session_keys();
    let mut client = Session::new(client, now);
    let mut host = Session::new(host, now);
    let offer = Outgoing::Message(r#"{"method":"hello","params":{"can":["frameRepair"]}}"#.into());
    let accept = Outgoing::Message(r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#.into());
    deliver(&mut host, &client.send(&offer, now).unwrap()[0], now);
    deliver(&mut client, &host.send(&accept, now).unwrap()[0], now);
    let rows = phone_rows();
    let frames = host.send(&Outgoing::Message(rows.clone()), now).unwrap();
    let (tail, front) = frames.split_last().unwrap();
    for frame in &frames {
        let (header, _) = FrameHeader::parse(frame).unwrap();
        host.published(&header, frame, now);
    }
    for frame in front {
        assert!(deliver(&mut client, frame, now).incoming.is_empty());
    }
    let at = now + Duration::from_millis(500);
    let check = host.poll(at).unwrap().pop().unwrap();
    deliver(&mut client, &check, at);
    let at = at + Duration::from_millis(50);
    let request = client.poll(at).unwrap().pop().unwrap();
    let mut corrupt = request.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(deliver(&mut host, &corrupt, at).retry.is_none());
    let retry = deliver(&mut host, &request, at).retry.unwrap();
    assert_eq!(&retry, tail);
    assert_eq!(
        deliver(&mut client, &retry, at).incoming,
        vec![Incoming::Line(rows)]
    );
    assert!(deliver(&mut client, tail, at).incoming.is_empty());
    let later = at + Duration::from_millis(300);
    assert!(deliver(&mut host, &request, later).retry.is_none());
    let ack = client.poll(later).unwrap().pop().unwrap();
    deliver(&mut host, &ack, later);
    assert!(host
        .poll(later + Duration::from_secs(2))
        .unwrap()
        .is_empty());
}

#[test]
fn paced_takeover_replays_a_full_window_without_opening_a_gap() {
    let mut t = Transfer::new();
    let phone = id(0xc1);
    let mut sent = super::resend::Sent::default();
    let mut pace = super::pace::Pacer::default();
    let mut expected = Vec::new();
    t.broker.keep(phone);
    // The old connection is unread for just under the three-second window.
    for n in 0..225 {
        let at = t.now + Duration::from_millis(n * 13);
        let line = format!(r#"{{"id":{n},"result":"pong"}}"#);
        let frames = t.host.send(&Outgoing::Message(line.clone()), at).unwrap();
        expected.push(Incoming::Line(line));
        for frame in frames {
            assert_eq!(pace.ready_at(at, frame.len()), None);
            pace.sent(at, frame.len());
            sent.sent(at, phone, &frame);
            t.sender.publish(Some(phone), frame).unwrap();
        }
    }
    let until = Instant::now() + super::fake_broker::PATIENCE;
    while t.broker.held(phone).len() != expected.len() {
        assert!(Instant::now() < until, "all frames reached the broker");
        std::thread::yield_now();
    }
    let mut next = options(
        &t.broker,
        super::mqtt::Carrier::PlainTcp,
        id(0xa0),
        phone,
        "client",
    );
    next.connection += 1;
    let old = std::mem::replace(&mut t.receiver, Connection::connect(&next).unwrap());
    let start = t.now + Duration::from_millis(2950);
    let mut at = start;
    let mut incoming = Vec::new();
    for (peer, frame) in sent.again(start, Some(phone)) {
        at = pace.due(at, frame.len());
        assert_eq!(
            t.client.poll(at),
            Ok(vec![]),
            "after {:?} of replay",
            at - start
        );
        pace.sent(at, frame.len());
        sent.sent(at, peer, &frame);
        t.sender.publish(Some(peer), frame).unwrap();
        incoming.extend(t.take(at));
    }
    assert!(at - start > HOLD_TIME);
    assert_eq!(incoming, expected);
    t.broker.release(phone);
    t.receiver = old;
    for _ in expected {
        assert!(t.take(at).is_empty());
    }
}

#[test]
fn a_list_frame_published_without_a_subscription_needs_replay() {
    use super::fake_broker::PATIENCE;
    use super::mqtt::Heard as Got;
    use super::resend::Sent;
    use crate::account_crypto::wire::FrameKind;

    for seconds in [1, 4] {
        let mut t = Transfer::new();
        let phone = id(0xc1);
        let rows = phone_rows();
        let frames = t
            .host
            .send(&Outgoing::Message(rows.clone()), t.now)
            .unwrap();
        assert!(frames.len() >= 3);
        t.sender.publish(Some(phone), frames[0].clone()).unwrap();
        assert!(t.take(t.now).is_empty());

        t.receiver.disconnect();
        let Heard::Frame { frame, .. } = heard(&t.sender) else {
            panic!("expected the phone's will");
        };
        assert_eq!(FrameHeader::parse(&frame).unwrap().0.kind, FrameKind::Gone);
        let mut sent = Sent::default();
        sent.sent(t.now, phone, &frames[1]);
        t.sender.publish(Some(phone), frames[1].clone()).unwrap();
        // The broker reads this subscription after processing the publish.
        t.sender.check();
        loop {
            match t.sender.heard().recv_timeout(PATIENCE).unwrap() {
                Got::CheckSent => continue,
                Got::Checked => break,
                other => panic!("expected the broker check, got {other:?}"),
            }
        }

        let mut next = options(
            &t.broker,
            super::mqtt::Carrier::PlainTcp,
            id(0xa0),
            phone,
            "client",
        );
        next.connection += 1;
        t.receiver = Connection::connect(&next).unwrap();
        let at = t.now + Duration::from_secs(seconds);
        assert!(t.client.poll(at).is_ok());
        let mut incoming = Vec::new();
        for (peer, frame) in sent.again(at, Some(phone)) {
            t.sender.publish(Some(peer), frame).unwrap();
            incoming.extend(t.take(at));
        }
        for frame in &frames[2..] {
            t.sender.publish(Some(phone), frame.clone()).unwrap();
            incoming.extend(t.take(at));
        }
        if seconds == 1 {
            assert!(incoming == [Incoming::Line(rows)]);
        } else {
            assert!(incoming.is_empty());
            assert_eq!(
                t.client.poll(at + HOLD_TIME),
                Err(End::Close(CloseReason::Gap))
            );
        }
    }
}
