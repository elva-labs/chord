//! The usage limits of each account on this machine, read with no session
//! running and kept between runs.
//!
//! An integrated session asks its agent for the account's limits as it
//! goes. An account whose sessions run in terminals, or whose integrated
//! session sits between turns, has nobody asking, so its figures are read
//! here: the agent's own binary is started for the one question, in a
//! folder of the workbench's own that only the user can write and under the
//! account's directory, asked for the limits with no turn, and ended.
//! Each harness's adapter says how, through [`Reader`]: Claude Code is
//! asked through its stream's usage control request, Codex through its
//! app-server's rate limits request, and Antigravity CLI through its own
//! `/usage` command. None of the questions reaches a model. A
//! harness whose adapter gives no reader has no limits read or held, and
//! what its sessions report of them is not kept either.
//!
//! A read is asked for by the window, for an account it has a session of,
//! and is made only when it is due: when the newest full read of the
//! account's limits, whoever made it, is five minutes old where the window
//! saw a session of the account work since, or half an hour old where it
//! did not, and when no read of the account is under way already. A read
//! that fails holds back the
//! next for a minute, then for twice as long each time it fails again, up
//! to an hour. One read runs at a time on the machine, so a window that
//! asks for many accounts at once starts their processes one after
//! another.
//!
//! A harness whose read starts a sign-in when the account has no login,
//! as Antigravity CLI's does, is read only once a session of the account
//! has ended a turn in this run, which it could not have done without a
//! login, and never before. A read that finds no login holds back every
//! later one until another turn of the account ends.
//!
//! A read that fails says why as a kind, which the window words: no login,
//! a login with no plan limits, no directory for the account, no binary,
//! an agent too old to answer, an answer of a shape not known here, no
//! answer in time, or a failure in the agent's own words. The last failure
//! of each account is kept in memory, not in the file, beside when the
//! failures hold the next read back to and what it waits on, until a read
//! works.
//!
//! The user may ask for one read of an account now. It skips the hold of
//! failed reads and the figures' freshness, and nothing else: it is refused
//! while a read of the account is under way, within a minute of the newest
//! read's end, and wherever a read waits on a turn, so it never starts a
//! sign-in the schedule would not.
//!
//! What an integrated session's agent reports reaches the same figures on
//! the way to the window, so the figures of an account a session reads as
//! it goes are fresh and none is read for it here while the session's
//! reports keep coming. The figures of the last full read of each account
//! are kept in a file of the workbench's own on the machine, so a restart
//! shows them, with their age, until new ones come.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::adapter::{prepare_process, process, CLAUDE_CONFIG_VAR};
use crate::claude_harness::CLAUDE_CODE_HARNESS;
use crate::claude_stream::usage_limits;
use crate::codex_app_server::{limit_windows, merge};
use crate::codex_harness::CODEX_HARNESS;
use crate::codex_history::{Answer, AppServer, Ask, LATE as CODEX_LATE};
use crate::env::find_on_path;
use crate::events::Sink;
use crate::integrated::{
    kept_windows, now_seconds, Event, LimitWindow, INTEGRATED_EVENT, LIMITS_AGE,
};
use crate::short_lived::{Gone, Line, ShortLived};

/// How long a whole read may take, from the start of the agent's process
/// to its answer.
pub const READ_WAIT: Duration = Duration::from_secs(20);
/// How long the figures of a full read stand, in seconds, before a read of
/// the account is due again where a session of it worked since: as long as
/// an integrated session's own.
const FRESH_FOR: u64 = LIMITS_AGE.as_secs();
/// How long they stand where none did, so that only the account's use
/// elsewhere can have moved them.
const QUIET_FOR: u64 = 30 * 60;
/// How long after the newest read of an account ends a read by hand may be
/// made, in seconds.
pub const REFRESH_AFTER: u64 = 60;
/// How long the first failed read holds back the next, in seconds, and the
/// longest any does.
const RETRY_FIRST: u64 = 60;
const RETRY_MOST: u64 = 60 * 60;
/// The most accounts the file keeps, the most recently read first.
const KEEP_ACCOUNTS: usize = 32;
/// The file, in the workbench's own directory in the home.
const LIMITS_FILE: &str = "limits.json";
/// The folder the agents are started in, beside the file.
const READ_FOLDER: &str = "limits";

/// What makes `claude` a stream that answers control requests. No
/// conversation is kept of it, and it starts none of the servers the
/// user's configuration names. Safe mode leaves the user's hooks, plugins
/// and instructions unloaded, and only the user's own settings are read,
/// never a project's or a folder's, whose helpers would run. Both are
/// flags, so a version without them refuses to start rather than start
/// with everything loaded.
const CLAUDE_ARGS: &[&str] = &[
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--safe-mode",
    "--setting-sources",
    "user",
];
/// Safe mode as Claude Code's environment has it, set to agree with the
/// flag whatever the shell set it to.
const CLAUDE_SAFE_MODE_VAR: &str = "CLAUDE_CODE_SAFE_MODE";
/// What Claude Code's stream is gone with where it did not answer in time.
const CLAUDE_LATE: &str = "Claude Code did not answer in time";

/// Why a read of an account's limits came to nothing, as the window is told
/// it: a kind, and the agent's own words where it gave some. The window
/// words each kind itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Unread {
    /// The account has no login.
    SignedOut,
    /// The login answers with no plan and no plan limits, as one with an
    /// API key or through a cloud provider does, and as Claude Code does
    /// where it has no login at all: its answer does not tell them apart.
    NoPlan,
    /// The account's directory is not there, so nobody has signed in to it.
    NoFolder,
    /// The agent's binary is not on the PATH.
    Missing,
    /// The agent is too old to answer the question.
    TooOld,
    /// It answered, in a shape not known here.
    Unknown,
    /// It did not answer in time.
    Late,
    /// It could not be started, ended without answering, or refused, with
    /// its own words or the system's where there are some.
    Failed {
        #[serde(skip_serializing_if = "Option::is_none")]
        words: Option<String>,
    },
}

/// The most of an agent's words a failure keeps, in bytes.
const WORDS_KEEP: usize = 200;

impl Unread {
    /// A failure in these words: their first line alone, cut down to
    /// `WORDS_KEEP` bytes, and none where that line is empty.
    pub fn failed(words: impl Into<String>) -> Self {
        let words = words.into();
        let mut first = words
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .trim_end_matches('.')
            .to_string();
        if crate::integrated::cut(&mut first, WORDS_KEEP) {
            first.push('…');
        }
        Self::Failed {
            words: (!first.is_empty()).then_some(first),
        }
    }

    /// A failure with no words of the agent's, as when it ended.
    pub fn ended() -> Self {
        Self::Failed { words: None }
    }
}

/// The last failed read of an account, where none has worked since: why,
/// and when it ended, in seconds since the epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    #[serde(flatten)]
    pub unread: Unread,
    pub at: u64,
}

/// What a read of an account waits on that no time ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Wait {
    /// A turn of a session of the account to end in this run: none has,
    /// or none has since a read found no login.
    Turn,
}

/// Where the reads of an account stand, beside the figures held for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadState {
    /// A read of the account is under way, or waits for the one before it.
    pub reading: bool,
    /// The last read that failed, where none has worked since.
    pub failure: Option<Failure>,
    /// When the failures hold the next read back to, in seconds since the
    /// epoch, where they do and no turn is waited on.
    pub next_read_at: Option<u64>,
    /// When a read by hand may next be made, in seconds since the epoch: a
    /// minute after the newest read ended. None where none has.
    pub refresh_at: Option<u64>,
    /// What a read waits on that no time ends, where one does.
    pub waits: Option<Wait>,
}

/// Why a read by hand was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    /// A read of the account is under way.
    Reading,
    /// The newest read ended under a minute ago.
    Soon,
    /// The read waits for a turn of the account to end.
    Turn,
}

/// What a read by hand comes to: the figures then held, or why none was
/// made.
pub type Refreshed = Result<Option<Event>, Refused>;

/// The figures held for an account and where its reads stand, as the
/// window is told them, with why a read by hand was not made where it was
/// asked for and refused.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Told {
    pub limits: Option<Event>,
    pub state: ReadState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<Refused>,
}

/// What a window tells of the turns of an account's sessions that ended in
/// its run of the window: an id of the run, made once when the run starts,
/// and how many turns ended in it, never none. A count is the window's own
/// and is compared only with the last count the same run told, so no clock
/// of the window's is compared with one of this machine's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turns {
    run: String,
    ends: u64,
}

/// The longest id of a run that is taken.
const RUN_ID_LONGEST: usize = 64;

impl Turns {
    /// The turns a window told, where it told both the id and the count
    /// and the id is one that is taken; none otherwise, as an older window
    /// tells none.
    pub fn told(run: Option<String>, ends: Option<u64>) -> Option<Self> {
        let run = run.filter(|run| !run.is_empty() && run.len() <= RUN_ID_LONGEST)?;
        Some(Self { run, ends: ends? })
    }
}

/// What a read of an account's limits waits on before it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Login {
    /// Nothing: the harness's read cannot start a sign-in.
    Unasked,
    /// A turn of a session of the account having ended in this run, since
    /// the read would start a sign-in without a login, and after a read
    /// found none, a turn that ended after it. What the window tells of
    /// them, or None where it tells nothing, which holds every read.
    TurnEnds(Option<Turns>),
}

/// The account's limits, read by the agent's binary on the PATH of `env`
/// under the account's directory where one is given, or the agent's own,
/// started in `folder`, as the agent's adapter reads them. An error for an
/// agent whose limits are not read, one that cannot be started, and one
/// that answers with no limits or none in time.
#[cfg(test)]
pub(crate) fn test_read(
    agent: &str,
    env: &HashMap<String, String>,
    config_dir: Option<&Path>,
    folder: &Path,
    wait: Duration,
) -> Result<Event, Unread> {
    read(
        &crate::adapter::Registry::default(),
        agent,
        env,
        config_dir,
        folder,
        wait,
    )
}

pub fn read(
    registry: &crate::adapter::Registry,
    agent: &str,
    env: &HashMap<String, String>,
    config_dir: Option<&Path>,
    folder: &Path,
    wait: Duration,
) -> Result<Event, Unread> {
    let deadline = Instant::now() + wait;
    let reader = registry
        .adapter_for(agent)
        .and_then(|adapter| adapter.limits())
        .ok_or_else(|| Unread::failed(format!("no limits are read for {agent}")))?;
    reader.read(env, config_dir, folder, deadline)
}

/// How the usage limits of a harness's account are read with no session
/// running. They are held under the harness's directory for the account,
/// as its description names it, which is the directory the read is started
/// under where the account names one.
pub trait Reader: Send + Sync {
    /// The account's limits, read by the harness's binary on the PATH of
    /// `env` under `config_dir`, the account's directory, or the harness's
    /// own where none is given, started in `folder`. Every wait ends by
    /// `deadline`.
    fn read(
        &self,
        env: &HashMap<String, String>,
        config_dir: Option<&Path>,
        folder: &Path,
        deadline: Instant,
    ) -> Result<Event, Unread>;

    /// Whether a read starts a sign-in where the account has no login. Such
    /// a read is made only once a turn of the account has ended, and is
    /// always given the account's directory.
    fn signs_in(&self) -> bool {
        false
    }
}

/// Claude Code's limits, asked of its stream with a usage control request.
pub struct ClaudeCodeLimits;

pub static CLAUDE_CODE_LIMITS: ClaudeCodeLimits = ClaudeCodeLimits;

impl Reader for ClaudeCodeLimits {
    fn read(
        &self,
        env: &HashMap<String, String>,
        config_dir: Option<&Path>,
        folder: &Path,
        deadline: Instant,
    ) -> Result<Event, Unread> {
        let mut control = ClaudeControl::start(env, config_dir, folder, deadline)?;
        claude_limits(&mut control)
    }
}

/// Codex's limits, asked of its app-server with a rate limits request
/// after the handshake.
pub struct CodexLimits;

pub static CODEX_LIMITS: CodexLimits = CodexLimits;

impl Reader for CodexLimits {
    fn read(
        &self,
        env: &HashMap<String, String>,
        config_dir: Option<&Path>,
        folder: &Path,
        deadline: Instant,
    ) -> Result<Event, Unread> {
        if find_on_path(env, &CODEX_HARNESS.binary).is_none() {
            return Err(Unread::Missing);
        }
        let mut server =
            AppServer::start(env, config_dir, folder, deadline).map_err(Unread::failed)?;
        server.handshake().map_err(codex_unread)?;
        codex_limits(&mut server)
    }
}

/// Antigravity CLI's limits, from its answer to its own `/usage` command.
/// No variable moves its folder, which is always under the home, so the
/// read is run with the home that holds the account's directory, whatever
/// home the environment names: it reads the login that directory keeps.
pub struct AntigravityLimits;

pub static ANTIGRAVITY_LIMITS: AntigravityLimits = AntigravityLimits;

impl Reader for AntigravityLimits {
    fn read(
        &self,
        env: &HashMap<String, String>,
        config_dir: Option<&Path>,
        folder: &Path,
        deadline: Instant,
    ) -> Result<Event, Unread> {
        let home = config_dir.and_then(Path::parent).ok_or(Unread::NoFolder)?;
        let mut env = env.clone();
        let home = home.to_string_lossy().into_owned();
        if cfg!(windows) {
            env.insert("USERPROFILE".into(), home.clone());
        }
        env.insert("HOME".into(), home);
        crate::antigravity_limits::ask(&env, folder, deadline).map_err(|failure| {
            use crate::antigravity_limits::Failure;
            match failure {
                Failure::Missing => Unread::Missing,
                Failure::SignedOut => Unread::SignedOut,
                Failure::NoPlan => Unread::NoPlan,
                Failure::Unknown => Unread::Unknown,
                Failure::Late => Unread::Late,
                Failure::Failed(words) => words.map_or_else(Unread::ended, Unread::failed),
            }
        })
    }

    fn signs_in(&self) -> bool {
        true
    }
}

/// Claude Code's limits, from its answer to a usage control request. The
/// behaviours a full answer adds come from a scan of the past week's
/// transcripts, which the limits do not need. An answer with no rate
/// limits and no plan is what a login with no plan limits gives, an API
/// key's or a cloud provider's, and a missing login gives the same. A plan
/// with no rate limits is a read that failed for now, as while Claude
/// Code's own fetch of the usage fails.
pub(crate) fn claude_limits(control: &mut dyn Ask) -> Result<Event, Unread> {
    match control.ask("get_usage", json!({ "skip_behaviors": true })) {
        Answer::Result(body) => match usage_limits(&body) {
            Some((plan, windows)) => Ok(taken_now(crate::claude_stream::AGENT, plan, windows)),
            None if body["rate_limits"].is_null() && body["subscription_type"].is_null() => {
                Err(Unread::NoPlan)
            }
            None if body["rate_limits"].is_null() => Err(Unread::ended()),
            None => Err(Unread::Unknown),
        },
        Answer::Refused(error) if too_old(&error) => Err(Unread::TooOld),
        Answer::Refused(error) => Err(Unread::failed(error)),
        Answer::Gone(error) if error == CLAUDE_LATE => Err(Unread::Late),
        Answer::Gone(_) => Err(Unread::ended()),
        Answer::TooLong => Err(Unread::Unknown),
    }
}

/// Whether Claude Code refused the usage request as one it does not know,
/// as a version from before it does.
fn too_old(error: &str) -> bool {
    let error = error.to_lowercase();
    error.contains("unsupported control request") || error.contains("is not supported")
}

/// Codex's limits, from its answer to a rate limits request. The details
/// of the credits that reset a limit are a read of their own, which the
/// limits do not need.
pub(crate) fn codex_limits(server: &mut dyn Ask) -> Result<Event, Unread> {
    match server.ask(
        "account/rateLimits/read",
        json!({ "excludeResetCreditDetails": true }),
    ) {
        Answer::Result(result) if result["rateLimits"].is_object() => {
            let mut limits = json!({});
            merge(&mut limits, &result["rateLimits"]);
            let (plan, windows) = limit_windows(&limits);
            Ok(taken_now(crate::codex_app_server::AGENT, plan, windows))
        }
        Answer::Result(_) => Err(Unread::Unknown),
        answer => Err(codex_unread(answer)),
    }
}

/// Why Codex gave no answer, from what came back instead. Its app-server
/// refuses an account with no login as needing authentication.
fn codex_unread(answer: Answer) -> Unread {
    match answer {
        Answer::Refused(error) => {
            let lower = error.to_lowercase();
            if ["authentication required", "not signed in", "unauthorized"]
                .iter()
                .any(|said| lower.contains(said))
            {
                Unread::SignedOut
            } else {
                Unread::failed(error)
            }
        }
        Answer::Gone(error) if error == CODEX_LATE => Unread::Late,
        Answer::Gone(_) => Unread::ended(),
        Answer::TooLong | Answer::Result(_) => Unread::Unknown,
    }
}

/// The figures of a full read taken now.
fn taken_now(agent: &str, plan: Option<String>, windows: Vec<LimitWindow>) -> Event {
    let now = now_seconds();
    Event::Limits {
        agent: agent.to_string(),
        plan,
        windows,
        read_at: Some(now),
        taken_at: now,
    }
}

/// Claude Code's stream, started to answer control requests and nothing
/// else.
struct ClaudeControl {
    process: ShortLived,
    next: u64,
}

impl ClaudeControl {
    fn start(
        env: &HashMap<String, String>,
        config_dir: Option<&Path>,
        folder: &Path,
        deadline: Instant,
    ) -> Result<Self, Unread> {
        let name = CLAUDE_CODE_HARNESS.binary;
        let binary = find_on_path(env, &name).ok_or(Unread::Missing)?;
        let mut command = process(&binary, env);
        command.args(CLAUDE_ARGS);
        prepare_process(&mut command, folder, env);
        command.env(CLAUDE_SAFE_MODE_VAR, "1");
        if let Some(dir) = config_dir {
            command.env(CLAUDE_CONFIG_VAR, dir);
        }
        // Claude Code's lines do not begin with the request they answer.
        let process = ShortLived::start(command, deadline, |_| None)
            .map_err(|e| Unread::failed(e.to_string()))?;
        Ok(Self { process, next: 0 })
    }
}

impl Ask for ClaudeControl {
    /// A control request of the kind `subtype` names, with `params` beside
    /// it, and the body of its answer. Whatever else Claude Code says in the
    /// meantime is passed over.
    fn ask(&mut self, subtype: &str, params: Value) -> Answer {
        self.next += 1;
        let id = format!("limits-{}", self.next);
        let mut request = if params.is_object() {
            params
        } else {
            json!({})
        };
        request["subtype"] = json!(subtype);
        let line = json!({ "type": "control_request", "request_id": id, "request": request });
        if let Err(error) = self.process.write(&line.to_string()) {
            return Answer::Gone(format!("could not write to claude: {error}"));
        }
        loop {
            let text = match self.process.next() {
                Ok(Line::Whole(text)) => text,
                Ok(Line::Long(_)) => continue,
                Err(Gone::Late) => return Answer::Gone(CLAUDE_LATE.into()),
                Err(Gone::Ended) => {
                    return Answer::Gone("Claude Code ended before it answered".into())
                }
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let response = &value["response"];
            if value["type"] != "control_response" || response["request_id"] != id.as_str() {
                continue;
            }
            return if response["subtype"] == "success" {
                Answer::Result(response["response"].clone())
            } else {
                Answer::Refused(
                    response["error"]
                        .as_str()
                        .unwrap_or("Claude Code refused")
                        .to_string(),
                )
            };
        }
    }
}

// ---- the figures of each account ----

/// What is known of one account's limits: the agent's, in the directory
/// the agent keeps the account in.
type Key = (String, PathBuf);

/// The figures of one account: the plan, the windows, when the last full
/// read was taken and when a figure last moved, as a limits event has them.
#[derive(Debug, Clone, PartialEq)]
struct Figures {
    plan: Option<String>,
    windows: Vec<LimitWindow>,
    read_at: Option<u64>,
    taken_at: u64,
}

impl Figures {
    /// The figures of a limits event as JSON gives them, from the file or on
    /// the way to the window. A window of a shape not known here is left
    /// out; figures with no time they were taken are none.
    fn of(value: &Value) -> Option<Self> {
        let windows = value["windows"]
            .as_array()?
            .iter()
            .filter_map(|window| serde_json::from_value::<LimitWindow>(window.clone()).ok());
        Some(Self {
            plan: value["plan"].as_str().map(str::to_string),
            windows: kept_windows(windows),
            read_at: value["readAt"].as_u64(),
            taken_at: value["takenAt"].as_u64()?,
        })
    }

    fn of_event(event: &Event) -> Option<Self> {
        match event {
            Event::Limits {
                plan,
                windows,
                read_at,
                taken_at,
                ..
            } => Some(Self {
                plan: plan.clone(),
                windows: windows.clone(),
                read_at: *read_at,
                taken_at: *taken_at,
            }),
            _ => None,
        }
    }

    fn event(&self, agent: &str) -> Event {
        Event::Limits {
            agent: agent.to_string(),
            plan: self.plan.clone(),
            windows: self.windows.clone(),
            read_at: self.read_at,
            taken_at: self.taken_at,
        }
    }

    /// Whether these figures stand over `other`: a figure of theirs moved
    /// later, or at the same second after a later read.
    fn over(&self, other: &Self) -> bool {
        self.taken_at > other.taken_at
            || (self.taken_at == other.taken_at && self.read_at > other.read_at)
    }

    /// These figures with the windows `other` has that they lack, each as
    /// `other` last had it. A window the account has does not leave because
    /// one report names fewer, as a push between reads does. The plan and
    /// the last read are `other`'s where these have none.
    fn filled_from(mut self, other: &Self) -> Self {
        let missing: Vec<LimitWindow> = other
            .windows
            .iter()
            .filter(|held| {
                !self
                    .windows
                    .iter()
                    .any(|window| window.kind == held.kind && window.model == held.model)
            })
            .cloned()
            .collect();
        self.windows.extend(missing);
        self.windows = kept_windows(self.windows);
        if self.plan.is_none() {
            self.plan = other.plan.clone();
        }
        if self.read_at.is_none() {
            self.read_at = other.read_at;
        }
        self
    }
}

/// What is known of one account.
#[derive(Debug, Default)]
struct Account {
    /// The figures shown: those whose figures moved last.
    figures: Option<Figures>,
    /// When the newest full read of the account was taken, whichever
    /// figures it came with, in seconds since the epoch.
    last_read: Option<u64>,
    /// A read of the account is under way, or waits for its turn.
    reading: bool,
    /// How many reads have failed since the last that did not, and when
    /// the last of them ended, in seconds since the epoch.
    failures: u32,
    failed_at: u64,
    /// The last count of turn ends each run of a window told of the
    /// account, the one heard from longest ago first, at most [`RUNS_KEPT`].
    runs: Vec<(String, u64)>,
    /// A turn of the account has ended in this run, as a window said.
    turn_heard: bool,
    /// The last read found no login, and no turn has been heard of since
    /// that is certain to have ended after it.
    signed_out: bool,
    /// The last failed read, where none has worked since.
    failure: Option<Failure>,
    /// When the newest read made here ended, in seconds since the epoch.
    ended_at: Option<u64>,
}

impl Account {
    /// Takes what `login` tells of the turns of the account. Any run telling
    /// a count above none says a turn has ended in this run. A sign-out
    /// hold is lifted only by a run this machine knew before the answer or
    /// has baselined since, telling a count above its last: a run heard of
    /// for the first time is baselined at what it tells and lifts nothing,
    /// and a count that goes down is a baseline again. So a window that
    /// starts, restarts or reconnects can keep a hold a turn longer and
    /// never lift it early, and no time is compared.
    fn note(&mut self, login: &Login) {
        let Login::TurnEnds(Some(turns)) = login else {
            return;
        };
        let rose = match self.runs.iter().position(|(run, _)| *run == turns.run) {
            Some(at) => {
                let (run, last) = self.runs.remove(at);
                self.runs.push((run, turns.ends));
                turns.ends > last
            }
            None => {
                if self.runs.len() >= RUNS_KEPT {
                    self.runs.remove(0);
                }
                self.runs.push((turns.run.clone(), turns.ends));
                false
            }
        };
        if turns.ends > 0 {
            self.turn_heard = true;
        }
        if rose {
            self.signed_out = false;
        }
    }

    /// When a read by hand may next be made: a minute after the newest
    /// read, made here or reported, ended.
    fn refresh_at(&self) -> Option<u64> {
        self.ended_at
            .max(self.last_read)
            .map(|at| at.saturating_add(REFRESH_AFTER))
    }

    /// Where the reads stand, with `login` as the window asks.
    fn state(&self, login: &Login) -> ReadState {
        let waits = (!self.signed_in(login)).then_some(Wait::Turn);
        // A failure older than the newest read, a session's own among them,
        // says nothing of the figures held.
        let failure = self
            .failure
            .clone()
            .filter(|failure| self.last_read.is_none_or(|read| failure.at >= read));
        let next_read_at = (self.failures > 0 && waits.is_none())
            .then(|| self.failed_at.saturating_add(retry_after(self.failures)));
        ReadState {
            reading: self.reading,
            failure,
            next_read_at,
            refresh_at: self.refresh_at(),
            waits,
        }
    }

    /// Takes what a read made here came to at `now`, a read by hand as
    /// any other: one that fails is one more failure, its wait starting
    /// when it ended. Says whether figures were taken that the file keeps.
    fn ended(&mut self, outcome: Result<Event, Unread>, now: u64) -> bool {
        self.ended_at = Some(now);
        let unread = match outcome.map(|event| Figures::of_event(&event)) {
            Ok(Some(figures)) => {
                self.failures = 0;
                self.signed_out = false;
                self.failure = None;
                return self.take(figures);
            }
            Ok(None) => Unread::Unknown,
            Err(unread) => unread,
        };
        self.failures = self.failures.saturating_add(1);
        self.failed_at = now;
        if unread == Unread::SignedOut {
            self.signed_out = true;
        }
        self.failure = Some(Failure { unread, at: now });
        false
    }

    /// Whether `login` lets a read be made: always where none is asked
    /// for, and otherwise once a turn has been heard of, and since the last
    /// read found no login a turn heard of after it, where one did.
    fn signed_in(&self, login: &Login) -> bool {
        match login {
            Login::Unasked => true,
            Login::TurnEnds(_) => self.turn_heard && !self.signed_out,
        }
    }

    /// Whether a read is due at `now`: the newest full read is `fresh_for`
    /// seconds old or was taken before `since`, or there is none, and no
    /// failed read holds the next back. A read under way is not
    /// considered.
    fn due(&self, now: u64, fresh_for: u64, since: Option<u64>) -> bool {
        if self.failures > 0 && now < self.failed_at.saturating_add(retry_after(self.failures)) {
            return false;
        }
        self.last_read.is_none_or(|read_at| {
            now.saturating_sub(read_at) >= fresh_for || since.is_some_and(|since| read_at < since)
        })
    }

    /// Takes figures over those held where they stand over them, and their
    /// read where it is newer than any before. A plan-only report (with no
    /// windows, as from an ACP session's `_meta`) updates the plan on held
    /// figures without moving their timestamps or dropping their windows.
    /// Says whether what the file keeps changed, which is when it is
    /// written.
    fn take(&mut self, figures: Figures) -> bool {
        if figures.windows.is_empty() {
            if let Some(mut held) = self.figures.take() {
                if !held.windows.is_empty() {
                    let changed = figures.plan.is_some() && figures.plan != held.plan;
                    if changed {
                        held.plan = figures.plan;
                    }
                    let save = changed && held.read_at.is_some();
                    self.figures = Some(held);
                    return save;
                }
                self.figures = Some(held);
            }
        }
        let read_newer = figures.read_at > self.last_read;
        if read_newer {
            self.last_read = figures.read_at;
        }
        self.figures = Some(match self.figures.take() {
            Some(held) if figures.over(&held) => figures.filled_from(&held),
            Some(held) => held.filled_from(&figures),
            None => figures,
        });
        read_newer
    }
}

/// How many runs of a window are kept for an account, the one heard from
/// longest ago dropped first: a run dropped is heard of for the first time
/// when it tells again.
const RUNS_KEPT: usize = 16;

/// How long `failures` failed reads in a row hold back the next, in
/// seconds: a minute after the first, twice as long after each since, and
/// never more than an hour.
fn retry_after(failures: u32) -> u64 {
    let doublings = failures.saturating_sub(1).min(16);
    RETRY_FIRST.saturating_mul(1 << doublings).min(RETRY_MOST)
}

#[derive(Default)]
struct State {
    /// Whether the file was read.
    loaded: bool,
    accounts: HashMap<Key, Account>,
    /// The account of each integrated session tapped, by the session's id,
    /// from its start till its end.
    sessions: HashMap<String, Key>,
}

/// The time now in seconds since the epoch, from the system's clock or a
/// test's.
type Clock = Box<dyn Fn() -> u64 + Send + Sync>;

/// The limits of every account on the machine, and the reads of them.
pub struct Limits {
    state: Mutex<State>,
    /// Held by the read under way, so one runs at a time on the machine.
    turn: Mutex<()>,
    /// Held while the file is written, so a later write is of later
    /// figures.
    writing: Mutex<()>,
    file: Option<PathBuf>,
    clock: Clock,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Limits {
    /// The limits kept in the workbench's directory in `home`, or kept
    /// nowhere without a home.
    pub fn new(home: Option<&Path>) -> Self {
        Self::with(
            home.map(|home| crate::home::dir(home).join(LIMITS_FILE)),
            Box::new(now_seconds),
        )
    }

    fn with(file: Option<PathBuf>, clock: Clock) -> Self {
        Self {
            state: Mutex::default(),
            turn: Mutex::default(),
            writing: Mutex::default(),
            file,
            clock,
        }
    }

    /// The state, with the file read into it the first time.
    fn state(&self) -> MutexGuard<'_, State> {
        let mut state = lock(&self.state);
        if !state.loaded {
            state.loaded = true;
            if let Some(file) = &self.file {
                load(file, &mut state);
            }
        }
        state
    }

    /// The folder the agents are started in to read, beside the file: the
    /// workbench's own, made where it is not there, and kept to the user
    /// alone, so no settings of anyone else's are found in it. An error
    /// with nowhere to keep it.
    pub fn folder(&self) -> Result<PathBuf, String> {
        let folder = self
            .file
            .as_deref()
            .and_then(Path::parent)
            .ok_or("there is no folder to read in")?
            .join(READ_FOLDER);
        own_folder(&folder).map_err(|e| format!("{} could not be made: {e}", folder.display()))?;
        Ok(folder)
    }

    /// The figures held for the agent's account in `dir`, without reading.
    pub fn held(&self, agent: &str, dir: &Path) -> Option<Event> {
        let state = self.state();
        let figures = state.accounts.get(&key(agent, dir))?.figures.as_ref()?;
        Some(figures.event(agent))
    }

    /// Whether a window of the account integrated session `session` runs
    /// under is used up, as its figures held say, at `now`: Some with the
    /// latest of when they reset, where every one says. None where none
    /// is, a window whose reset has passed among them, or the session is
    /// not one tapped.
    pub fn spent(&self, session: &str, now: u64) -> Option<Option<u64>> {
        let state = self.state();
        let key = state.sessions.get(session)?;
        let figures = state.accounts.get(key)?.figures.as_ref()?;
        let spent: Vec<Option<u64>> = figures
            .windows
            .iter()
            .filter(|window| window.percent >= 100.0)
            .map(|window| window.resets_at)
            .filter(|resets| resets.is_none_or(|at| at > now))
            .collect();
        if spent.is_empty() {
            return None;
        }
        Some(
            spent
                .into_iter()
                .collect::<Option<Vec<u64>>>()
                .and_then(|at| at.into_iter().max()),
        )
    }

    /// Reads the account's limits with `read` where a read is due, and
    /// answers with the figures then held. `worked` says a session of the
    /// account worked since the figures were read, which makes them due
    /// sooner. A read of the account under way is not doubled: the figures
    /// held are the answer, and the read under way brings its own. A read
    /// waits for the one under way on the machine to end, and is not made
    /// where figures that landed in the meantime made it needless.
    pub fn poll(
        &self,
        agent: &str,
        dir: &Path,
        worked: bool,
        read: impl FnOnce() -> Result<Event, Unread>,
    ) -> Option<Event> {
        self.poll_since(agent, dir, worked, None, read)
    }

    /// As [`Limits::poll`], with a read due as well where the newest was
    /// taken before `since`, in seconds since the epoch: a time that a
    /// read taken before says nothing of, as when a window has started
    /// over. A failed read holds the next back all the same.
    pub fn poll_since(
        &self,
        agent: &str,
        dir: &Path,
        worked: bool,
        since: Option<u64>,
        read: impl FnOnce() -> Result<Event, Unread>,
    ) -> Option<Event> {
        self.poll_after(agent, dir, worked, since, Login::Unasked, read)
    }

    /// As [`Limits::poll_since`], with no read made until `login` lets
    /// one be, and a read that finds no login holding back the next until
    /// it does again.
    pub fn poll_after(
        &self,
        agent: &str,
        dir: &Path,
        worked: bool,
        since: Option<u64>,
        login: Login,
        read: impl FnOnce() -> Result<Event, Unread>,
    ) -> Option<Event> {
        let key = key(agent, dir);
        let fresh_for = if worked { FRESH_FOR } else { QUIET_FOR };
        let ready = |account: &Account, now: u64| {
            account.signed_in(&login) && account.due(now, fresh_for, since)
        };
        {
            let mut state = self.state();
            let now = (self.clock)();
            let account = state.accounts.entry(key.clone()).or_default();
            account.note(&login);
            if account.reading || !ready(account, now) {
                return account.figures.as_ref().map(|figures| figures.event(agent));
            }
            account.reading = true;
        }
        self.made(&key, ready, read);
        self.held(agent, dir)
    }

    /// Reads the account's limits now, as when the user asks for them: past
    /// what holds the next read back after failed ones, and however fresh
    /// the figures held are. It is refused while a read of the account is
    /// under way, within [`REFRESH_AFTER`] of the newest read's end, and
    /// where `login` does not let a read be made: a read that waits on a
    /// turn waits for one all the same, and one that found no login is not
    /// made again until a turn ends. A read by hand that fails is one more
    /// failure, as a read the poll made would be.
    pub fn refresh(
        &self,
        agent: &str,
        dir: &Path,
        login: Login,
        read: impl FnOnce() -> Result<Event, Unread>,
    ) -> Refreshed {
        let key = key(agent, dir);
        let refused = |account: &Account, now: u64| {
            if account.reading {
                Some(Refused::Reading)
            } else if !account.signed_in(&login) {
                Some(Refused::Turn)
            } else if account.refresh_at().is_some_and(|at| now < at) {
                Some(Refused::Soon)
            } else {
                None
            }
        };
        {
            let mut state = self.state();
            let now = (self.clock)();
            let account = state.accounts.entry(key.clone()).or_default();
            account.note(&login);
            if let Some(why) = refused(account, now) {
                return Err(why);
            }
            account.reading = true;
        }
        // The account is marked as being read, which the second look is
        // not to count.
        let ready = |account: &Account, now: u64| {
            account.signed_in(&login) && account.refresh_at().is_none_or(|at| now >= at)
        };
        if self.made(&key, ready, read) {
            Ok(self.held(agent, dir))
        } else {
            Err(Refused::Soon)
        }
    }

    /// Makes the read of an account marked as being read, once the read
    /// under way on the machine has ended and where `ready` still lets it
    /// be made, then takes what it came to. Says whether it was made.
    fn made(
        &self,
        key: &Key,
        ready: impl Fn(&Account, u64) -> bool,
        read: impl FnOnce() -> Result<Event, Unread>,
    ) -> bool {
        let outcome = {
            let _turn = lock(&self.turn);
            let due = {
                let state = self.state();
                let now = (self.clock)();
                state
                    .accounts
                    .get(key)
                    .is_none_or(|account| ready(account, now))
            };
            // A read that panics fails like any other, so the account is
            // not left marked as being read.
            due.then(|| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
                    .unwrap_or_else(|_| Err(Unread::failed("the read of the limits panicked")))
            })
        };
        let saved = {
            let mut state = self.state();
            let now = (self.clock)();
            let account = state.accounts.entry(key.clone()).or_default();
            account.reading = false;
            outcome.map(|outcome| account.ended(outcome, now))
        };
        if saved == Some(true) {
            self.save();
        }
        saved.is_some()
    }

    /// Where the reads of the agent's account in `dir` stand, with `login`
    /// as the window says it.
    pub fn state_of(&self, agent: &str, dir: &Path, login: Login) -> ReadState {
        let mut state = self.state();
        let account = state.accounts.entry(key(agent, dir)).or_default();
        account.note(&login);
        account.state(&login)
    }

    /// Takes the figures of a limits event an integrated session of the
    /// agent's account in `dir` sent, as JSON. Figures that came from a
    /// newer full read are kept in the file.
    pub fn heard(&self, agent: &str, dir: &Path, event: &Value) {
        let Some(figures) = Figures::of(event) else {
            return;
        };
        let saved = self
            .state()
            .accounts
            .entry(key(agent, dir))
            .or_default()
            .take(figures);
        if saved {
            self.save();
        }
    }

    /// A sink for an integrated session of the agent's account in `dir`:
    /// every event goes on to `sink`, and the limits reach this account's
    /// figures on the way.
    pub fn tap(self: &Arc<Self>, sink: Arc<dyn Sink>, agent: &str, dir: PathBuf) -> Arc<dyn Sink> {
        Arc::new(Tap {
            sink,
            limits: Arc::clone(self),
            agent: agent.to_string(),
            dir,
        })
    }

    /// Writes the figures of every account's last full read to the file,
    /// whole, through a file beside it, so a reader finds the old figures
    /// or the new. A file that cannot be written is left as it was.
    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let _writing = lock(&self.writing);
        let text = kept(&self.state()).to_string();
        let Some(folder) = file.parent() else {
            return;
        };
        let temporary = folder.join(format!(".{LIMITS_FILE}.{}", std::process::id()));
        let written = std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(&temporary, text))
            .and_then(|()| std::fs::rename(&temporary, file));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
    }
}

fn key(agent: &str, dir: &Path) -> Key {
    (agent.to_string(), dir.to_path_buf())
}

/// Makes `folder` where it is not there, and leaves it to the user alone.
#[cfg(unix)]
fn own_folder(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// Makes `folder` where it is not there. A folder in the user's profile is
/// the user's alone.
#[cfg(not(unix))]
fn own_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)
}

/// The file's contents: every account with a full read, the most recently
/// read first, and no more than [`KEEP_ACCOUNTS`] of them.
fn kept(state: &State) -> Value {
    let mut accounts: Vec<(&Key, &Figures)> = state
        .accounts
        .iter()
        .filter_map(|(key, account)| Some((key, account.figures.as_ref()?)))
        .filter(|(_, figures)| figures.read_at.is_some())
        .collect();
    accounts.sort_by(|a, b| b.1.read_at.cmp(&a.1.read_at).then_with(|| a.0.cmp(b.0)));
    accounts.truncate(KEEP_ACCOUNTS);
    let accounts: Vec<Value> = accounts
        .into_iter()
        .map(|((agent, dir), figures)| {
            json!({
                "agent": agent,
                "dir": dir,
                "plan": figures.plan,
                "windows": figures.windows,
                "readAt": figures.read_at,
                "takenAt": figures.taken_at,
            })
        })
        .collect();
    json!({ "accounts": accounts })
}

/// Reads the file into `state`. A file that is not there or does not read
/// is none, and an account of a shape not known here is left out.
fn load(file: &Path, state: &mut State) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    for entry in value["accounts"].as_array().into_iter().flatten() {
        let (Some(agent), Some(dir)) = (entry["agent"].as_str(), entry["dir"].as_str()) else {
            continue;
        };
        let Some(figures) = Figures::of(entry) else {
            continue;
        };
        state
            .accounts
            .entry(key(agent, Path::new(dir)))
            .or_default()
            .take(figures);
    }
}

/// An integrated session's sink with the account's limits on the way.
struct Tap {
    sink: Arc<dyn Sink>,
    limits: Arc<Limits>,
    agent: String,
    dir: PathBuf,
}

impl Sink for Tap {
    fn emit(&self, event: &str, payload: Value) {
        if event == INTEGRATED_EVENT {
            match (payload["type"].as_str(), payload["id"].as_str()) {
                (Some("limits"), _) => self.limits.heard(&self.agent, &self.dir, &payload),
                (Some("ready"), Some(id)) => {
                    self.limits
                        .state()
                        .sessions
                        .insert(id.to_string(), key(&self.agent, &self.dir));
                }
                (Some("ended"), Some(id)) => {
                    self.limits.state().sessions.remove(id);
                }
                _ => {}
            }
        }
        self.sink.emit(event, payload);
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
