use super::probes;

#[test]
fn a_here_on_a_new_connection_probes_unless_it_renews_one() {
    use crate::account_crypto::wire::here_flags::{ANSWER, OPENABLE};
    // The first heard, and the same connection again.
    assert!(!probes(None, 7, true, OPENABLE | ANSWER));
    assert!(!probes(Some(7), 7, true, OPENABLE | ANSWER));
    // A new connection asking every device to answer: a new start, or a
    // connection made again after it dropped.
    assert!(probes(Some(7), 8, true, OPENABLE | ANSWER));
    // A renewal, to every device without asking: the same run.
    assert!(!probes(Some(7), 8, true, OPENABLE));
    // An answer to this device alone never asks, and does not say renewal.
    assert!(probes(Some(7), 8, false, OPENABLE));
}

#[test]
fn discovery_slows_down_and_stops_without_a_polling_deadline() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut burst = super::Discovery::new(now);
    let mut questions = Vec::new();
    let mut finished = Vec::new();
    for seconds in 0..=600 {
        match burst.take(now + Duration::from_secs(seconds)) {
            Some(true) => questions.push(seconds),
            Some(false) => finished.push(seconds),
            None => {}
        }
    }
    assert_eq!(questions, [1, 3, 7, 15]);
    assert_eq!(finished, [31]);
    assert!(burst.deadline().is_none());
}

#[test]
fn a_check_waits_for_the_writer_and_progress_never_exceeds_its_hard_bound() {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut check = super::Check::new(now);
    assert_eq!(
        check.deadline(now + Duration::from_secs(4)),
        now + super::CONNECT_TIMEOUT
    );
    check.sent = Some(now + Duration::from_secs(5));
    assert_eq!(check.deadline(now), now + Duration::from_secs(8));
    assert_eq!(
        check.deadline(now + Duration::from_secs(7)),
        now + Duration::from_secs(10)
    );
    assert_eq!(
        check.deadline(now + Duration::from_secs(29)),
        now + super::CONNECT_TIMEOUT
    );
    assert_eq!(
        check.deadline(now + Duration::from_secs(31)),
        now + super::CONNECT_TIMEOUT
    );
}

#[test]
fn receipts_and_gap_requests_pass_upload_parts_in_counter_order() {
    use super::{enqueue, FrameHeader, FrameKind, NO_SESSION};
    let mut queue = std::collections::VecDeque::new();
    let control = 1 << 63;
    for counter in [1, 2, control + 1, 3, control + 2] {
        let frame = FrameHeader {
            kind: FrameKind::Data,
            session: NO_SESSION,
            counter,
        }
        .frame(&[])
        .unwrap();
        assert_eq!(enqueue(&mut queue, NO_SESSION, frame), counter >= control);
    }
    let sent: Vec<_> = queue
        .iter()
        .map(|(_, f)| FrameHeader::parse(f).unwrap().0.counter)
        .collect();
    assert_eq!(sent, [control + 1, control + 2, 1, 2, 3]);
}

#[test]
fn encoding_a_second_answer_across_a_pace_deadline_yields_to_waiting_repairs() {
    use super::{send_slot_opened, Turns};
    use std::time::{Duration, Instant};

    let start = Instant::now();
    let mut pace = Turns::default();
    let frame = 32_000;
    while pace.take(start, None, Some(frame)).is_some() {}
    let ready = start + Duration::from_secs(1);
    let finish = ready + Duration::from_millis(100);
    assert!(!send_slot_opened(&mut pace, None, start, finish));
    assert!(!send_slot_opened(
        &mut pace,
        Some(frame),
        start,
        ready - Duration::from_millis(1)
    ));
    assert!(send_slot_opened(&mut pace, Some(frame), start, finish));
    // The next window can fit the repair. Spending it on the backlog
    // first would push that repair beyond the receiver's hold time.
    assert_eq!(pace.due(finish, None, Some(frame)), Some(finish));
    while pace.take(finish, None, Some(frame)).is_some() {}
    assert!(pace.due(finish, None, Some(frame)).unwrap() > start + crate::relay::order::HOLD_TIME);
}

#[test]
fn a_foreground_probe_needs_its_own_submission_and_reply() {
    use super::{Incoming, Instant, Probe, PROBE_WAIT};
    let now = Instant::now();
    let mut probe = Probe::new(5, Some(91), now);
    let reply = [Incoming::Line(r#"{"id":91,"result":null}"#.into())];
    let later = now + PROBE_WAIT / 2;
    for counter in [4, 1 << 63, 4, 6] {
        probe.submitted(counter, later);
    }
    assert_eq!(probe.deadline(false), Some(now + PROBE_WAIT));
    assert!(!probe.answered(&reply, later));
    probe.submitted(5, later);
    probe.submitted(5, now + PROBE_WAIT);
    probe.restart_queue_wait(now + PROBE_WAIT);
    for line in [r#"{"id":90,"result":null}"#, r#"{"id":91,"event":"other"}"#] {
        assert!(!probe.answered(&[Incoming::Line(line.into())], now + PROBE_WAIT));
    }
    for step in 3..10 {
        let delivered = now + step * (PROBE_WAIT / 2);
        let output = Incoming::Line(r#"{"event":"output","payload":{}}"#.into());
        assert!(!probe.answered(&[output], delivered));
        assert_eq!(probe.deadline(true), Some(delivered + PROBE_WAIT));
    }
    let last = now + 9 * (PROBE_WAIT / 2);
    probe.restart_queue_wait(last + PROBE_WAIT);
    assert_eq!(probe.deadline(false), Some(last + PROBE_WAIT));
    assert!(probe.answered(&reply, last + PROBE_WAIT / 2));
}

#[test]
fn a_stalled_queue_expires_but_a_slow_upload_keeps_its_broker_deadline() {
    use super::{Instant, Probe, PROBE_WAIT};
    let now = Instant::now();
    let mut probe = Probe::new(5, None, now);
    assert_eq!(probe.deadline(false), Some(now + PROBE_WAIT));
    assert_eq!(probe.deadline(true), None);
    let drained = now + 2 * PROBE_WAIT;
    probe.restart_queue_wait(drained);
    assert_eq!(probe.deadline(false), Some(drained + PROBE_WAIT));
    probe.submitted(5, drained);
    assert!(probe.answered(&[], drained));
}

#[test]
fn the_first_return_starts_the_short_wait_for_a_link_failure_ping() {
    use super::{Duration, Instant, Probe, ProbeWait};
    let now = Instant::now();
    let mut probe = Probe::new(5, Some(91), now);
    probe.wait = ProbeWait::LinkLost;
    assert_eq!(probe.deadline(false), Some(now + Duration::from_secs(900)));
    assert_eq!(probe.deadline(true), probe.deadline(false));
    probe.submitted(5, now);
    let back = now + Duration::from_secs(50);
    probe.returned(back);
    probe.submitted(5, back + Duration::from_secs(1));
    probe.returned(back + Duration::from_secs(2));
    assert_eq!(probe.deadline(true), Some(back + Duration::from_secs(10)));
}

#[test]
fn a_takeover_restarts_only_the_queue_timer() {
    use super::{Instant, Probe, ProbeReason, PROBE_WAIT};
    let now = Instant::now();
    let mut probe = Probe::new(5, None, now);
    let renewed = now + 2 * PROBE_WAIT;
    assert!(!ProbeReason::Renewal.needs_ping(Some(&mut probe), renewed));
    assert_eq!(probe.deadline(false), Some(renewed + PROBE_WAIT));
    probe.submitted(5, renewed);
    assert!(!ProbeReason::Renewal.needs_ping(Some(&mut probe), renewed + PROBE_WAIT / 2));
    assert_eq!(probe.deadline(false), Some(renewed + PROBE_WAIT));
}

#[test]
fn an_issued_broker_check_pauses_only_a_queued_probe() {
    use super::{Check, Instant, Probe, PROBE_WAIT};
    let now = Instant::now();
    let mut probe = Probe::new(5, None, now);
    let mut check = Check::new(now);
    assert_eq!(
        probe.deadline(super::broker_blocks(false, Some(check))),
        Some(now + PROBE_WAIT)
    );
    check.issued = true;
    assert_eq!(
        probe.deadline(super::broker_blocks(false, Some(check))),
        None
    );
    probe.submitted(5, now);
    assert_eq!(
        probe.deadline(super::broker_blocks(false, Some(check))),
        Some(now + PROBE_WAIT)
    );
}

#[test]
fn foreground_returns_every_six_seconds_still_expire_a_forgotten_session_at_ten() {
    use super::{Duration, Instant, Probe, ProbeReason};
    let start = Instant::now();
    let mut pending: Option<Probe> = None;
    for seconds in (0..=30).step_by(6) {
        let now = start + Duration::from_secs(seconds);
        if pending
            .as_ref()
            .and_then(|p| p.deadline(false))
            .is_some_and(|due| due <= now)
        {
            break;
        }
        if ProbeReason::Foreground.needs_ping(pending.as_mut(), now) {
            let mut probe = Probe::new(5, Some(91), now);
            probe.submitted(5, now);
            pending = Some(probe);
        }
    }
    assert_eq!(
        pending.unwrap().deadline(false),
        Some(start + Duration::from_secs(10))
    );
}

#[test]
fn a_return_keeps_a_queued_foreground_ping_until_it_can_go() {
    use super::{Incoming, Instant, Probe, ProbeReason, PROBE_WAIT};
    let start = Instant::now();
    let mut probe = Probe::new(5, Some(91), start);
    let returned = start + 3 * PROBE_WAIT;
    assert_eq!(probe.deadline(true), None);
    assert!(!ProbeReason::Foreground.needs_ping(Some(&mut probe), returned));
    assert_eq!(probe.deadline(false), Some(returned + PROBE_WAIT));
    probe.submitted(5, returned);
    assert_eq!(probe.deadline(false), Some(returned + PROBE_WAIT));
    let reply = Incoming::Line(r#"{"id":91,"result":null}"#.into());
    assert!(probe.answered(&[reply], returned + PROBE_WAIT / 2));
}

mod life {
    use super::super::{
        pending_probe, submit, Authority, Duration, FrameHeader, FrameKind, HashMap, Held, Id,
        Instant, Outgoing,
    };

    use crate::relay::session::Session;
    const SECOND: Duration = Duration::from_secs(1);

    fn pair(now: Instant) -> (Held, Session, Vec<u8>) {
        let (client, host) = crate::relay::tests::session_keys();
        let mut held = Held {
            peer: client.ends().host,
            session: Session::new(client, now).into(),
            lines: std::sync::mpsc::channel().0,
            why: Default::default(),
            probed: None,
            next_probe: 91,
            last_data: now,
            screen: None,
        };
        let mut host = Session::new(host, now);
        let hello = send(
            match &mut held.session {
                super::super::Owner::Relay(s) => s,
                _ => unreachable!(),
            },
            r#"{"method":"hello","params":{"can":["frameRepair"]}}"#,
            now,
        );
        let (header, body) = FrameHeader::parse(&hello).unwrap();
        assert!(host.receive(&header, body, now).delivered());
        let greeting = send(
            &mut host,
            r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#,
            now,
        );
        let (header, _) = FrameHeader::parse(&greeting).unwrap();
        host.published(&header, &greeting, now);
        receive(&mut held, &greeting, now);
        (held, host, greeting)
    }

    fn send(sender: &mut Session, line: &str, now: Instant) -> Vec<u8> {
        let mut frames = sender.send(&Outgoing::Message(line.into()), now).unwrap();
        assert_eq!(frames.len(), 1);
        frames.pop().unwrap()
    }

    fn receive(held: &mut Held, frame: &[u8], now: Instant) -> bool {
        let (header, body) = FrameHeader::parse(frame).unwrap();
        let received = held
            .session
            .receive(super::super::Path::Relay, &header, body, now)
            .unwrap();
        assert!(received.end.is_none());
        held.answered(&received, now)
    }

    fn submit_ping(held: &mut Held, now: Instant) {
        let frames = held.queue_probe(false, now).unwrap();
        let (header, _) = FrameHeader::parse(frames.last().unwrap()).unwrap();
        held.probed.as_mut().unwrap().submitted(header.counter, now);
    }

    #[test]
    fn late_copies_and_held_output_move_neither_clock_after_detach() {
        let start = Instant::now();
        let (mut held, mut host, greeting) = pair(start);
        let missing = send(&mut host, "first", start);
        let early = send(&mut host, "second", start);
        drop(host);

        let quiet = 900 * SECOND;
        receive(&mut held, &greeting, start + quiet - SECOND);
        assert_eq!(held.quiet_probe(quiet), Some(start + quiet));

        let sent = start + quiet;
        let due = sent + 10 * SECOND;
        submit_ping(&mut held, sent);
        for frame in [&greeting, &early, &early] {
            assert!(!receive(&mut held, frame, due - SECOND));
            assert_eq!(held.last_data, start);
            assert_eq!(held.probed.as_ref().unwrap().deadline(false), Some(due));
        }
        let filled = due - SECOND / 2;
        assert!(receive(&mut held, &missing, filled));
        assert_eq!(held.quiet_probe(quiet), Some(filled + quiet));
        receive(&mut held, &early, due);
        assert_eq!(held.quiet_probe(quiet), Some(filled + quiet));
    }

    #[test]
    fn fresh_repair_controls_cannot_answer_a_probe() {
        let start = Instant::now();
        let (mut held, mut host, _) = pair(start);
        let check = host.poll(start + SECOND).unwrap().pop().unwrap();
        let (header, body) = FrameHeader::parse(&check).unwrap();
        let due = start + 10 * SECOND;
        submit_ping(&mut held, start);
        let received = held
            .session
            .receive(super::super::Path::Relay, &header, body, due - SECOND)
            .unwrap();
        assert!(received.fresh);
        assert!(!held.answered(&received, due - SECOND));
        assert_eq!(held.last_data, start);
        assert!(held.probe_expired(false, due));
    }

    #[test]
    fn a_stuck_ping_expires_in_the_queue_even_with_incoming_output() {
        let start = Instant::now();
        let (mut held, mut host, _) = pair(start);
        let _waiting = held.queue_probe(false, start).unwrap();
        let due = start + 10 * SECOND;
        let output = send(&mut host, "output", due - SECOND);
        assert!(!receive(&mut held, &output, due - SECOND));
        assert!(!held.probe_expired(false, due - SECOND));
        assert!(held.probe_expired(false, due));
    }

    #[test]
    fn a_ping_refused_before_the_writer_stays_queued() {
        let start = Instant::now();
        let (mut held, _, _) = pair(start);
        let peer = held.peer;
        let frame = held.queue_probe(false, start).unwrap().pop().unwrap();
        let (header, _) = FrameHeader::parse(&frame).unwrap();
        let id = header.session;
        let mut sessions = HashMap::from([(id, held)]);
        let probe = pending_probe(&mut sessions, peer, header);
        let result: Option<()> = submit(&Authority::default(), Some(peer), frame, probe, |_| {
            panic!("no access")
        });
        assert!(result.is_none());
        assert!(sessions[&id].probed.as_ref().unwrap().queued.is_some());
    }

    fn submitted(sessions: &mut HashMap<Id, Held>, to: Id, header: FrameHeader, now: Instant) {
        if let Some((probe, counter)) = pending_probe(sessions, to, header) {
            probe.submitted(counter, now);
        }
    }

    #[test]
    fn unrelated_publications_cannot_start_or_extend_a_probe() {
        let start = Instant::now();
        let (mut held, _, _) = pair(start);
        let session = held.session.session().id();
        let peer = held.peer;
        let other = Id::from([9; 16]);
        let due = start + 10 * SECOND;
        let waiting = held.queue_probe(true, start).unwrap();
        let (ping, _) = FrameHeader::parse(waiting.last().unwrap()).unwrap();
        let n = ping.counter;
        let mut sessions = HashMap::from([(session, held)]);
        let deadline = |sessions: &HashMap<Id, Held>| {
            sessions[&session].probed.as_ref().unwrap().deadline(false)
        };
        for (to, id, kind, counter) in [
            (peer, other, FrameKind::Data, n),
            (other, session, FrameKind::Data, n),
            (peer, session, FrameKind::Close, n),
            (peer, session, FrameKind::Data, n + 1),
            (peer, session, FrameKind::Data, (1 << 63) | n),
        ] {
            submitted(
                &mut sessions,
                to,
                FrameHeader {
                    session: id,
                    kind,
                    counter,
                },
                start + SECOND,
            );
            assert_eq!(deadline(&sessions), Some(due));
        }
        let handoff = due - SECOND;
        submitted(&mut sessions, peer, ping, handoff);
        submitted(&mut sessions, peer, ping, due);
        assert_eq!(deadline(&sessions), Some(handoff + 10 * SECOND));
    }
}

#[test]
fn renewal_needs_two_same_peer_timeouts_and_backs_off_until_success() {
    use super::{Duration, Id, Instant, Recovery};
    let mut now = Instant::now();
    let mut recovery = Recovery::default();
    let a = Id::from([1; 16]);
    let b = Id::from([2; 16]);
    assert!(!recovery.due(a, now, now));
    assert!(!recovery.due(b, now, now));
    assert!(recovery.due(a, now, now));
    for seconds in [30, 60, 120, 240, 480, 600, 600] {
        recovery.connected();
        now += Duration::from_secs(seconds - 1);
        assert!(!recovery.due(a, now, now));
        assert!(!recovery.due(a, now, now));
        now += Duration::from_secs(1);
        assert!(recovery.due(a, now, now));
    }
    recovery.success(a);
    assert!(!recovery.due(a, now, now));
    assert!(recovery.due(a, now, now));
    assert_eq!(recovery.next, Some(now + Duration::from_secs(30)));
}

#[test]
fn a_phone_allows_one_second_of_silence_after_the_check_leaves() {
    use super::{Check, Duration, Instant};
    let now = Instant::now();
    let mut check = Check::new(now);
    check.quick = true;
    check.sent = Some(now);
    assert_eq!(check.deadline(now), now + Duration::from_secs(1));
    assert_eq!(
        check.deadline(now + Duration::from_millis(900)),
        now + Duration::from_millis(1900)
    );
}

#[test]
fn stale_failures_expire_and_a_neighbor_cannot_reset_backoff() {
    use super::{Duration, Id, Instant, Recovery};
    let mut recovery = Recovery::default();
    let a = Id::from([1; 16]);
    let now = Instant::now();
    assert!(!recovery.due(a, now, now));
    let later = now + Duration::from_secs(3600);
    assert!(!recovery.due(a, later, later));
    assert!(recovery.due(a, later, later));
    recovery.connected();
    recovery.success(Id::from([2; 16]));
    assert!(!recovery.due(a, later, later));
    assert!(!recovery.due(a, later, later));
}
