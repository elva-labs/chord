//! The daemon that keeps a machine's sessions running between connections.
//!
//! `chord-remote serve` is a front: it finds the daemon's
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

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;

use crate::events::Sink;
use crate::hub::{Closer, Hub};
use crate::protocol::{Message, Request, PROTOCOL, PROTOCOL_OLDEST};
use crate::served::Waiting;
pub use crate::served::{DiskVersion, Quit, Served};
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
pub(crate) const HANGUP_GRACE: Duration = Duration::from_secs(3);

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
pub(crate) const STOP: &str = "daemon_stop";
pub(crate) const RETIRE: &str = "daemon_retire";
pub(crate) const STATUS: &str = "daemon_status";
/// Asks the daemon to host over the relay, as a service's daemon waiting
/// for the lock asks the one that holds it.
pub(crate) const HOST: &str = "daemon_host";

/// How often a service's daemon waiting for the daemon's lock asks the
/// daemon that holds it to host over the relay meanwhile.
const HOST_ASK_EVERY: Duration = Duration::from_secs(30);

/// How long a daemon told to end by a signal waits for its sessions over
/// the relay to be closed before it ends anyway.
const SIGNAL_PATIENCE: Duration = Duration::from_secs(5);

/// The signals a service manager stops the daemon with, or a person at its
/// terminal: a request to end, and Ctrl+C.
const ENDING_SIGNALS: [libc::c_int; 2] = [libc::SIGTERM, libc::SIGINT];

/// The write end of the pipe [`on_ending_signal`] writes to, -1 until
/// there is one.
static ENDING_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
/// What the daemon says of its connection to the relay, for
/// `chord-remote status`.
pub const RELAY_STATUS: &str = "relay_status";

/// Whether `method` is one only the daemon answers, from `chord-remote`
/// itself.
pub(crate) fn own_request(method: &str) -> bool {
    matches!(method, STOP | RETIRE | STATUS | RELAY_STATUS | HOST)
}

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

impl Served {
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
        let served = Arc::clone(self);
        std::thread::spawn(move || served.keep_telling_sessions_held());
    }

    /// Follows the inventory for notifications even without a client.
    /// A disconnected check must leave changes due for the next client.
    fn keep_telling_sessions_held(&self) {
        let every = Duration::from_millis(crate::sessions_held::CHECK_EVERY_MS);
        let mut clients = crate::sessions_held::Recheck::default();
        let mut alone = crate::sessions_held::Recheck::default();
        let mut checked = None;
        while !self.ended_within(every) {
            if checked.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(30)) {
                self.core.rest_daemon_children();
                checked = Some(Instant::now());
            }
            self.check_sessions_held(&mut clients, &mut alone);
        }
    }

    pub(crate) fn check_sessions_held(
        &self,
        clients: &mut crate::sessions_held::Recheck,
        alone: &mut crate::sessions_held::Recheck,
    ) {
        let connected = self.hub.has_listeners();
        if !connected && !self.core.notifications_enabled() {
            *alone = Default::default();
            return;
        }
        let runs =
            !self.core.integrated_standings().is_empty() || !self.core.pty_standings().is_empty();
        let recheck = if connected { clients } else { alone };
        if recheck.due(runs, self.core.sessions_held_store_stamp()) {
            if connected {
                self.core.tell_sessions_held();
            } else {
                self.core.sessions_held();
            }
        }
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
            let here = self.core.clones.active() || !integrated.is_empty() || !ptys.is_empty();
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
    // Its own session, so the end of the login that started it does not reach it.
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
    let core = Arc::new(Core::with_store(
        hub.clone(),
        crate::api::home_directory(),
        registry,
        true,
    ));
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
    // Read at the start, while the path still names this build: the build
    // on the disk is the one at the path the service starts, which for
    // Homebrew's follows its upgrades.
    match std::env::current_exe().and_then(std::fs::canonicalize) {
        Ok(real) => served.know_disk(on_disk(crate::remote_service::service_exe(&real))),
        Err(error) => eprintln!("no path to this program, so no update is seen waiting: {error}"),
    }
    if let Some(host) = host {
        served.may_host(host);
    }
    close_relay_sessions_on_signal(&served);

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
    served.core.stop_clones();
    served.core.wait_clones();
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

/// Has a signal in [`ENDING_SIGNALS`] close the sessions over the relay,
/// saying this machine's Chord is quitting, before it ends the daemon as it
/// would have ended it: a service's stop or restart reaches the machines
/// attached at once rather than leaving them to find the daemon gone.
fn close_relay_sessions_on_signal(served: &Arc<Served>) {
    let mut ends = [0 as libc::c_int; 2];
    // SAFETY: ends has room for the two descriptors pipe writes.
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        eprintln!(
            "no pipe for the signals that end the daemon: {}",
            io::Error::last_os_error()
        );
        return;
    }
    let [read, write] = ends;
    // The agents the daemon starts do not inherit either end.
    for end in ends {
        // SAFETY: end is a descriptor pipe just opened.
        unsafe {
            libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
    ENDING_PIPE.store(write, std::sync::atomic::Ordering::SeqCst);
    let served = Arc::clone(served);
    let watching = std::thread::Builder::new()
        .name("ending-signals".into())
        .spawn(move || {
            let mut byte = 0u8;
            loop {
                // SAFETY: read is the pipe's read end, kept open for good,
                // and byte has room for the one byte asked for.
                let got = unsafe { libc::read(read, (&raw mut byte).cast(), 1) };
                if got == 1 {
                    break;
                }
                if got < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            let signal = libc::c_int::from(byte);
            served.core.stop_clones();
            eprintln!("ending on signal {signal}: closing the sessions over the relay");
            let (closed, done) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                served.stop_hosting();
                served.stop_all();
                let _ = closed.send(());
            });
            if done.recv_timeout(SIGNAL_PATIENCE).is_err() {
                eprintln!("the sessions over the relay did not close in time");
            }
            // SAFETY: the default action of each of ENDING_SIGNALS ends the
            // process.
            unsafe {
                libc::signal(signal, libc::SIG_DFL);
                libc::raise(signal);
            }
        });
    if let Err(error) = watching {
        eprintln!("no thread for the signals that end the daemon: {error}");
        return;
    }
    for signal in ENDING_SIGNALS {
        // SAFETY: on_ending_signal only loads an atomic and writes to a
        // pipe, both async-signal-safe.
        unsafe {
            libc::signal(
                signal,
                on_ending_signal as extern "C" fn(libc::c_int) as libc::sighandler_t,
            );
        }
    }
}

/// A signal that ends the daemon: hands it to the thread that closes the
/// sessions over the relay.
extern "C" fn on_ending_signal(signal: libc::c_int) {
    let write = ENDING_PIPE.load(std::sync::atomic::Ordering::SeqCst);
    // Each of ENDING_SIGNALS fits in a byte.
    let byte = signal as u8;
    // SAFETY: write is the pipe's write end and byte one readable byte;
    // write is async-signal-safe.
    unsafe {
        libc::write(write, (&raw const byte).cast(), 1);
    }
}

/// Takes the daemon's lock, waiting while another daemon holds it, and
/// asks that daemon every [`HOST_ASK_EVERY`] to host over the relay
/// meanwhile, so the machine stays open to the account's devices while a
/// daemon `serve` started runs. One older than this build may not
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
    Record::read(place)
        .is_some_and(|record| newer_waits(&record.version, env!("CARGO_PKG_VERSION")))
}

/// `heard` with the answer to the hello `id` told that this build waits,
/// where the daemon is older than it, and told that nothing waits where
/// it is not: the front's build is the one a restart through it starts,
/// so its word stands over the daemon's own. Anything else is handed back
/// as it came.
fn told_waiting(place: &Place, id: Option<u64>, heard: Vec<u8>) -> Vec<u8> {
    let waiting = kept_older(place).then(|| Waiting {
        version: env!("CARGO_PKG_VERSION").to_string(),
        running: match ask(place, STATUS) {
            Ok(Some(status)) => Some((
                status["integrated"].as_u64().unwrap_or(0) as usize,
                status["ptys"].as_u64().unwrap_or(0) as usize,
            )),
            _ => None,
        },
    });
    told(id, heard, waiting.as_ref())
}

/// `heard` with the answer to the hello `id` told `waiting`, or with no
/// `about.waiting` or `about.running` where it is None.
fn told(id: Option<u64>, heard: Vec<u8>, waiting: Option<&Waiting>) -> Vec<u8> {
    let Some(end) = heard.iter().position(|&byte| byte == b'\n') else {
        return heard;
    };
    let Ok(mut answer) = serde_json::from_slice::<Value>(&heard[..end]) else {
        return heard;
    };
    if id.is_none() || answer["id"].as_u64() != id {
        return heard;
    }
    match (waiting, answer.get_mut("about")) {
        (Some(waiting), Some(about)) if about.is_object() => waiting.tell(about),
        (Some(waiting), _) => {
            let mut about = json!({});
            waiting.tell(&mut about);
            answer["about"] = about;
        }
        (None, Some(Value::Object(about)))
            if about.contains_key("waiting") || about.contains_key("running") =>
        {
            about.remove("waiting");
            about.remove("running");
        }
        (None, _) => return heard,
    }
    let Ok(mut told) = serde_json::to_vec(&answer) else {
        return heard;
    };
    told.extend_from_slice(&heard[end..]);
    told
}

/// Whether a build of version `disk` on the disk waits to take the place
/// of the running build of version `running`: it is newer by semantic
/// versioning's order. One that does not read as a version waits for
/// nothing.
pub(crate) fn newer_waits(running: &str, disk: &str) -> bool {
    older(running, disk)
}

/// How long the build on the disk has to say its version.
const DISK_VERSION_DEADLINE: Duration = Duration::from_secs(5);

/// How long a build on the disk that said no version, as one that timed
/// out on a loaded machine, is taken at its word before it is asked again.
const DISK_VERSION_RETRY: Duration = Duration::from_secs(60);

/// What reads the version of the build at `path`, for
/// [`Served::know_disk`]: what `<path> version` prints. It is read again
/// once the file there changes, or a minute after it said none; a file
/// that is missing says none.
pub fn on_disk(path: PathBuf) -> DiskVersion {
    on_disk_with(path, DISK_VERSION_RETRY, |path| {
        let mut command = Command::new(path);
        command.arg("version").stdout(Stdio::piped());
        let (status, text) = crate::setup::run_until(&mut command, DISK_VERSION_DEADLINE)?;
        status.success().then_some(text)
    })
}

/// [`on_disk`], asking the build with `probe`, and again `retry` after it
/// said none.
fn on_disk_with(
    path: PathBuf,
    retry: Duration,
    probe: impl Fn(&Path) -> Option<String> + Send + Sync + 'static,
) -> DiskVersion {
    type Stamp = (u64, u64, Option<std::time::SystemTime>);
    let known: std::sync::Mutex<Option<(Stamp, Option<String>, Instant)>> =
        std::sync::Mutex::new(None);
    Box::new(move || {
        let meta = std::fs::metadata(&path).ok()?;
        let stamp = (meta.ino(), meta.len(), meta.modified().ok());
        let mut known = known
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, version, read)) = known.as_ref() {
            if *at == stamp && (version.is_some() || read.elapsed() < retry) {
                return version.clone();
            }
        }
        let version = probe(&path)
            .and_then(|text| Some(text.lines().next()?.trim().to_string()))
            .filter(|version| !version.is_empty());
        *known = Some((stamp, version.clone(), Instant::now()));
        version
    })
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
    use crate::caller::By;
    use crate::scratch::Scratch;
    use crate::served::by_homebrew;
    use std::sync::atomic::Ordering;
    use std::sync::{Condvar, Mutex};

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

    /// The answer a daemon whose disk holds `disk` gives a hello with
    /// `params`.
    fn answer_with_disk(disk: Option<&str>, params: Value) -> Value {
        let served = served();
        let disk = disk.map(str::to_string);
        served.know_disk(Box::new(move || disk.clone()));
        let heard = Lines::default();
        served.client(
            io::Cursor::new(hello(params)),
            Box::new(heard.clone()),
            None,
        );
        heard.until(|lines| !lines.is_empty())[0].clone()
    }

    #[test]
    fn a_hello_is_told_of_a_newer_build_on_the_disk_and_of_no_other() {
        let ours = json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL] });
        let answer = answer_with_disk(Some("999.0.0"), ours.clone());
        assert!(answer["result"]["instance"].is_string(), "{answer}");
        assert_eq!(answer["about"]["waiting"], "999.0.0");
        assert_eq!(
            answer["about"]["running"],
            json!({ "integrated": 0, "ptys": 0 })
        );
        assert!(answer["about"]["installed"].is_string(), "{answer}");

        // A hello refused for its protocol is told as well, so the desktop
        // offers the restart that brings in a build that takes it.
        let refused = answer_with_disk(
            Some("999.0.0"),
            json!({ "protocol": [PROTOCOL + 1, PROTOCOL + 1] }),
        );
        assert!(refused["error"].is_string(), "{refused}");
        assert_eq!(refused["about"]["waiting"], "999.0.0");
        assert_eq!(
            refused["about"]["running"],
            json!({ "integrated": 0, "ptys": 0 })
        );

        let same = env!("CARGO_PKG_VERSION");
        for disk in [Some("0.0.1"), Some(same), None, Some("not a version")] {
            let answer = answer_with_disk(disk, ours.clone());
            assert!(answer["result"]["instance"].is_string(), "{answer}");
            assert!(answer["about"]["waiting"].is_null(), "{disk:?}: {answer}");
            assert!(answer["about"]["running"].is_null(), "{disk:?}: {answer}");
            assert!(answer["about"]["installed"].is_string(), "{answer}");
        }
    }

    #[test]
    fn a_desktop_s_answer_says_nothing_of_a_build_on_the_disk() {
        crate::scratch::isolate();
        let hub = Hub::new(crate::hub::Limits::default());
        let core = Arc::new(Core::new(hub.clone()));
        let served = Served::desktop(core, hub);
        served.know_disk(Box::new(|| Some("999.0.0".into())));
        let heard = Lines::default();
        let ours = json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL] });
        served.client(io::Cursor::new(hello(ours)), Box::new(heard.clone()), None);
        let answer = heard.until(|lines| !lines.is_empty())[0].clone();
        assert!(answer.get("about").is_none(), "{answer}");
    }

    #[test]
    fn phone_presentations_require_a_listed_phone_and_a_readable_session() {
        use crate::account_crypto::wire::Platform;
        use crate::relay_host::{
            test_support::{account, ask, listed, machine},
            Peers,
        };
        crate::scratch::isolate();
        let home = Scratch::new("phone-media-gate");
        let project = dunce::canonicalize(home.path()).unwrap();
        let hub = Hub::new(crate::hub::Limits::default());
        let core = Arc::new(Core::in_home(hub.clone(), project.clone()));
        let served = Served::new(core.clone(), hub, IDLE_LIMIT, None);
        let key = ask(1);
        let phone = machine(0x75, &key);
        let mut devices = listed(&[&phone]);
        devices.devices[0].platform = Platform::Ios;
        let call = |removed: bool, method: &str, params: Value| {
            let peers = Peers::new(
                &account(),
                &key.public(),
                &devices,
                Default::default(),
                removed.then_some(phone.id),
            );
            let heard = Lines::default();
            let input = hello(json!({"protocol":[PROTOCOL_OLDEST,PROTOCOL],"client":"desktop"}))
                + &format!("{}\n", json!({"id":7,"method":method,"params":params}));
            served.client_of(
                io::Cursor::new(input),
                Box::new(heard.clone()),
                None,
                Some(crate::caller::RelayDevice {
                    id: phone.id,
                    platform: peers.platform(&phone.id),
                }),
            );
            let lines = heard.until(|lines| lines.iter().any(|line| line["id"] == 7));
            assert!(crate::protocol::can(
                &lines[0]["result"],
                chord_link::protocol::PHONE_PRESENTATIONS
            ));
            lines.into_iter().find(|line| line["id"] == 7).unwrap()
        };
        let file = project.join("note.md");
        std::fs::write(&file, "abc").unwrap();
        crate::presentations::present(
            &project,
            &crate::show::PresentRequest {
                files: vec![file.display().to_string()],
                caption: None,
                cwd: project.display().to_string(),
                session: Some("t".into()),
            },
        )
        .unwrap();
        let hold = |project: &std::path::Path, terminal: bool| {
            core.sessions_held_here(vec![serde_json::from_value(json!({
            "project":project,"harness":"claude-code","token":"t","conversation":"session","terminal":terminal
        })).unwrap()])
        };
        hold(&project, false);
        let list = json!({"token":"t"});
        let answer = call(false, "phone_presentations", list.clone());
        assert_eq!(
            answer["result"][0]["files"][0]["name"], "note.md",
            "{answer}"
        );
        let read = json!({"token":"t","id":answer["result"][0]["id"],"index":0,"offset":0});
        assert_eq!(
            call(false, "phone_presented_file", read.clone())["result"]["data"],
            "YWJj"
        );
        for (method, params) in [
            ("phone_presentations", list),
            ("phone_presented_file", read),
        ] {
            hold(&project, false);
            assert!(call(true, method, params.clone())["error"]
                .as_str()
                .unwrap()
                .contains("paired phone"));
            hold(&crate::chats::path(&project), false);
            assert!(call(false, method, params.clone())["error"]
                .as_str()
                .unwrap()
                .contains("unavailable"));
            hold(&project, true);
            assert!(call(false, method, params)["error"]
                .as_str()
                .unwrap()
                .contains("unavailable"));
        }
    }

    #[test]
    fn a_phone_is_refused_every_method_but_its_own_whatever_it_sends() {
        use crate::account_crypto::wire::Platform;
        crate::scratch::isolate();
        let call = |platform, first: &str, method: &str| {
            let hub = Hub::new(crate::hub::Limits::default());
            let served = Served::new(Arc::new(Core::new(hub.clone())), hub, IDLE_LIMIT, None);
            let heard = Lines::default();
            let ours = json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL] });
            let mut says = if first == "hello" {
                hello(ours)
            } else {
                String::new()
            };
            says += &format!("{}\n", json!({"id": 7, "method": method, "params": {}}));
            served.client_of(
                io::Cursor::new(says),
                Box::new(heard.clone()),
                None,
                Some(crate::caller::RelayDevice {
                    id: [4; 16].into(),
                    platform,
                }),
            );
            let is_it = |line: &&Value| line["id"] == 7;
            let lines = heard.until(|lines| lines.iter().any(|line| is_it(&line)));
            let answer = lines.iter().find(is_it).unwrap().clone();
            answer["error"].to_string().contains("A phone cannot call")
        };
        for platform in [Some(Platform::Android), Some(Platform::Ios), None] {
            for method in [
                "pty_spawn",
                "pty_shell",
                "integrated_trust",
                "session_store_update",
                "conduct_answer",
                "conduct_asking",
            ] {
                assert!(call(platform, "hello", method), "{method}");
            }
            assert!(call(platform, "", "stop"), "the daemon's own request");
            for method in [
                "ping",
                "sessions_held",
                "sessions_held_open",
                "sessions_held_seen",
                "integrated_snapshot",
                "integrated_answer",
            ] {
                assert!(!call(platform, "hello", method), "{method}");
            }
        }
        assert!(!call(Some(Platform::Macos), "hello", "pty_spawn"));
    }

    #[test]
    fn the_build_on_the_disk_is_asked_its_version_once_for_each_file_there() {
        let scratch = Scratch::new("daemon-on-disk");
        let path = scratch.join("chord-remote");
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let says = Arc::new(Mutex::new(Some("9.9.9\n".to_string())));
        let version = {
            let (asked, says) = (Arc::clone(&asked), Arc::clone(&says));
            on_disk_with(path.clone(), DISK_VERSION_RETRY, move |_| {
                asked.fetch_add(1, Ordering::SeqCst);
                says.lock().unwrap().clone()
            })
        };

        // Missing: no version, and nothing is run.
        assert_eq!(version(), None);
        assert_eq!(asked.load(Ordering::SeqCst), 0);

        std::fs::write(&path, b"one build").unwrap();
        assert_eq!(version().as_deref(), Some("9.9.9"));
        assert_eq!(version().as_deref(), Some("9.9.9"));
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        // Another build put there, one that cannot say its version.
        *says.lock().unwrap() = None;
        std::fs::write(&path, b"another, longer build").unwrap();
        assert_eq!(version(), None);
        assert_eq!(version(), None);
        assert_eq!(asked.load(Ordering::SeqCst), 2);

        // And one that says something else than a version.
        *says.lock().unwrap() = Some("  \n".into());
        std::fs::write(&path, b"a third build, longer still").unwrap();
        assert_eq!(version(), None);
        assert_eq!(asked.load(Ordering::SeqCst), 3);
        assert!(!newer_waits(env!("CARGO_PKG_VERSION"), "garbage"));
    }

    #[test]
    fn a_build_that_said_no_version_is_asked_again_once_the_retry_is_due() {
        let scratch = Scratch::new("daemon-on-disk-retry");
        let path = scratch.join("chord-remote");
        std::fs::write(&path, b"one build").unwrap();
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let says = Arc::new(Mutex::new(None::<String>));
        let version = {
            let (asked, says) = (Arc::clone(&asked), Arc::clone(&says));
            on_disk_with(path.clone(), Duration::ZERO, move |_| {
                asked.fetch_add(1, Ordering::SeqCst);
                says.lock().unwrap().clone()
            })
        };

        // A read that failed, as one that timed out, is not kept.
        assert_eq!(version(), None);
        *says.lock().unwrap() = Some("9.9.9".into());
        assert_eq!(version().as_deref(), Some("9.9.9"));
        assert_eq!(asked.load(Ordering::SeqCst), 2);

        // One that said a version is kept until the file changes.
        assert_eq!(version().as_deref(), Some("9.9.9"));
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_build_on_the_disk_says_its_version_by_running_it() {
        let scratch = Scratch::new("daemon-on-disk-run");
        let newer = scratch.join("newer");
        crate::executable::write(&newer, "#!/bin/sh\n[ \"$1\" = version ] && echo 999.0.0\n")
            .unwrap();
        assert_eq!(on_disk(newer)().as_deref(), Some("999.0.0"));

        let failing = scratch.join("failing");
        crate::executable::write(&failing, "#!/bin/sh\necho 999.0.0; exit 1\n").unwrap();
        assert_eq!(on_disk(failing)(), None);

        let unreadable = scratch.join("unreadable");
        std::fs::write(&unreadable, "not a program").unwrap();
        assert_eq!(on_disk(unreadable)(), None);

        assert_eq!(on_disk(scratch.join("missing"))(), None);
    }

    #[test]
    fn the_front_s_word_on_a_waiting_build_stands_over_the_daemon_s() {
        let line = |about: Value| {
            let mut heard =
                serde_json::to_vec(&json!({ "id": 7, "result": {}, "about": about })).unwrap();
            heard.extend_from_slice(b"\n{\"seq\":1}\n");
            heard
        };
        let first = |heard: &[u8]| -> Value {
            let end = heard.iter().position(|&b| b == b'\n').unwrap();
            serde_json::from_slice(&heard[..end]).unwrap()
        };
        let daemon_says = json!({
            "installed": "brew",
            "waiting": "2.0.0",
            "running": { "integrated": 1, "ptys": 0 },
        });

        // Not older than the front: what the daemon said waits is dropped.
        let told_none = told(Some(7), line(daemon_says.clone()), None);
        assert_eq!(first(&told_none)["about"], json!({ "installed": "brew" }));
        assert!(told_none.ends_with(b"\n{\"seq\":1}\n"));

        // Older than the front: the front's build is the one that waits.
        let front = Waiting {
            version: "1.5.0".into(),
            running: Some((3, 2)),
        };
        let told_front = first(&told(Some(7), line(daemon_says), Some(&front)));
        assert_eq!(told_front["about"]["waiting"], "1.5.0");
        assert_eq!(
            told_front["about"]["running"],
            json!({ "integrated": 3, "ptys": 2 })
        );
        assert_eq!(told_front["about"]["installed"], "brew");

        // Nothing said and nothing to tell: as it came.
        let plain = line(json!({ "installed": "script" }));
        assert_eq!(told(Some(7), plain.clone(), None), plain);
        // Another answer than the hello's: as it came.
        assert_eq!(told(Some(8), plain.clone(), Some(&front)), plain);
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
