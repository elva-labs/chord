//! Signing an account in to a harness, with the harness's own command,
//! when the user asks for it.
//!
//! The harness's sign-in command runs with the account's directory in the
//! variable that names it, with no terminal and its input closed, in a
//! process group of its own. It opens the browser and ends once the user
//! has signed in there, or given up. The workbench never sees what the
//! user types or what the harness keeps: the harness writes its
//! credentials into the account's directory itself.
//!
//! Once the command ends, the harness's status command says whether the
//! account is signed in now. A sign-in can be cancelled, which ends its
//! process group, and one still running at the limit is ended the same
//! way and fails.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::adapter::{prepare_process, process, Harness};
use crate::env::find_on_path;
use crate::integrated::kill_tree;

/// How long the user has to finish signing in in the browser.
pub const LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long the status command has to answer.
const STATUS_LIMIT: Duration = Duration::from_secs(30);
/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(100);
/// How long the command's last words have to arrive once it has ended.
const LAST_WORDS: Duration = Duration::from_millis(500);

/// How a sign-in ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum Outcome {
    /// The harness says the account is signed in.
    SignedIn,
    /// It did not sign in, for the reason given: the command's last line,
    /// or what the workbench saw.
    Failed { reason: String },
    /// The user cancelled it.
    Cancelled,
}

/// The sign-ins running, each under the id the window chose for it.
pub struct SignIns {
    running: Mutex<HashMap<String, Arc<AtomicBool>>>,
    limit: Duration,
}

impl Default for SignIns {
    fn default() -> Self {
        Self::new(LIMIT)
    }
}

impl SignIns {
    /// Sign-ins that each end as failed once `limit` has passed.
    pub fn new(limit: Duration) -> Self {
        Self {
            running: Mutex::new(HashMap::new()),
            limit,
        }
    }

    /// Runs the harness's sign-in for the account whose directory is
    /// `dir`, the harness's own with none, from `home`, and answers once
    /// it has ended and the harness has said whether the account is
    /// signed in. Fails for a harness with no sign-in command, one not on
    /// the PATH, an id already running, or a command that cannot start.
    pub fn run(
        &self,
        id: &str,
        harness: &Harness,
        dir: Option<&Path>,
        home: &Path,
        env: &HashMap<String, String>,
    ) -> Result<Outcome, String> {
        let product = harness.product;
        if harness.login.is_empty() {
            return Err(format!("{product} has no sign-in command"));
        }
        let name = harness.binary;
        let binary =
            find_on_path(env, name).ok_or_else(|| format!("{name} is not on your PATH"))?;
        if let Some(dir) = dir {
            // A harness may refuse a directory that is not there yet.
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("could not make {}: {e}", dir.display()))?;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if running.contains_key(id) {
                return Err(format!("the sign-in {id} is already running"));
            }
            running.insert(id.to_string(), Arc::clone(&cancelled));
        }
        let outcome = self.sign_in(harness, &binary, dir, home, env, &cancelled);
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        outcome
    }

    /// Cancels the sign-in running under `id`. False when none is.
    pub fn cancel(&self, id: &str) -> bool {
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        match running.get(id) {
            Some(cancelled) => {
                cancelled.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    fn sign_in(
        &self,
        harness: &Harness,
        binary: &Path,
        dir: Option<&Path>,
        home: &Path,
        env: &HashMap<String, String>,
        cancelled: &AtomicBool,
    ) -> Result<Outcome, String> {
        let name = harness.binary;
        let mut command = command(harness, binary, dir, home, env, harness.login);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| format!("{name} could not be started: {e}"))?;
        let said = LastLine::read(&mut child);
        let deadline = Instant::now() + self.limit;
        let status = loop {
            if cancelled.load(Ordering::SeqCst) {
                kill_tree(&mut child);
                let _ = child.wait();
                return Ok(Outcome::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(e) => {
                    kill_tree(&mut child);
                    return Err(format!("{name} could not be watched: {e}"));
                }
            }
            if Instant::now() >= deadline {
                kill_tree(&mut child);
                let _ = child.wait();
                return Ok(Outcome::Failed {
                    reason: "The browser sign-in timed out.".into(),
                });
            }
            std::thread::sleep(POLL);
        };
        let last = said.last();
        if signed_in(harness, binary, dir, home, env) {
            return Ok(Outcome::SignedIn);
        }
        let reason = match last {
            Some(line) => line,
            None if status.success() => "It ended still signed out.".into(),
            None => format!("{name} stopped with {status}."),
        };
        Ok(Outcome::Failed { reason })
    }
}

/// Whether the harness says the account is signed in: whether its status
/// command ends with success in time.
fn signed_in(
    harness: &Harness,
    binary: &Path,
    dir: Option<&Path>,
    home: &Path,
    env: &HashMap<String, String>,
) -> bool {
    let mut command = command(harness, binary, dir, home, env, harness.login_status);
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let deadline = Instant::now() + STATUS_LIMIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            _ => {
                kill_tree(&mut child);
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// The harness's binary with `args`, run from the home with the captured
/// environment and the account's directory, its input closed, in a
/// process group of its own.
fn command(
    harness: &Harness,
    binary: &Path,
    dir: Option<&Path>,
    home: &Path,
    env: &HashMap<String, String>,
    args: &[&str],
) -> Command {
    let mut command = process(binary, env);
    command.args(args);
    prepare_process(&mut command, home, env);
    if let Some(dir) = dir.filter(|_| harness.takes_account_dir()) {
        command.env(harness.dir_var, dir);
    }
    command.stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

/// The last line that is not blank the command wrote, to its output or
/// its errors, read on threads of their own.
struct LastLine {
    line: Arc<Mutex<Option<String>>>,
    done: mpsc::Receiver<()>,
    readers: usize,
}

impl LastLine {
    fn read(child: &mut Child) -> Self {
        let line = Arc::new(Mutex::new(None));
        let (sender, done) = mpsc::channel();
        let mut readers = 0;
        let streams: [Option<Box<dyn Read + Send>>; 2] = [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ];
        for stream in streams.into_iter().flatten() {
            readers += 1;
            let line = Arc::clone(&line);
            let sender = sender.clone();
            std::thread::spawn(move || {
                for read in BufReader::new(stream).lines() {
                    let Ok(read) = read else { break };
                    let trimmed = read.trim();
                    if !trimmed.is_empty() {
                        *line.lock().unwrap_or_else(|e| e.into_inner()) = Some(trimmed.to_string());
                    }
                }
                let _ = sender.send(());
            });
        }
        Self {
            line,
            done,
            readers,
        }
    }

    /// The last line, once the readers have finished or a moment has
    /// passed: something the command started may hold its output open.
    fn last(self) -> Option<String> {
        let until = Instant::now() + LAST_WORDS;
        for _ in 0..self.readers {
            let left = until.saturating_duration_since(Instant::now());
            if self.done.recv_timeout(left).is_err() {
                break;
            }
        }
        self.line.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::adapter::CODEX_HARNESS;
    use crate::scratch::Scratch;

    /// A harness whose binary is a script the test writes, signing in by
    /// leaving a file in the account's directory.
    static FAKE: Harness = Harness {
        id: "fake",
        product: "Fake CLI",
        name: "Fake",
        binary: "fake-cli",
        dir_var: "FAKE_CONFIG_DIR",
        default_dir: ".fake",
        sign_in: "fake-cli auth login",
        login: &["auth", "login"],
        login_status: &["auth", "status"],
        caps: crate::adapter::Caps::NONE,
        modes: &[],
    };

    /// A folder on the PATH holding `fake-cli`, whose `auth login` does
    /// what `login` says and whose `auth status` succeeds once the account
    /// has a `signed` file. Every call is written to `calls`.
    fn fake(label: &str, login: &str) -> (Scratch, HashMap<String, String>) {
        let bin = Scratch::new(label);
        let script = format!(
            "#!/bin/sh\n\
             echo \"$* dir=$FAKE_CONFIG_DIR stdin=$(cat)\" >> \"{calls}\"\n\
             case \"$1 $2\" in\n\
             \"auth login\") {login} ;;\n\
             \"auth status\") test -f \"$FAKE_CONFIG_DIR/signed\" ;;\n\
             esac\n",
            calls = bin.join("calls").display(),
        );
        crate::executable::write(bin.join("fake-cli"), script).unwrap();
        let mut env = HashMap::new();
        env.insert(
            "PATH".to_string(),
            format!("{}:/bin:/usr/bin", bin.display()),
        );
        (bin, env)
    }

    fn calls(bin: &Path) -> String {
        std::fs::read_to_string(bin.join("calls")).unwrap_or_default()
    }

    #[test]
    fn signs_in_with_the_account_directory_and_checks_the_status() {
        let (bin, env) = fake(
            "sign-in-ok",
            "echo opening the browser; touch \"$FAKE_CONFIG_DIR/signed\"",
        );
        let home = Scratch::new("sign-in-ok-home");
        let dir = home.join(".fake-work");
        let outcome = SignIns::default().run("a", &FAKE, Some(&dir), &home, &env);
        assert_eq!(outcome, Ok(Outcome::SignedIn));
        let calls = calls(&bin);
        let dir = dir.display();
        assert_eq!(
            calls,
            format!("auth login dir={dir} stdin=\nauth status dir={dir} stdin=\n"),
            "the sign-in and then the status, both in the account's directory, with no input"
        );
    }

    #[test]
    fn makes_the_account_directory_it_signs_into() {
        let (_bin, env) = fake("sign-in-made", "touch \"$FAKE_CONFIG_DIR/signed\"");
        let home = Scratch::new("sign-in-made-home");
        let dir = home.join("deep/.fake-new");
        let outcome = SignIns::default().run("a", &FAKE, Some(&dir), &home, &env);
        assert_eq!(outcome, Ok(Outcome::SignedIn));
        assert!(dir.is_dir());
    }

    #[test]
    fn a_command_that_fails_says_its_last_line() {
        let (_bin, env) = fake(
            "sign-in-fails",
            "echo starting; echo 'Error: port 1455 is in use' >&2; exit 1",
        );
        let home = Scratch::new("sign-in-fails-home");
        let outcome = SignIns::default().run("a", &FAKE, Some(&home.join(".f")), &home, &env);
        assert_eq!(
            outcome,
            Ok(Outcome::Failed {
                reason: "Error: port 1455 is in use".into()
            })
        );
    }

    #[test]
    fn a_command_that_ends_signed_out_says_so() {
        let (_bin, env) = fake("sign-in-quiet", "exit 0");
        let home = Scratch::new("sign-in-quiet-home");
        let outcome = SignIns::default().run("a", &FAKE, Some(&home.join(".f")), &home, &env);
        assert_eq!(
            outcome,
            Ok(Outcome::Failed {
                reason: "It ended still signed out.".into()
            })
        );
    }

    #[test]
    fn a_cancelled_sign_in_ends_its_command() {
        let (bin, env) = fake(
            "sign-in-cancel",
            "sleep 30 & wait; touch \"$FAKE_CONFIG_DIR/signed\"",
        );
        let home = Scratch::new("sign-in-cancel-home");
        let dir = home.join(".f");
        let sign_ins = Arc::new(SignIns::default());
        let running = Arc::clone(&sign_ins);
        let (home_path, dir_path) = (home.to_path_buf(), dir.clone());
        let run =
            std::thread::spawn(move || running.run("a", &FAKE, Some(&dir_path), &home_path, &env));
        let started = Instant::now();
        while !calls(&bin).contains("auth login") {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the sign-in never started"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(sign_ins.cancel("a"));
        assert_eq!(run.join().unwrap(), Ok(Outcome::Cancelled));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "cancelled at once"
        );
        assert!(
            !dir.join("signed").exists(),
            "what it started ended with it"
        );
        assert!(
            !calls(&bin).contains("auth status"),
            "a cancelled sign-in checks nothing"
        );
        assert!(!sign_ins.cancel("a"), "nothing is left to cancel");
    }

    #[test]
    fn a_sign_in_past_the_limit_times_out() {
        let (_bin, env) = fake("sign-in-late", "sleep 30");
        let home = Scratch::new("sign-in-late-home");
        let started = Instant::now();
        let outcome = SignIns::new(Duration::from_millis(300)).run(
            "a",
            &FAKE,
            Some(&home.join(".f")),
            &home,
            &env,
        );
        assert_eq!(
            outcome,
            Ok(Outcome::Failed {
                reason: "The browser sign-in timed out.".into()
            })
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn refuses_what_it_cannot_run() {
        let (_bin, env) = fake("sign-in-refused", "true");
        let home = Scratch::new("sign-in-refused-home");
        let none = Harness { login: &[], ..FAKE };
        assert_eq!(
            SignIns::default().run("a", &none, None, &home, &env),
            Err("Fake CLI has no sign-in command".into())
        );
        assert_eq!(
            SignIns::default().run("a", &CODEX_HARNESS, None, &home, &HashMap::new()),
            Err("codex is not on your PATH".into())
        );
    }

    #[test]
    fn the_harnesses_sign_in_with_their_own_commands() {
        use crate::adapter::CLAUDE_CODE_HARNESS;
        use crate::antigravity::ANTIGRAVITY_HARNESS;
        assert_eq!(CLAUDE_CODE_HARNESS.login, ["auth", "login"]);
        assert_eq!(CLAUDE_CODE_HARNESS.login_status, ["auth", "status"]);
        assert_eq!(CLAUDE_CODE_HARNESS.sign_in, "claude auth login");
        assert_eq!(CODEX_HARNESS.login, ["login"]);
        assert_eq!(CODEX_HARNESS.login_status, ["login", "status"]);
        assert!(
            ANTIGRAVITY_HARNESS.login.is_empty(),
            "agy signs in only from its own prompt"
        );
    }

    #[test]
    fn an_outcome_reads_as_the_window_takes_it() {
        assert_eq!(
            serde_json::to_value(Outcome::SignedIn).unwrap(),
            serde_json::json!({ "outcome": "signedIn" })
        );
        assert_eq!(
            serde_json::to_value(Outcome::Failed {
                reason: "no".into()
            })
            .unwrap(),
            serde_json::json!({ "outcome": "failed", "reason": "no" })
        );
    }
}
