//! The phone's connection to one machine it follows.
//!
//! It is opened over a stream the relay carries, says hello naming the
//! protocols the phone speaks, and asks `sessions_held`. From then on the
//! machine's `sessions_held` events keep the rows. A machine whose Chord
//! has no hello, speaks no protocol the phone does, or has no
//! `sessions_held` is one to update, and its connection is closed.
//!
//! Every call goes through [`Machine::call`], which refuses a method that
//! is not one of [`PHONE_METHODS`]: a phone reads no arbitrary file or terminal.
//!
//! An event may come while the answer to `sessions_held` is on its way, and
//! the two cannot be ordered. Rows are taken from an answer only when no
//! event came while it was asked; otherwise it is asked again.
//!
//! The machine's conversation events, `integrated_event`, go to [`OnSaid`]
//! as they come. A connection that drops is opened again over a new stream
//! with [`Machine::reopen`], naming where it was in the machine's events: a
//! machine that still has what came after sends it, and nothing is lost.
//!
//! Whoever opened the machine says with [`Machine::announce`] when it can
//! be asked. [`Said::Opened`] then tells its rows, and whether everything
//! since the last connection was sent, which a first connection cannot
//! say. What changes of the rows is told from there on.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chord_link::connection::{Carried, Connection, Peer, CLOSED};
use chord_link::protocol::{
    can, pick, unknown_method, HISTORY_BY_ACCOUNT, PHONE_METHODS, PROTOCOL, PROTOCOL_OLDEST,
};
use chord_link::relay::journal::{Event as Recorded, Journal};
use serde_json::{json, Value};

use super::held::{answered, Changes, HeldRow, SESSIONS_HELD};

/// The event a machine's core sends each conversation event in.
pub const INTEGRATED_EVENT: &str = "integrated_event";
use super::Link;

/// Budget for opening a stream, greeting it, or reading its list.
pub use chord_link::relay_client::follow::STAGE_WAIT;

/// How long a call waits for a connection that opened to be announced,
/// which comes as soon as its rows are told.
const ANNOUNCE_WAIT: Duration = Duration::from_secs(5);

/// What the phone hears of a machine after it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// The rows changed.
    Changed,
    /// The connection closed.
    Closed,
}

pub type OnHeard = Arc<dyn Fn(Heard) + Send + Sync>;

/// What a machine says that a followed conversation needs.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// One of its conversation events, `{ id, type, ... }`.
    Event(Value),
    Presentation(Value),
    /// Its rows as they now stand.
    Rows(Vec<HeldRow>),
    /// It can be asked over a connection that opened, with its rows as they
    /// stand: whether it sent all that came since the last connection.
    Opened {
        resumed: bool,
        presentation_events: bool,
        rows: Vec<HeldRow>,
    },
}

pub type OnSaid = Arc<dyn Fn(Said) + Send + Sync>;

/// Nothing is listening for what a machine says.
pub fn unheard() -> OnSaid {
    Arc::new(|_| {})
}

/// What a machine told of its sessions, and whether what changes of it is
/// said on.
struct Standing {
    jobs: Vec<Value>,
    dirty: bool,
    refreshing: bool,
    told: Told,
    removed: Vec<String>,
    announced: bool,
}

enum Told {
    /// Not answered yet, with how many events came since it was last asked.
    Asking(usize),
    Held(Vec<HeldRow>),
    Update,
}

/// An open connection to a machine, and what it told.
pub struct Machine {
    journal: Option<Journal>,
    connection: Arc<Connection>,
    told: Arc<Mutex<Standing>>,
    /// The connection was announced.
    announced: Condvar,
    said: OnSaid,
    /// Every connection since it was last announced sent all that came
    /// since the one before.
    resumed: AtomicBool,
    /// The machine reads a history by its account's name.
    by_account: AtomicBool,
    conduct: AtomicBool,
    phone_commands: AtomicBool,
    phone_approvals: AtomicBool,
    starts: AtomicBool,
    makes_projects: AtomicBool,
    opens_folders: AtomicBool,
    presentations: AtomicBool,
    presentation_events: AtomicBool,
    subscription: AtomicU64,
    large_parts: AtomicBool,
    utf8_parts: AtomicBool,
    composer: AtomicBool,
    composer_harnesses: Mutex<Value>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Machine {
    /// Opens the machine over `carried`, says hello as `label`, and asks
    /// its sessions. It blocks until they are told, or until the machine
    /// turns out to need an update. `heard` is told of each change after,
    /// and `said` of what a followed conversation needs.
    pub fn open(
        carried: Carried,
        label: &str,
        heard: OnHeard,
        said: OnSaid,
    ) -> Result<Arc<Machine>, String> {
        Self::open_recording(carried, label, heard, said, None, STAGE_WAIT)
    }

    pub(super) fn open_recording(
        carried: Carried,
        label: &str,
        heard: OnHeard,
        said: OnSaid,
        journal: Option<Journal>,
        wait: Duration,
    ) -> Result<Arc<Machine>, String> {
        let told = Arc::new(Mutex::new(Standing {
            removed: Vec::new(),
            jobs: Vec::new(),
            dirty: false,
            refreshing: false,
            told: Told::Asking(0),
            announced: false,
        }));
        let events = Arc::clone(&told);
        let to_said = Arc::clone(&said);
        let connection = Connection::unopened(Box::new(move |event, payload| match event {
            SESSIONS_HELD => {
                let mut standing = lock(&events);
                if payload["projectJobsChanged"] == true {
                    standing.dirty = true;
                    drop(standing);
                    heard(Heard::Changed);
                    return;
                }
                if let Some(removed) = payload["removed"].as_array() {
                    standing
                        .removed
                        .extend(removed.iter().filter_map(Value::as_str).map(str::to_owned));
                }
                if let Some(rows) = payload["rows"].as_array() {
                    standing
                        .removed
                        .retain(|token| !rows.iter().any(|row| row["token"] == *token));
                }
                let announced = standing.announced;
                match &mut standing.told {
                    Told::Held(rows) => {
                        Changes::read(&payload).apply(rows);
                        // Said under the lock, so rows are said in the
                        // order they changed.
                        if announced {
                            to_said(Said::Rows(rows.clone()));
                        }
                    }
                    Told::Asking(count) => *count += 1,
                    Told::Update => return,
                }
                drop(standing);
                heard(Heard::Changed);
            }
            chord_link::protocol::PRESENTATION_EVENT => to_said(Said::Presentation(payload)),
            INTEGRATED_EVENT => to_said(Said::Event(payload)),
            CLOSED => heard(Heard::Closed),
            _ => {}
        }));
        connection.on_screen(Some(Vec::new()));
        let machine = Arc::new(Machine {
            journal,
            connection,
            told,
            announced: Condvar::new(),
            said,
            resumed: AtomicBool::new(false),
            by_account: AtomicBool::new(false),
            conduct: AtomicBool::new(false),
            phone_commands: AtomicBool::new(false),
            phone_approvals: AtomicBool::new(false),
            starts: AtomicBool::new(false),
            makes_projects: AtomicBool::new(false),
            opens_folders: AtomicBool::new(false),
            presentations: AtomicBool::new(false),
            presentation_events: AtomicBool::new(false),
            subscription: AtomicU64::default(),
            large_parts: AtomicBool::new(false),
            utf8_parts: AtomicBool::new(false),
            composer: AtomicBool::new(false),
            composer_harnesses: Mutex::new(Value::Null),
        });
        machine.start(carried, label, wait)?;
        Ok(machine)
    }

    /// Opens the machine again over a new stream, after its connection
    /// dropped, naming where it was in the machine's events. It blocks as
    /// [`Machine::open`] does.
    pub fn reopen(&self, carried: Carried, label: &str) -> Result<(), String> {
        self.reopen_within(carried, label, STAGE_WAIT)
    }

    pub(super) fn reopen_within(
        &self,
        carried: Carried,
        label: &str,
        wait: Duration,
    ) -> Result<(), String> {
        {
            let mut standing = lock(&self.told);
            standing.announced = false;
        }
        self.start(carried, label, wait)
    }

    /// Says that the machine can be asked, with its rows as they stand and
    /// what its connection sent. Called once whoever opened it answers for
    /// it, and nothing for a machine that told no rows.
    pub fn announce(&self) {
        let mut standing = lock(&self.told);
        let Told::Held(rows) = &standing.told else {
            return;
        };
        (self.said)(Said::Opened {
            resumed: self.resumed.swap(true, Ordering::SeqCst),
            presentation_events: self.presentation_events.load(Ordering::SeqCst),
            rows: rows.clone(),
        });
        standing.announced = true;
        self.announced.notify_all();
    }

    pub(super) fn screen(&self, run: Option<&str>) {
        self.connection
            .on_screen(Some(run.into_iter().map(str::to_owned).collect()));
    }

    /// Presence never waits behind a stalled connection for the normal call timeout.
    pub(super) fn report(&self, opening: u64, method: &str, params: Value) -> Option<Value> {
        if !PHONE_METHODS.contains(&method) {
            return None;
        }
        self.connection
            .call_on_within(opening, method, params, Duration::from_secs(5))
            .ok()
    }

    pub fn choices_changed(&self) {
        let _ = self.connection.call_within(
            "notification_choices_changed",
            json!({}),
            Duration::from_secs(5),
        );
    }

    /// A wake must be decided immediately, even during reconnection.
    pub(super) fn notification_opening(&self, token: &str) -> Option<u64> {
        let standing = lock(&self.told);
        let Told::Held(rows) = &standing.told else {
            return None;
        };
        (standing.announced
            && self.connection.is_alive()
            && self.notifications()
            && rows.iter().any(|r| r.token == token && !r.terminal))
        .then(|| self.connection.opening())
    }

    pub fn notifications(&self) -> bool {
        self.connection.accepts_notification_reports()
    }

    /// The daemon lifetime named by its greeting, absent on older daemons.
    pub fn instance(&self) -> Option<String> {
        self.connection.instance()
    }

    /// The connection that is up and the rows it told, once it was
    /// announced: until then the rows have not said which run each session
    /// has, and a run known from before may be another session's. None
    /// where the connection is down or is not announced in time.
    pub fn told(&self) -> Option<(u64, Vec<HeldRow>)> {
        let standing = lock(&self.told);
        let (standing, _) = self
            .announced
            .wait_timeout_while(standing, ANNOUNCE_WAIT, |standing| {
                !standing.announced && self.connection.is_alive()
            })
            .unwrap_or_else(PoisonError::into_inner);
        match &standing.told {
            Told::Held(rows) if standing.announced => {
                Some((self.connection.opening(), rows.clone()))
            }
            _ => None,
        }
    }

    /// Whether the machine reads a history by its account's name.
    pub fn reads_by_account(&self) -> bool {
        self.by_account.load(Ordering::SeqCst)
    }

    pub fn phone_commands(&self) -> bool {
        self.phone_commands.load(Ordering::SeqCst)
    }

    pub fn phone_approvals(&self) -> bool {
        self.phone_approvals.load(Ordering::SeqCst)
    }

    pub fn starts(&self) -> bool {
        self.starts.load(Ordering::SeqCst)
    }

    pub fn makes_projects(&self) -> bool {
        self.makes_projects.load(Ordering::SeqCst)
    }

    pub fn opens_folders(&self) -> bool {
        self.opens_folders.load(Ordering::SeqCst)
    }

    pub fn project_jobs(&self) -> Vec<Value> {
        lock(&self.told).jobs.clone()
    }

    // The broadcast carries no private job data. Coalesce progress events
    // while the list for this paired device is on the wire.
    pub fn needs_jobs(&self) -> bool {
        let mut state = lock(&self.told);
        if !self.makes_projects() || !state.dirty || state.refreshing {
            return false;
        }
        state.refreshing = true;
        state.dirty = false;
        true
    }

    pub fn refresh_jobs(&self) {
        let opening = self.connection.opening();
        let reply = self.call_on(opening, SESSIONS_HELD, json!({"phoneList":true}));
        let mut state = lock(&self.told);
        state.refreshing = false;
        if opening == self.connection.opening() {
            if let Ok(value) = reply {
                if let Some(jobs) = value["projectJobs"].as_array() {
                    state.jobs.clone_from(jobs);
                }
            } else {
                state.dirty = true;
                drop(state);
                self.close();
            }
        }
    }

    pub fn presentation_events(&self) -> bool {
        self.presentation_events.load(Ordering::SeqCst)
    }

    /// Order changes before sending. A second page never waits for the
    /// previous page's network reply, even on the same connection.
    pub(crate) fn follow_presentations(
        &self,
        watch: &super::watch::Watch,
        device: &str,
        token: &str,
        after: Option<&str>,
    ) -> Option<Value> {
        if !self.presentation_events() {
            return None;
        }
        let generation = self.subscription.fetch_add(1, Ordering::SeqCst) + 1;
        let current = watch.followed().filter(|s| s.machine == device);
        if current.as_ref().map(|s| s.token.as_str()) != after.map(|_| token) {
            return None;
        }
        let opening = self.connection.opening();
        self.report(
            opening,
            "phone_presentation_follow",
            json!({
                "token":token, "generation":generation, "follow":after.is_some(), "after":after
            }),
        )
    }

    pub fn presentations(&self) -> bool {
        self.presentations.load(Ordering::SeqCst)
    }

    /// Whether the machine advertises the phone's composer controls.
    pub fn composer_controls(&self) -> bool {
        self.composer.load(Ordering::SeqCst)
    }

    /// The phone's controls for the harness named by its session row.
    pub fn composer_harness(&self, harness: &str) -> Value {
        lock(&self.composer_harnesses)
            .as_array()
            .and_then(|list| list.iter().find(|h| h["id"] == harness))
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Says hello over `carried` and asks the sessions.
    fn start(&self, carried: Carried, label: &str, wait: Duration) -> Result<(), String> {
        let previous = self.instance();
        self.connection.reopen_carried(carried);
        let hello = self.connection.hello(
            json!({ "label": label, "phoneList": true, "can": [chord_link::protocol::FRAME_REPAIR, chord_link::protocol::ON_SCREEN, chord_link::protocol::PHONE_PRESENTATIONS, chord_link::protocol::PRESENTATION_EVENTS, chord_link::protocol::CONDUCT_QUESTIONS], "protocol": [PROTOCOL_OLDEST, PROTOCOL] }),
            wait,
        );
        let replay = hello.as_ref().is_ok_and(|answer| {
            chord_link::relay_client::follow::replayed(previous.as_deref(), answer)
        });
        if let Ok(answer) = &hello {
            let events = can(answer, chord_link::protocol::PRESENTATION_EVENTS);
            self.presentation_events.store(events, Ordering::SeqCst);
            if !replay {
                self.resumed.store(false, Ordering::SeqCst);
            }
            *lock(&self.composer_harnesses) = answer["composerHarnesses"].clone();
            self.presentations.store(
                can(answer, chord_link::protocol::PHONE_PRESENTATIONS),
                Ordering::SeqCst,
            );
            self.utf8_parts.store(
                can(answer, chord_link::protocol::PHONE_PRESENTED_UTF8),
                Ordering::SeqCst,
            );
            self.large_parts.store(
                can(answer, chord_link::protocol::PHONE_PRESENTED_LARGE_PARTS),
                Ordering::SeqCst,
            );
            self.phone_approvals.store(
                can(answer, chord_link::protocol::PHONE_APPROVALS),
                Ordering::SeqCst,
            );
            self.conduct.store(
                can(answer, chord_link::protocol::CONDUCT_QUESTIONS),
                Ordering::SeqCst,
            );
            self.makes_projects.store(
                can(answer, chord_link::protocol::PHONE_MAKE_PROJECTS),
                Ordering::SeqCst,
            );
            self.phone_commands.store(
                can(answer, chord_link::protocol::PHONE_COMMANDS),
                Ordering::SeqCst,
            );
            self.opens_folders.store(
                can(answer, chord_link::protocol::PHONE_OPEN_FOLDERS),
                Ordering::SeqCst,
            );
            self.starts.store(
                can(answer, chord_link::protocol::PHONE_START),
                Ordering::SeqCst,
            );
            self.composer.store(
                can(answer, chord_link::protocol::PHONE_COMPOSER),
                Ordering::SeqCst,
            );
            self.by_account
                .store(can(answer, HISTORY_BY_ACCOUNT), Ordering::SeqCst);
        }
        match greeting(hello) {
            Greeting::Speaks(peer) => self.connection.agree(peer),
            Greeting::Update => {
                self.needs_update();
                return Ok(());
            }
            Greeting::Failed(why) => {
                // A late greeting can move the cursor without a usable snapshot.
                lock(&self.told).told = Told::Asking(0);
                self.resumed.store(false, Ordering::SeqCst);
                self.connection.close();
                return Err(why);
            }
        }
        let resume = replay && matches!(lock(&self.told).told, Told::Held(_));
        let result = chord_link::relay_client::follow::catch_up(
            &self.connection,
            resume,
            wait,
            json!({"phoneList":true}),
            |ping| {
                if let Some(log) = &self.journal {
                    log.record(if ping {
                        Recorded::FollowReplay
                    } else {
                        Recorded::FollowList
                    });
                }
                if !ping {
                    lock(&self.told).told = Told::Asking(0);
                }
            },
            |answer, last| {
                let mut standing = lock(&self.told);
                if !matches!(standing.told, Told::Asking(0)) && !last {
                    return false;
                }
                standing.jobs = answer["projectJobs"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                standing.told = Told::Held(answered(&answer));
                standing.removed =
                    serde_json::from_value(answer["removed"].clone()).unwrap_or_default();
                true
            },
        );
        match result {
            Err(error) if !resume && unknown_method(&error) => {
                self.needs_update();
                Ok(())
            }
            other => other.inspect_err(|_| self.connection.close()),
        }
    }

    /// Whether the machine needs an update, and so is not opened again.
    pub fn outdated(&self) -> bool {
        matches!(lock(&self.told).told, Told::Update)
    }

    fn needs_update(&self) {
        lock(&self.told).told = Told::Update;
        self.connection.close();
    }

    /// Tokens the host explicitly archived or pruned.
    pub fn removed(&self) -> Vec<String> {
        lock(&self.told).removed.clone()
    }

    pub fn rows(&self) -> Option<Vec<HeldRow>> {
        match &lock(&self.told).told {
            Told::Held(rows) => Some(rows.clone()),
            _ => None,
        }
    }

    /// What the machine told of its sessions.
    pub fn link(&self) -> Link {
        match &lock(&self.told).told {
            Told::Asking(_) => Link::Connecting,
            Told::Held(rows) => Link::Held(
                rows.iter()
                    .cloned()
                    .map(|mut row| {
                        row.instance = self.instance();
                        if !self.phone_approvals() {
                            row.team_run = None;
                        }
                        if !self.conduct.load(Ordering::SeqCst) {
                            row.conduct.clear();
                        }
                        row
                    })
                    .collect(),
            ),
            Told::Update => Link::Update,
        }
    }

    /// Whether the connection is up, or the machine needs an update and so
    /// is not asked again.
    pub fn standing(&self) -> bool {
        self.connection.is_alive() || matches!(lock(&self.told).told, Told::Update)
    }

    /// Calls `method` on the machine, one of [`PHONE_METHODS`] only.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        if !PHONE_METHODS.contains(&method) {
            return Err(format!("the phone does not call {method}"));
        }
        self.connection.call(method, params)
    }

    /// The same, over the connection [`Machine::told`] named only.
    pub fn call_on(&self, opening: u64, method: &str, params: Value) -> Result<Value, String> {
        if !PHONE_METHODS.contains(&method) {
            return Err(format!("the phone does not call {method}"));
        }
        self.connection.call_on(opening, method, params)
    }

    /// Calls for the page with transport failures distinguished from refusals.
    pub fn call_for_phone(
        &self,
        opening: u64,
        method: &str,
        mut params: Value,
    ) -> Result<Value, crate::edge::Failure> {
        use crate::edge::Failure;
        if !PHONE_METHODS.contains(&method) {
            return Err(Failure::new(format!("the phone does not call {method}")));
        }
        if method == "phone_presented_file"
            && params.as_object_mut().and_then(|p| p.remove("smallParts"))
                != Some(Value::Bool(true))
            && params["preview"] != true
            && self.large_parts.load(Ordering::SeqCst)
        {
            params["large"] = json!(true);
        }
        let utf8 = method == "phone_presented_file"
            && params["large"] == true
            && params["path"].is_null()
            && self.utf8_parts.load(Ordering::SeqCst);
        if utf8 {
            params["utf8"] = json!(true);
        }
        let mut answer = self
            .connection
            .call_on_answer(opening, method, params)
            .map_err(Failure::of_call)?
            .map_err(Failure::refusal)?;
        // The WebView and cache have one byte representation, even when
        // adjacent parts use different encodings on the wire.
        if utf8 {
            if let Some(text) = answer.as_object_mut().and_then(|a| a.remove("utf8")) {
                use base64::{engine::general_purpose::STANDARD, Engine};
                let text = text
                    .as_str()
                    .filter(|text| {
                        text.len() <= 96 * 1024
                            && answer["mime"] == "text/html"
                            && answer["large"] == true
                            && answer.get("data").is_none()
                    })
                    .ok_or_else(|| Failure::new("Invalid file part."))?;
                answer["data"] = Value::String(STANDARD.encode(text.as_bytes()));
            }
        }
        Ok(answer)
    }

    pub fn close(&self) {
        self.connection.close();
    }
}

enum Greeting {
    Speaks(Peer),
    Update,
    Failed(String),
}

/// What the answer to the hello makes of the machine.
fn greeting(answer: Result<Value, String>) -> Greeting {
    let answer = match answer {
        // No hello: a build from before protocol numbers.
        Err(error) if unknown_method(&error) => return Greeting::Update,
        Err(error) if chord_link::protocol::refused(&error).is_some() => return Greeting::Update,
        Err(error) => return Greeting::Failed(error),
        Ok(answer) => answer,
    };
    let Some(picked) = answer["protocol"]
        .as_u64()
        .and_then(|picked| u32::try_from(picked).ok())
    else {
        return Greeting::Update;
    };
    match pick([picked, picked], [PROTOCOL_OLDEST, PROTOCOL]) {
        Ok(_) => Greeting::Speaks(Peer {
            protocol: Some(picked),
            version: answer["version"].as_str().unwrap_or("?").to_string(),
        }),
        Err(_) => Greeting::Update,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Instant;

    /// One direction of an in-memory stream.
    struct Pipe {
        from: mpsc::Receiver<Vec<u8>>,
        left: Vec<u8>,
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.left.is_empty() {
                match self.from.recv() {
                    Ok(bytes) => self.left = bytes,
                    Err(_) => return Ok(0),
                }
            }
            let n = buf.len().min(self.left.len());
            buf[..n].copy_from_slice(&self.left[..n]);
            self.left.drain(..n);
            Ok(n)
        }
    }

    struct Sink(Option<mpsc::Sender<Vec<u8>>>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            match &self.0 {
                Some(to) if to.send(buf.to_vec()).is_ok() => Ok(buf.len()),
                _ => Err(std::io::ErrorKind::BrokenPipe.into()),
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A machine's core at the far end of a stream, answered by `answer`
    /// for each request, which may also send events first.
    pub(crate) struct FarEnd {
        pub(crate) calls: Arc<Mutex<Vec<String>>>,
        /// The params of each request, in order.
        pub(crate) params: Arc<Mutex<Vec<Value>>>,
        to_phone: Arc<Mutex<Option<mpsc::Sender<Vec<u8>>>>>,
        pub(crate) ended: Arc<AtomicBool>,
    }

    pub(crate) type Answer = Box<dyn Fn(&str, &FarEnd) -> Result<Value, String> + Send>;

    impl FarEnd {
        pub(crate) fn start(answer: Answer) -> (Carried, FarEnd) {
            let (to_core, from_phone) = mpsc::channel::<Vec<u8>>();
            let (to_phone, from_core) = mpsc::channel::<Vec<u8>>();
            let to_phone = Arc::new(Mutex::new(Some(to_phone)));
            let far = FarEnd {
                calls: Arc::default(),
                params: Arc::default(),
                to_phone: Arc::clone(&to_phone),
                ended: Arc::default(),
            };
            let serving = FarEnd {
                calls: Arc::clone(&far.calls),
                params: Arc::clone(&far.params),
                to_phone: Arc::clone(&far.to_phone),
                ended: Arc::clone(&far.ended),
            };
            std::thread::spawn(move || {
                let lines = BufReader::new(Pipe {
                    from: from_phone,
                    left: Vec::new(),
                });
                for line in lines.lines() {
                    let Ok(line) = line else { break };
                    let request: Value = serde_json::from_str(&line).unwrap();
                    let method = request["method"].as_str().unwrap().to_string();
                    lock(&serving.calls).push(method.clone());
                    lock(&serving.params).push(request["params"].clone());
                    let reply = match answer(&method, &serving) {
                        Ok(result) => json!({ "id": request["id"], "result": result }),
                        Err(error) => json!({ "id": request["id"], "error": error }),
                    };
                    serving.send(&reply);
                }
            });
            let end_far = Arc::clone(&to_phone);
            let ended = Arc::clone(&far.ended);
            let carried = Carried {
                reader: Box::new(Pipe {
                    from: from_core,
                    left: Vec::new(),
                }),
                writer: Box::new(Sink(Some(to_core))),
                end: Box::new(move || {
                    ended.store(true, Ordering::SeqCst);
                    lock(&end_far).take();
                }),
                said: Arc::new(String::new),
            };
            (carried, far)
        }

        pub(crate) fn send(&self, line: &Value) {
            if let Some(to) = &*lock(&self.to_phone) {
                let _ = to.send(format!("{line}\n").into_bytes());
            }
        }

        pub(crate) fn event(&self, payload: Value) {
            self.send(&json!({ "event": SESSIONS_HELD, "payload": payload }));
        }

        /// Ends the stream from the machine's side.
        pub(crate) fn hang_up(&self) {
            lock(&self.to_phone).take();
        }
    }

    pub(crate) fn hello_ok() -> Result<Value, String> {
        Ok(
            json!({ "protocol": PROTOCOL, "version": "1.0.0", "machine": "m-1",
            "can": [HISTORY_BY_ACCOUNT] }),
        )
    }

    pub(crate) fn row(token: &str) -> Value {
        json!({ "token": token, "project": "/work/chord", "harness": "claude-code", "unread": false })
    }

    pub(crate) fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "waited for {what}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn tokens(machine: &Machine) -> Vec<String> {
        match machine.link() {
            Link::Held(rows) => rows.into_iter().map(|row| row.token).collect(),
            other => panic!("not held: {other:?}"),
        }
    }

    /// A row changes at the far end, and then the machine can be asked.
    fn far_rows_then_announce(machine: &Machine, far: &FarEnd) {
        far.event(json!({ "rows": [row("b")], "gone": [] }));
        until("the row is held", || tokens(machine).len() == 2);
        machine.announce();
    }

    fn quiet() -> OnHeard {
        Arc::new(|_| {})
    }

    #[test]
    fn folder_opening_has_its_own_capability() {
        let (carried, _far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => {
                let mut answer = hello_ok()?;
                answer["can"] = json!(["phoneMakeProjects", "phoneOpenFolders"]);
                Ok(answer)
            }
            "sessions_held" => Ok(json!({"rows":[]})),
            _ => Err("unexpected".into()),
        }));
        let machine = Machine::open(carried, "Phone", quiet(), unheard()).unwrap();
        assert!(machine.opens_folders());
    }

    #[test]
    fn project_progress_refreshes_only_the_private_list() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => {
                let mut answer = hello_ok()?;
                answer["can"] = json!(["phoneMakeProjects"]);
                Ok(answer)
            }
            "sessions_held" => Ok(json!({"rows":[],"projectJobs":[{"percent":71}]})),
            _ => Err("unexpected".into()),
        }));
        let machine = Machine::open(carried, "Phone", quiet(), unheard()).unwrap();
        assert!(machine.makes_projects());
        assert!(!machine.opens_folders());
        assert_eq!(machine.project_jobs()[0]["percent"], 71);
        far.event(json!({"projectJobsChanged":true}));
        until("the list needs a refresh", || lock(&machine.told).dirty);
        assert!(machine.needs_jobs());
        assert!(!machine.needs_jobs());
        machine.refresh_jobs();
        assert_eq!(
            *lock(&far.calls),
            ["hello", "sessions_held", "sessions_held"]
        );
    }

    #[test]
    fn says_hello_asks_the_sessions_and_follows_their_changes() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            "sessions_held" => Ok(json!({ "rows": [row("a"), row("b")] })),
            _ => Err("no".into()),
        }));
        let (heard_tx, heard_rx) = mpsc::channel();
        let heard_tx = Mutex::new(heard_tx);
        let machine = Machine::open(
            carried,
            "Pixel 9",
            Arc::new(move |heard| lock(&heard_tx).send(heard).unwrap()),
            unheard(),
        )
        .unwrap();
        assert_eq!(tokens(&machine), ["a", "b"]);
        assert_eq!(*lock(&far.calls), ["hello", "sessions_held"]);

        far.event(json!({ "rows": [row("c")], "gone": ["a"] }));
        assert_eq!(
            heard_rx.recv_timeout(Duration::from_secs(10)),
            Ok(Heard::Changed)
        );
        assert_eq!(tokens(&machine), ["b", "c"]);
        assert!(machine.standing());

        far.hang_up();
        assert_eq!(
            heard_rx.recv_timeout(Duration::from_secs(10)),
            Ok(Heard::Closed)
        );
        until("the connection is down", || !machine.standing());
    }

    #[test]
    fn tells_conversation_events_and_rows_and_picks_up_where_it_was_after_a_drop() {
        let hello = |far: &FarEnd| {
            let asked = lock(&far.params).last().cloned().unwrap_or_default();
            let resumed = asked["resume"] == json!({ "instance": "run-1", "seq": 5 });
            Ok(
                json!({ "protocol": PROTOCOL, "version": "1.0.0", "instance": "run-1",
                       "can": [chord_link::protocol::PRESENTATION_EVENTS],
                       "seq": if resumed { 5 } else { 0 }, "resumed": resumed }),
            )
        };
        let serve = move |method: &str, far: &FarEnd| match method {
            "hello" => hello(far),
            "ping" => {
                far.send(&json!({"event": INTEGRATED_EVENT, "seq": 6,
                    "payload": {"id":"int-1","type":"text","text":"replayed reply"}}));
                far.event(json!({"rows":[row("replayed")],"gone":["a"]}));
                Ok(Value::Null)
            }
            "sessions_held" => Ok(json!({ "rows": [row("a")] })),
            _ => Err("no".into()),
        };
        let (carried, far) = FarEnd::start(Box::new(serve));
        let (said_tx, said_rx) = mpsc::channel();
        let said_tx = Mutex::new(said_tx);
        let machine = Machine::open(
            carried,
            "Pixel 9",
            quiet(),
            Arc::new(move |said| lock(&said_tx).send(said).unwrap()),
        )
        .unwrap();
        let next = || said_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        machine.announce();
        assert!(
            matches!(next(), Said::Opened { resumed: false, rows, .. } if rows.len() == 1),
            "a first connection cannot say that nothing was missed"
        );
        let event = json!({ "id": "int-1", "type": "text", "text": "hi" });
        far.send(&json!({ "event": INTEGRATED_EVENT, "payload": event, "seq": 5 }));
        assert_eq!(next(), Said::Event(event));

        far.hang_up();
        until("the connection is down", || !machine.standing());
        let (carried, again) = FarEnd::start(Box::new(serve));
        machine.reopen(carried, "Pixel 9").unwrap();
        assert_eq!(
            lock(&again.params)[0]["resume"],
            json!({ "instance": "run-1", "seq": 5 })
        );
        assert_eq!(*lock(&again.calls), ["hello", "ping"]);
        assert_eq!(tokens(&machine), ["replayed"]);
        far_rows_then_announce(&machine, &again);
        // Opening triggers journal renewal only after the replayed message.
        assert!(matches!(next(), Said::Event(event) if event["text"] == "replayed reply"));
        assert!(
            matches!(next(), Said::Opened { resumed: true, presentation_events: true, rows } if rows.len() == 2),
            "rows that change before it can be asked are told once it can"
        );
        again.event(json!({ "rows": [], "gone": ["b"] }));
        assert!(matches!(next(), Said::Rows(rows) if rows.len() == 1));
        assert!(machine.standing());
        assert_eq!(tokens(&machine), ["replayed"]);
    }

    #[test]
    fn a_call_for_one_connection_does_not_go_over_the_next() {
        let serve = || -> Answer {
            Box::new(|method, _| match method {
                "hello" => hello_ok(),
                "sessions_held" => Ok(json!({ "rows": [row("a")] })),
                _ => Ok(Value::Null),
            })
        };
        let (carried, _first) = FarEnd::start(serve());
        let machine = Machine::open(carried, "Pixel 9", quiet(), unheard()).unwrap();
        machine.announce();
        let (before, _) = machine.told().unwrap();
        let (carried, next) = FarEnd::start(serve());
        machine.reopen(carried, "Pixel 9").unwrap();
        machine.announce();
        assert!(machine
            .call_on(before, "integrated_send", json!({ "id": "int-1" }))
            .is_err());
        assert_eq!(*lock(&next.calls), ["hello", "sessions_held"]);
        let (now, _) = machine.told().unwrap();
        machine
            .call_on(now, "integrated_send", json!({ "id": "int-9" }))
            .unwrap();
        assert_eq!(lock(&next.calls).last().unwrap(), "integrated_send");
    }

    #[test]
    fn what_a_connection_that_failed_did_not_send_is_told_by_the_next() {
        let serve = |resumed: bool, holds: bool| -> Answer {
            Box::new(move |method, _| match method {
                "hello" => Ok(json!({ "protocol": PROTOCOL, "version": "1.0.0",
                    "instance": "run-1", "seq": 0, "resumed": resumed })),
                "ping" if holds => Ok(Value::Null),
                "sessions_held" if holds => Ok(json!({ "rows": [row("a")] })),
                _ => Err("no".into()),
            })
        };
        let told = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&told);
        let (carried, _first) = FarEnd::start(serve(false, true));
        let machine = Machine::open(
            carried,
            "Pixel 9",
            quiet(),
            Arc::new(move |said| {
                if let Said::Opened { resumed, .. } = said {
                    lock(&into).push(resumed);
                }
            }),
        )
        .unwrap();
        machine.announce();
        let (carried, _second) = FarEnd::start(serve(false, false));
        assert!(machine.reopen(carried, "Pixel 9").is_err());
        for _ in 0..2 {
            let (carried, _next) = FarEnd::start(serve(true, true));
            machine.reopen(carried, "Pixel 9").unwrap();
            machine.announce();
        }
        assert_eq!(*lock(&told), [false, false, true]);
    }

    #[test]
    fn the_hello_names_the_phone_and_the_protocols_it_speaks_and_no_client() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            _ => Ok(json!({ "rows": [] })),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet(), unheard()).unwrap();
        assert_eq!(machine.link(), Link::Held(vec![]));
        assert_eq!(
            lock(&far.params)[0],
            json!({ "label": "Pixel 9", "phoneList": true, "can": [chord_link::protocol::FRAME_REPAIR, chord_link::protocol::ON_SCREEN, chord_link::protocol::PHONE_PRESENTATIONS, chord_link::protocol::PRESENTATION_EVENTS, chord_link::protocol::CONDUCT_QUESTIONS], "protocol": [PROTOCOL_OLDEST, PROTOCOL] })
        );
    }

    #[test]
    fn an_event_while_the_sessions_are_asked_has_them_asked_again() {
        let asked = Arc::new(Mutex::new(0));
        let counted = Arc::clone(&asked);
        let (carried, _far) = FarEnd::start(Box::new(move |method, far| match method {
            "hello" => hello_ok(),
            "sessions_held" => {
                let mut asked = lock(&counted);
                *asked += 1;
                if *asked == 1 {
                    far.event(json!({ "rows": [row("old")], "gone": [] }));
                    Ok(json!({ "rows": [row("old")] }))
                } else {
                    Ok(json!({ "rows": [row("new")] }))
                }
            }
            _ => Err("no".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet(), unheard()).unwrap();
        assert_eq!(tokens(&machine), ["new"]);
        assert_eq!(*lock(&asked), 2);
    }

    #[test]
    fn a_machine_without_sessions_held_needs_an_update_and_is_let_go() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            _ => Err("no such method: sessions_held".into()),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet(), unheard()).unwrap();
        assert_eq!(machine.link(), Link::Update);
        assert!(machine.standing(), "a machine to update is not asked again");
        until("the stream is ended", || far.ended.load(Ordering::SeqCst));
    }

    #[test]
    fn a_machine_that_speaks_no_protocol_of_the_phone_s_needs_an_update() {
        for hello in [
            Err("no such method: hello".to_string()),
            Ok(json!({ "version": "0.9.0" })),
            Ok(json!({ "protocol": PROTOCOL + 1, "version": "9.0.0" })),
            Err(chord_link::protocol::refusal(
                "0.9.0",
                [0, 0],
                [PROTOCOL_OLDEST, PROTOCOL],
                chord_link::protocol::Behind::Daemon,
            )),
        ] {
            let (carried, far) = FarEnd::start(Box::new(move |method, _| match method {
                "hello" => hello.clone(),
                _ => Ok(json!({ "rows": [] })),
            }));
            let machine = Machine::open(carried, "Pixel 9", quiet(), unheard()).unwrap();
            assert_eq!(machine.link(), Link::Update);
            assert_eq!(*lock(&far.calls), ["hello"]);
        }
    }

    #[test]
    fn a_machine_that_refuses_is_a_failure_and_its_stream_ends() {
        let (carried, far) = FarEnd::start(Box::new(|_, _| Err("not allowed".into())));
        assert_eq!(
            Machine::open(carried, "Pixel 9", quiet(), unheard()).err(),
            Some("not allowed".to_string())
        );
        until("the stream is ended", || far.ended.load(Ordering::SeqCst));
    }

    #[test]
    fn follows_one_journal_per_connection_and_keeps_cards_without_a_run() {
        use crate::sessions::watch::Watch;
        use chord_link::protocol::{PRESENTATION_EVENT, PRESENTATION_EVENTS};
        let watch = Arc::new(Watch::default());
        let from = watch.follow("desk", "a", None);
        let into = watch.clone();
        let (carried, far) = FarEnd::start(Box::new(|method, far| match method {
            "hello" => {
                let mut reply = hello_ok()?;
                reply["can"] = json!([PRESENTATION_EVENTS]);
                Ok(reply)
            }
            "sessions_held" => Ok(json!({"rows":[row("a")]})),
            "phone_presentation_follow" => {
                let params = lock(&far.params);
                let last = params.last().unwrap();
                if last["after"] == "refused" {
                    return Err("refused".into());
                }
                Ok(if last["follow"] == true {
                    json!([])
                } else {
                    json!(false)
                })
            }
            _ => Err("unexpected".into()),
        }));
        let machine = Machine::open(
            carried,
            "Phone",
            quiet(),
            Arc::new(move |said| into.heard("desk", said)),
        )
        .unwrap();
        machine.announce();
        assert_eq!(
            machine.follow_presentations(&watch, "desk", "a", Some("refused")),
            None
        );
        assert!(!far.ended.load(Ordering::SeqCst));
        assert_eq!(
            machine.follow_presentations(&watch, "desk", "a", Some("")),
            Some(json!([]))
        );
        for token in ["other", "a"] {
            far.send(
                &json!({"event":PRESENTATION_EVENT,"payload":{"token":token,"row":{"id":token}}}),
            );
        }
        // The reply follows both notifications on the same connection.
        machine.call("sessions_held", json!({})).unwrap();
        let rows: Vec<_> = watch
            .since(from)
            .unwrap()
            .into_iter()
            .filter_map(|i| i.presentation)
            .collect();
        assert_eq!(rows, [json!({"id":"a"})]);
        watch.unfollow("desk", "a");
        assert_eq!(
            machine.follow_presentations(&watch, "desk", "a", None),
            Some(json!(false))
        );
        assert_eq!(
            *lock(&far.calls),
            [
                "hello",
                "sessions_held",
                "phone_presentation_follow",
                "phone_presentation_follow",
                "sessions_held",
                "phone_presentation_follow"
            ]
        );
    }

    #[test]
    fn large_parts_require_the_computers_capability_and_skip_previews() {
        for supported in [false, true] {
            let (carried, far) = FarEnd::start(Box::new(move |method, _| {
                if method == "hello" {
                    let mut answer = hello_ok()?;
                    answer["can"] = json!([chord_link::protocol::PHONE_PRESENTATIONS]);
                    if supported {
                        answer["can"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!(chord_link::protocol::PHONE_PRESENTED_LARGE_PARTS));
                    }
                    return Ok(answer);
                }
                Ok(json!({"rows":[]}))
            }));
            let machine = Machine::open(carried, "Phone", quiet(), unheard()).unwrap();
            for (preview, small) in [(false, false), (true, false), (false, true)] {
                machine
                    .call_for_phone(
                        machine.connection.opening(),
                        "phone_presented_file",
                        json!({"preview":preview,"smallParts":small}),
                    )
                    .unwrap();
                let params = lock(&far.params);
                assert!(params.last().unwrap().get("smallParts").is_none());
                assert_eq!(
                    params.last().unwrap().get("large"),
                    (supported && !preview && !small).then_some(&Value::Bool(true))
                );
            }
        }
    }

    #[test]
    fn only_a_capable_host_can_send_text_parts_and_the_page_receives_bytes() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        for supported in [false, true] {
            let (carried, far) = FarEnd::start(Box::new(move |method, far| {
                if method == "hello" {
                    let mut answer = hello_ok()?;
                    answer["can"] = json!([
                        chord_link::protocol::PHONE_PRESENTATIONS,
                        chord_link::protocol::PHONE_PRESENTED_LARGE_PARTS
                    ]);
                    if supported {
                        answer["can"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!(chord_link::protocol::PHONE_PRESENTED_UTF8));
                    }
                    return Ok(answer);
                }
                if method == "phone_presented_file" {
                    let params = lock(&far.params);
                    let request = params.last().unwrap();
                    if request["utf8"] == true {
                        let text = if request["offset"] == 0 {
                            "船".to_owned()
                        } else {
                            "x".repeat(98305)
                        };
                        return Ok(json!({"mime":"text/html","large":true,"utf8":text}));
                    }
                    return Ok(json!({"data":STANDARD.encode("船")}));
                }
                Ok(json!({"rows":[]}))
            }));
            let machine = Machine::open(carried, "Phone", quiet(), unheard()).unwrap();
            let read = |params| {
                machine.call_for_phone(machine.connection.opening(), "phone_presented_file", params)
            };
            let answer = read(json!({"offset":0})).unwrap();
            assert_eq!(
                lock(&far.params).last().unwrap().get("utf8"),
                supported.then_some(&Value::Bool(true))
            );
            assert_eq!(answer["data"], STANDARD.encode("船"));
            assert!(answer.get("utf8").is_none());
            if supported {
                assert!(read(json!({"offset":98304})).is_err());
            }
            for params in [
                json!({"preview":true}),
                json!({"smallParts":true}),
                json!({"path":"x.png"}),
            ] {
                read(params).unwrap();
                assert!(lock(&far.params).last().unwrap().get("utf8").is_none());
            }
        }
    }

    #[test]
    fn composer_controls_and_starts_require_explicit_capabilities() {
        for supported in [false, true] {
            let (carried, _far) = FarEnd::start(Box::new(move |method, _| match method {
                "hello" => {
                    let mut answer = hello_ok()?;
                    if supported {
                        answer["can"] = json!([
                            chord_link::protocol::PHONE_COMPOSER,
                            chord_link::protocol::PHONE_COMMANDS,
                            chord_link::protocol::PHONE_APPROVALS,
                            chord_link::protocol::PHONE_START,
                            chord_link::protocol::PHONE_PRESENTATIONS,
                            chord_link::protocol::CONDUCT_QUESTIONS
                        ]);
                    }
                    Ok(answer)
                }
                _ => Ok(json!({ "rows": [] })),
            }));
            let machine = Machine::open(carried, "Phone", quiet(), unheard()).unwrap();
            assert_eq!(machine.composer_controls(), supported);
            assert_eq!(machine.phone_commands(), supported);
            assert_eq!(machine.phone_approvals(), supported);
            assert_eq!(machine.starts(), supported);
            assert_eq!(machine.presentations(), supported);
            assert_eq!(machine.conduct.load(Ordering::SeqCst), supported);
        }
    }

    #[test]
    fn choices_signal_is_empty_and_needs_its_own_capability() {
        for supported in [false, true] {
            let (carried, far) = FarEnd::start(Box::new(move |method, _| match method {
                "hello" => {
                    let mut answer = hello_ok()?;
                    answer["can"] = if supported {
                        json!(["notifications", "notificationRefresh"])
                    } else {
                        json!(["notifications"])
                    };
                    Ok(answer)
                }
                _ => Ok(json!({"rows":[]})),
            }));
            let machine = Machine::open(carried, "Phone", quiet(), unheard()).unwrap();
            machine.choices_changed();
            assert_eq!(lock(&far.calls).len(), if supported { 3 } else { 2 });
            if supported {
                assert_eq!(lock(&far.calls)[2], "notification_choices_changed");
                assert_eq!(lock(&far.params)[2], json!({}));
            }
        }
    }

    #[test]
    fn only_the_phone_s_methods_are_called() {
        let (carried, far) = FarEnd::start(Box::new(|method, _| match method {
            "hello" => hello_ok(),
            _ => Ok(json!({ "rows": [] })),
        }));
        let machine = Machine::open(carried, "Pixel 9", quiet(), unheard()).unwrap();
        for method in ["start", "pty_write", "read_file", "integrated_start"] {
            assert!(machine.call(method, Value::Null).is_err());
        }
        assert!(machine.call("ping", Value::Null).is_ok());
        assert_eq!(*lock(&far.calls), ["hello", "sessions_held", "ping"]);
    }
}
