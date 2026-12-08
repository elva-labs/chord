//! One core, any number of clients.
//!
//! The hub is the core's [`Sink`] where more than one window, or one that
//! comes and goes, talks to it. Each client is a writer the hub never waits
//! on: what goes to it is put in its queue, and a thread of its own drains
//! the queue to the writer. A client whose queue grows past its limit is cut
//! off, so a client that stops reading costs memory up to that limit and
//! never holds up an agent.
//!
//! Answers go to the client that asked, under the id it gave, so clients
//! number their requests as they like. Events go to every client, each with
//! the next sequence number, and the latest of them are kept in a bounded
//! log a client can be replayed from. A pty's bytes go into a ring of its
//! latest output with their running offset, and from there to the clients
//! attached to that pty: its spawner, and any that asked with `pty_attach`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::events::{Output, Sink};
use crate::protocol::{agreed, dispatch, Message, Request, PTY_OUTPUT};
use crate::Core;

/// The request that attaches a client to a pty's output.
pub const PTY_ATTACH: &str = "pty_attach";

/// The most of a pty's ring sent in one `pty_output` event.
const REPLAY_PIECE: usize = 64 * 1024;

/// How much the hub keeps, and how much it lets wait for a client.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most the event log holds, counted in the bytes of its lines.
    /// Zero keeps no log.
    pub log_bytes: usize,
    /// How long an event stays in the log.
    pub log_age: Duration,
    /// The most of a pty's latest output its ring holds.
    pub ring_bytes: usize,
    /// The most that may wait for one client before it is cut off.
    pub queue_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            log_bytes: 4 * 1024 * 1024,
            log_age: Duration::from_secs(10 * 60),
            ring_bytes: 1024 * 1024,
            queue_bytes: 16 * 1024 * 1024,
        }
    }
}

/// A client of the hub, numbered from 1 for the life of the hub.
pub type ClientId = u64;

/// Run once when the hub cuts a client off, to close its transport so that
/// a writer blocked on it gives up. Runs on whatever thread overfilled the
/// queue, an agent's among them, so it must not block.
pub type Closer = Box<dyn FnOnce() + Send>;

/// What a client connecting after a sequence number was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replay {
    /// It asked for no replay, and hears events from now on.
    Fresh,
    /// The log held every event after the one it named, and those went to
    /// it ahead of anything live: `events` of them.
    Tail { events: usize },
    /// The log no longer holds the next event it needs, or the number is
    /// not one this hub has given. It hears events from now on, and has to
    /// catch up some other way.
    Refused,
}

/// What `pty_attach` answers: where the bytes sent start, and whether that
/// is later than the offset asked for because the ring no longer held it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    pub from: u64,
    pub truncated: bool,
}

pub struct Hub {
    limits: Limits,
    state: Mutex<State>,
    /// The hub itself, for the threads and pty outputs it hands out.
    me: Weak<Hub>,
}

struct State {
    clients: HashMap<ClientId, Client>,
    next_client: ClientId,
    /// The number the next event gets; the first is 1.
    next_seq: u64,
    log: VecDeque<Logged>,
    log_bytes: usize,
    rings: HashMap<String, Ring>,
    /// When the last client left, or the hub was made, while nobody is
    /// attached.
    empty_since: Option<Instant>,
}

struct Client {
    queue: Arc<Queue>,
    closer: Option<Closer>,
    /// The protocol this client's hello agreed, 0 until one has.
    protocol: u32,
}

struct Logged {
    seq: u64,
    at: Instant,
    line: Arc<str>,
}

impl Hub {
    pub fn new(limits: Limits) -> Arc<Hub> {
        Arc::new_cyclic(|me| Hub {
            limits,
            state: Mutex::new(State {
                clients: HashMap::new(),
                next_client: 1,
                next_seq: 1,
                log: VecDeque::new(),
                log_bytes: 0,
                rings: HashMap::new(),
                empty_since: Some(Instant::now()),
            }),
            me: me.clone(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("hub lock")
    }

    /// Takes a client writing to `writer`. With `after`, the events the
    /// log holds past that sequence number go to it first, where the log
    /// still has all of them; nothing live comes between or before them.
    pub fn connect(
        &self,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
        after: Option<u64>,
    ) -> (ClientId, Replay) {
        let queue = Arc::new(Queue::default());
        let mut state = self.lock();
        let id = state.next_client;
        state.next_client += 1;
        state.empty_since = None;
        let replay = match after {
            None => Replay::Fresh,
            Some(after) => {
                self.trim(&mut state, Instant::now());
                match state.tail(after) {
                    Some(lines) => {
                        let events = lines.len();
                        // The log is bounded, so its tail goes in whatever
                        // the queue's own limit.
                        for line in lines {
                            queue.put(line, usize::MAX);
                        }
                        Replay::Tail { events }
                    }
                    None => Replay::Refused,
                }
            }
        };
        state.clients.insert(
            id,
            Client {
                queue: Arc::clone(&queue),
                closer,
                protocol: 0,
            },
        );
        drop(state);
        let hub = self.me.clone();
        std::thread::Builder::new()
            .name(format!("hub-client-{id}"))
            .spawn(move || drain(hub, id, queue, writer))
            .expect("a client's writer thread");
        (id, replay)
    }

    /// The client has gone: nothing more is sent to it, and it is attached
    /// to nothing.
    pub fn leave(&self, client: ClientId) {
        let mut state = self.lock();
        if let Some(gone) = state.clients.remove(&client) {
            gone.queue.close();
            for ring in state.rings.values_mut() {
                ring.attached.remove(&client);
            }
            if state.clients.is_empty() {
                state.empty_since = Some(Instant::now());
            }
        }
    }

    /// The protocol `client`'s hello agreed, 0 until one has or once it
    /// has gone.
    pub fn protocol(&self, client: ClientId) -> u32 {
        self.lock().clients.get(&client).map_or(0, |c| c.protocol)
    }

    /// How many clients are attached.
    pub fn attached(&self) -> usize {
        self.lock().clients.len()
    }

    /// Since when nobody has been attached: the moment the last client
    /// left, or the hub was made if none ever came. None while one is.
    pub fn empty_since(&self) -> Option<Instant> {
        self.lock().empty_since
    }

    /// The number of the latest event, zero before the first.
    pub fn latest(&self) -> u64 {
        self.lock().next_seq - 1
    }

    /// Waits up to `patience` for everything queued for `client` to have
    /// been written, and says whether it was.
    pub fn flush(&self, client: ClientId, patience: Duration) -> bool {
        let queue = match self.lock().clients.get(&client) {
            Some(client) => Arc::clone(&client.queue),
            None => return false,
        };
        queue.drained(patience)
    }

    /// Runs one request from `client` against `core` and answers it to that
    /// client alone. A pty the request starts has the asker attached to it
    /// from its first byte.
    pub fn serve(&self, core: &Core, client: ClientId, request: Request) {
        let result = if request.method == PTY_ATTACH {
            self.pty_attach(client, request.params)
        } else {
            let hub = self.me.clone();
            let make_output = move |id: &str| -> Output {
                if let Some(hub) = hub.upgrade() {
                    hub.open_ring(id, client);
                }
                let id = id.to_string();
                Box::new(move |bytes: &[u8]| {
                    if let Some(hub) = hub.upgrade() {
                        hub.output(&id, bytes);
                    }
                    true
                })
            };
            dispatch(core, &request.method, request.params, make_output)
        };
        if let Some(picked) = agreed(&request.method, &result) {
            if let Some(c) = self.lock().clients.get_mut(&client) {
                c.protocol = picked;
            }
        }
        let answer = match result {
            Ok(result) => Message::ok(request.id, result),
            Err(error) => Message::err(request.id, error),
        };
        self.answer(client, &answer);
    }

    /// Sends `message` to one client only.
    pub fn answer(&self, client: ClientId, message: &Message) {
        let Ok(line) = serde_json::to_string(message) else {
            return;
        };
        let line: Arc<str> = line.into();
        let mut state = self.lock();
        let cut = match state.clients.get(&client) {
            Some(to) => !to.queue.put(line, self.limits.queue_bytes),
            None => false,
        };
        let closers = if cut {
            self.cut(&mut state, &[client])
        } else {
            Vec::new()
        };
        drop(state);
        run(closers);
    }

    fn pty_attach(&self, client: ClientId, params: Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        struct Params {
            id: String,
            #[serde(default)]
            from: u64,
        }
        let p: Params =
            serde_json::from_value(params).map_err(|e| format!("bad parameters: {e}"))?;
        let attached = self.attach(client, &p.id, p.from)?;
        Ok(json!({ "from": attached.from, "truncated": attached.truncated }))
    }

    /// Attaches `client` to a pty's output: what the ring holds from `from`
    /// goes to it, then every byte after. Where the ring no longer holds
    /// `from`, or never held it, the bytes start where the ring does.
    pub fn attach(&self, client: ClientId, pty: &str, from: u64) -> Result<Attached, String> {
        let mut state = self.lock();
        if !state.clients.contains_key(&client) {
            return Err("no such client".into());
        }
        let ring = state.rings.get_mut(pty).ok_or("no such session")?;
        let truncated = from < ring.start || from > ring.end();
        let start = if truncated { ring.start } else { from };
        let lines: Vec<Arc<str>> = ring
            .since(start)
            .map(|(at, bytes)| line(pty, at, &bytes))
            .collect();
        ring.attached.insert(client);
        let queue = Arc::clone(&state.clients[&client].queue);
        let mut fits = true;
        for line in lines {
            fits &= queue.put(line, self.limits.queue_bytes);
        }
        let closers = if fits {
            Vec::new()
        } else {
            self.cut(&mut state, &[client])
        };
        drop(state);
        run(closers);
        Ok(Attached {
            from: start,
            truncated,
        })
    }

    /// Makes the ring for a pty just started, with `client` attached.
    fn open_ring(&self, pty: &str, client: ClientId) {
        let mut state = self.lock();
        let attached = state.clients.contains_key(&client);
        let ring = state.rings.entry(pty.to_string()).or_default();
        if attached {
            ring.attached.insert(client);
        }
    }

    /// A pty's bytes: into its ring, and out to whoever is attached.
    pub fn output(&self, pty: &str, bytes: &[u8]) {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let mut state = self.lock();
        let Some(ring) = state.rings.get_mut(pty) else {
            return;
        };
        let at = ring.end();
        ring.push(bytes, self.limits.ring_bytes);
        let to: Vec<ClientId> = ring.attached.iter().copied().collect();
        let line: Arc<str> = output_line(pty, at, &data).into();
        let mut over = Vec::new();
        for client in to {
            if let Some(c) = state.clients.get(&client) {
                if !c.queue.put(Arc::clone(&line), self.limits.queue_bytes) {
                    over.push(client);
                }
            }
        }
        let closers = self.cut(&mut state, &over);
        drop(state);
        run(closers);
    }

    /// Removes the clients in `over` whose queues overflowed, and hands
    /// back their closers to run once the lock is let go.
    fn cut(&self, state: &mut State, over: &[ClientId]) -> Vec<Closer> {
        let mut closers = Vec::new();
        for client in over {
            if let Some(mut gone) = state.clients.remove(client) {
                gone.queue.close();
                closers.extend(gone.closer.take());
                for ring in state.rings.values_mut() {
                    ring.attached.remove(client);
                }
            }
        }
        if !over.is_empty() && state.clients.is_empty() && state.empty_since.is_none() {
            state.empty_since = Some(Instant::now());
        }
        closers
    }

    /// Drops what the log holds past its size or its age.
    fn trim(&self, state: &mut State, now: Instant) {
        while let Some(oldest) = state.log.front() {
            let old = now.saturating_duration_since(oldest.at) >= self.limits.log_age;
            if !old && state.log_bytes <= self.limits.log_bytes {
                break;
            }
            state.log_bytes -= oldest.line.len();
            state.log.pop_front();
        }
    }
}

impl State {
    /// The logged lines after `after`, where the log holds every one of
    /// them; None where it does not or the number is not one given yet.
    fn tail(&self, after: u64) -> Option<Vec<Arc<str>>> {
        let next = after.checked_add(1)?;
        if next > self.next_seq {
            return None;
        }
        if next == self.next_seq {
            return Some(Vec::new());
        }
        let first = self.log.front()?.seq;
        if next < first {
            return None;
        }
        let skip = (next - first) as usize;
        Some(
            self.log
                .iter()
                .skip(skip)
                .map(|logged| Arc::clone(&logged.line))
                .collect(),
        )
    }
}

impl Drop for Hub {
    /// Every client's writer stops once what it is writing is out.
    fn drop(&mut self) {
        if let Ok(state) = self.state.get_mut() {
            for client in state.clients.values() {
                client.queue.close();
            }
        }
    }
}

impl Sink for Hub {
    fn emit(&self, event: &str, payload: Value) {
        let (Ok(name), Ok(body)) = (
            serde_json::to_string(event),
            serde_json::to_string(&payload),
        ) else {
            return;
        };
        let now = Instant::now();
        let mut state = self.lock();
        let seq = state.next_seq;
        state.next_seq += 1;
        let line: Arc<str> = format!(r#"{{"event":{name},"payload":{body},"seq":{seq}}}"#).into();
        if line.len() <= self.limits.log_bytes {
            state.log_bytes += line.len();
            state.log.push_back(Logged {
                seq,
                at: now,
                line: Arc::clone(&line),
            });
        }
        self.trim(&mut state, now);
        if event == crate::pty::SESSION_ENDED {
            if let Some(id) = payload.get("id").and_then(Value::as_str) {
                state.rings.remove(id);
            }
        }
        let over: Vec<ClientId> = state
            .clients
            .iter()
            .filter(|(_, client)| !client.queue.put(Arc::clone(&line), self.limits.queue_bytes))
            .map(|(id, _)| *id)
            .collect();
        let closers = self.cut(&mut state, &over);
        drop(state);
        run(closers);
    }
}

fn run(closers: Vec<Closer>) {
    for closer in closers {
        closer();
    }
}

fn output_line(pty: &str, offset: u64, data: &str) -> String {
    let event = json!({
        "event": PTY_OUTPUT,
        "payload": { "id": pty, "data": data, "offset": offset },
    });
    event.to_string()
}

fn line(pty: &str, offset: u64, bytes: &[u8]) -> Arc<str> {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    output_line(pty, offset, &data).into()
}

/// A pty's latest output, and where in all of it that starts.
#[derive(Default)]
struct Ring {
    bytes: VecDeque<u8>,
    /// The offset of the first byte held, counted from the pty's first.
    start: u64,
    attached: HashSet<ClientId>,
}

impl Ring {
    /// The offset of the next byte the pty writes.
    fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    fn push(&mut self, bytes: &[u8], cap: usize) {
        self.bytes.extend(bytes);
        let over = self.bytes.len().saturating_sub(cap);
        if over > 0 {
            self.bytes.drain(..over);
            self.start += over as u64;
        }
    }

    /// What the ring holds from offset `from`, in pieces with their offsets.
    fn since(&self, from: u64) -> impl Iterator<Item = (u64, Vec<u8>)> + '_ {
        let skip = (from - self.start) as usize;
        let held: Vec<u8> = self.bytes.iter().skip(skip).copied().collect();
        let pieces: Vec<(u64, Vec<u8>)> = held
            .chunks(REPLAY_PIECE)
            .enumerate()
            .map(|(n, piece)| (from + (n * REPLAY_PIECE) as u64, piece.to_vec()))
            .collect();
        pieces.into_iter()
    }
}

/// What waits for one client, in order.
#[derive(Default)]
struct Queue {
    inner: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Default)]
struct Waiting {
    lines: VecDeque<Arc<str>>,
    bytes: usize,
    /// A line is being written: it has left the queue but not the client.
    writing: bool,
    closed: bool,
}

impl Queue {
    /// Queues a line unless that would take the queue past `limit`: false
    /// then, and the queue holds what it held.
    fn put(&self, line: Arc<str>, limit: usize) -> bool {
        let mut waiting = self.inner.lock().expect("queue lock");
        if waiting.closed {
            return true;
        }
        if waiting.bytes.saturating_add(line.len()) > limit {
            return false;
        }
        waiting.bytes += line.len();
        waiting.lines.push_back(line);
        self.changed.notify_all();
        true
    }

    /// Nothing more goes out, and what waits is let go.
    fn close(&self) {
        let mut waiting = self.inner.lock().expect("queue lock");
        waiting.closed = true;
        waiting.lines.clear();
        waiting.bytes = 0;
        self.changed.notify_all();
    }

    /// The next line to write, once there is one; None once closed.
    fn next(&self) -> Option<Arc<str>> {
        let mut waiting = self.inner.lock().expect("queue lock");
        waiting.writing = false;
        self.changed.notify_all();
        loop {
            if waiting.closed {
                return None;
            }
            if let Some(line) = waiting.lines.pop_front() {
                waiting.bytes -= line.len();
                waiting.writing = true;
                return Some(line);
            }
            waiting = self.changed.wait(waiting).expect("queue lock");
        }
    }

    /// Whether nothing waits behind the line being written: the moment to
    /// flush.
    fn is_empty(&self) -> bool {
        self.inner.lock().expect("queue lock").lines.is_empty()
    }

    fn drained(&self, patience: Duration) -> bool {
        let waiting = self.inner.lock().expect("queue lock");
        let (waiting, _) = self
            .changed
            .wait_timeout_while(waiting, patience, |w| {
                !w.closed && (!w.lines.is_empty() || w.writing)
            })
            .expect("queue lock");
        waiting.lines.is_empty() && !waiting.writing
    }
}

/// A client's writer thread: writes what is queued until the queue closes
/// or a write fails, and in that case tells the hub the client is gone.
fn drain(hub: Weak<Hub>, id: ClientId, queue: Arc<Queue>, mut writer: Box<dyn Write + Send>) {
    while let Some(line) = queue.next() {
        let wrote = writer
            .write_all(line.as_bytes())
            .and_then(|()| writer.write_all(b"\n"))
            .and_then(|()| {
                if queue.is_empty() {
                    writer.flush()
                } else {
                    Ok(())
                }
            });
        if wrote.is_err() {
            if let Some(hub) = hub.upgrade() {
                hub.leave(id);
            }
            return;
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A client that never reads: every write blocks until it is let go,
    /// and fails then, as a write to a socket shut down would.
    #[derive(Clone, Default)]
    pub(crate) struct Stuck(Arc<(Mutex<bool>, Condvar)>);

    impl Stuck {
        pub(crate) fn let_go(&self) {
            *self.0 .0.lock().expect("stuck lock") = true;
            self.0 .1.notify_all();
        }

        pub(crate) fn closer(&self) -> Option<Closer> {
            let stuck = self.clone();
            Some(Box::new(move || stuck.let_go()))
        }

        /// Waits until it was let go, and says whether it was.
        pub(crate) fn let_gone(&self) -> bool {
            let (gone, changed) = &*self.0;
            let gone = gone.lock().expect("stuck lock");
            let (gone, _) = changed
                .wait_timeout_while(gone, Duration::from_secs(120), |gone| !*gone)
                .expect("stuck lock");
            *gone
        }
    }

    impl Write for Stuck {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            let (gone, changed) = &*self.0;
            let gone = gone.lock().expect("stuck lock");
            let _gone = changed.wait_while(gone, |gone| !*gone).expect("stuck lock");
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Stuck;
    use super::*;

    /// Lines written to a client, parsed, for a test to wait on.
    #[derive(Clone, Default)]
    struct Lines(Arc<(Mutex<Heard>, Condvar)>);

    #[derive(Default)]
    struct Heard {
        partial: Vec<u8>,
        lines: Vec<Value>,
    }

    impl Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let (heard, changed) = &*self.0;
            let mut heard = heard.lock().expect("lines lock");
            heard.partial.extend_from_slice(bytes);
            while let Some(at) = heard.partial.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = heard.partial.drain(..=at).collect();
                let value = serde_json::from_slice(&line[..at]).expect("a line of JSON");
                heard.lines.push(value);
            }
            changed.notify_all();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Lines {
        fn writer(&self) -> Box<dyn Write + Send> {
            Box::new(self.clone())
        }

        /// Waits until what was heard satisfies `done`, and hands it back.
        fn until(&self, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
            let (heard, changed) = &*self.0;
            let heard = heard.lock().expect("lines lock");
            let (heard, _) = changed
                .wait_timeout_while(heard, Duration::from_secs(120), |heard| !done(&heard.lines))
                .expect("lines lock");
            assert!(done(&heard.lines), "never came; heard {:#?}", heard.lines);
            heard.lines.clone()
        }

        fn now(&self) -> Vec<Value> {
            self.0 .0.lock().expect("lines lock").lines.clone()
        }
    }

    fn events(lines: &[Value]) -> Vec<&Value> {
        lines
            .iter()
            .filter(|line| line.get("seq").is_some())
            .collect()
    }

    fn seqs(lines: &[Value]) -> Vec<u64> {
        events(lines)
            .iter()
            .map(|line| line["seq"].as_u64().unwrap())
            .collect()
    }

    /// The bytes of every `pty_output` heard for `pty`, checked to follow
    /// on from one another, and the offset they start at.
    fn bytes_of(lines: &[Value], pty: &str) -> (Option<u64>, Vec<u8>) {
        let mut first = None;
        let mut all = Vec::new();
        for line in lines.iter().filter(|line| line["event"] == PTY_OUTPUT) {
            let payload = &line["payload"];
            if payload["id"] != pty {
                continue;
            }
            let offset = payload["offset"].as_u64().unwrap();
            let start = *first.get_or_insert(offset);
            assert_eq!(offset, start + all.len() as u64, "a gap in {lines:#?}");
            let (_, bytes) = crate::protocol::output_bytes(PTY_OUTPUT, payload).unwrap();
            all.extend(bytes);
        }
        (first, all)
    }

    #[test]
    fn every_client_hears_every_event_in_order_with_its_number() {
        let hub = Hub::new(Limits::default());
        let (one, two) = (Lines::default(), Lines::default());
        hub.connect(one.writer(), None, None);
        hub.connect(two.writer(), None, None);
        for n in 0..5 {
            hub.emit("tick", json!({ "n": n }));
        }
        for lines in [&one, &two] {
            let heard = lines.until(|lines| lines.len() == 5);
            assert_eq!(seqs(&heard), [1, 2, 3, 4, 5]);
            let ns: Vec<_> = heard
                .iter()
                .map(|line| line["payload"]["n"].clone())
                .collect();
            assert_eq!(ns, [0, 1, 2, 3, 4]);
            assert!(heard.iter().all(|line| line["event"] == "tick"));
        }
        assert_eq!(hub.latest(), 5);
    }

    #[test]
    fn each_client_keeps_the_protocol_its_own_hello_agreed() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Core::new(hub.clone());
        let (one, two) = (Lines::default(), Lines::default());
        let (a, _) = hub.connect(one.writer(), None, None);
        let (b, _) = hub.connect(two.writer(), None, None);
        let hello = |id, range: [u32; 2]| Request {
            id,
            method: "hello".into(),
            params: json!({ "protocol": range }),
        };
        hub.serve(&core, a, hello(1, [crate::protocol::PROTOCOL; 2]));
        // A range this core cannot meet is refused and agrees nothing.
        hub.serve(&core, b, hello(1, [u32::MAX; 2]));
        assert_eq!(hub.protocol(a), crate::protocol::PROTOCOL);
        assert_eq!(hub.protocol(b), 0);
        hub.leave(a);
        assert_eq!(hub.protocol(a), 0);
    }

    #[test]
    fn an_answer_goes_to_the_asker_alone_under_its_own_id() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Core::new(hub.clone());
        let (one, two) = (Lines::default(), Lines::default());
        let (a, _) = hub.connect(one.writer(), None, None);
        let (b, _) = hub.connect(two.writer(), None, None);
        // Both number from 1.
        let ping = |id| Request {
            id,
            method: "ping".into(),
            params: Value::Null,
        };
        hub.serve(&core, a, ping(1));
        hub.serve(&core, b, ping(1));
        hub.serve(
            &core,
            b,
            Request {
                id: 2,
                method: "no_such_thing".into(),
                params: Value::Null,
            },
        );
        hub.emit("after", json!(null));
        let answers = |lines: &[Value]| -> Vec<Value> {
            lines
                .iter()
                .filter(|line| line.get("id").is_some())
                .cloned()
                .collect()
        };
        let heard_one = one.until(|lines| lines.iter().any(|l| l["event"] == "after"));
        let heard_two = two.until(|lines| lines.iter().any(|l| l["event"] == "after"));
        let one_answers = answers(&heard_one);
        assert_eq!(one_answers.len(), 1, "{heard_one:#?}");
        assert_eq!(one_answers[0]["id"], 1);
        assert!(one_answers[0]["result"]["version"].is_string());
        let two_answers = answers(&heard_two);
        assert_eq!(two_answers.len(), 2, "{heard_two:#?}");
        assert_eq!(two_answers[0]["id"], 1);
        assert_eq!(two_answers[1]["id"], 2);
        assert!(two_answers[1]["error"]
            .as_str()
            .unwrap()
            .contains("no_such_thing"));
    }

    #[test]
    fn a_client_that_never_reads_is_cut_off_and_the_others_go_on() {
        let hub = Hub::new(Limits {
            queue_bytes: 4096,
            ..Limits::default()
        });
        let stuck = Stuck::default();
        let lines = Lines::default();
        let (dead, _) = hub.connect(Box::new(stuck.clone()), stuck.closer(), None);
        let (alive, _) = hub.connect(lines.writer(), None, None);
        // Each event waits for the reading client to have it, so its queue
        // never holds more than one while the stuck one's fills.
        for n in 0..200 {
            hub.emit("tick", json!({ "n": n, "pad": "x".repeat(64) }));
            lines.until(|lines| lines.len() == n + 1);
        }
        assert_eq!(seqs(&lines.now()), (1..=200).collect::<Vec<_>>());
        assert!(
            stuck.let_gone(),
            "the stuck client's transport was never closed"
        );
        assert_eq!(hub.attached(), 1);
        assert!(!hub.flush(dead, Duration::ZERO));
        assert!(hub.flush(alive, Duration::from_secs(120)));
        assert_eq!(hub.empty_since(), None);
    }

    #[test]
    fn a_client_whose_writes_fail_leaves() {
        let hub = Hub::new(Limits::default());
        let stuck = Stuck::default();
        stuck.let_go();
        hub.connect(Box::new(stuck), None, None);
        hub.emit("tick", json!(null));
        let deadline = Instant::now() + Duration::from_secs(120);
        while hub.attached() > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.attached(), 0);
        assert!(hub.empty_since().is_some());
    }

    #[test]
    fn a_client_resuming_hears_what_it_missed_first_then_what_is_live() {
        let hub = Hub::new(Limits::default());
        for n in 1..=5 {
            hub.emit("tick", json!({ "n": n }));
        }
        let lines = Lines::default();
        let (_, replay) = hub.connect(lines.writer(), None, Some(2));
        assert_eq!(replay, Replay::Tail { events: 3 });
        hub.emit("tick", json!({ "n": 6 }));
        let heard = lines.until(|lines| lines.len() == 4);
        assert_eq!(seqs(&heard), [3, 4, 5, 6]);

        // Caught up to the latest, there is nothing to replay and nothing
        // is missed.
        let level = Lines::default();
        let (_, replay) = hub.connect(level.writer(), None, Some(hub.latest()));
        assert_eq!(replay, Replay::Tail { events: 0 });
        hub.emit("tick", json!({ "n": 7 }));
        assert_eq!(seqs(&level.until(|lines| lines.len() == 1)), [7]);
    }

    #[test]
    fn a_replay_past_what_the_log_holds_is_refused() {
        // Room for about three events.
        let line = r#"{"event":"tick","payload":{"n":1},"seq":1}"#.len();
        let hub = Hub::new(Limits {
            log_bytes: line * 3 + 2,
            ..Limits::default()
        });
        for n in 1..=10 {
            hub.emit("tick", json!({ "n": n }));
        }
        let lines = Lines::default();
        let (_, replay) = hub.connect(lines.writer(), None, Some(2));
        assert_eq!(replay, Replay::Refused);
        // The oldest it still holds is replayed from.
        let (_, replay) = hub.connect(Lines::default().writer(), None, Some(7));
        assert_eq!(replay, Replay::Tail { events: 3 });
        // A number this hub never gave, as another instance's would be.
        let (_, replay) = hub.connect(Lines::default().writer(), None, Some(11));
        assert_eq!(replay, Replay::Refused);
        // Refused, it hears what is live all the same.
        hub.emit("tick", json!({ "n": 11 }));
        assert_eq!(seqs(&lines.until(|lines| !lines.is_empty())), [11]);
    }

    #[test]
    fn an_event_older_than_the_log_keeps_is_not_replayed() {
        let hub = Hub::new(Limits {
            log_age: Duration::ZERO,
            ..Limits::default()
        });
        hub.emit("tick", json!(null));
        hub.emit("tick", json!(null));
        let (_, replay) = hub.connect(Lines::default().writer(), None, Some(1));
        assert_eq!(replay, Replay::Refused);
        let (_, replay) = hub.connect(Lines::default().writer(), None, Some(2));
        assert_eq!(replay, Replay::Tail { events: 0 });
    }

    #[test]
    fn a_hub_with_no_log_serves_one_client_live() {
        let hub = Hub::new(Limits {
            log_bytes: 0,
            ..Limits::default()
        });
        let lines = Lines::default();
        hub.connect(lines.writer(), None, None);
        hub.emit("tick", json!(null));
        assert_eq!(seqs(&lines.until(|lines| lines.len() == 1)), [1]);
        let (_, replay) = hub.connect(Lines::default().writer(), None, Some(0));
        assert_eq!(replay, Replay::Refused);
    }

    #[test]
    fn who_is_there_is_counted_and_since_when_nobody_is() {
        let hub = Hub::new(Limits::default());
        let made = hub.empty_since().expect("empty from the start");
        assert_eq!(hub.attached(), 0);
        let (a, _) = hub.connect(Lines::default().writer(), None, None);
        let (b, _) = hub.connect(Lines::default().writer(), None, None);
        assert_eq!(hub.attached(), 2);
        assert_eq!(hub.empty_since(), None);
        hub.leave(a);
        assert_eq!(hub.attached(), 1);
        assert_eq!(hub.empty_since(), None);
        hub.leave(b);
        hub.leave(b);
        assert_eq!(hub.attached(), 0);
        assert!(hub.empty_since().expect("empty again") >= made);
    }

    #[test]
    fn a_ring_keeps_the_latest_bytes_with_their_offsets() {
        let hub = Hub::new(Limits {
            ring_bytes: 8,
            ..Limits::default()
        });
        let spawner = Lines::default();
        let (a, _) = hub.connect(spawner.writer(), None, None);
        hub.open_ring("pty-x", a);
        hub.output("pty-x", b"hello ");
        hub.output("pty-x", b"world");
        // The spawner hears every byte, from offset 0.
        let heard = spawner.until(|lines| lines.len() == 2);
        assert_eq!(
            bytes_of(&heard, "pty-x"),
            (Some(0), b"hello world".to_vec())
        );

        // The ring holds the last eight: "lo world", from offset 3.
        let late = Lines::default();
        let (b, _) = hub.connect(late.writer(), None, None);
        assert_eq!(
            hub.attach(b, "pty-x", 5).unwrap(),
            Attached {
                from: 5,
                truncated: false
            }
        );
        hub.output("pty-x", b"!");
        let heard = late.until(|lines| bytes_of(lines, "pty-x").1.ends_with(b"!"));
        assert_eq!(bytes_of(&heard, "pty-x"), (Some(5), b" world!".to_vec()));

        // Asked for what the ring no longer holds, it sends from its start.
        let truncated = Lines::default();
        let (c, _) = hub.connect(truncated.writer(), None, None);
        assert_eq!(
            hub.attach(c, "pty-x", 0).unwrap(),
            Attached {
                from: 4,
                truncated: true
            }
        );
        let heard = truncated.until(|lines| !lines.is_empty());
        assert_eq!(bytes_of(&heard, "pty-x"), (Some(4), b"o world!".to_vec()));

        // An offset past the end, as another instance's would be, likewise.
        let ahead = Lines::default();
        let (d, _) = hub.connect(ahead.writer(), None, None);
        assert!(hub.attach(d, "pty-x", 99).unwrap().truncated);

        // At the end exactly, nothing is resent and what comes next is.
        let level = Lines::default();
        let (e, _) = hub.connect(level.writer(), None, None);
        assert_eq!(
            hub.attach(e, "pty-x", 12).unwrap(),
            Attached {
                from: 12,
                truncated: false
            }
        );
        hub.output("pty-x", b"?");
        let heard = level.until(|lines| !lines.is_empty());
        assert_eq!(bytes_of(&heard, "pty-x"), (Some(12), b"?".to_vec()));

        assert!(hub.attach(e, "pty-nope", 0).is_err());
    }

    #[test]
    fn only_attached_clients_hear_a_pty_and_its_end_drops_the_ring() {
        let hub = Hub::new(Limits::default());
        let (spawner, other) = (Lines::default(), Lines::default());
        let (a, _) = hub.connect(spawner.writer(), None, None);
        hub.connect(other.writer(), None, None);
        hub.open_ring("pty-y", a);
        hub.output("pty-y", b"bytes");
        hub.emit(
            crate::pty::SESSION_ENDED,
            json!({ "id": "pty-y", "code": 0, "clean": true }),
        );
        let heard = other.until(|lines| lines.len() == 1);
        assert_eq!(heard[0]["event"], crate::pty::SESSION_ENDED);
        let heard = spawner.until(|lines| lines.len() == 2);
        assert_eq!(heard[0]["event"], PTY_OUTPUT);
        assert!(hub.attach(a, "pty-y", 0).is_err());
        // Bytes the reader had in hand as the end was told go nowhere.
        hub.output("pty-y", b"late");
        hub.emit("after", json!(null));
        assert_eq!(spawner.until(|lines| lines.len() == 3)[2]["event"], "after");
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_spawned_by_one_client_is_attached_by_another_through_a_request() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Core::new(hub.clone());
        let (spawner, watcher) = (Lines::default(), Lines::default());
        let (a, _) = hub.connect(spawner.writer(), None, None);
        let (b, _) = hub.connect(watcher.writer(), None, None);
        hub.serve(
            &core,
            a,
            Request {
                id: 1,
                method: "pty_shell".into(),
                params: json!({"project": "/tmp", "cols": 80, "rows": 24}),
            },
        );
        let heard = spawner.until(|lines| lines.iter().any(|line| line["id"] == 1));
        let pty = heard.iter().find(|line| line["id"] == 1).unwrap()["result"]
            .as_str()
            .unwrap_or_else(|| panic!("pty_shell answered {heard:#?}"))
            .to_string();
        hub.serve(
            &core,
            a,
            Request {
                id: 2,
                method: "pty_write".into(),
                params: json!({"id": pty, "data": "echo marker-$((40+2))\n"}),
            },
        );
        let text = |lines: &[Value]| String::from_utf8_lossy(&bytes_of(lines, &pty).1).to_string();
        let mine = spawner.until(|lines| text(lines).contains("marker-42"));
        assert_eq!(bytes_of(&mine, &pty).0, Some(0));
        // The watcher heard none of it until it attached, and then all of it.
        assert!(bytes_of(&watcher.now(), &pty).1.is_empty());
        hub.serve(
            &core,
            b,
            Request {
                id: 1,
                method: PTY_ATTACH.into(),
                params: json!({ "id": pty, "from": 0 }),
            },
        );
        let theirs = watcher.until(|lines| lines.iter().any(|line| line["id"] == 1));
        let answer = theirs.iter().find(|line| line["id"] == 1).unwrap();
        assert_eq!(answer["result"], json!({ "from": 0, "truncated": false }));
        assert!(text(&theirs).contains("marker-42"), "{theirs:#?}");
        hub.serve(
            &core,
            b,
            Request {
                id: 2,
                method: "pty_kill".into(),
                params: json!({ "id": pty }),
            },
        );
        for lines in [&spawner, &watcher] {
            lines.until(|lines| {
                lines.iter().any(|line| {
                    line["event"] == crate::pty::SESSION_ENDED && line["payload"]["id"] == pty
                })
            });
        }
    }
}
