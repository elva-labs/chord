//! An agent's process started to answer a question or two and ended once
//! it has.
//!
//! Some of what the workbench reads needs no session of the agent's
//! running: a Codex thread's history, an account's limits. For each read
//! the agent's binary is started on its own, in a process group of its
//! own, with its errors dropped unless they are asked for. Its output is
//! read a line at a time on a thread of its own, and every wait on it is
//! held to one deadline for the whole read. Once it is dropped, its input
//! is closed, which ends it, and whatever is left in its group is killed a
//! little later, Codex or Claude Code too if it has not ended by then,
//! without anyone waiting for that.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::integrated::kill_tree;

/// The longest line read. A longer one is passed over without being held.
fn line_keep() -> usize {
    // Fixture processes can exercise overflow with small samples. Live
    // harnesses need room for the same model catalogs the app reads.
    #[cfg(test)]
    if !crate::scratch::runs_the_users_own() {
        return 64 * 1024;
    }
    32 * 1024 * 1024
}
/// How much of the start of a line too long to read is kept, to tell
/// which request it answers.
const HEAD_KEEP: usize = 64;
/// How long the process has to end once its input is closed, before it is
/// killed.
const END_GRACE: Duration = Duration::from_secs(2);

/// A line of the process's output: whole, or too long to read, with the id
/// of the request it answers where its start names one.
pub(crate) enum Line {
    Whole(String),
    Long(Option<i64>),
}

/// Why no line came.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Gone {
    /// The deadline passed.
    Late,
    /// The process ended, or closed its output.
    Ended,
}

/// Set once nobody waits for a read any longer. Every wait of the read then
/// ends as if its deadline had passed, and its process is killed at once.
pub(crate) type Cancel = Arc<AtomicBool>;

/// How soon a wait notices that it was cancelled.
const CANCEL_LOOK: Duration = Duration::from_millis(20);

/// A process started for one read, ended when it is dropped.
pub(crate) struct ShortLived {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Receiver<Line>,
    deadline: Instant,
    cancel: Option<Cancel>,
}

impl ShortLived {
    /// Starts `command` with its input and output piped to this side and
    /// its errors dropped, in a process group of its own. Every wait on it
    /// ends by `deadline`. `answered` names the request a line too long to
    /// read answers, from the start of that line.
    pub(crate) fn start(
        command: Command,
        deadline: Instant,
        answered: fn(&[u8]) -> Option<i64>,
    ) -> Result<Self, String> {
        Self::spawn(command, deadline, answered, false, None, line_keep())
    }

    /// As [`ShortLived::start`], with the lines of its errors read as well,
    /// among those of its output, for a process that says only there what
    /// keeps it from answering.
    pub(crate) fn start_with_errors(command: Command, deadline: Instant) -> Result<Self, String> {
        Self::spawn(command, deadline, |_| None, true, None, line_keep())
    }

    /// One-shot reviews consume each stream to EOF, including an unterminated
    /// last line. An oversized or unreadable stream invalidates the review.
    pub(crate) fn review(
        command: Command,
        deadline: Instant,
        errors: bool,
        limit: usize,
    ) -> Result<Self, String> {
        Self::spawn(
            command,
            deadline,
            |_| None,
            errors,
            Some(limit),
            line_keep(),
        )
    }

    fn spawn(
        mut command: Command,
        deadline: Instant,
        answered: fn(&[u8]) -> Option<i64>,
        errors: bool,
        limit: Option<usize>,
        line_limit: usize,
    ) -> Result<Self, String> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if errors {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(all(test, unix))]
        if !errors {
            testing::observe(&mut command);
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
            (Some(stdin), Some(stdout)) => (stdin, stdout),
            _ => {
                kill_tree(&mut child);
                let _ = child.wait();
                return Err("its input or output could not be opened".into());
            }
        };
        let (sender, lines) = mpsc::channel();
        if let Some(stderr) = child.stderr.take() {
            let sender = sender.clone();
            std::thread::spawn(move || read_lines(stderr, &sender, answered, limit, line_limit));
        }
        std::thread::spawn(move || read_lines(stdout, &sender, answered, limit, line_limit));
        Ok(Self {
            child: Some(child),
            stdin: Some(stdin),
            lines,
            deadline,
            cancel: None,
        })
    }

    /// Ends every wait from here on once `cancel` is set.
    pub(crate) fn cancelled_by(mut self, cancel: Option<Cancel>) -> Self {
        self.cancel = cancel;
        self
    }

    /// Lets a process kept between reads be waited on for the next one.
    pub(crate) fn wait_until(&mut self, deadline: Instant, cancel: Option<Cancel>) {
        self.deadline = deadline;
        self.cancel = cancel;
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::SeqCst))
    }

    /// Waits on `from` until `deadline`, or until the read is cancelled.
    fn hear<T>(&self, from: &Receiver<T>, deadline: Instant) -> Result<T, RecvTimeoutError> {
        loop {
            if self.cancelled() {
                return Err(RecvTimeoutError::Timeout);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let look = if self.cancel.is_some() {
                left.min(CANCEL_LOOK)
            } else {
                left
            };
            match from.recv_timeout(look) {
                Err(RecvTimeoutError::Timeout) if look < left => {}
                heard => return heard,
            }
        }
    }

    /// Keeps the pipe open for the next RPC without letting a stalled
    /// reader hold the caller beyond the shared deadline.
    pub(crate) fn write_until(&mut self, line: String) -> Result<(), Gone> {
        let mut stdin = self.stdin.take().ok_or(Gone::Ended)?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if writeln!(stdin, "{line}").is_ok() {
                let _ = tx.send(stdin);
            }
        });
        self.stdin = Some(self.hear(&rx, self.deadline).map_err(|error| match error {
            RecvTimeoutError::Timeout => Gone::Late,
            RecvTimeoutError::Disconnected => Gone::Ended,
        })?);
        Ok(())
    }

    pub(crate) fn acp_review(command: Command, deadline: Instant) -> Result<Self, String> {
        Self::spawn(command, deadline, |_| None, false, None, 512 * 1024)
    }

    /// Probe output is usable only after a successful exit.
    pub(crate) fn probe(
        command: Command,
        deadline: Instant,
        cancel: Option<Cancel>,
    ) -> Result<String, String> {
        if Instant::now() >= deadline
            || cancel
                .as_ref()
                .is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst))
        {
            return Err("probe timed out".into());
        }
        let mut process = Self::review(command, deadline, false, 1024 * 1024)?.cancelled_by(cancel);
        process.close_input();
        let mut text = String::new();
        loop {
            match process.next() {
                Ok(Line::Whole(line)) => {
                    text.push_str(&line);
                    text.push('\n');
                }
                Err(Gone::Ended) => break,
                _ => {
                    process.abort();
                    return Err("invalid or timed out probe output".into());
                }
            }
        }
        let child = process.child.as_mut().unwrap();
        while !ended(child) {
            if Instant::now() >= deadline {
                process.abort();
                return Err("probe timed out".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut child = process.child.take().unwrap();
        #[cfg(unix)]
        kill_tree(&mut child);
        if child.wait().is_ok_and(|status| status.success()) {
            Ok(text)
        } else {
            Err("OpenCode isolation probe failed".into())
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn take_test_output(&mut self) -> Receiver<Line> {
        std::mem::replace(&mut self.lines, mpsc::channel().1)
    }

    pub(crate) fn abort(&mut self) {
        if let Some(mut child) = self.child.take() {
            kill_tree(&mut child);
            let _ = child.wait();
        }
        self.stdin.take();
    }

    /// Writes one line to the process's input.
    pub(crate) fn write(&mut self, line: &str) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("it has ended")?;
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .and_then(|_| stdin.flush())
            .map_err(|e| e.to_string())
    }

    /// Writes `text` to the process's input and closes it, for a process
    /// that reads its input to the end before it answers. The write is
    /// held to the deadline too: one the process does not take in time is
    /// left to a thread of its own, which ends once the process is ended
    /// when this is dropped.
    pub(crate) fn send_input(&mut self, text: &str) -> Result<(), Gone> {
        if self.cancelled() {
            return Err(Gone::Late);
        }
        let Some(mut stdin) = self.stdin.take() else {
            return Err(Gone::Ended);
        };
        let text = text.as_bytes().to_vec();
        let (wrote, written) = mpsc::channel();
        std::thread::spawn(move || {
            let done = stdin.write_all(&text).and_then(|_| stdin.flush());
            drop(stdin);
            let _ = wrote.send(done.is_ok());
        });
        match self.hear(&written, self.deadline) {
            Ok(true) => Ok(()),
            Ok(false) | Err(RecvTimeoutError::Disconnected) => Err(Gone::Ended),
            Err(RecvTimeoutError::Timeout) => Err(Gone::Late),
        }
    }

    /// Closes the process's input, for a process that reads it to its end
    /// before it answers.
    pub(crate) fn close_input(&mut self) {
        self.stdin.take();
    }

    /// The next line of the process's output, waiting for it no later than
    /// the deadline.
    pub(crate) fn next(&mut self) -> Result<Line, Gone> {
        self.next_until(self.deadline)
    }

    pub(crate) fn next_until(&mut self, deadline: Instant) -> Result<Line, Gone> {
        match self.hear(&self.lines, deadline.min(self.deadline)) {
            Ok(line) => Ok(line),
            Err(RecvTimeoutError::Timeout) => Err(Gone::Late),
            Err(RecvTimeoutError::Disconnected) => Err(Gone::Ended),
        }
    }
}

impl Drop for ShortLived {
    /// Closes the process's input, which ends it, then kills whatever is
    /// left in its group, the process too once it has had a little while,
    /// without waiting here for either. The group goes before the process
    /// is reaped, so that its id is still the process's own when it is
    /// signalled.
    fn drop(&mut self) {
        if self.cancelled() {
            self.abort();
            return;
        }
        self.stdin.take();
        let Some(child) = self.child.take() else {
            return;
        };
        std::thread::spawn(move || finish(child));
    }
}

impl ShortLived {
    /// Ends the process as dropping it does, and returns only once it and
    /// whatever is left in its group have ended.
    pub(crate) fn end(mut self) {
        self.stdin.take();
        if let Some(child) = self.child.take() {
            finish(child);
        }
    }
}

/// Gives a process whose input is closed a little while to end, then
/// kills whatever is left in its group and reaps it.
fn finish(mut child: Child) {
    let until = Instant::now() + END_GRACE;
    while !ended(&mut child) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    kill_tree(&mut child);
    let _ = child.wait();
}

/// Whether the process has ended, leaving it unreaped where the system
/// allows, so that what it started can still be reached through its group.
#[cfg(unix)]
pub(crate) fn ended(child: &mut Child) -> bool {
    // SAFETY: a zeroed siginfo is a valid one for waitid to fill, and
    // WNOWAIT leaves the child to be reaped by its wait.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id() as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    result != 0 || unsafe { info.si_pid() } != 0
}

#[cfg(not(unix))]
pub(crate) fn ended(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

/// Hands each line of the output on, past a line too long to hold, which
/// is named by the request its start says it answers.
fn read_lines(
    mut stdout: impl Read,
    lines: &Sender<Line>,
    answered: fn(&[u8]) -> Option<i64>,
    limit: Option<usize>,
    line_limit: usize,
) {
    if let Some(limit) = limit {
        // A control reply can arrive before stdin closes. Bound the entire
        // stream, including framing, and report a bad tail even after a reply.
        let mut input = BufReader::new(stdout.by_ref().take(limit as u64 + 1));
        let mut left = limit;
        loop {
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) => return,
                Ok(n) if n <= left => {
                    left -= n;
                    let text = line.trim();
                    if !text.is_empty() && lines.send(Line::Whole(text.to_owned())).is_err() {
                        return;
                    }
                }
                _ => {
                    let _ = lines.send(Line::Long(None));
                    let _ = std::io::copy(&mut stdout, &mut std::io::sink());
                    return;
                }
            }
        }
    }
    let mut reader = BufReader::new(stdout);
    let mut line: Vec<u8> = Vec::new();
    let mut head: Vec<u8> = Vec::new();
    let mut long = false;
    loop {
        let available = match reader.fill_buf() {
            Ok([]) => break,
            Ok(available) => available,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let end = available.iter().position(|&byte| byte == b'\n');
        let piece = &available[..end.unwrap_or(available.len())];
        if !long && line.len() + piece.len() > line_limit {
            long = true;
            head = line.iter().chain(piece).take(HEAD_KEEP).copied().collect();
            line = Vec::new();
        } else if !long {
            line.extend_from_slice(piece);
        }
        let used = end.map_or(available.len(), |at| at + 1);
        reader.consume(used);
        if end.is_some() {
            let sent = if long {
                lines.send(Line::Long(answered(&head)))
            } else {
                let text = String::from_utf8_lossy(&line).trim().to_string();
                if text.is_empty() {
                    Ok(())
                } else {
                    lines.send(Line::Whole(text))
                }
            };
            if sent.is_err() {
                return;
            }
            line.clear();
            long = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_review_streams_are_drained_and_rejected() {
        let mut input = std::io::Cursor::new(vec![b'x'; 128 * 1024]);
        let (send, recv) = mpsc::channel();
        read_lines(&mut input, &send, |_| None, Some(1024), line_keep());
        assert_eq!(input.position(), 128 * 1024);
        assert!(matches!(recv.try_recv(), Ok(Line::Long(None))));
        assert!(recv.try_recv().is_err());
    }
}

#[cfg(all(test, unix))]
pub(crate) mod testing {
    use super::*;
    use std::cell::RefCell;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    thread_local! {
        static READERS: RefCell<Option<Vec<UnixStream>>> = const { RefCell::new(None) };
    }

    /// The stand-ins and their descendants inherit stderr from spawn until exit.
    pub(super) fn observe(command: &mut Command) {
        READERS.with_borrow_mut(|readers| {
            if let Some(readers) = readers {
                let (reader, writer) = UnixStream::pair().unwrap();
                // macOS refuses a timeout once the other end is closed.
                reader
                    .set_read_timeout(Some(Duration::from_secs(30)))
                    .unwrap();
                command.stderr(OwnedFd::from(writer));
                readers.push(reader);
            }
        });
    }

    /// Wait for every stand-in started by this read to close its last copy.
    pub(crate) fn check_cleanup<T>(read: impl FnOnce() -> T) -> T {
        READERS.set(Some(Vec::new()));
        let result = read();
        let readers = READERS.take().unwrap();
        assert!(!readers.is_empty(), "the read started no process");
        for mut reader in readers {
            std::io::copy(&mut reader, &mut std::io::sink())
                .expect("a stand-in or its child outlived the read");
        }
        result
    }
}
