//! Two drivers over loopback, with the relay carried by hand.
use super::*;
use crate::relay::records::Outgoing;
use crate::relay::session::Session;
use crate::relay::tests::session_keys;
use std::sync::mpsc;

struct End {
    driver: Driver,
    paths: Paths,
    sent: Sent,
    outbox: VecDeque<(Id, Vec<u8>)>,
    wakes: mpsc::Receiver<()>,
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
        Self {
            driver: Driver::testing(net.clone(), access, move || {
                let _ = send.send(());
            }),
            paths,
            sent: Sent::default(),
            outbox: VecDeque::new(),
            wakes,
            net,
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
    while !(phone.paths.direct() && mac.paths.direct()) {
        assert!(start.elapsed() < Duration::from_secs(20));
        phone.step();
        mac.step();
        carry(&mut phone, &mut mac);
        carry(&mut mac, &mut phone);
        std::thread::sleep(Duration::from_millis(1));
    }
    (phone, mac)
}

/// The runner takes one event a turn and drives after it.
#[test]
fn a_flood_of_pings_does_not_pile_up_wakeups() {
    flood(Duration::ZERO, 20_000);
}

#[test]
fn a_flood_of_pings_does_not_outrun_a_busy_runner() {
    flood(Duration::from_micros(200), 5_000);
}

fn flood(turn: Duration, pings: u64) {
    let (mut phone, mut mac) = linked();
    while mac.wakes.try_recv().is_ok() {}
    let live = phone.driver.live.take().unwrap();
    let (writer, mut reader) = (live.link.writer, live.link.reader);
    let drain = std::thread::spawn(move || while reader.incoming.blocking_recv().is_some() {});
    let flood = std::thread::spawn(move || {
        for n in 0..pings {
            let (done, wait) = oneshot::channel();
            if writer.blocking_send((Message::Ping(n), done)).is_err()
                || wait.blocking_recv().is_err()
            {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    });
    mac.step();
    let (mut depth, mut turns, mut waiting) = (0usize, 0usize, 0usize);
    loop {
        waiting += mac.wakes.try_iter().count();
        depth = depth.max(waiting);
        if waiting == 0 {
            if flood.is_finished() {
                break;
            }
            std::thread::yield_now();
            continue;
        }
        waiting -= 1;
        turns += 1;
        if !turn.is_zero() {
            std::thread::sleep(turn);
        }
        mac.step();
    }
    flood.join().unwrap();
    println!("deepest {depth} in {turns} turns");
    mac.driver.cancel();
    drain.join().unwrap();
    assert!(depth < 100, "{depth} wakeups waited");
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
            std::thread::sleep(Duration::from_millis(1));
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
    while mac.paths.linked() {
        let now = Instant::now();
        assert!(
            start.elapsed() < Duration::from_millis(3500),
            "still linked"
        );
        if state % 40 == 0 || start.elapsed() < Duration::from_millis(200) {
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
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("left after {:?}", start.elapsed());
    mac.step();
    while mac.net.workers.load(SeqCst) + mac.net.sockets.load(SeqCst) != 0 {
        assert!(start.elapsed() < Duration::from_secs(6), "left behind");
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
        assert!(start.elapsed() < Duration::from_secs(19), "still linked");
        let now = Instant::now();
        mac.paths.poll(now, now).unwrap();
        mac.step();
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("left after {:?}", start.elapsed());
    mac.step();
    while mac.net.workers.load(SeqCst) + mac.net.sockets.load(SeqCst) != 0 {
        assert!(start.elapsed() < Duration::from_secs(22), "left behind");
        std::thread::yield_now();
    }
    drain.join().unwrap();
}
