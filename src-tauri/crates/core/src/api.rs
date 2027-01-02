//! The core as one object: what a window or a daemon calls.
//!
//! Every method is synchronous and may take a while: a `git status` on a
//! large tree, a slow `.zshrc`. The caller decides which thread that costs.
//! The desktop app runs them on its blocking pool so the window keeps
//! painting; the daemon gives each request a thread of its own.

#[cfg(test)]
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use portable_pty::PtySize;
use serde::Serialize;

use crate::account;
use crate::adapter::{self, LaunchCtx, Surface};
use crate::events::{self, Output, Sink};
use crate::plugins::Started;
use crate::pty::Sessions;
use crate::watch::Watchers;
use crate::{activity, env, git, hook, project, pty, shell, transcripts, watch};

#[path = "api_answers.rs"]
pub(crate) mod answers;
#[path = "api_goal_seat.rs"]
mod goal_seat;
#[path = "api_moving.rs"]
mod moving;
#[path = "api_phone.rs"]
mod phone;
#[path = "api_phone_approvals.rs"]
mod phone_approvals;
#[path = "phone_command_offers.rs"]
pub(crate) mod phone_command_offers;
#[path = "phone_command_run.rs"]
pub(crate) mod phone_command_run;
#[path = "api_projects.rs"]
mod projects;
#[path = "api_review.rs"]
mod review;
#[path = "api_reviewers.rs"]
mod reviewers;
#[path = "api_taken.rs"]
mod taken_in;
pub(crate) use taken_in::REMOVED;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectReport {
    pub id: String,
    /// Absolute path to the binary, when one was found.
    pub path: Option<String>,
    pub caps: Option<adapter::Caps>,
    /// False when the login shell could not be read. It changes what a missing
    /// binary means, so the pane can say something more useful than "not found".
    pub from_login_shell: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spawned {
    /// Handle for `pty_write`, `pty_resize` and `pty_kill`.
    pub pty_id: String,
    /// The agent's own id for the conversation, chosen here so the workbench
    /// knows it from the first byte rather than after the transcript lands.
    /// None for an agent that mints its own: `session_identified` follows
    /// once the agent has written it down.
    pub session_id: Option<String>,
    /// The mode the start was held to go no further than. None where it was
    /// given none, or named a mode of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most_mode: Option<String>,
}

/// What a terminal session is started with, before its process is: the
/// agent's command, the files of the session's own it is given, and its id
/// when the workbench knows it.
struct Prepared {
    command: portable_pty::CommandBuilder,
    files: SessionFiles,
    session_id: Option<String>,
}

pub const SESSION_IDENTIFIED: &str = "session_identified";

/// What a terminal resume of a conversation held at the point it went back
/// to fails with, before the reason: the window asks the user, and on a yes
/// starts it again saying the user agreed.
pub const HELD: &str = "held";

/// Why a terminal resume of a held conversation is refused.
const TERMINAL_HELD: &str = "This conversation went back to an earlier message, and a terminal would bring back what that left out. Send it a message in Chord first, or agree to bring that back.";

/// Why a start is refused that names both a team for its run and the run
/// it is started in: a session is the lead of one run or a member of one.
const TEAM_AND_JOINING: &str =
    "A session is started either as the lead of a team's run or into the run it is started from, never both.";

/// Why a start that leads a team's run is refused while agents are
/// switched off in the settings.
const AGENTS_OFF: &str =
    "Agents and teams are switched off in the settings, so no team's run begins until they are on again.";

/// Why a session that follows a workflow is not started: it would have no
/// start tool to hand its work out with.
pub const NO_TOOLS: &str = "This session follows a workflow, which hands out its work with Chord's tools, and this machine has no tool server to give it them. Pick an agent to start one alone instead.";

/// An agent that mints its own ids has written one down.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionIdentified {
    pub pty_id: String,
    pub session_id: String,
    pub title: Option<String>,
}

/// A directory, for picking a project on a machine with no folder dialog.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub path: String,
}

/// An account whose limits are read: the directory they are held under,
/// the one the read is given where it is given one, and what a read waits
/// on.
struct LimitsAccount {
    dir: PathBuf,
    given: Option<PathBuf>,
    login: crate::limits::Login,
}

/// A goal request the store did not keep, for its engine to be told:
/// the engine it went to, what it asked, and the goal it left there, or
/// for a clear the goal it cleared; None where the engine refused it.
struct GoalUndo<'a> {
    engine: &'a dyn crate::goals::Engine,
    ask: crate::goals::Ask,
    done: Option<&'a crate::goals::Goal>,
}

fn harness_poll_interval(pending: bool) -> Option<std::time::Duration> {
    pending.then(|| std::time::Duration::from_millis(100))
}

struct HarnessMonitor {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Drop for HarnessMonitor {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct HarnessReservation {
    slots: Arc<Mutex<HashMap<String, String>>>,
    key: String,
}

impl Drop for HarnessReservation {
    fn drop(&mut self) {
        self.slots
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.key);
    }
}

pub struct Core {
    daemon: bool,
    project_reports: Mutex<projects::Reports>,
    pub(crate) questions: Arc<Mutex<Vec<crate::conduct_questions::Open>>>,
    pub(crate) phone_choices: Mutex<crate::conduct_questions::Receipts>,
    pub(crate) clones: crate::cloning::Jobs,
    pub(crate) clone_keys: crate::cloning::Offers,
    pub(crate) streams: crate::browser_stream::Streams,
    pub(crate) presentations: crate::presentations::Transfers,
    pub(crate) pictures: crate::history_picture::Transfers,
    pub(crate) history_checks: crate::history_repair::Progress,
    pub(crate) repaired: crate::history_repair::Repaired,
    registry: adapter::SharedRegistry,
    desired_harnesses: adapter::SharedRegistry,
    saved_harnesses: Mutex<HashMap<String, (String, Arc<adapter::Registry>)>>,
    /// Serializes publication with starts and tracks terminal harnesses.
    harness_reload: Arc<Mutex<HashMap<String, String>>>,
    manifest_watcher: Mutex<Option<HarnessMonitor>>,
    authors: crate::message_authors::Authors,
    pub sessions: Arc<Sessions>,
    /// The integrated sessions, beside the ptys.
    pub integrated: Arc<crate::integrated::Sessions>,
    /// The agents of earlier processes that still have a message.
    old_agents: Arc<taken_in::OldAgents>,
    /// What collects the messages phones leave in the account.
    pub(crate) mailbox: std::sync::OnceLock<Arc<crate::mailbox::Mailbox>>,
    /// The ids this process is served by, see [`Core::serves_as`].
    instances: Mutex<std::collections::HashSet<String>>,
    pub watchers: Arc<Watchers>,
    pub sink: Arc<dyn Sink>,
    home: Option<PathBuf>,
    processes: crate::processes::Processes,
    /// None without a home directory, where there is nowhere to keep them.
    plugins: Option<crate::plugins::Plugins>,
    /// None without a home directory, for the same reason.
    settings: Option<Arc<crate::settings::Store>>,
    /// The secrets the sessions here were given, none without a home
    /// directory, where no tool server reaches the core.
    secrets: Option<Arc<crate::secrets::Secrets>>,
    /// The keys of the machine's reviewer endpoints.
    reviewer_keys: Arc<crate::reviewer::services::Keys>,
    /// The machine's session store, none without a home directory.
    session_store: Option<Arc<crate::session_store::SessionStore>>,
    window_records: Option<crate::window_records::WindowRecords>,
    /// Goal requests and engines' reports, in order per conversation.
    goal_lanes: Arc<crate::goals::Lanes>,
    /// Chord's goal loop, which hears the integrated sessions' turns.
    goal_loop: Arc<crate::goal_loop::GoalLoop>,
    /// The reviewer of commands pinned here, none without a home directory.
    reviews: Option<Arc<crate::review_worker::Host>>,
    /// What judges in a test in place of a harness's judge.
    #[cfg(all(test, unix))]
    judging: goal_seat::Judging,
    /// The Chord account on this machine, none without a home directory.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    account: Option<crate::account_here::AccountHere>,
    /// The prompt calls the window has yet to answer, each with the time
    /// its hook stops waiting.
    deadlines: Arc<crate::show::Deadlines>,
    /// The usage limits of each account on the machine.
    limits: Arc<crate::limits::Limits>,
    /// How each integrated session running was started, by its id, so it
    /// can be started again the same way.
    runs: Arc<std::sync::Mutex<HashMap<String, Run>>>,
    /// The points conversations went back to, held until their transcripts
    /// hold the cut themselves.
    held: Arc<crate::rewind::Held>,
    /// The sign-ins the user asked for that are running.
    sign_ins: Arc<crate::sign_in::SignIns>,
    /// What each start said of the session or pty it started, for a client
    /// that did not start it.
    running: Arc<crate::running::Running>,
    /// The starts in the chats folder the user let go from its trust card
    /// while it held files the workbench did not write, each good for one
    /// start.
    passes: Arc<std::sync::Mutex<Vec<Pass>>>,
    /// The tokens of the integrated sessions whose start is under way: a
    /// lead's run no end asked meanwhile ends, and no other start of the
    /// session begins.
    leading: Arc<std::sync::Mutex<Vec<String>>>,
    move_gate: std::sync::RwLock<()>,
    phone_starts: phone::Starts,
    team_summaries: Mutex<phone_approvals::Summaries>,
    /// The sessions held, as other devices are told of them.
    pub(crate) sessions_held: Arc<crate::sessions_held::Kept>,
}

/// One start in the chats folder the user let go: of the agent, under the
/// account whose configuration directory is given, while the folder held
/// no more than the files named, until the time given.
#[derive(Debug, Clone)]
struct Pass {
    agent: String,
    config_dir: Option<PathBuf>,
    folder: PathBuf,
    foreign: Vec<String>,
    until: std::time::Instant,
}

/// How long a start the user let go from the trust card waits to be made.
const PASS_LASTS: std::time::Duration = std::time::Duration::from_secs(120);

/// Why a terminal start in a folder inside the chats folder is refused
/// where the agent would trust it only by the chats folder's own record.
fn beneath_chats(folder: &Path, product: &str) -> String {
    format!(
        "{}: {} is inside Chord's chats folder, and {product} would trust it only because the chats folder is trusted. Start it as a conversation in Chord to be asked about it.",
        crate::integrated::UNTRUSTED,
        folder.display()
    )
}

/// Which of a start's model and effort are the user's last choice for
/// the agent rather than picked for this session. A lead's fresh start
/// with a team replaces such a one with what the team gives its lead, and
/// keeps it where the team gives none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct LastChosen {
    #[serde(default)]
    pub model: bool,
    #[serde(default)]
    pub effort: bool,
}

/// What holds a start beside the settings it names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartHold {
    /// The mode the session goes no further than where the start names
    /// none, and starts in where its agent recorded none.
    pub most: Option<String>,
    /// The mode it starts in where the start names none and its agent
    /// recorded none.
    pub kept: Option<String>,
    /// It reads only because nothing says whether it does, not because the
    /// user or its agent chose it.
    pub precaution: bool,
}

/// How an integrated session was started: what [`Core::integrated_start`]
/// was given, its conversation's id where the workbench knows it, and what
/// undoing the going back that started it goes back to.
#[derive(Debug, Clone)]
#[cfg_attr(test, derive(Default))]
struct Run {
    policy: Option<crate::conversation_policy::Selection>,
    agent: String,
    project: PathBuf,
    cwd: Option<PathBuf>,
    session: Option<String>,
    token: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    effort: Option<String>,
    /// The agent's own settings it runs on, by key.
    agent_settings: crate::integrated::AgentValues,
    config_dir: Option<String>,
    /// The whole account the session runs under, as the window said it:
    /// each harness's directory, none for a harness's own. None where it
    /// was not said.
    account: Option<crate::account::Dirs>,
    /// The Codex profile the session runs under, by name.
    profile: Option<String>,
    instructions: Option<String>,
    start_only: bool,
    afresh: bool,
    compact_at: Option<u64>,
    cache_ttl: Option<String>,
    reads_only: bool,
    hold: StartHold,
    /// The agent's id of the session that started this one, if one did.
    starter: Option<String>,
    /// Whether `cwd` is a worktree made for this session.
    made_worktree: bool,
    /// The request of the plugin's start this session is, if it is one.
    plugin_start: Option<String>,
    /// The agent's id of the session this one goes on from the notes of,
    /// for the plugins.
    continues: Option<String>,
    /// What the session's row reads as in the window, for the plugins.
    name: Option<String>,
    /// The team a lead is started with, by name: its run begins with the
    /// session.
    team: Option<String>,
    /// Whether the lead is started again leading `team`, as its row says,
    /// rather than beginning its run: see [`Core::integrated_start`].
    again: bool,
    /// Whether the lead takes `team` up partway through its conversation,
    /// beginning its run anew: see [`Core::integrated_start`].
    from_here: bool,
    /// Which of `model` and `effort` are the user's last choice.
    last_chosen: LastChosen,
    /// What the session that asked for this one says of it, so it joins
    /// the run that session is in.
    joining: Option<crate::run::Joining>,
    /// The context, in tokens, past which a Claude Code session is told
    /// once in a turn to bring its notes up to date and end the turn.
    wrap_up_at: Option<u64>,
    undo: Option<Undo>,
    /// Where the running session was started to compact, once it is.
    compaction: Option<crate::integrated::Compaction>,
    /// The conversation a fresh one forks from, on its first start only.
    fork: Option<Fork>,
    /// Where a fork that has said nothing yet was forked from. It goes to
    /// the session store with the fork's first message, as a harness keeps
    /// nothing of a fork until then.
    unsaid_fork: Option<UnsaidFork>,
    /// The harness's own agent the session runs as, by name, as the window
    /// asked: see [`Core::runs_as`].
    harness_agent: Option<String>,
}

/// Where a fork was forked from, until its first message: the conversation
/// it goes on from, when, in milliseconds since the epoch, the message of
/// the user's it was forked before, or None for the end, and the point it
/// goes on from in the harness's own terms where the harness names one.
/// The window keeps it with the fork's row until then, and starts the row
/// again with it after a restart, so the fork is made again from the same
/// point however the original went on meanwhile.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsaidFork {
    pub from: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

/// Why a fork cannot be made again from the point it was first forked at.
const NO_LONGER_HELD: &str =
    "the conversation it was forked from no longer holds the point it was forked at";

/// What a start forks: a running session's conversation, or, for a fork
/// nothing was said in yet, the conversation it was forked from again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forking {
    From(ForkFrom),
    Again(UnsaidFork),
}

/// A conversation a run forks from: its id, and the point the fork goes on
/// from in the harness's own terms, or None for its end.
#[derive(Debug, Clone)]
struct Fork {
    from: String,
    at: Option<String>,
}

/// What the window asks a session be forked from: the running session, by
/// the id its start answered, and the message of the user's it forks
/// before, or None for the end of its conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkFrom {
    pub run: String,
    #[serde(default)]
    pub message: Option<String>,
}

/// A session recorded as a member of a team's run as it starts, and what
/// records it again once its harness gives its id.
struct Joined {
    home: PathBuf,
    joining: crate::run::Joining,
    token: String,
    folder: PathBuf,
    reads_only: bool,
}

/// Where a conversation's transcript is, for the usage log.
pub struct UsageTranscript<'a> {
    /// The harness whose conversation it is.
    pub agent: &'a str,
    pub project: &'a Path,
    pub cwd: Option<&'a Path>,
    pub session: &'a str,
    pub config_dir: Option<&'a str>,
}

/// The conversation as it was before going back: its id, and the entry it
/// was held at then, where it was.
#[derive(Debug, Clone)]
struct Undo {
    briefing: Option<crate::briefings::Briefing>,
    session: String,
    at: Option<String>,
}

/// A shell command an integrated session runs, by run and call: the
/// command and the folder it runs in, once the input says.
type Followed = HashMap<(String, String), Option<(String, Option<String>)>>;

/// The sink the core hands to the ptys and the watcher: everything reaches
/// the window as it would, and the three events the plugins follow reach
/// them on the way past.
struct Overheard {
    notifications: Option<Arc<crate::notifications::Host>>,
    inner: Arc<dyn Sink>,
    plugins: crate::plugins::Plugins,
    /// The secrets the sessions hold, which go when a terminal session ends.
    secrets: Arc<crate::secrets::Secrets>,
    /// The shell commands integrated sessions are running.
    commands: Mutex<Followed>,
}

/// How many shell commands of integrated sessions are followed at once. A
/// call whose run ended before it finished is never taken off, so past
/// this all of them are let go, and one still running is not heard.
const COMMANDS_FOLLOWED: usize = 256;

impl Overheard {
    /// Follows an integrated session's shell commands from the call to its
    /// end, and tells the plugins of each that finished.
    fn integrated(&self, payload: &serde_json::Value) {
        let text = |key: &str| payload.get(key).and_then(|value| value.as_str());
        let (Some(run), Some(call)) = (text("id"), text("call")) else {
            return;
        };
        let key = (run.to_string(), call.to_string());
        let mut commands = self.commands.lock().expect("commands lock");
        match text("type") {
            Some("toolStarted") if text("kind") == Some("command") => {
                if commands.len() >= COMMANDS_FOLLOWED {
                    commands.clear();
                }
                commands.insert(key, None);
            }
            Some("toolInput") => {
                let input = &payload["input"];
                if let (Some(command), Some(slot)) =
                    (input["command"].as_str(), commands.get_mut(&key))
                {
                    let cwd = input["cwd"].as_str().map(str::to_string);
                    *slot = Some((command.to_string(), cwd));
                }
            }
            Some("toolFinished") => {
                let Some(Some((command, cwd))) = commands.remove(&key) else {
                    return;
                };
                drop(commands);
                self.plugins.command_ran(crate::plugins::Ran {
                    pty: Some(run),
                    session: None,
                    call,
                    command: &command,
                    cwd: cwd.as_deref(),
                    ok: payload["error"] != true,
                    output: text("output").unwrap_or_default(),
                    truncated: payload["truncated"] == true,
                });
            }
            _ => {}
        }
    }
}

impl Sink for Overheard {
    fn pty_stop_flag(&self, id: &str, flag: &Arc<std::sync::atomic::AtomicBool>) {
        self.inner.pty_stop_flag(id, flag);
    }

    fn held(&self, changes: &crate::sessions_held::Changes, phone: &crate::sessions_held::Changes) {
        self.inner.held(changes, phone);
    }

    fn emit(&self, event: &str, payload: serde_json::Value) {
        let text = |key: &str| payload.get(key).and_then(|value| value.as_str());
        if matches!(
            event,
            SESSION_IDENTIFIED | pty::SESSION_ENDED | activity::SESSION_EVENT
        ) {
            if let Some(host) = &self.notifications {
                let _ = host.terminal(event, &payload);
            }
        }
        match event {
            watch::GIT_CHANGED => {
                if let Some(root) = payload.as_str() {
                    self.plugins.tree_moved(root);
                }
            }
            SESSION_IDENTIFIED => {
                if let (Some(pty), Some(session)) = (text("ptyId"), text("sessionId")) {
                    self.plugins.session_identified(pty, session);
                }
            }
            pty::SESSION_ENDED => {
                if let Some(id) = text("id") {
                    self.plugins.session_ended(id);
                    self.secrets.ended(id);
                }
            }
            crate::integrated::INTEGRATED_EVENT => self.integrated(&payload),
            activity::SESSION_COMMAND => {
                if let (Some(session), Some(command)) = (text("sessionId"), text("command")) {
                    self.plugins.command_ran(crate::plugins::Ran {
                        pty: None,
                        session: Some(session),
                        call: text("call").unwrap_or_default(),
                        command,
                        cwd: text("cwd"),
                        ok: payload["ok"] != false,
                        output: text("output").unwrap_or_default(),
                        truncated: false,
                    });
                }
                return;
            }
            _ => {}
        }
        self.inner.emit(event, payload);
    }
}

/// The client a start of a held session again is told as, where the
/// device that asked for it named none.
const ANOTHER_DEVICE: &str = "another-device";

/// An integrated session's start under way, by its token, for as long as
/// the guard lives.
struct Leading<'a> {
    leading: &'a std::sync::Mutex<Vec<String>>,
    token: Option<String>,
}

impl<'a> Leading<'a> {
    #[cfg(test)]
    fn new(leading: &'a std::sync::Mutex<Vec<String>>, token: Option<&str>) -> Self {
        Self::claim(leading, token, |_| Ok(())).unwrap_or_else(|_| unreachable!())
    }

    /// Check the live run and reserve its token under the same lock
    /// as every other window and device that can start it.
    fn claim(
        leading: &'a std::sync::Mutex<Vec<String>>,
        token: Option<&str>,
        available: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<Self, String> {
        let token = token
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .map(str::to_string);
        if let Some(token) = &token {
            let mut leading = leading
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if leading.contains(token) {
                return Err(format!(
                    "the session {token} is being started again on another device"
                ));
            }
            available(token)?;
            leading.push(token.clone());
        }
        Ok(Self { leading, token })
    }
}

impl Drop for Leading<'_> {
    fn drop(&mut self) {
        let Some(token) = &self.token else { return };
        let mut leading = self
            .leading
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(at) = leading.iter().position(|lead| lead == token) {
            leading.remove(at);
        }
    }
}

impl Core {
    pub fn new(sink: Arc<dyn Sink>) -> Self {
        Self::at_home(sink, home_directory())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn in_home(sink: Arc<dyn Sink>, home: PathBuf) -> Self {
        Self::at_home(sink, Some(home))
    }

    /// A core whose home is the one given rather than the user's.
    fn at_home(sink: Arc<dyn Sink>, home: Option<PathBuf>) -> Self {
        Self::at_home_with_registry(sink, home, adapter::Registry::default())
    }

    /// A core using the harnesses registered on this machine.
    pub fn with_registry(sink: Arc<dyn Sink>, registry: adapter::Registry) -> Self {
        Self::at_home_with_registry(sink, home_directory(), registry)
    }

    pub(crate) fn at_home_with_registry(
        sink: Arc<dyn Sink>,
        home: Option<PathBuf>,
        registry: adapter::Registry,
    ) -> Self {
        Self::with_store(sink, home, registry, false)
    }

    pub(crate) fn with_store(
        sink: Arc<dyn Sink>,
        home: Option<PathBuf>,
        registry: adapter::Registry,
        daemon: bool,
    ) -> Self {
        let registry = adapter::SharedRegistry::new(registry);
        let plugins = home
            .as_deref()
            .map(|home| crate::plugins::Plugins::new(home, Arc::clone(&sink)));
        let secrets = home
            .as_deref()
            .map(|home| Arc::new(crate::secrets::Secrets::new(home, Arc::clone(&sink))));
        let notifications = home
            .as_deref()
            .and_then(|home| crate::notifications::Host::new(home, daemon));
        let sink: Arc<dyn Sink> = match plugins.clone().zip(secrets.clone()) {
            Some((plugins, secrets)) => Arc::new(Overheard {
                notifications: notifications.clone(),
                inner: sink,
                plugins,
                secrets,
                commands: Mutex::new(HashMap::new()),
            }),
            None => sink,
        };
        let settings = home.as_deref().map(|home| {
            Arc::new(crate::settings::Store::with_registry(
                home,
                Arc::clone(&sink),
                registry.clone(),
            ))
        });
        let session_store = home.as_deref().map(|home| {
            Arc::new(crate::session_store::SessionStore::new(
                home,
                Arc::clone(&sink),
            ))
        });
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        let account = home
            .as_deref()
            .zip(settings.clone())
            .map(|(home, settings)| {
                crate::account_here::AccountHere::new(
                    home,
                    settings,
                    plugins.clone(),
                    Arc::clone(&sink),
                )
            });
        let mut integrated = crate::integrated::Sessions::default();
        let taken = Arc::new(crate::taken::Taken::new(home.clone()));
        if let Some(notifications) = &notifications {
            notifications.tells_of(&taken);
        }
        integrated.notifications = notifications;
        integrated.taken = Some(taken);
        let reviewer_keys = crate::reviewer::services::Keys::new(home.clone());
        let limits = Arc::new(crate::limits::Limits::new(home.as_deref()));
        let reviews = home.clone().zip(settings.clone()).map(|(home, settings)| {
            let (open, stored) = (Arc::clone(&integrated.projects), session_store.clone());
            let host = crate::review_worker::Host::new(crate::reviewer_here::Here::new(
                crate::reviewer_here::Machine {
                    home,
                    registry: registry.clone(),
                    settings: Arc::clone(&settings),
                    keys: Arc::clone(&reviewer_keys),
                    limits: limits.clone(),
                    projects: Box::new(move || {
                        reviewers::project_folders(&open, stored.as_deref())
                    }),
                    vars: Box::new(|| &env::environment().vars),
                    managed: crate::reviewer::opencode::managed,
                },
            ));
            // The settings are read on a thread, since a listener may not.
            let heard = Arc::downgrade(&host);
            settings.listen(Arc::new(move || {
                if let Some(host) = heard.upgrade() {
                    host.moved();
                    host.refresh_soon();
                }
            }));
            host
        });
        integrated.reviews = reviews.clone();
        let integrated = Arc::new(integrated);
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        if let Some(account) = &account {
            if let Some(taken) = &integrated.taken {
                account.moves_messages_of(taken);
            }
            let sessions = Arc::downgrade(&integrated);
            account.on_went_elsewhere(move |conversation| {
                if let Some(sessions) = sessions.upgrade() {
                    crate::integrated::went_elsewhere(&sessions, conversation);
                }
            });
        }
        let runs: Arc<Mutex<HashMap<String, Run>>> = Arc::default();
        let goal_lanes = Arc::new(crate::goals::Lanes::default());

        #[cfg(all(test, unix))]
        let judging = goal_seat::Judging::default();
        let goal_loop = crate::goal_loop::GoalLoop::new(Arc::new(goal_seat::CoreSeat {
            store: session_store.clone(),
            lanes: Arc::clone(&goal_lanes),
            integrated: Arc::clone(&integrated),
            runs: Arc::clone(&runs),
            registry: registry.clone(),
            home: home.clone(),
            limits: Arc::clone(&limits),
            #[cfg(all(test, unix))]
            judging: Arc::clone(&judging),
        }));
        Self {
            desired_harnesses: adapter::SharedRegistry::new((*registry.snapshot()).clone()),
            authors: crate::message_authors::Authors::new(home.as_deref()),
            registry,
            saved_harnesses: Mutex::default(),
            harness_reload: Arc::default(),
            manifest_watcher: Mutex::default(),
            sessions: Arc::new(Sessions::default()),
            integrated,
            processes: crate::processes::Processes::default(),
            watchers: Arc::new(Watchers::default()),
            sink,
            plugins,
            settings,
            secrets,
            session_store,
            window_records: home
                .as_deref()
                .map(crate::window_records::WindowRecords::new),
            goal_lanes,
            goal_loop,
            reviews,
            #[cfg(all(test, unix))]
            judging,
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            account,
            deadlines: Arc::default(),
            limits,
            runs,
            old_agents: Arc::default(),
            mailbox: Default::default(),
            instances: Default::default(),
            held: Arc::new(crate::rewind::Held::new(home.as_deref())),
            sign_ins: Arc::default(),
            running: Arc::default(),
            passes: Arc::default(),
            leading: Arc::default(),
            move_gate: Default::default(),
            clones: crate::cloning::Jobs::recover(home.as_deref()),
            clone_keys: Default::default(),
            streams: Default::default(),
            presentations: Default::default(),
            pictures: Default::default(),
            history_checks: Default::default(),
            repaired: Default::default(),
            daemon,
            project_reports: Mutex::default(),
            phone_starts: Default::default(),
            team_summaries: Default::default(),
            phone_choices: Mutex::default(),
            questions: Arc::default(),
            sessions_held: Arc::default(),
            reviewer_keys,
            home,
        }
    }

    fn plugins(&self) -> Result<&crate::plugins::Plugins, String> {
        self.plugins
            .as_ref()
            .ok_or_else(|| "no home directory".to_string())
    }

    #[cfg(all(
        test,
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub(crate) fn set_test_account(&mut self, account: crate::account_here::AccountHere) {
        self.account = Some(account);
    }

    /// The Chord account on this machine.
    #[cfg(all(
        any(target_os = "macos", target_os = "windows", target_os = "linux"),
        not(target_env = "musl")
    ))]
    pub fn account(&self) -> Result<&crate::account_here::AccountHere, String> {
        self.account
            .as_ref()
            .ok_or_else(|| "no home directory".to_string())
    }

    /// Tells the account's sync that the plugins changed, after `result`
    /// says the change was made. The sync hears of the stylesheet from the
    /// settings store.
    fn synced<T>(&self, result: Result<T, String>) -> Result<T, String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        if let (Ok(_), Some(account)) = (&result, &self.account) {
            account.changed();
        }
        result
    }

    /// Every plugin source, with its plugins and their states.
    pub fn plugin_sources(&self) -> Result<Vec<crate::plugins::SourceInfo>, String> {
        Ok(self.plugins()?.list())
    }

    pub fn plugin_add(
        &self,
        location: &str,
        reference: Option<&str>,
    ) -> Result<crate::plugins::SourceInfo, String> {
        self.synced(self.plugins()?.add(location, reference))
    }

    /// Clones a source the app's own list names, so its plugins can be
    /// turned on.
    pub fn plugin_fetch(&self, id: &str) -> Result<crate::plugins::SourceInfo, String> {
        self.synced(self.plugins()?.fetch(id))
    }

    pub fn plugin_remove(&self, id: &str) -> Result<(), String> {
        self.synced(self.plugins()?.remove(id))
    }

    pub fn plugin_check(&self, id: &str) -> Result<Option<String>, String> {
        self.plugins()?.check(id)
    }

    pub fn plugin_update(&self, id: &str) -> Result<crate::plugins::SourceInfo, String> {
        self.synced(self.plugins()?.update(id))
    }

    pub fn plugin_enable(
        &self,
        id: &str,
        name: &str,
        on: bool,
    ) -> Result<crate::plugins::SourceInfo, String> {
        self.synced(self.plugins()?.enable(id, name, on))
    }

    /// Runs an action of a plugin's section, on a row or on the header.
    /// It comes back as soon as the plugin has the line: what the action
    /// does arrives as its own event.
    #[allow(clippy::too_many_arguments)]
    pub fn plugin_action(
        &self,
        source: &str,
        plugin: &str,
        section: &str,
        action: &str,
        row: Option<&str>,
        input: &serde_json::Value,
        project: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        self.plugins()?.action(
            source, plugin, section, action, row, input, project, session,
        )
    }

    /// A command a plugin put in the palette, picked for a project. It comes
    /// back once the plugin has the line; what the plugin did about it, or
    /// that it failed or never answered, arrives as the plugin's notice.
    pub fn plugin_palette_pick(
        &self,
        source: &str,
        plugin: &str,
        command: &str,
        project: &str,
        session: Option<&str>,
    ) -> Result<(), String> {
        self.plugins()?
            .palette_pick(source, plugin, command, project, session)
    }

    /// A message from a plugin's page to the plugin. It comes back as soon
    /// as the plugin has the line: an answer, if there is one, arrives as
    /// the plugin's own event.
    pub fn plugin_view_message(
        &self,
        source: &str,
        plugin: &str,
        project: &str,
        payload: &serde_json::Value,
        acted: bool,
    ) -> Result<(), String> {
        self.plugins()?
            .view_message(source, plugin, project, payload, acted)
    }

    /// What came of a line a plugin sent a session, as the window tells
    /// it: the plugin hears it.
    pub fn plugin_sent(&self, request: &str, outcome: &str) -> Result<(), String> {
        self.plugins()?.sent(request, outcome);
        Ok(())
    }

    /// What came of a line a plugin told a session, as the window tells
    /// it: the plugin hears it.
    pub fn plugin_told(&self, request: &str, outcome: &str) -> Result<(), String> {
        self.plugins()?.told(request, outcome);
        Ok(())
    }

    /// How a plugin's start came out, as the window tells it: the core
    /// keeps the request only for a session that started. The plugin is
    /// told nothing.
    pub fn plugin_start_settled(&self, request: &str, started: bool) -> Result<(), String> {
        self.plugins()?.start_settled(request, started);
        Ok(())
    }

    /// What the window says of sessions of a project after their start: what
    /// each is called now, which session started it and which it goes on
    /// from. The plugins hear a session again where any of them changed, and
    /// a run started again here starts with them all. Answers the ids that
    /// were taken: one that is not known here, and not said to have ended, is
    /// for the window to say again once it is.
    pub fn plugin_sessions_told(
        &self,
        project: &str,
        sessions: &[crate::plugins::SessionNews],
    ) -> Result<Vec<String>, String> {
        let plugins = self.plugins()?;
        let mut taken = Vec::new();
        for news in sessions {
            let branch = news
                .ended
                .as_ref()
                .filter(|ended| ended.made_worktree)
                .and_then(|ended| git::made_branch(Path::new(project), Path::new(&ended.cwd)));
            let on = plugins.session_told(project, news, branch.as_deref());
            if !on.is_empty() || news.ended.is_some() {
                taken.push(news.id.clone());
            }
            let mut runs = self
                .runs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for id in on {
                let Some(run) = runs.get_mut(&id) else {
                    continue;
                };
                run.name.clone_from(&news.name);
                if news.starter.is_some() {
                    run.starter.clone_from(&news.starter);
                }
                if news.continues.is_some() {
                    run.continues.clone_from(&news.continues);
                }
            }
        }
        Ok(taken)
    }

    pub fn home(&self) -> Option<&Path> {
        self.home.as_deref()
    }

    /// The current immutable registry used by this core and its services.
    pub fn registry(&self) -> Arc<adapter::Registry> {
        self.registry.snapshot()
    }

    /// Whether a registered harness is found on the captured PATH.
    pub fn agent_on_path(&self) -> bool {
        let registry = self.registry.snapshot();
        crate::setup::agent_on_path(&registry)
    }

    fn reserve_harness(&self, agent: &str) -> (HarnessReservation, Arc<adapter::Registry>) {
        let mut slots = self
            .harness_reload
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let key = format!("starting:{}", uuid::Uuid::new_v4());
        slots.insert(key.clone(), agent.to_string());
        let registry = self.registry.snapshot();
        (
            HarnessReservation {
                slots: Arc::clone(&self.harness_reload),
                key,
            },
            registry,
        )
    }

    /// Reconciles approved files with the current adapters. Starts and
    /// publication share a lock so a start cannot escape the in-use check.
    pub fn reload_harnesses(&self) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        Self::reload_registry(
            &self.registry,
            &self.desired_harnesses,
            home,
            &self.harness_reload,
            &self.sessions,
            &self.runs,
            &self.integrated,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn reload_registry(
        registry: &adapter::SharedRegistry,
        desired: &adapter::SharedRegistry,
        home: &Path,
        terminals: &Mutex<HashMap<String, String>>,
        sessions: &Sessions,
        runs: &Mutex<HashMap<String, Run>>,
        integrated: &crate::integrated::Sessions,
    ) -> Result<(), String> {
        let mut terminals = terminals.lock().unwrap_or_else(|error| error.into_inner());
        terminals.retain(|id, _| id.starts_with("starting:") || sessions.holds(id));
        let mut in_use: std::collections::HashSet<String> = terminals.values().cloned().collect();
        for (id, run) in runs.lock().expect("runs lock").iter() {
            if integrated.holds(id) {
                in_use.insert(run.agent.clone());
            }
        }
        let current = registry.snapshot();
        let next = current.pinned(&desired.snapshot(), &in_use);
        if current.signature() == next.signature() {
            return Ok(());
        }
        crate::mcp::publish_harnesses(home, &next)?;
        registry.publish(next);
        if let Some(reviews) = &integrated.reviews {
            reviews.refresh_soon();
        }
        Ok(())
    }

    fn reload_harness_file(&self, file: &str, remove: bool) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        {
            let _gate = self
                .harness_reload
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let next = self
                .desired_harnesses
                .snapshot()
                .approved_file(home, file, remove)?;
            self.desired_harnesses.publish(next);
        }
        self.watch_manifests()?;
        let answer = self.reload_harnesses();
        crate::events::emit(&self.sink, "harnesses_changed", &serde_json::json!({}));
        answer
    }

    /// Applies approved deferred changes after their last session ends.
    fn watch_manifests(&self) -> Result<(), String> {
        let Some(home) = self.home.clone() else {
            return Ok(());
        };
        let mut kept = self
            .manifest_watcher
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(monitor) = kept.as_ref() {
            if let Some(wake) = &monitor.stop {
                let _ = wake.send(());
            }
            return Ok(());
        }
        let (registry, desired, terminals, sessions, runs, integrated, sink) = (
            self.registry.clone(),
            self.desired_harnesses.clone(),
            Arc::clone(&self.harness_reload),
            Arc::clone(&self.sessions),
            Arc::clone(&self.runs),
            Arc::clone(&self.integrated),
            Arc::clone(&self.sink),
        );
        let (stop, ending) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || loop {
            let pending = registry.snapshot().signature() != desired.snapshot().signature();
            let wake = match harness_poll_interval(pending) {
                Some(interval) => ending.recv_timeout(interval),
                None => ending
                    .recv()
                    .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected),
            };
            if matches!(wake, Err(std::sync::mpsc::RecvTimeoutError::Disconnected)) {
                break;
            }

            let before = registry.snapshot().signature();
            let _ = Self::reload_registry(
                &registry,
                &desired,
                &home,
                &terminals,
                &sessions,
                &runs,
                &integrated,
            );
            if registry.snapshot().signature() != before {
                crate::events::emit(&sink, "harnesses_changed", &serde_json::json!({}));
            }
        });
        *kept = Some(HarnessMonitor {
            stop: Some(stop),
            thread: Some(thread),
        });
        Ok(())
    }

    /// The harnesses this machine drives, described as its own settings
    /// have them stand: the list a window, local or remote, is given.
    pub fn harnesses(&self) -> Vec<adapter::Description> {
        let _ = self.reload_harnesses();
        let registry = self.registry.snapshot();
        registry.harnesses_at(self.home())
    }

    fn settings(&self) -> Result<&Arc<crate::settings::Store>, String> {
        self.settings
            .as_ref()
            .ok_or_else(|| "no home directory".to_string())
    }

    pub(crate) fn session_store(&self) -> Result<&Arc<crate::session_store::SessionStore>, String> {
        self.session_store
            .as_ref()
            .ok_or_else(|| "no home directory".to_string())
    }

    fn window_records(&self) -> Result<&crate::window_records::WindowRecords, String> {
        self.window_records
            .as_ref()
            .ok_or_else(|| "no home directory".to_string())
    }

    /// What the app's window on this machine remembers, by its own keys.
    /// Only that window reads and writes it, so no request from another
    /// machine reaches it.
    pub fn window_records_read(&self) -> Result<crate::window_records::Read, String> {
        self.window_records()?.read()
    }

    /// Writes some of them, and answers once they are on disk.
    pub fn window_records_write(&self, write: &crate::window_records::Write) -> Result<(), String> {
        self.window_records()?.write(write)
    }

    /// Reads this machine's session store without creating a file.
    pub fn session_store_get(&self) -> Result<crate::session_store::Stored, String> {
        self.session_store()?.get()
    }

    /// One-time handover of the window's legacy session storage. Creates
    /// `sessions.json` when missing or merges per conversation into an
    /// existing store without re-adding tombstoned rows or overwriting
    /// versioned entries.
    pub fn session_store_hand_over(
        &self,
        held: crate::session_store::SessionData,
    ) -> Result<crate::session_store::Stored, String> {
        self.session_store()?.hand_over(held)
    }

    /// Applies one change to this machine's session store when every targeted
    /// conversation still matches `base_version`, returning a conflict with
    /// the current entry otherwise.
    pub fn session_store_update(
        &self,
        change: &crate::session_store::Change,
        base_version: Option<u64>,
    ) -> Result<crate::session_store::UpdateOutcome, String> {
        self.session_store()?.update(change, base_version)
    }

    /// Sets the goal of `conversation`, a conversation of `harness`, in
    /// place of any it had, with a budget of tokens where the harness keeps
    /// one. The harness's own engine says who runs it for this session, and
    /// the engine that does is asked first, through the integrated
    /// `session` running the conversation where one is; the store keeps the
    /// goal as that engine took it. Answers with the goal kept.
    pub fn goal_set(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        objective: &str,
        budget: Option<u64>,
    ) -> Result<crate::goals::Goal, String> {
        if let Some(session) = session {
            self.goes_on_here(session)?;
        }
        let registry = self.registry.snapshot();
        let (adapter, target) = self.goal_target(&registry, conversation, harness, session)?;
        let caps = adapter.caps();
        if budget.is_some() && !caps.goal_budget {
            return Err(format!(
                "{} keeps no budget for a goal",
                adapter.describe().product
            ));
        }
        let wanted = caps.goals.unwrap_or_default();
        crate::goals::Goal::new(objective, budget, wanted, 0)?;
        let store = self.goal_store()?;
        let kept = self.goal_lanes.run(conversation, || {
            let first = crate::goals::engine_for(adapter, &wanted.into())
                .ok_or("no engine runs this goal")?;
            let runs = match first.admit(&target)? {
                crate::goals::GoalEngine::Chord if wanted == crate::goals::GoalEngine::Native => {
                    crate::goals::judge().admit(&target)?
                }
                runs => runs,
            };
            let engine = crate::goals::engine_for(adapter, &runs.into())
                .ok_or("no engine runs this goal")?;
            let goal = crate::goals::Goal::new(objective, budget, runs, now_secs())?;
            let before = store.goal(conversation)?;
            // A goal run by another engine is cleared there first.
            let before_engine = before.as_ref().and_then(|before| {
                crate::goals::engine_for(adapter, &before.engine)
                    .filter(|_| before.engine != goal.engine)
                    .map(|engine| (engine, before))
            });
            let reconciled = |done: Option<&crate::goals::Goal>, error: String| {
                let undo = GoalUndo {
                    engine,
                    ask: crate::goals::Ask::Set,
                    done,
                };
                Self::goal_reconciled(adapter, &target, store, before.as_ref(), undo, error)
            };
            if let Some((other, before)) = before_engine {
                match other.ask(&target, crate::goals::Ask::Clear, before) {
                    Ok(_) => {}
                    Err(refusal) if refusal.unsettled => {
                        return Err(reconciled(None, refusal.reason));
                    }
                    Err(refusal) => return Err(refusal.reason),
                }
            }
            // A set that may have been carried out in part is taken back,
            // and the goal kept is set again in its engine.
            let taken = match engine.ask(&target, crate::goals::Ask::Set, &goal) {
                Ok(taken) => taken,
                Err(refusal) if refusal.unsettled => {
                    return Err(reconciled(Some(&goal), refusal.reason));
                }
                Err(refusal) if before_engine.is_some() => {
                    return Err(reconciled(None, refusal.reason));
                }
                Err(refusal) => return Err(refusal.reason),
            };
            let taken = match Self::goal_taken(&goal, taken) {
                Ok(taken) => taken,
                Err(error) => return Err(reconciled(Some(&goal), error)),
            };
            let expected = before.as_ref().map(|before| before.generation.clone());
            let kept = store.edit_goal(conversation, |kept| {
                if kept.map(|kept| kept.generation) != expected {
                    return Err("the goal changed while it was being set".to_string());
                }
                Ok(Some(taken.clone()))
            });
            match kept {
                Ok(Some(kept)) => Ok(kept),
                Ok(None) => Err("the goal was not kept".to_string()),
                Err(error) => Err(reconciled(Some(&taken), error)),
            }
        })?;
        self.goal_started(session, conversation, &kept);
        Ok(kept)
    }

    /// Clears the goal of `conversation`, the setting of it `generation`
    /// names, telling the engine that runs it first. A goal set again
    /// since is refused before any engine is asked. A goal an engine of a
    /// later version of Chord runs goes from the store without one.
    /// Answers whether there was one.
    pub fn goal_clear(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        generation: &str,
    ) -> Result<bool, String> {
        let registry = self.registry.snapshot();
        let (adapter, target) = self.goal_target(&registry, conversation, harness, session)?;
        let store = self.goal_store()?;
        self.goal_lanes.run(conversation, || {
            let Some(goal) = store.goal(conversation)? else {
                return Ok(false);
            };
            Self::goal_named(&goal, generation)?;
            let engine = crate::goals::engine_for(adapter, &goal.engine);
            let reconciled = |engine, error| {
                let undo = GoalUndo {
                    engine,
                    ask: crate::goals::Ask::Clear,
                    done: Some(&goal),
                };
                Self::goal_reconciled(adapter, &target, store, Some(&goal), undo, error)
            };
            if let Some(engine) = engine {
                match engine.ask(&target, crate::goals::Ask::Clear, &goal) {
                    Ok(_) => {}
                    Err(refusal) if refusal.unsettled => {
                        return Err(reconciled(engine, refusal.reason));
                    }
                    Err(refusal) => return Err(refusal.reason),
                }
            }
            let cleared = store.edit_goal(conversation, |kept| match kept {
                Some(kept) if kept.generation == goal.generation => Ok(None),
                Some(_) => Err("the goal was set again while it was being cleared".to_string()),
                None => Ok(None),
            });
            match (cleared, engine) {
                (Ok(_), _) => Ok(true),
                (Err(error), Some(engine)) => Err(reconciled(engine, error)),
                (Err(error), None) => Err(error),
            }
        })
    }

    /// Pauses the goal of `conversation`, the setting of it `generation`
    /// names: the running turn finishes and no more goal turns start until
    /// it is resumed. Answers with the goal kept.
    pub fn goal_pause(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        generation: &str,
    ) -> Result<crate::goals::Goal, String> {
        self.goal_turn(
            conversation,
            harness,
            session,
            generation,
            crate::goals::Ask::Pause,
            |goal, now| Ok(goal.pause(now)),
        )
    }

    /// Resumes the goal of `conversation`, the setting of it `generation`
    /// names, with its tries counted afresh. Answers with the goal kept.
    pub fn goal_resume(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        generation: &str,
    ) -> Result<crate::goals::Goal, String> {
        if let Some(session) = session {
            self.goes_on_here(session)?;
        }
        let before = self.goal_store()?.goal(conversation)?;
        let kept = self.goal_turn(
            conversation,
            harness,
            session,
            generation,
            crate::goals::Ask::Resume,
            |goal, now| Ok(goal.resume(now)),
        )?;
        if before.as_ref() != Some(&kept) {
            self.goal_started(session, conversation, &kept);
        }
        Ok(kept)
    }

    /// Gives the goal of `conversation`, the setting of it `generation`
    /// names, `budget` tokens in all, None for no limit, where its harness
    /// keeps a budget. The goal is not set again: what was spent on it,
    /// its tries and its setting are kept, and a budget at or below what
    /// was spent is refused. One whose budget was spent goes on under the
    /// larger one, and where Chord's judge runs it, its work starts as a
    /// resumed goal's does. Answers with the goal kept.
    pub fn goal_budget(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        generation: &str,
        budget: Option<u64>,
    ) -> Result<crate::goals::Goal, String> {
        let registry = self.registry.snapshot();
        let (adapter, _) = self.goal_target(&registry, conversation, harness, session)?;
        if !adapter.caps().goal_budget {
            return Err(format!(
                "{} keeps no budget for a goal",
                adapter.describe().product
            ));
        }
        let before = self.goal_store()?.goal(conversation)?;
        let kept = self.goal_turn(
            conversation,
            harness,
            session,
            generation,
            crate::goals::Ask::Budget,
            |goal, now| goal.budgeted(budget, now),
        )?;
        if !before.is_some_and(|before| before.goes_on()) && kept.goes_on() {
            self.goal_started(session, conversation, &kept);
        }
        Ok(kept)
    }

    /// Starts the work of a goal Chord's judge runs, just set, resumed or
    /// given a budget to go on under, on the integrated session running
    /// its conversation, where that session is idle and waits on nothing.
    fn goal_started(&self, session: Option<&str>, conversation: &str, goal: &crate::goals::Goal) {
        if let Some(session) = session {
            self.goal_loop.start(session, conversation, goal);
        }
    }

    /// Makes `change` to the goal of `conversation` that an engine reports
    /// on its own, as tokens spent or a check, for the setting of it
    /// `generation` names. Waits for any request for the conversation
    /// being carried out, so an engine calls it from outside
    /// [`crate::goals::Engine::ask`]. Answers with the goal kept, or None
    /// where the goal was since cleared or set again, which the report
    /// then leaves as it is.
    pub fn goal_report(
        &self,
        conversation: &str,
        generation: &str,
        change: impl FnOnce(&mut crate::goals::Goal),
    ) -> Result<Option<crate::goals::Goal>, String> {
        self.goal_desk()?.report(conversation, generation, change)
    }

    /// Has `judge` judge every goal Chord's judge runs, for a test.
    #[cfg(all(test, unix))]
    pub(crate) fn judge_with(
        &self,
        judge: impl Fn(&crate::judge::Turn) -> Result<crate::judge::Answer, String>
            + Send
            + Sync
            + 'static,
    ) {
        *self.judging.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(judge));
    }

    /// What a request `ask` about `done`, the goal of `conversation` that
    /// the store kept before it, makes of the engine and the store once it
    /// failed with `error`, as [`Core::goal_reconciled`] does for a goal
    /// request, for a test. Answers with the error as the request would.
    #[cfg(all(test, unix))]
    pub(crate) fn goal_reconcile(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        ask: crate::goals::Ask,
        done: &crate::goals::Goal,
        error: &str,
    ) -> Result<String, String> {
        let registry = self.registry.snapshot();
        let (adapter, target) = self.goal_target(&registry, conversation, harness, session)?;
        let store = self.goal_store()?;
        let engine =
            crate::goals::engine_for(adapter, &done.engine).ok_or("no engine runs this goal")?;
        let undo = GoalUndo {
            engine,
            ask,
            done: Some(done),
        };
        Ok(self.goal_lanes.run(conversation, || {
            Self::goal_reconciled(adapter, &target, store, Some(done), undo, error.to_string())
        }))
    }

    /// The integrated sessions it runs, for a test that starts one itself.
    #[cfg(all(test, unix))]
    pub(crate) fn integrated_sessions(&self) -> Arc<crate::integrated::Sessions> {
        Arc::clone(&self.integrated)
    }

    /// What goal work is carried out with, once the session store is there
    /// and readable.
    pub(crate) fn goal_desk(&self) -> Result<crate::goal_watch::Desk, String> {
        Ok(self.goal_desk_on(Arc::clone(self.goal_store()?)))
    }

    /// What goal work is carried out with, keeping goals in `store`.
    fn goal_desk_on(
        &self,
        store: Arc<crate::session_store::SessionStore>,
    ) -> crate::goal_watch::Desk {
        crate::goal_watch::Desk {
            lanes: Arc::clone(&self.goal_lanes),
            store,
            sessions: Arc::clone(&self.integrated),
        }
    }

    /// The harness a goal request names and who it is about, checked
    /// before any engine is asked: a conversation is named, the harness is
    /// one whose sessions take a goal, and a session named is an
    /// integrated session here that runs that conversation on that
    /// harness.
    fn goal_target<'a>(
        &'a self,
        registry: &'a adapter::Registry,
        conversation: &'a str,
        harness: &'a str,
        session: Option<&'a str>,
    ) -> Result<(&'a dyn adapter::Harness, crate::goals::Target<'a>), String> {
        if conversation.is_empty() {
            return Err("a goal belongs to a conversation, and none was named".to_string());
        }
        let adapter = registry
            .adapter_for(harness)
            .ok_or_else(|| format!("no harness is called {harness}"))?;
        if adapter.caps().goals.is_none() {
            return Err(format!(
                "{} sessions take no goal",
                adapter.describe().product
            ));
        }
        if let Some(session) = session {
            self.goal_session(conversation, harness, session)?;
        }
        Ok((
            adapter,
            crate::goals::Target {
                conversation,
                harness,
                session,
                sessions: &self.integrated,
                lanes: &self.goal_lanes,
            },
        ))
    }

    /// Refuses an integrated `session` named for a goal request that is not
    /// here, or that runs another harness or another conversation than the
    /// request names, before anything is sent to it.
    fn goal_session(&self, conversation: &str, harness: &str, session: &str) -> Result<(), String> {
        if !self.integrated.holds(session) {
            return Err(format!("no session {session} runs here"));
        }
        let run = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(session)
            .map(|run| (run.agent.clone(), run.session.clone()));
        if let Some((agent, _)) = run.as_ref().filter(|(agent, _)| agent != harness) {
            return Err(format!("session {session} runs {agent}, not {harness}"));
        }
        let runs = crate::integrated::conversation(&self.integrated, session)
            .ok()
            .or_else(|| run.and_then(|(_, started)| started));
        match runs {
            Some(runs) if runs == conversation => Ok(()),
            Some(_) => Err(format!("session {session} runs another conversation")),
            None => Err(format!("session {session} is not ready yet")),
        }
    }

    /// The session store goals are kept in, once it is there and readable,
    /// so that no engine is told of a goal the store could not keep.
    fn goal_store(&self) -> Result<&Arc<crate::session_store::SessionStore>, String> {
        let store = self.session_store()?;
        store.keeps_goals()?;
        Ok(store)
    }

    /// The goal an engine answered with, held to the setting and engine
    /// it was asked about.
    fn goal_taken(
        asked: &crate::goals::Goal,
        taken: crate::goals::Goal,
    ) -> Result<crate::goals::Goal, String> {
        if taken.generation != asked.generation || taken.engine != asked.engine {
            return Err("the engine answered for another goal".to_string());
        }
        Ok(taken)
    }

    /// Refuses a request made for a setting of the goal other than `goal`,
    /// one since set again.
    fn goal_named(goal: &crate::goals::Goal, generation: &str) -> Result<(), String> {
        if goal.generation != generation {
            return Err("the goal was set again since this request was made".to_string());
        }
        Ok(())
    }

    /// `error`, from a request the store did not keep, after the engines
    /// are left with the goal the store keeps for the conversation. The
    /// goal is read, and the engines asked, under the store's lock, so no
    /// other Chord on the store changes it meanwhile. Where the store keeps
    /// the setting of the goal the request was for, the request is taken
    /// back from its engine. Where another Chord set the goal again or
    /// cleared it, what the request left in its engine is cleared and the
    /// goal kept, if any, is put back in the engine that runs it, and kept
    /// as that engine took it, with what was spent on it carried, before
    /// the lock is let go. `before`, the goal as the request read it,
    /// stands in where the store cannot be read.
    fn goal_reconciled(
        adapter: &dyn adapter::Harness,
        target: &crate::goals::Target,
        store: &crate::session_store::SessionStore,
        before: Option<&crate::goals::Goal>,
        undo: GoalUndo,
        error: String,
    ) -> String {
        use crate::goals::Ask;
        // The goals put back, as their engines took them, and the requests
        // that failed.
        let reconcile = |kept: Option<crate::goals::Goal>| {
            let mut failed = Vec::new();
            let mut restored = None;
            let mut ask =
                |engine: &dyn crate::goals::Engine, ask, goal: &crate::goals::Goal| match engine
                    .ask(target, ask, goal)
                {
                    Ok(taken) if ask == Ask::Restore => restored = Some(taken),
                    Ok(_) => {}
                    Err(again) => failed.push(again.reason),
                };
            match (undo.done, &kept) {
                (Some(done), Some(kept))
                    if undo.ask != Ask::Set && kept.generation == done.generation =>
                {
                    ask(undo.engine, crate::goals::undoing(undo.ask), kept);
                }
                _ => {
                    if let Some(done) = undo.done.filter(|_| undo.ask != Ask::Clear) {
                        ask(undo.engine, Ask::Clear, done);
                    }
                    let runs = kept.as_ref().and_then(|kept| {
                        crate::goals::engine_for(adapter, &kept.engine).map(|engine| (engine, kept))
                    });
                    if let Some((engine, kept)) = runs {
                        ask(engine, Ask::Restore, kept);
                    }
                }
            }
            (failed, restored)
        };
        // Where the store cannot be held, as where a try owed to the goal
        // cannot be written, the engine is left with the goal as the
        // request read it, without the store's lock.
        let (failed, kept) = store
            .hold_goal(target.conversation, reconcile)
            .unwrap_or_else(|_| (reconcile(before.cloned()).0, Ok(())));
        #[cfg(test)]
        tests::LOCK_LET_GO.with(|then| then.take().map(|then| then()));
        let mut error = error;
        if !failed.is_empty() {
            error = format!(
                "{error}; the engine was not left with the goal kept: {}",
                failed.join("; ")
            );
        }
        if let Err(unkept) = kept {
            error = format!("{error}; the goal put back was not kept: {unkept}");
        }
        error
    }

    /// `error`, from a request about `before` its engine carried out on
    /// `now`, a goal set again in the harness's own terminal: `now` is kept
    /// in its place while the store still keeps `before`'s setting. Where
    /// another Chord set the goal again or cleared it since, `now` is that
    /// Chord's setting with the request carried out on it, and `reconciled`
    /// leaves the engine with the goal the store keeps instead.
    fn goal_replaced(
        store: &crate::session_store::SessionStore,
        conversation: &str,
        before: &crate::goals::Goal,
        now: crate::goals::Goal,
        error: String,
        reconciled: impl FnOnce(String) -> String,
    ) -> String {
        let mut overtaken = false;
        let kept = store.edit_goal(conversation, |kept| match kept {
            Some(kept) if kept.generation == before.generation => Ok(Some(now)),
            _ => {
                overtaken = true;
                Err("the goal was set again meanwhile".to_string())
            }
        });
        match kept {
            Ok(_) => error,
            // A generation once replaced never comes back, so the goal the
            // store keeps now is the one to leave the engine with.
            Err(_) if overtaken => reconciled(error),
            Err(unkept) => format!("{error}; the goal the agent has was not kept: {unkept}"),
        }
    }

    /// Pauses, resumes or budgets the goal of `conversation`, the setting
    /// of it `generation` names, by `change`: the engine is told of the
    /// goal as it will be, and the store keeps what the engine took, while
    /// it is still the same setting of the goal. A goal the change leaves
    /// as it was is not told of, and one it refuses is refused. A try owed
    /// to the goal is counted first, and while it cannot be, the request
    /// is refused.
    fn goal_turn(
        &self,
        conversation: &str,
        harness: &str,
        session: Option<&str>,
        generation: &str,
        ask: crate::goals::Ask,
        change: impl Fn(&mut crate::goals::Goal, u64) -> Result<bool, String>,
    ) -> Result<crate::goals::Goal, String> {
        let registry = self.registry.snapshot();
        let (adapter, target) = self.goal_target(&registry, conversation, harness, session)?;
        let store = self.goal_store()?;
        let none = || "this session has no goal".to_string();
        self.goal_lanes.run(conversation, || {
            // A try owed to the goal is counted before Resume counts them
            // afresh, never after.
            store.settle_goal(conversation)?;
            let before = store.goal(conversation)?.ok_or_else(none)?;
            Self::goal_named(&before, generation)?;
            let mut goal = before.clone();
            if !change(&mut goal, now_secs())? {
                return Ok(before);
            }
            let engine = crate::goals::engine_for(adapter, &goal.engine)
                .ok_or("a later version of Chord runs this goal")?;
            let reconciled = |error: String| {
                let undo = GoalUndo {
                    engine,
                    ask,
                    done: Some(&goal),
                };
                Self::goal_reconciled(adapter, &target, store, Some(&before), undo, error)
            };
            let taken = match engine.ask(&target, ask, &goal) {
                Ok(taken) => Self::goal_taken(&goal, taken),
                Err(refusal) if refusal.unsettled => return Err(reconciled(refusal.reason)),
                Err(crate::goals::Refusal {
                    reason,
                    replaced: Some(now),
                    ..
                }) => {
                    return Err(Self::goal_replaced(
                        store,
                        conversation,
                        &before,
                        *now,
                        reason,
                        reconciled,
                    ))
                }
                Err(refusal) => return Err(refusal.reason),
            };
            let taken = match taken {
                Ok(taken) => taken,
                Err(error) => return Err(reconciled(error)),
            };
            let kept = store.edit_goal(conversation, |kept| match kept {
                Some(kept) if kept.generation == before.generation => Ok(Some(taken.clone())),
                Some(_) => Err("the goal was set again meanwhile".to_string()),
                None => Err("the goal was cleared meanwhile".to_string()),
            });
            match kept {
                Ok(kept) => kept.ok_or_else(none),
                Err(error) => Err(reconciled(error)),
            }
        })
    }

    /// `sink` for an integrated session of `harness`, with `conversation`
    /// its conversation as far as known at its start, as every goal is
    /// kept through: the watch of [`Core::goal_tap`] where the harness
    /// runs goals of its own, and Chord's goal loop, which hears each turn
    /// of every session, around it.
    pub(crate) fn goals_tap(
        &self,
        sink: Arc<dyn Sink>,
        harness: &str,
        conversation: Option<String>,
    ) -> Arc<dyn Sink> {
        let registry = self.registry.snapshot();
        let native = registry
            .adapter_for(harness)
            .is_some_and(|adapter| adapter.goals().is_some());
        let sink = if native {
            self.goal_tap(sink, harness, conversation)
        } else {
            sink
        };
        self.goal_loop.tap(sink)
    }

    /// `sink` for an integrated session of `harness`, a harness that runs
    /// goals of its own, with `conversation` its conversation as far as
    /// known at its start: the session's goal is kept by what it says, and
    /// what its agent reports of its own goal stays out of the window.
    /// What the session says while the store is not handed over yet, or
    /// cannot be read, is not kept, and what it says after is. `sink` as
    /// it is without a session store, where there is no home directory.
    pub(crate) fn goal_tap(
        &self,
        sink: Arc<dyn Sink>,
        harness: &str,
        conversation: Option<String>,
    ) -> Arc<dyn Sink> {
        let registry = self.registry.snapshot();
        match self.session_store.clone() {
            Some(store) => crate::goal_watch::tap(
                sink,
                self.goal_desk_on(store),
                (*registry).clone(),
                harness,
                conversation,
            ),
            None => sink,
        }
    }

    /// Whether a switch of the settings is on, as stored, or as by default
    /// where there are none.
    fn switched_on(&self, switch: impl Fn(&crate::settings::Settings) -> bool) -> bool {
        let registry = self.registry.snapshot();
        switch(
            &self
                .home
                .as_deref()
                .map_or_else(crate::settings::Settings::default, |home| {
                    crate::settings::read_from(&registry, home)
                }),
        )
    }

    /// The machine's settings, and whether a file held them yet. A list of
    /// workflows written before one shipped is offered it first, once.
    pub fn settings_get(&self) -> Result<crate::settings::Stored, String> {
        let store = self.settings()?;
        store.offer_shipped();
        Ok(store.load())
    }

    /// The teams a lead may be started with on this machine, as a start
    /// with a team finds them: the file's own, or those its workflows give.
    /// See [`crate::settings::Settings::teams_in_use`].
    pub fn teams_in_use(&self) -> Result<Vec<crate::team::Team>, String> {
        let registry = self.registry.snapshot();
        let stored = self.settings()?.load();
        if stored.unreadable {
            return Err("The settings cannot be read, so no team is known.".into());
        }
        Ok(stored.settings.teams_in_use(&registry))
    }

    /// Every problem with a team being edited, the one that matters most
    /// first, beside the teams in use other than the one named `editing`,
    /// with a quiet hint for each path a gate holds for that matches no
    /// file in any of `folders`. See [`crate::team::check_draft`].
    pub fn team_check(
        &self,
        draft: &serde_json::Value,
        editing: Option<&str>,
        folders: &[PathBuf],
    ) -> Result<Vec<crate::team::Problem>, String> {
        let registry = self.registry.snapshot();
        let stored = self.settings()?.load();
        if stored.unreadable {
            return Err("The settings cannot be read, so no team is known.".into());
        }
        let editing = editing.map(str::trim).filter(|name| !name.is_empty());
        let others: Vec<crate::team::Team> = stored
            .settings
            .teams_in_use(&registry)
            .into_iter()
            .filter(|team| editing.is_none_or(|name| !team.name.eq_ignore_ascii_case(name)))
            .collect();
        let files = || {
            folders
                .iter()
                .filter_map(|folder| crate::git::list_files(folder).ok())
                .collect()
        };
        Ok(crate::team::check_draft(
            &registry,
            draft,
            &others,
            &stored.settings.agents,
            files,
        ))
    }

    /// The user's own stylesheet, or none and why it is not handed over.
    pub fn styles_get(&self) -> Result<crate::styles::Styles, String> {
        Ok(self.settings()?.styles())
    }

    /// Writes the user's own stylesheet once it passes; an empty one takes
    /// the file away. Every window hears of it.
    pub fn styles_set(&self, css: &str) -> Result<crate::styles::Styles, String> {
        self.settings()?.set_styles(css)
    }

    /// Watches the settings file, so an edit to it reaches the window. The
    /// app does this for the machine it runs on; a daemon on another machine
    /// does not, since the settings a window follows are its own machine's.
    pub fn watch_settings(&self) -> Result<(), String> {
        self.settings()?.watch()
    }

    /// Lays a change over the machine's settings. Answers with the settings
    /// as they now are, which every window hears as well.
    pub fn settings_set(
        &self,
        change: &serde_json::Value,
    ) -> Result<crate::settings::Settings, String> {
        let settings = self.settings()?.set(change)?;
        if let Some(reviews) = &self.reviews {
            reviews.refresh();
            // Choosing the same reviewer again is a wish to try it again.
            if change.get("reviewer").is_some() {
                reviews.chosen();
            }
        }
        Ok(settings)
    }

    /// Takes the two switches of the window that reaches this machine from
    /// another, so that what is checked here follows the user's switches.
    /// The settings are written only where a switch differs from them.
    pub fn switches_set(&self, notes_on: bool, agents_on: bool) -> Result<(), String> {
        if self.switched_on(|s| s.notes_on) == notes_on
            && self.switched_on(|s| s.agents_on) == agents_on
        {
            return Ok(());
        }
        self.settings_set(&serde_json::json!({ "notesOn": notes_on, "agentsOn": agents_on }))
            .map(|_| ())
    }

    /// Hands over the settings a window holds, for a machine whose file is
    /// not there. They are written only if it is still not there; a file
    /// that is there by then stands, and is what the answer holds.
    pub fn settings_hand_over(
        &self,
        held: &serde_json::Value,
    ) -> Result<crate::settings::Stored, String> {
        self.settings()?.hand_over(held)
    }

    /// Tails the session log for as long as the core lives, whether or not
    /// any hook is installed yet: installing one later just starts the lines
    /// coming.
    pub fn start(&self) -> Result<(), String> {
        if let Err(error) = self.watch_manifests() {
            eprintln!("could not watch harnesses: {error}");
        }
        let _ = self.reload_harnesses();
        if let Some(home) = self.home() {
            if let Err(error) = crate::mcp::publish_harnesses(home, &self.registry.snapshot()) {
                eprintln!("could not publish harness metadata: {error}");
            }
        }
        let registry = self.registry.snapshot();
        match &self.home {
            Some(home) => {
                activity::watch(&registry, Arc::clone(&self.sink), hook::activity_path(home))?;
                // A tool call in the log belongs to a plugin, not to the
                // window: it goes to the process that owns the tool. A
                // conductor's call is the window's, which owns the
                // sessions, and it answers through `conduct_answer`. A
                // browser call is the window's too, which owns the
                // browser's tabs, and it answers through `browser_answer`.
                let plugins = self.plugins.clone();
                let sink = Arc::clone(&self.sink);
                let browser_sink = Arc::clone(&self.sink);
                let deadlines = Arc::clone(&self.deadlines);
                let home_for_secrets = home.clone();
                crate::show::watch(
                    Arc::clone(&self.sink),
                    crate::show::requests_path(home),
                    move |request| {
                        if let Some(plugins) = &plugins {
                            plugins.call(request);
                        }
                    },
                    move |request| {
                        deadlines.note(&request);
                        events::emit(&sink, crate::show::CONDUCT_REQUEST, &request)
                    },
                    move |request| {
                        events::emit(&browser_sink, crate::show::BROWSER_REQUEST, &request)
                    },
                    // A secret call comes over the core's own channel, which
                    // knows the process that calls; one in the log, which
                    // any process can write, is refused.
                    move |request| {
                        let _ = crate::show::write_answer(
                            &home_for_secrets,
                            &request.id,
                            &crate::show::Answer {
                                content: None,
                                error: Some(crate::secrets::NOT_IN_LOG.to_string()),
                            },
                        );
                    },
                )?;
                if let Some(secrets) = &self.secrets {
                    let (ptys, integrated) =
                        (Arc::clone(&self.sessions), Arc::clone(&self.integrated));
                    secrets.set_harness(Arc::new(move |id: &str| {
                        crate::pty::harness_pid(&ptys, id).or_else(|| integrated.agent_pid(id))
                    }));
                    if let Err(error) = crate::secret_channel::serve(home, Arc::clone(secrets)) {
                        eprintln!("chord: secrets cannot be asked for here: {error}");
                    }
                }
                // A prompt hook asks the window only while this core says it
                // is here.
                let beating = home.clone();
                std::thread::spawn(move || loop {
                    let _ = crate::show::beat(&beating);
                    std::thread::sleep(crate::show::HEARTBEAT_EVERY);
                });
                // Starting the plugins reads manifests and spawns runtimes,
                // which is not for the thread the window is being drawn on.
                if let Some(plugins) = self.plugins.clone() {
                    std::thread::spawn(move || plugins.start_enabled());
                }
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// What this machine has of what the app needs, with the login shell
    /// read afresh when `fresh` is set. See the setup module.
    pub fn setup_checks(&self, fresh: bool) -> Result<crate::setup::Setup, String> {
        let _ = self.reload_harnesses();
        let registry = self.registry.snapshot();
        let home = self.home.as_deref().ok_or("no home folder")?;
        Ok(crate::setup::check(&registry, home, fresh))
    }

    /// The manifest files on this machine, as the settings list them. See
    /// the manifest module.
    pub fn manifest_harnesses(&self) -> Result<Vec<crate::manifest::Listed>, String> {
        let _ = self.reload_harnesses();
        let registry = self.registry.snapshot();
        let home = self.home.as_deref().ok_or("no home folder")?;
        let mut listed = crate::manifest::list(home, &registry, &env::environment().vars);
        let desired = self.desired_harnesses.snapshot();
        for row in &mut listed {
            let id = row.id.as_deref().or_else(|| {
                registry
                    .adapters()
                    .find(|h| h.source() == Some(row.file.as_str()))
                    .map(|h| h.id())
            });
            if !id.is_some_and(|id| registry.manifest_hash(id) == row.hash.as_deref()) {
                if let Some(text) = registry.tool_manifests().get(&row.file) {
                    if let Ok(manifest) =
                        crate::manifest::parse(text, row.file.trim_end_matches(".toml"))
                    {
                        row.loaded = Some(crate::manifest::Loaded {
                            product: manifest.product.clone(),
                            binary: manifest.binary.clone(),
                            terminal: manifest.terminal_command(),
                            conversation: manifest.conversation_command(),
                            resume: manifest.resume_command(),
                            version: manifest.version_command(),
                            sign_in: manifest.sign_in_command(),
                            sign_in_browser: manifest.sign_in_browser_command(),
                            status: manifest.status_command(),
                            model: crate::manifest::template(Some(&manifest), |t| &t.model),
                            effort: crate::manifest::template(Some(&manifest), |t| &t.effort),
                            mode: crate::manifest::template(Some(&manifest), |t| &t.mode),
                            prompt: crate::manifest::template(Some(&manifest), |t| &t.prompt),
                            hooks_file: manifest.hooks.as_ref().map(|h| h.file.clone()),
                            env: manifest.env_line(),
                            interpreter: manifest.interpreter(),
                        });
                    }
                }
            }
            row.pending = Some(id.is_some_and(|id| {
                registry.adapter_for(id).is_some()
                    && (desired.adapter_for(id).is_none()
                        || desired.manifest_hash(id) != registry.manifest_hash(id))
            }));
        }
        self.synced(Ok(self.with_harness_sync(listed)))
    }

    /// `listed` with what the account's sync says of each manifest: where
    /// one that arrived came from, which the sync removed while this core
    /// still offers them, and how many machines a removal reaches.
    #[allow(unused_mut)]
    fn with_harness_sync(
        &self,
        #[cfg_attr(target_env = "musl", allow(unused_mut))] mut listed: Vec<
            crate::manifest::Listed,
        >,
    ) -> Vec<crate::manifest::Listed> {
        let registry = self.registry.snapshot();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        {
            let offered: Vec<(String, String, String)> = registry
                .adapters()
                .filter_map(|harness| {
                    let file = harness.source()?.to_string();
                    Some((
                        harness.id().to_string(),
                        file,
                        harness.describe().product.to_string(),
                    ))
                })
                .collect();
            let ids: Vec<String> = offered.iter().map(|(id, _, _)| id.clone()).collect();
            let Some(sync) = self
                .account
                .as_ref()
                .and_then(|account| account.harness_sync(&ids))
            else {
                return listed;
            };
            for row in &mut listed {
                row.others = Some(sync.others);
                let Some(id) = row.id.as_deref().filter(|_| !row.on) else {
                    continue;
                };
                if let Some((hash, label)) = sync.from.get(id) {
                    if row.hash.as_deref() == Some(hash.as_str()) {
                        row.from = Some(label.clone().unwrap_or_default());
                    }
                }
            }
            for (id, file, product) in offered {
                let Some(by) = sync.removed.get(&id) else {
                    continue;
                };
                if let Some(row) = listed.iter_mut().find(|row| row.file == file) {
                    row.removed_by = Some(by.clone().unwrap_or_default());
                    continue;
                }
                listed.push(crate::manifest::Listed {
                    file,
                    id: Some(id),
                    product: Some(product),
                    running: true,
                    removed_by: Some(by.clone().unwrap_or_default()),
                    ..Default::default()
                });
            }
        }
        listed
    }

    /// The folder the manifest files are kept in on this machine, made
    /// first where it is not there yet, so it can be shown.
    pub fn manifest_folder(&self) -> Result<String, String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        let folder = crate::manifest::folder(home);
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("could not create {}: {error}", folder.display()))?;
        Ok(folder.to_string_lossy().to_string())
    }

    /// Turns the manifest in `file` on or off on this machine. Turning it on
    /// takes `hash`, the hash its listing gave, and is refused where the
    /// file has changed since or its program is not on the PATH. It takes
    /// effect at once unless a session uses the loaded adapter.
    pub fn manifest_harness_set(
        &self,
        file: &str,
        on: bool,
        hash: Option<&str>,
    ) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        self.synced(crate::manifest::set(
            home,
            file,
            on,
            hash,
            &env::environment().vars,
        ))?;
        self.reload_harness_file(file, !on)
    }

    /// Removes the manifest in `file` from this machine and drops its
    /// switch, where the file still has `hash`, the hash its listing gave.
    pub fn manifest_harness_remove(&self, file: &str, hash: &str) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        self.synced(crate::manifest::remove(home, file, hash))?;
        self.reload_harness_file(file, true)
    }

    /// Checks a manifest an agent asked to save, as its keys, on this
    /// machine: the file it would be written to and its text, or why it
    /// will not do. See the manifest_save module.
    pub fn manifest_check(
        &self,
        fields: &serde_json::Value,
        replaces: Option<&str>,
        today: &str,
    ) -> Result<crate::manifest_save::Checked, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_deref().ok_or("no home folder")?;
        crate::manifest_save::check(home, &registry, fields, replaces, today)
    }

    /// Writes a manifest as it was checked: a new file, or a change over
    /// the file whose hash is `previous`. It is off either way.
    pub fn manifest_write(
        &self,
        file: &str,
        text: &str,
        hash: &str,
        previous: Option<&str>,
    ) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        let approved = self.desired_harnesses.snapshot();
        self.synced(crate::manifest_save::write(
            home, file, text, hash, previous,
        ))?;
        self.saved_harnesses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(file.to_string(), (hash.to_string(), approved));
        self.reload_harness_file(file, true)
    }

    /// Takes back a manifest written as `hash`: removes it, or puts back
    /// `previous`, the text it had.
    pub fn manifest_undo(
        &self,
        file: &str,
        hash: &str,
        previous: Option<&str>,
    ) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home folder")?;
        self.synced(crate::manifest_save::undo(home, file, hash, previous))?;
        let saved = self
            .saved_harnesses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(file);
        if let Some((_, approved)) = saved.filter(|(written, _)| written == hash) {
            if previous.is_some_and(|text| {
                approved
                    .tool_manifests()
                    .get(file)
                    .is_some_and(|old| old == text)
            }) {
                let _gate = self
                    .harness_reload
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let next = self
                    .desired_harnesses
                    .snapshot()
                    .restore_file(&approved, file);
                self.desired_harnesses.publish(next);
                drop(_gate);
                self.watch_manifests()?;
                self.reload_harnesses()?;
                crate::events::emit(&self.sink, "harnesses_changed", &serde_json::json!({}));
                return Ok(());
            }
        }
        self.reload_harness_file(file, true)
    }

    pub fn detect(&self, id: &str) -> Result<DetectReport, String> {
        let registry = self.registry.snapshot();
        let adapter = registry
            .adapter_for(id)
            .ok_or_else(|| format!("no adapter for {id}"))?;
        let environment = env::environment();

        Ok(DetectReport {
            id: adapter.id().to_string(),
            path: adapter
                .detect(&environment.vars)
                .map(|p| p.to_string_lossy().to_string()),
            caps: Some(adapter.caps()),
            from_login_shell: environment.from_login_shell,
        })
    }

    /// `cwd` is where the agent runs when that is not the project itself:
    /// a worktree under it that a resumed session belongs to. `config_dir`
    /// is where the agent keeps its configuration when the session runs
    /// under an account of the user's own, spelled with `~` for the home.
    /// `instructions` are a workflow's, for a session that follows one: it
    /// directs the others, has the workbench's tools whatever its project
    /// was told about live updates, and, with `start_only`, delegates only
    /// through them. `afresh` says what a resumed session is told now, its
    /// instructions or none, differs from what its conversation was first
    /// given. `token` is what the window knows the session by, which the
    /// agent's tools are given so that every call they make names it.
    /// `mode` is the mode the conversation last ran in where the window
    /// knows it, by the name its integrated sessions offer it under. Where
    /// it names none, `hold` says the mode the terminal goes no further
    /// than, as for [`Core::integrated_start`].
    /// `compact_at` is the context, in tokens, at which an agent that takes
    /// one compacts the conversation on its own, and `cache_ttl` how long
    /// Claude Code keeps its prompt cache, `5m` or `1h`, where the user set
    /// no lifetime of their own. `profile` is the Codex
    /// profile a Codex session runs under, by the name of one found in the
    /// account's Codex home. `harness_agent` is the harness's own agent the
    /// session runs as, as [`Core::runs_as`] takes it.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: Option<String>,
        token: Option<&str>,
        prompt: Option<&str>,
        model: Option<&str>,
        mode: Option<&str>,
        effort: Option<&str>,
        config_dir: Option<&str>,
        profile: Option<&str>,
        instructions: Option<&str>,
        start_only: bool,
        afresh: bool,
        compact_at: Option<u64>,
        cache_ttl: Option<&str>,
        bring_back: bool,
        delegated: bool,
        starter: Option<&str>,
        made_worktree: bool,
        plugin_start: Option<&str>,
        continues: Option<&str>,
        name: Option<&str>,
        harness_agent: Option<&str>,
        settings: &crate::integrated::AgentValues,
        hold: StartHold,
        cols: u16,
        rows: u16,
        output: impl FnOnce(&str) -> Output,
    ) -> Result<Spawned, String> {
        let _leading = self.claim_start(token)?;
        let _gate = self.move_gate.read().map_err(|e| e.to_string())?;
        self.check_move(token, session.as_deref())?;
        let _ = self.reload_harnesses();
        let (_reservation, registry) = self.reserve_harness(agent);
        let login = if token.is_some() && self.home().is_some() {
            Some(self.session_login(
                agent,
                session.as_deref(),
                token,
                config_dir,
                None,
                session.is_some(),
            )?)
        } else {
            None
        };
        let config_dir = match &login {
            Some(login) => login.directory.as_deref(),
            None => config_dir,
        };
        // A terminal normally asks in the harness. A delegated start
        // needs the answer before the terminal takes its first prompt.
        if delegated {
            let folder = cwd.unwrap_or(project);
            let adapter = registry
                .adapter_for(agent)
                .ok_or_else(|| format!("no adapter for {agent}"))?;
            if let Some(protocol) = adapter.integrated() {
                let home = self.home.as_deref().ok_or("no home directory")?;
                if !crate::chats::named(home, folder) {
                    let expanded = adapter
                        .describe()
                        .account_dir(config_dir)
                        .map(|dir| account::expand(home, dir));
                    self.require_trust(
                        protocol,
                        &adapter.describe().product,
                        expanded.as_deref(),
                        &env::environment().vars,
                        folder,
                    )?;
                }
            }
        }
        // Left to itself, an agent's terminal resumes a conversation in the
        // mode it recorded, or in its settings', so one held to a mode is
        // told the one it starts in.
        let named = mode.filter(|mode| !mode.trim().is_empty());
        let most_mode = hold.most.filter(|_| named.is_none());
        let held = most_mode.as_deref().and_then(|most| {
            let adapter = registry.adapter_for(agent)?;
            let harness = adapter.describe();
            harness.mode(most)?;
            let home = self.home.as_deref();
            let expanded = harness
                .account_dir(config_dir)
                .and_then(|dir| home.map(|home| account::expand(home, dir)));
            start_mode(
                adapter.integrated()?,
                harness,
                None,
                Some(most),
                session.as_deref(),
                home,
                expanded.as_deref(),
                &env::environment().vars,
                cwd.unwrap_or(project),
            )
        });
        let most_mode = most_mode.filter(|_| held.is_some());
        let mode = named.or(held.as_deref());
        let Prepared {
            command,
            files,
            session_id,
        } = self.prepare(
            agent,
            project,
            cwd,
            session,
            token,
            prompt,
            model,
            mode,
            effort,
            config_dir,
            profile,
            instructions,
            start_only,
            afresh,
            compact_at,
            cache_ttl,
            bring_back,
            harness_agent,
            settings,
            &env::environment().vars,
        )?;
        // The project a session belongs to is the one that is open, which
        // is what the plugins know it by, and not the worktree under it
        // the agent may run in.
        let opened = project.to_string_lossy().to_string();
        let token = token.filter(|token| !token.trim().is_empty());
        let config_dir = config_dir.filter(|dir| !dir.trim().is_empty());
        let project = cwd.unwrap_or(project);
        let started = now_secs();
        // A harness whose terminal or records say what its hooks do not
        // follows the session, and is handed the terminal's bytes too, as
        // they go to the window.
        let watched = registry.adapter_for(agent).zip(self.home.clone());
        let output = |pty_id: &str| -> Output {
            if let (Some(host), Some(token)) = (&self.integrated.notifications, token) {
                host.start(
                    pty_id,
                    token,
                    &opened,
                    name,
                    starter,
                    session_id.as_deref(),
                    true,
                    agent,
                );
            }
            let mut window = output(pty_id);
            let sessions = Arc::clone(&self.sessions);
            let owned = pty_id.to_string();
            // The session is listed just after this is made, so it counts
            // as running until it first is, for a few seconds at most.
            let seen = std::sync::atomic::AtomicBool::new(false);
            let made = std::time::Instant::now();
            let alive = move || {
                use std::sync::atomic::Ordering;
                if sessions.holds(&owned) {
                    seen.store(true, Ordering::Relaxed);
                    return true;
                }
                !seen.load(Ordering::Relaxed) && made.elapsed() < std::time::Duration::from_secs(5)
            };
            let watch = watched.and_then(|(adapter, home)| {
                adapter.watch_terminal(adapter::WatchCtx {
                    sink: Arc::clone(&self.sink),
                    alive: Box::new(alive),
                    home,
                    pty_id: pty_id.to_string(),
                    token: token.map(str::to_string),
                    session: session_id.clone(),
                    folder: project.to_path_buf(),
                    config_dir: config_dir.map(str::to_string),
                    started,
                })
            });
            match watch {
                None => window,
                Some(mut watch) => Box::new(move |bytes: &[u8]| {
                    watch(bytes);
                    window(bytes)
                }),
            }
        };
        let pty_id = pty::spawn(
            Arc::clone(&self.sink),
            Arc::clone(&self.sessions),
            command,
            size(cols, rows),
            output,
            files,
        )?;
        // From here the terminal's own record is the latest. A terminal
        // never changes a policy selected in Chord.
        let native = registry
            .adapter_for(agent)
            .is_some_and(|adapter| adapter.describe().conversation_policies.is_none());
        if let Some((store, id)) = self
            .session_store
            .as_ref()
            .zip(session_id.clone())
            .filter(|_| native)
        {
            let change = crate::session_store::Change::RunMode {
                id,
                harness: agent.to_string(),
                mode: None,
            };
            let _ = store.update(&change, None);
        }
        if let Some(token) = token {
            self.sessions.bind_token(&pty_id, token.trim());
        }
        if let (Some(secrets), Some(token)) = (&self.secrets, token) {
            secrets.bind(&pty_id, token);
        }
        if let Some(plugins) = &self.plugins {
            // A worktree the app made is one of its own, under the project's
            // worktrees and named for its branch.
            let made = cwd
                .filter(|_| made_worktree)
                .and_then(|cwd| git::made_branch(Path::new(&opened), cwd));
            plugins.session_started(
                &pty_id,
                Started {
                    session: session_id.as_deref(),
                    token,
                    project: &opened,
                    cwd: &cwd.unwrap_or(project).to_string_lossy(),
                    starter: starter.filter(|starter| !starter.trim().is_empty()),
                    worktree: made.is_some(),
                    branch: made.as_deref(),
                    by: plugin_start,
                    continues,
                    name,
                },
            );
        }
        self.harness_reload
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(pty_id.clone(), agent.to_string());
        self.retire_phone_project(project);
        Ok(Spawned {
            pty_id,
            session_id,
            most_mode,
        })
    }

    /// The command a terminal session is started with, the files of its
    /// own it was given, and its id when the workbench knows it, for
    /// [`Core::spawn`], in the environment `vars`. Whether the session
    /// directs the others is whether it follows a workflow, wherever it
    /// runs.
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: Option<String>,
        token: Option<&str>,
        prompt: Option<&str>,
        model: Option<&str>,
        mode: Option<&str>,
        effort: Option<&str>,
        config_dir: Option<&str>,
        profile: Option<&str>,
        instructions: Option<&str>,
        start_only: bool,
        afresh: bool,
        compact_at: Option<u64>,
        cache_ttl: Option<&str>,
        bring_back: bool,
        harness_agent: Option<&str>,
        settings: &crate::integrated::AgentValues,
        vars: &HashMap<String, String>,
    ) -> Result<Prepared, String> {
        let registry = self.registry.snapshot();
        let adapter = registry
            .adapter_for(agent)
            .ok_or_else(|| format!("no adapter for {agent}"))?;
        // A Claude Code conversation held at the point it went back to would
        // go on in its terminal with what that left out, since the terminal
        // does not take the point: only where the user agreed, which lets
        // the point go. Refused before anything is made.
        if let Some(session) = session.as_deref() {
            if self.held_in(agent, project, cwd, session, config_dir, vars) {
                if !bring_back {
                    return Err(format!("{HELD}: {TERMINAL_HELD}"));
                }
                self.held.release(session);
            }
        }
        let instructions = instructions.filter(|text| !text.trim().is_empty());
        let token = token.filter(|token| !token.trim().is_empty());
        let orchestrator = instructions.is_some();
        self.hooks_for(agent, project, cwd, config_dir);
        let project = cwd.unwrap_or(project);

        // A resumed session's id is known, and a fresh one's when the agent
        // takes the one the workbench chooses; one it mints is found later.
        let resumed = session.is_some();
        let session_id = match session {
            Some(id) => Some(id),
            None if adapter.takes_id() => Some(new_session_id()),
            None => None,
        };
        // An account names no directory for a harness that no variable
        // moves, so none is made or given for it.
        let config_dir = adapter.describe().account_dir(config_dir);
        let model = model.filter(|model| !model.trim().is_empty());
        let runs_as = self.runs_as(adapter, project, config_dir, harness_agent, vars)?;
        let mut start = adapter.start(&adapter::StartCtx {
            home: self.home.as_deref(),
            project,
            config_dir,
            vars,
            model,
            cache_ttl,
            compact_at,
            profile,
            afresh: resumed && afresh,
            wrap_up_at: None,
            agent: runs_as.as_deref(),
        })?;
        let expanded =
            config_dir.and_then(|dir| self.home.as_deref().map(|home| account::expand(home, dir)));
        // An account's directory exists before the agent is pointed at it:
        // Claude Code makes its own, Codex refuses to start without one.
        if let Some(dir) = &expanded {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        // A chat in a terminal starts without the harness's trust question
        // while the chats folder holds only what the workbench wrote, and
        // not at all while it holds more, unless the user let that start
        // go. A folder inside it is not given its trust.
        if let (Some(home), Some(protocol)) = (self.home.as_deref(), adapter.integrated()) {
            if self.chats_start(agent, expanded.as_deref(), vars, project)? {
                self.vouch_in_terminal(adapter, &mut start, expanded.as_deref(), vars, project)?;
            } else if crate::chats::beneath(home, project)
                && protocol.trusted(home, expanded.as_deref(), vars, project)
                && !Self::folder_trusted(home, protocol, expanded.as_deref(), vars, project)
            {
                return Err(beneath_chats(project, &adapter.describe().product));
            }
        }
        // A session that follows a workflow hands its work out with the
        // workbench's start tool, so it is not started where no tool server
        // can reach it.
        // Where the agent's own configuration already points at the server,
        // an agent that passes its servers only the variables it is told to
        // is told the server again, with the session's token to pass on, and
        // an agent given its own tools of the server by name gives them only
        // where the server of that name is the workbench's.
        let found = self
            .home
            .as_deref()
            .map(|home| hook::tool_server(&registry, home, project, agent, config_dir, vars));
        let server = match (instructions, &found) {
            (None, _) => None,
            (Some(_), Some(hook::ToolServer::Configured)) => None,
            (Some(_), Some(hook::ToolServer::Named(daemon))) => Some(daemon.clone()),
            (Some(_), Some(hook::ToolServer::Missing) | None) => return Err(NO_TOOLS.into()),
        };
        let configured = match (&found, self.home.as_deref()) {
            (Some(hook::ToolServer::Configured), Some(home)) => Some(hook::daemon_path(home)),
            _ => None,
        };
        // Files the harness reads are files of the session's own, which go
        // when the session does.
        let mut files = SessionFiles::default();
        let mut write = self.home.as_deref().map(|home| {
            let files = &mut files;
            move |extension: &str, text: &str| files.write(home, extension, text)
        });
        adapter.terminal_start(
            &mut start,
            adapter::TerminalCtx {
                instructions,
                server: server.as_deref(),
                configured: configured.as_deref(),
                write: write.as_mut().map(|write| write as &mut adapter::WriteFile),
                env: Some((project, vars)),
                settings,
            },
        )?;
        let through_cmd = adapter
            .detect(vars)
            .is_some_and(|binary| crate::cmd_shim::through_cmd(&binary, vars));
        // The workbench hears a terminal's turns end through the hooks in
        // the folder it runs in, and only then can it write to the agent
        // once a session it started stops or asks after the turn ended.
        let wakes = self
            .home
            .as_deref()
            .is_some_and(|home| hook::hears_turns(&registry, home, project, agent));
        let prompt = prompt.filter(|prompt| !prompt.trim().is_empty());
        let prompt = first_prompt(prompt, through_cmd, &mut files, self.home.as_deref())?;
        let ctx = LaunchCtx {
            project,
            env: vars,
            session: session_id.as_deref(),
            token,
            prompt: prompt.as_deref(),
            model,
            mode: mode.filter(|mode| !mode.trim().is_empty()),
            effort: effort
                .filter(|effort| !effort.trim().is_empty())
                .filter(|_| adapter.caps().terminal_effort),
            config_dir: expanded.as_deref(),
            orchestrator,
            instructions,
            start_only: instructions.is_some() && start_only,
            server: server.as_deref(),
            wakes,
            start: &start,
        };
        let surface = match &session_id {
            Some(id) if resumed => adapter.resume(&ctx, id)?,
            Some(id) => adapter.launch(&ctx, id)?,
            None => adapter.launch(&ctx, "")?,
        };
        let Surface::Pty(command) = surface;
        Ok(Prepared {
            command,
            files,
            session_id,
        })
    }

    /// Starts an agent as an integrated session: a process spoken to in
    /// messages, whose news goes out as `integrated_event`. A fresh
    /// session's id is chosen here, as for a pty; `session` resumes one.
    /// The rest is as for [`Core::spawn`], with the mode and the effort the
    /// session starts in, and the workbench's tool server attached to the
    /// session when the daemon is installed where the agents look for it.
    ///
    /// The agent skips its own trust question when driven this way, so a
    /// folder it does not hold as trusted is refused with an error that
    /// starts with [`crate::integrated::UNTRUSTED`], until
    /// [`Core::integrated_trust`] records the user's yes.
    ///
    /// `instructions`, `start_only` and `afresh` are a workflow's, as for
    /// [`Core::spawn`]: a session that follows one directs the others, is
    /// not started where no tool server can reach it, and is given the
    /// instructions, and with `start_only` loses its agent's own subagent
    /// tools, the same way a terminal session is. With `reads_only` the
    /// harness's own tools that change files are refused from the first
    /// turn; given none, a session reads only where it is a member that
    /// reads only of a run that holds. `profile` is the Codex profile, as
    /// for [`Core::spawn`].
    ///
    /// With `team`, one of the teams in use by name, the session is the
    /// lead of a team's run that begins before its first turn, so the
    /// run's holds are on from then. Given no `instructions`, it is told
    /// the team's members and gates in their place, and unless the team
    /// says otherwise it reads only and delegates only. With `from_here`,
    /// a conversation taken up with `team` takes the team up from there:
    /// its run begins anew from the commit the folder is at, what is not
    /// committed counting as its change, and whatever run the lead had is
    /// removed. A later start of
    /// the lead needs no `team`: its run holds on, and it is told the team
    /// the run began with. With `again`, a lead whose row says it leads
    /// `team` is started again as the lead of the run its token has kept:
    /// that run goes on under the team it began with, an ended one holding
    /// again, and no run is ever begun. Where none is kept, or agents are
    /// switched off, it starts leading none and says why in `led_none`;
    /// settings that cannot be read refuse the start. With `joining`, the session is
    /// recorded in the run the session that asked for it is in, as one of
    /// the team's agents; one the team does not have is not started.
    /// `harness_agent` is the harness's own agent the session runs as, as
    /// [`Core::runs_as`] takes it, on every later start of the run too.
    #[allow(clippy::too_many_arguments)]
    pub fn integrated_start(
        &self,
        briefing: Option<crate::briefings::Briefing>,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: Option<String>,
        token: Option<&str>,
        model: Option<&str>,
        mode: Option<&str>,
        effort: Option<&str>,
        config_dir: Option<&str>,
        profile: Option<&str>,
        instructions: Option<&str>,
        start_only: bool,
        afresh: bool,
        compact_at: Option<u64>,
        cache_ttl: Option<&str>,
        reads_only: Option<bool>,
        starter: Option<&str>,
        made_worktree: bool,
        plugin_start: Option<&str>,
        continues: Option<&str>,
        name: Option<&str>,
        team: Option<&str>,
        again: bool,
        from_here: bool,
        last_chosen: LastChosen,
        joining: Option<crate::run::Joining>,
        wrap_up_at: Option<u64>,
        account: Option<crate::account::Dirs>,
        fork: Option<Forking>,
        harness_agent: Option<&str>,
        agent_settings: crate::integrated::AgentValues,
        policy: Option<crate::conversation_policy::Selection>,
        hold: StartHold,
    ) -> Result<crate::integrated::Started, String> {
        crate::integrated::agent_values_ok(&agent_settings)?;
        let reads_only = self.starts_reading_only(reads_only, token);
        let mut run = Run {
            policy,
            agent: agent.to_string(),
            project: project.to_path_buf(),
            cwd: cwd.map(Path::to_path_buf),
            session,
            token: token.map(str::to_string),
            model: model.map(str::to_string),
            mode: mode.map(str::to_string),
            effort: effort.map(str::to_string),
            agent_settings,
            config_dir: config_dir.map(str::to_string),
            account,
            profile: profile.map(str::to_string),
            instructions: instructions.map(str::to_string),
            start_only,
            afresh,
            compact_at,
            cache_ttl: cache_ttl.map(str::to_string),
            reads_only,
            starter: starter
                .filter(|starter| !starter.trim().is_empty())
                .map(str::to_string),
            made_worktree,
            plugin_start: plugin_start.map(str::to_string),
            continues: continues.map(str::to_string),
            name: name.map(str::to_string),
            team: team
                .map(str::trim)
                .filter(|team| !team.is_empty())
                .map(str::to_string),
            again,
            from_here,
            last_chosen,
            joining,
            wrap_up_at,
            undo: None,
            compaction: None,
            hold,
            fork: None,
            unsaid_fork: None,
            harness_agent: harness_agent
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string),
        };
        // Never alongside another device's start of the same session: that
        // start is the session's run, which the window then follows.
        let _leading = self.claim_start(run.token.as_deref())?;
        match fork {
            Some(Forking::From(from)) => return self.start_fork(run, &from),
            Some(Forking::Again(unsaid)) => {
                let started = self.start_fork_again(run, unsaid)?;
                self.hand_over_left(&started.id);
                return Ok(started);
            }
            None => {}
        }
        let led_none = self.lead_again(&mut run)?;
        // A conversation held at the point it went back to goes on from
        // there.
        let at = run
            .session
            .as_deref()
            .and_then(|session| self.held_at(&run, session));
        let explicit = policy.filter(|choice| {
            run.session.is_none() && run.starter.is_none() && choice.selected.is_some()
        });
        let started = self.start_briefed(run, at, briefing, false)?;
        self.hand_over_left(&started.id);
        if let Some(selected) = explicit.and_then(|choice| {
            let started_run = self.run(&started.id).ok()?;
            choice.resolve(None, started_run.reads_only).preference()
        }) {
            if let Err(reason) = self
                .settings()
                .and_then(|store| store.remember_policy(agent, selected))
            {
                eprintln!("Could not remember the conversation policy: {reason}");
            }
        }
        Ok(crate::integrated::Started {
            led_none,
            ..started
        })
    }

    /// Whether the session with this token, a lead or any other, runs here
    /// integrated, or is being started: one that is being stopped does not.
    fn lead_live(&self, token: &str) -> bool {
        let starting = self
            .leading
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .any(|lead| lead == token);
        starting || self.live_run(token).is_some()
    }

    /// Refuses a session that is moving: held here for another machine,
    /// brought here with its claim unanswered, or gone on elsewhere.
    fn check_move(&self, token: Option<&str>, session: Option<&str>) -> Result<(), String> {
        let went = token
            .and_then(|token| self.continues_on(token.trim()))
            .map(|machine| format!("The session continues on {machine}."));
        // A mark can stand for a session that went on elsewhere, and then
        // the machine is said.
        let say = |why: String| went.clone().unwrap_or(why);
        if let Some(home) = self.home() {
            if let Some(session) = session {
                crate::held_moves::check_conversation(home, session).map_err(say)?;
                crate::held_moves::check_returning(home, None, Some(session)).map_err(say)?;
                for row in self.sessions_held() {
                    if row.conversation.as_deref() == Some(session) {
                        crate::held_moves::check(home, &row.token).map_err(say)?;
                    }
                }
            }
            if let Some(token) = token.map(str::trim) {
                crate::held_moves::check(home, token).map_err(say)?;
                crate::held_moves::check_claimed(home, token)?;
                crate::held_moves::check_returning(home, Some(token), None).map_err(say)?;
            }
        }
        went.map_or(Ok(()), Err)
    }

    fn claim_start(&self, token: Option<&str>) -> Result<Leading<'_>, String> {
        Leading::claim(&self.leading, token, |token| {
            if let Some(id) = self
                .live_run(token)
                .or_else(|| self.sessions.holding(token))
            {
                return Err(format!("session already running: {id}"));
            }
            if self.sessions_held.resumed_elsewhere(token) {
                return Err(format!(
                    "the session {token} is being started again on another device"
                ));
            }
            Ok(())
        })
    }

    pub(crate) fn live_run(&self, token: &str) -> Option<String> {
        let ids: Vec<String> = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .filter(|(_, run)| run.token.as_deref().map(str::trim) == Some(token))
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter().find(|id| self.integrated.running(id))
    }

    /// The machine the session `token` went on on, where it went on on
    /// another one: it starts there, not here, until it is brought back.
    pub(crate) fn continues_on(&self, token: &str) -> Option<String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        if let Some(account) = &self.account {
            return account
                .moved_away(token)
                .map(|one| one.machine.unwrap_or_else(|| "another machine".into()));
        }
        let _ = token;
        None
    }

    /// Where the session `token` goes on, for a message that waits for it in
    /// the account.
    pub(crate) fn went_on(&self, token: &str) -> crate::mailbox::WentOn {
        use crate::mailbox::WentOn;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows", target_os = "linux"),
            not(target_env = "musl")
        ))]
        if let Some(away) = self
            .account
            .as_ref()
            .and_then(|account| account.moved_away(token))
        {
            let claim_waits =
                || (self.home()).is_some_and(|home| crate::held_moves::claim_waits(home, token));
            return if self.held_for_move(token).is_some() || claim_waits() {
                WentOn::Unsettled
            } else {
                WentOn::To(away.machine_id.parse().ok())
            };
        }
        let _ = token;
        WentOn::Here
    }

    /// Whether a session with this token runs here or is being started, as
    /// this core knows it: an integrated session, running or on its way up,
    /// or a terminal its start named the token of.
    fn token_live(&self, token: &str) -> bool {
        self.lead_live(token) || self.sessions.holding(token).is_some()
    }

    /// The name the harness takes for its own agent `name`, for a session
    /// in `project` under the account whose directory is `config_dir`, or
    /// None where none is asked: the harness's agents say whether it runs
    /// as itself there, and a start that asks for one that does not is
    /// refused with why.
    fn runs_as(
        &self,
        adapter: &dyn adapter::Harness,
        project: &Path,
        config_dir: Option<&str>,
        name: Option<&str>,
        vars: &HashMap<String, String>,
    ) -> Result<Option<String>, String> {
        let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
            return Ok(None);
        };
        let product = &adapter.describe().product;
        let (Some(home), Some(agents)) = (self.home.as_deref(), adapter.agents()) else {
            return Err(format!("{product} runs none of its agents as itself"));
        };
        let dir = account::harness_dir(adapter.describe(), home, config_dir, vars);
        agents
            .runs(home, project, &dir, name)
            .map(Some)
            .map_err(|why| format!("{name} was not started: {why}"))
    }

    /// Whether a session starts reading only: as `said`, else as the member
    /// of a run that holds the session a token names joined it, so a
    /// window that lost what the session works as never widens a member.
    fn starts_reading_only(&self, said: Option<bool>, token: Option<&str>) -> bool {
        let registry = self.registry.snapshot();
        if self
            .home
            .as_deref()
            .zip(token)
            .is_some_and(|(home, token)| {
                crate::run::attempts::read(home, token)
                    .ok()
                    .flatten()
                    .is_some()
            })
        {
            return true;
        }

        said.unwrap_or_else(|| {
            let token = token.map(str::trim).filter(|token| !token.is_empty());
            match (self.home.as_deref(), token) {
                (Some(home), Some(token)) => crate::run::member_reads_only(&registry, home, token),
                _ => false,
            }
        })
    }

    /// Starts `run` as a fork of the conversation of the running session
    /// `from` names, at rest, from before the message it names or from its
    /// end, on the settings that session runs on now. The conversation
    /// forked is left as it was. Answers once the fork is ready, so a
    /// harness that refuses the fork fails the start with its words, and
    /// records where the fork came from in the session store. Fails, with
    /// nothing started, where the session is not at rest or its harness
    /// cannot fork there.
    fn start_fork(
        &self,
        mut run: Run,
        from: &ForkFrom,
    ) -> Result<crate::integrated::Started, String> {
        let registry = self.registry.snapshot();
        crate::integrated::rest(&self.integrated, &from.run)?;
        let parent = self.run(&from.run)?;
        let session = crate::integrated::conversation(&self.integrated, &from.run)?;
        let adapter = registry
            .adapter_for(&parent.agent)
            .ok_or_else(|| format!("no adapter for {}", parent.agent))?;
        let (caps, product) = (adapter.caps(), adapter.describe().product.to_string());
        if !caps.forks {
            return Err(format!("{product} cannot fork a conversation"));
        }
        if from.message.is_some() && !caps.forks_at_message {
            return Err(crate::records::cannot_fork_at(&product));
        }
        let (at, entry) = match self.records(&registry, &parent.agent, parent.config_dir.as_deref())
        {
            Some((records, ctx)) => {
                let (project, cwd) = (&parent.project, parent.cwd.as_deref());
                let at = records.fork_at(&ctx, project, cwd, &session, from.message.as_deref())?;
                let entry = at
                    .clone()
                    .or_else(|| records.fork_end(&ctx, project, cwd, &session));
                (at, entry)
            }
            None if from.message.is_some() => return Err(crate::records::cannot_fork_at(&product)),
            None => (None, None),
        };
        let settings = crate::integrated::settings(&self.integrated, &from.run)?;
        run.agent = parent.agent.clone();
        run.project = parent.project.clone();
        run.cwd = parent.cwd.clone();
        run.config_dir = parent.config_dir.clone();
        run.harness_agent = parent.harness_agent.clone();
        run.session = None;
        run.model = settings.model.or(run.model);
        run.policy = settings.policy.map(|state| state.selection).or(run.policy);
        run.mode = settings.mode.or(run.mode);
        run.effort = settings.effort.or(run.effort);
        run.agent_settings = settings.agent;
        run.hold.precaution = parent.hold.precaution && settings.reads_only && !run.reads_only;
        run.reads_only = run.reads_only || settings.reads_only;
        run.team = None;
        run.joining = None;
        run.fork = Some(Fork {
            from: session.clone(),
            at,
        });
        let started = self.start_run(run, None)?;
        self.forked(
            started,
            UnsaidFork {
                from: session,
                at: crate::integrated::now_millis(),
                message: from.message.clone(),
                entry,
            },
        )
    }

    /// Starts `run` again as the fork `unsaid` says it is, one nothing was
    /// said in yet, on its own conversation, the one `run` names. Where
    /// the harness keeps the fork already, as Codex keeps a thread it
    /// forked, the run resumes it. Where it keeps nothing of it, as Claude
    /// Code and Antigravity CLI keep nothing of a fork before its first
    /// turn, the run forks the conversation it was forked from again, from
    /// the point it was first forked at, under the same id for a harness
    /// that takes one. Either way the fork is kept in the session store
    /// with where it came from once something is said in it. Where the
    /// fork cannot be made again, as where the original no longer holds
    /// that point, or the fork fails to start, the session goes on as a
    /// fresh conversation under a new id, and the start says why.
    fn start_fork_again(
        &self,
        mut run: Run,
        unsaid: UnsaidFork,
    ) -> Result<crate::integrated::Started, String> {
        let session = run
            .session
            .clone()
            .ok_or("a fork started again names its own conversation")?;
        run.team = None;
        run.joining = None;
        let mut fresh = run.clone();
        fresh.session = None;
        let why = match self.fork_again(run, &session, unsaid) {
            Ok(Ok(started)) => return Ok(started),
            Ok(Err(why)) => why,
            Err(why) => return Err(why),
        };
        self.start_run(fresh, None)
            .map(|started| crate::integrated::Started {
                unforked: Some(why),
                ..started
            })
    }

    /// Makes the fork `unsaid` says again, as [`Core::start_fork_again`]
    /// says: answers the fork started, or, inside, why it could not be
    /// made, with nothing left running. Fails outright where the start
    /// itself fails, as where the folder is not trusted, which a fresh
    /// start would fail on as well.
    fn fork_again(
        &self,
        mut run: Run,
        session: &str,
        unsaid: UnsaidFork,
    ) -> Result<Result<crate::integrated::Started, String>, String> {
        let registry = self.registry.snapshot();
        let adapter = registry
            .adapter_for(&run.agent)
            .ok_or_else(|| format!("no adapter for {}", run.agent))?;
        let records = self.records(&registry, &run.agent, run.config_dir.as_deref());
        let kept = records.as_ref().is_none_or(|(records, ctx)| {
            !records.missing(ctx, &run.project, run.cwd.as_deref(), session)
        });
        if kept {
            let at = self.held_at(&run, session);
            let started = self.start_run(run, at)?;
            return Ok(self.forked(started, unsaid));
        }
        let (caps, product) = (adapter.caps(), adapter.describe().product.to_string());
        if !caps.forks {
            return Ok(Err(format!("{product} cannot fork a conversation")));
        }
        if unsaid.message.is_some() && !caps.forks_at_message {
            return Ok(Err(crate::records::cannot_fork_at(&product)));
        }
        let (project, cwd) = (run.project.clone(), run.cwd.clone());
        let at = match (&records, &unsaid.entry) {
            (Some((records, ctx)), Some(entry)) => {
                if !records.holds(ctx, &project, cwd.as_deref(), &unsaid.from, entry) {
                    return Ok(Err(NO_LONGER_HELD.into()));
                }
                Some(entry.clone())
            }
            (Some((records, ctx)), None) => match records.fork_at(
                ctx,
                &project,
                cwd.as_deref(),
                &unsaid.from,
                unsaid.message.as_deref(),
            ) {
                Ok(at) => at,
                Err(why) => return Ok(Err(why)),
            },
            (None, _) => None,
        };
        run.fork = Some(Fork {
            from: unsaid.from.clone(),
            at,
        });
        if !adapter.takes_id() {
            run.session = None;
        }
        let started = self.start_run(run, None)?;
        Ok(self.forked(started, unsaid))
    }

    /// Waits for the fork `started` to be ready, and keeps where it was
    /// forked from until something is said in it. Answers the start with
    /// the fork's conversation, or fails with why, with nothing left
    /// running.
    fn forked(
        &self,
        started: crate::integrated::Started,
        unsaid: UnsaidFork,
    ) -> Result<crate::integrated::Started, String> {
        let forked = match crate::integrated::ready(&self.integrated, &started.id) {
            Ok(forked) => forked,
            Err(why) => {
                let _ = crate::integrated::stop(&self.integrated, &started.id);
                return Err(why);
            }
        };
        if let Some(run) = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(&started.id)
        {
            run.unsaid_fork = Some(unsaid.clone());
        }
        Ok(crate::integrated::Started {
            session_id: Some(forked),
            fork: Some(unsaid),
            ..started
        })
    }

    /// Keeps where the fork `id` runs was forked from in the session store,
    /// once something is said in it, where it has said nothing before. A
    /// store not handed over yet keeps nothing; the fork runs all the same.
    fn fork_said(&self, id: &str) {
        let Some(unsaid) = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(id)
            .and_then(|run| run.unsaid_fork.take())
        else {
            return;
        };
        let (Ok(forked), Ok(store)) = (
            crate::integrated::conversation(&self.integrated, id),
            self.session_store(),
        ) else {
            return;
        };
        let _ = store.update(
            &crate::session_store::Change::Fork {
                id: forked,
                from: unsaid.from,
                at: unsaid.at,
                message: unsaid.message,
            },
            None,
        );
    }

    /// Starts an integrated session as `run` says, from the entry `at` of a
    /// conversation it resumes where one is given, and keeps how it was
    /// started for as long as it runs.
    fn start_run(
        &self,
        run: Run,
        at: Option<String>,
    ) -> Result<crate::integrated::Started, String> {
        self.start_briefed(run, at, None, false)
    }

    fn start_briefed(
        &self,
        mut run: Run,
        at: Option<String>,
        briefing: Option<crate::briefings::Briefing>,
        restarting: bool,
    ) -> Result<crate::integrated::Started, String> {
        let _gate = self.move_gate.read().map_err(|e| e.to_string())?;
        self.check_move(run.token.as_deref(), run.session.as_deref())?;
        let _ = self.reload_harnesses();
        let (_reservation, registry) = self.reserve_harness(&run.agent);
        self.review_start_context(&mut run)?;
        if run.token.is_some() && self.home().is_some() {
            let login = self.session_login(
                &run.agent,
                run.session.as_deref(),
                run.token.as_deref(),
                run.config_dir.as_deref(),
                None,
                run.session.is_some(),
            )?;
            run.config_dir = login.directory;
        }
        self.tell_lead(&mut run)?;
        let agent = run.agent.as_str();
        let project = run.project.as_path();
        let cwd = run.cwd.as_deref();
        let token = run.token.as_deref();
        let model = run.model.as_deref();
        let mode = run.mode.as_deref();
        let effort = run.effort.as_deref();
        let config_dir = run.config_dir.as_deref();
        let instructions = run.instructions.as_deref();
        let (start_only, afresh) = (run.start_only, run.afresh);
        let adapter = registry
            .adapter_for(agent)
            .ok_or_else(|| format!("no adapter for {agent}"))?;
        let protocol = adapter
            .integrated()
            .ok_or_else(|| format!("{agent} cannot run as an integrated session"))?;
        let saved = match run.session.as_deref() {
            Some(id)
                if adapter.describe().conversation_policies.is_some() && run.fork.is_none() =>
            {
                self.session_store()?.child_bound(agent, id)?
            }
            _ => None,
        };
        let saved_limit = saved.map(|(starter, limit)| {
            run.starter = Some(starter);
            limit
        });
        if let Some(starter) = run.starter.as_deref() {
            crate::integrated::bound_child(
                &self.integrated,
                starter,
                saved_limit,
                &mut run.policy,
                |id, mode| {
                    let parent = self.run(id).ok()?;
                    Some(
                        registry
                            .adapter_for(&parent.agent)?
                            .describe()
                            .mode(mode)?
                            .standing,
                    )
                },
            )?;
        }
        if let Some(choice) = run.policy {
            if adapter.describe().conversation_policies.is_none() || mode.is_some() {
                return Err("this start does not support a conversation policy".into());
            }
            run.reads_only |= self.starts_reading_only(None, token);
            let preference = self
                .settings()
                .ok()
                .and_then(|store| store.load().settings.last_chosen.get(agent)?.policy());
            run.policy = Some(choice.resolve(preference, run.reads_only).selection);
        }
        // An account names no directory for a harness that no variable
        // moves on this machine, whatever the window that sent it runs on.
        let config_dir = adapter.describe().account_dir(config_dir);
        let environment = env::environment();
        let opened = project.to_string_lossy().to_string();
        let instructions = instructions.filter(|text| !text.trim().is_empty());
        let orchestrator = instructions.is_some();
        self.hooks_for(agent, project, cwd, config_dir);
        // An older window can send the briefing without updating the
        // core's record. Only the conversation itself can confirm that.
        let mut briefing = if let (Some(home), Some(token), Some(id), None) =
            (&self.home, token, run.session.as_deref(), &run.fork)
        {
            let stored = crate::briefings::load(home, token, id);
            // Only rewind and undo supply the state at a particular point.
            // A normal resume can also name an entry held by a prior rewind.
            if restarting {
                briefing.or(stored)
            } else {
                stored.or(briefing)
            }
        } else {
            briefing
        };
        if let (Some(state), Some(id)) = (briefing.as_mut(), run.session.as_deref()) {
            if state.message.is_none() && at.is_none() {
                if let Some((records, ctx)) = self.records(&registry, agent, config_dir) {
                    if let Ok(history) = records.history(&ctx, project, cwd, id) {
                        // An empty id marks a receipt before the readable
                        // history. No message can claim that id on retry.
                        state.message = state
                            .carrier(&history)
                            .or_else(|| history.cut.then(String::new));
                    }
                }
            }
        }
        let project = cwd.unwrap_or(project);
        // A fork starts a new conversation, under the id `run` names where
        // it names one.
        let resume = run.session.is_some() && run.fork.is_none();
        // The workbench chooses a fresh session's id for an agent that takes
        // one; one that makes its own says it in `ready`.
        let session = run
            .session
            .clone()
            .or_else(|| adapter.takes_id().then(new_session_id));
        let model = model.filter(|model| !model.trim().is_empty());
        let runs_as = self.runs_as(
            adapter,
            project,
            config_dir,
            run.harness_agent.as_deref(),
            &environment.vars,
        )?;
        let mut start = adapter.start(&adapter::StartCtx {
            home: self.home.as_deref(),
            project,
            config_dir,
            vars: &environment.vars,
            model,
            cache_ttl: run.cache_ttl.as_deref(),
            compact_at: run.compact_at,
            profile: run.profile.as_deref(),
            afresh: resume && afresh,
            wrap_up_at: run.wrap_up_at,
            agent: runs_as.as_deref(),
        })?;
        let expanded =
            config_dir.and_then(|dir| self.home.as_deref().map(|home| account::expand(home, dir)));
        // Check before creating a run, including resumes under a member's
        // existing token and runs paused while agents are switched off.
        if let Some(check) = protocol.run_hook() {
            let in_a_run = || {
                let token = token.map(str::trim).filter(|token| !token.is_empty());
                self.home
                    .as_deref()
                    .zip(token)
                    .is_some_and(|(home, token)| {
                        crate::run::lead_of(home, token).map_or(true, |lead| lead.is_some())
                    })
            };
            if run.team.is_some() || run.joining.is_some() || in_a_run() {
                let home = self.home.as_deref().ok_or("no home directory")?;
                (check.supported)(&start, Some((project, &environment.vars)))?;
                (check.installed)(home, expanded.as_deref().unwrap_or(home))?;
            }
        }
        let daemon = self
            .home
            .as_deref()
            .map(hook::daemon_path)
            .filter(|path| path.is_file());
        // An agent that reaches the tool server only through its own
        // configuration has it only where that names this home's.
        let configured = protocol.tools_configured();
        let tool_server = daemon.clone().filter(|_| {
            configured.is_none()
                || self.home.as_deref().is_some_and(|home| {
                    matches!(
                        hook::tool_server(
                            &registry,
                            home,
                            project,
                            agent,
                            config_dir,
                            &environment.vars
                        ),
                        hook::ToolServer::Configured
                    )
                })
        });
        // A session that follows a workflow hands its work out with the
        // workbench's start tool, which only the tool server gives it,
        // so it is not started, nor its folder asked about, without one.
        if instructions.is_some() && tool_server.is_none() {
            return Err(match (&daemon, configured) {
                (Some(_), Some(missing)) => missing,
                _ => NO_TOOLS,
            }
            .into());
        }
        // The chats folder is checked at every start, whatever the agent
        // already holds of it, and given its trust for this session alone.
        // Any other folder is the agent's to trust, but one inside the
        // chats folder, which does not take the chats folder's trust.
        let vouched = self.chats_start(agent, expanded.as_deref(), &environment.vars, project)?;
        if vouched {
            // An integrated harness that takes no trust for one session
            // does not ask about the folder, so nothing is recorded for it.
            let _ = adapter.trust_start(&mut start, project);
        } else {
            self.require_trust(
                protocol,
                &adapter.describe().product,
                expanded.as_deref(),
                &environment.vars,
                project,
            )?;
        }
        if let Some(dir) = &expanded {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        let mode = start_mode(
            protocol,
            adapter.describe(),
            mode,
            run.hold.most.as_deref(),
            resume.then_some(session.as_deref()).flatten(),
            self.home.as_deref(),
            expanded.as_deref(),
            &environment.vars,
            project,
        )
        .or_else(|| run.hold.kept.clone());
        let joining = self.engage(&run, project, session.as_deref())?;
        self.review_register(&run)?;
        self.review_start_check(&run)?;
        let compaction = start.compaction(run.compact_at);
        if let Some(session) = session.as_deref().filter(|_| resume && at.is_none()) {
            self.settle_kept_asks(&run, session);
        }
        let launch = crate::integrated::Launch {
            policy: run.policy,
            registry: &registry,
            project,
            env: &environment.vars,
            session: session.as_deref(),
            token: token.filter(|token| !token.trim().is_empty()),
            resume,
            model,
            mode: mode.as_deref(),
            effort: effort.filter(|effort| !effort.trim().is_empty()),
            config_dir: expanded.as_deref(),
            tool_server: tool_server.as_deref(),
            orchestrator,
            instructions,
            start_only: instructions.is_some() && start_only,
            resume_at: match &run.fork {
                Some(fork) => fork.at.as_deref(),
                None => at.as_deref().filter(|_| resume),
            },
            fork: run.fork.as_ref().map(|fork| fork.from.as_str()),
            reads_only: run.reads_only,
            home: self.home.as_deref(),
            start: &start,
            agent: &run.agent_settings,
        };
        let (starting, ending) = (self.plugins.clone(), self.plugins.clone());
        let (folder, starter) = (project.to_string_lossy().to_string(), run.starter.clone());
        let (by, name) = (run.plugin_start.clone(), run.name.clone());
        let continues = run.continues.clone();
        let made = cwd
            .filter(|_| run.made_worktree)
            .and_then(|cwd| git::made_branch(Path::new(&opened), cwd));
        let named = token
            .filter(|token| !token.trim().is_empty())
            .map(str::to_string);
        // What the session's agent reports of the account's limits counts
        // for the account, as a read of them here would.
        let sink = match self.limits_dir(agent, config_dir, &environment.vars) {
            Some(dir) => self.limits.tap(Arc::clone(&self.sink), agent, dir),
            None => Arc::clone(&self.sink),
        };
        let sink = self.goals_tap(sink, agent, session.clone());
        let sink = self.review_tap(sink, &run);
        let sink: Arc<dyn Sink> = match (
            run.starter.as_ref(),
            run.policy.and_then(|choice| choice.parent_standing),
        ) {
            (Some(starter), Some(limit)) => Arc::new(crate::conversation_policy::ChildSink {
                sink,
                store: Arc::clone(self.session_store()?),
                agent: agent.to_string(),
                starter: starter.clone(),
                limit,
            }),
            _ => sink,
        };
        let sink: Arc<dyn Sink> = if run.policy.is_some() {
            Arc::new(crate::conversation_policy::DecisionSink {
                sink,
                store: Arc::clone(self.session_store()?),
                agent: agent.into(),
                session: std::sync::Mutex::new(session.clone()),
            })
        } else {
            sink
        };
        // A run started again goes on with the fork's own conversation.
        let kept = Run {
            session: session.clone(),
            compaction: Some(compaction),
            fork: None,
            ..run.clone()
        };
        let (runs, gone) = (Arc::clone(&self.runs), Arc::clone(&self.runs));
        let questions = Arc::clone(&self.questions);
        let notifications = self.integrated.notifications.clone();
        let harness = agent.to_owned();
        let (binding, unbinding) = (self.secrets.clone(), self.secrets.clone());
        let review_account = run.policy.and_then(|_| {
            let settings = self.settings.as_ref()?.load().settings;
            crate::reviewer::automatic::session_account(
                &settings.accounts,
                agent,
                run.account.as_ref(),
                config_dir,
            )
        });
        let origin = self
            .session_store
            .clone()
            .filter(|_| {
                !restarting
                    && !resume
                    && run.fork.is_none()
                    && briefing.as_ref().is_some_and(|state| !state.alone)
            })
            .map(|store| (store, opened.clone()));
        if let Some(session) = session.as_deref() {
            self.phone_starts.offers.starting(agent, session);
        }
        crate::integrated::start_for_account(
            sink,
            Arc::clone(&self.integrated),
            protocol,
            &launch,
            review_account,
            adapter.describe().caps.commands,
            briefing,
            origin,
            self.session_store
                .clone()
                .map(|store| crate::row_limits::RunModes::new(store, adapter.describe(), &launch)),
            Box::new(move |started| {
                if let (Some(host), Some(token)) = (&notifications, &named) {
                    host.start(
                        &started.id,
                        token,
                        &folder,
                        name.as_deref(),
                        starter.as_deref(),
                        started.session_id.as_deref(),
                        false,
                        &harness,
                    );
                }
                runs.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(started.id.clone(), kept);
                if let (Some(secrets), Some(token)) = (&binding, &named) {
                    secrets.bind(&started.id, token);
                }
                // The harness's id, once it gives one, names the member
                // its holds and verdicts are looked up by. The member is
                // recorded already, so a failure here leaves it without.
                if let (Some(joined), Some(session)) = (&joining, &started.session_id) {
                    let _ = crate::run::join_from(
                        &joined.home,
                        &joined.joining,
                        &joined.token,
                        &joined.folder,
                        Some(session),
                        joined.reads_only,
                    );
                }
                if let Some(plugins) = starting {
                    plugins.session_started(
                        &started.id,
                        Started {
                            session: started.session_id.as_deref(),
                            token: named.as_deref(),
                            project: &opened,
                            cwd: &folder,
                            starter: starter.as_deref(),
                            worktree: made.is_some(),
                            branch: made.as_deref(),
                            by: by.as_deref(),
                            continues: continues.as_deref(),
                            name: name.as_deref(),
                        },
                    );
                }
            }),
            Box::new(move |id| {
                gone.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .remove(id);
                questions.lock().unwrap().retain(|q| q.run != id);
                if let Some(secrets) = &unbinding {
                    secrets.ended(id);
                }
                if let Some(plugins) = ending {
                    plugins.session_ended(id);
                }
            }),
        )
        .inspect(|started| {
            self.retire_phone_project(&run.project);
            if let (Some(home), Some(token)) = (self.home(), token) {
                self.deliver_queue(home, token, &started.id);
            }
        })
        .map(|started| crate::integrated::Started {
            compaction: Some(compaction),
            ..started
        })
    }

    /// Tells a lead given no instructions the members and gates of its
    /// team, applies `lead.agent` (its description and reading-only rule),
    /// and on a fresh start with a team applies the first usable model for
    /// its harness from `lead.models` (or the lead agent's own model when
    /// `lead.models` is empty) unless the start already names a model, and
    /// the lead agent's effort unless the start names one; a model or an
    /// effort that is only the user's last choice is replaced where the
    /// team gives one, and kept where it gives none. The team's lead
    /// model is only the starting model and is never pinned on a resume or
    /// later start. Has the lead delegate when the team names a builder,
    /// and read only then or when its agent only reads. A lead started
    /// with a team is told the team as it is in use; one started again
    /// with none, while its run goes on, is told the team its run began
    /// with, its agents those the team has now, on every start, a resume or
    /// a fresh conversation alike.
    fn tell_lead(&self, run: &mut Run) -> Result<(), String> {
        let registry = self.registry.snapshot();
        if run.instructions.is_some() || run.joining.is_some() {
            return Ok(());
        }
        let fresh = run.team.is_some() && run.session.is_none();
        let (team, own_agents) = match &run.team {
            Some(name) => self.team_and_agents(name)?,
            None => match self.led_team(run) {
                Some(team) => {
                    let own = self
                        .settings()
                        .ok()
                        .map(|store| store.load().settings.agents)
                        .unwrap_or_default();
                    (team, own)
                }
                None => return Ok(()),
            },
        };
        let lead_agent = team
            .lead
            .as_ref()
            .and_then(|lead| lead.agent.as_deref())
            .and_then(|title| self.lead_agent(title, &own_agents, run));
        let lead_reads_only = lead_agent.as_ref().is_some_and(|agent| agent.reads_only);
        let mut instructions =
            crate::team::lead_instructions_for(&registry, &team, lead_reads_only);
        if let Some(agent) = &lead_agent {
            let description = agent.description.trim();
            if !description.is_empty() {
                instructions.push_str(&format!(
                    "\n\nYou work as the agent {}, as described below. The rules above come first. Where this description tells you to do work the team gives to another agent, hand it to that agent.\n{description}",
                    crate::team::quoted(&agent.title)
                ));
            }
        }
        run.instructions = Some(instructions);
        let delegates = team.lead_only_reads();
        run.start_only = delegates;
        run.reads_only = run.reads_only || delegates || lead_reads_only;
        if fresh {
            let has_model = !run.last_chosen.model
                && run.model.as_deref().is_some_and(|m| !m.trim().is_empty());
            if !has_model {
                let lead_models = team
                    .lead
                    .as_ref()
                    .map(|lead| lead.models.as_slice())
                    .unwrap_or(&[]);
                if !lead_models.is_empty() {
                    if let Some(model) = lead_models.iter().find(|m| m.harness == run.agent) {
                        run.model = (!registry
                            .adapter_for(&run.agent)
                            .is_some_and(|harness| harness.caps().default_model_only)
                            || model.model != crate::workflow::HARNESS_DEFAULT)
                            .then(|| model.model.clone());
                    }
                } else if let Some(agent_model) = lead_agent.as_ref().and_then(|a| a.model.as_ref())
                {
                    if agent_model.harness == run.agent {
                        run.model = (!registry
                            .adapter_for(&run.agent)
                            .is_some_and(|harness| harness.caps().default_model_only)
                            || agent_model.model != crate::workflow::HARNESS_DEFAULT)
                            .then(|| agent_model.model.clone());
                    }
                }
            }
            let has_effort = !run.last_chosen.effort
                && run.effort.as_deref().is_some_and(|e| !e.trim().is_empty());
            if !has_effort {
                if let Some(agent) = &lead_agent {
                    let fits = agent
                        .model
                        .as_ref()
                        .is_none_or(|model| model.harness == run.agent);
                    if fits {
                        if let Some(effort) = &agent.effort {
                            run.effort = Some(effort.clone());
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Engages the run of a lead started again with its team before it is
    /// told the team: the run its token has kept goes on under the team it
    /// began with, which the lead is told, and no run is begun. An ended
    /// run of another team than the one named stays ended. Answers why
    /// it leads none where it does: no run kept, the team no longer in use,
    /// or agents switched off. Settings that cannot be read refuse it.
    fn lead_again(&self, run: &mut Run) -> Result<Option<crate::integrated::LedNone>, String> {
        let registry = self.registry.snapshot();
        use crate::integrated::LedNone;
        if !run.again {
            return Ok(None);
        }
        let Some(name) = run.team.take() else {
            return Ok(None);
        };
        let stored = self.settings()?.load();
        if stored.unreadable {
            return Err(format!(
                "The settings cannot be read, so the team {name} is not known."
            ));
        }
        if !self.switched_on(|settings| settings.agents_on) {
            return Ok(Some(LedNone::Off));
        }
        let home = self.home.as_deref().ok_or("no home directory")?;
        let lead = run
            .token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .ok_or("A lead started with a team needs its token.")?;
        match crate::run::rejoin(home, lead, &name)? {
            crate::run::Rejoined::Kept => Ok(None),
            crate::run::Rejoined::Reopened => {
                self.run_changed(lead);
                Ok(None)
            }
            crate::run::Rejoined::NotKept
                if stored.settings.team_named(&registry, &name).is_none() =>
            {
                Ok(Some(LedNone::Gone))
            }
            crate::run::Rejoined::NotKept => Ok(Some(LedNone::NotKept)),
        }
    }

    /// Resolves a team's `lead.agent` title to its agent: the user's own,
    /// a changed shipped agent, a shipped agent, then one installed for a
    /// harness in the run's folder.
    fn lead_agent(
        &self,
        title: &str,
        own_agents: &[crate::agents::Agent],
        run: &Run,
    ) -> Option<crate::agents::Agent> {
        let registry = self.registry.snapshot();
        if let Some(agent) = crate::agents::find(&registry, own_agents, title) {
            return Some(agent);
        }
        let project = run.cwd.as_deref().unwrap_or(&run.project);
        let mut dirs = account::Dirs::default();
        if let Some(dir) = run.config_dir.as_deref().filter(|d| !d.trim().is_empty()) {
            dirs = account::Dirs::one(run.agent.as_str(), dir);
        }
        let wanted = title.trim();
        let home = self.home.as_deref()?;
        let vars = &env::environment().vars;
        let found = registry.adapters().find_map(|adapter| {
            let agents = adapter.agents()?;
            let dir = account::harness_dir(adapter.describe(), home, dirs.of(adapter.id()), vars);
            let agent = agents
                .installed(home, project, &dir)
                .into_iter()
                .find(|agent| agent.name.trim().eq_ignore_ascii_case(wanted))?;
            let description = if !agent.text.trim().is_empty() {
                agent.text
            } else {
                agent.description
            };
            Some(crate::agents::Agent {
                shipped: None,
                title: agent.name,
                description,
                model: agent.model.map(|model| crate::agents::AgentModel {
                    harness: adapter.id().into(),
                    model,
                    later: serde_json::Map::new(),
                }),
                effort: agent.effort,
                reads_only: agent.reads_only,
                later: serde_json::Map::new(),
            })
        });
        found
    }

    /// The team of the run a start's token leads, while that run goes on
    /// and agents are switched on.
    fn led_team(&self, run: &Run) -> Option<crate::team::Team> {
        let registry = self.registry.snapshot();
        if !self.switched_on(|settings| settings.agents_on) {
            return None;
        }
        let home = self.home.as_deref()?;
        let token = run
            .token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())?;
        let _ = crate::run::refresh(&registry, home, token);
        let runs = crate::run::Runs::existing(home).ok()??;
        Some(runs.run(token).ok()??.team)
    }

    /// The name of the team whose run holds the lead with this token to
    /// reading only, or None where no run does: the team names a builder,
    /// or the agent its lead works as only reads, while the run has not
    /// ended and agents are switched on.
    fn lead_held(&self, token: &str) -> Option<String> {
        let registry = self.registry.snapshot();
        if !self.switched_on(|settings| settings.agents_on) {
            return None;
        }
        let token = Some(token.trim()).filter(|token| !token.is_empty())?;
        let runs = crate::run::Runs::existing(self.home.as_deref()?).ok()??;
        let team = runs.run(token).ok()??.team;
        if team.lead_only_reads() {
            return Some(team.name);
        }
        let title = team.lead.as_ref()?.agent.as_deref()?;
        let own = self.settings().ok()?.load().settings.agents;
        let agent = match crate::agents::find(&registry, &own, title) {
            Some(agent) => agent,
            // An installed agent is looked for where the lead runs.
            None => {
                let run = self
                    .runs
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .values()
                    .find(|run| run.token.as_deref().map(str::trim) == Some(token))
                    .cloned()?;
                self.lead_agent(title, &own, &run)?
            }
        };
        agent.reads_only.then_some(team.name)
    }

    /// One of the teams in use, by name, beside the user's own agents.
    fn team_and_agents(
        &self,
        name: &str,
    ) -> Result<(crate::team::Team, Vec<crate::agents::Agent>), String> {
        let registry = self.registry.snapshot();
        let stored = self.settings()?.load();
        if stored.unreadable {
            return Err(format!(
                "The settings cannot be read, so the team {name} is not known."
            ));
        }
        let team = stored
            .settings
            .team_named(&registry, name)
            .ok_or_else(|| format!("There is no team named {name}."))?;
        Ok((team, stored.settings.agents))
    }

    /// One of the teams in use, by name.
    fn team_named(&self, name: &str) -> Result<crate::team::Team, String> {
        self.team_and_agents(name).map(|(team, _)| team)
    }

    /// Begins the team's run of a lead started with one, and records a
    /// session started for one in a run as its member, in `folder`, before
    /// the session's first turn. Answers with what the member is recorded
    /// by, for its harness's id once that is known. A lead is refused
    /// while agents are switched off; a member is still recorded, so the
    /// run holds it once they are on again.
    fn engage(
        &self,
        run: &Run,
        folder: &Path,
        session: Option<&str>,
    ) -> Result<Option<Joined>, String> {
        let registry = self.registry.snapshot();
        if run.team.is_none() && run.joining.is_none() {
            return Ok(None);
        }
        if run.team.is_some() && run.joining.is_some() {
            return Err(TEAM_AND_JOINING.into());
        }
        if run.team.is_some() && !self.switched_on(|settings| settings.agents_on) {
            return Err(AGENTS_OFF.into());
        }
        let home = self.home.as_deref().ok_or("no home directory")?;
        let token = run
            .token
            .as_deref()
            .map(str::trim)
            .filter(|token| !token.is_empty());
        if let Some(name) = &run.team {
            let lead = token.ok_or("A lead started with a team needs its token.")?;
            let team = self.team_named(name)?;
            let projects = self.open_projects();
            crate::run::begin_with_projects(
                &registry,
                home,
                lead,
                &team,
                folder,
                run.from_here,
                &projects,
            )?;
            self.run_changed(lead);
        }
        let Some(joining) = &run.joining else {
            return Ok(None);
        };
        let token = token.unwrap_or_default();
        let _ = crate::run::refresh(&registry, home, joining.by.trim());
        let joined = crate::run::join_from(home, joining, token, folder, session, run.reads_only)?;
        if joined.is_some() {
            if let Ok(Some(lead)) = crate::run::lead_of(home, token) {
                self.run_changed(&lead);
            }
        }
        Ok(joined.map(|_| Joined {
            home: home.to_path_buf(),
            joining: joining.clone(),
            token: token.to_string(),
            folder: folder.to_path_buf(),
            reads_only: run.reads_only,
        }))
    }

    /// Whether a start of the agent in `folder`, under the account whose
    /// configuration directory is given, is one in the chats folder the
    /// workbench gives its trust to for that session: where the folder is
    /// the chats folder and holds nothing [`crate::chats::foreign`], or
    /// holds no more than a start the user let go from its trust card,
    /// which this start uses up. An error naming the files where it holds
    /// more, and false for any other folder, which is left to the agent's
    /// own trust. The folder is made where it is not there.
    fn chats_start(
        &self,
        agent: &str,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<bool, String> {
        let registry = self.registry.snapshot();
        let Some(home) = self.home.as_deref() else {
            return Ok(false);
        };
        if !crate::chats::named(home, folder) || crate::chats::make(folder).is_err() {
            return Ok(false);
        }
        let Some(foreign) = crate::chats::own(&registry, home, folder, env) else {
            return Ok(false);
        };
        if foreign.is_empty() || self.take_pass(agent, config_dir, folder, &foreign) {
            return Ok(true);
        }
        Err(format!(
            "{}: {} holds files Chord did not write, which every chat reads: {}",
            crate::integrated::UNTRUSTED,
            folder.display(),
            foreign.join(", ")
        ))
    }

    /// Uses up the start the user let go of the agent in the folder under
    /// the account given, where there is one still waiting and the folder
    /// holds no file it did not name.
    fn take_pass(
        &self,
        agent: &str,
        config_dir: Option<&Path>,
        folder: &Path,
        foreign: &[String],
    ) -> bool {
        let mut passes = self
            .passes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = std::time::Instant::now();
        passes.retain(|pass| pass.until > now);
        let Some(at) = passes.iter().position(|pass| {
            pass.agent == agent
                && pass.config_dir.as_deref() == config_dir
                && pass.folder == folder
                && foreign.iter().all(|file| pass.foreign.contains(file))
        }) else {
            return false;
        };
        passes.remove(at);
        true
    }

    /// Gives a chat in a terminal the chats folder's trust: for the session
    /// alone where the agent takes it so, as Codex and Antigravity CLI do;
    /// else recorded where the agent's own question would, as for Claude
    /// Code, whose record is read again at each start.
    fn vouch_in_terminal(
        &self,
        harness: &dyn adapter::Harness,
        start: &mut adapter::Start,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<(), String> {
        if !harness.trust_start(start, folder) {
            let (Some(home), Some(protocol)) = (self.home.as_deref(), harness.integrated()) else {
                return Ok(());
            };
            if !protocol.trusted(home, config_dir, env, folder) {
                protocol.trust(home, config_dir, env, folder)?;
            }
        }
        Ok(())
    }

    fn require_trust(
        &self,
        protocol: &dyn crate::integrated::Protocol,
        product: &str,
        config_dir: Option<&Path>,
        vars: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<(), String> {
        let trusted = self
            .home
            .as_deref()
            .is_some_and(|home| Self::folder_trusted(home, protocol, config_dir, vars, folder));
        if trusted {
            Ok(())
        } else {
            Err(format!(
                "{}: {} has not been trusted in {} yet",
                crate::integrated::UNTRUSTED,
                folder.display(),
                product
            ))
        }
    }

    /// A folder inside the chats folder cannot inherit the chats folder's
    /// own record, which Chord may have written without asking.
    fn folder_trusted(
        home: &Path,
        protocol: &dyn crate::integrated::Protocol,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> bool {
        if crate::chats::beneath(home, folder) {
            protocol.trusted_apart_from(home, config_dir, env, folder, &crate::chats::path(home))
        } else {
            protocol.trusted(home, config_dir, env, folder)
        }
    }

    /// Reads the harness's current answer without consuming a chats pass.
    /// The resolved path and foreign files are those on the project machine.
    pub fn integrated_trust_status(
        &self,
        agent: &str,
        folder: &Path,
        config_dir: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let registry = self.registry.snapshot();
        let home = self.home.clone().ok_or("no home directory")?;
        let agent = agent.to_owned();
        let config_dir = config_dir.map(str::to_owned);
        crate::trust::Lookup::new().read(folder, move |path| {
            Self::trust_status(&registry, &home, &agent, path, config_dir.as_deref())
        })?
    }

    fn trust_status(
        registry: &adapter::Registry,
        home: &Path,
        agent: &str,
        folder: &Path,
        config_dir: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let adapter = registry
            .adapter_for(agent)
            .ok_or_else(|| format!("no adapter for {agent}"))?;
        let protocol = adapter
            .integrated()
            .ok_or_else(|| format!("{agent} has no trust check"))?;
        let expanded = adapter
            .describe()
            .account_dir(config_dir)
            .map(|dir| account::expand(home, dir));
        let vars = &env::environment().vars;
        let foreign = crate::chats::own(registry, home, folder, vars);
        let trusted = match &foreign {
            Some(files) => files.is_empty(),
            None => Self::folder_trusted(home, protocol, expanded.as_deref(), vars, folder),
        };
        let resolved = dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        let target = if foreign.is_some() {
            resolved.clone()
        } else {
            protocol.trust_target(home, expanded.as_deref(), vars, folder)
        };
        // A different spelling of the same folder is not a wider grant.
        let worktree = if target == folder
            || target == resolved
            || crate::trust::resolved(&target) == resolved
        {
            None
        } else {
            Some(serde_json::json!({
                "inside": !folder.join(".git").is_file(),
                "scope": protocol.worktree_trust_scope(),
            }))
        };
        Ok(serde_json::json!({
            "trusted": trusted,
            "resolved": resolved,
            "worktree": worktree,
            "target": target,
            "foreign": foreign,
        }))
    }

    /// Confirms trust under the session's account. A window that showed
    /// a target sends it back for the protocol to check before recording.
    pub fn integrated_trust(
        &self,
        agent: &str,
        folder: &Path,
        config_dir: Option<&str>,
        expected: Option<&Path>,
    ) -> Result<(), String> {
        let registry = self.registry.snapshot();
        let adapter = registry
            .adapter_for(agent)
            .ok_or_else(|| format!("no adapter for {agent}"))?;
        let protocol = adapter
            .integrated()
            .ok_or_else(|| format!("{agent} cannot run as an integrated session"))?;
        let home = self.home.as_deref().ok_or("no home directory")?;
        let expanded = adapter
            .describe()
            .account_dir(config_dir)
            .map(|dir| account::expand(home, dir));
        let vars = &env::environment().vars;
        // The chats folder's trust is never recorded from the card: the
        // next start there is let go, while the folder holds no more than
        // the user was shown.
        if crate::chats::named(home, folder) {
            if let Some(foreign) = crate::chats::own(&registry, home, folder, vars) {
                let mut passes = self
                    .passes
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                passes.push(Pass {
                    agent: agent.to_string(),
                    config_dir: expanded,
                    folder: folder.to_path_buf(),
                    foreign,
                    until: std::time::Instant::now() + PASS_LASTS,
                });
                return Ok(());
            }
        }
        let user_home = home.to_owned();
        if crate::trust::Lookup::new()
            .read(folder, move |path| crate::trust::chats(&user_home, path))?
        {
            return Err("The chats folder cannot be trusted permanently.".into());
        }
        match expected {
            Some(path) => protocol.trust_confirmed(home, expanded.as_deref(), vars, folder, path),
            // Older windows only showed the working folder.
            None => protocol.trust(home, expanded.as_deref(), vars, folder),
        }
    }

    /// Signs the account whose configuration directory is given, the
    /// harness's own with none, in to the agent with the agent's own
    /// sign-in command, under the id the window chose for it. Answers once
    /// the command has ended and the agent has said whether the account is
    /// signed in, or the sign-in was cancelled or timed out.
    pub fn sign_in(
        &self,
        id: &str,
        agent: &str,
        config_dir: Option<&str>,
    ) -> Result<crate::sign_in::Outcome, String> {
        let registry = self.registry.snapshot();
        let adapter = registry
            .adapter_for(agent)
            .ok_or_else(|| format!("no adapter for {agent}"))?;
        let home = self.home.as_deref().ok_or("no home directory")?;
        let dir = config_dir
            .filter(|dir| !dir.trim().is_empty())
            .map(|dir| account::expand(home, dir));
        let outcome = self.sign_ins.run(
            id,
            adapter.describe(),
            dir.as_deref(),
            home,
            &env::environment().vars,
        )?;
        if outcome == crate::sign_in::Outcome::SignedIn {
            if let Some(host) = &self.reviews {
                host.signed_in(agent);
            }
        }
        Ok(outcome)
    }

    /// Cancels the sign-in request waiting under the id. False when none
    /// is, or its command has ended and the request hears how it went.
    pub fn sign_in_cancel(&self, id: &str) -> bool {
        self.sign_ins.cancel(id)
    }

    /// Whether a sign-in's command runs.
    pub fn sign_in_running(&self) -> bool {
        self.sign_ins.running()
    }

    /// Cancels every sign-in and waits a moment for their commands to be
    /// gone: for the end of the app or the daemon.
    pub fn sign_in_cancel_all(&self) {
        self.sign_ins.cancel_all();
    }

    /// Sends the user's message, with any images, under the id the window
    /// chose for it, which the turn that answers it names. With questions
    /// in `answering`, the message is the user's reply to those of them
    /// still open, in place of an answer.
    #[allow(clippy::too_many_arguments)]
    pub fn integrated_send_as(
        &self,
        id: &str,
        message: &str,
        text: &str,
        images: &[crate::integrated::Image],
        answering: &[String],
        sender: Option<crate::integrated::MessageSender>,
    ) -> Result<(), String> {
        self.integrated_send_written(id, message, text, images, answering, sender, None, None)
    }

    /// Sends a message as [`Core::integrated_send_as`] does, with when a
    /// device wrote it and what the session went through between then and
    /// this run.
    #[allow(clippy::too_many_arguments)]
    fn integrated_send_written(
        &self,
        id: &str,
        message: &str,
        text: &str,
        images: &[crate::integrated::Image],
        answering: &[String],
        sender: Option<crate::integrated::MessageSender>,
        written: Option<(u64, crate::late::Before)>,
        request: Option<&str>,
    ) -> Result<(), String> {
        let request = request.filter(|_| sender.is_none());
        let author = crate::integrated::Author::of(sender.as_ref());
        let sender = sender.and_then(crate::integrated::MessageSender::trusted);
        if crate::integrated::given(&self.integrated, id, message) {
            return Err("that message was sent already".into());
        }
        self.goes_on_here(id)?;
        let sender = self
            .plugins
            .as_ref()
            .filter(|_| {
                images.is_empty() && answering.is_empty() && written.is_none() && request.is_none()
            })
            .and_then(|plugins| plugins.delivery_author(id, message, text))
            .or(sender);
        let reservation = self.authors.reserve(message, sender.as_ref())?;
        if let Err(error) = crate::integrated::send_attributed(
            &self.integrated,
            id,
            message,
            text,
            images,
            answering,
            author,
            sender,
            request,
            written,
        ) {
            if !crate::integrated::given(&self.integrated, id, message) {
                self.authors.forget(message, reservation);
            }
            return Err(error);
        }
        self.fork_said(id);
        Ok(())
    }

    /// Sends the user's message without an explicit author.
    pub fn integrated_send(
        &self,
        id: &str,
        message: &str,
        text: &str,
        images: &[crate::integrated::Image],
        answering: &[String],
    ) -> Result<(), String> {
        self.goes_on_here(id)?;
        if answering.is_empty() {
            crate::integrated::send(&self.integrated, id, message, text, images)?;
        } else {
            crate::integrated::reply_in_chat(
                &self.integrated,
                id,
                answering,
                message,
                text,
                images,
            )?;
        }
        self.fork_said(id);
        Ok(())
    }

    /// Stops the turn that is running. Queued messages stay queued.
    pub fn integrated_interrupt(&self, id: &str) -> Result<(), String> {
        crate::integrated::control(&self.integrated, id, &crate::integrated::Control::Interrupt)
            .map(|_| ())
    }

    /// Sends the messages that wait for a turn now, in the order sent, or
    /// fails saying why they cannot go now. The answer's `sendNow` says how
    /// they went: `stopped`, `delivering` or `nothingWaiting`.
    pub fn integrated_send_now(&self, id: &str) -> Result<serde_json::Value, String> {
        self.drop_removed_open(id);
        crate::integrated::control(&self.integrated, id, &crate::integrated::Control::SendNow)
    }

    /// Runs a command the user typed in the session, `text`, under the id
    /// the window chose for it. It waits for what runs before it; its
    /// output and its end come as events.
    pub fn integrated_run(
        &self,
        id: &str,
        command: &str,
        text: &str,
        offered: bool,
    ) -> Result<(), String> {
        self.goes_on_here(id)?;
        crate::integrated::run(&self.integrated, id, command, text, offered)?;
        self.fork_said(id);
        Ok(())
    }

    /// Stops the user's command that runs.
    pub fn integrated_stop_command(&self, id: &str, command: &str) -> Result<(), String> {
        crate::integrated::stop_command(&self.integrated, id, command)
    }

    /// Takes back a message, or a command, the agent has not taken yet.
    pub fn integrated_withdraw(&self, id: &str, message: &str) -> Result<(), String> {
        if self.take_back_left(message) {
            return Ok(());
        }
        crate::integrated::control(
            &self.integrated,
            id,
            &crate::integrated::Control::Withdraw(message.to_string()),
        )
        .map(|_| ())
    }

    /// Compacts the conversation, in the agent's own way, with what the
    /// summary should keep where the agent takes that. Comes back once
    /// asked; the compaction's events follow.
    pub fn integrated_compact(&self, id: &str, instructions: Option<&str>) -> Result<(), String> {
        self.goes_on_here(id)?;
        let instructions = instructions
            .map(str::trim)
            .filter(|words| !words.is_empty())
            .map(str::to_string);
        crate::integrated::control(
            &self.integrated,
            id,
            &crate::integrated::Control::Compact { instructions },
        )
        .map(|_| ())
    }

    /// Has the agent review code on the target given, in a turn of its
    /// own. Comes back once asked; the review's events follow.
    pub fn integrated_review(
        &self,
        id: &str,
        target: crate::integrated::ReviewTarget,
    ) -> Result<(), String> {
        self.goes_on_here(id)?;
        crate::integrated::control(
            &self.integrated,
            id,
            &crate::integrated::Control::Review { target },
        )?;
        self.fork_said(id);
        Ok(())
    }

    /// Starts signing in to an MCP server the session's agent uses, for an
    /// agent that signs in to its servers itself: the page the user signs
    /// in on, for the window to open in the browser. How it ends comes as
    /// the session's events.
    pub fn integrated_sign_in(&self, id: &str, server: &str) -> Result<String, String> {
        let reply = crate::integrated::control(
            &self.integrated,
            id,
            &crate::integrated::Control::SignIn {
                server: server.to_string(),
            },
        )?;
        reply["url"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "the agent gave no page to sign in on".to_string())
    }

    pub fn integrated_mcp_app(
        &self,
        id: &str,
        token: String,
        action: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        crate::integrated::control(
            &self.integrated,
            id,
            &crate::integrated::Control::McpApp { token, action },
        )
    }
    /// Answers a permission request the session asked. With `mark`, only
    /// the request put with it takes the answer.
    pub fn integrated_answer(
        &self,
        id: &str,
        request: &str,
        choice: crate::integrated::Choice,
        message: Option<&str>,
        mark: Option<&str>,
    ) -> Result<(), String> {
        if let Some(mark) = mark {
            return self.integrated_answer_put(
                id,
                &answers::Sent {
                    request,
                    given: crate::integrated::Given::Choice(choice, message),
                    mark,
                    signed: None,
                },
            );
        }
        Ok(crate::integrated::give(
            &self.integrated,
            id,
            request,
            crate::integrated::Given::Choice(choice, message),
            None,
            || {
                self.goes_on_here(id)
                    .map_err(crate::integrated::Unused::Busy)
            },
        )?)
    }

    /// Answers a question the session asked; None declines. `mark` as in
    /// [`Core::integrated_answer`].
    pub fn integrated_reply(
        &self,
        id: &str,
        request: &str,
        answers: Option<&[Vec<String>]>,
        mark: Option<&str>,
    ) -> Result<(), String> {
        if let Some(mark) = mark {
            return self.integrated_answer_put(
                id,
                &answers::Sent {
                    request,
                    given: crate::integrated::Given::Answers(answers),
                    mark,
                    signed: None,
                },
            );
        }
        Ok(crate::integrated::give(
            &self.integrated,
            id,
            request,
            crate::integrated::Given::Answers(answers),
            None,
            || {
                self.goes_on_here(id)
                    .map_err(crate::integrated::Unused::Busy)
            },
        )?)
    }

    /// Switches the session's model, mode or effort, whether it reads only,
    /// or the agent's own settings, each that is given. Answers with what
    /// the session now runs on. Reading only is not turned off in the lead
    /// of a run that holds it to reading only; nothing is switched then.
    #[allow(clippy::too_many_arguments)]
    pub fn integrated_configure(
        &self,
        id: &str,
        model: Option<&str>,
        mode: Option<&str>,
        effort: Option<&str>,
        reads_only: Option<bool>,
        agent: &crate::integrated::AgentValues,
        policy: Option<crate::conversation_policy::Policy>,
    ) -> Result<crate::integrated::Settings, String> {
        if reads_only == Some(false) {
            let token = self.run(id).ok().and_then(|run| run.token);
            if let Some(team) = token.and_then(|token| self.lead_held(&token)) {
                return Err(format!(
                    "the team {team} keeps its lead reading only until its run ends"
                ));
            }
        }
        if reads_only == Some(false)
            && self.run(id).is_ok_and(|run| {
                run.policy.is_some() && self.starts_reading_only(None, run.token.as_deref())
            })
        {
            return Err("this role requires reading only".into());
        }
        if let Some(policy) = policy {
            if mode.is_some() {
                return Err("a policy cannot set a native mode".into());
            }
            crate::integrated::control(
                &self.integrated,
                id,
                &crate::integrated::Control::SetPolicy(policy),
            )?;
        }
        let current = crate::integrated::configure(
            &self.integrated,
            id,
            model,
            mode,
            effort,
            reads_only,
            agent,
        )?;
        if reads_only.is_some() {
            if let Some(run) = self
                .runs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get_mut(id)
            {
                run.hold.precaution = false;
            }
        }
        if let Some(selected) = current
            .policy
            .and_then(|state| state.preference())
            .filter(|effective| Some(*effective) == policy)
        {
            let run = self.run(id)?;
            if run.starter.is_none() {
                self.settings()?.remember_policy(&run.agent, selected)?;
            }
        }
        Ok(current)
    }

    /// What a window that comes to an integrated session late reads to
    /// catch up, after every event that went out before it.
    pub fn integrated_snapshot(&self, id: &str) -> Result<crate::integrated::Snapshot, String> {
        let mut snapshot = crate::integrated::snapshot(&self.integrated, id)?;
        let runs = self
            .runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(run) = runs.get(id) {
            snapshot.compaction = run.compaction;
            snapshot.precaution = run.hold.precaution;
        }
        drop(runs);
        Ok(snapshot)
    }

    /// The models a harness offers the account, read on the project's machine.
    pub fn harness_models(
        &self,
        agent: &str,
        project: &Path,
        config_dir: Option<&str>,
    ) -> Result<crate::models::ModelCatalog, String> {
        let registry = self.registry.snapshot();
        let models = registry
            .adapter_for(agent)
            .and_then(|harness| harness.models())
            .ok_or_else(|| format!("no models are read for {agent}"))?;
        let environment = env::environment();
        models.read(&crate::models::ModelsCtx {
            env: &environment.vars,
            home: self.home.as_deref(),
            config_dir,
            project,
        })
    }

    /// The profiles a harness offers under the account's directory.
    pub fn harness_profiles(
        &self,
        agent: &str,
        config_dir: Option<&str>,
    ) -> Vec<crate::profiles::Profile> {
        let registry = self.registry.snapshot();
        let Some(home) = self.home.as_deref() else {
            return vec![];
        };
        let Some(harness) = registry.adapter_for(agent) else {
            return vec![];
        };
        let Some(profiles) = harness.profiles() else {
            return vec![];
        };
        let vars = &env::environment().vars;
        profiles.list(&account::harness_dir(
            harness.describe(),
            home,
            config_dir,
            vars,
        ))
    }

    /// The accounts of those given, by name, that a session of the harness
    /// can start under on this machine: each whose directory for the
    /// harness is here, and each that gives it none it takes, which runs
    /// on the harness's own. A window keeps the accounts by its own
    /// machine, so a directory it names may not be on this one, where the
    /// harness would find no login and no trust of its own.
    pub fn accounts_here(
        &self,
        agent: &str,
        accounts: &std::collections::BTreeMap<String, account::Dirs>,
    ) -> Vec<String> {
        let registry = self.registry.snapshot();
        let harness = registry.adapter_for(agent);
        accounts
            .iter()
            .filter(|(_, dirs)| {
                let Some(dir) = harness.and_then(|h| h.describe().account_dir(dirs.of(agent)))
                else {
                    return true;
                };
                self.home
                    .as_deref()
                    .is_some_and(|home| account::expand(home, dir).is_dir())
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The agents installed for each harness, harness by harness in the
    /// order they are offered, each as its adapter reads them under the
    /// harness's directory for the account, or its own, and each naming
    /// the harness it was read for.
    pub fn installed_agents(
        &self,
        project: &Path,
        account: &account::Dirs,
    ) -> Vec<crate::agents::InstalledAgent> {
        let registry = self.registry.snapshot();
        let Some(home) = self.home.as_deref() else {
            return Vec::new();
        };
        let vars = &env::environment().vars;
        registry
            .adapters()
            .filter_map(|adapter| {
                let agents = adapter.agents()?;
                let given = account.of(adapter.id());
                let dir = account::harness_dir(adapter.describe(), home, given, vars);
                let mut found = agents.installed(home, project, &dir);
                for agent in &mut found {
                    agent.harness = adapter.id().to_string();
                }
                Some(found)
            })
            .flatten()
            .collect()
    }

    /// Lets go of the requests kept for the conversation `session` that
    /// `run` resumes where its record shows it went on past them, so that
    /// only a request the conversation still ends at comes back.
    fn settle_kept_asks(&self, run: &Run, session: &str) {
        let Some(home) = self.home.as_deref() else {
            return;
        };
        let file = crate::kept_asks::path(home);
        if !crate::kept_asks::holds(&file, session) {
            return;
        }
        let read = self.integrated_history(
            &run.agent,
            &run.project,
            run.cwd.as_deref(),
            session,
            run.config_dir.as_deref(),
        );
        if let Ok(Some(history)) = read {
            let _ = crate::kept_asks::settle(&file, session, &history);
        }
    }

    fn history_decisions(
        &self,
        agent: &str,
        session: &str,
        history: &mut crate::integrated::History,
    ) {
        use crate::integrated::{Event, Said};
        if !history
            .items
            .iter()
            .any(|s| matches!(s.event, Event::ToolStarted { .. }))
        {
            return;
        }
        let Ok(store) = self.session_store() else {
            return;
        };
        let mut rows = store.decisions(agent, session);
        if rows.is_empty() {
            return;
        }
        for said in std::mem::take(&mut history.items) {
            let at = said.at;
            let call = match &said.event {
                Event::ToolStarted { call, .. } => Some(call.clone()),
                _ => None,
            };
            history.items.push(said);
            if let Some(call) = call {
                if let Some(decisions) = rows.remove(&call) {
                    for decision in decisions {
                        history.items.push(Said {
                            at,
                            model: None,
                            event: Event::PermissionDecision {
                                mode_label: decision.mode.label(),
                                call: call.clone(),
                                decision,
                            },
                        })
                    }
                }
            }
        }
    }
    /// Adds the authors kept by this machine to the harness's history.
    fn history_senders(&self, history: &mut crate::integrated::History) {
        for said in &mut history.items {
            if let crate::integrated::Event::Message {
                message, sender, ..
            } = &mut said.event
            {
                *sender = self.authors.get(message).map(Some);
            }
        }
    }

    /// Reads the harness's conversation with its kept authors.
    pub fn integrated_history(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        config_dir: Option<&str>,
    ) -> Result<Option<crate::integrated::History>, String> {
        let registry = self.registry.snapshot();
        let Some((records, ctx)) = self.records(&registry, agent, config_dir) else {
            return Ok(None);
        };
        let mut history = crate::acp::results::with_history(
            &crate::acp::results::file(ctx.home, agent, session),
            records.history(&ctx, project, cwd, session),
        )?;
        self.phone_starts
            .offers
            .remember(&ctx, project, cwd, session, &history);
        self.history_senders(&mut history);
        self.history_written(&mut history);
        if crate::conversation_policy::ENABLED && registry.manifest_hash(agent).is_some() {
            self.history_decisions(agent, session, &mut history);
        }
        Ok(Some(history))
    }

    /// The history [`Core::integrated_history`] reads, with its images
    /// apart: none of their data, and a ref for each that
    /// [`Core::history_images`] reads it by.
    pub fn integrated_history_apart(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        config_dir: Option<&str>,
    ) -> Result<Option<crate::integrated::History>, String> {
        let registry = self.registry.snapshot();
        let Some((records, mut ctx)) = self.records(&registry, agent, config_dir) else {
            return Ok(None);
        };
        ctx.images_apart = true;
        let mut history = crate::acp::results::with_history(
            &crate::acp::results::file(ctx.home, agent, session),
            records.history(&ctx, project, cwd, session),
        )?;
        self.phone_starts
            .offers
            .remember(&ctx, project, cwd, session, &history);
        self.history_senders(&mut history);
        self.history_written(&mut history);
        if crate::conversation_policy::ENABLED && registry.manifest_hash(agent).is_some() {
            self.history_decisions(agent, session, &mut history);
        }
        history.images_apart();
        Ok(Some(history))
    }

    /// The images of a conversation's history that the refs of the same
    /// history read with its images apart name, in their order, each with
    /// its data; None for one its records no longer hold. They are read in
    /// one go, wherever the conversation is held and however much of it a
    /// history holds.
    pub fn history_images(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        config_dir: Option<&str>,
        refs: &[String],
    ) -> Result<Vec<Option<crate::integrated::Image>>, String> {
        let registry = self.registry.snapshot();
        let Some((records, ctx)) = self.records(&registry, agent, config_dir) else {
            return Err(format!("the history of {agent} is not read here"));
        };
        records.images(&ctx, project, cwd, session, refs)
    }

    /// A harness's records and what they are read with under the account
    /// whose configuration directory is given, or the harness's own. None
    /// without a home, for an id no adapter has, and for a harness whose
    /// records are not read here.
    pub(crate) fn records<'a>(
        &'a self,
        registry: &'a adapter::Registry,
        agent: &str,
        config_dir: Option<&str>,
    ) -> Option<(
        &'a dyn crate::records::Records,
        crate::records::RecordsCtx<'a>,
    )> {
        self.records_in(registry, agent, config_dir, || &env::environment().vars)
    }

    /// A harness's records as [`Core::records`] gives them, its account's
    /// directory found in `vars` where none is named.
    fn records_in<'a>(
        &'a self,
        registry: &'a adapter::Registry,
        agent: &str,
        config_dir: Option<&str>,
        vars: impl FnOnce() -> &'a HashMap<String, String>,
    ) -> Option<(
        &'a dyn crate::records::Records,
        crate::records::RecordsCtx<'a>,
    )> {
        let home = self.home.as_deref()?;
        let adapter = registry.adapter_for(agent)?;
        let records = adapter.records()?;
        let vars = vars();
        let ctx = crate::records::RecordsCtx::new(
            registry,
            adapter.describe(),
            home,
            config_dir,
            vars,
            &self.held,
        );
        Some((records, ctx))
    }

    /// How a session's conversation is taken up again: whole, or for a
    /// conversation that is cold and large, as a fresh one from the
    /// briefing this answers with, as the harness's records judge it. With
    /// `always` it goes on from the briefing whatever its size and however
    /// long it rested. Whole for a harness whose records are not read here,
    /// and for a stored conversation while notes are switched off. Missing
    /// only where the records were read and hold nothing of it, with its
    /// notes alone as the briefing while notes are on and none while they
    /// are off; whole where they could not be read.
    #[allow(clippy::too_many_arguments)]
    pub fn taken_up(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        config_dir: Option<&str>,
        token: &str,
        always: bool,
    ) -> Result<crate::going_on::GoingOn, String> {
        let registry = self.registry.snapshot();
        let Some(home) = self.home.as_ref() else {
            return Ok(crate::going_on::whole());
        };
        // With notes switched off a conversation is still looked for, so one
        // nothing is stored under is missing, with no briefing.
        let notes_on = self.switched_on(|settings| settings.notes_on);
        let notes = |since| {
            notes_on
                .then(|| crate::notes::briefing_since(home, token, since))
                .flatten()
        };
        let Some((records, ctx)) = self.records(&registry, agent, config_dir) else {
            return Ok(crate::going_on::whole());
        };
        let take = crate::records::TakeUp {
            // A move needs the context even when this machine has notes
            // off. At time zero no cache has expired and no briefing is built.
            notes_on: true,
            notes: &notes,
            now: if notes_on {
                crate::notes::now() as u64 * 1000
            } else {
                0
            },
            always: notes_on && always,
        };
        let mut judged = records.going_on(&ctx, project, cwd, session, &take);
        if !notes_on {
            judged.idle = None;
        }
        Ok(crate::going_on::with_source(judged, session))
    }

    /// How an integrated session that runs was started.
    fn run(&self, id: &str) -> Result<Run, String> {
        self.runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(id)
            .cloned()
            .ok_or_else(|| "no such session".to_string())
    }

    /// The entry a run's conversation is held at, where it went back and
    /// has not gone on since.
    fn held_at(&self, run: &Run, session: &str) -> Option<String> {
        let registry = self.registry.snapshot();
        let (records, ctx) = self.records(&registry, &run.agent, run.config_dir.as_deref())?;
        records.held(&ctx, &run.project, run.cwd.as_deref(), session)
    }

    /// Where an integrated session's conversation can go back to: each
    /// message of the user's in it as its agent keeps it now, oldest first,
    /// and whether the conversation and the files can each go back to
    /// before it, as the harness's records say. None for a harness whose
    /// records are not read here.
    pub fn integrated_rewind_points(&self, id: &str) -> Result<crate::integrated::Points, String> {
        let registry = self.registry.snapshot();
        let run = self.run(id)?;
        let session = crate::integrated::conversation(&self.integrated, id)?;
        let Some((records, ctx)) = self.records(&registry, &run.agent, run.config_dir.as_deref())
        else {
            return Ok(crate::integrated::Points::default());
        };
        records.points(&ctx, &run.project, run.cwd.as_deref(), &session)
    }

    /// What putting the files back as they were before a message would
    /// change, as the agent's own dry run says, with nothing changed. Fails
    /// in the agent's words where it cannot put them back to there, and for
    /// an agent that puts no files back.
    pub fn integrated_rewind_preview(
        &self,
        id: &str,
        message: &str,
    ) -> Result<crate::integrated::Preview, String> {
        crate::integrated::preview(&self.integrated, id, message)
    }

    /// Takes an integrated session at rest back to before a message of the
    /// user's: with `conversation`, the message and everything after it
    /// leave the conversation; with `files`, those the user was shown, the
    /// files go back as they were before it, first, unless the agent would
    /// now change one not among them. Claude Code is started again from the entry before
    /// the message, on the same row's token and the settings it runs on
    /// now, and the conversation is held at that entry until its transcript
    /// holds the cut; before its first message, it starts a new
    /// conversation. Codex goes back in the running process. Fails, with
    /// nothing changed, where it cannot go back there.
    pub fn integrated_rewind(
        &self,
        id: &str,
        message: &str,
        conversation: bool,
        files: Option<&[String]>,
    ) -> Result<crate::integrated::WentBack, String> {
        let registry = self.registry.snapshot();
        use crate::integrated::Back;
        crate::integrated::rest(&self.integrated, id)?;
        if !conversation && files.is_none() {
            return Err("neither the conversation nor the files were asked to go back".into());
        }
        let run = self.run(id)?;
        let session = crate::integrated::conversation(&self.integrated, id)?;
        let Some((records, ctx)) = self.records(&registry, &run.agent, run.config_dir.as_deref())
        else {
            return Err(crate::records::cannot_go_back(&run.agent));
        };
        // The entry the conversation is held at already, from going back
        // before, which it goes on from where it does not go back now.
        let crate::records::GoingBack { back, held } = records.back(
            &ctx,
            &run.project,
            run.cwd.as_deref(),
            &session,
            message,
            conversation,
            files.is_some(),
        )?;
        let original = crate::integrated::run_briefing(&self.integrated, id)?;
        let restart = |again: &crate::integrated::Again| self.again(&run, again, held.as_deref());
        let went = crate::integrated::rewind_with_history(
            &self.integrated,
            id,
            message,
            back.clone(),
            files,
            &restart,
            || {
                records
                    .history(&ctx, &run.project, run.cwd.as_deref(), &session)
                    .ok()
            },
        );
        // After the session told of going back, on which a window cuts all
        // it has after the point.
        self.hand_over_left_going_back(&run);
        let went = went?;
        // Going back by starting again can be undone, until the
        // conversation goes on, where it put no files back.
        if let (Back::Entry(_), Some(started), None, true) =
            (&back, &went.id, &went.fallback, went.files.is_empty())
        {
            if let Some(started) = self
                .runs
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get_mut(started)
            {
                started.undo = Some(Undo {
                    session,
                    at: held,
                    briefing: original,
                });
            }
        }
        Ok(went)
    }

    /// Undoes the going back that started an integrated session: it is
    /// started again on the conversation as it was, from its newest entry or
    /// the one it was held at before. Only while the session is at rest and
    /// nothing has gone on in it since. Fails, with nothing changed, where
    /// it cannot.
    pub fn integrated_rewind_undo(&self, id: &str) -> Result<crate::integrated::WentBack, String> {
        let run = self.run(id)?;
        let undo = run
            .undo
            .clone()
            .ok_or("there is no going back to undo in this session")?;
        let restart = |again: &crate::integrated::Again| {
            let mut again = again.clone();
            again.briefing.clone_from(&undo.briefing);
            self.again(&run, &again, undo.at.as_deref())
        };
        let went = crate::integrated::undo(&self.integrated, id, &undo.session, &restart);
        self.hand_over_left_going_back(&run);
        went
    }

    /// Starts a run again as `again` says, on the run's own launch
    /// otherwise, from the entry [`Core::going_on`] says.
    fn again(
        &self,
        run: &Run,
        again: &crate::integrated::Again,
        held: Option<&str>,
    ) -> Result<crate::integrated::Started, String> {
        let at = self.going_on(run, again, held)?;
        let settings = &again.settings;
        let next = Run {
            session: again.session.clone(),
            model: settings.model.clone().or_else(|| run.model.clone()),
            policy: settings.policy.map(|state| state.selection).or(run.policy),
            mode: settings.mode.clone(),
            effort: settings.effort.clone().or_else(|| run.effort.clone()),
            agent_settings: settings.agent.clone(),
            reads_only: settings.reads_only,
            undo: None,
            // A run begins on the lead's start only, so a run the user
            // ended stays ended when its lead is started again here.
            team: None,
            ..run.clone()
        };
        self.start_briefed(next, at, again.briefing.clone(), true)
    }

    /// The entry a run started again goes on from: the one `again` names,
    /// or for a conversation resumed from no entry in particular `held`,
    /// the one it was held at before, where there was one. The conversation
    /// is held at that entry, or let go where it goes on from its newest.
    fn going_on(
        &self,
        run: &Run,
        again: &crate::integrated::Again,
        held: Option<&str>,
    ) -> Result<Option<String>, String> {
        let registry = self.registry.snapshot();
        let Some(session) = &again.session else {
            return Ok(None);
        };
        let Some(at) = again.at.as_deref().or(held) else {
            self.held.release(session);
            return Ok(None);
        };
        let leaf = self
            .records(&registry, &run.agent, run.config_dir.as_deref())
            .and_then(|(records, ctx)| {
                records.leaf(&ctx, &run.project, run.cwd.as_deref(), session)
            })
            .ok_or(crate::records::UNSAID)?;
        self.held.hold(session, at, &leaf);
        Ok(Some(at.to_string()))
    }

    /// Whether a conversation is held at the point it went back to: its
    /// agent has not written the cut yet, which it does with the next
    /// message sent from there. Until then a terminal that resumes the
    /// conversation goes on with what was gone back on, since Claude Code's
    /// terminal does not take the point a stream session is started from,
    /// and a line typed there makes that the conversation for good. False
    /// for an agent whose conversations go back as they are kept.
    pub fn integrated_held(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        config_dir: Option<&str>,
    ) -> bool {
        self.held_in(
            agent,
            project,
            cwd,
            session,
            config_dir,
            &env::environment().vars,
        )
    }

    /// Whether a conversation is held, its account's directory found in
    /// `vars` where none is named.
    fn held_in(
        &self,
        agent: &str,
        project: &Path,
        cwd: Option<&Path>,
        session: &str,
        config_dir: Option<&str>,
        vars: &HashMap<String, String>,
    ) -> bool {
        let registry = self.registry.snapshot();
        self.records_in(&registry, agent, config_dir, || vars)
            .and_then(|(records, ctx)| records.held(&ctx, project, cwd, session))
            .is_some()
    }

    /// The usage limits of an agent's account on this machine, under the
    /// account whose configuration directory is given, or the agent's own.
    /// With `read`, they are read first where a read is due, as the limits
    /// module says, which takes a second or two of the agent's own process;
    /// without, the figures held are the answer at once. `worked` says a
    /// session of the account worked since its figures were read, which
    /// makes a read due sooner, and `since` a time, in seconds since the
    /// epoch, that figures read before say nothing of, which makes one due
    /// where the newest is older. None where there are no figures, a read
    /// failed and none came before it, or the agent has no limits read here.
    pub fn account_limits(
        &self,
        agent: &str,
        config_dir: Option<&str>,
        read: bool,
        worked: bool,
        since: Option<u64>,
        turn_ends: Option<crate::limits::Turns>,
    ) -> Option<crate::integrated::Event> {
        let environment = env::environment();
        let account = self.limits_account(agent, config_dir, turn_ends, &environment.vars)?;
        if !read {
            return self.limits.held(agent, &account.dir);
        }
        self.limits.poll_after(
            agent,
            &account.dir,
            worked,
            since,
            account.login.clone(),
            || self.read_limits(agent, &account, &environment.vars),
        )
    }

    /// As [`Core::account_limits`], with where the reads of the account
    /// stand beside the figures.
    pub fn account_limits_told(
        &self,
        agent: &str,
        config_dir: Option<&str>,
        read: bool,
        worked: bool,
        since: Option<u64>,
        turn_ends: Option<crate::limits::Turns>,
    ) -> Option<crate::limits::Told> {
        let limits = self.account_limits(agent, config_dir, read, worked, since, turn_ends.clone());
        let environment = env::environment();
        let account = self.limits_account(agent, config_dir, turn_ends, &environment.vars)?;
        Some(crate::limits::Told {
            limits,
            state: self.limits.state_of(agent, &account.dir, account.login),
            refused: None,
        })
    }

    /// Reads an agent's account's limits on this machine now, as the user
    /// asks, within the bounds the limits module sets a read by hand: the
    /// figures then held and where the reads stand, with why no read was
    /// made where none was. A read that would start a sign-in is never made
    /// by hand where the scheduled one would not be. None for an agent
    /// whose limits are not read here.
    pub fn refresh_limits(
        &self,
        agent: &str,
        config_dir: Option<&str>,
        turn_ends: Option<crate::limits::Turns>,
    ) -> Option<crate::limits::Told> {
        let environment = env::environment();
        let account = self.limits_account(agent, config_dir, turn_ends, &environment.vars)?;
        let refreshed = self
            .limits
            .refresh(agent, &account.dir, account.login.clone(), || {
                self.read_limits(agent, &account, &environment.vars)
            });
        let (limits, refused) = match refreshed {
            Ok(limits) => (limits, None),
            Err(refused) => (self.limits.held(agent, &account.dir), Some(refused)),
        };
        Some(crate::limits::Told {
            limits,
            state: self.limits.state_of(agent, &account.dir, account.login),
            refused,
        })
    }

    /// The account whose limits are asked for: the directory they are held
    /// under, the one the read is given, and what the read waits on. None
    /// for an agent whose limits are not read here.
    fn limits_account(
        &self,
        agent: &str,
        config_dir: Option<&str>,
        turn_ends: Option<crate::limits::Turns>,
        vars: &HashMap<String, String>,
    ) -> Option<LimitsAccount> {
        let registry = self.registry.snapshot();
        let dir = self.limits_dir(agent, config_dir, vars)?;
        let signs_in = registry
            .adapter_for(agent)
            .and_then(|adapter| adapter.limits())
            .is_some_and(|reader| reader.signs_in());
        // The agent's own directory is left to the agent to find, as a
        // session started under it does, unless its read is given it.
        let given = if signs_in {
            Some(dir.clone())
        } else {
            config_dir
                .filter(|named| !named.trim().is_empty())
                .map(|_| dir.clone())
        };
        let login = if signs_in {
            crate::limits::Login::TurnEnds(turn_ends)
        } else {
            crate::limits::Login::Unasked
        };
        Some(LimitsAccount { dir, given, login })
    }

    /// One read of the account's limits, by the agent's own process.
    fn read_limits(
        &self,
        agent: &str,
        account: &LimitsAccount,
        vars: &HashMap<String, String>,
    ) -> Result<crate::integrated::Event, crate::limits::Unread> {
        let registry = self.registry.snapshot();
        // An account whose directory is not there has never been signed
        // in to, and the agent would make the directory to say so.
        if !account.dir.is_dir() {
            return Err(crate::limits::Unread::NoFolder);
        }
        // The error names a path under the home, which the window is not
        // told.
        let folder = self.limits.folder().map_err(|_| {
            crate::limits::Unread::failed("Chord's folder for the limits could not be made")
        })?;
        crate::limits::read(
            &registry,
            agent,
            vars,
            account.given.as_deref(),
            &folder,
            crate::limits::READ_WAIT,
        )
    }

    /// The directory an agent keeps the account in whose configuration
    /// directory is given, or its own, which its limits are held under.
    /// None for an agent whose adapter reads no limits.
    fn limits_dir(
        &self,
        agent: &str,
        config_dir: Option<&str>,
        vars: &HashMap<String, String>,
    ) -> Option<PathBuf> {
        let registry = self.registry.snapshot();
        let home = self.home.as_deref()?;
        let adapter = registry
            .adapter_for(agent)
            .filter(|adapter| adapter.limits().is_some())?;
        Some(account::harness_dir(
            adapter.describe(),
            home,
            config_dir,
            vars,
        ))
    }

    /// Whether an integrated session is running.
    pub fn integrated_running(&self) -> bool {
        !self.integrated.ids().is_empty()
    }

    /// Every integrated session not being stopped, each with its
    /// conversation and whether it is at work.
    pub fn integrated_standings(&self) -> Vec<crate::integrated::Standing> {
        crate::integrated::standings(&self.integrated)
    }

    /// Stops every integrated session, and waits a few seconds for them to
    /// be gone: for the end of the app or the daemon.
    pub fn integrated_stop_all(&self) {
        crate::integrated::stop_all(&self.integrated);
        self.end_reviews();
    }

    pub(crate) fn end_reviews(&self) {
        if let Some(reviews) = &self.reviews {
            reviews.end_all();
        }
    }

    /// Ends an integrated session. Comes back at once; the session's
    /// `ended` event follows.
    pub fn integrated_stop(&self, id: &str) -> Result<(), String> {
        crate::integrated::stop_requested(&self.integrated, id)
    }

    /// The user's shell in a pty, for the terminal panel. Hands back the pty
    /// id alone: a shell has no session to speak of.
    pub fn shell(
        &self,
        project: &Path,
        cols: u16,
        rows: u16,
        output: impl FnOnce(&str) -> Output,
    ) -> Result<String, String> {
        let environment = env::environment();
        let command = shell::command(project, &environment.vars);
        let id = pty::spawn(
            Arc::clone(&self.sink),
            Arc::clone(&self.sessions),
            command,
            size(cols, rows),
            output,
            (),
        )?;
        self.sessions.mark_shell(&id);
        Ok(id)
    }

    /// Every pty, each with whether it is a shell at its prompt and when it
    /// was last active.
    pub fn pty_standings(&self) -> Vec<pty::Standing> {
        self.sessions.standings()
    }

    /// Keeps what a start said of the session or pty `id` it started, and
    /// tells every client of it.
    pub fn started(&self, kind: &'static str, id: &str, about: serde_json::Value) {
        let entry = self.running.started(kind, id, about);
        let mut told = serde_json::json!(entry);
        if kind == "integrated" {
            if let Ok((state, conversation)) = crate::integrated::standing(&self.integrated, id) {
                told["state"] = serde_json::json!(state);
                told["sessionId"] = serde_json::json!(conversation);
            }
        }
        self.sink.emit(crate::running::STARTED, told);
    }

    /// What each start said of what it started, for the hub to find the
    /// client that started a calling session.
    pub fn starts(&self) -> Arc<crate::running::Running> {
        Arc::clone(&self.running)
    }

    /// What a start said of `id`, where one did and it still runs.
    pub fn started_entry(&self, id: &str) -> Option<crate::running::Entry> {
        self.running.get(id)
    }

    pub fn projects_held_here(&self, mut projects: Vec<crate::sessions_held::HeldProject>) {
        projects.retain(|p| {
            matches!(
                crate::remote_path::route(&p.path),
                crate::remote_path::Route::Local(_)
            ) && !self
                .home()
                .is_some_and(|home| crate::chats::path(home) == std::path::Path::new(&p.path))
        });
        let mut held = self.sessions_held.projects.lock().expect("held projects");
        if *held != projects {
            *held = projects;
            crate::events::emit(&self.sink, crate::sessions_held::PROJECTS_HELD, &*held);
        }
        let adopted = self
            .sessions_held
            .window_tells()
            .then(|| held.iter().map(|p| p.path.clone()).collect::<Vec<_>>());
        drop(held);
        if let Some(paths) = adopted {
            self.phone_adopted(&paths);
        }
    }

    pub(crate) fn projects_held(&self) -> Vec<crate::sessions_held::HeldProject> {
        self.sessions_held
            .projects
            .lock()
            .expect("held projects")
            .clone()
    }

    /// A daemon knows the projects of the rows it holds.
    fn list_projects_of(&self, rows: &[crate::sessions_held::HeldRow]) {
        if self.sessions_held.window_tells() {
            return;
        }
        let mut known = self.projects_held();
        let paths: std::collections::BTreeSet<_> = rows.iter().map(|r| &r.project).collect();
        known.retain(|p| paths.contains(&p.path));
        for path in paths {
            if known.iter().any(|p| &p.path == path) {
                continue;
            }
            let folder = std::path::Path::new(path);
            known.push(crate::sessions_held::HeldProject {
                path: path.clone(),
                name: folder
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path)
                    .to_owned(),
                identity: crate::project::identify(folder).ok(),
                inactive: false,
            });
        }
        self.projects_held_here(known);
    }

    /// Takes every session row the window holds, and tells other devices
    /// of this machine's when they changed.
    pub fn sessions_held_here(&self, rows: Vec<crate::sessions_held::HeldRow>) {
        self.notifications_hear(&rows);
        let first = !self.sessions_held.window_tells();
        if first {
            crate::presentations::sweep(self, &rows);
        }
        self.sessions_held.window(rows);
        self.tell_sessions_held();
        if let Some(mailbox) = self.mailbox.get().filter(|_| first) {
            mailbox.sessions_changed();
        }
    }

    /// The window that told the sessions went. It holds none any more,
    /// which does not say that they were deleted.
    pub fn sessions_window_closed(&self) {
        self.conduct_window_closed();
        let _ = self.plugin_projects(Vec::new());
        self.notifications_hear(&[]);
        self.sessions_held.window_closed();
        self.projects_held_here(Vec::new());
        self.tell_sessions_held();
    }

    fn notifications_hear(&self, rows: &[crate::sessions_held::HeldRow]) {
        if let Some(host) = &self.integrated.notifications {
            host.names(rows);
            let _ = host.reconcile(&crate::sessions_held::here(rows));
        }
    }

    /// The sessions this machine holds, as other devices are told of them:
    /// the window's local rows and new phone projects it has yet to adopt.
    /// Without a window the core lists runs and stored conversations.
    pub fn sessions_held(&self) -> Vec<crate::sessions_held::HeldRow> {
        self.refresh_teams();
        self.held_snapshot()
    }

    pub(crate) fn held_rows(&self) -> Vec<crate::sessions_held::HeldRow> {
        match self.sessions_held.told_by_window() {
            Some(mut rows) => {
                crate::sessions_held::one_each(&mut rows, || {
                    let stored = self.session_store_get().map(|stored| stored.data);
                    stored.unwrap_or_default()
                });
                self.include_phone_projects(&mut rows);
                rows
            }
            None => self.sessions_held_headless(),
        }
    }

    fn held_snapshot(&self) -> Vec<crate::sessions_held::HeldRow> {
        let mut rows = self.held_rows();
        let questions = self.questions.lock().unwrap();
        for row in &mut rows {
            (row.desktop_questions, row.conduct) = questions
                .iter()
                .filter(|q| {
                    !row.terminal
                        && row.token == q.question.session
                        && (row.run.as_ref() == Some(&q.run) || q.question.matches_gate(row))
                })
                .cloned()
                .partition(|q| q.question.card.is_some());
            if let Some(q) = row
                .conduct
                .first()
                .or_else(|| row.desktop_questions.first())
            {
                row.waits = Some(crate::sessions_held::Waits::Permission);
                row.waits_for = chord_link::wait_line::WaitLine::of(&q.question.line);
            }
        }
        drop(questions);
        self.team_rows(&mut rows);
        if let Some(host) = &self.integrated.notifications {
            if host.daemon {
                let _ = host.reconcile(&rows);
            }
            let _ = host.team_approvals(&rows);
            let _ = host.annotate(&mut rows);
        }
        self.sessions_held.with_marks(rows)
    }

    /// A snapshot exists only after the account advertises the capability.
    /// No reports or background inventory checks are needed without an
    /// enabled phone.
    pub fn notifications_enabled(&self) -> bool {
        self.integrated
            .notifications
            .as_ref()
            .is_some_and(|host| host.enabled())
    }

    fn notification_host(&self, token: &str) -> Result<&crate::notifications::Host, String> {
        if !self.sessions_held().iter().any(|r| r.token == token) {
            return Err("no such held session".into());
        }
        self.integrated
            .notifications
            .as_deref()
            .ok_or_else(|| "notification store unavailable".into())
    }

    /// The local window has checked the age, drafts and selection.
    pub fn close_idle_child(
        &self,
        token: &str,
        conversation: &str,
        run: Option<&str>,
        remote_starter: bool,
    ) -> bool {
        if self
            .integrated
            .notifications
            .as_ref()
            .is_some_and(|host| host.on_screen(token))
            || self
                .integrated
                .taken
                .as_ref()
                .is_some_and(|taken| !matches!(taken.waiting(token), Ok(lines) if lines.is_empty()))
            || self.sessions_held().iter().any(|r| {
                r.token == token
                    && ((r.unread && !remote_starter)
                        || r.waits.is_some()
                        || !r.requests.is_empty()
                        || !r.conduct.is_empty())
            })
        {
            return false;
        }
        let Some(run) = run else {
            return !self.token_live(token);
        };
        if self.sessions.holding(token).as_deref() == Some(run) {
            return pty::kill_idle(&self.sessions, run);
        }
        self.live_run(token).as_deref() == Some(run)
            && crate::integrated::stop_idle(&self.integrated, run, conversation)
    }

    pub fn stop_child(
        &self,
        project: &str,
        conversation: &str,
        starter: &str,
    ) -> Result<bool, String> {
        let matches = |r: &crate::sessions_held::HeldRow| {
            r.project == project && r.conversation.as_deref() == Some(conversation)
        };
        let window = self
            .sessions_held
            .told_by_window()
            .unwrap_or_default()
            .into_iter()
            .find(matches);
        let live = if window.as_ref().is_none_or(|r| r.run.is_none()) {
            self.sessions_held_headless()
                .into_iter()
                .find(|r| r.run.is_some() && matches(r))
        } else {
            None
        };
        let Some(row) = live.as_ref().or(window.as_ref()) else {
            return Ok(false);
        };
        let owner = window.as_ref().unwrap_or(row);
        let run_owner = row.run.as_ref().and_then(|id| self.run(id).ok()?.starter);
        if owner
            .starter
            .as_ref()
            .or(run_owner.as_ref())
            .map(String::as_str)
            != Some(starter)
            || owner.detached == Some(true)
        {
            return Err("session belongs to another starter".into());
        }
        if let Some(run) = &row.run {
            if row.terminal {
                self.pty_kill(run)?;
            } else {
                self.integrated_stop(run)?;
            }
        }
        if let Some(window) = window.as_ref() {
            crate::events::emit(&self.sink, "child_stopped", window);
        }
        Ok(row.run.is_some())
    }

    pub fn sessions_held_seen(
        &self,
        token: &str,
        turn: Option<u64>,
        requests: &[String],
    ) -> Result<(), String> {
        self.notification_host(token)?
            .seen(token, turn, requests)
            .map_err(|e| e.to_string())?;
        if let Some(activity) = self
            .sessions_held()
            .into_iter()
            .filter(|r| {
                r.token == token
                    && r.event_turn
                        .zip(turn)
                        .is_some_and(|(last, read)| read >= last)
            })
            .filter_map(|row| row.last_turn)
            .max()
        {
            self.sessions_held_read(token, Some(activity))?;
        } else {
            self.tell_sessions_held();
        }
        Ok(())
    }

    pub fn sessions_held_unseen(&self, token: &str) -> Result<serde_json::Value, String> {
        self.notification_host(token)?
            .unseen(token)
            .map_err(|e| e.to_string())
    }

    pub fn sessions_held_open(
        &self,
        token: &str,
        open: bool,
        snapshot: bool,
    ) -> Result<serde_json::Value, String> {
        let host = self.notification_host(token)?;
        let client = crate::caller::current().unwrap_or_default().client;
        host.report_open(token, client, open)
            .map_err(|e| e.to_string())?;
        if open && snapshot {
            host.unseen(token).map_err(|e| e.to_string())
        } else {
            Ok(serde_json::Value::Null)
        }
    }

    /// Marks a held session unread and tells its windows and followers.
    pub fn sessions_held_unread(&self, token: &str) -> Result<(), String> {
        if !self.sessions_held().iter().any(|row| row.token == token) {
            return Err(format!("no session held here has the token {token}"));
        }
        self.sessions_held.mark_unread(token);
        self.sink.emit(
            crate::sessions_held::SESSIONS_HELD_UNREAD,
            serde_json::json!({ "token": token }),
        );
        self.tell_sessions_held();
        Ok(())
    }

    /// Another device read the session `token` as far as its turn at
    /// `turn`, in milliseconds: every window that holds it is told to mark
    /// it read unless it had a turn since, and the rows say so at once.
    pub fn sessions_held_read(&self, token: &str, turn: Option<u64>) -> Result<(), String> {
        let rows = self.sessions_held();
        let mut held = rows.iter().filter(|row| row.token == token).peekable();
        if held.peek().is_none() {
            return Err(format!("no session held here has the token {token}"));
        }
        let last = held.filter_map(|row| row.last_turn).max();
        if !crate::sessions_held::covers(turn, last) {
            return Ok(());
        }
        let turn = turn.or(last);
        self.sessions_held.mark_read(token, turn);
        self.sink.emit(
            crate::sessions_held::SESSIONS_HELD_READ,
            serde_json::json!({ "token": token, "turn": turn }),
        );
        self.tell_sessions_held();
        Ok(())
    }

    /// The directories the named account keeps each harness's files in; an
    /// account no settings name is an error.
    fn account_directories(&self, account: &str) -> Result<crate::account::Dirs, String> {
        self.settings_get()?
            .settings
            .accounts
            .list
            .get(account)
            .map(|account| account.directories.clone())
            .ok_or_else(|| format!("no account here is named {account}"))
    }

    /// The directory the named account keeps the harness's files in, none
    /// when the account gives that harness no directory of its own.
    pub fn account_dir(&self, account: &str, agent: &str) -> Result<Option<String>, String> {
        Ok(self
            .account_directories(account)?
            .of(agent)
            .map(str::to_string))
    }

    /// Starts the held session `token` again from its conversation, where
    /// it no longer runs: its harness takes the conversation up under the
    /// account the row names, in that account's directory for the harness,
    /// in the folder it worked in, and every client
    /// is told of the start as of one a window made, at the effort, under
    /// the Codex profile and reading only as the row says. Refuses a
    /// session that runs or is being started, as the row or this core
    /// says, one with no conversation, one not held here, so it starts no
    /// new conversation and never two runs of one, and one that went on
    /// on another machine, which starts there until it is brought back.
    /// Where the session went on from the conversation its row names, as a
    /// window may not have seen after an unexpected end, it is the one the
    /// session has now that starts, held by what limits either of the two.
    pub fn sessions_held_resume(&self, token: &str) -> Result<crate::integrated::Started, String> {
        let mut row = self
            .sessions_held()
            .into_iter()
            .find(|row| row.token == token)
            .ok_or_else(|| format!("no session held here has the token {token}"))?;
        let runs_already = || format!("the session {token} runs already");
        // Taken under the lock a window's start holds the token under, so
        // that of the two only the first starts it.
        let resuming = {
            let leading = self
                .leading
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if leading.iter().any(|lead| lead == token) {
                None
            } else {
                self.sessions_held.resuming(token)
            }
        };
        let Some(_resuming) = resuming else {
            return Err(runs_already());
        };
        if row.run.is_some() || self.token_live(token) {
            return Err(runs_already());
        }
        if row.unsettled {
            return Err(crate::sessions_held::UNREADABLE.into());
        }
        if row.needs_trust {
            return Err("Answer the folder trust question before starting this session.".into());
        }
        if row.terminal {
            return Err("this terminal session must be started on its machine".into());
        }
        if let Some(machine) = self.continues_on(token) {
            return Err(format!(
                "the session {token} continues on {machine}; move it here first"
            ));
        }
        let conversation = row
            .conversation
            .clone()
            .ok_or_else(|| format!("the session {token} has no conversation to go on from"))?;
        let by_hand = row.detached == Some(true);
        let project = Path::new(&row.project);
        let moved = self.current_of(&row.harness, project, &conversation, by_hand)?;
        let registry = self.registry();
        let of = |agent: &str| Some(registry.adapter_for(agent)?.describe());
        let data = self.session_store()?.get()?.data;
        let from = crate::row_limits::From {
            id: &conversation,
            harness: of(&row.harness),
            mode: row.mode.as_deref(),
            reads_only: row.reads_only.filter(|_| !row.precaution),
        };
        let moving = moved.is_some();
        let recorded = data.run_modes.contains_key(&conversation)
            || moved
                .as_ref()
                .is_some_and(|(id, _)| data.run_modes.contains_key(id));
        let (conversation, mut limits) = match moved {
            None => {
                let limits = crate::row_limits::staying(&data, &from);
                (conversation, limits)
            }
            Some((current, kept)) => {
                let limits = crate::row_limits::moved(&data, &from, &current, of(&kept.agent));
                if kept.agent != row.harness {
                    row.model = None;
                    (row.effort, row.profile) = (None, None);
                    row.harness = kept.agent;
                }
                row.harness_account = kept.account;
                (current, limits)
            }
        };
        // A terminal outside Chord can leave a narrower mode in the
        // transcript. A run's record caps that mode. A window record
        // alone is a fallback when resuming the same conversation.
        let mut kept_mode = None;
        if moving || row.mode.is_none() {
            if recorded {
                limits.most = limits.mode.take().or(limits.most);
            } else if !moving {
                kept_mode = limits.mode.take();
            }
        }
        row.precaution &= limits.reads_only != Some(true);
        if !row.precaution {
            row.reads_only = limits.reads_only;
        }
        let account = match row.harness_account.as_deref() {
            Some(name) => Some(self.account_directories(name)?),
            None => None,
        };
        let config_dir = account
            .as_ref()
            .and_then(|dirs| dirs.of(&row.harness))
            .map(str::to_string);
        let started = self.integrated_start(
            None,
            &row.harness,
            Path::new(&row.project),
            row.cwd.as_deref().map(Path::new),
            Some(conversation.clone()),
            Some(token),
            row.model.as_deref(),
            limits.mode.as_deref(),
            row.effort.as_deref(),
            config_dir.as_deref(),
            row.profile.as_deref(),
            None,
            false,
            false,
            None,
            None,
            row.reads_only,
            None,
            false,
            None,
            None,
            row.title.as_deref(),
            None,
            false,
            false,
            LastChosen::default(),
            None,
            None,
            account,
            None,
            None,
            Default::default(),
            limits.policy,
            StartHold {
                most: limits.most,
                kept: kept_mode,
                // A member that reads only does so by its run.
                precaution: row.precaution && !self.starts_reading_only(None, Some(token)),
            },
        )?;
        // A device whose hello named no client is told as another device,
        // never as the window here, which then follows the run.
        let by = crate::caller::current()
            .filter(|by| !by.client.is_empty())
            .unwrap_or_else(|| crate::caller::By {
                client: ANOTHER_DEVICE.into(),
                label: String::new(),
            });
        crate::caller::acting(Some(by), || {
            self.started(
                "integrated",
                &started.id,
                serde_json::json!({
                    "kind": "integrated",
                    "agent": row.harness,
                    "id": conversation,
                    "token": token,
                    "project": row.project,
                    "startIn": row.cwd,
                    "model": row.model,
                    "account": row.harness_account,
                }),
            )
        });
        Ok(started)
    }

    pub(crate) fn phone_rows<'a>(
        &self,
        rows: &'a [crate::sessions_held::HeldRow],
    ) -> std::borrow::Cow<'a, [crate::sessions_held::HeldRow]> {
        let chats = self.home().map(crate::chats::path);
        crate::sessions_held::for_phone(
            rows,
            chats.as_deref(),
            self.integrated.notifications.as_deref(),
        )
    }

    /// Tells other devices of the rows held that changed since they were
    /// last told, and the tokens of those that went. A machine with no window calls it every
    /// [`crate::sessions_held::CHECK_EVERY_MS`].
    pub fn tell_sessions_held(&self) {
        self.refresh_teams();
        self.sessions_held.tell(
            || self.held_snapshot(),
            |changes, before, now| {
                use crate::sessions_held::Changes;
                let old = self.phone_rows(before);
                let new = self.phone_rows(now);
                self.phone_starts.offers.retain_held(&new);
                self.list_projects_of(&new);
                if matches!(
                    (&old, &new),
                    (std::borrow::Cow::Borrowed(_), std::borrow::Cow::Borrowed(_))
                ) {
                    self.sink.emit(
                        crate::sessions_held::SESSIONS_HELD,
                        serde_json::json!(changes),
                    );
                } else {
                    self.sink.held(changes, &Changes::between(&old, &new));
                }
            },
        );
    }

    /// Running agents as their starts describe them, without looking up transcripts.
    pub(crate) fn runs_here(&self) -> Vec<crate::sessions_held::RunHere> {
        use crate::sessions_held::RunHere;
        let said = |about: &serde_json::Value, key: &str| {
            about
                .get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        let mut runs = Vec::new();
        let starts = self.runs.lock().expect("runs lock").clone();
        for session in self.integrated_standings() {
            let entry = self.running.get(&session.id);
            let about = entry
                .as_ref()
                .map(|entry| entry.about.clone())
                .unwrap_or_default();
            let start = starts.get(&session.id);
            let project = start
                .map(|run| run.project.to_string_lossy().to_string())
                .or(said(&about, "project"));
            let cwd = start.and_then(|run| {
                run.cwd
                    .as_ref()
                    .map(|cwd| cwd.to_string_lossy().to_string())
            });
            let root = cwd.as_deref().or(project.as_deref());
            let held = crate::integrated::followed(&self.integrated, &session.id, root).ok();
            let working = matches!(
                crate::integrated::standing(&self.integrated, &session.id),
                Ok((state, _)) if state != crate::integrated::SessionState::Idle
            );
            runs.push(RunHere {
                id: session.id.clone(),
                terminal: false,
                harness: start.map(|run| run.agent.clone()).or(said(&about, "agent")),
                project,
                token: start
                    .and_then(|run| run.token.clone())
                    .or(said(&about, "token")),
                conversation: session
                    .conversation
                    .clone()
                    .or_else(|| start.and_then(|run| run.session.clone())),
                cwd,
                model: held
                    .as_ref()
                    .and_then(|held| held.model.clone())
                    .or_else(|| start.and_then(|run| run.model.clone())),
                mode: held
                    .as_ref()
                    .and_then(|held| held.mode.clone())
                    .or_else(|| start.and_then(|run| run.mode.clone())),
                account: said(&about, "account"),
                started: entry.as_ref().map(|entry| entry.started_at),
                working,
                reads_only: held
                    .as_ref()
                    .map(|held| held.reads_only)
                    .or_else(|| start.map(|run| run.reads_only)),
                precaution: start.is_some_and(|run| run.hold.precaution),
                waits: held.as_ref().and_then(|held| held.waits),
                waits_for: held.and_then(|held| held.waits_for),
                effort: start.and_then(|run| run.effort.clone()),
                profile: start.and_then(|run| run.profile.clone()),
            });
        }
        for pty in self.pty_standings().into_iter().filter(|pty| !pty.shell) {
            let entry = self.running.get(&pty.id);
            let about = entry
                .as_ref()
                .map(|entry| entry.about.clone())
                .unwrap_or_default();
            if said(&about, "kind").as_deref() == Some("shell") {
                continue;
            }
            runs.push(RunHere {
                id: pty.id.clone(),
                terminal: true,
                harness: said(&about, "agent"),
                project: said(&about, "project"),
                token: said(&about, "token"),
                conversation: said(&about, "id"),
                cwd: said(&about, "startIn"),
                model: said(&about, "model"),
                mode: None,
                account: said(&about, "account"),
                started: entry.as_ref().map(|entry| entry.started_at),
                working: false,
                waits: None,
                waits_for: None,
                effort: None,
                profile: said(&about, "profile"),
                reads_only: None,
                precaution: false,
            });
        }
        runs
    }

    fn sessions_held_headless(&self) -> Vec<crate::sessions_held::HeldRow> {
        let runs = self.runs_here();
        let key = (
            self.sessions_held_store_stamp(),
            runs.iter().map(|run| run.id.clone()).collect(),
        );
        let (store, found) = self.sessions_held.stored(key, || {
            let store = self
                .session_store_get()
                .map(|stored| stored.data)
                .unwrap_or_default();
            let mut found = self.stored_conversations(&store);
            self.settle_found(&store, &mut found);
            if let Ok(storage) = self.session_store() {
                for (id, owner) in storage.held_starters(&store) {
                    if let Some(conversation) = found.get_mut(&id) {
                        conversation.starter = Some(owner);
                    }
                }
            }
            (store, found)
        });
        for (id, on) in crate::sessions_held::reads_only_unkept(&runs, &store) {
            let _ = self
                .session_store_update(&crate::session_store::Change::ReadsOnly { id, on }, None);
        }
        crate::sessions_held::headless(runs, &store, &found)
    }

    /// When what a machine with no window reads its held sessions from was
    /// last written: its session store, or its settings, which name the
    /// accounts whose directories hold conversations. None where neither
    /// is kept.
    pub fn sessions_held_store_stamp(&self) -> Option<std::time::SystemTime> {
        let home = self.home.as_deref()?;
        let written = |path: &Path| {
            std::fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
        };
        let store = written(&crate::session_store::store_path(home));
        let settings = self
            .settings
            .as_ref()
            .and_then(|settings| written(settings.path()));
        store.max(settings)
    }

    /// Each conversation the session store keeps for a project, as the
    /// records of the harness that holds it say it, under the harness's
    /// own directory or that of an account settings name, which the
    /// conversation is then held under.
    fn stored_conversations(
        &self,
        store: &crate::session_store::SessionData,
    ) -> std::collections::BTreeMap<String, crate::sessions_held::StoredConversation> {
        let registry = self.registry.snapshot();
        let mut found = std::collections::BTreeMap::new();
        if store.mine.is_empty() {
            return found;
        }
        let projects: Vec<PathBuf> = store.mine.keys().map(PathBuf::from).collect();
        let accounts = self
            .settings_get()
            .map(|stored| stored.settings.accounts.list)
            .unwrap_or_default();
        for agent in registry.agent_ids() {
            let named = accounts.iter().filter_map(|(name, account)| {
                let dir = account.directories.of(agent)?;
                Some((Some(name.clone()), Some(dir.to_string())))
            });
            for (account, dir) in std::iter::once((None, None)).chain(named) {
                let Some((records, ctx)) = self.records(&registry, agent, dir.as_deref()) else {
                    continue;
                };
                let listed = records.list_many(&ctx, &projects);
                for (ids, transcripts) in store.mine.values().zip(listed) {
                    for transcript in transcripts.into_iter().filter(|t| ids.contains(&t.id)) {
                        found.entry(transcript.id).or_insert_with(|| {
                            crate::sessions_held::StoredConversation {
                                starter: None,
                                harness: agent.to_string(),
                                account: account.clone(),
                                last_turn: Some(
                                    transcript.active.unwrap_or(transcript.modified) * 1000,
                                ),
                                began: transcript.began.map(|at| at * 1000),
                                cwd: transcript.cwd,
                                unsettled: false,
                            }
                        });
                    }
                }
            }
        }
        found
    }

    /// Every integrated session and pty that runs, each with what its
    /// start said of it: the id, the kind, `about`, `startedBy` and
    /// `startedAt`, and for a session its conversation and state.
    pub fn running(&self) -> Vec<serde_json::Value> {
        let integrated = self.integrated_standings();
        let ptys = self.pty_standings();
        let entries = self
            .running
            .keep(|id| integrated.iter().any(|s| s.id == id) || ptys.iter().any(|p| p.id == id));
        let told = |kind: &'static str, id: &str| -> serde_json::Value {
            match entries.get(id) {
                Some(entry) => serde_json::json!(entry),
                None => serde_json::json!({ "id": id, "kind": kind, "about": null }),
            }
        };
        let mut listed = Vec::new();
        for session in &integrated {
            let mut entry = told("integrated", &session.id);
            entry["sessionId"] = serde_json::json!(session.conversation);
            if let Ok((state, _)) = crate::integrated::standing(&self.integrated, &session.id) {
                entry["state"] = serde_json::json!(state);
            }
            listed.push(entry);
        }
        for pty in &ptys {
            let mut entry = told("pty", &pty.id);
            entry["shell"] = serde_json::json!(pty.shell);
            listed.push(entry);
        }
        listed
    }

    /// Ends every pty, killing outright those still there after `grace`:
    /// for a daemon asked to stop.
    pub fn pty_end_all(&self, grace: std::time::Duration) {
        pty::end(&self.sessions, &self.sessions.ids(), grace);
    }

    /// Ends one pty for the daemon's idle limit.
    #[cfg(unix)]
    pub(crate) fn pty_expire(&self, id: &str, grace: std::time::Duration) {
        pty::expire(&self.sessions, id, grace);
    }

    /// Describes a folder the user picked. The dialog itself is the window's
    /// job; what a folder *is* to the workbench is the core's.
    pub fn project_info(&self, path: &Path) -> Result<project::ProjectInfo, String> {
        project::describe(path)
    }

    /// The accounts are the user's own, so the server the hooks point the
    /// agents at is written for every one of them.
    pub fn hook_status(
        &self,
        project: &Path,
        accounts: &[account::Dirs],
    ) -> Result<hook::HookStatus, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_ref().ok_or("no home directory")?;
        Ok(hook::status(
            &registry,
            home,
            project,
            accounts,
            &env::environment().vars,
        ))
    }

    /// The status of each project, in the order given, from one read of
    /// every account's state.
    pub fn hook_status_many(
        &self,
        projects: &[PathBuf],
        accounts: &[account::Dirs],
    ) -> Result<Vec<hook::HookStatus>, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_ref().ok_or("no home directory")?;
        Ok(hook::status_many(
            &registry,
            home,
            projects,
            accounts,
            &env::environment().vars,
        ))
    }

    pub fn hook_install(
        &self,
        project: &Path,
        accounts: &[account::Dirs],
    ) -> Result<hook::HookStatus, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_ref().ok_or("no home directory")?;
        hook::install(&registry, home, project, accounts, &env::environment().vars)
    }

    pub fn hook_uninstall(
        &self,
        project: &Path,
        accounts: &[account::Dirs],
    ) -> Result<hook::HookStatus, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_ref().ok_or("no home directory")?;
        hook::uninstall(&registry, home, project, accounts, &env::environment().vars)
    }

    /// Sessions an agent has already had in this project, newest first,
    /// from the account whose configuration directory is given, or the
    /// agent's own.
    pub fn sessions_list(
        &self,
        project: &Path,
        agent: &str,
        config_dir: Option<&str>,
    ) -> Vec<transcripts::Transcript> {
        let registry = self.registry.snapshot();
        match self.records(&registry, agent, config_dir) {
            Some((records, ctx)) => records.list(&ctx, project),
            None => Vec::new(),
        }
    }

    /// The past sessions of several projects at once, in the order given,
    /// from one read of the account's directory.
    pub fn sessions_list_many(
        &self,
        projects: &[PathBuf],
        agent: &str,
        config_dir: Option<&str>,
    ) -> Vec<crate::records::Listing> {
        let registry = self.registry.snapshot();
        match self.records(&registry, agent, config_dir) {
            Some((records, ctx)) => records.listings(&ctx, projects),
            None => projects
                .iter()
                .map(|_| crate::records::Listing::Listed(vec![]))
                .collect(),
        }
    }

    /// What an agent calls a session now, for agents that keep that in an
    /// index of their own rather than in the terminal title, and for Claude
    /// Code the name the user gave the session, which its transcript keeps.
    pub fn session_title(&self, agent: &str, id: &str, config_dir: Option<&str>) -> Option<String> {
        let registry = self.registry.snapshot();
        let (records, ctx) = self.records(&registry, agent, config_dir)?;
        records.title(&ctx, id)
    }

    pub fn git_status(&self, root: &Path) -> Result<Vec<git::ChangedFile>, String> {
        git::status(root)
    }

    /// The branches and commits a review of the folder's code can look at.
    pub fn git_review_targets(&self, root: &Path) -> Result<git::ReviewTargets, String> {
        git::review_targets(root)
    }

    pub fn git_files(&self, root: &Path) -> Result<Vec<String>, String> {
        git::list_files(root)
    }

    /// The file tree's read: the status, and the listing when `all` is set,
    /// as what changed since the versions the window holds.
    pub fn git_tree(
        &self,
        root: &Path,
        status_since: Option<u64>,
        files_since: Option<u64>,
        all: bool,
    ) -> Result<crate::tree_read::TreeRead, String> {
        crate::tree_read::read(root, status_since, files_since, all)
    }

    /// Lines matching a query, in the changed files only or in every file
    /// the tree lists.
    pub fn git_grep(
        &self,
        root: &Path,
        query: &str,
        scope: &str,
    ) -> Result<git::GrepResult, String> {
        if scope == "changed" {
            let paths: Vec<String> = git::status(root)?
                .into_iter()
                .filter(|file| file.status != "D")
                .map(|file| file.path)
                .collect();
            git::grep(root, query, Some(&paths))
        } else {
            git::grep(root, query, None)
        }
    }

    pub fn git_diff(&self, root: &Path, file: &str) -> Result<git::FileDiff, String> {
        git::diff(root, file)
    }

    /// The files a range of commits changes; see [`git::Range`].
    pub fn git_range_status(
        &self,
        root: &Path,
        range: &git::Range,
    ) -> Result<Vec<git::ChangedFile>, String> {
        git::range_status(root, range)
    }

    /// How a range of commits changes a file; see [`git::Range`].
    pub fn git_range_diff(
        &self,
        root: &Path,
        range: &git::Range,
        file: &str,
    ) -> Result<git::FileDiff, String> {
        git::range_diff(root, range, file)
    }

    pub fn git_content(&self, root: &Path, file: &str) -> Result<git::FileContent, String> {
        git::content(root, file)
    }

    pub fn file_read(&self, root: &Path, file: &str) -> Result<crate::files::FileText, String> {
        crate::files::read(root, file)
    }

    pub fn file_write(
        &self,
        root: &Path,
        file: &str,
        text: &str,
        stamp: Option<&str>,
        overwrite: bool,
    ) -> Result<crate::files::FileWritten, String> {
        crate::files::write(root, file, text, stamp, overwrite)
    }

    pub fn path_rename(&self, root: &Path, from: &str, to: &str) -> Result<(), String> {
        crate::files::rename(root, from, to)
    }

    pub fn path_delete(&self, root: &Path, path: &str) -> Result<(), String> {
        crate::files::delete(root, path)
    }

    /// An image or a PDF for the window to show, encoded.
    /// What the user is looking at, on record for the tool server to read.
    pub fn set_selection(
        &self,
        selection: Option<crate::selection::Selection>,
    ) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        crate::selection::write(home, selection.as_ref())
    }

    /// The core's home, where the notes are kept.
    fn notes_home(&self) -> Result<&Path, String> {
        self.home
            .as_deref()
            .ok_or_else(|| "this core keeps no notes: it has no home".to_string())
    }

    /// How much a session keeps in its notes, and with `page`, where their
    /// readable copy was written for the viewer.
    pub fn notes_kept(&self, token: &str, page: bool) -> Result<crate::notes::Kept, String> {
        crate::notes::kept(self.notes_home()?, token, page)
    }

    /// The brief and the list of notes a fresh start of the session is
    /// given, or none when nothing is kept.
    pub fn notes_briefing(&self, token: &str) -> Result<Option<String>, String> {
        Ok(crate::notes::briefing(self.notes_home()?, token))
    }

    /// Ends the run the session with this token leads, true when it led
    /// one. See [`crate::run::end`].
    /// A lead that runs here, or is being started, keeps its run: only a
    /// lead stopped, or with no session here, has its run ended.
    pub fn run_end(&self, token: &str) -> Result<bool, String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        if self.lead_live(token.trim()) {
            return Ok(false);
        }
        let ended = crate::run::end(home, token)?;
        if ended {
            self.run_changed(token);
            self.tell_sessions_held();
        }
        Ok(ended)
    }

    /// The run the session with this token is in, as its lead or a member,
    /// as the window reads it, or none.
    pub fn run_state(&self, token: &str) -> Result<Option<crate::run::View>, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_deref().ok_or("no home directory")?;
        let began = self.team_summaries.lock().unwrap().begin();
        let _ = crate::run::refresh(&registry, home, token);
        Ok(crate::run::state_of(home, token)?.map(|state| {
            self.remember_team(began, &state);
            self.review_recover(&state.run.lead);
            let lead_reads_only = self.lead_held(&state.run.lead).is_some();
            crate::run::View {
                lead_reads_only,
                ..crate::run::View::from(state)
            }
        }))
    }

    /// The user's waiver of a gate of the run the session with this token
    /// is in, with why, on what the window showed of it. See
    /// [`crate::run::waive`].
    pub fn run_waive(
        &self,
        token: &str,
        gate: i64,
        reason: &str,
        seen: &crate::run::Seen,
    ) -> Result<crate::run::Waiver, String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        let lead = crate::run::lead_of(home, token)?.ok_or("That session is in no run.")?;
        let waiver = crate::run::waive(home, &lead, gate, reason, seen)?;
        self.run_changed(&lead);
        if let Some(round) = seen.approvals.as_ref().and_then(|a| a.get(&gate)) {
            self.finish_gate_question(&lead, gate, round, true);
        }
        self.tell_sessions_held();
        Ok(waiver)
    }

    /// The user's allowance of another round of a gate of the run the
    /// session with this token is in, on what the window showed of it. See
    /// [`crate::run::allow_round`].
    pub fn run_allow_round(
        &self,
        token: &str,
        gate: i64,
        seen: &crate::run::Seen,
    ) -> Result<Vec<crate::run::Allowance>, String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        let lead = crate::run::lead_of(home, token)?.ok_or("That session is in no run.")?;
        let mut allowed = crate::run::allow_round(home, &lead, gate, seen)?;
        self.run_changed(&lead);
        if let Some(round) = seen.approvals.as_ref().and_then(|a| a.get(&gate)) {
            let answered = self.finish_gate_question(&lead, gate, round, false);
            for grant in &mut allowed {
                grant.answered = answered;
            }
        }
        self.tell_sessions_held();
        Ok(allowed)
    }

    /// Tells the window a run changed, so it reads it again.
    fn run_changed(&self, lead: &str) {
        self.team_summaries.lock().unwrap().forget(lead);
        events::emit(
            &self.sink,
            crate::show::RUN_CHANGED,
            &crate::show::RunChanged {
                lead: lead.to_string(),
            },
        );
    }

    /// Lets go of the notes of these sessions.
    pub fn notes_forget(&self, tokens: &[String]) -> Result<(), String> {
        let home = self.notes_home()?;
        crate::presentations::forget(home, tokens);
        crate::notes::forget(home, tokens)
    }

    pub fn usage_tokens(&self) -> Result<std::collections::BTreeMap<String, String>, String> {
        let home = self.home.as_deref().ok_or("this core has no home")?;
        crate::usage::usage_tokens(home).map_err(|e| e.to_string())
    }

    /// Adds an entry to a session's usage log. For a turn of a session in a
    /// terminal whose harness's records read a turn's usage, `transcript`
    /// names the conversation, and the turn's tokens and the context are
    /// read from it.
    pub fn usage_log(
        &self,
        token: &str,
        entry: serde_json::Map<String, serde_json::Value>,
        transcript: Option<UsageTranscript<'_>>,
    ) -> Result<(), String> {
        let registry = self.registry.snapshot();
        let home = self
            .home
            .as_deref()
            .ok_or_else(|| "this core keeps no usage log: it has no home".to_string())?;
        let mut entry = entry;
        if let Some(of) = transcript {
            let read = self
                .records(&registry, of.agent, of.config_dir)
                .and_then(|(records, ctx)| records.last_turn(&ctx, of.project, of.cwd, of.session));
            if let Some(serde_json::Value::Object(read)) = read {
                entry.extend(read);
            }
        }
        let start = entry.get("kind").and_then(serde_json::Value::as_str) == Some("start");
        crate::usage::append(home, token, entry, crate::notes::now() as u64 * 1000)?;
        if start {
            self.session_store()?.usage_started(token);
        }
        Ok(())
    }

    /// Copies a file to a path the user chose.
    pub fn copy_file(&self, from: &Path, to: &Path) -> Result<(), String> {
        crate::show::copy_file(from, to)
    }

    pub fn read_media(&self, path: &Path) -> Result<crate::show::Media, String> {
        crate::show::read_media(path)
    }

    /// Keeps a copy of each presented file outside the project's own
    /// checkout, for when it is gone: where each copy is, or None for one
    /// that was not kept.
    pub fn keep_media(
        &self,
        files: &[String],
        project: &Path,
    ) -> Result<Vec<Option<String>>, String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        let copies = crate::media_copies::keep(home, files, project, home_directory().as_deref())?;
        crate::presentations::kept(self, home, project, files, &copies);
        Ok(copies)
    }

    /// Removes kept copies whose rows are gone.
    pub fn forget_media(&self, copies: &[String]) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        crate::media_copies::forget(home, copies);
        Ok(())
    }

    /// Which of the files are known to be gone.
    pub fn media_gone(&self, files: &[String]) -> Vec<bool> {
        crate::media_copies::gone(files)
    }

    /// An image a Markdown document in the project at `root` names by a
    /// path relative to itself, when the document may draw it.
    pub fn read_document_image(
        &self,
        root: &Path,
        document: &str,
        file: &str,
    ) -> Result<crate::show::Media, String> {
        crate::document_images::read(root, document, file, home_directory().as_deref())
    }

    pub fn file_info(&self, path: &Path) -> Result<crate::show::FileInfo, String> {
        crate::show::file_info(path)
    }

    /// A file an HTML page names beside it, whole or a range of it, when
    /// the page may load it.
    pub fn read_page_file(
        &self,
        page: &Path,
        file: &str,
        range: Option<(u64, Option<u64>)>,
    ) -> Result<crate::page_files::PageFile, String> {
        crate::page_files::read(page, file, home_directory().as_deref(), range)
    }

    /// What a file an HTML page names beside it is, or why the page may
    /// not load it.
    pub fn check_page_file(
        &self,
        page: &Path,
        file: &str,
    ) -> Result<crate::page_files::PageFileInfo, String> {
        crate::page_files::check(page, file, home_directory().as_deref())
    }

    /// What an HTML page could load once the user asks to load it anyhow,
    /// `root` the Chord project it was presented in. Allows nothing.
    pub fn page_anyhow(
        &self,
        page: &Path,
        root: Option<&Path>,
    ) -> Result<crate::page_files::Anyhow, String> {
        crate::page_files::anyhow(page, root, home_directory().as_deref())
    }

    /// A file an HTML page names, whole or a range of it, for a drawing the
    /// user asked to load anyhow, when it may be loaded so.
    pub fn read_page_file_anyhow(
        &self,
        page: &Path,
        root: Option<&Path>,
        file: &str,
        range: Option<(u64, Option<u64>)>,
    ) -> Result<crate::page_files::PageFile, String> {
        crate::page_files::read_anyhow(page, root, file, home_directory().as_deref(), range)
    }

    /// The answer to a call on one of the conductor's tools, left where
    /// the tool server that made the call is waiting for it. A prompt call
    /// whose hook has stopped waiting gets none, nor does a wait whose
    /// tool server has, and the window hears so: nothing in it reached the
    /// agent.
    pub fn conduct_answer(
        &self,
        id: &str,
        content: Option<String>,
        error: Option<String>,
    ) -> Result<(), String> {
        let home = self.home.as_deref().ok_or("no home directory")?;
        if !self.deadlines.open(id) {
            return Err("the call stopped waiting for this answer".to_string());
        }
        crate::show::write_answer(home, id, &crate::show::Answer { content, error })
    }

    /// The secrets the sessions here hold, for tests that ask as an agent
    /// does.
    #[cfg(test)]
    pub(crate) fn secrets_here(&self) -> &Arc<crate::secrets::Secrets> {
        self.secrets.as_ref().expect("a home directory")
    }

    fn secrets(&self) -> Result<&Arc<crate::secrets::Secrets>, String> {
        self.secrets
            .as_ref()
            .ok_or_else(|| "no home directory".to_string())
    }

    /// The user's answer to the secret ask `id`: the value, or None where
    /// they did not give it. See [`crate::secrets::Secrets::give`].
    pub fn secret_give(
        &self,
        id: &str,
        value: Option<zeroize::Zeroizing<String>>,
    ) -> Result<(), String> {
        self.secrets()?.give(id, value)
    }

    /// Drops the secret `session` holds as `name`. See
    /// [`crate::secrets::Secrets::forget`].
    pub fn secret_forget(&self, session: &str, name: &str) -> Result<(), String> {
        self.secrets()?.forget(session, name);
        Ok(())
    }

    /// The names of the secrets each session here holds.
    pub fn secret_names(&self) -> Result<std::collections::BTreeMap<String, Vec<String>>, String> {
        let secrets = self.secrets()?;
        if crate::caller::current().is_none() {
            secrets.replay_prompts();
        }
        Ok(secrets.names())
    }

    /// `text` with every value `session` holds put as its placeholder.
    pub fn secret_swap(
        &self,
        session: &str,
        text: &str,
    ) -> Result<crate::secrets::Swapped, String> {
        Ok(self.secrets()?.swap(session, text))
    }

    /// The folder named `orchestrator` under the workbench's home. Nothing
    /// makes it or starts a session in it: the window lists it while it
    /// holds past sessions, and one resumed there is a session like any
    /// other.
    pub fn orchestrator_dir(&self) -> Result<String, String> {
        let dir = self
            .home
            .as_deref()
            .map(orchestrator_path)
            .ok_or("no home directory")?;
        Ok(dir.to_string_lossy().to_string())
    }

    /// The folder named `chats` under the workbench's home, where every
    /// conversation that belongs to no project runs, and what is in it that
    /// the workbench did not write and that reaches every chat. It is made
    /// when asked for, since an agent needs a folder to start in, and an
    /// error says it cannot be used.
    pub fn chats_dir(&self) -> Result<crate::chats::Chats, String> {
        let registry = self.registry.snapshot();
        let home = self.home.as_deref().ok_or("no home directory")?;
        let dir = crate::chats::path(home);
        crate::chats::make(&dir)?;
        Ok(crate::chats::Chats {
            foreign: crate::chats::foreign(&registry, home, &dir, &env::environment().vars),
            dir: dir.to_string_lossy().to_string(),
        })
    }

    /// A worktree of the project, on a branch of the same name, for a
    /// session to work in without touching the branch the user is on.
    /// Answers with where it is.
    pub fn worktree_add(
        &self,
        project: &Path,
        name: &str,
        accounts: &[account::Dirs],
    ) -> Result<String, String> {
        let registry = self.registry.snapshot();
        let path = git::worktree_add(project, name)?;
        // A worktree can run without copied trust or hooks. The agent
        // asks for trust and Chord can read the session's output.
        if let Some(home) = &self.home {
            if let Err(error) = hook::trust_like(
                &registry,
                home,
                project,
                Path::new(&path),
                accounts,
                &env::environment().vars,
            ) {
                eprintln!("trust for the worktree {path}: {error}");
            }
            if let Err(error) = hook::share(
                &registry,
                home,
                project,
                Path::new(&path),
                accounts,
                &env::environment().vars,
            ) {
                eprintln!("hooks for the worktree {path}: {error}");
            }
        }
        Ok(path)
    }

    /// Gives a worktree a session is about to run in the hooks its project
    /// has, when it lacks them: a worktree made before its project had them
    /// gets them then. `cwd` is where the session runs, and nothing is done
    /// when that is the project itself or not one of its worktrees. The
    /// session runs either way, so a failure is logged rather than refused.
    fn hooks_for(&self, agent: &str, project: &Path, cwd: Option<&Path>, config_dir: Option<&str>) {
        let registry = self.registry.snapshot();
        let (Some(home), Some(cwd)) = (&self.home, cwd) else {
            return;
        };
        if cwd == project {
            return;
        }
        // The session's account, which names its directory for the
        // session's harness alone; none for the harness's own directory.
        let account = config_dir
            .map(|dir| account::Dirs::one(agent, dir))
            .unwrap_or_default();
        let accounts = [account];
        if let Err(error) = hook::share(
            &registry,
            home,
            project,
            cwd,
            &accounts,
            &env::environment().vars,
        ) {
            eprintln!("hooks for the worktree {}: {error}", cwd.display());
        }
    }

    /// The worktrees the workbench has made for the project, each saying
    /// whether it holds work the project does not and whether anything in
    /// it is uncommitted: those of `names`, or all of them without.
    pub fn worktrees(
        &self,
        project: &Path,
        names: Option<&[String]>,
    ) -> Result<Vec<git::Worktree>, String> {
        git::worktrees(project, names)
    }

    /// Takes one of those worktrees away, and its branch with it. Refuses
    /// one that still holds work. The hooks' files go with the tree; what
    /// they put in the agents' own state for it goes too.
    pub fn worktree_remove(
        &self,
        project: &Path,
        name: &str,
        accounts: &[account::Dirs],
    ) -> Result<(), String> {
        let registry = self.registry.snapshot();
        let tree = project.join(git::WORKTREES).join(name);
        let tree = dunce::canonicalize(&tree).unwrap_or(tree);
        git::worktree_remove(project, name)?;
        // The tree is gone, which is what the call is for. A state file
        // that cannot be read keeps the entry rather than turn the removal
        // into an error.
        if let Some(home) = &self.home {
            let _ = hook::forget(&registry, home, &tree, accounts, &env::environment().vars);
        }
        Ok(())
    }

    /// Starts watching a worktree, replacing whatever was being watched
    /// before. One window looks at one project's changes at a time. Calling
    /// it again for the same root is how the hook's file joins the watch once
    /// it exists.
    pub fn git_watch(&self, root: &Path) -> Result<(), String> {
        let worktree = git::workdir(root)?;
        let events = self.home.as_ref().map(|home| hook::events_path(home));
        watch::watch(Arc::clone(&self.sink), &self.watchers, worktree, events)
    }

    pub fn git_unwatch(&self) {
        watch::unwatch(&self.watchers);
    }

    /// The files the viewer shows as they are on disk, wherever they are,
    /// so a change to one reaches the viewer. An empty list is none.
    pub fn watch_shown(&self, files: &[PathBuf]) {
        watch::watch_shown(&self.watchers, files);
    }

    pub fn pty_write(&self, id: &str, data: &[u8]) -> Result<(), String> {
        pty::write(&self.sessions, id, data)
    }

    pub fn pty_resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        pty::resize(&self.sessions, id, size(cols, rows))
    }

    pub fn pty_kill(&self, id: &str) -> Result<(), String> {
        pty::kill(&self.sessions, id)
    }

    pub fn pty_cwd(&self, id: &str) -> Result<Option<String>, String> {
        pty::cwd(&self.sessions, id)
    }

    /// What runs under the session's process, the process itself left out.
    pub fn pty_processes(&self, id: &str) -> Result<Vec<crate::processes::Process>, String> {
        let root = pty::pid(&self.sessions, id)?;
        Ok(root
            .map(|root| self.processes.under(root))
            .unwrap_or_default())
    }

    /// Stops a process running under the session.
    pub fn pty_stop_process(&self, id: &str, pid: u32) -> Result<(), String> {
        let root = pty::pid(&self.sessions, id)?.ok_or("the session has no process")?;
        self.processes.stop(root, pid)
    }

    /// The directories directly under a path, by name, hidden ones left out.
    /// An empty path means the home directory: where browsing starts on a
    /// machine you cannot see.
    pub fn list_dirs(&self, path: &str) -> Result<Vec<DirEntry>, String> {
        let base = if path.is_empty() {
            self.home
                .clone()
                .ok_or("This computer has no home folder.")?
        } else {
            PathBuf::from(path)
        };
        let entries = std::fs::read_dir(&base).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
                format!("Can't find the folder {}.", base.display())
            }
            std::io::ErrorKind::PermissionDenied => {
                format!("You don't have permission to open {}.", base.display())
            }
            _ => format!("Couldn't open {}.", base.display()),
        })?;
        let mut dirs: Vec<DirEntry> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| !name.starts_with('.'))
            .map(|name| DirEntry {
                path: base.join(&name).to_string_lossy().to_string(),
                name,
            })
            .collect();
        dirs.sort_by_key(|dir| dir.name.to_lowercase());
        Ok(dirs)
    }
}

/// Where the `orchestrator` folder sits under a home directory.
fn orchestrator_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("orchestrator")
}

/// The mode an integrated session is started in, and a terminal held to
/// `most`: the one the window named, else for a resumed conversation the one
/// its agent's terminal would resume it in, else none, which leaves it to
/// the agent's own settings.
/// Where the window named none, it goes no further than `most`.
#[allow(clippy::too_many_arguments)]
fn start_mode(
    protocol: &dyn crate::integrated::Protocol,
    harness: &adapter::Description,
    named: Option<&str>,
    most: Option<&str>,
    resumed: Option<&str>,
    home: Option<&Path>,
    config_dir: Option<&Path>,
    env: &HashMap<String, String>,
    folder: &Path,
) -> Option<String> {
    if let Some(mode) = named.filter(|mode| !mode.trim().is_empty()) {
        return Some(mode.to_string());
    }
    let recorded = home
        .zip(resumed)
        .and_then(|(home, id)| protocol.resumed_mode(home, config_dir, env, folder, id));
    match most {
        Some(most) => crate::row_limits::within(harness, recorded, most),
        None => recorded,
    }
}

/// The user's home: the one Chord names to its daemon where the agent it
/// runs under has another, else the process's own.
pub fn home_directory() -> Option<PathBuf> {
    #[cfg(test)]
    crate::scratch::isolate();
    std::env::var_os(crate::adapter::USER_HOME_VAR)
        .filter(|home| Path::new(home).is_absolute())
        .or_else(|| std::env::var_os("HOME"))
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A version 4 UUID, which is what `claude --session-id` accepts.
fn new_session_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Files a session reads while it runs, each made new and readable by its
/// owner alone, and removed when the session is done with them: when its
/// process ends, or when it never starts.
#[derive(Default)]
struct SessionFiles {
    paths: Vec<PathBuf>,
}

/// The first prompt as it goes on the command line: as given, or, where it
/// goes through the command interpreter and would not arrive as given, a
/// line naming the file of the session's own it is written to.
///
/// A conversation begun with such a line records the line, not the words,
/// and the file is gone once the session ends. Should it go on from its
/// notes later, its briefing quotes the line as how it began. That is
/// accepted: only a long or unsafe first prompt through a `.cmd` shim on
/// Windows begins so, and the notes and last exchanges still carry the
/// work.
fn first_prompt(
    prompt: Option<&str>,
    through_cmd: bool,
    files: &mut SessionFiles,
    home: Option<&Path>,
) -> Result<Option<String>, String> {
    match (prompt, home) {
        (Some(text), Some(home)) if through_cmd && !adapter::safe_through_cmd(text) => {
            let path = files.write(home, "md", text)?;
            Ok(Some(adapter::prompt_in_file(&path)))
        }
        _ => Ok(prompt.map(str::to_string)),
    }
}

impl SessionFiles {
    /// Writes a file of the session's own under the workbench's directory,
    /// and answers with where it is.
    fn write(&mut self, home: &Path, extension: &str, text: &str) -> Result<PathBuf, String> {
        let dir = own_dir(home)?;
        let path = dir.join(format!("{}.{extension}", new_session_id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&path)
            .map_err(|e| format!("could not create {}: {e}", path.display()))?;
        self.paths.push(path.clone());
        std::io::Write::write_all(&mut file, text.as_bytes())
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        Ok(path)
    }
}

impl Drop for SessionFiles {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Where the files sessions read while they run are kept.
fn sessions_dir(home: &Path) -> PathBuf {
    crate::home::dir(home).join("sessions")
}

/// How long a lock file is left alone after it is made, so one whose
/// process has made it and not yet taken it is never mistaken for one left
/// behind.
const LOCK_SETTLES: std::time::Duration = std::time::Duration::from_secs(60);

/// The folder this process keeps its sessions' files in, under the
/// sessions folder: one of its own, beside a lock file it holds for as long
/// as it runs. The first time it is asked for, what processes that ended
/// without removing their files left behind is removed.
fn own_dir(home: &Path) -> Result<PathBuf, String> {
    own_dir_locking(home, |file| file.try_lock())
}

/// `own_dir`, taking the lock with `lock`. Where the lock cannot be taken,
/// as on a filesystem that does not lock, the folder has no lock file, so
/// no process sweeps it, and this one sweeps nothing: it cannot tell a
/// folder left behind from one in use.
fn own_dir_locking(
    home: &Path,
    lock: impl Fn(&std::fs::File) -> Result<(), std::fs::TryLockError>,
) -> Result<PathBuf, String> {
    // Each folder with the lock this process holds on it, where it could
    // take one.
    type Owned = Vec<(PathBuf, PathBuf, Option<std::fs::File>)>;
    static OWNED: std::sync::Mutex<Owned> = std::sync::Mutex::new(Vec::new());
    let mut owned = OWNED.lock().unwrap_or_else(|e| e.into_inner());
    let made = |dir: &Path| {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))
    };
    if let Some((_, dir, _)) = owned.iter().find(|(at, _, _)| at == home) {
        made(dir)?;
        return Ok(dir.clone());
    }
    let root = sessions_dir(home);
    made(&root)?;
    let name = new_session_id();
    let lock_path = root.join(format!("{name}.lock"));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
        .map_err(|e| format!("could not create {}: {e}", lock_path.display()))?;
    let held = if lock(&file).is_ok() {
        sweep_sessions(&root);
        Some(file)
    } else {
        drop(file);
        std::fs::remove_file(&lock_path)
            .map_err(|e| format!("could not remove {}: {e}", lock_path.display()))?;
        None
    };
    let dir = root.join(&name);
    made(&dir)?;
    owned.push((home.to_path_buf(), dir.clone(), held));
    Ok(dir)
}

/// Removes the folders of processes that are gone: those whose lock file
/// no process holds and that were not made a moment ago. A process that
/// ends lets go of its lock however it ends, so this is what a crash left.
fn sweep_sessions(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("lock") {
            continue;
        }
        let settled = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age >= LOCK_SETTLES);
        if !settled {
            continue;
        }
        let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        std::fs::remove_dir_all(path.with_extension("")).ok();
        drop(file);
        std::fs::remove_file(&path).ok();
    }
}

/// A terminal is a character grid, so a pty is sized in cells. The pixel
/// fields matter only to programs drawing sixels, and xterm.js reports none.
fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[cfg(unix)]
    #[test]
    fn author_write_failures_and_a_stalled_writer_do_not_hold_sends() {
        use std::sync::mpsc;
        use std::time::Duration;
        for kind in [
            std::io::ErrorKind::PermissionDenied,
            std::io::ErrorKind::StorageFull,
        ] {
            let (mut core, _, _home, project) = held_by_a_window("author-write-failure");
            core.authors = crate::message_authors::Authors::test_writer(move || {
                Err(std::io::Error::from(kind))
            });
            let started = window_starts_it(&core, &project).unwrap();
            core.integrated_send_as(
                &started.id,
                "00000000-0000-4000-8000-000000000001",
                "go",
                &[],
                &[],
                Some(crate::integrated::MessageSender::Chord),
            )
            .unwrap();
            core.authors.flush();
            assert!(crate::integrated::given(
                &core.integrated,
                &started.id,
                "00000000-0000-4000-8000-000000000001"
            ));
            crate::integrated::stop(&core.integrated, &started.id).unwrap();
        }
        let (mut core, recorder, home, project) = held_by_a_window("author-unreadable-file");
        let started = window_starts_it(&core, &project).unwrap();
        let author_file = crate::home::dir(&home).join("message-authors.json");
        std::fs::create_dir_all(&author_file).unwrap();
        core.authors = crate::message_authors::Authors::new(Some(&home));
        let session_file = core.session_store().unwrap().path().to_path_buf();
        let before = std::fs::read(&session_file).unwrap();
        recorder.events.lock().unwrap().clear();
        core.integrated_send_as(
            &started.id,
            "00000000-0000-4000-8000-000000000001",
            "go",
            &[],
            &[],
            Some(crate::integrated::MessageSender::Chord),
        )
        .unwrap();
        core.authors.flush();
        assert!(crate::integrated::given(
            &core.integrated,
            &started.id,
            "00000000-0000-4000-8000-000000000001"
        ));
        assert_eq!(std::fs::read(&session_file).unwrap(), before);
        assert!(!recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == crate::session_store::SESSION_STORE_CHANGED));
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
        let (mut core, _, _home, project) = held_by_a_window("author-writer-stalled");
        let (entered, waiting) = mpsc::sync_channel(1);
        let (release, stalled) = mpsc::channel();
        struct Release(mpsc::Sender<()>);
        impl Drop for Release {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let release = Release(release);
        let first = std::sync::atomic::AtomicBool::new(true);
        core.authors = crate::message_authors::Authors::test_writer(move || {
            if first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                entered.send(()).unwrap();
                stalled.recv().unwrap();
            }
            Ok(())
        });
        let started = window_starts_it(&core, &project).unwrap();
        let core = Arc::new(core);
        core.integrated_send_as(
            &started.id,
            "00000000-0000-4000-8000-000000000001",
            "one",
            &[],
            &[],
            Some(crate::integrated::MessageSender::Chord),
        )
        .unwrap();
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        let (sent, received) = mpsc::channel();
        let sending = {
            let core = core.clone();
            let id = started.id.clone();
            std::thread::spawn(move || {
                sent.send(core.integrated_send_as(
                    &id,
                    "00000000-0000-4000-8000-000000000002",
                    "two",
                    &[],
                    &[],
                    Some(crate::integrated::MessageSender::Chord),
                ))
                .unwrap();
            })
        };
        let went = received.recv_timeout(Duration::from_secs(10));
        drop(release);
        sending.join().unwrap();
        went.unwrap().unwrap();
        core.authors.flush();
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unknown_and_malformed_protocol_authors_do_not_refuse_messages() {
        let (core, _, _home, project) = held_by_a_window("author-protocol-lenient");
        let started = window_starts_it(&core, &project).unwrap();
        for (at, sender) in [
            serde_json::json!({"kind":"future","name":"Future"}),
            serde_json::json!({"kind":"plugin","name":false}),
            serde_json::json!(["bad"]),
            serde_json::json!(42),
        ]
        .into_iter()
        .enumerate()
        {
            let message = format!("00000000-0000-4000-8000-{at:012}");
            crate::protocol::dispatch(
                &core,
                "integrated_send",
                serde_json::json!({"id":started.id,"message":message,"text":"go","sender":sender}),
                |_: &str| -> Output { Box::new(|_: &[u8]| true) },
            )
            .unwrap();
            assert!(crate::integrated::given(
                &core.integrated,
                &started.id,
                &message
            ));
            assert!(core.authors.get(&message).is_none());
        }
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    #[test]
    fn a_phone_cannot_reuse_a_kept_authors_message_id() {
        let home = Scratch::new("api-message-author-reuse");
        let core = core_at(&home);
        let author = crate::integrated::MessageSender::Chord;
        core.authors.reserve("m", Some(&author)).unwrap();
        let answer = crate::caller::acting(Some(crate::caller::By::default()), || {
            core.integrated_send_as("other-run", "m", "different words", &[], &[], None)
        });
        assert_eq!(answer.unwrap_err(), "that message was sent already");
        assert_eq!(core.authors.get("m"), Some(author));
        core.authors.flush();
    }

    #[test]
    fn permission_decisions_join_replayed_manifest_calls_after_a_restart() {
        use crate::conversation_policy::{Decision, Outcome, Policy, Rule};
        use crate::integrated::Event;
        let home = Scratch::new("policy-history");
        core_at(&home)
            .session_store()
            .unwrap()
            .keep_decision(
                "added",
                "s",
                "a",
                Decision {
                    mode: Policy::Auto,
                    outcome: Outcome::Allowed,
                    rule: Rule::Write,
                    targets: vec!["retry.ts".into()],
                    elapsed_ms: 2,
                    review: None,
                },
            )
            .unwrap();
        let updates = [
            serde_json::json!({"sessionUpdate":"tool_call","toolCallId":"a","kind":"edit","rawInput":{"path":"retry.ts"}}),
            serde_json::json!({"sessionUpdate":"tool_call_update","toolCallId":"a","status":"failed"}),
        ];
        let registry = crate::adapter::Registry::default();
        assert!(
            crate::manifest_records::replayed(&registry, &updates, false)
                .items
                .is_empty()
        );
        let mut history = crate::manifest_records::replayed(&registry, &updates, true);
        let restarted = core_at(&home);
        restarted.history_decisions("added", "other", &mut history);
        restarted.history_decisions("added", "s", &mut history);
        let events: Vec<_> = history.items.iter().map(|s| &s.event).collect();
        assert!(
            matches!(&events[..],[Event::TurnStarted{..},Event::ToolStarted{..},Event::PermissionDecision{call,mode_label:"Auto",..},Event::ToolInput{..},Event::ToolFinished{error:true,..},Event::TurnEnded{..}] if call=="a")
        );
    }

    #[test]
    fn message_authors_are_read_from_history_after_a_core_restart() {
        let home = Scratch::new("api-message-author-history");
        let claude = home.join("claude");
        let project = std::path::Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&claude, project);
        std::fs::create_dir_all(&dir).unwrap();
        let session = "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";
        std::fs::write(dir.join(format!("{session}.jsonl")), concat!(
            "{\"type\":\"user\",\"uuid\":\"m-1\",\"message\":{\"role\":\"user\",\"content\":\"same words\"}}\n",
            "{\"type\":\"assistant\",\"uuid\":\"a-1\",\"parentUuid\":\"m-1\",\"message\":{\"id\":\"a\",\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"Done\"}],\"stop_reason\":\"end_turn\"}}\n"
        )).unwrap();
        let author = crate::integrated::MessageSender::Session {
            token: "token".into(),
            name: "Builder".into(),
        };
        let core = core_at(&home);
        core.authors.reserve("m-1", Some(&author)).unwrap();
        core.authors.flush();
        let restarted = core_at(&home);
        let history = restarted
            .integrated_history(
                "claude-code",
                project,
                None,
                session,
                Some(&claude.to_string_lossy()),
            )
            .unwrap()
            .unwrap();
        assert!(history.items.iter().any(|said| matches!(&said.event, crate::integrated::Event::Message { sender: Some(Some(sender)), .. } if sender == &author)));
    }

    use super::*;
    use crate::events::testing::Recorder;

    std::thread_local! {
        /// Run once where a goal reconciled lets go of the store's lock.
        pub(super) static LOCK_LET_GO: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
    }
    use crate::scratch::Scratch;
    use std::collections::HashMap;

    // A prompt hook, and a wait's tool server, stop waiting at the deadline
    // the call carries: an answer past it is not left, and the window hears
    // it was not, so it tells nothing that did not reach the agent.
    #[test]
    fn leaves_no_answer_to_a_call_that_stopped_waiting() {
        let home = Scratch::new("api-prompt-deadline");
        let core = Core::at_home(Arc::new(Recorder::default()), Some(home.to_path_buf()));
        let call = |id: &str, deadline: u64| crate::show::ConductRequest {
            id: id.to_string(),
            tool: crate::show::CONDUCT_PROMPT.to_string(),
            arguments: serde_json::json!({ "deadline": deadline }),
            cwd: "/p".to_string(),
            session: None,
        };
        core.deadlines
            .note(&call("late", crate::show::now_ms() - 1));
        core.deadlines
            .note(&call("in-time", crate::show::now_ms() + 60_000));
        assert!(core
            .conduct_answer("late", Some("note".into()), None)
            .is_err());
        assert!(!crate::show::answer_path(&home, "late").exists());
        core.conduct_answer("in-time", Some("note".into()), None)
            .unwrap();
        assert!(crate::show::answer_path(&home, "in-time").exists());
        // A wait's answer has the deadline the tool server gave it.
        let wait = |id: &str, deadline: u64| crate::show::ConductRequest {
            tool: crate::show::CONDUCT_WAIT.to_string(),
            ..call(id, deadline)
        };
        core.deadlines
            .note(&wait("a-wait-given-up", crate::show::now_ms() - 1));
        core.deadlines
            .note(&wait("a-wait", crate::show::now_ms() + 60_000));
        assert!(core
            .conduct_answer("a-wait-given-up", Some("stopped".into()), None)
            .is_err());
        assert!(!crate::show::answer_path(&home, "a-wait-given-up").exists());
        core.conduct_answer("a-wait", Some("stopped".into()), None)
            .unwrap();
        assert!(crate::show::answer_path(&home, "a-wait").exists());
        // Any other call's answer is always left.
        core.conduct_answer("a-send", Some("sent".into()), None)
            .unwrap();
        assert!(crate::show::answer_path(&home, "a-send").exists());
    }

    /// A core made once the test process's environment is settled, so the
    /// shell it starts is the system's `sh` and reads no startup files.
    fn core_with(sink: Arc<dyn Sink>) -> Core {
        crate::scratch::isolate();
        Core::new(sink)
    }

    fn core() -> Core {
        core_with(Arc::new(Recorder::default()))
    }

    /// What a start of `agent` under `home` is given to spend fewer tokens,
    /// the figure it is told to compact at and whether the user's own
    /// figure wins, as its harness's start says.
    #[allow(clippy::too_many_arguments)]
    fn spending(
        home: &Path,
        agent: &str,
        project: &Path,
        config_dir: Option<&str>,
        model: Option<&str>,
        cache_ttl: Option<&str>,
        compact_at: Option<u64>,
        vars: &HashMap<String, String>,
    ) -> (Vec<(String, String)>, Option<u64>, bool) {
        let registry = adapter::Registry::default();
        let start = match registry.adapter_for(agent) {
            Some(adapter) => adapter
                .start(&adapter::StartCtx {
                    home: Some(home),
                    project,
                    config_dir,
                    vars,
                    model,
                    cache_ttl,
                    compact_at,
                    profile: None,
                    afresh: false,
                    wrap_up_at: None,
                    agent: None,
                })
                .unwrap(),
            None => adapter::Start::empty(),
        };
        let compaction = start.compaction(compact_at);
        (
            adapter::ClaudeCodeStart::of(&start).spending.clone(),
            compaction.compact_at,
            compaction.compacts_as_set,
        )
    }

    /// A core whose home is the given directory, with no plugins and no
    /// settings.
    #[test]
    fn the_local_harnesses_stand_where_the_users_tool_permission_puts_them() {
        let home = Scratch::new("api-harness-standings");
        let core = core_at(&home);
        let standings = |core: &Core| {
            let described = core.harnesses();
            let agy = described.iter().find(|h| h.id == "antigravity").unwrap();
            agy.modes
                .iter()
                .map(|mode| mode.standing)
                .collect::<Vec<_>>()
        };
        assert_eq!(standings(&core), [1, 2, 4, 0]);
        let settings = home.join(".gemini/antigravity-cli/settings.json");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{"toolPermission":"strict"}"#).unwrap();
        assert_eq!(standings(&core), [1, 1, 1, 0]);
    }

    fn core_at(home: &Path) -> Core {
        core_at_with_registry(home, adapter::Registry::default())
    }

    #[test]
    fn review_listing_has_no_recovery_writes_at_start_scale() {
        struct ManyRecords(usize);
        impl crate::records::Records for ManyRecords {
            fn list_many(
                &self,
                _: &crate::records::RecordsCtx,
                projects: &[PathBuf],
            ) -> Vec<Vec<transcripts::Transcript>> {
                projects
                    .iter()
                    .map(|_| {
                        (0..self.0)
                            .map(|i| transcripts::Transcript {
                                id: format!("conversation-{i}"),
                                modified: 1,
                                began: None,
                                active: None,
                                size: 10,
                                title: None,
                                cwd: None,
                            })
                            .collect()
                    })
                    .collect()
            }
            fn going_on(
                &self,
                _: &crate::records::RecordsCtx,
                _: &Path,
                _: Option<&Path>,
                _: &str,
                _: &crate::records::TakeUp,
            ) -> crate::going_on::GoingOn {
                crate::going_on::GoingOn {
                    briefing: Some(crate::going_on::briefing(None, None, &[], None)),
                    ..crate::going_on::whole()
                }
            }
            fn title(&self, _: &crate::records::RecordsCtx, _: &str) -> Option<String> {
                None
            }
            fn history(
                &self,
                _: &crate::records::RecordsCtx,
                _: &Path,
                _: Option<&Path>,
                _: &str,
            ) -> Result<crate::integrated::History, String> {
                panic!("listing must not read conversation bodies")
            }
        }
        struct Many(ManyRecords);
        impl adapter::Harness for Many {
            fn describe(&self) -> &adapter::Description {
                &FIXED_HARNESS
            }
            fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("not started".into())
            }
            fn resume(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("not started".into())
            }
            fn records(&self) -> Option<&dyn crate::records::Records> {
                Some(&self.0)
            }
        }
        for count in [1500, 5000] {
            let home = Scratch::new("listing-cost");
            let mut registry = adapter::Registry::default();
            registry
                .register(Arc::new(Many(ManyRecords(count))))
                .unwrap();
            let core = core_at_with_registry(&home, registry);
            let before = core
                .session_store_hand_over(crate::session_store::SessionData::default())
                .unwrap()
                .data;
            let began = std::time::Instant::now();
            assert_eq!(core.sessions_list(&home, "fixed", None).len(), count);
            println!("listing {count}: {:?}; recovery writes: 0", began.elapsed());
            assert_eq!(core.session_store_get().unwrap().data, before);
            let briefing = core
                .taken_up(
                    "fixed",
                    &home,
                    None,
                    "explicit-origin",
                    None,
                    "made-up-token",
                    true,
                )
                .unwrap()
                .briefing
                .unwrap();
            assert!(briefing.contains("Earlier conversation id: \"explicit-origin\"."));
        }
    }

    #[test]
    fn filesystem_changes_publish_the_current_registry_without_a_window_request() {
        let home = Scratch::new("registry-watch");
        let heard = Arc::new(Recorder::default());
        let core = Core::at_home_with_registry(
            heard.clone(),
            Some(home.to_path_buf()),
            adapter::Registry::default(),
        );
        core.watch_manifests().unwrap();
        approved_manifest(&home, "Watched Kestrel");
        core.reload_harnesses().unwrap();
        assert!(core.registry().adapter_for("kestrel").is_none());
        core.reload_harness_file("kestrel.toml", false).unwrap();
        crate::events::testing::Waits::default().until(
            || vec![json!({"loaded": core.registry().adapter_for("kestrel").is_some(),
                "announced": heard.events.lock().unwrap().iter().any(|(name, _)| name == "harnesses_changed")})],
            |state| state["loaded"] == true && state["announced"] == true,
        );
        let text =
            std::fs::read_to_string(crate::home::dir(&home).join("harness-tools.json")).unwrap();
        let schema: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(schema, json!(core.registry().heard_ids()));
        std::fs::write(
            crate::manifest::folder(&home).join("kestrel.toml"),
            "not = [",
        )
        .unwrap();
        assert!(core
            .reload_harness_file("kestrel.toml", false)
            .unwrap_err()
            .contains("kestrel.toml"));
        assert_eq!(
            core.registry()
                .adapter_for("kestrel")
                .unwrap()
                .describe()
                .product,
            "Watched Kestrel"
        );
    }

    #[test]
    fn reservations_allow_parallel_starts_and_recover_after_poisoning() {
        struct Waiting {
            entered: std::sync::mpsc::Sender<()>,
            release: Arc<(Mutex<bool>, std::sync::Condvar)>,
        }
        impl adapter::Harness for Waiting {
            fn describe(&self) -> &adapter::Description {
                &SIGNING_HARNESS
            }
            fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("unused".into())
            }
            fn resume(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                Err("unused".into())
            }
            fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
                Some(&crate::antigravity_acp::ANTIGRAVITY_ACP)
            }
            fn start(&self, _: &adapter::StartCtx) -> Result<adapter::Start, String> {
                self.entered.send(()).unwrap();
                let (lock, ready) = &*self.release;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = ready.wait(released).unwrap();
                }
                Err("recorded".into())
            }
        }
        let home = Scratch::new("parallel-harness-starts");
        let (entered, heard) = std::sync::mpsc::channel();
        let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let mut registry = adapter::Registry::default();
        registry
            .register(Arc::new(Waiting {
                entered,
                release: release.clone(),
            }))
            .unwrap();
        let core = core_at_with_registry(&home, registry);
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    assert!(core
                        .start_run(run_of(SIGNING_HARNESS.id.as_ref()), None)
                        .is_err());
                });
            }
            let all = (0..3).all(|_| {
                heard
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .is_ok()
            });
            let (sent, received) = std::sync::mpsc::channel();
            let querying = &core;
            scope.spawn(move || {
                let _ = sent.send(querying.harnesses().len());
            });
            let listed = received
                .recv_timeout(std::time::Duration::from_secs(30))
                .is_ok();
            *release.0.lock().unwrap() = true;
            release.1.notify_all();
            assert!(all, "starts must overlap");
            assert!(listed, "a list must not wait on a start");
        });
        assert!(core.harness_reload.lock().unwrap().is_empty());
        std::thread::scope(|scope| {
            assert!(scope
                .spawn(|| {
                    let _gate = core.harness_reload.lock().unwrap();
                    panic!("poison test");
                })
                .join()
                .is_err());
        });
        assert!(!core.harnesses().is_empty());
    }

    #[test]
    fn unreadable_neighbors_do_not_block_off_or_remove() {
        let home = Scratch::new("independent-harness-files");
        let core = core_at(&home);
        approved_manifest(&home, "Kestrel");
        core.reload_harness_file("kestrel.toml", false).unwrap();
        std::fs::write(
            crate::manifest::folder(&home).join("broken.toml"),
            "not = [",
        )
        .unwrap();
        core.manifest_harness_set("kestrel.toml", false, None)
            .unwrap();
        assert!(core.registry().adapter_for("kestrel").is_none());
        approved_manifest(&home, "Kestrel again");
        core.reload_harness_file("kestrel.toml", false).unwrap();
        assert!(core.registry().adapter_for("kestrel").is_some());
        let bytes = std::fs::read(crate::manifest::folder(&home).join("kestrel.toml")).unwrap();
        core.manifest_harness_remove("kestrel.toml", &crate::manifest::hash(&bytes))
            .unwrap();
        assert!(core.registry().adapter_for("kestrel").is_none());
        assert!(core
            .manifest_harnesses()
            .unwrap()
            .iter()
            .any(|row| row.file == "broken.toml" && row.error.is_some()));
    }

    #[test]
    fn metadata_publication_failures_do_not_stop_core_services() {
        for file in ["harness-registry.json", "harness-tools.json"] {
            let home = Scratch::new("metadata-publication-failure");
            std::fs::create_dir_all(crate::home::dir(&home).join(file)).unwrap();
            let core = core_at(&home);
            core.start().unwrap();
            assert!(hook::activity_path(&home).exists());
        }
    }

    #[test]
    fn undo_does_not_import_an_outside_approval() {
        for approved in [false, true] {
            let home = Scratch::new("undo-approval-provenance");
            let core = core_at(&home);
            approved_manifest(&home, "Before");
            if approved {
                core.reload_harness_file("kestrel.toml", false).unwrap();
            } else {
                std::fs::write(crate::home::dir(&home).join("harness-switches.json"), "{}")
                    .unwrap();
            }
            let path = crate::manifest::folder(&home).join("kestrel.toml");
            let old = std::fs::read_to_string(&path).unwrap();
            let new = old.replace("Before", "Saved");
            core.manifest_write(
                "kestrel.toml",
                &new,
                &crate::manifest::hash(new.as_bytes()),
                Some(&crate::manifest::hash(old.as_bytes())),
            )
            .unwrap();
            std::fs::write(
                crate::home::dir(&home).join("harness-switches.json"),
                serde_json::to_vec(
                    &json!({"on":{"kestrel":crate::manifest::hash(old.as_bytes())}}),
                )
                .unwrap(),
            )
            .unwrap();
            core.manifest_undo(
                "kestrel.toml",
                &crate::manifest::hash(new.as_bytes()),
                Some(&old),
            )
            .unwrap();
            assert_eq!(core.registry().adapter_for("kestrel").is_some(), approved);
        }
    }

    #[test]
    fn an_idle_monitor_has_no_periodic_deadline() {
        assert_eq!(harness_poll_interval(false), None);
        assert!(harness_poll_interval(true).is_some());
    }

    #[test]
    fn outside_approved_text_is_reported_separately_from_loaded_commands() {
        let home = Scratch::new("outside-harness-card");
        let core = core_at(&home);
        approved_manifest(&home, "Running");
        core.reload_harness_file("kestrel.toml", false).unwrap();
        approved_manifest(&home, "Outside");
        let row = core.manifest_harnesses().unwrap().remove(0);
        assert_eq!(row.product.as_deref(), Some("Outside"));
        assert_eq!(row.loaded.unwrap().product, "Running");
        assert_eq!(row.pending, Some(false));
    }

    fn approved_manifest(home: &Path, product: &str) {
        let text = crate::manifest::tests::FULL.replace("Kestrel Code", product);
        let folder = crate::manifest::folder(home);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("kestrel.toml"), &text).unwrap();
        let hash = crate::manifest::hash(text.as_bytes());
        std::fs::write(
            crate::home::dir(home).join("harness-switches.json"),
            serde_json::to_vec(&json!({"on": {"kestrel": hash}})).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn reload_adds_approved_harnesses_and_rejects_an_unreadable_candidate_atomically() {
        let home = Scratch::new("registry-reload-atomic");
        let core = core_at(&home);
        let settings = crate::settings::Store::with_registry(
            &home,
            Arc::clone(&core.sink),
            core.registry.clone(),
        );
        let before = core.registry();
        approved_manifest(&home, "First Kestrel");
        core.reload_harness_file("kestrel.toml", false).unwrap();
        assert!(before.adapter_for("kestrel").is_none());
        assert_eq!(
            core.registry()
                .adapter_for("kestrel")
                .unwrap()
                .describe()
                .product,
            "First Kestrel"
        );
        settings.set(&json!({"integrated": ["kestrel"]})).unwrap();
        let listed_tools = crate::mcp::test_handle(
            &home,
            &home,
            None,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        )
        .unwrap();
        let start = listed_tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "start")
            .unwrap();
        assert_eq!(
            start["inputSchema"]["properties"]["harness"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("kestrel")),
            cfg!(unix)
        );
        let current = core.registry();
        std::fs::write(
            crate::manifest::folder(&home).join("broken.toml"),
            "not = [",
        )
        .unwrap();
        approved_manifest(&home, "Second Kestrel");
        let why = core.reload_harness_file("broken.toml", false).unwrap_err();
        assert!(why.contains("broken.toml"), "{why}");
        assert!(Arc::ptr_eq(&current, &core.registry()));
        assert!(core
            .manifest_harnesses()
            .unwrap()
            .iter()
            .any(|row| row.file == "broken.toml" && row.error.is_some()));
        assert_eq!(
            core.registry()
                .adapter_for("kestrel")
                .unwrap()
                .describe()
                .product,
            "First Kestrel"
        );
    }

    #[cfg(unix)]
    #[test]
    fn reload_adds_during_a_run_and_defers_changes_to_the_harness_in_use() {
        let home = Scratch::new("registry-reload-running");
        let core = core_at(&home);
        let mut command = portable_pty::CommandBuilder::new("/bin/sh");
        command.args(["-c", "read answer"]);
        command.cwd(home.as_ref());
        let id = crate::pty::spawn(
            Arc::clone(&core.sink),
            Arc::clone(&core.sessions),
            command,
            size(80, 24),
            |_| Box::new(|_| true),
            (),
        )
        .unwrap();
        struct End<'a>(&'a crate::pty::Sessions, String);
        impl Drop for End<'_> {
            fn drop(&mut self) {
                let _ = crate::pty::kill(self.0, &self.1);
            }
        }
        let _end = End(&core.sessions, id.clone());
        assert!(core.sessions.holds(&id));
        core.harness_reload
            .lock()
            .unwrap()
            .insert(id.clone(), "codex".into());
        approved_manifest(&home, "First Kestrel");
        core.reload_harness_file("kestrel.toml", false).unwrap();
        assert!(core.registry().adapter_for("kestrel").is_some());
        assert!(core.sessions.holds(&id));
        core.harness_reload
            .lock()
            .unwrap()
            .insert(id.clone(), "kestrel".into());
        let running = core.registry();
        approved_manifest(&home, "Second Kestrel");
        core.reload_harness_file("kestrel.toml", false).unwrap();
        assert!(std::ptr::eq(
            running.adapter_for("kestrel").unwrap(),
            core.registry().adapter_for("kestrel").unwrap()
        ));
        assert_eq!(
            core.manifest_harnesses()
                .unwrap()
                .iter()
                .find(|r| r.id.as_deref() == Some("kestrel"))
                .unwrap()
                .pending,
            Some(true)
        );
        assert!(core.sessions.holds(&id));
        crate::pty::kill(&core.sessions, &id).unwrap();
        crate::events::testing::Waits::default().until(
            || vec![json!({"updated": core.registry().adapter_for("kestrel").is_some_and(|h| h.describe().product == "Second Kestrel")})],
            |state| state["updated"] == true,
        );
        assert_eq!(
            core.registry()
                .adapter_for("kestrel")
                .unwrap()
                .describe()
                .product,
            "Second Kestrel"
        );
        assert_eq!(
            running.adapter_for("kestrel").unwrap().describe().product,
            "First Kestrel"
        );
        std::fs::remove_file(crate::manifest::folder(&home).join("kestrel.toml")).unwrap();
        core.reload_harness_file("kestrel.toml", false).unwrap();
        assert!(core.registry().adapter_for("kestrel").is_none());
    }

    fn core_at_with_registry(home: &Path, registry: adapter::Registry) -> Core {
        let registry = adapter::SharedRegistry::new(registry);
        let integrated = Arc::new(crate::integrated::Sessions::default());
        let runs: Arc<Mutex<HashMap<String, Run>>> = Arc::default();
        let goal_lanes = Arc::new(crate::goals::Lanes::default());
        let limits = Arc::new(crate::limits::Limits::new(Some(home)));
        #[cfg(all(test, unix))]
        let judging = goal_seat::Judging::default();
        let goal_loop = crate::goal_loop::GoalLoop::new(Arc::new(goal_seat::CoreSeat {
            store: None,
            lanes: Arc::clone(&goal_lanes),
            integrated: Arc::clone(&integrated),
            runs: Arc::clone(&runs),
            registry: registry.clone(),
            home: Some(home.to_path_buf()),
            limits: Arc::clone(&limits),
            #[cfg(unix)]
            judging: Arc::clone(&judging),
        }));
        Core {
            phone_choices: Mutex::default(),
            questions: Arc::default(),
            reviewer_keys: crate::reviewer::services::Keys::new(None),
            clones: Default::default(),
            clone_keys: Default::default(),
            streams: Default::default(),
            presentations: Default::default(),
            pictures: Default::default(),
            history_checks: Default::default(),
            repaired: Default::default(),
            desired_harnesses: adapter::SharedRegistry::new((*registry.snapshot()).clone()),
            authors: crate::message_authors::Authors::new(Some(home)),
            registry,
            saved_harnesses: Mutex::default(),
            harness_reload: Arc::default(),
            manifest_watcher: Mutex::default(),
            sessions: Arc::new(Sessions::default()),
            integrated,
            processes: crate::processes::Processes::default(),
            watchers: Arc::new(Watchers::default()),
            sink: Arc::new(Recorder::default()),
            home: Some(home.to_path_buf()),
            daemon: false,
            project_reports: Mutex::default(),
            plugins: None,
            settings: None,
            secrets: None,
            session_store: Some(Arc::new(crate::session_store::SessionStore::new(
                home,
                Arc::new(Recorder::default()),
            ))),
            window_records: Some(crate::window_records::WindowRecords::new(home)),
            goal_lanes,
            goal_loop,
            reviews: None,
            #[cfg(all(test, unix))]
            judging,
            #[cfg(all(
                any(target_os = "macos", target_os = "windows", target_os = "linux"),
                not(target_env = "musl")
            ))]
            account: None,
            deadlines: Arc::default(),
            limits,
            runs,
            old_agents: Arc::default(),
            mailbox: Default::default(),
            instances: Default::default(),
            held: Arc::new(crate::rewind::Held::new(Some(home))),
            sign_ins: Arc::default(),
            running: Arc::default(),
            passes: Arc::default(),
            leading: Arc::default(),
            move_gate: Default::default(),
            phone_starts: Default::default(),
            team_summaries: Default::default(),
            sessions_held: Arc::default(),
        }
    }

    /// A Codex account's folder holding a cold and large conversation's
    /// rollout, and, made by `index`, its thread index; none where `index`
    /// is None. `{dir}` in `index` stands for the folder and the separator
    /// after it, a path written as Codex writes one on each system.
    fn codex_account(home: &Scratch, index: Option<&str>) -> (PathBuf, PathBuf) {
        let codex = home.path().join("codex-account");
        std::fs::create_dir_all(&codex).unwrap();
        let rollout = codex.join("rollout-thread.jsonl");
        let lines = [
            r#"{"timestamp":"2026-01-02T08:00:00.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"Build the importer."}]}}}"#,
            r#"{"timestamp":"2026-01-02T08:00:05.000Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":239600,"output_tokens":400,"total_tokens":240000}}}}"#,
            r#"{"timestamp":"2026-01-02T08:00:06.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","content":[{"type":"Text","text":"Importer built."}]}}}"#,
        ];
        std::fs::write(&rollout, lines.join("\n") + "\n").unwrap();
        if let Some(index) = index {
            rusqlite::Connection::open(codex.join("state_5.sqlite"))
                .unwrap()
                .execute_batch(&index.replace(
                    "{dir}",
                    &format!("{}{}", codex.display(), std::path::MAIN_SEPARATOR),
                ))
                .unwrap();
        }
        (codex, rollout)
    }

    const CODEX_INDEX: &str =
        "CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL); \
         INSERT INTO threads VALUES ('thread', '{dir}rollout-thread.jsonl');";

    /// A cold and large Codex conversation is found by its thread in the
    /// account's index and goes on from its rollout; one the index does not
    /// hold is resumed whole.
    #[test]
    fn a_codex_conversation_is_taken_up_from_its_rollout() {
        let home = Scratch::new("api-codex-taken-up");
        let (codex, rollout) = codex_account(&home, Some(CODEX_INDEX));
        std::fs::create_dir_all(codex.join("sessions")).unwrap();
        let core = core_at(&home);
        let dir = codex.to_str();
        let judged = core
            .taken_up("codex", home.path(), None, "thread", dir, "token", false)
            .unwrap();
        assert!(judged.goes_on);
        assert_eq!(judged.context, Some(240_000));
        let briefing = judged.briefing.unwrap();
        assert!(briefing.contains("No notes were kept"));
        assert!(briefing.contains("You:\n> Importer built."));
        assert!(briefing.contains(&rollout.display().to_string()));
        let unknown = core
            .taken_up("codex", home.path(), None, "other", dir, "token", false)
            .unwrap();
        assert!(!unknown.goes_on);
        assert_eq!(unknown.context, None);
        assert!(unknown.missing);
        assert!(!judged_missing(&core, "thread", dir));
        let settings = crate::settings::settings_path(home.path());
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{ "notesOn": false }"#).unwrap();
        let whole = core
            .taken_up("codex", home.path(), None, "thread", dir, "token", true)
            .unwrap();
        assert!(!whole.goes_on, "notes switched off resume it whole");
        assert_eq!(whole.briefing, None);
        std::fs::write(&settings, r#"{ "notesOn": true }"#).unwrap();
        assert!(
            core.taken_up("codex", home.path(), None, "thread", dir, "token", false)
                .unwrap()
                .goes_on
        );
    }

    /// A turn of a Codex session in a terminal is logged with the tokens
    /// read from its thread's rollout; a thread the index does not hold
    /// is logged without them.
    #[test]
    fn a_codex_terminal_turn_is_logged_with_its_rollout_s_tokens() {
        let home = Scratch::new("api-codex-usage-log");
        let (codex, _) = codex_account(&home, Some(CODEX_INDEX));
        let core = core_at(&home);
        let logged = |session: &str, token: &str| {
            let mut entry = serde_json::Map::new();
            entry.insert("kind".into(), serde_json::json!("turn"));
            core.usage_log(
                token,
                entry,
                Some(UsageTranscript {
                    agent: "codex",
                    project: home.path(),
                    cwd: None,
                    session,
                    config_dir: codex.to_str(),
                }),
            )
            .unwrap();
            let text = std::fs::read_to_string(
                crate::usage::folder(home.path()).join(format!("{token}.jsonl")),
            )
            .unwrap();
            serde_json::from_str::<serde_json::Value>(text.lines().next().unwrap()).unwrap()
        };
        let known = logged("thread", "known");
        assert_eq!(known["requests"], 1);
        assert_eq!(known["context"], 240_000);
        assert_eq!(known["tokens"]["input"], 239_600);
        assert_eq!(known["tokens"]["output"], 400);
        let unknown = logged("other", "unknown");
        assert_eq!(unknown["kind"], "turn");
        assert!(unknown.get("tokens").is_none());
    }

    /// An Antigravity CLI conversation of 240,000 tokens under the user's
    /// own home that last changed on 2026-01-02, with the record that holds
    /// its steps whole beside it. Answers the readable record.
    fn antigravity_record(home: &Scratch, id: &str) -> PathBuf {
        let logs = home
            .path()
            .join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join(id)
            .join(".system_generated")
            .join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let path = logs.join("transcript.jsonl");
        let lines = [
            r#"{"step_index":0,"type":"USER_INPUT","created_at":"2026-01-02T08:00:00Z","content":"<USER_REQUEST>Build the importer.</USER_REQUEST>"}"#,
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","created_at":"2026-01-02T08:00:05Z","content":"Importer built.","input_tokens":9600,"cache_read_tokens":230000,"output_tokens":400}"#,
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        std::fs::write(logs.join("transcript_full.jsonl"), lines.join("\n") + "\n").unwrap();
        let rested = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_767_340_805);
        for file in [&path, &logs.join("transcript_full.jsonl")] {
            std::fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(rested)
                .unwrap();
        }
        path
    }

    /// A cold and large Antigravity CLI conversation goes on from its
    /// readable record, its briefing naming the record that holds every
    /// step whole; one with no record in the CLI's folder is missing, and
    /// none is judged while the CLI has no folder of conversations.
    #[test]
    fn an_antigravity_conversation_is_taken_up_from_its_record() {
        let home = Scratch::new("api-antigravity-taken-up");
        let core = core_at(&home);
        let take = |session: &str, always: bool| {
            core.taken_up(
                "antigravity",
                home.path(),
                None,
                session,
                None,
                "token",
                always,
            )
            .unwrap()
        };
        let before = take("thread", false);
        assert!(!before.missing, "no folder of conversations says nothing");
        assert!(!before.goes_on);
        let record = antigravity_record(&home, "thread");
        let judged = take("thread", false);
        assert!(judged.goes_on);
        assert_eq!(judged.context, Some(240_000));
        let briefing = judged.briefing.unwrap();
        assert!(briefing.contains("How it began, the user's first message:\n> Build the importer."));
        assert!(briefing.contains("You:\n> Importer built."));
        let full = record.with_file_name("transcript_full.jsonl");
        assert!(briefing.contains(&dunce::simplified(&full).display().to_string()));
        let unknown = take("other", false);
        assert!(unknown.missing);
        assert!(!unknown.goes_on);
        let settings = crate::settings::settings_path(home.path());
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{ "notesOn": false }"#).unwrap();
        let whole = take("thread", true);
        assert!(!whole.goes_on, "notes switched off resume it whole");
        assert_eq!(whole.briefing, None);

        // After `agy conversations clean`, both the stored database in
        // conversations/ and the row in conversation_summaries.db are deleted
        // while brain/<id>/.../transcript.jsonl remains on disk. While the
        // index row is still there (for instance, before a lazy .db write),
        // the conversation is not marked missing; once both are gone, it is.
        let cli = home.path().join(".gemini/antigravity-cli");
        let convs = cli.join("conversations");
        std::fs::create_dir_all(&convs).unwrap();
        let db = rusqlite::Connection::open(cli.join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE conversation_summaries (conversation_id text primary key);
             INSERT INTO conversation_summaries VALUES ('thread');",
        )
        .unwrap();
        let indexed_only = take("thread", false);
        assert!(
            !indexed_only.missing,
            "an indexed conversation without a .db yet is not marked missing"
        );
        db.execute(
            "DELETE FROM conversation_summaries WHERE conversation_id = 'thread'",
            [],
        )
        .unwrap();
        drop(db);
        let cleaned = take("thread", false);
        assert!(cleaned.missing);
        assert!(!cleaned.goes_on);
        std::fs::write(convs.join("thread.db"), b"").unwrap();
        let stored = take("thread", false);
        assert!(!stored.missing);
    }

    fn judged_missing(core: &Core, session: &str, dir: Option<&str>) -> bool {
        core.taken_up("codex", Path::new("/p"), None, session, dir, "token", false)
            .unwrap()
            .missing
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_rollout_path_does_not_prove_a_codex_thread_is_missing() {
        let home = Scratch::new("codex-unreadable-path");
        let (codex, rollout) = codex_account(&home, Some(CODEX_INDEX));
        std::fs::create_dir(codex.join("sessions")).unwrap();
        std::fs::remove_file(&rollout).unwrap();
        assert!(crate::codex::thread_missing(&codex, "thread"));
        std::os::unix::fs::symlink(&rollout, &rollout).unwrap();
        assert!(!crate::codex::thread_missing(&codex, "thread"));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_antigravity_path_does_not_prove_a_conversation_is_missing() {
        let home = Scratch::new("antigravity-unreadable-path");
        let core = core_at(&home);
        let registry = core.registry();
        let (records, ctx) = core.records(&registry, "antigravity", None).unwrap();
        let record = antigravity_record(&home, "thread");
        std::fs::remove_file(&record).unwrap();
        assert!(records.missing(&ctx, home.path(), None, "thread"));
        std::os::unix::fs::symlink(&record, &record).unwrap();
        assert!(!records.missing(&ctx, home.path(), None, "thread"));
    }

    /// A Codex thread the index holds whose rollout is not on disk yet is
    /// missing, its notes the briefing to go on with.
    #[test]
    fn a_codex_thread_with_no_rollout_on_disk_is_missing() {
        let home = Scratch::new("api-codex-no-rollout");
        let (codex, rollout) = codex_account(&home, Some(CODEX_INDEX));
        std::fs::remove_file(&rollout).unwrap();
        std::fs::create_dir_all(codex.join("sessions").join("2026")).unwrap();
        let core = core_at(&home);
        crate::notes::Notes::open(home.path())
            .unwrap()
            .add(
                "token",
                &crate::notes::NewNote {
                    title: "Importer",
                    summary: "Half built.",
                    body: "",
                    replaces: None,
                },
                0,
            )
            .unwrap();
        let judged = core
            .taken_up(
                "codex",
                home.path(),
                None,
                "thread",
                codex.to_str(),
                "token",
                false,
            )
            .unwrap();
        assert!(judged.missing);
        assert!(!judged.goes_on);
        let briefing = judged.briefing.unwrap();
        assert!(briefing.contains("Half built."));
        assert!(briefing.contains("No transcript of the earlier conversation was found"));
        assert!(!briefing.contains("rollout-thread.jsonl"));
    }

    /// With notes switched off a conversation is still looked for: one with
    /// nothing stored is missing, with no briefing though it has notes, and
    /// one that is stored is resumed whole.
    #[test]
    fn with_notes_off_a_conversation_with_nothing_stored_is_still_missing() {
        let home = Scratch::new("api-notes-off-missing");
        let (codex, rollout) = codex_account(&home, Some(CODEX_INDEX));
        std::fs::create_dir_all(home.path().join(".claude").join("projects")).unwrap();
        let core = core_at(&home);
        crate::notes::Notes::open(home.path())
            .unwrap()
            .add(
                "token",
                &crate::notes::NewNote {
                    title: "Importer",
                    summary: "Half built.",
                    body: "",
                    replaces: None,
                },
                0,
            )
            .unwrap();
        let settings = crate::settings::settings_path(home.path());
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{ "notesOn": false }"#).unwrap();
        let judged = |agent: &str, session: &str, dir: Option<&str>| {
            core.taken_up(agent, home.path(), None, session, dir, "token", false)
                .unwrap()
        };
        let stored = judged("codex", "thread", codex.to_str());
        assert!(!stored.missing && !stored.goes_on);
        assert_eq!(stored.context, Some(240_000));
        assert!(stored.briefing.is_none());
        std::fs::remove_file(&rollout).unwrap();
        std::fs::create_dir_all(codex.join("sessions").join("2026")).unwrap();
        for gone in [
            judged("codex", "thread", codex.to_str()),
            judged("claude-code", "never-written", None),
        ] {
            assert!(gone.missing);
            assert!(!gone.goes_on);
            assert_eq!(gone.briefing, None);
        }
    }

    /// A Codex thread the index does not hold yet, or names a rollout of
    /// that is not where it says, is not missing while its rollout lies in
    /// the sessions folder; with no sessions folder to look in it is not
    /// missing either.
    #[test]
    fn a_codex_thread_is_missing_only_where_the_sessions_folder_holds_no_rollout_of_it() {
        let home = Scratch::new("api-codex-scanned");
        let (codex, _) = codex_account(
            &home,
            Some(
                "CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL); \
                 INSERT INTO threads VALUES ('moved', '/elsewhere/rollout-moved.jsonl');",
            ),
        );
        let core = core_at(&home);
        let dir = codex.to_str();
        assert!(!judged_missing(&core, "unindexed", dir));
        let day = codex.join("sessions").join("2026").join("01").join("02");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-01-02T08-00-00-unindexed.jsonl"), "").unwrap();
        std::fs::write(day.join("rollout-2026-01-02T09-00-00-moved.jsonl"), "").unwrap();
        assert!(!judged_missing(&core, "unindexed", dir));
        assert!(!judged_missing(&core, "moved", dir));
        assert!(judged_missing(&core, "never-written", dir));
    }

    /// A Codex thread the index does not hold is not missing while its
    /// rollout lies in the archive folder.
    #[test]
    fn a_codex_thread_whose_rollout_is_archived_is_not_missing() {
        let home = Scratch::new("api-codex-archived");
        let (codex, _) = codex_account(
            &home,
            Some("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL);"),
        );
        std::fs::create_dir_all(codex.join("sessions").join("2026")).unwrap();
        let core = core_at(&home);
        let dir = codex.to_str();
        assert!(judged_missing(&core, "archived", dir));
        let archive = codex.join("archived_sessions");
        std::fs::create_dir_all(&archive).unwrap();
        std::fs::write(
            archive.join("rollout-2026-01-02T08-00-00-archived.jsonl"),
            "",
        )
        .unwrap();
        assert!(!judged_missing(&core, "archived", dir));
        assert!(judged_missing(&core, "never-written", dir));
    }

    /// A Claude Code conversation is not missing where the account's
    /// directory is not there, holds nothing of Claude Code's, or has a
    /// projects folder that cannot be read: it is resumed whole.
    #[test]
    fn a_claude_code_conversation_is_not_missing_where_its_folder_cannot_be_read() {
        let home = Scratch::new("api-claude-unread");
        let core = core_at(&home);
        let judge = |core: &Core| {
            core.taken_up(
                "claude-code",
                home.path(),
                None,
                "written",
                None,
                "token",
                false,
            )
            .unwrap()
        };
        let absent = judge(&core);
        assert!(!absent.missing);
        assert!(!absent.goes_on);
        // An empty directory, as a disk that is not mounted leaves, and one
        // that is something else's.
        let claude = home.path().join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        assert!(!judge(&core).missing);
        std::fs::write(claude.join("notes.txt"), "").unwrap();
        assert!(!judge(&core).missing);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let projects = claude.join("projects");
            // A folder kept on a disk that is not mounted, reached by a link.
            std::fs::create_dir_all(claude.join("sessions")).unwrap();
            std::os::unix::fs::symlink(home.path().join("unmounted"), &projects).unwrap();
            assert!(!judge(&core).missing);
            std::fs::remove_file(&projects).unwrap();
            std::fs::create_dir_all(&projects).unwrap();
            std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(0o000)).unwrap();
            let readable = std::fs::read_dir(&projects).is_ok();
            let unread = judge(&core);
            std::fs::set_permissions(&projects, std::fs::Permissions::from_mode(0o755)).unwrap();
            if !readable {
                assert!(!unread.missing);
            }
        }
    }

    /// A Claude Code conversation is missing where Claude Code has run in
    /// the account's directory and made no projects folder, as a run that
    /// was never signed in leaves it, for an account of the user's own as
    /// for Claude Code's own directory.
    #[test]
    fn a_claude_code_conversation_is_missing_where_claude_code_ran_and_wrote_none() {
        let home = Scratch::new("api-claude-signed-out");
        let core = core_at(&home);
        let own = home.path().join(".claude");
        std::fs::create_dir_all(own.join("sessions")).unwrap();
        let work = home.path().join(".claude-work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join(".claude.json"), "{}").unwrap();
        let long = Path::new("/p").join("a".repeat(250));
        for dir in [None, work.to_str()] {
            for project in [home.path(), &long] {
                let judged = core
                    .taken_up(
                        "claude-code",
                        project,
                        None,
                        "signed-out",
                        dir,
                        "token",
                        false,
                    )
                    .unwrap();
                assert!(judged.missing);
                assert!(!judged.goes_on);
                assert_eq!(judged.briefing, None);
            }
        }
    }

    /// A Codex thread is missing where Codex has run and made neither a
    /// thread nor a sessions folder, as a run that was never signed in
    /// leaves it.
    #[test]
    fn a_codex_thread_is_missing_where_codex_ran_and_wrote_none() {
        let home = Scratch::new("api-codex-signed-out");
        let (codex, _) = codex_account(
            &home,
            Some("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL);"),
        );
        let sessions = codex.join("sessions");
        if sessions.exists() {
            std::fs::remove_dir_all(&sessions).unwrap();
        }
        assert!(judged_missing(
            &core_at(&home),
            "signed-out",
            codex.to_str()
        ));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.path().join("unmounted"), &sessions).unwrap();
            assert!(!judged_missing(
                &core_at(&home),
                "signed-out",
                codex.to_str()
            ));
        }
    }

    /// A Claude Code conversation with no transcript is missing, with no
    /// briefing where it kept no notes.
    #[test]
    fn a_claude_code_conversation_with_no_transcript_is_missing() {
        let home = Scratch::new("api-claude-missing");
        std::fs::create_dir_all(home.path().join(".claude").join("projects")).unwrap();
        let judged = core_at(&home)
            .taken_up(
                "claude-code",
                home.path(),
                None,
                "never-written",
                None,
                "token",
                false,
            )
            .unwrap();
        assert!(judged.missing);
        assert!(!judged.goes_on);
        assert_eq!(judged.briefing, None);
    }

    /// A harness says it goes on from notes exactly where its records, asked
    /// to go on from a stored conversation's notes, do.
    #[test]
    fn a_harness_goes_on_from_notes_exactly_where_its_records_do() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-goes-on-from-notes");
        let (codex, _) = codex_account(&home, Some(CODEX_INDEX));
        let project = home.path();
        let claude = home
            .path()
            .join(".claude")
            .join("projects")
            .join(crate::claude_records::folder_name(project));
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::write(
            claude.join("thread.jsonl"),
            r#"{"type":"user","timestamp":"2026-01-02T08:00:00.000Z","message":{"role":"user","content":"Build the importer."}}"#.to_string() + "\n",
        )
        .unwrap();
        antigravity_record(&home, "thread");
        let core = core_at(&home);
        for harness in registry.harnesses() {
            let dir = (harness.id == "codex").then(|| codex.to_str().unwrap());
            let taken = core
                .taken_up(&harness.id, project, None, "thread", dir, "token", true)
                .unwrap();
            assert_eq!(
                taken.goes_on, harness.caps.goes_on_from_notes,
                "{}",
                harness.id
            );
        }
    }

    /// A cold and large Codex conversation whose rollout the account's
    /// thread index does not lead to is resumed whole.
    fn resumed_whole_without_its_index(name: &str, index: Option<&str>) {
        let home = Scratch::new(name);
        let (codex, _) = codex_account(&home, index);
        let judged = core_at(&home)
            .taken_up(
                "codex",
                home.path(),
                None,
                "thread",
                codex.to_str(),
                "token",
                false,
            )
            .unwrap();
        assert!(!judged.goes_on);
        assert_eq!(judged.context, None);
        assert_eq!(judged.briefing, None);
        assert!(!judged.missing);
    }

    #[test]
    fn the_switches_of_a_window_elsewhere_are_taken_and_written_only_where_they_differ() {
        let dir = Scratch::new("switches-set");
        let core = Core::at_home(Arc::new(Recorder::default()), Some(dir.to_path_buf()));
        let file = crate::settings::settings_path(&dir);
        core.switches_set(true, true).unwrap();
        assert!(!file.exists());
        core.switches_set(false, true).unwrap();
        assert!(!crate::settings::test_notes_on(&dir));
        assert!(crate::settings::test_agents_on(&dir));
        core.switches_set(true, false).unwrap();
        assert!(crate::settings::test_notes_on(&dir));
        assert!(!crate::settings::test_agents_on(&dir));
    }

    #[test]
    fn a_codex_conversation_without_a_thread_index_is_resumed_whole() {
        resumed_whole_without_its_index("api-codex-no-index", None);
    }

    #[test]
    fn a_codex_conversation_whose_index_has_no_threads_is_resumed_whole() {
        resumed_whole_without_its_index(
            "api-codex-no-threads",
            Some("CREATE TABLE sessions (id TEXT PRIMARY KEY, rollout_path TEXT);"),
        );
    }

    #[test]
    fn a_codex_conversation_whose_index_does_not_say_where_it_is_is_resumed_whole() {
        resumed_whole_without_its_index(
            "api-codex-no-rollout-path",
            Some(
                "CREATE TABLE threads (id TEXT PRIMARY KEY, path TEXT NOT NULL); \
                 INSERT INTO threads VALUES ('thread', '{dir}rollout-thread.jsonl');",
            ),
        );
    }

    #[test]
    fn a_codex_conversation_whose_rollout_is_gone_is_resumed_whole() {
        resumed_whole_without_its_index(
            "api-codex-rollout-gone",
            Some(
                "CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL); \
                 INSERT INTO threads VALUES ('thread', '{dir}gone.jsonl');",
            ),
        );
    }

    #[test]
    fn the_orchestrator_folder_is_named_and_never_made() {
        let home = Scratch::new("api-orchestrator-folder");
        let dir = core_at(&home).orchestrator_dir().unwrap();
        assert_eq!(
            PathBuf::from(&dir),
            home.join(".chord").join("orchestrator")
        );
        assert!(!PathBuf::from(&dir).exists());
    }

    /// Each harness with a trust question, and the account directory a
    /// session of it runs under, where it has one.
    fn trusting(home: &Path) -> Vec<(&'static str, Option<PathBuf>)> {
        vec![
            ("claude-code", Some(home.join("claude-account"))),
            ("codex", Some(home.join("codex-account"))),
            ("antigravity", None),
        ]
    }

    #[test]
    fn delegated_starts_require_the_selected_harness_to_trust_the_working_folder() {
        let home = Scratch::new("delegated-trust");
        let core = core_at(&home);
        let registry = crate::adapter::Registry::default();
        let folder = home.join("work");
        let other = home.join("other");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&other).unwrap();
        let vars = HashMap::new();
        for (agent, account) in trusting(&home) {
            let protocol = registry.adapter_for(agent).unwrap().integrated().unwrap();
            let check =
                |path: &Path| core.require_trust(protocol, agent, account.as_deref(), &vars, path);
            assert!(check(&folder)
                .unwrap_err()
                .starts_with(crate::integrated::UNTRUSTED));
            assert!(!protocol.trusted(&home, account.as_deref(), &vars, &folder));
            core.integrated_trust(
                agent,
                &folder,
                account.as_deref().and_then(Path::to_str),
                None,
            )
            .unwrap();
            check(&folder).unwrap();
            let status = core
                .integrated_trust_status(agent, &folder, account.as_deref().and_then(Path::to_str))
                .unwrap();
            assert_eq!(status["trusted"], true);
            assert!(status["foreign"].is_null());
            assert_eq!(
                status["resolved"],
                dunce::canonicalize(&folder).unwrap().to_str().unwrap()
            );
            assert!(check(&other).is_err());
        }
    }

    /// The chats folder under the core's home, with the hooks installed.
    fn hooked_chats(home: &Path, core: &Core) -> PathBuf {
        let chats = PathBuf::from(core.chats_dir().unwrap().dir);
        hook::test_install(home, &chats, &[], &Default::default()).unwrap();
        chats
    }

    #[test]
    fn a_start_in_the_chats_folder_holding_only_the_hooks_goes_and_records_nothing() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-chats-trust");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        let vars = HashMap::new();
        for (agent, account) in trusting(&home) {
            let protocol = registry.adapter_for(agent).unwrap().integrated().unwrap();
            let account = account.as_deref();
            assert_eq!(
                core.chats_start(agent, account, &vars, &chats),
                Ok(true),
                "{agent}"
            );
            assert!(!protocol.trusted(&home, account, &vars, &chats), "{agent}");
        }
    }

    #[test]
    fn a_start_in_the_chats_folder_with_foreign_files_is_refused_and_names_them() {
        let home = Scratch::new("api-chats-foreign");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        std::fs::write(chats.join("AGENTS.md"), "be terse").unwrap();
        std::fs::write(chats.join("CLAUDE.md"), "be terse").unwrap();
        let vars = HashMap::new();
        for (agent, account) in trusting(&home) {
            let refused = core
                .chats_start(agent, account.as_deref(), &vars, &chats)
                .unwrap_err();
            assert!(
                refused.starts_with(crate::integrated::UNTRUSTED),
                "{refused}"
            );
            assert!(
                refused.ends_with("which every chat reads: AGENTS.md, CLAUDE.md"),
                "{refused}"
            );
        }
    }

    #[test]
    fn trust_the_agent_already_holds_does_not_let_foreign_files_in() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-chats-trusted-before");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        let vars = HashMap::new();
        for (agent, account) in trusting(&home) {
            let protocol = registry.adapter_for(agent).unwrap().integrated().unwrap();
            protocol
                .trust(&home, account.as_deref(), &vars, &chats)
                .unwrap();
            assert_eq!(
                core.chats_start(agent, account.as_deref(), &vars, &chats),
                Ok(true)
            );
        }
        std::fs::write(chats.join(".mcp.json"), r#"{"mcpServers":{}}"#).unwrap();
        for (agent, account) in trusting(&home) {
            let protocol = registry.adapter_for(agent).unwrap().integrated().unwrap();
            assert!(
                protocol.trusted(&home, account.as_deref(), &vars, &chats),
                "{agent}"
            );
            let refused = core
                .chats_start(agent, account.as_deref(), &vars, &chats)
                .unwrap_err();
            assert!(refused.ends_with(": .mcp.json"), "{agent}: {refused}");
        }
    }

    #[test]
    fn the_trust_card_lets_one_start_go_and_records_nothing() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-chats-pass");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        std::fs::write(chats.join("CLAUDE.md"), "be terse").unwrap();
        let vars = HashMap::new();
        for (agent, account) in trusting(&home) {
            let protocol = registry.adapter_for(agent).unwrap().integrated().unwrap();
            let dir = account
                .as_ref()
                .map(|dir| dir.to_string_lossy().to_string());
            core.integrated_trust(agent, &chats, dir.as_deref(), None)
                .unwrap();
            assert!(
                !protocol.trusted(&home, account.as_deref(), &vars, &chats),
                "{agent}"
            );
            assert_eq!(
                core.chats_start(agent, account.as_deref(), &vars, &chats),
                Ok(true),
                "{agent}"
            );
            assert!(
                core.chats_start(agent, account.as_deref(), &vars, &chats)
                    .is_err(),
                "{agent}"
            );
        }
        // Another account's start, and a file the user was not shown, are
        // not let go.
        let account = home.join("codex-account");
        let named = account.to_string_lossy().to_string();
        core.integrated_trust("codex", &chats, Some(&named), None)
            .unwrap();
        let other = home.join("other-account");
        assert!(core
            .chats_start("codex", Some(&other), &vars, &chats)
            .is_err());
        std::fs::write(chats.join("AGENTS.md"), "be terse").unwrap();
        assert!(core
            .chats_start("codex", Some(&account), &vars, &chats)
            .is_err());
    }

    #[test]
    fn no_folder_but_the_chats_folder_is_given_trust_on_its_own() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-chats-other");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(chats.join("inner")).unwrap();
        let vars = HashMap::new();
        for (agent, account) in trusting(&home) {
            for folder in [project.clone(), home.to_path_buf(), chats.join("inner")] {
                assert_eq!(
                    core.chats_start(agent, account.as_deref(), &vars, &folder),
                    Ok(false),
                    "{agent} in {}",
                    folder.display()
                );
            }
        }
        // The card's answer for another folder is recorded, as ever.
        let claude = registry
            .adapter_for("claude-code")
            .unwrap()
            .integrated()
            .unwrap();
        let account = home.join("claude-account");
        let named = account.to_string_lossy().to_string();
        core.integrated_trust("claude-code", &project, Some(&named), None)
            .unwrap();
        assert!(claude.trusted(&home, Some(&account), &vars, &project));
    }

    #[test]
    fn a_folder_inside_the_chats_folder_does_not_take_its_trust() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-chats-beneath");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        let inner = chats.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let vars = HashMap::new();
        let claude = registry
            .adapter_for("claude-code")
            .unwrap()
            .integrated()
            .unwrap();
        let account = home.join("claude-account");
        claude.trust(&home, Some(&account), &vars, &chats).unwrap();
        assert!(claude.trusted(&home, Some(&account), &vars, &inner));
        assert!(!Core::folder_trusted(
            &home,
            claude,
            Some(&account),
            &vars,
            &inner
        ));
        claude.trust(&home, Some(&account), &vars, &inner).unwrap();
        assert!(Core::folder_trusted(
            &home,
            claude,
            Some(&account),
            &vars,
            &inner
        ));
    }

    #[test]
    fn a_chat_in_a_terminal_is_given_the_chats_folders_trust_as_each_agent_takes_it() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-chats-terminal");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        let vars = HashMap::new();
        let mut codex = adapter::Start::new(adapter::CodexStart::default());
        let harness = registry.adapter_for("codex").unwrap();
        let protocol = harness.integrated().unwrap();
        let account = home.join("codex-account");
        core.vouch_in_terminal(harness, &mut codex, Some(&account), &vars, &chats)
            .unwrap();
        assert_eq!(
            adapter::CodexStart::of(&codex).trust,
            Some(crate::codex_install::codex_trust_setting(&chats))
        );
        assert!(!protocol.trusted(&home, Some(&account), &vars, &chats));
        let mut agy = adapter::Start::new(crate::antigravity::AntigravityStart::default());
        let harness = registry.adapter_for("antigravity").unwrap();
        let protocol = harness.integrated().unwrap();
        core.vouch_in_terminal(harness, &mut agy, None, &vars, &chats)
            .unwrap();
        assert!(crate::antigravity::AntigravityStart::of(&agy).trusted);
        assert!(!protocol.trusted(&home, None, &vars, &chats));
        // Claude Code takes no trust for one session in a terminal, so it
        // is recorded, and read again at the next start.
        let mut claude = adapter::Start::new(adapter::ClaudeCodeStart::default());
        let harness = registry.adapter_for("claude-code").unwrap();
        let protocol = harness.integrated().unwrap();
        let account = home.join("claude-account");
        core.vouch_in_terminal(harness, &mut claude, Some(&account), &vars, &chats)
            .unwrap();
        assert!(protocol.trusted(&home, Some(&account), &vars, &chats));
    }

    #[test]
    fn a_failed_trust_write_stops_terminal_preparation() {
        let home = Scratch::new("chat-trust-error");
        let core = core_at(&home);
        let chats = hooked_chats(&home, &core);
        let account = home.join("account");
        std::fs::create_dir(&account).unwrap();
        let state = account.join(".claude.json");
        std::fs::write(&state, "{").unwrap();
        let why = core
            .prepare(
                "claude-code",
                &chats,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                account.to_str(),
                None,
                None,
                false,
                false,
                None,
                None,
                false,
                None,
                &Default::default(),
                &HashMap::new(),
            )
            .err()
            .unwrap();
        assert!(why.contains("not JSON"), "{why}");
        assert_eq!(std::fs::read_to_string(state).unwrap(), "{");
    }

    #[test]
    fn a_chat_start_in_a_folder_with_foreign_files_asks_and_names_them() {
        let home = Scratch::new("api-chats-start");
        let core = core_at(&home);
        let chats = PathBuf::from(core.chats_dir().unwrap().dir);
        std::fs::write(chats.join(".mcp.json"), "{}").unwrap();
        let account = home.join("codex-account");
        let refused = core
            .integrated_start(
                None,
                "codex",
                &chats,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&account.to_string_lossy()),
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                Default::default(),
                None,
                None,
                None,
                None,
                None,
                Default::default(),
                None,
                Default::default(),
            )
            .err()
            .unwrap();
        assert!(
            refused.starts_with(crate::integrated::UNTRUSTED),
            "{refused}"
        );
        assert!(
            refused.ends_with("which every chat reads: .mcp.json"),
            "{refused}"
        );
    }

    #[test]
    fn the_chats_folder_is_named_and_made_when_asked_for() {
        let home = Scratch::new("api-chats-folder");
        let chats = core_at(&home).chats_dir().unwrap();
        assert_eq!(PathBuf::from(&chats.dir), home.join(".chord").join("chats"));
        assert!(PathBuf::from(&chats.dir).is_dir());
        assert!(chats.foreign.is_empty());
        assert_eq!(core_at(&home).chats_dir().unwrap(), chats);
    }

    /// A session resumed in the folder an earlier version ran orchestrators
    /// in is told nothing of directing, even with the hooks and the tool
    /// server that version wrote there: only a workflow makes one direct.
    #[test]
    fn a_session_in_the_orchestrator_folder_directs_only_under_a_workflow() {
        let home = Scratch::new("api-folder-role");
        let folder = PathBuf::from(core_at(&home).orchestrator_dir().unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        crate::executable::write(bin.join("claude"), b"#!/bin/sh\n").unwrap();
        let daemon = hook::daemon_path(&home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, b"").unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        hook::test_install(&home, &folder, &[], &vars).unwrap();

        let role = |instructions: Option<&str>| {
            let prepared = core_at(&home)
                .prepare(
                    "claude-code",
                    &folder,
                    None,
                    Some("old-plan".into()),
                    Some("token-1"),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    instructions,
                    true,
                    false,
                    None,
                    None,
                    false,
                    None,
                    &crate::integrated::NO_AGENT_SETTINGS,
                    &vars,
                )
                .unwrap();
            prepared
                .command
                .get_env(adapter::ROLE_VAR)
                .map(|value| value.to_string_lossy().to_string())
        };
        assert_eq!(role(None), None);
        assert_eq!(
            role(Some("1. Direct the work.")),
            Some(adapter::ORCHESTRATOR_ROLE.to_string())
        );
    }

    /// A start says where the session was given to compact and whether the
    /// user's own Claude Code figure wins, so the window knows whether a
    /// start again would change it; one the core cannot say that of says
    /// nothing.
    #[test]
    fn a_start_says_where_it_compacts_and_whether_the_user_s_own_figure_wins() {
        let home = Scratch::new("api-compaction");
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let account = home.join("work");
        std::fs::create_dir_all(&account).unwrap();
        let vars = HashMap::new();
        let dir = account.to_string_lossy().to_string();
        let spent = |compact_at| {
            let (_, at, as_set) = spending(
                &home,
                "claude-code",
                &project,
                Some(&dir),
                None,
                None,
                compact_at,
                &vars,
            );
            (at, as_set)
        };
        assert_eq!(spent(Some(300_000)), (Some(300_000), false));
        assert_eq!(spent(None), (None, false));
        std::fs::write(
            account.join("settings.json"),
            r#"{ "autoCompactWindow": 500000 }"#,
        )
        .unwrap();
        assert_eq!(spent(Some(300_000)), (None, true));
        assert_eq!(spent(None), (None, true));
        let (_, at, as_set) = spending(&home, "codex", &project, None, None, None, None, &vars);
        assert_eq!((at, as_set), (None, false));

        let told = |compaction| {
            serde_json::to_value(crate::integrated::Started {
                briefing: None,
                id: "int-1".into(),
                session_id: Some("s-1".into()),
                compaction,
                led_none: None,
                fork: None,
                unforked: None,
            })
            .unwrap()
        };
        assert_eq!(
            told(Some(crate::integrated::Compaction {
                compact_at: Some(300_000),
                compacts_as_set: false,
            })),
            serde_json::json!({ "id": "int-1", "sessionId": "s-1", "compactAt": 300000, "compactsAsSet": false })
        );
        assert_eq!(
            told(None),
            serde_json::json!({ "id": "int-1", "sessionId": "s-1" })
        );
    }

    /// The snapshot a window takes a session up with says where its run
    /// was started to compact, as the core recorded the start, and nothing
    /// for a run the core holds no record of.
    #[cfg(unix)]
    #[test]
    fn a_snapshot_says_where_the_run_was_started_to_compact() {
        let home = Scratch::new("api-snapshot-compaction");
        let core = core_at(&home);
        let vars = HashMap::new();
        let started = crate::integrated::start(
            Arc::new(Recorder::default()),
            Arc::clone(&core.integrated),
            &crate::integrated::tests::Minting,
            &crate::integrated::tests::bare(&vars),
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        assert_eq!(
            core.integrated_snapshot(&started.id).unwrap().compaction,
            None
        );
        let compaction = crate::integrated::Compaction {
            compact_at: Some(300_000),
            compacts_as_set: false,
        };
        let run = Run {
            harness_agent: None,
            agent: "claude-code".into(),
            project: home.to_path_buf(),
            cwd: None,
            session: None,
            token: None,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: Some(300_000),
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            hold: Default::default(),
            compaction: Some(compaction),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };
        core.runs.lock().unwrap().insert(started.id.clone(), run);
        let snapshot = core.integrated_snapshot(&started.id).unwrap();
        assert_eq!(snapshot.compaction, Some(compaction));
        assert_eq!(
            serde_json::to_value(&snapshot).unwrap()["compactAt"],
            serde_json::json!(300000)
        );
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    /// A Claude Code session, fresh or resumed, searches tools, and keeps
    /// its cache for the lifetime its start names, unless the user's
    /// settings for it say how; a Codex one is given neither.
    #[test]
    fn a_claude_code_session_spends_fewer_tokens_unless_its_settings_say_otherwise() {
        let home = Scratch::new("api-tool-search");
        let project = home.join("project");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        crate::executable::write(bin.join("claude"), b"#!/bin/sh\n").unwrap();
        crate::executable::write(bin.join("codex"), b"#!/bin/sh\n").unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        let given = |agent: &str,
                     session: Option<&str>,
                     config_dir: Option<&str>,
                     cache_ttl: Option<&str>,
                     var: &str| {
            core_at(&home)
                .prepare(
                    agent,
                    &project,
                    None,
                    session.map(str::to_string),
                    None,
                    None,
                    None,
                    None,
                    None,
                    config_dir,
                    None,
                    None,
                    false,
                    false,
                    None,
                    cache_ttl,
                    false,
                    None,
                    &crate::integrated::NO_AGENT_SETTINGS,
                    &vars,
                )
                .unwrap()
                .command
                .get_env(var)
                .map(|value| value.to_string_lossy().to_string())
        };
        let search = |agent: &str, session: Option<&str>, config_dir: Option<&str>| {
            given(agent, session, config_dir, None, adapter::TOOL_SEARCH_VAR)
        };
        let cache = |agent: &str, session: Option<&str>, cache_ttl: Option<&str>| {
            given(agent, session, None, cache_ttl, adapter::CACHE_TTL_VAR)
        };
        assert_eq!(search("claude-code", None, None).as_deref(), Some("true"));
        assert_eq!(
            cache("claude-code", None, Some("5m")).as_deref(),
            Some("5m")
        );
        assert_eq!(
            cache("claude-code", Some("old"), Some("5m")).as_deref(),
            Some("5m")
        );
        assert_eq!(cache("claude-code", None, None), None);
        assert_eq!(cache("codex", None, Some("5m")), None);
        assert_eq!(
            search("claude-code", Some("old"), None).as_deref(),
            Some("true")
        );
        assert_eq!(search("codex", None, None), None);

        // Set in the settings of the account the session runs under.
        let account = home.join("work");
        std::fs::create_dir_all(&account).unwrap();
        std::fs::write(
            account.join("settings.json"),
            r#"{"env":{"ENABLE_TOOL_SEARCH":"auto"}}"#,
        )
        .unwrap();
        let account = account.to_string_lossy().to_string();
        assert_eq!(search("claude-code", None, Some(&account)), None);
        assert_eq!(search("claude-code", None, None).as_deref(), Some("true"));

        // Set in the project's.
        std::fs::write(
            project.join(".claude").join("settings.json"),
            r#"{"env":{"ENABLE_TOOL_SEARCH":"false"},"promptCacheTtl":"1h"}"#,
        )
        .unwrap();
        assert_eq!(search("claude-code", None, None), None);
        assert_eq!(search("claude-code", Some("old"), None), None);
        assert_eq!(cache("claude-code", Some("old"), Some("5m")), None);
    }

    #[test]
    fn a_session_under_a_workflow_is_refused_where_no_tool_server_can_reach_it() {
        let home = Scratch::new("api-no-tools");
        let core = core_at(&home);
        let account = home.join("claude");
        let launch = |delegated: bool| {
            core.spawn(
                "claude-code",
                &home,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                account.to_str(),
                None,
                Some("1. Direct the work."),
                true,
                false,
                None,
                None,
                false,
                delegated,
                None,
                false,
                None,
                None,
                None,
                None,
                &crate::integrated::NO_AGENT_SETTINGS,
                Default::default(),
                80,
                24,
                |_| Box::new(|_: &[u8]| true),
            )
        };
        // The user can answer in the terminal. A delegated start asks
        // before spawning, and proceeds to the same workflow check only
        // once the harness holds the user's answer.
        for _ in 0..2 {
            assert!(launch(true)
                .err()
                .unwrap()
                .starts_with(crate::integrated::UNTRUSTED));
        }
        assert_eq!(launch(false).err().as_deref(), Some(NO_TOOLS));
        core.integrated_trust("claude-code", &home, account.to_str(), None)
            .unwrap();
        assert_eq!(launch(true).err().as_deref(), Some(NO_TOOLS));
    }

    #[test]
    fn an_integrated_start_names_a_mode_only_where_the_window_or_a_resumed_transcript_does() {
        let home = Scratch::new("api-start-mode");
        let folder = Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&home.join(".claude"), folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("s-1.jsonl"),
            "{\"type\":\"permission-mode\",\"permissionMode\":\"plan\"}\n",
        )
        .unwrap();
        let claude = &crate::claude_stream::CLAUDE_STREAM;
        let env = HashMap::new();
        let harness = &crate::claude_harness::CLAUDE_CODE_HARNESS;
        let held = |named, most, resumed| {
            start_mode(
                claude,
                harness,
                named,
                most,
                resumed,
                Some(&home),
                None,
                &env,
                folder,
            )
        };
        let mode = |named, resumed| held(named, None, resumed);
        // Named by the window: as named, resumed or not.
        assert_eq!(
            mode(Some("acceptEdits"), Some("s-1")).as_deref(),
            Some("acceptEdits")
        );
        // Resumed with none named: as the agent's terminal resumes it.
        assert_eq!(mode(None, Some("s-1")).as_deref(), Some("plan"));
        assert_eq!(mode(Some(" "), Some("s-1")).as_deref(), Some("plan"));
        // A new conversation, or one with no mode on record: the agent's
        // own settings decide.
        assert_eq!(mode(None, None), None);
        assert_eq!(mode(None, Some("s-2")), None);
        // Held to a mode: the narrower of that and the one on record, and
        // that one where there is none.
        std::fs::write(
            dir.join("s-3.jsonl"),
            "{\"type\":\"permission-mode\",\"permissionMode\":\"auto\"}\n",
        )
        .unwrap();
        assert_eq!(mode(None, Some("s-3")).as_deref(), Some("auto"));
        let most = |resumed| held(None, Some("acceptEdits"), resumed);
        assert_eq!(most(Some("s-3")).as_deref(), Some("acceptEdits"));
        assert_eq!(most(Some("s-1")).as_deref(), Some("plan"));
        assert_eq!(most(Some("s-2")).as_deref(), Some("acceptEdits"));
        // One the window names is the user's.
        let named = held(Some("auto"), Some("acceptEdits"), Some("s-1"));
        assert_eq!(named.as_deref(), Some("auto"));
    }

    /// A Claude Code conversation that went back is read as far as the
    /// entry it went on from, until its transcript holds the cut itself:
    /// a message sent from there hangs off that entry, and the point is
    /// let go.
    #[test]
    fn a_conversation_held_where_it_went_back_reads_as_far_as_that_until_it_goes_on() {
        let home = Scratch::new("api-held-history");
        let claude = home.join(".claude-work");
        let folder = Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&claude, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let session = "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";
        let path = dir.join(format!("{session}.jsonl"));
        std::fs::write(
            &path,
            include_str!("../fixtures/claude-history/rewind-compacted.jsonl"),
        )
        .unwrap();
        let core = core_at(&home);
        let messages = || -> Vec<String> {
            core.integrated_history(
                "claude-code",
                folder,
                None,
                session,
                Some(&claude.to_string_lossy()),
            )
            .unwrap()
            .unwrap()
            .items
            .into_iter()
            .filter_map(|said| match said.event {
                crate::integrated::Event::Message { message, .. } => Some(message),
                _ => None,
            })
            .collect()
        };
        let config = claude.to_string_lossy().to_string();
        let held = || core.integrated_held("claude-code", folder, None, session, Some(&config));
        assert_eq!(messages(), ["m-1", "m-2", "m-3", "m-4", "m-5"]);
        assert!(!held());
        core.held.hold(session, "a-5", "a-6");
        assert!(held());
        assert!(!core.integrated_held("codex", folder, None, session, Some(&config)));
        assert_eq!(messages(), ["m-1", "m-2", "m-3", "m-4"]);
        // Read again, by a core that starts again.
        assert_eq!(
            core_at(&home).held.at(session, Some("a-6")).as_deref(),
            Some("a-5")
        );
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        for line in [
            r#"{"type":"user","uuid":"m-6","parentUuid":"a-5","isSidechain":false,"timestamp":"2026-11-17T17:00:00.000Z","message":{"role":"user","content":"instead"}}"#,
            r#"{"type":"assistant","uuid":"a-7","parentUuid":"m-6","isSidechain":false,"timestamp":"2026-11-17T17:00:01.000Z","message":{"id":"msg_7","role":"assistant","content":[{"type":"text","text":"ok"}],"stop_reason":"end_turn"}}"#,
        ] {
            writeln!(file, "{line}").unwrap();
        }
        assert_eq!(messages(), ["m-1", "m-2", "m-3", "m-4", "m-6"]);
        assert_eq!(core.held.at(session, Some("a-6")), None, "let go");
        assert!(!held());
    }

    /// A Claude Code transcript of turns whose user messages carry the
    /// images given, each answered, for the image tests below.
    fn transcript_with_images(path: &Path, turns: &[Vec<String>]) {
        let mut lines = Vec::new();
        for (at, images) in turns.iter().enumerate() {
            let parent = if at == 0 {
                serde_json::Value::Null
            } else {
                serde_json::json!(format!("a-{}", at - 1))
            };
            let mut content =
                vec![serde_json::json!({"type": "text", "text": format!("look {at}")})];
            content.extend(images.iter().map(|data| {
                serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}})
            }));
            lines.push(serde_json::json!({
                "type": "user", "uuid": format!("u-{at}"), "parentUuid": parent,
                "timestamp": "2026-03-04T10:00:00Z",
                "message": {"role": "user", "content": content},
            }));
            lines.push(serde_json::json!({
                "type": "assistant", "uuid": format!("a-{at}"), "parentUuid": format!("u-{at}"),
                "timestamp": "2026-03-04T10:00:01Z",
                "message": {"id": format!("a-{at}"), "model": "m", "content": [{"type": "text", "text": "Seen."}], "stop_reason": "end_turn"},
            }));
        }
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(path, text).unwrap();
    }

    /// The refs of the images of a history read with its images apart, in
    /// its order.
    fn image_refs(history: &crate::integrated::History) -> Vec<String> {
        history
            .items
            .iter()
            .flat_map(|said| match &said.event {
                crate::integrated::Event::Message { images, .. } => images.clone(),
                _ => vec![],
            })
            .filter_map(|image| image.at)
            .collect()
    }

    /// The images of a conversation that went back are read by their refs
    /// wherever it is held: a message gone back to before, put back in the
    /// composer, goes again with its images.
    #[test]
    fn images_are_read_by_ref_wherever_the_conversation_is_held() {
        let home = Scratch::new("api-held-images");
        let claude = home.join(".claude-work");
        let folder = Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&claude, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let (first, second) = ("Zmlyc3Q=".to_string(), "c2Vjb25k".to_string());
        transcript_with_images(
            &dir.join("s1.jsonl"),
            &[vec![first.clone()], vec![second.clone(), String::new()]],
        );
        let core = core_at(&home);
        let config = claude.to_string_lossy().to_string();
        let history = core
            .integrated_history_apart("claude-code", folder, None, "s1", Some(&config))
            .unwrap()
            .unwrap();
        // An image with no data has no ref, and stays one no longer there.
        let refs = image_refs(&history);
        assert_eq!(refs, ["u-0/0", "u-1/0"]);
        core.held.hold("s1", "a-0", "a-1");
        let read = core
            .history_images("claude-code", folder, None, "s1", Some(&config), &refs)
            .unwrap();
        let data: Vec<Option<String>> = read
            .into_iter()
            .map(|image| image.map(|image| image.data))
            .collect();
        assert_eq!(data, [Some(first), Some(second)]);
        let empty = core
            .history_images(
                "claude-code",
                folder,
                None,
                "s1",
                Some(&config),
                &["u-1/1".to_string()],
            )
            .unwrap();
        assert_eq!(empty, [None]);
    }

    /// Every ref of a history read with its images apart reads, however
    /// much of the conversation a history read with its images inside
    /// would leave out for the room they take.
    #[test]
    fn every_ref_a_history_gives_reads_however_much_its_images_take() {
        let home = Scratch::new("api-images-kept");
        let claude = home.join(".claude-work");
        let folder = Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&claude, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let picture = |at: u8| {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(vec![at; 12 * 1024])
        };
        let turns: Vec<Vec<String>> = (0..10).map(|at| vec![picture(at)]).collect();
        transcript_with_images(&dir.join("s1.jsonl"), &turns);
        let core = core_at(&home);
        let config = claude.to_string_lossy().to_string();
        let whole = core
            .integrated_history("claude-code", folder, None, "s1", Some(&config))
            .unwrap()
            .unwrap();
        assert!(whole.cut, "the images inside leave the first turns out");
        let history = core
            .integrated_history_apart("claude-code", folder, None, "s1", Some(&config))
            .unwrap()
            .unwrap();
        let refs = image_refs(&history);
        assert_eq!(refs.len(), 10);
        let read = core
            .history_images("claude-code", folder, None, "s1", Some(&config), &refs)
            .unwrap();
        // Whether each reads as the image its turn sent.
        let same: Vec<bool> = read
            .iter()
            .zip(&turns)
            .map(|(image, sent)| image.as_ref().map(|image| &image.data) == sent.first())
            .collect();
        assert_eq!(same, [true; 10]);
    }

    /// A Claude Code conversation forks from the entry before a message, as
    /// it goes back to, and from its end where it is held at a point it
    /// went back to, from that point.
    #[test]
    fn a_claude_code_conversation_forks_from_the_entry_before_a_message() {
        let home = Scratch::new("api-fork-at");
        let claude = home.join(".claude-work");
        let folder = Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&claude, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let session = "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";
        std::fs::write(
            dir.join(format!("{session}.jsonl")),
            include_str!("../fixtures/claude-history/rewind-compacted.jsonl"),
        )
        .unwrap();
        let core = core_at(&home);
        let config = claude.to_string_lossy().to_string();
        let registry = core.registry();
        let fork_at = |message: Option<&str>| {
            let (records, ctx) = core
                .records(&registry, "claude-code", Some(&config))
                .unwrap();
            records.fork_at(&ctx, folder, None, session, message)
        };
        assert_eq!(fork_at(Some("m-5")), Ok(Some("a-5".to_string())));
        assert_eq!(fork_at(None), Ok(None));
        assert!(fork_at(Some("m-9")).is_err());
        core.held.hold(session, "a-5", "a-6");
        assert_eq!(fork_at(None), Ok(Some("a-5".to_string())));
        assert_eq!(
            fork_at(Some("m-5")).unwrap_err(),
            crate::records::UNSAID,
            "not in the conversation as it is held"
        );
        // A conversation with no record yet has nothing to fork.
        let (records, ctx) = core
            .records(&registry, "claude-code", Some(&config))
            .unwrap();
        assert_eq!(
            records.fork_at(
                &ctx,
                folder,
                None,
                "6a1d3c2f-0000-4000-8000-000000000000",
                None
            ),
            Err(crate::records::EMPTY.to_string())
        );
    }

    /// A terminal does not take the point a held conversation goes on from,
    /// so resuming one in a terminal is refused, before anything is made,
    /// unless the user agreed to bring back what it left out, which lets
    /// the point go.
    #[test]
    fn a_terminal_resumes_a_held_conversation_only_where_the_user_agreed() {
        let home = Scratch::new("api-held-terminal");
        let claude = home.join(".claude-work");
        let folder = home.join("demo");
        std::fs::create_dir_all(&folder).unwrap();
        let dir = crate::claude_records::directory_for(&claude, &folder);
        std::fs::create_dir_all(&dir).unwrap();
        let session = "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";
        std::fs::write(
            dir.join(format!("{session}.jsonl")),
            include_str!("../fixtures/claude-history/rewind-compacted.jsonl"),
        )
        .unwrap();
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for agent in ["claude", "codex"] {
            crate::executable::write(bin.join(agent), b"#!/bin/sh\n").unwrap();
        }
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        let config = claude.to_string_lossy().to_string();
        let core = core_at(&home);
        let resume = |agent: &str, session: Option<&str>, bring_back: bool| {
            core.prepare(
                agent,
                &folder,
                None,
                session.map(str::to_string),
                Some("token-1"),
                None,
                None,
                None,
                None,
                Some(&config),
                None,
                None,
                false,
                false,
                None,
                None,
                bring_back,
                None,
                &crate::integrated::NO_AGENT_SETTINGS,
                &vars,
            )
            .map(|_| ())
        };
        let held = || core.integrated_held("claude-code", &folder, None, session, Some(&config));
        // Not held: resumed as ever.
        assert_eq!(resume("claude-code", Some(session), false), Ok(()));
        core.held.hold(session, "a-5", "a-6");
        let refused = resume("claude-code", Some(session), false).unwrap_err();
        assert!(refused.starts_with(&format!("{HELD}: ")), "{refused}");
        assert!(
            refused.contains("went back to an earlier message"),
            "{refused}"
        );
        assert!(held(), "still held after a refusal");
        // A new conversation, and another agent, are none of its concern.
        assert_eq!(resume("claude-code", None, false), Ok(()));
        assert_eq!(resume("codex", Some(session), false), Ok(()));
        // Agreed: resumed, and the point let go.
        assert_eq!(resume("claude-code", Some(session), true), Ok(()));
        assert!(!held());
        assert_eq!(resume("claude-code", Some(session), false), Ok(()));
    }

    /// A session asked to run as one of the user's own Antigravity CLI
    /// agents is started with `--agent` and the name the CLI reads. One a
    /// project's agent stands for, one there is none of, and one asked of a
    /// harness that runs no agent as itself are refused before anything is
    /// started.
    #[cfg(unix)]
    #[test]
    fn a_session_runs_as_the_user_s_own_antigravity_agent_and_no_project_s() {
        let home = Scratch::new("api-agy-agent");
        let folder = home.join("demo");
        let bin = home.join("bin");
        for dir in [&folder, &bin] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for agent in ["agy", "codex"] {
            crate::executable::write(bin.join(agent), b"#!/bin/sh\n").unwrap();
        }
        let own = home.join(".gemini").join("config").join("agents");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(
            own.join("reviewer.md"),
            "---\nname: Reviewer\ndescription: Reviews.\nmcpServers:\n  github:\n    command: gh-mcp\n---\n",
        )
        .unwrap();
        std::fs::write(
            own.join("tester.md"),
            "---\nname: Tester\ndescription: Tests.\n---\n",
        )
        .unwrap();
        let project_s = folder.join(".agents").join("agents");
        std::fs::create_dir_all(&project_s).unwrap();
        std::fs::write(
            project_s.join("tester.md"),
            "---\nname: Tester\ndescription: Tests here.\n---\n",
        )
        .unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        let core = core_at(&home);
        let start_at = |agent: &str,
                        harness_agent: Option<&str>,
                        cwd: Option<&Path>,
                        account: Option<&str>| {
            core.prepare(
                agent,
                &folder,
                cwd,
                None,
                Some("token-1"),
                None,
                None,
                None,
                None,
                account,
                None,
                None,
                false,
                false,
                None,
                None,
                false,
                harness_agent,
                &crate::integrated::NO_AGENT_SETTINGS,
                &vars,
            )
            .map(|prepared| {
                prepared
                    .command
                    .get_argv()
                    .iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .filter(|arg| arg.starts_with("--agent"))
                    .collect::<Vec<_>>()
            })
        };
        let start = |agent, name| start_at(agent, name, None, None);
        assert_eq!(
            start("antigravity", Some("reviewer")),
            Ok(vec!["--agent=Reviewer".to_string()])
        );
        assert_eq!(start("antigravity", None), Ok(vec![]));
        let project_s = start("antigravity", Some("Tester")).unwrap_err();
        assert!(
            project_s.contains("an agent of the project's"),
            "{project_s}"
        );
        let none = start("antigravity", Some("Planner")).unwrap_err();
        assert!(
            none.contains("no agent of your own called Planner"),
            "{none}"
        );
        let nested = folder.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        let nested_agents = nested.join("_agent/agents");
        std::fs::create_dir_all(&nested_agents).unwrap();
        std::fs::write(
            nested_agents.join("reviewer.md"),
            "---\nname: Reviewer\n---\n",
        )
        .unwrap();
        assert!(start_at("antigravity", Some("Reviewer"), Some(&nested), None).is_err());
        assert!(start("antigravity", Some("Reviewer")).is_ok());
        #[cfg(target_os = "macos")]
        {
            let account = home.join("work-home");
            let agents = account.join(".gemini/config/agents");
            std::fs::create_dir_all(&agents).unwrap();
            std::fs::write(
                agents.join("work.md"),
                "---\nname: Work\ndescription: Work.\n---\n",
            )
            .unwrap();
            let at = account.to_str();
            assert_eq!(
                start_at("antigravity", Some("Work"), None, at),
                Ok(vec!["--agent=Work".into()])
            );
            assert!(start_at("antigravity", Some("Reviewer"), None, at).is_err());
            assert!(start("antigravity", Some("Work")).is_err());
        }
        let codex = start("codex", Some("Reviewer")).unwrap_err();
        assert!(
            codex.contains("runs none of its agents as itself"),
            "{codex}"
        );
    }

    /// A Codex session is given the settings of the profile it names, only
    /// a profile found in the account's Codex home.
    #[test]
    fn a_codex_session_runs_under_a_profile_of_the_account_s_codex_home() {
        let home = Scratch::new("api-codex-profile");
        let folder = home.join("demo");
        let bin = home.join("bin");
        let account = home.join(".codex-work");
        for dir in [&folder, &bin, &account] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for agent in ["claude", "codex"] {
            crate::executable::write(bin.join(agent), b"#!/bin/sh\n").unwrap();
        }
        std::fs::write(
            account.join("fast.config.toml"),
            "model = \"gpt-6.1-terra\"\napproval_policy = \"never\"\n",
        )
        .unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        let config = account.to_string_lossy().to_string();
        let core = core_at(&home);
        let args = |agent: &str, profile: Option<&str>| {
            core.prepare(
                agent,
                &folder,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&config),
                profile,
                None,
                false,
                false,
                None,
                None,
                false,
                None,
                &crate::integrated::NO_AGENT_SETTINGS,
                &vars,
            )
            .map(|prepared| {
                let argv = prepared.command.get_argv();
                argv.iter()
                    .map(|arg| arg.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
            })
        };
        let given = args("codex", Some("fast")).unwrap();
        assert!(
            given
                .windows(2)
                .any(|pair| pair == ["-c", "model=gpt-6.1-terra"]),
            "{given:?}"
        );
        assert!(!given.iter().any(|arg| arg.contains("approval_policy")));
        assert!(!args("codex", None).unwrap().concat().contains("terra"));
        // Another agent has no profiles to name.
        assert!(args("claude-code", Some("slow")).is_ok());
        for name in ["slow", "../.codex-work/fast"] {
            let refused = args("codex", Some(name)).unwrap_err();
            assert!(
                refused.starts_with("there is no Codex profile"),
                "{refused}"
            );
            let refused = core
                .integrated_start(
                    None,
                    "codex",
                    &folder,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(&config),
                    Some(name),
                    None,
                    false,
                    false,
                    None,
                    None,
                    None,
                    None,
                    false,
                    None,
                    None,
                    None,
                    None,
                    false,
                    false,
                    Default::default(),
                    None,
                    None,
                    None,
                    None,
                    None,
                    Default::default(),
                    None,
                    Default::default(),
                )
                .unwrap_err();
            assert!(
                refused.starts_with("there is no Codex profile"),
                "{refused}"
            );
        }
        assert_eq!(
            core.harness_profiles("codex", Some(&config))[0].name,
            "fast"
        );
    }

    /// A conversation started again goes on from the entry asked for, or,
    /// resumed from none in particular, from the one it was held at before
    /// going back, so a fallback or an undo does not bring back what an
    /// earlier going back left out; and is held there.
    #[test]
    fn a_conversation_started_again_goes_on_from_the_entry_asked_or_held_before() {
        use crate::integrated::{Again, Settings};
        let home = Scratch::new("api-going-on");
        let claude = home.join(".claude-work");
        let folder = Path::new("/projects/demo");
        let dir = crate::claude_records::directory_for(&claude, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let session = "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";
        std::fs::write(
            dir.join(format!("{session}.jsonl")),
            include_str!("../fixtures/claude-history/rewind-compacted.jsonl"),
        )
        .unwrap();
        let core = core_at(&home);
        let run = Run {
            harness_agent: None,
            agent: "claude-code".into(),
            project: folder.to_path_buf(),
            cwd: None,
            session: Some(session.into()),
            token: Some("token-1".into()),
            model: None,
            mode: None,
            effort: None,
            config_dir: Some(claude.to_string_lossy().to_string()),
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };
        let again = |session: Option<&str>, at: Option<&str>| Again {
            briefing: None,
            session: session.map(str::to_string),
            at: at.map(str::to_string),
            settings: Settings::default(),
        };
        let held = || core.held.at(session, Some("a-6"));
        assert_eq!(
            core.going_on(&run, &again(Some(session), Some("a-5")), None),
            Ok(Some("a-5".into()))
        );
        assert_eq!(held().as_deref(), Some("a-5"));
        assert_eq!(
            core.going_on(&run, &again(Some(session), None), Some("o-1")),
            Ok(Some("o-1".into()))
        );
        assert_eq!(held().as_deref(), Some("o-1"));
        // A new conversation leaves the one gone back from as it is held.
        assert_eq!(core.going_on(&run, &again(None, None), None), Ok(None));
        assert_eq!(held().as_deref(), Some("o-1"));
        assert_eq!(
            core.going_on(&run, &again(Some(session), None), None),
            Ok(None)
        );
        assert_eq!(held(), None);
        // With no transcript there is nothing to go on from.
        assert!(core
            .going_on(&run, &again(Some("other-session"), Some("a-5")), None)
            .is_err());
    }

    #[test]
    fn a_lead_started_again_with_its_team_engages_its_kept_run_and_never_begins_one() {
        use crate::integrated::LedNone;
        let home = Scratch::new("api-team-again");
        let folder = Scratch::new("api-team-again-folder");
        let core = Core {
            settings: Some(Arc::new(crate::settings::Store::new(
                &home,
                Arc::new(Recorder::default()),
            ))),
            ..core_at(&home)
        };
        let again = |token: &str, team: &str| Run {
            harness_agent: None,
            agent: "claude-code".into(),
            project: folder.path().to_path_buf(),
            cwd: None,
            session: Some("conversation".into()),
            token: Some(token.into()),
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: Some(team.into()),
            again: true,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };
        let told = |run: &mut Run| {
            core.tell_lead(run).unwrap();
            run.instructions.clone().unwrap_or_default()
        };
        let first = Run {
            again: false,
            from_here: false,
            session: None,
            ..again("lead", "quick fix")
        };
        core.engage(&first, folder.path(), None).unwrap();
        assert!(crate::run::end(&home, "lead").unwrap());
        assert!(crate::run::state(&home, "lead").unwrap().is_none());
        // Started again with the team its row says, the ended run holds
        // again, and the lead is told the team that run began with.
        let mut lead = again("lead", "Quick fix");
        assert_eq!(core.lead_again(&mut lead).unwrap(), None);
        assert_eq!(lead.team, None);
        let state = crate::run::state(&home, "lead").unwrap().unwrap();
        assert_eq!(state.run.team.name, crate::team::QUICK_FIX);
        assert!(told(&mut lead).starts_with("You lead the Chord team \"Quick fix\"."));
        // Naming another team, it goes on with the run it has, under that
        // run's team, which it is told: nothing is begun or removed.
        let mut other = again("lead", crate::team::SHIP_WITH_CHECKS);
        assert_eq!(core.lead_again(&mut other).unwrap(), None);
        let state = crate::run::state(&home, "lead").unwrap().unwrap();
        assert_eq!(state.run.team.name, crate::team::QUICK_FIX);
        assert!(told(&mut other).starts_with("You lead the Chord team \"Quick fix\"."));
        // An ended run of another team is one the lead left: it stays
        // ended, and the lead leads none.
        assert!(crate::run::end(&home, "lead").unwrap());
        let mut left = again("lead", crate::team::SHIP_WITH_CHECKS);
        assert_eq!(core.lead_again(&mut left).unwrap(), Some(LedNone::NotKept));
        assert_eq!(left.team, None);
        assert!(crate::run::state(&home, "lead").unwrap().is_none());
        let mut back = again("lead", "quick fix");
        assert_eq!(core.lead_again(&mut back).unwrap(), None);
        assert!(crate::run::state(&home, "lead").unwrap().is_some());
        // With no run kept it leads none, and says why: the team is in use
        // but its run is no longer kept, or the team is gone.
        let mut fresh = again("fresh", "quick fix");
        assert_eq!(core.lead_again(&mut fresh).unwrap(), Some(LedNone::NotKept));
        assert_eq!(fresh.team, None);
        assert!(core.engage(&fresh, folder.path(), None).unwrap().is_none());
        assert!(crate::run::state(&home, "fresh").unwrap().is_none());
        let mut gone = again("gone", "Nobody");
        assert_eq!(core.lead_again(&mut gone).unwrap(), Some(LedNone::Gone));
        assert_eq!(gone.team, None);
        // Agents switched off, it leads none and its ended run stays ended.
        assert!(crate::run::end(&home, "lead").unwrap());
        let settings = crate::settings::settings_path(&home);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{ "agentsOn": false }"#).unwrap();
        let mut off = again("lead", "quick fix");
        assert_eq!(core.lead_again(&mut off).unwrap(), Some(LedNone::Off));
        assert_eq!(off.team, None);
        assert!(crate::run::state(&home, "lead").unwrap().is_none());
        // Settings that cannot be read refuse the start.
        std::fs::write(&settings, "{ not json").unwrap();
        let mut unread = again("lead", "quick fix");
        let refused = core.lead_again(&mut unread).unwrap_err();
        assert!(refused.contains("cannot be read"), "{refused}");
        assert!(crate::run::state(&home, "lead").unwrap().is_none());
        // A start that does not say again is untouched.
        let mut plain = Run {
            again: false,
            from_here: false,
            ..again("lead", "quick fix")
        };
        assert_eq!(core.lead_again(&mut plain).unwrap(), None);
        assert_eq!(plain.team.as_deref(), Some("quick fix"));
    }

    #[test]
    fn a_lead_being_started_keeps_its_run_from_an_end_asked_meanwhile() {
        let (home, _dir) = crate::run::tests::started("api-end-live", crate::team::QUICK_FIX, &[]);
        let core = core_at(home.path());
        {
            let _starting = Leading::new(&core.leading, Some("lead"));
            assert!(!core.run_end("lead").unwrap());
            assert!(crate::run::state(home.path(), "lead").unwrap().is_some());
        }
        assert!(core.run_end("lead").unwrap());
        assert!(crate::run::state(home.path(), "lead").unwrap().is_none());
    }

    #[test]
    fn a_lead_taking_a_team_up_partway_begins_its_run_from_here_and_a_switch_begins_another() {
        use crate::run::tests::{commit, started, write};
        let (home, dir) = started("api-from-here", crate::team::QUICK_FIX, &[]);
        let core = Core {
            settings: Some(Arc::new(crate::settings::Store::new(
                &home,
                Arc::new(Recorder::default()),
            ))),
            ..core_at(home.path())
        };
        let resumed = |team: &str| Run {
            harness_agent: None,
            agent: "claude-code".into(),
            project: dir.path().to_path_buf(),
            cwd: None,
            session: Some("conversation".into()),
            token: Some("lead".into()),
            model: Some("sonnet".into()),
            mode: None,
            effort: Some("high".into()),
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            plugin_start: None,
            continues: None,
            name: None,
            team: Some(team.into()),
            again: false,
            from_here: true,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            account: None,
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };
        crate::run::plan(home.path(), "lead", "Fix it.", &[]).unwrap();
        // Work the session did as an agent, one commit and one file not
        // committed, before the team is taken up.
        write(&dir, "src/lib.rs", "pub fn lib() {}\n");
        commit(&dir);
        let at_pick = crate::git::head(&dir);
        write(&dir, "src/main.rs", "fn main() { work() }\n");
        crate::run::end(home.path(), "lead").unwrap();
        let joined = resumed(crate::team::SHIP_WITH_CHECKS);
        core.engage(&joined, dir.path(), Some("conversation"))
            .unwrap();
        let state = crate::run::state(home.path(), "lead").unwrap().unwrap();
        assert_eq!(state.run.team.name, crate::team::SHIP_WITH_CHECKS);
        assert_eq!(
            state.run.base, at_pick,
            "it counts from the commit at the pick"
        );
        assert_eq!(state.plan, None, "nothing of the run before is taken over");
        assert_eq!(
            state.places[0].changed.as_deref().unwrap(),
            ["src/main.rs".to_string()],
            "what was not committed is its change"
        );
        // The lead keeps the model and effort it ran at, and is told the team.
        let mut lead = resumed(crate::team::SHIP_WITH_CHECKS);
        core.tell_lead(&mut lead).unwrap();
        assert_eq!(lead.model.as_deref(), Some("sonnet"));
        assert_eq!(lead.effort.as_deref(), Some("high"));
        assert!(lead
            .instructions
            .as_deref()
            .is_some_and(|told| told.starts_with("You lead the Chord team \"Ship with checks\".")));
        // A switch ends that run and begins the next from the commit at the
        // switch, the earlier run's work not committed counting in its change.
        crate::run::plan(home.path(), "lead", "Build it.", &[]).unwrap();
        commit(&dir);
        let at_switch = crate::git::head(&dir);
        write(&dir, "src/more.rs", "fn more() {}\n");
        assert!(core.run_end("lead").unwrap());
        core.engage(
            &resumed(crate::team::QUICK_FIX),
            dir.path(),
            Some("conversation"),
        )
        .unwrap();
        let state = crate::run::state(home.path(), "lead").unwrap().unwrap();
        assert_eq!(state.run.team.name, crate::team::QUICK_FIX);
        assert_eq!(state.run.base, at_switch);
        assert_eq!(state.plan, None);
        assert_eq!(
            state.places[0].changed.as_deref().unwrap(),
            ["src/more.rs".to_string()]
        );
        // A fresh conversation started with the team its run has goes on
        // with that run, as before.
        crate::run::plan(home.path(), "lead", "Keep it.", &[]).unwrap();
        let first = Run {
            session: None,
            from_here: false,
            ..resumed(crate::team::QUICK_FIX)
        };
        core.engage(&first, dir.path(), None).unwrap();
        let kept = crate::run::state(home.path(), "lead").unwrap().unwrap();
        assert!(kept.plan.is_some());
        // So does a conversation taken up with its team not from here,
        // whether or not it has a session to resume.
        let resumed_not_here = Run {
            from_here: false,
            ..resumed(crate::team::QUICK_FIX)
        };
        core.engage(&resumed_not_here, dir.path(), Some("conversation"))
            .unwrap();
        let kept = crate::run::state(home.path(), "lead").unwrap().unwrap();
        assert!(kept.plan.is_some(), "only from_here begins anew");
        // A team taken up from here where the session went on from notes,
        // with no session to resume, begins anew all the same.
        let from_notes = Run {
            session: None,
            ..resumed(crate::team::QUICK_FIX)
        };
        core.engage(&from_notes, dir.path(), None).unwrap();
        let anew = crate::run::state(home.path(), "lead").unwrap().unwrap();
        assert_eq!(anew.plan, None, "from_here begins anew without a session");
        // A lead that leaves its team ends the run, and its next start,
        // with no team, neither reopens the run nor is told the team.
        assert!(core.run_end("lead").unwrap());
        let left = Run {
            team: None,
            from_here: false,
            ..resumed(crate::team::QUICK_FIX)
        };
        core.engage(&left, dir.path(), Some("conversation"))
            .unwrap();
        let mut told = Run {
            team: None,
            from_here: false,
            ..resumed(crate::team::QUICK_FIX)
        };
        core.tell_lead(&mut told).unwrap();
        assert_eq!(told.instructions, None, "a lead that left is told no team");
        assert_eq!(crate::run::lead_of(home.path(), "lead").unwrap(), None);
    }

    #[test]
    fn a_lead_started_with_a_team_begins_its_run_and_its_starts_join_it() {
        let home = Scratch::new("api-team-start");
        let folder = Scratch::new("api-team-start-folder");
        let other = crate::run::tests::repo("api-team-other");
        crate::run::tests::write(&other, "file", "before");
        crate::run::tests::commit(&other);
        let core = Core {
            plugins: Some(crate::plugins::Plugins::new(
                &home,
                Arc::new(Recorder::default()),
            )),
            settings: Some(Arc::new(crate::settings::Store::new(
                &home,
                Arc::new(Recorder::default()),
            ))),
            ..core_at(&home)
        };
        core.plugin_projects(vec![other.to_string_lossy().into_owned()])
            .unwrap();
        let run = |token: &str, team: Option<&str>, joining: Option<crate::run::Joining>| Run {
            harness_agent: None,
            agent: "claude-code".into(),
            project: folder.path().to_path_buf(),
            cwd: None,
            session: None,
            token: Some(token.into()),
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: team.map(str::to_string),
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };
        // The window reads the teams a start finds.
        let names: Vec<String> = core
            .teams_in_use()
            .unwrap()
            .into_iter()
            .map(|team| team.name)
            .collect();
        assert!(
            names.iter().any(|name| name == crate::team::QUICK_FIX),
            "{names:?}"
        );
        // A team that is not in use starts nothing.
        let unknown = core.engage(&run("lead", Some("Nobody"), None), folder.path(), None);
        assert_eq!(
            unknown.err().as_deref(),
            Some("There is no team named Nobody.")
        );
        assert!(core
            .engage(&run("", Some("quick fix"), None), folder.path(), None)
            .is_err());
        // With no settings file, the shipped teams are in use.
        assert!(core
            .engage(&run("lead", Some("quick fix"), None), folder.path(), None)
            .unwrap()
            .is_none());
        let state = crate::run::state(&home, "lead").unwrap().unwrap();
        assert_eq!(state.run.team.name, crate::team::QUICK_FIX);
        assert!(state
            .run
            .checkouts
            .contains_key(&dunce::canonicalize(&other).unwrap()));
        // The lead is told its team, and reads and delegates only.
        let mut lead = run("lead", Some("quick fix"), None);
        core.tell_lead(&mut lead).unwrap();
        assert!(lead
            .instructions
            .as_deref()
            .is_some_and(|told| told.starts_with("You lead the Chord team \"Quick fix\".")));
        assert!(lead.start_only && lead.reads_only);
        // A later start of the lead carries no team: its run holds on, and
        // it is told the team the run began with.
        let mut later = run("lead", None, None);
        assert!(core.engage(&later, folder.path(), None).unwrap().is_none());
        let state = crate::run::state(&home, "lead").unwrap().unwrap();
        assert_eq!(state.run.team.name, crate::team::QUICK_FIX);
        core.tell_lead(&mut later).unwrap();
        assert!(later
            .instructions
            .as_deref()
            .is_some_and(|told| told.starts_with("You lead the Chord team \"Quick fix\".")));
        assert!(later.start_only && later.reads_only);
        let mut stranger = run("stranger", None, None);
        core.tell_lead(&mut stranger).unwrap();
        assert!(stranger.instructions.is_none() && !stranger.reads_only);
        let joining = crate::run::Joining {
            by: "lead".into(),
            agent: "Developer".into(),
            brief: "build it".into(),
        };
        let joined = core
            .engage(
                &run("dev", None, Some(joining.clone())),
                folder.path(),
                Some("id"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(joined.token, "dev");
        let member = crate::run::Runs::existing(&home)
            .unwrap()
            .unwrap()
            .member("dev")
            .unwrap()
            .unwrap();
        assert_eq!(
            (member.lead.as_str(), member.session.as_deref()),
            ("lead", Some("id"))
        );
        // A start prompt longer than a brief keeps is kept cut, and starts.
        let long = crate::run::Joining {
            agent: "Reviewer".into(),
            brief: "x".repeat(crate::run::BRIEF_MOST * 2),
            ..joining.clone()
        };
        core.engage(&run("rev", None, Some(long)), folder.path(), None)
            .unwrap()
            .unwrap();
        let member = crate::run::Runs::existing(&home)
            .unwrap()
            .unwrap()
            .member("rev")
            .unwrap()
            .unwrap();
        assert_eq!(member.brief.len(), crate::run::BRIEF_MOST);
        // An agent the team does not have is not started in its run.
        let other = crate::run::Joining {
            agent: "Tester".into(),
            ..joining.clone()
        };
        assert!(core
            .engage(&run("t", None, Some(other)), folder.path(), None)
            .is_err());
        // A session is a lead with a team or one started in a run, never both.
        let both = core.engage(
            &run("both", Some("quick fix"), Some(joining)),
            folder.path(),
            None,
        );
        assert_eq!(both.err().as_deref(), Some(TEAM_AND_JOINING));
        assert_eq!(crate::run::state(&home, "both").unwrap(), None);
        // Agents switched off, no run begins.
        let settings = crate::settings::settings_path(&home);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, r#"{ "agentsOn": false }"#).unwrap();
        let off = core.engage(&run("off", Some("quick fix"), None), folder.path(), None);
        assert_eq!(off.err().as_deref(), Some(AGENTS_OFF));
        assert_eq!(crate::run::state(&home, "off").unwrap(), None);
        // A lead resumed meanwhile is a plain session, and leads again once
        // agents are on.
        let mut resumed = run("lead", None, None);
        core.tell_lead(&mut resumed).unwrap();
        assert_eq!(resumed.instructions, None);
        std::fs::write(&settings, r#"{ "agentsOn": true }"#).unwrap();
        core.tell_lead(&mut resumed).unwrap();
        assert!(resumed.instructions.is_some());
    }

    #[test]
    fn starting_a_lead_applies_its_agent_and_first_usable_model_unless_the_start_names_one() {
        let home = Scratch::new("api-team-lead-agent");
        let folder = Scratch::new("api-team-lead-agent-proj");
        let settings = crate::settings::settings_path(&home);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(
            &settings,
            serde_json::json!({
                "agents": [
                    {
                        "title": "Architect",
                        "description": "Designs systems.\n\nKeep modules small.",
                        "model": { "harness": "claude-code", "model": "opus" },
                        "effort": "high",
                        "readsOnly": false
                    }
                ],
                "teams": [
                    {
                        "name": "Solo with lead",
                        "lead": {
                            "agent": "Architect",
                            "models": [
                                { "harness": "codex", "model": "gpt-5.5" },
                                { "harness": "claude-code", "model": "sonnet" },
                                { "harness": "claude-code", "model": "opus" }
                            ]
                        },
                        "members": [{ "agent": "Reviewer" }],
                        "gates": [{ "who": "Reviewer", "when": "change" }],
                        "startOnly": false
                    },
                    {
                        "name": "Agent default",
                        "lead": { "agent": "Developer" },
                        "build": "Developer",
                        "members": [{ "agent": "Developer" }],
                        "gates": []
                    },
                    {
                        "name": "Codex default",
                        "lead": {
                            "models": [
                                { "harness": "codex", "model": "default" },
                                { "harness": "codex", "model": "gpt-5.5" }
                            ]
                        },
                        "build": "Developer",
                        "members": [{ "agent": "Developer" }],
                        "gates": []
                    },
                    {
                        "name": "Legacy lead",
                        "lead": { "harness": "claude-code", "model": "opus" },
                        "build": "Developer",
                        "members": [{ "agent": "Developer" }],
                        "gates": []
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();
        let core = Core {
            settings: Some(Arc::new(crate::settings::Store::new(
                &home,
                Arc::new(Recorder::default()),
            ))),
            ..core_at(&home)
        };
        let make = |harness: &str, team: &str, model: Option<&str>| Run {
            harness_agent: None,
            agent: harness.into(),
            project: folder.to_path_buf(),
            cwd: None,
            session: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            token: Some("lead".into()),
            model: model.map(str::to_string),
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: Some(team.into()),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };

        // Picks the first usable model for claude-code (skipping codex),
        // applies Architect's instructions and effort, and lets lead build.
        let mut claude = make("claude-code", "Solo with lead", None);
        core.tell_lead(&mut claude).unwrap();
        assert_eq!(claude.model.as_deref(), Some("sonnet"));
        assert_eq!(claude.effort.as_deref(), Some("high"));
        assert!(!claude.start_only && !claude.reads_only);
        assert!(claude
            .instructions
            .as_deref()
            .is_some_and(|text| text.contains("You work as the agent \"Architect\"")
                && text.contains("Keep modules small.")));

        // On codex, picks codex's first usable model and skips claude-only effort.
        let mut codex = make("codex", "Solo with lead", None);
        core.tell_lead(&mut codex).unwrap();
        assert_eq!(codex.model.as_deref(), Some("gpt-5.5"));
        assert_eq!(codex.effort, None);

        // When the start names a model, the start's model wins.
        let mut explicit = make("claude-code", "Solo with lead", Some("haiku"));
        core.tell_lead(&mut explicit).unwrap();
        assert_eq!(explicit.model.as_deref(), Some("haiku"));

        // With no lead.models, applies the shipped lead agent's own model and effort.
        let mut shipped_lead = make("claude-code", "Agent default", None);
        core.tell_lead(&mut shipped_lead).unwrap();
        assert_eq!(shipped_lead.model.as_deref(), Some("sonnet"));
        assert_eq!(shipped_lead.effort.as_deref(), Some("high"));
        assert!(shipped_lead.start_only && shipped_lead.reads_only);
        assert!(shipped_lead
            .instructions
            .as_deref()
            .is_some_and(|text| text.contains("You work as the agent \"Developer\"")));

        // Codex's sentinel "default" means Codex's own default (no model flag).
        let mut codex_default = make("codex", "Codex default", None);
        core.tell_lead(&mut codex_default).unwrap();
        assert_eq!(codex_default.model, None);

        // An earlier file's lead shape is not applied.
        let mut legacy = make("claude-code", "Legacy lead", None);
        core.tell_lead(&mut legacy).unwrap();
        assert_eq!(legacy.model, None);
        assert!(!legacy
            .instructions
            .as_deref()
            .unwrap()
            .contains("You work as the agent"));

        // A model and an effort that are only the user's last choice give
        // way to the team's, and stay where the team gives none.
        let last_chosen = |team: &str| {
            let mut run = make("claude-code", team, Some("haiku"));
            run.effort = Some("low".into());
            run.last_chosen = LastChosen {
                model: true,
                effort: true,
            };
            core.tell_lead(&mut run).unwrap();
            (run.model, run.effort)
        };
        assert_eq!(
            last_chosen("Solo with lead"),
            (Some("sonnet".into()), Some("high".into()))
        );
        assert_eq!(
            last_chosen("Legacy lead"),
            (Some("haiku".into()), Some("low".into()))
        );
        // A model the user picked for the session, with the effort last
        // chosen: the model stays, the effort gives way.
        let mut picked = make("claude-code", "Solo with lead", Some("haiku"));
        picked.effort = Some("low".into());
        picked.last_chosen.effort = true;
        core.tell_lead(&mut picked).unwrap();
        assert_eq!(picked.model.as_deref(), Some("haiku"));
        assert_eq!(picked.effort.as_deref(), Some("high"));

        // The team's lead model is only the starting model: resuming a
        // lead later keeps its instructions without pinning the model or
        // effort back to the team's starting choice.
        core.engage(&make("claude-code", "Solo with lead", None), &folder, None)
            .unwrap();
        let mut resumed = make("claude-code", "Solo with lead", None);
        resumed.team = None;
        resumed.session = Some("conv-1".into());
        core.tell_lead(&mut resumed).unwrap();
        assert_eq!(resumed.model, None);
        assert_eq!(resumed.effort, None);
        assert!(resumed
            .instructions
            .as_deref()
            .is_some_and(|text| text.contains("You work as the agent \"Architect\"")));
        let mut resumed_other = make("claude-code", "Solo with lead", Some("haiku"));
        resumed_other.team = None;
        resumed_other.session = Some("conv-1".into());
        core.tell_lead(&mut resumed_other).unwrap();
        assert_eq!(resumed_other.model.as_deref(), Some("haiku"));
        // Taken up again as the window does it, with its team and again:
        // the run goes on and the team's model is not given again.
        for session in [Some("conv-1"), None] {
            let mut again = make("claude-code", "Solo with lead", None);
            again.again = true;
            again.session = session.map(str::to_string);
            assert_eq!(core.lead_again(&mut again).unwrap(), None);
            assert_eq!(again.team, None);
            core.tell_lead(&mut again).unwrap();
            assert_eq!(again.model, None, "{session:?}");
            assert_eq!(again.effort, None, "{session:?}");
            assert!(again
                .instructions
                .as_deref()
                .is_some_and(|text| text.contains("You lead the Chord team \"Solo with lead\"")));
        }
    }

    #[test]
    fn an_integrated_session_under_a_workflow_is_refused_where_no_tool_server_can_reach_it() {
        let home = Scratch::new("api-integrated-workflow");
        for agent in ["claude-code", "codex"] {
            let started = core_at(&home).integrated_start(
                None,
                agent,
                &home,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some("1. Direct the work."),
                true,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                Default::default(),
                None,
                None,
                None,
                None,
                None,
                Default::default(),
                None,
                Default::default(),
            );
            // Refused before the folder is asked about, since trusting it
            // would not let the session start.
            assert_eq!(started.err().as_deref(), Some(NO_TOOLS), "{agent}");
        }
    }

    #[test]
    fn an_antigravity_conversation_is_refused_without_its_entry_in_a_team_or_untrusted() {
        let home = Scratch::new("api-integrated-agy");
        let folder = home.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        let core = Core {
            settings: Some(Arc::new(crate::settings::Store::new(
                &home,
                Arc::new(Recorder::default()),
            ))),
            ..core_at(&home)
        };
        let start_as = |token: &str,
                        instructions: Option<&str>,
                        team: Option<&str>,
                        joining: Option<crate::run::Joining>| {
            core.integrated_start(
                None,
                "antigravity",
                &folder,
                None,
                None,
                Some(token),
                None,
                None,
                None,
                None,
                None,
                instructions,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                team,
                false,
                false,
                Default::default(),
                joining,
                None,
                None,
                None,
                None,
                Default::default(),
                None,
                Default::default(),
            )
            .err()
        };
        let start = |instructions: Option<&str>, joining: Option<crate::run::Joining>| {
            start_as("the-token", instructions, None, joining)
        };
        let workflow = Some("1. Direct the work.");
        assert_eq!(start(workflow, None).as_deref(), Some(NO_TOOLS));
        std::fs::create_dir_all(hook::daemon_path(&home).parent().unwrap()).unwrap();
        crate::executable::write(hook::daemon_path(&home), "#!/bin/sh\n").unwrap();
        assert_eq!(
            start(workflow, None).as_deref(),
            Some(crate::antigravity::ANTIGRAVITY_NO_TOOLS)
        );
        let no_runs = Some(if cfg!(windows) {
            crate::antigravity::ANTIGRAVITY_NO_TOOLS
        } else {
            crate::antigravity_install::NEED_RUN_HOOK
        });
        let joining = crate::run::Joining {
            by: "lead-token".into(),
            agent: "antigravity".into(),
            brief: String::new(),
        };
        assert_eq!(start(None, Some(joining)).as_deref(), no_runs);
        // Nor as a lead with a team, which is told it, before the tools.
        assert_eq!(
            start_as("the-token", None, Some(crate::team::QUICK_FIX), None).as_deref(),
            no_runs
        );
        assert_eq!(crate::run::state(&home, "the-token").unwrap(), None);
        // Nor started again under a token a run has as its lead or a
        // member, with agents switched on or off.
        let team = crate::team::shipped()
            .into_iter()
            .find(|team| team.name == crate::team::QUICK_FIX)
            .unwrap();
        crate::run::test_begin(&home, "a-lead", &team, &folder).unwrap();
        crate::run::join(
            &home,
            "a-lead",
            "a-member",
            "Developer",
            &folder,
            None,
            false,
            "",
        )
        .unwrap();
        let settings = crate::settings::settings_path(&home);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        for on in [true, false] {
            std::fs::write(&settings, format!(r#"{{ "agentsOn": {on} }}"#)).unwrap();
            for token in ["a-lead", "a-member"] {
                assert_eq!(
                    start_as(token, None, None, None).as_deref(),
                    no_runs,
                    "{token}, agents on: {on}"
                );
            }
        }
        std::fs::remove_file(&settings).unwrap();
        // Alone, it is asked about the folder its user has not trusted.
        let untrusted = start(None, None).unwrap();
        assert!(
            untrusted.starts_with(crate::integrated::UNTRUSTED),
            "{untrusted}"
        );
        // With the entry, a workflow is refused only for the folder.
        let config = home.join(".gemini/config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(
            config.join("mcp_config.json"),
            serde_json::json!({"mcpServers": {"chord": {"command": hook::daemon_path(&home)}}})
                .to_string(),
        )
        .unwrap();
        #[cfg(not(windows))]
        {
            std::fs::write(
                config.join("hooks.json"),
                serde_json::json!({"chord":crate::antigravity_install::hook_set(&home)})
                    .to_string(),
            )
            .unwrap();
            for token in ["a-lead", "a-member"] {
                let why = start_as(token, None, None, None).unwrap();
                assert!(why.starts_with(crate::integrated::UNTRUSTED), "{why}");
            }
        }
        let untrusted = start(workflow, None).unwrap();
        assert!(
            untrusted.starts_with(crate::integrated::UNTRUSTED),
            "{untrusted}"
        );
    }

    #[test]
    fn a_session_file_is_made_new_for_its_owner_alone_and_goes_with_the_session() {
        let home = Scratch::new("api-session-files");
        let mut files = SessionFiles::default();
        let told = files
            .write(&home, "md", "1. Direct the work.\n2. Report.")
            .unwrap();
        assert_eq!(
            told.parent().unwrap().parent().unwrap(),
            sessions_dir(&home)
        );
        assert_eq!(
            std::fs::read_to_string(&told).unwrap(),
            "1. Direct the work.\n2. Report."
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&told).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let other = files.write(&home, "json", "{}").unwrap();
        assert_ne!(told, other);
        drop(files);
        assert!(!told.exists() && !other.exists());
    }

    #[test]
    fn what_a_process_that_is_gone_left_is_swept_and_nothing_else() {
        let home = Scratch::new("api-sweep");
        let root = sessions_dir(&home);
        std::fs::create_dir_all(&root).unwrap();
        let long_ago = std::time::SystemTime::now() - 2 * LOCK_SETTLES;
        // Left by a process that crashed: its lock is free and old.
        let gone = root.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::write(gone.join("a.md"), "1. Direct the work.").unwrap();
        let gone_lock = std::fs::File::create(root.join("gone.lock")).unwrap();
        gone_lock.set_modified(long_ago).unwrap();
        drop(gone_lock);
        // Held by a process that runs.
        let held = root.join("held");
        std::fs::create_dir_all(&held).unwrap();
        std::fs::write(held.join("b.md"), "text").unwrap();
        let held_lock = std::fs::File::create(root.join("held.lock")).unwrap();
        held_lock.set_modified(long_ago).unwrap();
        held_lock.try_lock().unwrap();
        // Just made, by a process that has not taken its lock yet.
        let new = root.join("new");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::File::create(root.join("new.lock")).unwrap();

        let mut files = SessionFiles::default();
        let told = files.write(&home, "md", "text").unwrap();
        assert!(!gone.exists() && !root.join("gone.lock").exists());
        assert!(held.join("b.md").exists() && root.join("held.lock").exists());
        assert!(new.exists() && root.join("new.lock").exists());
        // This process's own folder has its lock, which it holds.
        let own = told.parent().unwrap();
        let own_lock = own.with_extension("lock");
        assert!(own_lock.exists());
        assert!(std::fs::File::open(&own_lock).unwrap().try_lock().is_err());
        drop(held_lock);
        drop(files);
    }

    #[test]
    fn a_filesystem_that_cannot_lock_still_starts_sessions_and_sweeps_nothing() {
        let home = Scratch::new("api-no-lock");
        let root = sessions_dir(&home);
        std::fs::create_dir_all(&root).unwrap();
        // What looks left behind, which a process that cannot lock cannot
        // tell from a folder in use.
        let gone = root.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        let gone_lock = std::fs::File::create(root.join("gone.lock")).unwrap();
        gone_lock
            .set_modified(std::time::SystemTime::now() - 2 * LOCK_SETTLES)
            .unwrap();
        drop(gone_lock);

        let unsupported = |_: &std::fs::File| {
            Err(std::fs::TryLockError::Error(std::io::Error::from(
                std::io::ErrorKind::Unsupported,
            )))
        };
        let own = own_dir_locking(&home, unsupported).unwrap();
        assert!(own.is_dir());
        assert!(gone.exists() && root.join("gone.lock").exists());
        // Its folder has no lock file, so no other process sweeps it.
        assert!(!own.with_extension("lock").exists());
        // Asked again, it answers with the same folder.
        assert_eq!(own_dir_locking(&home, unsupported).unwrap(), own);
    }

    /// Through the command interpreter, a briefing of thousands of
    /// characters with line breaks and quotes would not arrive as given:
    /// it goes in a file of the session's own, which the first prompt names.
    #[test]
    fn a_first_prompt_through_the_command_interpreter_goes_in_a_file() {
        let home = Scratch::new("api-first-prompt");
        let briefing = format!("{}\n\nUser:\nSay \"hi\" & go | wait", "word ".repeat(3000));
        let mut files = SessionFiles::default();
        let line = first_prompt(Some(&briefing), true, &mut files, Some(&home))
            .unwrap()
            .unwrap();
        assert!(adapter::safe_through_cmd(&line), "{line}");
        let path = files.paths[0].clone();
        assert!(line.contains(&path.display().to_string()));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), briefing);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // A short plain prompt, or one not going through it, goes as given.
        let mut none = SessionFiles::default();
        assert_eq!(
            first_prompt(Some("Run the tests."), true, &mut none, Some(&home)).unwrap(),
            Some("Run the tests.".to_string())
        );
        assert_eq!(
            first_prompt(Some(&briefing), false, &mut none, Some(&home)).unwrap(),
            Some(briefing.clone())
        );
        assert!(none.paths.is_empty());
    }

    #[test]
    fn a_member_the_window_says_nothing_of_starts_reading_only_as_it_joined() {
        let (home, _dir) = crate::run::tests::started(
            "api-member-reads",
            crate::team::SHIP_WITH_CHECKS,
            &[
                ("rev", crate::team::REVIEWER, true),
                ("dev", "Developer", false),
            ],
        );
        let core = core_at(&home);
        assert!(core.starts_reading_only(None, Some("rev")));
        // What the window says stands, for a member it widened too.
        assert!(!core.starts_reading_only(Some(false), Some("rev")));
        assert!(core.starts_reading_only(Some(true), Some("dev")));
        for token in [Some("dev"), Some("stranger"), Some(" "), None] {
            assert!(!core.starts_reading_only(None, token), "{token:?}");
        }
    }

    #[test]
    fn the_users_round_names_its_run_by_any_session_in_it_and_the_window_hears_it() {
        let (home, _dir) = crate::run::tests::started(
            "api-allow",
            crate::team::QUICK_FIX,
            &[("rev", crate::team::REVIEWER, true)],
        );
        let recorder = Arc::new(Recorder::default());
        let core = Core::at_home(recorder.clone(), Some(home.to_path_buf()));
        let seen = core.run_state("rev").unwrap().unwrap().state.seen();
        let refused = core.run_allow_round("rev", 1, &seen).unwrap_err();
        assert!(refused.contains("does not wait for the user"), "{refused}");
        assert_eq!(
            core.run_allow_round("stranger", 1, &seen).unwrap_err(),
            "That session is in no run."
        );
        crate::run::tests::spend_rounds(&home, "rev");
        let seen = core.run_state("lead").unwrap().unwrap().state.seen();
        let allowed = core.run_allow_round("rev", 1, &seen).unwrap();
        assert_eq!(allowed.len(), 1);
        let view = core.run_state("lead").unwrap().unwrap();
        assert_eq!(view.state.gates[0].allowed, 1);
        assert!(!view.waits_for_the_user);
        let heard = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == crate::show::RUN_CHANGED)
            .count();
        assert!(heard >= 1);
    }

    #[test]
    fn the_users_waiver_names_its_run_by_the_token_of_any_session_in_it_and_the_window_hears_it() {
        // The window waives for the user; the token it sends only picks the
        // run, here by a member's.
        let (home, _dir) = crate::run::tests::started(
            "api-waive",
            crate::team::SHIP_WITH_CHECKS,
            &[("rev", crate::team::REVIEWER, true)],
        );
        let recorder = Arc::new(Recorder::default());
        let core = Core::at_home(recorder.clone(), Some(home.to_path_buf()));
        let shown = core.run_state("rev").unwrap().unwrap().state;
        let (gate, seen) = (shown.gates[0].gate.id, shown.seen());
        assert!(core.run_waive("rev", gate, " ", &seen).is_err());
        let waiver = core
            .run_waive("rev", gate, "Checked it myself.", &seen)
            .unwrap();
        assert_eq!(waiver.reason, "Checked it myself.");
        let view = core.run_state("lead").unwrap().unwrap();
        assert_eq!(view.state.gates[0].standing, crate::run::Standing::Waived);
        assert!(core.run_end("lead").unwrap());
        assert!(core.run_state("lead").unwrap().is_none());
        assert!(core.run_waive("lead", gate, "Again.", &seen).is_err());
        let heard: Vec<_> = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == crate::show::RUN_CHANGED)
            .map(|(_, payload)| payload["lead"].clone())
            .collect();
        assert_eq!(
            heard,
            vec![serde_json::json!("lead"), serde_json::json!("lead")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_run_holds_its_lead_to_reading_only_until_it_ends() {
        let (home, _dir) = crate::run::tests::started("api-lead-held", crate::team::QUICK_FIX, &[]);
        let core = Core::at_home(Arc::new(Recorder::default()), Some(home.to_path_buf()));
        core.runs.lock().unwrap().insert(
            "int-1".into(),
            Run {
                token: Some("lead".into()),
                ..run_of("claude-code")
            },
        );
        let off = || {
            core.integrated_configure(
                "int-1",
                None,
                None,
                None,
                Some(false),
                &crate::integrated::AgentValues::default(),
                None,
            )
            .unwrap_err()
        };
        let held = |error: &str| error.contains("keeps its lead reading only until its run ends");
        assert!(core.run_state("lead").unwrap().unwrap().lead_reads_only);
        assert!(held(&off()), "{}", off());
        // With agents off a run holds nothing.
        core.switches_set(true, false).unwrap();
        assert!(!core.run_state("lead").unwrap().unwrap().lead_reads_only);
        assert!(!held(&off()));
        core.switches_set(true, true).unwrap();
        assert!(held(&off()));
        assert!(crate::run::end(&home, "lead").unwrap());
        assert!(!held(&off()), "{}", off());
    }

    #[cfg(unix)]
    #[test]
    fn a_lead_that_builds_itself_is_not_held_to_reading_only() {
        let team = crate::team::Team {
            build: None,
            ..crate::run::tests::team(crate::team::QUICK_FIX)
        };
        let (home, _dir) = crate::run::tests::started_with("api-lead-free", &team, &[]);
        let core = core_at(&home);
        assert!(!core.run_state("lead").unwrap().unwrap().lead_reads_only);
    }

    #[cfg(unix)]
    #[test]
    fn what_a_session_holds_goes_once_its_process_has_ended() {
        let home = Scratch::new("api-held");
        let mut files = SessionFiles::default();
        let told = files.write(&home, "md", "text").unwrap();
        let recorder = Arc::new(Recorder::default());
        let mut command = portable_pty::CommandBuilder::new("/bin/sh");
        command.args(["-c", "sleep 0.3"]);
        pty::spawn(
            recorder.clone(),
            Arc::new(Sessions::default()),
            command,
            size(80, 24),
            |_| Box::new(|_: &[u8]| true),
            files,
        )
        .unwrap();
        // There while the process runs, gone once it has ended.
        assert!(told.exists());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while recorder.events.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            !recorder.events.lock().unwrap().is_empty(),
            "the session ended"
        );
        assert!(!told.exists());
    }

    // A session started on a worktree runs with the hooks its project
    // has, and the worktree's clean-up takes them away again.
    #[test]
    fn a_worktree_made_for_a_session_has_the_project_s_hooks_until_it_goes() {
        let base = Scratch::new("api-worktree-hooks");
        let (home, project) = (base.join("home"), base.join("project"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(args)
                .current_dir(&project)
                .output()
                .expect("git should be installed");
            assert!(done.status.success(), "git {args:?}: {done:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(project.join("a.txt"), "one\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "first"]);
        let daemon = hook::daemon_path(&home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();

        let core = Core::at_home(Arc::new(Recorder::default()), Some(home.clone()));
        let hooked =
            |folder: &Path| hook::test_status(&home, folder, &[], &HashMap::new()).installed;

        // Hooks off: the worktree gets none.
        let bare = PathBuf::from(core.worktree_add(&project, "bare", &[]).unwrap());
        assert!(!hooked(&bare));
        assert!(!bare.join(".claude").join("settings.local.json").exists());
        core.worktree_remove(&project, "bare", &[]).unwrap();

        // Hooks on: the worktree has them before anything runs in it, and
        // its checkout shows nothing new.
        core.hook_install(&project, &[]).unwrap();
        let tree = PathBuf::from(core.worktree_add(&project, "fix", &[]).unwrap());
        assert!(hooked(&tree));
        let status = std::process::Command::new("git")
            .args(["status", "--porcelain", "--untracked-files=all"])
            .current_dir(&tree)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&status.stdout), "");

        core.worktree_remove(&project, "fix", &[]).unwrap();
        assert!(!tree.exists());
        let state = std::fs::read_to_string(crate::claude_install::claude_json(
            &home,
            None,
            &HashMap::new(),
        ))
        .unwrap();
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        let key = tree.to_string_lossy().to_string();
        assert!(state["projects"][&key]["mcpServers"].get("chord").is_none());
        assert!(hooked(&project), "the project keeps its own");
    }

    /// A repository with one commit, and a home with the daemon in place,
    /// both under a scratch folder that lives as long as the first value.
    fn hooked_repository(name: &str, files: &[(&str, &str)]) -> (Scratch, PathBuf, PathBuf) {
        let base = Scratch::new(&format!("api-{name}"));
        let (home, project) = (base.join("home"), base.join("project"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(args)
                .current_dir(&project)
                .output()
                .expect("git should be installed");
            assert!(done.status.success(), "git {args:?}: {done:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(project.join("a.txt"), "one\n").unwrap();
        for (file, text) in files {
            std::fs::write(project.join(file), text).unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "first"]);
        let daemon = hook::daemon_path(&home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();
        (base, home, project)
    }

    #[test]
    fn a_worktree_is_made_when_its_trust_cannot_be_copied() {
        let (_base, home, project) = hooked_repository("worktree-trust-fail", &[]);
        let config = home.join(".codex/config.toml");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, "[broken").unwrap();
        let core = core_at(&home);
        let tree = core.worktree_add(&project, "fix", &[]).unwrap();
        assert!(Path::new(&tree).join(".git").exists());
        assert_eq!(std::fs::read_to_string(config).unwrap(), "[broken");
    }

    // The session works without the hooks, read off its output, so their
    // failing is no reason to refuse it a worktree that was made.
    #[test]
    fn a_worktree_is_made_when_its_hooks_cannot_be_written() {
        // A file where Codex keeps its folder: the tree cannot have one.
        let (_base, home, project) = hooked_repository("worktree-hooks-fail", &[(".codex", "x\n")]);
        let core = Core::at_home(Arc::new(Recorder::default()), Some(home.clone()));
        // The project's hooks are Claude Code's file, as a project without
        // that file of Codex's would have them.
        let donor = home.join("donor");
        std::fs::create_dir_all(&donor).unwrap();
        hook::test_install(&home, &donor, &[], &HashMap::new()).unwrap();
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::copy(
            donor.join(".claude").join("settings.local.json"),
            project.join(".claude").join("settings.local.json"),
        )
        .unwrap();

        let tree = core.worktree_add(&project, "fix", &[]).unwrap();
        assert!(Path::new(&tree).join(".git").exists());
    }

    // A worktree made before its project had the hooks gets them when a
    // session starts or resumes in it.
    #[test]
    fn a_session_in_a_worktree_without_the_hooks_brings_them() {
        let (_base, home, project) = hooked_repository("worktree-hooks-later", &[]);
        let core = Core::at_home(Arc::new(Recorder::default()), Some(home.clone()));
        core.hook_install(&project, &[]).unwrap();
        // A tree made without them, as one from before they were shared.
        let tree = PathBuf::from(git::worktree_add(&project, "old").unwrap());
        let hooked =
            |folder: &Path| hook::test_status(&home, folder, &[], &HashMap::new()).installed;
        assert!(!hooked(&tree));

        core.hooks_for("claude-code", &project, Some(&tree), None);
        assert!(hooked(&tree));

        // A folder that is not one of the project's worktrees is left alone.
        let other = home.join("other");
        std::fs::create_dir_all(&other).unwrap();
        core.hooks_for("claude-code", &project, Some(&other), None);
        assert!(!other.join(".claude").exists());
    }

    // The account a session runs under reaches its harness's installer in
    // the form that installer takes it: Claude Code's server goes into
    // that account's state, and a session of Codex's under a directory of
    // the same name writes nothing there.
    #[test]
    fn a_session_in_a_worktree_brings_the_hooks_under_its_own_account() {
        let (_base, home, project) = hooked_repository("worktree-hooks-account", &[]);
        let core = Core::at_home(Arc::new(Recorder::default()), Some(home.clone()));
        core.hook_install(&project, &[]).unwrap();
        let work = home.join("work").join(".claude.json");
        let has_server = |tree: &Path| {
            let key = dunce::canonicalize(tree)
                .unwrap()
                .to_string_lossy()
                .to_string();
            hook::read_settings(&work)
                .get("projects")
                .and_then(|projects| projects.get(&key))
                .and_then(|project| project.get("mcpServers"))
                .and_then(|servers| servers.get(crate::adapter::SERVER_NAME))
                .is_some()
        };
        for (agent, name, served) in [
            ("claude-code", "claude", true),
            ("codex", "codex", false),
            ("nobody", "nobody", false),
        ] {
            let tree = PathBuf::from(git::worktree_add(&project, name).unwrap());
            core.hooks_for(agent, &project, Some(&tree), Some("~/work"));
            assert!(
                hook::test_status(&home, &tree, &[], &HashMap::new()).installed,
                "{agent}"
            );
            assert_eq!(has_server(&tree), served, "{agent}");
        }
    }

    #[test]
    fn a_pty_is_never_zero_sized() {
        // FitAddon reports 0 before the pane has been laid out, and a pty of
        // zero columns makes a TUI draw nothing at all.
        let s = size(0, 0);
        assert_eq!((s.cols, s.rows), (1, 1));
    }

    #[test]
    fn passes_real_sizes_through() {
        let s = size(120, 40);
        assert_eq!((s.cols, s.rows), (120, 40));
        assert_eq!((s.pixel_width, s.pixel_height), (0, 0));
    }

    #[test]
    fn detect_rejects_an_unknown_agent() {
        assert!(core().detect("not-an-agent").is_err());
    }

    #[test]
    fn detect_reports_capabilities_for_a_known_agent() {
        let report = core().detect("claude-code").unwrap();
        assert_eq!(report.id, "claude-code");
        assert!(report.caps.is_some());
    }

    #[test]
    fn session_ids_are_uuids_and_unique() {
        let a = new_session_id();
        let b = new_session_id();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36, "{a}");
        assert_eq!(a.matches('-').count(), 4, "{a}");
    }

    #[test]
    fn lists_the_directories_under_a_path_and_skips_the_hidden() {
        let dir = Scratch::absent("api-dirs");
        std::fs::create_dir_all(dir.join("beta")).unwrap();
        std::fs::create_dir_all(dir.join("Alpha")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("file.txt"), "").unwrap();

        let dirs = core().list_dirs(&dir.to_string_lossy()).unwrap();
        assert_eq!(
            dirs.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "beta"]
        );
        assert_eq!(dirs[1].path, dir.join("beta").to_string_lossy());
    }

    #[test]
    fn a_missing_directory_is_an_error_not_a_panic() {
        assert!(core().list_dirs("/definitely/not/here").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_ends_and_says_so_through_the_sink() {
        let recorder = Arc::new(Recorder::default());
        let core = core_with(recorder.clone());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let output: Output = Box::new({
            let seen = Arc::clone(&seen);
            move |bytes| {
                seen.lock().unwrap().extend_from_slice(bytes);
                true
            }
        });
        let id = core.shell(Path::new("/tmp"), 80, 24, |_| output).unwrap();
        core.pty_write(&id, b"exit 3\n").unwrap();
        // The shell is the system's `sh`, which reads no startup files before
        // it reads the line; the bound is only for a shell that never ends.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        while recorder.events.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let events = recorder.events.lock().unwrap();
        let (name, payload) = events.first().expect("the end was announced");
        assert_eq!(name, pty::SESSION_ENDED);
        assert_eq!(payload["id"], id);
        assert_eq!(payload["code"], 3);
        assert_eq!(payload["clean"], false);
    }

    /// A harness Chord does not drive, whose records are a fixed list, a
    /// fixed title and a fixed history, and which sees the directory of the
    /// account the call names.
    struct Fixed;
    pub(crate) const FIXED_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("fixed"),
        product: Cow::Borrowed("Fixed"),
        name: Cow::Borrowed("Fixed"),
        binary: Cow::Borrowed("fixed"),
        dir_var: Cow::Borrowed("FIXED_HOME"),
        default_dir: Cow::Borrowed(".fixed"),
        setup: crate::adapter::Setup {
            command: None,
            link: Cow::Borrowed("https://example.test/install"),
            oldest: None,
        },
        sign_in: crate::adapter::SignIn {
            terminal: Cow::Borrowed("fixed"),
            ..crate::adapter::SignIn::GENERIC
        },
        conversation_policies: None,
        modes: Cow::Borrowed(&[]),
        caps: adapter::Caps {
            resumable: true,
            titles: true,
            acp: false,
            integrated: false,
            ..adapter::Caps::NONE
        },
        models: std::borrow::Cow::Borrowed(&[]),
        efforts: std::borrow::Cow::Borrowed(&[]),
        model_list_complete: false,
        model_prefix: std::borrow::Cow::Borrowed(""),
        judge_models: std::borrow::Cow::Borrowed(&[]),
        profiles: crate::adapter::ProfileWords::NONE,
        agent_alias: false,
        trust_scope: None,
        goal_check: Cow::Borrowed(""),
        goal_met_checked: false,
        reads_only: crate::adapter::ReadsOnlyHold::Edits,
    };
    static FIXED: Fixed = Fixed;

    impl adapter::Harness for Fixed {
        fn describe(&self) -> &adapter::Description {
            &FIXED_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn records(&self) -> Option<&dyn crate::records::Records> {
            Some(&FIXED)
        }
        fn agents(&self) -> Option<&dyn crate::agents::Agents> {
            Some(&FIXED)
        }
    }

    impl crate::agents::Agents for Fixed {
        fn installed(
            &self,
            _home: &Path,
            _project: &Path,
            dir: &Path,
        ) -> Vec<crate::agents::InstalledAgent> {
            vec![crate::agents::InstalledAgent {
                source: crate::agents::Source::Project,
                harness: String::new(),
                name: "Fixed agent".into(),
                description: "Does it.".into(),
                model: None,
                effort: None,
                reads_only: false,
                text: "You do it.".into(),
                path: dir.join("agent"),
                runs_as_itself: false,
            }]
        }
    }

    impl crate::records::Records for Fixed {
        fn list_many(
            &self,
            ctx: &crate::records::RecordsCtx,
            projects: &[PathBuf],
        ) -> Vec<Vec<transcripts::Transcript>> {
            projects
                .iter()
                .map(|project| {
                    vec![transcripts::Transcript {
                        id: "s-1".into(),
                        modified: 1,
                        began: None,
                        active: None,
                        size: 2,
                        title: Some(format!("{} in {}", project.display(), ctx.dir.display())),
                        cwd: None,
                    }]
                })
                .collect()
        }
        fn title(&self, _ctx: &crate::records::RecordsCtx, session: &str) -> Option<String> {
            (session == "s-1").then(|| "First".to_string())
        }
        fn history(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            session: &str,
        ) -> Result<crate::integrated::History, String> {
            if session != "s-1" {
                return Err("no such session".into());
            }
            Ok(crate::integrated::History {
                items: vec![crate::integrated::Said {
                    at: 7,
                    model: None,
                    event: crate::integrated::Event::message(
                        "m-1",
                        crate::integrated::MessageState::Sent,
                        None,
                    ),
                }],
                cut: false,
            })
        }
        fn going_on(
            &self,
            ctx: &crate::records::RecordsCtx,
            project: &Path,
            _cwd: Option<&Path>,
            session: &str,
            take: &crate::records::TakeUp,
        ) -> crate::going_on::GoingOn {
            crate::going_on::GoingOn {
                goes_on: take.always,
                briefing: Some(format!(
                    "{session} of {} in {}",
                    project.display(),
                    ctx.dir.display()
                )),
                ..crate::going_on::whole()
            }
        }
        fn held(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            session: &str,
        ) -> Option<String> {
            (session == "s-1").then(|| "e-1".to_string())
        }
        fn points(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            session: &str,
        ) -> Result<crate::integrated::Points, String> {
            Ok(crate::integrated::Points {
                points: vec![crate::integrated::Point {
                    message: format!("{session}: m-1"),
                    conversation: true,
                    files: false,
                    why: None,
                }],
                why: None,
            })
        }
        fn back(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            _session: &str,
            message: &str,
            _conversation: bool,
            _files: bool,
        ) -> Result<crate::records::GoingBack, String> {
            Err(format!("{message} is not kept"))
        }
    }

    /// The same harness with no records of its own.
    struct Unrecorded;
    const UNRECORDED_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("unrecorded"),
        ..FIXED_HARNESS
    };

    impl adapter::Harness for Unrecorded {
        fn describe(&self) -> &adapter::Description {
            &UNRECORDED_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
    }

    #[test]
    fn the_core_and_its_settings_store_validate_against_the_injected_registry() {
        let mut registry = adapter::Registry::default();
        registry.register(Arc::new(Fixed)).unwrap();
        let home = Scratch::new("api-registry-settings");
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        let agents = serde_json::json!({ "agents": [{
            "title": "Worker", "description": "Works on the task.",
            "model": { "harness": "fixed", "model": "small" }
        }] });
        core.settings_set(&agents).unwrap();
        let stored = core.settings_get().unwrap();
        assert_eq!(
            stored.settings.agents[0].model.as_ref().unwrap().harness,
            "fixed"
        );
        assert!(core
            .harnesses()
            .iter()
            .any(|description| description.id == "fixed"));
    }

    #[test]
    fn a_harness_s_records_are_served_through_its_adapter() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-records-fixed");
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let projects = [PathBuf::from("/p/a"), PathBuf::from("/p/b")];
        let own = home.join(".fixed");

        let listed = core.sessions_list(&projects[0], "fixed", None);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "s-1");
        assert_eq!(
            listed[0].title.as_deref(),
            Some(format!("/p/a in {}", own.display()).as_str())
        );

        let many = core.sessions_list_many(&projects, "fixed", Some("~/elsewhere"));
        let titles: Vec<_> = many
            .into_iter()
            .map(crate::records::Listing::rows)
            .map(|list| list[0].title.clone().unwrap())
            .collect();
        let elsewhere = home.join("elsewhere");
        assert_eq!(
            titles,
            [
                format!("/p/a in {}", elsewhere.display()),
                format!("/p/b in {}", elsewhere.display()),
            ]
        );

        assert_eq!(
            core.session_title("fixed", "s-1", None).as_deref(),
            Some("First")
        );
        assert_eq!(core.session_title("fixed", "s-2", None), None);

        let history = core
            .integrated_history("fixed", &projects[0], None, "s-1", None)
            .unwrap()
            .unwrap();
        assert_eq!(history.items.len(), 1);
        assert_eq!(history.items[0].at, 7);
        assert_eq!(
            core.integrated_history("fixed", &projects[0], None, "s-2", None)
                .unwrap_err(),
            "no such session"
        );
    }

    #[test]
    fn a_harness_without_records_or_an_adapter_has_no_past_sessions() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-records-none");
        registry.register(std::sync::Arc::new(Unrecorded)).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let projects = [PathBuf::from("/p/a"), PathBuf::from("/p/b")];
        for agent in ["unrecorded", "nobody"] {
            assert!(core.sessions_list(&projects[0], agent, None).is_empty());
            let many = core.sessions_list_many(&projects, agent, None);
            assert_eq!(many.len(), 2);
            assert!(many.into_iter().all(|list| list.rows().is_empty()));
            assert_eq!(core.session_title(agent, "s-1", None), None);
            assert!(core
                .integrated_history(agent, &projects[0], None, "s-1", None)
                .unwrap()
                .is_none());
        }
    }

    #[test]
    fn a_harness_s_records_say_how_its_conversations_go_on_and_whether_they_are_held() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-records-going-on");
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        registry.register(std::sync::Arc::new(Unrecorded)).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let project = Path::new("/p/a");

        let taken = core
            .taken_up(
                "fixed",
                project,
                None,
                "s-1",
                Some("~/elsewhere"),
                "t",
                true,
            )
            .unwrap();
        assert!(taken.goes_on);
        assert_eq!(
            taken.briefing,
            Some(format!(
                "s-1 of /p/a in {}",
                home.join("elsewhere").display()
            ))
        );
        assert!(core.integrated_held("fixed", project, None, "s-1", None));
        assert!(!core.integrated_held("fixed", project, None, "s-2", None));

        for agent in ["unrecorded", "nobody"] {
            for always in [false, true] {
                assert_eq!(
                    core.taken_up(agent, project, None, "s-1", None, "t", always)
                        .unwrap(),
                    crate::going_on::whole()
                );
            }
            assert!(!core.integrated_held(agent, project, None, "s-1", None));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_harness_s_records_say_where_its_conversations_go_back_to() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-records-going-back");
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        registry.register(std::sync::Arc::new(Unrecorded)).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let vars = HashMap::new();
        let started = crate::integrated::start(
            Arc::new(Recorder::default()),
            Arc::clone(&core.integrated),
            &crate::integrated::tests::Minting,
            &crate::integrated::tests::bare(&vars),
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        crate::integrated::tests::ready(&core.integrated, &started.id, "s-1");
        let run = |agent: &str| Run {
            harness_agent: None,
            agent: agent.into(),
            project: PathBuf::from("/p/a"),
            cwd: None,
            session: Some("s-1".into()),
            token: None,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };

        core.runs
            .lock()
            .unwrap()
            .insert(started.id.clone(), run("fixed"));
        let points = core.integrated_rewind_points(&started.id).unwrap();
        assert_eq!(points.points.len(), 1);
        assert_eq!(points.points[0].message, "s-1: m-1");
        assert_eq!(
            core.integrated_rewind(&started.id, "m-2", true, None)
                .unwrap_err(),
            "m-2 is not kept"
        );

        for agent in ["unrecorded", "nobody"] {
            core.runs
                .lock()
                .unwrap()
                .insert(started.id.clone(), run(agent));
            assert_eq!(
                core.integrated_rewind_points(&started.id).unwrap(),
                crate::integrated::Points::default()
            );
            assert_eq!(
                core.integrated_rewind(&started.id, "m-1", true, None)
                    .unwrap_err(),
                format!("{agent} cannot go back")
            );
        }
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    /// A fork asks the session forked be at rest and its harness fork, and
    /// starts nothing otherwise.
    #[cfg(unix)]
    #[test]
    fn a_fork_of_a_harness_that_cannot_fork_starts_nothing() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-fork-refused");
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let vars = HashMap::new();
        let started = crate::integrated::start(
            Arc::new(Recorder::default()),
            Arc::clone(&core.integrated),
            &crate::integrated::tests::Minting,
            &crate::integrated::tests::bare(&vars),
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        let fork = |message: Option<&str>| {
            core.integrated_start(
                None,
                "fixed",
                Path::new("/p/a"),
                None,
                None,
                Some("t-fork"),
                None,
                None,
                None,
                None,
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                LastChosen::default(),
                None,
                None,
                None,
                Some(Forking::From(ForkFrom {
                    run: started.id.clone(),
                    message: message.map(str::to_string),
                })),
                None,
                Default::default(),
                None,
                Default::default(),
            )
        };
        // Not ready yet, so not at rest.
        assert!(fork(None).is_err());
        crate::integrated::tests::ready(&core.integrated, &started.id, "s-1");
        let run = Run {
            harness_agent: None,
            agent: "fixed".into(),
            project: PathBuf::from("/p/a"),
            cwd: None,
            session: Some("s-1".into()),
            token: None,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        };
        core.runs.lock().unwrap().insert(started.id.clone(), run);
        assert_eq!(fork(None).unwrap_err(), "Fixed cannot fork a conversation");
        assert_eq!(
            fork(Some("m-1")).unwrap_err(),
            "Fixed cannot fork a conversation"
        );
        assert_eq!(core.integrated.ids(), vec![started.id.clone()]);
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    /// A machine with no window tells of each agent that runs: its token,
    /// project and harness as it was started, its title from the session
    /// store, and what it waits on.
    #[cfg(unix)]
    #[test]
    fn a_machine_with_no_window_holds_what_runs_with_its_kept_title() {
        let home = Scratch::new("api-held-headless");
        let core = Core::in_home(Arc::new(Recorder::default()), home.path().to_path_buf());
        let vars = HashMap::new();
        let started = crate::integrated::start(
            Arc::new(Recorder::default()),
            Arc::clone(&core.integrated),
            &crate::integrated::tests::Minting,
            &crate::integrated::tests::bare(&vars),
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        crate::integrated::tests::ready(&core.integrated, &started.id, "s-held");
        core.runs.lock().unwrap().insert(
            started.id.clone(),
            Run {
                harness_agent: None,
                agent: "claude".into(),
                project: PathBuf::from("/work/chord"),
                cwd: None,
                session: Some("s-held".into()),
                token: Some("t-held".into()),
                model: None,
                mode: Some("plan".into()),
                effort: None,
                config_dir: None,
                profile: None,
                instructions: None,
                start_only: false,
                afresh: false,
                compact_at: None,
                cache_ttl: None,
                reads_only: false,
                starter: None,
                made_worktree: false,
                account: None,
                plugin_start: None,
                continues: None,
                name: None,
                team: None,
                again: false,
                from_here: false,
                last_chosen: LastChosen::default(),
                joining: None,
                wrap_up_at: None,
                undo: None,
                compaction: None,
                hold: Default::default(),
                fork: None,
                unsaid_fork: None,
                policy: None,
                agent_settings: Default::default(),
            },
        );
        core.session_store_hand_over(crate::session_store::SessionData {
            names: [("s-held".to_string(), "Fix the relay".to_string())].into(),
            ..Default::default()
        })
        .unwrap();

        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!(row.token, "t-held");
        assert_eq!(row.project, "/work/chord");
        assert_eq!(row.harness, "claude");
        assert_eq!(row.conversation.as_deref(), Some("s-held"));
        assert_eq!(row.title.as_deref(), Some("Fix the relay"));
        assert_eq!(row.run.as_deref(), Some(started.id.as_str()));
        assert_eq!(row.mode.as_deref(), Some("plan"));
        assert!(!row.terminal);
        assert_eq!(row.running, Some(false));
        assert_eq!(row.waits, None);

        let line = |row: &crate::sessions_held::HeldRow| {
            row.waits_for.as_ref().map(|line| line.as_str().to_string())
        };
        assert_eq!(line(row), None);

        crate::integrated::tests::says(&core.integrated, &started.id, "shell c-1");
        crate::integrated::tests::says(&core.integrated, &started.id, "permission c-1");
        let rows = core.sessions_held();
        assert_eq!(rows[0].waits, Some(crate::sessions_held::Waits::Permission));
        assert_eq!(line(&rows[0]).as_deref(), Some("Wants to run cargo test"));

        crate::integrated::tests::says(&core.integrated, &started.id, "question q-1");
        let rows = core.sessions_held();
        assert_eq!(rows[0].waits, Some(crate::sessions_held::Waits::Question));
        assert_eq!(line(&rows[0]).as_deref(), Some("Password?"));
        assert_eq!(rows[0].running, Some(true), "a session asking is mid-turn");
        core.sessions_held_read("t-held", None).unwrap();
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    /// A machine with no window holds a conversation its store keeps under
    /// a named account's directory, under that account.
    #[cfg(unix)]
    #[test]
    fn a_kept_conversation_under_a_named_account_is_held_under_it() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-held-account");
        registry
            .register(std::sync::Arc::new(Reforking(&REFORKING_HARNESS)))
            .unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        let project = home.join("project").to_string_lossy().to_string();
        core.session_store_hand_over(crate::session_store::SessionData {
            mine: [(project.clone(), vec!["c-work".to_string()])].into(),
            tokens: [(
                "c-work".to_string(),
                crate::session_store::KeptToken {
                    token: "t-work".into(),
                    project: project.clone(),
                    team: None,
                    extra: Default::default(),
                },
            )]
            .into(),
            ..Default::default()
        })
        .unwrap();
        assert!(
            core.sessions_held().is_empty(),
            "no account names a directory"
        );

        core.settings()
            .unwrap()
            .set(
                &serde_json::json!({ "accounts": { "list": { "Work": { "directories": {
                "reforking": "~/.reforking-work"
            } } } } }),
            )
            .unwrap();
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].token, "t-work");
        assert_eq!(rows[0].harness, "reforking");
        assert_eq!(rows[0].harness_account.as_deref(), Some("Work"));
        assert_eq!(rows[0].run, None);
        assert_eq!(rows[0].reads_only, Some(true), "not kept, so reading only");

        std::fs::create_dir_all(&project).unwrap();
        let started = core.sessions_held_resume("t-work").unwrap();
        assert!(core.run(&started.id).unwrap().reads_only);
        let cautious = |id: &str| core.integrated_snapshot(id).unwrap().precaution;
        assert!(cautious(&started.id));
        core.sessions_held();
        let kept = || core.session_store_get().unwrap().data.reads_only;
        assert_eq!(kept().get("c-work"), None, "a precaution is not kept");
        // Turned to it by the user in that run, it is.
        let turn = |id: &str, on| {
            let none = Default::default();
            core.integrated_configure(id, None, None, None, Some(on), &none, None)
        };
        turn(&started.id, true).unwrap();
        assert!(!cautious(&started.id));
        core.sessions_held();
        assert_eq!(kept().get("c-work"), Some(&true));
        crate::integrated::stop(&core.integrated, &started.id).unwrap();

        core.session_store_update(
            &crate::session_store::Change::ReadsOnly {
                id: "c-work".into(),
                on: false,
            },
            None,
        )
        .unwrap();
        assert_eq!(core.sessions_held()[0].reads_only, Some(false));
        let started = core.sessions_held_resume("t-work").unwrap();
        assert!(!core.run(&started.id).unwrap().reads_only);
        let said = core
            .integrated_configure(
                &started.id,
                None,
                None,
                None,
                Some(true),
                &Default::default(),
                None,
            )
            .unwrap();
        assert!(said.reads_only, "switched to reading only as it runs");
        let row = core.sessions_held()[0].reads_only;
        let kept_now = kept().get("c-work").copied();
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
        let ended = core.sessions_held()[0].clone();
        assert_eq!(
            (row, kept_now, ended.run, ended.reads_only),
            (Some(true), Some(true), None, Some(true))
        );
    }

    /// A held session that no longer runs starts again from its
    /// conversation under the account its row names, in that account's
    /// directory for its harness, at its effort, under its profile and
    /// reading only as its row says. One that went on on another machine
    /// does not.
    #[cfg(unix)]
    #[test]
    fn a_held_session_starts_again_under_its_account() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-held-resume");
        registry
            .register(std::sync::Arc::new(Reforking(&REFORKING_HARNESS)))
            .unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        core.session_store()
            .unwrap()
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        core.settings()
            .unwrap()
            .set(
                &serde_json::json!({ "accounts": { "list": { "Work": { "directories": {
                "reforking": "~/.reforking-work"
            } } } } }),
            )
            .unwrap();
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let row: crate::sessions_held::HeldRow = serde_json::from_value(serde_json::json!({
            "token": "t-held", "project": project, "title": "Fix the relay",
            "harness": "reforking", "conversation": "c-1",
            "harnessAccount": "Work", "started": null, "lastTurn": null,
            "running": false, "cwd": null, "run": null,
            "effort": "high", "profile": "deep", "readsOnly": true
        }))
        .unwrap();
        let mut moved = row.clone();
        moved.token = "t-moved".into();
        core.sessions_held_here(vec![row, moved]);
        std::fs::create_dir_all(crate::home::dir(&home)).unwrap();
        std::fs::write(
            crate::home::dir(&home).join("moved-away.json"),
            r#"{ "t-moved": { "to": "m-2", "at": 1, "stage": "done" } }"#,
        )
        .unwrap();
        assert!(core
            .sessions_held_resume("t-moved")
            .unwrap_err()
            .contains("continues on another machine"));

        let started = core.sessions_held_resume("t-held").unwrap();
        let run = core.run(&started.id).unwrap();
        assert_eq!(run.session.as_deref(), Some("c-1"));
        assert_eq!(run.token.as_deref(), Some("t-held"));
        assert_eq!(run.config_dir.as_deref(), Some("~/.reforking-work"));
        assert_eq!(run.effort.as_deref(), Some("high"));
        assert_eq!(run.profile.as_deref(), Some("deep"));
        assert!(run.reads_only);
        assert_eq!(
            run.account.as_ref().and_then(|dirs| dirs.of("reforking")),
            Some("~/.reforking-work")
        );
        // The window has not told of the run yet; the core's own runs say
        // it runs, and a start under way refuses another.
        assert!(core
            .sessions_held_resume("t-held")
            .unwrap_err()
            .contains("runs already"));
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
        {
            // A window's own start of the session, under way.
            let _starting = Leading::new(&core.leading, Some("t-held"));
            assert!(core
                .sessions_held_resume("t-held")
                .unwrap_err()
                .contains("runs already"));
        }
        let _resuming = core.sessions_held.resuming("t-held").unwrap();
        assert!(core.sessions_held.resuming("t-held").is_none());
        assert!(core
            .sessions_held_resume("t-held")
            .unwrap_err()
            .contains("runs already"));
    }

    /// A core whose window holds the ended session `t-held` of a project,
    /// on a harness that runs `cat`: the core, its events and the project.
    #[cfg(unix)]
    pub(super) fn held_by_a_window(name: &str) -> (Core, Arc<Recorder>, Scratch, PathBuf) {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new(name);
        registry
            .register(std::sync::Arc::new(Reforking(&REFORKING_HARNESS)))
            .unwrap();
        let recorder = Arc::new(Recorder::default());
        let core =
            Core::at_home_with_registry(recorder.clone(), Some(home.to_path_buf()), registry);
        core.session_store()
            .unwrap()
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        core.sessions_held_here(vec![held_row(&project, None)]);
        (core, recorder, home, project)
    }

    #[cfg(unix)]
    pub(crate) fn phone_test_registry() -> adapter::Registry {
        struct Installed;
        impl crate::profiles::Profiles for Installed {
            fn list(&self, _: &Path) -> Vec<crate::profiles::Profile> {
                vec![crate::profiles::Profile {
                    name: "deep".into(),
                    model: None,
                    effort: None,
                    provider: None,
                    left_out: vec![],
                }]
            }
        }
        impl adapter::Harness for Installed {
            fn describe(&self) -> &adapter::Description {
                const DESCRIPTION: adapter::Description = adapter::Description {
                    caps: adapter::Caps {
                        compacts_at_figure: true,
                        has_profiles: true,
                        ..REFORKING_HARNESS.caps
                    },
                    ..REFORKING_HARNESS
                };
                &DESCRIPTION
            }
            fn profiles(&self) -> Option<&dyn crate::profiles::Profiles> {
                Some(self)
            }
            fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
                Some("cat".into())
            }
            fn signed_in(&self, ctx: &adapter::AccountCtx<'_>) -> Option<bool> {
                ctx.home.join("signed-out").exists().then_some(false)
            }
            fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                unreachable!()
            }
            fn resume(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
                unreachable!()
            }
            fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
                Some(&Launching)
            }
        }
        adapter::Registry::for_test(vec![Arc::new(Installed)])
    }

    #[cfg(unix)]
    #[test]
    fn phone_start_checks_the_open_project_and_replays_a_headless_run() {
        use crate::account_crypto::wire::Platform;
        use crate::caller::{from_device, RelayDevice};
        use serde_json::json;

        let home = Scratch::new("phone-start");
        let project = home.join("empty");
        let chats = crate::chats::path(&home);
        for path in [&project, &chats] {
            std::fs::create_dir_all(path).unwrap();
        }
        let registry = phone_test_registry();
        let recorder = Arc::new(Recorder::default());
        let core = Arc::new(Core::at_home_with_registry(
            recorder.clone(),
            Some(home.to_path_buf()),
            registry,
        ));
        core.serve_phone_projects();
        core.session_store_hand_over(Default::default()).unwrap();
        core.plugin_projects(vec![
            project.to_string_lossy().into_owned(),
            chats.to_string_lossy().into_owned(),
        ])
        .unwrap();
        let id = new_session_id();
        let call = |method: &str, params| {
            from_device(
                Some(RelayDevice {
                    id: [4; 16].into(),
                    platform: Some(Platform::Android),
                }),
                || crate::protocol::dispatch(&core, method, params, |_| Box::new(|_| true)),
            )
        };
        let start = |path: &Path, agent: &str| {
            call(
                "phone_start",
                json!({"id":id,"project":path,"agent":agent,"text":"Hello"}),
            )
        };
        assert!(call("integrated_start", json!({}))
            .unwrap_err()
            .contains("computer"));
        assert!(call("plugin_projects", json!({"paths":[]})).is_err());
        core.phone_picks(
            HashMap::from([(
                project.to_string_lossy().into_owned(),
                Some("removed".into()),
            )]),
            HashMap::from([(
                project.to_string_lossy().into_owned(),
                HashMap::from([("reforking".into(), "deep".into())]),
            )]),
        );
        core.settings_set(&json!({"ownCompactAt":400_000})).unwrap();
        let projects = call("phone_projects", json!({})).unwrap();
        assert_eq!(projects.as_array().unwrap().len(), 1);
        assert_eq!(projects[0]["value"], json!(project));
        assert_eq!(projects[0]["agents"][0]["value"], "reforking");
        assert_eq!(projects[0]["agents"][0]["unverified"], true);
        assert!(start(&home, "reforking")
            .unwrap_err()
            .contains("Open this project"));
        assert!(start(&chats, "reforking").is_err());
        assert!(start(&project, "missing").unwrap_err().contains("Install"));
        std::fs::write(home.join("signed-out"), "").unwrap();
        let unavailable = call("phone_projects", json!({})).unwrap();
        assert_eq!(unavailable[0]["agents"], json!([]));
        assert_eq!(unavailable[0]["signedOut"], true);
        assert!(start(&project, "reforking")
            .unwrap_err()
            .contains("Sign in"));
        std::fs::remove_file(home.join("signed-out")).unwrap();
        let first = start(&project, "reforking").unwrap();
        core.plugin_projects(vec![]).unwrap();
        assert_eq!(start(&project, "reforking").unwrap(), first);
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].token, first["token"]);
        let run = rows[0].run.as_deref().unwrap();
        let settings = core.run(run).unwrap();
        assert_eq!(settings.profile.as_deref(), Some("deep"));
        assert_eq!(settings.compact_at, Some(400_000));
        assert_eq!(core.started_entry(run).unwrap().about["phoneStart"], true);
        assert_eq!(
            std::fs::read_to_string(project.join("launched"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        core.integrated_stop(run).unwrap();
        let parent = dunce::canonicalize(home.path()).unwrap();
        let create = |id: &str, name: &str| {
            let made = call(
                "phone_project",
                json!({"op":"make","path":parent,"id":id,"name":name}),
            )
            .unwrap();
            assert_eq!(made["state"], "ready", "{made}");
        };
        let begin = |id: &str| {
            call(
                "phone_project",
                json!({"op":"start","id":id,"agent":"reforking","text":"First","trust":false}),
            )
            .unwrap()
        };
        let made = new_session_id();
        core.sessions_held_here(Vec::new());
        create(&made, "fresh");
        let answer = begin(&made);
        assert_eq!(answer["state"], "started", "{answer}");
        assert_eq!(begin(&made), answer);
        let fresh = parent.join("fresh");
        assert_eq!(
            std::fs::read_to_string(fresh.join("launched"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        let running = core
            .sessions_held()
            .into_iter()
            .find(|r| r.token == answer["token"])
            .unwrap();
        core.sessions_held_here(vec![running.clone()]);
        assert_eq!(core.sessions_held().len(), 1);
        core.sessions_held_here(Vec::new());
        assert!(core.sessions_held().is_empty());
        core.integrated_stop(running.run.as_deref().unwrap())
            .unwrap();
        let swapped = new_session_id();
        create(&swapped, "swapped");
        let dest = parent.join("swapped");
        std::fs::rename(&dest, parent.join("original")).unwrap();
        std::fs::create_dir(&dest).unwrap();
        assert_eq!(begin(&swapped)["kind"], "invalidPlace");
        assert!(!dest.join("launched").exists());
        drop(core);
        let reopened = Core::in_home(recorder, home.to_path_buf());
        let replay = from_device(
            Some(RelayDevice {
                id: [4; 16].into(),
                platform: Some(Platform::Android),
            }),
            || {
                crate::protocol::dispatch(
                    &reopened,
                    "phone_start",
                    json!({"id":id,"project":project,"agent":"reforking","text":"Hello"}),
                    |_| Box::new(|_| true),
                )
            },
        )
        .unwrap();
        assert_eq!(replay, first);
        assert!(reopened.integrated.ids().is_empty());
    }

    /// The window's row of `t-held`, with the run it follows.
    #[cfg(unix)]
    pub(super) fn held_row(project: &Path, run: Option<&str>) -> crate::sessions_held::HeldRow {
        serde_json::from_value(serde_json::json!({
            "token": "t-held", "project": project, "title": "Fix the relay",
            "harness": "reforking", "conversation": "c-1",
            "harnessAccount": null, "started": null, "lastTurn": null,
            "running": run.is_some(), "cwd": null, "run": run
        }))
        .unwrap()
    }

    /// The window's own start of `t-held` from its conversation, as a
    /// message to the ended row makes.
    #[cfg(unix)]
    fn window_starts_it(core: &Core, project: &Path) -> Result<crate::integrated::Started, String> {
        window_starts_it_on(core, project, None)
    }

    /// The window's start of `t-held` as `fork` says, a fork made again
    /// among them.
    #[cfg(unix)]
    fn window_starts_it_on(
        core: &Core,
        project: &Path,
        fork: Option<Forking>,
    ) -> Result<crate::integrated::Started, String> {
        core.integrated_start(
            None,
            "reforking",
            project,
            None,
            Some("c-1".into()),
            Some("t-held"),
            None,
            None,
            None,
            None,
            None,
            None,
            false,
            false,
            None,
            None,
            None,
            None,
            false,
            None,
            None,
            None,
            None,
            false,
            false,
            LastChosen::default(),
            None,
            None,
            None,
            fork,
            None,
            Default::default(),
            None,
            Default::default(),
        )
    }

    /// The runs of `t-held` that run here.
    #[cfg(unix)]
    fn runs_of_held(core: &Core) -> Vec<String> {
        let runs = core.runs.lock().unwrap().clone();
        core.integrated
            .ids()
            .into_iter()
            .filter(|id| core.integrated.running(id))
            .filter(|id| runs.get(id).and_then(|run| run.token.as_deref()) == Some("t-held"))
            .collect()
    }

    #[cfg(unix)]
    fn phone() -> crate::caller::By {
        crate::caller::By {
            client: "c-phone".into(),
            label: "Pixel".into(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn expiring_a_report_keeps_the_main_checkout_of_a_running_conversation() {
        let (core, _recorder, home, main) = held_by_a_window("project-expiry");
        let linked = home.join("linked");
        let repo = git2::Repository::init(&main).unwrap();
        let sig = git2::Signature::now("Fixture", "test@example.org").unwrap();
        let tree = repo
            .find_tree(repo.index().unwrap().write_tree().unwrap())
            .unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, "base", &tree, &[])
            .unwrap();
        repo.worktree("linked", &linked, None).unwrap();
        core.report_projects(
            Some(1),
            vec![
                main.to_string_lossy().into_owned(),
                home.to_string_lossy().into_owned(),
            ],
        )
        .unwrap();
        let started = window_starts_it(&core, &linked).unwrap();
        let now = std::time::Instant::now();
        core.expire_projects(now, vec![]);
        core.expire_projects(now + std::time::Duration::from_secs(13 * 3600), vec![]);
        assert_eq!(
            *core.integrated.projects.lock().unwrap(),
            [dunce::canonicalize(main).unwrap()]
        );
        core.integrated_stop(&started.id).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_second_window_finds_the_live_run_and_a_stopped_run_can_restart() {
        let (core, _recorder, _home, project) = held_by_a_window("api-held-second-window");
        {
            let _starting = Leading::new(&core.leading, Some("t-held"));
            assert!(window_starts_it(&core, &project).is_err());
        }
        let first = window_starts_it(&core, &project).unwrap();
        let refused = window_starts_it(&core, &project).unwrap_err();
        assert_eq!(refused, format!("session already running: {}", first.id));
        assert_eq!(runs_of_held(&core), std::slice::from_ref(&first.id));
        core.integrated_stop(&first.id).unwrap();
        let next = window_starts_it(&core, &project).unwrap();
        assert_ne!(first.id, next.id);
        assert_eq!(runs_of_held(&core), std::slice::from_ref(&next.id));
        core.integrated_stop(&next.id).unwrap();
    }

    /// Runs `t-held` in a terminal that waits for a line.
    #[cfg(unix)]
    fn held_in_a_terminal(core: &Core, project: &Path) -> String {
        let mut command = portable_pty::CommandBuilder::new("/bin/sh");
        command.args(["-c", "read answer"]);
        command.cwd(project);
        let id = pty::spawn(
            Arc::clone(&core.sink),
            Arc::clone(&core.sessions),
            command,
            size(80, 24),
            |_| Box::new(|_| true),
            (),
        )
        .unwrap();
        core.sessions.bind_token(&id, "t-held");
        id
    }

    #[cfg(unix)]
    #[test]
    fn idle_child_remote_result_can_stay_unread() {
        let (core, _, _home, project) = held_by_a_window("remote-result");
        let mut row = held_row(&project, None);
        row.unread = true;
        core.sessions_held_here(vec![row]);
        assert!(!core.close_idle_child("t-held", "c-1", None, false));
        assert!(core.close_idle_child("t-held", "c-1", None, true));
    }

    #[cfg(unix)]
    #[test]
    fn idle_child_stop_finds_a_run_without_a_window_row() {
        let (core, _, _home, project) = held_by_a_window("no-window-stop");
        let started = window_starts_it(&core, &project).unwrap();
        core.runs
            .lock()
            .unwrap()
            .get_mut(&started.id)
            .unwrap()
            .starter = Some("away".into());
        core.sessions_held.window_closed();
        assert!(core
            .stop_child(project.to_str().unwrap(), "c-1", "away")
            .unwrap());
        assert!(!core.integrated.running(&started.id));
    }

    #[cfg(unix)]
    #[test]
    fn idle_child_checks_device_presence_and_a_terminal_line() {
        let (core, _, _home, project) = held_by_a_window("idle-pty");
        let close = |run| core.close_idle_child("t-held", "c-1", run, false);
        core.sessions_held_open("t-held", true, false).unwrap();
        assert!(!close(None));
        core.sessions_held_open("t-held", false, false).unwrap();
        assert!(close(None));
        let run = held_in_a_terminal(&core, &project);
        core.pty_write(&run, b"unfinished").unwrap();
        assert!(!close(Some(&run)));
        assert!(core.sessions.holding("t-held").is_some());
        core.pty_kill(&run).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn idle_child_stop_matches_an_outside_start_and_reports_a_missing_id() {
        let (core, _, _home, project) = held_by_a_window("outside-stop");
        let started = window_starts_it(&core, &project).unwrap();
        let mut row = held_row(&project, Some(&started.id));
        row.starter = Some(String::new());
        core.sessions_held_here(vec![row]);
        let stop = |conversation, starter| {
            core.stop_child(project.to_str().unwrap(), conversation, starter)
        };
        assert!(!stop("gone", "").unwrap());
        assert!(stop("c-1", "other").is_err());
        assert!(core.integrated.running(&started.id));
        stop("c-1", "").unwrap();
        assert!(!core.integrated.running(&started.id));
    }

    #[cfg(unix)]
    #[test]
    fn a_terminal_holds_its_token_against_an_integrated_start() {
        let (core, _recorder, _home, project) = held_by_a_window("api-held-terminal");
        let id = held_in_a_terminal(&core, &project);
        let attempt = window_starts_it(&core, &project);
        core.pty_kill(&id).unwrap();
        assert_eq!(
            attempt.unwrap_err(),
            format!("session already running: {id}")
        );
    }

    /// A phone starts a session the window holds again: every client is
    /// told of the start by the session's token, as the phone's, so the
    /// window's row follows the run; once the window says it does, the
    /// phone reads the run back, may not start it again, and what it sends
    /// the run reaches the window as the phone's.
    #[cfg(unix)]
    #[test]
    fn a_window_is_told_of_a_session_a_phone_started_again_and_follows_it() {
        let (core, recorder, _home, project) = held_by_a_window("api-held-phone");
        let no_output = |_: &str| -> Output { Box::new(|_: &[u8]| true) };
        let started = crate::protocol::dispatch_by(
            &core,
            "sessions_held_resume",
            serde_json::json!({ "token": "t-held" }),
            Some(phone()),
            no_output,
        )
        .unwrap();
        let id = started["id"].as_str().unwrap().to_string();
        let told: Vec<serde_json::Value> = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == crate::running::STARTED)
            .map(|(_, payload)| payload.clone())
            .collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["id"], id);
        assert_eq!(told[0]["kind"], "integrated");
        assert_eq!(told[0]["startedBy"]["client"], "c-phone");
        assert_eq!(told[0]["about"]["token"], "t-held");
        assert_eq!(told[0]["about"]["id"], "c-1");
        assert_eq!(told[0]["about"]["agent"], "reforking");
        assert_eq!(
            told[0]["about"]["project"],
            project.to_string_lossy().as_ref()
        );
        assert_eq!(runs_of_held(&core), vec![id.clone()]);

        // The window has not said it follows the run yet; the core's own
        // runs refuse another start from the phone, and the window's start
        // is the run's to follow, which the window does on being told.
        assert!(crate::protocol::dispatch_by(
            &core,
            "sessions_held_resume",
            serde_json::json!({ "token": "t-held" }),
            Some(phone()),
            no_output,
        )
        .unwrap_err()
        .contains("runs already"));
        core.sessions_held_here(vec![held_row(&project, Some(&id))]);
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].run.as_deref(), Some(id.as_str()));

        crate::integrated::tests::ready(&core.integrated, &id, "c-1");
        recorder.events.lock().unwrap().clear();
        crate::protocol::dispatch_by(
            &core,
            "integrated_send",
            serde_json::json!({
                "id": id,
                "message": "00000000-0000-4000-8000-000000000001",
                "text": "Sent from the phone",
                "sender": {"kind":"plugin","name":"Impostor"},
            }),
            Some(phone()),
            no_output,
        )
        .unwrap();
        let message = || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .find(|(name, payload)| {
                    name == crate::integrated::INTEGRATED_EVENT
                        && payload["type"] == "message"
                        && payload["text"] == "Sent from the phone"
                })
                .map(|(_, payload)| payload.clone())
        };
        let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let sent = loop {
            if let Some(sent) = message() {
                break sent;
            }
            assert!(
                std::time::Instant::now() < by,
                "the window is told of the phone's message"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(sent["id"], id);
        assert_eq!(sent["by"]["client"], "c-phone");
        assert_eq!(sent.get("sender"), None);
        crate::integrated::stop(&core.integrated, &id).unwrap();
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn taking_a_move_back_sends_the_queue_with_its_existing_author() {
        let (core, _recorder, home, project) = held_by_a_window("take-back-queue");
        let sender = crate::integrated::MessageSender::Chord;
        let msg = "00000000-0000-4000-8000-000000000003";
        core.authors.reserve(msg, Some(&sender)).unwrap();
        let event =
            serde_json::json!({"message":msg, "text":"keep going", "images":[], "sender":sender});
        crate::held_moves::save_queue(&home, "t-held", &[event]).unwrap();
        let started = window_starts_it(&core, &project).unwrap();
        assert!(crate::integrated::given(&core.integrated, &started.id, msg));
        assert_eq!(core.authors.get(msg), Some(sender));
        assert_eq!(runs_of_held(&core), std::slice::from_ref(&started.id));
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn a_queued_message_that_cannot_be_sent_is_kept_and_said_and_the_next_one_goes() {
        let (core, recorder, home, project) = held_by_a_window("bad-queue");
        let good = "00000000-0000-4000-8000-000000000004";
        let queue = [
            serde_json::json!({"message": "bad", "text": "of a later version", "images": [{"new": 1}]}),
            serde_json::json!({"message": good, "text": "keep going", "images": []}),
        ];
        crate::held_moves::save_queue(&home, "t-held", &queue).unwrap();
        let started = window_starts_it(&core, &project).unwrap();
        assert!(crate::integrated::given(
            &core.integrated,
            &started.id,
            good
        ));
        assert_eq!(
            crate::held_moves::queued(&home, "t-held").unwrap(),
            queue[..1]
        );
        let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let said = || {
            recorder.events.lock().unwrap().iter().any(|(_, payload)| {
                payload["type"] == "notice"
                    && payload["message"]
                        .as_str()
                        .is_some_and(|text| text.contains("of a later version"))
            })
        };
        while !said() {
            assert!(std::time::Instant::now() < by, "the conversation says so");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_damaged_mark_refuses_its_own_session_and_no_other() {
        let (core, _recorder, home, project) = held_by_a_window("damaged-move");
        let damaged = crate::held_moves::file(&home, "t-other");
        std::fs::create_dir_all(damaged.parent().unwrap()).unwrap();
        std::fs::write(damaged, "{").unwrap();
        assert!(core
            .check_move(Some("t-other"), None)
            .unwrap_err()
            .contains("moving"));
        assert!(core.check_move(None, Some("another-conversation")).is_ok());
        let started = window_starts_it(&core, &project).unwrap();
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
        let conversation = held_row(&project, None).conversation.unwrap();
        std::fs::write(crate::held_moves::file(&home, "t-held"), "{").unwrap();
        assert!(core
            .check_move(None, Some(&conversation))
            .unwrap_err()
            .contains("moving"));
    }

    /// Keeps `t-held` as a session that moved here from Juniper.
    #[cfg(all(unix, not(target_env = "musl")))]
    fn moved_here(home: &Path, going_back: bool) -> PathBuf {
        let file = crate::home::dir(home).join(crate::held_moves::MOVED_HERE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let entry = serde_json::json!({
            "movedAt": 1, "goingBack": going_back,
            "continued": {"machine": "Juniper", "placed": {"session": "c-1"}},
        });
        std::fs::write(&file, serde_json::json!({ "t-held": entry }).to_string()).unwrap();
        file
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn what_starts_work_in_a_session_that_moved_here_ends_its_way_back() {
        type Starts = (&'static str, serde_json::Value);
        let goal = |generation: Option<&str>| {
            serde_json::json!({
                "conversation": "c-1", "harness": "reforking", "objective": "Ship it",
                "generation": generation,
            })
        };
        let ways: [Starts; 8] = [
            (
                "integrated_send",
                serde_json::json!({"message": "00000000-0000-4000-8000-000000000011", "text": "Go on"}),
            ),
            (
                "integrated_answer",
                serde_json::json!({"request": "none", "choice": "allow"}),
            ),
            (
                "integrated_reply",
                serde_json::json!({"request": "none", "answers": [["Yes"]]}),
            ),
            ("integrated_compact", serde_json::json!({})),
            (
                "integrated_run",
                serde_json::json!({"command": "00000000-0000-4000-8000-000000000012", "text": "ls"}),
            ),
            (
                "integrated_review",
                serde_json::json!({"target": {"type": "uncommittedChanges"}}),
            ),
            ("goal_set", goal(None)),
            ("goal_resume", goal(Some("g-1"))),
        ];
        for (method, mut params) in ways {
            let (core, _recorder, home, project) = held_by_a_window("moved-here-goes-on");
            let started = window_starts_it(&core, &project).unwrap();
            crate::integrated::tests::ready(&core.integrated, &started.id, "c-1");
            let file = moved_here(&home, false);
            params["id"] = started.id.clone().into();
            params["session"] = started.id.clone().into();
            let result = crate::protocol::dispatch_by(&core, method, params, Some(phone()), |_| {
                Box::new(|_: &[u8]| true)
            });
            if matches!(method, "integrated_answer" | "integrated_reply") {
                // Neither request exists. The rejected answer leaves Undo intact.
                assert!(result.is_err(), "{method}");
                assert!(file.exists(), "{method}");
            } else {
                assert!(!file.exists(), "{method}");
                assert!(core.move_back("t-held").is_err());
            }
            crate::integrated::stop(&core.integrated, &started.id).unwrap();
        }
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn a_session_going_back_takes_no_start_and_no_message_here() {
        let (core, _recorder, home, project) = held_by_a_window("going-back");
        let started = window_starts_it(&core, &project).unwrap();
        crate::integrated::tests::ready(&core.integrated, &started.id, "c-1");
        let file = moved_here(&home, true);
        let why = core
            .integrated_send(&started.id, "m", "Go on", &[], &[])
            .unwrap_err();
        assert!(why.contains("going back to Juniper"), "{why}");
        assert!(file.exists());
        crate::integrated::stop_for_takeover(&core.integrated, &started.id).unwrap();
        for refused in [
            window_starts_it(&core, &project).map(|_| ()),
            core.check_move(None, Some("c-1")),
        ] {
            assert!(refused.unwrap_err().contains("going back to Juniper"));
        }
        assert!(core.check_move(Some("t-other"), Some("c-2")).is_ok());
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn a_run_is_over_before_its_session_goes_back() {
        let (core, _recorder, _home, project) = held_by_a_window("going-back-live");
        let started = window_starts_it(&core, &project).unwrap();
        assert!(core.integrated.holds(&started.id));
        core.end_runs_of("t-held").unwrap();
        assert!(!core.integrated.holds(&started.id));
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn a_session_in_a_terminal_here_does_not_go_back_until_that_is_closed() {
        let (core, _recorder, _home, project) = held_by_a_window("going-back-terminal");
        let id = held_in_a_terminal(&core, &project);
        let why = core.end_runs_of("t-held").unwrap_err();
        assert!(core.sessions.holds(&id), "the terminal runs on");
        core.pty_kill(&id).unwrap();
        assert_eq!(why, "It runs in a terminal here. Close that first.");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while core.sessions.holding("t-held").is_some() {
            assert!(std::time::Instant::now() < end, "the terminal never ended");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        core.end_runs_of("t-held").unwrap();
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn a_queued_message_sent_here_ends_the_way_back() {
        let (core, _recorder, home, project) = held_by_a_window("queued-goes-on");
        let started = window_starts_it(&core, &project).unwrap();
        crate::integrated::tests::ready(&core.integrated, &started.id, "c-1");
        let file = moved_here(&home, false);
        core.deliver_queue(&home, "t-held", &started.id);
        assert!(file.exists(), "nothing was sent");
        let waiting = serde_json::json!({
            "message": "00000000-0000-4000-8000-000000000013", "text": "Go on", "images": []
        });
        crate::held_moves::save_queue(&home, "t-held", &[waiting]).unwrap();
        core.deliver_queue(&home, "t-held", &started.id);
        assert!(!file.exists());
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
    }

    #[test]
    #[cfg(all(unix, not(target_env = "musl")))]
    fn moving_mark_refuses_the_window_and_phone_after_a_restart() {
        let (core, _recorder, home, project) = held_by_a_window("held-move");
        crate::held_moves::mark_for_test(&home, "t-held");
        assert!(core.check_move(None, Some("held-conversation")).is_err());
        assert!(window_starts_it(&core, &project)
            .unwrap_err()
            .contains("moving"));
        drop(core);
        let mut registry = crate::adapter::Registry::default();
        registry
            .register(Arc::new(Reforking(&REFORKING_HARNESS)))
            .unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        core.sessions_held_here(vec![held_row(&project, None)]);
        let result = crate::protocol::dispatch_by(
            &core,
            "sessions_held_resume",
            serde_json::json!({"token":"t-held"}),
            Some(phone()),
            |_| -> Output { Box::new(|_| true) },
        );
        assert!(result.unwrap_err().contains("moving"));
        assert!(!core.token_live("t-held"));
    }

    /// The phone's calls, as its app shapes them from the row it follows,
    /// in the order its conversation makes them when written to with no
    /// process running: the start by the token alone, the new run's
    /// snapshot, the message to the run with no images, a second start,
    /// and the read mark. The core starts the session once, the window is
    /// told the start and the message as the phone's, and the mark is
    /// shared with the window.
    #[cfg(unix)]
    #[test]
    fn a_phone_writing_to_a_held_session_starts_it_once_and_its_window_follows() {
        let (core, recorder, _home, project) = held_by_a_window("api-held-phone-calls");
        let no_output = |_: &str| -> Output { Box::new(|_: &[u8]| true) };
        let call = |method: &str, params: serde_json::Value| {
            crate::protocol::dispatch_by(&core, method, params, Some(phone()), no_output)
        };
        let told = |name: &str| -> Vec<serde_json::Value> {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(told, _)| told == name)
                .map(|(_, payload)| payload.clone())
                .collect()
        };

        let started = call(
            "sessions_held_resume",
            serde_json::json!({ "token": "t-held" }),
        )
        .unwrap();
        let id = started["id"].as_str().unwrap().to_string();
        let starts = told(crate::running::STARTED);
        assert_eq!(starts.len(), 1, "{starts:?}");
        assert_eq!(starts[0]["about"]["token"], "t-held");
        assert_eq!(starts[0]["startedBy"]["client"], "c-phone");

        let snapshot = call("integrated_snapshot", serde_json::json!({ "id": id })).unwrap();
        assert!(snapshot["state"].is_string(), "{snapshot}");

        core.sessions_held_here(vec![held_row(&project, Some(&id))]);
        crate::integrated::tests::ready(&core.integrated, &id, "c-1");
        call(
            "integrated_send",
            serde_json::json!({
                "id": id,
                "message": "00000000-0000-4000-8000-000000000002",
                "text": "Go on from the phone",
                "images": [],
            }),
        )
        .unwrap();
        let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let sent = loop {
            let found = told(crate::integrated::INTEGRATED_EVENT)
                .into_iter()
                .find(|event| {
                    event["type"] == "message" && event["text"] == "Go on from the phone"
                });
            if let Some(sent) = found {
                break sent;
            }
            assert!(
                std::time::Instant::now() < by,
                "the window is told of the phone's message"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(sent["id"], id);
        assert_eq!(sent["by"]["client"], "c-phone");
        assert_eq!(sent.get("sender"), None);

        let again = call(
            "sessions_held_resume",
            serde_json::json!({ "token": "t-held" }),
        )
        .unwrap_err();
        assert!(again.contains("runs already"), "{again}");
        assert_eq!(told(crate::running::STARTED).len(), 1);
        assert_eq!(runs_of_held(&core), vec![id.clone()]);

        call(
            "sessions_held_read",
            serde_json::json!({ "token": "t-held", "turn": 1_700_000_000_000u64 }),
        )
        .unwrap();
        let read = told(crate::sessions_held::SESSIONS_HELD_READ);
        assert_eq!(
            read,
            vec![serde_json::json!({ "token": "t-held", "turn": 1_700_000_000_000u64 })]
        );
        crate::integrated::stop(&core.integrated, &id).unwrap();
    }

    /// A device whose hello named no client is told as another device, so
    /// the window here never takes its start for its own.
    #[cfg(unix)]
    #[test]
    fn a_device_that_named_no_client_is_told_as_another_device() {
        let (core, recorder, _home, _project) = held_by_a_window("api-held-unnamed");
        let started = crate::protocol::dispatch_by(
            &core,
            "sessions_held_resume",
            serde_json::json!({ "token": "t-held" }),
            Some(crate::caller::By::default()),
            |_: &str| -> Output { Box::new(|_: &[u8]| true) },
        )
        .unwrap();
        let told = recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .find(|(name, _)| name == crate::running::STARTED)
            .map(|(_, payload)| payload.clone())
            .unwrap();
        assert_eq!(told["startedBy"]["client"], ANOTHER_DEVICE);
        crate::integrated::stop(&core.integrated, started["id"].as_str().unwrap()).unwrap();
    }

    /// The window's start of a session and another device's start of it
    /// again, at the same moment: whichever comes first starts it, and the
    /// other is refused, so it never runs twice.
    #[cfg(unix)]
    #[test]
    fn a_window_and_a_phone_starting_one_session_at_once_start_one_run() {
        let (core, _recorder, _home, project) = held_by_a_window("api-held-race");
        // The phone's start under way, on a thread of its own.
        let (held, hold) = std::sync::mpsc::channel();
        let (go, let_go) = std::sync::mpsc::channel::<()>();
        let window = std::thread::scope(|scope| {
            let core = &core;
            scope.spawn(move || {
                let _resuming = core.sessions_held.resuming("t-held").unwrap();
                held.send(()).unwrap();
                let_go.recv().unwrap();
            });
            hold.recv().unwrap();
            let window = window_starts_it(core, &project);
            go.send(()).unwrap();
            window
        });
        assert!(
            window
                .as_ref()
                .is_err_and(|why| why.contains("being started again on another device")),
            "{:?}",
            window.map(|started| started.id)
        );
        assert!(runs_of_held(&core).is_empty());

        // A fork made again is held back the same way.
        let fork = std::thread::scope(|scope| {
            let core = &core;
            let (held, hold) = std::sync::mpsc::channel();
            let (go, let_go) = std::sync::mpsc::channel::<()>();
            scope.spawn(move || {
                let _resuming = core.sessions_held.resuming("t-held").unwrap();
                held.send(()).unwrap();
                let_go.recv().unwrap();
            });
            hold.recv().unwrap();
            let again = UnsaidFork {
                from: "s-1".into(),
                at: 0,
                message: None,
                entry: None,
            };
            let fork = window_starts_it_on(core, &project, Some(Forking::Again(again)));
            go.send(()).unwrap();
            fork
        });
        assert!(
            fork.as_ref()
                .is_err_and(|why| why.contains("being started again on another device")),
            "{:?}",
            fork.map(|started| started.id)
        );
        assert!(runs_of_held(&core).is_empty());

        // The window's start under way refuses the phone's.
        {
            let _starting = Leading::new(&core.leading, Some("t-held"));
            assert!(core
                .sessions_held_resume("t-held")
                .unwrap_err()
                .contains("runs already"));
        }
    }

    /// On a machine with no window, such as `chord-remote`, a session a
    /// phone started again is the same one row, now with its run, told to
    /// other devices as changed; what it waits on is told too, phones
    /// starting it at once start it once, and once it ends the row has no
    /// run again.
    #[cfg(unix)]
    #[test]
    fn a_machine_with_no_window_holds_a_session_a_phone_started_again_as_one_row() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-held-headless-resume");
        registry
            .register(std::sync::Arc::new(Reforking(&REFORKING_HARNESS)))
            .unwrap();
        let recorder = Arc::new(Recorder::default());
        let core =
            Core::at_home_with_registry(recorder.clone(), Some(home.to_path_buf()), registry);
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let path = project.to_string_lossy().to_string();
        core.session_store_hand_over(crate::session_store::SessionData {
            mine: [(path.clone(), vec!["c-work".to_string()])].into(),
            tokens: [(
                "c-work".to_string(),
                crate::session_store::KeptToken {
                    token: "t-work".into(),
                    project: path.clone(),
                    team: None,
                    extra: Default::default(),
                },
            )]
            .into(),
            ..Default::default()
        })
        .unwrap();
        core.settings()
            .unwrap()
            .set(
                &serde_json::json!({ "accounts": { "list": { "Work": { "directories": {
                "reforking": "~/.reforking-work"
            } } } } }),
            )
            .unwrap();
        let told = || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == crate::sessions_held::SESSIONS_HELD)
                .map(|(_, payload)| payload.clone())
                .collect::<Vec<_>>()
        };
        core.tell_sessions_held();
        assert_eq!(told().len(), 1);

        let barrier = std::sync::Barrier::new(3);
        let started: Vec<String> = std::thread::scope(|scope| {
            let phones: Vec<_> = (0..3)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        crate::caller::acting(Some(phone()), || core.sessions_held_resume("t-work"))
                    })
                })
                .collect();
            phones
                .into_iter()
                .filter_map(|phone| phone.join().unwrap().ok())
                .map(|started| started.id)
                .collect()
        });
        assert_eq!(started.len(), 1, "one phone starts it");
        let id = started[0].clone();
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].token, "t-work");
        assert_eq!(rows[0].run.as_deref(), Some(id.as_str()));
        assert_eq!(rows[0].conversation.as_deref(), Some("c-work"));
        assert_eq!(rows[0].running, Some(false));

        core.tell_sessions_held();
        let changed = told().last().cloned().unwrap();
        assert_eq!(changed["rows"][0]["token"], "t-work");
        assert_eq!(changed["rows"][0]["run"], id);
        assert_eq!(changed["gone"], serde_json::json!([]));

        crate::integrated::tests::ready(&core.integrated, &id, "c-work");
        crate::integrated::tests::says(&core.integrated, &id, "question q-1");
        let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while core.sessions_held()[0].waits.is_none() {
            assert!(std::time::Instant::now() < by, "the question was not told");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let rows = core.sessions_held();
        assert_eq!(rows[0].waits, Some(crate::sessions_held::Waits::Question));
        assert_eq!(rows[0].running, Some(true));

        crate::integrated::stop(&core.integrated, &id).unwrap();
        let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while core.sessions_held()[0].run.is_some() {
            assert!(std::time::Instant::now() < by, "the run did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].token, "t-work");
    }

    /// A harness that forks, on an agent that makes its own ids.
    #[cfg(unix)]
    struct Forks;
    #[cfg(unix)]
    const FORKING_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("forking"),
        product: Cow::Borrowed("Forking"),
        caps: adapter::Caps {
            integrated: true,
            mints_own_id: true,
            forks: true,
            ..adapter::Caps::NONE
        },
        ..FIXED_HARNESS
    };

    #[cfg(unix)]
    impl adapter::Harness for Forks {
        fn describe(&self) -> &adapter::Description {
            &FORKING_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
            Some(&crate::integrated::tests::Minting)
        }
    }

    /// A fork answers the conversation it is on once ready, and is kept in
    /// the session store with where it came from only once something is
    /// said in it, as a harness keeps nothing of a fork before.
    #[cfg(unix)]
    #[test]
    fn a_fork_is_kept_with_where_it_came_from_once_it_says_something() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-fork-kept");
        registry.register(std::sync::Arc::new(Forks)).unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        let store = core.session_store().unwrap();
        store
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let start = |fork: Option<Forking>| {
            core.integrated_start(
                None,
                "forking",
                &project,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                LastChosen::default(),
                None,
                None,
                None,
                fork,
                None,
                Default::default(),
                None,
                Default::default(),
            )
        };
        let parent = start(None).unwrap();
        crate::integrated::tests::ready(&core.integrated, &parent.id, "s-1");
        // The fork waits on its agent to be ready, which another thread
        // says once the fork's run is there.
        let sessions = Arc::clone(&core.integrated);
        let first = parent.id.clone();
        let readies = std::thread::spawn(move || {
            let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if let Some(id) = sessions.ids().into_iter().find(|id| *id != first) {
                    crate::integrated::tests::ready(&sessions, &id, "s-2");
                    return;
                }
                assert!(std::time::Instant::now() < by, "the fork did not start");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        });
        let forked = start(Some(Forking::From(ForkFrom {
            run: parent.id.clone(),
            message: None,
        })))
        .unwrap();
        readies.join().unwrap();
        assert_eq!(forked.session_id.as_deref(), Some("s-2"));
        assert!(store.get().unwrap().data.forks.is_empty());
        core.integrated_send(
            &forked.id,
            "00000000-0000-4000-8000-000000000001",
            "Go on",
            &[],
            &[],
        )
        .unwrap();
        let kept = store.get().unwrap().data.forks;
        assert_eq!(kept.len(), 1);
        assert_eq!(kept["s-2"].from, "s-1");
        assert_eq!(kept["s-2"].message, None);
        // A second message keeps it as it is.
        core.integrated_send(
            &forked.id,
            "00000000-0000-4000-8000-000000000002",
            "And on",
            &[],
            &[],
        )
        .unwrap();
        assert_eq!(store.get().unwrap().data.forks, kept);
        crate::integrated::stop(&core.integrated, &forked.id).unwrap();
        crate::integrated::stop(&core.integrated, &parent.id).unwrap();
    }

    /// A harness that forks, whose records keep only the ids ending
    /// `-kept`, say where a fork goes on from by the conversation and
    /// message, hold every entry but `e-gone` and no message `m-gone`, and
    /// whose sessions write how each was launched in their folder.
    #[cfg(unix)]
    struct Reforking(&'static adapter::Description);
    /// [`Reforking`] forking at a message too and taking the ids Chord
    /// chooses.
    #[cfg(unix)]
    const REFORKING_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("reforking"),
        product: Cow::Borrowed("Reforking"),
        caps: adapter::Caps {
            integrated: true,
            forks: true,
            forks_at_message: true,
            ..adapter::Caps::NONE
        },
        ..FIXED_HARNESS
    };
    /// [`Reforking`] forking from the end only and making its own ids.
    #[cfg(unix)]
    const REMINTING_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("reminting"),
        product: Cow::Borrowed("Reminting"),
        caps: adapter::Caps {
            integrated: true,
            mints_own_id: true,
            forks: true,
            ..adapter::Caps::NONE
        },
        ..FIXED_HARNESS
    };

    #[cfg(unix)]
    struct ReforkRecords;

    #[cfg(unix)]
    impl crate::records::Records for ReforkRecords {
        /// Lists `c-work` in each project under an account's own directory
        /// alone.
        fn list_many(
            &self,
            ctx: &crate::records::RecordsCtx,
            projects: &[PathBuf],
        ) -> Vec<Vec<transcripts::Transcript>> {
            let listed = || transcripts::Transcript {
                id: "c-work".into(),
                modified: 7,
                began: None,
                active: None,
                size: 0,
                title: None,
                cwd: None,
            };
            projects
                .iter()
                .map(|_| ctx.given.as_ref().map(|_| listed()).into_iter().collect())
                .collect()
        }
        fn title(&self, _ctx: &crate::records::RecordsCtx, _session: &str) -> Option<String> {
            None
        }
        fn command_file(
            &self,
            _: &crate::records::RecordsCtx,
            project: &Path,
            _: Option<&Path>,
            _: &str,
        ) -> Option<PathBuf> {
            Some(project.join("reply"))
        }
        fn history(
            &self,
            _ctx: &crate::records::RecordsCtx,
            project: &Path,
            _cwd: Option<&Path>,
            session: &str,
        ) -> Result<crate::integrated::History, String> {
            let text =
                std::fs::read_to_string(project.join("reply")).map_err(|_| "not read here")?;
            Ok(crate::integrated::History {
                items: vec![crate::integrated::Said {
                    at: 1,
                    model: None,
                    event: crate::integrated::Event::Text {
                        block: session.into(),
                        text,
                        parent: None,
                        done: true,
                        complete_reply: false,
                        may_offer_command: true,
                    },
                }],
                cut: false,
            })
        }
        fn going_on(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            session: &str,
            take: &crate::records::TakeUp,
        ) -> crate::going_on::GoingOn {
            if session.ends_with("-kept") {
                crate::going_on::whole()
            } else {
                crate::going_on::missing(take.notes)
            }
        }
        fn fork_at(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            session: &str,
            message: Option<&str>,
        ) -> Result<Option<String>, String> {
            if message == Some("m-gone") {
                return Err("no such message".into());
            }
            Ok(message.map(|message| format!("{session} before {message}")))
        }
        fn holds(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            _session: &str,
            entry: &str,
        ) -> bool {
            entry != "e-gone"
        }
    }

    /// Writes how a session was launched in its folder, one line per start.
    #[cfg(unix)]
    pub(crate) struct Launching;

    #[cfg(unix)]
    impl crate::integrated::Protocol for Launching {
        fn takes_command_results(&self) -> bool {
            true
        }
        fn name(&self) -> &'static str {
            "launching"
        }
        fn command(
            &self,
            launch: &crate::integrated::Launch,
        ) -> Result<crate::integrated::Prepared, String> {
            use std::io::Write;
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(launch.project.join("launched"))
                .unwrap();
            writeln!(
                log,
                "session={:?} resume={} fork={:?} at={:?}",
                launch.session, launch.resume, launch.fork, launch.resume_at
            )
            .unwrap();
            Ok(crate::integrated::Prepared {
                command: std::process::Command::new("cat"),
                files: vec![],
            })
        }
        fn driver(&self, _: &crate::integrated::Launch) -> Box<dyn crate::integrated::Driver> {
            crate::integrated::tests::fake_driver()
        }
        fn trusted(
            &self,
            _: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            _: &Path,
        ) -> bool {
            true
        }
        fn trust(
            &self,
            _: &Path,
            _: Option<&Path>,
            _: &HashMap<String, String>,
            _: &Path,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    #[cfg(unix)]
    impl adapter::Harness for Reforking {
        fn describe(&self) -> &adapter::Description {
            self.0
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
            Some(&Launching)
        }
        fn records(&self) -> Option<&dyn crate::records::Records> {
            Some(&ReforkRecords)
        }
    }

    /// A fork nothing was said in, started again after a restart, forks
    /// the conversation it was forked from again from the point it was
    /// first forked at, under its own id where its harness takes one and a
    /// new one where it makes its own, where the harness keeps nothing of
    /// it, and resumes where the harness keeps it. Either way it is kept
    /// in the session store with where it came from, and when, once
    /// something is said in it. Where it cannot be forked again it goes on
    /// as a fresh conversation, and its start says why.
    #[cfg(unix)]
    #[test]
    fn a_fork_nothing_was_said_in_starts_again_as_the_same_fork() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-fork-again");
        registry
            .register(std::sync::Arc::new(Reforking(&REFORKING_HARNESS)))
            .unwrap();
        registry
            .register(std::sync::Arc::new(Reforking(&REMINTING_HARNESS)))
            .unwrap();
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        let store = core.session_store().unwrap();
        store
            .hand_over(crate::session_store::SessionData::default())
            .unwrap();
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let unsaid = |message: Option<&str>, entry: Option<&str>| UnsaidFork {
            from: "s-1".into(),
            at: 5,
            message: message.map(str::to_string),
            entry: entry.map(str::to_string),
        };
        let again = |agent: &str, session: &str, unsaid: UnsaidFork| {
            // The fork waits on its agent to be ready, which another thread
            // says once its run is there, with the id it runs under: the
            // one Chord chose, or a new one where the agent makes its own.
            // An agent of an id beginning `s-dies` ends before it is ready.
            let sessions = Arc::clone(&core.integrated);
            let before = sessions.ids();
            let named = if agent == "reminting" {
                format!("{session}-new")
            } else {
                session.to_string()
            };
            let readies = std::thread::spawn(move || {
                let by = std::time::Instant::now() + std::time::Duration::from_secs(10);
                loop {
                    if let Some(id) = sessions.ids().into_iter().find(|id| !before.contains(id)) {
                        if named.starts_with("s-dies") {
                            crate::integrated::stop(&sessions, &id).unwrap();
                        } else {
                            crate::integrated::tests::ready(&sessions, &id, &named);
                        }
                        return;
                    }
                    assert!(std::time::Instant::now() < by, "the fork did not start");
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            });
            let started = core.integrated_start(
                None,
                agent,
                &project,
                None,
                Some(session.to_string()),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                LastChosen::default(),
                None,
                None,
                None,
                Some(Forking::Again(unsaid)),
                None,
                Default::default(),
                None,
                Default::default(),
            );
            readies.join().unwrap();
            started.unwrap()
        };
        let launched = || {
            let all = std::fs::read_to_string(project.join("launched")).unwrap();
            all.lines().last().unwrap().to_string()
        };
        let say = |id: &str, message: &str| {
            core.integrated_send(id, message, "Go on", &[], &[])
                .unwrap();
        };

        // Forked again before the same message, under its own id.
        let forked = again("reforking", "s-2", unsaid(Some("m-2"), None));
        assert_eq!(forked.session_id.as_deref(), Some("s-2"));
        assert_eq!(forked.fork, Some(unsaid(Some("m-2"), None)));
        assert_eq!(forked.unforked, None);
        assert_eq!(
            launched(),
            "session=Some(\"s-2\") resume=false fork=Some(\"s-1\") at=Some(\"s-1 before m-2\")"
        );
        assert!(store.get().unwrap().data.forks.is_empty());
        say(&forked.id, "00000000-0000-4000-8000-000000000001");
        let kept = store.get().unwrap().data.forks;
        assert_eq!(kept["s-2"].from, "s-1");
        assert_eq!(kept["s-2"].at, 5);
        assert_eq!(kept["s-2"].message.as_deref(), Some("m-2"));
        crate::integrated::stop(&core.integrated, &forked.id).unwrap();

        // From the point it was first forked at, which the original holds,
        // however the original went on since.
        let forked = again("reforking", "s-3", unsaid(None, Some("e-1")));
        assert_eq!(
            launched(),
            "session=Some(\"s-3\") resume=false fork=Some(\"s-1\") at=Some(\"e-1\")"
        );
        crate::integrated::stop(&core.integrated, &forked.id).unwrap();

        // Resumed where the harness keeps it.
        let resumed = again("reforking", "s-kept", unsaid(None, None));
        assert_eq!(resumed.session_id.as_deref(), Some("s-kept"));
        assert_eq!(
            launched(),
            "session=Some(\"s-kept\") resume=true fork=None at=None"
        );
        say(&resumed.id, "00000000-0000-4000-8000-000000000002");
        let kept = store.get().unwrap().data.forks;
        assert_eq!(kept["s-kept"].from, "s-1");
        assert_eq!(kept["s-kept"].message, None);
        crate::integrated::stop(&core.integrated, &resumed.id).unwrap();

        // Under the new id a harness that makes its own names.
        let minted = again("reminting", "s-4", unsaid(None, None));
        assert_eq!(minted.session_id.as_deref(), Some("s-4-new"));
        assert_eq!(minted.unforked, None);
        assert_eq!(
            launched(),
            "session=None resume=false fork=Some(\"s-1\") at=None"
        );
        say(&minted.id, "00000000-0000-4000-8000-000000000003");
        let kept = store.get().unwrap().data.forks;
        assert_eq!(kept["s-4-new"].from, "s-1");
        assert!(!kept.contains_key("s-4"));
        crate::integrated::stop(&core.integrated, &minted.id).unwrap();

        // Where it cannot be forked again it goes on fresh, and says why.
        let refusals = [
            (
                "reforking",
                unsaid(Some("m-gone"), None),
                "no such message".to_string(),
            ),
            (
                "reforking",
                unsaid(None, Some("e-gone")),
                NO_LONGER_HELD.to_string(),
            ),
            (
                "reminting",
                unsaid(Some("m-2"), None),
                crate::records::cannot_fork_at("Reminting"),
            ),
        ];
        // A fork whose agent ends before it is ready, made again or
        // resumed, goes on fresh too, and says why.
        for session in ["s-dies", "s-dies-kept"] {
            let fresh = again("reforking", session, unsaid(None, Some("e-1")));
            assert!(fresh.unforked.is_some());
            assert_eq!(fresh.fork, None);
            assert_ne!(fresh.session_id.as_deref(), Some(session));
            assert!(
                launched().ends_with("resume=false fork=None at=None"),
                "{}",
                launched()
            );
            crate::integrated::stop(&core.integrated, &fresh.id).unwrap();
        }
        for (agent, refused, why) in refusals {
            let fresh = again(agent, "s-5", refused);
            assert_eq!(fresh.unforked.as_deref(), Some(why.as_str()));
            assert_eq!(fresh.fork, None);
            assert_ne!(fresh.session_id.as_deref(), Some("s-5"));
            assert!(
                launched().ends_with("resume=false fork=None at=None"),
                "{}",
                launched()
            );
            say(&fresh.id, "00000000-0000-4000-8000-000000000004");
            assert!(store.get().unwrap().data.forks.len() == 3);
            crate::integrated::stop(&core.integrated, &fresh.id).unwrap();
        }
    }

    #[test]
    fn a_harness_s_installed_agents_follow_those_of_the_harnesses_before_it() {
        let mut registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-installed-agents");
        let agents = home.join(".claude").join("agents");
        std::fs::create_dir_all(&agents).unwrap();
        std::fs::write(
            agents.join("builder.md"),
            "---\nname: builder\ndescription: Builds.\n---\nYou build.\n",
        )
        .unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let project = home.join("project");
        let before = core.installed_agents(&project, &account::Dirs::default());
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].harness, "claude-code");

        registry.register(std::sync::Arc::new(Unrecorded)).unwrap();
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let after = core.installed_agents(&project, &account::Dirs::default());
        assert_eq!(after.len(), 2);
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1].name, "Fixed agent");
        assert_eq!(after[1].harness, FIXED_HARNESS.id);
        assert_eq!(after[1].path, home.join(".fixed").join("agent"));

        let named = core.installed_agents(
            &project,
            &account::Dirs::each(&[("claude-code", "~/c"), ("codex", "~/x")]),
        );
        assert_eq!(named[named.len() - 1].name, "Fixed agent");
        assert_eq!(
            named[named.len() - 1].path,
            home.join(".fixed").join("agent")
        );
    }

    #[test]
    fn an_added_adapter_is_listed_after_the_others_and_never_in_place_of_one() {
        let mut registry = crate::adapter::Registry::default();
        struct Shadow;
        const SHADOW_HARNESS: adapter::Description = adapter::Description {
            id: Cow::Borrowed("claude-code"),
            ..FIXED_HARNESS
        };

        impl adapter::Harness for Shadow {
            fn describe(&self) -> &adapter::Description {
                &SHADOW_HARNESS
            }
            fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
                None
            }
            fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
                Err("not started here".into())
            }
            fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
                Err("not started here".into())
            }
        }
        assert!(registry
            .register(std::sync::Arc::new(Shadow))
            .unwrap_err()
            .contains("claude-code"));
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        assert_eq!(
            registry.agent_ids(),
            ["claude-code", "codex", "antigravity", "fixed"]
        );
        assert_eq!(
            registry
                .adapter_for("claude-code")
                .unwrap()
                .describe()
                .product,
            "Claude Code"
        );
    }

    /// Each terminal start and resume of both harnesses, with no extra and
    /// with every one, as its command line, its environment and the files
    /// of its own it is given: for a session whose tool server is named on
    /// its command line, and for one whose configuration already names it.
    #[cfg(unix)]
    #[test]
    fn a_terminal_start_and_resume_are_as_pinned() {
        assert_eq!(
            terminal_launches(),
            include_str!("../fixtures/launch/terminal.txt")
        );
    }

    /// The pinned terminal starts and resumes, written out.
    #[cfg(unix)]
    fn terminal_launches() -> String {
        let home = Scratch::new("api-launch-pin");
        let bin = home.join("bin");
        let named = home.join("named");
        let configured = home.join("configured");
        let account = home.join("work");
        for dir in [&bin, &named, &configured, &account] {
            std::fs::create_dir_all(dir).unwrap();
        }
        crate::executable::write(bin.join("claude"), b"#!/bin/sh\n").unwrap();
        crate::executable::write(bin.join("codex"), b"#!/bin/sh\necho codex-cli 0.200.0\n")
            .unwrap();
        std::fs::write(
            account.join("fast.config.toml"),
            "model = \"gpt-6.1-terra\"\nmodel_reasoning_effort = \"high\"\n",
        )
        .unwrap();
        let daemon = hook::daemon_path(&home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();
        let command = daemon.to_string_lossy().to_string();
        let key = dunce::canonicalize(&configured)
            .unwrap()
            .to_string_lossy()
            .to_string();
        std::fs::write(
            account.join(".claude.json"),
            serde_json::json!({ "projects": { key: { "mcpServers": { "chord": {
                "type": "stdio", "command": command, "args": ["mcp"],
            } } } } })
            .to_string(),
        )
        .unwrap();
        std::fs::create_dir_all(configured.join(".codex")).unwrap();
        std::fs::write(
            configured.join(".codex").join("config.toml"),
            format!(
                "[mcp_servers.chord]\ncommand = {}\nargs = [\"mcp\"]\n",
                serde_json::Value::from(command.as_str())
            ),
        )
        .unwrap();
        let vars = HashMap::from([
            ("PATH".to_string(), bin.to_string_lossy().to_string()),
            ("CLAUDECODE".to_string(), "1".to_string()),
            ("CHORD_SESSION".to_string(), "the-parent".to_string()),
            ("KEEP_ME".to_string(), "yes".to_string()),
        ]);
        let core = core_at(&home);
        let told = "1. Direct the work.\n2. Report.";
        let mut out = String::new();
        for agent in ["claude-code", "codex"] {
            let (model, mode, resumed) = match agent {
                "claude-code" => (
                    "opus",
                    "acceptEdits",
                    "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f",
                ),
                _ => ("gpt-6.1", "auto", "thread-1"),
            };
            for (case, folder) in [
                ("none", &named),
                ("every extra, server named", &named),
                ("every extra, server configured", &configured),
            ] {
                let every = case != "none";
                for session in [None, Some(resumed)] {
                    let prepared = core.prepare(
                        agent,
                        folder,
                        None,
                        session.map(str::to_string),
                        every.then_some("the-token"),
                        every.then_some("Begin here."),
                        every.then_some(model),
                        every.then_some(mode),
                        None,
                        every.then_some("~/work"),
                        every.then_some("fast"),
                        every.then_some(told),
                        every,
                        every,
                        every.then_some(300_000),
                        every.then_some("1h"),
                        false,
                        None,
                        &crate::integrated::NO_AGENT_SETTINGS,
                        &vars,
                    );
                    let start = if session.is_some() { "resume" } else { "start" };
                    out.push_str(&format!("== {agent}, {start}, {case}\n"));
                    let prepared = match prepared {
                        Ok(prepared) => prepared,
                        Err(error) => {
                            out.push_str(&format!("error {error}\n"));
                            continue;
                        }
                    };
                    let mut lines = Vec::new();
                    for arg in prepared.command.get_argv() {
                        lines.push(format!("arg {}", arg.to_string_lossy()));
                    }
                    let mut env: Vec<String> = prepared
                        .command
                        .iter_full_env_as_str()
                        .map(|(key, value)| format!("env {key}={value}"))
                        .collect();
                    env.sort();
                    lines.extend(env);
                    for (n, path) in prepared.files.paths.iter().enumerate() {
                        lines.push(format!("file {n}"));
                        lines.push(std::fs::read_to_string(path).unwrap());
                    }
                    let mut text = lines.join("\n");
                    let unasked = crate::mcp::RUN_UNASKED
                        .iter()
                        .map(|tool| {
                            format!(
                                "arg -c\narg mcp_servers.chord.tools.{tool}.approval_mode=\"approve\"\n"
                            )
                        })
                        .collect::<String>();
                    text = text.replace(&unasked, "arg <each tool run unasked approved>\n");
                    let developer = adapter::codex_developer_instructions(
                        every,
                        None,
                        false,
                        every.then_some(told),
                    );
                    text = text.replace(
                        &serde_json::Value::from(developer).to_string(),
                        "<developer instructions>",
                    );
                    for (n, path) in prepared.files.paths.iter().enumerate() {
                        text = text.replace(&*path.to_string_lossy(), &format!("<file {n}>"));
                    }
                    if let (None, Some(id)) = (session, &prepared.session_id) {
                        text = text.replace(id.as_str(), "<session>");
                    }
                    let resolved = dunce::canonicalize(&home).unwrap();
                    text = text.replace(&*resolved.to_string_lossy(), "HOME");
                    text = text.replace(&*home.to_string_lossy(), "HOME");
                    out.push_str(&text);
                    out.push('\n');
                }
            }
        }
        out
    }

    /// The directory each agent's limits are held under: the account's,
    /// else the one the environment names, else the agent's own under the
    /// home; none for an agent whose limits are not read.
    #[test]
    fn the_limits_of_an_account_are_held_under_its_directory_as_pinned() {
        let home = Scratch::new("api-limits-dir");
        let core = core_at(&home);
        let none = HashMap::new();
        let (claude, codex) = (home.join("elsewhere-claude"), home.join("elsewhere-codex"));
        let named = HashMap::from([
            (
                "CLAUDE_CONFIG_DIR".to_string(),
                claude.to_string_lossy().to_string(),
            ),
            (
                "CODEX_HOME".to_string(),
                codex.to_string_lossy().to_string(),
            ),
        ]);
        let dir = |agent, config_dir, vars| core.limits_dir(agent, config_dir, vars);
        assert_eq!(dir("claude-code", None, &none), Some(home.join(".claude")));
        assert_eq!(dir("codex", None, &none), Some(home.join(".codex")));
        assert_eq!(dir("claude-code", None, &named), Some(claude.clone()));
        assert_eq!(dir("codex", None, &named), Some(codex.clone()));
        assert_eq!(
            dir("claude-code", Some("~/work"), &named),
            Some(home.join("work"))
        );
        assert_eq!(
            dir("codex", Some("~/work"), &named),
            Some(home.join("work"))
        );
        assert_eq!(dir("codex", Some("  "), &none), Some(home.join(".codex")));
        assert_eq!(dir("nobody", Some("~/work"), &named), None);
        assert_eq!(
            core.account_limits("nobody", None, true, true, None, None),
            None
        );
    }

    /// What a start gives Claude Code in its environment and where it is
    /// told to compact, and what another harness is told of compaction: the
    /// figure as asked, never the user's own.
    #[test]
    fn what_a_start_spends_and_compacts_at_for_each_harness_is_as_pinned() {
        let home = Scratch::new("api-spending-pin");
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let vars = HashMap::new();
        let spent = |agent, compact_at, cache_ttl| {
            spending(
                &home,
                agent,
                &project,
                None,
                Some("opus"),
                cache_ttl,
                compact_at,
                &vars,
            )
        };
        let on = vec![
            ("ENABLE_TOOL_SEARCH".to_string(), "true".to_string()),
            ("CLAUDE_CODE_PROMPT_CACHE_TTL".to_string(), "1h".to_string()),
        ];
        assert_eq!(
            spent("claude-code", Some(300_000), Some("1h")),
            (on, Some(300_000), false)
        );
        for agent in ["codex", "nobody"] {
            assert_eq!(
                spent(agent, Some(300_000), Some("1h")),
                (vec![], Some(300_000), false),
                "{agent}"
            );
            assert_eq!(spent(agent, None, None), (vec![], None, false), "{agent}");
        }
    }

    /// A harness Chord does not drive whose adapter reads its limits, each
    /// read answering with the account's directory as its plan.
    struct Metered;
    const METERED_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("metered"),
        product: Cow::Borrowed("Metered"),
        name: Cow::Borrowed("Metered"),
        binary: Cow::Borrowed("metered"),
        dir_var: Cow::Borrowed("METERED_HOME"),
        default_dir: Cow::Borrowed(".metered"),
        ..FIXED_HARNESS
    };
    static METERED: Metered = Metered;

    impl adapter::Harness for Metered {
        fn describe(&self) -> &adapter::Description {
            &METERED_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn limits(&self) -> Option<&dyn crate::limits::Reader> {
            Some(&METERED)
        }
    }

    impl crate::limits::Reader for Metered {
        fn read(
            &self,
            _env: &HashMap<String, String>,
            config_dir: Option<&Path>,
            _folder: &Path,
            _deadline: std::time::Instant,
        ) -> Result<crate::integrated::Event, crate::limits::Unread> {
            Ok(crate::integrated::Event::Limits {
                agent: "metered".into(),
                plan: Some(
                    config_dir.map_or("own".into(), |dir| dir.to_string_lossy().to_string()),
                ),
                windows: vec![],
                read_at: Some(1),
                taken_at: 1,
            })
        }
    }

    /// A harness whose limits read would start a sign-in, as Antigravity
    /// CLI's does, counting each read.
    struct Signing;
    const SIGNING_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("signing"),
        product: Cow::Borrowed("Signing"),
        name: Cow::Borrowed("Signing"),
        binary: Cow::Borrowed("signing"),
        dir_var: Cow::Borrowed(""),
        default_dir: Cow::Borrowed(".signing"),
        ..FIXED_HARNESS
    };
    static SIGNING: Signing = Signing;
    static SIGNING_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    impl adapter::Harness for Signing {
        fn describe(&self) -> &adapter::Description {
            &SIGNING_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn limits(&self) -> Option<&dyn crate::limits::Reader> {
            Some(&SIGNING)
        }
    }

    impl crate::limits::Reader for Signing {
        fn read(
            &self,
            env: &HashMap<String, String>,
            config_dir: Option<&Path>,
            folder: &Path,
            deadline: std::time::Instant,
        ) -> Result<crate::integrated::Event, crate::limits::Unread> {
            SIGNING_READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            METERED.read(env, config_dir, folder, deadline)
        }
        fn signs_in(&self) -> bool {
            true
        }
    }

    /// A harness whose read would start a sign-in is read only once a turn
    /// of the account has ended, by hand as on the schedule, and is given
    /// the account's directory though the account names none.
    #[test]
    fn a_read_that_could_start_a_sign_in_waits_for_a_turn_and_is_given_the_directory() {
        let mut registry = crate::adapter::Registry::default();
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        registry.register(std::sync::Arc::new(Signing)).unwrap();
        let home = Scratch::new("api-limits-signing");
        let core = core_at_with_registry(&home, registry.clone());
        let dir = home.join(".signing");
        std::fs::create_dir_all(&dir).unwrap();
        let reads = || SIGNING_READS.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            core.account_limits("signing", None, true, true, None, None),
            None
        );
        assert_eq!(reads(), 0);
        // Nor by hand: the refresh is refused, and says what it waits on.
        let told = core.refresh_limits("signing", None, None).unwrap();
        assert_eq!(told.refused, Some(crate::limits::Refused::Turn));
        assert_eq!(told.state.waits, Some(crate::limits::Wait::Turn));
        assert_eq!(told.limits, None);
        assert_eq!(reads(), 0);
        let read = core.account_limits(
            "signing",
            None,
            true,
            true,
            None,
            crate::limits::Turns::told(Some("w".into()), Some(1)),
        );
        assert_eq!(reads(), 1);
        assert_eq!(plan_of(read), Some(dir.to_string_lossy().to_string()));
    }

    /// A conversation harness that keeps the account directory each start
    /// is given, and refuses the start once it has. Its description says
    /// whether a variable moves its directory on the machine running it.
    struct Remote(&'static adapter::Description);
    static GIVEN_DIRS: std::sync::Mutex<Vec<(String, Option<String>)>> =
        std::sync::Mutex::new(Vec::new());
    const KEPT_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("kept"),
        dir_var: Cow::Borrowed(""),
        ..SIGNING_HARNESS
    };
    const MOVED_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("moved"),
        dir_var: Cow::Borrowed("HOME"),
        ..SIGNING_HARNESS
    };

    impl adapter::Harness for Remote {
        fn describe(&self) -> &adapter::Description {
            self.0
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
            Some(&crate::antigravity_acp::ANTIGRAVITY_ACP)
        }
        fn start(&self, ctx: &adapter::StartCtx) -> Result<adapter::Start, String> {
            GIVEN_DIRS
                .lock()
                .unwrap()
                .push((self.0.id.to_string(), ctx.config_dir.map(str::to_string)));
            Err("recorded".into())
        }
    }

    /// An account is here for a harness where its directory for the harness
    /// is on the machine, or where it names none for it.
    #[test]
    fn the_accounts_here_are_those_whose_directory_is_on_the_machine() {
        let home = Scratch::new("api-accounts-here");
        std::fs::create_dir_all(home.join(".claude-work")).unwrap();
        std::fs::write(home.join(".claude-file"), "").unwrap();
        let core = core_at(&home);
        let accounts = std::collections::BTreeMap::from([
            (
                "Work".to_string(),
                account::Dirs::one("claude-code", "~/.claude-work"),
            ),
            (
                "Away".to_string(),
                account::Dirs::one("claude-code", "~/.claude-away"),
            ),
            (
                "File".to_string(),
                account::Dirs::one("claude-code", "~/.claude-file"),
            ),
            ("Blank".to_string(), account::Dirs::one("claude-code", " ")),
            (
                "Codex".to_string(),
                account::Dirs::one("codex", "~/.codex-away"),
            ),
        ]);
        assert_eq!(
            core.accounts_here("claude-code", &accounts),
            ["Blank", "Codex", "Work"]
        );
        assert_eq!(
            core.accounts_here("codex", &accounts),
            ["Away", "Blank", "File", "Work"]
        );
        assert!(core
            .accounts_here("claude-code", &Default::default())
            .is_empty());
    }

    /// A window describes a harness by its own machine, so one whose
    /// account moves the harness's home may send a directory to a core
    /// where nothing moves it. That core starts the conversation with none.
    #[test]
    fn a_conversation_is_given_an_account_directory_only_where_a_variable_moves_it() {
        let mut registry = crate::adapter::Registry::default();
        registry
            .register(std::sync::Arc::new(Remote(&KEPT_HARNESS)))
            .unwrap();
        registry
            .register(std::sync::Arc::new(Remote(&MOVED_HARNESS)))
            .unwrap();
        let home = Scratch::new("api-integrated-account-dir");
        let core = core_at_with_registry(&home, registry);
        for agent in ["kept", "moved"] {
            let started = core.integrated_start(
                None,
                agent,
                &home,
                None,
                None,
                None,
                None,
                None,
                None,
                Some("~/.gemini-work"),
                None,
                None,
                false,
                false,
                None,
                None,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                Default::default(),
                None,
                None,
                None,
                None,
                None,
                Default::default(),
                None,
                Default::default(),
            );
            assert_eq!(started.err().as_deref(), Some("recorded"), "{agent}");
        }
        let given = GIVEN_DIRS.lock().unwrap().clone();
        assert_eq!(
            given,
            [
                ("kept".to_string(), None),
                ("moved".to_string(), Some("~/.gemini-work".to_string())),
            ]
        );
    }

    /// The plan a limits event says, where it is one.
    fn plan_of(event: Option<crate::integrated::Event>) -> Option<String> {
        match event {
            Some(crate::integrated::Event::Limits { plan, .. }) => plan,
            _ => None,
        }
    }

    /// A harness's limits are read through its adapter and held under its
    /// directory for the account, with no edit to the code that asks for
    /// them; one whose adapter reads none answers as an unknown id does.
    #[test]
    fn a_harness_s_limits_are_read_and_held_as_its_adapter_says() {
        let mut registry = crate::adapter::Registry::default();
        registry.register(std::sync::Arc::new(Metered)).unwrap();
        registry.register(std::sync::Arc::new(Fixed)).unwrap();
        let home = Scratch::new("api-limits-added");
        let core = core_at_with_registry(&home, registry.clone());
        let vars = HashMap::new();
        assert_eq!(
            core.limits_dir("metered", None, &vars),
            Some(home.join(".metered"))
        );
        let account = home.join("metered-work");
        assert_eq!(
            core.limits_dir("metered", Some("~/metered-work"), &vars),
            Some(account.clone())
        );
        // An account whose directory is not there is never read.
        assert_eq!(
            core.account_limits("metered", Some("~/metered-gone"), true, true, None, None),
            None
        );
        std::fs::create_dir_all(&account).unwrap();
        let read = core.account_limits("metered", Some("~/metered-work"), true, true, None, None);
        assert_eq!(plan_of(read), Some(account.to_string_lossy().to_string()));
        // Held for the account once read.
        let held = core.account_limits("metered", Some("~/metered-work"), false, false, None, None);
        assert_eq!(plan_of(held), Some(account.to_string_lossy().to_string()));
        let folder = Scratch::new("api-limits-added-folder");
        assert_eq!(
            plan_of(
                crate::limits::read(
                    &registry,
                    "metered",
                    &vars,
                    None,
                    &folder,
                    std::time::Duration::from_secs(1)
                )
                .ok()
            ),
            Some("own".to_string())
        );
        // One whose adapter reads none, and an id no adapter has.
        for agent in ["fixed", "nobody"] {
            assert_eq!(core.limits_dir(agent, None, &vars), None, "{agent}");
            assert_eq!(
                core.account_limits(agent, None, true, true, None, None),
                None,
                "{agent}"
            );
            assert_eq!(
                crate::limits::read(
                    &registry,
                    agent,
                    &vars,
                    None,
                    &folder,
                    std::time::Duration::from_secs(1)
                )
                .unwrap_err(),
                crate::limits::Unread::failed(format!("no limits are read for {agent}"))
            );
        }
    }

    /// Where Chord's own folder to read in cannot be made, the failure the
    /// window is told names no path.
    #[test]
    fn a_read_with_no_folder_of_chord_s_own_tells_no_path() {
        let mut registry = crate::adapter::Registry::default();
        registry.register(std::sync::Arc::new(Metered)).unwrap();
        let home = Scratch::new("api-limits-no-read-folder");
        let core = core_at_with_registry(&home, registry.clone());
        std::fs::create_dir_all(home.join("metered-work")).unwrap();
        // A file where Chord's own folder goes, so nothing can be made in it.
        std::fs::write(crate::home::dir(&home), "").unwrap();
        let told = core
            .account_limits_told("metered", Some("~/metered-work"), true, true, None, None)
            .unwrap();
        let failure = told.state.failure.unwrap();
        assert_eq!(
            failure.unread,
            crate::limits::Unread::failed("Chord's folder for the limits could not be made")
        );
        let said = serde_json::to_string(&failure).unwrap();
        assert!(!said.contains(&*home.to_string_lossy()), "{said}");
    }

    /// A harness Chord does not drive that starts in a terminal and keeps
    /// nothing of its own in its start, telling its command line what its
    /// launch was given.
    struct Launched;
    const LAUNCHED_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("launched"),
        product: Cow::Borrowed("Launched"),
        name: Cow::Borrowed("Launched"),
        binary: Cow::Borrowed("launched"),
        dir_var: Cow::Borrowed("LAUNCHED_HOME"),
        default_dir: Cow::Borrowed(".launched"),
        ..FIXED_HARNESS
    };

    impl Launched {
        fn surface(&self, ctx: &LaunchCtx, verb: &str, session: &str) -> Surface {
            let mut command = portable_pty::CommandBuilder::new("launched");
            command.arg(verb);
            command.arg(session);
            if let Some(model) = ctx.model {
                command.arg(model);
            }
            command.arg(if ctx.start.is_empty() {
                "empty start"
            } else {
                "start"
            });
            Surface::Pty(command)
        }
    }

    impl adapter::Harness for Launched {
        fn describe(&self) -> &adapter::Description {
            &LAUNCHED_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
            Ok(self.surface(ctx, "start", session))
        }
        fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
            Ok(self.surface(ctx, "resume", session))
        }
    }

    /// A harness's terminal start and resume are served through its
    /// adapter with no edit to the code that starts them, and one that keeps
    /// nothing of its own in its start is given none.
    #[test]
    fn a_harness_s_launch_is_served_as_its_adapter_says() {
        let mut registry = crate::adapter::Registry::default();
        registry.register(std::sync::Arc::new(Launched)).unwrap();
        let home = Scratch::new("api-launch-added");
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let core = core_at_with_registry(&home, registry.clone());
        let vars = HashMap::new();
        let argv = |session: Option<&str>| {
            core.prepare(
                "launched",
                &project,
                None,
                session.map(str::to_string),
                None,
                None,
                Some("big"),
                None,
                None,
                None,
                Some("a-profile"),
                None,
                false,
                true,
                Some(300_000),
                Some("1h"),
                false,
                None,
                &crate::integrated::NO_AGENT_SETTINGS,
                &vars,
            )
            .map(|prepared| {
                prepared
                    .command
                    .get_argv()
                    .iter()
                    .map(|arg| arg.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
            })
        };
        let started = argv(None).unwrap();
        assert_eq!(started[0], "launched");
        assert_eq!(started[1], "start");
        assert_eq!(&started[3..], ["big", "empty start"], "{started:?}");
        assert_eq!(
            argv(Some("s-1")).unwrap(),
            ["launched", "resume", "s-1", "big", "empty start"]
        );
    }

    /// The accounts the directory pins resolve under: the harnesses' own,
    /// then each of the settings pins' accounts as the settings read them.
    fn pinned_accounts() -> Vec<(String, Option<crate::settings::Account>)> {
        let list = serde_json::json!({
            "Both": { "claude": "~/.claude-work", "codex": "~/.codex-work" },
            "Claude alone": { "claude": "~/.claude-solo", "codex": null },
            "Codex alone": { "claude": null, "codex": "~/.codex-solo" },
            "Home": { "claude": "~", "codex": "~/.codex-home" },
            "Windows": { "claude": "C:\\Users\\ada\\.claude-win", "codex": "D:\\codex" }
        });
        let mut accounts = vec![("Default".to_string(), None)];
        for (name, account) in list.as_object().unwrap() {
            accounts.push((
                name.clone(),
                Some(serde_json::from_value(account.clone()).unwrap()),
            ));
        }
        accounts
    }

    /// The directory an account names for a harness, as the window hands
    /// it to the core.
    fn given<'a>(account: &'a crate::settings::Account, harness: &str) -> Option<&'a str> {
        account.directories.of(harness)
    }

    /// An account as the window hands it to the installs.
    fn dirs_of(account: &crate::settings::Account) -> account::Dirs {
        account.directories.clone()
    }

    /// The agents installed under an account, as the window asks for them.
    fn installed_under(
        core: &Core,
        project: &Path,
        account: Option<&crate::settings::Account>,
    ) -> Vec<crate::agents::InstalledAgent> {
        core.installed_agents(project, &account.map(dirs_of).unwrap_or_default())
    }

    /// A path as the pins write it: the home as HOME, and forward slashes,
    /// so it reads the same on every system.
    fn pinned_path(home: &Path, path: &Path) -> String {
        let text = path.to_string_lossy().to_string();
        let text = match dunce::canonicalize(home) {
            Ok(resolved) => text.replace(&*resolved.to_string_lossy(), "HOME"),
            Err(_) => text,
        };
        text.replace(&*home.to_string_lossy(), "HOME")
            .replace('\\', "/")
    }

    /// The directory each reader resolves for each harness under each
    /// account: the records, the limits, the agents installed, and the
    /// files an install, a removal and the migration edit per account.
    #[test]
    fn the_directories_of_each_account_are_as_pinned() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-account-dirs-pin");
        let core = core_at(&home);
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        for dir in [".claude", ".claude-work", ".claude-solo", ""] {
            let agents = home.join(dir).join("agents");
            std::fs::create_dir_all(&agents).unwrap();
            let name = if dir.is_empty() {
                "home"
            } else {
                dir.trim_start_matches('.')
            };
            std::fs::write(
                agents.join("agent.md"),
                format!("---\nname: {name}\ndescription: Works.\n---\nYou work.\n"),
            )
            .unwrap();
        }
        for dir in [".codex", ".codex-work", ".codex-solo", ".codex-home"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
            std::fs::write(
                home.join(dir).join("config.toml"),
                format!(
                    "[agents.{}]\ndescription = \"Works.\"\n",
                    dir.trim_start_matches('.')
                ),
            )
            .unwrap();
        }
        let vars = HashMap::new();
        let shown = |path: &Path| pinned_path(&home, path);
        let mut out = String::new();
        for (name, account) in pinned_accounts() {
            out.push_str(&format!("== {name}\n"));
            for harness in registry.harnesses() {
                let given = account
                    .as_ref()
                    .and_then(|account| given(account, &harness.id));
                let id = harness.id.as_ref();
                let registry = core.registry();
                if let Some((_, ctx)) = core.records(&registry, id, given) {
                    out.push_str(&format!(
                        "{id} records {} given {}\n",
                        shown(&ctx.dir),
                        ctx.given.as_deref().map_or("none".into(), shown)
                    ));
                }
                if let Some(dir) = core.limits_dir(id, given, &vars) {
                    out.push_str(&format!("{id} limits {}\n", shown(&dir)));
                }
            }
            for agent in installed_under(&core, &project, account.as_ref()) {
                out.push_str(&format!("agent {} {}\n", agent.name, shown(&agent.path)));
            }
            let accounts: Vec<account::Dirs> = account.iter().map(dirs_of).collect();
            let ctx = crate::installer::InstallCtx {
                home: &home,
                accounts: &accounts,
                env: &vars,
            };
            for adapter in registry.adapters() {
                let Some(installer) = adapter.installer() else {
                    continue;
                };
                let id = adapter.id();
                for (path, _) in installer.account_states(&ctx) {
                    out.push_str(&format!("{id} state {}\n", shown(&path)));
                }
                for (path, _) in installer.account_settings(&ctx) {
                    out.push_str(&format!("{id} settings {}\n", shown(&path)));
                }
                for (path, _, _) in installer.records(&ctx, &project, &project) {
                    out.push_str(&format!("{id} moved {}\n", shown(&path)));
                }
            }
        }
        assert_eq!(out, include_str!("../fixtures/accounts/directories.txt"));
    }

    /// What a terminal start of each harness under each account is given
    /// in its environment as the directory it runs on.
    #[cfg(unix)]
    #[test]
    fn the_directory_a_start_runs_on_under_each_account_is_as_pinned() {
        let registry = crate::adapter::Registry::default();
        let home = Scratch::new("api-account-launch-pin");
        let bin = home.join("bin");
        let project = home.join("project");
        for dir in [&bin, &project] {
            std::fs::create_dir_all(dir).unwrap();
        }
        crate::executable::write(bin.join("claude"), b"#!/bin/sh\n").unwrap();
        crate::executable::write(bin.join("codex"), b"#!/bin/sh\necho codex-cli 0.200.0\n")
            .unwrap();
        crate::executable::write(bin.join("agy"), b"#!/bin/sh\n").unwrap();
        let vars = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
        let core = core_at(&home);
        let mut out = String::new();
        // A start makes the directory it runs on, so the account whose
        // directories are Windows paths, relative here, is left out.
        for (name, account) in pinned_accounts()
            .into_iter()
            .filter(|(name, _)| name != "Windows")
        {
            out.push_str(&format!("== {name}\n"));
            for harness in registry.harnesses() {
                let given = account
                    .as_ref()
                    .and_then(|account| given(account, &harness.id));
                let prepared = core
                    .prepare(
                        &harness.id,
                        &project,
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        None,
                        given,
                        None,
                        None,
                        false,
                        false,
                        None,
                        None,
                        false,
                        None,
                        &crate::integrated::NO_AGENT_SETTINGS,
                        &vars,
                    )
                    .unwrap();
                let mut env: Vec<String> = prepared
                    .command
                    .iter_full_env_as_str()
                    .filter(|(key, _)| key.ends_with("_DIR") || key.ends_with("_HOME"))
                    .map(|(key, value)| format!("{} env {key}={value}", harness.id))
                    .collect();
                env.sort();
                for line in env {
                    out.push_str(&pinned_path(&home, Path::new(&line)));
                    out.push('\n');
                }
            }
        }
        assert_eq!(out, include_str!("../fixtures/accounts/launch.txt"));
    }

    /// A third harness, made up, whose adapter reads records, agents and
    /// limits and starts in a terminal, each under the directory it is
    /// given for the account, and which no code that reads accounts names.
    struct Third;
    const THIRD_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("third"),
        product: Cow::Borrowed("Third"),
        name: Cow::Borrowed("Third"),
        binary: Cow::Borrowed("third"),
        dir_var: Cow::Borrowed("THIRD_HOME"),
        default_dir: Cow::Borrowed(".third"),
        ..FIXED_HARNESS
    };
    static THIRD: Third = Third;

    impl adapter::Harness for Third {
        fn describe(&self) -> &adapter::Description {
            &THIRD_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            let mut command = portable_pty::CommandBuilder::new("third");
            if let Some(dir) = ctx.config_dir {
                command.env(THIRD_HARNESS.dir_var.as_ref(), dir);
            }
            Ok(Surface::Pty(command))
        }
        fn resume(&self, ctx: &LaunchCtx, session: &str) -> Result<Surface, String> {
            self.launch(ctx, session)
        }
        fn records(&self) -> Option<&dyn crate::records::Records> {
            Some(&THIRD)
        }
        fn agents(&self) -> Option<&dyn crate::agents::Agents> {
            Some(&FIXED)
        }
        fn limits(&self) -> Option<&dyn crate::limits::Reader> {
            Some(&METERED)
        }
    }

    impl crate::records::Records for Third {
        fn list_many(
            &self,
            _ctx: &crate::records::RecordsCtx,
            projects: &[PathBuf],
        ) -> Vec<Vec<transcripts::Transcript>> {
            projects.iter().map(|_| Vec::new()).collect()
        }
        fn title(&self, _ctx: &crate::records::RecordsCtx, _session: &str) -> Option<String> {
            None
        }
        fn history(
            &self,
            _ctx: &crate::records::RecordsCtx,
            _project: &Path,
            _cwd: Option<&Path>,
            _session: &str,
        ) -> Result<crate::integrated::History, String> {
            Err("no history".into())
        }
    }

    /// A third harness's directory for an account is stored in the
    /// settings file, kept through a write of something else, and resolved
    /// by the records, the limits, the agents installed, the installers'
    /// list of each account's directories and a start, with no edit to
    /// the code that reads accounts.
    #[test]
    fn a_third_harness_s_account_directory_is_stored_kept_and_resolved() {
        let mut registry = crate::adapter::Registry::default();
        registry.register(std::sync::Arc::new(Third)).unwrap();
        let home = Scratch::new("api-third-account");
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let store = crate::settings::Store::with_registry(
            &home,
            Arc::new(crate::events::testing::Recorder::default()),
            registry.clone(),
        );
        store
            .set(
                &serde_json::json!({ "accounts": { "list": { "Work": { "directories": {
                "claude-code": "~/.claude-work", "third": "~/.third-work"
            } } } } }),
            )
            .unwrap();
        store
            .set(&serde_json::json!({ "palette": "amber" }))
            .unwrap();
        let file: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!(
            file["accounts"]["list"]["Work"],
            serde_json::json!({
                "claude": "~/.claude-work",
                "codex": null,
                "directories": { "claude-code": "~/.claude-work", "third": "~/.third-work" }
            })
        );
        let account = store.load().settings.accounts.list["Work"]
            .directories
            .clone();
        let given = account.of("third");
        assert_eq!(given, Some("~/.third-work"));
        let work = home.join(".third-work");

        let core = core_at_with_registry(&home, registry.clone());
        let vars = HashMap::new();
        let registry = core.registry();
        let (_, ctx) = core.records(&registry, "third", given).unwrap();
        assert_eq!((ctx.dir, ctx.given), (work.clone(), Some(work.clone())));
        assert_eq!(core.limits_dir("third", given, &vars), Some(work.clone()));
        let agents = core.installed_agents(&project, &account);
        assert_eq!(agents.last().unwrap().path, work.join("agent"));
        assert_eq!(
            account::harness_dirs(&THIRD_HARNESS, &home, std::slice::from_ref(&account), &vars),
            vec![home.join(".third"), work.clone()]
        );
        let prepared = core
            .prepare(
                "third",
                &project,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                given,
                None,
                None,
                false,
                false,
                None,
                None,
                false,
                None,
                &crate::integrated::NO_AGENT_SETTINGS,
                &vars,
            )
            .unwrap();
        let named: Vec<(String, String)> = prepared
            .command
            .iter_full_env_as_str()
            .filter(|(key, _)| *key == THIRD_HARNESS.dir_var)
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        assert_eq!(
            named,
            [(
                THIRD_HARNESS.dir_var.to_string(),
                work.to_string_lossy().to_string()
            )]
        );
    }

    /// What a test's goal engine does when asked, in place of the stub.
    type OnAsk = Arc<
        dyn Fn(
                crate::goals::Ask,
                &crate::goals::Goal,
            ) -> Result<crate::goals::Goal, crate::goals::Refusal>
            + Send
            + Sync,
    >;

    /// A goal engine a test scripts: it records each request and admits a
    /// conversation named `off-…` as one whose own goals are off, which
    /// Chord's judge then runs.
    ///
    /// It sends its session commands as Claude Code's engine does: a set
    /// or resume of a goal that goes on sets it there, a clear or pause
    /// and a stop clear it. Each waits in `outbox`, by its message, for
    /// the test to answer it as a session would, the objective set or
    /// None for a clear.
    #[derive(Default)]
    pub(crate) struct Scripted {
        asked: Mutex<Vec<(String, crate::goals::Ask, String)>>,
        on_ask: Mutex<Option<OnAsk>>,
        stopped: Mutex<Vec<String>>,
        outbox: Mutex<std::collections::VecDeque<(String, Option<String>)>>,
        sent: Mutex<Vec<(String, crate::goals::Sent)>>,
    }

    impl Scripted {
        pub(crate) fn asks(&self, conversation: &str) -> Vec<crate::goals::Ask> {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .filter(|(asked, _, _)| asked == conversation)
                .map(|(_, ask, _)| *ask)
                .collect()
        }

        fn on_ask(&self, on_ask: OnAsk) {
            *self.on_ask.lock().unwrap() = Some(on_ask);
        }

        /// Sends the session a command for `ask` of `goal`, `objective` to
        /// set or None to clear, by the message it answers with.
        fn send(
            &self,
            target: &crate::goals::Target,
            ask: crate::goals::Ask,
            goal: &crate::goals::Goal,
            objective: Option<String>,
            at: Option<u64>,
            again: bool,
        ) -> String {
            let message = uuid::Uuid::new_v4().to_string();
            self.sent.lock().unwrap().push((
                message.clone(),
                crate::goals::Sent {
                    conversation: target.conversation.to_string(),
                    generation: goal.generation.clone(),
                    ask,
                    at,
                    again,
                },
            ));
            self.outbox
                .lock()
                .unwrap()
                .push_back((message.clone(), objective));
            message
        }

        /// The message of the oldest command not yet answered.
        fn next_message(&self) -> String {
            self.outbox.lock().unwrap().front().unwrap().0.clone()
        }

        /// The commands sent and not yet answered, oldest first.
        pub(crate) fn waiting(&self) -> Vec<Option<String>> {
            self.outbox
                .lock()
                .unwrap()
                .iter()
                .map(|(_, objective)| objective.clone())
                .collect()
        }
    }

    impl crate::goals::Engine for Scripted {
        fn admit(&self, target: &crate::goals::Target) -> Result<crate::goals::GoalEngine, String> {
            Ok(if target.conversation.starts_with("off-") {
                crate::goals::GoalEngine::Chord
            } else {
                crate::goals::GoalEngine::Native
            })
        }

        fn ask(
            &self,
            target: &crate::goals::Target,
            ask: crate::goals::Ask,
            goal: &crate::goals::Goal,
        ) -> Result<crate::goals::Goal, crate::goals::Refusal> {
            self.asked.lock().unwrap().push((
                target.conversation.to_string(),
                ask,
                goal.generation.clone(),
            ));
            // The command goes first, as Claude Code's engine sends it, so
            // a script of what the engine holds is given the goal linked to
            // it; one refused with nothing carried out is taken back.
            let mut linked = goal.clone();
            let message = match ask {
                crate::goals::Ask::Set | crate::goals::Ask::Resume | crate::goals::Ask::Restore => {
                    goal.goes_on().then(|| {
                        let at = crate::goals::asked_at();
                        let message = self.send(
                            target,
                            ask,
                            goal,
                            Some(goal.objective.clone()),
                            Some(at),
                            false,
                        );
                        linked.asked_natively(Some(message.clone()), at);
                        message
                    })
                }
                _ => Some(self.send(target, ask, goal, None, None, false)),
            };
            let on_ask = self.on_ask.lock().unwrap().clone();
            match on_ask {
                Some(on_ask) => on_ask(ask, &linked).inspect_err(|refusal| {
                    if let Some(message) = message.filter(|_| !refusal.unsettled) {
                        self.outbox.lock().unwrap().retain(|(m, _)| *m != message);
                        self.sent.lock().unwrap().retain(|(m, _)| *m != message);
                    }
                }),
                None => Ok(linked),
            }
        }

        fn stop(
            &self,
            target: &crate::goals::Target,
            goal: &crate::goals::Goal,
        ) -> Result<(), String> {
            self.stopped
                .lock()
                .unwrap()
                .push(target.conversation.to_string());
            self.send(target, crate::goals::Ask::Clear, goal, None, None, false);
            Ok(())
        }

        fn sent(&self, message: &str) -> Option<crate::goals::Sent> {
            let mut sent = self.sent.lock().unwrap();
            let at = sent.iter().position(|(m, _)| m == message)?;
            Some(sent.remove(at).1)
        }

        fn again(
            &self,
            target: &crate::goals::Target,
            sent: &crate::goals::Sent,
            goal: &crate::goals::Goal,
        ) -> Result<(), String> {
            if !sent.again {
                self.send(target, sent.ask, goal, None, None, true);
            }
            Ok(())
        }
    }

    /// A harness whose own goals the test scripts.
    struct Goaled(Arc<Scripted>);
    const GOALED_HARNESS: adapter::Description = adapter::Description {
        id: Cow::Borrowed("goaled"),
        caps: adapter::Caps {
            goals: Some(crate::goals::GoalEngine::Native),
            goal_budget: true,
            ..FIXED_HARNESS.caps
        },
        ..FIXED_HARNESS
    };

    impl adapter::Harness for Goaled {
        fn describe(&self) -> &adapter::Description {
            &GOALED_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn goals(&self) -> Option<&dyn crate::goals::Engine> {
            Some(self.0.as_ref())
        }
    }

    /// Which goal `goal` is and how it stands, leaving out its link to
    /// the session's setting of it, which the scripted engine makes anew
    /// for each set or restore as Claude Code's engine does.
    fn unlinked(goal: Option<crate::goals::Goal>) -> Option<crate::goals::Goal> {
        goal.map(|goal| crate::goals::Goal {
            native: None,
            ..goal
        })
    }

    /// A registry of the scripted harness, `goaled`, and one whose sessions
    /// take no goal, `fixed`, with the scripted harness's engine.
    pub(crate) fn goaled_registry() -> (adapter::Registry, Arc<Scripted>) {
        let engine = Arc::new(Scripted::default());
        let mut registry = adapter::Registry::default();
        registry
            .register(Arc::new(Goaled(Arc::clone(&engine))))
            .unwrap();
        registry.register(Arc::new(Fixed)).unwrap();
        (registry, engine)
    }

    /// A core with the scripted harness, its store there, and the engine.
    fn goaled_core(name: &str) -> (Scratch, Arc<Core>, Arc<Scripted>) {
        let (registry, engine) = goaled_registry();
        let home = Scratch::new(name);
        let core = Arc::new(Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        ));
        core.session_store_hand_over(crate::session_store::SessionData::default())
            .unwrap();
        (home, core, engine)
    }

    #[test]
    fn a_goal_request_with_a_target_it_cannot_take_reaches_no_engine() {
        let (_home, core, engine) = goaled_core("api-goal-targets");
        assert!(core.goal_set("", "goaled", None, "ship", None).is_err());
        assert!(core
            .goal_set("c1", "nothing-such", None, "ship", None)
            .is_err());
        assert_eq!(
            core.goal_set("c1", "fixed", None, "ship", None)
                .unwrap_err(),
            "Fixed sessions take no goal"
        );
        assert_eq!(
            core.goal_set("c1", "goaled", Some("s-gone"), "ship", None)
                .unwrap_err(),
            "no session s-gone runs here"
        );
        assert!(core.goal_set("c1", "goaled", None, "  ", None).is_err());
        assert!(core
            .goal_set("c1", "goaled", None, "ship", Some(0))
            .is_err());
        assert!(core.goal_pause("", "goaled", None, "g").is_err());
        assert!(core
            .goal_clear("c1", "goaled", Some("s-gone"), "g")
            .is_err());
        assert!(engine.asked.lock().unwrap().is_empty());
        assert!(crate::goals::JUDGE.asked("c1").is_empty());
        // Nor without a store to keep the goal in.
        let home = Scratch::new("api-goal-no-store");
        let mut registry = adapter::Registry::default();
        registry
            .register(Arc::new(Goaled(Arc::clone(&engine))))
            .unwrap();
        let bare = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        assert!(bare.goal_set("c1", "goaled", None, "ship", None).is_err());
        assert!(engine.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn the_harness_s_engine_says_per_session_who_runs_the_goal() {
        use crate::goals::{Ask, GoalEngine, Kept};
        let (_home, core, engine) = goaled_core("api-goal-engines");
        let own = core.goal_set("on-1", "goaled", None, "ship", None).unwrap();
        let judged = core
            .goal_set("off-1", "goaled", None, "ship", None)
            .unwrap();
        assert_eq!(own.engine, Kept::Known(GoalEngine::Native));
        assert_eq!(judged.engine, Kept::Known(GoalEngine::Chord));
        let store = core.session_store().unwrap();
        assert_eq!(store.goal("off-1").unwrap().unwrap().engine, judged.engine);
        // Later requests go to the engine the goal keeps.
        core.goal_pause("off-1", "goaled", None, &judged.generation)
            .unwrap();
        core.goal_pause("on-1", "goaled", None, &own.generation)
            .unwrap();
        assert_eq!(engine.asks("on-1"), [Ask::Set, Ask::Pause]);
        assert!(engine.asks("off-1").is_empty());
        let judge: Vec<Ask> = crate::goals::JUDGE
            .asked("off-1")
            .iter()
            .map(|recorded| recorded.ask)
            .collect();
        assert_eq!(judge, [Ask::Set, Ask::Pause]);
    }

    #[test]
    fn a_goal_s_budget_changes_in_place_keeping_what_was_spent() {
        use crate::goals::{Ask, GoalStatus};
        let (_home, core, engine) = goaled_core("api-goal-budget");
        let set = core
            .goal_set("c1", "goaled", None, "ship", Some(200_000))
            .unwrap();
        core.goal_report("c1", &set.generation, |goal| {
            goal.tokens_used = 200_000;
            goal.tries = 3;
            goal.status = GoalStatus::BudgetSpent;
        })
        .unwrap();

        let raised = core
            .goal_budget("c1", "goaled", None, &set.generation, Some(400_000))
            .unwrap();
        assert_eq!(raised.generation, set.generation);
        assert_eq!(
            (raised.budget, raised.tokens_used, raised.tries),
            (Some(400_000), 200_000, 3)
        );
        assert_eq!(
            (raised.status, raised.set_at),
            (GoalStatus::Active, set.set_at)
        );
        let store = core.session_store().unwrap();
        assert_eq!(store.goal("c1").unwrap().unwrap().budget, Some(400_000));
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Budget]);

        // A budget at or below what was spent, the same budget, or one for
        // a goal set again since reaches no engine.
        assert_eq!(
            core.goal_budget("c1", "goaled", None, &set.generation, Some(200_000))
                .unwrap_err(),
            "a budget of 200000 tokens is not more than the 200000 spent on the goal"
        );
        let same = core
            .goal_budget("c1", "goaled", None, &set.generation, Some(400_000))
            .unwrap();
        assert_eq!(same.updated_at, raised.updated_at);
        assert!(core
            .goal_budget("c1", "goaled", None, "another", Some(900_000))
            .is_err());
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Budget]);

        // An engine that refuses it leaves the goal as it was.
        engine.on_ask(Arc::new(|_, _| Err("no".into())));
        assert_eq!(
            core.goal_budget("c1", "goaled", None, &set.generation, None)
                .unwrap_err(),
            "no"
        );
        assert_eq!(store.goal("c1").unwrap().unwrap().budget, Some(400_000));
    }

    #[test]
    fn a_pause_or_clear_never_lands_on_a_goal_set_meanwhile() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-replaced");
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        // While the engine takes the pause, another Chord on the same store
        // sets the goal again.
        let store = Arc::clone(core.session_store().unwrap());
        let replacement =
            crate::goals::Goal::new("second", None, crate::goals::GoalEngine::Native, now_secs())
                .unwrap();
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let replacing = {
            let (store, replacement) = (Arc::clone(&store), replacement.clone());
            let armed = Arc::clone(&armed);
            Arc::new(move |ask: Ask, goal: &crate::goals::Goal| {
                if matches!(ask, Ask::Pause | Ask::Clear)
                    && armed.swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    store
                        .edit_goal("c1", |_| Ok(Some(replacement.clone())))
                        .unwrap();
                }
                Ok(goal.clone())
            })
        };
        engine.on_ask(replacing);
        assert!(core
            .goal_pause("c1", "goaled", None, &first.generation)
            .is_err());
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(replacement.clone()))
        );
        // The engine lets the paused first goal go and is given the one
        // set since.
        let asked = engine.asked.lock().unwrap().clone();
        assert_eq!(
            asked[1..],
            [
                ("c1".to_string(), Ask::Pause, first.generation.clone()),
                ("c1".to_string(), Ask::Clear, first.generation.clone()),
                (
                    "c1".to_string(),
                    Ask::Restore,
                    replacement.generation.clone()
                ),
            ]
        );
        // A clear of the goal as it was read does not take the one set since.
        engine.asked.lock().unwrap().clear();
        store.edit_goal("c1", |_| Ok(Some(first.clone()))).unwrap();
        armed.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(core
            .goal_clear("c1", "goaled", None, &first.generation)
            .is_err());
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(replacement))
        );
        assert_eq!(engine.asks("c1"), [Ask::Clear, Ask::Restore]);
    }

    #[test]
    fn goal_requests_for_a_conversation_wait_for_the_one_before() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-order");
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        let (entered, wait_entered) = std::sync::mpsc::channel::<()>();
        let (release, wait_release) = std::sync::mpsc::channel::<()>();
        let entered = Mutex::new(Some(entered));
        let wait_release = Mutex::new(wait_release);
        engine.on_ask(Arc::new(move |ask, goal| {
            if ask == Ask::Pause {
                if let Some(entered) = entered.lock().unwrap().take() {
                    entered.send(()).unwrap();
                }
                wait_release.lock().unwrap().recv().unwrap();
            }
            Ok(goal.clone())
        }));
        let pausing = {
            let core = Arc::clone(&core);
            std::thread::spawn(move || core.goal_pause("c1", "goaled", None, &first.generation))
        };
        wait_entered.recv().unwrap();
        let setting = {
            let core = Arc::clone(&core);
            std::thread::spawn(move || core.goal_set("c1", "goaled", None, "second", None))
        };
        release.send(()).unwrap();
        let paused = pausing.join().unwrap().unwrap();
        let second = setting.join().unwrap().unwrap();
        assert!(paused.paused);
        assert_eq!(paused.objective, "first");
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Pause, Ask::Set]);
        let kept = core.session_store().unwrap().goal("c1").unwrap().unwrap();
        assert_eq!(kept, second);
        assert!(!kept.paused);
    }

    #[test]
    fn a_session_tapped_before_the_store_is_handed_over_keeps_the_reports_after_it() {
        let (registry, _engine) = goaled_registry();
        let home = Scratch::new("api-goal-tap-before-store");
        let core = Core::at_home_with_registry(
            Arc::new(Recorder::default()),
            Some(home.to_path_buf()),
            registry,
        );
        let window = Arc::new(Recorder::default());
        let sink = core.goal_tap(window.clone(), "goaled", None);
        let report = |objective: &str, order: u64| {
            let heard = crate::goals::Heard {
                objective: objective.into(),
                status: crate::goals::GoalStatus::Active,
                paused: false,
                budget: None,
                tokens_used: 0,
                seconds_used: 0,
                set_at: 1,
                updated_at: 1,
            };
            sink.emit(
                crate::integrated::INTEGRATED_EVENT,
                json!({"id": "int-1", "type": "goalReport", "conversation": "c1",
                       "goal": heard, "order": order}),
            );
        };
        let kept = |objective: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                let goal = core.session_store().unwrap().goal("c1").unwrap();
                if goal
                    .as_ref()
                    .is_some_and(|goal| goal.objective == objective)
                {
                    return;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "the goal kept is {goal:?}"
                );
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        // Told before the store is there: not kept, and nothing breaks.
        report("early", 1);
        core.session_store_hand_over(crate::session_store::SessionData::default())
            .unwrap();
        report("later", 2);
        kept("later");
        // No report reached the window, before the store or after.
        assert!(window
            .events
            .lock()
            .unwrap()
            .iter()
            .all(|(_, payload)| payload["type"] != "goalReport"));
    }

    #[test]
    fn an_engine_s_report_lands_only_on_the_goal_it_names() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-reports");
        // A report the engine makes while the set is carried out waits for
        // it, and lands on the goal set.
        let reporting = Arc::new(Mutex::new(None));
        {
            let (weak, reporting) = (Arc::downgrade(&core), Arc::clone(&reporting));
            engine.on_ask(Arc::new(move |ask, goal| {
                if ask == Ask::Set {
                    let (weak, generation) = (weak.clone(), goal.generation.clone());
                    *reporting.lock().unwrap() = Some(std::thread::spawn(move || {
                        weak.upgrade()
                            .unwrap()
                            .goal_report("c1", &generation, |goal| {
                                goal.tokens_used = 120;
                            })
                    }));
                }
                Ok(goal.clone())
            }));
        }
        let set = core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        assert_eq!(set.tokens_used, 0);
        let reported = reporting.lock().unwrap().take().unwrap().join().unwrap();
        assert_eq!(reported.unwrap().unwrap().tokens_used, 120);
        let store = core.session_store().unwrap();
        assert_eq!(store.goal("c1").unwrap().unwrap().tokens_used, 120);
        // One for a goal since replaced is left as it is.
        engine.on_ask(Arc::new(|_, goal| Ok(goal.clone())));
        let again = core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        assert_eq!(
            core.goal_report("c1", &set.generation, |goal| goal.tokens_used = 9)
                .unwrap(),
            None
        );
        assert_eq!(unlinked(store.goal("c1").unwrap()), unlinked(Some(again)));
    }

    #[test]
    fn an_engine_that_answers_for_another_goal_is_refused_and_takes_it_back() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-answer");
        engine.on_ask(Arc::new(|ask, goal| {
            Ok(match ask {
                Ask::Set => crate::goals::Goal {
                    generation: "other".into(),
                    ..goal.clone()
                },
                _ => goal.clone(),
            })
        }));
        assert!(core.goal_set("c1", "goaled", None, "ship", None).is_err());
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Clear]);
        assert_eq!(core.session_store().unwrap().goal("c1").unwrap(), None);
    }

    #[test]
    fn a_goal_a_later_version_runs_is_cleared_but_not_paused() {
        let (_home, core, engine) = goaled_core("api-goal-later");
        let store = core.session_store().unwrap();
        let later = crate::goals::Goal {
            engine: crate::goals::Kept::Other(serde_json::json!("remote")),
            ..crate::goals::Goal::new("ship", None, crate::goals::GoalEngine::Native, 1).unwrap()
        };
        store.edit_goal("c1", |_| Ok(Some(later.clone()))).unwrap();
        assert!(core
            .goal_pause("c1", "goaled", None, &later.generation)
            .is_err());
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(later.clone()))
        );
        assert!(core
            .goal_clear("c1", "goaled", None, &later.generation)
            .unwrap());
        assert_eq!(store.goal("c1").unwrap(), None);
        assert!(engine.asked.lock().unwrap().is_empty());
    }

    /// Has `engine` hold the goal it was last set, as a harness's own
    /// goals do, after `then` answers each request. Answers what it holds.
    fn holding(
        engine: &Scripted,
        then: impl Fn(crate::goals::Ask, &crate::goals::Goal) -> Result<crate::goals::Goal, String>
            + Send
            + Sync
            + 'static,
    ) -> Arc<Mutex<Option<crate::goals::Goal>>> {
        use crate::goals::Ask;
        let holds = Arc::new(Mutex::new(None));
        let held = Arc::clone(&holds);
        engine.on_ask(Arc::new(move |ask, goal| {
            let taken = then(ask, goal)?;
            *held.lock().unwrap() = match ask {
                Ask::Clear => None,
                Ask::Set | Ask::Pause | Ask::Resume | Ask::Restore | Ask::Budget => {
                    Some(goal.clone())
                }
            };
            Ok(taken)
        }));
        holds
    }

    /// Makes the next write of `store` fail, as on a full disk: its
    /// staging file cannot be made.
    fn unwritable(store: &crate::session_store::SessionStore) {
        let path = store.path();
        let name = path.file_name().unwrap().to_str().unwrap();
        std::fs::create_dir_all(path.with_file_name(format!("{name}.tmp"))).unwrap();
    }

    /// The requests `engine` took for `conversation`, each with the
    /// generation it was for.
    pub(crate) fn asked_for(
        engine: &Scripted,
        conversation: &str,
    ) -> Vec<(crate::goals::Ask, String)> {
        engine
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|(asked, _, _)| asked == conversation)
            .map(|(_, ask, generation)| (*ask, generation.clone()))
            .collect()
    }

    #[test]
    fn a_request_made_for_a_goal_since_set_again_is_refused_before_any_engine() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-stale");
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        let second = core.goal_set("c1", "goaled", None, "second", None).unwrap();
        // A window still showing the first goal asks about it.
        let stale = &first.generation;
        assert!(core.goal_clear("c1", "goaled", None, stale).is_err());
        assert!(core.goal_pause("c1", "goaled", None, stale).is_err());
        assert!(core.goal_resume("c1", "goaled", None, stale).is_err());
        let store = core.session_store().unwrap();
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(second.clone()))
        );
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Set]);
        // A clear of a goal already gone finds none.
        assert!(core
            .goal_clear("c1", "goaled", None, &second.generation)
            .unwrap());
        assert!(!core.goal_clear("c1", "goaled", None, stale).unwrap());
    }

    #[test]
    fn a_request_queued_behind_a_set_is_refused_for_the_goal_it_replaced() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-queued");
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        let (entered, wait_entered) = std::sync::mpsc::channel::<()>();
        let (release, wait_release) = std::sync::mpsc::channel::<()>();
        let entered = Mutex::new(Some(entered));
        let wait_release = Mutex::new(wait_release);
        engine.on_ask(Arc::new(move |ask, goal| {
            if ask == Ask::Set {
                if let Some(entered) = entered.lock().unwrap().take() {
                    entered.send(()).unwrap();
                }
                wait_release.lock().unwrap().recv().unwrap();
            }
            Ok(goal.clone())
        }));
        let setting = {
            let core = Arc::clone(&core);
            std::thread::spawn(move || core.goal_set("c1", "goaled", None, "second", None))
        };
        wait_entered.recv().unwrap();
        let clearing = {
            let (core, generation) = (Arc::clone(&core), first.generation.clone());
            std::thread::spawn(move || core.goal_clear("c1", "goaled", None, &generation))
        };
        release.send(()).unwrap();
        let second = setting.join().unwrap().unwrap();
        assert!(clearing.join().unwrap().is_err());
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Set]);
        let store = core.session_store().unwrap();
        assert_eq!(unlinked(store.goal("c1").unwrap()), unlinked(Some(second)));
    }

    #[test]
    fn a_replacement_the_store_cannot_keep_gives_the_engine_its_goal_back() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-rollback-same");
        let store = Arc::clone(core.session_store().unwrap());
        let held = {
            let store = Arc::clone(&store);
            holding(&engine, move |ask, goal| {
                if ask == Ask::Set && goal.objective == "second" {
                    unwritable(&store);
                }
                Ok(goal.clone())
            })
        };
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        assert!(core.goal_set("c1", "goaled", None, "second", None).is_err());
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(first.clone()))
        );
        assert_eq!(
            unlinked(held.lock().unwrap().clone()),
            unlinked(Some(first.clone()))
        );
        let asked = asked_for(&engine, "c1");
        let second = asked[1].1.clone();
        assert_eq!(
            asked,
            [
                (Ask::Set, first.generation.clone()),
                (Ask::Set, second.clone()),
                (Ask::Clear, second),
                (Ask::Restore, first.generation),
            ]
        );
    }

    #[test]
    fn a_replacement_the_engine_answers_wrongly_gives_the_engine_its_goal_back() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-rollback-answer");
        let held = holding(&engine, |ask, goal| {
            Ok(match ask {
                Ask::Set if goal.objective == "second" => crate::goals::Goal {
                    generation: "other".into(),
                    ..goal.clone()
                },
                _ => goal.clone(),
            })
        });
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        assert!(core.goal_set("c1", "goaled", None, "second", None).is_err());
        let store = core.session_store().unwrap();
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(first.clone()))
        );
        assert_eq!(
            unlinked(held.lock().unwrap().clone()),
            unlinked(Some(first))
        );
        assert_eq!(
            engine.asks("c1"),
            [Ask::Set, Ask::Set, Ask::Clear, Ask::Restore]
        );
    }

    #[test]
    fn a_request_the_engine_may_have_carried_out_leaves_it_with_the_goal_kept() {
        use crate::goals::{Ask, Refusal};
        let (_home, core, engine) = goaled_core("api-goal-unsettled");
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        // The request armed fails once: unsettled, as one the engine did
        // not answer, or refused with nothing carried out.
        let armed = Arc::new(Mutex::new(None::<(Ask, bool)>));
        let fails = Arc::clone(&armed);
        engine.on_ask(Arc::new(move |ask, goal| {
            let mut fails = fails.lock().unwrap();
            match *fails {
                Some((failed, unsettled)) if failed == ask => {
                    *fails = None;
                    Err(Refusal {
                        reason: "no answer".into(),
                        unsettled,
                        replaced: None,
                    })
                }
                _ => Ok(goal.clone()),
            }
        }));
        let arm = |ask, unsettled| *armed.lock().unwrap() = Some((ask, unsettled));
        let store = Arc::clone(core.session_store().unwrap());
        arm(Ask::Set, true);
        assert!(core.goal_set("c1", "goaled", None, "second", None).is_err());
        arm(Ask::Clear, true);
        assert!(core
            .goal_clear("c1", "goaled", None, &first.generation)
            .is_err());
        for unsettled in [true, false] {
            arm(Ask::Pause, unsettled);
            assert_eq!(
                core.goal_pause("c1", "goaled", None, &first.generation)
                    .unwrap_err(),
                "no answer"
            );
        }
        assert_eq!(*armed.lock().unwrap(), None);
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(first.clone()))
        );
        let asked = asked_for(&engine, "c1");
        let second = asked[1].1.clone();
        assert_ne!(second, first.generation);
        let first = first.generation;
        assert_eq!(
            asked,
            [
                (Ask::Set, first.clone()),
                // The set may have been carried out: it is cleared, and the
                // goal kept set again.
                (Ask::Set, second.clone()),
                (Ask::Clear, second),
                (Ask::Restore, first.clone()),
                // So may the clear: the goal kept is set again.
                (Ask::Clear, first.clone()),
                (Ask::Restore, first.clone()),
                // And the pause: it is taken back.
                (Ask::Pause, first.clone()),
                (Ask::Resume, first.clone()),
                // A pause refused with nothing carried out is left there.
                (Ask::Pause, first),
            ]
        );
    }

    #[test]
    fn a_replacement_in_another_engine_the_store_cannot_keep_gives_each_its_goal_back() {
        use crate::goals::{Ask, GoalEngine};
        let (_home, core, engine) = goaled_core("api-goal-rollback-other");
        let store = Arc::clone(core.session_store().unwrap());
        // A native goal, which the judge now takes over and the store
        // cannot keep.
        let native = crate::goals::Goal::new("first", None, GoalEngine::Native, 1).unwrap();
        store
            .edit_goal("off-rollback", |_| Ok(Some(native.clone())))
            .unwrap();
        let held = {
            let store = Arc::clone(&store);
            holding(&engine, move |ask, goal| {
                if ask == Ask::Clear {
                    unwritable(&store);
                }
                Ok(goal.clone())
            })
        };
        *held.lock().unwrap() = Some(native.clone());
        assert!(core
            .goal_set("off-rollback", "goaled", None, "second", None)
            .is_err());
        assert_eq!(store.goal("off-rollback").unwrap(), Some(native.clone()));
        assert_eq!(
            unlinked(held.lock().unwrap().clone()),
            unlinked(Some(native.clone()))
        );
        assert_eq!(engine.asks("off-rollback"), [Ask::Clear, Ask::Restore]);
        let judge: Vec<Ask> = crate::goals::JUDGE
            .asked("off-rollback")
            .iter()
            .map(|recorded| recorded.ask)
            .collect();
        assert_eq!(judge, [Ask::Set, Ask::Clear]);

        // A judge goal a native one replaces, which the engine answers
        // for another goal: the judge is given its goal back.
        let path = store.path();
        let name = path.file_name().unwrap().to_str().unwrap();
        std::fs::remove_dir(path.with_file_name(format!("{name}.tmp"))).unwrap();
        let judged = crate::goals::Goal::new("first", None, GoalEngine::Chord, 1).unwrap();
        store
            .edit_goal("c-rollback", |_| Ok(Some(judged.clone())))
            .unwrap();
        holding(&engine, |ask, goal| {
            Ok(match ask {
                Ask::Set => crate::goals::Goal {
                    generation: "other".into(),
                    ..goal.clone()
                },
                _ => goal.clone(),
            })
        });
        assert!(core
            .goal_set("c-rollback", "goaled", None, "second", None)
            .is_err());
        assert_eq!(store.goal("c-rollback").unwrap(), Some(judged.clone()));
        assert_eq!(engine.asks("c-rollback"), [Ask::Set, Ask::Clear]);
        let judge: Vec<(Ask, String)> = crate::goals::JUDGE
            .asked("c-rollback")
            .iter()
            .map(|recorded| (recorded.ask, recorded.generation.clone()))
            .collect();
        assert_eq!(
            judge,
            [
                (Ask::Clear, judged.generation.clone()),
                (Ask::Restore, judged.generation)
            ]
        );
    }

    #[test]
    fn a_replacement_another_chord_overtook_leaves_the_engine_with_the_goal_kept() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-rollback-newer");
        let store = Arc::clone(core.session_store().unwrap());
        let newer =
            crate::goals::Goal::new("third", None, crate::goals::GoalEngine::Native, 1).unwrap();
        let held = {
            let (store, newer) = (Arc::clone(&store), newer.clone());
            holding(&engine, move |ask, goal| {
                if ask == Ask::Set && goal.objective == "second" {
                    store.edit_goal("c1", |_| Ok(Some(newer.clone()))).unwrap();
                }
                Ok(goal.clone())
            })
        };
        let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
        assert!(core.goal_set("c1", "goaled", None, "second", None).is_err());
        assert_eq!(
            unlinked(store.goal("c1").unwrap()),
            unlinked(Some(newer.clone()))
        );
        assert_eq!(
            unlinked(held.lock().unwrap().clone()),
            unlinked(Some(newer.clone()))
        );
        let asked = asked_for(&engine, "c1");
        let second = asked[1].1.clone();
        assert_eq!(
            asked,
            [
                (Ask::Set, first.generation),
                (Ask::Set, second.clone()),
                (Ask::Clear, second),
                (Ask::Restore, newer.generation),
            ]
        );
    }

    #[test]
    fn a_goal_put_back_is_kept_before_another_chord_changes_it() {
        use crate::goals::{Ask, Goal, Heard, Refusal};
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Then {
            Pause,
            Resume,
            Spend,
        }
        for then in [Then::Pause, Then::Resume, Then::Spend] {
            let (home, core, engine) = goaled_core("api-goal-restore-race");
            // Another Chord on the same store, with the same engine.
            let mut registry = adapter::Registry::default();
            registry
                .register(Arc::new(Goaled(Arc::clone(&engine))))
                .unwrap();
            let other = Arc::new(Core::at_home_with_registry(
                Arc::new(Recorder::default()),
                Some(home.to_path_buf()),
                registry,
            ));
            let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
            if then == Then::Resume {
                core.goal_pause("c1", "goaled", None, &first.generation)
                    .unwrap();
            }
            let store = Arc::clone(core.session_store().unwrap());
            let first = store
                .edit_goal("c1", |kept| {
                    Ok(kept.map(|kept| Goal {
                        tokens_used: 900,
                        ..kept
                    }))
                })
                .unwrap()
                .unwrap();
            // The engine holds the goal it was last given. A clear is not
            // heard from, and the goal is then given back with what was
            // spent carried.
            let held = Arc::new(Mutex::new(Some(first.clone())));
            {
                let held = Arc::clone(&held);
                engine.on_ask(Arc::new(move |ask, goal| {
                    let taken = match ask {
                        Ask::Clear => return Err(Refusal::unsettled("no answer")),
                        Ask::Restore => goal.carried(),
                        _ => goal.clone(),
                    };
                    *held.lock().unwrap() = Some(taken.clone());
                    Ok(taken)
                }));
            }
            // The other Chord changes the goal as soon as the lock is let go.
            let changes = {
                let (other, first) = (Arc::clone(&other), first.clone());
                move || match then {
                    Then::Pause => {
                        other
                            .goal_pause("c1", "goaled", None, &first.generation)
                            .unwrap();
                    }
                    Then::Resume => {
                        other
                            .goal_resume("c1", "goaled", None, &first.generation)
                            .unwrap();
                    }
                    Then::Spend => {
                        let spent = Heard {
                            objective: first.objective.clone(),
                            status: first.status.clone(),
                            paused: false,
                            budget: None,
                            tokens_used: 50,
                            seconds_used: 0,
                            set_at: first.set_at,
                            updated_at: first.updated_at + 1,
                        };
                        other
                            .session_store()
                            .unwrap()
                            .edit_goal("c1", |kept| Ok(crate::goals::heard(kept, Some(&spent))))
                            .unwrap();
                    }
                }
            };
            LOCK_LET_GO.with(|then| then.set(Some(Box::new(changes))));
            assert_eq!(
                core.goal_clear("c1", "goaled", None, &first.generation)
                    .unwrap_err(),
                "no answer",
                "{then:?}"
            );
            assert!(LOCK_LET_GO.with(|then| then.take()).is_none());
            // The other Chord's change follows the goal put back, in the
            // store as in the engine, and what was spent before is carried.
            let kept = store.goal("c1").unwrap().unwrap();
            assert_eq!(kept.generation, first.generation, "{then:?}");
            assert_eq!(kept.carried_tokens, 900, "{then:?}");
            match then {
                Then::Pause => assert!(kept.paused),
                Then::Resume => assert!(!kept.paused),
                Then::Spend => assert_eq!(kept.tokens_used, 950),
            }
            // The goal put back is linked to the command its restore sent,
            // and a resume after it to the resume's own.
            let latest = |asked: crate::goals::Ask| {
                let sent = engine.sent.lock().unwrap();
                sent.iter()
                    .rev()
                    .find(|(_, sent)| sent.ask == asked)
                    .map(|(message, sent)| (message.clone(), sent.at))
                    .unwrap()
            };
            let (message, at) = latest(match then {
                Then::Resume => Ask::Resume,
                _ => Ask::Restore,
            });
            let link = kept.native.clone().unwrap();
            assert_eq!(Some(link.at), at, "{then:?}");
            assert_eq!(link.requests.last(), Some(&message), "{then:?}");
            if then != Then::Spend {
                assert_eq!(held.lock().unwrap().clone(), Some(kept), "{then:?}");
            }
        }
    }

    #[test]
    fn a_request_another_chord_overtook_leaves_the_engine_with_the_goal_kept() {
        use crate::goals::Ask;
        type Other = fn(&Core, &crate::goals::Goal);
        let set_again: Other = |other, _| {
            other
                .goal_set("c1", "goaled", None, "second", None)
                .unwrap();
        };
        let clear: Other = |other, first| {
            assert!(other
                .goal_clear("c1", "goaled", None, &first.generation)
                .unwrap());
        };
        for (ask, other_does, set) in [
            (Ask::Clear, set_again, true),
            (Ask::Pause, set_again, true),
            (Ask::Pause, clear, false),
            (Ask::Resume, set_again, true),
            (Ask::Resume, clear, false),
        ] {
            let (home, core, engine) = goaled_core("api-goal-overtaken");
            // Another Chord on the same store, with the same engine.
            let mut registry = adapter::Registry::default();
            registry
                .register(Arc::new(Goaled(Arc::clone(&engine))))
                .unwrap();
            let other = Arc::new(Core::at_home_with_registry(
                Arc::new(Recorder::default()),
                Some(home.to_path_buf()),
                registry,
            ));
            let armed = Arc::new(Mutex::new(None::<crate::goals::Goal>));
            let held = {
                let (other, armed) = (Arc::clone(&other), Arc::clone(&armed));
                holding(&engine, move |asked, goal| {
                    if asked == ask {
                        if let Some(first) = armed.lock().unwrap().take() {
                            other_does(&other, &first);
                        }
                    }
                    Ok(goal.clone())
                })
            };
            let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
            if ask == Ask::Resume {
                core.goal_pause("c1", "goaled", None, &first.generation)
                    .unwrap();
            }
            *armed.lock().unwrap() = Some(first.clone());
            let asked = match ask {
                Ask::Clear => core
                    .goal_clear("c1", "goaled", None, &first.generation)
                    .map(|_| ()),
                Ask::Pause => core
                    .goal_pause("c1", "goaled", None, &first.generation)
                    .map(|_| ()),
                _ => core
                    .goal_resume("c1", "goaled", None, &first.generation)
                    .map(|_| ()),
            };
            assert!(asked.is_err(), "{ask:?}");
            let kept = core.session_store().unwrap().goal("c1").unwrap();
            assert_eq!(kept.is_some(), set, "{ask:?}");
            assert_eq!(held.lock().unwrap().clone(), kept, "{ask:?}");
        }
    }

    use serde_json::{json, Value};

    /// A watch of a session of the scripted harness in `conversation`, and
    /// what it hears said of the goal or done in the session.
    fn watched(core: &Core, conversation: &str) -> impl FnMut(Value) {
        crate::goal_watch::heard_now(
            core.goal_desk().unwrap(),
            (*core.registry.snapshot()).clone(),
            "goaled",
            conversation,
        )
    }

    /// A goal line of the session, answering `command` where it names one,
    /// about the harness's `setting`.
    fn said_line(
        said: crate::goals::GoalSaid,
        command: Option<&str>,
        setting: Option<u64>,
    ) -> Value {
        let mut payload = serde_json::to_value(crate::integrated::Event::Goal {
            said,
            command: command.map(str::to_string),
            setting,
        })
        .unwrap();
        payload["id"] = json!("int-1");
        payload
    }

    /// A session of the scripted harness as Claude Code's answers its goal
    /// commands: in the order sent, each set a setting of its own.
    #[derive(Default)]
    struct Claude {
        setting: u64,
        holds: Option<String>,
        typed: u32,
    }

    impl Claude {
        /// The answer to the oldest command the engine sent.
        fn answer(&mut self, engine: &Scripted) -> Value {
            let (message, objective) = engine.outbox.lock().unwrap().pop_front().unwrap();
            self.reply(&message, objective)
        }

        /// Answers every command the engine sent, in order.
        fn answer_all(&mut self, engine: &Scripted, hear: &mut impl FnMut(Value)) {
            while !engine.outbox.lock().unwrap().is_empty() {
                hear(self.answer(engine));
            }
        }

        /// The answer to a goal command the user typed in the session.
        fn typed(&mut self, objective: Option<&str>) -> Value {
            self.typed += 1;
            let message = format!("typed-{}", self.typed);
            self.reply(&message, objective.map(str::to_string))
        }

        fn reply(&mut self, message: &str, objective: Option<String>) -> Value {
            use crate::goals::GoalSaid;
            let said = match objective {
                Some(objective) => {
                    self.setting += 1;
                    self.holds = Some(objective.clone());
                    GoalSaid::Set { objective }
                }
                None => GoalSaid::Cleared {
                    objective: self.holds.take(),
                },
            };
            said_line(said, Some(message), Some(self.setting))
        }

        /// A line about the setting it holds now.
        fn says(&self, said: crate::goals::GoalSaid) -> Value {
            said_line(said, None, Some(self.setting))
        }

        fn not_met(&self, objective: &str) -> Value {
            self.says(crate::goals::GoalSaid::NotMet {
                objective: objective.into(),
                reason: "not yet".into(),
            })
        }
    }

    fn went_on() -> Value {
        json!({"id":"int-1","type":"text","block":"b1","parent":null,"text":"on it","done":true})
    }

    fn turn_ended(tokens: u64, ms: u64) -> Value {
        json!({"id":"int-1","type":"turnEnded","outcome":"done","usage":{"outputTokens":tokens},"durationMs":ms})
    }

    fn kept_goal(core: &Core, conversation: &str) -> Option<crate::goals::Goal> {
        core.session_store().unwrap().goal(conversation).unwrap()
    }

    /// A goal set through the core and taken by the session.
    fn set_and_taken(
        core: &Core,
        engine: &Scripted,
        claude: &mut Claude,
        hear: &mut impl FnMut(Value),
        objective: &str,
    ) -> crate::goals::Goal {
        let goal = core
            .goal_set("c1", "goaled", None, objective, None)
            .unwrap();
        claude.answer_all(engine, hear);
        goal
    }

    #[test]
    fn a_check_not_met_counts_a_try_once_work_goes_on_and_stops_the_goal_at_the_cap() {
        use crate::goals::{GoalStatus, MOST_TRIES};
        let (_home, core, engine) = goaled_core("api-goal-watch-tries");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
        // A check with no work after it is no try.
        hear(claude.not_met("ship"));
        assert_eq!(kept_goal(&core, "c1").unwrap().tries, 0);
        hear(went_on());
        assert_eq!(kept_goal(&core, "c1").unwrap().tries, 1);
        // The user's message counts them afresh.
        hear(
            json!({"id":"int-1","type":"message","message":"m1","state":"sent","text":"also lint"}),
        );
        assert_eq!(kept_goal(&core, "c1").unwrap().tries, 0);
        // A goal command is no message of the user's.
        hear(claude.not_met("ship"));
        hear(went_on());
        hear(
            json!({"id":"int-1","type":"message","message":"m2","state":"sent","text":"/goal","goal":true}),
        );
        assert_eq!(kept_goal(&core, "c1").unwrap().tries, 1);
        for _ in 1..MOST_TRIES {
            hear(claude.not_met("ship"));
            hear(went_on());
        }
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!((kept.tries, kept.status), (MOST_TRIES, GoalStatus::Active));
        assert!(engine.stopped.lock().unwrap().is_empty());
        hear(claude.not_met("ship"));
        assert_eq!(kept_goal(&core, "c1").unwrap().status, GoalStatus::Stopped);
        assert_eq!(*engine.stopped.lock().unwrap(), ["c1"]);
        assert_eq!(engine.waiting(), [None]);
        // A check of another objective is none of this goal's.
        hear(claude.not_met("other"));
        hear(went_on());
        assert_eq!(kept_goal(&core, "c1").unwrap().tries, MOST_TRIES);
    }

    #[test]
    fn a_pause_waiting_for_the_running_turn_still_caps_the_harness_s_work() {
        use crate::goals::{GoalStatus, MOST_TRIES};
        for paused_after in [MOST_TRIES - 2, MOST_TRIES] {
            let (_home, core, engine) = goaled_core("api-goal-watch-pause-cap");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let goal = set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
            for _ in 0..paused_after {
                hear(claude.not_met("ship"));
                hear(went_on());
            }
            // The pause's clear waits for the running turn, in which the
            // harness goes on with the goal.
            core.goal_pause("c1", "goaled", None, &goal.generation)
                .unwrap();
            assert_eq!(engine.waiting(), [None]);
            for _ in paused_after..MOST_TRIES {
                hear(claude.not_met("ship"));
                hear(went_on());
            }
            assert_eq!(kept_goal(&core, "c1").unwrap().tries, MOST_TRIES);
            assert!(engine.stopped.lock().unwrap().is_empty());
            hear(claude.not_met("ship"));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!((kept.status, kept.paused), (GoalStatus::Stopped, true));
            assert_eq!(*engine.stopped.lock().unwrap(), ["c1"]);
            // The pause's clear, then the stop's.
            assert_eq!(engine.waiting(), [None, None]);
            claude.answer_all(&engine, &mut hear);
            assert_eq!(claude.holds, None);
            // Once the harness let it go, a pause holds its work back.
            let resumed = core
                .goal_resume("c1", "goaled", None, &goal.generation)
                .unwrap();
            assert_eq!((resumed.status, resumed.tries), (GoalStatus::Active, 0));
            claude.answer_all(&engine, &mut hear);
            core.goal_pause("c1", "goaled", None, &goal.generation)
                .unwrap();
            claude.answer_all(&engine, &mut hear);
            hear(claude.not_met("ship"));
            hear(went_on());
            assert_eq!(kept_goal(&core, "c1").unwrap().tries, 0);
        }
    }

    #[test]
    fn answers_to_the_engine_s_commands_change_nothing_however_late_they_come() {
        use crate::goals::GoalStatus;
        let (_home, core, engine) = goaled_core("api-goal-watch-late-answers");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
        // Pause and resume before the session answered the pause's clear.
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        core.goal_resume("c1", "goaled", None, &a.generation)
            .unwrap();
        assert_eq!(engine.waiting(), [None, Some("ship".to_string())]);
        claude.answer_all(&engine, &mut hear);
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.generation.as_str(), kept.status, kept.paused),
            (a.generation.as_str(), GoalStatus::Active, false)
        );
        assert_eq!(claude.holds.as_deref(), Some("ship"));
        // The harness's setting answered last is this goal's: its checks
        // count.
        hear(claude.not_met("ship"));
        hear(went_on());
        assert_eq!(kept_goal(&core, "c1").unwrap().tries, 1);

        // Two replacements answered only once both are kept.
        core.goal_set("c1", "goaled", None, "lint", None).unwrap();
        let b = core.goal_set("c1", "goaled", None, "test", None).unwrap();
        claude.answer_all(&engine, &mut hear);
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.objective.as_str(), kept.generation.as_str()),
            ("test", b.generation.as_str())
        );
        assert_eq!(claude.holds.as_deref(), Some("test"));

        // A clear answered after another goal was set leaves that goal.
        core.goal_clear("c1", "goaled", None, &b.generation)
            .unwrap();
        let c = core.goal_set("c1", "goaled", None, "docs", None).unwrap();
        hear(claude.answer(&engine));
        assert_eq!(kept_goal(&core, "c1").unwrap().generation, c.generation);
        claude.answer_all(&engine, &mut hear);
        assert_eq!(kept_goal(&core, "c1").unwrap().generation, c.generation);
        assert_eq!(claude.holds.as_deref(), Some("docs"));
    }

    #[test]
    fn a_failed_store_s_compensation_answered_late_leaves_the_goal_kept() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-watch-compensated");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
        // Another Chord sets the goal again while this one sets "lint".
        let store = Arc::clone(core.session_store().unwrap());
        let other = {
            let mut other =
                crate::goals::Goal::new("docs", None, crate::goals::GoalEngine::Native, now_secs())
                    .unwrap();
            other.origin = crate::goals::GoalOrigin::User.into();
            other
        };
        let theirs = other.clone();
        engine.on_ask(Arc::new(move |ask, goal| {
            if ask == Ask::Set && goal.objective == "lint" {
                let theirs = theirs.clone();
                store.edit_goal("c1", move |_| Ok(Some(theirs))).unwrap();
            }
            Ok(goal.clone())
        }));
        assert!(core.goal_set("c1", "goaled", None, "lint", None).is_err());
        engine.on_ask(Arc::new(|_, goal| Ok(goal.clone())));
        // The set, its clear, and the goal kept set again.
        assert_eq!(
            engine.waiting(),
            [Some("lint".to_string()), None, Some("docs".to_string())]
        );
        claude.answer_all(&engine, &mut hear);
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(kept.generation, other.generation);
        assert_ne!(kept.generation, a.generation);
        assert_eq!(claude.holds.as_deref(), Some("docs"));
    }

    #[test]
    fn a_command_the_session_dropped_is_settled() {
        let (_home, core, engine) = goaled_core("api-goal-watch-dropped");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let dropped = |message: &str| json!({"id":"int-1","type":"message","message":message,"state":"dropped","goal":true});
        let next = |engine: &Scripted| engine.outbox.lock().unwrap().pop_front().unwrap().0;
        // A set the session dropped leaves the goal paused.
        let a = core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        hear(dropped(&next(&engine)));
        let kept = kept_goal(&core, "c1").unwrap();
        assert!(kept.paused);
        assert_eq!(kept.generation, a.generation);
        core.goal_resume("c1", "goaled", None, &a.generation)
            .unwrap();
        claude.answer_all(&engine, &mut hear);
        // A clear the session dropped goes once more, and no more.
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        hear(dropped(&next(&engine)));
        assert_eq!(engine.waiting(), [None]);
        hear(dropped(&next(&engine)));
        assert!(engine.waiting().is_empty());
        assert_eq!(claude.holds.as_deref(), Some("ship"));
        assert!(kept_goal(&core, "c1").unwrap().paused);
        // A message of the user's the session dropped is none of these.
        hear(dropped("m-user"));
        assert!(engine.waiting().is_empty());
    }

    #[test]
    fn a_line_about_a_setting_since_replaced_changes_nothing() {
        use crate::goals::{GoalOrigin, GoalSaid, GoalStatus};
        let (_home, core, engine) = goaled_core("api-goal-watch-stale");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
        let first = claude.setting;
        // Set again with the same objective before the first's end is
        // heard: the end is the first setting's.
        let again = core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        assert_ne!(again.generation, a.generation);
        let met = GoalSaid::Met {
            objective: "ship".into(),
            reason: "shipped".into(),
            iterations: Some(2),
            tokens: Some(500),
            seconds: Some(4),
        };
        hear(said_line(met.clone(), None, Some(first)));
        hear(said_line(
            GoalSaid::NotMet {
                objective: "ship".into(),
                reason: "stale".into(),
            },
            None,
            Some(first),
        ));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.status, kept.tokens_used, kept.last_check),
            (GoalStatus::Active, 0, None)
        );
        claude.answer_all(&engine, &mut hear);
        hear(claude.says(met));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.generation.as_str(), kept.status, kept.tokens_used),
            (again.generation.as_str(), GoalStatus::Met, 500)
        );

        // The user typing the objective the goal has, paused or not, sets
        // it afresh as the harness's.
        for pause in [false, true] {
            let b = set_and_taken(&core, &engine, &mut claude, &mut hear, "lint");
            if pause {
                core.goal_pause("c1", "goaled", None, &b.generation)
                    .unwrap();
                claude.answer_all(&engine, &mut hear);
            }
            hear(claude.typed(Some("lint")));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_ne!(kept.generation, b.generation);
            assert_eq!(
                (
                    kept.objective.as_str(),
                    kept.paused,
                    kept.status,
                    kept.origin.known()
                ),
                ("lint", false, GoalStatus::Active, Some(GoalOrigin::Harness))
            );
            // A request the window made for the setting before is refused.
            assert!(core
                .goal_pause("c1", "goaled", None, &b.generation)
                .is_err());
        }
    }

    #[test]
    fn a_met_or_failed_goal_ends_with_what_the_harness_counted_across_pauses() {
        use crate::goals::{GoalSaid, GoalStatus};
        let (_home, core, engine) = goaled_core("api-goal-watch-met");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let goal = set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
        hear(turn_ended(40, 3000));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!((kept.tokens_used, kept.seconds_used), (40, 3));
        // Paused and resumed: the harness counts its new setting afresh.
        core.goal_pause("c1", "goaled", None, &goal.generation)
            .unwrap();
        claude.answer_all(&engine, &mut hear);
        // A turn of the user's while it is paused is none of the goal's.
        hear(turn_ended(10, 1000));
        core.goal_resume("c1", "goaled", None, &goal.generation)
            .unwrap();
        claude.answer_all(&engine, &mut hear);
        hear(claude.says(GoalSaid::Met {
            objective: "ship".into(),
            reason: "shipped".into(),
            iterations: Some(3),
            tokens: Some(997),
            seconds: Some(9),
        }));
        hear(turn_ended(40, 3000));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.status, kept.tokens_used, kept.seconds_used, kept.tries),
            (GoalStatus::Met, 1037, 12, 2)
        );

        // Failed keeps what it spent.
        set_and_taken(&core, &engine, &mut claude, &mut hear, "lint");
        hear(claude.says(GoalSaid::Failed {
            objective: "lint".into(),
            reason: "only the user can".into(),
            iterations: Some(3),
            tokens: Some(997),
            seconds: Some(9),
        }));
        hear(turn_ended(990, 9000));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.status, kept.tries, kept.tokens_used, kept.seconds_used),
            (GoalStatus::Stuck, 2, 997, 9)
        );
        assert_eq!(kept.last_check.unwrap().reason, "only the user can");
    }

    #[test]
    fn a_refused_goal_goes_to_chord_s_judge() {
        use crate::goals::{GoalEngine, GoalOrigin, GoalSaid};
        let refusal = "/goal can't run while hooks are restricted";
        let refused = |objective: &str| GoalSaid::Refused {
            objective: objective.into(),
            reason: refusal.into(),
        };
        // One the window set.
        let (_home, core, engine) = goaled_core("api-goal-watch-refused");
        let mut hear = watched(&core, "c1");
        let goal = core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        let (message, _) = engine.outbox.lock().unwrap().pop_front().unwrap();
        hear(said_line(refused("ship"), Some(&message), Some(0)));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(kept.engine.known(), Some(GoalEngine::Chord));
        assert_eq!(
            (kept.objective.as_str(), kept.generation.as_str()),
            ("ship", goal.generation.as_str())
        );
        // One the user typed, with no goal kept or in place of one.
        for kept_before in [false, true] {
            let conversation = if kept_before { "c3" } else { "c2" };
            if kept_before {
                core.goal_set(conversation, "goaled", None, "lint", None)
                    .unwrap();
            }
            let mut hear = watched(&core, conversation);
            hear(said_line(refused("typed"), Some("typed-1"), Some(0)));
            let kept = kept_goal(&core, conversation).unwrap();
            assert_eq!(
                (
                    kept.objective.as_str(),
                    kept.engine.known(),
                    kept.origin.known()
                ),
                ("typed", Some(GoalEngine::Chord), Some(GoalOrigin::Harness))
            );
            assert!(crate::goals::JUDGE
                .asked(conversation)
                .iter()
                .any(|asked| asked.generation == kept.generation));
        }
    }

    #[test]
    fn a_goal_set_or_cleared_in_the_session_is_kept_as_the_harness_s() {
        use crate::goals::GoalOrigin;
        let (_home, core, engine) = goaled_core("api-goal-watch-own");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        hear(claude.typed(Some("typed")));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.objective.as_str(), kept.origin.known()),
            ("typed", Some(GoalOrigin::Harness))
        );
        hear(claude.typed(None));
        assert_eq!(kept_goal(&core, "c1"), None);
        // One Chord paused stays as its pause clears it in the session.
        let set = set_and_taken(&core, &engine, &mut claude, &mut hear, "ship");
        core.goal_pause("c1", "goaled", None, &set.generation)
            .unwrap();
        claude.answer_all(&engine, &mut hear);
        assert!(kept_goal(&core, "c1").unwrap().paused);
        // The user's own clear takes it, paused or not.
        hear(claude.typed(None));
        assert_eq!(kept_goal(&core, "c1"), None);
    }

    /// A harness's record of a setting of `objective` at `at`, in
    /// milliseconds, ended as `ended` says, at `ended_at`.
    fn held(
        objective: &str,
        at: u64,
        ended: Option<crate::goals::GoalSaid>,
        ended_at: Option<u64>,
    ) -> crate::goals::Held {
        crate::goals::Held {
            objective: objective.into(),
            at: Some(at),
            ended: ended.map(Box::new),
            ended_at,
            ..crate::goals::Held::default()
        }
    }

    fn holds(held: Option<crate::goals::Held>) -> Value {
        said_line(
            crate::goals::GoalSaid::Holds {
                held,
                readable: true,
                takes: true,
            },
            None,
            Some(7),
        )
    }

    /// When Chord last asked the harness to set the goal of `conversation`.
    fn asked_at(core: &Core, conversation: &str) -> u64 {
        kept_goal(core, conversation).unwrap().native.unwrap().at
    }

    #[test]
    fn a_session_s_start_makes_the_harness_and_chord_agree() {
        use crate::goals::{Ask, GoalSaid, GoalStatus};
        let met = GoalSaid::Met {
            objective: "ship".into(),
            reason: "shipped".into(),
            iterations: Some(2),
            tokens: Some(5),
            seconds: None,
        };
        let (_home, core, engine) = goaled_core("api-goal-watch-holds");
        // The harness holds none: Chord's active goal is set there.
        core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        let mut hear = watched(&core, "c1");
        hear(holds(None));
        assert_eq!(engine.asks("c1"), [Ask::Set, Ask::Set]);
        // A record it could not read changes nothing.
        hear(said_line(
            GoalSaid::Holds {
                held: None,
                readable: false,
                takes: true,
            },
            None,
            Some(7),
        ));
        assert_eq!(engine.asks("c1").len(), 2);
        // The harness found the setting Chord asked for met since, with
        // what it counted.
        let at = asked_at(&core, "c1");
        hear(holds(Some(held(
            "ship",
            at,
            Some(met.clone()),
            Some(at + 5),
        ))));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.status, kept.tokens_used, kept.tries),
            (GoalStatus::Met, 5, 1)
        );

        // One Chord paused that the harness still holds is cleared there.
        let set = core.goal_set("c2", "goaled", None, "lint", None).unwrap();
        core.goal_pause("c2", "goaled", None, &set.generation)
            .unwrap();
        let mut hear = watched(&core, "c2");
        hear(holds(Some(held("lint", set.set_at * 1000, None, None))));
        assert_eq!(*engine.stopped.lock().unwrap(), ["c2"]);
        // A pause's clear in the record leaves it paused.
        let asked = engine.asks("c2").len();
        hear(holds(Some(held(
            "lint",
            set.set_at * 1000,
            Some(GoalSaid::Cleared {
                objective: Some("lint".into()),
            }),
            Some(set.set_at * 1000 + 1),
        ))));
        assert!(kept_goal(&core, "c2").unwrap().paused);
        assert_eq!(engine.asks("c2").len(), asked);

        // The user cleared it in the harness's terminal since: it goes.
        let set = core.goal_set("c3", "goaled", None, "docs", None).unwrap();
        let mut hear = watched(&core, "c3");
        let asked = engine.asks("c3").len();
        let later = (set.updated_at + 1) * 1000;
        hear(holds(Some(held(
            "docs",
            asked_at(&core, "c3"),
            Some(GoalSaid::Cleared {
                objective: Some("docs".into()),
            }),
            Some(later),
        ))));
        assert_eq!(kept_goal(&core, "c3"), None);
        assert_eq!(engine.asks("c3").len(), asked);

        // A goal the harness set since Chord asked, ended or not, is kept
        // in place of Chord's, with its last check.
        for ended in [None, Some(met.clone())] {
            let set = core.goal_set("c4", "goaled", None, "old", None).unwrap();
            let since = crate::goals::asked_at();
            let mut hear = watched(&core, "c4");
            let mut newer = held("ship", since, ended.clone(), Some(since));
            newer.checks = 2;
            newer.check = Some("tests fail".into());
            hear(holds(Some(newer)));
            let kept = kept_goal(&core, "c4").unwrap();
            assert_ne!(kept.generation, set.generation);
            assert_eq!(kept.objective, "ship");
            assert_eq!(kept.last_check.unwrap().reason, "tests fail");
            let status = if ended.is_some() {
                GoalStatus::Met
            } else {
                GoalStatus::Active
            };
            assert_eq!(kept.status, status);
        }
        // An older one of the harness's gives way to Chord's newer goal.
        let set = core.goal_set("c5", "goaled", None, "new", None).unwrap();
        let mut hear = watched(&core, "c5");
        hear(holds(Some(held("ship", set.set_at * 1000 - 1, None, None))));
        assert_eq!(kept_goal(&core, "c5").unwrap().generation, set.generation);
        assert_eq!(engine.asks("c5"), [Ask::Set, Ask::Set]);

        // With no goal kept, the harness's goal is taken up, ended or not.
        let mut hear = watched(&core, "c6");
        hear(holds(Some(held("ship", 1_000, Some(met), Some(2_000)))));
        let kept = kept_goal(&core, "c6").unwrap();
        assert_eq!((kept.status, kept.tokens_used), (GoalStatus::Met, 5));
        let mut hear = watched(&core, "c7");
        hear(holds(Some(held(
            "ship",
            1_000,
            Some(GoalSaid::Cleared {
                objective: Some("ship".into()),
            }),
            Some(2_000),
        ))));
        assert_eq!(kept_goal(&core, "c7"), None);
    }

    /// A session's record heard after the session was given the command
    /// that sets Chord's goal, as a watch that lags behind its session
    /// hears it, leaves the goal to that command's answer: the goal is
    /// not set a second time, though no event of the command has reached
    /// the watch yet.
    #[cfg(unix)]
    #[test]
    fn a_session_s_start_heard_late_sets_no_goal_the_session_was_given() {
        use crate::goals::Ask;
        let (_home, core, engine) = goaled_core("api-goal-watch-holds-late");
        let vars = HashMap::new();
        let id = crate::integrated::start(
            Arc::new(Recorder::default()),
            Arc::clone(&core.integrated),
            &crate::integrated::tests::Minting,
            &crate::integrated::tests::bare(&vars),
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap()
        .id;
        crate::integrated::tests::ready(&core.integrated, &id, "c1");
        core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        let request = kept_goal(&core, "c1").unwrap().native.unwrap().requests;
        // The session is handed the command, as Claude Code's engine hands
        // it over.
        crate::integrated::send(&core.integrated, &id, &request[0], "/goal ship", &[]).unwrap();
        let mut hear = watched(&core, "c1");
        let mut start = holds(None);
        start["id"] = json!(id);
        hear(start);
        assert_eq!(engine.asks("c1"), [Ask::Set]);
        let kept = kept_goal(&core, "c1").unwrap().native.unwrap();
        assert_eq!((kept.asked, kept.requests), (true, request));
        let _ = crate::integrated::stop(&core.integrated, &id);
    }

    /// The harness's record as a session starts, `held` its `setting`.
    fn holds_as(held: crate::goals::Held, setting: u64) -> Value {
        said_line(
            crate::goals::GoalSaid::Holds {
                held: Some(held),
                readable: true,
                takes: true,
            },
            None,
            Some(setting),
        )
    }

    fn dropped_line(message: &str) -> Value {
        json!({"id":"int-1","type":"message","message":message,"state":"dropped","goal":true})
    }

    /// The oldest command the engine sent and the session has not answered.
    fn oldest(engine: &Scripted) -> String {
        engine.outbox.lock().unwrap().pop_front().unwrap().0
    }

    fn met(objective: &str, tokens: u64, seconds: u64) -> crate::goals::GoalSaid {
        crate::goals::GoalSaid::Met {
            objective: objective.into(),
            reason: "done".into(),
            iterations: Some(1),
            tokens: Some(tokens),
            seconds: Some(seconds),
        }
    }

    #[test]
    fn a_dropped_command_clears_the_harness_s_goal_only_where_the_goal_kept_wants_none() {
        let (_home, core, engine) = goaled_core("api-goal-watch-obsolete");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        // Paused, then replaced before the pause's clear is dropped: the
        // replacement's set went after it, and stands.
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        let b = core.goal_set("c1", "goaled", None, "B", None).unwrap();
        hear(dropped_line(&oldest(&engine)));
        assert_eq!(engine.waiting(), [Some("B".to_string())]);
        claude.answer_all(&engine, &mut hear);
        assert_eq!(claude.holds.as_deref(), Some("B"));
        let kept = kept_goal(&core, "c1").unwrap();
        assert!(kept.generation == b.generation && kept.goes_on());
        // Paused and resumed before the pause's clear is dropped: the
        // resume's set stands.
        core.goal_pause("c1", "goaled", None, &b.generation)
            .unwrap();
        core.goal_resume("c1", "goaled", None, &b.generation)
            .unwrap();
        hear(dropped_line(&oldest(&engine)));
        assert_eq!(engine.waiting(), [Some("B".to_string())]);
        claude.answer_all(&engine, &mut hear);
        assert_eq!(claude.holds.as_deref(), Some("B"));
        assert!(kept_goal(&core, "c1").unwrap().goes_on());
        // A clear and the replacement's set both dropped: the replacement
        // is left paused, and the harness's goal cleared once.
        core.goal_clear("c1", "goaled", None, &b.generation)
            .unwrap();
        let c = core.goal_set("c1", "goaled", None, "C", None).unwrap();
        hear(dropped_line(&oldest(&engine)));
        assert_eq!(engine.waiting(), [Some("C".to_string())]);
        hear(dropped_line(&oldest(&engine)));
        assert_eq!(engine.waiting(), [None]);
        claude.answer_all(&engine, &mut hear);
        assert_eq!(claude.holds, None);
        let kept = kept_goal(&core, "c1").unwrap();
        assert!(kept.generation == c.generation && kept.paused);
    }

    #[test]
    fn the_harness_s_setting_is_known_across_a_restart_by_more_than_its_objective() {
        use crate::goals::{GoalOrigin, GoalStatus};
        // Paused in Chord; the user set the same objective again in the
        // harness's terminal while Chord was closed: a goal of its own.
        let (_home, core, engine) = goaled_core("api-goal-watch-identity-paused");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        claude.answer_all(&engine, &mut hear);
        let typed = asked_at(&core, "c1") + 1_000;
        let mut hear = watched(&core, "c1");
        hear(holds_as(held("A", typed, None, None), 2));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_ne!(kept.generation, a.generation);
        assert!(kept.goes_on());
        assert_eq!(kept.origin.known(), Some(GoalOrigin::Harness));
        assert!(engine.stopped.lock().unwrap().is_empty());
        assert!(core
            .goal_pause("c1", "goaled", None, &a.generation)
            .is_err());

        // Active in Chord, set again in the terminal: a fresh goal, with
        // none of the tries or spending of the one before.
        let (_home, core, engine) = goaled_core("api-goal-watch-identity-active");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
        hear(claude.not_met("A"));
        hear(went_on());
        hear(turn_ended(40, 2_000));
        let typed = asked_at(&core, "c1") + 1_000;
        let mut hear = watched(&core, "c1");
        hear(holds_as(held("A", typed, None, None), 2));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_ne!(kept.generation, a.generation);
        assert_eq!((kept.tries, kept.tokens_used), (0, 0));

        // The setting that runs it, after a restart, is the same goal.
        let (_home, core, engine) = goaled_core("api-goal-watch-identity-same");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
        let mut hear = watched(&core, "c1");
        hear(holds_as(held("A", asked_at(&core, "c1"), None, None), 1));
        assert_eq!(kept_goal(&core, "c1").unwrap().generation, a.generation);

        // Asked for and not yet answered, an end of the same objective
        // from before the ask, even in the same second, is not its own.
        let (_home, core, engine) = goaled_core("api-goal-watch-identity-older");
        let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
        engine.outbox.lock().unwrap().clear();
        let before = asked_at(&core, "c1") - 1;
        let mut hear = watched(&core, "c1");
        hear(holds_as(
            held("A", before - 1, Some(met("A", 5, 1)), Some(before)),
            1,
        ));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.generation.as_str(), kept.status),
            (a.generation.as_str(), GoalStatus::Active)
        );
        assert_eq!(engine.waiting(), [Some("A".to_string())]);
    }

    #[test]
    fn a_restart_brings_the_goal_up_to_the_harness_s_tries_and_last_check() {
        let (_home, core, engine) = goaled_core("api-goal-watch-progress");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
        hear(claude.not_met("A"));
        hear(went_on());
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(kept.tries, 1);
        // More work on the same setting while Chord was closed.
        let mut later = held("A", asked_at(&core, "c1"), None, None);
        later.checks = 5;
        later.tries = 4;
        later.check = Some("two files left".into());
        later.check_at = Some(crate::integrated::now_millis() + 2_000);
        let mut hear = watched(&core, "c1");
        hear(holds_as(later.clone(), 1));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(kept.generation, a.generation);
        assert_eq!(kept.tries, 4);
        assert_eq!(kept.last_check.unwrap().reason, "two files left");
        // Taken up into an empty store, its tries are the record's, not
        // its checks.
        let mut hear = watched(&core, "c2");
        later.tries = 2;
        hear(holds_as(later, 1));
        assert_eq!(kept_goal(&core, "c2").unwrap().tries, 2);
    }

    #[test]
    fn what_a_goal_spent_before_its_setting_survives_a_restart() {
        use crate::goals::GoalStatus;
        // Spent 100 tokens and four seconds, paused, resumed; Chord
        // restarts while the new setting runs, and hears it met, or finds
        // it met in the record.
        for ended_while_closed in [false, true] {
            let (_home, core, engine) = goaled_core("api-goal-watch-offset");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
            hear(turn_ended(100, 4_000));
            core.goal_pause("c1", "goaled", None, &a.generation)
                .unwrap();
            claude.answer_all(&engine, &mut hear);
            core.goal_resume("c1", "goaled", None, &a.generation)
                .unwrap();
            claude.answer_all(&engine, &mut hear);
            assert_eq!(claude.setting, 2);
            let at = asked_at(&core, "c1");
            let mut hear = watched(&core, "c1");
            if ended_while_closed {
                hear(holds_as(
                    held("A", at, Some(met("A", 50, 3)), Some(at + 1)),
                    2,
                ));
            } else {
                hear(holds_as(held("A", at, None, None), 2));
                hear(claude.says(met("A", 50, 3)));
            }
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!(
                (kept.generation.as_str(), kept.status),
                (a.generation.as_str(), GoalStatus::Met)
            );
            assert_eq!(
                (kept.tokens_used, kept.seconds_used),
                (150, 7),
                "ended while closed: {ended_while_closed}"
            );
        }
    }

    #[test]
    fn a_turn_s_spending_counts_towards_the_goal_that_ran_it() {
        use crate::goals::{GoalSaid, GoalStatus};
        let failed = GoalSaid::Failed {
            objective: "A".into(),
            reason: "cannot".into(),
            iterations: Some(2),
            tokens: Some(100),
            seconds: Some(4),
        };
        for a_ends in [None, Some(met("A", 100, 4)), Some(failed)] {
            let (_home, core, engine) = goaled_core("api-goal-watch-attribution");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
            // B is set while A's turn runs; its set waits behind it.
            let b = core.goal_set("c1", "goaled", None, "B", None).unwrap();
            if let Some(ended) = a_ends.clone() {
                hear(claude.says(ended));
            }
            hear(turn_ended(100, 4_000));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!(kept.generation, b.generation);
            assert_eq!((kept.tokens_used, kept.seconds_used), (0, 0), "{a_ends:?}");
            claude.answer_all(&engine, &mut hear);
            hear(claude.says(met("B", 50, 3)));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!(
                (kept.status, kept.tokens_used, kept.seconds_used),
                (GoalStatus::Met, 50, 3),
                "{a_ends:?}"
            );
        }
    }

    #[test]
    fn a_goal_cleared_with_no_session_running_stays_cleared() {
        use crate::goals::GoalSaid;
        let (_home, core, engine) = goaled_core("api-goal-watch-dormant-clear");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
        let at = asked_at(&core, "c1");
        // Cleared with no session to take the clear.
        assert!(core
            .goal_clear("c1", "goaled", None, &a.generation)
            .unwrap());
        engine.outbox.lock().unwrap().clear();
        // The next session starts with the harness still holding it: it is
        // cleared there, not taken up; and again after a restart that came
        // before the clear was answered.
        for _ in 0..2 {
            let mut hear = watched(&core, "c1");
            hear(holds_as(held("A", at, None, None), 1));
            assert_eq!(kept_goal(&core, "c1"), None);
            assert_eq!(engine.waiting(), [None]);
            engine.outbox.lock().unwrap().clear();
        }
        // Once the harness cleared it, nothing more goes.
        let mut hear = watched(&core, "c1");
        let cleared = GoalSaid::Cleared {
            objective: Some("A".into()),
        };
        hear(holds_as(held("A", at, Some(cleared), Some(at + 5)), 1));
        assert_eq!(kept_goal(&core, "c1"), None);
        assert!(engine.waiting().is_empty());
        // A goal set in the terminal since is taken up.
        let mut hear = watched(&core, "c1");
        hear(holds_as(held("C", at + 10_000, None, None), 2));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(kept.objective, "C");
        let store = core.session_store().unwrap();
        assert_eq!(store.goal_gone("c1").unwrap(), None);
    }

    #[test]
    fn an_answer_to_an_older_request_leaves_the_later_one_s_setting_to_be_known() {
        use crate::goals::GoalOrigin;
        // Set, then paused and resumed once or twice before the set's
        // answer is heard; the harness takes the last resume's set, and
        // Chord restarts before hearing it.
        for rounds in [1, 2] {
            let (_home, core, engine) = goaled_core("api-goal-watch-older-answer");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
            for _ in 0..rounds {
                core.goal_pause("c1", "goaled", None, &a.generation)
                    .unwrap();
                core.goal_resume("c1", "goaled", None, &a.generation)
                    .unwrap();
            }
            let resumed = asked_at(&core, "c1");
            // Every answer but the last is heard.
            while engine.outbox.lock().unwrap().len() > 1 {
                hear(claude.answer(&engine));
            }
            let link = kept_goal(&core, "c1").unwrap().native.unwrap();
            assert_eq!(
                (link.setting, link.asked, link.at),
                (None, true, resumed),
                "rounds: {rounds}"
            );
            let last = engine.next_message();
            claude.answer(&engine);
            let mut hear = watched(&core, "c1");
            hear(holds_as(
                made_by(held("A", resumed + 1, None, None), &last),
                claude.setting,
            ));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!(kept.generation, a.generation, "rounds: {rounds}");
            assert_ne!(kept.origin.known(), Some(GoalOrigin::Harness));
            assert!(kept.goes_on());
            assert_eq!(kept.native.unwrap().setting, Some(claude.setting));
        }
        // Only the set's answer is heard before Chord restarts, with the
        // pause's clear and the resume's set not yet carried out: the
        // setting the transcript holds, made by the set, is still Chord's.
        let (_home, core, engine) = goaled_core("api-goal-watch-older-answer-restart");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        core.goal_resume("c1", "goaled", None, &a.generation)
            .unwrap();
        let resumed = asked_at(&core, "c1");
        let first = engine.next_message();
        hear(claude.answer(&engine));
        engine.outbox.lock().unwrap().clear();
        let mut hear = watched(&core, "c1");
        hear(holds_as(
            made_by(held("A", resumed + 1, None, None), &first),
            claude.setting,
        ));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(kept.generation, a.generation);
        assert_ne!(kept.origin.known(), Some(GoalOrigin::Harness));
        assert!(kept.goes_on());
        assert_eq!(kept.native.unwrap().setting, Some(claude.setting));
        assert!(engine.waiting().is_empty());
        // Heard live, the last answer is the setting kept.
        let (_home, core, engine) = goaled_core("api-goal-watch-older-answer-live");
        let mut hear = watched(&core, "c1");
        let mut claude = Claude::default();
        let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        core.goal_resume("c1", "goaled", None, &a.generation)
            .unwrap();
        claude.answer_all(&engine, &mut hear);
        let link = kept_goal(&core, "c1").unwrap().native.unwrap();
        assert_eq!((link.setting, link.asked), (Some(2), false));
    }

    #[test]
    fn what_a_turn_spent_while_a_resume_waited_is_before_its_setting() {
        use crate::goals::GoalStatus;
        // A's turn runs as it is paused and resumed; the clear and set wait
        // behind it, which then spends 100 tokens and four seconds. Chord
        // restarts before hearing the set's answer, and finds the setting
        // met, or hears it met.
        for ended_while_closed in [false, true] {
            let (_home, core, engine) = goaled_core("api-goal-watch-waiting-resume");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let a = set_and_taken(&core, &engine, &mut claude, &mut hear, "A");
            core.goal_pause("c1", "goaled", None, &a.generation)
                .unwrap();
            core.goal_resume("c1", "goaled", None, &a.generation)
                .unwrap();
            hear(turn_ended(100, 4_000));
            let link = kept_goal(&core, "c1").unwrap().native.unwrap();
            assert_eq!((link.tokens_before, link.seconds_before), (100, 4));
            claude.answer(&engine);
            claude.answer(&engine);
            let at = asked_at(&core, "c1") + 1;
            let mut hear = watched(&core, "c1");
            if ended_while_closed {
                hear(holds_as(
                    held("A", at, Some(met("A", 50, 3)), Some(at + 1)),
                    2,
                ));
            } else {
                hear(holds_as(held("A", at, None, None), 2));
                hear(claude.says(met("A", 50, 3)));
            }
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!(
                (kept.generation.as_str(), kept.status),
                (a.generation.as_str(), GoalStatus::Met)
            );
            assert_eq!(
                (kept.tokens_used, kept.seconds_used),
                (150, 7),
                "ended while closed: {ended_while_closed}"
            );
        }
    }

    /// `held` as made by the command `message` carried.
    fn made_by(mut held: crate::goals::Held, message: &str) -> crate::goals::Held {
        held.by = Some(message.into());
        held
    }

    #[test]
    fn a_set_carried_out_after_its_goal_was_cleared_is_not_taken_up() {
        // A's set waits behind a running turn; A is cleared before the
        // harness answers. The harness then carries out the set, and the
        // session ends before the clear; the next session starts holding A,
        // heard live or not.
        for heard in [false, true] {
            let (_home, core, engine) = goaled_core("api-goal-watch-cleared-before-set");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
            assert!(core
                .goal_clear("c1", "goaled", None, &a.generation)
                .unwrap());
            let message = engine.next_message();
            let set = claude.answer(&engine);
            if heard {
                hear(set);
            }
            engine.outbox.lock().unwrap().clear();
            let carried_out = crate::integrated::now_millis() + 1_000;
            let mut hear = watched(&core, "c1");
            hear(holds_as(
                made_by(held("A", carried_out, None, None), &message),
                1,
            ));
            assert_eq!(kept_goal(&core, "c1"), None, "heard: {heard}");
            assert_eq!(engine.waiting(), [None]);
            engine.outbox.lock().unwrap().clear();
            // The same objective set again in the terminal since is the
            // user's, and taken up.
            let again = made_by(held("A", carried_out + 5_000, None, None), "typed-1");
            let mut hear = watched(&core, "c1");
            hear(holds_as(again, 2));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_ne!(kept.generation, a.generation);
            assert!(kept.goes_on());
        }
    }

    #[test]
    fn a_cleared_goal_s_requests_are_known_by_their_commands_as_the_session_next_starts() {
        // A is set, paused, resumed and cleared while a turn runs, so every
        // command waits. The harness carries out the set, or the set, the
        // pause's clear and the resume's set, and the session ends before
        // the last clear: whichever setting it holds is cleared there, not
        // taken up.
        for carried_out in [1, 3] {
            let (_home, core, engine) = goaled_core("api-goal-watch-cleared-requests");
            let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
            core.goal_pause("c1", "goaled", None, &a.generation)
                .unwrap();
            core.goal_resume("c1", "goaled", None, &a.generation)
                .unwrap();
            assert!(core
                .goal_clear("c1", "goaled", None, &a.generation)
                .unwrap());
            let mut claude = Claude::default();
            let mut last = String::new();
            for _ in 0..carried_out {
                last = engine.next_message();
                claude.answer(&engine);
            }
            engine.outbox.lock().unwrap().clear();
            let at = crate::integrated::now_millis() + 1_000;
            let mut hear = watched(&core, "c1");
            hear(holds_as(
                made_by(held("A", at, None, None), &last),
                claude.setting,
            ));
            assert_eq!(kept_goal(&core, "c1"), None, "carried out: {carried_out}");
            assert_eq!(engine.waiting(), [None], "carried out: {carried_out}");
        }
        // A is set and cleared, and the session ends with neither carried
        // out. The user then sets A in the terminal, the session's first
        // setting: it is the user's, taken up and not cleared.
        let (_home, core, engine) = goaled_core("api-goal-watch-cleared-then-typed");
        let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
        assert!(core
            .goal_clear("c1", "goaled", None, &a.generation)
            .unwrap());
        engine.outbox.lock().unwrap().clear();
        let typed = crate::integrated::now_millis() + 1_000;
        let mut hear = watched(&core, "c1");
        hear(holds_as(
            made_by(held("A", typed, None, None), "typed-1"),
            1,
        ));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_ne!(kept.generation, a.generation);
        assert!(kept.goes_on());
        assert!(engine.waiting().is_empty());
    }

    #[test]
    fn a_replaced_goal_s_set_carried_out_first_gives_way_to_its_replacement() {
        // A's set waits behind a running turn; B is set in its place, A
        // first cleared or not. The harness carries out A's set, and the
        // session ends before B's, A's set heard live or not. The next
        // session starts holding A: B is kept and asked for again.
        for (cleared_first, heard) in [(false, false), (false, true), (true, false), (true, true)] {
            let case = format!("cleared first: {cleared_first}, heard: {heard}");
            let (_home, core, engine) = goaled_core("api-goal-watch-replaced-set");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
            if cleared_first {
                assert!(core
                    .goal_clear("c1", "goaled", None, &a.generation)
                    .unwrap());
            }
            let b = core.goal_set("c1", "goaled", None, "B", None).unwrap();
            let first = engine.next_message();
            let set = claude.answer(&engine);
            if heard {
                hear(set);
            }
            engine.outbox.lock().unwrap().clear();
            let at = crate::integrated::now_millis() + 1_000;
            let mut hear = watched(&core, "c1");
            hear(holds_as(made_by(held("A", at, None, None), &first), 1));
            let kept = kept_goal(&core, "c1").unwrap();
            assert_eq!(
                (kept.objective.as_str(), kept.generation.as_str()),
                ("B", b.generation.as_str()),
                "{case}"
            );
            assert!(kept.goes_on(), "{case}");
            assert_eq!(engine.waiting(), [Some("B".to_string())], "{case}");
        }
    }

    #[test]
    fn an_older_set_or_resume_dropped_leaves_a_later_resume_standing() {
        // A is set, paused and resumed, once or twice, before any answer;
        // then the session drops the first set, or the first resume's set.
        for older_resume in [false, true] {
            let (_home, core, engine) = goaled_core("api-goal-watch-older-dropped");
            let mut hear = watched(&core, "c1");
            let mut claude = Claude::default();
            let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
            let rounds = if older_resume { 2 } else { 1 };
            for _ in 0..rounds {
                core.goal_pause("c1", "goaled", None, &a.generation)
                    .unwrap();
                core.goal_resume("c1", "goaled", None, &a.generation)
                    .unwrap();
            }
            let resumed = asked_at(&core, "c1");
            // The commands: set, then a clear and a set for each round.
            let dropped = if older_resume {
                engine.outbox.lock().unwrap().remove(2).unwrap()
            } else {
                engine.outbox.lock().unwrap().pop_front().unwrap()
            };
            assert_eq!(dropped.1.as_deref(), Some("A"));
            let waiting = engine.waiting();
            hear(dropped_line(&dropped.0));
            let kept = kept_goal(&core, "c1").unwrap();
            assert!(kept.goes_on(), "older resume: {older_resume}");
            let link = kept.native.unwrap();
            assert_eq!((link.asked, link.at), (true, resumed));
            assert!(!link.requests.contains(&dropped.0));
            assert_eq!(engine.waiting(), waiting, "no clear follows the drop");
            // The rest carried out in order: the harness runs A, and the
            // later resume's setting is the one kept.
            claude.answer_all(&engine, &mut hear);
            assert_eq!(claude.holds.as_deref(), Some("A"));
            let kept = kept_goal(&core, "c1").unwrap();
            assert!(kept.goes_on(), "older resume: {older_resume}");
            let link = kept.native.unwrap();
            assert_eq!(
                (link.setting, link.asked),
                (Some(claude.setting), false),
                "older resume: {older_resume}"
            );
            assert!(link.requests.is_empty());
        }
        // The latest request dropped still pauses the goal.
        let (_home, core, engine) = goaled_core("api-goal-watch-latest-dropped");
        let mut hear = watched(&core, "c1");
        let a = core.goal_set("c1", "goaled", None, "A", None).unwrap();
        core.goal_pause("c1", "goaled", None, &a.generation)
            .unwrap();
        core.goal_resume("c1", "goaled", None, &a.generation)
            .unwrap();
        let latest = engine.outbox.lock().unwrap().pop_back().unwrap();
        hear(dropped_line(&latest.0));
        let kept = kept_goal(&core, "c1").unwrap();
        assert!(!kept.goes_on());
        assert!(!kept.native.unwrap().asked);
    }

    #[test]
    fn a_session_whose_harness_has_no_goals_hands_the_goal_to_chord_s_judge() {
        use crate::goals::{GoalEngine, GoalSaid};
        let (_home, core, _engine) = goaled_core("api-goal-watch-no-goals");
        let goal = core.goal_set("c1", "goaled", None, "ship", None).unwrap();
        let mut hear = watched(&core, "c1");
        hear(said_line(
            GoalSaid::Holds {
                held: None,
                readable: true,
                takes: false,
            },
            None,
            Some(0),
        ));
        let kept = kept_goal(&core, "c1").unwrap();
        assert_eq!(
            (kept.engine.known(), kept.generation.as_str()),
            (Some(GoalEngine::Chord), goal.generation.as_str())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_run_started_again_has_the_name_and_the_starter_the_window_said_last() {
        let home = Scratch::new("api-sessions-told");
        let mut core = core_at(&home);
        core.plugins = Some(crate::plugins::Plugins::new(
            &home,
            Arc::new(Recorder::default()),
        ));
        core.runs
            .lock()
            .unwrap()
            .insert("int-1".into(), run_of("claude-code"));
        core.plugins().unwrap().session_started(
            "int-1",
            Started {
                session: Some("kid-1"),
                token: None,
                project: "/p",
                cwd: "/p",
                name: None,
                starter: Some("lead-1"),
                continues: None,
                worktree: false,
                branch: None,
                by: None,
            },
        );
        let told = |sessions: serde_json::Value| {
            let sessions: Vec<crate::plugins::SessionNews> =
                serde_json::from_value(sessions).unwrap();
            let taken = core.plugin_sessions_told("/p", &sessions).unwrap();
            let runs = core.runs.lock().unwrap();
            let run = &runs["int-1"];
            (taken, run.name.clone(), run.starter.clone())
        };
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        let (jitter, lead) = (Some("Jitter".to_string()), Some("lead-2".to_string()));
        assert_eq!(
            told(json!([{ "id": "kid-1", "name": "Jitter", "starter": "lead-2" }])),
            (ids(&["kid-1"]), jitter.clone(), lead.clone())
        );
        // Another session's news is not its, and one that is not known here
        // is not taken unless it has ended.
        assert_eq!(
            told(json!([
                { "id": "kid-2", "name": "Docs" },
                { "id": "kid-3", "name": "Over", "ended": { "cwd": "/p" } },
            ])),
            (ids(&["kid-3"]), jitter, lead.clone())
        );
        // A name that is gone goes, and a starter that is not said stands.
        assert_eq!(
            told(json!([{ "id": "kid-1", "name": null }])),
            (ids(&["kid-1"]), None, lead)
        );
        // The session it goes on from is kept for the next run, and stands
        // where it is not said.
        told(json!([{ "id": "kid-1", "continues": "kid-0" }]));
        told(json!([{ "id": "kid-1" }]));
        let runs = core.runs.lock().unwrap();
        assert_eq!(runs["int-1"].continues.as_deref(), Some("kid-0"));
    }

    /// A run of `agent`, as the core keeps one for a session it started.
    fn run_of(agent: &str) -> Run {
        Run {
            harness_agent: None,
            agent: agent.into(),
            project: PathBuf::new(),
            cwd: None,
            session: None,
            token: None,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            profile: None,
            account: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            plugin_start: None,
            continues: None,
            name: None,
            team: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_goal_request_naming_another_conversation_s_session_reaches_nothing() {
        let (_home, core, engine) = goaled_core("api-goal-session-mismatch");
        let vars = HashMap::new();
        let started = crate::integrated::start(
            Arc::new(Recorder::default()),
            Arc::clone(&core.integrated),
            &crate::integrated::tests::Minting,
            &crate::integrated::tests::bare(&vars),
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        let id = started.id.clone();
        crate::integrated::tests::ready(&core.integrated, &id, "c-live");
        let runs = "c-live".to_string();
        // Another conversation's session.
        let refused = core.goal_set("not-it", "goaled", Some(&id), "ship", None);
        assert!(refused.unwrap_err().contains("another conversation"));
        // A session of another harness.
        core.runs
            .lock()
            .unwrap()
            .insert(id.clone(), run_of("fixed"));
        let refused = core.goal_set(&runs, "goaled", Some(&id), "ship", None);
        assert!(refused.unwrap_err().contains("runs fixed"));
        assert!(engine.asks("not-it").is_empty() && engine.asks(&runs).is_empty());
        assert!(engine.waiting().is_empty());
        assert_eq!(kept_goal(&core, "not-it"), None);
        assert_eq!(kept_goal(&core, &runs), None);
        // Its own conversation's, of its own harness, is taken.
        core.runs
            .lock()
            .unwrap()
            .insert(id.clone(), run_of("goaled"));
        core.goal_set(&runs, "goaled", Some(&id), "ship", None)
            .unwrap();
        let _ = crate::integrated::stop(&core.integrated, &id);
    }

    #[test]
    fn a_replacement_answer_another_chord_overtook_leaves_the_engine_with_the_goal_kept() {
        use crate::goals::{Ask, Refusal};
        for ask in [Ask::Pause, Ask::Resume] {
            let (home, core, engine) = goaled_core("api-goal-replaced-overtaken");
            // Another Chord on the same store, with the same engine.
            let mut registry = adapter::Registry::default();
            registry
                .register(Arc::new(Goaled(Arc::clone(&engine))))
                .unwrap();
            let other = Arc::new(Core::at_home_with_registry(
                Arc::new(Recorder::default()),
                Some(home.to_path_buf()),
                registry,
            ));
            // The engine holds the goal it was last given. Once armed, a
            // pause or resume first lets the other Chord set the goal again,
            // pausing it where this one resumes, and is then carried out on
            // the goal the other Chord set, answered with as a replacement.
            let held = Arc::new(Mutex::new(None::<crate::goals::Goal>));
            let armed = Arc::new(Mutex::new(false));
            {
                let (held, armed, other) =
                    (Arc::clone(&held), Arc::clone(&armed), Arc::clone(&other));
                engine.on_ask(Arc::new(move |asked, goal| {
                    let overtaking = asked == ask && std::mem::take(&mut *armed.lock().unwrap());
                    if !overtaking {
                        let taken = match asked {
                            Ask::Clear => None,
                            Ask::Restore => Some(goal.carried()),
                            _ => Some(goal.clone()),
                        };
                        *held.lock().unwrap() = taken.clone();
                        return Ok(taken.unwrap_or_else(|| goal.clone()));
                    }
                    let second = other
                        .goal_set("c1", "goaled", None, "second", None)
                        .unwrap();
                    if ask == Ask::Resume {
                        other
                            .goal_pause("c1", "goaled", None, &second.generation)
                            .unwrap();
                    }
                    let mut now = held.lock().unwrap().clone().unwrap();
                    assert_eq!(now.generation, second.generation, "{ask:?}");
                    now.paused = ask == Ask::Pause;
                    *held.lock().unwrap() = Some(now.clone());
                    Err(Refusal::replaced(now))
                }));
            }
            let first = core.goal_set("c1", "goaled", None, "first", None).unwrap();
            if ask == Ask::Resume {
                core.goal_pause("c1", "goaled", None, &first.generation)
                    .unwrap();
            }
            *armed.lock().unwrap() = true;
            let asked = match ask {
                Ask::Pause => core.goal_pause("c1", "goaled", None, &first.generation),
                _ => core.goal_resume("c1", "goaled", None, &first.generation),
            };
            assert!(asked.is_err(), "{ask:?}");
            // The other Chord's setting stays as it set it, and the engine
            // is left with it, not with the request carried out on it.
            let kept = core.session_store().unwrap().goal("c1").unwrap().unwrap();
            assert_eq!(kept.objective, "second", "{ask:?}");
            assert_eq!(kept.paused, ask == Ask::Resume, "{ask:?}");
            assert_eq!(held.lock().unwrap().clone(), Some(kept), "{ask:?}");
        }
    }

    /// A Codex whose thread is the turn Codex 0.177.4 writes when it is
    /// ended while asking whether `call_1` may run: the command declined,
    /// the turn interrupted. With `then`, the user said something after.
    struct CodexEnded {
        then: bool,
    }

    const CODEX_ENDED: adapter::Description = adapter::Description {
        id: Cow::Borrowed("codex-ended"),
        ..FIXED_HARNESS
    };
    const CODEX_ENDED_THEN: adapter::Description = adapter::Description {
        id: Cow::Borrowed("codex-ended-then"),
        ..FIXED_HARNESS
    };

    impl adapter::Harness for CodexEnded {
        fn describe(&self) -> &adapter::Description {
            if self.then {
                &CODEX_ENDED_THEN
            } else {
                &CODEX_ENDED
            }
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn resume(&self, _ctx: &LaunchCtx, _session: &str) -> Result<Surface, String> {
            Err("not started here".into())
        }
        fn records(&self) -> Option<&dyn crate::records::Records> {
            Some(self)
        }
    }

    impl crate::records::Records for CodexEnded {
        fn list_many(
            &self,
            _ctx: &crate::records::RecordsCtx,
            projects: &[PathBuf],
        ) -> Vec<Vec<transcripts::Transcript>> {
            projects.iter().map(|_| Vec::new()).collect()
        }
        fn title(&self, _ctx: &crate::records::RecordsCtx, _session: &str) -> Option<String> {
            None
        }
        fn history(
            &self,
            _ctx: &crate::records::RecordsCtx,
            project: &Path,
            _cwd: Option<&Path>,
            session: &str,
        ) -> Result<crate::integrated::History, String> {
            let mut turns = Vec::new();
            if self.then {
                turns.push(json!({
                    "id": "turn_2", "status": "completed", "startedAt": 20, "completedAt": 22,
                    "durationMs": 1500, "error": null, "itemsView": "full",
                    "items": [{
                        "type": "userMessage", "id": "u_2", "clientId": null,
                        "content": [{ "type": "text", "text": "never mind", "text_elements": [] }],
                        "startedAtMs": 20_000, "completedAtMs": 20_000,
                    }],
                }));
            }
            turns.push(json!({
                "id": "turn_1", "status": "interrupted", "startedAt": 10, "completedAt": 12,
                "durationMs": 1500, "error": null, "itemsView": "full",
                "items": [
                    {
                        "type": "userMessage", "id": "u_1", "clientId": null,
                        "content": [{ "type": "text", "text": "test it", "text_elements": [] }],
                        "startedAtMs": 10_000, "completedAtMs": 10_000,
                    },
                    {
                        "type": "commandExecution", "id": "call_1",
                        "command": "/bin/zsh -lc 'npm test'", "cwd": project,
                        "commandActions": [], "status": "declined",
                        "aggregatedOutput": null, "exitCode": null, "durationMs": null,
                        "startedAtMs": 10_100, "completedAtMs": 10_200,
                    },
                ],
            }));
            let mut codex = TurnsOf(Some(turns));
            crate::codex_history::read(&mut codex, session, project)
        }
    }

    /// Codex's app-server answering one page of turns, newest first.
    struct TurnsOf(Option<Vec<Value>>);

    impl crate::codex_history::Ask for TurnsOf {
        fn ask(&mut self, method: &str, _params: Value) -> crate::codex_history::Answer {
            match (method, self.0.take()) {
                ("thread/turns/list", Some(turns)) => crate::codex_history::Answer::Result(
                    json!({ "data": turns, "nextCursor": null, "backwardsCursor": null }),
                ),
                _ => crate::codex_history::Answer::Gone("nothing more".into()),
            }
        }
    }

    fn resumed_run(agent: &str, project: &Path, config_dir: Option<&Path>) -> Run {
        Run {
            harness_agent: None,
            agent: agent.into(),
            project: project.to_path_buf(),
            cwd: None,
            session: None,
            token: None,
            model: None,
            mode: None,
            effort: None,
            config_dir: config_dir.map(|dir| dir.display().to_string()),
            profile: None,
            instructions: None,
            start_only: false,
            afresh: false,
            compact_at: None,
            cache_ttl: None,
            reads_only: false,
            starter: None,
            made_worktree: false,
            account: None,
            plugin_start: None,
            continues: None,
            name: None,
            team: None,
            again: false,
            from_here: false,
            last_chosen: LastChosen::default(),
            joining: None,
            wrap_up_at: None,
            undo: None,
            compaction: None,
            hold: Default::default(),
            fork: None,
            unsaid_fork: None,
            policy: None,
            agent_settings: Default::default(),
        }
    }

    fn asked(request: &str, call: &str, question: bool) -> crate::integrated::Event {
        use crate::integrated::{Choice, Event, Offer, Question};
        if question {
            return Event::QuestionAsked {
                request: request.into(),
                call: Some(call.into()),
                parent: None,
                questions: vec![Question {
                    header: None,
                    question: "Which database?".into(),
                    options: vec![],
                    multiple: false,
                    secret: false,
                    other: true,
                    optional: false,
                }],
                before_restart: false,
                mark: None,
            };
        }
        let offer = |choice| Offer {
            choice,
            remembers: None,
            message: false,
        };
        Event::PermissionAsked {
            request: request.into(),
            call: Some(call.into()),
            parent: None,
            tool: "Bash".into(),
            requested: None,
            input: json!({ "command": "npm test" }),
            truncated: false,
            description: None,
            path: None,
            reads_only: false,
            choices: vec![offer(Choice::Allow), offer(Choice::Deny)],
            page: None,
            review: None,
            before_restart: false,
            mark: None,
        }
    }

    /// Claude Code 2.1.347 and Codex 0.177.4, ended while they wait on the
    /// user, each write a result for the call they waited on: Chord ending
    /// them is not the user moving on, so the request is kept for the
    /// conversation's next start. Only what the user says after it lets it
    /// go.
    #[test]
    fn a_request_the_harness_failed_as_it_was_ended_comes_back() {
        let mut registry = adapter::Registry::default();
        registry
            .register(Arc::new(CodexEnded { then: false }))
            .unwrap();
        registry
            .register(Arc::new(CodexEnded { then: true }))
            .unwrap();
        let home = Scratch::new("api-kept-asks-ended");
        let core = core_at_with_registry(&home, registry);
        let file = crate::kept_asks::path(&home);
        let project = home.join("project");
        let claude = home.join("claude");
        let folder = crate::claude_records::directory_for(&claude, &project);
        std::fs::create_dir_all(&folder).unwrap();

        let rejected = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). STOP what you are doing and wait for the user to tell you how to proceed.";
        let failed = "Tool permission request failed: Error: Stream closed";
        let transcript = |call: &str, tool: &str, result: &str, then: bool| {
            let mut lines = vec![
                json!({"type": "user", "uuid": "u-1", "parentUuid": null, "timestamp": "2026-12-15T10:00:00.000Z",
                    "message": {"role": "user", "content": "test it"}}),
                json!({"type": "assistant", "uuid": "a-1", "parentUuid": "u-1", "timestamp": "2026-12-15T10:00:01.000Z",
                    "message": {"id": "m-1", "role": "assistant", "stop_reason": "tool_use",
                        "content": [{"type": "tool_use", "id": call, "name": tool, "input": {"command": "npm test"}}]}}),
                json!({"type": "user", "uuid": "r-1", "parentUuid": "a-1", "timestamp": "2026-12-15T10:00:02.000Z",
                    "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": call, "is_error": true, "content": result}]}}),
            ];
            if tool == "AskUserQuestion" {
                lines.push(json!({"type": "user", "uuid": "i-1", "parentUuid": "r-1", "timestamp": "2026-12-15T10:00:02.000Z",
                    "message": {"role": "user", "content": [{"type": "text", "text": "[Request interrupted by user for tool use]"}]}}));
            }
            if then {
                let last = lines.last().unwrap()["uuid"].clone();
                lines.push(json!({"type": "user", "uuid": "u-2", "parentUuid": last, "timestamp": "2026-12-15T10:05:00.000Z",
                    "message": {"role": "user", "content": "never mind"}}));
            }
            lines
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>()
        };
        let cases = [
            (
                "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e01",
                "toolu_q",
                "AskUserQuestion",
                rejected,
                true,
            ),
            (
                "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e02",
                "toolu_p",
                "Bash",
                failed,
                false,
            ),
        ];
        for then in [false, true] {
            for (session, call, tool, result, question) in cases {
                std::fs::write(
                    folder.join(format!("{session}.jsonl")),
                    transcript(call, tool, result, then),
                )
                .unwrap();
                crate::kept_asks::keep(&file, session, &asked("1", call, question)).unwrap();
                core.settle_kept_asks(
                    &resumed_run("claude-code", &project, Some(&claude)),
                    session,
                );
                assert_eq!(
                    crate::kept_asks::holds(&file, session),
                    !then,
                    "{tool} after {then}"
                );
                crate::kept_asks::forget_all(&file, session).unwrap();
            }
            let agent = if then {
                "codex-ended-then"
            } else {
                "codex-ended"
            };
            let thread = "019a0000-0000-7000-8000-000000000001";
            crate::kept_asks::keep(&file, thread, &asked("0", "call_1", false)).unwrap();
            core.settle_kept_asks(&resumed_run(agent, &project, None), thread);
            assert_eq!(crate::kept_asks::holds(&file, thread), !then, "{agent}");
            crate::kept_asks::forget_all(&file, thread).unwrap();
        }
    }
}
