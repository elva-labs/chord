use super::*;
use crate::relay::records::Incoming;
use crate::relay::tests::session_keys;
use Path::{Link as Direct, Relay};

const MS: Duration = Duration::from_millis(1);
const S: Duration = Duration::from_secs(1);

struct Run {
    host: Paths,
    phone: Paths,
    now: Instant,
    state: u64,
}

fn seeded(test: impl Fn(&mut Run)) {
    for seed in [1167, 0x98ab_cdef, 0x1234_5678_90ab_cdef] {
        let mut run = Run::new(seed);
        test(&mut run);
    }
}

impl Run {
    fn draw(&mut self, n: u32) -> u32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state % u64::from(n)) as u32
    }

    fn new(seed: u64) -> Self {
        eprintln!("seed {seed}");
        let now = Instant::now();
        let (client, host) = session_keys();
        let mut phone = Session::new(client, now);
        let mut host = Session::new(host, now);
        greet(
            &mut phone,
            &mut host,
            r#"{"method":"hello","params":{"can":["frameRepair","directPath"]}}"#,
            now,
        );
        greet(
            &mut host,
            &mut phone,
            r#"{"result":{"protocol":4,"can":["frameRepair","directPath"]}}"#,
            now,
        );
        let mut host = Paths::new(host);
        let mut phone = Paths::new(phone);
        let now = now + ACK_DELAY;
        let ack = relay(&mut phone, now);
        deliver(&mut host, Relay, &ack, now);
        assert!(host.confirmed());
        Self {
            host,
            phone,
            now,
            state: seed,
        }
    }

    fn join(&mut self) -> Instant {
        let delay = self.draw(200) * MS;
        self.now += delay;
        assert!(self.host.join(self.now).unwrap());
        assert!(self.phone.join(self.now).unwrap());
        self.now
    }
}

fn greet(from: &mut Session, to: &mut Session, line: &str, now: Instant) {
    let frame = from
        .send(&Outgoing::Message(line.into()), now)
        .unwrap()
        .pop()
        .unwrap();
    let (header, body) = FrameHeader::parse(&frame).unwrap();
    from.published(&header, &frame, now);
    assert!(to.receive(&header, body, now).delivered());
}

fn send(from: &mut Paths, n: u32, now: Instant) {
    from.send(&Outgoing::Message(n.to_string()), now).unwrap();
}

fn relay(from: &mut Paths, now: Instant) -> Vec<u8> {
    let size = from.relay_waiting(now).unwrap().expect("relay ready");
    let frame = from.take_relay(now).unwrap().unwrap();
    assert_eq!(frame.len(), size);
    frame
}

fn link(from: &mut Paths, now: Instant) -> Vec<u8> {
    let Some(Message::Frame(frame)) = from.take_link(now).unwrap() else {
        panic!("no link frame")
    };
    from.written(now).unwrap();
    frame
}

fn deliver(to: &mut Paths, path: Path, frame: &[u8], now: Instant) -> Vec<u32> {
    let received = to
        .receive(path, Message::Frame(frame.to_vec()), now)
        .unwrap();
    assert_eq!(received.end, None);
    received
        .incoming
        .into_iter()
        .map(|record| {
            let Incoming::Line(line) = record else {
                panic!()
            };
            line.parse().unwrap()
        })
        .collect()
}

#[test]
fn broker_check_holds_a_waiting_frame_across_both_cuts() {
    seeded(|r| {
        let now = r.now;
        send(&mut r.host, 1, now);
        let first = relay(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Relay, &first, now), [1]);
        send(&mut r.host, 2, now);
        assert!(r.host.relay_waiting(now).unwrap().is_some());
        // The relay writer has no slot until the broker answers.
        let ready = now + (1 + r.draw(100)) * MS;
        r.host.join(ready).unwrap();
        assert!(r.host.take_link(ready).unwrap().is_none());
        let check = relay(&mut r.host, ready);
        assert!(r.host.take_relay(ready).unwrap().is_none());
        deliver(&mut r.phone, Relay, &check, ready);
        r.phone.join(ready).unwrap();
        let cut = ready + 50 * MS;
        let ack = link(&mut r.phone, cut);
        deliver(&mut r.host, Direct, &ack, cut);
        let second = link(&mut r.host, cut);
        assert!(r.host.take_relay(cut).unwrap().is_none());
        assert_eq!(deliver(&mut r.phone, Direct, &second, cut), [2]);
        assert!(deliver(&mut r.phone, Relay, &first, cut).is_empty());
        r.host.leave(cut).unwrap();
        send(&mut r.host, 3, cut);
        let check = link(&mut r.host, cut);
        deliver(&mut r.phone, Direct, &check, cut);
        assert!(r.host.take_relay(cut).unwrap().is_none());
        assert!(r.host.take_link(cut).unwrap().is_none());
        let at = cut + 50 * MS;
        let ack = link(&mut r.phone, at);
        deliver(&mut r.host, Direct, &ack, at);
        finish(&mut r.host, &mut r.phone, at);
        finish(&mut r.phone, &mut r.host, at);
        assert!(!r.host.linked() && !r.phone.linked());
        let third = relay(&mut r.host, at);
        assert_eq!(deliver(&mut r.phone, Relay, &third, at), [3]);
    });
}

fn finish(from: &mut Paths, to: &mut Paths, now: Instant) {
    assert!(matches!(from.take_link(now), Ok(Some(Message::Finish))));
    from.written(now).unwrap();
    to.receive(Direct, Message::Finish, now).unwrap();
}

#[test]
fn failure_before_first_receipt_replays_even_the_partial_write() {
    seeded(|r| {
        let now = r.join();
        let count = 5 + r.draw(20);
        let mut frames = Vec::new();
        let mut lines = Vec::new();
        for n in 1..=count + 1 {
            send(&mut r.host, n, now);
        }
        for n in 1..count {
            let frame = link(&mut r.host, now);
            if n == 1 || r.draw(3) != 0 {
                lines.extend(deliver(&mut r.phone, Direct, &frame, now));
            }
            frames.push(frame);
        }
        let Some(Message::Frame(partial)) = r.host.take_link(now).unwrap() else {
            panic!()
        };
        frames.push(partial);
        r.host.failed(now).unwrap();
        assert!(r.host.take_failure());
        let receipt = relay(&mut r.host, now);
        assert!(FrameHeader::parse(&receipt).unwrap().0.counter >= CONTROL);
        for frame in frames {
            let replayed = relay(&mut r.host, now);
            assert_eq!(replayed, frame);
            lines.extend(deliver(&mut r.phone, Relay, &replayed, now));
            if r.draw(2) == 1 {
                lines.extend(deliver(&mut r.phone, Direct, &frame, now));
            }
        }
        assert!(r.phone.take_failure());
        let tail = relay(&mut r.host, now);
        lines.extend(deliver(&mut r.phone, Relay, &tail, now));
        assert_eq!(lines, (1..=count + 1).collect::<Vec<_>>());
    });
}

#[test]
fn blocked_one_way_stalls_despite_reverse_traffic() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        let lost = link(&mut r.host, now);
        let mut at = now;
        let mut n = 0;
        while at < now + 2 * S {
            n += 1;
            send(&mut r.phone, n, at);
            let f = link(&mut r.phone, at);
            assert_eq!(deliver(&mut r.host, Direct, &f, at), [n]);
            assert!(r.host.linked());
            at += (50 + r.draw(250)) * MS;
        }
        let due = now + 2 * S;
        r.host.poll(due).unwrap();
        assert!(r.host.take_failure());
        assert!(r.host.limit().unwrap() > now + 10 * S);
        let _receipt = relay(&mut r.host, due);
        // Any outstanding check also travels ahead of the replay.
        let _check = relay(&mut r.host, due);
        let frame = relay(&mut r.host, due);
        assert_eq!(frame, lost);
        assert_eq!(deliver(&mut r.phone, Relay, &frame, due), [1]);
    });
}

#[test]
fn request_overtaken_by_a_check_repeats_on_both_paths() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.phone, 1, now);
        let reverse = link(&mut r.phone, now);
        assert_eq!(deliver(&mut r.host, Direct, &reverse, now), [1]);
        let at = now + (950 + r.draw(40)) * MS;
        let _lost_ack = link(&mut r.host, at);
        send(&mut r.host, 1, at);
        send(&mut r.host, 2, at);
        let first = link(&mut r.host, at);
        let second = link(&mut r.host, at);
        assert!(deliver(&mut r.phone, Direct, &second, at).is_empty());
        let at = at + 50 * MS;
        let request = link(&mut r.phone, at);
        assert_eq!(relay(&mut r.phone, at), request);
        let check = link(&mut r.phone, at);
        deliver(&mut r.host, Direct, &check, at);
        deliver(&mut r.host, Relay, &request, at);
        assert!(r.host.take_relay(at).unwrap().is_none());
        assert!(r.phone.take_relay(at + 249 * MS).unwrap().is_none());
        let at = at + 250 * MS;
        let again = relay(&mut r.phone, at);
        assert_ne!(again, request);
        assert_eq!(link(&mut r.phone, at), again);
        deliver(&mut r.host, Relay, &again, at);
        assert_eq!(relay(&mut r.host, at), first);
        assert_eq!(deliver(&mut r.phone, Relay, &first, at), [1, 2]);
    });
}

#[test]
fn lost_last_frame_gets_new_checks_after_each_replay_submission() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        send(&mut r.host, 2, now);
        let first = link(&mut r.host, now);
        let last = link(&mut r.host, now);
        r.host.failed(now).unwrap();
        let _receipt = relay(&mut r.host, now);
        for i in 1..=3 {
            let _lost_check = relay(&mut r.host, now + i * S);
        }
        let at = now + 3 * S + r.draw(500) * MS;
        assert_eq!(relay(&mut r.host, at), first);
        assert_eq!(deliver(&mut r.phone, Relay, &first, at), [1]);
        for i in 1..=3 {
            let _lost_check = relay(&mut r.host, at + i * S);
        }
        let at = at + 3 * S;
        assert_eq!(relay(&mut r.host, at), last);
        assert!(r.host.take_relay(at + 999 * MS).unwrap().is_none());
        let check = relay(&mut r.host, at + S);
        deliver(&mut r.phone, Relay, &check, at + S);
        let at = at + S + 50 * MS;
        let request = relay(&mut r.phone, at);
        deliver(&mut r.host, Relay, &request, at);
        assert_eq!(relay(&mut r.host, at), last);
        assert_eq!(deliver(&mut r.phone, Relay, &last, at), [2]);
    });
}

#[test]
fn limit_expires_mid_replay_before_any_more_work() {
    seeded(|r| {
        let now = r.join();
        let count = 4 + r.draw(10);
        for n in 1..=count {
            send(&mut r.host, n, now);
            let _lost = link(&mut r.host, now);
        }
        send(&mut r.host, count + 1, now);
        let wake = now + 10 * S - MS;
        r.host.poll(wake).unwrap();
        let _receipt = relay(&mut r.host, wake);
        let _check = relay(&mut r.host, wake);
        let mut lines = Vec::new();
        for _ in 0..1 + r.draw(count - 1) {
            let frame = relay(&mut r.host, wake);
            lines.extend(deliver(&mut r.phone, Relay, &frame, wake));
        }
        assert!(r.host.relay_waiting(wake).unwrap().is_some());
        assert_eq!(r.host.take_relay(now + 10 * S), Err(Stop::Silent));
        assert!(matches!(r.host.take_link(now + 11 * S), Err(Stop::Silent)));
        assert!(r.host.confirmed() && r.host.waiting.is_empty() && r.host.replay.is_none());
        // Reopen at the last delivered position and check the complete log.
        let mut fresh = Run::new(r.state);
        let from = lines.last().copied().unwrap() + 1;
        for n in from..=count + 1 {
            send(&mut fresh.host, n, fresh.now);
            let f = relay(&mut fresh.host, fresh.now);
            lines.extend(deliver(&mut fresh.phone, Relay, &f, fresh.now));
        }
        assert_eq!(lines, (1..=count + 1).collect::<Vec<_>>());
    });
}

#[test]
fn a_cut_has_one_second_in_all() {
    seeded(|r| {
        let now = r.now;
        send(&mut r.host, 1, now);
        let first = relay(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Relay, &first, now), [1]);
        r.host.join(now).unwrap();
        send(&mut r.host, 2, now);
        let _lost_check = relay(&mut r.host, now);
        assert!(r.host.take_relay(now + 999 * MS).unwrap().is_none());
        r.host.poll(now + S).unwrap();
        assert!(r.host.take_failure());
        let receipt = relay(&mut r.phone, now + S);
        deliver(&mut r.host, Relay, &receipt, now + S);
        let _current_receipt = relay(&mut r.host, now + S);
        let second = relay(&mut r.host, now + S);
        assert_eq!(deliver(&mut r.phone, Relay, &second, now + S), [2]);
        let ack = relay(&mut r.phone, now + 2 * S);
        deliver(&mut r.host, Relay, &ack, now + 2 * S);
        r.now += 2 * S;
        let at = r.join();
        r.host.leave(at).unwrap();
        finish(&mut r.host, &mut r.phone, at + 999 * MS);
        r.host.poll(at + S).unwrap();
        assert!(r.host.take_failure());
    });
}

#[test]
fn idle_ping_and_blocked_write_have_independent_deadlines() {
    seeded(|r| {
        let now = r.join();
        assert_eq!(r.host.deadline(now), Some(now + 15 * S));
        let at = now + 15 * S;
        let Some(Message::Ping(n)) = r.host.take_link(at).unwrap() else {
            panic!()
        };
        r.host.written(at).unwrap();
        r.host
            .receive(Direct, Message::Pong(n + 1), at + S)
            .unwrap();
        r.host.poll(at + 2 * S).unwrap();
        assert!(r.host.take_failure());
        r.phone.receive(Direct, Message::Ping(n), at).unwrap();
        assert!(matches!(r.phone.take_link(at), Ok(Some(Message::Pong(m))) if n == m));
        assert!(r.phone.take_link(at + 1999 * MS).unwrap().is_none());
        r.phone.written(at + 2 * S).unwrap();
        assert!(r.phone.take_failure());
    });
}

#[test]
fn phone_waits_ten_seconds_after_three_submitted_checks() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.phone, 1, now);
        let _lost = link(&mut r.phone, now);
        r.phone.failed(now).unwrap();
        let _receipt = relay(&mut r.phone, now);
        let _replay = relay(&mut r.phone, now);
        let later = now + 20 * S;
        for i in 0..3 {
            assert_eq!(r.phone.limit(), None);
            let _check = relay(&mut r.phone, later + i * S);
        }
        assert_eq!(r.phone.limit(), Some(later + 12 * S));
        send(&mut r.host, 1, later + 3 * S);
        let f = link(&mut r.host, later + 3 * S);
        assert_eq!(deliver(&mut r.phone, Direct, &f, later + 3 * S), [1]);
        assert_eq!(r.phone.poll(later + 12 * S), Err(Stop::Silent));
    });
}

#[test]
fn full_windows_still_pass_controls_and_requested_copies() {
    seeded(|r| {
        let now = r.join();
        for n in 1..=257 {
            send(&mut r.host, n, now);
        }
        let first = link(&mut r.host, now);
        for _ in 1..128 {
            let _lost = link(&mut r.host, now);
        }
        assert!(r.host.take_link(now).unwrap().is_none());
        assert_eq!(r.host.relay_waiting(now).unwrap(), None);
        assert_eq!(r.host.session.repair.units, 0);
        let at = now + S;
        let check = link(&mut r.host, at);
        deliver(&mut r.phone, Direct, &check, at);
        let at = at + 50 * MS;
        let request = link(&mut r.phone, at);
        deliver(&mut r.host, Direct, &request, at);
        assert_eq!(relay(&mut r.host, at), first);
        assert_eq!(r.host.session.repair.units, 1);
        r.host.failed(at).unwrap();
        let _ack = relay(&mut r.host, at);
        for _ in 0..256 {
            let _lost = relay(&mut r.host, at);
        }
        assert!(r.host.take_relay(at).unwrap().is_none());
        assert_eq!(r.host.session.repair.units, 258);
        assert_eq!(r.host.session.repair.retained.len(), 256);
        assert_eq!(r.host.waiting.len(), 1);
        let again = r.phone.control(REQUEST, 2);
        deliver(&mut r.host, Relay, &again, at);
        assert_eq!(relay(&mut r.host, at), first);
        let ack = r.phone.control(ACK, 257);
        deliver(&mut r.host, Relay, &ack, at);
        let last = relay(&mut r.host, at);
        assert_eq!(FrameHeader::parse(&last).unwrap().0.counter, 258);
    });
}

#[test]
fn the_next_frames_bytes_count_and_a_split_record_survives_a_cut() {
    let mut r = Run::new(1167);
    let now = r.join();
    let bytes: Vec<u8> = (0..1_200_000).map(|_| r.draw(256) as u8).collect();
    r.host
        .send(
            &Outgoing::Terminal {
                terminal: "t".into(),
                offset: 0,
                bytes: bytes.clone(),
            },
            now,
        )
        .unwrap();
    let mut sent = 0;
    while let Some(Message::Frame(f)) = r.host.take_link(now).unwrap() {
        r.host.written(now).unwrap();
        sent += f.len();
        assert!(sent <= 1 << 20);
        assert!(deliver(&mut r.phone, Direct, &f, now).is_empty());
    }
    assert!(sent + r.host.waiting[0].len() > 1 << 20);
    r.host.failed(now).unwrap();
    let mut records = Vec::new();
    while let Some(f) = r.host.take_relay(now).unwrap() {
        let received = r.phone.receive(Relay, Message::Frame(f), now).unwrap();
        assert_eq!(received.end, None);
        records.extend(received.incoming);
    }
    assert_eq!(
        records,
        [Incoming::Terminal {
            terminal: "t".into(),
            offset: 0,
            bytes
        }]
    );
}

#[test]
fn relay_bytes_and_waiting_space_are_bounded_separately() {
    let mut r = Run::new(1167);
    let now = r.now;
    let block = Outgoing::Terminal {
        terminal: "t".into(),
        offset: 0,
        bytes: (0..120_000).map(|_| r.draw(256) as u8).collect(),
    };
    for _ in 0..35 {
        r.phone.send(&block, now).unwrap();
        r.phone.send(&Outgoing::Message("1".into()), now).unwrap();
        r.phone.take_relay(now).unwrap();
    }
    let repair = &r.phone.session.repair;
    assert!(repair.bytes <= 4_096_000);
    assert!(repair.bytes + r.phone.waiting[0].len() > 4_096_000);
    assert!(r.phone.take_relay(now).unwrap().is_none());
    for _ in 0..33 {
        r.host.send(&block, now).unwrap();
        send(&mut r.host, 1, now);
    }
    assert!(r.host.bytes <= BEHIND_BYTES);
    r.host.send(&block, now).unwrap();
    send(&mut r.host, 1, now);
    r.host.send(&block, now).unwrap();
    assert_eq!(
        r.host.send(&Outgoing::Message("1".into()), now),
        Err(Stop::Session(End::Close(CloseReason::TooLarge)))
    );
}

#[test]
fn a_blocked_end_cannot_grow_the_tail_or_spend_another_sessions_turn() {
    seeded(|r| {
        let now = r.join();
        let mut other = Run::new(r.state);
        let mut pacer = crate::relay::pace::Pacer::new(1, BEHIND_BYTES);
        send(&mut other.host, 1, now);
        send(&mut r.host, 1, now);
        let _lost = link(&mut r.host, now);
        // Fewer than 24 units remain. No direct send needs a relay slot.
        r.host.session.repair.units = 777;
        send(&mut r.host, 2, now);
        let _lost = link(&mut r.host, now);
        assert_eq!(r.host.session.repair.units, 777);
        for n in 1..=800 {
            send(&mut r.host, n, now);
        }
        r.host.failed(now).unwrap();
        for endpoint in [&mut r.host, &mut other.host] {
            if let Some(bytes) = endpoint.relay_waiting(now).unwrap() {
                assert!(pacer.ready_at(now, bytes).is_none());
                pacer.sent(now, bytes);
                let frame = relay(endpoint, now);
                assert_eq!(deliver(&mut other.phone, Relay, &frame, now), [1]);
            }
        }
        assert!(other.host.waiting.is_empty());
        assert!(r.host.take_relay(now).unwrap().is_none());
        assert_eq!(
            r.host.send(&Outgoing::Message("801".into()), now),
            Err(Stop::Session(End::Close(CloseReason::TooLarge)))
        );
    });
}

#[test]
fn changing_path_does_not_buy_time_for_a_gap_or_cancel_repeated_requests() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        send(&mut r.host, 2, now);
        let _lost = link(&mut r.host, now);
        let second = link(&mut r.host, now);
        assert!(deliver(&mut r.phone, Direct, &second, now).is_empty());
        for i in 0..7 {
            let at = now + (50 + i * 250) * MS;
            assert_eq!(link(&mut r.phone, at), relay(&mut r.phone, at));
        }
        r.phone.failed(now + 1600 * MS).unwrap();
        assert!(deliver(&mut r.phone, Relay, &second, now + 1999 * MS).is_empty());
        assert_eq!(
            r.phone.poll(now + 2 * S),
            Err(Stop::Session(End::Close(CloseReason::Gap)))
        );
    });
}

#[test]
fn confirmation_can_overtake_a_blocked_replay() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        let first = link(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Direct, &first, now), [1]);
        send(&mut r.host, 2, now);
        r.host.failed(now).unwrap();
        let _ack = relay(&mut r.host, now);
        let later = now + ACK_DELAY;
        let receipt = link(&mut r.phone, later);
        deliver(&mut r.host, Direct, &receipt, later);
        let second = relay(&mut r.host, later);
        assert_eq!(deliver(&mut r.phone, Relay, &second, later), [2]);
        assert!(r.host.replay.is_none());
    });
}

#[test]
fn a_new_request_precedes_replay_and_an_impossible_receipt_releases_nothing() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        send(&mut r.host, 2, now);
        let first = link(&mut r.host, now);
        let second = link(&mut r.host, now);
        let forged = r.phone.control(ACK, 4);
        deliver(&mut r.host, Direct, &forged, now);
        let request = r.phone.control(REQUEST, 2);
        deliver(&mut r.host, Direct, &request, now);
        assert_eq!(relay(&mut r.host, now), first);
        r.host.failed(now).unwrap();
        let _ack = relay(&mut r.host, now);
        assert_eq!(relay(&mut r.host, now), first);
        let request = r.phone.control(REQUEST, 2);
        deliver(&mut r.host, Relay, &request, now);
        assert_eq!(relay(&mut r.host, now), first);
        assert_eq!(relay(&mut r.host, now), second);
        assert_eq!(r.host.limit(), Some(now + 10 * S));
    });
}

#[test]
fn relay_only_keeps_the_wire_and_original_clocks() {
    let now = Instant::now();
    let (client, host) = session_keys();
    let mut phone = Session::new(client, now);
    let mut host = Session::new(host, now);
    greet(
        &mut phone,
        &mut host,
        r#"{"method":"hello","params":{"can":["frameRepair"]}}"#,
        now,
    );
    greet(
        &mut host,
        &mut phone,
        r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#,
        now,
    );
    assert_eq!(host.unanswered_deadline(), Some(now + 20 * S));
    assert!(phone.poll(now + 249 * MS).unwrap().is_empty());
    let receipt = phone.poll(now + 250 * MS).unwrap().pop().unwrap();
    let (header, body) = FrameHeader::parse(&receipt).unwrap();
    assert_eq!(header.counter, CONTROL | 1);
    assert_eq!(
        host.keys().open(&header, body).unwrap().as_slice(),
        &[0, 0, 0, 0, 0, 0, 0, 0, 1]
    );
    assert!(host.poll(now + 999 * MS).unwrap().is_empty());
    let check = host.poll(now + S).unwrap().pop().unwrap();
    let (header, body) = FrameHeader::parse(&check).unwrap();
    assert_eq!(header.counter, CONTROL | 1);
    assert_eq!(
        phone.keys().open(&header, body).unwrap().as_slice(),
        &[2, 0, 0, 0, 0, 0, 0, 0, 1]
    );
    let first = host.repair.retained.front().unwrap().1.clone();
    let (n, request) = phone.repair.control(REQUEST, 1);
    let frame = phone.seal_at(FrameKind::Data, n, &request);
    let (header, body) = FrameHeader::parse(&frame).unwrap();
    assert_eq!(host.receive(&header, body, now + S).retry.unwrap(), first);
    host.sibling_progress(now + 5 * S);
    assert_eq!(host.unanswered_deadline(), Some(now + 25 * S));
}
