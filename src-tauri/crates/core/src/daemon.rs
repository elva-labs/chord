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
//! A connection reaches the daemon only where its hello asks for it with
//! `daemon: true`; `serve` runs the core in its own process otherwise, and
//! that core and its sessions end with the connection.
//!
//! With nobody attached, an integrated session that is not at work is
//! stopped once the idle limit has passed for it, counted from the later of
//! the moment it was last at work and the moment the last client left, and
//! a terminal at its shell prompt is closed after the same. An agent run in
//! a terminal is at work whenever it writes output or is written to, and is
//! closed by the same rule. A session at work and a shell running a command
//! are never stopped by it. With no session, no terminal and nobody
//! attached for a while, the daemon exits.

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

use crate::caller::By;
use crate::events::{Output, Sink};
use crate::hub::{ClientId, Closer, Hello, Hub, Replay};
use crate::protocol::{agreed, dispatch, Message, Request, PROTOCOL, PROTOCOL_OLDEST};
use crate::Core;

/// How long an integrated session not at work, a terminal at its prompt, or
/// an agent in a terminal with nothing going through it lasts with nobody
/// attached.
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

/// How long a front waits for a daemon it started to say it listens, and
/// for another front starting one.
const START_PATIENCE: Duration = Duration::from_secs(30);

/// How long a daemon starting waits for one that is ending to let go of
/// the daemon's lock.
const END_PATIENCE: Duration = Duration::from_secs(10);

/// How long a terminal hung up on has to go before it is killed outright.
const HANGUP_GRACE: Duration = Duration::from_secs(3);

/// How often a front tries again where the daemon it reached closed the
/// connection before answering, as one that is ending does.
const FRONT_TRIES: usize = 3;

/// The longest a socket's path may be here: macOS allows 104 bytes with
/// the closing nul, Linux 108.
pub(crate) const SOCKET_PATH_MOST: usize = 100;

/// The log is moved aside once it passes this, keeping one earlier log.
const LOG_MOST: u64 = 1024 * 1024;

/// How many sessions the idle limit stopped are kept to tell a client that
/// was away.
const STOPPED_KEPT: usize = 64;

/// The requests only the daemon answers, from `chord-remote` itself.
const STOP: &str = "daemon_stop";
const RETIRE: &str = "daemon_retire";
const STATUS: &str = "daemon_status";
/// Asks the daemon to host over the relay, as a service's daemon waiting
/// for the lock asks the one that holds it.
const HOST: &str = "daemon_host";

/// How often a service's daemon waiting for the daemon's lock asks the
/// daemon that holds it to host over the relay meanwhile.
const HOST_ASK_EVERY: Duration = Duration::from_secs(30);
/// What the daemon says of its connection to the relay, for
/// `chord-remote status`.
pub const RELAY_STATUS: &str = "relay_status";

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
            // Named for the home, so that two homes never share a daemon,
            // and under `/tmp` whatever `TMPDIR` says, so that every login
            // finds the same one.
            let digest = sha2::Sha256::digest(run.as_os_str().as_encoded_bytes());
            let short: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
            let folder = Path::new("/tmp").join(format!("chord-{}-{short}", own_uid()));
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

    /// The link the daemon's `SSH_AUTH_SOCK` names, which each login with
    /// an agent points at its own. It sits beside the socket, whose path is
    /// short enough for one.
    pub fn agent_link(&self) -> PathBuf {
        self.socket.with_file_name("agent.sock")
    }

    /// Adds a line to the log.
    fn note(&self, line: &str) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log())
        {
            let _ = writeln!(log, "[{at}] {line}");
        }
    }
}

/// The answer to a hello as its line, with `about.installed` saying how
/// this build was put where it runs from, so the desktop offers the one
/// command that updates it: `relay` for a build that hosts over the relay
/// and updates itself with `chord-remote update`, which is any build but
/// Homebrew's on a machine signed in to an account.
fn answer_line(message: Message, hosting: bool) -> Option<String> {
    let mut line = serde_json::to_value(message).ok()?;
    if let Some(how) = installed() {
        let how = if hosting && how == "script" {
            "relay"
        } else {
            how
        };
        line["about"] = json!({ "installed": how });
    }
    serde_json::to_string(&line).ok()
}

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
fn by_homebrew(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "Cellar")
        || path.starts_with("/opt/homebrew")
        || path.starts_with("/home/linuxbrew/.linuxbrew")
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

pub(crate) fn own_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

/// Makes `path` a folder only the user can enter, or checks that it is
/// one: a folder, not a symlink, owned by the user. Its mode is narrowed to
/// `0700` where it is wider.
pub(crate) fn private_folder(path: &Path) -> Result<(), String> {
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

    /// Takes the lock, waiting up to `patience` while another process holds
    /// it; None where it is still held then.
    pub fn take_within(path: &Path, patience: Duration) -> io::Result<Option<Lock>> {
        let until = Instant::now() + patience;
        loop {
            if let Some(lock) = Self::try_take(path)? {
                return Ok(Some(lock));
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(20));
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

/// Waits up to `patience` until no daemon runs for `place`.
fn wait_gone_within(place: &Place, patience: Duration) -> Result<(), String> {
    match Lock::take_within(&place.lock(), patience) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(format!(
            "the daemon did not end within {}s; {} may say why",
            patience.as_secs(),
            place.log().display()
        )),
        Err(error) => Err(format!("could not wait for the daemon: {error}")),
    }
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

/// The process id of the process at the other end of a socket, as it was
/// when it connected: `SO_PEERCRED` on Linux, `LOCAL_PEERPID` on macOS.
pub fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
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
        u32::try_from(cred.pid).map_err(|_| io::Error::other("no peer process"))
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        // SAFETY: `pid` and `len` are valid for the size given.
        let done = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&mut pid as *mut libc::pid_t).cast(),
                &mut len,
            )
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        u32::try_from(pid).map_err(|_| io::Error::other("no peer process"))
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios"
    )))]
    {
        let _ = fd;
        Err(io::Error::other(
            "the peer's process is not known on this system",
        ))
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
    gate: Mutex<Gate>,
    quitting: Condvar,
    log: Option<PathBuf>,
    /// What the host over the relay says of itself, while one runs.
    relay: Mutex<Option<Arc<crate::relay_host::Status>>>,
    /// What starts the host over the relay, and the host once it runs.
    hosting: Mutex<Hosting>,
    /// This machine's id, which its paths name it by, once it has one.
    machine: Mutex<Option<String>>,
    /// Whether a service keeps this daemon running: it then never ends for
    /// being empty, and a restart asked for over the relay ends it so that
    /// the service starts the build on the disk.
    service: AtomicBool,
}

/// What starts the host over the relay, where this daemon may host, and
/// the host while it runs.
#[derive(Default)]
struct Hosting {
    start: Option<Arc<StartHost>>,
    running: Option<crate::relay_host::Handle>,
}

/// Whether the daemon is to end, and the connections it has taken: it
/// ends for being empty only with none, and takes none once it is to end.
#[derive(Default)]
struct Gate {
    quit: Option<Quit>,
    connections: usize,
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
            gate: Mutex::new(Gate::default()),
            quitting: Condvar::new(),
            log,
            relay: Mutex::new(None),
            hosting: Mutex::new(Hosting::default()),
            machine: Mutex::new(None),
            service: AtomicBool::new(false),
        })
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

    /// Keeps what starts the host over the relay, for
    /// [`host`](Self::host).
    pub fn may_host(&self, start: StartHost) {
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
    fn stop_hosting(&self) {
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

    /// Stops every session and ends the daemon, so that its service starts
    /// the build on the disk, as a hello with `restart: true` asks.
    pub fn restart(&self) {
        self.stop_all();
        self.end(Quit::Asked);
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
        if matches!(
            first.method.as_str(),
            STOP | RETIRE | STATUS | RELAY_STATUS | HOST
        ) {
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
        let client = if first.method == "hello" {
            match self.greet(first, writer, closer) {
                Ok(client) => client,
                Err(refused) => {
                    // Refused: the answer says why, and nothing more is
                    // taken from it.
                    self.hub.flush(refused, Duration::from_secs(5));
                    return Some(refused);
                }
            }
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
    /// daemon still can, and told what runs where not. A client whose hello
    /// is refused is joined only to be told why, and handed back as Err.
    ///
    /// The answer's `seq` is the number the events after the answer follow
    /// on from: where it resumed, or the first client's replay from the
    /// start, what it gave; otherwise the latest event.
    fn greet(
        self: &Arc<Self>,
        hello: Request,
        writer: Box<dyn Write + Send>,
        closer: Option<Closer>,
    ) -> Result<ClientId, ClientId> {
        let params: HelloParams = serde_json::from_value(hello.params.clone()).unwrap_or_default();
        if let Some(seconds) = params.idle_limit {
            let mut idle = self.idle.lock().expect("idle lock");
            *idle = (*idle).max(Duration::from_secs(seconds));
        }
        let no_output = |_: &str| -> Output { Box::new(|_: &[u8]| true) };
        let who = By::from_hello(&hello.params);
        let result = dispatch(&self.core, "hello", hello.params, no_output);
        let mut answer = match result {
            Ok(answer) => answer,
            Err(error) => {
                let line = answer_line(Message::err(hello.id, error), false);
                return Err(self
                    .hub
                    .join(writer, closer, None, Hello::default(), |_| line)
                    .0);
            }
        };
        let protocol = agreed("hello", &Ok(answer.clone())).unwrap_or(0);
        let wanted = params
            .resume
            .filter(|resume| resume.instance == self.instance)
            .map(|resume| resume.seq);
        let after = wanted.or_else(|| self.fresh_start());
        // Read before joining: the core is not called under the hub's lock.
        let running = self.core.running();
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
        let hosting = account.is_some();
        let (client, _) = self.hub.join(
            writer,
            closer,
            after,
            Hello {
                protocol,
                who,
                conducts: params.conducts,
            },
            |joined| {
                let resumed = wanted.is_some() && matches!(joined.replay, Replay::Tail { .. });
                let replayed = matches!(joined.replay, Replay::Tail { .. });
                answer["instance"] = json!(instance);
                answer["seq"] = json!(after.filter(|_| replayed).unwrap_or(joined.latest));
                answer["resumed"] = json!(resumed);
                answer["clients"] = json!(joined.clients);
                if let Some(machine) = &machine {
                    answer["machine"] = json!(machine);
                }
                if let Some(account) = &account {
                    answer["account"] = json!(account);
                }
                if !resumed {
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
                    });
                }
                answer_line(Message::ok(id, answer), hosting)
            },
        );
        Ok(client)
    }

    /// Runs one request of a client's on a thread of its own, so a slow
    /// `git status` never holds up a keystroke bound for a pty.
    fn run(self: &Arc<Self>, client: ClientId, request: Request) {
        let served = Arc::clone(self);
        std::thread::spawn(move || match request.method.as_str() {
            STOP | RETIRE | STATUS | RELAY_STATUS | HOST => {
                let (answer, quit) = served.own(&request.method);
                served.hub.answer(client, &Message::ok(request.id, answer));
                if quit {
                    served.hub.flush(client, Duration::from_secs(5));
                    served.end(Quit::Asked);
                }
            }
            _ => served.hub.serve(&served.core, client, request),
        });
    }

    /// Answers a request about the daemon itself, and says whether the
    /// daemon is to end for it.
    fn own(self: &Arc<Self>, method: &str) -> (Value, bool) {
        match method {
            STOP => {
                self.stop_all();
                (json!({ "stopped": true }), true)
            }
            RETIRE => {
                let idle = self.core.integrated_standings().is_empty()
                    && self.core.pty_standings().is_empty()
                    && !self.core.sign_in_running();
                (json!({ "retired": idle }), idle)
            }
            HOST => (json!({ "hosting": self.host() }), false),
            RELAY_STATUS => (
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
        self.core.sign_in_cancel_all();
        self.core.integrated_stop_all();
        self.core.pty_end_all(HANGUP_GRACE);
    }

    fn end(&self, why: Quit) {
        let mut gate = self.gate.lock().expect("gate lock");
        gate.quit.get_or_insert(why);
        self.quitting.notify_all();
    }

    /// Ends the daemon for being empty, where no connection is open and
    /// nobody is attached; whether it did.
    fn end_if_empty(&self) -> bool {
        let mut gate = self.gate.lock().expect("gate lock");
        if self.service() || gate.connections > 0 || self.hub.attached() > 0 {
            return false;
        }
        gate.quit.get_or_insert(Quit::Empty);
        self.quitting.notify_all();
        true
    }

    /// Takes a connection where the daemon is not ending; whether it did.
    fn admit(&self) -> bool {
        let mut gate = self.gate.lock().expect("gate lock");
        if gate.quit.is_some() {
            return false;
        }
        gate.connections += 1;
        true
    }

    fn release(&self) {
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
    fn ended_within(&self, period: Duration) -> bool {
        let gate = self.gate.lock().expect("gate lock");
        let (gate, _) = self
            .quitting
            .wait_timeout_while(gate, period, |gate| gate.quit.is_none())
            .expect("gate lock");
        gate.quit.is_some()
    }

    /// Accepts clients on `listener`, each of the same user, on a thread
    /// of its own. One that comes once the daemon is ending is closed
    /// unanswered, and its front tries again.
    pub fn listen(self: &Arc<Self>, listener: UnixListener) {
        let served = Arc::clone(self);
        std::thread::spawn(move || {
            let own = own_uid();
            for stream in listener.incoming() {
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(error) => {
                        // Out of descriptors, say: there is nothing to do
                        // but wait for some to be let go.
                        eprintln!("could not take a connection: {error}");
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                let peer = peer_uid(&stream);
                let shown = format!("{peer:?}");
                if !admits(peer, own) {
                    eprintln!("refused a connection from uid {shown}");
                    continue;
                }
                if !served.admit() {
                    continue;
                }
                let served = Arc::clone(&served);
                std::thread::spawn(move || {
                    served.socket_client(stream);
                    served.release();
                });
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
        let mut watch = Watch::default();
        let mut last_work = Instant::now();
        while !self.ended_within(period) {
            let now = Instant::now();
            if let Some(log) = &self.log {
                rotate_log(log);
            }
            let integrated = self.core.integrated_standings();
            let ptys = self.core.pty_standings();
            let here = !integrated.is_empty() || !ptys.is_empty();
            if here {
                last_work = now;
            }
            let empty_since = self.hub.empty_since();
            let limit = self.idle_limit();
            for (kind, id) in watch.read(now, &integrated, &ptys, empty_since, limit) {
                self.idle_stop(kind, &id, limit);
            }
            let Some(empty_since) = empty_since else {
                continue;
            };
            if !here
                && now.saturating_duration_since(last_work.max(empty_since)) >= empty
                && self.end_if_empty()
            {
                return;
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
        if kind == "pty" {
            // Killed outright where it ignores the hangup, on a thread of
            // its own so the limit's reading goes on meanwhile.
            let core = Arc::clone(&self.core);
            let id = id.to_string();
            std::thread::spawn(move || core.pty_end(&id, HANGUP_GRACE));
        } else if let Err(error) = self.core.integrated_stop(id) {
            eprintln!("stopping {id} after the idle limit: {error}");
        }
    }
}

/// What the idle limit has seen of each session and terminal over its
/// readings.
#[derive(Default)]
struct Watch {
    /// Each session and terminal with the last moment it was seen at work,
    /// or first seen at all.
    seen: HashMap<String, Instant>,
    /// Those already stopped for it, which are not stopped again while
    /// they go.
    stopping: HashSet<String>,
}

impl Watch {
    /// Takes in one reading, made at `now` with nobody attached since
    /// `empty_since`, and hands back each session and terminal past
    /// `limit`, counted from the later of the moment it was last at work
    /// and `empty_since`. An integrated session is at work as it says, and
    /// a shell while it runs a command. Any other pty, an agent run in a
    /// terminal, was last at work when it last wrote output or was written
    /// to.
    fn read(
        &mut self,
        now: Instant,
        integrated: &[crate::integrated::Standing],
        ptys: &[crate::pty::Standing],
        empty_since: Option<Instant>,
        limit: Duration,
    ) -> Vec<(&'static str, String)> {
        let here: HashSet<&str> = integrated
            .iter()
            .map(|s| s.id.as_str())
            .chain(ptys.iter().map(|p| p.id.as_str()))
            .collect();
        self.seen.retain(|id, _| here.contains(id.as_str()));
        self.stopping.retain(|id| here.contains(id.as_str()));
        let mut past = Vec::new();
        for (kind, id, at_work) in integrated
            .iter()
            .map(|s| ("integrated", &s.id, s.at_work.then_some(now)))
            .chain(ptys.iter().map(|p| {
                let at_work = if p.shell {
                    (!p.at_prompt).then_some(now)
                } else {
                    Some(p.active)
                };
                ("pty", &p.id, at_work)
            }))
        {
            let seen = self.seen.entry(id.clone()).or_insert(now);
            if let Some(at) = at_work {
                *seen = (*seen).max(at);
            }
            let Some(empty_since) = empty_since else {
                continue;
            };
            if now.saturating_duration_since((*seen).max(empty_since)) >= limit
                && self.stopping.insert(id.clone())
            {
                past.push((kind, id.clone()));
            }
        }
        past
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
    run_with(registry, false, None)
}

/// What starts a host over the relay beside the daemon, once it serves,
/// and hands back what stops it.
pub type StartHost = Box<dyn Fn(&Arc<Served>) -> Option<crate::relay_host::Handle> + Send + Sync>;

/// `chord-remote daemon`, and `daemon --service` with `service`: run by
/// the service that keeps it running, it waits for a daemon that holds the
/// lock to end rather than ending itself, asking it meanwhile to host over
/// the relay, and never ends for being empty. `host`, where given, is what
/// starts hosting over the relay: a service's daemon starts it once it
/// serves, any other when asked. It is stopped before the daemon ends.
pub fn run_with(registry: crate::adapter::Registry, service: bool, host: Option<StartHost>) -> i32 {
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
    // A daemon that is ending lets go of it in a moment; one that runs
    // holds it for good.
    let taken = if service {
        take_hosting_meanwhile(&place).map(Some)
    } else {
        Lock::take_within(&place.lock(), END_PATIENCE)
    };
    let _lock = match taken {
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
    hub.know_core(&core);
    if let Err(error) = core.start() {
        eprintln!("session log: {error}");
    }
    let served = Served::new(
        core,
        hub,
        seconds_from(IDLE_VAR, IDLE_LIMIT),
        Some(log.clone()),
    );
    served.set_service(service);
    if let Some(host) = host {
        served.may_host(host);
    }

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
    eprintln!(
        "listening: pid {}, version {}, instance {}, on {}",
        record.pid,
        record.version,
        record.instance,
        place.socket.display()
    );

    // The front reads this one line; stdout is let go after it, so nothing
    // keeps the front's pipe open. A front gone already is no matter.
    let _ =
        writeln!(io::stdout(), "ready {}", served.instance()).and_then(|()| io::stdout().flush());
    if let Ok(nothing) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        let _ = redirect(&nothing, libc::STDOUT_FILENO);
    }

    if service {
        served.host();
    }

    let why = served.wait_quit();
    eprintln!("ending: {why:?}");
    served.stop_hosting();
    // The socket goes first, so that a front from now on starts the next
    // daemon, which waits for this one's lock.
    if Record::read(&place).is_some_and(|kept| kept.instance == record.instance) {
        let _ = std::fs::remove_file(&place.socket);
        let _ = std::fs::remove_file(place.record());
    }
    0
}

/// Takes the daemon's lock, waiting while another daemon holds it, and
/// asks that daemon every [`HOST_ASK_EVERY`] to host over the relay
/// meanwhile, so the machine stays open to the account's devices while a
/// daemon an ssh login started runs. One older than this build may not
/// know the request, and is not asked.
fn take_hosting_meanwhile(place: &Place) -> io::Result<Lock> {
    loop {
        if let Some(lock) = Lock::try_take(&place.lock())? {
            return Ok(lock);
        }
        if !kept_older(place) {
            if let Err(error) = ask(place, HOST) {
                eprintln!("asking the running daemon to host over the relay: {error}");
            }
        }
        if let Some(lock) = Lock::take_within(&place.lock(), HOST_ASK_EVERY)? {
            return Ok(lock);
        }
    }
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
    wait_gone_within(&place, START_PATIENCE)?;
    Ok(true)
}

/// `chord-remote status`: what the running daemon says of itself, or None.
pub fn status(home: &Path) -> Result<Option<Value>, String> {
    ask(&Place::of(home)?, STATUS)
}

/// `chord-remote status`: what the running daemon says of its hosting over
/// the relay, or None where no daemon runs.
pub fn relay_status(home: &Path) -> Result<Option<Value>, String> {
    ask(&Place::of(home)?, RELAY_STATUS)
}

/// Whether the first line of a connection is a hello that asks for the
/// daemon.
pub fn asks_for_daemon(first: &str) -> bool {
    serde_json::from_str::<Request>(first)
        .is_ok_and(|request| request.method == "hello" && request.params["daemon"] == true)
}

/// `chord-remote serve` with a hello that asks for the daemon: reaches the
/// daemon for `home`, starting it with `exe` where none answers and
/// replacing an older one where it runs nothing, and sends it `hello`.
/// Hands back the connection and the first of what the daemon said, its
/// answer to the hello whole.
///
/// Where the daemon it reaches is older than this build, which is the one
/// on the disk, the answer is given an `about.waiting` with this build's
/// version and an `about.running` with what that daemon runs, so the
/// desktop can say an update waits there and what a restart stops. A
/// hello with `restart: true` stops such an older daemon and every session
/// it runs first, as `chord-remote stop` does, and the hello goes to this
/// build's daemon in its place. A daemon of this build or a newer one is
/// never stopped for it.
///
/// `service` starts the daemon through the service that keeps it running,
/// where one is installed, and says whether it did; a daemon is started
/// directly where it did not, or where the daemon it started does not
/// listen in time.
pub fn front(
    exe: &Path,
    home: &Path,
    hello: &str,
    service: &StartService<'_>,
) -> Result<(UnixStream, Vec<u8>), String> {
    let place = Place::of(home)?;
    link_agent(&place);
    let request = serde_json::from_str::<Request>(hello).ok();
    if request
        .as_ref()
        .is_some_and(|request| request.params["restart"] == true)
        && kept_older(&place)
    {
        place.note("a hello asked for a restart: stopping the older daemon");
        if ask(&place, STOP)?.is_some() {
            wait_gone_within(&place, START_PATIENCE)?;
        }
    }
    let id = request.map(|request| request.id);
    for _ in 0..FRONT_TRIES {
        let mut stream = connect(exe, &place, service)?;
        if writeln!(stream, "{}", hello.trim_end()).is_err() {
            continue;
        }
        match first_line(&mut stream) {
            Ok(heard) if !heard.is_empty() => return Ok((stream, told_waiting(&place, id, heard))),
            // Closed unanswered: the daemon is ending.
            _ => place.note("the daemon closed a connection unanswered; trying again"),
        }
    }
    Err(format!(
        "the daemon closed the connection unanswered {FRONT_TRIES} times; {} may say why",
        place.log().display()
    ))
}

/// What a connection says until its first line ends, that line whole and
/// whatever came with it; less only where the connection ends first.
fn first_line(stream: &mut UnixStream) -> io::Result<Vec<u8>> {
    let mut heard = Vec::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = match io::Read::read(stream, &mut buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if read == 0 {
            return Ok(heard);
        }
        heard.extend_from_slice(&buffer[..read]);
        if buffer[..read].contains(&b'\n') {
            return Ok(heard);
        }
    }
}

/// Whether the running daemon is older than this build: one this build
/// did not replace, since it runs something or knows no retiring.
fn kept_older(place: &Place) -> bool {
    Record::read(place).is_some_and(|record| older(&record.version, env!("CARGO_PKG_VERSION")))
}

/// `heard` with the answer to the hello `id` told that this build waits,
/// where the daemon is older than it. Anything else is handed back as it
/// came.
fn told_waiting(place: &Place, id: Option<u64>, heard: Vec<u8>) -> Vec<u8> {
    if !kept_older(place) {
        return heard;
    }
    let Some(end) = heard.iter().position(|&byte| byte == b'\n') else {
        return heard;
    };
    let Ok(mut answer) = serde_json::from_slice::<Value>(&heard[..end]) else {
        return heard;
    };
    if id.is_none() || answer["id"].as_u64() != id {
        return heard;
    }
    let mut about = match answer.get("about") {
        Some(Value::Object(about)) => Value::Object(about.clone()),
        _ => json!({}),
    };
    about["waiting"] = json!(env!("CARGO_PKG_VERSION"));
    if let Ok(Some(status)) = ask(place, STATUS) {
        about["running"] = json!({
            "integrated": status["integrated"].as_u64().unwrap_or(0),
            "ptys": status["ptys"].as_u64().unwrap_or(0),
        });
    }
    answer["about"] = about;
    let Ok(mut told) = serde_json::to_vec(&answer) else {
        return heard;
    };
    told.extend_from_slice(&heard[end..]);
    told
}

/// Starts the daemon through its service, where one is installed; whether
/// it did.
pub type StartService<'a> = dyn Fn() -> Result<bool, String> + 'a;

/// A connection to the running daemon, started where none answers.
fn connect(exe: &Path, place: &Place, service: &StartService<'_>) -> Result<UnixStream, String> {
    if let Some(stream) = reach(place)? {
        return Ok(stream);
    }
    let _starting = match Lock::take_within(&place.start_lock(), START_PATIENCE * 2) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            return Err(format!(
                "another login has been starting the daemon for {}s; {} may say why",
                (START_PATIENCE * 2).as_secs(),
                place.log().display()
            ))
        }
        Err(error) => return Err(format!("could not take the start lock: {error}")),
    };
    if let Some(stream) = reach(place)? {
        return Ok(stream);
    }
    if !started_by_service(place, service) {
        start(exe, place)?;
    }
    UnixStream::connect(&place.socket).map_err(|e| {
        format!(
            "the daemon started but its socket does not answer: {e}; {} may say why",
            place.log().display()
        )
    })
}

/// Points the daemon's agent link at this login's `SSH_AUTH_SOCK`, where
/// it has one, so that what the daemon starts from now on reaches the
/// agent of the latest login rather than that of one gone.
fn link_agent(place: &Place) {
    let Some(agent) = std::env::var_os("SSH_AUTH_SOCK") else {
        return;
    };
    let link = place.agent_link();
    if Path::new(&agent) == link {
        return;
    }
    let partial = link.with_file_name(format!("agent.sock.{}", std::process::id()));
    let _ = std::fs::remove_file(&partial);
    if std::os::unix::fs::symlink(&agent, &partial).is_ok() {
        let _ = std::fs::rename(&partial, &link);
    }
}

/// A connection to the running daemon, where one answers and is this
/// build, a newer one, or an older one at work. An older one that runs
/// nothing is asked to end, and None is handed back so this one starts.
fn reach(place: &Place) -> Result<Option<UnixStream>, String> {
    let Ok(stream) = UnixStream::connect(&place.socket) else {
        return Ok(None);
    };
    // A daemon that answers has written its record first; one with none
    // readable is taken as it is.
    let older = Record::read(place).is_some_and(|r| older(&r.version, env!("CARGO_PKG_VERSION")));
    if !older {
        return Ok(Some(stream));
    }
    match ask(place, RETIRE) {
        Ok(Some(answer)) if answer["retired"] == true => {
            drop(stream);
            wait_gone_within(place, END_PATIENCE)?;
            Ok(None)
        }
        // At work, or too old to know the request: it stays.
        _ => Ok(Some(stream)),
    }
}

/// Whether version `theirs` comes before `ours`, by semantic versioning's
/// order. One that does not read as a version is not taken as older.
fn older(theirs: &str, ours: &str) -> bool {
    match (version_key(theirs), version_key(ours)) {
        (Some(theirs), Some(ours)) => theirs < ours,
        _ => false,
    }
}

/// A part of a pre-release, ordered as semantic versioning orders them:
/// numbers before words, numbers by value.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Number(u64),
    Word(String),
}

/// The release numbers, then whether it is a release, which comes after
/// any pre-release of it, then the pre-release's parts.
type VersionKey = ([u64; 3], bool, Vec<Part>);

fn version_key(version: &str) -> Option<VersionKey> {
    let version = version.split('+').next()?;
    let (release, pre) = match version.split_once('-') {
        Some((release, pre)) => (release, Some(pre)),
        None => (version, None),
    };
    let mut numbers = release.split('.').map(|n| n.parse::<u64>().ok());
    let key = [numbers.next()??, numbers.next()??, numbers.next()??];
    if numbers.next().is_some() {
        return None;
    }
    let parts = pre
        .map(|pre| {
            pre.split('.')
                .map(|part| match part.parse::<u64>() {
                    Ok(n) => Part::Number(n),
                    Err(_) => Part::Word(part.to_string()),
                })
                .collect()
        })
        .unwrap_or_default();
    Some((key, pre.is_none(), parts))
}

/// Starts the daemon through its service and waits up to
/// [`START_PATIENCE`] until it listens; whether it does. A daemon the
/// service runs hosts over the relay, which one started directly does only
/// when the service's daemon asks it to.
fn started_by_service(place: &Place, service: &StartService<'_>) -> bool {
    match service() {
        Ok(true) => {}
        Ok(false) => return false,
        Err(error) => {
            place.note(&format!(
                "could not start the daemon through its service: {error}"
            ));
            return false;
        }
    }
    place.note("starting the daemon through its service");
    let until = Instant::now() + START_PATIENCE;
    while Instant::now() < until {
        if UnixStream::connect(&place.socket).is_ok() {
            place.note("the daemon started through its service");
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    place.note(&format!(
        "the daemon the service started did not listen within {}s",
        START_PATIENCE.as_secs()
    ));
    false
}

/// Starts the daemon, detached, and waits up to [`START_PATIENCE`] until it
/// listens. Under systemd, it is started in a scope of the user's own
/// first, which outlives the login where the user lingers. Each attempt
/// and how it went is noted in the daemon's log.
fn start(exe: &Path, place: &Place) -> Result<(), String> {
    let mut tries: Vec<(&str, Command)> = Vec::new();
    if cfg!(target_os = "linux") && std::env::var_os("XDG_RUNTIME_DIR").is_some() {
        let vars: HashMap<String, String> = std::env::vars().collect();
        if let Some(systemd_run) = crate::env::find_on_path(&vars, "systemd-run") {
            let mut command = Command::new(systemd_run);
            command.args(["--user", "--scope", "--quiet", "--collect", "--"]);
            command.arg(exe);
            tries.push(("through systemd-run", command));
        }
    }
    tries.push(("directly", Command::new(exe)));
    let mut said = String::new();
    for (how, mut command) in tries {
        place.note(&format!("starting the daemon {how}: {}", exe.display()));
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(place.log())
            .map_err(|e| format!("could not open {}: {e}", place.log().display()))?;
        command
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(log);
        // The login's own: a later login's would be different, and these
        // would be wrong for everything the daemon starts after this one
        // has gone. The agent is reached through the link a login points.
        for var in ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"] {
            command.env_remove(var);
        }
        if std::env::var_os("SSH_AUTH_SOCK").is_some() {
            command.env("SSH_AUTH_SOCK", place.agent_link());
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                said = format!("could not start the daemon: {error}");
                place.note(&said);
                continue;
            }
        };
        let (tell, heard) = std::sync::mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                let mut line = String::new();
                let _ = BufReader::new(stdout).read_line(&mut line);
                let _ = tell.send(line);
            });
        }
        match heard.recv_timeout(START_PATIENCE) {
            Ok(line) if line.starts_with("ready") => {
                place.note(&format!("the daemon started {how}"));
                return Ok(());
            }
            Ok(_) => {
                let status = child.wait();
                place.note(&format!(
                    "the daemon started {how} ended unready: {status:?}"
                ));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                place.note(&format!(
                    "the daemon started {how} was not ready within {}s, and was stopped",
                    START_PATIENCE.as_secs()
                ));
            }
        }
        said = format!(
            "the daemon did not start; {} may say why",
            place.log().display()
        );
    }
    Err(said)
}

/// Copies the front's stdin to the daemon and the daemon to its stdout,
/// `heard` first, until the daemon closes the connection or stdout goes.
pub fn pipe(stream: UnixStream, heard: &[u8]) {
    if let Ok(mut up) = stream.try_clone() {
        std::thread::spawn(move || {
            let _ = relay(&mut io::stdin().lock(), &mut up);
            let _ = up.shutdown(std::net::Shutdown::Write);
        });
    }
    let mut down = stream;
    let mut stdout = io::stdout().lock();
    if stdout
        .write_all(heard)
        .and_then(|()| stdout.flush())
        .is_ok()
    {
        let _ = relay(&mut down, &mut stdout);
    }
}

/// Copies `from` to `to` until `from` ends, writing each read on at once.
/// Not `io::copy`: on Linux that splices between the pipe and the socket,
/// and lines spliced so do not reach the other end while the connection
/// stays open.
fn relay(from: &mut impl io::Read, to: &mut impl Write) -> io::Result<()> {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        to.write_all(&buffer[..read])?;
        to.flush()?;
    }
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
        // A process another test forks holds the lock's file with it until
        // it execs, so the lock comes free within a moment, not at once.
        assert!(Lock::take_within(&path, Duration::from_secs(5))
            .unwrap()
            .is_some());
    }

    #[test]
    fn versions_are_ordered_as_semantic_versioning_orders_them() {
        assert!(older("0.9.9", "1.0.0"));
        assert!(older("1.0.0-beta.9", "1.0.0-beta.20"));
        assert!(older("1.0.0-beta.20", "1.0.0"));
        assert!(older("1.0.0-alpha", "1.0.0-beta"));
        assert!(!older("1.0.0", "1.0.0"));
        assert!(!older("1.0.1", "1.0.0"));
        assert!(!older("1.0.0", "1.0.0-beta.20"));
        assert!(!older("not a version", "1.0.0"));
    }

    #[test]
    fn a_build_homebrew_keeps_is_known_by_its_path() {
        assert!(by_homebrew(Path::new(
            "/opt/homebrew/Cellar/chord-remote/0.9.4/bin/chord-remote"
        )));
        assert!(by_homebrew(Path::new(
            "/usr/local/Cellar/chord-remote/0.9.4/bin/chord-remote"
        )));
        assert!(by_homebrew(Path::new(
            "/home/linuxbrew/.linuxbrew/bin/chord-remote"
        )));
        assert!(!by_homebrew(Path::new("/home/dev/.chord/bin/chord-remote")));
        assert!(!by_homebrew(Path::new("/usr/local/bin/chord-remote")));
    }

    #[test]
    fn a_socket_too_long_for_the_run_folder_is_under_tmp_whatever_tmpdir_says() {
        let home = Scratch::new(&"daemon-long-".repeat(10));
        let place = Place::of(&home).unwrap();
        assert!(
            place.socket.starts_with("/tmp"),
            "{}",
            place.socket.display()
        );
        assert!(place.socket.as_os_str().len() <= SOCKET_PATH_MOST);
        assert!(place.agent_link().as_os_str().len() <= SOCKET_PATH_MOST);
    }

    #[test]
    fn a_request_about_the_daemon_is_answered_without_joining_the_hub() {
        let served = served();
        let lines = Lines::default();
        let asked = json!({ "id": 1, "method": STATUS }).to_string() + "\n";
        let client = served.client(io::Cursor::new(asked), Box::new(lines.clone()), None);
        assert!(client.is_none());
        let heard = lines.until(|lines| !lines.is_empty());
        assert_eq!(heard[0]["result"]["attached"], 0);
        assert_eq!(served.hub.attached(), 0);
        // The first client still gets the replay from the start.
        assert!(!served.joined.load(Ordering::SeqCst));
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
    fn asked_to_host_the_daemon_tries_its_start_each_time_until_one_hosts() {
        let served = served();
        let ask_host = || {
            let heard = Lines::default();
            let request = json!({ "id": 1, "method": HOST }).to_string() + "\n";
            let client = served.client(io::Cursor::new(request), Box::new(heard.clone()), None);
            assert!(
                client.is_none(),
                "asking to host is not a client of the hub"
            );
            heard.until(|lines| !lines.is_empty())[0]["result"]["hosting"].clone()
        };
        // A daemon given nothing to start the host with does not host.
        assert_eq!(ask_host(), false);

        let tries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&tries);
        served.may_host(Box::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            // Signed out: no host starts.
            None
        }));
        assert_eq!(ask_host(), false);
        assert_eq!(ask_host(), false);
        assert_eq!(tries.load(Ordering::SeqCst), 2);
        assert_eq!(served.hub.attached(), 0);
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
    fn the_hub_knows_each_client_as_its_hello_named_it() {
        let served = served();
        let ours = [PROTOCOL_OLDEST, PROTOCOL];
        let named = Lines::default();
        let hello_named = json!({ "client": "c-1", "label": "studio", "protocol": ours });
        let studio = served
            .client(
                io::Cursor::new(hello(hello_named)),
                Box::new(named.clone()),
                None,
            )
            .unwrap();
        named.until(|lines| !lines.is_empty());
        assert_eq!(
            served.hub.who(studio),
            By {
                client: "c-1".into(),
                label: "studio".into()
            }
        );
        // An older desktop's hello names neither.
        let unnamed = Lines::default();
        let old = served
            .client(
                io::Cursor::new(hello(json!({ "protocol": ours }))),
                Box::new(unnamed.clone()),
                None,
            )
            .unwrap();
        unnamed.until(|lines| !lines.is_empty());
        assert_eq!(served.hub.who(old), By::default());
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

    /// An agent run in a terminal, last active at `active`.
    fn agent_pty(active: Instant) -> crate::pty::Standing {
        crate::pty::Standing {
            id: "pty-agent".into(),
            shell: false,
            at_prompt: false,
            active,
        }
    }

    /// The ids `watch` stops on readings at each of `at`, with nobody
    /// attached since `empty_since`.
    fn stopped_at(
        watch: &mut Watch,
        at: &[Instant],
        active: Instant,
        empty_since: Option<Instant>,
    ) -> Vec<Vec<String>> {
        at.iter()
            .map(|now| {
                watch
                    .read(*now, &[], &[agent_pty(active)], empty_since, IDLE_LIMIT)
                    .into_iter()
                    .map(|(kind, id)| {
                        assert_eq!(kind, "pty");
                        id
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn an_idle_agent_terminal_with_nobody_attached_is_stopped_after_the_limit() {
        let start = Instant::now();
        let hour = Duration::from_secs(3600);
        let mut watch = Watch::default();
        let stopped = stopped_at(
            &mut watch,
            &[
                start,
                start + 11 * hour,
                start + 12 * hour,
                start + 13 * hour,
            ],
            start,
            Some(start),
        );
        assert_eq!(
            stopped,
            [vec![], vec![], vec!["pty-agent".to_string()], vec![]]
        );
    }

    #[test]
    fn an_agent_terminal_with_output_inside_the_limit_is_kept() {
        let start = Instant::now();
        let hour = Duration::from_secs(3600);
        let mut watch = Watch::default();
        // Nobody attached from the start; the agent wrote at hour 6.
        let stopped = stopped_at(
            &mut watch,
            &[start, start + 12 * hour, start + 17 * hour],
            start + 6 * hour,
            Some(start),
        );
        assert_eq!(stopped, [Vec::<String>::new(), vec![], vec![]]);
        // Twelve hours after it last wrote, it goes.
        let stopped = stopped_at(
            &mut watch,
            &[start + 18 * hour],
            start + 6 * hour,
            Some(start),
        );
        assert_eq!(stopped, [vec!["pty-agent".to_string()]]);
    }

    #[test]
    fn an_agent_terminal_with_a_client_attached_is_kept() {
        let start = Instant::now();
        let hour = Duration::from_secs(3600);
        let mut watch = Watch::default();
        let stopped = stopped_at(
            &mut watch,
            &[start, start + 13 * hour, start + 100 * hour],
            start,
            None,
        );
        assert_eq!(stopped, [Vec::<String>::new(), vec![], vec![]]);
    }

    #[test]
    fn a_shell_running_a_command_is_kept_however_long_it_is_quiet() {
        let start = Instant::now();
        let hour = Duration::from_secs(3600);
        let mut watch = Watch::default();
        let busy = crate::pty::Standing {
            id: "pty-shell".into(),
            shell: true,
            at_prompt: false,
            active: start,
        };
        for now in [start, start + 13 * hour, start + 100 * hour] {
            let stopped = watch.read(
                now,
                &[],
                std::slice::from_ref(&busy),
                Some(start),
                IDLE_LIMIT,
            );
            assert!(stopped.is_empty(), "{stopped:?}");
        }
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
