//! Signing an account in to a harness, with the harness's own command,
//! when the user asks for it.
//!
//! The harness's sign-in command runs with the account's directory in the
//! variable that names it, with no terminal and its input closed. It opens
//! the browser and ends once the user has signed in there, or given up.
//! The workbench never sees what the user types or what the harness keeps:
//! the harness writes its credentials into the account's directory itself.
//!
//! One sign-in runs for each harness and account directory, and one for
//! Codex whatever the account, since its sign-in listens on one fixed
//! port. A second request for the same one joins it and hears how it
//! ends; one for another Codex account is refused while the first runs.
//! Each request waits under an id of its own, which cancels it. The
//! command is ended once no request waits on it, once the core ends, or
//! at the limit, which fails it. Once the command ends, the harness's
//! status command says whether the account is signed in now.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::adapter::{prepare_process, process, Description};
use crate::env::find_on_path;

/// How long the user has to finish signing in in the browser.
pub const LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long the status command has to answer.
const STATUS_LIMIT: Duration = Duration::from_secs(30);
/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(100);
/// How long the command's last words have to arrive once it has ended.
const LAST_WORDS: Duration = Duration::from_millis(500);
/// How long the end of the core waits for the commands it ends.
const ENDING: Duration = Duration::from_secs(2);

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

/// One sign-in command running, and the requests waiting on it.
struct Run {
    /// The account directory it signs in, empty for the harness's own.
    dir: PathBuf,
    state: Mutex<Waiting>,
    changed: Condvar,
    /// No request waits on it any longer, or the core is ending.
    cancelled: AtomicBool,
    /// The command has ended, and its status is being asked: the browser
    /// is done with, so what the status says stands.
    ended: AtomicBool,
}

#[derive(Default)]
struct Waiting {
    /// The ids of the requests waiting on it.
    ids: HashSet<String>,
    /// How it ended, once it has.
    outcome: Option<Outcome>,
}

/// The sign-ins running, each under the harness and account it signs in.
pub struct SignIns {
    runs: Arc<Mutex<HashMap<String, Arc<Run>>>>,
    limit: Duration,
}

impl Default for SignIns {
    fn default() -> Self {
        Self::new(LIMIT)
    }
}

impl Drop for SignIns {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl SignIns {
    /// Sign-ins that each end as failed once `limit` has passed.
    pub fn new(limit: Duration) -> Self {
        Self {
            runs: Arc::default(),
            limit,
        }
    }

    /// Runs the harness's sign-in for the account whose directory is
    /// `dir`, the harness's own with none, from `home`, or joins the one
    /// already running for it, and answers once it has ended and the
    /// harness has said whether the account is signed in. Fails for a
    /// harness with no sign-in command, one not on the PATH, an id already
    /// waiting, or a Codex sign-in while one for another account runs.
    pub fn run(
        &self,
        id: &str,
        harness: &Description,
        dir: Option<&Path>,
        home: &Path,
        env: &HashMap<String, String>,
    ) -> Result<Outcome, String> {
        let product = harness.product.as_ref();
        if harness.sign_in.browser.is_empty() {
            return Err(format!("{product} has no sign-in command"));
        }
        let name = harness.binary.as_ref();
        let binary =
            find_on_path(env, name).ok_or_else(|| format!("{name} is not on your PATH"))?;
        let account = dir.map(Path::to_path_buf).unwrap_or_default();
        let slot = slot(harness, &account);
        let run = {
            let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
            if runs.values().any(|run| run.waits(id)) {
                return Err(format!("the sign-in {id} is already running"));
            }
            match runs.get(&slot) {
                Some(run) if run.dir != account => {
                    return Err(format!(
                        "{product} is signing in another account. Finish or cancel that first."
                    ));
                }
                Some(run) => {
                    let run = Arc::clone(run);
                    run.lock().ids.insert(id.to_string());
                    run
                }
                None => {
                    if let Some(dir) = dir {
                        // A harness may refuse a directory that is not there yet.
                        std::fs::create_dir_all(dir)
                            .map_err(|e| format!("could not make {}: {e}", dir.display()))?;
                    }
                    let run = Arc::new(Run {
                        dir: account.clone(),
                        state: Mutex::new(Waiting::default()),
                        changed: Condvar::new(),
                        cancelled: AtomicBool::new(false),
                        ended: AtomicBool::new(false),
                    });
                    run.lock().ids.insert(id.to_string());
                    runs.insert(slot.clone(), Arc::clone(&run));
                    self.start(slot, Arc::clone(&run), harness, binary, home, env);
                    run
                }
            }
        };
        let mut waiting = run.lock();
        loop {
            if let Some(outcome) = &waiting.outcome {
                return Ok(outcome.clone());
            }
            if !waiting.ids.contains(id) {
                return Ok(Outcome::Cancelled);
            }
            waiting = run.changed.wait(waiting).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Runs the command on a thread of its own, which tells every request
    /// waiting how it ended and lets the next one start afresh.
    fn start(
        &self,
        slot: String,
        run: Arc<Run>,
        harness: &Description,
        binary: PathBuf,
        home: &Path,
        env: &HashMap<String, String>,
    ) {
        let harness = harness.clone();
        let runs = Arc::clone(&self.runs);
        let (home, env, limit) = (home.to_path_buf(), env.clone(), self.limit);
        std::thread::spawn(move || {
            let dir = (!run.dir.as_os_str().is_empty()).then_some(run.dir.as_path());
            let outcome = sign_in(&harness, &binary, dir, &home, &env, limit, &run)
                .unwrap_or_else(|reason| Outcome::Failed { reason });
            runs.lock().unwrap_or_else(|e| e.into_inner()).remove(&slot);
            run.lock().outcome = Some(outcome);
            run.changed.notify_all();
        });
    }

    /// Cancels the request waiting under `id`, and ends the command once
    /// no other request waits on it. False when none waits under it, or
    /// its command has ended already, when the request hears how it went.
    pub fn cancel(&self, id: &str) -> bool {
        let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        let Some(run) = runs.values().find(|run| run.waits(id)) else {
            return false;
        };
        if run.ended.load(Ordering::SeqCst) {
            return false;
        }
        let mut waiting = run.lock();
        waiting.ids.remove(id);
        if waiting.ids.is_empty() {
            run.cancelled.store(true, Ordering::SeqCst);
        }
        run.changed.notify_all();
        true
    }

    /// Whether a sign-in's command runs.
    pub fn running(&self) -> bool {
        !self
            .runs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Cancels every sign-in, and waits a moment for their commands to be
    /// gone: for the end of the app or the daemon.
    pub fn cancel_all(&self) {
        {
            let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
            for run in runs.values() {
                run.lock().ids.clear();
                run.cancelled.store(true, Ordering::SeqCst);
                run.changed.notify_all();
            }
        }
        let until = Instant::now() + ENDING;
        while Instant::now() < until
            && !self
                .runs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Run {
    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn waits(&self, id: &str) -> bool {
        self.lock().ids.contains(id)
    }
}

/// Which sign-in a request is for: the harness and account, or the harness
/// alone when its sign-ins must run one at a time.
fn slot(harness: &Description, dir: &Path) -> String {
    if harness.sign_in.one_at_a_time {
        return harness.id.to_string();
    }
    format!("{}\n{}", harness.id, dir.display())
}

fn sign_in(
    harness: &Description,
    binary: &Path,
    dir: Option<&Path>,
    home: &Path,
    env: &HashMap<String, String>,
    limit: Duration,
    run: &Run,
) -> Result<Outcome, String> {
    let cancelled = &run.cancelled;
    let name = harness.binary.as_ref();
    let mut command = command(harness, binary, dir, home, env, &harness.sign_in.browser);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("{name} could not be started: {e}"))?;
    let said = LastLine::read(&mut child);
    let deadline = Instant::now() + limit;
    let status = loop {
        if cancelled.load(Ordering::SeqCst) {
            end_tree(&mut child);
            return Ok(Outcome::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => {
                end_tree(&mut child);
                return Err(format!("{name} could not be watched: {e}"));
            }
        }
        if Instant::now() >= deadline {
            end_tree(&mut child);
            return Ok(Outcome::Failed {
                reason: "The browser sign-in timed out.".into(),
            });
        }
        std::thread::sleep(POLL);
    };
    run.ended.store(true, Ordering::SeqCst);
    if cancelled.load(Ordering::SeqCst) {
        return Ok(Outcome::Cancelled);
    }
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

/// Whether the harness says the account is signed in: whether its status
/// command ends with success in time.
fn signed_in(
    harness: &Description,
    binary: &Path,
    dir: Option<&Path>,
    home: &Path,
    env: &HashMap<String, String>,
) -> bool {
    let mut command = command(harness, binary, dir, home, env, &harness.sign_in.status);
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
                end_tree(&mut child);
                return false;
            }
        }
    }
}

/// The harness's binary with `args`, run from the home with the captured
/// environment and the account's directory, its input closed.
fn command(
    harness: &Description,
    binary: &Path,
    dir: Option<&Path>,
    home: &Path,
    env: &HashMap<String, String>,
    args: &[Cow<'_, str>],
) -> Command {
    let mut command = process(binary, env);
    command.args(args.iter().map(|arg| arg.as_ref()));
    prepare_process(&mut command, home, env);
    if let Some(dir) = dir.filter(|_| harness.takes_account_dir()) {
        command.env(harness.dir_var.as_ref(), dir);
    }
    command.stdin(Stdio::null());
    command
}

/// Ends the command and what runs under it now, and waits for it.
///
/// It is the command's own tree that is ended, never a process group: a
/// browser the command opened for the sign-in may be left in the group
/// once its opener has gone, and it is the user's browser, with their
/// other tabs, which a cancelled sign-in must leave running.
fn end_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        let under = crate::processes::Processes::default().under(child.id());
        // Parents first: a shell whose child ends goes on to its next step.
        let _ = child.kill();
        for process in &under {
            if let Ok(pid) = i32::try_from(process.pid) {
                // The pid was read from under the command a moment ago.
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The last line that is not blank the command wrote to its errors, or
/// to its output when it wrote none there, read on threads of their own.
/// The two are read apart, so which of them wrote last is not known; what
/// a failing command says of why is on its errors.
struct LastLine {
    /// The last line of the output, then of the errors.
    lines: [Arc<Mutex<Option<String>>>; 2],
    done: mpsc::Receiver<()>,
    readers: usize,
}

impl LastLine {
    fn read(child: &mut Child) -> Self {
        let lines: [Arc<Mutex<Option<String>>>; 2] = Default::default();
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
        for (stream, line) in streams.into_iter().zip(&lines) {
            let Some(stream) = stream else { continue };
            readers += 1;
            let line = Arc::clone(line);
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
            lines,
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
        let [output, errors] = &self.lines;
        let read = |line: &Arc<Mutex<Option<String>>>| {
            line.lock().unwrap_or_else(|e| e.into_inner()).clone()
        };
        read(errors).or_else(|| read(output))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::codex_harness::CODEX_HARNESS;
    use crate::scratch::Scratch;

    /// A harness whose binary is a script the test writes, signing in by
    /// leaving a file in the account's directory.
    const FAKE: Description = Description {
        id: Cow::Borrowed("fake"),
        product: Cow::Borrowed("Fake CLI"),
        name: Cow::Borrowed("Fake"),
        binary: Cow::Borrowed("fake-cli"),
        dir_var: Cow::Borrowed("FAKE_CONFIG_DIR"),
        default_dir: Cow::Borrowed(".fake"),
        setup: crate::adapter::Setup {
            command: None,
            link: Cow::Borrowed("https://example.test/install"),
            oldest: None,
        },
        sign_in: crate::adapter::SignIn {
            terminal: Cow::Borrowed("fake-cli auth login"),
            browser: Cow::Borrowed(&[Cow::Borrowed("auth"), Cow::Borrowed("login")]),
            status: Cow::Borrowed(&[Cow::Borrowed("auth"), Cow::Borrowed("status")]),
            ..crate::adapter::SignIn::GENERIC
        },
        caps: crate::adapter::Caps::NONE,
        conversation_policies: None,
        modes: Cow::Borrowed(&[]),
        models: Cow::Borrowed(&[]),
        efforts: Cow::Borrowed(&[]),
        model_list_complete: false,
        model_prefix: Cow::Borrowed(""),
        judge_models: Cow::Borrowed(&[]),
        profiles: crate::adapter::ProfileWords::NONE,
        agent_alias: false,
        trust_scope: None,
        goal_check: Cow::Borrowed(""),
        goal_met_checked: false,
        reads_only: crate::adapter::ReadsOnlyHold::Edits,
    };

    /// The same, with no sign-in command.
    const NO_LOGIN: Description = Description {
        sign_in: crate::adapter::SignIn {
            browser: Cow::Borrowed(&[]),
            ..FAKE.sign_in
        },
        ..FAKE
    };

    /// A harness whose sign-ins run one at a time across accounts.
    const ONE_AT_A_TIME: Description = Description {
        id: Cow::Borrowed("one-at-a-time"),
        sign_in: crate::adapter::SignIn {
            one_at_a_time: true,
            ..FAKE.sign_in
        },
        ..FAKE
    };

    /// A folder on the PATH holding `fake-cli`, whose `auth login` does
    /// what `login` says and whose `auth status` does what `status` says.
    /// Every call is written to `calls`.
    fn fake_with(label: &str, login: &str, status: &str) -> (Scratch, HashMap<String, String>) {
        let bin = Scratch::new(label);
        let script = format!(
            "#!/bin/sh\n\
             echo \"$* dir=$FAKE_CONFIG_DIR stdin=$(cat)\" >> \"{calls}\"\n\
             case \"$1 $2\" in\n\
             \"auth login\") {login} ;;\n\
             \"auth status\") {status} ;;\n\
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

    /// A fake whose `auth status` succeeds once the account has a `signed`
    /// file.
    fn fake(label: &str, login: &str) -> (Scratch, HashMap<String, String>) {
        fake_with(label, login, "test -f \"$FAKE_CONFIG_DIR/signed\"")
    }

    /// A sign-in that waits for a `go` file in the account's directory,
    /// then signs in. The pid of what it waits with is left in `pid`.
    const WAITS_FOR_GO: &str = "(while [ ! -f \"$FAKE_CONFIG_DIR/go\" ]; do sleep 0.05; done) & \
         echo $! > \"$FAKE_CONFIG_DIR/pid\"; wait; touch \"$FAKE_CONFIG_DIR/signed\"";

    fn calls(bin: &Path) -> String {
        std::fs::read_to_string(bin.join("calls")).unwrap_or_default()
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// How many requests wait on the sign-in running for the slot.
    fn waiting(sign_ins: &SignIns, slot: &str) -> usize {
        let runs = sign_ins.runs.lock().unwrap();
        runs.get(slot).map_or(0, |run| run.lock().ids.len())
    }

    /// Whether the sign-in has written the pid of what it waits with:
    /// the file is made before the pid is in it.
    fn wrote_pid(dir: &Path) -> bool {
        std::fs::read_to_string(dir.join("pid")).is_ok_and(|pid| pid.trim().parse::<i32>().is_ok())
    }

    fn gone(pid_file: &Path) -> bool {
        let pid: i32 = std::fs::read_to_string(pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // Signal 0 asks only whether the process is there.
        unsafe { libc::kill(pid, 0) != 0 }
    }

    /// Runs a request on a thread of its own.
    fn request(
        sign_ins: &Arc<SignIns>,
        id: &str,
        harness: &Description,
        dir: &Path,
        home: &Path,
        env: &HashMap<String, String>,
    ) -> std::thread::JoinHandle<Result<Outcome, String>> {
        let (sign_ins, id, dir, home, env) = (
            Arc::clone(sign_ins),
            id.to_string(),
            dir.to_path_buf(),
            home.to_path_buf(),
            env.clone(),
        );
        let harness = harness.clone();
        std::thread::spawn(move || sign_ins.run(&id, &harness, Some(&dir), &home, &env))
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
    fn a_cancelled_sign_in_ends_its_command_and_what_runs_under_it() {
        let (bin, env) = fake("sign-in-cancel", WAITS_FOR_GO);
        let home = Scratch::new("sign-in-cancel-home");
        let dir = home.join(".f");
        let sign_ins = Arc::new(SignIns::default());
        let run = request(&sign_ins, "a", &FAKE, &dir, &home, &env);
        until("the sign-in never started", || wrote_pid(&dir));
        let started = Instant::now();
        assert!(sign_ins.cancel("a"));
        assert_eq!(run.join().unwrap(), Ok(Outcome::Cancelled));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "cancelled at once"
        );
        until("what the command started is still running", || {
            gone(&dir.join("pid"))
        });
        until("the run is still held", || {
            sign_ins.runs.lock().unwrap().is_empty()
        });
        assert!(!dir.join("signed").exists());
        assert!(
            !calls(&bin).contains("auth status"),
            "a cancelled sign-in checks nothing"
        );
        assert!(!sign_ins.cancel("a"), "nothing is left to cancel");
    }

    #[test]
    fn a_command_is_ended_before_what_it_waits_for() {
        let home = Scratch::new("sign-in-end-order");
        // It goes on the moment the newest of its children ends.
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "i=0; while [ $i -lt 150 ]; do sleep 60 & i=$((i+1)); done; \
                 echo $! > pid.new; mv pid.new pid; wait $!; : > went-on",
            ])
            .current_dir(home.path())
            .spawn()
            .unwrap();
        until("the command never started its children", || {
            home.join("pid").exists()
        });
        end_tree(&mut child);
        until("what the command started is still running", || {
            gone(&home.join("pid"))
        });
        assert!(!home.join("went-on").exists());
    }

    #[test]
    fn a_sign_in_past_the_limit_times_out_and_ends_its_command() {
        let (_bin, env) = fake("sign-in-late", WAITS_FOR_GO);
        let home = Scratch::new("sign-in-late-home");
        let dir = home.join(".f");
        let started = Instant::now();
        let outcome =
            SignIns::new(Duration::from_millis(500)).run("a", &FAKE, Some(&dir), &home, &env);
        assert_eq!(
            outcome,
            Ok(Outcome::Failed {
                reason: "The browser sign-in timed out.".into()
            })
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        // A limit reached before the command wrote its pid ended it before
        // it started anything to wait with.
        until("what the command started is still running", || {
            !wrote_pid(&dir) || gone(&dir.join("pid"))
        });
    }

    #[test]
    fn a_second_request_for_the_account_joins_the_one_running() {
        let (bin, env) = fake("sign-in-join", WAITS_FOR_GO);
        let home = Scratch::new("sign-in-join-home");
        let dir = home.join(".f");
        let slot = slot(&FAKE, &dir);
        let sign_ins = Arc::new(SignIns::default());
        let first = request(&sign_ins, "a", &FAKE, &dir, &home, &env);
        until("the first never started", || wrote_pid(&dir));
        let second = request(&sign_ins, "b", &FAKE, &dir, &home, &env);
        until("the second never joined", || waiting(&sign_ins, &slot) == 2);
        std::fs::write(dir.join("go"), "").unwrap();
        assert_eq!(first.join().unwrap(), Ok(Outcome::SignedIn));
        assert_eq!(second.join().unwrap(), Ok(Outcome::SignedIn));
        assert_eq!(
            calls(&bin).matches("auth login").count(),
            1,
            "one browser sign-in for both"
        );
    }

    #[test]
    fn a_request_cancelled_leaves_the_sign_in_running_for_the_others() {
        let (_bin, env) = fake("sign-in-leave", WAITS_FOR_GO);
        let home = Scratch::new("sign-in-leave-home");
        let dir = home.join(".f");
        let slot = slot(&FAKE, &dir);
        let sign_ins = Arc::new(SignIns::default());
        let first = request(&sign_ins, "a", &FAKE, &dir, &home, &env);
        until("the first never started", || wrote_pid(&dir));
        let second = request(&sign_ins, "b", &FAKE, &dir, &home, &env);
        until("the second never joined", || waiting(&sign_ins, &slot) == 2);
        assert!(sign_ins.cancel("a"));
        assert_eq!(first.join().unwrap(), Ok(Outcome::Cancelled));
        assert!(!gone(&dir.join("pid")), "the command runs on for b");
        std::fs::write(dir.join("go"), "").unwrap();
        assert_eq!(second.join().unwrap(), Ok(Outcome::SignedIn));
    }

    #[test]
    fn accounts_sign_in_side_by_side_unless_the_description_limits_them() {
        let (bin, env) = fake("sign-in-apart", WAITS_FOR_GO);
        let home = Scratch::new("sign-in-apart-home");
        let (work, own) = (home.join(".work"), home.join(".own"));
        let sign_ins = Arc::new(SignIns::default());
        let work_run = request(&sign_ins, "a", &FAKE, &work, &home, &env);
        let own_run = request(&sign_ins, "b", &FAKE, &own, &home, &env);
        until("both accounts sign in", || {
            wrote_pid(&work) && wrote_pid(&own)
        });
        std::fs::write(work.join("go"), "").unwrap();
        std::fs::write(own.join("go"), "").unwrap();
        assert_eq!(work_run.join().unwrap(), Ok(Outcome::SignedIn));
        assert_eq!(own_run.join().unwrap(), Ok(Outcome::SignedIn));
        assert_eq!(calls(&bin).matches("auth login").count(), 2);

        let (codex_work, codex_own) = (home.join(".cw"), home.join(".co"));
        let first = request(&sign_ins, "c", &ONE_AT_A_TIME, &codex_work, &home, &env);
        until("the first never started", || wrote_pid(&codex_work));
        assert_eq!(
            sign_ins.run("d", &ONE_AT_A_TIME, Some(&codex_own), &home, &env),
            Err("Fake CLI is signing in another account. Finish or cancel that first.".into())
        );
        assert!(!codex_own.exists(), "nothing was made for the refused one");
        assert!(sign_ins.cancel("c"));
        assert_eq!(first.join().unwrap(), Ok(Outcome::Cancelled));
    }

    #[test]
    fn the_end_of_the_core_ends_every_sign_in() {
        let (_bin, env) = fake("sign-in-end", WAITS_FOR_GO);
        let home = Scratch::new("sign-in-end-home");
        let dir = home.join(".f");
        let sign_ins = Arc::new(SignIns::default());
        let run = request(&sign_ins, "a", &FAKE, &dir, &home, &env);
        until("the sign-in never started", || wrote_pid(&dir));
        sign_ins.cancel_all();
        assert_eq!(run.join().unwrap(), Ok(Outcome::Cancelled));
        assert!(sign_ins.runs.lock().unwrap().is_empty(), "waited for it");
        until("what the command started is still running", || {
            gone(&dir.join("pid"))
        });
    }

    #[test]
    fn a_cancel_once_the_command_has_ended_is_not_taken() {
        let (_bin, env) = fake_with(
            "sign-in-late-cancel",
            "touch \"$FAKE_CONFIG_DIR/signed\"",
            "touch \"$FAKE_CONFIG_DIR/asked\"; sleep 1; test -f \"$FAKE_CONFIG_DIR/signed\"",
        );
        let home = Scratch::new("sign-in-late-cancel-home");
        let dir = home.join(".f");
        let sign_ins = Arc::new(SignIns::default());
        let run = request(&sign_ins, "a", &FAKE, &dir, &home, &env);
        until("the status was never asked", || dir.join("asked").exists());
        assert!(
            !sign_ins.cancel("a"),
            "the browser is done with: what the status says stands"
        );
        assert_eq!(run.join().unwrap(), Ok(Outcome::SignedIn));
    }

    #[test]
    fn refuses_what_it_cannot_run() {
        let (_bin, env) = fake("sign-in-refused", "true");
        let home = Scratch::new("sign-in-refused-home");
        assert_eq!(
            SignIns::default().run("a", &NO_LOGIN, None, &home, &env),
            Err("Fake CLI has no sign-in command".into())
        );
        assert_eq!(
            SignIns::default().run("a", &CODEX_HARNESS, None, &home, &HashMap::new()),
            Err("codex is not on your PATH".into())
        );
    }

    #[test]
    fn the_harnesses_sign_in_with_their_own_commands() {
        use crate::antigravity::ANTIGRAVITY_HARNESS;
        use crate::claude_harness::CLAUDE_CODE_HARNESS;
        use crate::codex_harness::CODEX_HARNESS;
        assert_eq!(
            CLAUDE_CODE_HARNESS.sign_in.browser.as_ref(),
            ["auth", "login"]
        );
        assert_eq!(
            CLAUDE_CODE_HARNESS.sign_in.status.as_ref(),
            ["auth", "status"]
        );
        assert_eq!(CLAUDE_CODE_HARNESS.sign_in.terminal, "claude auth login");
        assert_eq!(
            crate::adapter::Registry::default()
                .harnesses()
                .iter()
                .map(|description| description.sign_in.one_at_a_time)
                .collect::<Vec<_>>(),
            [false, true, false],
        );
        assert_eq!(CODEX_HARNESS.sign_in.browser.as_ref(), ["login"]);
        assert_eq!(CODEX_HARNESS.sign_in.status.as_ref(), ["login", "status"]);
        assert!(
            ANTIGRAVITY_HARNESS.sign_in.browser.is_empty(),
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

/// The Windows end of a sign-in, whose command and what runs under it are
/// ended with `taskkill /T`.
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::scratch::Scratch;

    const FAKE: Description = Description {
        id: Cow::Borrowed("fake"),
        product: Cow::Borrowed("Fake CLI"),
        name: Cow::Borrowed("Fake"),
        binary: Cow::Borrowed("fake-cli"),
        dir_var: Cow::Borrowed("FAKE_CONFIG_DIR"),
        default_dir: Cow::Borrowed(".fake"),
        setup: crate::adapter::Setup {
            command: None,
            link: Cow::Borrowed("https://example.test/install"),
            oldest: None,
        },
        sign_in: crate::adapter::SignIn {
            terminal: Cow::Borrowed("fake-cli auth login"),
            browser: Cow::Borrowed(&[Cow::Borrowed("auth"), Cow::Borrowed("login")]),
            status: Cow::Borrowed(&[Cow::Borrowed("auth"), Cow::Borrowed("status")]),
            ..crate::adapter::SignIn::GENERIC
        },
        caps: crate::adapter::Caps::NONE,
        conversation_policies: None,
        modes: Cow::Borrowed(&[]),
        models: Cow::Borrowed(&[]),
        efforts: Cow::Borrowed(&[]),
        model_list_complete: false,
        model_prefix: Cow::Borrowed(""),
        judge_models: Cow::Borrowed(&[]),
        profiles: crate::adapter::ProfileWords::NONE,
        agent_alias: false,
        trust_scope: None,
        goal_check: Cow::Borrowed(""),
        goal_met_checked: false,
        reads_only: crate::adapter::ReadsOnlyHold::Edits,
    };

    /// `fake-cli.cmd`, whose sign-in waits half a minute and whose status
    /// says signed out.
    fn fake(label: &str) -> (Scratch, HashMap<String, String>) {
        let bin = Scratch::new(label);
        crate::executable::write(
            bin.join("fake-cli.cmd"),
            "@echo off\r\n\
             if \"%1 %2\"==\"auth login\" ping -n 30 127.0.0.1 >nul\r\n\
             exit /b 1\r\n",
        )
        .unwrap();
        // Windows names it `Path`, and two spellings of it in one
        // environment leave which one the command sees to chance.
        let (paths, mut env): (HashMap<String, String>, HashMap<String, String>) =
            std::env::vars().partition(|(name, _)| name.eq_ignore_ascii_case("PATH"));
        let path = paths.into_values().next().unwrap_or_default();
        env.insert("PATH".to_string(), format!("{};{path}", bin.display()));
        (bin, env)
    }

    #[test]
    fn a_cancelled_sign_in_ends_its_command() {
        let (_bin, env) = fake("sign-in-win-cancel");
        let home = Scratch::new("sign-in-win-cancel-home");
        let sign_ins = Arc::new(SignIns::default());
        let running = Arc::clone(&sign_ins);
        let (home_path, dir) = (home.to_path_buf(), home.join(".f"));
        let run = std::thread::spawn(move || running.run("a", &FAKE, Some(&dir), &home_path, &env));
        let started = Instant::now();
        while !sign_ins.cancel("a") {
            assert!(started.elapsed() < Duration::from_secs(10), "never started");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(run.join().unwrap(), Ok(Outcome::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(10), "ended at once");
    }

    #[test]
    fn a_sign_in_past_the_limit_times_out() {
        let (_bin, env) = fake("sign-in-win-late");
        let home = Scratch::new("sign-in-win-late-home");
        let started = Instant::now();
        let outcome = SignIns::new(Duration::from_millis(500)).run(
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
}
