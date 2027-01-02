//! One core and its hub, served to whoever connects: a client's hello is
//! answered with where it can resume from, or what runs where it cannot,
//! and every request after it goes through the hub. The daemon serves its
//! socket's connections so, and a desktop that hosts serves the sessions
//! other machines open through the relay so.
//!
//! A daemon also answers what `chord-remote` asks of the daemon itself:
//! to stop, to retire, its status, and its relay host's status. A desktop
//! answers none of them, so no other machine ends the app or its sessions
//! that way.

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
#[cfg(unix)]
use std::sync::atomic::Ordering;
#[cfg(unix)]
use std::sync::Condvar;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::caller::By;
use crate::events::Output;
use crate::hub::{ClientId, Closer, Hello, Hub, Replay};
use crate::protocol::{agreed, dispatch, Message, Request};
#[cfg(unix)]
use crate::protocol::{PROTOCOL, PROTOCOL_OLDEST};
use crate::Core;

/// The answer to a hello as its line, with `about.installed` saying how
/// this build was put where it runs from, so the desktop offers the one
/// command that updates it: `relay` for a build that hosts over the relay
/// and updates itself with `chord-remote update`, which is any build but
/// Homebrew's on a machine signed in to an account. `about` is whether the
/// daemon hosts over the relay, and `None` for a desktop, which says
/// nothing of how it was put in place since nothing on another machine
/// updates it. `waiting`, where a newer build is on the disk, is told as
/// [`Waiting::tell`] tells it.
fn answer_line(message: Message, about: Option<bool>, waiting: Option<&Waiting>) -> Option<String> {
    let mut line = serde_json::to_value(message).ok()?;
    if let Some((how, hosting)) = installed().zip(about) {
        let how = if hosting && how == "script" {
            "relay"
        } else {
            how
        };
        line["about"] = json!({ "installed": how });
    }
    if let Some(waiting) = waiting.filter(|_| about.is_some()) {
        if !line["about"].is_object() {
            line["about"] = json!({});
        }
        waiting.tell(&mut line["about"]);
    }
    serde_json::to_string(&line).ok()
}

/// A newer build on the disk than the daemon that runs: its version, and
/// what the daemon runs, which a restart stops, where that is known.
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) version: String,
    /// The integrated sessions and the terminals.
    pub(crate) running: Option<(usize, usize)>,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl Waiting {
    /// Tells `about`, the `about` of an answer to a hello, that this build
    /// waits: `about.waiting` holds its version and `about.running` what
    /// the daemon runs, so the desktop can say an update waits there and
    /// what a restart stops.
    pub(crate) fn tell(&self, about: &mut Value) {
        about["waiting"] = json!(self.version);
        if let Some((integrated, ptys)) = self.running {
            about["running"] = json!({ "integrated": integrated, "ptys": ptys });
        }
    }
}

/// What the build on the disk says its version is, where it says one.
#[cfg(unix)]
pub type DiskVersion = Box<dyn Fn() -> Option<String> + Send + Sync>;

/// How this build was put where it runs from, where its path is known:
/// `brew` for Homebrew's, `script` for anything else, as the install
/// script's, the desktop's or a build from source.
fn installed() -> Option<&'static str> {
    static HOW: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *HOW.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let real = std::fs::canonicalize(&exe).unwrap_or(exe);
        Some(if by_homebrew(&real) { "brew" } else { "script" })
    })
}

/// Whether a build's own path is one Homebrew keeps: in its cellar, or
/// under one of its prefixes.
pub(crate) fn by_homebrew(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "Cellar")
        || path.starts_with("/opt/homebrew")
        || path.starts_with("/home/linuxbrew/.linuxbrew")
}

/// Why the daemon ends.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quit {
    /// `chord-remote stop` asked, or a front replacing it with a newer
    /// build.
    Asked,
    /// Nothing ran and nobody was attached for [`EMPTY_LIMIT`](crate::daemon::EMPTY_LIMIT).
    Empty,
}

/// The core and its hub, served to whoever connects.
pub struct Served {
    pub hub: Arc<Hub>,
    pub core: Arc<Core>,
    instance: String,
    /// Set once a client has joined. The first is sent every event from
    /// the core's start, as stdout was before there was a daemon.
    pub(crate) joined: AtomicBool,
    folder_requests: Mutex<Vec<(String, Weak<()>)>>,
    idle: Mutex<Duration>,
    /// What the idle limit stopped, latest last, for a client that was
    /// away.
    pub(crate) stopped: Mutex<VecDeque<Value>>,
    /// What the host over the relay says of itself, while one runs.
    relay: Mutex<Option<Arc<crate::relay_host::Status>>>,
    /// This machine's id, which its paths name it by, once it has one.
    machine: Mutex<Option<String>>,
    /// Whether this is a daemon, which answers what `chord-remote` asks of
    /// the daemon itself, rather than a desktop.
    daemon: bool,
    #[cfg(unix)]
    pub(crate) gate: Mutex<Gate>,
    #[cfg(unix)]
    pub(crate) quitting: Condvar,
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) log: Option<PathBuf>,
    /// What starts the host over the relay, and the host once it runs.
    #[cfg(unix)]
    hosting: Mutex<Hosting>,
    /// Whether a service keeps this daemon running: it then never ends for
    /// being empty, and a restart asked for over the relay ends it so that
    /// the service starts the build on the disk.
    #[cfg(unix)]
    service: AtomicBool,
    /// What the build on the disk says its version is, which a hello's
    /// answer compares with this build's.
    #[cfg(unix)]
    disk: Mutex<Option<Arc<DiskVersion>>>,
}

/// What starts the host over the relay, where this daemon may host, and
/// the host while it runs.
#[cfg(unix)]
#[derive(Default)]
struct Hosting {
    start: Option<Arc<crate::daemon::StartHost>>,
    running: Option<crate::relay_host::Handle>,
}

/// Whether the daemon is to end, and the connections it has taken: it
/// ends for being empty only with none, and takes none once it is to end.
#[cfg(unix)]
#[derive(Default)]
pub(crate) struct Gate {
    pub(crate) quit: Option<Quit>,
    pub(crate) connections: usize,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HelloParams {
    #[serde(default)]
    resume: Option<Resume>,
    /// The idle limit the client asks for, in seconds.
    #[serde(default)]
    idle_limit: Option<u64>,
    /// Whether the client carries out only the conductor's, browser's and
    /// settings calls that name it conductor. One that does not say so is
    /// never named, and is not told of a call that names another.
    #[serde(default)]
    conducts: bool,
}

#[derive(Deserialize)]
struct Resume {
    #[serde(default)]
    pieces: std::collections::HashMap<String, u64>,
    instance: String,
    seq: u64,
}

pub(crate) const REQUESTS_PER_PLACE: usize = 4;
const MAX_FOLDER_REQUESTS: usize = 128;

thread_local! {
    // Each request has its own thread. The slot expires on return or as
    // soon as a saved job takes responsibility for the launch.
    static FOLDER_REQUEST: std::cell::Cell<Option<Arc<()>>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn folder_job_saved() {
    FOLDER_REQUEST.take();
}

impl Served {
    /// Serves `core`, whose sink is `hub`, as a daemon with the idle limit
    /// given, writing its log to `log`.
    pub fn new(core: Arc<Core>, hub: Arc<Hub>, idle: Duration, log: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self::made(core, hub, idle, log, true))
    }

    /// Serves a desktop's `core`, whose sink feeds `hub` as well as the
    /// window, to the machines that open it through the relay.
    pub fn desktop(core: Arc<Core>, hub: Arc<Hub>) -> Arc<Self> {
        Arc::new(Self::made(core, hub, Duration::ZERO, None, false))
    }

    fn made(
        core: Arc<Core>,
        hub: Arc<Hub>,
        idle: Duration,
        log: Option<PathBuf>,
        daemon: bool,
    ) -> Self {
        let instance = uuid::Uuid::new_v4().simple().to_string();
        core.serves_as(&instance);
        core.serve_phone_projects();
        Served {
            hub,
            core,
            instance,
            joined: AtomicBool::new(false),
            folder_requests: Default::default(),
            idle: Mutex::new(idle),
            stopped: Mutex::new(VecDeque::new()),
            relay: Mutex::new(None),
            machine: Mutex::new(None),
            daemon,
            #[cfg(unix)]
            gate: Mutex::new(Gate::default()),
            #[cfg(unix)]
            quitting: Condvar::new(),
            log,
            #[cfg(unix)]
            hosting: Mutex::new(Hosting::default()),
            #[cfg(unix)]
            service: AtomicBool::new(false),
            #[cfg(unix)]
            disk: Mutex::new(None),
        }
    }

    /// The id of this run of the daemon: another start has another.
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// Hands the hello this machine's id, and the host's status, which
    /// says the account a hello names and what `relay_status` answers.
    pub fn host_over_relay(&self, machine: &str, status: Arc<crate::relay_host::Status>) {
        *self.machine.lock().expect("machine lock") = Some(machine.to_string());
        *self.relay.lock().expect("relay lock") = Some(status);
    }

    fn relay_status(&self) -> Option<Arc<crate::relay_host::Status>> {
        self.relay.lock().expect("relay lock").clone()
    }

    /// The idle limit, the longest any client asked for.
    pub fn idle_limit(&self) -> Duration {
        *self.idle.lock().expect("idle lock")
    }

    /// Where a client that asked for no replay starts.
    fn fresh_start(&self) -> Option<u64> {
        if self.joined.swap(true, std::sync::atomic::Ordering::SeqCst) {
            None
        } else {
            Some(0)
        }
    }

    /// Serves one client: reads its requests from `reader` until it ends,
    /// and sends its answers and subscribed events to `writer`. Hands back the
    /// client, still joined, or None where it said nothing.
    pub fn client(
        self: &Arc<Self>,
        reader: impl BufRead,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
    ) -> Option<ClientId> {
        self.client_of(reader, writer, closer, None)
    }

    /// Serves one client as [`Served::client`] does, whose connection was
    /// accepted for the account's device `device`.
    pub(crate) fn client_of(
        self: &Arc<Self>,
        reader: impl BufRead,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
        device: Option<crate::caller::RelayDevice>,
    ) -> Option<ClientId> {
        let mut requests = reader.lines().map_while(Result::ok).filter_map(|line| {
            if line.trim().is_empty() {
                return None;
            }
            match serde_json::from_str::<Request>(&line) {
                Ok(request) => Some(request),
                Err(error) => {
                    eprintln!("not a request: {error}");
                    None
                }
            }
        });
        let first = requests.next()?;
        #[cfg(unix)]
        if self.daemon
            && crate::daemon::own_request(&first.method)
            && crate::caller::may_call(device, &first.method)
        {
            // `chord-remote` asking about the daemon: not a client of the
            // hub, so it neither takes the first client's replay nor counts
            // as attached.
            let mut writer = writer;
            let (answer, quit) = self.own(&first.method);
            if let Ok(line) = serde_json::to_string(&Message::ok(first.id, answer)) {
                let _ = writeln!(writer, "{line}").and_then(|()| writer.flush());
            }
            if quit {
                self.end(Quit::Asked);
            }
            return None;
        }
        let media = [Arc::new(Mutex::new(())), Arc::new(Mutex::new(()))];
        let watch = first.method == "hello" && first.params["watchHeld"] == true;
        let compact = first.method == "hello" && first.params["phoneList"] == true;
        let phone_list =
            watch || compact || device.is_some_and(crate::caller::RelayDevice::is_phone);
        let screens = first.method == "hello"
            && device.is_some()
            && !watch
            && crate::protocol::can(&first.params, chord_link::protocol::ON_SCREEN);
        let client = if first.method == "hello" {
            match self.greet(first, phone_list, screens, writer, closer) {
                Ok(client) => client,
                Err(refused) => {
                    // Refused: the answer says why, and nothing more is
                    // taken from it.
                    self.hub.flush(refused, Duration::from_secs(5));
                    return Some(refused);
                }
            }
        } else {
            let (client, _) = self.hub.join(
                writer,
                closer,
                self.fresh_start(),
                Hello {
                    phone_list,
                    ..Default::default()
                },
                |_| None,
            );
            self.run(client, device, first, &media);
            client
        };
        for mut request in requests {
            if watch {
                match request.method.as_str() {
                    "ping" => {}
                    "sessions_held" => request.params = json!({"watchHeld":true}),
                    _ => break,
                }
            } else if compact && request.method == "sessions_held" {
                request.params = json!({"phoneList":true});
            }
            // The reader orders complete reports. Workers may finish out of order.
            if screens && request.method == "ping" && request.params.get("onScreen").is_some() {
                self.hub.on_screen(
                    client,
                    serde_json::from_value(request.params["onScreen"].take()).ok(),
                );
            }
            self.run(client, device, request, &media);
        }
        Some(client)
    }

    /// Joins a client with its hello: resumed from where it was, where this
    /// daemon still can, and told what runs where not. A client whose hello
    /// is refused is joined only to be told why, and handed back as Err.
    ///
    /// The answer's `seq` is the number the events after the answer follow
    /// on from: where it resumed, or the first client's replay from the
    /// start, what it gave; otherwise the latest event.
    fn greet(
        self: &Arc<Self>,
        hello: Request,
        phone_list: bool,
        screens: bool,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
    ) -> Result<ClientId, ClientId> {
        let params: HelloParams = serde_json::from_value(hello.params.clone()).unwrap_or_default();
        let watch = hello.params["watchHeld"] == true;
        if let Some(seconds) = params.idle_limit.filter(|_| !watch) {
            let mut idle = self.idle.lock().expect("idle lock");
            *idle = (*idle).max(Duration::from_secs(seconds));
        }
        let no_output = |_: &str| -> Output { Box::new(|_: &[u8]| true) };
        let who = By::from_hello(&hello.params);
        let result = dispatch(&self.core, "hello", hello.params, no_output);
        let mut answer = match result {
            Ok(answer) => answer,
            Err(error) => {
                let waiting = self.waiting();
                let line = answer_line(
                    Message::err(hello.id, error),
                    self.daemon.then_some(false),
                    waiting.as_ref(),
                );
                return Err(self
                    .hub
                    .join(
                        writer,
                        closer,
                        None,
                        Hello {
                            watch,
                            ..Default::default()
                        },
                        |_| line,
                    )
                    .0);
            }
        };
        if !self.daemon {
            if let Some(can) = answer["can"].as_array_mut() {
                can.push(Value::String("sessionTransfer".into()));
                can.push(Value::String("sessionHold".into()));
                can.push(Value::String("sessionTakeIn".into()));
            }
        }
        if screens {
            answer["can"]
                .as_array_mut()
                .unwrap()
                .push(json!(chord_link::protocol::ON_SCREEN));
        }
        let protocol = agreed("hello", &Ok(answer.clone())).unwrap_or(0);
        let wanted = params
            .resume
            .filter(|resume| resume.instance == self.instance);
        let pieces = wanted
            .as_ref()
            .filter(|_| screens)
            .map(|r| r.pieces.clone())
            .unwrap_or_default();
        let wanted = wanted.map(|resume| resume.seq);
        let after = if watch {
            wanted
        } else {
            wanted.or_else(|| self.fresh_start())
        };
        // Read before joining: the core is not called under the hub's lock.
        if !phone_list && !watch {
            if let Some(questions) = self
                .core
                .integrated
                .notifications
                .as_ref()
                .and_then(|host| host.questions().ok())
            {
                answer["questions"] = json!(questions);
            }
        }
        let running = if phone_list {
            Vec::new()
        } else {
            self.core.running()
        };
        let integrated: Vec<Value> = running
            .iter()
            .filter(|entry| entry["kind"] == "integrated")
            .cloned()
            .collect();
        let pty_entries: Vec<Value> = running
            .into_iter()
            .filter(|entry| entry["kind"] == "pty")
            .collect();
        let stopped: Vec<Value> = self
            .stopped
            .lock()
            .expect("stopped lock")
            .iter()
            .cloned()
            .collect();
        let id = hello.id;
        let instance = self.instance.clone();
        let account = self.relay_status().and_then(|status| status.account());
        let machine = self.machine.lock().expect("machine lock").clone();
        let about = self.daemon.then_some(account.is_some());
        let waiting = self.waiting();
        let (client, _) = self.hub.join(
            writer,
            closer,
            after,
            Hello {
                protocol,
                who,
                conducts: !watch && params.conducts,
                pieces,
                watch,
                phone_list,
            },
            |joined| {
                let resumed = wanted.is_some() && matches!(joined.replay, Replay::Tail { .. });
                let replayed = matches!(joined.replay, Replay::Tail { .. });
                answer["instance"] = json!(instance);
                answer["seq"] = json!(after.filter(|_| replayed).unwrap_or(joined.latest));
                answer["resumed"] = json!(resumed);
                if !watch {
                    answer["clients"] = json!(joined.clients);
                }
                if let Some(machine) = &machine {
                    answer["machine"] = json!(machine);
                }
                if let Some(account) = &account {
                    answer["account"] = json!(account);
                }
                if !resumed && !phone_list {
                    // Each pty with the offsets its ring holds and what its
                    // start said of it.
                    let ptys: Vec<Value> = joined
                        .ptys
                        .iter()
                        .map(|at| {
                            let mut pty = json!(at);
                            if let Some(entry) = pty_entries.iter().find(|e| e["id"] == at.id) {
                                for field in ["about", "startedBy", "startedAt", "shell"] {
                                    if let Some(value) = entry.get(field) {
                                        pty[field] = value.clone();
                                    }
                                }
                            }
                            pty
                        })
                        .collect();
                    answer["sessions"] = json!({
                        "integrated": integrated,
                        "ptys": ptys,
                        "stopped": stopped,
                        "requestedStops": joined.requested_stops,
                    });
                }
                answer_line(Message::ok(id, answer), about, waiting.as_ref())
            },
        );
        Ok(client)
    }

    /// Runs one request of a client's on a thread of its own, so a slow
    /// `git status` never holds up a keystroke bound for a pty.
    fn run(
        self: &Arc<Self>,
        client: ClientId,
        device: Option<crate::caller::RelayDevice>,
        request: Request,
        media: &[Arc<Mutex<()>>; 2],
    ) {
        if !crate::caller::may_call(device, &request.method) {
            let error = format!("A phone cannot call {}.", request.method);
            self.hub.answer(client, &Message::err(request.id, error));
            return;
        }
        // This connection has one reader. Bound workers before spawning,
        // including those blocked on the disk or the client's answer queue.
        let slot = if matches!(
            request.method.as_str(),
            "phone_browser" | "phone_presentations" | "phone_presented_file"
        ) {
            // Two disk readers. Each can queue one small continuation
            // without admitting more concurrent journals or full file reads.
            let continuation = request.method == "phone_presented_file"
                && request.params["snapshot"].is_string()
                && serde_json::to_writer(&mut [0u8; 4096][..], &request.params).is_ok();
            let lane = media
                .iter()
                .min_by_key(|lane| Arc::strong_count(lane))
                .unwrap();
            // The connection itself owns one reference to each lane.
            let capacity = if continuation { 2 } else { 1 };
            if Arc::strong_count(lane) > capacity {
                self.hub.answer(
                    client,
                    &Message::err(request.id, crate::presentations::BUSY),
                );
                return;
            }
            Some(Arc::clone(lane))
        } else {
            None
        };
        let folder = if request.method == "phone_project"
            && matches!(
                request.params["op"].as_str(),
                Some("folders" | "folder" | "open" | "target" | "make" | "clone" | "choices")
            ) {
            // Count across connections so reconnects cannot strand unlimited workers.
            let place = request.params["path"].as_str().unwrap_or_default();
            let mut slots = self.folder_requests.lock().unwrap();
            slots.retain(|(_, slot)| slot.strong_count() > 0);
            if slots.len() >= MAX_FOLDER_REQUESTS
                || slots.iter().filter(|(path, _)| path == place).count() >= REQUESTS_PER_PLACE
            {
                drop(slots);
                self.hub.answer(
                    client,
                    &Message::ok(request.id, json!({"state":"error","kind":"noAnswer"})),
                );
                return;
            }
            let slot = Arc::new(());
            slots.push((place.to_owned(), Arc::downgrade(&slot)));
            Some(slot)
        } else {
            None
        };
        let served = Arc::clone(self);
        std::thread::spawn(move || {
            // Only reads on the path into a conversation. Commands that
            // launch agents and shells keep their usual scheduling.
            if device.is_some()
                && matches!(
                    request.method.as_str(),
                    "ping" | "sessions_held" | "integrated_history"
                )
            {
                crate::relay::scheduling::interactive();
            }
            // The lane guards no data, so one failed read leaves it usable.
            let _slot = slot
                .as_ref()
                .map(|lane| lane.lock().unwrap_or_else(|failed| failed.into_inner()));
            FOLDER_REQUEST.set(folder);
            #[cfg(unix)]
            if served.daemon && crate::daemon::own_request(&request.method) {
                let (answer, quit) = served.own(&request.method);
                served.hub.answer(client, &Message::ok(request.id, answer));
                if quit {
                    served.hub.flush(client, Duration::from_secs(5));
                    served.end(Quit::Asked);
                }
                return;
            }
            // The connection's own, not looked up: the client may have left
            // by now, and its request is still that device's.
            crate::caller::from_device(device, || {
                served.hub.serve(&served.core, client, request);
            });
        });
    }
}

#[cfg(not(unix))]
impl Served {
    /// No build waits on the disk where no daemon runs.
    pub(crate) fn waiting(&self) -> Option<Waiting> {
        None
    }
}

#[cfg(unix)]
impl Served {
    /// Keeps what starts the host over the relay, for
    /// [`host`](Self::host).
    pub fn may_host(&self, start: crate::daemon::StartHost) {
        self.hosting.lock().expect("hosting lock").start = Some(Arc::new(start));
    }

    /// Starts hosting over the relay where it does not run yet and this
    /// daemon may host; whether it hosts. A start that fails, as while the
    /// machine is signed out, is tried again at the next call.
    pub fn host(self: &Arc<Self>) -> bool {
        let start = {
            let hosting = self.hosting.lock().expect("hosting lock");
            if hosting.running.is_some() {
                return true;
            }
            match &hosting.start {
                Some(start) => Arc::clone(start),
                None => return false,
            }
        };
        // Not under the lock: the start hands the daemon the host's status.
        let Some(started) = start(self) else {
            return false;
        };
        let mut hosting = self.hosting.lock().expect("hosting lock");
        match hosting.running {
            // Another call started one meanwhile.
            Some(_) => {
                drop(hosting);
                started.stop();
            }
            None => hosting.running = Some(started),
        }
        true
    }

    /// Stops hosting over the relay, where it runs.
    pub(crate) fn stop_hosting(&self) {
        let running = self.hosting.lock().expect("hosting lock").running.take();
        if let Some(running) = running {
            running.stop();
        }
    }

    /// Whether a service keeps this daemon running.
    pub fn set_service(&self, service: bool) {
        self.service.store(service, Ordering::SeqCst);
    }

    /// Whether a service keeps this daemon running.
    pub fn service(&self) -> bool {
        self.service.load(Ordering::SeqCst)
    }

    /// Keeps what reads the version of the build on the disk, for the
    /// answer to a hello to say where a newer one waits.
    pub fn know_disk(&self, version: DiskVersion) {
        *self.disk.lock().expect("disk lock") = Some(Arc::new(version));
    }

    /// The newer build waiting on the disk, with what this daemon runs,
    /// where the build there is newer than this one. A build there that is
    /// older, the same, missing or says no version waits for nothing.
    pub(crate) fn waiting(&self) -> Option<Waiting> {
        if !self.daemon {
            return None;
        }
        let disk = self.disk.lock().expect("disk lock").clone()?;
        let version = disk()?;
        if !crate::daemon::newer_waits(env!("CARGO_PKG_VERSION"), &version) {
            return None;
        }
        Some(Waiting {
            version,
            running: Some((
                self.core.integrated_standings().len(),
                self.core.pty_standings().len(),
            )),
        })
    }

    /// Stops every session and ends the daemon, so that its service starts
    /// the build on the disk, as a hello with `restart: true` asks.
    pub fn restart(&self) {
        self.stop_all();
        self.end(Quit::Asked);
    }

    /// Answers a request about the daemon itself, and says whether the
    /// daemon is to end for it.
    fn own(self: &Arc<Self>, method: &str) -> (Value, bool) {
        match method {
            crate::daemon::STOP => {
                self.stop_all();
                (json!({ "stopped": true }), true)
            }
            crate::daemon::RETIRE => {
                let idle = self.core.integrated_standings().is_empty()
                    && self.core.pty_standings().is_empty()
                    && !self.core.sign_in_running()
                    && self.core.clones.retire();
                (json!({ "retired": idle }), idle)
            }
            crate::daemon::HOST => (json!({ "hosting": self.host() }), false),
            crate::daemon::RELAY_STATUS => (
                self.relay_status()
                    .map_or_else(|| json!({ "state": "off" }), |status| status.json()),
                false,
            ),
            _ => (self.status(), false),
        }
    }

    /// What `chord-remote status` prints.
    pub fn status(&self) -> Value {
        json!({
            "pid": std::process::id(),
            "instance": self.instance,
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": [PROTOCOL_OLDEST, PROTOCOL],
            "attached": self.hub.attached(),
            "integrated": self.core.integrated_standings().len(),
            "ptys": self.core.pty_standings().len(),
            "idleLimit": self.idle_limit().as_secs(),
        })
    }

    /// Stops every agent, sign-in and terminal.
    pub fn stop_all(&self) {
        self.core.stop_clones();
        self.core.sign_in_cancel_all();
        self.core.integrated_stop_all();
        self.core.pty_end_all(crate::daemon::HANGUP_GRACE);
        self.core.wait_clones();
    }

    pub(crate) fn end(&self, why: Quit) {
        let mut gate = self.gate.lock().expect("gate lock");
        gate.quit.get_or_insert(why);
        self.quitting.notify_all();
    }

    /// Ends the daemon for being empty, where no connection is open and
    /// nobody is attached; whether it did.
    pub(crate) fn end_if_empty(&self) -> bool {
        let mut gate = self.gate.lock().expect("gate lock");
        if self.service()
            || gate.connections > 0
            || self.hub.attached() > 0
            || !self.core.clones.retire()
        {
            return false;
        }
        gate.quit.get_or_insert(Quit::Empty);
        self.quitting.notify_all();
        true
    }

    /// Takes a connection where the daemon is not ending; whether it did.
    pub(crate) fn admit(&self) -> bool {
        let mut gate = self.gate.lock().expect("gate lock");
        if gate.quit.is_some() {
            return false;
        }
        gate.connections += 1;
        true
    }

    pub(crate) fn release(&self) {
        let mut gate = self.gate.lock().expect("gate lock");
        gate.connections = gate.connections.saturating_sub(1);
    }

    /// Waits until the daemon is to end, and says why.
    pub fn wait_quit(&self) -> Quit {
        let gate = self.gate.lock().expect("gate lock");
        let gate = self
            .quitting
            .wait_while(gate, |gate| gate.quit.is_none())
            .expect("gate lock");
        gate.quit.expect("set")
    }

    /// Waits up to `period` for the daemon to be told to end; whether it
    /// was.
    pub(crate) fn ended_within(&self, period: Duration) -> bool {
        let gate = self.gate.lock().expect("gate lock");
        let (gate, _) = self
            .quitting
            .wait_timeout_while(gate, period, |gate| gate.quit.is_none())
            .expect("gate lock");
        gate.quit.is_some()
    }
}
