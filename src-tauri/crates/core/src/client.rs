//! A connection to a core in a process of its own, such as
//! `chord-remote serve`.
//!
//! The connection itself is chord-link's [`Connection`], which a relay
//! session opens as it is. What is here is running a child process as the
//! stream of one: its stdin and stdout carry the lines, and the tail of its
//! stderr is what an error says of why it ended.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub use chord_link::connection::{
    Carried, Connection, Lacking, OnEvent, OnReset, Peer, Said, CLOSED,
};

/// The tail of the process's stderr kept for error messages: what it said
/// is the whole explanation when a connection fails.
const STDERR_KEEP: usize = 4096;

/// How long an explanation waits for the last of stderr once the process is
/// gone. The pipe closes with the process, so this is only ever the gap
/// between one thread seeing the end and another.
const STDERR_GRACE: Duration = Duration::from_millis(500);

/// The tail of what the process wrote to stderr, and whether the pipe has
/// closed: an explanation of a dead connection waits for the close, so the
/// last thing the process said is in it.
#[derive(Default)]
struct Stderr {
    text: Mutex<String>,
    done: Mutex<bool>,
    closed: Condvar,
}

impl Stderr {
    fn said(&self, wait: bool) -> String {
        if wait {
            let done = self.done.lock().expect("stderr lock");
            let _ = self
                .closed
                .wait_timeout_while(done, STDERR_GRACE, |done| !*done)
                .expect("stderr lock");
        }
        self.text.lock().expect("stderr lock").trim().to_string()
    }
}

/// Opening a [`Connection`] over a child process.
pub trait OverProcess: Sized {
    /// Starts the process and the threads that read it. `on_event` gets
    /// every event but a pty's bytes; those go to the attached output.
    fn open(command: &mut Command, on_event: OnEvent) -> Result<Arc<Self>, String>;

    /// Opens the connection again with a new process, where the last one
    /// has gone. Calls made from here go to it; nothing is said to the far
    /// end until the caller's hello.
    fn reopen(self: &Arc<Self>, command: &mut Command) -> Result<(), String>;
}

impl OverProcess for Connection {
    fn open(command: &mut Command, on_event: OnEvent) -> Result<Arc<Self>, String> {
        let connection = Self::unopened(on_event);
        connection.reopen(command)?;
        Ok(connection)
    }

    fn reopen(self: &Arc<Self>, command: &mut Command) -> Result<(), String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start the connection: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let kept = Arc::new(Stderr::default());
        std::thread::spawn({
            let kept = Arc::clone(&kept);
            move || keep_tail(stderr, kept)
        });
        self.reopen_over(
            Box::new(stdout),
            Box::new(stdin),
            Box::new(move || {
                let _ = child.kill();
                let _ = child.wait();
            }),
            Arc::new(move |over| kept.said(over)),
        );
        Ok(())
    }
}

fn keep_tail(mut stderr: impl Read, kept: Arc<Stderr>) {
    let mut buffer = [0u8; 1024];
    loop {
        match stderr.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut text = kept.text.lock().expect("stderr lock");
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                if text.len() > STDERR_KEEP {
                    let cut = text.len() - STDERR_KEEP;
                    let at = text
                        .char_indices()
                        .map(|(i, _)| i)
                        .find(|&i| i >= cut)
                        .unwrap_or(0);
                    text.drain(..at);
                }
            }
        }
    }
    *kept.done.lock().expect("stderr lock") = true;
    kept.closed.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use serde_json::Value;

    #[test]
    fn keeps_only_the_tail_of_stderr() {
        let kept = Arc::new(Stderr::default());
        let long = "x".repeat(STDERR_KEEP + 100) + "end";
        keep_tail(long.as_bytes(), Arc::clone(&kept));
        let text = kept.said(true);
        assert!(text.len() <= STDERR_KEEP);
        assert!(text.ends_with("end"));
    }

    #[cfg(unix)]
    fn gone(connection: &Connection) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while connection.is_alive() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!connection.is_alive());
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_never_speaks_is_not_connected_for_long() {
        let connection = Connection::open(
            Command::new("sh").args(["-c", "echo nope >&2; exit 3"]),
            Box::new(|_, _| {}),
        )
        .unwrap();
        gone(&connection);
        let error = connection.call("ping", Value::Null).unwrap_err();
        assert!(error.contains("nope"), "{error}");
    }

    /// A far end that answers one line with what `answer` prints, then
    /// ends.
    #[cfg(unix)]
    fn once(answer: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", &format!("read -r line; {answer}")]);
        command
    }

    #[cfg(unix)]
    #[test]
    fn opens_again_after_its_process_goes_and_tells_the_owner_once_each_time() {
        let closed = Arc::new(Mutex::new(0));
        let connection = Connection::open(
            &mut once(r#"echo '{"id":1,"result":{"pong":1}}'"#),
            Box::new({
                let closed = Arc::clone(&closed);
                move |event, _| {
                    if event == CLOSED {
                        *closed.lock().unwrap() += 1;
                    }
                }
            }),
        )
        .unwrap();
        assert_eq!(connection.call("ping", Value::Null).unwrap()["pong"], 1);
        gone(&connection);
        connection
            .reopen(&mut once(r#"echo '{"id":2,"result":{"pong":2}}'"#))
            .unwrap();
        assert_eq!(connection.call("ping", Value::Null).unwrap()["pong"], 2);
        gone(&connection);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*closed.lock().unwrap(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn closing_an_opening_leaves_the_one_that_replaced_it() {
        let connection = Connection::open(&mut once("sleep 5"), Box::new(|_, _| {})).unwrap();
        let first = connection.opening();
        connection.reopen(&mut once("sleep 5")).unwrap();
        connection.close_opening(first);
        assert!(connection.is_alive());
        connection.close_opening(connection.opening());
        assert!(!connection.is_alive());
    }
}
