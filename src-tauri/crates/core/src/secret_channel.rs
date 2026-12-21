//! The channel a session's tool server reaches the core's secrets on.
//!
//! A secret call never goes through the request log, which any process of
//! the user can write to. Each core listens on a channel of its own, named
//! for its process id: a Unix socket in a folder only the user can enter,
//! or a named pipe on Windows. A tool server finds the channel by walking
//! up its own parents to the core that started its harness.
//!
//! The core asks the operating system which process is at the other end,
//! and answers only one that descends from the harness of a session it
//! started, and only while that harness is still a child of the core that
//! has not ended. A harness's pid leaves its session before the core reaps
//! the harness, so a pid given to another process after that, even another
//! child of the core, names no session. The session is settled as the
//! connection is taken, before any of the call is read, and the process is
//! pinned so that its pid naming another process by then is seen: the
//! audit token's pid version on macOS, a pidfd on Linux (the process's
//! start time on kernels without `SO_PEERPIDFD`), and a handle to the
//! process on Windows. The pin holds from the moment the core takes the connection.
//! Only Linux's `SO_PEERPIDFD` records the process at `connect`: on macOS,
//! Windows and Linux without it, a process that connected and ended
//! before it was taken could have its pid given to another by then, a race
//! a process able to stop the core could try to win. The session is the
//! one that harness runs: a call cannot name another. A call is one
//! line in, read within one deadline, and one answer line out. Anything
//! the tool server writes after its call, or the channel closing, ends the
//! call: an ask closes its card and a command is stopped.
//!
//! The tool server checks the other end too: a channel is used only where
//! the process listening on it is the one it is named for.

use std::io::{Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::secrets::Secrets;
use crate::show::Answer;

/// A secret call as the tool server writes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// `secret_ask` or `secret_run`.
    pub tool: String,
    /// Names and a command, never a value.
    #[serde(default)]
    pub arguments: serde_json::Value,
    /// Where the calling agent runs, which is where a command runs.
    pub cwd: String,
    /// The session the tool server was started for, which must be the one
    /// its harness runs.
    #[serde(default)]
    pub session: Option<String>,
    /// How long the tool server waits for an ask, in seconds.
    #[serde(default)]
    pub wait: Option<u64>,
}

/// What the tool server writes when it stops waiting.
pub const CANCEL: &[u8] = b"{\"cancel\":true}\n";

/// The most a call's line may be.
const CALL_MOST: usize = 64 * 1024;

/// How long a tool server has to write its whole call.
const CALL_WITHIN: Duration = Duration::from_secs(5);

/// How often the core looks for a tool server writing more, or closing its
/// end, while it answers a call.
const WATCH_EVERY: Duration = Duration::from_millis(50);

/// How many times a tool server opens a core's pipe before it moves on,
/// where each instance it opens is served by another process.
#[cfg(windows)]
const PIPE_TRIES: usize = 5;

/// One end of the channel.
#[cfg(unix)]
pub type Conn = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub type Conn = std::fs::File;

/// `pid` and the process ids above it, nearest first, as far as they are
/// known.
pub fn ancestors(pid: u32) -> Vec<u32> {
    #[cfg(unix)]
    return lineage(pid, peer::process, true);

    #[cfg(windows)]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let Ok(mut system) = System::new() else {
            return vec![pid];
        };
        lineage(
            pid,
            |pid| {
                // Keep the pid pinned across both queries.
                let pin = peer::pin_now(pid)?;
                let started = peer::created(&pin)?;
                let here = Pid::from_u32(pid);
                system.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&[here]),
                    false,
                    ProcessRefreshKind::nothing(),
                );
                let parent = system.process(here)?.parent().map_or(0, |p| p.as_u32());
                Some(Process { parent, started })
            },
            false,
        )
    }
}

#[derive(PartialEq)]
struct Process {
    parent: u32,
    started: u64,
}

fn lineage(
    pid: u32,
    mut read: impl FnMut(u32) -> Option<Process>,
    reparented_on_exit: bool,
) -> Vec<u32> {
    let mut line = vec![pid];
    let Some(mut child) = read(pid) else {
        return line;
    };
    while line.len() < 128 {
        let pid = child.parent;
        if pid == 0 || line.contains(&pid) {
            break;
        }
        let Some(parent) = read(pid) else { break };
        // Windows retains an exited parent's pid, so only a strictly
        // earlier creation time establishes the order. Unix reparents
        // orphans. For a shared clock tick, confirm the link again after
        // reading the parent.
        if parent.started > child.started
            || (parent.started == child.started
                && (!reparented_on_exit || read(*line.last().unwrap()) != Some(child)))
        {
            break;
        }
        line.push(pid);
        child = parent;
    }
    line
}

/// Whether `pid` names a child of this process that has not ended: a
/// harness this core started and has not reaped, whose pid no other
/// process can have been given. An ended child is not one, nor is a pid
/// that names a process this one did not start.
#[cfg(unix)]
pub fn own_child(pid: u32) -> bool {
    matches!(ended(pid, false), Ok(false))
}

/// Whether this process's child `pid` has ended, leaving it unreaped so
/// that its pid is not given to another process until its own wait reaps
/// it. With `block`, waits for it to end. An error where `pid` is no child
/// of this process, or no longer one.
#[cfg(unix)]
pub fn ended(pid: u32, block: bool) -> std::io::Result<bool> {
    let flags = libc::WEXITED | libc::WNOWAIT | if block { 0 } else { libc::WNOHANG };
    loop {
        // SAFETY: a zeroed siginfo is a valid one for waitid to fill, and
        // WNOWAIT leaves the child to be reaped by its own wait.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags) };
        if result == 0 {
            // SAFETY: waitid filled `info`, or left it zeroed.
            return Ok(unsafe { info.si_pid() } != 0);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// On Windows the core holds a handle to each harness until the session
/// leaves its table, so a harness's pid is not given to another process
/// while the table names it.
#[cfg(windows)]
pub fn own_child(_pid: u32) -> bool {
    true
}

/// The process at the other end of a channel: its pid as it connected,
/// and what pins that pid to the process, so that the pid coming to name
/// another process is seen.
pub struct Peer {
    pub pid: u32,
    pin: Pin,
}

enum Pin {
    /// The audit token's pid version.
    #[cfg(target_os = "macos")]
    Version(i32),
    /// A pidfd, which refers to the process and no other.
    #[cfg(target_os = "linux")]
    Fd(std::os::fd::OwnedFd),
    /// When the process started, in clock ticks after boot.
    #[cfg(target_os = "linux")]
    Started(u64),
    /// A handle to the process, which keeps its pid from being given to
    /// another while it is held.
    #[cfg(windows)]
    Handle(std::os::windows::io::OwnedHandle),
}

impl Peer {
    /// The process at the other end of `stream`.
    #[cfg(unix)]
    pub fn of(stream: &std::os::unix::net::UnixStream) -> std::io::Result<Peer> {
        peer::of(stream)
    }

    /// The process with id `pid` as it is now.
    #[cfg(any(windows, test))]
    pub fn now(pid: u32) -> Option<Peer> {
        Some(Peer {
            pid,
            pin: peer::pin_now(pid)?,
        })
    }

    /// The process with id `pid`, pinned to the process `pinned` is. A
    /// peer whose pid has come to name another process.
    #[cfg(test)]
    pub(crate) fn moved(pid: u32, pinned: Peer) -> Peer {
        Peer {
            pid,
            pin: pinned.pin,
        }
    }

    /// Whether the pid still names the process that connected.
    pub fn still(&self) -> bool {
        peer::still(self.pid, &self.pin)
    }
}

#[cfg(target_os = "macos")]
mod peer {
    use super::{Peer, Pin};

    /// `PROC_PIDUNIQIDENTIFIERINFO` and the `proc_uniqidentifierinfo` it
    /// fills, from XNU's `sys/proc_info.h`.
    const UNIQUE_INFO: libc::c_int = 17;

    #[repr(C)]
    struct UniqueInfo {
        uuid: [u8; 16],
        unique_id: u64,
        parent_unique_id: u64,
        version: i32,
        reserved: [u32; 5],
    }

    pub(super) fn of(stream: &std::os::unix::net::UnixStream) -> std::io::Result<Peer> {
        use std::os::fd::AsRawFd;
        let mut token = [0u32; 8];
        let mut len = std::mem::size_of_val(&token) as libc::socklen_t;
        // SAFETY: `token` and `len` are valid for the size given; the
        // audit token is eight 32-bit words.
        let done = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERTOKEN,
                token.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if done != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // The token's words: audit user, uid, gid, real uid, real gid,
        // pid, audit session and pid version.
        let pid = token[5];
        if pid == 0 {
            return Err(std::io::Error::other("no peer process"));
        }
        Ok(Peer {
            pid,
            pin: Pin::Version(token[7] as i32),
        })
    }

    pub(super) fn process(pid: u32) -> Option<super::Process> {
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the buffer holds one proc_bsdinfo.
        let got = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        if got != size {
            return None;
        }
        // SAFETY: proc_pidinfo filled the complete record.
        let info = unsafe { info.assume_init() };
        Some(super::Process {
            parent: info.pbi_ppid,
            started: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
        })
    }

    fn version(pid: u32) -> Option<i32> {
        let mut info = std::mem::MaybeUninit::<UniqueInfo>::zeroed();
        let size = std::mem::size_of::<UniqueInfo>() as libc::c_int;
        // SAFETY: `info` is valid for `size` bytes.
        let got = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                UNIQUE_INFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        // SAFETY: the call filled the whole struct where it says so.
        (got == size).then(|| unsafe { info.assume_init() }.version)
    }

    #[cfg(test)]
    pub(super) fn pin_now(pid: u32) -> Option<Pin> {
        version(pid).map(Pin::Version)
    }

    pub(super) fn still(pid: u32, pin: &Pin) -> bool {
        let Pin::Version(pinned) = pin;
        version(pid) == Some(*pinned)
    }
}

#[cfg(target_os = "linux")]
mod peer {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    use super::{Peer, Pin};

    /// `SO_PEERPIDFD`, from Linux 6.5.
    const SO_PEERPIDFD: libc::c_int = 77;

    pub(super) fn of(stream: &std::os::unix::net::UnixStream) -> std::io::Result<Peer> {
        let pid = crate::daemon::peer_pid(stream)?;
        let mut fd: libc::c_int = -1;
        let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: `fd` and `len` are valid for the size given.
        let done = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                SO_PEERPIDFD,
                (&mut fd as *mut libc::c_int).cast(),
                &mut len,
            )
        };
        let error = (done != 0).then(std::io::Error::last_os_error);
        Ok(Peer {
            pid,
            pin: pin_from(done, fd, error, || started(pid))?,
        })
    }

    /// The pin `SO_PEERPIDFD` gave: its pidfd, or on a kernel without the
    /// option the start time of the process the pid names now. Any other
    /// error, such as a peer already reaped, refuses the peer: the start
    /// time then would be that of whatever process has the pid since.
    pub(super) fn pin_from(
        done: libc::c_int,
        fd: libc::c_int,
        error: Option<std::io::Error>,
        start: impl FnOnce() -> Option<u64>,
    ) -> std::io::Result<Pin> {
        if done == 0 && fd >= 0 {
            // SAFETY: the kernel handed this process a new descriptor.
            return Ok(Pin::Fd(unsafe { OwnedFd::from_raw_fd(fd) }));
        }
        match error {
            Some(error) if error.raw_os_error() == Some(libc::ENOPROTOOPT) => start()
                .map(Pin::Started)
                .ok_or_else(|| std::io::Error::other("no peer process")),
            Some(error) => Err(error),
            None => Err(std::io::Error::other("no peer process")),
        }
    }

    pub(super) fn process(pid: u32) -> Option<super::Process> {
        let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
        // The name can contain parentheses and arbitrary bytes. Fields
        // after its closing parenthesis start at 3 (state).
        let rest = stat.rsplit(|&byte| byte == b')').next()?;
        let mut fields = std::str::from_utf8(rest).ok()?.split_whitespace();
        Some(super::Process {
            parent: fields.nth(1)?.parse().ok()?,   // field 4
            started: fields.nth(17)?.parse().ok()?, // field 22
        })
    }

    fn started(pid: u32) -> Option<u64> {
        Some(process(pid)?.started)
    }

    #[cfg(test)]
    pub(super) fn pin_now(pid: u32) -> Option<Pin> {
        // SAFETY: pidfd_open takes a pid and flags and returns a new
        // descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        if fd >= 0 {
            // SAFETY: as above, the descriptor is this process's own.
            return Some(Pin::Fd(unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) }));
        }
        started(pid).map(Pin::Started)
    }

    pub(super) fn still(pid: u32, pin: &Pin) -> bool {
        match pin {
            // A pidfd answers signal 0 only while its process lives, and a
            // pid is not given to another process while its own lives.
            // SAFETY: the descriptor is open, and no siginfo is passed.
            Pin::Fd(fd) => unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd.as_raw_fd(),
                    0,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                ) == 0
            },
            Pin::Started(at) => started(pid) == Some(*at),
        }
    }
}

#[cfg(windows)]
mod peer {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    use super::Pin;

    pub(super) fn pin_now(pid: u32) -> Option<Pin> {
        // SAFETY: OpenProcess takes plain values and returns a new handle
        // or null.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            return None;
        }
        // SAFETY: the handle is new and owned here.
        Some(Pin::Handle(unsafe {
            OwnedHandle::from_raw_handle(handle as _)
        }))
    }

    pub(super) fn created(pin: &Pin) -> Option<u64> {
        use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
        let Pin::Handle(handle) = pin;
        let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the handle is open for queries and all four outputs are writable.
        let ok = unsafe {
            GetProcessTimes(
                handle.as_raw_handle() as _,
                &mut start,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        (ok != 0)
            .then_some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }

    pub(super) fn still(_pid: u32, pin: &Pin) -> bool {
        let Pin::Handle(handle) = pin;
        // SAFETY: the handle is open; a zero wait only asks whether the
        // process has ended.
        unsafe { WaitForSingleObject(handle.as_raw_handle() as _, 0) == WAIT_TIMEOUT }
    }
}

/// Where the core with process id `core` listens for the secret calls of
/// the sessions under `home`: in the home's private run folder, or in a
/// private folder under `/tmp` named for the home where that path is too
/// long for a socket.
#[cfg(unix)]
pub fn socket_path(home: &Path, core: u32) -> Result<PathBuf, String> {
    use sha2::Digest;
    let run = crate::home::dir(home).join("run");
    crate::daemon::private_folder(&run)?;
    let name = format!("secrets-{core}.sock");
    let socket = run.join(&name);
    if socket.as_os_str().len() <= crate::daemon::SOCKET_PATH_MOST {
        return Ok(socket);
    }
    let digest = sha2::Sha256::digest(run.as_os_str().as_encoded_bytes());
    let short: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    let folder = Path::new("/tmp").join(format!("chord-{}-{short}", crate::daemon::own_uid()));
    crate::daemon::private_folder(&folder)?;
    Ok(folder.join(name))
}

/// The pipe the core with process id `core` listens on for the secret
/// calls of the sessions under `home`.
#[cfg(windows)]
pub fn pipe_name(home: &Path, core: u32) -> String {
    use sha2::Digest;
    let run = crate::home::dir(home).join("run");
    let digest = sha2::Sha256::digest(run.as_os_str().as_encoded_bytes());
    let short: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\chord-secrets-{core}-{short}")
}

/// Listens for the secret calls of the sessions this core starts, for as
/// long as the process lives.
pub fn serve(home: &Path, secrets: Arc<Secrets>) -> Result<(), String> {
    #[cfg(unix)]
    {
        let path = socket_path(home, std::process::id())?;
        sweep(&path);
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path)
            .map_err(|e| format!("could not listen on {}: {e}", path.display()))?;
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let own = crate::daemon::peer_uid(&stream)
                    .is_ok_and(|uid| uid == crate::daemon::own_uid());
                if !own {
                    continue;
                }
                let peer = Peer::of(&stream).ok();
                let secrets = Arc::clone(&secrets);
                std::thread::spawn(move || client(&secrets, stream, peer));
            }
        });
        Ok(())
    }
    #[cfg(windows)]
    {
        pipe::serve(&pipe_name(home, std::process::id()), secrets)
    }
}

/// Removes the sockets beside `path` left by cores that are gone.
#[cfg(unix)]
fn sweep(path: &Path) {
    let Some(folder) = path.parent() else { return };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|name| name.strip_prefix("secrets-"))
            .and_then(|rest| rest.strip_suffix(".sock"))
            .and_then(|pid| pid.parse::<i32>().ok())
        else {
            continue;
        };
        // SAFETY: signal 0 only asks whether the process is there.
        let gone = unsafe { libc::kill(pid, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Reaches the core that started this process's harness: the nearest
/// process above this one with a channel open, where the process listening
/// on it is the one it is named for. Where none is, the process runs in no
/// session Chord started.
pub fn connect(home: &Path) -> Result<Conn, String> {
    for pid in ancestors(std::process::id()) {
        #[cfg(unix)]
        {
            let Ok(path) = socket_path(home, pid) else {
                continue;
            };
            if !path.exists() {
                continue;
            }
            let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) else {
                continue;
            };
            if listens_as(&stream, pid) {
                return Ok(stream);
            }
        }
        #[cfg(windows)]
        {
            // A pipe can have instances from more than one process, and
            // any free one is opened: one served by another process is
            // passed over and the name tried again before moving on.
            for attempt in 0..PIPE_TRIES {
                let Some(file) = pipe::open(&pipe_name(home, pid)) else {
                    break;
                };
                if pipe::served_by(&file) == Some(pid) {
                    return Ok(file);
                }
                drop(file);
                if attempt + 1 < PIPE_TRIES {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
    Err(crate::secrets::NO_SESSION.to_string())
}

/// Whether the process at the other end of `stream` is `pid`, of this
/// user.
#[cfg(unix)]
fn listens_as(stream: &std::os::unix::net::UnixStream, pid: u32) -> bool {
    crate::daemon::peer_uid(stream).is_ok_and(|uid| uid == crate::daemon::own_uid())
        && crate::daemon::peer_pid(stream).is_ok_and(|peer| peer == pid)
}

/// What one look at the channel found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// This many bytes, read into the buffer.
    Bytes(usize),
    /// Nothing within the wait.
    Nothing,
    /// The other end closed, or the channel failed.
    Closed,
}

/// Reads what the other end has written, waiting at most about `wait` for
/// it. On Windows a pipe handle is synchronous, and a read pending on it
/// holds up a write from any other thread until the read ends, so a read
/// is made only of bytes the pipe already has: it never waits.
pub fn hear(conn: &Conn, into: &mut [u8], wait: Duration) -> Heard {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;

        // macOS can reject a timeout change after the peer closes even
        // with an answer queued. Poll for readiness and read on hangup
        // too. Each end has only one reader at a time.
        let mut socket = libc::pollfd {
            fd: conn.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = wait.as_millis().clamp(1, i32::MAX as u128) as i32;
        // SAFETY: socket is one writable entry and conn keeps its fd open.
        match unsafe { libc::poll(&mut socket, 1, millis) } {
            0 => return Heard::Nothing,
            -1 if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {
                return Heard::Nothing;
            }
            -1 => return Heard::Closed,
            _ => {}
        }
        match (&*conn).read(into) {
            Ok(0) => Heard::Closed,
            Ok(n) => Heard::Bytes(n),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                Heard::Nothing
            }
            Err(_) => Heard::Closed,
        }
    }
    #[cfg(windows)]
    {
        let until = Instant::now() + wait;
        loop {
            let Some(there) = pipe::available(conn) else {
                return Heard::Closed;
            };
            if there > 0 {
                let most = into.len().min(there as usize);
                return match (&*conn).read(&mut into[..most]) {
                    Ok(0) | Err(_) => Heard::Closed,
                    Ok(n) => Heard::Bytes(n),
                };
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Heard::Nothing;
            }
            std::thread::sleep(left.min(Duration::from_millis(10)));
        }
    }
}

/// Reads one line of at most `most` bytes a byte at a time, so nothing
/// past it is taken from the channel, all of it before `until`.
pub(crate) fn read_line(
    conn: &Conn,
    until: Instant,
    most: usize,
) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let mut line = zeroize::Zeroizing::new(Vec::new());
    let mut byte = [0u8; 1];
    loop {
        let left = until.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        match hear(conn, &mut byte, left) {
            Heard::Closed => return None,
            Heard::Nothing => {}
            Heard::Bytes(_) if byte[0] == b'\n' => return Some(line),
            Heard::Bytes(_) if line.len() >= most => return None,
            Heard::Bytes(_) => line.push(byte[0]),
        }
    }
}

/// The answer a call gets from a process in no session Chord started.
fn refused() -> Answer {
    Answer {
        content: None,
        error: Some(crate::secrets::NO_SESSION.to_string()),
    }
}

/// Answers one tool server: settles its session from the process at the
/// other end before reading anything, reads its call, hands it to the
/// secrets, and writes the answer. Anything more it writes, or its end
/// closing, cancels the call.
fn client(secrets: &Arc<Secrets>, conn: Conn, peer: Option<Peer>) {
    let session = peer.as_ref().and_then(|peer| secrets.session_of(peer));
    let answer = match session {
        None => refused(),
        Some(session) => match read_line(&conn, Instant::now() + CALL_WITHIN, CALL_MOST) {
            None => return,
            Some(line) => answer(secrets, &conn, &session, &line),
        },
    };
    let mut out = serde_json::to_vec(&answer).unwrap_or_default();
    out.push(b'\n');
    let mut conn = conn;
    let _ = conn.write_all(&out);
    let _ = conn.flush();
    #[cfg(unix)]
    let _ = conn.shutdown(std::net::Shutdown::Both);
}

/// The answer to the call `line` from the session `session`, cancelled
/// where the tool server writes more or closes its end first.
fn answer(secrets: &Arc<Secrets>, conn: &Conn, session: &str, line: &[u8]) -> Answer {
    let Ok(call) = serde_json::from_slice::<Call>(line) else {
        return Answer {
            content: None,
            error: Some("Chord could not read the secret call.".to_string()),
        };
    };
    let id = uuid::Uuid::new_v4().to_string();
    let answered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(watch) = conn.try_clone() {
        let (secrets, id, answered) = (Arc::clone(secrets), id.clone(), Arc::clone(&answered));
        std::thread::spawn(move || {
            let mut heard = [0u8; 64];
            while !answered.load(std::sync::atomic::Ordering::SeqCst) {
                match hear(&watch, &mut heard, WATCH_EVERY) {
                    Heard::Nothing => {}
                    Heard::Bytes(_) | Heard::Closed => {
                        secrets.cancel(&id);
                        return;
                    }
                }
            }
        });
    }
    let answer = secrets.call(Some(session), &id, &call);
    answered.store(true, std::sync::atomic::Ordering::SeqCst);
    answer
}

/// Windows' named pipes, which tell the core the process id of the client
/// at the other end.
#[cfg(windows)]
mod pipe {
    use std::os::windows::io::FromRawHandle;
    use std::sync::Arc;

    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
        TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId,
        GetNamedPipeServerProcessId, PeekNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::Peer;
    use crate::secrets::Secrets;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// This process's user's SID, as a string.
    fn own_sid() -> Option<String> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: the pseudo handle of this process needs no closing, and
        // `token` is valid to write.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut size = 0u32;
        // SAFETY: asking for the size with no buffer.
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
        let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
        // SAFETY: `buffer` holds at least `size` bytes, aligned for
        // TOKEN_USER.
        let got = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        };
        // SAFETY: the token is open and not used again.
        unsafe { CloseHandle(token) };
        if got == 0 {
            return None;
        }
        // SAFETY: the call filled the buffer with a TOKEN_USER.
        let user = unsafe { &*(buffer.as_ptr() as *const TOKEN_USER) };
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: the SID is valid while `buffer` lives, and `text` is
        // valid to write.
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
            return None;
        }
        // SAFETY: `text` is a nul-terminated string the call allocated.
        let length = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
        // SAFETY: `length` characters are there to read.
        let sid = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        // SAFETY: allocated by the call with LocalAlloc.
        unsafe { LocalFree(text.cast()) };
        Some(sid)
    }

    /// A security descriptor that lets this process's user alone open or
    /// add to the pipe, and nobody else at all.
    struct OwnOnly(PSECURITY_DESCRIPTOR);

    // SAFETY: the descriptor is only read once made, and freed once.
    unsafe impl Send for OwnOnly {}

    impl OwnOnly {
        fn new() -> Option<OwnOnly> {
            let sddl = wide(&format!("D:P(A;;GA;;;{})", own_sid()?));
            let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            // SAFETY: `sddl` is nul-terminated and `descriptor` valid to
            // write.
            let made = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    std::ptr::null_mut(),
                )
            };
            (made != 0).then_some(OwnOnly(descriptor))
        }

        fn attributes(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.0,
                bInheritHandle: 0,
            }
        }
    }

    impl Drop for OwnOnly {
        fn drop(&mut self) {
            // SAFETY: allocated with LocalAlloc by the conversion.
            unsafe { LocalFree(self.0.cast()) };
        }
    }

    /// The process id of the server at the other end of the pipe `file`.
    pub(super) fn served_by(file: &std::fs::File) -> Option<u32> {
        let mut pid = 0u32;
        // SAFETY: the handle is an open pipe and `pid` valid to write.
        (unsafe { GetNamedPipeServerProcessId(file.as_raw_handle() as HANDLE, &mut pid) } != 0)
            .then_some(pid)
    }

    /// How many bytes the pipe `file` holds to read, without waiting;
    /// None where the other end has closed or the pipe failed.
    pub(super) fn available(file: &std::fs::File) -> Option<u32> {
        let mut there = 0u32;
        // SAFETY: the handle is an open pipe; no buffer is passed, and
        // `there` is valid to write.
        let peeked = unsafe {
            PeekNamedPipe(
                file.as_raw_handle() as HANDLE,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut there,
                std::ptr::null_mut(),
            )
        };
        (peeked != 0).then_some(there)
    }

    /// A new instance of the pipe `name`, the first of them where `first`,
    /// which fails where another process holds the name already.
    fn instance(name: &[u16], first: bool, own: &OwnOnly) -> Option<HANDLE> {
        let flags = if first {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };
        let attributes = own.attributes();
        // SAFETY: `name` is a nul-terminated UTF-16 string and the
        // attributes point at a descriptor, both outliving the call.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                &attributes,
            )
        };
        (handle != INVALID_HANDLE_VALUE).then_some(handle)
    }

    pub(super) fn serve(text: &str, secrets: Arc<Secrets>) -> Result<(), String> {
        let name = wide(text);
        let own = OwnOnly::new().ok_or_else(|| format!("could not secure the pipe {text}"))?;
        let first =
            instance(&name, true, &own).ok_or_else(|| format!("could not open the pipe {text}"))?;
        // A handle is an address-sized integer, sent to the thread as one.
        let first = first as usize;
        std::thread::spawn(move || {
            let mut next = Some(first as HANDLE);
            loop {
                let handle = match next.take().or_else(|| instance(&name, false, &own)) {
                    Some(handle) => handle,
                    None => {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        continue;
                    }
                };
                // SAFETY: `handle` is a pipe instance this thread owns.
                let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } != 0
                    || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
                if !connected {
                    // SAFETY: as above; it is not used again.
                    unsafe { CloseHandle(handle) };
                    continue;
                }
                let mut pid = 0u32;
                // SAFETY: `handle` is a connected pipe and `pid` is valid.
                let peer = (unsafe { GetNamedPipeClientProcessId(handle, &mut pid) } != 0)
                    .then(|| Peer::now(pid))
                    .flatten();
                // SAFETY: the file takes over the handle, which nothing
                // else closes.
                let file = unsafe { std::fs::File::from_raw_handle(handle as _) };
                let secrets = Arc::clone(&secrets);
                std::thread::spawn(move || super::client(&secrets, file, peer));
            }
        });
        Ok(())
    }

    /// The pipe `name` opened, waiting a little while every instance is
    /// busy; None where no core listens on it.
    pub(super) fn open(name: &str) -> Option<std::fs::File> {
        for _ in 0..50 {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(name)
            {
                Ok(file) => return Some(file),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(_) => return None,
            }
        }
        None
    }
}

/// Runs `test` on a thread of its own and fails where it has not come back
/// within `most`, so a channel that never answers fails its test rather
/// than hanging the run.
#[cfg(test)]
pub(crate) fn within<T: Send + 'static>(
    most: Duration,
    test: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (done, came) = std::sync::mpsc::channel();
    let running = std::thread::spawn(move || {
        let _ = done.send(test());
    });
    match came.recv_timeout(most) {
        Ok(value) => value,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => match running.join() {
            Err(panic) => std::panic::resume_unwind(panic),
            Ok(()) => unreachable!("the test sent nothing and did not panic"),
        },
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test did not finish within {most:?}")
        }
    }
}

#[cfg(test)]
#[path = "secret_channel_tests.rs"]
mod tests;
