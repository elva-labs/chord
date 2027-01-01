use super::*;
use crate::relay::journal::Direct as Reason;
use crate::relay::records::Incoming;
use crate::relay::tests::session_keys;
use Path::{Link as Direct, Relay};

const MS: Duration = Duration::from_millis(1);
const S: Duration = Duration::from_secs(1);

impl Paths {
    fn take_relay(&mut self, now: Instant) -> Result<Option<Vec<u8>>, Stop> {
        Sent::default().take_relay(self, now)
    }
}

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
        let (host, phone) = super::model::greeted(now);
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
    assert!(from.send(&Outgoing::Message(n.to_string()), now).unwrap());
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
fn a_ready_link_drains_waiting_data_before_the_relay_writer_returns() {
    let mut r = Run::new(1167);
    let now = r.join();
    for end in [&mut r.phone, &mut r.host] {
        end.failed(now).unwrap();
        assert!(end.take_failure());
        send(end, 1, now);
    }
    let back = now + 25 * S;
    for end in [&mut r.phone, &mut r.host] {
        assert!(end.join(back).unwrap());
        assert!(end.direct());
    }
    let first = link(&mut r.phone, back);
    assert_eq!(deliver(&mut r.host, Direct, &first, back), [1]);
    let reply = link(&mut r.host, back);
    assert_eq!(deliver(&mut r.phone, Direct, &reply, back), [1]);
    let at = back + ACK_DELAY;
    let ack = link(&mut r.phone, at);
    deliver(&mut r.host, Direct, &ack, at);
    let ack = link(&mut r.host, at);
    deliver(&mut r.phone, Direct, &ack, at);
    for end in [&mut r.phone, &mut r.host] {
        end.renew(None);
        assert!(end.drained());
    }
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
        assert_eq!(relay(&mut r.phone, cut), ack);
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
        r.host.poll(due, due).unwrap();
        assert_eq!(r.host.failure_reason(), Some(Reason::Receipt));
        assert!(r.host.take_failure());
        assert!(r.host.limit().unwrap() > now + 30 * S);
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
        let wake = now + 30 * S - MS;
        r.host.poll(wake, wake).unwrap();
        let _receipt = relay(&mut r.host, wake);
        let _check = relay(&mut r.host, wake);
        let mut lines = Vec::new();
        for _ in 0..1 + r.draw(count - 1) {
            let frame = relay(&mut r.host, wake);
            lines.extend(deliver(&mut r.phone, Relay, &frame, wake));
        }
        assert!(r.host.relay_waiting(wake).unwrap().is_some());
        assert_eq!(r.host.take_relay(now + 30 * S), Err(Stop::Silent));
        assert!(matches!(r.host.take_link(now + 31 * S), Err(Stop::Silent)));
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
        r.host.poll(now + S, now + S).unwrap();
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
        r.host.poll(at + S, at + S).unwrap();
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
        r.host.poll(at + 2 * S, at + 2 * S).unwrap();
        assert_eq!(r.host.failure_reason(), Some(Reason::Pong));
        assert!(r.host.take_failure());
        r.phone.receive(Direct, Message::Ping(n), at).unwrap();
        assert!(matches!(r.phone.take_link(at), Ok(Some(Message::Pong(m))) if n == m));
        assert!(r.phone.take_link(at + 1999 * MS).unwrap().is_none());
        r.phone.written(at + 2 * S).unwrap();
        assert_eq!(r.phone.failure_reason(), Some(Reason::Write));
        assert!(r.phone.take_failure());
    });
}

#[test]
fn a_failed_link_allows_the_quiet_interval_after_three_submitted_checks() {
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
        r.phone.renew(None);
        assert_eq!(r.phone.limit(), Some(later + 902 * S));
        send(&mut r.host, 1, later + 3 * S);
        let f = link(&mut r.host, later + 3 * S);
        assert_eq!(deliver(&mut r.phone, Direct, &f, later + 3 * S), [1]);
        assert_eq!(
            r.phone.poll(later + 902 * S, later + 902 * S),
            Err(Stop::Silent)
        );
    });
}

#[test]
fn the_first_return_shortens_the_wait_for_a_missing_receipt() {
    let mut r = Run::new(1167);
    let now = r.join();
    send(&mut r.phone, 1, now);
    let _lost = link(&mut r.phone, now);
    r.phone.failed(now).unwrap();
    let _receipt = relay(&mut r.phone, now);
    let _copy = relay(&mut r.phone, now);
    for i in 1..=3 {
        let _check = relay(&mut r.phone, now + i * S);
    }
    let back = now + 50 * S;
    r.phone.poll(back, back).unwrap();
    r.phone.returned(back);
    r.phone.returned(back + 5 * S);
    let due = back + 10 * S;
    assert_eq!(r.phone.limit(), Some(due));
    assert_eq!(r.phone.poll(due, due), Err(Stop::Silent));
}

#[test]
fn only_the_hosts_own_successful_takeover_restarts_its_silence_clock() {
    for success in [false, true] {
        let mut r = Run::new(1167);
        let now = r.join();
        send(&mut r.host, 1, now);
        let first = link(&mut r.host, now);
        r.host.failed(now).unwrap();
        r.host.set_renewing(true);
        let back = now + 50 * S;
        r.host.poll(back, back).unwrap();
        r.host.set_renewing(false);
        if !success {
            assert_eq!(r.host.poll(back, back), Err(Stop::Silent));
            continue;
        }
        r.host.reconnect(back);
        r.host.renew(None);
        assert_eq!(r.host.limit(), Some(back + 30 * S));
        let _receipt = relay(&mut r.host, back);
        assert_eq!(relay(&mut r.host, back), first);
        assert_eq!(deliver(&mut r.phone, Relay, &first, back), [1]);
        r.host.renew(Some(r.host.peer()));
        assert_eq!(r.host.limit(), Some(back + 30 * S));
    }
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
    // A reply larger than the relay window still fits the waiting queue.
    let text: String = (0..9_000_000)
        .map(|_| (b' ' + r.draw(64) as u8) as char)
        .collect();
    let answer = Outgoing::Message(text);
    r.host.send(&answer, now).unwrap();
    assert!(r.host.bytes > BEHIND_BYTES);
    r.host.send(&answer, now).unwrap();
    assert!(r.host.bytes <= 16 << 20);
    r.host.send(&answer, now).unwrap();
    assert!(r.host.bytes > 16 << 20);
    let _first = relay(&mut r.host, now);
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
        send(&mut r.host, 801, now);
        assert_eq!(r.host.waiting.len(), 801);
        assert_eq!(
            r.host.send(&Outgoing::Message("802".into()), now),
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
            r.phone.poll(now + 2 * S, now + 2 * S),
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
        assert_eq!(r.host.limit(), Some(now + 30 * S));
    });
}

fn ordinary(now: Instant) -> (Session, Session) {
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
    (host, phone)
}

#[test]
fn relay_only_keeps_the_wire_and_original_clocks() {
    let now = Instant::now();
    let (mut host, mut phone) = ordinary(now);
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

#[test]
fn an_advancing_receipt_clears_phone_uncertainty_even_after_only_the_host_joined() {
    seeded(|r| {
        let now = r.now;
        send(&mut r.phone, 1, now);
        let _lost = relay(&mut r.phone, now);
        r.phone.join(now).unwrap();
        r.host.join(now).unwrap();
        send(&mut r.host, 1, now);
        let frame = link(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Direct, &frame, now), [1]);
        assert_eq!(r.phone.path(), Relay);
        r.phone.failed(now).unwrap();
        let _receipt = relay(&mut r.phone, now);
        let _check = relay(&mut r.phone, now);
        let _batched_receipt = relay(&mut r.phone, now + ACK_DELAY);
        let _check = relay(&mut r.phone, now + S);
        let _check = relay(&mut r.phone, now + 2 * S);
        let due = now + 902 * S;
        assert_eq!(r.phone.limit(), Some(due));
        let ack = r.host.control(ACK, 2);
        deliver(&mut r.phone, Relay, &ack, due);
        assert_eq!(r.phone.limit(), None);
        r.phone.poll(due, due).unwrap();
    });
}

#[test]
fn partial_confirmation_restarts_stall_and_check_clocks_and_cancels_the_copy() {
    seeded(|r| {
        let now = r.join();
        for n in 1..=2 {
            send(&mut r.host, n, now);
            let _frame = link(&mut r.host, now);
        }
        let request = r.phone.control(REQUEST, 2);
        deliver(&mut r.host, Direct, &request, now);
        assert!(r.host.relay_waiting(now).unwrap().is_some());
        let at = now + 1500 * MS;
        let ack = r.phone.control(ACK, 2);
        deliver(&mut r.host, Direct, &ack, at);
        assert_eq!(r.host.relay_waiting(at).unwrap(), None);
        assert!(r.host.take_link(at + 999 * MS).unwrap().is_none());
        let check = link(&mut r.host, at + S);
        assert!(FrameHeader::parse(&check).unwrap().0.counter >= CONTROL);
        r.host.poll(at + 2 * S, at + 2 * S).unwrap();
        assert_eq!(r.host.failure_reason(), Some(Reason::Receipt));
        assert!(r.host.take_failure());
        assert!(!r.host.join(at + 2 * S).unwrap());
    });
}

#[test]
fn finish_moves_a_pending_receipt_to_the_relay() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        let f = link(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Direct, &f, now), [1]);
        let at = now + ACK_DELAY;
        r.phone.leave(at).unwrap();
        assert_eq!(r.phone.relay_waiting(at).unwrap(), None);
        finish(&mut r.phone, &mut r.host, at);
        let ack = relay(&mut r.phone, at);
        deliver(&mut r.host, Relay, &ack, at);
        assert!(r.host.confirmed());
        finish(&mut r.host, &mut r.phone, at);
        assert!(!r.phone.linked());
    });
}

#[test]
fn relay_after_peer_finish_does_not_fail_the_return_direction() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        let f = link(&mut r.host, now);
        deliver(&mut r.phone, Direct, &f, now);
        let at = now + ACK_DELAY;
        let ack = link(&mut r.phone, at);
        deliver(&mut r.host, Direct, &ack, at);
        r.host.leave(at).unwrap();
        finish(&mut r.host, &mut r.phone, at);
        send(&mut r.host, 2, at);
        let f = relay(&mut r.host, at);
        assert_eq!(deliver(&mut r.phone, Relay, &f, at), [2]);
        assert!(!r.phone.take_failure());
        finish(&mut r.phone, &mut r.host, at);
    });
}

#[test]
fn requests_use_both_paths_during_join_and_the_switch_shortens_the_next_wait() {
    seeded(|r| {
        let now = r.now;
        send(&mut r.phone, 1, now);
        let _lost = relay(&mut r.phone, now);
        r.phone.join(now).unwrap();
        let _check = relay(&mut r.phone, now);
        send(&mut r.host, 1, now);
        send(&mut r.host, 2, now);
        let _lost = relay(&mut r.host, now);
        let second = relay(&mut r.host, now);
        assert!(deliver(&mut r.phone, Relay, &second, now).is_empty());
        let at = now + 50 * MS;
        assert_eq!(link(&mut r.phone, at), relay(&mut r.phone, at));
        let ack = r.host.control(ACK, 2);
        deliver(&mut r.phone, Relay, &ack, at);
        assert!(deliver(&mut r.phone, Relay, &second, at).is_empty());
        assert!(r.phone.take_relay(at + 49 * MS).unwrap().is_none());
        assert_eq!(
            link(&mut r.phone, at + 50 * MS),
            relay(&mut r.phone, at + 50 * MS)
        );
    });
}

#[test]
fn a_relay_copy_puts_the_same_receipt_on_both_paths() {
    seeded(|r| {
        let now = r.join();
        send(&mut r.host, 1, now);
        let f = link(&mut r.host, now);
        deliver(&mut r.phone, Direct, &f, now);
        let at = now + ACK_DELAY;
        let _lost = link(&mut r.phone, at);
        assert_eq!(r.phone.relay_waiting(at).unwrap(), None);
        assert!(deliver(&mut r.phone, Relay, &f, at).is_empty());
        let at = at + ACK_DELAY;
        assert_eq!(relay(&mut r.phone, at), link(&mut r.phone, at));
    });
}

#[test]
fn a_check_without_held_data_gets_six_requests_until_another_check() {
    seeded(|r| {
        let now = r.join();
        for start in [now, now + 60 * S] {
            let check = r.host.control(CHECK, 2);
            deliver(&mut r.phone, Relay, &check, start);
            for i in 0..6 {
                let at = start + (50 + i * 250) * MS;
                assert_eq!(relay(&mut r.phone, at), link(&mut r.phone, at));
            }
            assert!(r.phone.take_relay(start + 2 * S).unwrap().is_none());
        }
    });
}

#[test]
fn a_drain_can_read_more_early_frames_before_the_missing_one() {
    seeded(|r| {
        let now = r.now;
        for n in 1..=3 {
            send(&mut r.host, n, now);
        }
        let first = relay(&mut r.host, now);
        let second = relay(&mut r.host, now);
        let third = relay(&mut r.host, now);
        assert!(deliver(&mut r.phone, Relay, &second, now).is_empty());
        let wake = now + 2 * S;
        r.phone.poll(wake, now).unwrap();
        assert!(deliver(&mut r.phone, Relay, &third, wake).is_empty());
        assert_eq!(deliver(&mut r.phone, Relay, &first, wake), [1, 2, 3]);
        r.phone.poll(wake, wake).unwrap();
    });
}

#[test]
fn pending_receipts_can_save_a_link_and_session_but_sending_checks_now() {
    for late in [2 * S, 30 * S] {
        let mut r = Run::new(1167);
        let now = r.join();
        send(&mut r.host, 1, now);
        let f = link(&mut r.host, now);
        deliver(&mut r.phone, Direct, &f, now);
        let ack = link(&mut r.phone, now + ACK_DELAY);
        let wake = now + late;
        r.host.poll(wake, now).unwrap();
        deliver(&mut r.host, Direct, &ack, wake);
        r.host.poll(wake, wake).unwrap();
        assert!(r.host.linked() && r.host.confirmed());
        send(&mut r.host, 2, wake);
        let _lost = link(&mut r.host, wake);
        let due = wake + 30 * S;
        r.host.poll(due, wake).unwrap();
        assert_eq!(r.host.take_relay(due), Err(Stop::Silent));
        assert_eq!(
            r.host.receive(Direct, Message::Frame(ack), due),
            Err(Stop::Silent)
        );
        let session = r.host.into_session();
        let id = session.id();
        assert_eq!(session.cut().id(), id);
    }
}

#[test]
fn either_connection_renews_during_one_replay() {
    for host in [true, false] {
        for local in [true, false] {
            let mut r = Run::new(1167);
            let now = r.join();
            let (from, to) = if host {
                (&mut r.host, &mut r.phone)
            } else {
                (&mut r.phone, &mut r.host)
            };
            let mut sent = Sent::default();
            let mut outbox = VecDeque::<(Id, Vec<u8>)>::new();
            for n in 1..=4 {
                send(from, n, now);
            }
            let frames: Vec<_> = (0..3).map(|_| link(from, now)).collect();
            from.failed(now).unwrap();
            let _receipt = relay(from, now);
            let lost = sent.take_relay(from, now).unwrap().unwrap();
            assert_eq!(lost, frames[0]);
            let deadline = from.limit();
            let units = from.session.repair.units;
            let at = now + 20 * MS;
            let peer = (!local).then_some(from.peer());
            sent.renew(&mut outbox, [&mut *from], peer, at);
            assert!(outbox.is_empty());
            assert_eq!(from.limit(), deadline);
            assert_eq!(from.session.repair.units, units);
            assert_eq!(relay(from, at), lost);
            assert_eq!(deliver(to, Relay, &lost, at), [1]);
            assert_eq!(from.session.repair.units, units + 1);
            // A different peer cannot rewind this session.
            sent.renew(&mut outbox, [&mut *from], Some(Id::from([9; 16])), at);
            let late = relay(from, at);
            assert_eq!(late, frames[1]);
            let request = to.control(REQUEST, 3);
            deliver(from, Relay, &request, at);
            sent.renew(&mut outbox, [&mut *from], peer, at);
            let at = at + GAP_DELAY;
            if local {
                let repeated = to.control(REQUEST, 3);
                deliver(from, Relay, &repeated, at);
            }
            assert_eq!(relay(from, at), late);
            assert_eq!(deliver(to, Relay, &late, at), [2]);
            assert!(deliver(to, Relay, &late, at).is_empty());
            assert_eq!(relay(from, at), frames[2]);
            assert_eq!(deliver(to, Relay, &frames[2], at), [3]);
            let tail = relay(from, at);
            assert_eq!(deliver(to, Relay, &tail, at), [4]);
            assert!(from.take_relay(at).unwrap().is_none());
        }
    }
}

#[test]
fn renewal_on_a_live_link_only_repeats_a_requested_copy() {
    let mut r = Run::new(1167);
    let now = r.join();
    send(&mut r.host, 1, now);
    send(&mut r.host, 2, now);
    let first = link(&mut r.host, now);
    let second = link(&mut r.host, now);
    r.host.renew(None);
    assert!(r.host.take_relay(now).unwrap().is_none());
    let request = r.phone.control(REQUEST, 2);
    deliver(&mut r.host, Direct, &request, now);
    assert_eq!(relay(&mut r.host, now), first);
    r.host.renew(Some(r.host.peer()));
    assert_eq!(relay(&mut r.host, now), first);
    assert!(r.host.take_relay(now).unwrap().is_none());
    assert_eq!(deliver(&mut r.phone, Relay, &first, now), [1]);
    assert_eq!(deliver(&mut r.phone, Direct, &second, now), [2]);
    let ack = r.phone.control(ACK, 2);
    deliver(&mut r.host, Direct, &ack, now);
    r.host.renew(None);
    assert!(r.host.take_relay(now).unwrap().is_none());
    assert_eq!(r.host.path(), Direct);
}

#[test]
fn join_releases_even_aged_reservations_and_preserves_the_other_session() {
    use crate::relay::resend::{Sent, RESEND_WINDOW};
    use crate::relay::session::handshake_frame;
    let mut r = Run::new(1167);
    let now = r.now;
    let mut sent = Sent::default();
    let mut queue = VecDeque::<(Option<Id>, Vec<u8>)>::new();
    let peer = r.host.peer();
    send(&mut r.host, 1, now);
    let old = sent.take_relay(&mut r.host, now).unwrap().unwrap();
    sent.renew(&mut queue, [&mut r.host], None, now);
    assert_eq!(queue.len(), 1);
    assert!(r.host.replay.is_none());
    let at = now + RESEND_WINDOW;
    let handshake = handshake_frame(FrameKind::Accept, r.host.id(), &[1]);
    let other = FrameHeader {
        kind: FrameKind::Data,
        session: Id::from([8; 16]),
        counter: 2,
    }
    .frame(&[2])
    .unwrap();
    for frame in [&handshake, &other] {
        sent.sent(at, peer, frame);
    }
    let control = sent.take_relay(&mut r.host, at).unwrap().unwrap();
    sent.renew(&mut queue, [&mut r.host], Some(peer), at);
    assert_eq!(queue.len(), 4);
    assert!(sent.join(&mut queue, &mut r.host, at).unwrap());
    assert!(sent.retry(peer, &old) && sent.retry(peer, &control));
    assert!(sent.discard_queued(peer, &old) && sent.discard_queued(peer, &control));
    let expected = [(Some(peer), handshake), (Some(peer), other)];
    assert_eq!(queue, expected);
    sent.renew(&mut queue, [&mut r.host], None, at);
    assert_eq!(queue, expected);
    for (_, frame) in queue.drain(..) {
        sent.sent(at, peer, &frame);
    }
    let _check = sent.take_relay(&mut r.host, at).unwrap().unwrap();
    assert_eq!(sent.take_relay(&mut r.host, at).unwrap().unwrap(), old);
    sent.renew(&mut queue, [&mut r.host], None, at);
    assert_eq!(queue, expected);
}

#[test]
fn ordinary_renewal_matches_the_three_second_store_on_both_schedulers() {
    fn compare<T: Copy + From<Id> + Into<Option<Id>>>(host: bool, local: bool) {
        let start = Instant::now();
        let (mut mac, mut phone) = ordinary(start);
        let now = start + ACK_DELAY;
        let receipt = phone.poll(now).unwrap().pop().unwrap();
        let (header, body) = FrameHeader::parse(&receipt).unwrap();
        assert!(mac.receive(&header, body, now).fresh);
        let mut session = if host { mac } else { phone };
        let peer = if host {
            session.keys().ends().client
        } else {
            session.keys().ends().host
        };
        let mut reference = Sent::default();
        let mut sent = Sent::default();
        let mut queue = VecDeque::<(T, Vec<u8>)>::new();
        for n in 1..=3 {
            let at = now + (n - 1) * S;
            let frame = session
                .send(&Outgoing::Message(n.to_string()), at)
                .unwrap()
                .pop()
                .unwrap();
            let header = FrameHeader::parse(&frame).unwrap().0;
            assert_eq!(header.counter, u64::from(n + 1));
            session.published(&header, &frame, at);
            reference.sent(at, peer, &frame);
            sent.sent(at, peer, &frame);
        }
        let at = now + 2100 * MS;
        let to = (!local).then_some(peer);
        if host && local {
            session.reconnect(at);
        }
        sent.renew(&mut queue, [], to, at);
        let expected = reference.again(at, to);
        assert_eq!(expected.len(), 3);
        let mut units = if host && local { 0 } else { 3 };
        let start = if host && local { at } else { now };
        for (peer, old) in expected {
            let (to, frame) = queue.pop_front().unwrap();
            assert_eq!(to.into(), Some(peer));
            assert_eq!(frame, old);
            let header = FrameHeader::parse(&frame).unwrap().0;
            session.published(&header, &frame, at);
            if host {
                sent.sent(at, peer, &frame);
            } else {
                sent.submitted(at, peer, &frame);
            }
            units += 1;
            assert_eq!(session.repair.units, units);
            assert_eq!(session.repair.highest, 4);
            assert_eq!(session.unanswered_deadline(), Some(start + 20 * S));
            assert_eq!(
                session.deadline(),
                Some(if host && local { at + S } else { now + 3 * S })
            );
        }
        sent.renew(&mut queue, [], None, at);
        assert_eq!(queue.len(), 3);
        sent.purge(&mut queue, session.id());
        assert!(queue.is_empty());
        assert_eq!(sent.again(at, None).len(), 3);
    }
    for local in [true, false] {
        compare::<Id>(false, local);
        compare::<Option<Id>>(true, local);
    }
}

#[test]
fn normal_end_flushes_the_last_line_and_both_copies_close_once() {
    for first_path in [Relay, Direct] {
        let mut r = Run::new(1167);
        let now = r.join();
        send(&mut r.host, 1, now);
        let first = link(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Direct, &first, now), [1]);
        let ack = r.phone.control(ACK, 2);
        deliver(&mut r.host, Direct, &ack, now);
        assert!(r.host.send(&Outgoing::Event("2".into()), now).unwrap());
        assert!(r.host.take_link(now).unwrap().is_none());
        r.host.close(now).unwrap();
        assert!(r.host.take_close().is_none());
        assert!(!r.host.send(&Outgoing::Message("3".into()), now).unwrap());
        let last = link(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Direct, &last, now), [2]);
        let due = now + ACK_DELAY;
        r.host.poll(due, due).unwrap();
        assert!(r.host.take_close().is_none());
        let receipt = link(&mut r.phone, due);
        deliver(&mut r.host, Direct, &receipt, due);
        assert_eq!(r.host.deadline(due), Some(due));
        let done = Stop::Finished { interrupted: false };
        assert_eq!(r.host.poll(due, due), Err(done));
        let (relay, Some(Message::Frame(direct))) = r.host.take_close().unwrap().last().unwrap()
        else {
            panic!("both writers need the close")
        };
        assert_eq!(relay, direct);
        let header = FrameHeader::parse(&direct).unwrap().0;
        assert_eq!((header.kind, header.counter), (FrameKind::Close, 4));
        assert_eq!(r.host.poll(due, due), Err(done));
        assert!(r.host.take_close().is_none());
        let end = End::Closed(CloseReason::Done);
        let other = if first_path == Relay { Direct } else { Relay };
        let received = r
            .phone
            .receive(first_path, Message::Frame(relay), due)
            .unwrap();
        assert!(received.incoming.is_empty());
        assert_eq!(received.end, Some(end));
        // The second arrival finds a stopped owner. No second delivery.
        assert_eq!(
            r.phone.receive(other, Message::Frame(direct), due),
            Err(Stop::Session(end))
        );
    }
}

#[test]
fn one_second_includes_a_blocked_tail_and_timeout_still_sends_the_close() {
    let mut r = Run::new(1167);
    let now = r.join();
    r.host.failed(now).unwrap();
    assert!(r.host.take_failure());
    send(&mut r.host, 1, now);
    r.host.close(now).unwrap();
    assert_eq!(r.host.deadline(now), Some(now + S));
    assert!(!r.host.join(now).unwrap());
    r.host.close(now + 999 * MS).unwrap();
    let due = now + S;
    r.host.poll(due, due - MS).unwrap();
    assert!(r.host.take_close().is_none());
    assert_eq!(
        r.host.take_relay(due),
        Err(Stop::Finished { interrupted: true })
    );
    assert!(r.host.waiting.is_empty());
    let (frame, link) = r.host.take_close().unwrap().last().unwrap();
    assert!(link.is_none());
    let (header, _) = FrameHeader::parse(&frame).unwrap();
    assert_eq!((header.kind, header.counter), (FrameKind::Close, 3));
    // The ordered close cannot skip the missing line.
    let received = r.phone.receive(Relay, Message::Frame(frame), due).unwrap();
    assert_eq!(received.end, None);
    assert!(received.incoming.is_empty());
    assert_eq!(
        r.phone.poll(due + 2 * S, due + 2 * S),
        Err(Stop::Session(End::Close(CloseReason::Gap)))
    );
}

#[test]
fn a_lost_receipt_reports_interruption_even_when_both_closes_arrive() {
    let mut r = Run::new(1167);
    let now = r.join();
    send(&mut r.phone, 1, now);
    let frame = link(&mut r.phone, now);
    assert_eq!(deliver(&mut r.host, Direct, &frame, now), [1]);
    r.phone.close(now).unwrap();
    r.phone.poll(now + S - MS, now + S - MS).unwrap();
    assert_eq!(
        r.phone.poll(now + S, now + S),
        Err(Stop::Finished { interrupted: true })
    );
    let (relay, direct) = r.phone.take_close().unwrap().last().unwrap();
    assert!(direct == Some(Message::Frame(relay.clone())));
    let received = r.host.receive(Direct, direct.unwrap(), now + S).unwrap();
    assert_eq!(received.end, Some(End::Closed(CloseReason::Done)));
    assert!(r
        .host
        .receive(Relay, Message::Frame(relay), now + S)
        .is_err());
}

#[test]
fn a_direction_that_sent_finish_only_closes_over_the_relay() {
    let mut r = Run::new(1167);
    let now = r.join();
    r.host.leave(now).unwrap();
    finish(&mut r.host, &mut r.phone, now);
    send(&mut r.host, 1, now);
    let last = relay(&mut r.host, now);
    assert_eq!(deliver(&mut r.phone, Relay, &last, now), [1]);
    r.host.close(now).unwrap();
    let due = now + ACK_DELAY;
    r.host.poll(due, now).unwrap();
    let receipt = r.phone.control(ACK, 2);
    deliver(&mut r.host, Relay, &receipt, due);
    assert_eq!(
        r.host.poll(due, due),
        Err(Stop::Finished { interrupted: false })
    );
    let (frame, link) = r.host.take_close().unwrap().last().unwrap();
    assert!(link.is_none());
    assert_eq!(
        r.phone
            .receive(Relay, Message::Frame(frame), due)
            .unwrap()
            .end,
        Some(End::Closed(CloseReason::Done))
    );
}

#[test]
fn a_day_is_checked_before_input_join_replay_and_normal_close() {
    use crate::relay::session::SESSION_LIFETIME;
    let expired = Stop::Session(End::Close(CloseReason::Expired));
    for path in [Relay, Direct] {
        let mut r = Run::new(1167);
        let due = r.now - ACK_DELAY + SESSION_LIFETIME;
        r.now = due - S;
        let now = r.join();
        send(&mut r.phone, 1, now);
        let frame = link(&mut r.phone, now);
        let before = r.host.session.next();
        assert_eq!(
            r.host.receive(path, Message::Frame(frame), due),
            Err(expired)
        );
        assert_eq!(r.host.session.next(), before);
        r.phone.failed(now).unwrap();
        r.phone.renew(None);
        assert_eq!(r.phone.take_relay(due), Err(expired));
    }
    let mut r = Run::new(1167);
    let due = r.now - ACK_DELAY + SESSION_LIFETIME;
    assert_eq!(r.host.join(due), Err(expired));
    r.phone.join(due - MS).unwrap();
    send(&mut r.phone, 1, due - MS);
    r.phone.close(due - MS).unwrap();
    assert_eq!(r.phone.poll(due, due), Err(expired));
    assert!(r.phone.take_close().is_none());
}

#[test]
fn closing_drains_pending_receipts_and_never_extends_silence() {
    for ack in [true, false] {
        let mut r = Run::new(1167);
        let now = r.join();
        send(&mut r.host, 1, now);
        let first = link(&mut r.host, now);
        assert_eq!(deliver(&mut r.phone, Direct, &first, now), [1]);
        let due = now + 30 * S;
        r.host.close(due - CUT).unwrap();
        r.host.poll(due, due - MS).unwrap();
        if ack {
            let frame = r.phone.control(ACK, 2);
            deliver(&mut r.host, Relay, &frame, due);
            assert_eq!(
                r.host.poll(due, due),
                Err(Stop::Finished { interrupted: false })
            );
        } else {
            assert_eq!(r.host.poll(due, due), Err(Stop::Silent));
            assert!(r.host.take_close().is_none());
        }
    }
}

#[test]
fn the_final_receipt_precedes_the_close_on_both_paths() {
    for delay in [Duration::ZERO, ACK_DELAY] {
        let mut r = Run::new(1167);
        let now = r.join();
        send(&mut r.host, 1, now);
        let line = link(&mut r.host, now);
        r.host.close(now).unwrap();
        assert_eq!(deliver(&mut r.phone, Direct, &line, now), [1]);

        // The receipt can still be on its timer or waiting for the writer.
        let at = now + delay;
        r.phone.poll(at, at).unwrap();
        r.phone.close(at).unwrap();
        assert_eq!(
            r.phone.poll(at, at),
            Err(Stop::Finished { interrupted: false })
        );
        let mut frames = r.phone.take_close().unwrap();
        let (receipt, copy) = frames.next().unwrap();
        assert!(copy == Some(Message::Frame(receipt.clone())));
        deliver(&mut r.host, Direct, &receipt, at);
        assert!(r.host.drained());
        let (close, copy) = frames.next().unwrap();
        assert!(copy == Some(Message::Frame(close.clone())));
        assert!(frames.next().is_none());

        // The old relay connection loses the close after publication.
        let mut sent = Sent::default();
        let peer = r.phone.peer();
        sent.sent(at, peer, &receipt);
        sent.sent(at, peer, &close);
        let mut outbox = VecDeque::<(Id, Vec<u8>)>::new();
        sent.renew(&mut outbox, [], None, at);
        assert_eq!(outbox, [(peer, receipt), (peer, close)]);
        let (_, replay) = outbox.pop_front().unwrap();
        assert!(deliver(&mut r.host, Relay, &replay, at).is_empty());
        let (_, frame) = outbox.pop_front().unwrap();
        let received = r.host.receive(Relay, Message::Frame(frame), at).unwrap();
        let done = End::Closed(CloseReason::Done);
        assert_eq!(received.end, Some(done));
        assert_eq!(r.host.stopped(), Some(Stop::Session(done)));
    }
}

#[test]
fn a_peer_close_behind_a_gap_delivers_the_line_and_reports_our_interruption() {
    let mut r = Run::new(1167);
    let now = r.join();
    send(&mut r.phone, 1, now);
    r.phone.close(now).unwrap();
    send(&mut r.host, 1, now);
    let line = link(&mut r.host, now);
    r.host.close(now).unwrap();
    assert_eq!(
        r.host.poll(now + S, now + S),
        Err(Stop::Finished { interrupted: true })
    );
    let (close, _) = r.host.take_close().unwrap().last().unwrap();
    assert!(deliver(&mut r.phone, Relay, &close, now + S).is_empty());
    assert!(r.phone.stopped().is_none());
    let last = r
        .phone
        .receive(Direct, Message::Frame(line), now + S)
        .unwrap();
    assert_eq!(last.incoming, [Incoming::Line("1".into())]);
    assert_eq!(
        r.phone.stopped(),
        Some(Stop::Finished { interrupted: true })
    );
    assert!(r.phone.take_close().is_none());
}

#[test]
fn pre_join_retries_keep_one_original_and_shared_copies_spend_the_budget() {
    use crate::relay::resend::RESEND_WINDOW;
    let mut r = Run::new(1167);
    let now = r.now;
    let mut sent = Sent::default();
    send(&mut r.host, 1, now);
    let original = sent.take_relay(&mut r.host, now).unwrap().unwrap();
    let request = r.phone.control(REQUEST, 2);
    let at = now + GAP_DELAY;
    deliver(&mut r.host, Relay, &request, at);
    assert_eq!(sent.take_relay(&mut r.host, at).unwrap().unwrap(), original);
    let mut queue = VecDeque::<(Id, Vec<u8>)>::new();
    sent.renew(&mut queue, [&mut r.host], None, at);
    let (peer, frame) = queue.pop_front().unwrap();
    assert_eq!(frame, original);
    r.host.session.repair.units = 776;
    assert!(r.host.has_budget());
    r.host.charge_copy(&frame);
    sent.sent(at, peer, &frame);
    assert!(!r.host.has_budget());
    assert_eq!(r.host.limit(), Some(now + 20 * S));
    assert!(sent.again(now + RESEND_WINDOW, None).is_empty());
}

#[test]
fn close_checks_the_session_day_before_flushing_the_batch() {
    let mut r = Run::new(1167);
    let due = r.now - ACK_DELAY + crate::relay::session::SESSION_LIFETIME;
    r.host.join(due - MS).unwrap();
    assert!(r.host.send(&Outgoing::Event("1".into()), due - MS).unwrap());
    assert!(r.host.send(&Outgoing::Event("2".into()), due - MS).unwrap());
    assert_eq!(
        r.host.close(due),
        Err(Stop::Session(End::Close(CloseReason::Expired)))
    );
    assert!(r.host.take_close().is_none());
}

#[test]
fn the_relay_receipt_waiting_after_finish_also_precedes_close() {
    let mut r = Run::new(1167);
    let now = r.join();
    r.host.leave(now).unwrap();
    finish(&mut r.host, &mut r.phone, now);
    finish(&mut r.phone, &mut r.host, now);
    send(&mut r.host, 1, now);
    let line = relay(&mut r.host, now);
    assert_eq!(deliver(&mut r.phone, Relay, &line, now), [1]);
    let at = now + ACK_DELAY;
    r.phone.close(at).unwrap();
    assert_eq!(
        r.phone.poll(at, at),
        Err(Stop::Finished { interrupted: false })
    );
    let mut frames = r.phone.take_close().unwrap();
    let (receipt, link) = frames.next().unwrap();
    assert!(link.is_none());
    deliver(&mut r.host, Relay, &receipt, at);
    assert!(r.host.confirmed());
    let (close, link) = frames.next().unwrap();
    assert!(link.is_none());
    assert_eq!(FrameHeader::parse(&close).unwrap().0.kind, FrameKind::Close);
}

#[test]
fn both_runner_owners_preserve_ordinary_frames_deadlines_and_relay_units() {
    use crate::relay::owner::Owner;
    let now = Instant::now();
    let (a, b) = session_keys();
    let mut plain = [Session::new(a.clone(), now), Session::new(b.clone(), now)];
    let mut owners = [
        Owner::from(Session::new(a, now)),
        Owner::from(Session::new(b, now)),
    ];
    for (i, line) in [
        r#"{"method":"hello","params":{"can":["frameRepair"]}}"#.to_string(),
        r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#.to_string(),
        "a".repeat(5500),
        "answer".into(),
    ]
    .into_iter()
    .enumerate()
    {
        let n = i % 2;
        let record = Outgoing::Message(line);
        let frames = owners[n].send(&record, now).unwrap();
        assert_eq!(frames, plain[n].send(&record, now).unwrap());
        for frame in frames {
            let (h, body) = FrameHeader::parse(&frame).unwrap();
            owners[n].published(&h, &frame, now);
            plain[n].published(&h, &frame, now);
            assert_eq!(
                owners[1 - n].receive(Relay, &h, body, now).unwrap(),
                plain[1 - n].receive(&h, body, now)
            );
        }
    }
    for (owner, mut original) in owners.iter_mut().zip(plain) {
        assert!(!owner.session().negotiated());
        for at in [now + 250 * MS, now + S, now + 2 * S, now + 3 * S] {
            assert_eq!(owner.deadline(at), original.deadline());
            assert_eq!(owner.unanswered_deadline(), original.unanswered_deadline());
            let frames = owner.poll(at, at).unwrap();
            assert_eq!(frames, original.poll(at).unwrap());
            for frame in frames {
                let (h, _) = FrameHeader::parse(&frame).unwrap();
                owner.published(&h, &frame, at);
                original.published(&h, &frame, at);
            }
            assert_eq!(owner.session().repair.units, original.repair.units);
        }
    }
}

#[test]
fn a_runner_waits_for_the_marker_before_expiring_an_answer() {
    let mut run = Run::new(1167);
    let now = run.now;
    let host = &mut run.host;
    host.adopt(&mut VecDeque::<(Id, Vec<u8>)>::new(), &Sent::default());
    send(host, 1, now);
    let bytes = relay(host, now);
    assert_eq!(deliver(&mut run.phone, Relay, &bytes, now), [1]);
    let due = now + 20 * S;
    send(host, 2, due);
    assert!(host.waiting(due).is_none());
    let ack = relay(&mut run.phone, now + ACK_DELAY);
    deliver(host, Relay, &ack, due);
    host.poll(due, due).unwrap();
    let frame = relay(host, due);
    assert_eq!(deliver(&mut run.phone, Relay, &frame, due), [2]);
}

#[test]
fn stalled_relay_after_finish_replays_the_same_request_once() {
    let mut r = Run::new(1167);
    let now = r.join();
    r.phone.leave(now).unwrap();
    let finish = r.phone.take_link(now).unwrap().unwrap();
    r.phone.written(now).unwrap();
    r.host.receive(Direct, finish, now).unwrap();
    let finish = r.host.take_link(now).unwrap().unwrap();
    r.host.written(now).unwrap();
    r.phone.receive(Direct, finish, now).unwrap();

    send(&mut r.phone, 7, now);
    let lost = relay(&mut r.phone, now);
    assert_eq!(r.phone.recovery_deadline(), Some(now + 2 * S));
    assert_eq!(r.phone.take_stall(now + 1999 * MS), None);
    assert_eq!(r.phone.take_stall(now + 2 * S), Some(now));
    assert_eq!(r.phone.take_stall(now + 2 * S), None);
    r.phone.renew(None);
    let back = now + 2 * S;
    let _check = relay(&mut r.phone, back);
    let copy = relay(&mut r.phone, back);
    assert_eq!(copy, lost);
    assert_eq!(deliver(&mut r.host, Relay, &copy, back), [7]);
    assert!(deliver(&mut r.host, Relay, &lost, back).is_empty());
    let ack = relay(&mut r.host, back + ACK_DELAY);
    deliver(&mut r.phone, Relay, &ack, back + ACK_DELAY);
    assert_eq!(r.phone.recovery_deadline(), None);
}

#[test]
fn a_missing_reply_exposed_by_checks_gets_one_deadline_until_delivery() {
    let mut r = Run::new(1167);
    let now = r.now;
    send(&mut r.host, 1, now);
    let reply = relay(&mut r.host, now);
    assert_eq!(r.host.recovery_deadline(), None);
    for n in 1..=2 {
        let at = now + n * S;
        let check = relay(&mut r.host, at);
        deliver(&mut r.phone, Relay, &check, at);
        assert_eq!(r.phone.recovery_deadline(), Some(now + 2 * S));
    }
    // A reply already waiting when the timer fires wins.
    assert_eq!(deliver(&mut r.phone, Relay, &reply, now + 2 * S), [1]);
    assert_eq!(r.phone.take_stall(now + 2 * S), None);
}

#[test]
fn slow_forward_progress_and_confirmed_work_need_no_new_transport() {
    let mut r = Run::new(1167);
    let now = r.now;
    let frames = [1, 2].map(|n| {
        send(&mut r.phone, n, now);
        relay(&mut r.phone, now)
    });
    for (n, frame) in (1..=2).zip(frames) {
        let at = now + (n - 1) * 1500 * MS;
        deliver(&mut r.host, Relay, &frame, at);
        let ack = relay(&mut r.host, at + ACK_DELAY);
        deliver(&mut r.phone, Relay, &ack, at + 1500 * MS);
        assert_eq!(r.phone.take_stall(at + 1500 * MS), None);
    }
    assert!(r.phone.confirmed());
    assert_eq!(r.phone.take_stall(now + 25 * S), None);
}
