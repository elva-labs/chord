//! Two ends in virtual time. The relay loses, repeats and reorders. The link
//! keeps order, and can be cut mid-write, go quiet one way and come back.
//! The model keeps its own account of numbers, windows, time and units.

use super::*;
use crate::account_crypto::relay::SEAL_OVERHEAD as TAG;
use crate::relay::records::Incoming;
use crate::relay::tests::session_keys;
use std::collections::BTreeMap;
use std::fmt::Write;

const S: Duration = Duration::from_secs(1);

struct Rng(u64);
impl Rng {
    fn draw(&mut self, n: u64) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % n
    }
    fn hit(&mut self, per_mille: u64) -> bool {
        self.draw(1000) < per_mille
    }
    fn ms(&mut self, from: u64, to: u64) -> Duration {
        Duration::from_micros(from * 1000 + self.draw((to - from).max(1) * 1000))
    }
}

enum Wire {
    Ready,
    Msg(Message),
    Eof,
}

enum Ev {
    Wake(usize),
    Say(usize),
    Relay(usize, Vec<u8>),
    Link(usize, u32, Wire),
    Written(usize, u32),
    Error(usize, u32),
    Leave(usize),
    Renew(usize),
    Close(usize),
    Other(usize),
    Dial,
    Answer(usize),
    Probe,
    Quiet(u32, usize, bool),
    Cut(u32),
    Pause(usize, Duration),
    Sleep(usize, Duration),
}

struct Endpoint {
    p: Paths,
    sent: Sent,
    outbox: VecDeque<(Id, Vec<u8>)>,
    ref_sent: Sent,
    ref_out: VecDeque<(Id, Vec<u8>)>,
    others: u64,
    closing: Option<Instant>,
    stopped_at: Option<Instant>,
    host: bool,
    joined: Option<u32>,
    relay_free: Instant,
    asleep: Instant,
    said: u32,
    heard: u32,
    // The model's own account.
    highest: u64,
    copies: Vec<Vec<u8>>,
    link_numbers: bool,
    units: usize,
    since: Option<Instant>,
    checks_done: Option<Instant>,
    stopped: Option<Stop>,
    wake: Option<Instant>,
    waiting_link: Option<Message>,
}

struct Conditions {
    loss: u64,
    dup: u64,
    slow: u64,
    faults: u64,
    pauses: u64,
    sleeps: u64,
    big: u64,
}

struct World {
    now: Instant,
    rng: Rng,
    events: BTreeMap<(Instant, u64), Ev>,
    seq: u64,
    ends: [Endpoint; 2],
    generation: u32,
    alive: bool,
    // One direction of the link each: when the last message lands, and
    // what a quiet direction has swallowed.
    lands: [Instant; 2],
    quiet: [bool; 2],
    swallowed: [Vec<Wire>; 2],
    until: Instant,
    conditions: Conditions,
}

fn units(frame: &[u8]) -> usize {
    frame.len().div_ceil(5120)
}

pub(super) fn greeted(now: Instant) -> (Session, Session) {
    let (client, host) = session_keys();
    let mut phone = Session::new(client, now);
    let mut host = Session::new(host, now);
    let hello = r#"{"method":"hello","params":{"can":["frameRepair","directPath"]}}"#;
    let welcome = r#"{"result":{"protocol":4,"can":["frameRepair","directPath"]}}"#;
    for turn in 0..2 {
        let (from, to, line) = if turn == 0 {
            (&mut phone, &mut host, hello)
        } else {
            (&mut host, &mut phone, welcome)
        };
        for frame in from.send(&Outgoing::Message(line.into()), now).unwrap() {
            let (header, body) = FrameHeader::parse(&frame).unwrap();
            from.published(&header, &frame, now);
            assert!(to.receive(&header, body, now).delivered());
        }
    }
    (host, phone)
}

impl World {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed);
        let now = Instant::now();
        let (host, phone) = greeted(now);
        let conditions = Conditions {
            loss: [0, 0, 20, 100, 300][rng.draw(5) as usize],
            dup: [0, 50, 300][rng.draw(3) as usize],
            slow: [20, 200, 900][rng.draw(3) as usize],
            faults: [0, 1, 1, 2][rng.draw(4) as usize],
            pauses: [0, 0, 1, 3][rng.draw(4) as usize],
            sleeps: [0, 0, 0, 1][rng.draw(4) as usize],
            big: [0, 0, 10, 60][rng.draw(4) as usize],
        };
        let end = |s: Session, host| {
            let units = s.repair.units;
            Endpoint {
                copies: vec![s
                    .repair
                    .retained
                    .front()
                    .map(|f| f.1.clone())
                    .unwrap_or_default()],
                p: Paths::new(s),
                sent: Sent::default(),
                outbox: VecDeque::new(),
                ref_sent: Sent::default(),
                ref_out: VecDeque::new(),
                others: 0,
                closing: None,
                stopped_at: None,
                host,
                joined: None,
                relay_free: now,
                asleep: now,
                said: 0,
                heard: 0,
                highest: 1,
                link_numbers: false,
                units,
                since: host.then_some(now),
                checks_done: None,
                stopped: None,
                wake: None,
                waiting_link: None,
            }
        };
        let talk = rng.ms(2_000, 30_000);
        let mut w = World {
            now,
            events: Default::default(),
            seq: 0,
            ends: [end(host, true), end(phone, false)],
            generation: 0,
            alive: false,
            lands: [now; 2],
            quiet: [false; 2],
            swallowed: [vec![], vec![]],
            until: now + talk,
            conditions,
            rng,
        };
        for i in 0..2 {
            w.at(Duration::ZERO, Ev::Wake(i));
            let d = w.rng.ms(0, 500);
            w.at(d, Ev::Say(i));
        }
        let d = w.rng.ms(0, 1500);
        w.at(d, Ev::Dial);
        for _ in 0..w.conditions.pauses * 2 {
            let (d, long) = (w.rng.ms(0, 30_000), w.rng.ms(100, 6_000));
            let i = w.rng.draw(2) as usize;
            w.at(d, Ev::Pause(i, long));
        }
        for _ in 0..w.conditions.sleeps {
            let (d, long) = (w.rng.ms(0, 30_000), w.rng.ms(100, 12_000));
            let i = w.rng.draw(2) as usize;
            w.at(d, Ev::Sleep(i, long));
        }
        // Preserve the exact schedules of the silent-cut regressions.
        if CUTS.contains(&seed) {
            return w;
        }
        for _ in 0..w.rng.draw(6) {
            let i = w.rng.draw(2) as usize;
            let d = w.rng.ms(500, talk.as_millis() as u64);
            w.at(d, Ev::Renew(i));
            if w.rng.hit(300) {
                let e = w.rng.ms(0, 300);
                w.at(d + e, Ev::Renew(1 - i));
            }
            if w.rng.hit(500) {
                let e = w.rng.ms(0, 60);
                w.at(d + e, Ev::Dial);
            }
        }
        for i in 0..2 {
            w.at(Duration::ZERO, Ev::Other(i));
        }
        if w.rng.hit(700) {
            let i = w.rng.draw(2) as usize;
            let d = w.rng.ms(1000, talk.as_millis() as u64);
            w.at(d, Ev::Close(i));
            if w.rng.hit(500) {
                let e = w.rng.ms(0, 400);
                w.at(d + e, Ev::Close(1 - i));
            }
            if w.rng.hit(500) {
                let e = w.rng.ms(0, 900);
                let j = w.rng.draw(2) as usize;
                w.at(d + e, Ev::Renew(j));
            }
        }
        w
    }

    fn at(&mut self, after: Duration, ev: Ev) {
        self.seq += 1;
        self.events.insert((self.now + after, self.seq), ev);
    }

    fn stop(&mut self, i: usize, stop: Stop) {
        if self.ends[i].stopped.is_none() {
            self.ends[i].stopped = Some(stop);
            self.ends[i].stopped_at = Some(self.now);
            let e = &mut self.ends[i];
            e.sent.purge(&mut e.outbox, e.p.id());
            e.sent.forget_session(e.p.id());
            if let Some(frames) = e.p.take_close() {
                let mut closed = false;
                for (frame, link) in frames {
                    assert!(!closed);
                    let header = FrameHeader::parse(&frame).unwrap().0;
                    closed = header.kind == FrameKind::Close;
                    if closed && stop == (Stop::Finished { interrupted: false }) {
                        assert_eq!(header.counter, self.ends[i].highest + 1);
                    }
                    if let Some(message) = link {
                        assert!(message == Message::Frame(frame.clone()));
                        self.wire(i, Wire::Msg(message));
                    }
                    let e = &mut self.ends[i];
                    e.outbox.push_back((e.p.peer(), frame));
                }
                assert!(closed);
                self.drain(i);
            }
            if stop == Stop::Silent {
                // Never early. The model knows when progress was last made.
                let e = &self.ends[i];
                let from = if e.host { e.since } else { e.checks_done };
                let from = from.expect("a silent stop needs something outstanding");
                let limit = if e.host {
                    if e.p.had_link {
                        30
                    } else {
                        20
                    }
                } else if e.p.waiting_for_return {
                    900
                } else {
                    10
                };
                assert!(self.now >= from + limit * S, "silent stop came early");
            }
        }
    }

    /// Sends what the other end of a live link gets, in order.
    fn wire(&mut self, from: usize, wire: Wire) {
        if !self.alive {
            return;
        }
        if self.quiet[from] {
            self.swallowed[from].push(wire);
            return;
        }
        let d = self.rng.ms(0, 8);
        let at = (self.now + d).max(self.lands[from]);
        self.lands[from] = at;
        let g = self.generation;
        self.at(at - self.now, Ev::Link(1 - from, g, wire));
    }

    fn cut(&mut self) {
        // What is in flight is lost. Either end may not be told.
        if !self.alive {
            return;
        }
        self.alive = false;
        let g = self.generation;
        self.events
            .retain(|_, ev| !matches!(ev, Ev::Link(_, n, _) if *n == g));
        for i in 0..2 {
            if self.rng.hit(600) {
                let d = self.rng.ms(0, 500);
                self.at(d, Ev::Error(i, g));
            }
        }
    }

    fn progress(&mut self, i: usize, before: u64, delivered: bool) {
        let e = &mut self.ends[i];
        let confirmed = e.p.session.repair.confirmed;
        if confirmed > before {
            e.checks_done = None;
            assert!(confirmed <= e.highest, "confirmed what was never sent");
        }
        if confirmed > before || delivered {
            e.units = 0;
            e.since = (confirmed.max(u64::from(!e.host)) < e.highest).then_some(self.now);
        }
    }

    fn hear(&mut self, i: usize, path: Path, message: Message) {
        let before = self.ends[i].p.session.repair.confirmed;
        let next = self.ends[i].p.session.next();
        match self.ends[i].p.receive(path, message, self.now) {
            Err(stop) => self.stop(i, stop),
            Ok(received) => {
                for record in received.incoming {
                    let Incoming::Line(line) = record else {
                        panic!()
                    };
                    let n: u32 = line.split('|').next().unwrap().parse().unwrap();
                    self.ends[i].heard += 1;
                    assert_eq!(n, self.ends[i].heard, "out of order, lost or twice");
                    if line.ends_with("|?") {
                        self.at(Duration::ZERO, Ev::Answer(i));
                    }
                }
                if received.end.is_some() {
                    let stop = self.ends[i].p.stopped().unwrap();
                    assert!(self.ends[i].p.take_close().is_none());
                    self.stop(i, stop);
                    return;
                }
                let delivered = self.ends[i].p.session.next() > next;
                self.progress(i, before, delivered);
            }
        }
    }

    /// Everything handed to a writer passes here.
    fn handed(&mut self, i: usize, path: Path, frame: &[u8]) {
        let now = self.now;
        let e = &mut self.ends[i];
        let (header, _) = FrameHeader::parse(frame).unwrap();
        let n = header.counter;
        if n & CONTROL == 0 {
            // The answer to the phone's greeting confirmed it.
            let confirmed = e.p.session.repair.confirmed.max(u64::from(!e.host));
            if n > e.highest {
                assert_eq!(n, e.highest + 1, "a number was passed over");
                e.highest = n;
                e.copies.push(frame.to_vec());
                if path == Path::Link {
                    if !e.link_numbers {
                        // The join is at a confirmed cut.
                        assert_eq!(confirmed, n - 1, "joined with frames outstanding");
                    }
                    e.link_numbers = true;
                } else {
                    e.link_numbers = false;
                }
                e.since.get_or_insert(now);
            } else {
                assert_eq!(path, Path::Relay, "a copy went on the link");
                assert!(e.copies[n as usize - 1] == frame, "resealed");
            }
            let kept = &e.copies[confirmed as usize..];
            let bytes: usize = kept.iter().map(Vec::len).sum();
            let (most, room) = if path == Path::Link {
                (128, 1 << 20)
            } else {
                (256, 4_096_000)
            };
            assert!(kept.len() <= most && bytes <= room, "window passed");
        } else if frame.len() == FRAME_HEADER_BYTES + 9 + TAG {
            let r = &e.p.session.repair;
            if e.p.had_link
                && r.checks == 3
                && r.check.is_none()
                && e.checks_done.is_none()
                && e.since.is_some()
            {
                e.checks_done = Some(now);
            }
        }
        if path == Path::Relay {
            if e.since.is_some() {
                e.units += units(frame);
            }
            if e.host {
                assert!(e.units <= 800, "spent more than 800 units");
            }
        }
        assert_eq!(e.units, e.p.session.repair.units, "units charged");
    }

    fn drain(&mut self, i: usize) {
        if self.now < self.ends[i].asleep {
            return;
        }
        if self.ends[i].stopped.is_none() {
            if let Err(stop) = self.ends[i].p.poll(self.now, self.now) {
                return self.stop(i, stop);
            }
            match self.ends[i].p.take_link(self.now) {
                Err(stop) => return self.stop(i, stop),
                Ok(None) => {}
                Ok(Some(message)) => {
                    if let Message::Frame(frame) = &message {
                        self.handed(i, Path::Link, frame);
                    }
                    if self.alive && self.quiet[i] && self.rng.hit(500) {
                        // A blocked write: it ends when the way opens.
                        self.ends[i].waiting_link = Some(message);
                    } else {
                        self.wire(i, Wire::Msg(message));
                        let d = self.rng.ms(0, 3);
                        let g = self.generation;
                        self.at(d, Ev::Written(i, g));
                    }
                }
            }
        }
        while self.now >= self.ends[i].relay_free {
            let now = self.now;
            let e = &mut self.ends[i];
            let id = e.p.id();
            let budget = e.p.has_budget();
            let at = e
                .outbox
                .iter()
                .position(|(_, f)| budget || FrameHeader::parse(f).unwrap().0.session != id);
            let frame = if let Some(at) = at {
                let (to, f) = e.outbox.remove(at).unwrap();
                let (h, _) = FrameHeader::parse(&f).unwrap();
                e.sent.sent(now, to, &f);
                if h.session != id {
                    // The other session sees exactly what it would alone.
                    let (rto, rf) = e.ref_out.pop_front().expect("one too many");
                    assert!(rf == f, "the other session was disturbed");
                    e.ref_sent.sent(now, rto, &rf);
                    let pace = Duration::from_micros(12_500);
                    e.relay_free = now + pace;
                    self.at(pace, Ev::Wake(i));
                    continue;
                }
                if e.stopped.is_none() {
                    assert!(!e.p.had_link, "a shared copy after the join");
                    e.p.charge_copy(&f);
                }
                f
            } else if e.stopped.is_some() {
                return;
            } else {
                let size = match self.ends[i].p.relay_waiting(now) {
                    Err(stop) => return self.stop(i, stop),
                    Ok(None) => break,
                    Ok(Some(size)) => size,
                };
                let e = &mut self.ends[i];
                let frame = match e.sent.take_relay(&mut e.p, now) {
                    Err(stop) => return self.stop(i, stop),
                    Ok(frame) => frame.expect("the slot was asked for"),
                };
                assert_eq!(frame.len(), size);
                frame
            };
            if self.ends[i].stopped.is_none() {
                self.handed(i, Path::Relay, &frame);
            }
            let pace = Duration::from_micros(12_500)
                .max(Duration::from_secs_f64(frame.len() as f64 / 409_600.0));
            self.ends[i].relay_free = self.now + pace;
            self.at(pace, Ev::Wake(i));
            for copy in 0..2 {
                let goes = if copy == 0 {
                    !self.rng.hit(self.conditions.loss)
                } else {
                    self.rng.hit(self.conditions.dup)
                };
                if goes {
                    let d = self.rng.ms(5, 5 + self.conditions.slow);
                    self.at(d, Ev::Relay(1 - i, frame.clone()));
                }
            }
        }
        if self.ends[i].stopped.is_some() {
            return;
        }
        // The queue may never outgrow its bounds.
        let e = &mut self.ends[i];
        // Lines are at most 150 KB and can fill the preceding batch.
        assert!(e.p.waiting.len() <= 803 && e.p.bytes <= (16 << 20) + 3 * 122_880);
        assert_eq!(e.p.bytes, e.p.waiting.iter().map(Vec::len).sum::<usize>());
        if e.p.take_failure() {
            self.ends[i].link_numbers = false;
            self.ends[i].waiting_link = None;
            if i == 1 {
                self.at(Duration::ZERO, Ev::Probe);
            }
            self.left(i, false);
        } else if self.ends[i].joined.is_some() && !self.ends[i].p.linked() {
            self.ends[i].link_numbers = false;
            self.left(i, true);
        }
        // An end that owes a stop must not be late with it.
        let e = &self.ends[i];
        if let Some(since) = e.since.filter(|_| e.host) {
            let limit = if e.p.had_link { 30 } else { 20 };
            assert!(self.now < since + limit * S, "host went past its limit");
        }
        if let Some(at) = e.checks_done.filter(|_| !e.host) {
            let limit = if e.p.waiting_for_return { 900 } else { 10 };
            assert!(self.now < at + limit * S + S, "phone went past its limit");
        }
        let due = e.p.deadline(self.now).unwrap();
        if e.wake != Some(due) {
            self.ends[i].wake = Some(due);
            let after = due
                .saturating_duration_since(self.now)
                .max(Duration::from_micros(1));
            self.at(after, Ev::Wake(i));
        }
    }

    fn left(&mut self, i: usize, clean: bool) {
        self.ends[i].joined = None;
        if self.alive {
            if clean || self.rng.hit(500) {
                self.wire(i, Wire::Eof);
            } else {
                self.cut();
            }
        }
        if self.ends[1 - i].joined.is_none() {
            self.alive = false;
            let d = self.rng.ms(50, 6_000);
            self.at(d, Ev::Dial);
        }
    }

    fn step(&mut self, ev: Ev) {
        let late = |w: &World, i: usize| w.now < w.ends[i].asleep;
        match ev {
            Ev::Wake(i) => {
                self.ends[i].wake = None;
                self.drain(i);
            }
            Ev::Say(i) => {
                if self.now > self.until {
                    return;
                }
                let burst = if self.rng.hit(100) {
                    1 + self.rng.draw(150)
                } else {
                    1
                };
                for _ in 0..burst {
                    if self.ends[i].stopped.is_some() || late(self, i) {
                        break;
                    }
                    let n = self.ends[i].said + 1;
                    let size = if self.rng.hit(self.conditions.big) {
                        self.rng.draw(150_000)
                    } else {
                        self.rng.draw(40)
                    };
                    let mut line = format!("{n}|");
                    line.reserve(size as usize);
                    for _ in 0..size / 8 {
                        write!(line, "{:08x}", self.rng.draw(1 << 32)).unwrap();
                    }
                    let record = if self.rng.hit(400) {
                        Outgoing::Event(line)
                    } else {
                        Outgoing::Message(line)
                    };
                    match self.ends[i].p.send(&record, self.now) {
                        Ok(true) => self.ends[i].said = n,
                        Ok(false) => assert!(self.ends[i].closing.is_some()),
                        Err(stop) => self.stop(i, stop),
                    }
                }
                self.drain(i);
                let d = if self.rng.hit(50) {
                    self.rng.ms(0, 20_000)
                } else {
                    self.rng.ms(0, 400)
                };
                self.at(d, Ev::Say(i));
            }
            Ev::Relay(i, _) | Ev::Link(i, _, _) | Ev::Written(i, _) | Ev::Error(i, _)
                if late(self, i) =>
            {
                // Kept in the inbox, in order, until the end runs again.
                let d = self.ends[i].asleep - self.now;
                self.at(d, ev);
            }
            Ev::Relay(i, frame) => {
                if self.ends[i].stopped.is_none() {
                    self.hear(i, Path::Relay, Message::Frame(frame));
                    self.drain(i);
                }
            }
            Ev::Link(i, g, wire) => {
                if g != self.generation || self.ends[i].stopped.is_some() {
                    return;
                }
                match wire {
                    Wire::Ready => {
                        self.join(i);
                    }
                    Wire::Eof => {
                        if self.ends[i].joined == Some(g) {
                            if let Err(stop) = self.ends[i].p.failed(self.now) {
                                self.stop(i, stop);
                            }
                        }
                    }
                    Wire::Msg(message) => {
                        if self.ends[i].joined == Some(g) {
                            self.hear(i, Path::Link, message);
                        }
                    }
                }
                self.drain(i);
            }
            Ev::Written(i, g) => {
                if self.ends[i].joined == Some(g) && self.ends[i].stopped.is_none() {
                    if let Err(stop) = self.ends[i].p.written(self.now) {
                        self.stop(i, stop);
                    }
                    self.drain(i);
                }
            }
            Ev::Error(i, g) => {
                if self.ends[i].joined == Some(g) && self.ends[i].stopped.is_none() {
                    if let Err(stop) = self.ends[i].p.failed(self.now) {
                        self.stop(i, stop);
                    }
                    self.drain(i);
                }
            }
            Ev::Renew(i) => {
                // What was in flight on the replaced connection can vanish.
                if self.rng.hit(700) && self.conditions.loss > 0 {
                    let part = [300, 1000][self.rng.draw(2) as usize];
                    let mut rng = Rng(self.rng.draw(u64::MAX));
                    self.events
                        .retain(|_, ev| !matches!(ev, Ev::Relay(_, _)) || !rng.hit(part));
                }
                for j in [i, 1 - i] {
                    let now = self.now;
                    let e = &mut self.ends[j];
                    let to = (i != j).then(|| e.p.peer());
                    let limit = e.p.limit();
                    let units = e.p.session.repair.units;
                    e.sent.renew(&mut e.outbox, [&mut e.p], to, now);
                    e.ref_sent.renew(&mut e.ref_out, [], to, now);
                    assert_eq!((limit, units), (e.p.limit(), e.p.session.repair.units));
                    self.drain(j);
                }
            }
            Ev::Other(i) => {
                let e = &mut self.ends[i];
                e.others += 1;
                let f = FrameHeader {
                    kind: FrameKind::Data,
                    session: Id::from([9; 16]),
                    counter: e.others,
                }
                .frame(&[7; 30])
                .unwrap();
                let to = e.p.peer();
                e.outbox.push_back((to, f.clone()));
                e.ref_out.push_back((to, f));
                let d = self.rng.ms(20, 900);
                self.at(d, Ev::Other(i));
                self.drain(i);
            }
            Ev::Close(i) => {
                if self.ends[i].stopped.is_some() || self.ends[i].closing.is_some() {
                    return;
                }
                if late(self, i) {
                    let d = self.ends[i].asleep - self.now;
                    return self.at(d, Ev::Close(i));
                }
                // A last line in the batch.
                for _ in 0..2 {
                    let n = self.ends[i].said + 1;
                    match self.ends[i]
                        .p
                        .send(&Outgoing::Event(format!("{n}|last")), self.now)
                    {
                        Ok(true) => self.ends[i].said = n,
                        Ok(false) => panic!(),
                        Err(stop) => return self.stop(i, stop),
                    }
                }
                match self.ends[i].p.close(self.now) {
                    Ok(()) => self.ends[i].closing = Some(self.now),
                    Err(stop) => return self.stop(i, stop),
                }
                self.drain(i);
            }
            Ev::Leave(i) => {
                if self.ends[i].stopped.is_none() && !late(self, i) {
                    if let Err(stop) = self.ends[i].p.leave(self.now) {
                        self.stop(i, stop);
                    }
                    self.drain(i);
                }
            }
            Ev::Dial => self.dial(),
            Ev::Probe => self.line(1, "|?"),
            Ev::Answer(i) => self.line(i, "|!"),
            Ev::Quiet(g, i, quiet) => {
                if g != self.generation || !self.alive {
                    return;
                }
                self.quiet[i] = quiet;
                if !quiet {
                    for wire in std::mem::take(&mut self.swallowed[i]) {
                        self.wire(i, wire);
                    }
                    if let Some(message) = self.ends[i].waiting_link.take() {
                        self.wire(i, Wire::Msg(message));
                        self.at(Duration::ZERO, Ev::Written(i, g));
                    }
                }
            }
            Ev::Cut(g) => {
                if g == self.generation {
                    self.cut();
                }
            }
            Ev::Pause(i, long) => {
                let until = self.now + long;
                self.ends[i].relay_free = self.ends[i].relay_free.max(until);
                self.at(long, Ev::Wake(i));
            }
            Ev::Sleep(i, long) => {
                self.ends[i].asleep = self.now + long;
                self.at(long, Ev::Wake(i));
            }
        }
    }

    fn line(&mut self, i: usize, mark: &str) {
        if self.ends[i].stopped.is_some() {
            return;
        }
        if self.now < self.ends[i].asleep {
            let d = self.ends[i].asleep - self.now;
            return self.at(d, if i == 1 { Ev::Probe } else { Ev::Answer(i) });
        }
        let n = self.ends[i].said + 1;
        match self.ends[i]
            .p
            .send(&Outgoing::Message(format!("{n}{mark}")), self.now)
        {
            Ok(true) => self.ends[i].said = n,
            Ok(false) => assert!(self.ends[i].closing.is_some()),
            Err(stop) => self.stop(i, stop),
        }
        self.drain(i);
    }

    fn dial(&mut self) {
        if self.alive
            || self
                .ends
                .iter()
                .any(|e| e.joined.is_some() || e.stopped.is_some())
            || self.now > self.until + 5 * S
            || self.now < self.ends[1].asleep
        {
            return;
        }
        self.generation += 1;
        self.alive = true;
        self.lands = [self.now; 2];
        self.quiet = [false; 2];
        self.swallowed = [vec![], vec![]];
        let g = self.generation;
        if !self.join(1) {
            return;
        }
        self.wire(1, Wire::Ready);
        self.drain(1);
        for _ in 0..self.conditions.faults {
            let d = self.rng.ms(0, 8_000);
            match self.rng.draw(4) {
                0 => self.at(d, Ev::Cut(g)),
                1 | 2 => {
                    let i = self.rng.draw(2) as usize;
                    let long = self.rng.ms(50, 5_000);
                    self.at(d, Ev::Quiet(g, i, true));
                    self.at(d + long, Ev::Quiet(g, i, false));
                }
                _ => {
                    let i = self.rng.draw(2) as usize;
                    self.at(d, Ev::Leave(i));
                }
            }
        }
        if self.rng.hit(300) {
            let (a, b) = (self.rng.ms(0, 3_000), self.rng.ms(0, 60));
            self.at(a, Ev::Leave(0));
            self.at(a + b, Ev::Leave(1));
        }
    }

    fn join(&mut self, i: usize) -> bool {
        let now = self.now;
        let e = &mut self.ends[i];
        match e.sent.join(&mut e.outbox, &mut e.p, now) {
            Err(stop) => {
                self.stop(i, stop);
                false
            }
            Ok(true) => {
                self.ends[i].joined = Some(self.generation);
                true
            }
            Ok(false) => {
                self.left(i, false);
                false
            }
        }
    }

    // Reopen over a working relay and read from the last delivered position.
    fn catch_up(&mut self) {
        let (mut host, mut phone) = greeted(self.now);
        for i in 0..2 {
            let (from, to) = if i == 0 {
                (&mut host, &mut phone)
            } else {
                (&mut phone, &mut host)
            };
            let last = self.ends[i].said;
            let heard = &mut self.ends[1 - i].heard;
            assert!(*heard <= last);
            for n in *heard + 1..=last {
                let line = Outgoing::Message(n.to_string());
                let frame = from.send(&line, self.now).unwrap().pop().unwrap();
                let (header, body) = FrameHeader::parse(&frame).unwrap();
                let received = to.receive(&header, body, self.now);
                assert_eq!(received.end, None);
                *heard += 1;
                assert_eq!(received.incoming, [Incoming::Line(heard.to_string())]);
            }
        }
    }

    fn run(&mut self, tally: &mut BTreeMap<String, u32>) {
        let end = self.until + 60 * S;
        let mut steps = 0u32;
        let mut over = None;
        while let Some(((at, _), ev)) = self.events.pop_first() {
            assert!(at >= self.now);
            self.now = at;
            steps += 1;
            assert!(steps <= 400_000, "event loop stalled");
            self.step(ev);
            let stopped = self.ends.iter().filter(|e| e.stopped.is_some()).count();
            if stopped == 2 {
                break;
            }
            let closing = self
                .ends
                .iter()
                .any(|e| e.closing.is_some() && e.stopped.is_none());
            if stopped == 1 && self.now > *over.get_or_insert(self.now + 5 * S) && !closing {
                break;
            }
            let settled = |a: &Endpoint, b: &Endpoint| {
                a.said == b.heard
                    && a.p.session.repair.retained.is_empty()
                    && a.p.waiting.is_empty()
            };
            if !closing
                && self.now > self.until + S
                && settled(&self.ends[0], &self.ends[1])
                && settled(&self.ends[1], &self.ends[0])
            {
                break;
            }
            assert!(self.now <= end, "traffic did not settle");
        }
        for i in 0..2 {
            let missing = self.ends[i].said - self.ends[1 - i].heard;
            let e = &self.ends[i];
            if e.closing.is_some() && missing > 0 {
                assert!(
                    matches!(
                        e.stopped,
                        Some(
                            Stop::Silent
                                | Stop::Finished { interrupted: true }
                                | Stop::Session(End::Close(_))
                        )
                    ),
                    "closer lost {missing} lines with {:?}",
                    e.stopped
                );
            }
            *tally.entry(format!("{:?}", e.stopped)).or_default() += 1;
            if let (Some(Stop::Finished { interrupted }), Some(from)) = (e.stopped, e.closing) {
                let took = e.stopped_at.unwrap() - from;
                assert!(interrupted || missing == 0);
                assert!(took <= S + 13 * S * self.conditions.sleeps as u32);
            }
        }
        let c = &self.conditions;
        if c.loss + c.sleeps + c.pauses == 0 && self.ends.iter().all(|e| e.closing.is_none()) {
            assert!(
                self.ends.iter().all(|e| e.stopped.is_none()),
                "interrupted over a lossless relay"
            );
        }
        // Nothing stays reserved once what waits has gone.
        for e in &mut self.ends {
            let id = e.p.id();
            e.sent.purge(&mut e.outbox, id);
            for (to, f) in e.outbox.drain(..) {
                e.sent.sent(self.now, to, &f);
            }
            assert!(!e.sent.has_reservations());
        }
        if self.ends.iter().any(|e| e.stopped.is_some()) {
            self.catch_up();
        }
        for i in 0..2 {
            assert_eq!(self.ends[i].said, self.ends[1 - i].heard);
        }
    }
}

fn simulate(seeds: impl Iterator<Item = u64>) {
    let mut tally = BTreeMap::new();
    for seed in seeds {
        eprintln!("seed {seed}");
        World::new(seed).run(&mut tally);
    }
    eprintln!("{tally:?}");
}

// Silent cuts before the first link delivery, with a working relay.
const CUTS: [u64; 6] = [10487, 10899, 11554, 11717, 20642, 20896];

#[test]
fn two_ends_over_two_paths_that_fail() {
    simulate((1..12).chain(CUTS));
}

#[test]
fn renewals_and_closes_at_any_moment() {
    simulate([12, 13, 16, 24, 25, 48, 67, 72].into_iter());
}

#[test]
#[ignore = "extended virtual-time run"]
fn twenty_thousand_seeds() {
    simulate(1..=20_000);
}
