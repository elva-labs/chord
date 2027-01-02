//! One core, any number of clients.
//!
//! The hub is the core's [`Sink`] where more than one window, or one that
//! comes and goes, talks to it. Each client is a writer the hub never waits
//! on: what goes to it is put in its queue, and a thread of its own drains
//! the queue to the writer. A client with as many events waiting as the
//! limit is cut off, so a client that stops reading never holds up an agent.
//!
//! Answers go to the client that asked, under the id it gave, so clients
//! number their requests as they like. An answer is of any size, and a
//! client may ask for many at once, so answers never count towards what
//! cuts a client off: past the limit, the thread that carried out the
//! request waits for room, and the client is cut off only once it has taken
//! nothing for a while. Events go to the clients that follow them, each with
//! the next sequence number, and the latest of them are kept in a bounded
//! log a client can be replayed from. A pty's bytes go into a ring of its
//! latest output with their running offset, and from there to the clients
//! attached to that pty: its spawner, and any that asked with `pty_attach`.
//! A client whose queue is above a mark stops being sent a pty's bytes and
//! is sent them from the ring once it has drained. A pty's bytes never take
//! a queue past half its limit, so terminal output never cuts a client off
//! and never waits for one.
//!
//! A ring starts at a clean point of the pty's output: between escape
//! sequences and whole UTF-8 characters. A tracker reads every byte the ring
//! drops, so it knows the terminal modes set before the ring's start: the
//! alternate screen, mouse tracking, bracketed paste and the like. A client
//! sent bytes from a point later than it asked for is told so with
//! `truncated`, and with the escape sequences that put a reset terminal into
//! those modes as `restore`, which is left out where all are at their
//! defaults.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::caller::By;
use crate::events::{Output, Sink};
use crate::protocol::{agreed, dispatch_by, Message, Request, PTY_OUTPUT};
use crate::vt::Vt;
use crate::Core;

/// The request that attaches a client to a pty's output.
pub const PTY_ATTACH: &str = "pty_attach";

/// The most of a pty's ring sent in one `pty_output` event.
const REPLAY_PIECE: usize = 64 * 1024;

/// The most bytes skipped past a cut to reach a clean point. An escape
/// sequence that has not ended by then is taken to have.
const CLEAN_REACH: usize = 4096;

/// How much the hub keeps, and how much it lets wait for a client.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most the event log holds, counted in the bytes of its lines.
    /// Zero keeps no log.
    pub log_bytes: usize,
    /// How long an event stays in the log.
    pub log_age: Duration,
    /// The most of a pty's latest output its ring holds. A ring that holds
    /// less than that starts at the first clean point after the cut.
    pub ring_bytes: usize,
    /// The most events that may wait for one client before it is cut off,
    /// and the most answers before the next one waits for room. A pty's
    /// bytes are held back from a client while a quarter of this waits,
    /// and sent from the ring once an eighth or less does. Where a pty ends,
    /// what was held back goes out up to half of this, and the oldest of it
    /// is skipped where more would not fit.
    pub queue_bytes: usize,
    /// How long an answer waits for room while the client takes nothing
    /// at all, before the client is cut off.
    pub answer_patience: Duration,
    /// How long a client that left keeps the calls it carries out before
    /// they go to another: long enough for it to connect again, as after
    /// a network drop or waking from sleep.
    pub handover_grace: Duration,
}

impl Limits {
    /// Above this much waiting, a client is sent no more of a pty's bytes.
    fn pty_high(&self) -> usize {
        self.queue_bytes / 4
    }

    /// At or below this much waiting, a client held back is sent the rest.
    fn pty_low(&self) -> usize {
        self.queue_bytes / 8
    }

    /// The most a pty's end lets wait with what it sends of the bytes held
    /// back, leaving the rest of the limit to events.
    fn pty_end(&self) -> usize {
        self.queue_bytes / 2
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            log_bytes: 4 * 1024 * 1024,
            log_age: Duration::from_secs(10 * 60),
            ring_bytes: 1024 * 1024,
            queue_bytes: 16 * 1024 * 1024,
            answer_patience: Duration::from_secs(2 * 60),
            handover_grace: Duration::from_secs(45),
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

/// How a client joined: what it was replayed, the number of the latest
/// event as it joined, the ptys running then, each with the offsets its
/// ring holds, and the clients there with it among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub replay: Replay,
    pub latest: u64,
    pub ptys: Vec<PtyAt>,
    pub requested_stops: Vec<String>,
    pub clients: Vec<Present>,
}

/// Each client it names is a [`Present`].
pub use chord_link::protocol::CLIENTS;

/// The calls an agent makes that one window carries out: a conductor's,
/// a browser's and a settings call. Each goes to every client with the
/// client id of the one to carry it out as `conductor`: the client that
/// started the calling session, or while that one is not there, the one
/// there longest. The others show it as done there.
const CONDUCTED: &[&str] = &[
    crate::show::CONDUCT_REQUEST,
    crate::show::BROWSER_REQUEST,
    crate::show::SETTINGS_REQUEST,
];

/// The answers to [`CONDUCTED`] calls, which only the conductor gives.
const CONDUCT_ANSWERS: &[&str] = &["conduct_answer", "browser_answer", "settings_answer"];

/// The method a conductor calls, and the event every client hears, when
/// a call it carries out puts a question to the user or has it answered:
/// `{ id, asking, conductor, session }`.
pub const CONDUCT_ASKING: &str = "conduct_asking";

/// The event that says the size a pty runs at and the client whose
/// window set it: `{ id, cols, rows, by }`. A pty has one size: that of
/// the window that last typed in it or was clicked in it.
pub const PTY_SIZED: &str = "pty_sized";

/// How long a call with no deadline is kept open with no answer.
const OPEN_KEPT: Duration = Duration::from_secs(60 * 60);

/// How long a client that left still counts as there, so that one that
/// connects again at once, as a reconnect does, never seems to have gone.
const LEAVING_GRACE: Duration = Duration::from_secs(1);

/// What a client's hello said of it.
#[derive(Debug, Clone, Default)]
pub struct Hello {
    /// The protocol it agreed, 0 for none.
    pub protocol: u32,
    /// Who it said it is.
    pub who: By,
    /// Whether it carries out only the calls that name it conductor.
    pub conducts: bool,
    pub phone_list: bool,
    pub watch: bool,
    pub pieces: HashMap<String, u64>,
}

/// A client that is there, by the id its hello gave: the name of its
/// computer as last given, and since when it has been there, in
/// milliseconds since the Unix epoch. Several connections of one id are
/// one client, there since the first of them. A client whose hello gave no
/// id is not listed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Present {
    pub client: String,
    pub label: String,
    pub since: u64,
    /// The hub's number for its first connection, which orders clients
    /// there since the same millisecond.
    #[serde(skip)]
    first: ClientId,
    /// Whether its hello said it carries out only the calls that name it
    /// conductor, which a client may be named only then.
    #[serde(skip)]
    conducts: bool,
}

/// A running pty and the offsets of the first byte its ring holds and of
/// the next it writes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PtyAt {
    pub id: String,
    pub start: u64,
    pub end: u64,
}

/// What `pty_attach` answers: where the bytes sent start, whether that is
/// later than the offset asked for because the ring no longer held it, and
/// how the pty ended where it has: the payload of its end event, less the
/// id, sent nowhere again since that event went out before this attach.
#[derive(Debug, Clone, PartialEq)]
pub struct Attached {
    pub from: u64,
    pub truncated: bool,
    pub ended: Option<Value>,
}

pub struct Hub {
    limits: Limits,
    project_watch: std::sync::Once,
    state: Mutex<State>,
    /// Held from working out the files to watch or a pty's size under the
    /// state lock until the core has them, so what is applied last is what
    /// was worked out last. Taken before the state lock, never under it.
    applying: Mutex<()>,
    /// What each start said of what it started, once the core is made.
    starts: std::sync::OnceLock<Arc<crate::running::Running>>,
    /// The core the hub serves, for what it does once a client has gone.
    core: std::sync::OnceLock<Weak<Core>>,
    /// The hub itself, for the threads and pty outputs it hands out.
    me: Weak<Hub>,
    /// The window of the machine the hub serves, where that is a desktop:
    /// who it is, which carries out every conducted call, and where the
    /// events the hub makes itself go besides its clients.
    here: std::sync::OnceLock<Here>,
}

/// The desktop's own window, which is no client of the hub: it calls the
/// core directly and hears the core's events from its own sink.
struct Here {
    who: By,
    events: Arc<dyn Sink>,
}

struct State {
    clients: HashMap<ClientId, Client>,
    next_client: ClientId,
    /// The number the next event gets; the first is 1.
    next_seq: u64,
    /// The latest events, numbered with no gaps between them.
    log: VecDeque<Logged>,
    /// Sequence of the last turn end or question for each live run.
    last_news: HashMap<String, u64>,
    /// Requested ends and the last news before each, beyond the replay log.
    requested_stops: VecDeque<(String, u64)>,
    log_bytes: usize,
    /// Last piece evicted per run, kept until the run's end is evicted.
    evicted_piece: HashMap<String, u64>,
    rings: HashMap<String, Ring>,
    /// When the last client left, or the hub was made, while nobody is
    /// attached.
    empty_since: Option<Instant>,
    /// Each client id whose last connection left within the grace, with
    /// when it left and what it was listed as.
    leaving: HashMap<String, (Instant, Present)>,
    /// The clients last told, which a change is told against.
    told: Vec<Present>,
    /// Each client id none of whose connections is left, with when the
    /// last of them went, until it comes back or the handover grace ends.
    away: HashMap<String, Instant>,
    /// The [`CONDUCTED`] calls not answered yet, by id.
    open: HashMap<String, Open>,
    /// The files each client's viewer shows, by the client's key.
    watched: HashMap<String, Vec<std::path::PathBuf>>,
    /// Each pty's sizes, one per client that measured it, by pty.
    sizes: HashMap<String, Sizes>,
}

/// The sizes the clients' windows want a pty at, and whose it runs at.
#[derive(Default)]
struct Sizes {
    each: HashMap<String, Size>,
    /// The key of the client whose size the pty runs at.
    active: Option<String>,
}

struct Size {
    cols: u16,
    rows: u16,
    /// When the client last typed in it or clicked it, or measured it.
    at: Instant,
    who: By,
}

#[derive(Deserialize)]
struct ResizeParams {
    id: String,
    cols: u16,
    rows: u16,
    /// Whether the window typed in it or was clicked in it; a window that
    /// says nothing of it is taken as one that did.
    #[serde(default)]
    active: Option<bool>,
}

#[derive(Deserialize)]
struct ShownParams {
    #[serde(default)]
    files: Vec<std::path::PathBuf>,
}

/// What the hub keys a client's own state by: its id, so a reconnect keeps
/// it, or for a client with none, its connection.
fn key_of(client: &Client) -> String {
    if client.who.client.is_empty() {
        format!("#{}", client.id)
    } else {
        client.who.client.clone()
    }
}

/// A [`CONDUCTED`] call not answered yet.
struct Open {
    event: String,
    payload: Value,
    /// The client id carrying it out, empty while nobody is there.
    conductor: String,
    /// Past this, in milliseconds since the epoch, nobody reads its answer.
    deadline: Option<u64>,
    at: Instant,
}

struct Client {
    shown: Option<HashSet<String>>,
    streams: HashMap<String, Stream>,
    /// Concurrent snapshot requests for this reader, by run.
    snapshots: HashMap<String, usize>,
    /// Last subscription request and the only journal this link follows.
    presentation: Option<(u64, Option<String>)>,
    phone_list: bool,
    watch: bool,
    queue: Arc<Queue>,
    closer: Option<Closer>,
    end_reports: Option<Closer>,
    end_media: Option<Closer>,
    /// The protocol this client's hello agreed, 0 until one has.
    protocol: u32,
    /// Who the client's hello said it is, empty until one has.
    who: By,
    /// Whether its hello said it carries out only the calls that name it
    /// conductor. One that did not is never named, and while a call names
    /// a conductor it is not told of it, since it would carry it out too.
    conducts: bool,
    /// When it joined, in milliseconds since the Unix epoch.
    since: u64,
    /// The hub's number for it.
    id: ClientId,
}

// The first piece establishes the block and activity. Adjacent pieces
// for the same block can travel as one with the last piece's sequence.
struct Stream {
    due: Option<Instant>,
    payload: Value,
    seq: u64,
    field: &'static str,
    text: String,
}

impl Stream {
    fn flush(&mut self, queue: &Queue, limit: usize) -> bool {
        if self.text.is_empty() {
            return true;
        }
        self.due = None;
        self.payload[self.field] = Value::String(std::mem::take(&mut self.text));
        let line = json!({"event": crate::integrated::INTEGRATED_EVENT, "payload": self.payload, "seq": self.seq});
        self.payload[self.field] = Value::Null;
        queue.put(line.to_string().into(), limit)
    }
}

impl Client {
    fn hidden(&self, id: &str) -> bool {
        self.shown.as_ref().is_some_and(|ids| !ids.contains(id))
    }

    fn hidden_event(
        &mut self,
        id: &str,
        body: &Value,
        seq: u64,
        line: &Arc<str>,
        limit: usize,
    ) -> bool {
        let piece = chord_link::protocol::stream_piece(body);
        if let Some(stream) = self.streams.get_mut(id) {
            let last = &stream.payload;
            if piece.is_some()
                && body["type"] == last["type"]
                && body["parent"] == last["parent"]
                && body["block"] == last["block"]
                && body["call"] == last["call"]
                && body["command"] == last["command"]
            {
                stream.text.push_str(body[stream.field].as_str().unwrap());
                stream.payload["seq"] = body["seq"].clone();
                stream.seq = seq;
                if stream.text.len() >= REPLAY_PIECE {
                    return stream.flush(&self.queue, limit);
                }
                if stream.due.is_none() && !stream.text.is_empty() {
                    let due = Instant::now() + Duration::from_secs(60);
                    stream.due = Some(due);
                    self.queue.wake_at(due);
                }
                return true;
            }
            // The final text replaces every earlier piece of this block.
            let whole = body["done"] == true
                && matches!(body["type"].as_str(), Some("text" | "thinking"))
                && body["text"].is_string()
                && last["block"].is_string()
                && body["block"] == last["block"]
                && body["parent"] == last["parent"];
            if !whole && !stream.flush(&self.queue, limit) {
                return false;
            }
            self.streams.remove(id);
        }
        if let Some(field) = piece {
            if self.streams.len() < 128 && line.len() <= REPLAY_PIECE {
                let mut payload = body.clone();
                payload[field] = Value::Null;
                self.streams.insert(
                    id.to_owned(),
                    Stream {
                        due: None,
                        payload,
                        seq,
                        field,
                        text: String::new(),
                    },
                );
            }
        }
        self.queue.put(Arc::clone(line), limit)
    }
}

#[derive(Clone, Copy)]
enum Audience {
    Desktop,
    All,
    Lists,
    Watchers,
}
impl Audience {
    fn takes(self, watch: bool, phone: bool) -> bool {
        match self {
            Self::Desktop => !phone && !watch,
            Self::All => !watch,
            Self::Lists => true,
            Self::Watchers => watch,
        }
    }
}

enum StreamChange {
    Piece(String),
    End(String),
    Other,
}

struct Logged {
    stream: StreamChange,
    audience: Audience,
    phone: Option<Arc<str>>,
    seq: u64,
    at: Instant,
    line: Arc<str>,
    /// A call that names its conductor, which only clients that conduct
    /// are told of.
    withheld: bool,
    /// One-shot plugin events can be claimed by one replay only.
    delivery: Delivery,
}

#[derive(Clone)]
enum Delivery {
    All,
    One {
        connection: ClientId,
        client: String,
        until: Option<Instant>,
    },
    Waiting,
    Done,
}

impl State {
    fn record_news(&mut self, event: &str, payload: &Value, run: Option<&str>, seq: u64) {
        if event == crate::SESSION_IDENTIFIED {
            if let Some(ring) = payload["ptyId"]
                .as_str()
                .and_then(|id| self.rings.get_mut(id))
            {
                ring.conversation = payload["sessionId"].as_str().map(str::to_owned);
            }
        } else if event == crate::activity::SESSION_EVENT {
            if let Some(session) = payload["sessionId"].as_str() {
                for (id, ring) in &mut self.rings {
                    if ring.conversation.as_deref() != Some(session) || !ring.accepts_news() {
                        continue;
                    }
                    ring.hooked = true;
                    match payload["kind"].as_str() {
                        Some("prompt" | "delegated") => ring.working = true,
                        Some("idle") if !ring.working => continue,
                        Some("stop" | "failed" | "permission" | "idle") => {
                            ring.working = false;
                            self.last_news.insert(id.clone(), seq);
                        }
                        _ => {}
                    }
                }
            }
        } else if event == crate::sessions_held::SESSIONS_HELD {
            // Without hooks the window infers turns from terminal output.
            // Only a live run going quiet can finish one.
            for row in payload["rows"].as_array().into_iter().flatten() {
                let (Some(id), Some(running)) = (row["run"].as_str(), row["running"].as_bool())
                else {
                    continue;
                };
                let Some(ring) = self.rings.get_mut(id) else {
                    continue;
                };
                if row["terminal"] != true || ring.hooked || !ring.accepts_news() {
                    continue;
                }
                if ring.working && !running {
                    self.last_news.insert(id.to_owned(), seq);
                }
                ring.working = running && row["waits"].is_null();
            }
        }
        if let Some(id) = run {
            // A stop can itself produce a final turnEnded.
            if payload["stopped"] != true
                && matches!(
                    payload["type"].as_str(),
                    Some("turnEnded" | "permissionAsked" | "questionAsked")
                )
            {
                self.last_news.insert(id.to_owned(), seq);
            }
        }
        if event == crate::pty::SESSION_ENDED || (run.is_some() && payload["type"] == "ended") {
            if let Some(id) = payload["id"].as_str() {
                let news = self.last_news.remove(id).unwrap_or_default();
                if payload["stopped"] == true {
                    self.requested_stops.push_back((id.to_owned(), news));
                    if self.requested_stops.len() > 1024 {
                        self.requested_stops.pop_front();
                    }
                }
            }
        }
    }
}

impl Hub {
    pub fn new(limits: Limits) -> Arc<Hub> {
        Arc::new_cyclic(|me| Hub {
            limits,
            project_watch: std::sync::Once::new(),
            state: Mutex::new(State {
                clients: HashMap::new(),
                next_client: 1,
                next_seq: 1,
                log: VecDeque::new(),
                last_news: HashMap::new(),
                requested_stops: VecDeque::new(),
                log_bytes: 0,
                evicted_piece: HashMap::new(),
                rings: HashMap::new(),
                empty_since: Some(Instant::now()),
                leaving: HashMap::new(),
                told: Vec::new(),
                away: HashMap::new(),
                open: HashMap::new(),
                watched: HashMap::new(),
                sizes: HashMap::new(),
            }),
            applying: Mutex::new(()),
            starts: std::sync::OnceLock::new(),
            core: std::sync::OnceLock::new(),
            me: me.clone(),
            here: std::sync::OnceLock::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("hub lock")
    }

    fn apply(&self) -> std::sync::MutexGuard<'_, ()> {
        self.applying
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Gives the hub the core it serves: what each start said of what it
    /// started, by which it finds the client that started a calling
    /// session, and the core itself, for what a client leaving undoes.
    pub fn know_core(&self, core: &Arc<Core>) {
        let _ = self.starts.set(core.starts());
        let _ = self.core.set(Arc::downgrade(core));
        core.knows_itself();
    }

    /// Names the window of the desktop the hub serves, `who`, the
    /// conductor of every call: a client never carries one out. The events
    /// the hub makes itself, which clients are there, a terminal's size and
    /// a question put to the user, go to `events` as well as to the
    /// clients. The first one named is the one kept.
    pub fn conduct_here(&self, who: By, events: Arc<dyn Sink>) {
        let _ = self.here.set(Here { who, events });
    }

    /// The client id of the desktop's window, where the hub serves one.
    fn here_id(&self) -> Option<&str> {
        self.here.get().map(|here| here.who.client.as_str())
    }

    /// An event the hub makes itself: to every client, and to the
    /// desktop's window.
    fn tell(&self, event: &str, payload: Value) {
        if let Some(here) = self.here.get() {
            here.events.emit(event, payload.clone());
        }
        self.publish(event, payload);
    }

    // A project close can write to a plugin pipe. Do that away from the
    // thread delivering an event, including when it cuts a slow reader.
    fn watch_project_reports(&self) {
        let Some(core) = self.core.get() else { return };
        self.project_watch.call_once(|| {
            let (hub, core) = (self.me.clone(), core.clone());
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(60));
                let (Some(hub), Some(core)) = (hub.upgrade(), core.upgrade()) else {
                    break;
                };
                let now = Instant::now();
                let present = hub
                    .lock()
                    .clients
                    .values()
                    .map(|c| (c.id, c.who.client.clone()))
                    .collect();
                core.expire_projects(now, present);
            });
        });
    }

    /// Keeps the files `client`'s viewer shows and watches every client's.
    fn watch_shown(&self, core: &Core, client: ClientId, params: Value) -> Result<Value, String> {
        let shown: ShownParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        let _applying = self.apply();
        let union = {
            let mut state = self.lock();
            let Some(key) = state.clients.get(&client).map(key_of) else {
                return Ok(Value::Null);
            };
            state.watched.insert(key, shown.files);
            watched_union(&state)
        };
        core.watch_shown(&union);
        Ok(Value::Null)
    }

    /// Keeps the size `client`'s window wants a pty at. One that typed in
    /// it or was clicked in it sets the pty's size; one that only measured
    /// it sets it only where no other window has. Answers with the size the
    /// pty runs at and who set it, so a window that only measured learns
    /// it is drawn at another's.
    fn pty_resize(&self, core: &Core, client: ClientId, params: Value) -> Result<Value, String> {
        let asked: ResizeParams = serde_json::from_value(params).map_err(|e| e.to_string())?;
        let Some((key, who)) = self
            .lock()
            .clients
            .get(&client)
            .map(|c| (key_of(c), c.who.clone()))
        else {
            return Ok(Value::Null);
        };
        self.resize_as(core, key, who, asked)
    }

    /// Keeps the size the desktop's own window wants a pty at, by the
    /// same rule as a client's, and answers as `pty_resize` does. Sizes it
    /// outright where the hub serves no window.
    pub fn resize_here(
        &self,
        core: &Core,
        id: &str,
        cols: u16,
        rows: u16,
        active: bool,
    ) -> Result<Value, String> {
        let Some(here) = self.here.get() else {
            core.pty_resize(id, cols, rows)?;
            return Ok(Value::Null);
        };
        let asked = ResizeParams {
            id: id.to_string(),
            cols,
            rows,
            active: Some(active),
        };
        self.resize_as(core, here.who.client.clone(), here.who.clone(), asked)
    }

    fn resize_as(
        &self,
        core: &Core,
        key: String,
        who: By,
        asked: ResizeParams,
    ) -> Result<Value, String> {
        let _applying = self.apply();
        let (applied, runs) = {
            let mut state = self.lock();
            let sizes = state.sizes.entry(asked.id.clone()).or_default();
            sizes.each.insert(
                key.clone(),
                Size {
                    cols: asked.cols,
                    rows: asked.rows,
                    at: Instant::now(),
                    who: who.clone(),
                },
            );
            let takes = asked.active.unwrap_or(true)
                || sizes.active.is_none()
                || sizes.active.as_deref() == Some(key.as_str());
            if takes {
                sizes.active = Some(key);
            }
            let runs = sizes
                .active
                .as_ref()
                .and_then(|key| sizes.each.get(key))
                .map(|size| json!({ "cols": size.cols, "rows": size.rows, "by": size.who }));
            (takes.then_some(who), runs)
        };
        if let Some(who) = applied {
            core.pty_resize(&asked.id, asked.cols, asked.rows)?;
            self.tell(
                PTY_SIZED,
                json!({ "id": asked.id, "cols": asked.cols, "rows": asked.rows, "by": who }),
            );
        }
        Ok(runs.unwrap_or(Value::Null))
    }

    /// Lets go of what clients no longer there held: the files they
    /// watched, and their sizes of each pty, where a pty that ran at one
    /// goes to the size of the window that set one latest.
    fn forget_gone(&self) {
        let _applying = self.apply();
        let (union, resized) = {
            let mut state = self.lock();
            let mut there: Vec<String> = state.clients.values().map(key_of).collect();
            there.extend(state.leaving.keys().cloned());
            there.extend(self.here_id().map(str::to_string));
            let before = state.watched.len();
            state.watched.retain(|key, _| there.contains(key));
            let union = (state.watched.len() != before).then(|| watched_union(&state));
            let mut resized = Vec::new();
            for (pty, sizes) in state.sizes.iter_mut() {
                sizes.each.retain(|key, _| there.contains(key));
                let gone = sizes
                    .active
                    .as_ref()
                    .is_some_and(|active| !sizes.each.contains_key(active));
                if !gone {
                    continue;
                }
                sizes.active = sizes
                    .each
                    .iter()
                    .max_by_key(|(_, size)| size.at)
                    .map(|(key, _)| key.clone());
                if let Some(size) = sizes.active.as_ref().and_then(|key| sizes.each.get(key)) {
                    resized.push((pty.clone(), size.cols, size.rows, size.who.clone()));
                }
            }
            (union, resized)
        };
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        if let Some(union) = union {
            core.watch_shown(&union);
        }
        for (pty, cols, rows, who) in resized {
            if core.pty_resize(&pty, cols, rows).is_ok() {
                self.tell(
                    PTY_SIZED,
                    json!({ "id": pty, "cols": cols, "rows": rows, "by": who }),
                );
            }
        }
    }

    /// The client to carry out a call the session `session` made: the one
    /// that started it, where it is there, else the one there longest.
    /// None while nobody with an id is there.
    fn conductor_for(
        &self,
        state: &mut State,
        session: Option<&str>,
        now: Instant,
    ) -> Option<String> {
        if let Some(here) = self.here_id() {
            return Some(here.to_string());
        }
        let present: Vec<Present> = state
            .present(now)
            .into_iter()
            .filter(|p| p.conducts)
            .collect();
        let starter = session
            .zip(self.starts.get())
            .and_then(|(token, starts)| starts.starter_of(token));
        if let Some(starter) = starter {
            if present.iter().any(|p| p.client == starter) {
                return Some(starter);
            }
        }
        present.first().map(|p| p.client.clone())
    }

    /// Marks a [`CONDUCTED`] call with the client to carry it out and
    /// keeps it open until that one answers; a cancelled call is no longer
    /// open. Anything else goes as it is.
    fn conducted(&self, event: &str, mut payload: Value) -> Value {
        let cancel = event == crate::show::CONDUCT_CANCEL;
        if !cancel && !CONDUCTED.contains(&event) {
            return payload;
        }
        let Some(id) = payload
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return payload;
        };
        let now = Instant::now();
        let mut state = self.lock();
        if cancel {
            if let Some(open) = state.open.remove(&id) {
                if !open.conductor.is_empty() {
                    payload["conductor"] = json!(open.conductor);
                }
            }
            drop(state);
            if let Some(core) = self.core.get().and_then(Weak::upgrade) {
                core.close_questions(|q| q.question.call == id);
            }
            return payload;
        }
        let session = payload
            .get("session")
            .and_then(Value::as_str)
            .map(str::to_string);
        let conductor = self
            .conductor_for(&mut state, session.as_deref(), now)
            .unwrap_or_default();
        if !conductor.is_empty() {
            payload["conductor"] = json!(conductor);
        }
        let deadline = payload
            .get("arguments")
            .and_then(|arguments| arguments.get("deadline"))
            .and_then(Value::as_u64);
        state.open.insert(
            id,
            Open {
                event: event.to_string(),
                payload: payload.clone(),
                conductor,
                deadline,
                at: now,
            },
        );
        payload
    }

    /// Hands each open call whose conductor has been gone longer than the
    /// handover grace, or that had none, to the client to carry it out
    /// now, and tells every client of it again with that one named. One
    /// already handed over stays with the client it went to while that
    /// one is there. A conductor back within the grace keeps its calls,
    /// so a call is never carried out by two computers at once.
    fn hand_over(&self) {
        let now = Instant::now();
        let clock = now_ms();
        let grace = self.limits.handover_grace;
        let mut state = self.lock();
        state.open.retain(|_, open| match open.deadline {
            Some(deadline) => deadline > clock,
            None => now.saturating_duration_since(open.at) < OPEN_KEPT,
        });
        state
            .away
            .retain(|_, went| now.saturating_duration_since(*went) < grace);
        let mut kept: Vec<String> = state.present(now).into_iter().map(|p| p.client).collect();
        kept.extend(state.away.keys().cloned());
        kept.extend(self.here_id().map(str::to_string));
        let orphans: Vec<String> = state
            .open
            .iter()
            .filter(|(_, open)| open.conductor.is_empty() || !kept.contains(&open.conductor))
            .map(|(id, _)| id.clone())
            .collect();
        let mut again = Vec::new();
        for id in orphans {
            let session = state.open[&id]
                .payload
                .get("session")
                .and_then(Value::as_str)
                .map(str::to_string);
            let Some(conductor) = self.conductor_for(&mut state, session.as_deref(), now) else {
                continue;
            };
            let open = state.open.get_mut(&id).expect("an open call");
            open.conductor = conductor.clone();
            open.payload["conductor"] = json!(conductor);
            again.push((open.event.clone(), open.payload.clone()));
        }
        drop(state);
        if let Some(core) = self.core.get().and_then(Weak::upgrade) {
            core.close_questions(|q| !kept.contains(&q.conductor));
        }
        for (event, payload) in again {
            self.publish(&event, payload);
        }
    }

    /// Why `client` may not answer the open call `params` names: another
    /// client carries it out. A client whose hello gave no id answers
    /// anything, as it cannot tell. Where the hub serves a desktop's
    /// window, no client answers any call, whatever id its hello gave.
    fn not_conductor(&self, client: ClientId, params: &Value) -> Option<String> {
        if let Some(here) = self.here.get() {
            let label = Some(here.who.label.as_str())
                .filter(|label| !label.is_empty())
                .unwrap_or("another computer");
            return Some(format!("conducted from {label}"));
        }
        let id = params.get("id").and_then(Value::as_str)?;
        let mut state = self.lock();
        let asker = state.clients.get(&client)?.who.client.clone();
        let conductor = state.open.get(id)?.conductor.clone();
        if asker.is_empty() || conductor.is_empty() || conductor == asker {
            return None;
        }
        let here = self
            .here
            .get()
            .filter(|here| here.who.client == conductor)
            .map(|here| here.who.label.clone());
        let label = here
            .or_else(|| {
                state
                    .present(Instant::now())
                    .into_iter()
                    .find(|p| p.client == conductor)
                    .map(|p| p.label)
            })
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| "another computer".to_string());
        Some(format!("conducted from {label}"))
    }

    /// The conductor of an open call says it put a question to the user,
    /// or that the question is settled; every client is told, so the
    /// others can say the session waits there.
    fn asking(&self, client: ClientId, params: &Value) -> Result<Value, String> {
        let id = params
            .get("id")
            .and_then(Value::as_str)
            .ok_or("an asking needs the call's id")?;
        let asking = params
            .get("asking")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if self.here.get().is_some() {
            // The desktop's window conducts every call: a client's word is
            // not taken, whatever id its hello gave.
            return Ok(Value::Null);
        }
        let asker = self
            .lock()
            .clients
            .get(&client)
            .map(|c| c.who.client.clone());
        self.question(asker.as_deref(), id, asking, params)
    }

    pub fn question_here(&self, id: &str, asking: bool, params: &Value) -> Result<Value, String> {
        self.question(self.here_id(), id, asking, params)
    }

    fn question(
        &self,
        asker: Option<&str>,
        id: &str,
        asking: bool,
        params: &Value,
    ) -> Result<Value, String> {
        self.tell_asking(asker, id, asking);
        let (Some(core), Some(owner)) = (self.core.get().and_then(Weak::upgrade), asker) else {
            return Ok(Value::Null);
        };
        if !asking {
            let request = params["request"].as_str();
            return Ok(core.claim_question(owner, id, request, params["received"] == true));
        }
        if params["question"].is_null() {
            return Ok(Value::Null);
        }
        let question: crate::conduct_questions::Question =
            serde_json::from_value(params["question"].clone()).map_err(|e| e.to_string())?;
        let window_card = matches!(
            question.kind,
            crate::conduct_questions::Kind::Settings
                | crate::conduct_questions::Kind::Trust
                | crate::conduct_questions::Kind::Folder
        );
        if window_card {
            // Only our own window can publish a card that outlives a tool
            // call, including a start that has yet to get a run.
            if Some(owner) != self.here_id()
                || question.call != id
                || !id.starts_with("desktop-")
                || question.card.is_none()
            {
                return Ok(Value::Null);
            }
            return core.put_question(owner, question);
        }
        let owns = || {
            self.lock().open.get(id).is_some_and(|call| {
                call.conductor == owner
                    && call.payload["session"] == question.session
                    && call.event == crate::show::CONDUCT_REQUEST
            })
        };
        if question.call != id || !owns() {
            return Ok(Value::Null);
        }
        let answer = core.put_question(owner, question.clone())?;
        if !owns() {
            core.close_questions(|q| q.question.request == question.request);
        }
        Ok(answer)
    }

    /// The desktop's own window put the question of the open call `id` to
    /// the user, or has it settled: every client is told, as when a
    /// conductor among them says so.
    #[cfg(test)]
    fn asking_here(&self, id: &str, asking: bool) {
        let here = self.here_id().map(str::to_string);
        self.tell_asking(here.as_deref(), id, asking);
    }

    /// The desktop's own window answered the open call `id`: it is no
    /// longer open.
    pub fn answered_here(&self, id: &str) {
        self.lock().open.remove(id);
    }

    fn tell_asking(&self, asker: Option<&str>, id: &str, asking: bool) {
        let told = {
            let state = self.lock();
            match state.open.get(id) {
                Some(open) if asker == Some(open.conductor.as_str()) => Some(json!({
                    "id": id,
                    "asking": asking,
                    "conductor": open.conductor,
                    "session": open.payload.get("session").cloned().unwrap_or(Value::Null),
                })),
                _ => None,
            }
        };
        if let Some(told) = told {
            self.tell(CONDUCT_ASKING, told);
        }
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
        self.join(writer, closer, after, Hello::default(), |_| None)
    }

    /// Takes a client as [`Hub::connect`] does, as its `hello` said it is,
    /// and sends it the line `first` makes of
    /// how it joined ahead of anything else: the answer to a hello, which
    /// says what the client missed. It runs under the hub's lock, so it
    /// must not call into the core.
    pub fn join(
        &self,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
        after: Option<u64>,
        hello: Hello,
        first: impl FnOnce(&Joined) -> Option<String>,
    ) -> (ClientId, Replay) {
        let Hello {
            protocol,
            who,
            conducts,
            phone_list,
            watch,
            pieces,
        } = hello;
        let who = if watch { By::default() } else { who };
        let phone_list = phone_list || watch;
        let queue = Arc::new(Queue::default());
        let mut state = self.lock();
        state.away.remove(&who.client);
        let id = state.next_client;
        state.next_client += 1;
        if !watch {
            state.empty_since = None;
        }
        self.trim(&mut state, Instant::now());
        let (replay, lines) = match after {
            None => (Replay::Fresh, Vec::new()),
            Some(after) => {
                match state.tail(after, &who.client, conducts, phone_list, watch, &pieces) {
                    Some(lines) => (
                        Replay::Tail {
                            events: lines.len(),
                        },
                        lines,
                    ),
                    None => (Replay::Refused, Vec::new()),
                }
            }
        };
        state.clients.insert(
            id,
            Client {
                shown: None,
                streams: HashMap::new(),
                snapshots: HashMap::new(),
                presentation: None,
                queue: Arc::clone(&queue),
                closer,
                end_reports: None,
                end_media: None,
                phone_list,
                watch,
                protocol,
                who,
                conducts,
                since: now_ms(),
                id,
            },
        );
        let joined = Joined {
            // Silence the stop only for followers already caught up with
            // the turn or question that preceded it.
            requested_stops: state
                .requested_stops
                .iter()
                .filter(|(_, news)| *news <= after.unwrap_or_default())
                .map(|(id, _)| id.clone())
                .collect(),
            replay: replay.clone(),
            latest: state.next_seq - 1,
            ptys: state
                .rings
                .iter()
                .filter(|(_, ring)| ring.ended.is_none())
                .map(|(pty, ring)| PtyAt {
                    id: pty.clone(),
                    start: ring.start,
                    end: ring.end(),
                })
                .collect(),
            clients: state.present(Instant::now()),
        };
        // The answer and the log's tail are bounded, so they go in whatever
        // the queue's own limit, and nothing comes ahead of them since the
        // lock is held.
        if let Some(line) = first(&joined) {
            queue.put(line.into(), usize::MAX);
        }
        for line in lines {
            queue.put(line, usize::MAX);
        }
        let changed = state.changed(Instant::now());
        // A client that comes back without hearing what it missed may not
        // know of the calls it still carries out: they are told again.
        let again: Vec<(String, Value)> = if matches!(replay, Replay::Tail { .. }) {
            Vec::new()
        } else {
            let me = &state.clients[&id].who.client;
            state
                .open
                .values()
                .filter(|open| !me.is_empty() && open.conductor == *me)
                .map(|open| (open.event.clone(), open.payload.clone()))
                .collect()
        };
        drop(state);
        self.tell_clients(changed);
        for (event, payload) in again {
            self.publish(&event, payload);
        }
        self.hand_over();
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
        if let Some(mut gone) = state.clients.remove(&client) {
            let end_reports = gone.end_reports.take();
            let end_media = gone.end_media.take();
            gone.queue.close();
            for ring in state.rings.values_mut() {
                ring.attached.remove(&client);
            }
            if !gone.watch && state.clients.values().all(|c| c.watch) {
                state.empty_since = Some(Instant::now());
            }
            self.left(&mut state, &[gone]);
            drop(state);
            if let Some(end) = end_media {
                end();
            }
            if let Some(end) = end_reports {
                end();
            }
            self.forget_gone();
        }
    }

    /// The clients there now, as [`Present`] lists them.
    pub fn clients(&self) -> Vec<Present> {
        self.lock().present(Instant::now())
    }

    /// Notes the clients `gone` as leaving, where no other connection of
    /// theirs is left, and tells which clients are there once the grace
    /// has passed, unless one came back meanwhile.
    fn left(&self, state: &mut State, gone: &[Client]) {
        let now = Instant::now();
        let mut any = false;
        for client in gone {
            let id = &client.who.client;
            if id.is_empty() || state.clients.values().any(|c| c.who.client == *id) {
                continue;
            }
            let (since, first) = state
                .leaving
                .get(id)
                .map_or((client.since, client.id), |(_, was)| {
                    (was.since.min(client.since), was.first.min(client.id))
                });
            let listed = Present {
                client: id.clone(),
                label: client.who.label.clone(),
                since,
                first,
                conducts: client.conducts,
            };
            state.leaving.insert(id.clone(), (now, listed));
            state.away.insert(id.clone(), now);
            any = true;
        }
        if !any {
            return;
        }
        let hub = self.me.clone();
        let handover = self.limits.handover_grace.saturating_sub(LEAVING_GRACE);
        let spawned = std::thread::Builder::new()
            .name("hub-leaving".into())
            .spawn(move || {
                std::thread::sleep(LEAVING_GRACE);
                let Some(strong) = hub.upgrade() else {
                    return;
                };
                let changed = strong.lock().changed(Instant::now());
                strong.tell_clients(changed);
                strong.forget_gone();
                drop(strong);
                std::thread::sleep(handover);
                if let Some(hub) = hub.upgrade() {
                    hub.hand_over();
                }
            });
        if spawned.is_err() {
            // No thread to wait the grace out: told at the next change.
            state.leaving.clear();
            state.away.clear();
        }
    }

    /// Tells every client which clients are there, where that changed.
    fn tell_clients(&self, changed: Option<Vec<Present>>) {
        if let Some(clients) = changed {
            self.tell(CLIENTS, json!({ "clients": clients }));
        }
    }

    /// The protocol `client`'s hello agreed, 0 until one has or once it
    /// has gone.
    pub fn protocol(&self, client: ClientId) -> u32 {
        self.lock().clients.get(&client).map_or(0, |c| c.protocol)
    }

    /// Who `client`'s hello said it is: empty until one has, or once it
    /// has gone.
    pub fn who(&self, client: ClientId) -> By {
        self.lock()
            .clients
            .get(&client)
            .map(|c| c.who.clone())
            .unwrap_or_default()
    }

    #[cfg(unix)]
    pub(crate) fn has_listeners(&self) -> bool {
        !self.lock().clients.is_empty()
    }

    /// How many clients are attached.
    pub fn attached(&self) -> usize {
        self.lock().clients.values().filter(|c| !c.watch).count()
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

    /// Runs one request from `client` against `core`, with the client as
    /// its caller, and answers it to that client alone. A pty the request
    /// starts has the asker attached to it from its first byte.
    pub fn serve(&self, core: &Core, client: ClientId, request: Request) {
        if request.method == "integrated_snapshot" {
            if let Some(id) = request.params["id"].as_str().map(str::to_owned) {
                return self.snapshot(client, id, || self.dispatch(core, client, request));
            }
        }
        self.dispatch(core, client, request);
    }

    // The mark is taken inside dispatch. Keep each piece on its own side
    // of that mark until the reply is queued, even across a view change.
    fn snapshot(&self, client: ClientId, id: String, dispatch: impl FnOnce()) {
        {
            let mut state = self.lock();
            let Some(c) = state.clients.get_mut(&client) else {
                return;
            };
            if c.streams
                .remove(&id)
                .is_some_and(|mut s| !s.flush(&c.queue, self.limits.queue_bytes))
            {
                let closers = self.cut(&mut state, &[client]);
                drop(state);
                run(closers);
                return;
            }
            *c.snapshots.entry(id.clone()).or_default() += 1;
        }
        dispatch();
        if let Some(c) = self.lock().clients.get_mut(&client) {
            let count = c.snapshots.get_mut(&id).unwrap();
            *count -= 1;
            if *count == 0 {
                c.snapshots.remove(&id);
            }
        }
    }

    fn dispatch(&self, core: &Core, client: ClientId, mut request: Request) {
        let picture = matches!(
            request.method.as_str(),
            "phone_presented_file" | "phone_browser"
        ) || request.method == "history_images"
            && request.params.get("picture").is_some();
        let answering = CONDUCT_ANSWERS.contains(&request.method.as_str());
        let refusal = if answering {
            self.not_conductor(client, &request.params)
        } else {
            None
        };
        let answered = answering
            .then(|| {
                request
                    .params
                    .get("id")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .flatten();
        let result = if let Some(refusal) = refusal {
            Err(refusal)
        } else if request.method == PTY_ATTACH {
            self.pty_attach(client, request.params)
        } else if request.method == CONDUCT_ASKING {
            self.asking(client, &request.params)
        } else if request.method == "watch_shown" {
            self.watch_shown(core, client, request.params)
        } else if request.method == "pty_resize" {
            self.pty_resize(core, client, request.params)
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
            // Open reports belong to this connection. A hello may omit
            // the client name or supply the same one as another device.
            let who = if picture || request.method == "sessions_held_open" {
                By {
                    client: format!("connection-{client}"),
                    ..By::default()
                }
            } else if request.method == "plugin_projects" {
                // A worker that starts after leave has no hello to identify its report.
                let Some(who) = self.lock().clients.get(&client).map(|c| c.who.clone()) else {
                    return;
                };
                who
            } else if request.method == "hello" {
                By::from_hello(&request.params)
            } else {
                self.who(client)
            };
            let subscription = if request.method == "phone_presentation_follow" {
                request.params.as_object_mut().and_then(|params| {
                    let token = params.get("token")?.as_str()?.to_owned();
                    let generation = params
                        .remove("generation")
                        .and_then(|n| n.as_u64())
                        .unwrap_or(request.id);
                    let after = params.remove("after");
                    Some((token, generation, after))
                })
            } else {
                None
            };
            let named = who.clone();
            let mut result = crate::caller::connected(client, || {
                dispatch_by(
                    core,
                    &request.method,
                    request.params,
                    Some(who),
                    make_output,
                )
            });
            if let Some((token, generation, after)) = subscription {
                let follow = result.as_ref().is_ok_and(|v| v == true);
                let mut installed = false;
                if let Some(c) = self.lock().clients.get_mut(&client) {
                    if c.presentation
                        .as_ref()
                        .is_none_or(|(last, _)| generation > *last)
                    {
                        c.presentation = Some((generation, follow.then(|| token.clone())));
                        installed = follow;
                    }
                }
                // Register before reading the gap. A concurrent write can
                // arrive twice by id but cannot slip between the two.
                if installed {
                    if let Some(Value::String(cursor)) = after {
                        result = crate::presentations::since(core, &token, &cursor);
                    }
                }
            } else if matches!(
                request.method.as_str(),
                "phone_presented_file" | "phone_browser"
            ) {
                let streams = core.streams.clone();
                let transfers = core.presentations.clone();
                let mut state = self.lock();
                if let Some(connection) = state.clients.get_mut(&client) {
                    connection.end_media.get_or_insert_with(|| {
                        Box::new(move || {
                            streams.disconnect(client);
                            transfers.disconnect(&named)
                        })
                    });
                } else {
                    drop(state);
                    streams.disconnect(client);
                    transfers.disconnect(&named);
                }
            } else if request.method == "plugin_projects" && result.is_ok() {
                self.watch_project_reports();
            } else if request.method == "sessions_held_open" {
                self.track_reports(core, client, named.client);
            } else if let Some(picked) = agreed(&request.method, &result) {
                let mut state = self.lock();
                if let Some(c) = state.clients.get_mut(&client) {
                    c.protocol = picked;
                    c.who = named;
                }
                let changed = state.changed(Instant::now());
                drop(state);
                self.tell_clients(changed);
                self.hand_over();
            }
            if let Some(id) = answered {
                self.lock().open.remove(&id);
            }
            result
        };
        let answer = match result {
            Ok(result) => Message::ok(request.id, result),
            Err(error) => Message::err(request.id, error),
        };
        self.queue_answer(client, &answer, picture);
    }

    // Dispatch runs outside the hub lock. A connection can leave while
    // its last open is being recorded.
    fn track_reports(&self, core: &Core, client: ClientId, owner: String) {
        let Some(host) = &core.integrated.notifications else {
            return;
        };
        let mut state = self.lock();
        let Some(connection) = state.clients.get_mut(&client) else {
            drop(state);
            host.disconnect(&owner);
            return;
        };
        connection.end_reports.get_or_insert_with(|| {
            let host = Arc::downgrade(host);
            Box::new(move || {
                if let Some(host) = host.upgrade() {
                    host.disconnect(&owner);
                }
            })
        });
    }

    /// Sends `message` to one client only. Waits while as many answers as
    /// the limit wait for it already, so it is called on a thread nothing
    /// else waits for, and never under a lock.
    pub fn answer(&self, client: ClientId, message: &Message) {
        self.queue_answer(client, message, false);
    }

    fn queue_answer(&self, client: ClientId, message: &Message, picture: bool) {
        let Ok(line) = serde_json::to_string(message) else {
            return;
        };
        let Some(queue) = self
            .lock()
            .clients
            .get(&client)
            .map(|to| Arc::clone(&to.queue))
        else {
            return;
        };
        let limits = &self.limits;
        if !queue.put_answer(
            line.into(),
            limits.queue_bytes,
            limits.answer_patience,
            picture,
        ) {
            let closers = self.cut(&mut self.lock(), &[client]);
            run(closers);
        }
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
        let mut answer = json!({ "from": attached.from, "truncated": attached.truncated });
        if let Some(ended) = attached.ended {
            answer["ended"] = ended;
        }
        Ok(answer)
    }

    /// Switch delivery under the same lock as publication. Nothing live can
    /// pass the pieces or terminal bytes that precede it.
    pub(crate) fn on_screen(&self, id: ClientId, shown: Option<HashSet<String>>) {
        let mut state = self.lock();
        let State { clients, rings, .. } = &mut *state;
        let Some(client) = clients.get_mut(&id) else {
            return;
        };
        if client.shown == shown {
            return;
        }
        client.shown = shown;
        let mut ok = true;
        let shown = &client.shown;
        client.streams.retain(|run, stream| {
            if shown.as_ref().is_some_and(|ids| !ids.contains(run)) {
                return true;
            }
            ok &= stream.flush(&client.queue, self.limits.queue_bytes);
            false
        });
        for (pty, ring) in rings {
            if !client.hidden(pty) {
                self.catch_up(pty, ring, id, &client.queue, None, false);
            }
        }
        if !ok {
            let closers = self.cut(&mut state, &[id]);
            drop(state);
            run(closers);
        }
    }

    /// Attaches `client` to a pty's output: what the ring holds from `from`
    /// goes to it, then every byte after. Where the ring no longer holds
    /// `from`, or never held it, the bytes start where the ring does. A pty
    /// that has ended is attached to until its end leaves the log: its ring
    /// is sent whole, and nothing follows.
    pub fn attach(&self, client: ClientId, pty: &str, from: u64) -> Result<Attached, String> {
        let mut state = self.lock();
        self.trim(&mut state, Instant::now());
        let State { clients, rings, .. } = &mut *state;
        let queue = clients
            .get(&client)
            .filter(|c| !c.watch)
            .ok_or("no such client")?
            .queue
            .as_ref();
        let ring = rings.get_mut(pty).ok_or("no such session")?;
        let truncated = from < ring.start || from > ring.end();
        let start = if truncated { ring.start } else { from };
        ring.attached.insert(client, Some(start));
        let ended = ring.ended.is_some();
        let end = ring.end.clone();
        self.catch_up(
            pty,
            ring,
            client,
            queue,
            ended.then_some(usize::MAX),
            truncated,
        );
        if ended {
            ring.attached.remove(&client);
        }
        Ok(Attached {
            from: start,
            truncated,
            ended: end,
        })
    }

    /// Sends `client`, held back on a pty, what the ring holds from where
    /// it was, in pieces that keep its queue about the pty mark. With
    /// `all`, it is sent the rest at once, as much of the latest of it as
    /// keeps the queue at or under that many bytes. Where it is all sent,
    /// the client is sent the pty's bytes live again; otherwise its writer
    /// asks for the rest once it has drained. The first piece says
    /// `truncated` where the ring had moved past where the client was, or
    /// the oldest of the rest was skipped, or `jumped` says the client asked
    /// for what the ring no longer held.
    fn catch_up(
        &self,
        pty: &str,
        ring: &mut Ring,
        client: ClientId,
        queue: &Queue,
        all: Option<usize>,
        mut jumped: bool,
    ) {
        let Some(Some(mut at)) = ring.attached.get(&client).copied() else {
            return;
        };
        // The modes to restore, where the bytes sent start past where the
        // client was.
        let mut jump: Option<String> = None;
        if at < ring.start {
            at = ring.start;
            jumped = true;
        }
        if jumped {
            jump = Some(ring.head.restore());
        }
        if let Some(most) = all {
            let fits = encoded_room(most.saturating_sub(queue.bytes()));
            let from = ring.end().saturating_sub(fits as u64);
            if from > at {
                let (clean, restore) = ring.clean_from(from);
                at = clean;
                jump = Some(restore);
            }
        }
        while at < ring.end() {
            let waiting = queue.bytes();
            if all.is_none() && waiting > self.limits.pty_high() {
                // A jump not yet sent is kept as a place before the ring's
                // start, so it is still told when the client resumes.
                let kept = if jump.is_some() {
                    at.min(ring.start).saturating_sub(1)
                } else {
                    at
                };
                ring.attached.insert(client, Some(kept));
                queue.hold_back();
                return;
            }
            let most = match all {
                Some(_) => REPLAY_PIECE,
                None => {
                    let room = self.limits.pty_high().saturating_sub(waiting);
                    REPLAY_PIECE.min(encoded_room(room).max(1))
                }
            };
            let piece = ring.piece(at, most);
            queue.put(line(pty, at, &piece, jump.take().as_deref()), usize::MAX);
            at += piece.len() as u64;
        }
        ring.attached.insert(client, None);
    }

    /// The writer has drained or reached the next deadline for pending
    /// pieces and terminal activity.
    fn resume(&self, client: ClientId, activity: bool) {
        let mut state = self.lock();
        let State { clients, rings, .. } = &mut *state;
        let Some(reader) = clients.get_mut(&client) else {
            return;
        };
        if activity {
            let now = Instant::now();
            let mut next = None;
            for stream in reader.streams.values_mut() {
                let Some(due) = stream.due else { continue };
                if due > now {
                    next = Some(due.min(next.unwrap_or(due)));
                } else if !stream.flush(&reader.queue, self.limits.queue_bytes) {
                    let closers = self.cut(&mut state, &[client]);
                    drop(state);
                    run(closers);
                    return;
                }
            }
            if let Some(due) = next {
                reader.queue.wake_at(due);
            }
        }
        for (pty, ring) in rings.iter_mut() {
            if !reader.hidden(pty) || (activity && ring.agent) {
                self.catch_up(pty, ring, client, &reader.queue, None, false);
            }
        }
    }

    /// Keeps a ring for a pty the desktop's own window started, which no
    /// client is attached to until one asks with `pty_attach`. Its bytes
    /// go to [`Hub::output`].
    pub fn ring_here(&self, pty: &str) {
        self.lock().rings.entry(pty.to_string()).or_default();
    }

    /// Shows a pty a client started in the window of the app this hub runs
    /// in: `output` is sent the modes set before the ring's start and what
    /// the ring holds, then every byte as it comes, in place of any output
    /// shown there before. Answers how the pty ended where it has, its end
    /// event's payload less the id, and sends nothing after the ring. Fails
    /// where the hub holds no such pty.
    pub fn attach_here(&self, pty: &str, mut output: Output) -> Result<Option<Value>, String> {
        let mut state = self.lock();
        self.trim(&mut state, Instant::now());
        let ring = state.rings.get_mut(pty).ok_or("no such session")?;
        let mut held = ring.head.restore().into_bytes();
        held.extend(ring.bytes.iter().copied());
        let shown = held.is_empty() || output(&held);
        if ring.ended.is_some() {
            return Ok(ring.end.clone());
        }
        ring.here = shown.then_some(output);
        Ok(None)
    }

    /// Leaves the terminal running, with its ring ready for the next view.
    pub fn detach_here(&self, pty: &str) {
        if let Some(ring) = self.lock().rings.get_mut(pty) {
            ring.here = None;
        }
    }

    /// Whether any client, or the window here, is attached to a pty's
    /// bytes.
    pub fn followed(&self, pty: &str) -> bool {
        self.lock()
            .rings
            .get(pty)
            .is_some_and(|ring| !ring.attached.is_empty() || ring.here.is_some())
    }

    /// Makes the ring for a pty just started, with `client` attached.
    fn open_ring(&self, pty: &str, client: ClientId) {
        let mut state = self.lock();
        let attached = state.clients.get(&client).is_some_and(|c| !c.watch);
        let ring = state.rings.entry(pty.to_string()).or_default();
        if attached {
            ring.attached.insert(client, None);
        }
    }

    /// A pty's bytes: into its ring, and out to whoever is attached and not
    /// held back. A client whose queue is above the pty mark is held back
    /// from here, and sent the rest from the ring once it has drained.
    pub fn output(&self, pty: &str, bytes: &[u8]) {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        let mut state = self.lock();
        let State { clients, rings, .. } = &mut *state;
        let Some(ring) = rings.get_mut(pty) else {
            return;
        };
        if ring.ended.is_some() {
            return;
        }
        let at = ring.end();
        // Drain before the ring drops unread bytes. Control sequences can
        // ask the terminal for a reply or change its title or attention.
        let control = at == 0 || bytes.contains(&7) || (!ring.agent && bytes.contains(&27));
        let mut wake = Vec::new();
        for (&id, behind) in &mut ring.attached {
            if !clients.get(&id).is_some_and(|c| c.hidden(pty)) {
                continue;
            }
            let from = *behind.get_or_insert(at);
            if control
                || at.saturating_sub(from) + bytes.len() as u64 >= self.limits.ring_bytes as u64 / 2
            {
                wake.push(id);
            } else if ring.agent {
                clients[&id]
                    .queue
                    .wake_at(Instant::now() + Duration::from_millis(250));
            }
        }
        for id in wake {
            self.catch_up(pty, ring, id, &clients[&id].queue, None, false);
        }
        ring.push(bytes, self.limits.ring_bytes);
        if let Some(here) = ring.here.as_mut() {
            if !here(bytes) {
                ring.here = None;
            }
        }
        let line: Arc<str> = output_line(pty, at, &data, None).into();
        for (client, behind) in ring.attached.iter_mut() {
            if behind.is_some() {
                continue;
            }
            let Some(queue) = clients.get(client).map(|c| &c.queue) else {
                continue;
            };
            if queue.bytes() > self.limits.pty_high() {
                *behind = Some(at);
                queue.hold_back();
            } else {
                queue.put(Arc::clone(&line), usize::MAX);
            }
        }
    }

    /// Removes the clients in `over` whose queues overflowed, and hands
    /// back their closers to run once the lock is let go.
    fn cut(&self, state: &mut State, over: &[ClientId]) -> Vec<Closer> {
        let mut closers = Vec::new();
        let mut gone_all = Vec::new();
        for client in over {
            if let Some(mut gone) = state.clients.remove(client) {
                gone.queue.close();
                closers.extend(gone.end_reports.take());
                closers.extend(gone.end_media.take());
                closers.extend(gone.closer.take());
                for ring in state.rings.values_mut() {
                    ring.attached.remove(client);
                }
                gone_all.push(gone);
            }
        }
        if !gone_all.is_empty() {
            self.left(state, &gone_all);
        }
        if !over.is_empty()
            && state.clients.values().all(|c| c.watch)
            && state.empty_since.is_none()
        {
            state.empty_since = Some(Instant::now());
        }
        closers
    }

    /// A pty has ended with event `seq`: whoever was held back on it is sent
    /// the rest of its bytes ahead of the end, as much of the latest of them
    /// as leaves room for events, and the ring stays, with nobody attached,
    /// while the end is in the log.
    fn end_ring(&self, state: &mut State, pty: &str, seq: u64, mut end: Value) {
        state.sizes.remove(pty);
        let State { clients, rings, .. } = state;
        let Some(ring) = rings.get_mut(pty) else {
            return;
        };
        let behind: Vec<ClientId> = ring
            .attached
            .iter()
            .filter(|(_, behind)| behind.is_some())
            .map(|(client, _)| *client)
            .collect();
        for client in behind {
            if let Some(queue) = clients.get(&client).map(|c| c.queue.as_ref()) {
                self.catch_up(pty, ring, client, queue, Some(self.limits.pty_end()), false);
            }
        }
        ring.attached.clear();
        ring.here = None;
        ring.ended = Some(seq);
        if let Some(fields) = end.as_object_mut() {
            fields.remove("id");
        }
        ring.end = Some(end);
    }

    /// Drops what the log holds past its size or its age.
    fn trim(&self, state: &mut State, now: Instant) {
        while let Some(oldest) = state.log.front() {
            let old = now.saturating_duration_since(oldest.at) >= self.limits.log_age;
            if !old && state.log_bytes <= self.limits.log_bytes {
                break;
            }
            state.log_bytes -=
                oldest.line.len() + oldest.phone.as_ref().map_or(0, |line| line.len());
            let dropped = state.log.pop_front().unwrap();
            match dropped.stream {
                StreamChange::Piece(id) => {
                    state.evicted_piece.insert(id, dropped.seq);
                }
                StreamChange::End(id) => {
                    state.evicted_piece.remove(&id);
                }
                StreamChange::Other => {}
            }
        }
        // An ended pty's ring is kept while its end is in the log.
        let first = state.log.front().map(|logged| logged.seq);
        state.rings.retain(|_, ring| match (ring.ended, first) {
            (None, _) => true,
            (Some(end), Some(first)) => end >= first,
            (Some(_), None) => false,
        });
    }
}

impl State {
    /// The clients there at `now`: those connected, by id, and those that
    /// left within the grace and have not come back.
    fn present(&mut self, now: Instant) -> Vec<Present> {
        self.leaving
            .retain(|_, (left, _)| now.saturating_duration_since(*left) < LEAVING_GRACE);
        let mut by_id: HashMap<&str, Present> = HashMap::new();
        for client in self.clients.values() {
            let id = client.who.client.as_str();
            if id.is_empty() {
                continue;
            }
            let entry = by_id.entry(id).or_insert_with(|| Present {
                client: id.to_string(),
                label: client.who.label.clone(),
                since: client.since,
                first: client.id,
                conducts: client.conducts,
            });
            if client.id >= entry.first {
                entry.label = client.who.label.clone();
                entry.conducts = client.conducts;
            }
            entry.since = entry.since.min(client.since);
            entry.first = entry.first.min(client.id);
        }
        for (id, (_, was)) in &self.leaving {
            match by_id.get_mut(id.as_str()) {
                Some(back) => {
                    back.since = back.since.min(was.since);
                    back.first = back.first.min(was.first);
                }
                None => {
                    by_id.insert(id.as_str(), was.clone());
                }
            }
        }
        let mut listed: Vec<Present> = by_id.into_values().collect();
        listed.sort_by_key(|present| (present.first, present.since));
        listed
    }

    /// The clients there at `now`, where they are not those last told,
    /// which they then are.
    fn changed(&mut self, now: Instant) -> Option<Vec<Present>> {
        let present = self.present(now);
        if present == self.told {
            return None;
        }
        self.told = present.clone();
        Some(present)
    }

    /// The logged lines after `after`, where the log holds every one of
    /// them; None where it does not or the number is not one given yet.
    /// One that does not conduct is not given the calls that name their
    /// conductor.
    fn tail(
        &mut self,
        after: u64,
        client: &str,
        conducts: bool,
        phone_list: bool,
        watch: bool,
        pieces: &HashMap<String, u64>,
    ) -> Option<Vec<Arc<str>>> {
        let first = self.log.front().map_or(self.next_seq, |entry| entry.seq);
        if after >= self.next_seq || after + 1 < first {
            return None;
        }
        // A run can be quiet for longer than the log covers. Only a
        // missing piece of that run needs the reader to take a snapshot.
        let mut earliest = after;
        for (id, seen) in pieces {
            if self.evicted_piece.get(id).is_some_and(|last| last > seen) {
                return None;
            }
            earliest = earliest.min(*seen);
        }
        let skip = (earliest + 1).saturating_sub(first) as usize;
        let now = Instant::now();
        let desktop = !watch && !phone_list;
        Some(
            self.log
                .iter_mut()
                .skip(skip)
                .filter(|e| {
                    e.seq > after
                        || matches!(&e.stream, StreamChange::Piece(id)
                            if pieces.get(id).is_some_and(|seen| e.seq > *seen))
                })
                .filter(|logged| logged.audience.takes(watch, phone_list))
                .filter(|logged| conducts || !logged.withheld)
                .filter_map(|logged| {
                    match &logged.delivery {
                        Delivery::All => {}
                        Delivery::Waiting if desktop => logged.delivery = Delivery::Done,
                        Delivery::One {
                            connection,
                            client: owner,
                            until,
                        } if desktop
                            && !client.is_empty()
                            && client == owner
                            && !self.clients.contains_key(connection)
                            && until.is_none_or(|end| now < end) =>
                        {
                            logged.delivery = Delivery::Done;
                        }
                        _ => return None,
                    }
                    Some(Arc::clone(
                        logged
                            .phone
                            .as_ref()
                            .filter(|_| phone_list)
                            .unwrap_or(&logged.line),
                    ))
                })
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
    fn pty_stop_flag(&self, id: &str, flag: &Arc<std::sync::atomic::AtomicBool>) {
        if let Some(ring) = self.lock().rings.get_mut(id) {
            ring.stop_requested = flag.clone();
        }
    }

    fn plugin_reply(
        &self,
        origin: Option<&crate::events::PluginOrigin>,
        event: &str,
        payload: Value,
    ) {
        if origin.is_some() {
            self.publish_with_phone(event, payload, None, origin);
        }
    }

    fn held(&self, changes: &crate::sessions_held::Changes, phone: &crate::sessions_held::Changes) {
        let alternate = (changes != phone).then(|| serde_json::json!(phone).to_string());
        self.publish_with_phone(
            crate::sessions_held::SESSIONS_HELD,
            serde_json::json!(changes),
            alternate,
            None,
        );
    }

    fn emit(&self, event: &str, payload: Value) {
        if event == chord_link::protocol::PRESENTATION_EVENT {
            if let (Some(token), Some(id)) = (payload["token"].as_str(), payload["id"].as_str()) {
                self.presented(token, id);
            }
            return;
        }
        let payload = self.conducted(event, payload);
        self.publish(event, payload);
    }
}

impl Hub {
    /// A phone resubscribes and reads history on reconnect. Journal rows
    /// never enter the shared replay log or another session's queue.
    fn presented(&self, token: &str, id: &str) {
        let follows = |client: &Client| {
            client.phone_list
                && !client.watch
                && client
                    .presentation
                    .as_ref()
                    .and_then(|(_, token)| token.as_deref())
                    == Some(token)
        };
        if !self.lock().clients.values().any(follows) {
            return;
        }
        let Some(core) = self.core.get().and_then(Weak::upgrade) else {
            return;
        };
        let Some(row) = crate::presentations::event(&core, token, id) else {
            return;
        };
        let line: Arc<str> = json!({"event":chord_link::protocol::PRESENTATION_EVENT,
            "payload":{"token":token,"row":row}})
        .to_string()
        .into();
        let mut state = self.lock();
        let over: Vec<_> = state
            .clients
            .values()
            .filter(|c| follows(c))
            .filter(|c| !c.queue.put(line.clone(), self.limits.queue_bytes))
            .map(|c| c.id)
            .collect();
        let closers = self.cut(&mut state, &over);
        drop(state);
        run(closers);
    }

    /// Numbers an event, logs it and sends it to its audience.
    fn publish(&self, event: &str, payload: Value) {
        self.publish_with_phone(event, payload, None, None);
    }

    /// Both views have the same sequence, including an empty phone delta.
    fn publish_with_phone(
        &self,
        event: &str,
        payload: Value,
        phone: Option<String>,
        origin: Option<&crate::events::PluginOrigin>,
    ) {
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
        let encode = |body: &str| -> Arc<str> {
            format!(r#"{{"event":{name},"payload":{body},"seq":{seq}}}"#).into()
        };
        let audience = match event {
            crate::sessions_held::SESSIONS_HELD | "host_sleeping" | "host_closing" => {
                Audience::Lists
            }
            crate::sessions_held::PROJECTS_HELD => Audience::Watchers,
            crate::show::PRESENT_REQUEST => Audience::Desktop,
            _ => Audience::All,
        };
        let line = encode(&body);
        let phone = phone.as_deref().map(encode);
        let withheld = CONDUCTED.contains(&event)
            && payload
                .get("conductor")
                .and_then(Value::as_str)
                .is_some_and(|conductor| !conductor.is_empty());
        // A gesture belongs to one connection. A tell has no gesture.
        // Prefer the local window, then a conductor, then a legacy desktop.
        // Phone lists include watches and cannot deliver a plugin line.
        use crate::plugins::{PLUGIN_OPEN_URL, PLUGIN_SEND, PLUGIN_START, PLUGIN_TELL};
        let delivery = match event {
            PLUGIN_OPEN_URL | PLUGIN_SEND | PLUGIN_START => {
                origin
                    .filter(|origin| now < origin.until)
                    .map_or(Delivery::Done, |origin| {
                        // The desktop may already have rejoined while the plugin
                        // was answering. Prefer the actual socket while it lives.
                        let connection = state.clients.get(&origin.connection).or_else(|| {
                            state
                                .clients
                                .values()
                                .filter(|c| {
                                    !c.phone_list
                                        && !origin.client.is_empty()
                                        && c.who.client == origin.client
                                })
                                .max_by_key(|c| c.id)
                        });
                        Delivery::One {
                            connection: connection.map_or(origin.connection, |c| c.id),
                            client: origin.client.clone(),
                            until: Some(origin.until),
                        }
                    })
            }
            PLUGIN_TELL if self.here_id().is_some() => Delivery::Done,
            PLUGIN_TELL => state
                .clients
                .values()
                .filter(|client| !client.phone_list)
                .min_by_key(|client| (!client.conducts, client.id))
                .map_or(Delivery::Waiting, |client| Delivery::One {
                    connection: client.id,
                    client: client.who.client.clone(),
                    until: None,
                }),
            _ => Delivery::All,
        };
        if event == crate::running::STARTED && payload["kind"] == "pty" {
            if let Some(ring) = payload["id"]
                .as_str()
                .and_then(|id| state.rings.get_mut(id))
            {
                ring.agent = payload["about"]["kind"] != "shell";
                if let Some(session) = payload["about"]["id"].as_str() {
                    ring.conversation = Some(session.to_owned());
                }
            }
        }
        if event == PTY_SIZED || event == crate::show::CONDUCT_REQUEST {
            let State { clients, rings, .. } = &mut *state;
            for (pty, ring) in rings {
                if event == PTY_SIZED && payload["id"] != *pty {
                    continue;
                }
                for (&id, client) in clients.iter().filter(|(_, c)| c.hidden(pty)) {
                    self.catch_up(pty, ring, id, &client.queue, None, false);
                }
            }
        }
        if event == crate::pty::SESSION_ENDED {
            if let Some(id) = payload.get("id").and_then(Value::as_str) {
                let id = id.to_string();
                self.end_ring(&mut state, &id, seq, payload.clone());
            }
        }
        let run_id = (event == crate::integrated::INTEGRATED_EVENT)
            .then(|| payload["id"].as_str())
            .flatten();
        state.record_news(event, &payload, run_id, seq);
        let stream = match run_id {
            Some(id) if chord_link::protocol::stream_piece(&payload).is_some() => {
                StreamChange::Piece(id.to_owned())
            }
            Some(id) if payload["type"] == "ended" => StreamChange::End(id.to_owned()),
            _ => StreamChange::Other,
        };
        // An oversized event evicts the whole log, including itself, in order.
        state.log_bytes += line.len() + phone.as_ref().map_or(0, |line| line.len());
        state.log.push_back(Logged {
            stream,
            audience,
            phone: phone.clone(),
            seq,
            at: now,
            line: Arc::clone(&line),
            withheld,
            delivery: delivery.clone(),
        });
        self.trim(&mut state, now);
        let over: Vec<ClientId> = state
            .clients
            .iter_mut()
            .filter(|(_, client)| {
                audience.takes(client.watch, client.phone_list) && (client.conducts || !withheld)
            })
            .filter(|(id, _)| match delivery {
                Delivery::All => true,
                Delivery::One { connection, .. } => **id == connection,
                _ => false,
            })
            .filter_map(|(id, client)| {
                let sent = phone
                    .as_ref()
                    .filter(|_| client.phone_list)
                    .unwrap_or(&line);
                let limit = self.limits.queue_bytes;
                let ok = if let Some(run) =
                    run_id.filter(|id| client.hidden(id) && !client.snapshots.contains_key(*id))
                {
                    client.hidden_event(run, &payload, seq, sent, limit)
                } else {
                    client.queue.put(Arc::clone(sent), limit)
                };
                (!ok).then_some(*id)
            })
            .collect();
        let closers = self.cut(&mut state, &over);
        drop(state);
        run(closers);
    }
}

/// Every file any client's viewer shows, each once.
fn watched_union(state: &State) -> Vec<std::path::PathBuf> {
    let mut union: Vec<std::path::PathBuf> = state.watched.values().flatten().cloned().collect();
    union.sort();
    union.dedup();
    union
}

fn run(closers: Vec<Closer>) {
    for closer in closers {
        closer();
    }
}

/// A `pty_output` event. With `jump`, its offset is past the bytes the
/// client was sent before, because the ring no longer held them: it says
/// `truncated`, and `restore` where `jump` holds the sequences that put a
/// reset terminal into the modes set at its offset.
fn output_line(pty: &str, offset: u64, data: &str, jump: Option<&str>) -> String {
    let mut payload = json!({ "id": pty, "data": data, "offset": offset });
    if let Some(restore) = jump {
        payload["truncated"] = json!(true);
        if !restore.is_empty() {
            payload["restore"] = json!(restore);
        }
    }
    json!({ "event": PTY_OUTPUT, "payload": payload }).to_string()
}

/// Milliseconds since the Unix epoch.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// How many of a pty's bytes fit in `room` bytes of queue once encoded.
fn encoded_room(room: usize) -> usize {
    room / 4 * 3
}

fn line(pty: &str, offset: u64, bytes: &[u8], jump: Option<&str>) -> Arc<str> {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    output_line(pty, offset, &data, jump).into()
}

/// A pty's latest output, and where in all of it that starts. What it holds
/// starts at a clean point: not inside an escape sequence or a UTF-8
/// character.
#[derive(Default)]
struct Ring {
    conversation: Option<String>,
    /// A terminal turn whose finish has yet to be reported.
    working: bool,
    /// Window reports can lag behind the hook that caused them.
    hooked: bool,
    stop_requested: Arc<std::sync::atomic::AtomicBool>,
    // The window infers turn activity from a terminal agent's byte rate.
    agent: bool,
    bytes: VecDeque<u8>,
    /// The offset of the first byte held, counted from the pty's first.
    start: u64,
    /// The effect of every byte before `start`.
    head: Vt,
    /// The bytes dropped past the cut so far while reaching a clean point.
    reach: usize,
    /// Who is sent its bytes, each with the offset it is held back at, if
    /// it is.
    attached: HashMap<ClientId, Option<u64>>,
    /// The sequence number of its end event, once it has ended.
    ended: Option<u64>,
    /// That event's payload less the id: its code and whether it was clean.
    end: Option<Value>,
    /// The window of the app this hub runs in, where it shows a pty a
    /// client started: sent every byte as it comes, until it says it is
    /// gone.
    here: Option<Output>,
}

impl Ring {
    fn accepts_news(&self) -> bool {
        self.ended.is_none()
            && !self
                .stop_requested
                .load(std::sync::atomic::Ordering::Acquire)
    }

    /// The offset of the next byte the pty writes.
    fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    /// Adds a pty's bytes, and drops the oldest past `cap`, then on to the
    /// first clean point, within a reach of `CLEAN_REACH` bytes. The bytes
    /// dropped go through the tracker of the ring's start.
    fn push(&mut self, bytes: &[u8], cap: usize) {
        self.bytes.extend(bytes);
        let over = self.bytes.len().saturating_sub(cap);
        for byte in self.bytes.drain(..over) {
            self.head.feed(byte);
        }
        self.start += over as u64;
        while !self.head.is_clean() {
            if self.reach >= CLEAN_REACH {
                self.head.force_clean();
                break;
            }
            let Some(byte) = self.bytes.pop_front() else {
                return;
            };
            self.head.feed(byte);
            self.start += 1;
            self.reach += 1;
        }
        self.reach = 0;
    }

    /// The offset of the first clean point at or after `at`, which the ring
    /// holds, within a reach of `CLEAN_REACH` bytes, and the sequences that
    /// put a reset terminal into the modes set up to there.
    fn clean_from(&self, at: u64) -> (u64, String) {
        let skip = (at - self.start) as usize;
        let mut vt = self.head.clone();
        let mut bytes = self.bytes.iter().copied();
        for byte in bytes.by_ref().take(skip) {
            vt.feed(byte);
        }
        let mut reached = 0;
        while !vt.is_clean() {
            let Some(byte) = bytes.next().filter(|_| reached < CLEAN_REACH) else {
                vt.force_clean();
                break;
            };
            vt.feed(byte);
            reached += 1;
        }
        (at + reached as u64, vt.restore())
    }

    /// Up to `most` bytes the ring holds from offset `at`, which it holds.
    fn piece(&self, at: u64, most: usize) -> Vec<u8> {
        let skip = (at - self.start) as usize;
        let until = self.bytes.len().min(skip + most);
        self.bytes.range(skip..until).copied().collect()
    }
}

// Conversation traffic goes first, but a continuously busy session
// must still leave room for picture replies.
const LINE_BURST: usize = 16;

/// What waits for one client, in order.
#[derive(Default)]
struct Queue {
    inner: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Default)]
struct Waiting {
    lines: VecDeque<Line>,
    /// Ordinary lines taken while a picture is waiting.
    ahead: usize,
    /// Picture replies are independent of the order of ordinary lines.
    pictures: VecDeque<Line>,
    /// How much waits, answers included.
    bytes: usize,
    /// How much of that is answers.
    answers: usize,
    /// How many lines the writer has taken.
    taken: u64,
    /// A line is being written: it has left the queue but not the client.
    writing: bool,
    closed: bool,
    /// The client is held back on a pty, and its writer asks the hub for
    /// the rest once it has drained to the low mark.
    held_back: bool,
    wake: Option<Instant>,
}

/// A line that waits, and whether it is an answer.
struct Line {
    text: Arc<str>,
    answer: bool,
}

impl Waiting {
    fn push(&mut self, text: Arc<str>, answer: bool, picture: bool) {
        self.bytes += text.len();
        if answer {
            self.answers += text.len();
        }
        let queue = if picture {
            &mut self.pictures
        } else {
            &mut self.lines
        };
        queue.push_back(Line { text, answer });
    }

    fn empty(&self) -> bool {
        self.lines.is_empty() && self.pictures.is_empty()
    }
}

impl Queue {
    /// Queues a line while less than `limit` waits besides answers, however
    /// long the line: false once that much waits, and the queue holds what
    /// it held. So a queue holds at most its limit and one line, and as
    /// much again in answers.
    fn put(&self, line: Arc<str>, limit: usize) -> bool {
        let mut waiting = self.inner.lock().expect("queue lock");
        if waiting.closed {
            return true;
        }
        if waiting.bytes - waiting.answers >= limit {
            return false;
        }
        waiting.push(line, false, false);
        self.changed.notify_all();
        true
    }

    /// Queues an answer, however long, once less than `limit` of answers
    /// waits: false where the client took no line for all of `patience`.
    fn put_answer(&self, line: Arc<str>, limit: usize, patience: Duration, picture: bool) -> bool {
        let mut waiting = self.inner.lock().expect("queue lock");
        while !waiting.closed && waiting.answers >= limit {
            let taken = waiting.taken;
            let (now, waited) = self
                .changed
                .wait_timeout_while(waiting, patience, |w| {
                    !w.closed && w.answers >= limit && w.taken == taken
                })
                .expect("queue lock");
            if waited.timed_out() {
                return false;
            }
            waiting = now;
        }
        if !waiting.closed {
            waiting.push(line, true, picture);
            self.changed.notify_all();
        }
        true
    }

    /// How much waits.
    fn bytes(&self) -> usize {
        self.inner.lock().expect("queue lock").bytes
    }

    fn hold_back(&self) {
        self.inner.lock().expect("queue lock").held_back = true;
    }

    /// Whether the client was held back on a pty and has drained to `low`
    /// since; it is no longer held back once this says so.
    fn drained_to(&self, low: usize) -> bool {
        let mut waiting = self.inner.lock().expect("queue lock");
        let resume = waiting.held_back && waiting.bytes <= low && !waiting.closed;
        if resume {
            waiting.held_back = false;
        }
        resume
    }

    /// Nothing more goes out, and what waits is let go.
    fn close(&self) {
        let mut waiting = self.inner.lock().expect("queue lock");
        waiting.closed = true;
        waiting.lines.clear();
        waiting.pictures.clear();
        waiting.bytes = 0;
        waiting.answers = 0;
        self.changed.notify_all();
    }

    // Keep the last burst observable even when no further bytes arrive.
    fn wake_at(&self, due: Instant) {
        let mut waiting = self.inner.lock().expect("queue lock");
        if waiting.wake.is_none_or(|at| due < at) {
            waiting.wake = Some(due);
            self.changed.notify_all();
        }
    }

    /// The next line to write, once there is one; None once closed.
    fn next(&self, mut activity: impl FnMut()) -> Option<Arc<str>> {
        let mut waiting = self.inner.lock().expect("queue lock");
        waiting.writing = false;
        self.changed.notify_all();
        loop {
            if waiting.closed {
                return None;
            }
            if waiting.wake.is_some_and(|at| Instant::now() >= at) {
                waiting.wake = None;
                drop(waiting);
                activity();
                waiting = self.inner.lock().expect("queue lock");
                continue;
            }
            let next = if !waiting.pictures.is_empty()
                && (waiting.lines.is_empty() || waiting.ahead >= LINE_BURST)
            {
                waiting.ahead = 0;
                waiting.pictures.pop_front()
            } else {
                if !waiting.pictures.is_empty() {
                    waiting.ahead += 1;
                }
                waiting.lines.pop_front()
            };
            if let Some(line) = next {
                waiting.bytes -= line.text.len();
                if line.answer {
                    waiting.answers -= line.text.len();
                }
                waiting.taken += 1;
                waiting.writing = true;
                // An answer may wait for the room this makes.
                self.changed.notify_all();
                return Some(line.text);
            }
            waiting = match waiting.wake {
                Some(at) => {
                    self.changed
                        .wait_timeout(waiting, at.saturating_duration_since(Instant::now()))
                        .expect("queue lock")
                        .0
                }
                None => self.changed.wait(waiting).expect("queue lock"),
            };
        }
    }

    /// Whether nothing waits behind the line being written: the moment to
    /// flush.
    fn is_empty(&self) -> bool {
        self.inner.lock().expect("queue lock").empty()
    }

    fn drained(&self, patience: Duration) -> bool {
        let waiting = self.inner.lock().expect("queue lock");
        let (waiting, _) = self
            .changed
            .wait_timeout_while(waiting, patience, |w| {
                !w.closed && (!w.empty() || w.writing)
            })
            .expect("queue lock");
        waiting.empty() && !waiting.writing
    }
}

/// A client's writer thread: writes what is queued until the queue closes
/// or a write fails, and in that case tells the hub the client is gone.
fn drain(hub: Weak<Hub>, id: ClientId, queue: Arc<Queue>, mut writer: Box<dyn Write + Send>) {
    let low = match hub.upgrade() {
        Some(hub) => hub.limits.pty_low(),
        None => return,
    };
    while let Some(line) = queue.next(|| {
        if let Some(hub) = hub.upgrade() {
            hub.resume(id, true);
        }
    }) {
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
        if queue.drained_to(low) {
            match hub.upgrade() {
                Some(hub) => hub.resume(id, false),
                None => return,
            }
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
    fn screens_follow_independent_runs_without_hiding_state_or_repeating_text() {
        let hub = Hub::new(Limits::default());
        let join = |shown| {
            let lines = Lines::default();
            let id = hub.connect(lines.writer(), None, None).0;
            hub.on_screen(id, shown);
            (id, lines)
        };
        let (one, a) = join(Some(HashSet::from(["a".into()])));
        let (_, b) = join(Some(HashSet::from(["b".into()])));
        let (_, legacy) = join(None);
        let say = |id, seq, text| {
            hub.emit("integrated_event",
            json!({"id":id,"type":"text","block":"x","parent":null,"done":false,"seq":seq,"text":text}))
        };
        for (i, text) in ["start", " mid", " end"].into_iter().enumerate() {
            say("a", i + 1, text);
            say("b", i + 1, text);
        }
        hub.emit("sessions_held", json!({"rows":[]}));
        let heard =
            |lines: &Lines| lines.until(|v| v.iter().any(|e| e["event"] == "sessions_held"));
        assert_eq!(seqs(&heard(&a)), [1, 2, 3, 5, 7]);
        assert_eq!(seqs(&heard(&b)), [1, 2, 4, 6, 7]);
        assert_eq!(seqs(&heard(&legacy)), [1, 2, 3, 4, 5, 6, 7]);
        let both = Some(HashSet::from(["a".into(), "b".into()]));
        hub.on_screen(one, both.clone());
        hub.on_screen(one, both);
        say("b", 4, " live");
        hub.emit("integrated_event", json!({"id":"b","type":"questionAsked"}));
        let got = a.until(|v| v.iter().any(|e| e["payload"]["type"] == "questionAsked"));
        assert_eq!(seqs(&got), [1, 2, 3, 5, 7, 6, 8, 9]);
        assert_eq!(got[5]["payload"]["seq"], 3);
        assert_eq!(got[5]["payload"]["text"], " mid end");
    }

    // A disconnect can leave any prefix of what the host sent. A reveal
    // can put an older sequence number after a newer one from another run.
    #[test]
    fn replay_from_every_prefix_of_a_view_switch_delivers_each_piece_once() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        let mut full = HashMap::<String, String>::new();
        for (shown, order) in [("a", "baabbac"), ("b", "accbaa")] {
            hub.on_screen(id, Some(HashSet::from([shown.into()])));
            for run in order.chars() {
                let delta = format!("{},", hub.latest() + 1);
                full.entry(run.to_string()).or_default().push_str(&delta);
                hub.emit(
                    "integrated_event",
                    json!({"id":run, "type":"toolOutput", "call":"k", "delta":delta}),
                );
            }
        }
        hub.answer(id, &Message::ok(1, Value::Null));
        let sent = lines.until(|v| v.iter().any(|e| e["id"] == 1));
        hub.leave(id);
        for n in 0..sent.len() {
            let prefix = &sent[..n];
            let after = seqs(prefix).into_iter().max().unwrap_or(0);
            let pieces = prefix
                .iter()
                .map(|e| {
                    (
                        e["payload"]["id"].as_str().unwrap().to_owned(),
                        e["seq"].as_u64().unwrap(),
                    )
                })
                .collect();
            let rest = Lines::default();
            let (id, replay) = hub.join(
                rest.writer(),
                None,
                Some(after),
                Hello {
                    pieces,
                    ..Hello::default()
                },
                |_| None,
            );
            assert_ne!(replay, Replay::Refused);
            hub.answer(id, &Message::ok(2, Value::Null));
            let tail = rest.until(|v| v.iter().any(|e| e["id"] == 2));
            let mut got = HashMap::<String, String>::new();
            for line in prefix
                .iter()
                .chain(&tail)
                .filter(|line| line["event"] == "integrated_event")
            {
                let p = &line["payload"];
                got.entry(p["id"].as_str().unwrap().to_owned())
                    .or_default()
                    .push_str(p["delta"].as_str().unwrap());
            }
            assert_eq!(got, full, "after {n} lines");
            hub.leave(id);
        }
    }

    #[test]
    fn hidden_command_pieces_stay_on_their_side_of_each_snapshot() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.on_screen(id, Some(HashSet::new()));
        let piece = |seq, delta| {
            hub.emit(
                "integrated_event",
                json!({"id":"r","type":"commandOutput","command":"k","seq":seq,"delta":delta}),
            )
        };
        piece(2, "a");
        piece(3, "b");
        hub.snapshot(id, "r".into(), || {
            // A second snapshot can finish before the first queues its reply.
            hub.snapshot(id, "r".into(), || {
                hub.answer(id, &Message::ok(1, Value::Null))
            });
            piece(4, "c");
            piece(5, "d");
            piece(6, "e");
            hub.on_screen(id, None);
            hub.answer(id, &Message::ok(2, json!({"seq":5})));
        });
        let got = lines.until(|v| v.iter().any(|e| e["id"] == 2));
        let pieces: Vec<_> = got
            .iter()
            .filter_map(|line| {
                let p = &line["payload"];
                Some((p["seq"].as_u64()?, p["delta"].as_str()?))
            })
            .collect();
        assert_eq!(pieces, [(2, "a"), (3, "b"), (4, "c"), (5, "d"), (6, "e")]);
        assert_eq!(got[2]["id"], 1);

        hub.on_screen(id, Some(HashSet::new()));
        piece(7, "f");
        piece(8, "g");
        hub.answer(id, &Message::ok(3, Value::Null));
        let got = lines.until(|v| v.iter().any(|e| e["id"] == 3));
        assert_eq!(got[got.len() - 2]["payload"]["delta"], "f");
    }

    #[test]
    fn pending_hidden_output_wakes_the_writer_after_a_minute_without_new_events() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.on_screen(id, Some(HashSet::new()));
        let piece = |delta| {
            hub.emit(
                "integrated_event",
                json!({"id":"r","type":"toolOutput","call":"c","delta":delta}),
            )
        };
        piece("start");
        let before = Instant::now();
        piece("one");
        let after = Instant::now();
        piece("two");
        // Advance the pending deadline and wake the real writer.
        {
            let mut state = hub.lock();
            let c = state.clients.get_mut(&id).unwrap();
            let stream = c.streams.get_mut("r").unwrap();
            let due = stream.due.unwrap();
            assert!((before..=after).contains(&(due - Duration::from_secs(60))));
            assert_eq!(c.queue.inner.lock().unwrap().wake, Some(due));
            let now = Instant::now();
            stream.due = Some(now);
            c.queue.wake_at(now);
        }
        let got = lines.until(|v| v.len() >= 2);
        assert_eq!(got[1]["payload"]["delta"], "onetwo");
        assert_eq!(seqs(&got), [1, 3]);
    }

    #[test]
    fn a_complete_hidden_block_replaces_pending_pieces() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.on_screen(id, Some(HashSet::new()));
        for (text, done) in [("a", false), ("b", false), ("ab", true)] {
            hub.emit(
                "integrated_event",
                json!({"id":"r","type":"text","block":"b","text":text,"done":done}),
            );
        }
        hub.on_screen(id, None);
        hub.emit("mark", Value::Null);
        let got = lines.until(|v| v.iter().any(|e| e["event"] == "mark"));
        assert_eq!(seqs(&got), [1, 3, 4]);
        assert_eq!(got[1]["payload"]["text"], "ab");
    }

    #[test]
    fn hidden_pieces_never_cross_a_block_or_a_wait() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.on_screen(id, Some(HashSet::new()));
        for (kind, key, field) in [
            ("thinking", "block", "text"),
            ("toolInput", "call", "delta"),
            ("toolOutput", "call", "delta"),
            ("commandOutput", "command", "delta"),
        ] {
            for (item, text) in [
                ("a", "first"),
                ("a", "two"),
                ("a", "three"),
                ("b", "next"),
                ("b", "last"),
            ] {
                hub.emit(
                    "integrated_event",
                    json!({"id":"r","type":kind,key:item,field:text,"done":false}),
                );
            }
        }
        for kind in [
            "permissionAsked",
            "questionAsked",
            "answered",
            "limits",
            "toolFinished",
            "turnEnded",
            "ended",
            "other",
        ] {
            hub.emit("integrated_event", json!({"id":"r","type":kind}));
        }
        let got = lines.until(|v| v.iter().any(|e| e["payload"]["type"] == "other"));
        assert_eq!(
            seqs(&got),
            [
                1, 3, 4, 5, 6, 8, 9, 10, 11, 13, 14, 15, 16, 18, 19, 20, 21, 22, 23, 24, 25, 26,
                27, 28
            ]
        );
        assert_eq!(got[1]["payload"]["text"], "twothree");
        assert_eq!(got[5]["payload"]["delta"], "twothree");
    }

    #[test]
    fn hidden_terminal_activity_reaches_the_window_even_when_output_stops() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.open_ring("t", id);
        hub.emit(
            "started",
            json!({"id":"t","kind":"pty","about":{"kind":"terminal"}}),
        );
        hub.on_screen(id, Some(HashSet::new()));
        hub.output("t", b"prompt");
        hub.output("t", b"work");
        let got = lines.until(|v| bytes_of(v, "t").1.ends_with(b"work"));
        assert_eq!(bytes_of(&got, "t").1, b"promptwork");
    }

    #[test]
    fn a_hidden_shell_drains_before_resize_and_before_overwriting_scrollback() {
        let hub = Hub::new(Limits {
            ring_bytes: 32,
            ..Limits::default()
        });
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.open_ring("t", id);
        hub.on_screen(id, Some(HashSet::new()));
        hub.output("t", b"prompt");
        hub.output("t", b"old size");
        hub.emit(PTY_SIZED, json!({"id":"t","cols":80,"rows":24}));
        let got = lines.until(|v| v.iter().any(|e| e["event"] == PTY_SIZED));
        assert_eq!(bytes_of(&got, "t").1, b"promptold size");
        hub.output("t", b"new size");
        hub.output("t", &[b'x'; 40]);
        hub.on_screen(id, None);
        hub.emit("mark", Value::Null);
        let got = lines.until(|v| v.iter().any(|e| e["event"] == "mark"));
        assert_eq!(
            bytes_of(&got, "t").1,
            [b"promptold sizenew size".as_slice(), &[b'x'; 40]].concat()
        );
    }

    #[test]
    fn hidden_terminal_resumes_at_the_first_missing_byte_and_drains_before_exit() {
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        let id = hub.connect(lines.writer(), None, None).0;
        hub.open_ring("t", id);
        hub.output("t", b"before ");
        hub.on_screen(id, Some(HashSet::new()));
        hub.output("t", b"hidden ");
        hub.resume(id, false);
        hub.emit("mark", Value::Null);
        let got = lines.until(|v| v.iter().any(|e| e["event"] == "mark"));
        assert_eq!(bytes_of(&got, "t").1, b"before ");
        hub.on_screen(id, Some(HashSet::from(["t".into()])));
        hub.output("t", b"live ");
        hub.on_screen(id, Some(HashSet::new()));
        hub.output("t", b"bell\x07");
        hub.output("t", b"after");
        hub.emit("mark2", Value::Null);
        let got = lines.until(|v| v.iter().any(|e| e["event"] == "mark2"));
        assert_eq!(bytes_of(&got, "t").1, b"before hidden live bell\x07");
        hub.emit("session_ended", json!({"id":"t"}));
        let got = lines.until(|v| v.iter().any(|e| e["event"] == "session_ended"));
        assert_eq!(
            bytes_of(&got, "t"),
            (Some(0), b"before hidden live bell\x07after".to_vec())
        );
    }

    #[test]
    fn old_relay_phone_does_not_need_a_phone_list_flag() {
        let home = crate::scratch::Scratch::new("old-phone");
        let core = Core::in_home(Hub::new(Limits::default()), home.path().to_owned());
        core.sessions_held_here(vec![serde_json::from_value(json!({
            "token":"private", "project":crate::chats::path(home.path()), "harness":"test"
        }))
        .unwrap()]);
        use crate::account_crypto::wire::Platform;
        for platform in [Platform::Ios, Platform::Android, Platform::Linux] {
            let device = crate::caller::RelayDevice {
                id: [3; 16].into(),
                platform: Some(platform),
            };
            let answer = crate::caller::from_device(Some(device), || {
                crate::protocol::dispatch(&core, "sessions_held", json!({}), |_| Box::new(|_| true))
                    .unwrap()
            });
            assert_eq!(
                answer["rows"].as_array().unwrap().len(),
                usize::from(platform == Platform::Linux)
            );
        }
    }

    #[test]
    fn only_a_following_phone_gets_the_committed_card_without_paths_or_replay() {
        use crate::{
            account_crypto::wire::Platform,
            caller::{from_device, RelayDevice},
        };
        use chord_link::protocol::PRESENTATION_EVENT;
        crate::scratch::isolate();
        let home = crate::scratch::Scratch::new("presentation-follow");
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::in_home(hub.clone(), home.path().to_owned()));
        hub.know_core(&core);
        core.sessions_held_here(
            ["a", "b"]
                .into_iter()
                .map(|token| {
                    serde_json::from_value(json!({
            "token":token, "project":home.path(), "harness":"claude-code", "conversation":token
        })).unwrap()
                })
                .collect(),
        );
        crate::show::watch(
            hub.clone(),
            crate::show::requests_path(&home),
            |_| {},
            |_| {},
            |_| {},
            |_| {},
        )
        .unwrap();
        let join = |after| {
            let lines = Lines::default();
            let (id, _) = hub.join(
                lines.writer(),
                None,
                after,
                Hello {
                    phone_list: true,
                    ..Default::default()
                },
                |_| None,
            );
            (id, lines)
        };
        let (one, a) = join(None);
        let (two, b) = join(None);
        let (_, idle) = join(None);
        let phone = Some(RelayDevice {
            id: [3; 16].into(),
            platform: Some(Platform::Android),
        });
        let follow = |client, n, token: &str, follow| {
            from_device(phone, || {
                hub.serve(
                    &core,
                    client,
                    ask(
                        "phone_presentation_follow",
                        n,
                        json!({"token":token,"follow":follow}),
                    ),
                )
            })
        };
        follow(one, 1, "a", true);
        follow(two, 1, "b", true);
        assert_eq!(answer_to(&a, 1)["result"], true);
        assert_eq!(answer_to(&b, 1)["result"], true);
        let files = ["one.png", "two.png", "three.png"];
        for file in files {
            std::fs::write(home.join(file), [1]).unwrap();
        }
        let present = |token, call| {
            let line = json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{
                "name":"present","_meta":{"claudecode/toolUseId":call},"arguments":{"files":files}
            }});
            let result = crate::mcp::handle(
                crate::adapter::test_registry(),
                &home,
                &home,
                Some(token),
                &line.to_string(),
            )
            .unwrap();
            assert_ne!(result["result"]["isError"], true);
        };
        present("a", "toolu_one");
        let cards = |lines: &[Value]| {
            lines
                .iter()
                .filter(|l| l["event"] == PRESENTATION_EVENT)
                .map(|l| l["payload"]["row"].clone())
                .collect::<Vec<_>>()
        };
        let got = cards(&a.until(|lines| !cards(lines).is_empty()));
        assert_eq!(got[0]["call"], "toolu_one");
        assert_eq!(got[0]["files"].as_array().unwrap().len(), 3);
        assert!(got[0]["caption"].is_null());
        assert!(got[0].to_string().len() < 512);
        assert!(!got[0].to_string().contains("path"));
        assert_eq!(
            from_device(phone, || crate::presentations::history(&core, "a")).unwrap(),
            json!(got)
        );
        follow(one, 3, "a", false);
        follow(one, 2, "a", true);
        present("a", "toolu_two");
        present("b", "toolu_three");
        let other = cards(&b.until(|lines| !cards(lines).is_empty()));
        assert_eq!(other.len(), 1);
        assert_eq!(other[0]["call"], "toolu_three");
        let (renewed, replies) = join(None);
        let renew = |n, after: &Value| {
            from_device(phone, || {
                hub.serve(
                    &core,
                    renewed,
                    ask(
                        "phone_presentation_follow",
                        n,
                        json!({"token":"a","follow":true,"after":after,"generation":n}),
                    ),
                )
            });
            answer_to(&replies, n)["result"].clone()
        };
        let gap = renew(1, &got[0]["id"]);
        assert_eq!(gap.as_array().unwrap().len(), 1);
        assert_eq!(gap[0]["call"], "toolu_two");
        assert_eq!(renew(2, &gap[0]["id"]), json!([]));
        assert_eq!(renew(3, &json!("expired")).as_array().unwrap().len(), 2);
        let (_, replay) = join(Some(0));
        hub.emit("barrier", Value::Null);
        for (lines, count) in [(&a, 1), (&idle, 0), (&replay, 0)] {
            let heard = lines.until(|lines| lines.iter().any(|v| v["event"] == "barrier"));
            assert_eq!(cards(&heard).len(), count);
            assert!(!heard
                .iter()
                .any(|v| v["event"] == crate::show::PRESENT_REQUEST));
        }
    }

    #[test]
    fn desktop_present_requests_stay_off_phone_links_and_replay() {
        let hub = Hub::new(Limits::default());
        let join = |phone_list, after| {
            let lines = Lines::default();
            hub.join(
                lines.writer(),
                None,
                after,
                Hello {
                    phone_list,
                    ..Default::default()
                },
                |_| None,
            );
            lines
        };
        let desktop = join(false, None);
        let phone = join(true, None);
        let request = json!({"files":["/private/file.png"],"cwd":"/private"});
        hub.emit(crate::show::PRESENT_REQUEST, request.clone());
        let event = json!({"name":"mcp__chord__present","input":request});
        hub.emit("integrated_event", event.clone());
        for lines in [phone, join(true, Some(0))] {
            let heard = lines.until(|lines| !lines.is_empty());
            assert_eq!(heard[0]["payload"], event);
            assert_eq!(seqs(&heard), [2]);
        }
        assert_eq!(
            desktop.until(|lines| !lines.is_empty())[0]["payload"],
            request
        );
    }

    #[test]
    fn phone_lists_omit_chats_in_answers_updates_and_replay() {
        let home = crate::scratch::Scratch::new("phone-held");
        let hub = Hub::new(Limits::default());
        let core = Core::in_home(hub.clone(), home.path().to_owned());
        let join = |phone_list, after| {
            let lines = Lines::default();
            hub.join(
                lines.writer(),
                None,
                after,
                Hello {
                    phone_list,
                    ..Default::default()
                },
                |_| None,
            );
            lines
        };
        let desktop = join(false, None);
        let phone = join(true, None);
        let row = |token: &str, project: &std::path::Path, starter: Option<&str>| {
            serde_json::from_value::<crate::sessions_held::HeldRow>(json!({
                "token":token, "project":project, "harness":"test", "starter": starter
            }))
            .unwrap()
        };
        let chat = row("private", &crate::chats::path(home.path()), None);
        let child = row("review", &home.join("work/chats"), Some("private"));
        core.sessions_held_here(vec![chat, child.clone()]);
        let answer =
            crate::protocol::dispatch(&core, "sessions_held", json!({"phoneList":true}), |_| {
                Box::new(|_| true)
            })
            .unwrap();
        assert_eq!(answer["rows"].as_array().unwrap().len(), 1);
        assert_eq!(answer["rows"][0]["token"], "review");
        assert!(answer["rows"][0]["starter"].is_null());
        core.sessions_held_here(vec![child]);
        for lines in [phone, join(true, Some(0))] {
            let heard = lines.until(|lines| lines.len() >= 2);
            assert_eq!(seqs(&heard), [1, 2]);
            assert_eq!(heard[0]["payload"]["rows"].as_array().unwrap().len(), 1);
            assert_eq!(heard[0]["payload"]["rows"][0]["token"], "review");
            assert!(heard[0]["payload"]["rows"][0]["starter"].is_null());
            assert_eq!(heard[1]["payload"]["gone"], json!([]));
            assert_eq!(heard[1]["payload"]["rows"], json!([]));
        }
        let heard = desktop.until(|lines| lines.len() >= 2);
        assert_eq!(heard[0]["payload"]["rows"].as_array().unwrap().len(), 2);
        assert_eq!(heard[1]["payload"]["gone"], json!(["private"]));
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
        let (id, _) = hub.connect(Box::new(stuck), None, None);
        hub.emit("tick", json!(null));
        // Its queue never drains: flushing waits until the failed write has
        // closed it, and the client left in the same breath.
        assert!(!hub.flush(id, Duration::from_secs(120)));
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

    fn named(label: &str) -> By {
        By {
            client: format!("client-{label}"),
            label: label.to_string(),
        }
    }

    /// Joins a client named `label`, and hands back the clients it was
    /// told were there as it joined.
    fn join_as(hub: &Hub, lines: &Lines, label: &str) -> (ClientId, Vec<String>) {
        let mut told = Vec::new();
        let (id, _) = hub.join(
            lines.writer(),
            None,
            None,
            Hello {
                phone_list: false,
                watch: false,
                protocol: 1,
                who: named(label),
                conducts: true,
                ..Default::default()
            },
            |joined| {
                told = joined.clients.iter().map(|c| c.label.clone()).collect();
                None
            },
        );
        (id, told)
    }

    /// The labels of each `clients` event heard, in order.
    fn clients_told(lines: &[Value]) -> Vec<Vec<String>> {
        events(lines)
            .into_iter()
            .filter(|line| line["event"] == CLIENTS)
            .map(|line| {
                line["payload"]["clients"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| c["label"].as_str().unwrap().to_string())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn every_client_is_told_who_joins_and_who_leaves() {
        let hub = Hub::new(Limits::default());
        let studio = Lines::default();
        let (_, told) = join_as(&hub, &studio, "studio");
        assert_eq!(told, ["studio"]);
        let laptop = Lines::default();
        let (gone, told) = join_as(&hub, &laptop, "laptop");
        assert_eq!(told, ["studio", "laptop"]);
        laptop.until(|lines| clients_told(lines) == [vec!["studio", "laptop"]]);
        // A client with no id of its own is there but not listed.
        hub.connect(Lines::default().writer(), None, None);
        hub.leave(gone);
        let heard = studio.until(|lines| clients_told(lines).len() == 3);
        assert_eq!(
            clients_told(&heard),
            [vec!["studio"], vec!["studio", "laptop"], vec!["studio"]]
        );
        assert_eq!(hub.clients().len(), 1);
    }

    /// The conductor named on each `event` heard for the call `id`, in
    /// order.
    fn conductors(lines: &[Value], event: &str, id: &str) -> Vec<String> {
        events(lines)
            .into_iter()
            .filter(|line| line["event"] == event && line["payload"]["id"] == id)
            .map(|line| {
                line["payload"]["conductor"]
                    .as_str()
                    .unwrap_or("")
                    .to_string()
            })
            .collect()
    }

    fn call(id: &str, session: &str) -> Value {
        json!({ "id": id, "tool": "start", "arguments": {}, "cwd": "/srv/api", "session": session })
    }

    fn ask(method: &str, id: u64, params: Value) -> Request {
        Request {
            id,
            method: method.into(),
            params,
        }
    }

    /// The answer `lines` heard to the request numbered `id`.
    fn answer_to(lines: &Lines, id: u64) -> Value {
        lines
            .until(|lines| lines.iter().any(|l| l["id"] == id))
            .into_iter()
            .find(|l| l["id"] == id)
            .unwrap()
    }

    #[test]
    fn a_conductor_call_is_carried_out_by_the_client_that_started_the_caller() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        let (laptop, studio) = (Lines::default(), Lines::default());
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        let (on_studio, _) = join_as(&hub, &studio, "studio");
        crate::caller::acting(Some(named("studio")), || {
            core.starts()
                .started("integrated", "int-1", json!({ "token": "lead" }))
        });
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        // A session nobody here started goes to the one there longest.
        hub.emit(crate::show::BROWSER_REQUEST, call("b-1", "stranger"));
        for lines in [&laptop, &studio] {
            let heard = lines
                .until(|lines| conductors(lines, crate::show::BROWSER_REQUEST, "b-1").len() == 1);
            assert_eq!(
                conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
                ["client-studio"]
            );
            assert_eq!(
                conductors(&heard, crate::show::BROWSER_REQUEST, "b-1"),
                ["client-laptop"]
            );
        }
        // Only the conductor answers it.
        hub.serve(
            &core,
            on_laptop,
            ask("conduct_answer", 7, json!({ "id": "c-1", "content": "x" })),
        );
        assert_eq!(answer_to(&laptop, 7)["error"], "conducted from studio");
        // The conductor's question to the user is told to all; another's
        // is not.
        hub.serve(
            &core,
            on_laptop,
            ask(CONDUCT_ASKING, 8, json!({ "id": "c-1", "asking": true })),
        );
        hub.serve(
            &core,
            on_studio,
            ask(CONDUCT_ASKING, 8, json!({ "id": "c-1", "asking": true })),
        );
        answer_to(&laptop, 8);
        let heard =
            laptop.until(|lines| events(lines).iter().any(|l| l["event"] == CONDUCT_ASKING));
        let asked: Vec<_> = events(&heard)
            .into_iter()
            .filter(|l| l["event"] == CONDUCT_ASKING)
            .collect();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["payload"]["session"], "lead");
        assert_eq!(asked[0]["payload"]["conductor"], "client-studio");
        // Its answer closes the call, whatever the core makes of it.
        hub.serve(
            &core,
            on_studio,
            ask("conduct_answer", 9, json!({ "id": "c-1", "content": "x" })),
        );
        assert_ne!(answer_to(&studio, 9)["error"], "conducted from studio");
        assert!(!hub.lock().open.contains_key("c-1"));
    }

    #[test]
    fn a_call_whose_conductor_leaves_is_handed_to_the_one_there_longest() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits {
            handover_grace: Duration::from_secs(2),
            ..Limits::default()
        });
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        let (laptop, studio, box_) = (Lines::default(), Lines::default(), Lines::default());
        join_as(&hub, &laptop, "laptop");
        let (on_studio, _) = join_as(&hub, &studio, "studio");
        crate::caller::acting(Some(named("studio")), || {
            core.starts()
                .started("integrated", "int-1", json!({ "token": "lead" }))
        });
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        hub.leave(on_studio);
        let heard =
            laptop.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 2);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            ["client-studio", "client-laptop"]
        );
        // A call made while its starter is away goes to the one there; once
        // the starter is back, the next goes to it, and the one handed over
        // stays where it went.
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-2", "lead"));
        join_as(&hub, &box_, "studio");
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-3", "lead"));
        let heard =
            box_.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-3").len() == 1);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-3"),
            ["client-studio"]
        );
        assert!(conductors(&heard, crate::show::CONDUCT_REQUEST, "c-2").is_empty());
        assert_eq!(hub.lock().open["c-2"].conductor, "client-laptop");
    }

    #[test]
    fn a_client_that_does_not_conduct_is_never_named_nor_told_of_a_named_call() {
        let hub = Hub::new(Limits::default());
        let (old, new) = (Lines::default(), Lines::default());
        // An older desktop alone is told of a call, as it always was.
        hub.join(
            old.writer(),
            None,
            None,
            Hello {
                phone_list: false,
                watch: false,
                protocol: 1,
                who: named("old"),
                conducts: false,
                ..Default::default()
            },
            |_| None,
        );
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        let heard =
            old.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 1);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            [""]
        );
        // Once one that conducts is there, it is named, and the older one
        // is told of none of it, live or replayed.
        join_as(&hub, &new, "new");
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-2", "lead"));
        let heard =
            new.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-2").len() == 1);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            ["client-new"]
        );
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-2"),
            ["client-new"]
        );
        hub.emit("tick", json!({}));
        let heard = old.until(|lines| events(lines).iter().any(|line| line["event"] == "tick"));
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            [""]
        );
        assert!(conductors(&heard, crate::show::CONDUCT_REQUEST, "c-2").is_empty());
        let replay = Lines::default();
        hub.join(
            replay.writer(),
            None,
            Some(0),
            Hello {
                phone_list: false,
                watch: false,
                protocol: 1,
                who: named("old"),
                conducts: false,
                ..Default::default()
            },
            |_| None,
        );
        let heard = replay.until(|lines| events(lines).iter().any(|line| line["event"] == "tick"));
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            [""]
        );
        assert!(conductors(&heard, crate::show::CONDUCT_REQUEST, "c-2").is_empty());
    }

    #[test]
    fn a_conductor_back_within_the_grace_keeps_its_calls() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        let (laptop, studio, again) = (Lines::default(), Lines::default(), Lines::default());
        join_as(&hub, &laptop, "laptop");
        let (on_studio, _) = join_as(&hub, &studio, "studio");
        crate::caller::acting(Some(named("studio")), || {
            core.starts()
                .started("integrated", "int-1", json!({ "token": "lead" }))
        });
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        hub.leave(on_studio);
        // Past the presence grace, studio is no longer listed, and its
        // call is still its own.
        laptop.until(|lines| {
            let told = clients_told(lines);
            told.iter()
                .position(|names| names.len() == 2)
                .is_some_and(|both| told[both + 1..].iter().any(|names| names.len() == 1))
        });
        hub.hand_over();
        assert_eq!(hub.lock().open["c-1"].conductor, "client-studio");
        // Back with nothing replayed, it is told the call again as its own,
        // and nobody else ever is.
        let (on_again, _) = join_as(&hub, &again, "studio");
        let heard =
            again.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 1);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            ["client-studio"]
        );
        assert!(laptop
            .now()
            .iter()
            .filter(|line| line["event"] == crate::show::CONDUCT_REQUEST)
            .all(|line| line["payload"]["conductor"] == "client-studio"));
        let answered = hub.not_conductor(on_again, &json!({ "id": "c-1" }));
        assert_eq!(answered, None);
    }

    #[test]
    fn a_call_made_with_nobody_there_goes_to_the_first_to_come_while_it_waits() {
        let hub = Hub::new(Limits::default());
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        let mut late = call("w-1", "lead");
        late["tool"] = json!("wait");
        late["arguments"] = json!({ "deadline": 1 });
        hub.emit(crate::show::CONDUCT_REQUEST, late);
        let laptop = Lines::default();
        // Its first telling names nobody, as nobody was there.
        let (_, _) = hub.join(
            laptop.writer(),
            None,
            Some(0),
            Hello {
                phone_list: false,
                watch: false,
                protocol: 1,
                who: named("laptop"),
                conducts: true,
                ..Default::default()
            },
            |_| None,
        );
        let heard =
            laptop.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 2);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            ["", "client-laptop"]
        );
        // A call past its deadline is no one's to carry out.
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "w-1"),
            [""]
        );
        assert!(!hub.lock().open.contains_key("w-1"));
    }

    /// The sizes told of `pty`, each with the label of the client that
    /// set it.
    #[cfg(unix)]
    fn sized(lines: &[Value], pty: &str) -> Vec<(u64, u64, String)> {
        events(lines)
            .into_iter()
            .filter(|line| line["event"] == PTY_SIZED && line["payload"]["id"] == pty)
            .map(|line| {
                let payload = &line["payload"];
                (
                    payload["cols"].as_u64().unwrap(),
                    payload["rows"].as_u64().unwrap(),
                    payload["by"]["label"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn a_pty_runs_at_the_size_of_the_window_used_last_and_each_watches_its_own_files() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        let (laptop, studio) = (Lines::default(), Lines::default());
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        let (on_studio, _) = join_as(&hub, &studio, "studio");
        hub.serve(
            &core,
            on_laptop,
            ask(
                "pty_shell",
                1,
                json!({"project": "/tmp", "cols": 80, "rows": 24}),
            ),
        );
        let pty = answer_to(&laptop, 1)["result"]
            .as_str()
            .unwrap()
            .to_string();
        let resize = |client, id, cols: u16, rows: u16, active: bool| {
            hub.serve(
                &core,
                client,
                ask(
                    "pty_resize",
                    id,
                    json!({ "id": pty, "cols": cols, "rows": rows, "active": active }),
                ),
            )
        };
        resize(on_laptop, 2, 100, 30, true);
        resize(on_studio, 2, 80, 24, false);
        resize(on_studio, 3, 90, 20, true);
        resize(on_laptop, 3, 120, 40, false);
        // Laptop only measured, so it is told it runs at studio's size.
        let runs = &answer_to(&laptop, 3)["result"];
        assert_eq!(
            (runs["cols"].as_u64(), runs["rows"].as_u64()),
            (Some(90), Some(20))
        );
        assert_eq!(runs["by"]["label"], "studio");
        let heard = studio.until(|lines| sized(lines, &pty).len() == 2);
        assert_eq!(
            sized(&heard, &pty),
            [
                (100, 30, "laptop".to_string()),
                (90, 20, "studio".to_string())
            ]
        );
        hub.serve(
            &core,
            on_laptop,
            ask("watch_shown", 4, json!({ "files": ["/tmp/a"] })),
        );
        hub.serve(
            &core,
            on_studio,
            ask("watch_shown", 4, json!({ "files": ["/tmp/b", "/tmp/a"] })),
        );
        answer_to(&studio, 4);
        let union = |hub: &Hub| watched_union(&hub.lock());
        assert_eq!(
            union(&hub),
            [std::path::PathBuf::from("/tmp/a"), "/tmp/b".into()]
        );
        // Studio gone, the pty goes back to the size laptop last measured,
        // and laptop's files alone are watched.
        hub.leave(on_studio);
        let heard = laptop.until(|lines| sized(lines, &pty).len() == 3);
        assert_eq!(sized(&heard, &pty)[2], (120, 40, "laptop".to_string()));
        assert_eq!(union(&hub), [std::path::PathBuf::from("/tmp/a")]);
        hub.serve(&core, on_laptop, ask("pty_kill", 5, json!({ "id": pty })));
        answer_to(&laptop, 5);
    }

    #[test]
    fn a_client_that_connects_again_at_once_never_seems_to_have_gone() {
        let hub = Hub::new(Limits::default());
        let studio = Lines::default();
        join_as(&hub, &studio, "studio");
        let (first, _) = join_as(&hub, &Lines::default(), "laptop");
        let since = hub.clients()[1].since;
        hub.leave(first);
        let (again, told) = join_as(&hub, &Lines::default(), "laptop");
        assert_eq!(told, ["studio", "laptop"]);
        assert_eq!(hub.clients()[1].since, since, "there since it first came");
        // Two connections of one client are one entry.
        let (second, _) = join_as(&hub, &Lines::default(), "laptop");
        assert_eq!(hub.clients().len(), 2);
        hub.leave(second);
        hub.leave(again);
        let heard = studio.until(|lines| clients_told(lines).len() == 3);
        assert_eq!(
            clients_told(&heard),
            [vec!["studio"], vec!["studio", "laptop"], vec!["studio"]]
        );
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
                truncated: false,
                ended: None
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
                truncated: true,
                ended: None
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
                truncated: false,
                ended: None
            }
        );
        hub.output("pty-x", b"?");
        let heard = level.until(|lines| !lines.is_empty());
        assert_eq!(bytes_of(&heard, "pty-x"), (Some(12), b"?".to_vec()));

        assert!(hub.attach(e, "pty-nope", 0).is_err());
    }

    #[test]
    fn only_attached_clients_hear_a_pty_and_its_ring_outlives_its_end_in_the_log() {
        let hub = Hub::new(Limits::default());
        let (spawner, other) = (Lines::default(), Lines::default());
        let (a, _) = hub.connect(spawner.writer(), None, None);
        let (b, _) = hub.connect(other.writer(), None, None);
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
        // Bytes the reader had in hand as the end was told go nowhere.
        hub.output("pty-y", b"late");
        // One that was away hears the last of it while the end is logged,
        // and how it ended, since it missed the end itself.
        assert_eq!(
            hub.attach(b, "pty-y", 0).unwrap(),
            Attached {
                from: 0,
                truncated: false,
                ended: Some(json!({ "code": 0, "clean": true }))
            }
        );
        let heard = other.until(|lines| !bytes_of(lines, "pty-y").1.is_empty());
        assert_eq!(bytes_of(&heard, "pty-y"), (Some(0), b"bytes".to_vec()));
        hub.emit("after", json!(null));
        assert_eq!(spawner.until(|lines| lines.len() == 3)[2]["event"], "after");
        assert_eq!(other.until(|lines| lines.len() == 3)[2]["event"], "after");

        // A hub that logs nothing drops the ring with the end.
        let hub = Hub::new(Limits {
            log_bytes: 0,
            ..Limits::default()
        });
        let (a, _) = hub.connect(Lines::default().writer(), None, None);
        hub.open_ring("pty-z", a);
        hub.output("pty-z", b"bytes");
        hub.emit(crate::pty::SESSION_ENDED, json!({ "id": "pty-z" }));
        assert!(hub.attach(a, "pty-z", 0).is_err());
    }

    #[test]
    fn a_ring_trimmed_mid_character_starts_at_the_next_whole_one() {
        let hub = Hub::new(Limits {
            ring_bytes: 3,
            ..Limits::default()
        });
        let (a, _) = hub.connect(Lines::default().writer(), None, None);
        hub.open_ring("pty-u", a);
        // "a€b" is five bytes; the last three start inside the euro sign.
        hub.output("pty-u", "a€b".as_bytes());
        let late = Lines::default();
        let (b, _) = hub.connect(late.writer(), None, None);
        assert_eq!(
            hub.attach(b, "pty-u", 0).unwrap(),
            Attached {
                from: 4,
                truncated: true,
                ended: None
            }
        );
        let heard = late.until(|lines| !lines.is_empty());
        assert_eq!(bytes_of(&heard, "pty-u"), (Some(4), b"b".to_vec()));
    }

    /// A hub whose ring for `pty` holds `ring_bytes`, written `output`.
    fn ring_of(pty: &str, ring_bytes: usize, output: &[u8]) -> Arc<Hub> {
        let hub = Hub::new(Limits {
            ring_bytes,
            ..Limits::default()
        });
        let (a, _) = hub.connect(Lines::default().writer(), None, None);
        hub.open_ring(pty, a);
        hub.output(pty, output);
        hub
    }

    /// Attaches a new client to `pty` from offset 0 and hands back what it
    /// is answered and the first `pty_output` payload it is sent.
    fn first_piece(hub: &Arc<Hub>, pty: &str) -> (Attached, Value) {
        let late = Lines::default();
        let (b, _) = hub.connect(late.writer(), None, None);
        let attached = hub.attach(b, pty, 0).unwrap();
        let heard = late.until(|lines| !lines.is_empty());
        (attached, heard[0]["payload"].clone())
    }

    fn data_of(payload: &Value) -> Vec<u8> {
        crate::protocol::output_bytes(PTY_OUTPUT, payload)
            .unwrap()
            .1
    }

    #[test]
    fn a_ring_trimmed_inside_a_csi_sequence_starts_after_it() {
        let output = b"abc\x1b[38;5;208mX";
        // Cut after "abc\x1b[38;", inside the parameters.
        let hub = ring_of("pty-c", output.len() - 8, output);
        let (attached, payload) = first_piece(&hub, "pty-c");
        assert_eq!(
            attached,
            Attached {
                from: output.len() as u64 - 1,
                truncated: true,
                ended: None
            }
        );
        assert_eq!(payload["offset"], output.len() as u64 - 1);
        assert_eq!(data_of(&payload), b"X");
        assert!(payload.get("restore").is_none());
    }

    #[test]
    fn a_ring_trimmed_inside_a_hyperlink_starts_after_it() {
        for end in [&b"\x1b\\"[..], b"\x07"] {
            let mut output = b"ab\x1b]8;;http://example.com".to_vec();
            output.extend_from_slice(end);
            let link = output.len() as u64;
            output.extend_from_slice(b"link\x1b]8;;");
            output.extend_from_slice(end);
            // Cut after "ab\x1b]8;;ht", inside the URL.
            let hub = ring_of("pty-o", output.len() - 8, &output);
            let (attached, payload) = first_piece(&hub, "pty-o");
            assert_eq!(attached.from, link, "{end:?}");
            assert!(attached.truncated);
            assert_eq!(payload["offset"], link);
            assert!(data_of(&payload).starts_with(b"link"), "{end:?}");
        }
    }

    #[test]
    fn a_ring_says_the_modes_set_before_its_start() {
        let set = "\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h";
        let hub = ring_of("pty-m", 2, format!("{set}ok").as_bytes());
        let (attached, payload) = first_piece(&hub, "pty-m");
        assert!(attached.truncated);
        assert_eq!(data_of(&payload), b"ok");
        let restore = payload["restore"].as_str().unwrap();
        for mode in ["\x1b[?1049h", "\x1b[?2004h", "\x1b[?1000h", "\x1b[?1006h"] {
            assert!(restore.contains(mode), "{restore:?}");
        }
        assert_eq!(restore.matches('h').count(), 4);

        let reset = "\x1b[?1049l\x1b[?2004l\x1b[?1000l\x1b[?1006l";
        let hub = ring_of("pty-m", 2, format!("{set}{reset}ok").as_bytes());
        let (attached, payload) = first_piece(&hub, "pty-m");
        assert!(attached.truncated);
        assert!(payload.get("restore").is_none(), "{payload}");

        let hub = ring_of("pty-m", 2, format!("{set}\x1bc\x1b[?2004hok").as_bytes());
        let (_, payload) = first_piece(&hub, "pty-m");
        assert_eq!(payload["restore"], "\x1b[?2004h");
    }

    #[test]
    fn a_piece_that_is_not_truncated_has_no_restore() {
        let hub = ring_of("pty-n", 1024, b"\x1b[?1049hok");
        let (attached, payload) = first_piece(&hub, "pty-n");
        assert!(!attached.truncated);
        assert!(payload.get("truncated").is_none() && payload.get("restore").is_none());
    }

    #[test]
    fn a_clean_point_comes_with_the_modes_set_up_to_it() {
        let mut output = b"\x1b[?2004h\x1b[?1049h".to_vec();
        output.extend(std::iter::repeat_n(b'x', 5000));
        output.extend_from_slice(b"\x1b[?2004l");
        output.extend(std::iter::repeat_n(b'y', 5000));
        let hub = ring_of("pty-j", 1 << 20, &output);
        let state = hub.lock();
        let ring = state.rings.get("pty-j").unwrap();
        assert_eq!(
            ring.clean_from(5016),
            (5016, "\x1b[?1049h\x1b[?2004h".to_string())
        );
        assert_eq!(ring.clean_from(5020), (5024, "\x1b[?1049h".to_string()));
    }

    #[test]
    fn an_endless_sequence_is_trimmed_past_the_reach() {
        let mut output = b"\x1b]0;".to_vec();
        output.extend(std::iter::repeat_n(b'a', 3 * CLEAN_REACH));
        let hub = ring_of("pty-e", 2 * CLEAN_REACH, &output);
        let (attached, payload) = first_piece(&hub, "pty-e");
        let from = (output.len() - CLEAN_REACH) as u64;
        assert_eq!(attached.from, from);
        assert!(attached.truncated);
        assert_eq!(payload["offset"], from);
        assert_eq!(data_of(&payload).len(), CLEAN_REACH);
    }

    /// The byte a flood writes at `offset`.
    fn flood_byte(offset: u64) -> u8 {
        (offset % 251) as u8
    }

    fn flood(hub: &Hub, pty: &str, chunks: u64, chunk: u64) {
        for n in 0..chunks {
            let piece: Vec<u8> = (n * chunk..(n + 1) * chunk).map(flood_byte).collect();
            hub.output(pty, &piece);
        }
    }

    /// Checks the flood's bytes heard for `pty` from offset 0 are the ones
    /// written, with a jump only where a piece says `truncated`, and hands
    /// back the offset they reach and the number of jumps.
    fn joined(lines: &[Value], pty: &str) -> (u64, usize) {
        let (mut at, mut jumps) = (0, 0);
        for line in lines.iter().filter(|line| line["event"] == PTY_OUTPUT) {
            let payload = &line["payload"];
            if payload["id"] != pty {
                continue;
            }
            let offset = payload["offset"].as_u64().unwrap();
            if offset == at {
                assert!(payload.get("truncated").is_none(), "{payload}");
            } else {
                assert!(offset > at && payload["truncated"] == true, "a gap at {at}");
                jumps += 1;
            }
            let (_, bytes) = crate::protocol::output_bytes(PTY_OUTPUT, payload).unwrap();
            for (n, byte) in bytes.iter().enumerate() {
                assert_eq!(
                    *byte,
                    flood_byte(offset + n as u64),
                    "at {}",
                    offset + n as u64
                );
            }
            at = offset + bytes.len() as u64;
        }
        (at, jumps)
    }

    /// A client reading slower than a pty writes, as over a slow link.
    #[derive(Clone)]
    struct Slow(Lines);

    impl Write for Slow {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_micros(100));
            self.0.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_terminal_faster_than_its_client_skips_ahead_and_never_cuts_it_off() {
        let hub = Hub::new(Limits {
            queue_bytes: 64 * 1024,
            ring_bytes: 32 * 1024,
            ..Limits::default()
        });
        let lines = Lines::default();
        let (a, _) = hub.connect(Box::new(Slow(lines.clone())), None, None);
        hub.open_ring("pty-f", a);
        // 2 MB, far more than the queue lets wait.
        let (chunks, chunk) = (2048, 1024);
        flood(&hub, "pty-f", chunks, chunk);
        hub.emit(crate::pty::SESSION_ENDED, json!({ "id": "pty-f" }));
        let heard = lines.until(|lines| lines.iter().any(|line| line.get("seq").is_some()));
        assert_eq!(hub.attached(), 1, "the client was cut off");
        // It heard up to the last byte, all of it ahead of the end.
        let (end, jumps) = joined(&heard, "pty-f");
        assert_eq!(end, chunks * chunk);
        assert!(jumps > 0, "a 2 MB flood fit a 64 KB queue");
        assert_eq!(heard.last().unwrap()["event"], crate::pty::SESSION_ENDED);
    }

    /// A client that reads nothing until it is let go, and all of it after.
    #[derive(Clone, Default)]
    struct Gated(Lines, Arc<(Mutex<bool>, Condvar)>);

    impl Gated {
        fn let_go(&self) {
            *self.1 .0.lock().expect("gate lock") = true;
            self.1 .1.notify_all();
        }
    }

    impl Write for Gated {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let (open, changed) = &*self.1;
            let open = open.lock().expect("gate lock");
            drop(changed.wait_while(open, |open| !*open).expect("gate lock"));
            self.0.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_terminal_ending_while_its_client_is_held_back_never_cuts_it_off() {
        let hub = Hub::new(Limits {
            queue_bytes: 64 * 1024,
            ring_bytes: 64 * 1024,
            ..Limits::default()
        });
        let gated = Gated::default();
        let (a, _) = hub.connect(Box::new(gated.clone()), None, None);
        hub.open_ring("pty-h", a);
        // The client reads nothing, so it is held back past the pty mark,
        // and the ring holds more than the queue has room for at the end.
        let (chunks, chunk) = (128, 1024);
        flood(&hub, "pty-h", chunks, chunk);
        hub.emit(crate::pty::SESSION_ENDED, json!({ "id": "pty-h" }));
        assert_eq!(hub.attached(), 1, "the client was cut off");
        gated.let_go();
        let heard = gated
            .0
            .until(|lines| lines.iter().any(|line| line.get("seq").is_some()));
        let (end, jumps) = joined(&heard, "pty-h");
        assert_eq!(end, chunks * chunk);
        assert_eq!(jumps, 1);
        assert_eq!(heard.last().unwrap()["event"], crate::pty::SESSION_ENDED);
    }

    #[test]
    fn a_slow_client_hears_every_byte_of_a_flood_the_ring_holds() {
        let hub = Hub::new(Limits {
            queue_bytes: 64 * 1024,
            ring_bytes: 4 * 1024 * 1024,
            ..Limits::default()
        });
        let lines = Lines::default();
        let (a, _) = hub.connect(Box::new(Slow(lines.clone())), None, None);
        hub.open_ring("pty-g", a);
        let (chunks, chunk) = (2048, 1024);
        flood(&hub, "pty-g", chunks, chunk);
        let heard = lines.until(|lines| joined(lines, "pty-g").0 == chunks * chunk);
        assert_eq!(joined(&heard, "pty-g"), (chunks * chunk, 0));
        assert_eq!(hub.attached(), 1);
    }

    #[test]
    fn continuous_events_cannot_starve_picture_replies() {
        let q = Queue::default();
        for picture in ["first", "second"] {
            assert!(q.put_answer(picture.into(), 1024, Duration::ZERO, true));
        }
        for picture in ["first", "second"] {
            for _ in 0..LINE_BURST {
                assert!(q.put("event".into(), 1024));
                assert_eq!(q.next(|| unreachable!()).as_deref(), Some("event"));
            }
            assert!(q.put("event".into(), 1024));
            assert_eq!(q.next(|| unreachable!()).as_deref(), Some(picture));
        }
    }

    #[test]
    fn picture_parts_wait_behind_conversation_lines() {
        let q = Queue::default();
        assert!(q.put_answer("picture".into(), 1024, Duration::ZERO, true));
        assert!(q.put("event".into(), 1024));
        assert!(q.put_answer("reply".into(), 1024, Duration::ZERO, false));
        for expected in ["event", "reply", "picture"] {
            assert_eq!(q.next(|| unreachable!()).as_deref(), Some(expected));
        }
        assert_eq!(q.bytes(), 0);
    }

    #[test]
    fn an_answer_larger_than_the_queue_limit_goes_to_an_idle_client() {
        let hub = Hub::new(Limits {
            queue_bytes: 1024,
            ..Limits::default()
        });
        let lines = Lines::default();
        let (a, _) = hub.connect(lines.writer(), None, None);
        let big = "x".repeat(8 * 1024);
        hub.answer(a, &Message::ok(1, json!(big)));
        let heard = lines.until(|lines| !lines.is_empty());
        assert_eq!(heard[0]["id"], 1);
        assert_eq!(heard[0]["result"], json!(big));
        assert_eq!(hub.attached(), 1);
    }

    #[test]
    fn answers_past_the_limit_wait_for_room_and_never_cut_their_client_off() {
        let hub = Hub::new(Limits {
            queue_bytes: 1024,
            ..Limits::default()
        });
        let gated = Gated::default();
        let (a, _) = hub.connect(Box::new(gated.clone()), None, None);
        let big = "x".repeat(8 * 1024);
        // The client reads nothing: one answer is being written to it and
        // the next fills the queue past the limit.
        for id in 1..=2 {
            hub.answer(a, &Message::ok(id, json!(big)));
        }
        hub.emit("tick", json!(null));
        assert_eq!(hub.attached(), 1, "an event cut the client off");
        let asked: Vec<_> = (3..=10)
            .map(|id| {
                let (hub, big) = (Arc::clone(&hub), big.clone());
                std::thread::spawn(move || hub.answer(a, &Message::ok(id, json!(big))))
            })
            .collect();
        gated.let_go();
        for answer in asked {
            answer.join().unwrap();
        }
        let heard = gated.0.until(|lines| lines.len() == 11);
        let mut ids: Vec<u64> = heard
            .iter()
            .filter_map(|line| line.get("id")?.as_u64())
            .collect();
        ids.sort();
        assert_eq!(ids, (1..=10).collect::<Vec<_>>());
        assert_eq!(hub.attached(), 1);
    }

    #[test]
    fn a_client_that_takes_nothing_is_cut_off_by_the_answers_it_asked_for() {
        let hub = Hub::new(Limits {
            queue_bytes: 1024,
            answer_patience: Duration::ZERO,
            ..Limits::default()
        });
        let stuck = Stuck::default();
        let (a, _) = hub.connect(Box::new(stuck.clone()), stuck.closer(), None);
        let big = "x".repeat(8 * 1024);
        for id in 1..=3 {
            hub.answer(a, &Message::ok(id, json!(big)));
        }
        assert!(stuck.let_gone(), "its transport was never closed");
        assert_eq!(hub.attached(), 0);
    }

    // Compare each resumed reader with the unbatched output. At each
    // disconnect any prefix of what the host sent may have arrived.
    #[test]
    fn small_log_replay_preserves_output_across_random_views_and_drops() {
        #[derive(Default)]
        struct Reader {
            after: u64,
            pieces: HashMap<String, u64>,
            output: HashMap<String, String>,
        }

        impl Reader {
            fn take(&mut self, lines: &[Value]) {
                for line in lines {
                    let Some(seq) = line["seq"].as_u64() else {
                        continue;
                    };
                    self.after = self.after.max(seq);
                    let body = &line["payload"];
                    let run = body["id"].as_str().unwrap();
                    if chord_link::protocol::stream_piece(body).is_some() {
                        self.pieces.insert(run.into(), seq);
                    } else {
                        self.pieces.remove(run);
                    }
                    let key = body["block"]
                        .as_str()
                        .or(body["call"].as_str())
                        .unwrap_or("questions");
                    let text = self.output.entry(format!("{run}/{key}")).or_default();
                    if body["done"] == true {
                        text.clear();
                    }
                    text.push_str(
                        body["text"]
                            .as_str()
                            .or(body["delta"].as_str())
                            .unwrap_or("?"),
                    );
                }
            }
        }

        const RUNS: [&str; 3] = ["a", "b", "c"];
        'seeds: for seed in 1..=1500u64 {
            let mut bits = seed.wrapping_mul(0x9E3779B97F4A7C15);
            let mut pick = |limit: usize| {
                bits ^= bits << 13;
                bits ^= bits >> 7;
                bits ^= bits << 17;
                (bits % limit as u64) as usize
            };
            let hub = Hub::new(Limits {
                log_bytes: 2500,
                ..Limits::default()
            });
            let mut lines = Lines::default();
            let mut id = hub.connect(lines.writer(), None, None).0;
            let mut reader = Reader::default();
            let mut full = HashMap::<String, String>::new();
            let mut runs: Vec<Option<&str>> = Vec::new();
            for n in 1..=120 {
                let run = RUNS[pick(3)];
                let item = pick(2) + 1;
                let action = pick(14);
                match action {
                    9 | 10 => {
                        let shown = RUNS
                            .iter()
                            .filter(|_| pick(2) == 0)
                            .map(|s| s.to_string())
                            .collect();
                        hub.on_screen(id, Some(shown));
                    }
                    11 => {
                        hub.answer(id, &Message::ok(n, Value::Null));
                        let sent = lines.until(|v| v.iter().any(|e| e["id"] == n));
                        reader.take(&sent[..pick(sent.len() + 1)]);
                        hub.leave(id);
                        lines = Lines::default();
                        let hello = Hello {
                            pieces: reader.pieces.clone(),
                            ..Hello::default()
                        };
                        let replay;
                        (id, replay) =
                            hub.join(lines.writer(), None, Some(reader.after), hello, |_| None);
                        // Check the decision against every evicted event in the full history.
                        let state = hub.lock();
                        let evicted = runs.len() - state.log.len();
                        let missing = reader.after < evicted as u64
                            || runs[..evicted].iter().enumerate().any(|(i, run)| {
                                run.and_then(|id| reader.pieces.get(id))
                                    .is_some_and(|seen| *seen <= i as u64)
                            });
                        assert_eq!(replay == Replay::Refused, missing, "seed {seed}, step {n}");
                        if missing {
                            continue 'seeds;
                        }
                    }
                    12 => {
                        for stream in hub
                            .lock()
                            .clients
                            .get_mut(&id)
                            .unwrap()
                            .streams
                            .values_mut()
                        {
                            if stream.due.is_some() {
                                stream.due = Some(Instant::now());
                            }
                        }
                        hub.resume(id, true);
                    }
                    _ => {
                        let delta = format!("{n},");
                        let event = match action {
                            8 => {
                                full.entry(format!("{run}/questions"))
                                    .or_default()
                                    .push('?');
                                json!({"id":run,"type":"questionAsked","seq":n})
                            }
                            5 | 6 | 13 => {
                                full.entry(format!("{run}/c{item}"))
                                    .or_default()
                                    .push_str(&delta);
                                json!({"id":run,"type":"toolOutput","call":format!("c{item}"),"seq":n,"delta":delta})
                            }
                            _ => {
                                let text = full.entry(format!("{run}/t{item}")).or_default();
                                let done = action == 7;
                                if !done {
                                    text.push_str(&delta);
                                }
                                let said = if done { text.as_str() } else { &delta };
                                json!({"id":run,"type":"text","block":format!("t{item}"),"parent":null,"done":done,"seq":n,"text":said})
                            }
                        };
                        runs.push(chord_link::protocol::stream_piece(&event).map(|_| run));
                        let emit = || hub.emit("integrated_event", event);
                        if action == 13 {
                            hub.snapshot(id, run.into(), emit);
                        } else {
                            emit();
                        }
                    }
                }
            }
            hub.on_screen(id, None);
            hub.answer(id, &Message::ok(121, Value::Null));
            reader.take(&lines.until(|v| v.iter().any(|e| e["id"] == 121)));
            assert_eq!(reader.output, full, "seed {seed}");
        }
    }

    fn tool_piece(hub: &Hub, id: &str, delta: &str) {
        hub.emit(
            "integrated_event",
            json!({"id":id,"type":"toolOutput","call":"k","delta":delta}),
        );
    }

    fn tail_for(hub: &Hub, after: u64, id: &str, seen: u64) -> Option<Vec<u64>> {
        let pieces = HashMap::from([(id.to_owned(), seen)]);
        hub.lock()
            .tail(after, "", false, false, false, &pieces)
            .map(|lines| {
                lines
                    .iter()
                    .map(|line| {
                        serde_json::from_str::<Value>(line).unwrap()["seq"]
                            .as_u64()
                            .unwrap()
                    })
                    .collect()
            })
    }

    #[test]
    fn an_oversized_piece_evicts_the_previous_pieces_and_itself() {
        let hub = Hub::new(Limits {
            log_bytes: 1024,
            ..Limits::default()
        });
        tool_piece(&hub, "a", "first");
        tool_piece(&hub, "b", "first");
        tool_piece(&hub, "a", "pending");
        tool_piece(&hub, "b", &"x".repeat(2048));
        assert!(hub.lock().log.is_empty());
        assert_eq!(tail_for(&hub, 4, "a", 1), None);
        assert_eq!(tail_for(&hub, 4, "b", 2), None);
        tool_piece(&hub, "a", "more");
        hub.emit("mark", Value::Null);
        assert_eq!(tail_for(&hub, 6, "a", 3), Some(vec![5]));
        assert_eq!(tail_for(&hub, 6, "b", 4), Some(vec![]));
        assert_eq!(tail_for(&hub, 3, "a", 3), None);
    }

    fn terminal_row(hub: &Hub, run: &str, running: bool) {
        hub.emit(
            crate::sessions_held::SESSIONS_HELD,
            json!({"rows":[{"run":run,"terminal":true,"running":running}],"gone":[]}),
        );
    }

    #[cfg(unix)]
    #[test]
    fn terminal_news_ignores_quiet_while_a_requested_stop_is_pending() {
        struct QuietBeforeEnd(Arc<Hub>);
        impl Sink for QuietBeforeEnd {
            fn emit(&self, event: &str, payload: Value) {
                if event == crate::pty::SESSION_ENDED {
                    terminal_row(&self.0, payload["id"].as_str().unwrap(), false);
                }
            }
        }
        let hub = Hub::new(Limits::default());
        let lines = Lines::default();
        hub.connect(lines.writer(), None, None);
        let sessions = Arc::new(crate::pty::Sessions::default());
        let id = crate::pty::spawn(
            Arc::new(crate::events::Both {
                first: Arc::new(QuietBeforeEnd(hub.clone())),
                second: hub.clone(),
            }),
            sessions.clone(),
            portable_pty::CommandBuilder::new("/bin/cat"),
            portable_pty::PtySize::default(),
            |id| {
                hub.ring_here(id);
                Box::new(|_| true)
            },
            (),
        )
        .unwrap();
        terminal_row(&hub, &id, true);
        crate::pty::kill(&sessions, &id).unwrap();
        lines.until(|lines| {
            lines
                .iter()
                .any(|line| line["event"] == crate::pty::SESSION_ENDED)
        });
        assert_eq!(hub.lock().requested_stops.back(), Some(&(id, 0)));
    }

    #[test]
    fn terminal_news_ignores_late_rows_after_hooks() {
        let hub = Hub::new(Limits::default());
        hub.open_ring("p", 1);
        hub.emit(
            crate::SESSION_IDENTIFIED,
            json!({"ptyId":"p","sessionId":"chat"}),
        );
        let hook = |kind: &str| {
            hub.emit(
                crate::activity::SESSION_EVENT,
                json!({"sessionId":"chat","kind":kind}),
            )
        };
        hook("prompt");
        terminal_row(&hub, "p", false);
        assert!(!hub.lock().last_news.contains_key("p"));
        hook("stop");
        let finish = hub.latest();
        terminal_row(&hub, "p", true);
        terminal_row(&hub, "p", false);
        assert_eq!(hub.lock().last_news["p"], finish);
    }

    #[test]
    fn reconnect_after_a_gap_counts_a_terminal_finish_once() {
        let hub = Hub::new(Limits::default());
        let report = |run, running| terminal_row(&hub, run, running);
        let hook = |session: &str, kind: &str| {
            hub.emit(
                crate::activity::SESSION_EVENT,
                json!({"sessionId":session,"kind":kind}),
            );
        };
        for id in ["quiet", "hook", "busy", "rest"] {
            hub.open_ring(id, 1);
            report(id, id != "rest");
        }
        hub.open_ring("idle", 1);
        for id in ["hook", "idle"] {
            hub.emit(
                crate::SESSION_IDENTIFIED,
                json!({"ptyId":id,"sessionId":id}),
            );
        }
        hook("hook", "stop");
        hook("idle", "prompt");
        let before = hub.latest();
        hook("idle", "idle");
        report("quiet", false);
        let after = hub.latest();
        report("quiet", false);
        report("hook", false);
        hook("idle", "idle");
        hook("hook", "idle");
        report("rest", false);
        for id in ["quiet", "hook", "busy", "rest", "idle"] {
            hub.emit(crate::pty::SESSION_ENDED, json!({"id":id,"stopped":true}));
        }
        hub.trim(&mut hub.lock(), Instant::now() + hub.limits.log_age);
        for (cursor, quiet) in [
            (before, vec!["hook", "busy", "rest"]),
            (after, vec!["quiet", "hook", "busy", "rest", "idle"]),
        ] {
            hub.join(
                Lines::default().writer(),
                None,
                Some(cursor),
                Hello::default(),
                |joined| {
                    assert_eq!(joined.replay, Replay::Refused);
                    assert_eq!(joined.requested_stops, quiet);
                    None
                },
            );
        }
    }

    #[test]
    fn reconnect_after_a_gap_keeps_news_before_a_requested_stop() {
        let hub = Hub::new(Limits::default());
        hub.emit("integrated_event", json!({"id":"a","type":"turnEnded"}));
        hub.emit("integrated_event", json!({"id":"b","type":"questionAsked"}));
        hub.open_ring("p", 1);
        hub.emit(
            crate::SESSION_IDENTIFIED,
            json!({"ptyId":"p","sessionId":"chat"}),
        );
        hub.emit(
            crate::activity::SESSION_EVENT,
            json!({"sessionId":"chat","kind":"stop"}),
        );
        let caught_up = hub.latest();
        hub.emit(
            "integrated_event",
            json!({"id":"c","type":"turnEnded","stopped":true}),
        );
        for id in ["a", "b", "c"] {
            hub.emit(
                "integrated_event",
                json!({"id":id,"type":"ended","stopped":true}),
            );
        }
        hub.emit(crate::pty::SESSION_ENDED, json!({"id":"p","stopped":true}));
        hub.trim(&mut hub.lock(), Instant::now() + hub.limits.log_age);
        for (after, quiet) in [(0, vec!["c"]), (caught_up, vec!["a", "b", "c", "p"])] {
            hub.join(
                Lines::default().writer(),
                None,
                Some(after),
                Hello::default(),
                |joined| {
                    assert_eq!(joined.replay, Replay::Refused);
                    assert_eq!(joined.requested_stops, quiet);
                    None
                },
            );
        }
    }

    #[test]
    fn an_ended_run_remembers_missing_output_until_its_end_leaves_the_log() {
        let hub = Hub::new(Limits::default());
        tool_piece(&hub, "r", "start");
        tool_piece(&hub, "r", "pending");
        hub.trim(&mut hub.lock(), Instant::now() + hub.limits.log_age);
        hub.emit("mark", Value::Null);
        hub.emit("integrated_event", json!({"id":"r","type":"ended"}));
        assert_eq!(hub.lock().evicted_piece.get("r"), Some(&2));
        assert_eq!(tail_for(&hub, 3, "r", 1), None);
        assert_eq!(tail_for(&hub, 3, "r", 2), Some(vec![4]));
        hub.trim(&mut hub.lock(), Instant::now() + hub.limits.log_age);
        assert!(!hub.lock().evicted_piece.contains_key("r"));
        assert_eq!(tail_for(&hub, 3, "r", 2), None);
    }

    #[test]
    fn a_replay_across_an_event_too_large_for_the_log_is_refused() {
        let hub = Hub::new(Limits {
            log_bytes: 300,
            ..Limits::default()
        });
        hub.emit("tick", json!({ "n": 1 }));
        hub.emit("tick", json!({ "pad": "x".repeat(1000) }));
        hub.emit("tick", json!({ "n": 3 }));
        for after in [0, 1] {
            let (_, replay) = hub.connect(Lines::default().writer(), None, Some(after));
            assert_eq!(replay, Replay::Refused, "after {after}");
        }
        let lines = Lines::default();
        let (_, replay) = hub.connect(lines.writer(), None, Some(2));
        assert_eq!(replay, Replay::Tail { events: 1 });
        assert_eq!(seqs(&lines.until(|lines| !lines.is_empty())), [3]);
        let (_, replay) = hub.connect(Lines::default().writer(), None, Some(3));
        assert_eq!(replay, Replay::Tail { events: 0 });
    }

    #[test]
    fn clients_connecting_while_two_threads_emit_hear_every_event_once_in_order() {
        let hub = Hub::new(Limits::default());
        let emitters: Vec<_> = (0..2)
            .map(|_| {
                let hub = Arc::clone(&hub);
                std::thread::spawn(move || {
                    for n in 0..500 {
                        hub.emit("tick", json!({ "n": n }));
                    }
                })
            })
            .collect();
        let mut clients = Vec::new();
        for _ in 0..20 {
            let lines = Lines::default();
            let after = hub.latest();
            let (_, replay) = hub.connect(lines.writer(), None, Some(after));
            assert!(matches!(replay, Replay::Tail { .. }), "{replay:?}");
            clients.push((after, lines));
        }
        for emitter in emitters {
            emitter.join().unwrap();
        }
        hub.emit("done", json!(null));
        let last = hub.latest();
        assert_eq!(last, 1001);
        for (after, lines) in clients {
            let heard = lines.until(|lines| seqs(lines).last() == Some(&last));
            assert_eq!(seqs(&heard), (after + 1..=last).collect::<Vec<_>>());
        }
    }

    #[test]
    fn clients_attaching_while_a_pty_prints_hear_its_bytes_join_up() {
        let hub = Hub::new(Limits {
            ring_bytes: 4 * 1024 * 1024,
            ..Limits::default()
        });
        let spawner = Lines::default();
        let (a, _) = hub.connect(spawner.writer(), None, None);
        hub.open_ring("pty-c", a);
        let (chunks, chunk) = (2000, 512);
        let printer = {
            let hub = Arc::clone(&hub);
            std::thread::spawn(move || flood(&hub, "pty-c", chunks, chunk))
        };
        let mut watchers = Vec::new();
        for _ in 0..10 {
            let lines = Lines::default();
            let (b, _) = hub.connect(lines.writer(), None, None);
            assert!(!hub.attach(b, "pty-c", 0).unwrap().truncated);
            watchers.push(lines);
        }
        printer.join().unwrap();
        let total = chunks * chunk;
        for lines in watchers.iter().chain([&spawner]) {
            let heard = lines.until(|lines| joined(lines, "pty-c").0 == total);
            assert_eq!(joined(&heard, "pty-c"), (total, 0));
        }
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

    /// A desktop's window named as the conductor, and what it hears of the
    /// events the hub makes.
    fn desktop() -> (Arc<Hub>, Arc<Core>, Arc<crate::events::testing::Recorder>) {
        crate::scratch::isolate();
        let hub = Hub::new(Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        let window = Arc::new(crate::events::testing::Recorder::default());
        hub.conduct_here(named("desk"), window.clone());
        (hub, core, window)
    }

    fn window_heard(window: &crate::events::testing::Recorder, event: &str) -> Vec<Value> {
        window
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == event)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    #[test]
    fn a_desktop_s_window_conducts_every_call_and_no_client_does() {
        let (hub, core, window) = desktop();
        let laptop = Lines::default();
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        crate::caller::acting(Some(named("laptop")), || {
            core.starts()
                .started("integrated", "int-1", json!({ "token": "lead" }))
        });
        // Even a session the client started is conducted from the window.
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        let heard =
            laptop.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 1);
        assert_eq!(
            conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1"),
            ["client-desk"]
        );
        hub.serve(
            &core,
            on_laptop,
            ask("conduct_answer", 7, json!({ "id": "c-1", "content": "x" })),
        );
        assert_eq!(answer_to(&laptop, 7)["error"], "conducted from desk");
        // A client's word that it asks the user is not taken; the window's
        // is told to the clients and to the window.
        hub.serve(
            &core,
            on_laptop,
            ask(CONDUCT_ASKING, 8, json!({ "id": "c-1", "asking": true })),
        );
        answer_to(&laptop, 8);
        hub.asking_here("c-1", true);
        let heard =
            laptop.until(|lines| events(lines).iter().any(|l| l["event"] == CONDUCT_ASKING));
        let asked: Vec<_> = events(&heard)
            .into_iter()
            .filter(|l| l["event"] == CONDUCT_ASKING)
            .collect();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["payload"]["conductor"], "client-desk");
        assert_eq!(window_heard(&window, CONDUCT_ASKING).len(), 1);
        // The window's answer closes the call.
        hub.answered_here("c-1");
        assert!(!hub.lock().open.contains_key("c-1"));
    }

    /// The requests of the plugin lines a client was told of, once it has
    /// heard the event `last`.
    fn tells(lines: &Lines, last: &str) -> Vec<String> {
        let heard = lines.until(|lines| events(lines).iter().any(|l| l["event"] == last));
        events(&heard)
            .into_iter()
            .filter(|l| l["event"] == crate::plugins::PLUGIN_TELL)
            .map(|l| l["payload"]["request"].as_str().unwrap().to_string())
            .collect()
    }

    fn gesture(id: ClientId, client: &str) -> crate::events::PluginOrigin {
        crate::events::PluginOrigin {
            connection: id,
            client: client.into(),
            until: Instant::now() + Duration::from_secs(30),
        }
    }

    fn replay_plugin(hub: &Hub, label: &str, after: u64) -> Vec<String> {
        let lines = Lines::default();
        let (id, _) = hub.join(
            lines.writer(),
            None,
            Some(after),
            Hello {
                who: named(label),
                conducts: true,
                ..Hello::default()
            },
            |_| None,
        );
        let heard = lines.until(|lines| events(lines).iter().any(|l| l["event"] == "after"));
        hub.leave(id);
        events(&heard)
            .into_iter()
            .filter_map(|line| line["payload"]["request"].as_str().map(str::to_owned))
            .collect()
    }

    #[test]
    fn plugin_reconnect_recovers_a_tell_once_for_the_same_desktop() {
        let hub = Hub::new(Limits::default());
        let (id, _) = join_as(&hub, &Lines::default(), "laptop");
        let before = hub.latest();
        hub.emit(crate::plugins::PLUGIN_TELL, json!({"request":"missed"}));
        hub.emit("after", json!({}));
        assert!(replay_plugin(&hub, "laptop", before).is_empty());
        hub.leave(id);
        assert!(replay_plugin(&hub, "other", before).is_empty());
        assert_eq!(replay_plugin(&hub, "laptop", before), ["missed"]);
        assert!(replay_plugin(&hub, "laptop", before).is_empty());
    }

    #[test]
    fn plugin_reconnect_recovers_the_acting_desktops_replies_once() {
        let hub = Hub::new(Limits::default());
        let (id, _) = join_as(&hub, &Lines::default(), "laptop");
        let before = hub.latest();
        let replies = [
            crate::plugins::PLUGIN_START,
            crate::plugins::PLUGIN_SEND,
            crate::plugins::PLUGIN_OPEN_URL,
        ];
        for event in replies {
            hub.plugin_reply(
                Some(&gesture(id, &named("laptop").client)),
                event,
                json!({"request":event}),
            );
        }
        hub.emit("after", json!({}));
        assert!(replay_plugin(&hub, "laptop", before).is_empty());
        hub.leave(id);
        assert!(replay_plugin(&hub, "other", before).is_empty());
        assert_eq!(replay_plugin(&hub, "laptop", before), replies);
        assert!(replay_plugin(&hub, "laptop", before).is_empty());
    }

    #[test]
    fn plugin_reconnect_respects_the_original_deadline_and_anonymous_connections() {
        let hub = Hub::new(Limits::default());
        let (id, _) = join_as(&hub, &Lines::default(), "laptop");
        let before = hub.latest();
        let origin = gesture(id, &named("laptop").client);
        hub.leave(id);
        for request in ["expired", "fresh"] {
            hub.plugin_reply(
                Some(&origin),
                crate::plugins::PLUGIN_START,
                json!({"request":request}),
            );
            if request == "expired" {
                for logged in &mut hub.lock().log {
                    if let Delivery::One { until, .. } = &mut logged.delivery {
                        *until = Some(Instant::now());
                    }
                }
            }
        }
        let (old, _) = hub.connect(Lines::default().writer(), None, None);
        hub.plugin_reply(
            Some(&gesture(old, "")),
            crate::plugins::PLUGIN_SEND,
            json!({"request":"anonymous"}),
        );
        hub.leave(old);
        hub.emit("after", json!({}));
        assert_eq!(replay_plugin(&hub, "laptop", before), ["fresh"]);
    }

    #[test]
    fn plugin_reconnect_legacy_desktop_gets_live_tells_without_conducting() {
        let hub = Hub::new(Limits::default());
        let phone = Lines::default();
        hub.join(
            phone.writer(),
            None,
            None,
            Hello {
                phone_list: true,
                ..Hello::default()
            },
            |_| None,
        );
        let old = Lines::default();
        hub.join(
            old.writer(),
            None,
            None,
            Hello {
                who: named("older"),
                ..Hello::default()
            },
            |_| None,
        );
        hub.emit(crate::plugins::PLUGIN_TELL, json!({"request":"line"}));
        hub.emit("after", json!({}));
        assert!(tells(&phone, "after").is_empty());
        assert_eq!(tells(&old, "after"), ["line"]);
    }

    #[test]
    fn plugin_replies_go_to_the_acting_connection_only() {
        let (hub, _core, window) = desktop();
        let both = crate::events::Both {
            first: hub.clone(),
            second: window.clone(),
        };
        let (other, acting, old) = (Lines::default(), Lines::default(), Lines::default());
        join_as(&hub, &other, "same");
        let (client, _) = join_as(&hub, &acting, "same");
        let (anonymous, _) = hub.connect(old.writer(), None, None);
        for event in [
            crate::plugins::PLUGIN_START,
            crate::plugins::PLUGIN_SEND,
            crate::plugins::PLUGIN_OPEN_URL,
        ] {
            both.plugin_reply(None, event, json!("local"));
            both.plugin_reply(
                Some(&gesture(client, &named("same").client)),
                event,
                json!("acting"),
            );
            both.plugin_reply(Some(&gesture(anonymous, "")), event, json!("old"));
            assert_eq!(window_heard(&window, event), [json!("local")]);
        }
        hub.emit("after", json!({}));
        let received = |lines: &Lines| {
            let heard = lines.until(|lines| events(lines).iter().any(|l| l["event"] == "after"));
            events(&heard)
                .into_iter()
                .filter_map(|line| line["payload"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        assert!(received(&other).is_empty());
        assert_eq!(received(&acting), ["acting"; 3]);
        assert_eq!(received(&old), ["old"; 3]);
        let replay = Lines::default();
        hub.connect(replay.writer(), None, Some(0));
        assert!(received(&replay).is_empty());
    }

    #[test]
    fn only_one_desktop_replays_an_unclaimed_tell() {
        let hub = Hub::new(Limits::default());
        hub.emit(crate::plugins::PLUGIN_TELL, json!({"request":"waiting"}));
        hub.emit("after", json!({}));
        for (label, expected) in [("one", vec!["waiting"]), ("two", vec![])] {
            let lines = Lines::default();
            hub.join(
                lines.writer(),
                None,
                Some(0),
                Hello {
                    phone_list: false,
                    watch: false,
                    protocol: 1,
                    who: named(label),
                    conducts: true,
                    ..Default::default()
                },
                |_| None,
            );
            assert_eq!(tells(&lines, "after"), expected);
        }
    }

    #[test]
    fn a_plugin_s_line_goes_to_a_desktop_s_window_alone() {
        let (hub, _core, _window) = desktop();
        let (laptop, posing) = (Lines::default(), Lines::default());
        join_as(&hub, &laptop, "laptop");
        join_as(&hub, &posing, "desk");
        hub.emit(crate::plugins::PLUGIN_TELL, json!({ "request": "t-1" }));
        hub.emit("after", json!({}));
        assert!(tells(&laptop, "after").is_empty());
        assert!(tells(&posing, "after").is_empty());
    }

    #[test]
    fn a_plugin_s_line_goes_to_one_client_of_a_machine_with_no_window() {
        let hub = Hub::new(Limits::default());
        let (laptop, studio) = (Lines::default(), Lines::default());
        join_as(&hub, &laptop, "laptop");
        join_as(&hub, &studio, "studio");
        hub.emit(crate::plugins::PLUGIN_TELL, json!({ "request": "t-1" }));
        hub.emit("after", json!({}));
        let told = [tells(&laptop, "after"), tells(&studio, "after")].concat();
        assert_eq!(told, ["t-1"]);
        // A replay gives it to no other client either.
        let late = Lines::default();
        hub.join(
            late.writer(),
            None,
            Some(0),
            Hello {
                phone_list: false,
                watch: false,
                protocol: 1,
                who: named("late"),
                conducts: true,
                ..Default::default()
            },
            |_| None,
        );
        assert!(tells(&late, "after").is_empty());
    }

    #[test]
    fn no_client_conducts_for_a_desktop_whatever_its_hello_says() {
        let (hub, core, window) = desktop();
        // One client claims the window's own id, another gives none.
        let (posing, nameless) = (Lines::default(), Lines::default());
        let join = |lines: &Lines, who: By| {
            hub.join(
                lines.writer(),
                None,
                None,
                Hello {
                    phone_list: false,
                    watch: false,
                    protocol: 1,
                    who,
                    conducts: true,
                    ..Default::default()
                },
                |_| None,
            )
            .0
        };
        let on_posing = join(&posing, named("desk"));
        let on_nameless = join(&nameless, By::default());
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        posing.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 1);
        for (n, (client, lines)) in [(on_posing, &posing), (on_nameless, &nameless)]
            .into_iter()
            .enumerate()
        {
            let n = n as u64;
            hub.serve(
                &core,
                client,
                ask(
                    CONDUCT_ASKING,
                    10 + n,
                    json!({ "id": "c-1", "asking": true }),
                ),
            );
            answer_to(lines, 10 + n);
            hub.serve(
                &core,
                client,
                ask(
                    "conduct_answer",
                    20 + n,
                    json!({ "id": "c-1", "content": "x" }),
                ),
            );
            assert_eq!(answer_to(lines, 20 + n)["error"], "conducted from desk");
        }
        assert!(hub.lock().open.contains_key("c-1"));
        // Neither client's asking was told; the window's own is the first.
        hub.asking_here("c-1", false);
        let heard =
            posing.until(|lines| events(lines).iter().any(|l| l["event"] == CONDUCT_ASKING));
        let asked: Vec<_> = events(&heard)
            .into_iter()
            .filter(|l| l["event"] == CONDUCT_ASKING)
            .collect();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["payload"]["asking"], false);
        assert_eq!(window_heard(&window, CONDUCT_ASKING).len(), 1);
    }

    #[test]
    fn a_call_conducted_from_the_window_is_never_handed_over() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits {
            handover_grace: Duration::ZERO,
            ..Limits::default()
        });
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        hub.conduct_here(
            named("desk"),
            Arc::new(crate::events::testing::Recorder::default()),
        );
        let (laptop, studio) = (Lines::default(), Lines::default());
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        laptop.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 1);
        hub.leave(on_laptop);
        join_as(&hub, &studio, "studio");
        hub.hand_over();
        let heard = studio.until(|lines| !clients_told(lines).is_empty());
        assert!(conductors(&heard, crate::show::CONDUCT_REQUEST, "c-1").is_empty());
        assert_eq!(hub.lock().open["c-1"].conductor, "client-desk");
    }

    #[cfg(unix)]
    #[test]
    fn a_desktop_s_window_sizes_a_terminal_by_the_rule_a_client_does() {
        let (hub, core, window) = desktop();
        let laptop = Lines::default();
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        hub.serve(
            &core,
            on_laptop,
            ask(
                "pty_shell",
                1,
                json!({"project": "/tmp", "cols": 80, "rows": 24}),
            ),
        );
        let pty = answer_to(&laptop, 1)["result"]
            .as_str()
            .unwrap()
            .to_string();
        hub.serve(
            &core,
            on_laptop,
            ask(
                "pty_resize",
                2,
                json!({ "id": pty, "cols": 100, "rows": 30, "active": true }),
            ),
        );
        answer_to(&laptop, 2);
        // Only measured: the window is told it runs at the laptop's size.
        let runs = hub.resize_here(&core, &pty, 120, 40, false).unwrap();
        assert_eq!(runs["by"]["label"], "laptop");
        let runs = hub.resize_here(&core, &pty, 90, 20, true).unwrap();
        assert_eq!(runs["by"]["label"], "desk");
        let heard = laptop.until(|lines| sized(lines, &pty).len() == 2);
        assert_eq!(sized(&heard, &pty)[1], (90, 20, "desk".to_string()));
        let told = window_heard(&window, PTY_SIZED);
        assert_eq!(told.len(), 2);
        assert_eq!(told[1]["by"]["label"], "desk");
        // The laptop leaving leaves the window's size as it is.
        hub.leave(on_laptop);
        hub.forget_gone();
        assert_eq!(
            hub.lock().sizes[&pty].active.as_deref(),
            Some("client-desk")
        );
        core.pty_kill(&pty).unwrap();
    }

    #[test]
    fn a_terminal_the_window_started_is_kept_for_a_client_to_attach_to() {
        let (hub, _core, _window) = desktop();
        hub.ring_here("local-1");
        hub.output("local-1", b"before anyone came\r\n");
        let laptop = Lines::default();
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        assert!(!hub.followed("local-1"));
        let attached = hub.attach(on_laptop, "local-1", 0).unwrap();
        assert_eq!(attached.from, 0);
        assert!(hub.followed("local-1"));
        hub.output("local-1", b"and after");
        let heard =
            laptop.until(|lines| lines.iter().filter(|l| l["event"] == PTY_OUTPUT).count() == 2);
        let offsets: Vec<u64> = heard
            .iter()
            .filter(|l| l["event"] == PTY_OUTPUT)
            .map(|l| l["payload"]["offset"].as_u64().unwrap())
            .collect();
        assert_eq!(offsets, [0, 20]);
    }

    fn shown_here() -> (Arc<Mutex<Vec<u8>>>, Output) {
        let shown = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&shown);
        let output: Output = Box::new(move |bytes| {
            into.lock().unwrap().extend_from_slice(bytes);
            true
        });
        (shown, output)
    }

    #[test]
    fn the_window_shows_a_terminal_a_client_started_from_its_ring_then_live() {
        let (hub, _core, _window) = desktop();
        hub.ring_here("local-2");
        hub.output("local-2", b"\x1b[?1049hfrom the laptop\r\n");
        let (shown, output) = shown_here();
        assert_eq!(hub.attach_here("local-2", output).unwrap(), None);
        assert!(hub.followed("local-2"));
        hub.output("local-2", b"and on");
        assert_eq!(
            shown.lock().unwrap().as_slice(),
            b"\x1b[?1049hfrom the laptop\r\nand on"
        );
        hub.emit(
            crate::pty::SESSION_ENDED,
            json!({ "id": "local-2", "code": 0, "clean": true }),
        );
        assert!(!hub.followed("local-2"));
        let (_, again) = shown_here();
        let ended = hub.attach_here("local-2", again).unwrap();
        assert_eq!(ended, Some(json!({ "code": 0, "clean": true })));
        assert_eq!(
            hub.attach_here("nowhere", shown_here().1).unwrap_err(),
            "no such session"
        );
    }

    #[test]
    fn detaching_the_window_leaves_the_terminal_for_the_next_view() {
        let (hub, _core, _window) = desktop();
        hub.ring_here("local-4");
        let (first, output) = shown_here();
        hub.attach_here("local-4", output).unwrap();
        hub.detach_here("local-4");
        assert!(!hub.followed("local-4"));
        hub.output("local-4", b"still running");
        assert!(first.lock().unwrap().is_empty());
        let (next, output) = shown_here();
        hub.attach_here("local-4", output).unwrap();
        assert_eq!(next.lock().unwrap().as_slice(), b"still running");
    }

    #[test]
    fn a_window_gone_is_sent_no_more_of_a_terminal() {
        let (hub, _core, _window) = desktop();
        hub.ring_here("local-3");
        let calls = Arc::new(Mutex::new(0));
        let counted = Arc::clone(&calls);
        let output: Output = Box::new(move |_| {
            *counted.lock().unwrap() += 1;
            false
        });
        hub.attach_here("local-3", output).unwrap();
        hub.output("local-3", b"one");
        hub.output("local-3", b"two");
        assert_eq!(*calls.lock().unwrap(), 1);
        assert!(!hub.followed("local-3"));
    }

    #[test]
    fn a_returning_conductor_can_answer_after_grace() {
        crate::scratch::isolate();
        let hub = Hub::new(Limits {
            handover_grace: Duration::ZERO,
            ..Limits::default()
        });
        let core = Arc::new(Core::new(hub.clone()));
        hub.know_core(&core);
        let laptop = Lines::default();
        let (on_laptop, _) = join_as(&hub, &laptop, "laptop");
        hub.emit(crate::show::CONDUCT_REQUEST, call("c-1", "lead"));
        laptop.until(|lines| conductors(lines, crate::show::CONDUCT_REQUEST, "c-1").len() == 1);
        let question: crate::conduct_questions::Question = serde_json::from_value(json!({
            "request":"conduct-1","call":"c-1","session":"lead","from":"/p","project":"/q","prompt":"x",
            "worktree":false,"kind":"start","title":"t","fact":"f","line":"l","choices":[]})).unwrap();
        core.questions
            .lock()
            .unwrap()
            .push(crate::conduct_questions::Open {
                question,
                mark: "m".into(),
                run: "r".into(),
                conductor: "client-laptop".into(),
            });
        // The computer sleeps past the grace, with nobody else there.
        hub.leave(on_laptop);
        // Presence has its own grace even when handover is immediate.
        hub.lock().leaving.clear();
        hub.hand_over();
        assert!(core.questions.lock().unwrap().is_empty());
        assert_eq!(hub.lock().open["c-1"].conductor, "client-laptop");
        let back = Lines::default();
        let (again, _) = join_as(&hub, &back, "laptop");
        hub.serve(
            &core,
            again,
            ask(
                CONDUCT_ASKING,
                5,
                json!({"id":"c-1","asking":false,"request":"conduct-1"}),
            ),
        );
        assert_eq!(answer_to(&back, 5)["result"], "missing");
    }
}
