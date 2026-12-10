//! Secrets the user gives a session, and the commands that use them.
//!
//! An agent asks for a secret by an environment variable's name with
//! `secret_ask`; the window shows the user a card, and the value it is given
//! comes to the core that runs the session, which keeps it in memory under
//! the session's token. Nothing writes a value anywhere: not the request
//! log, not an answer file, not an event. The agent uses a secret only
//! through `secret_run`, which the core runs with the value in the
//! command's environment, on its standard input, or behind an askpass
//! helper, and answers with the output once every form of every value the
//! session holds is hidden in it. A value lasts until the user forgets it,
//! the session ends, or the core does.

use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::events::{self, Sink};
use crate::show::{self, Answer, SecretRequest};

/// An ask the window shows the user as a card.
pub const SECRET_REQUEST: &str = "secret_request";
/// An ask that ended without an answer: the window closes its card.
pub const SECRET_CANCEL: &str = "secret_cancel";
/// The names a session holds, after any change to them.
pub const SECRETS_CHANGED: &str = "secrets_changed";

pub const ASK_TOOL: &str = "secret_ask";
pub const RUN_TOOL: &str = "secret_run";

/// The fewest characters a value has: a shorter one, hidden wherever it
/// shows, would garble the output.
pub const SHORTEST: usize = 4;

/// The most of a command's output its answer holds, in bytes: the last of
/// it.
pub const OUTPUT_KEPT: usize = 64 * 1024;

/// How long a command runs when the call names no time, and the most it
/// may name, in seconds.
pub const RUN_TIMEOUT: u64 = 120;
pub const RUN_TIMEOUT_MOST: u64 = 600;

/// How long an ask stays open when the tool server never says it stopped
/// waiting: its wait, with room to spare.
const ASK_OPEN: Duration = Duration::from_secs(660);

/// How long the group of a stopped command has to end before it is
/// killed.
const END_GRACE: Duration = Duration::from_secs(2);

pub const NO_SESSION: &str = "Secrets need a session Chord started.";
pub const ENDED: &str = "This ask has ended.";
pub const TOO_SHORT: &str = "A secret needs at least four characters.";

/// The askpass helper's variables: where it reaches the core and what it
/// shows to be let in.
pub const ASKPASS_SOCKET_VAR: &str = "CHORD_ASKPASS_SOCKET";
pub const ASKPASS_TOKEN_VAR: &str = "CHORD_ASKPASS_TOKEN";

pub fn given(name: &str) -> String {
    format!("The user gave {name}. Chord holds it for this session; you have only its name. Use it with secret_run.")
}

pub fn reused(name: &str) -> String {
    format!("{name} is already held and was reused. If it is wrong, ask the user to forget it in Chord, then ask again.")
}

pub fn declined(name: &str) -> String {
    format!("The user declined to give {name}. Do not ask for it again unless they say so.")
}

pub fn timed_out(name: &str) -> String {
    format!("The user did not answer in time. Tell them you can ask for {name} again when they are ready, and ask again only when they say so.")
}

pub fn not_held(name: &str) -> String {
    format!("{name} is not held by this session. Ask for it with secret_ask first.")
}

/// Whether `name` is an environment variable's name as a secret is named:
/// a capital or an underscore, then capitals, digits and underscores, 64
/// at most.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some('A'..='Z' | '_'))
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// How long a session's secrets outlast its last process, for a process
/// under the same token to take them over.
const END_KEPT: Duration = Duration::from_secs(30);

/// The session processes running, by id, with the token each runs under,
/// and how many times each token was bound.
#[derive(Default)]
struct Bound {
    processes: HashMap<String, String>,
    binds: HashMap<String, u64>,
}

impl Bound {
    fn holds(&self, token: &str) -> bool {
        self.processes.values().any(|other| other == token)
    }
}

/// A session's values, by name.
type Values = BTreeMap<String, Zeroizing<String>>;

/// An ask in front of the user.
struct Ask {
    session: String,
    name: String,
    until: Instant,
}

/// A command running with a session's secrets, and why it was stopped, once
/// it is.
struct Running {
    id: String,
    session: String,
    names: Vec<String>,
    stopped: Arc<Mutex<Option<String>>>,
}

/// What [`Secrets::swap`] answers: the text with each held value put as its
/// placeholder, and the names put.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Swapped {
    pub text: String,
    pub names: Vec<String>,
}

/// The names a session holds, as [`SECRETS_CHANGED`] carries them.
#[derive(Debug, Clone, Serialize)]
struct Changed<'a> {
    session: &'a str,
    names: Vec<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The secrets of every session this core runs, the asks open for them and
/// the commands using them.
pub struct Secrets {
    home: PathBuf,
    sink: Arc<dyn Sink>,
    held: Mutex<HashMap<String, Values>>,
    asks: Mutex<HashMap<String, Ask>>,
    runs: Mutex<Vec<Running>>,
    /// The token of each running session process, by the process's id.
    bound: Mutex<Bound>,
    /// How long a session's secrets outlast its last process.
    grace: Mutex<Duration>,
    /// The askpass helper, where something other than the usual places
    /// says where it is.
    helper: Mutex<Option<PathBuf>>,
}

impl Secrets {
    /// The secrets for the core whose home is `home`, its news going to
    /// `sink`. Answers are written where the tool server under `home` waits.
    pub fn new(home: &Path, sink: Arc<dyn Sink>) -> Self {
        Self {
            home: home.to_path_buf(),
            sink,
            held: Mutex::default(),
            asks: Mutex::default(),
            runs: Mutex::default(),
            bound: Mutex::default(),
            grace: Mutex::new(END_KEPT),
            helper: Mutex::default(),
        }
    }

    /// Sets how long a session's secrets outlast its last process.
    #[cfg(test)]
    pub(crate) fn set_grace(&self, grace: Duration) {
        *lock(&self.grace) = grace;
    }

    /// Points the askpass wrapper at `helper`, a `chord-remote`, in place of
    /// the one this process is or the one installed in the home.
    pub fn set_helper(&self, helper: PathBuf) {
        *lock(&self.helper) = Some(helper);
    }

    /// The `chord-remote` the askpass wrapper runs: the one named with
    /// [`Secrets::set_helper`], this process where it is one, or the copy
    /// the app installs in the home.
    #[cfg(unix)]
    fn helper(&self) -> Result<PathBuf, String> {
        if let Some(helper) = lock(&self.helper).clone() {
            return Ok(helper);
        }
        if let Ok(own) = std::env::current_exe() {
            if own.file_stem().is_some_and(|stem| stem == "chord-remote") {
                return Ok(own);
            }
        }
        let installed = crate::hook::daemon_path(&self.home);
        if installed.is_file() {
            return Ok(installed);
        }
        Err("Chord's askpass helper is not installed on this machine.".to_string())
    }

    /// Takes a secret call from the log: an ask is shown to the user or
    /// answered at once, a run is started on a thread of its own and
    /// answered when it ends.
    pub fn request(self: &Arc<Self>, request: SecretRequest) {
        match request.tool.as_str() {
            ASK_TOOL => self.ask(request),
            RUN_TOOL => {
                let secrets = Arc::clone(self);
                std::thread::spawn(move || {
                    let answer = secrets.run(&request);
                    let _ = show::write_answer(&secrets.home, &request.id, &answer);
                });
            }
            _ => {}
        }
    }

    fn answer(&self, id: &str, answer: Answer) {
        let _ = show::write_answer(&self.home, id, &answer);
    }

    fn ask(&self, request: SecretRequest) {
        let refuse = |error: &str| {
            self.answer(
                &request.id,
                Answer {
                    content: None,
                    error: Some(error.to_string()),
                },
            )
        };
        let Some(session) = request.session.clone().filter(|s| !s.trim().is_empty()) else {
            return refuse(NO_SESSION);
        };
        let name = request.arguments["name"].as_str().unwrap_or_default();
        if !valid_name(name) {
            return refuse("name must be an environment variable's name: a capital letter or an underscore, then capitals, digits and underscores, 64 at most.");
        }
        let why = request.arguments["why"].as_str().unwrap_or_default().trim();
        if lock(&self.held)
            .get(&session)
            .is_some_and(|values| values.contains_key(name))
        {
            return self.answer(
                &request.id,
                Answer {
                    content: Some(reused(name)),
                    error: None,
                },
            );
        }
        lock(&self.asks).insert(
            request.id.clone(),
            Ask {
                session: session.clone(),
                name: name.to_string(),
                until: Instant::now() + ASK_OPEN,
            },
        );
        self.sink.emit(
            SECRET_REQUEST,
            json!({
                "id": request.id,
                "name": name,
                "why": why,
                "cwd": request.cwd,
                "session": session,
            }),
        );
    }

    /// The tool server stopped waiting on the call `id`: an open ask is
    /// over and its card closes, and a run is stopped.
    pub fn cancel(&self, id: &str) {
        if lock(&self.asks).remove(id).is_some() {
            self.sink.emit(SECRET_CANCEL, json!({ "id": id }));
        }
        self.stop_runs(|run| run.id == id, "stopped: the call was cancelled");
    }

    /// The user's answer to the ask `id`: the value, or None for "Don't
    /// give it". A value is kept under the ask's session and name.
    pub fn give(&self, id: &str, value: Option<Zeroizing<String>>) -> Result<(), String> {
        let ask = {
            let mut asks = lock(&self.asks);
            match asks.get(id) {
                None => return Err(ENDED.to_string()),
                Some(ask) if ask.until <= Instant::now() => {
                    asks.remove(id);
                    drop(asks);
                    self.sink.emit(SECRET_CANCEL, json!({ "id": id }));
                    return Err(ENDED.to_string());
                }
                Some(_) => {}
            }
            if value
                .as_ref()
                .is_some_and(|value| value.chars().count() < SHORTEST)
            {
                return Err(TOO_SHORT.to_string());
            }
            asks.remove(id).expect("the ask is open")
        };
        match value {
            Some(value) => {
                lock(&self.held)
                    .entry(ask.session.clone())
                    .or_default()
                    .insert(ask.name.clone(), value);
                show::write_answer(
                    &self.home,
                    id,
                    &Answer {
                        content: Some(given(&ask.name)),
                        error: None,
                    },
                )?;
                self.changed(&ask.session);
            }
            None => show::write_answer(
                &self.home,
                id,
                &Answer {
                    content: Some(declined(&ask.name)),
                    error: None,
                },
            )?,
        }
        Ok(())
    }

    /// Drops the value `session` holds as `name`, stops the commands using
    /// it and closes an open ask for it, which is answered as declined.
    /// Forgetting a name not held is no error.
    pub fn forget(&self, session: &str, name: &str) {
        {
            let mut held = lock(&self.held);
            if let Some(values) = held.get_mut(session) {
                values.remove(name);
                if values.is_empty() {
                    held.remove(session);
                }
            }
        }
        self.stop_runs(
            |run| run.session == session && run.names.iter().any(|used| used == name),
            &format!("stopped: the user forgot {name}"),
        );
        let closed: Vec<String> = {
            let mut asks = lock(&self.asks);
            let ids: Vec<String> = asks
                .iter()
                .filter(|(_, ask)| ask.session == session && ask.name == name)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                asks.remove(id);
            }
            ids
        };
        for id in closed {
            self.answer(
                &id,
                Answer {
                    content: Some(declined(name)),
                    error: None,
                },
            );
            self.sink.emit(SECRET_CANCEL, json!({ "id": id }));
        }
        self.changed(session);
    }

    /// The names each session holds, sorted, for every session that holds
    /// any.
    pub fn names(&self) -> BTreeMap<String, Vec<String>> {
        lock(&self.held)
            .iter()
            .filter(|(_, values)| !values.is_empty())
            .map(|(session, values)| (session.clone(), values.keys().cloned().collect()))
            .collect()
    }

    fn names_of(&self, session: &str) -> Vec<String> {
        lock(&self.held)
            .get(session)
            .map(|values| values.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn changed(&self, session: &str) {
        events::emit(
            &self.sink,
            SECRETS_CHANGED,
            &Changed {
                session,
                names: self.names_of(session),
            },
        );
    }

    /// `text` with every value `session` holds put as `{{secret:NAME}}`,
    /// the longest first.
    pub fn swap(&self, session: &str, text: &str) -> Swapped {
        let forms: Vec<Form> = lock(&self.held)
            .get(session)
            .map(|values| {
                values
                    .iter()
                    .map(|(name, value)| Form {
                        name: name.clone(),
                        bytes: Zeroizing::new(value.as_bytes().to_vec()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (swapped, counts) = replace(text.as_bytes(), &sorted(forms), 0, |name| {
            format!("{{{{secret:{name}}}}}")
        });
        Swapped {
            text: String::from_utf8(swapped).unwrap_or_else(|_| text.to_string()),
            names: counts.into_keys().collect(),
        }
    }

    /// Notes that the session process `id` runs under `token`, so its
    /// secrets go when it ends.
    pub fn bind(&self, id: &str, token: &str) {
        if !token.trim().is_empty() {
            let mut bound = lock(&self.bound);
            bound.processes.insert(id.to_string(), token.to_string());
            *bound.binds.entry(token.to_string()).or_insert(0) += 1;
        }
    }

    /// The session process `id` ended. Where no other process runs under
    /// its token, the session's secrets are dropped once the grace is over,
    /// unless a process binds the token again within it, as one does when
    /// the session moves between a conversation and a terminal.
    pub fn ended(self: &Arc<Self>, id: &str) {
        let (token, binds) = {
            let mut bound = lock(&self.bound);
            let Some(token) = bound.processes.remove(id) else {
                return;
            };
            if bound.holds(&token) {
                return;
            }
            let binds = bound.binds.get(&token).copied().unwrap_or(0);
            (token, binds)
        };
        let grace = *lock(&self.grace);
        let secrets = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(grace);
            {
                let mut bound = lock(&secrets.bound);
                if bound.holds(&token) || bound.binds.get(&token).copied().unwrap_or(0) != binds {
                    return;
                }
                bound.binds.remove(&token);
            }
            secrets.drop_session(&token);
        });
    }

    /// Drops every secret `session` holds, stops the commands using them
    /// and closes its open asks.
    pub fn drop_session(&self, session: &str) {
        let held = lock(&self.held).remove(session).is_some();
        self.stop_runs(|run| run.session == session, "stopped: the session ended");
        let closed: Vec<String> = {
            let mut asks = lock(&self.asks);
            let ids: Vec<String> = asks
                .iter()
                .filter(|(_, ask)| ask.session == session)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                asks.remove(id);
            }
            ids
        };
        for id in closed {
            self.sink.emit(SECRET_CANCEL, json!({ "id": id }));
        }
        if held {
            self.changed(session);
        }
    }

    fn stop_runs(&self, which: impl Fn(&Running) -> bool, why: &str) {
        for run in lock(&self.runs).iter().filter(|run| which(run)) {
            lock(&run.stopped).get_or_insert_with(|| why.to_string());
        }
    }

    /// Runs a `secret_run` call to its end and answers it.
    pub fn run(&self, request: &SecretRequest) -> Answer {
        match self.try_run(request) {
            Ok(content) => Answer {
                content: Some(content),
                error: None,
            },
            Err(error) => Answer {
                content: None,
                error: Some(error),
            },
        }
    }

    fn try_run(&self, request: &SecretRequest) -> Result<String, String> {
        let session = request
            .session
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or(NO_SESSION)?;
        let plan = Plan::read(&request.arguments)?;
        #[cfg(not(unix))]
        if plan.askpass.is_some() {
            return Err("askpass needs macOS or Linux.".to_string());
        }
        let stopped = Arc::new(Mutex::new(None));
        // The run is noted while the values are read, so a forget that
        // comes after the read stops it.
        let (used, hidden) = {
            let held = lock(&self.held);
            let values = held.get(session);
            let mut used: Vec<(String, Zeroizing<String>)> = Vec::new();
            for name in plan.names() {
                let value = values
                    .and_then(|values| values.get(name))
                    .ok_or_else(|| not_held(name))?;
                used.push((name.to_string(), value.clone()));
            }
            let hidden: Vec<Form> = values
                .into_iter()
                .flatten()
                .flat_map(|(name, value)| forms(name, value))
                .collect();
            lock(&self.runs).push(Running {
                id: request.id.clone(),
                session: session.to_string(),
                names: plan.names().map(str::to_string).collect(),
                stopped: Arc::clone(&stopped),
            });
            (used, hidden)
        };
        let value = |name: &str| {
            used.iter()
                .find(|(used, _)| used == name)
                .map(|(_, value)| value.clone())
                .expect("every name used is held")
        };
        let ran = (|| {
            #[cfg(unix)]
            let askpass = match &plan.askpass {
                Some(name) => Some(Askpass::open(&self.home, &self.helper()?, value(name))?),
                None => None,
            };
            let env: Vec<(String, Zeroizing<String>)> = plan
                .env
                .iter()
                .map(|name| (name.clone(), value(name)))
                .collect();
            #[cfg(unix)]
            let extra = askpass.as_ref().map(Askpass::env).unwrap_or_default();
            #[cfg(not(unix))]
            let extra: Vec<(String, std::ffi::OsString)> = Vec::new();
            let outcome = execute(
                &plan,
                Path::new(&request.cwd),
                &env,
                &extra,
                plan.stdin.as_deref().map(value),
                &hidden,
                &stopped,
            );
            #[cfg(unix)]
            drop(askpass);
            outcome
        })();
        lock(&self.runs).retain(|run| run.id != request.id);
        let outcome = ran?;
        Ok(outcome.answer(plan.timeout))
    }
}

/// What a `secret_run` call asks for.
struct Plan {
    command: String,
    env: Vec<String>,
    stdin: Option<String>,
    askpass: Option<String>,
    timeout: u64,
}

impl Plan {
    fn read(arguments: &Value) -> Result<Plan, String> {
        let command = arguments["command"]
            .as_str()
            .filter(|command| !command.trim().is_empty())
            .ok_or("secret_run needs a command.")?
            .to_string();
        let env: Vec<String> = match &arguments["env"] {
            Value::Null => Vec::new(),
            Value::String(name) => vec![name.clone()],
            Value::Array(names) => names
                .iter()
                .map(|name| name.as_str().map(str::to_string))
                .collect::<Option<_>>()
                .ok_or("env is a list of names.")?,
            _ => return Err("env is a list of names.".to_string()),
        };
        let one = |key: &str| arguments[key].as_str().map(str::to_string);
        let (stdin, askpass) = (one("stdin"), one("askpass"));
        if env.is_empty() && stdin.is_none() && askpass.is_none() {
            return Err("secret_run needs at least one of env, stdin and askpass.".to_string());
        }
        let plan = Plan {
            command,
            env,
            stdin,
            askpass,
            timeout: arguments["timeout"]
                .as_u64()
                .unwrap_or(RUN_TIMEOUT)
                .clamp(1, RUN_TIMEOUT_MOST),
        };
        if let Some(bad) = plan.names().find(|name| !valid_name(name)) {
            return Err(format!("{bad} is not a secret's name."));
        }
        Ok(plan)
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.env
            .iter()
            .map(String::as_str)
            .chain(self.stdin.as_deref())
            .chain(self.askpass.as_deref())
    }
}

/// How a command ended, and what it printed with the values hidden.
struct Outcome {
    output: String,
    code: Option<i32>,
    timed_out: bool,
    stopped: Option<String>,
    hidden: BTreeMap<String, usize>,
}

impl Outcome {
    fn answer(self, timeout: u64) -> String {
        let mut text = self.output;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        if self.timed_out {
            text.push_str(&format!("timed out after {timeout} s"));
        } else if let Some(stopped) = self.stopped {
            text.push_str(&stopped);
        } else {
            match self.code {
                Some(code) => text.push_str(&format!("exit {code}")),
                None => text.push_str("exit unknown"),
            }
        }
        for (name, times) in &self.hidden {
            let times = if *times == 1 {
                "1 time".to_string()
            } else {
                format!("{times} times")
            };
            text.push_str(&format!("\nChord hid {name} in the output {times}."));
        }
        text
    }
}

/// The last of a command's output, both streams as they are read.
#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    cut: bool,
}

impl Tail {
    fn push(&mut self, piece: &[u8], keep: usize) {
        self.bytes.extend_from_slice(piece);
        if self.bytes.len() > 2 * keep {
            let over = self.bytes.len() - keep;
            self.bytes.drain(..over);
            self.cut = true;
        }
    }

    fn finish(&mut self, keep: usize) {
        if self.bytes.len() > keep {
            let over = self.bytes.len() - keep;
            self.bytes.drain(..over);
            self.cut = true;
        }
    }
}

/// The shell for `text`, leading a process group of its own.
fn shell(text: &str, vars: &HashMap<String, String>) -> std::process::Command {
    let mut command = std::process::Command::new(crate::shell::program(vars));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.args(["-c", text]).process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command
            .arg("/C")
            .raw_arg(text)
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    command
}

/// Runs the command in `folder` with the login environment, the session's
/// own markers left out, and `env` and `extra` over it; feeds it `stdin`
/// and closes it, or gives it nothing to read; and gathers its output
/// until it ends, runs out of time or is stopped.
#[allow(clippy::too_many_arguments)]
fn execute(
    plan: &Plan,
    folder: &Path,
    env: &[(String, Zeroizing<String>)],
    extra: &[(String, std::ffi::OsString)],
    stdin: Option<Zeroizing<String>>,
    hidden: &[Form],
    stopped: &Mutex<Option<String>>,
) -> Result<Outcome, String> {
    use std::process::Stdio;
    let vars = &crate::env::environment().vars;
    let mut command = shell(&plan.command, vars);
    crate::adapter::prepare_process(&mut command, folder, vars);
    for (name, value) in env {
        command.env(name, value.as_str());
    }
    for (name, value) in extra {
        command.env(name, value);
    }
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not run the command: {e}"))?;
    let group = child.id();
    if let (Some(mut pipe), Some(value)) = (child.stdin.take(), stdin) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(value.as_bytes());
        });
    }
    // Enough is kept past the cap that a value cut at the front is wholly
    // in what is dropped once the values are hidden.
    let margin = hidden
        .iter()
        .map(|form| form.bytes.len())
        .max()
        .unwrap_or(0);
    let keep = OUTPUT_KEPT + margin;
    let tail = Arc::new(Mutex::new(Tail::default()));
    let (done, finished) = std::sync::mpsc::channel();
    let readers: Vec<Box<dyn Read + Send>> = [
        child
            .stdout
            .take()
            .map(|out| Box::new(out) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|err| Box::new(err) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    let streams = readers.len();
    for mut reader in readers {
        let (tail, done) = (Arc::clone(&tail), done.clone());
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => lock(&tail).push(&buffer[..n], keep),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = done.send(());
        });
    }
    let until = Instant::now() + Duration::from_secs(plan.timeout);
    let mut timed_out = false;
    let status = loop {
        if let Ok(Some(status)) = child.try_wait() {
            break Some(status);
        }
        if Instant::now() >= until {
            timed_out = true;
        }
        if timed_out || lock(stopped).is_some() {
            crate::user_command::end_group(group, END_GRACE);
            break child.wait().ok();
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // What the command left running in its group holds the output open, and
    // the secrets it was given: it ends with the command.
    let mut left = streams;
    let gathered = Instant::now() + END_GRACE;
    while left > 0 {
        let wait = gathered.saturating_duration_since(Instant::now());
        if finished.recv_timeout(wait).is_ok() {
            left -= 1;
        } else {
            break;
        }
    }
    if left > 0 {
        crate::user_command::end_group(group, END_GRACE);
        let more = Instant::now() + END_GRACE;
        while left > 0
            && finished
                .recv_timeout(more.saturating_duration_since(Instant::now()))
                .is_ok()
        {
            left -= 1;
        }
    }
    let (bytes, cut) = {
        let mut tail = lock(&tail);
        tail.finish(keep);
        (std::mem::take(&mut tail.bytes), tail.cut)
    };
    let bytes = Zeroizing::new(bytes);
    let (shown, counts) = replace(
        &bytes,
        &sorted(hidden.to_vec()),
        if cut { margin } else { 0 },
        |name| format!("[{name}]"),
    );
    let mut output = String::from_utf8_lossy(&shown).into_owned();
    if cut {
        output.insert_str(0, "[output before the last 64 KB left out]\n");
    }
    Ok(Outcome {
        output,
        code: status.and_then(|status| exit_code(&status)),
        timed_out,
        stopped: lock(stopped).clone(),
        hidden: counts,
    })
}

#[cfg(unix)]
fn exit_code(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
}

#[cfg(not(unix))]
fn exit_code(status: &std::process::ExitStatus) -> Option<i32> {
    status.code()
}

/// One form a value may show in, and the name it is hidden as.
#[derive(Clone)]
struct Form {
    name: String,
    bytes: Zeroizing<Vec<u8>>,
}

/// Every form of `value` hidden in output: the value itself, its base64,
/// standard and URL-safe, padded and not, percent-encoded, JSON-escaped and
/// hex, lower and upper case. Each once.
fn forms(name: &str, value: &str) -> Vec<Form> {
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
    use base64::Engine;
    let bytes = value.as_bytes();
    let hex = |upper: bool| {
        let digits: &[u8; 16] = if upper {
            b"0123456789ABCDEF"
        } else {
            b"0123456789abcdef"
        };
        let mut out = Vec::with_capacity(bytes.len() * 2);
        for byte in bytes {
            out.push(digits[usize::from(byte >> 4)]);
            out.push(digits[usize::from(byte & 15)]);
        }
        out
    };
    let mut percent = Vec::with_capacity(bytes.len() * 3);
    for byte in bytes {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(byte) {
            percent.push(*byte);
        } else {
            percent.extend_from_slice(format!("%{byte:02X}").as_bytes());
        }
    }
    let json = serde_json::to_string(value).unwrap_or_default();
    let json = json
        .strip_prefix('"')
        .and_then(|json| json.strip_suffix('"'))
        .unwrap_or(value)
        .as_bytes()
        .to_vec();
    let mut all: Vec<Vec<u8>> = vec![
        bytes.to_vec(),
        STANDARD.encode(bytes).into_bytes(),
        STANDARD_NO_PAD.encode(bytes).into_bytes(),
        URL_SAFE.encode(bytes).into_bytes(),
        URL_SAFE_NO_PAD.encode(bytes).into_bytes(),
        percent,
        json,
        hex(false),
        hex(true),
    ];
    all.sort();
    all.dedup();
    all.into_iter()
        .filter(|form| !form.is_empty())
        .map(|form| Form {
            name: name.to_string(),
            bytes: Zeroizing::new(form),
        })
        .collect()
}

/// The forms, longest first.
fn sorted(mut forms: Vec<Form>) -> Vec<Form> {
    forms.sort_by_key(|form| std::cmp::Reverse(form.bytes.len()));
    forms
}

/// `bytes` with each of `forms` put as `put(name)`, in one pass from the
/// front, the first of `forms` that matches at a place winning. What
/// starts before `skip` is left out unless a form that reaches past it
/// starts there. Answers the bytes and how many times each name was put.
fn replace(
    bytes: &[u8],
    forms: &[Form],
    skip: usize,
    put: impl Fn(&str) -> String,
) -> (Vec<u8>, BTreeMap<String, usize>) {
    let mut starts = [false; 256];
    for form in forms {
        starts[usize::from(form.bytes[0])] = true;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut counts = BTreeMap::new();
    let mut at = 0;
    while at < bytes.len() {
        let found = starts[usize::from(bytes[at])]
            .then(|| {
                forms
                    .iter()
                    .find(|form| bytes[at..].starts_with(&form.bytes))
            })
            .flatten();
        match found {
            Some(form) => {
                out.extend_from_slice(put(&form.name).as_bytes());
                *counts.entry(form.name.clone()).or_insert(0) += 1;
                at += form.bytes.len();
            }
            None => {
                if at >= skip {
                    out.push(bytes[at]);
                }
                at += 1;
            }
        }
    }
    (out, counts)
}

/// `text` with every form of each value in `secrets`, given as name and
/// value, put as `[NAME]`, the longest first. Answers the text and how many
/// times each name was put.
pub fn hide(text: &str, secrets: &[(&str, &str)]) -> (String, BTreeMap<String, usize>) {
    let all: Vec<Form> = secrets
        .iter()
        .flat_map(|(name, value)| forms(name, value))
        .collect();
    let (hidden, counts) = replace(text.as_bytes(), &sorted(all), 0, |name| format!("[{name}]"));
    (String::from_utf8_lossy(&hidden).into_owned(), counts)
}

/// Whether the askpass helper may answer `prompt` with the value: a
/// password or passphrase prompt, and nothing else, so a host key's yes or
/// no is never answered with it.
pub fn password_prompt(prompt: &str) -> bool {
    let prompt = prompt.trim().to_lowercase();
    prompt.contains("passphrase") || (prompt.contains("password") && prompt.ends_with(':'))
}

/// Whether two tokens are the same, taking as long whichever byte differs.
#[cfg(unix)]
fn same_token(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// A token no one can guess, as hex.
#[cfg(unix)]
fn fresh_token() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(bytes.as_mut()).expect("OS randomness");
    let mut token = Zeroizing::new(String::with_capacity(64));
    for byte in bytes.iter() {
        token.push_str(&format!("{byte:02x}"));
    }
    token
}

/// The askpass of one run: a private folder holding a socket the core
/// answers on and the wrapper the command's askpass variables name, and
/// the token that lets the wrapper in. All of it goes when the run ends.
#[cfg(unix)]
struct Askpass {
    folder: PathBuf,
    socket: PathBuf,
    wrapper: PathBuf,
    token: Zeroizing<String>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    serving: Option<std::thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl Askpass {
    fn open(home: &Path, helper: &Path, value: Zeroizing<String>) -> Result<Askpass, String> {
        use std::os::unix::fs::DirBuilderExt;
        let tag: String = fresh_token()[..16].to_string();
        let run = crate::home::dir(home).join("run");
        crate::daemon::private_folder(&run)?;
        let mut folder = run.join(format!("askpass-{tag}"));
        if folder.join("askpass.sock").as_os_str().len() > crate::daemon::SOCKET_PATH_MOST {
            folder =
                Path::new("/tmp").join(format!("chord-{}-askpass-{tag}", crate::daemon::own_uid()));
        }
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&folder)
            .map_err(|e| format!("could not make {}: {e}", folder.display()))?;
        let socket = folder.join("askpass.sock");
        let wrapper = folder.join("askpass");
        let made = (|| {
            let listener = std::os::unix::net::UnixListener::bind(&socket)
                .map_err(|e| format!("could not listen on {}: {e}", socket.display()))?;
            listener
                .set_nonblocking(true)
                .map_err(|e| format!("could not listen on {}: {e}", socket.display()))?;
            let quoted = helper.to_string_lossy().replace('\'', r"'\''");
            crate::executable::write(
                &wrapper,
                format!("#!/bin/sh\nexec '{quoted}' askpass \"$@\"\n"),
            )
            .map_err(|e| format!("could not write {}: {e}", wrapper.display()))?;
            Ok::<_, String>(listener)
        })();
        let listener = match made {
            Ok(listener) => listener,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&folder);
                return Err(error);
            }
        };
        let token = fresh_token();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let serving = {
            let (stop, token) = (Arc::clone(&stop), token.clone());
            std::thread::spawn(move || loop {
                if stop.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                match listener.accept() {
                    Ok((stream, _)) => answer_askpass(stream, &token, &value),
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            })
        };
        Ok(Askpass {
            folder,
            socket,
            wrapper,
            token,
            stop,
            serving: Some(serving),
        })
    }

    /// What the command is given: every askpass variable naming the
    /// wrapper, the socket and the token.
    fn env(&self) -> Vec<(String, std::ffi::OsString)> {
        let wrapper = self.wrapper.clone().into_os_string();
        vec![
            ("SSH_ASKPASS".to_string(), wrapper.clone()),
            ("SSH_ASKPASS_REQUIRE".to_string(), "force".into()),
            ("SUDO_ASKPASS".to_string(), wrapper.clone()),
            ("GIT_ASKPASS".to_string(), wrapper),
            (
                ASKPASS_SOCKET_VAR.to_string(),
                self.socket.clone().into_os_string(),
            ),
            (ASKPASS_TOKEN_VAR.to_string(), self.token.as_str().into()),
        ]
    }
}

#[cfg(unix)]
impl Drop for Askpass {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(serving) = self.serving.take() {
            let _ = serving.join();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The most a helper's question may be.
#[cfg(unix)]
const ASKED_MOST: u64 = 16 * 1024;

/// Answers one helper: the value, after `1`, for this user with the run's
/// token and a password prompt; `0` for anything else.
#[cfg(unix)]
fn answer_askpass(stream: std::os::unix::net::UnixStream, token: &str, value: &str) {
    let mut stream = stream;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let own = crate::daemon::peer_uid(&stream).is_ok_and(|uid| uid == crate::daemon::own_uid());
    let mut line = Vec::new();
    let read = std::io::BufRead::read_until(
        &mut std::io::BufReader::new(Read::take(&stream, ASKED_MOST)),
        b'\n',
        &mut line,
    );
    let asked: Value = serde_json::from_slice(&line).unwrap_or(Value::Null);
    let let_in = own
        && read.is_ok()
        && same_token(
            asked["token"].as_str().unwrap_or_default().as_bytes(),
            token.as_bytes(),
        )
        && password_prompt(asked["prompt"].as_str().unwrap_or_default());
    if let_in {
        let mut reply = Zeroizing::new(Vec::with_capacity(value.len() + 1));
        reply.push(b'1');
        reply.extend_from_slice(value.as_bytes());
        let _ = stream.write_all(&reply);
    } else {
        let _ = stream.write_all(b"0");
    }
}

/// `chord-remote askpass <prompt>`, which a command's askpass variables
/// name through the run's wrapper: prints the value and a newline for a
/// password prompt the core lets through, and answers 0; prints nothing and
/// answers 1 otherwise.
pub fn askpass(prompt: &str) -> i32 {
    #[cfg(unix)]
    {
        let (Ok(socket), Ok(token)) = (
            std::env::var(ASKPASS_SOCKET_VAR),
            std::env::var(ASKPASS_TOKEN_VAR).map(Zeroizing::new),
        ) else {
            return 1;
        };
        let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&socket) else {
            return 1;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut asked = serde_json::to_vec(&json!({ "token": token.as_str(), "prompt": prompt }))
            .unwrap_or_default();
        asked.push(b'\n');
        if stream.write_all(&asked).is_err() {
            return 1;
        }
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut reply = Zeroizing::new(Vec::new());
        if stream.read_to_end(&mut reply).is_err() {
            return 1;
        }
        match reply.split_first() {
            Some((b'1', value)) => {
                let mut out = std::io::stdout().lock();
                if out.write_all(value).is_err() || out.write_all(b"\n").is_err() {
                    return 1;
                }
                let _ = out.flush();
                0
            }
            _ => 1,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = prompt;
        1
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
