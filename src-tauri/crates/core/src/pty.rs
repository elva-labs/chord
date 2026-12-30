//! PTY sessions: spawning them, carrying their output, and ending them.
//!
//! Output goes to whoever spawned the session through an [`Output`], one per
//! session: a stream, raw bytes, ordered. Lifecycle, which is to say the end
//! of a session, goes through the [`Sink`] as an event.
//!
//! Bytes go out raw rather than as a string. A read can land in the middle of
//! a UTF-8 sequence, and xterm.js has a decoder that handles exactly that.
//! Decoding here would mean writing a second one.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;

use crate::events::{self, Output, Sink};

/// 64 KiB: comfortably more than a full-screen redraw, so a busy TUI is read
/// in a handful of syscalls rather than hundreds.
const READ_BUFFER: usize = 64 * 1024;

pub use chord_link::protocol::SESSION_ENDED;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionEnded {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    pub id: String,
    /// None when the process was killed by a signal.
    pub code: Option<i32>,
    /// A clean exit is code 0. Anything else is a crash as far as the pane is
    /// concerned, and it says so rather than quietly clearing itself.
    pub clean: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<crate::caller::By>,
}

struct Session {
    stop_requested: Arc<AtomicBool>,
    stopped_by: Option<Option<crate::caller::By>>,
    moving: bool,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    /// The child's pid, for asking the OS where it is working.
    pid: Option<u32>,
    /// The child has ended and is about to be reaped: its pid names it no
    /// longer as the harness of a session.
    ended: bool,
    /// Whether the child is the user's shell, as in the terminal panel,
    /// rather than an agent or a command started on its own.
    shell: bool,
    token: Option<String>,
    /// The last moment the child wrote output or was written to, or its
    /// start where neither has happened.
    active: Arc<Mutex<Instant>>,
}

/// What the idle limit reads of a pty: whether it is the user's shell,
/// whether that shell is at its prompt, which is when the shell itself is
/// the terminal's foreground process group, and the last moment anything
/// went through it either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub id: String,
    pub shell: bool,
    pub at_prompt: bool,
    pub active: Instant,
}

#[derive(Default)]
pub struct Sessions {
    inner: Mutex<HashMap<String, Session>>,
    /// Told each time a pty goes.
    gone: Condvar,
}

impl Sessions {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub(crate) fn freeze(
        &self,
        id: &str,
        save: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock().expect("sessions lock");
        let session = guard.get_mut(id).ok_or("no such session")?;
        save()?;
        session.moving = true;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.inner.lock().expect("sessions lock").len()
    }

    /// Whether a pty is still here: it goes when its process ends or is
    /// killed.
    pub fn holds(&self, id: &str) -> bool {
        self.inner.lock().expect("sessions lock").contains_key(id)
    }

    /// A terminal agent keeps its token until its process ends.
    pub(crate) fn bind_token(&self, id: &str, token: &str) {
        if let Some(session) = self.inner.lock().expect("sessions lock").get_mut(id) {
            session.token = Some(token.to_string());
        }
    }

    pub(crate) fn holding(&self, token: &str) -> Option<String> {
        self.inner
            .lock()
            .expect("sessions lock")
            .iter()
            .find(|(_, session)| !session.ended && session.token.as_deref() == Some(token))
            .map(|(id, _)| id.clone())
    }

    /// Marks a pty as the user's shell.
    pub fn mark_shell(&self, id: &str) {
        if let Some(session) = self.inner.lock().expect("sessions lock").get_mut(id) {
            session.shell = true;
        }
    }

    /// Every pty here, each with whether it is a shell at its prompt and
    /// when it was last active.
    pub fn standings(&self) -> Vec<Standing> {
        self.inner
            .lock()
            .expect("sessions lock")
            .iter()
            .map(|(id, session)| Standing {
                id: id.clone(),
                shell: session.shell,
                at_prompt: session.shell && at_prompt(session),
                active: *session.active.lock().expect("active lock"),
            })
            .collect()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn wait_until_gone(&self, id: &str) {
        let (sessions, _) = self
            .gone
            .wait_timeout_while(
                self.inner.lock().expect("sessions lock"),
                Duration::from_secs(30),
                |sessions| sessions.contains_key(id),
            )
            .expect("sessions lock");
        assert!(!sessions.contains_key(id), "terminal {id} did not exit");
    }

    /// The ids of every pty here.
    pub fn ids(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("sessions lock")
            .keys()
            .cloned()
            .collect()
    }
}

/// Whether the child is the terminal's foreground process group, so that
/// nothing it started has the terminal. Where the OS will not say, it is
/// taken as busy.
#[cfg(unix)]
fn at_prompt(session: &Session) -> bool {
    match (session.master.process_group_leader(), session.pid) {
        (Some(leader), Some(pid)) => u32::try_from(leader).is_ok_and(|leader| leader == pid),
        _ => false,
    }
}

#[cfg(not(unix))]
fn at_prompt(_: &Session) -> bool {
    false
}

fn next_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    format!("pty-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// Starts a process in a pty. The output is made once the id is known, so
/// whoever carries the bytes can label them. `held` lives as long as the
/// process does, and goes once it has ended: what the session needs on disk
/// while it runs, and nothing after.
pub fn spawn(
    sink: Arc<dyn Sink>,
    sessions: Arc<Sessions>,
    command: CommandBuilder,
    size: PtySize,
    make_output: impl FnOnce(&str) -> Output,
    held: impl Send + 'static,
) -> Result<String, String> {
    spawn_with_exit(sink, sessions, command, size, make_output, held, |_| {})
}

/// Runs `exited` before the terminal is released for a new run.
pub(crate) fn spawn_with_exit(
    sink: Arc<dyn Sink>,
    sessions: Arc<Sessions>,
    command: CommandBuilder,
    size: PtySize,
    make_output: impl FnOnce(&str) -> Output,
    held: impl Send + 'static,
    exited: impl FnOnce(Option<i32>) + Send + 'static,
) -> Result<String, String> {
    let pair = native_pty_system()
        .openpty(size)
        .map_err(|e| format!("could not open a pty: {e}"))?;

    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| format!("could not start the process: {e}"))?;

    // The slave is the child's end. Holding it open here would keep the pty
    // alive after the agent exits, and the reader below would never see EOF.
    drop(pair.slave);

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("could not read from the pty: {e}"))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|e| format!("could not write to the pty: {e}"))?;
    let killer = child.clone_killer();
    let pid = child.process_id();

    let id = next_id();
    let mut output = make_output(&id);
    let stop_requested = Arc::new(AtomicBool::new(false));
    sink.pty_stop_flag(&id, &stop_requested);
    // The reader holds this for as long as it reads, so the end of the
    // session can wait for the last of the output to have gone out first.
    let (reading, read_done) = std::sync::mpsc::channel::<()>();
    let active = Arc::new(Mutex::new(Instant::now()));

    sessions.inner.lock().expect("sessions lock").insert(
        id.clone(),
        Session {
            master: pair.master,
            writer,
            killer,
            pid,
            ended: false,
            stopped_by: None,
            stop_requested,
            active: Arc::clone(&active),
            shell: false,
            token: None,
            moving: false,
        },
    );

    std::thread::spawn({
        let mut reader = reader;
        move || {
            let _reading = reading;
            let mut buffer = vec![0u8; READ_BUFFER];
            loop {
                match reader.read(&mut buffer) {
                    // EOF: the agent closed its end.
                    Ok(0) => break,
                    Ok(n) => {
                        *active.lock().expect("active lock") = Instant::now();
                        if !output(&buffer[..n]) {
                            // The listener is gone. Nothing left to deliver to.
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
    });

    std::thread::spawn({
        let id = id.clone();
        let sessions = Arc::clone(&sessions);
        move || {
            // The harness's pid leaves the session before the child is
            // reaped, while no other process can have been given it.
            #[cfg(unix)]
            if let Some(pid) = pid {
                let _ = crate::secret_channel::ended(pid, true);
            }
            #[cfg(not(unix))]
            let status = child.wait();
            if let Some(session) = sessions.inner.lock().expect("sessions lock").get_mut(&id) {
                session.ended = true;
            }
            #[cfg(unix)]
            let status = child.wait();
            // On Windows the handle keeps the pid until here.
            drop(child);
            drop(held);
            // Bounded: a grandchild that kept the pty open would otherwise
            // hold the end back for as long as it lived.
            let _ = read_done.recv_timeout(std::time::Duration::from_secs(2));
            let (code, clean) = match status {
                Ok(status) => {
                    let code = status.exit_code();
                    (Some(code as i32), code == 0)
                }
                Err(_) => (None, false),
            };

            exited(code);
            let by = sessions
                .inner
                .lock()
                .expect("sessions lock")
                .remove(&id)
                .and_then(|session| session.stopped_by);
            sessions.gone.notify_all();

            events::emit(
                &sink,
                SESSION_ENDED,
                &SessionEnded {
                    id,
                    code,
                    clean,
                    stopped: by.is_some(),
                    by: by.flatten(),
                },
            );
        }
    });

    Ok(id)
}

pub fn write(sessions: &Sessions, id: &str, data: &[u8]) -> Result<(), String> {
    let mut guard = sessions.inner.lock().expect("sessions lock");
    let session = guard.get_mut(id).ok_or("no such session")?;
    if session.moving {
        return Err("This session is moving.".into());
    }
    *session.active.lock().expect("active lock") = Instant::now();
    session
        .writer
        .write_all(data)
        .map_err(|e| format!("could not write to the agent: {e}"))?;
    session
        .writer
        .flush()
        .map_err(|e| format!("could not flush to the agent: {e}"))
}

pub fn resize(sessions: &Sessions, id: &str, size: PtySize) -> Result<(), String> {
    let guard = sessions.inner.lock().expect("sessions lock");
    let session = guard.get(id).ok_or("no such session")?;
    session
        .master
        .resize(size)
        .map_err(|e| format!("could not resize the agent: {e}"))
}

/// The directory the process is working in, or None when the OS will not say.
/// A session that has ended is an error, like any other unknown id.
pub fn cwd(sessions: &Sessions, id: &str) -> Result<Option<String>, String> {
    let guard = sessions.inner.lock().expect("sessions lock");
    let session = guard.get(id).ok_or("no such session")?;
    Ok(session
        .pid
        .and_then(crate::cwd::of_process)
        .map(|path| path.to_string_lossy().to_string()))
}

/// The pid of the session's harness while it runs, which a secret call's
/// process must descend from: none once it has ended, before it is reaped.
pub fn harness_pid(sessions: &Sessions, id: &str) -> Option<u32> {
    let guard = sessions.inner.lock().expect("sessions lock");
    let session = guard.get(id)?;
    session.pid.filter(|_| !session.ended)
}

/// The child's pid, for listing what runs under it.
pub fn pid(sessions: &Sessions, id: &str) -> Result<Option<u32>, String> {
    let guard = sessions.inner.lock().expect("sessions lock");
    let session = guard.get(id).ok_or("no such session")?;
    Ok(session.pid)
}

/// Hangs up on each of `ids` and waits up to `grace` for them to go. One
/// still there then, which ignored the hangup, is killed outright with its
/// process group and the terminal's foreground group.
pub fn end(sessions: &Sessions, ids: &[String], grace: Duration) {
    for id in ids {
        let _ = kill(sessions, id);
    }
    wait_for_end(sessions, ids, grace);
}

#[cfg(unix)]
pub(crate) fn expire(sessions: &Sessions, id: &str, grace: Duration) {
    let _ = hang_up(sessions, id, false);
    wait_for_end(sessions, &[id.to_owned()], grace);
}

fn wait_for_end(sessions: &Sessions, ids: &[String], grace: Duration) {
    let until = Instant::now() + grace;
    let mut guard = sessions.inner.lock().expect("sessions lock");
    loop {
        let left: Vec<&String> = ids.iter().filter(|id| guard.contains_key(*id)).collect();
        if left.is_empty() {
            return;
        }
        let now = Instant::now();
        if now >= until {
            for id in left {
                if let Some(session) = guard.get_mut(id) {
                    kill_outright(session);
                }
            }
            return;
        }
        guard = sessions
            .gone
            .wait_timeout(guard, until - now)
            .expect("sessions lock")
            .0;
    }
}

#[cfg(unix)]
fn kill_outright(session: &mut Session) {
    let groups = [
        session.pid.and_then(|pid| i32::try_from(pid).ok()),
        session.master.process_group_leader(),
    ];
    for group in groups.into_iter().flatten().filter(|group| *group > 1) {
        // SAFETY: killpg has no memory preconditions; a group already gone
        // is an error that is of no interest here.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn kill_outright(session: &mut Session) {
    let _ = session.killer.kill();
}

/// The window knows the terminal's hook state. Input or output since
/// its quiet interval began vetoes the close under the write lock.
pub(crate) fn kill_idle(sessions: &Sessions, id: &str) -> bool {
    let mut guard = sessions.inner.lock().expect("sessions lock");
    let Some(session) = guard.get_mut(id) else {
        return false;
    };
    let active = session.active.lock().expect("active lock");
    !session.ended
        && !session.moving
        && active.elapsed().as_secs() >= 12 * 3600
        && session.killer.kill().is_ok()
}

pub fn kill(sessions: &Sessions, id: &str) -> Result<(), String> {
    hang_up(sessions, id, true)
}

fn hang_up(sessions: &Sessions, id: &str, requested: bool) -> Result<(), String> {
    let mut guard = sessions.inner.lock().expect("sessions lock");
    let session = guard.get_mut(id).ok_or("no such session")?;
    let stopping = requested && !session.ended && session.stopped_by.is_none();
    if stopping {
        session.stop_requested.store(true, Ordering::Release);
    }
    if let Err(error) = session.killer.kill() {
        if stopping {
            session.stop_requested.store(false, Ordering::Release);
        }
        return Err(format!("could not stop the agent: {error}"));
    }
    if stopping {
        session.stopped_by = Some(crate::caller::current());
    }
    Ok(())
    // The entry is removed by the waiter thread once the process actually goes,
    // so a kill and a natural exit take the same path out.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique() {
        let a = next_id();
        let b = next_id();
        assert_ne!(a, b);
        assert!(a.starts_with("pty-"));
    }

    #[test]
    fn a_fresh_registry_is_empty() {
        assert_eq!(Sessions::default().len(), 0);
    }

    #[test]
    fn writing_to_an_unknown_session_is_an_error_not_a_panic() {
        let sessions = Sessions::default();
        assert!(write(&sessions, "pty-nope", b"hello").is_err());
    }

    #[test]
    fn resizing_an_unknown_session_is_an_error_not_a_panic() {
        let sessions = Sessions::default();
        let size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        assert!(resize(&sessions, "pty-nope", size).is_err());
    }

    #[test]
    fn asking_where_an_unknown_session_is_is_an_error_not_a_panic() {
        let sessions = Sessions::default();
        assert!(cwd(&sessions, "pty-nope").is_err());
    }

    #[test]
    fn killing_an_unknown_session_is_an_error_not_a_panic() {
        let sessions = Sessions::default();
        assert!(kill(&sessions, "pty-nope").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_harness_that_has_ended_names_no_session_before_it_is_reaped() {
        let sessions = Arc::new(Sessions::default());
        let sink = Arc::new(crate::events::testing::Recorder::default());
        // The reader is held in its output, so the session stays in the
        // table after its harness ends, for up to the waiter's bound.
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", "echo started; sleep 0.5; exit 0"]);
        let size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        let id = spawn(
            sink,
            Arc::clone(&sessions),
            command,
            size,
            |_| {
                Box::new(|_: &[u8]| {
                    std::thread::sleep(Duration::from_secs(3));
                    true
                })
            },
            (),
        )
        .unwrap();
        let harness = pid(&sessions, &id).unwrap().unwrap();
        assert_eq!(harness_pid(&sessions, &id), Some(harness));
        // Once the harness is reaped its pid could be given to another
        // process: by then the session no longer names it.
        let until = Instant::now() + Duration::from_secs(5);
        while crate::secret_channel::ended(harness, false).is_ok() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            crate::secret_channel::ended(harness, false).is_err(),
            "reaped"
        );
        assert_eq!(
            pid(&sessions, &id).unwrap(),
            Some(harness),
            "still in the table"
        );
        assert_eq!(harness_pid(&sessions, &id), None);
    }

    #[test]
    fn a_clean_exit_is_code_zero() {
        let ended = SessionEnded {
            stopped: false,
            id: "pty-1".into(),
            code: Some(0),
            clean: true,
            by: None,
        };
        let json = serde_json::to_value(&ended).unwrap();
        assert_eq!(json["clean"], true);
        assert_eq!(json["code"], 0);
    }
}
