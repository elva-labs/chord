use std::time::{Duration, Instant};

use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::relay::{accept, open, ProtocolRange, SessionEnds, SessionKeys};
use crate::account_crypto::wire::{
    write_record, CloseReason, FrameHeader, FrameKind, Id, Purpose, RecordType, FRAME_HEADER_BYTES,
    MAX_FRAME_BYTES, MAX_FRAME_RECORDS_BYTES, MAX_RECORD_BYTES,
};

use super::batch::{Batcher, BATCH_WINDOW};
use super::connect::{connection_number, Backoff, TokenLife};
use super::mqtt::Waiting;
use super::order::{Gap, Reorder, HOLD_FRAMES, HOLD_TIME};
use super::pace::{Pacer, Side, Turns, BEHIND_BYTES, BEHIND_FRAMES};
use super::records::UNIT_BYTES;
use super::records::{
    data_plaintext, units, Incoming, Outgoing, Packer, Unpacker, FRAME_RECORDS_CAPACITY,
};
use super::session::{
    handshake_frame, refusal_frame, End, Opening, Received, SeenOpens, Session, SESSION_LIFETIME,
};

const MS: Duration = Duration::from_millis(1);

fn id(byte: u8) -> Id {
    Id::from([byte; 16])
}

/// Bytes that zstd cannot shrink, from a fixed xorshift.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

fn line(text: &str) -> Outgoing {
    Outgoing::Message(text.into())
}

fn event(text: &str) -> Outgoing {
    Outgoing::Event(text.into())
}

/// Reads frames' records in order, as a receiver does.
fn unpack(frames: &[Vec<u8>]) -> Result<Vec<Incoming>, CloseReason> {
    let mut unpacker = Unpacker::default();
    let mut incoming = Vec::new();
    for records in frames {
        incoming.extend(unpacker.read(&data_plaintext(records))?);
    }
    Ok(incoming)
}

fn incoming(record: &Outgoing) -> Incoming {
    match record {
        Outgoing::Message(text) | Outgoing::Event(text) => Incoming::Line(text.clone()),
        Outgoing::Terminal {
            terminal,
            offset,
            bytes,
        } => Incoming::Terminal {
            terminal: terminal.clone(),
            offset: *offset,
            bytes: bytes.clone(),
        },
    }
}

// Records.

#[test]
fn records_are_written_as_the_design_lays_them_out() {
    assert_eq!(
        line(r#"{"id":1}"#).encode(),
        [&[1u8, 0, 0, 0, 8][..], br#"{"id":1}"#].concat()
    );
    assert_eq!(
        Outgoing::Terminal {
            terminal: "t1".into(),
            offset: 0x0102,
            bytes: b"hi".to_vec(),
        }
        .encode(),
        [
            &[2u8, 0, 0, 0, 16][..],
            &[0, 0, 0, 2],
            b"t1",
            &[0, 0, 0, 0, 0, 0, 1, 2],
            b"hi",
        ]
        .concat()
    );
    assert!(!line("{}").streamed());
    assert!(event("{}").streamed());
}

#[test]
fn small_records_share_a_frame_and_one_that_does_not_fit_starts_the_next() {
    let mut packer = Packer::default();
    let small = line("{}").encode();
    let big = Outgoing::Terminal {
        terminal: "t".into(),
        offset: 0,
        bytes: noise(FRAME_RECORDS_CAPACITY - 28),
    };
    packer.push(&small);
    packer.push(&small);
    packer.push(&big.encode());
    assert_eq!(big.encode().len(), FRAME_RECORDS_CAPACITY - 10);
    let frames = packer.take_all();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0], [small.clone(), small].concat());
    assert_eq!(frames[1], big.encode());
}

#[test]
fn a_record_too_large_for_a_frame_goes_in_parts_and_joins_again() {
    let first = line(r#"{"event":"before"}"#);
    let large = Outgoing::Terminal {
        terminal: "t".into(),
        offset: 9,
        bytes: noise(3 * FRAME_RECORDS_CAPACITY + 1234),
    };
    let after = line(r#"{"event":"after"}"#);
    let mut packer = Packer::default();
    for record in [&first, &large, &after] {
        packer.push(&record.encode());
    }
    let frames = packer.take_all();
    assert_eq!(frames.len(), 4);
    for records in &frames {
        assert!(records.len() <= FRAME_RECORDS_CAPACITY);
        let sealed = FRAME_HEADER_BYTES + data_plaintext(records).len() + 16;
        assert!(sealed <= MAX_FRAME_BYTES);
    }
    // The first part starts after the record before it, in the same frame,
    // and every part but the last fills its frame.
    assert_eq!(frames[0][0], 1);
    assert_eq!(frames[0].len(), FRAME_RECORDS_CAPACITY);
    let parts: Vec<_> = frames
        .iter()
        .flat_map(|records| crate::account_crypto::wire::read_records(records))
        .map(|record| record.unwrap().kind)
        .collect();
    assert_eq!(
        parts,
        [
            RecordType::Line,
            RecordType::Part,
            RecordType::Part,
            RecordType::Part,
            RecordType::LastPart,
            RecordType::Line,
        ]
    );
    assert_eq!(
        unpack(&frames).unwrap(),
        [incoming(&first), incoming(&large), incoming(&after)]
    );
}

#[test]
fn compression_is_used_only_when_it_saves_a_unit() {
    assert_eq!(units(1), 1);
    assert_eq!(units(5120 - FRAME_HEADER_BYTES - 16), 1);
    assert_eq!(units(5120 - FRAME_HEADER_BYTES - 16 + 1), 2);

    // Small, or large but incompressible: plain.
    let small = line(r#"{"id":1,"method":"ping"}"#).encode();
    assert_eq!(data_plaintext(&small), [&[0u8][..], &small].concat());
    let one_unit = event(&"x".repeat(4000)).encode();
    assert_eq!(data_plaintext(&one_unit)[0], 0, "one unit cannot be fewer");
    let noisy = noise(20_000);
    assert_eq!(data_plaintext(&noisy)[0], 0);

    // Large and compressible: zstd, and it reads back.
    let output = Outgoing::Terminal {
        terminal: "t".into(),
        offset: 0,
        bytes: b"y\n".repeat(20_000),
    };
    let plaintext = data_plaintext(&output.encode());
    assert_eq!(plaintext[0], 1);
    assert!(units(plaintext.len()) < units(1 + output.encode().len()));
    assert_eq!(
        Unpacker::default().read(&plaintext).unwrap(),
        [incoming(&output)]
    );
}

#[test]
fn a_receiver_closes_on_records_that_do_not_read() {
    let read = |plaintext: &[u8]| Unpacker::default().read(plaintext);
    let good = line("{}").encode();
    assert_eq!(read(&[]), Err(CloseReason::Unreadable));
    assert_eq!(
        read(&[&[2u8][..], &good].concat()),
        Err(CloseReason::Unreadable),
        "an unknown compression byte"
    );
    assert_eq!(
        read(&[1u8, 0x28, 0xb5, 0x2f, 0xfd, 0xff]),
        Err(CloseReason::Unreadable),
        "a zstd frame that does not decode"
    );
    assert_eq!(
        read(&[&[0u8][..], &good[..good.len() - 1]].concat()),
        Err(CloseReason::Unreadable),
        "a record running past the end"
    );
    let mut part_then_line = vec![0u8];
    write_record(&mut part_then_line, RecordType::Part, b"abc");
    part_then_line.extend_from_slice(&good);
    assert_eq!(read(&part_then_line), Err(CloseReason::Unreadable));
    let mut lone_last = vec![0u8];
    write_record(&mut lone_last, RecordType::LastPart, b"abc");
    assert_eq!(read(&lone_last), Err(CloseReason::Unreadable));
    let mut not_utf8 = vec![0u8];
    write_record(&mut not_utf8, RecordType::Line, &[0xff, 0xfe]);
    assert_eq!(read(&not_utf8), Err(CloseReason::Unreadable));

    // A type it does not know is skipped.
    let mut unknown = vec![0u8];
    write_record(&mut unknown, RecordType::Unknown(42), b"later");
    unknown.extend_from_slice(&good);
    assert_eq!(read(&unknown), Ok(vec![Incoming::Line("{}".into())]));
}

#[test]
fn a_receiver_refuses_records_larger_than_the_limits() {
    // Records that decompress past a frame's 1 MiB.
    let zeros = vec![0u8; MAX_FRAME_RECORDS_BYTES + 1];
    let compressed = zstd::bulk::compress(&zeros, 3).unwrap();
    assert_eq!(
        Unpacker::default().read(&[&[1u8][..], &compressed].concat()),
        Err(CloseReason::TooLarge)
    );
    // Parts that join past 16 MiB.
    let mut unpacker = Unpacker::default();
    let part = vec![b'a'; MAX_FRAME_RECORDS_BYTES - 8];
    let mut result = Ok(Vec::new());
    for _ in 0..=MAX_RECORD_BYTES / part.len() {
        let mut plaintext = vec![0u8];
        write_record(&mut plaintext, RecordType::Part, &part);
        result = unpacker.read(&plaintext);
        if result.is_err() {
            break;
        }
    }
    assert_eq!(result, Err(CloseReason::TooLarge));
}

/// Records compressed as a stream of unknown size, at `level`, with the
/// window `window_log` when one is given; and the window the frame says.
fn streamed_zstd(records: &[u8], level: i32, window_log: Option<u32>) -> (Vec<u8>, u32) {
    use std::io::Write;
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), level).unwrap();
    if let Some(window_log) = window_log {
        encoder.window_log(window_log).unwrap();
    }
    encoder.write_all(records).unwrap();
    let compressed = encoder.finish().unwrap();
    // The frame header's descriptor, then the window descriptor, since a
    // stream of unknown size is not one segment.
    assert_eq!(compressed[4] & 0x20, 0, "not a single segment");
    let window = 10 + u32::from(compressed[5] >> 3);
    (compressed, window)
}

#[test]
fn a_receiver_refuses_a_zstd_window_larger_than_level_3_uses() {
    // Level 3 on input of unknown size uses a 2 MiB window, and reads.
    let large = line(&"x".repeat(MAX_FRAME_RECORDS_BYTES - 64));
    let (compressed, window) = streamed_zstd(&large.encode(), 3, None);
    assert_eq!(window, 21);
    assert_eq!(
        Unpacker::default().read(&[&[1u8][..], &compressed].concat()),
        Ok(vec![incoming(&large)])
    );

    // A frame of a few bytes declaring a 128 MiB window would have the
    // decoder allocate it; it is refused before.
    let small = line("{}").encode();
    let (compressed, window) = streamed_zstd(&small, 3, Some(27));
    assert_eq!(window, 27);
    assert_eq!(zstd::stream::decode_all(&compressed[..]).unwrap(), small);
    assert_eq!(
        Unpacker::default().read(&[&[1u8][..], &compressed].concat()),
        Err(CloseReason::Unreadable)
    );
}

// Batching, on a clock the test drives.

#[test]
fn a_request_and_the_first_output_after_a_quiet_spell_go_at_once() {
    let t0 = Instant::now();
    let mut batcher = Batcher::default();
    assert_eq!(batcher.push(&line("a"), t0).len(), 1);
    assert_eq!(batcher.deadline(), None);
    // Output 150 ms after the last frame: at once.
    assert_eq!(batcher.push(&event("b"), t0 + 150 * MS).len(), 1);
    // A keystroke right after: at once, whatever went before.
    assert_eq!(batcher.push(&line("c"), t0 + 151 * MS).len(), 1);
}

#[test]
fn streamed_records_wait_for_the_window_and_go_together() {
    let t0 = Instant::now();
    let mut batcher = Batcher::default();
    let first = event(r#"{"event":"delta","n":0}"#);
    assert_eq!(batcher.push(&first, t0).len(), 1);
    let deltas: Vec<_> = (1..=5)
        .map(|n| event(&format!(r#"{{"event":"delta","n":{n}}}"#)))
        .collect();
    for (i, delta) in deltas.iter().enumerate() {
        let at = t0 + (10 * (i as u32 + 1)) * MS;
        assert!(batcher.push(delta, at).is_empty(), "delta {i} waits");
    }
    assert_eq!(batcher.deadline(), Some(t0 + BATCH_WINDOW));
    assert!(batcher.poll(t0 + BATCH_WINDOW - MS).is_empty());
    let frames = batcher.poll(t0 + BATCH_WINDOW);
    assert_eq!(frames.len(), 1);
    assert_eq!(
        unpack(&frames).unwrap(),
        deltas.iter().map(incoming).collect::<Vec<_>>()
    );
    assert_eq!(batcher.deadline(), None);
}

#[test]
fn a_request_takes_the_waiting_output_with_it_in_order() {
    let t0 = Instant::now();
    let mut batcher = Batcher::default();
    batcher.push(&event("0"), t0);
    assert!(batcher.push(&event("1"), t0 + 20 * MS).is_empty());
    let frames = batcher.push(&line("answer"), t0 + 30 * MS);
    assert_eq!(frames.len(), 1);
    assert_eq!(
        unpack(&frames).unwrap(),
        [incoming(&event("1")), incoming(&line("answer"))]
    );
}

#[test]
fn streamed_records_that_fill_a_frame_go_without_waiting() {
    let t0 = Instant::now();
    let mut batcher = Batcher::default();
    batcher.push(&event("start"), t0);
    let chunk = |n: u8| Outgoing::Terminal {
        terminal: "t".into(),
        offset: 0,
        bytes: vec![n; FRAME_RECORDS_CAPACITY / 2],
    };
    assert!(batcher.push(&chunk(1), t0 + MS).is_empty());
    let frames = batcher.push(&chunk(2), t0 + 2 * MS);
    assert_eq!(frames.len(), 1, "the full frame goes, the rest waits");
    assert_eq!(unpack(&frames).unwrap(), [incoming(&chunk(1))]);
    assert_eq!(batcher.flush(t0 + 3 * MS).len(), 1);
}

// Pace.

#[test]
fn a_connection_keeps_under_80_publishes_a_second() {
    let t0 = Instant::now();
    let mut pacer = Pacer::default();
    for i in 0..80 {
        let at = t0 + i * MS;
        assert_eq!(pacer.ready_at(at, 100), None, "publish {i}");
        pacer.sent(at, 100);
    }
    let at = t0 + 80 * MS;
    assert_eq!(pacer.ready_at(at, 100), Some(t0 + Duration::from_secs(1)));
    assert_eq!(pacer.ready_at(t0 + Duration::from_secs(1), 100), None);
}

#[test]
fn a_connection_keeps_under_409600_bytes_a_second() {
    let t0 = Instant::now();
    let mut pacer = Pacer::default();
    let frame = MAX_FRAME_BYTES;
    for i in 0..3u32 {
        let at = t0 + i * 10 * MS;
        assert_eq!(pacer.ready_at(at, frame), None);
        pacer.sent(at, frame);
    }
    // A fourth full frame would pass 409,600 bytes until the first one is
    // a second old; a small one still fits.
    let at = t0 + 30 * MS;
    assert_eq!(pacer.ready_at(at, frame), Some(t0 + Duration::from_secs(1)));
    assert_eq!(pacer.ready_at(at, 1000), None);
}

#[test]
fn a_publish_held_back_is_due_at_once_when_its_time_has_passed() {
    let t0 = Instant::now();
    let mut pacer = Pacer::default();
    let frame = MAX_FRAME_BYTES;
    for i in 0..3u32 {
        pacer.sent(t0 + i * MS, frame);
    }
    let second = t0 + Duration::from_secs(1);
    assert_eq!(pacer.due(t0 + 10 * MS, frame), second);
    // Asked after the time it was held back to, it is due then and there,
    // not never.
    let later = second + 5 * MS;
    assert_eq!(pacer.due(later, frame), later);
}

/// Publishes from two sides on one [`Turns`] for `seconds`, each side's
/// frames of `client` and `host` bytes always waiting, and hands back what
/// went: when, how large and whose.
fn both_sides_publish(client: usize, host: usize, seconds: u32) -> Vec<(Instant, usize, Side)> {
    let t0 = Instant::now();
    let mut turns = Turns::default();
    let mut went = Vec::new();
    let mut now = t0;
    while now < t0 + Duration::from_secs(u64::from(seconds)) {
        while let Some(side) = turns.take(now, Some(client), Some(host)) {
            let bytes = match side {
                Side::Client => client,
                Side::Host => host,
            };
            went.push((now, bytes, side));
        }
        now = turns
            .due(now, Some(client), Some(host))
            .expect("both have a frame waiting");
    }
    went
}

/// Asserts that no second of `went` holds more than a connection's pace.
fn within_the_pace(went: &[(Instant, usize, Side)]) {
    for (last, &(at, ..)) in went.iter().enumerate() {
        let second: Vec<_> = went[..=last]
            .iter()
            .filter(|(then, ..)| at.duration_since(*then) < Duration::from_secs(1))
            .collect();
        let bytes: usize = second.iter().map(|(_, bytes, _)| bytes).sum();
        assert!(second.len() <= 80, "{} publishes in a second", second.len());
        assert!(bytes <= 409_600, "{bytes} bytes in a second");
    }
}

#[test]
fn a_client_and_a_host_on_one_connection_keep_to_its_pace_together() {
    let went = both_sides_publish(MAX_FRAME_BYTES, MAX_FRAME_BYTES, 5);
    within_the_pace(&went);
    let bytes: usize = went.iter().map(|(_, bytes, _)| bytes).sum();
    assert!(
        bytes > 4 * 409_600 - MAX_FRAME_BYTES,
        "only {bytes} bytes went"
    );
}

#[test]
fn neither_side_on_one_connection_is_starved_by_the_other() {
    // The host's frames are full and the client's small: they still take
    // turns, a frame each.
    let went = both_sides_publish(200, MAX_FRAME_BYTES, 5);
    within_the_pace(&went);
    let host = went.iter().filter(|(.., side)| *side == Side::Host).count();
    let client = went.len() - host;
    assert!(host >= 10, "only {host} of the host's frames went");
    assert!(client.abs_diff(host) <= 1, "client {client}, host {host}");
    for pair in went.windows(2) {
        assert_ne!(pair[0].2, pair[1].2, "a side went twice running");
    }
}

#[test]
fn one_side_alone_has_the_whole_pace() {
    let t0 = Instant::now();
    let mut turns = Turns::default();
    for i in 0..80 {
        assert_eq!(turns.take(t0, None, Some(100)), Some(Side::Host), "{i}");
    }
    assert_eq!(turns.take(t0, Some(100), Some(100)), None);
    assert_eq!(
        turns.due(t0, Some(100), None),
        Some(t0 + Duration::from_secs(1))
    );
}

#[test]
fn a_publish_that_went_at_once_counts_against_both_sides() {
    let t0 = Instant::now();
    let mut turns = Turns::default();
    for _ in 0..3 {
        turns.sent(t0, MAX_FRAME_BYTES);
    }
    assert_eq!(turns.take(t0, Some(MAX_FRAME_BYTES), None), None);
    assert_eq!(turns.take(t0, None, Some(MAX_FRAME_BYTES)), None);
    assert_eq!(turns.take(t0, Some(1000), None), Some(Side::Client));
}

// Ordering, loss and duplicates.

#[test]
fn frames_are_delivered_in_counter_order() {
    let t0 = Instant::now();
    let mut reorder = Reorder::default();
    assert_eq!(reorder.receive(1, 'a', t0), Ok(vec!['a']));
    assert_eq!(reorder.receive(3, 'c', t0), Ok(vec![]));
    assert_eq!(reorder.receive(4, 'd', t0), Ok(vec![]));
    assert_eq!(reorder.deadline(), Some(t0 + HOLD_TIME));
    assert_eq!(reorder.receive(2, 'b', t0 + MS), Ok(vec!['b', 'c', 'd']));
    assert_eq!(reorder.deadline(), None);
    assert_eq!(reorder.next(), 5);
}

#[test]
fn duplicates_and_replays_are_dropped() {
    let t0 = Instant::now();
    let mut reorder = Reorder::default();
    assert_eq!(reorder.receive(1, 1, t0), Ok(vec![1]));
    assert_eq!(reorder.receive(1, 1, t0), Ok(vec![]), "delivered");
    assert_eq!(reorder.receive(0, 0, t0), Ok(vec![]), "before the first");
    assert_eq!(reorder.receive(3, 3, t0), Ok(vec![]));
    assert_eq!(reorder.receive(3, 30, t0), Ok(vec![]), "held");
    assert_eq!(reorder.receive(2, 2, t0), Ok(vec![2, 3]));
}

#[test]
fn a_gap_that_does_not_fill_in_two_seconds_ends_the_session() {
    let t0 = Instant::now();
    let mut reorder = Reorder::default();
    assert_eq!(reorder.receive(2, (), t0), Ok(vec![]));
    assert_eq!(reorder.check(t0 + HOLD_TIME - MS), Ok(()));
    assert_eq!(reorder.check(t0 + HOLD_TIME), Err(Gap));
    // A frame that arrives later keeps no gap open longer: the oldest one
    // held counts.
    assert_eq!(reorder.receive(3, (), t0 + HOLD_TIME), Err(Gap));
}

#[test]
fn closing_part_of_a_gap_buys_time_only_while_the_stream_advances() {
    let now = Instant::now();
    let mut order = Reorder::default();
    order.receive(6, (), now).unwrap();
    order.receive(1, (), now + 1500 * MS).unwrap();
    assert_eq!(order.deadline(), Some(now + 3500 * MS));
    order.receive(1, (), now + 2400 * MS).unwrap();
    order.receive(5, (), now + 2600 * MS).unwrap();
    assert_eq!(order.deadline(), Some(now + 3500 * MS));
    order.receive(2, (), now + 3000 * MS).unwrap();
    assert_eq!(order.check(now + 4000 * MS), Err(Gap));
}

#[test]
fn more_than_256_frames_behind_a_gap_end_the_session() {
    let t0 = Instant::now();
    let mut reorder = Reorder::default();
    for counter in 2..2 + HOLD_FRAMES as u64 {
        assert_eq!(reorder.receive(counter, (), t0), Ok(vec![]));
    }
    assert_eq!(reorder.receive(2 + HOLD_FRAMES as u64, (), t0), Err(Gap));
}

#[test]
fn the_gap_is_timed_from_the_oldest_frame_still_held() {
    let t0 = Instant::now();
    let mut reorder = Reorder::default();
    reorder.receive(2, 2, t0).unwrap();
    reorder.receive(4, 4, t0 + HOLD_TIME / 2).unwrap();
    assert_eq!(reorder.receive(1, 1, t0 + HOLD_TIME / 2), Ok(vec![1, 2]));
    // 4 still waits for 3, since it arrived.
    assert_eq!(reorder.deadline(), Some(t0 + HOLD_TIME / 2 + HOLD_TIME));
    assert_eq!(reorder.check(t0 + HOLD_TIME), Ok(()));
}

// Sessions.

fn ends() -> SessionEnds {
    SessionEnds {
        account: id(0xa0),
        client: id(0xc1),
        host: id(0x40),
        session: id(0x5e),
    }
}

const RANGE: ProtocolRange = ProtocolRange {
    oldest: 1,
    newest: 1,
};

struct Pair {
    client: Session,
    host: Session,
    t0: Instant,
}

pub(super) fn session_keys() -> (SessionKeys, SessionKeys) {
    let (client, host) = (DeviceKeys::generate(), DeviceKeys::generate());
    let (pending, body) = open(
        &client,
        &ends(),
        &host.dxk_public(),
        1_800_000_000,
        Purpose::Session,
        RANGE,
    )
    .unwrap();
    let (host_keys, _, answer) = accept(
        &host,
        &ends(),
        &client.dsk_public(),
        &body,
        1_800_000_000,
        RANGE,
        "1.0.0",
    )
    .unwrap();
    let (client_keys, _) = pending.finish(&host.dsk_public(), &answer).unwrap();
    (client_keys, host_keys)
}

fn pair() -> Pair {
    let t0 = Instant::now();
    let (client, host) = session_keys();
    Pair {
        client: Session::new(client, t0),
        host: Session::new(host, t0),
        t0,
    }
}

fn deliver(to: &mut Session, frames: &[Vec<u8>], now: Instant) -> Result<Vec<Incoming>, End> {
    let mut incoming = Vec::new();
    for frame in frames {
        let (header, body) = FrameHeader::parse(frame).unwrap();
        let received = to.receive(&header, body, now);
        incoming.extend(received.incoming);
        if let Some(end) = received.end {
            return Err(end);
        }
    }
    Ok(incoming)
}

#[test]
fn full_rate_replay_survives_short_and_long_subscription_losses() {
    for large in [false, true] {
        for loss_ms in [60, 150, 400, 700, 1000, 1500, 2500] {
            busy_takeover(true, large, loss_ms).unwrap();
        }
        for loss_ms in [60, 150, 400, 2500] {
            busy_takeover(false, large, loss_ms).unwrap();
        }
    }
}

#[test]
fn a_loss_of_about_a_second_needs_both_sides_to_repair() {
    for large in [false, true] {
        for loss_ms in [700, 1000, 1500] {
            assert_eq!(
                busy_takeover(false, large, loss_ms),
                Err(End::Close(CloseReason::Gap)),
                "loss {loss_ms}ms large {large}"
            );
        }
    }
}

/// The receiver misses `loss_ms` of a full-rate stream, and the sender
/// replays its window. Fails with the end the receiver came to.
fn busy_takeover(repair: bool, large: bool, loss_ms: u32) -> Result<(), End> {
    use super::resend::Sent;
    use std::collections::VecDeque;
    let Pair {
        mut client,
        mut host,
        t0,
    } = pair();
    let offer = if repair {
        r#"{"method":"hello","params":{"can":["frameRepair"]}}"#
    } else {
        r#"{"method":"hello"}"#
    };
    deliver(&mut host, &client.send(&line(offer), t0).unwrap(), t0).unwrap();
    let answer = line(r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#);
    deliver(&mut client, &host.send(&answer, t0).unwrap(), t0).unwrap();
    let mut pace = Pacer::default();
    let mut sent = Sent::default();
    let mut expected = Vec::new();
    let mut got = Vec::new();
    let phone = id(1);
    let tick = Duration::from_micros(12500);
    let start = t0 + MS * 4000;
    let back = start - MS * 50;
    let payload: String = noise(if large { 24500 } else { 0 })
        .into_iter()
        .map(|b| char::from(32 + b % 95))
        .collect();
    // The subscription returns before the announcement reaches the sender.
    // A later frame opens a gap while the sender still has a full window.
    for n in 0..320 {
        if large && n % 4 != 0 {
            continue;
        }
        let at = t0 + tick * n;
        let record = line(&format!("{n}{payload}"));
        let frames = host.send(&record, at).unwrap();
        assert_eq!(frames.len(), 1);
        let frame = &frames[0];
        if large {
            assert!((19500..=20480).contains(&frame.len()), "{}", frame.len());
        }
        assert_eq!(pace.ready_at(at, frame.len()), None);
        pace.sent(at, frame.len());
        sent.sent(at, phone, frame);
        host.published(&FrameHeader::parse(frame).unwrap().0, frame, at);
        expected.push(incoming(&record));
        if at < back - MS * loss_ms || at >= back {
            got.extend(deliver(&mut client, &frames, at).unwrap());
        }
    }
    let mut queue: VecDeque<_> = sent
        .again(start, Some(phone))
        .into_iter()
        .map(|(_, f)| f)
        .collect();
    let mut requests = 0;
    for n in 0..480 {
        let at = start + tick * n;
        let controls = client.poll(at)?;
        for control in controls {
            let (header, body) = FrameHeader::parse(&control).unwrap();
            if let Some(frame) = host.receive(&header, body, at).retry {
                requests += 1;
                queue.push_front(frame);
            }
        }
        while queue
            .front()
            .is_some_and(|frame| pace.ready_at(at, frame.len()).is_none())
        {
            let frame = queue.pop_front().unwrap();
            pace.sent(at, frame.len());
            got.extend(deliver(&mut client, &[frame], at)?);
            if loss_ms <= 400 && got.len() < expected.len() {
                assert!(
                    at < back + HOLD_TIME,
                    "short gaps must fit the legacy deadline"
                );
            }
        }
        if queue.is_empty() {
            break;
        }
    }
    assert!(queue.is_empty());
    assert_eq!(got.len(), expected.len());
    assert_eq!(got, expected);
    assert_eq!(requests > 0, repair);
    Ok(())
}

#[test]
fn a_session_carries_records_both_ways() {
    let mut p = pair();
    let request = line(r#"{"id":1,"method":"hello"}"#);
    let frames = p.client.send(&request, p.t0).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(
        deliver(&mut p.host, &frames, p.t0).unwrap(),
        [incoming(&request)]
    );
    let answer = line(r#"{"id":1,"result":{}}"#);
    let frames = p.host.send(&answer, p.t0).unwrap();
    assert_eq!(
        deliver(&mut p.client, &frames, p.t0).unwrap(),
        [incoming(&answer)]
    );
    // A record of several frames, compressed, arrives whole.
    let file = line(&format!(
        r#"{{"id":2,"result":"{}"}}"#,
        "abc ".repeat(200_000)
    ));
    let frames = p.host.send(&file, p.t0).unwrap();
    assert!(frames.len() > 1);
    assert!(frames.iter().all(|frame| frame.len() <= MAX_FRAME_BYTES));
    assert_eq!(
        deliver(&mut p.client, &frames, p.t0).unwrap(),
        [incoming(&file)]
    );
}

#[test]
fn a_host_sends_nothing_before_the_clients_first_frame() {
    let mut p = pair();
    let early = event(r#"{"event":"early"}"#);
    assert!(p.host.send(&early, p.t0).unwrap().is_empty());
    assert_eq!(p.host.deadline(), Some(p.t0 + SESSION_LIFETIME));
    let frames = p.client.send(&line("{}"), p.t0).unwrap();
    deliver(&mut p.host, &frames, p.t0).unwrap();
    let now = p.host.deadline().unwrap().max(p.t0);
    let frames = p.host.poll(now).unwrap();
    assert_eq!(
        deliver(&mut p.client, &frames, now).unwrap(),
        [incoming(&early)]
    );
}

#[test]
fn a_host_holds_back_a_burst_and_sends_it_once_it_hears_the_client() {
    let mut p = pair();
    let burst: Vec<_> = (0..BEHIND_FRAMES)
        .map(|n| line(&format!(r#"{{"id":{n}}}"#)))
        .collect();
    for record in &burst {
        assert_eq!(p.host.send(record, p.t0), Ok(vec![]));
    }
    let frames = p.client.send(&line("{}"), p.t0).unwrap();
    deliver(&mut p.host, &frames, p.t0).unwrap();
    let frames = p.host.poll(p.t0).unwrap();
    assert_eq!(frames.len(), BEHIND_FRAMES);
    assert_eq!(
        deliver(&mut p.client, &frames, p.t0).unwrap(),
        burst.iter().map(incoming).collect::<Vec<_>>()
    );
}

#[test]
fn a_host_ends_a_session_rather_than_hold_more_than_its_limit() {
    // One frame past the limit, while the client has not been heard.
    let mut p = pair();
    for n in 0..BEHIND_FRAMES {
        assert_eq!(p.host.send(&line(&n.to_string()), p.t0), Ok(vec![]));
    }
    assert_eq!(
        p.host.send(&line("one more"), p.t0),
        Err(End::Close(CloseReason::TooLarge))
    );

    // Bytes past the limit in a few frames.
    let mut p = pair();
    let chunk = 1 << 20;
    let output = |n: u64| Outgoing::Terminal {
        terminal: "t".into(),
        offset: n * chunk as u64,
        bytes: noise(chunk),
    };
    let fit = BEHIND_BYTES / chunk;
    for n in 0..fit {
        assert_eq!(p.host.send(&output(n as u64), p.t0), Ok(vec![]));
    }
    assert_eq!(
        p.host.send(&output(fit as u64), p.t0),
        Err(End::Close(CloseReason::TooLarge))
    );
}

#[test]
fn frame_reservations_enforce_both_queue_bounds() {
    // A burst of a reorder's worth of one-unit frames all waits.
    let waiting = Waiting::new(BEHIND_FRAMES, BEHIND_BYTES);
    let burst: Vec<_> = (0..HOLD_FRAMES)
        .map(|_| waiting.take(vec![0; UNIT_BYTES]).expect("a burst waits"))
        .collect();
    drop(burst);

    // A flood of the largest frames, none read, waits only up to the
    // bytes limit; further reservations are refused.
    let mut held = Vec::new();
    let mut refused = 0;
    for _ in 0..BEHIND_FRAMES {
        match waiting.take(vec![0; MAX_FRAME_BYTES]) {
            Some(frame) => held.push(frame),
            None => refused += 1,
        }
    }
    assert_eq!(held.len(), BEHIND_BYTES / MAX_FRAME_BYTES);
    assert_eq!(refused, BEHIND_FRAMES - held.len());

    // Once one is read, another may wait.
    held.pop();
    assert!(waiting.take(vec![0; MAX_FRAME_BYTES]).is_some());

    // The count of frames is a limit too.
    let waiting = Waiting::new(BEHIND_FRAMES, BEHIND_BYTES);
    let held: Vec<_> = (0..BEHIND_FRAMES)
        .map(|_| waiting.take(vec![0; 26]).expect("under the limit"))
        .collect();
    assert!(waiting.take(vec![0; 26]).is_none());
    drop(held);
    assert!(waiting.take(vec![0; 26]).is_some());
}

#[test]
fn a_session_reads_frames_out_of_order_twice_and_forged_as_one_stream() {
    let mut p = pair();
    let records: Vec<_> = (0..6).map(|n| line(&format!(r#"{{"id":{n}}}"#))).collect();
    let mut frames: Vec<_> = records
        .iter()
        .flat_map(|record| p.client.send(record, p.t0).unwrap())
        .collect();
    assert_eq!(frames.len(), 6);
    // A frame no key sealed, under a counter still to come: dropped, and
    // the real frame of that counter still counts.
    let forged = FrameHeader {
        kind: FrameKind::Data,
        session: ends().session,
        counter: 4,
    }
    .frame(&[0u8; 40])
    .unwrap();
    frames.swap(0, 3);
    frames.insert(1, frames[2].clone());
    frames.insert(2, forged);
    frames.push(frames[0].clone());
    assert_eq!(
        deliver(&mut p.host, &frames, p.t0).unwrap(),
        records.iter().map(incoming).collect::<Vec<_>>()
    );
}

#[test]
fn duplicates_and_held_output_after_detach_do_not_prove_life() {
    let Pair {
        mut host,
        mut client,
        t0,
    } = pair();
    let hello = client.send(&line("hello"), t0).unwrap();
    deliver(&mut host, &hello, t0).unwrap();
    let frames: Vec<_> = (0..3)
        .flat_map(|n| host.send(&line(&n.to_string()), t0).unwrap())
        .collect();
    drop(host);
    let mut receive = |n: usize| {
        let (header, body) = FrameHeader::parse(&frames[n]).unwrap();
        client.receive(&header, body, t0)
    };
    assert!(receive(0).delivered());
    for n in [0, 2, 2, 0] {
        let late = receive(n);
        assert!(late.opened);
        assert!(!late.delivered());
    }
    let filled = receive(1);
    assert!(filled.delivered());
    assert_eq!(filled.incoming.len(), 2);
    assert!(!receive(2).delivered());
}

#[test]
fn a_gap_can_fill_from_input_waiting_during_an_account_read() {
    let mut p = pair();
    let first = p.client.send(&line("first"), p.t0).unwrap();
    let next = p.client.send(&line("next"), p.t0).unwrap();
    assert!(deliver(&mut p.host, &next, p.t0).unwrap().is_empty());
    let after_read = p.t0 + 2 * HOLD_TIME;
    p.host.poll_through(after_read, p.t0).unwrap();
    assert_eq!(deliver(&mut p.host, &first, after_read).unwrap().len(), 2);
    p.host.poll(after_read).unwrap();
}

#[test]
fn a_lost_frame_ends_the_session_after_two_seconds() {
    let mut p = pair();
    let frames: Vec<_> = (0..3)
        .flat_map(|n| p.client.send(&line(&n.to_string()), p.t0).unwrap())
        .collect();
    assert_eq!(
        deliver(&mut p.host, &[frames[0].clone(), frames[2].clone()], p.t0).unwrap(),
        [Incoming::Line("0".into())]
    );
    assert_eq!(p.host.deadline(), Some(p.t0 + HOLD_TIME));
    assert_eq!(p.host.poll(p.t0 + HOLD_TIME - MS), Ok(vec![]));
    assert_eq!(
        p.host.poll(p.t0 + HOLD_TIME),
        Err(End::Close(CloseReason::Gap))
    );
}

#[test]
fn a_close_ends_the_session_after_what_came_before_it() {
    let mut p = pair();
    let mut frames = p.client.send(&line("last"), p.t0).unwrap();
    frames.push(p.client.close(CloseReason::Done));
    frames.reverse();
    let (header, body) = FrameHeader::parse(&frames[0]).unwrap();
    assert_eq!(
        p.host.receive(&header, body, p.t0),
        Received {
            opened: true,
            ..Received::default()
        }
    );
    let (header, body) = FrameHeader::parse(&frames[1]).unwrap();
    assert_eq!(
        p.host.receive(&header, body, p.t0),
        Received {
            opened: true,
            fresh: true,
            retry: None,
            incoming: vec![Incoming::Line("last".into())],
            end: Some(End::Closed(CloseReason::Done)),
        }
    );

    // A close in clear, once the keys exist, is dropped.
    let mut p = pair();
    let refusal = refusal_frame(ends().session, CloseReason::NotAllowed);
    assert_eq!(deliver(&mut p.host, &[refusal], p.t0), Ok(vec![]));
}

#[test]
fn a_session_ends_after_a_day() {
    let mut p = pair();
    assert_eq!(p.client.poll(p.t0 + SESSION_LIFETIME - MS), Ok(vec![]));
    assert_eq!(
        p.client.poll(p.t0 + SESSION_LIFETIME),
        Err(End::Close(CloseReason::Expired))
    );
    assert_eq!(
        p.client.send(&line("{}"), p.t0 + SESSION_LIFETIME),
        Err(End::Close(CloseReason::Expired))
    );
}

#[test]
fn a_record_over_16_mib_is_not_sent() {
    let mut p = pair();
    let huge = Outgoing::Terminal {
        terminal: "t".into(),
        offset: 0,
        bytes: vec![0; MAX_RECORD_BYTES],
    };
    assert_eq!(
        p.client.send(&huge, p.t0),
        Err(End::Close(CloseReason::TooLarge))
    );
}

#[test]
fn an_opening_waits_ten_seconds_for_the_accept() {
    let (client, host) = (DeviceKeys::generate(), DeviceKeys::generate());
    let t0 = Instant::now();
    let (pending, body) = open(
        &client,
        &ends(),
        &host.dxk_public(),
        1_800_000_000,
        Purpose::Session,
        RANGE,
    )
    .unwrap();
    let frame = handshake_frame(FrameKind::Open, ends().session, &body);
    assert_eq!(frame.len(), 5752);
    let opening = Opening::new(pending, t0);
    assert_eq!(opening.id(), ends().session);
    assert_eq!(opening.deadline(), t0 + Duration::from_secs(10));
    let (_, _, answer) = accept(
        &host,
        &ends(),
        &client.dsk_public(),
        &body,
        1_800_000_000,
        RANGE,
        "1.0.0",
    )
    .unwrap();
    let (session, accepted) = opening.finish(&host.dsk_public(), &answer, t0).unwrap();
    assert_eq!(session.id(), ends().session);
    assert_eq!(accepted.chord_version, "1.0.0");
}

#[test]
fn a_host_refuses_a_session_id_it_has_seen_from_that_device() {
    let t0 = Instant::now();
    let mut seen = SeenOpens::default();
    assert!(seen.first(id(1), id(9), t0));
    assert!(!seen.first(id(1), id(9), t0 + Duration::from_secs(239)));
    assert!(seen.first(id(2), id(9), t0), "another device");
    assert!(seen.first(id(1), id(9), t0 + Duration::from_secs(240)));
}

// Connecting.

#[test]
fn the_backoff_doubles_to_a_minute_and_takes_off_up_to_half() {
    let mut backoff = Backoff::default();
    let waits: Vec<_> = (0..9).map(|_| backoff.wait(0).as_secs()).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    backoff.reset();
    assert_eq!(backoff.wait(u32::MAX), Duration::from_millis(500));
    assert_eq!(backoff.wait(u32::MAX / 2).as_millis(), 1500);
}

#[test]
fn a_token_is_used_while_it_has_ten_minutes_and_renewed_at_two() {
    let t0 = Instant::now();
    let life = TokenLife::new(t0, 1_000, 1_900);
    let minute = Duration::from_secs(60);
    assert!(life.fit_to_connect(t0));
    assert!(life.fit_to_connect(t0 + 5 * minute));
    assert!(!life.fit_to_connect(t0 + 5 * minute + MS));
    assert_eq!(life.renew_at(), t0 + 13 * minute);
}

#[test]
fn a_connections_number_always_goes_up() {
    assert_eq!(connection_number(1_000, 0), 1_000);
    assert_eq!(connection_number(1_000, 1_000), 1_001);
    assert_eq!(connection_number(900, 1_000), 1_001);
}

#[test]
fn every_part_of_a_record_split_across_frames_opens_though_only_the_last_delivers() {
    let mut p = pair();
    let text: String = noise(600_000).iter().map(|b| format!("{b:02x}")).collect();
    let frames = p.client.send(&line(&text), p.t0).unwrap();
    assert!(frames.len() > 2, "{} frames", frames.len());
    let (last, parts) = frames.split_last().unwrap();
    for frame in parts {
        let (header, body) = FrameHeader::parse(frame).unwrap();
        let received = p.host.receive(&header, body, p.t0);
        assert!(received.opened);
        assert!(received.incoming.is_empty());
    }
    let (header, body) = FrameHeader::parse(last).unwrap();
    let received = p.host.receive(&header, body, p.t0);
    assert!(received.opened);
    assert_eq!(received.incoming, vec![Incoming::Line(text)]);

    // A frame of another session's keys does not open.
    let mut other = pair();
    let frames = other.client.send(&line("elsewhere"), other.t0).unwrap();
    let (header, body) = FrameHeader::parse(&frames[0]).unwrap();
    assert!(!p.host.receive(&header, body, p.t0).opened);
}

#[test]
fn a_large_history_answer_can_fail_without_losing_the_relay_session() {
    use crate::relay_client::bridge::outgoing;
    let mut p = pair();
    let request = line(r#"{"id":1,"method":"integrated_history"}"#);
    let frames = p.client.send(&request, p.t0).unwrap();
    deliver(&mut p.host, &frames, p.t0).unwrap();
    let huge = serde_json::json!({"id":1,"result":{"items":["x".repeat(18_000_000)],"cut":false}})
        .to_string();
    assert_eq!(
        p.host.send(&line(&huge), p.t0),
        Err(End::Close(CloseReason::TooLarge))
    );
    let answer = outgoing(&huge);
    let frames = p.host.send(&answer, p.t0).unwrap();
    assert_eq!(
        deliver(&mut p.client, &frames, p.t0).unwrap(),
        [incoming(&answer)]
    );
    let ping = line(r#"{"id":2,"method":"ping"}"#);
    let frames = p.client.send(&ping, p.t0).unwrap();
    assert_eq!(
        deliver(&mut p.host, &frames, p.t0).unwrap(),
        [incoming(&ping)]
    );
}

#[test]
fn a_receiver_pause_does_not_create_a_gap_but_reordering_during_it_does() {
    let mut p = pair();
    let frames: Vec<_> = (0..1000)
        .flat_map(|n| p.client.send(&line(&n.to_string()), p.t0).unwrap())
        .collect();
    // The consumer resumes after the gap deadline, with a bounded backlog.
    let resumed = p.t0 + HOLD_TIME * 2;
    for batch in frames.chunks(200) {
        assert_eq!(
            deliver(&mut p.host, batch, resumed).unwrap().len(),
            batch.len()
        );
        assert!(p.host.poll(resumed).is_ok());
    }

    let mut p = pair();
    let frames: Vec<_> = (0..258)
        .flat_map(|n| p.client.send(&line(&n.to_string()), p.t0).unwrap())
        .collect();
    assert!(deliver(&mut p.host, &frames[1..257], p.t0)
        .unwrap()
        .is_empty());
    assert_eq!(
        deliver(&mut p.host, &frames[257..], p.t0),
        Err(End::Close(CloseReason::Gap))
    );
    assert_eq!(
        p.host.poll(p.t0 + HOLD_TIME),
        Err(End::Close(CloseReason::Gap))
    );
}

#[test]
fn an_upload_advances_the_silence_clock_only_for_new_parts() {
    let Pair {
        mut host,
        mut client,
        t0,
    } = pair();
    let hello = line(r#"{"method":"hello","params":{"can":["frameRepair"]}}"#);
    deliver(&mut host, &client.send(&hello, t0).unwrap(), t0).unwrap();
    let answer = line(r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#);
    let frame = host.send(&answer, t0).unwrap().pop().unwrap();
    host.published(&FrameHeader::parse(&frame).unwrap().0, &frame, t0);
    let file = line(&"x".repeat(500_000));
    let frames = client.send(&file, t0).unwrap();
    assert!(frames.len() >= 3);
    let mut at = t0;
    for frame in &frames {
        at += Duration::from_secs(8);
        assert!(host.unanswered_deadline().unwrap() > at);
        let (header, body) = FrameHeader::parse(frame).unwrap();
        host.receive(&header, body, at);
        host.receive(&header, body, at + Duration::from_secs(4));
        assert_eq!(
            host.unanswered_deadline(),
            Some(at + Duration::from_secs(20))
        );
    }
}

#[test]
fn either_legacy_greeting_keeps_one_way_output_live() {
    for old_client in [true, false] {
        let Pair {
            mut host,
            mut client,
            t0,
        } = pair();
        let hello = line(if old_client {
            r#"{"method":"hello"}"#
        } else {
            r#"{"method":"hello","params":{"can":["frameRepair"]}}"#
        });
        deliver(&mut host, &client.send(&hello, t0).unwrap(), t0).unwrap();
        for n in 0..3 {
            let at = t0 + Duration::from_secs(20 * n);
            let answer = line(if old_client {
                r#"{"result":{"protocol":4,"can":["frameRepair"]}}"#
            } else {
                r#"{"result":{"protocol":4}}"#
            });
            let frames = host.send(&answer, at).unwrap();
            host.published(&FrameHeader::parse(&frames[0]).unwrap().0, &frames[0], at);
            assert_eq!(
                deliver(&mut client, &frames, at).unwrap(),
                [incoming(&answer)]
            );
            assert_eq!(host.unanswered_deadline(), None);
            assert!(client.poll(at + Duration::from_secs(1)).unwrap().is_empty());
        }
    }
}
