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
//! started. The session is the one that harness runs: a call cannot name
//! another. A call is one line in and one answer line out. Anything the
//! tool server writes after its call, or the channel closing, ends the
//! call: an ask closes its card and a command is stopped.

use std::io::{Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;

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

/// One end of the channel.
#[cfg(unix)]
pub type Conn = std::os::unix::net::UnixStream;
#[cfg(windows)]
pub type Conn = std::fs::File;

/// `pid` and the process ids above it, nearest first, as far as they are
/// known.
pub fn ancestors(pid: u32) -> Vec<u32> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut line = vec![pid];
    let Ok(mut system) = System::new() else {
        return line;
    };
    let mut at = pid;
    while line.len() < 128 {
        let here = Pid::from_u32(at);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[here]),
            false,
            ProcessRefreshKind::nothing(),
        );
        let Some(parent) = system
            .process(here)
            .and_then(|process| process.parent())
            .map(|parent| parent.as_u32())
        else {
            break;
        };
        if parent == 0 || line.contains(&parent) {
            break;
        }
        line.push(parent);
        at = parent;
    }
    line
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

/// The pipe the core with process id `core` listens on.
#[cfg(windows)]
pub fn pipe_name(core: u32) -> String {
    format!(r"\\.\pipe\chord-secrets-{core}")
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
                let peer = crate::daemon::peer_pid(&stream).ok();
                let secrets = Arc::clone(&secrets);
                std::thread::spawn(move || client(&secrets, stream, peer));
            }
        });
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = home;
        pipe::serve(secrets)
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
/// process above this one with a channel open. Where none is, the process
/// runs in no session Chord started.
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
            if let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) {
                return Ok(stream);
            }
        }
        #[cfg(windows)]
        {
            let _ = home;
            if let Some(file) = pipe::open(&pipe_name(pid)) {
                return Ok(file);
            }
        }
    }
    Err(crate::secrets::NO_SESSION.to_string())
}

/// Reads one line of at most [`CALL_MOST`] bytes a byte at a time, so
/// nothing past it is taken from the channel.
fn read_line(mut conn: &Conn) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match conn.read(&mut byte) {
            Ok(0) => return None,
            Ok(_) if byte[0] == b'\n' => return Some(line),
            Ok(_) if line.len() >= CALL_MOST => return None,
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Answers one tool server: reads its call, hands it to the secrets with
/// the process at the other end, and writes the answer. Anything more it
/// writes, or its end closing, cancels the call.
fn client(secrets: &Arc<Secrets>, conn: Conn, peer: Option<u32>) {
    #[cfg(unix)]
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(line) = read_line(&conn) else { return };
    #[cfg(unix)]
    let _ = conn.set_read_timeout(None);
    let answer = match serde_json::from_slice::<Call>(&line) {
        Err(_) => Answer {
            content: None,
            error: Some("Chord could not read the secret call.".to_string()),
        },
        Ok(call) => {
            let id = uuid::Uuid::new_v4().to_string();
            if let Ok(watch) = conn.try_clone() {
                let (secrets, id) = (Arc::clone(secrets), id.clone());
                std::thread::spawn(move || {
                    let mut heard = [0u8; 64];
                    let _ = (&watch).read(&mut heard);
                    secrets.cancel(&id);
                });
            }
            secrets.call(peer, &id, &call)
        }
    };
    let mut out = serde_json::to_vec(&answer).unwrap_or_default();
    out.push(b'\n');
    let mut conn = conn;
    let _ = conn.write_all(&out);
    let _ = conn.flush();
    #[cfg(unix)]
    let _ = conn.shutdown(std::net::Shutdown::Both);
}

/// Windows' named pipes, which tell the core the process id of the client
/// at the other end.
#[cfg(windows)]
mod pipe {
    use std::os::windows::io::FromRawHandle;
    use std::sync::Arc;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    use crate::secrets::Secrets;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A new instance of the pipe `name`, the first of them where `first`,
    /// which fails where another process holds the name already.
    fn instance(name: &[u16], first: bool) -> Option<HANDLE> {
        let flags = if first {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };
        // SAFETY: `name` is a nul-terminated UTF-16 string that outlives
        // the call, and no security attributes are passed.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        (handle != INVALID_HANDLE_VALUE).then_some(handle)
    }

    pub(super) fn serve(secrets: Arc<Secrets>) -> Result<(), String> {
        let text = super::pipe_name(std::process::id());
        let name = wide(&text);
        let first =
            instance(&name, true).ok_or_else(|| format!("could not open the pipe {text}"))?;
        // A handle is an address-sized integer, sent to the thread as one.
        let first = first as usize;
        std::thread::spawn(move || {
            let mut next = Some(first as HANDLE);
            loop {
                let handle = match next.take().or_else(|| instance(&name, false)) {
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
                let peer =
                    (unsafe { GetNamedPipeClientProcessId(handle, &mut pid) } != 0).then_some(pid);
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

#[cfg(test)]
#[path = "secret_channel_tests.rs"]
mod tests;
