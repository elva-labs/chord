//! A paced relay and an ordered link in virtual milliseconds.
use super::*;
use crate::relay::records::Incoming;
use std::collections::BTreeMap;

const MS: Duration = Duration::from_millis(1);

struct Endpoint {
    p: Paths,
    sent: Sent,
    outbox: VecDeque<(Id, Vec<u8>)>,
    free: Instant,
    heard: Vec<u32>,
    stop: Option<Stop>,
}

struct Net {
    now: Instant,
    ends: [Endpoint; 2],
    wire: BTreeMap<(Instant, u64), (usize, Path, Message)>,
    seq: u64,
    alive: bool,
    dead: bool,
}

impl Net {
    fn new() -> Self {
        let now = Instant::now();
        let (h, p) = super::model::greeted(now);
        let end = |s| Endpoint {
            p: Paths::new(s),
            sent: Sent::default(),
            outbox: VecDeque::new(),
            free: now,
            heard: vec![],
            stop: None,
        };
        let mut n = Net {
            now,
            ends: [end(h), end(p)],
            wire: BTreeMap::new(),
            seq: 0,
            alive: false,
            dead: false,
        };
        n.run(500);
        n
    }

    fn put(&mut self, to: usize, path: Path, m: Message) {
        if self.dead && path == Path::Relay {
            return;
        }
        self.seq += 1;
        let d = if path == Path::Relay { 40 * MS } else { 2 * MS };
        self.wire.insert((self.now + d, self.seq), (to, path, m));
    }

    fn tick(&mut self) {
        while let Some((&k, _)) = self.wire.first_key_value() {
            if k.0 > self.now {
                break;
            }
            let (to, path, m) = self.wire.remove(&k).unwrap();
            let e = &mut self.ends[to];
            if e.stop.is_some() {
                continue;
            }
            match e.p.receive(path, m, self.now) {
                Ok(r) => {
                    for l in r.incoming {
                        let Incoming::Line(l) = l else { panic!() };
                        e.heard.push(l.parse().unwrap());
                    }
                    e.stop = e.p.stopped();
                }
                Err(s) => e.stop = Some(s),
            }
        }
        for i in 0..2 {
            let now = self.now;
            let e = &mut self.ends[i];
            if e.stop.is_some() {
                continue;
            }
            if let Err(s) = e.p.poll(now, now) {
                e.stop = Some(s);
                for (f, l) in e.p.take_close().into_iter().flatten() {
                    self.put(1 - i, Path::Relay, Message::Frame(f));
                    if let Some(l) = l {
                        self.put(1 - i, Path::Link, l);
                    }
                }
                continue;
            }
            if let Some(m) = e.p.take_link(now).unwrap() {
                e.p.written(now).unwrap();
                if self.alive {
                    self.put(1 - i, Path::Link, m);
                }
            }
            let e = &mut self.ends[i];
            if now >= e.free {
                let f = if let Some((to, f)) = e.outbox.pop_front() {
                    assert!(e.p.has_budget());
                    e.p.charge_copy(&f);
                    e.sent.sent(now, to, &f);
                    Some(f)
                } else {
                    e.sent.take_relay(&mut e.p, now).unwrap()
                };
                if let Some(f) = f {
                    e.free = now + 13 * MS;
                    self.put(1 - i, Path::Relay, Message::Frame(f));
                }
            }
        }
        self.now += MS;
    }

    fn run(&mut self, ms: u32) {
        for _ in 0..ms {
            self.tick();
        }
    }

    fn say(&mut self, i: usize, n: u32) {
        assert!(self.ends[i]
            .p
            .send(&Outgoing::Message(n.to_string()), self.now)
            .unwrap());
    }

    fn join(&mut self) {
        self.alive = true;
        for e in &mut self.ends {
            assert!(e.sent.join(&mut e.outbox, &mut e.p, self.now).unwrap());
        }
    }

    fn renew(&mut self) {
        // The host's connection is replaced. Both ends hear of it.
        let now = self.now;
        for (i, e) in self.ends.iter_mut().enumerate() {
            let to = (i == 1).then(|| e.p.peer());
            e.sent.renew(&mut e.outbox, [&mut e.p], to, now);
        }
    }
}

#[test]
fn a_join_keeps_the_copies_a_renewal_has_queued() {
    for join in [false, true] {
        let lines = 40;
        let mut n = Net::new();
        n.dead = true;
        for i in 1..=lines {
            n.say(0, i);
            n.run(20);
        }
        // All of it was in the replaced connection.
        n.dead = false;
        n.renew();
        if join {
            n.join();
        }
        let mut took = 0;
        for ms in 0..20_000u32 {
            if ms % 200 == 0 && ms < 6000 && n.ends[0].stop.is_none() {
                let k = lines + 1 + ms / 200;
                if n.ends[0].p.send(&Outgoing::Message(k.to_string()), n.now) != Ok(true) {
                    break;
                }
            }
            n.tick();
            if n.ends[1].heard.len() < lines as usize {
                took = ms;
            }
        }
        assert_eq!(n.ends[1].heard, (1..=lines + 30).collect::<Vec<_>>());
        assert!(n
            .ends
            .iter()
            .all(|e| e.stop.is_none() && e.p.linked() == join));
        assert!(took < 1000, "{took} ms");
    }
}

#[test]
fn both_ends_closing_never_lose_a_line_without_a_word() {
    for offset in 0..3 {
        let mut n = Net::new();
        n.join();
        n.run(600);
        assert!(n.ends.iter().all(|e| e.p.linked()));
        n.ends[0].p.close(n.now).unwrap();
        n.run(offset);
        n.say(1, 1);
        n.ends[1].p.close(n.now).unwrap();
        n.run(5000);
        let stop = n.ends[1].stop;
        assert!(
            n.ends[0].heard == [1] || stop == Some(Stop::Finished { interrupted: true }),
            "lost the final line with {stop:?}"
        );
    }
}
