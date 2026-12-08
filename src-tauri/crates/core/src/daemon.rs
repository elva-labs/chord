//! The daemon that keeps a machine's sessions running between connections.
//!
//! `chord-remote serve`, which ssh runs, is a front: it finds the daemon's
//! socket, starts the daemon when nothing answers there, and copies bytes
//! between its own stdio and the socket until either side closes. The
//! daemon owns the core and its hub, and each connection to its socket is
//! one client of the hub. A connection going away is one client leaving;
//! the sessions go on.
//!
//! Everything the daemon keeps on disk is in the `run` folder under the
//! app's folder, which is the user's own, `0700` and no symlink: the socket
//! (or, where that path is too long for a socket, a folder of the user's
//! own under the temp folder holds it), the daemon's lock, held for its
//! life, the lock a front holds while it starts one, a record of the running
//! daemon, and its log. Only a process of the same user may connect: the
//! daemon asks the OS for the peer's uid on every connection and closes any
//! other.
//!
//! The first line on a connection is a hello. It may name the instance and
//! the last event a client applied: where that is this daemon and its log
//! still holds what came after, the client is sent what it missed and then
//! what is live, and the answer says it resumed. Otherwise the answer lists
//! what runs, so the client can catch up from the sessions themselves.
//!
//! With nobody attached, an integrated session that is not at work is
//! stopped once the idle limit has passed for it, counted from the later of
//! the moment it was last at work and the moment the last client left, and
//! a terminal at its shell prompt is closed after the same. A session at
//! work and a terminal running a command are never stopped by it. With no
//! session, no terminal and nobody attached for a while, the daemon exits.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;

use crate::events::{Output, Sink};
use crate::hub::{ClientId, Closer, Hub, Replay};
use crate::protocol::{agreed, dispatch, Message, Request, PROTOCOL, PROTOCOL_OLDEST};
use crate::Core;

/// How long an integrated session not at work, or a terminal at its prompt,
/// lasts with nobody attached.
pub const IDLE_LIMIT: Duration = Duration::from_secs(12 * 60 * 60);

/// How long the daemon stays with nothing running and nobody attached.
pub const EMPTY_LIMIT: Duration = Duration::from_secs(10 * 60);

/// Sets the idle limit in seconds in place of [`IDLE_LIMIT`], for a test.
pub const IDLE_VAR: &str = "CHORD_REMOTE_IDLE_SECONDS";

/// Sets the time the daemon stays empty in seconds in place of
/// [`EMPTY_LIMIT`], for a test.
pub const EMPTY_VAR: &str = "CHORD_REMOTE_EMPTY_SECONDS";

/// The event that says the idle limit stopped a session or closed a
/// terminal: `id`, `kind` (`integrated` or `pty`), and `limit` in seconds.
pub const IDLE_STOPPED: &str = "idle_stopped";

/// The longest a socket's path may be here: macOS allows 104 bytes with
/// the closing nul, Linux 108.
const SOCKET_PATH_MOST: usize = 100;

/// The log is moved aside once it passes this, keeping one earlier log.
const LOG_MOST: u64 = 1024 * 1024;

/// How many sessions the idle limit stopped are kept to tell a client that
/// was away.
const STOPPED_KEPT: usize = 64;

/// The requests only the daemon answers, from `chord-remote` itself.
const STOP: &str = "daemon_stop";
const RETIRE: &str = "daemon_retire";
const STATUS: &str = "daemon_status";

/// Where the daemon for a home keeps its socket, locks, record and log.
#[derive(Debug, Clone)]
pub struct Place {
    pub run: PathBuf,
    pub socket: PathBuf,
}

impl Place {
    /// The daemon's place for `home`, its folders made and checked to be
    /// the user's own.
    pub fn of(home: &Path) -> Result<Place, String> {
        let run = crate::home::dir(home).join("run");
        private_folder(&run)?;
        let socket = run.join("daemon.sock");
        let socket = if socket.as_os_str().len() <= SOCKET_PATH_MOST {
            socket
        } else {
            // Named for the home, so that two homes never share a daemon.
            let digest = sha2::Sha256::digest(run.as_os_str().as_encoded_bytes());
            let short: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
            let folder = std::env::temp_dir().join(format!("chord-{}-{short}", own_uid()));
            private_folder(&folder)?;
            folder.join("daemon.sock")
        };
        Ok(Place { run, socket })
    }

    /// Held by the daemon for as long as it runs.
    pub fn lock(&self) -> PathBuf {
        self.run.join("daemon.lock")
    }

    /// Held by a front while it starts a daemon.
    fn start_lock(&self) -> PathBuf {
        self.run.join("start.lock")
    }

    /// The running daemon's [`Record`].
    pub fn record(&self) -> PathBuf {
        self.run.join("daemon.json")
    }

    pub fn log(&self) -> PathBuf {
        self.run.join("daemon.log")
    }
}

/// What the running daemon writes about itself once it listens.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Record {
    pub pid: u32,
    pub instance: String,
    pub version: String,
    pub protocol: [u32; 2],
    pub socket: PathBuf,
}

impl Record {
    pub fn read(place: &Place) -> Option<Record> {
        let text = std::fs::read_to_string(place.record()).ok()?;
        serde_json::from_str(&text).ok()
    }
}

fn own_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// Makes `path` a folder only the user can enter, or checks that it is
/// one: a folder, not a symlink, owned by the user. Its mode is narrowed to
/// `0700` where it is wider.
fn private_folder(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not make {}: {e}", parent.display()))?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("could not make {}: {e}", path.display())),
    }
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    if meta.uid() != own_uid() {
        return Err(format!("{} belongs to another user", path.display()));
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("could not close {} to others: {e}", path.display()))?;
    }
    Ok(())
}

/// An exclusive `flock` on a file, let go when dropped.
pub struct Lock(#[allow(dead_code)] File);

impl Lock {
    fn open(path: &Path) -> io::Result<File> {
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
    }

    /// Takes the lock, waiting while another process holds it.
    pub fn take(path: &Path) -> io::Result<Lock> {
        let file = Self::open(path)?;
        loop {
            // SAFETY: the descriptor is the open file's own.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
                return Ok(Lock(file));
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    /// Takes the lock where nobody holds it; None where somebody does.
    pub fn try_take(path: &Path) -> io::Result<Option<Lock>> {
        let file = Self::open(path)?;
        // SAFETY: the descriptor is the open file's own.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(Some(Lock(file)));
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::WouldBlock {
            Ok(None)
        } else {
            Err(error)
        }
    }
}

/// Waits until no daemon runs for `place`: its lock is let go when it ends.
pub fn wait_gone(place: &Place) -> Result<(), String> {
    Lock::take(&place.lock())
        .map(drop)
        .map_err(|e| format!("could not wait for the daemon: {e}"))
}

/// The uid of the process at the other end of a socket.
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let fd = stream.as_raw_fd();
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `cred` and `len` are valid for the size given.
        let done = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(cred.uid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both out parameters are valid.
        if unsafe { libc::getpeereid(fd, &mut uid, &mut gid) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(uid)
    }
}

/// Whether a peer of uid `peer` may talk to a daemon running as `own`.
fn admits(peer: io::Result<u32>, own: u32) -> bool {
    matches!(peer, Ok(uid) if uid == own)
}

/// Why the daemon ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quit {
    /// `chord-remote stop` asked, or a front replacing it with a newer
    /// build.
    Asked,
    /// Nothing ran and nobody was attached for [`EMPTY_LIMIT`].
    Empty,
}

/// The core and its hub, served to whoever connects.
pub struct Served {
    pub hub: Arc<Hub>,
    pub core: Arc<Core>,
    instance: String,
    /// Set once a client has joined. The first is sent every event from
    /// the core's start, as stdout was before there was a daemon.
    joined: AtomicBool,
    idle: Mutex<Duration>,
    /// What the idle limit stopped, latest last, for a client that was
    /// away.
    stopped: Mutex<VecDeque<Value>>,
    quit: Mutex<Option<Quit>>,
    quitting: Condvar,
    log: Option<PathBuf>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HelloParams {
    #[serde(default)]
    resume: Option<Resume>,
    /// The idle limit the client asks for, in seconds.
    #[serde(default)]
    idle_limit: Option<u64>,
}

#[derive(Deserialize)]
struct Resume {
    instance: String,
    seq: u64,
}

impl Served {
    /// Serves `core`, whose sink is `hub`, with the idle limit given.
    pub fn new(core: Arc<Core>, hub: Arc<Hub>, idle: Duration, log: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Served {
            hub,
            core,
            instance: uuid::Uuid::new_v4().simple().to_string(),
            joined: AtomicBool::new(false),
            idle: Mutex::new(idle),
            stopped: Mutex::new(VecDeque::new()),
            quit: Mutex::new(None),
            quitting: Condvar::new(),
            log,
        })
    }

    /// The id of this run of the daemon: another start has another.
    pub fn instance(&self) -> &str {
        &self.instance
    }

    /// The idle limit, the longest any client asked for.
    pub fn idle_limit(&self) -> Duration {
        *self.idle.lock().expect("idle lock")
    }

    /// Where a client that asked for no replay starts.
    fn fresh_start(&self) -> Option<u64> {
        if self.joined.swap(true, Ordering::SeqCst) {
            None
        } else {
            Some(0)
        }
    }

    /// Serves one client: reads its requests from `reader` until it ends,
    /// and sends its answers and every event to `writer`. Hands back the
    /// client, still joined, or None where it said nothing.
    pub fn client(
        self: &Arc<Self>,
        reader: impl BufRead,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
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
        let client = if first.method == "hello" {
            self.greet(first, writer, closer)
        } else {
            let (client, _) = self.hub.connect(writer, closer, self.fresh_start());
            self.run(client, first);
            client
        };
        for request in requests {
            self.run(client, request);
        }
        Some(client)
    }

    /// Joins a client with its hello: resumed from where it was, where this
    /// daemon still can, and told what runs where not.
    fn greet(
        self: &Arc<Self>,
        hello: Request,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
    ) -> ClientId {
        let params: HelloParams = serde_json::from_value(hello.params.clone()).unwrap_or_default();
        if let Some(seconds) = params.idle_limit {
            let mut idle = self.idle.lock().expect("idle lock");
            *idle = (*idle).max(Duration::from_secs(seconds));
        }
        let no_output = |_: &str| -> Output { Box::new(|_: &[u8]| true) };
        let result = dispatch(&self.core, "hello", hello.params, no_output);
        let mut answer = match result {
            Ok(answer) => answer,
            Err(error) => {
                let line = serde_json::to_string(&Message::err(hello.id, error)).ok();
                return self.hub.join(writer, closer, None, 0, |_| line).0;
            }
        };
        let protocol = agreed("hello", &Ok(answer.clone())).unwrap_or(0);
        let wanted = params
            .resume
            .filter(|resume| resume.instance == self.instance)
            .map(|resume| resume.seq);
        let after = wanted.or_else(|| self.fresh_start());
        // Read before joining: the core is not called under the hub's lock.
        let integrated: Vec<Value> = self
            .core
            .integrated_standings()
            .into_iter()
            .map(|session| json!({ "id": session.id, "sessionId": session.conversation }))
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
        let (client, _) = self.hub.join(writer, closer, after, protocol, |joined| {
            let resumed = wanted.is_some() && matches!(joined.replay, Replay::Tail { .. });
            answer["instance"] = json!(instance);
            answer["seq"] = json!(joined.latest);
            answer["resumed"] = json!(resumed);
            if !resumed {
                answer["sessions"] = json!({
                    "integrated": integrated,
                    "ptys": joined.ptys,
                    "stopped": stopped,
                });
            }
            serde_json::to_string(&Message::ok(id, answer)).ok()
        });
        client
    }

    /// Runs one request of a client's on a thread of its own, so a slow
    /// `git status` never holds up a keystroke bound for a pty.
    fn run(self: &Arc<Self>, client: ClientId, request: Request) {
        let served = Arc::clone(self);
        std::thread::spawn(move || match request.method.as_str() {
            STOP | RETIRE | STATUS => served.own(client, request),
            _ => served.hub.serve(&served.core, client, request),
        });
    }

    /// The requests about the daemon itself.
    fn own(&self, client: ClientId, request: Request) {
        let (answer, quit) = match request.method.as_str() {
            STOP => {
                self.stop_all();
                (json!({ "stopped": true }), true)
            }
            RETIRE => {
                let idle = self.core.integrated_standings().is_empty()
                    && self.core.pty_standings().is_empty();
                (json!({ "retired": idle }), idle)
            }
            _ => (self.status(), false),
        };
        self.hub.answer(client, &Message::ok(request.id, answer));
        if quit {
            self.hub.flush(client, Duration::from_secs(5));
            self.end(Quit::Asked);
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
        self.core.sign_in_cancel_all();
        self.core.integrated_stop_all();
        self.core.pty_kill_all();
    }

    fn end(&self, why: Quit) {
        let mut quit = self.quit.lock().expect("quit lock");
        quit.get_or_insert(why);
        self.quitting.notify_all();
    }

    /// Waits until the daemon is to end, and says why.
    pub fn wait_quit(&self) -> Quit {
        let quit = self.quit.lock().expect("quit lock");
        let quit = self
            .quitting
            .wait_while(quit, |quit| quit.is_none())
            .expect("quit lock");
        quit.expect("set")
    }

    /// Waits up to `period` for the daemon to be told to end; whether it
    /// was.
    fn ended_within(&self, period: Duration) -> bool {
        let quit = self.quit.lock().expect("quit lock");
        let (quit, _) = self
            .quitting
            .wait_timeout_while(quit, period, |quit| quit.is_none())
            .expect("quit lock");
        quit.is_some()
    }

    /// Accepts clients on `listener`, each of the same user, on a thread
    /// of its own.
    pub fn listen(self: &Arc<Self>, listener: UnixListener) {
        let served = Arc::clone(self);
        std::thread::spawn(move || {
            let own = own_uid();
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let peer = peer_uid(&stream);
                let shown = format!("{peer:?}");
                if !admits(peer, own) {
                    eprintln!("refused a connection from uid {shown}");
                    continue;
                }
                let served = Arc::clone(&served);
                std::thread::spawn(move || served.socket_client(stream));
            }
        });
    }

    fn socket_client(self: &Arc<Self>, stream: UnixStream) {
        let (Ok(reading), Ok(writing), Ok(closing)) =
            (stream.try_clone(), stream.try_clone(), stream.try_clone())
        else {
            return;
        };
        let closer: Closer = Box::new(move || {
            let _ = closing.shutdown(std::net::Shutdown::Both);
        });
        if let Some(client) = self.client(BufReader::new(reading), Box::new(writing), Some(closer))
        {
            self.hub.leave(client);
        }
    }

    /// Keeps the idle limit and ends the daemon once it has been empty for
    /// `empty`, on a thread of its own.
    pub fn watch(self: &Arc<Self>, empty: Duration) {
        let served = Arc::clone(self);
        std::thread::spawn(move || served.keep_idle_limit(empty));
    }

    fn keep_idle_limit(&self, empty: Duration) {
        let period = (self.idle_limit().min(empty) / 20)
            .clamp(Duration::from_millis(50), Duration::from_secs(30));
        // Each session and terminal with the last moment it was seen at
        // work, or first seen at all.
        let mut seen: HashMap<String, Instant> = HashMap::new();
        // Those already stopped for it, which are not stopped again while
        // they go.
        let mut stopping: HashSet<String> = HashSet::new();
        let mut last_work = Instant::now();
        while !self.ended_within(period) {
            let now = Instant::now();
            if let Some(log) = &self.log {
                rotate_log(log);
            }
            let integrated = self.core.integrated_standings();
            let ptys = self.core.pty_standings();
            let mut idle: Vec<(&'static str, String)> = Vec::new();
            let here: HashSet<&str> = integrated
                .iter()
                .map(|s| s.id.as_str())
                .chain(ptys.iter().map(|p| p.id.as_str()))
                .collect();
            seen.retain(|id, _| here.contains(id.as_str()));
            stopping.retain(|id| here.contains(id.as_str()));
            for (kind, id, at_work) in integrated
                .iter()
                .map(|s| ("integrated", &s.id, s.at_work))
                .chain(ptys.iter().map(|p| ("pty", &p.id, !p.at_prompt)))
            {
                if at_work {
                    seen.insert(id.clone(), now);
                } else {
                    seen.entry(id.clone()).or_insert(now);
                    idle.push((kind, id.clone()));
                }
            }
            if !here.is_empty() {
                last_work = now;
            }
            let Some(empty_since) = self.hub.empty_since() else {
                continue;
            };
            let limit = self.idle_limit();
            for (kind, id) in idle {
                let from = seen[&id].max(empty_since);
                if now.saturating_duration_since(from) >= limit && stopping.insert(id.clone()) {
                    self.idle_stop(kind, &id, limit);
                }
            }
            if here.is_empty() && now.saturating_duration_since(last_work.max(empty_since)) >= empty
            {
                self.end(Quit::Empty);
            }
        }
    }

    /// Stops a session or closes a terminal for the idle limit, saying so
    /// first.
    fn idle_stop(&self, kind: &str, id: &str, limit: Duration) {
        let told = json!({ "id": id, "kind": kind, "limit": limit.as_secs() });
        {
            let mut stopped = self.stopped.lock().expect("stopped lock");
            stopped.push_back(told.clone());
            while stopped.len() > STOPPED_KEPT {
                stopped.pop_front();
            }
        }
        self.hub.emit(IDLE_STOPPED, told);
        let done = if kind == "pty" {
            self.core.pty_kill(id)
        } else {
            self.core.integrated_stop(id)
        };
        if let Err(error) = done {
            eprintln!("stopping {id} after the idle limit: {error}");
        }
    }
}

/// Moves the log aside once it passes [`LOG_MOST`], and points stderr at a
/// new one.
fn rotate_log(log: &Path) {
    let Ok(meta) = std::fs::metadata(log) else {
        return;
    };
    if meta.len() <= LOG_MOST {
        return;
    }
    let _ = std::fs::rename(log, log.with_extension("log.1"));
    let _ = to_log(log);
}

/// Points stderr at the end of `log`.
fn to_log(log: &Path) -> io::Result<()> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)?;
    redirect(&file, libc::STDERR_FILENO)
}

fn redirect(file: &File, to: libc::c_int) -> io::Result<()> {
    // SAFETY: both descriptors are open; dup2 replaces `to` atomically.
    if unsafe { libc::dup2(file.as_raw_fd(), to) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn seconds_from(var: &str, default: Duration) -> Duration {
    std::env::var(var)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or(default, Duration::from_secs)
}

/// `chord-remote daemon`: runs the daemon for the user's home until it is
/// asked to end or has been empty long enough, and hands back the exit
/// status. A front starts it, and reads `ready` from its stdout once it
/// listens.
pub fn run(registry: crate::adapter::Registry) -> i32 {
    // Its own session, so the ssh login's end does not reach it.
    // SAFETY: setsid has no preconditions; it fails only for a process
    // group leader, which is then left as it is.
    unsafe {
        libc::setsid();
    }
    let Some(home) = crate::api::home_directory() else {
        eprintln!("no home directory");
        return 1;
    };
    let place = match Place::of(&home) {
        Ok(place) => place,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let _lock = match Lock::try_take(&place.lock()) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            eprintln!("a daemon already runs for this home");
            return 1;
        }
        Err(error) => {
            eprintln!("could not take the daemon's lock: {error}");
            return 1;
        }
    };
    let log = place.log();
    rotate_log(&log);
    if let Err(error) = to_log(&log) {
        eprintln!("could not open {}: {error}", log.display());
    }
    if let Ok(nothing) = File::open("/dev/null") {
        let _ = redirect(&nothing, libc::STDIN_FILENO);
    }

    let hub = Hub::new(crate::hub::Limits::default());
    let core = Arc::new(Core::with_registry(hub.clone(), registry));
    if let Err(error) = core.start() {
        eprintln!("session log: {error}");
    }
    let served = Served::new(
        core,
        hub,
        seconds_from(IDLE_VAR, IDLE_LIMIT),
        Some(log.clone()),
    );

    // Written before the socket answers, so a front that reaches the
    // socket reads this daemon's version.
    let record = Record {
        pid: std::process::id(),
        instance: served.instance().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        protocol: [PROTOCOL_OLDEST, PROTOCOL],
        socket: place.socket.clone(),
    };
    if let Err(error) = write_record(&place, &record) {
        eprintln!("could not write {}: {error}", place.record().display());
    }
    // The lock is held, so a socket there is a daemon's that ended.
    let _ = std::fs::remove_file(&place.socket);
    let listener = match UnixListener::bind(&place.socket) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("could not listen on {}: {error}", place.socket.display());
            let _ = std::fs::remove_file(place.record());
            return 1;
        }
    };
    let _ = std::fs::set_permissions(&place.socket, std::fs::Permissions::from_mode(0o600));
    served.listen(listener);
    served.watch(seconds_from(EMPTY_VAR, EMPTY_LIMIT));

    // The front reads this one line; stdout is let go after it, so nothing
    // keeps the front's pipe open.
    println!("ready {}", served.instance());
    let _ = io::stdout().flush();
    if let Ok(nothing) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        let _ = redirect(&nothing, libc::STDOUT_FILENO);
    }

    let why = served.wait_quit();
    eprintln!("ending: {why:?}");
    if Record::read(&place).is_some_and(|kept| kept.instance == record.instance) {
        let _ = std::fs::remove_file(place.record());
        let _ = std::fs::remove_file(&place.socket);
    }
    0
}

fn write_record(place: &Place, record: &Record) -> io::Result<()> {
    let text = serde_json::to_string_pretty(record).map_err(io::Error::other)?;
    let partial = place.run.join("daemon.json.partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(partial, place.record())
}

/// Sends one request on a connection of its own and reads its answer.
fn ask(place: &Place, method: &str) -> Result<Option<Value>, String> {
    let Ok(mut stream) = UnixStream::connect(&place.socket) else {
        return Ok(None);
    };
    writeln!(stream, "{}", json!({ "id": 1, "method": method }))
        .map_err(|e| format!("could not reach the daemon: {e}"))?;
    let mut lines = BufReader::new(stream).lines();
    for line in lines.by_ref() {
        let line = line.map_err(|e| format!("could not hear the daemon: {e}"))?;
        if let Ok(Message::Response {
            id: 1,
            result,
            error,
        }) = serde_json::from_str(&line)
        {
            return match error {
                Some(error) => Err(error),
                None => Ok(Some(result.unwrap_or(Value::Null))),
            };
        }
    }
    Err("the daemon closed the connection without an answer".into())
}

/// `chord-remote stop`: stops the daemon for `home` and every session it
/// runs, and waits until it has gone. False where none ran.
pub fn stop(home: &Path) -> Result<bool, String> {
    let place = Place::of(home)?;
    if ask(&place, STOP)?.is_none() {
        return Ok(false);
    }
    wait_gone(&place)?;
    Ok(true)
}

/// `chord-remote status`: what the running daemon says of itself, or None.
pub fn status(home: &Path) -> Result<Option<Value>, String> {
    ask(&Place::of(home)?, STATUS)
}

/// `chord-remote serve`: reaches the daemon for `home`, starting it with
/// `exe` where none answers, and replacing one of another version where it
/// runs nothing.
pub fn front(exe: &Path, home: &Path) -> Result<UnixStream, String> {
    let place = Place::of(home)?;
    if let Some(stream) = reach(&place)? {
        return Ok(stream);
    }
    let _starting = Lock::take(&place.start_lock())
        .map_err(|e| format!("could not take the start lock: {e}"))?;
    if let Some(stream) = reach(&place)? {
        return Ok(stream);
    }
    start(exe, &place)?;
    UnixStream::connect(&place.socket).map_err(|e| {
        format!(
            "the daemon started but its socket does not answer: {e}; {} may say why",
            place.log().display()
        )
    })
}

/// A connection to the running daemon, where one answers and is this
/// build, or another build at work. One of another build that runs
/// nothing is asked to end, and None is handed back so this one starts.
fn reach(place: &Place) -> Result<Option<UnixStream>, String> {
    let Ok(stream) = UnixStream::connect(&place.socket) else {
        return Ok(None);
    };
    // A daemon that answers has written its record first; one with none
    // readable is taken as it is.
    let same = Record::read(place).is_none_or(|r| r.version == env!("CARGO_PKG_VERSION"));
    if same {
        return Ok(Some(stream));
    }
    match ask(place, RETIRE) {
        Ok(Some(answer)) if answer["retired"] == true => {
            drop(stream);
            wait_gone(place)?;
            Ok(None)
        }
        // At work, or too old to know the request: it stays.
        _ => Ok(Some(stream)),
    }
}

/// Starts the daemon, detached, and waits until it listens. Under systemd,
/// it is started in a scope of the user's own first, which outlives the
/// login where the user lingers.
fn start(exe: &Path, place: &Place) -> Result<(), String> {
    let mut tries = Vec::new();
    if cfg!(target_os = "linux") && std::env::var_os("XDG_RUNTIME_DIR").is_some() {
        let vars: HashMap<String, String> = std::env::vars().collect();
        if let Some(systemd_run) = crate::env::find_on_path(&vars, "systemd-run") {
            let mut command = Command::new(systemd_run);
            command.args(["--user", "--scope", "--quiet", "--collect", "--"]);
            command.arg(exe);
            tries.push(command);
        }
    }
    tries.push(Command::new(exe));
    let mut said = String::new();
    for mut command in tries {
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(place.log())
            .map_err(|e| format!("could not open {}: {e}", place.log().display()))?;
        let child = command
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(error) => {
                said = format!("could not start the daemon: {error}");
                continue;
            }
        };
        let mut line = String::new();
        if let Some(stdout) = child.stdout.take() {
            let _ = BufReader::new(stdout).read_line(&mut line);
        }
        if line.starts_with("ready") {
            return Ok(());
        }
        let _ = child.wait();
        said = format!(
            "the daemon did not start; {} may say why",
            place.log().display()
        );
    }
    Err(said)
}

/// Copies the front's stdin to the daemon and the daemon to its stdout,
/// until the daemon closes the connection or stdout goes.
pub fn pipe(stream: UnixStream) {
    if let Ok(mut up) = stream.try_clone() {
        std::thread::spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut up);
            let _ = up.shutdown(std::net::Shutdown::Write);
        });
    }
    let mut down = stream;
    let mut stdout = io::stdout().lock();
    let _ = io::copy(&mut down, &mut stdout);
    let _ = stdout.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_peer_of_a_socket_of_ones_own_is_ones_own_uid() {
        let (a, _b) = UnixStream::pair().unwrap();
        let uid = peer_uid(&a).unwrap();
        assert_eq!(uid, own_uid());
        assert!(admits(Ok(uid), own_uid()));
    }

    #[test]
    fn a_peer_of_another_uid_or_none_is_refused() {
        let own = own_uid();
        assert!(!admits(Ok(own.wrapping_add(1)), own));
        assert!(!admits(Err(io::ErrorKind::Other.into()), own));
    }

    #[test]
    fn the_run_folder_is_the_user_s_own_and_closed_to_others() {
        let home = Scratch::new("daemon-place");
        let run = crate::home::dir(&home).join("run");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).unwrap();
        let place = Place::of(&home).unwrap();
        let mode = std::fs::metadata(&place.run).unwrap().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(place.socket.as_os_str().len() <= SOCKET_PATH_MOST);
        // Two homes never share a socket, however long their paths.
        let other = Scratch::new("daemon-place");
        assert_ne!(Place::of(&other).unwrap().socket, place.socket);
    }

    #[test]
    fn a_run_folder_that_is_a_symlink_is_refused() {
        let home = Scratch::new("daemon-symlink");
        let elsewhere = Scratch::new("daemon-elsewhere");
        let dir = crate::home::dir(&home);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(&*elsewhere, dir.join("run")).unwrap();
        let error = Place::of(&home).unwrap_err();
        assert!(error.contains("is not a folder"), "{error}");
    }

    #[test]
    fn a_lock_held_is_not_taken_again_until_let_go() {
        let dir = Scratch::new("daemon-lock");
        let path = dir.join("daemon.lock");
        let held = Lock::try_take(&path).unwrap().expect("free");
        assert!(Lock::try_take(&path).unwrap().is_none());
        drop(held);
        assert!(Lock::try_take(&path).unwrap().is_some());
    }

    /// Lines written to a client, parsed, for a test to wait on.
    #[derive(Clone, Default)]
    struct Lines(Arc<(Mutex<Vec<u8>>, Condvar)>);

    impl Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 .0.lock().unwrap().extend_from_slice(bytes);
            self.0 .1.notify_all();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Lines {
        fn until(&self, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
            let parse = |bytes: &[u8]| -> Vec<Value> {
                bytes
                    .split(|b| *b == b'\n')
                    .filter(|line| !line.is_empty())
                    .map(|line| serde_json::from_slice(line).unwrap())
                    .collect()
            };
            let heard = self.0 .0.lock().unwrap();
            let (heard, _) = self
                .0
                 .1
                .wait_timeout_while(heard, Duration::from_secs(120), |h| !done(&parse(h)))
                .unwrap();
            let lines = parse(&heard);
            assert!(done(&lines), "never came; heard {lines:#?}");
            lines
        }
    }

    fn served() -> Arc<Served> {
        crate::scratch::isolate();
        let hub = Hub::new(crate::hub::Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        Served::new(core, hub, IDLE_LIMIT, None)
    }

    fn hello(params: Value) -> String {
        json!({ "id": 1, "method": "hello", "params": params }).to_string() + "\n"
    }

    #[test]
    fn a_hello_naming_this_instance_resumes_and_any_other_is_told_what_runs() {
        let served = served();
        let ours = [PROTOCOL_OLDEST, PROTOCOL];
        let first = Lines::default();
        let a = served
            .client(
                io::Cursor::new(hello(json!({ "protocol": ours }))),
                Box::new(first.clone()),
                None,
            )
            .unwrap();
        let answer = first.until(|lines| !lines.is_empty())[0].clone();
        assert_eq!(answer["result"]["instance"], served.instance());
        assert_eq!(answer["result"]["resumed"], false);
        assert_eq!(answer["result"]["sessions"]["integrated"], json!([]));
        served.hub.emit("tick", json!({ "n": 1 }));
        served.hub.emit("tick", json!({ "n": 2 }));
        served.hub.leave(a);

        // Back from where it was: the answer first, then what it missed.
        let back = Lines::default();
        let resume =
            json!({ "protocol": ours, "resume": { "instance": served.instance(), "seq": 1 } });
        served
            .client(io::Cursor::new(hello(resume)), Box::new(back.clone()), None)
            .unwrap();
        let heard = back.until(|lines| lines.len() == 2);
        assert_eq!(heard[0]["result"]["resumed"], true);
        assert!(heard[0]["result"].get("sessions").is_none());
        assert_eq!(heard[1]["seq"], 2);

        // Another instance's numbers mean nothing here.
        let other = Lines::default();
        let resume = json!({ "protocol": ours, "resume": { "instance": "elsewhere", "seq": 1 } });
        served
            .client(
                io::Cursor::new(hello(resume)),
                Box::new(other.clone()),
                None,
            )
            .unwrap();
        let heard = other.until(|lines| !lines.is_empty());
        assert_eq!(heard[0]["result"]["resumed"], false);
        assert_eq!(heard[0]["result"]["seq"], 2);
        assert!(heard[0]["result"]["sessions"].is_object());
    }

    #[test]
    fn the_idle_limit_is_the_longest_any_client_asked_for() {
        let served = served();
        let ours = [PROTOCOL_OLDEST, PROTOCOL];
        for hours in [20, 1] {
            let params = json!({ "protocol": ours, "idleLimit": hours * 3600 });
            served.client(
                io::Cursor::new(hello(params)),
                Box::new(Lines::default()),
                None,
            );
        }
        assert_eq!(served.idle_limit(), Duration::from_secs(20 * 3600));
    }

    #[test]
    fn a_refused_hello_is_answered_and_agrees_nothing() {
        let served = served();
        let lines = Lines::default();
        let client = served
            .client(
                io::Cursor::new(hello(json!({ "protocol": [u32::MAX, u32::MAX] }))),
                Box::new(lines.clone()),
                None,
            )
            .unwrap();
        let heard = lines.until(|lines| !lines.is_empty());
        assert!(heard[0]["error"]
            .as_str()
            .unwrap()
            .contains("update chord-remote there"));
        assert_eq!(served.hub.protocol(client), 0);
    }
}
