//! The Agent Client Protocol, spoken to any agent that serves it.
//!
//! An ACP agent is started as a child and spoken to in JSON-RPC over its
//! stdio (see [`crate::acp_rpc`]). This side is the client: it asks the
//! agent to `initialize`, opens a conversation with `session/new`, or goes
//! on with one by `session/resume` or `session/load`, whichever the agent
//! advertises, and sends each message as a `session/prompt`, whose answer
//! is the end of the turn. What happens in a turn comes as `session/update`
//! notifications, which leave here as the agent-neutral events of the
//! integrated sessions. Nothing ACP-shaped goes past this file.
//!
//! What differs between agents that speak it is a [`Profile`]: the command
//! that starts one, its environment, which of the optional methods to use,
//! the `_meta` it understands, what it does with a prompt sent while a turn
//! runs, its modes, how it is held to reading only, how it says a turn
//! failed where the protocol does not, how it reaches Chord's tools and
//! which folders it trusts.
//!
//! A session's instructions go through the profile's `_meta` as the
//! conversation opens, a resumed one included, or else with its first
//! prompt. The folder is given by its resolved path.
//!
//! The client offers the agent no file system and no terminal: the agent
//! reads and writes files and runs commands itself, in the folder it was
//! started in, as it does in its own terminal. Chord has no editor buffers
//! the agent should see in place of the disk, and a terminal of Chord's for
//! each command would run in the same folder with the same rights, so
//! either would only move the agent's own work through this side.
//!
//! The agent's permission requests and question forms are put to the user
//! (see [`asks`]), but for those the session holds back itself: an edit
//! while it reads only, a command that hands the work over while a gate of
//! its team's run holds it, and a request the driver cannot read or map
//! to a refusal, or whose shown input may not be what runs. Those are
//! refused, or cancelled, at once. The one request allowed without asking
//! is a call of one of Chord's own tools that run unasked, from the
//! conversation itself, where the profile's rule for its tools says so;
//! it is allowed once, never always. No other path allows what the user
//! did not.
//! A request that comes with no turn running, or in one being stopped, is
//! answered `cancelled` without asking, as is one still open when its
//! turn stops, when the session stops, or when the agent withdraws it.
//! Anything else the client was not offered is told it is not handled.
//!
//! The model, the mode and the effort are the agent's config options (see
//! [`config`]). The profile's mode table says which of the agent's modes
//! Chord starts, switches to and keeps; a mode outside it is never set by
//! Chord and is told as unknown. Agents reset the three on a resume, so
//! the driver sets them again from what Chord holds before it says the
//! session is ready, and with it before the first prompt. A session whose
//! agent cannot be put on the mode it is to be on, and is on one that may
//! allow more, does not begin.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::acp_rpc::{self, Incoming, Rpc, RpcError, AUTH_REQUIRED, METHOD_NOT_FOUND, NOT_FOUND};
use crate::adapter::{
    prepare_process, process, PermissionMode, CONVERSATION_VIEW, ORCHESTRATOR_ROLE, ROLE_VAR,
    SESSION_VAR, VIEW_VAR,
};
use crate::integrated::{
    ChangeKind, Choice, CommandInfo, CompactReason, Control, Driver, ErrorKind, Event, FileChange,
    Hunk, Image, Launch, MessageState, ModeInfo, ModelInfo, NoticeLevel, Outcome, PlanStep,
    Prepared, Protocol, Question, Reading, Sending, StepStatus, ToolKind, Usage, CONTENT_KEEP,
};

#[path = "acp_asks.rs"]
mod asks;
#[path = "acp_commands.rs"]
pub(crate) mod commands;
#[path = "acp_config.rs"]
mod config;
#[path = "acp_permissions.rs"]
mod permissions;
#[path = "acp_results.rs"]
pub(crate) mod results;
#[path = "acp_review.rs"]
mod review;
#[path = "acp_reviewer.rs"]
pub(crate) mod reviewer;

use config::{Config, Setting};

/// The most permission requests and questions that wait for the user at
/// once; one past it is refused or declined.
const ASKED_KEEP: usize = 32;

/// The longest command a permission request may run to be put to the user:
/// as much of each string of a tool's input as the window is given.
const SHOWN_KEEP: usize = crate::integrated::OUTPUT_KEEP;

/// How much of the agent's last message of a turn is kept, to read a
/// failure the agent says only in words.
const SAID_KEEP: usize = 4096;

/// How much of the agent's words a notice shows.
const NOTICE_KEEP: usize = 4096;

/// The protocol version this side speaks.
const PROTOCOL_VERSION: u64 = 1;

/// The name the workbench gives itself in the handshake.
const CLIENT_NAME: &str = "chord";

/// How much of the head and of the tail of a line too long to read is
/// kept, to find out what it was: a message's id and method may come
/// before its params or after them.
const HEAD_KEEP: usize = 4096;
const TAIL_KEEP: usize = 4096;

/// How many update kinds the driver does not know it logs, each once.
const SKIPPED_KINDS_KEEP: usize = 32;

/// What an agent does with a prompt sent while a turn of its runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// It takes the prompt into the running turn, which goes on with it.
    /// The message is named as taken when the agent answers the prompt the
    /// turn was on, or the steered one.
    Steers,
    /// It stops the running turn and answers the prompt in a turn of its
    /// own. Sending now stops the turn with `session/cancel`, and once the
    /// agent says the turn has ended the message goes back to the core,
    /// which sends it as the next turn's.
    Aborts,
}

/// The optional methods the driver uses with an agent that advertises
/// them. One the agent advertises and the profile turns off is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uses {
    /// `session/resume`: going on with a conversation without its history
    /// sent again, preferred over `session/load` where both are offered.
    pub resume: bool,
    /// `session/load`: going on with a conversation whose history the
    /// agent sends again first, which is passed over here.
    pub load: bool,
    /// `session/close`, sent before the agent's stdin closes.
    pub close: bool,
    /// `session/fork`: a new conversation that goes on from the end of
    /// another, which stays as it was.
    pub fork: bool,
}

/// The `_meta` fields beyond the protocol that an agent understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    /// Where under `_meta` of `session/new`, `session/resume` and
    /// `session/load` the agent takes text to add to its system prompt, as
    /// the keys leading to it. None where it takes none.
    pub system_prompt_append: Option<&'static [&'static str]>,
    /// Where under `_meta` of `session/new`, `session/resume` and
    /// `session/load` answers the agent names the account's plan tier, as
    /// the keys leading to a string or an object with `name` (or `id`).
    /// None where it names none.
    pub tier: Option<&'static [&'static str]>,
}

/// How an agent is held to reading only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadsOnly {
    /// By a mode of its own that never edits the project, which the
    /// session is switched to while it reads only and back after. The
    /// mode the user chose stays the session's mode meanwhile. An edit
    /// the agent asks about is refused as well.
    Mode(&'static str),
    /// By refusing every edit the agent asks about. It holds only in a
    /// mode in which the agent asks before each edit, and nothing checks
    /// that the agent is in one. A manifest harness with no
    /// `reads_only_mode` is held this way.
    RefusingEdits,
}

/// What differs between agents that speak ACP.
///
/// The core gives up on a message the agent has not named within its
/// handover deadline. The driver names a turn's start on the agent's first
/// update of any kind, and a steered message when a prompt is answered, so
/// an agent for a profile must say something, or answer, within that time.
#[derive(Debug)]
pub struct Profile {
    /// The harness id, used to read its description from the registry and
    /// name its events to the window. The description supplies the minimum
    /// version accepted in the handshake.
    pub name: &'static str,
    /// What the user knows the agent as, for messages.
    pub label: &'static str,
    /// The program to find on the PATH.
    pub binary: &'static str,
    /// The arguments that start it speaking ACP.
    pub args: &'static [&'static str],
    /// The arguments a start adds after them, from what it gave the
    /// harness alone, such as the agent of the harness's own the session
    /// runs as. None for an agent that takes none.
    pub start_args: Option<fn(&crate::adapter::Start) -> Vec<String>>,
    /// Variables set for it beside the user's environment.
    pub env: &'static [(&'static str, &'static str)],
    pub busy: Busy,
    pub uses: Uses,
    pub meta: Meta,
    /// The harness's mode table: the agent's modes Chord knows, which of
    /// them it starts and switches to, and in what words.
    pub modes: &'static [PermissionMode],
    /// The agent offers no mode, and the arguments it is started with hold
    /// it in the table's asks-first mode, so that is the mode it is taken
    /// to be in.
    pub modeless: bool,
    /// The mode the agent's own terminal starts a conversation in when
    /// none is named, as the user's settings under the home give it, where
    /// the agent's ACP server opens in another whatever those settings
    /// say. A session given no mode is put in it where the agent offers
    /// and takes it, and goes on in the mode the agent opened on, unasked,
    /// where not. None where the server opens as the terminal would.
    pub settings_mode: Option<fn(&Path) -> Option<&'static str>>,
    pub reads_only: ReadsOnly,
    /// The modes in which the agent asks before it runs a command, so that
    /// a push a gate of the team's run holds reaches the permission path.
    /// In any other the agent may push without asking. Even in these, a
    /// command the user's own rules for the agent allow runs unasked.
    pub asks_commands: &'static [&'static str],
    /// The keys of a tool's input that name the file it writes, where the
    /// agent has such keys. The path the user is shown is taken from the
    /// call's diffs, else from these, before the places the call names.
    pub path_keys: &'static [&'static str],
    /// Project-relative configuration paths declared by a manifest.
    pub config_paths: &'static [&'static str],
    /// How the agent says a turn failed where it answers the prompt as an
    /// ordinary end: a message beginning with this, and no usage on the
    /// answer. No part of the protocol says so, so a check of the agent's
    /// contract must watch it. None where the agent fails a turn only by
    /// an error answer.
    pub failed_text: Option<&'static str>,
    /// Chord's tools, for an agent that reaches them only through a server
    /// its own configuration names. None for an agent given none.
    pub own_tools: Option<OwnTools>,
    /// How the agent's own record of the folders the user trusts is read
    /// and written, for an agent that runs a folder's own hooks or servers
    /// without asking in ACP. None where every folder starts unasked.
    pub trust: Option<Trust>,
    /// The slash command the agent compacts the conversation on when sent
    /// it as a prompt of its own, which takes no words after it. None
    /// where Chord does not ask the agent to compact.
    pub compact: Option<&'static str>,
    /// For an agent whose account is a home of its own, which it runs
    /// under as [`crate::account_home`] says: whether that home, given with
    /// the environment the agent starts with, can start a conversation, and
    /// why not. The home is then also where the agent's settings are read,
    /// its mode among them. None for an agent whose accounts are not homes.
    pub account_home: Option<AccountHome>,
}

/// Whether an agent can start a conversation under the account's home
/// given, with the environment it starts with, and why not.
pub type AccountHome = fn(&Path, &HashMap<String, String>) -> Result<(), String>;

/// Chord's tools as an agent reaches them through its own configuration,
/// which the core reads to give a session the tool server or not.
#[derive(Debug, Clone, Copy)]
pub struct OwnTools {
    /// Why a session that follows a workflow, which hands out its work
    /// with Chord's tools, is not started where the configuration does not
    /// name Chord's server.
    pub missing: &'static str,
    /// What a session started without them is told, once.
    pub without: &'static str,
    /// Checks the command hook installed alongside the agent's own tools.
    pub run_hook: crate::integrated::RunHook,
    /// Whether a permission request's tool call, of a session that runs
    /// in the resolved folder given under the core's home given, is for
    /// one of Chord's tools that runs unasked, by the rule the agent's
    /// hooks apply in a terminal. Such a request is allowed once by the
    /// driver; every other is put to the user.
    pub approves: fn(&Path, &Value, &Path) -> bool,
    /// The name and arguments of a call of one of an MCP server's tools as
    /// Chord gives such a call of any harness, `mcp__<server>__<tool>` and
    /// the tool's own arguments, from the agent's own name and input for
    /// it. None where the agent calls them by the name Chord gives them,
    /// or for a call of no server's tool.
    pub names_call: Option<NamesCall>,
    /// The server and tool identified separately by the raw call, before
    /// any renaming for display. A combined name alone gives neither.
    pub server_tool: ServerTool,
    /// Whether the configured Chord server belongs to this home in the
    /// given workspaces, with no project override.
    pub own_server: fn(&Path, &[PathBuf]) -> bool,
    /// The name a permission request shows such a call by, and the input
    /// it shows with it, from the agent's own name and input, where the
    /// call is unambiguous: the request then shows what the agent will run
    /// whatever names it. Given the core's home where the driver allows
    /// Chord's own tools and the resolved folder the session runs in. None
    /// where a request shows the call as the agent gives it.
    pub names_asked: Option<NamesAsked>,
}

type RecordTrust = fn(&Path, &Path, &mut dyn FnMut() -> Result<(), String>) -> Result<(), String>;

/// An agent's record of the folders the user trusts, under the core's
/// home.
#[derive(Debug, Clone, Copy)]
pub struct Trust {
    pub trusted: fn(&Path, &Path) -> bool,
    pub project: fn(&Path, &Path) -> Option<PathBuf>,
    /// Appends a resolved path without following it again.
    pub record: RecordTrust,
}

/// An agent that speaks ACP, as its profile describes it.
pub struct Acp {
    replay_records: bool,
    profile: &'static Profile,
    /// What the program's version output must match, for a program
    /// another of the same name could be.
    identity: Option<&'static crate::manifest::Identity>,
}

impl Acp {
    pub const fn new(profile: &'static Profile) -> Self {
        Self {
            profile,
            identity: None,
            replay_records: false,
        }
    }

    /// A harness with no local transcript gets the pre-run record from load.
    pub const fn replay_records(self, replay_records: bool) -> Self {
        Self {
            replay_records,
            ..self
        }
    }

    /// Holds the program to a version output that matches `identity`, where
    /// one is given.
    pub const fn identified(self, identity: Option<&'static crate::manifest::Identity>) -> Self {
        Self { identity, ..self }
    }
}

impl Protocol for Acp {
    fn takes_command_results(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        self.profile.name
    }

    fn command(&self, launch: &Launch) -> Result<Prepared, String> {
        let profile = self.profile;
        let binary = crate::manifest::locate(launch.env, profile.binary, self.identity)
            .program(profile.binary, profile.label)?;
        if launch.resume && launch.session.is_none() {
            return Err(format!(
                "there is no {} conversation to resume",
                profile.label
            ));
        }
        let mut command = process(&binary, launch.env);
        command.args(profile.args);
        if let Some(start_args) = profile.start_args {
            command.args(start_args(launch.start));
        }
        let folder =
            dunce::canonicalize(launch.project).unwrap_or_else(|_| launch.project.to_path_buf());
        prepare_process(&mut command, &folder, launch.env);
        command.envs(profile.env.iter().copied());
        if let Some(token) = launch.token {
            command.env(SESSION_VAR, token);
        }
        if launch.orchestrator {
            command.env(ROLE_VAR, ORCHESTRATOR_ROLE);
        }
        command.env(VIEW_VAR, CONVERSATION_VIEW);
        // An account whose home is the user's own runs as the user's
        // account, whose login may be in the keychain rather than the home.
        let account = launch
            .config_dir
            .filter(|account| launch.home != Some(*account));
        if let (Some(check), Some(account)) = (profile.account_home, account) {
            let home = launch
                .home
                .ok_or("there is no home folder to run an account's session from")?;
            check(account, launch.env)?;
            command.envs(crate::account_home::vars(home, account, launch.env)?);
        }
        Ok(Prepared {
            command,
            files: vec![],
        })
    }

    fn driver(&self, launch: &Launch) -> Box<dyn Driver> {
        let mut driver = AcpDriver::new(self.profile, launch);
        driver.replay_records = self.replay_records;
        Box::new(driver)
    }

    /// By the profile's record, where it keeps one; every folder starts
    /// without asking otherwise.
    fn trusted(
        &self,
        home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        folder: &Path,
    ) -> bool {
        self.profile
            .trust
            .is_none_or(|trust| (trust.trusted)(home, folder))
    }

    fn worktree_trust_scope(&self) -> &'static str {
        "covers the project and all its worktrees, including later ones."
    }

    fn trust_target(
        &self,
        home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        folder: &Path,
    ) -> PathBuf {
        self.profile
            .trust
            .and_then(|trust| (trust.project)(home, folder))
            .unwrap_or_else(|| crate::trust::resolved(folder))
    }

    fn trust_exact(
        &self,
        home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        folder: &Path,
        check: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        match self.profile.trust {
            Some(trust) => (trust.record)(home, folder, check),
            None => Ok(()),
        }
    }

    fn trust_confirmed(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        expected: &Path,
    ) -> Result<(), String> {
        let target = self.trust_target(home, config_dir, env, folder);
        crate::integrated::check_trust_target(&target, expected)?;
        if let Some(trust) = self.profile.trust {
            (trust.record)(home, &target, &mut || Ok(()))?;
        }
        Ok(())
    }

    fn trust(
        &self,
        home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<(), String> {
        match self.profile.trust {
            Some(trust) => (trust.record)(home, &crate::trust::resolved(folder), &mut || Ok(())),
            None => Ok(()),
        }
    }

    fn tools_configured(&self) -> Option<&'static str> {
        self.profile.own_tools.map(|tools| tools.missing)
    }

    fn run_hook(&self) -> Option<crate::integrated::RunHook> {
        self.profile.own_tools.map(|tools| tools.run_hook)
    }
}

/// The model, the mode, the effort and the efforts the model takes, as
/// the window is told them.
type Told = (Option<String>, Option<String>, Option<String>, Vec<String>);

/// A request this side sent, by what its answer means.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sent {
    Initialize,
    Open(Opening),
    Prompt,
    /// A change of the model, the mode or the effort to a value, and who
    /// waits on it.
    Set(Setting, Why, String),
    Close,
}

/// Why a setting is changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// To what Chord holds, as the session opens.
    Opening,
    /// The user asked, and waits for the reply under the request's id.
    Asked,
    /// Reading only was turned on or off; the reply waits likewise.
    ReadsOnly(bool),
    /// The agent left the mode that holds reading only, and is put back.
    HeldBack,
    Policy,
}

/// A request of the agent's that waits for the user, under the agent's
/// own id for it.
#[derive(Debug)]
struct Asked {
    id: Value,
    asking: Asking,
}

#[derive(Debug)]
enum Asking {
    /// What the request offers, and whether it asks to switch the mode.
    Permission {
        options: asks::Options,
        switches: bool,
        edits: bool,
        pending: Option<Box<PendingPermission>>,
    },
    Question {
        form: asks::Form,
        questions: Vec<Question>,
    },
}

impl Asked {
    /// The answer for when nobody will answer: the request cancelled.
    fn cancelled(&self) -> String {
        acp_rpc::answer(
            &self.id,
            match self.asking {
                Asking::Permission { .. } => asks::cancelled(),
                Asking::Question { .. } => asks::dismissed(),
            },
        )
    }
}

/// How the conversation is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    New,
    Resume,
    Load,
    Fork,
}

impl Opening {
    fn method(self) -> &'static str {
        match self {
            Opening::New => "session/new",
            Opening::Resume => "session/resume",
            Opening::Load => "session/load",
            Opening::Fork => "session/fork",
        }
    }

    fn doing(self) -> &'static str {
        match self {
            Opening::New => "start a conversation",
            Opening::Resume | Opening::Load => "go on with the conversation",
            Opening::Fork => "fork the conversation",
        }
    }
}

/// What the agent said it can do, of what the driver uses.
#[derive(Debug, Default, Clone, Copy)]
struct Caps {
    load: bool,
    resume: bool,
    close: bool,
    fork: bool,
    image: bool,
}

/// The turn that runs: from the prompt that starts it to the answer of
/// the last prompt in it.
#[derive(Debug)]
struct Turn {
    /// A slash command can produce text from the harness itself.
    harness_command: bool,
    /// The messages it answers, as the window named them.
    messages: Vec<String>,
    /// Whether its start was told.
    started: bool,
    /// The prompts in it the agent has not answered yet.
    open: BTreeSet<i64>,
    /// The prompt that began the turn, before any steering.
    initial: i64,
    /// Messages steered into it, by their prompt, not yet named as taken.
    steered: Vec<(i64, String)>,
    /// Why the agent stopped, as the last answer said.
    stop: Option<String>,
    error: Option<String>,
    usage: Option<Usage>,
    since: Instant,
    /// The agent's last message in it, as far as it is kept.
    said: String,
    /// The prompt the turn went on in when the team's run held its stop,
    /// once it did.
    held: Option<i64>,
    /// Whether the turn is being stopped: `session/cancel` went, and the
    /// agent has not answered its prompts yet.
    cancelling: bool,
    /// Whether the user allowed the agent to switch its mode in it.
    switch_allowed: bool,
    /// Whether `error` is a failure the agent said only in words, which a
    /// later answer with usage shows the turn went on past.
    failed_in_words: bool,
    /// Whether the turn is the agent compacting the conversation, asked
    /// for by the profile's compact command.
    compacting: bool,
}

/// Text or thinking streaming in one block.
#[derive(Debug)]
struct Block {
    may_offer_command: bool,
    thinking: bool,
    id: String,
    /// The agent's id for the message the chunks belong to, where it gives
    /// one: a new one starts a new block.
    message: Option<String>,
    text: String,
}

/// A tool call that has not finished.
#[derive(Debug, Default)]
pub(crate) struct Call {
    progress: u8,
    probe_until: Option<std::time::Instant>,
    read_only_tool: bool,
    warned_subagent: bool,
    evidence: Option<Box<permissions::Evidence>>,
    kind: Option<String>,
    /// The agent's own name for the tool and its title for the call.
    name: Option<String>,
    title: Option<String>,
    /// The input the agent gives the tool, its `rawInput` or else `args`.
    raw_input: Option<Value>,
    locations: Option<Value>,
    content: Vec<Value>,
    raw_output: Option<Value>,
    /// Whether the window is told the call started. Where the profile
    /// renames calls of a server's tool, which may take the input, a call
    /// the agent names is told once its input comes, or as the call or
    /// the turn ends without one.
    started: bool,
}

impl Call {
    pub(crate) fn update(
        &mut self,
        registry: &crate::adapter::Registry,
        id: &str,
        update: &Value,
        names: Option<NamesCall>,
        events: &mut Vec<Event>,
    ) -> Option<bool> {
        if let Some(kind) = text(&update["kind"]) {
            self.kind = Some(kind);
        }
        if let Some(name) = text(&update["name"]) {
            self.name.get_or_insert(name);
        }
        if let Some(title) = text(&update["title"]) {
            self.title.get_or_insert(title);
        }
        let mut input_changed = false;
        if let Some(raw) = given_input(update) {
            self.raw_input = Some(raw.clone());
            input_changed = true;
        }
        if let Some(locations) = update["locations"].as_array().filter(|l| !l.is_empty()) {
            self.locations = Some(Value::Array(locations.clone()));
            input_changed = true;
        }
        let error = self.took(update);
        let waits = names.is_some() && self.name.is_some() && self.raw_input.is_none();
        let starts = !self.started && (!waits || error.is_some());
        if starts {
            events.push(started(registry, id, self, names));
        }
        let has_input = self.raw_input.is_some() || self.locations.is_some();
        if self.started && (input_changed || starts && has_input) {
            events.push(Event::ToolInput {
                call: id.to_string(),
                parent: None,
                delta: None,
                input: Some(tool_input(registry, self, update, names)),
                truncated: false,
            });
        }
        error
    }

    fn observe_progress(&mut self, update: &Value, now: std::time::Instant) {
        // A pending announcement may precede the first execution signal by an
        // arbitrary interval. Give that signal its own window for a follow-up.
        if self.probe_until.is_none() || self.progress == 0 && update["status"] == "in_progress" {
            self.probe_until = Some(now + std::time::Duration::from_millis(100));
        }
        // A step can announce all its calls in progress before asking for any.
        if update["status"] == "in_progress" {
            self.progress = self.progress.saturating_add(1);
        }
        if !update["rawOutput"].is_null()
            || update["content"].as_array().is_some_and(|c| !c.is_empty())
        {
            self.progress = 2;
        }
    }

    /// Takes what an update says of the call's output, and whether the call
    /// failed, where the update ends it.
    fn took(&mut self, update: &Value) -> Option<bool> {
        if let Some(content) = update["content"].as_array() {
            self.content = content.clone();
        }
        if let Some(raw) = update.get("rawOutput").filter(|raw| !raw.is_null()) {
            self.raw_output = Some(raw.clone());
        }
        match update["status"].as_str() {
            Some("completed") => Some(false),
            Some("failed") => Some(true),
            _ => None,
        }
    }
}

/// Evidence kept through a permission card so the reply can repeat the
/// decision and compare dependencies. Each held request is recorded once.
#[derive(Debug)]
struct PendingPermission {
    params: Value,
    may_write: bool,
    incomplete: bool,
    blockers: HashSet<String>,
    refused: std::cell::Cell<bool>,
    /// Why the card may not show all the input, which rules out approval.
    doubt: Option<&'static str>,
    evidence: permissions::Evidence,
    call: Option<String>,
    foreign: bool,
    command: Option<String>,
    limited_search: bool,
    fingerprints: Vec<[u8; 32]>,
}

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Initial,
    InputReady,
    Probe,
    Retry(std::time::Instant),
    Expired,
    Refresh,
    /// Its review ended.
    Reviewed,
    /// What it was reviewed by may have changed. It waits no longer than
    /// the review would have.
    Reassess(std::time::Instant),
}

impl Check {
    /// Whether the request waits for no other tool any more.
    fn last(self) -> bool {
        matches!(self, Check::Expired | Check::Reviewed | Check::Reassess(_))
    }
}

enum WaitFor {
    Input,
    Progress(Option<std::time::Instant>),
    Writers(HashSet<String>),
    /// A reviewer, asked about this evidence.
    Review(
        Box<crate::review_worker::Running>,
        Box<permissions::Evidence>,
    ),
}

struct WaitingInput {
    reason: WaitFor,
    id: Value,
    params: Value,
    deadline: std::time::Instant,
}

/// One session's side of ACP.
struct AcpDriver {
    policy: Option<crate::conversation_policy::Selection>,
    now: Box<dyn Fn() -> std::time::Instant + Send>,
    cancel_by: Option<std::time::Instant>,
    waiting: Vec<WaitingInput>,
    desk: std::cell::RefCell<crate::review_worker::Desk>,
    settled: std::cell::RefCell<Option<review::Settled>>,
    /// The calls whose rows say that a reviewer checks them.
    checking: std::collections::BTreeSet<String>,
    reassert_by: Option<std::time::Instant>,
    /// Validated cards in arrival order. Their requests count against ASKED_KEEP.
    paused: Vec<(String, Event)>,
    registry: crate::adapter::Registry,
    profile: &'static Profile,
    /// The folder the session runs in, by its resolved path, as the agent
    /// is given it: an agent that is given it through a link may take the
    /// folder for two and run its own hooks twice.
    project: PathBuf,
    /// Host registry used to identify the project owning a linked checkout.
    projects: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>,
    /// Environment of the prepared agent process, including launch overrides.
    environment: BTreeMap<String, String>,
    /// What the session is told beside the agent's own instructions: given
    /// through the profile's `_meta` as the conversation opens, or else
    /// with its first prompt, where it is taken from until sent.
    instructions: Option<String>,
    /// The core's home, where calls of Chord's own tools that run unasked
    /// are allowed by the driver: a session of an agent that reaches them
    /// through its configuration, given the tool server, under a token.
    approving: Option<PathBuf>,
    /// Whether the session was started without Chord's tools, which its
    /// agent reaches only through a configuration that does not name them.
    toolless: bool,
    /// The conversation to go on with, where the start resumes one.
    resume: Option<String>,
    /// The conversation a fresh one forks from, where the start forks one.
    fork: Option<String>,
    /// Whether the conversation has a turn behind it to compact: it is one
    /// gone on with, or a turn of it ended done in this run.
    spoken: bool,
    rpc: Rpc<Sent>,
    caps: Caps,
    version: Option<String>,
    /// The agent's id for the conversation, once it has one.
    session: Option<String>,
    /// The account's plan tier from `_meta`, emitted once the session is
    /// ready.
    plan: Option<String>,
    ready: bool,
    /// Only session/load has an authoritative, untimed pre-run replay.
    replay: Option<crate::manifest_records::CommandReplay>,
    replay_records: bool,
    /// The settings still to make before the session is ready.
    opening: VecDeque<Setting>,
    /// What the agent said when it did not take the mode it is to open
    /// on.
    mode_refused: Option<String>,
    /// The model, the mode and the effort as the agent last said them.
    config: Config,
    /// What Chord holds the session to: the start's, then each change the
    /// user or the agent made. Set again after the agent resets them.
    /// The mode is one of the profile's table; the agent's own changes of
    /// it are kept only where they allow no more, or the user allowed
    /// them.
    wanted_model: Option<String>,
    wanted_mode: Option<String>,
    wanted_effort: Option<String>,
    /// Whether the mode Chord holds is the one the user's settings give
    /// the agent's terminal, the start having named none, until the
    /// session is ready: one the agent does not offer or take is let go.
    mode_from_settings: bool,
    /// The efforts each model takes, as the agent said them while on it.
    efforts: HashMap<String, Vec<String>>,
    /// The settings as last told to the window.
    told: Option<Told>,
    /// The mode the agent raised itself to, once the conversation was told.
    raised: Option<String>,
    reads_only: bool,
    /// Whether the agent left the mode that holds reading only and could
    /// not be put back: nothing is sent to it until it is back.
    unheld: bool,
    /// The account where the agent reads its hooks.
    account: Option<PathBuf>,
    /// The core's home and the session's token, where a team's run it
    /// leads or is in may hold its stop or a push.
    run: Option<(PathBuf, String)>,
    /// Whether the conversation was told that a push may go unasked in
    /// the agent's mode while the run holds handing over, since it last
    /// was not so.
    unheld_told: bool,
    /// The agent's requests that wait for the user, by the key the window
    /// answers them under: the driver's own, never used again, since the
    /// agent may use an id again once its request is answered.
    asked: BTreeMap<String, Asked>,
    /// How many requests were put to the user.
    asks: u64,
    /// What the keys of this process's requests carry, since another
    /// process of the session numbers them from 1 again.
    mark: String,
    /// Requests answered `cancelled` as a turn was stopped, still to be
    /// told as withdrawn.
    withdrawn: Vec<String>,
    commands: Vec<CommandInfo>,
    title: Option<String>,
    context: (Option<u64>, Option<u64>),
    /// What the session has cost so far, in dollars, where the agent says.
    cost: Option<f64>,
    turn: Option<Turn>,
    results: results::Queue,
    /// The message for which an aborting agent stopped its turn.
    combine: Option<String>,
    /// For an agent that aborts a turn for a prompt: the message steered,
    /// given back to the core once the turn it stopped has ended.
    after_cancel: Option<String>,
    block: Option<Block>,
    blocks: u64,
    embedded: crate::mcp_apps::Embedded,
    /// The tool calls of the running turn that have not finished, and
    /// those that have.
    calls: HashMap<String, Call>,
    requested: HashSet<String>,
    writers: HashMap<Option<String>, Option<PathBuf>>,
    finished: HashSet<String>,
    /// The calls still open when their turn ended, whose end may come yet.
    left: HashMap<String, Call>,
    /// What subagents' calls of the running turn said of their input.
    child_calls: permissions::ChildCalls,
    /// The agent's requests turned down without asking in the running
    /// turn.
    refusals: u64,
    skipped_head: Vec<u8>,
    skipped_tail: Vec<u8>,
    /// Update kinds skipped, each logged once.
    skipped_kinds: BTreeSet<String>,
}

impl AcpDriver {
    fn new(profile: &'static Profile, launch: &Launch) -> Self {
        let own_tools = profile.own_tools.is_some();
        let given_tools = launch.tool_server.is_some();
        let startable = |mode: &&str| table(profile, mode).is_some_and(|mode| mode.startable);
        let named_mode = if launch.policy.is_some() {
            profile
                .modes
                .iter()
                .find(|mode| mode.asks_first)
                .map(|mode| mode.id.to_string())
        } else {
            launch.mode.filter(startable).map(str::to_string)
        };
        let runs_under = launch
            .config_dir
            .filter(|_| profile.account_home.is_some())
            .or(launch.home);
        let from_settings = profile
            .settings_mode
            .zip(runs_under)
            .and_then(|(read, home)| read(home))
            .filter(startable)
            .map(str::to_string);
        Self {
            policy: launch.policy,
            now: Box::new(std::time::Instant::now),
            cancel_by: None,
            checking: Default::default(),
            waiting: Vec::new(),
            desk: Default::default(),
            settled: Default::default(),
            reassert_by: None,
            paused: Vec::new(),
            registry: launch.registry.clone(),
            profile,
            projects: Default::default(),
            environment: Default::default(),
            project: dunce::canonicalize(launch.project)
                .unwrap_or_else(|_| launch.project.to_path_buf()),
            instructions: if own_tools {
                launch.instructions_with_gate()
            } else {
                launch.instructions.map(str::to_owned)
            }
            .filter(|text| !text.trim().is_empty()),
            approving: launch
                .home
                .filter(|_| own_tools && given_tools)
                .filter(|_| launch.token.is_some_and(|token| !token.trim().is_empty()))
                .map(Path::to_path_buf),
            toolless: own_tools && !given_tools,
            resume: launch
                .resume
                .then(|| launch.session.map(str::to_string))
                .flatten(),
            fork: launch.fork.map(str::to_string),
            spoken: (launch.resume && launch.session.is_some()) || launch.fork.is_some(),
            rpc: Rpc::default(),
            caps: Caps::default(),
            version: None,
            session: None,
            plan: None,
            ready: false,
            replay: None,
            replay_records: false,
            opening: VecDeque::new(),
            mode_refused: None,
            config: Config::default(),
            wanted_model: launch.model.map(str::to_string),
            wanted_mode: named_mode.clone().or_else(|| from_settings.clone()),
            mode_from_settings: named_mode.is_none() && from_settings.is_some(),
            wanted_effort: launch.effort.map(str::to_string),
            efforts: HashMap::new(),
            told: None,
            raised: None,
            reads_only: launch.reads_only,
            unheld: false,
            account: runs_under.map(Path::to_path_buf),
            run: launch
                .home
                .zip(launch.token)
                .map(|(home, token)| (home.to_path_buf(), token.to_string())),
            unheld_told: false,
            asked: BTreeMap::new(),
            asks: 0,
            mark: crate::kept_asks::process_mark(),
            withdrawn: vec![],
            commands: vec![],
            title: None,
            context: (None, None),
            cost: None,
            turn: None,
            results: results::Queue::new(launch.home),
            combine: None,
            after_cancel: None,
            block: None,
            blocks: 0,
            embedded: Default::default(),
            calls: HashMap::new(),
            requested: HashSet::new(),
            writers: HashMap::new(),
            finished: HashSet::new(),
            left: HashMap::new(),
            child_calls: Default::default(),
            refusals: 0,
            skipped_head: vec![],
            skipped_tail: vec![],
            skipped_kinds: BTreeSet::new(),
        }
    }

    fn log(&self, what: &str) {
        eprintln!("{} over ACP: {what}", self.profile.label);
    }

    // The handshake and the conversation it opens.

    fn initialized(&mut self, result: Value, out: &mut Reading) {
        let version = result["protocolVersion"].as_u64();
        if version != Some(PROTOCOL_VERSION) {
            out.fatal = Some((
                ErrorKind::Protocol,
                format!(
                    "{} speaks version {} of the Agent Client Protocol, and Chord speaks {PROTOCOL_VERSION}",
                    self.profile.label,
                    version.map_or_else(|| "unknown".to_string(), |v| v.to_string()),
                ),
            ));
            return;
        }
        let agent = &result["agentCapabilities"];
        let session = &agent["sessionCapabilities"];
        let offered = |value: &Value| value.is_object() || value == &Value::Bool(true);
        let uses = self.profile.uses;
        self.caps = Caps {
            load: uses.load && agent["loadSession"] == true,
            resume: uses.resume && offered(&session["resume"]),
            close: uses.close && offered(&session["close"]),
            fork: uses.fork && offered(&session["fork"]),
            image: agent["promptCapabilities"]["image"] == true,
        };
        self.version = text(&result["agentInfo"]["version"]);
        let oldest = self
            .registry
            .adapter_for(self.profile.name)
            .and_then(|harness| harness.describe().setup.oldest);
        if let (Some((major, minor, patch)), Some(version)) = (oldest, &self.version) {
            if crate::version::older_than(version, (major, minor, patch)) {
                out.fatal = Some((
                    ErrorKind::Protocol,
                    format!(
                        "{} {version} is older than {major}.{minor}.{patch}, which Chord's \
                         conversations need. Update {}.",
                        self.profile.label, self.profile.label
                    ),
                ));
                return;
            }
        }
        let opening = match &self.resume {
            None if self.fork.is_some() && self.caps.fork => Opening::Fork,
            None if self.fork.is_some() => {
                out.fatal = Some((
                    ErrorKind::Agent,
                    format!(
                        "{} cannot fork a conversation through Chord",
                        self.profile.label
                    ),
                ));
                return;
            }
            None => Opening::New,
            Some(_) if self.caps.load && self.replay_records => Opening::Load,
            Some(_) if self.caps.resume => Opening::Resume,
            Some(_) if self.caps.load => Opening::Load,
            Some(_) => {
                out.fatal = Some((
                    ErrorKind::Agent,
                    format!(
                        "{} cannot go on with a conversation through Chord",
                        self.profile.label
                    ),
                ));
                return;
            }
        };
        let mut params = json!({
            "cwd": self.project.to_string_lossy(),
            "mcpServers": [],
        });
        if let Some(session) = self.resume.as_ref().or(self.fork.as_ref()) {
            params["sessionId"] = json!(session);
        }
        if let Some(path) = self.profile.meta.system_prompt_append {
            if let Some(text) = self.instructions.take() {
                params["_meta"] = nested(path, Value::String(text));
            }
        }
        if matches!(opening, Opening::Load) && self.replay_records {
            self.replay = Some(crate::manifest_records::CommandReplay::new());
        }
        let (line, _) = self
            .rpc
            .request(opening.method(), params, Sent::Open(opening));
        out.writes.push(line);
    }

    fn opened(&mut self, result: Value, out: &mut Reading) {
        let session = text(&result["sessionId"]).or_else(|| self.resume.clone());
        let Some(session) = session else {
            out.fatal = Some((
                ErrorKind::Protocol,
                format!("{} opened a conversation with no id", self.profile.label),
            ));
            return;
        };
        if let Some(replay) = self.replay.take() {
            if Some(&session) == self.resume.as_ref() {
                out.command_history = Some(std::sync::Arc::new(replay.finish()));
            }
        }
        self.session = Some(session);
        self.plan = self
            .profile
            .meta
            .tier
            .and_then(|path| nested_get(&result["_meta"], path))
            .and_then(|tier| {
                text(tier)
                    .or_else(|| text(&tier["name"]))
                    .or_else(|| text(&tier["id"]))
            });
        self.config.options(&result["configOptions"]);
        self.config.modes(&result["modes"]);
        self.remember_efforts();
        // The model first, since the efforts offered depend on it.
        self.opening = VecDeque::from([Setting::Model, Setting::Effort, Setting::Mode]);
        self.open_on(out);
    }

    /// Makes the next setting the session opens with that differs from
    /// what the agent is on, or, once none is left, says it is ready.
    fn open_on(&mut self, out: &mut Reading) {
        while let Some(setting) = self.opening.pop_front() {
            if let Some(value) = self.target(setting) {
                if let Some((line, _)) = self.set(setting, &value, Why::Opening) {
                    out.writes.push(line);
                    return;
                }
            }
        }
        if !self.opened_mode(out) {
            return;
        }
        // With no mode chosen, the one the agent opened on is held, but
        // for the mode that holds reading only.
        if self.wanted_mode.is_none() && self.held_by_mode().is_none() {
            self.wanted_mode = self
                .config
                .current(Setting::Mode)
                .filter(|mode| table(self.profile, mode).is_some());
        }
        self.ready = true;
        if let Some(session) = self.session.as_deref() {
            self.results.open(self.profile.name, session, out);
        }
        let ready = self.ready_event();
        out.events.push(ready);
        if let Some(policy) = self.policy_state() {
            out.events.push(Event::ConversationPolicy { policy });
            self.release_paused(out);
        }
        if let Some(plan) = self.plan.take() {
            out.events.push(Event::Limits {
                agent: self.profile.name.to_string(),
                plan: Some(plan),
                windows: vec![],
                read_at: None,
                taken_at: 0,
            });
        }
        self.told = Some(self.settings());
        if let Some(tools) = self.profile.own_tools.filter(|_| self.toolless) {
            out.events.push(Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: tools.without.to_string(),
            });
        }
    }

    /// The value a setting is to be put on as the session opens, where it
    /// differs from what the agent is on and the agent offers it.
    fn target(&self, setting: Setting) -> Option<String> {
        let wanted = match setting {
            Setting::Model => self.wanted_model.clone(),
            Setting::Effort => self.wanted_effort.clone(),
            Setting::Mode if self.policy.is_some() && self.profile.modeless => None,
            Setting::Mode => self.mode_for_agent(),
        }?;
        let select = self.config.select(setting)?;
        (select.offers(&wanted) && select.current.as_deref() != Some(&wanted)).then_some(wanted)
    }

    /// Whether the session may go on in the mode the agent opened on. One
    /// other than the mode it is to be on goes on with a notice where it
    /// allows less; one that allows more, or that the profile's table does
    /// not hold, ends the start, naming both. Where the mode it is to be on
    /// came from the user's settings, the session goes on in the agent's
    /// own unasked, as the agent's terminal would where it cannot be put
    /// in that mode.
    fn opened_mode(&mut self, out: &mut Reading) -> bool {
        let refused = self.mode_refused.take();
        let Some(wanted) = self.mode_for_agent() else {
            return true;
        };
        let current = self.current_mode();
        let from_settings = std::mem::take(&mut self.mode_from_settings);
        if self.policy.is_some() && (refused.is_some() || current.as_deref() != Some(&wanted)) {
            out.fatal = Some((
                ErrorKind::Agent,
                format!(
                    "{} could not confirm the required native mode {wanted:?}. {}",
                    self.profile.label,
                    refused.unwrap_or_default()
                ),
            ));
            return false;
        }
        if current.as_deref() == Some(wanted.as_str()) {
            return true;
        }
        if from_settings && self.held_by_mode().is_none() {
            self.wanted_mode = None;
            return true;
        }
        let label = self.profile.label;
        let named = |id: &str| {
            table(self.profile, id).map_or_else(|| format!("{id:?}"), |mode| mode.label.to_string())
        };
        let why = match &refused {
            Some(error) => format!("it did not take the change: {}", cut_words(error)),
            None => "it does not offer that mode".to_string(),
        };
        let holds = table(self.profile, &wanted).map(|mode| mode.standing);
        let standing = current
            .as_deref()
            .and_then(|current| table(self.profile, current))
            .map(|mode| mode.standing);
        match (current, standing, holds) {
            (Some(current), Some(standing), Some(holds)) if standing <= holds => {
                out.events.push(Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: format!(
                        "{label} is in {} mode, not in {} mode, which Chord holds this session to, since {why}. It allows less, so the session goes on in it.",
                        named(&current),
                        named(&wanted)
                    ),
                });
                true
            }
            (current, ..) => {
                let current = current.map_or_else(
                    || "a mode it does not say".to_string(),
                    |current| format!("{} mode", named(&current)),
                );
                out.fatal = Some((
                    ErrorKind::Agent,
                    format!(
                        "{label} could not be put in {} mode, which Chord holds this session to, since {why}. It is in {current}, which may allow more, so the session does not go on.",
                        named(&wanted)
                    ),
                ));
                false
            }
        }
    }

    /// The mode the agent is on: the one it says, else, for a profile whose
    /// agent offers none, the table's asks-first mode.
    fn current_mode(&self) -> Option<String> {
        self.config.current(Setting::Mode).or_else(|| {
            self.profile
                .modes
                .iter()
                .find(|mode| mode.asks_first)
                .filter(|_| self.profile.modeless && self.config.mode.is_none())
                .map(|mode| mode.id.to_string())
        })
    }

    /// The mode the agent is to be on: the one that holds reading only
    /// while the session reads only and the profile holds it by a mode,
    /// else the one Chord holds.
    fn mode_for_agent(&self) -> Option<String> {
        match (self.plan(), self.profile.reads_only) {
            (true, ReadsOnly::Mode(mode)) => Some(mode.to_string()),
            _ => self.wanted_mode.clone(),
        }
    }

    fn policy_state(&self) -> Option<crate::conversation_policy::State> {
        self.policy
            .map(|selection| selection.resolve(None, self.reads_only))
    }

    fn plan(&self) -> bool {
        self.reads_only
            || self
                .policy_state()
                .is_some_and(|s| s.effective == crate::conversation_policy::Policy::Plan)
    }

    fn change_policy(
        &mut self,
        selected: Option<crate::conversation_policy::Policy>,
        on: bool,
    ) -> Result<Sending, String> {
        let mut selection = self.policy.ok_or("this session uses native modes")?;
        if self.awaiting_hold() {
            return Err("waiting for native mode confirmation".into());
        }
        if selected.is_some() {
            selection.selected = selected;
        }
        let state = selection.resolve(None, on);
        let target = match (state.effective, self.profile.reads_only) {
            (crate::conversation_policy::Policy::Plan, ReadsOnly::Mode(mode)) => mode.to_string(),
            _ => self.wanted_mode.clone().ok_or("missing asks-first mode")?,
        };
        let request = if self.current_mode().as_deref() == Some(&target) {
            None
        } else {
            if self.profile.modeless
                || !self.config.mode.as_ref().is_some_and(|s| s.offers(&target))
            {
                return Err(format!("cannot hold native mode {target:?}"));
            }
            Some(
                self.set(Setting::Mode, &target, Why::Policy)
                    .ok_or("cannot set native mode")?,
            )
        };
        self.policy = Some(selection);
        self.reads_only = on;
        self.reassess();
        if state.effective != crate::conversation_policy::Policy::Auto || self.turn.is_some() {
            self.desk
                .get_mut()
                .auto_turn(state.effective == crate::conversation_policy::Policy::Auto);
        }
        self.prepare_review();
        Ok(match request {
            Some((line, id)) => Sending::Request {
                line,
                key: id.to_string(),
            },
            None => Sending::Local {
                reply: json!({"policy":state}),
                events: vec![
                    Event::ReadsOnly { on },
                    Event::ConversationPolicy { policy: state },
                ],
            },
        })
    }

    /// Whether the session reads only by the agent's own mode for it.
    fn held_by_mode(&self) -> Option<&'static str> {
        match (self.reads_only, self.profile.reads_only) {
            (true, ReadsOnly::Mode(mode)) => Some(mode),
            _ => None,
        }
    }

    /// The line that changes a setting, remembered with why. None where
    /// the agent gives no way to change it.
    fn set(&mut self, setting: Setting, value: &str, why: Why) -> Option<(String, i64)> {
        let session = self.session.clone()?;
        let select = self.config.select(setting)?;
        let (method, params) = if setting == Setting::Mode && self.config.modes_of_old {
            (
                "session/set_mode",
                json!({ "sessionId": session, "modeId": value }),
            )
        } else {
            (
                "session/set_config_option",
                json!({ "sessionId": session, "configId": select.id, "value": value }),
            )
        };
        Some(
            self.rpc
                .request(method, params, Sent::Set(setting, why, value.to_string())),
        )
    }

    /// The answer to a change of a setting.
    fn set_answered(
        &mut self,
        id: i64,
        (setting, why, value): (Setting, Why, String),
        outcome: Result<Value, RpcError>,
        out: &mut Reading,
    ) {
        let label = self.profile.label;
        let error = match &outcome {
            // An answer that does not list the options again, as
            // `session/set_mode`'s does not, says the change was made.
            Ok(result) if result["configOptions"].is_array() => {
                self.config.options(&result["configOptions"]);
                None
            }
            Ok(_)
                if self.policy.is_some()
                    && setting == Setting::Mode
                    && !self.config.modes_of_old =>
            {
                Some("the agent did not return its configuration".into())
            }
            Ok(_) => {
                self.config.reported(setting, &value);
                None
            }
            Err(error) => Some(error.said()),
        };
        self.remember_efforts();
        if self.policy.is_some() && setting == Setting::Mode {
            self.reassert_by = None;
            if error.is_some() || self.current_mode().as_deref() != Some(&value) {
                let reason = format!(
                    "{label} could not confirm the required native mode {value:?}. {}",
                    error.unwrap_or_default()
                );
                if why == Why::Policy {
                    out.replies.push((id.to_string(), Err(reason.clone())));
                }
                out.fatal = Some((ErrorKind::Agent, reason));
                return;
            }
        }
        match why {
            Why::Policy => {
                let policy = self.policy_state().expect("policy switch");
                out.events.push(Event::ReadsOnly {
                    on: self.reads_only,
                });
                out.events.push(Event::ConversationPolicy { policy });
                out.replies
                    .push((id.to_string(), Ok(json!({"policy":policy}))));
                self.reported(out);
            }
            Why::Opening if setting == Setting::Mode => {
                self.mode_refused = error;
                self.open_on(out);
            }
            Why::Opening => {
                if let Some(error) = error {
                    out.events.push(Event::Notice {
                        reviewer_outage: None,
                        level: NoticeLevel::Warning,
                        message: format!(
                            "{label} did not take the {} Chord holds this session to: {}",
                            setting.named(),
                            cut_words(&error)
                        ),
                    });
                }
                self.open_on(out);
            }
            Why::Asked => {
                if setting == Setting::Mode && error.is_none() {
                    self.wanted_mode = Some(value);
                }
                let reply = match error {
                    None => Ok(json!({ setting.named(): self.config.current(setting) })),
                    Some(error) => Err(error),
                };
                out.replies.push((id.to_string(), reply));
                self.reported(out);
            }
            Why::ReadsOnly(on) => {
                let reply = match error {
                    None => {
                        out.events.push(Event::ReadsOnly { on });
                        Ok(json!({ "readsOnly": on }))
                    }
                    Some(error) => {
                        self.reads_only = !on;
                        Err(error)
                    }
                };
                out.replies.push((id.to_string(), reply));
                self.reported(out);
            }
            Why::HeldBack => {
                if let Some(error) = error {
                    self.unheld = true;
                    out.events.push(Event::Notice {
                        reviewer_outage: None,
                        level: NoticeLevel::Warning,
                        message: format!(
                            "{label} could not be put back in the mode that keeps this session reading only: {}. Chord stopped the turn, and sends {label} nothing until reading only is turned off or it is back in that mode.",
                            cut_words(&error)
                        ),
                    });
                    out.writes.extend(self.interrupt());
                    for request in std::mem::take(&mut self.withdrawn) {
                        out.events.push(Event::Withdrawn { request });
                    }
                }
                self.reported(out);
            }
        }
        if self.policy.is_some() && setting == Setting::Mode && out.fatal.is_none() {
            self.finish_if_confirmed(out);
            self.release_paused(out);
        }
    }

    fn release_paused(&mut self, out: &mut Reading) {
        if !self.awaiting_hold() {
            for (key, card) in std::mem::take(&mut self.paused) {
                if let Some(reason) = self.approval_held(&key) {
                    if let Ok(line) = self.answer(&key, Choice::Deny, None) {
                        self.turn_down(line, reason, out);
                    }
                } else {
                    out.events.push(card);
                }
            }
        }
    }

    /// Keeps the efforts of the model the agent is on, as it offers them
    /// now.
    fn remember_efforts(&mut self) {
        let (Some(model), Some(effort)) = (&self.config.model, &self.config.effort) else {
            return;
        };
        if let Some(current) = model.current.as_ref().filter(|m| model.offers(m)) {
            self.efforts.insert(current.clone(), effort.values());
        }
    }

    /// The mode as the window is told it: the one Chord holds while the
    /// session reads only by a mode of the agent's, which the agent is in
    /// or is put back in; else the agent's own, where it is one of the
    /// table's; unknown otherwise.
    fn told_mode(&self) -> Option<String> {
        if self.policy.is_some() {
            return None;
        }
        let current = self.current_mode()?;
        if self.held_by_mode().is_some() {
            return self.wanted_mode.clone();
        }
        table(self.profile, &current).map(|mode| mode.id.to_string())
    }

    fn settings(&self) -> Told {
        (
            self.config.current(Setting::Model),
            self.told_mode(),
            self.config.current(Setting::Effort),
            self.config
                .effort
                .as_ref()
                .map(config::Select::values)
                .unwrap_or_default(),
        )
    }

    fn ready_event(&self) -> Event {
        let (model, mode, effort, efforts) = self.settings();
        let models = self
            .config
            .model
            .iter()
            .flat_map(|select| &select.values)
            .map(|known| ModelInfo {
                value: known.value.clone(),
                name: known.name.clone(),
                description: known.description.clone(),
                efforts: self.efforts.get(&known.value).cloned().unwrap_or_default(),
                effort_descriptions: Default::default(),
                resolved: None,
                is_default: false,
            })
            .collect();
        let modes = self
            .config
            .mode
            .iter()
            .filter(|_| self.policy.is_none())
            .flat_map(|select| &select.values)
            .filter_map(|known| table(self.profile, &known.value).filter(|mode| mode.startable))
            .map(ModeInfo::from)
            .collect();
        Event::Ready {
            session_id: self.session.clone().unwrap_or_default(),
            model,
            mode,
            effort,
            version: self.version.clone(),
            models,
            modes,
            efforts,
            commands: self.commands.clone(),
            default_model: None,
        }
    }

    /// The agent said its settings again, of its own or for a change. What
    /// it is on now is what Chord holds; a mode left while the session
    /// reads only by a mode is set back. The window is told what changed.
    fn reported(&mut self, out: &mut Reading) {
        self.remember_efforts();
        if !self.ready {
            return;
        }
        let current = self.config.current(Setting::Mode);
        if let Some(target) = self.mode_for_agent().filter(|_| self.policy.is_some()) {
            if !self.rpc_waits_on_mode() && self.current_mode().as_deref() != Some(&target) {
                let correction = if self.profile.modeless {
                    None
                } else {
                    self.set(Setting::Mode, &target, Why::HeldBack)
                };
                let Some((line, _)) = correction else {
                    out.fatal = Some((
                        ErrorKind::Agent,
                        format!("cannot restore required native mode {target:?}"),
                    ));
                    return;
                };
                let timeout = std::time::Duration::from_secs(30);
                self.reassert_by = Some((self.now)() + timeout);
                out.again = Some(timeout);
                out.writes.push(line);
                out.events.push(Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: format!(
                        "Restoring required native mode {target:?}. Approvals are paused."
                    ),
                });
            }
        } else {
            match self.held_by_mode() {
                Some(held) if current.as_deref() == Some(held) => self.unheld = false,
                Some(held) if current.is_some() => {
                    // Not again once it could not be: reading only turned on
                    // again tries again.
                    let setting_back = self.rpc_waits_on_mode() || self.unheld;
                    if !setting_back {
                        if let Some((line, _)) = self.set(Setting::Mode, held, Why::HeldBack) {
                            out.writes.push(line);
                            out.events.push(Event::Notice {
                            reviewer_outage: None,
                            level: NoticeLevel::Warning,
                            message: format!(
                                "{} left the mode that keeps this session reading only, so Chord puts it back.",
                                self.profile.label
                            ),
                        });
                        }
                    }
                }
                Some(_) => {}
                None => self.adopt_mode(current, out),
            }
        }
        if let Some(model) = self.config.current(Setting::Model) {
            self.wanted_model = Some(model);
        }
        if let Some(effort) = self.config.current(Setting::Effort) {
            self.wanted_effort = Some(effort);
        }
        if self.turn.as_ref().is_some_and(|turn| turn.started) {
            self.tell_unheld(out);
        }
        let now = self.settings();
        if self.told.as_ref() != Some(&now) {
            let (model, mode, effort, efforts) = now.clone();
            self.told = Some(now);
            out.events.push(Event::Configured {
                model,
                mode,
                effort,
                efforts,
            });
        }
    }

    /// A mode of the table the agent is on, of its own: kept as the one
    /// Chord holds where it allows no more than that one, or where the user
    /// allowed a switch in this turn. Otherwise the conversation is told,
    /// once, and Chord keeps its own mode for when the session goes on.
    fn adopt_mode(&mut self, current: Option<String>, out: &mut Reading) {
        let Some(mode) = current
            .as_deref()
            .and_then(|current| table(self.profile, current))
        else {
            return;
        };
        let asked = self.rpc.waiting_for(
            |sent| matches!(sent, Sent::Set(Setting::Mode, Why::Asked, value) if value == mode.id.as_ref()),
        );
        let allowed = asked || self.turn.as_ref().is_some_and(|turn| turn.switch_allowed);
        let raised = self
            .wanted_mode
            .as_deref()
            .and_then(|wanted| table(self.profile, wanted))
            .filter(|held| !allowed && mode.standing > held.standing);
        let Some(held) = raised else {
            self.wanted_mode = Some(mode.id.to_string());
            self.raised = None;
            return;
        };
        if self.raised.as_deref() != Some(mode.id.as_ref()) {
            self.raised = Some(mode.id.to_string());
            out.events.push(Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: format!(
                    "{} switched itself to {} mode, which allows more than {} mode, which Chord holds this session to. Chord keeps {} mode for when the session goes on.",
                    self.profile.label, mode.label, held.label, held.label,
                ),
            });
        }
    }

    /// A change the user asked for, sent where the agent offers the value
    /// and is not on it already.
    fn change(&mut self, setting: Setting, value: &str) -> Result<Sending, String> {
        let label = self.profile.label;
        let named = setting.named();
        if !self.ready {
            return Err(format!("{label} is not ready yet"));
        }
        let select = self
            .config
            .select(setting)
            .ok_or_else(|| format!("{label} offers no {named} to change"))?;
        if !select.offers(value) {
            return Err(format!("{label} does not offer the {named} {value:?}"));
        }
        if select.current.as_deref() == Some(value) {
            return Ok(Sending::Local {
                reply: json!({ named: value }),
                events: vec![],
            });
        }
        let (line, id) = self
            .set(setting, value, Why::Asked)
            .ok_or_else(|| format!("{label} has no conversation yet"))?;
        Ok(Sending::Request {
            line,
            key: id.to_string(),
        })
    }

    /// A mode the user chose, one of the table's that Chord switches to.
    /// While the session reads only by a mode of the agent's, it is held
    /// and set once reading only is off.
    fn change_mode(&mut self, value: &str) -> Result<Sending, String> {
        let label = self.profile.label;
        if !self.ready {
            return Err(format!("{label} is not ready yet"));
        }
        if !table(self.profile, value).is_some_and(|mode| mode.startable) {
            return Err(format!("{value:?} is not a mode Chord runs {label} in"));
        }
        if !self
            .config
            .mode
            .as_ref()
            .is_some_and(|mode| mode.offers(value))
        {
            return Err(format!("{label} does not offer the mode {value:?}"));
        }
        if self.held_by_mode().is_some() {
            self.wanted_mode = Some(value.to_string());
            let mut out = Reading::default();
            self.reported(&mut out);
            return Ok(Sending::Local {
                reply: json!({ "mode": value }),
                events: out.events,
            });
        }
        self.change(Setting::Mode, value)
    }

    /// Reading only on or off. Edits the agent asks to make are refused
    /// while it is on; where the profile holds it by a mode, the agent is
    /// switched to that mode and back to the one Chord holds.
    fn change_reads_only(&mut self, on: bool) -> Sending {
        let label = self.profile.label;
        let was = self.reads_only;
        self.reads_only = on;
        if !on {
            self.unheld = false;
        }
        let local = |events: Vec<Event>| Sending::Local {
            reply: json!({ "readsOnly": on }),
            events,
        };
        let ReadsOnly::Mode(mode) = self.profile.reads_only else {
            return local(vec![Event::ReadsOnly { on }]);
        };
        // Before the session is ready, the opening sets the mode. Turned
        // on again, it puts back an agent that could not be put back.
        if !self.ready || (was == on && !(on && self.unheld)) {
            return local(vec![Event::ReadsOnly { on }]);
        }
        let target = if on {
            Some(mode.to_string())
        } else {
            self.wanted_mode.clone().or_else(|| {
                self.profile
                    .modes
                    .iter()
                    .find(|mode| mode.asks_first)
                    .map(|mode| mode.id.to_string())
            })
        };
        let offered = target.filter(|target| {
            self.config
                .mode
                .as_ref()
                .is_some_and(|select| select.offers(target))
        });
        let Some(target) = offered else {
            let mut events = vec![Event::ReadsOnly { on }];
            if on {
                events.push(Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: format!(
                        "{label} offers no {mode:?} mode, so reading only holds only by refusing the edits it asks to make."
                    ),
                });
            }
            return local(events);
        };
        if self.config.current(Setting::Mode).as_deref() == Some(target.as_str()) {
            let mut out = Reading::default();
            self.reported(&mut out);
            out.events.insert(0, Event::ReadsOnly { on });
            return local(out.events);
        }
        match self.set(Setting::Mode, &target, Why::ReadsOnly(on)) {
            Some((line, id)) => Sending::Request {
                line,
                key: id.to_string(),
            },
            None => local(vec![Event::ReadsOnly { on }]),
        }
    }

    /// Whether a change of the mode is on its way to the agent.
    fn rpc_waits_on_mode(&self) -> bool {
        self.rpc
            .waiting_for(|sent| matches!(sent, Sent::Set(Setting::Mode, ..)))
    }

    /// The session cannot begin: the request that opens it failed.
    fn refused(&self, doing: &str, error: &RpcError, out: &mut Reading) {
        let label = self.profile.label;
        let (kind, message) = match error.code {
            AUTH_REQUIRED => (
                ErrorKind::NotLoggedIn,
                format!(
                    "{label} is not signed in. Sign in to it in a terminal. ({})",
                    error.said()
                ),
            ),
            NOT_FOUND if self.resume.is_some() || self.fork.is_some() => (
                ErrorKind::Agent,
                format!("{label} does not have this conversation: {}", error.said()),
            ),
            _ => (
                ErrorKind::Agent,
                format!("{label} could not {doing}: {}", error.said()),
            ),
        };
        out.fatal = Some((kind, message));
    }

    // Turns.

    /// Tells the turn's start, once.
    fn begin(&mut self, out: &mut Reading) {
        if let Some(turn) = self.turn.as_mut().filter(|turn| !turn.started) {
            turn.started = true;
            out.events.push(Event::TurnStarted {
                messages: turn.messages.clone(),
            });
            if turn.compacting {
                out.events.push(Event::Compacting);
            }
            self.tell_unheld(out);
        }
    }

    /// The answer to a prompt of the running turn. A steered message is
    /// named as taken once the agent answers its prompt or one sent before
    /// it: an agent that steers ends the prompt it was on when it reads the
    /// next. One whose prompt is answered with an error before that was not
    /// taken, and is given back.
    fn prompt_answered(&mut self, id: i64, outcome: Result<Value, RpcError>, out: &mut Reading) {
        let Some(turn) = self.turn.as_mut() else {
            return;
        };
        if !turn.open.remove(&id) {
            return;
        }
        let steered = turn.steered.iter().position(|(sent, _)| *sent == id);
        if outcome.is_err() {
            self.results.refused(id, steered.is_some(), out);
        } else {
            self.results.confirm(id, out);
        }
        match outcome {
            Err(error) if steered.is_some() => {
                let (_, message) = turn.steered.remove(steered.expect("steered"));
                out.unsteered.push((message, Some(error.said())));
            }
            Err(error) if !turn.started => {
                // The agent turned the message down before the turn began.
                let turn = self.turn.take().expect("the turn");
                self.close_requests(out);
                self.forget_turn_calls();
                if error.code == AUTH_REQUIRED {
                    out.events.push(Event::Error {
                        kind: ErrorKind::NotLoggedIn,
                        message: format!(
                            "{} is not signed in. Sign in to it in a terminal.",
                            self.profile.label
                        ),
                    });
                }
                for message in turn.messages {
                    out.events.push(Event::message(
                        &message,
                        MessageState::Dropped,
                        Some(error.said()),
                    ));
                }
                if turn.compacting {
                    out.events.push(Event::CompactFailed {
                        error: Some(error.said()),
                    });
                }
                return;
            }
            // The turn went on for the team's run, and ended before that
            // as done.
            Err(_) if turn.held == Some(id) => {}
            Err(error) => {
                turn.error = Some(error.said());
                turn.failed_in_words = false;
            }
            Ok(result) => {
                // An agent that says a turn failed only in words ends it
                // as usual, but without usage.
                let failed = self.profile.failed_text.filter(|failed| {
                    result["stopReason"] == "end_turn"
                        && !result["usage"].is_object()
                        && turn.said.trim_start().starts_with(failed)
                });
                if failed.is_some() {
                    turn.error = Some(turn.said.trim().to_string());
                    turn.failed_in_words = true;
                } else if turn.failed_in_words && result["usage"].is_object() {
                    // A later answer with usage: the turn went on.
                    turn.error = None;
                    turn.failed_in_words = false;
                }
                let (taken, waiting) = std::mem::take(&mut turn.steered)
                    .into_iter()
                    .partition(|(sent, _)| *sent >= id);
                turn.steered = waiting;
                for (sent, message) in taken {
                    self.results.confirm(sent, out);
                    out.events
                        .push(Event::message(&message, MessageState::Taken, None));
                }
                if let Some(stop) = text(&result["stopReason"]) {
                    turn.stop = Some(stop);
                }
                if let Some(usage) = usage(&result["usage"]) {
                    let sum = turn.usage.get_or_insert_with(Usage::default);
                    sum.input_tokens += usage.input_tokens;
                    sum.cached_tokens += usage.cached_tokens;
                    sum.output_tokens += usage.output_tokens;
                    sum.reasoning_tokens += usage.reasoning_tokens;
                }
            }
        }
        self.finish_if_confirmed(out);
    }

    /// The end of a turn may send a further prompt for a team gate.
    fn finish_if_confirmed(&mut self, out: &mut Reading) {
        if !self.awaiting_hold() && self.turn.as_ref().is_some_and(|turn| turn.open.is_empty()) {
            self.end_turn(out);
        }
    }

    /// Keeps a turn that ended done going, once, while the team's run holds
    /// the session's stop and something its gates are for was done since the
    /// lead was last let stop: the agent is told what holds it in a prompt
    /// of the same turn. Whether it did. The next turn counts from where one
    /// that ended done is let stop; any other turn, a compaction, and one
    /// whose second prompt failed leave that as it was.
    fn hold(&mut self, out: &mut Reading) -> bool {
        let registry = self.registry.current();
        let Some(turn) = self.turn.as_ref() else {
            return false;
        };
        let done = turn.error.is_none() && matches!(turn.stop.as_deref(), Some("end_turn") | None);
        if !done || turn.compacting {
            return false;
        }
        let Some((home, token)) = self.run.as_ref() else {
            return false;
        };
        let stopping = if turn.held.is_none() {
            crate::run::stopping(&registry, home, token)
        } else if turn.stop.is_some() {
            crate::run::Stopping {
                hold: None,
                stood: crate::run::stood(home, token),
            }
        } else {
            return false;
        };
        let Some(held) = stopping.hold.map(|hold| hold.told) else {
            if let Some(stood) = stopping.stood {
                crate::run::let_stop(home, token, &stood);
            }
            return false;
        };
        let Some(session) = self.session.clone() else {
            return false;
        };
        let (line, id) = self.rpc.request(
            "session/prompt",
            json!({ "sessionId": session, "prompt": [{ "type": "text", "text": held }] }),
            Sent::Prompt,
        );
        let turn = self.turn.as_mut().expect("the turn");
        turn.open.insert(id);
        turn.held = Some(id);
        turn.stop = None;
        out.writes.push(line);
        true
    }

    /// Says once, at a turn's start, that the team's run holds handing the
    /// work over while the agent is in a mode in which it runs commands
    /// without asking, so a push may go past the hold.
    fn tell_unheld(&mut self, out: &mut Reading) {
        let registry = self.registry.current();
        let unasked = if self.policy.is_some() {
            self.current_mode()
        } else {
            self.config.current(Setting::Mode)
        }
        .is_some_and(|mode| !self.profile.asks_commands.contains(&mode.as_str()));
        let guarded = || {
            self.profile
                .own_tools
                .zip(self.run.as_ref())
                .zip(self.account.as_deref())
                .is_some_and(|((tools, (home, _)), at)| {
                    (tools.run_hook.installed)(home, at).is_ok()
                })
        };
        let held = unasked
            && self
                .run
                .as_ref()
                .and_then(|(home, token)| crate::run::hand_over_held(&registry, home, token))
                .is_some()
            && !guarded();
        if held && !self.unheld_told {
            out.events.push(Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: format!(
                    "The team's run holds handing the work over, and in this mode {} runs commands without asking, so Chord cannot hold a push back. Switch to a mode that asks first to have it held.",
                    self.profile.label
                ),
            });
        }
        self.unheld_told = held;
    }

    /// Nothing answers what the agent still asks once its turn is over,
    /// however it ended.
    fn close_requests(&mut self, out: &mut Reading) {
        self.cancel_paused(out);
        for (request, asked) in std::mem::take(&mut self.asked) {
            out.writes.push(asked.cancelled());
            out.events.push(Event::Withdrawn { request });
        }
    }

    /// Lets go of what permissions hold of a turn's calls once it is over.
    fn forget_turn_calls(&mut self) {
        self.cancel_by = None;
        self.desk.get_mut().turn_over();
        self.requested.clear();
        self.writers.clear();
        self.finished.clear();
        self.child_calls = Default::default();
    }

    fn end_turn(&mut self, out: &mut Reading) {
        let registry = self.registry.current();
        self.begin(out);
        self.close_block(out);
        if self.hold(out) {
            return;
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        self.close_requests(out);
        out.refuse_offers |= !matches!(turn.stop.as_deref(), None | Some("end_turn"));
        let (outcome, said) = match (&turn.error, turn.stop.as_deref()) {
            (Some(error), _) => (Outcome::Failed, Some(error.clone())),
            (None, Some("end_turn") | None) => (Outcome::Done, None),
            (None, Some("cancelled")) => (Outcome::Interrupted, None),
            (None, Some("max_tokens")) => (
                Outcome::Failed,
                Some("The model reached the most it may write in a turn.".to_string()),
            ),
            (None, Some("max_turn_requests")) => (
                Outcome::Failed,
                Some("The turn reached the most requests the agent makes in one.".to_string()),
            ),
            (None, Some("refusal")) => (
                Outcome::Failed,
                Some("The agent refused to go on.".to_string()),
            ),
            (None, Some(other)) => {
                self.log(&format!("a turn ended for a reason of its own, {other:?}"));
                (Outcome::Done, None)
            }
        };
        if self.refusals > 1 {
            out.events.push(Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: format!(
                    "Chord turned down {} more requests of {}'s in this turn.",
                    self.refusals - 1,
                    self.profile.label
                ),
            });
        }
        self.refusals = 0;
        let names = self.profile.own_tools.and_then(|own| own.names_call);
        for (id, call) in &mut self.calls {
            if !call.started {
                out.events.push(started(&registry, id, call, names));
            }
        }
        // An interrupt alone does not establish that the agent stopped its tools.
        // An error or cancellation acknowledgement covers only this turn.
        if self.policy.is_some()
            && (matches!(outcome, Outcome::Interrupted) || turn.error.is_some())
        {
            for (id, call) in self.calls.drain() {
                out.events.push(finished(&id, &call, true));
            }
        } else {
            for (id, mut call) in self.calls.drain() {
                if self.requested.contains(&id) {
                    // Only approved writers can outlive their permission request.
                    call.read_only_tool = !self.writers.contains_key(&Some(id.clone()));
                    if !call.read_only_tool {
                        call.progress = 2;
                    }
                }
                self.left.insert(id, call);
            }
        }
        self.forget_turn_calls();
        if turn.compacting {
            out.events.push(match outcome {
                Outcome::Done => Event::Compacted {
                    reason: Some(CompactReason::Asked),
                    tokens_before: None,
                    tokens_after: None,
                },
                _ => Event::CompactFailed {
                    error: said.clone(),
                },
            });
        }
        // A turn stopped or failed may have left the agent nothing to keep.
        self.spoken |= outcome == Outcome::Done;
        out.events.push(Event::TurnEnded {
            outcome,
            error: said,
            total_cost_usd: self.cost,
            duration_ms: Some(turn.since.elapsed().as_millis() as u64),
            usage: turn.usage,
            activity: None,
        });
        // The message the turn was stopped for goes back to the core, which
        // sends it as the next turn's unless it gave up on it meanwhile.
        if let Some(message) = self.after_cancel.take() {
            out.unsteered.push((message, None));
        }
    }

    /// Instructions for agents without a system prompt go with the first
    /// prompt, including one Chord sends for an offered command.
    fn prompt(
        &mut self,
        messages: Vec<String>,
        mut prompt: Vec<Value>,
        batch: Vec<Value>,
    ) -> Option<String> {
        prompt.splice(0..0, batch.iter().map(|e| e["commandResult"].clone()));
        if let Some(told) = self.instructions.take() {
            let told = if !batch.is_empty() {
                format!("{}{told}\n", commands::INSTRUCTIONS)
            } else {
                told
            };
            prompt.insert(0, json!({ "type": "text", "text": told }));
        }
        let line = self.open_turn(messages, prompt, false)?;
        self.results
            .track(self.turn.as_ref().expect("the turn").initial, batch);
        Some(line)
    }

    /// The line that sends a prompt, and the turn it opens, which answers
    /// `messages` and is a compaction where `compacting` says.
    fn open_turn(
        &mut self,
        messages: Vec<String>,
        prompt: Vec<Value>,
        compacting: bool,
    ) -> Option<String> {
        let session = self.session.clone()?;
        // Read before the prompt goes, so before the agent changes anything.
        if let Some((home, token)) = &self.run {
            crate::run::turn_began(home, token);
        }
        let auto = self
            .policy_state()
            .is_some_and(|state| state.effective == crate::conversation_policy::Policy::Auto);
        self.desk.get_mut().auto_turn(auto);
        self.prepare_review();
        let (line, id) = self.rpc.request(
            "session/prompt",
            json!({ "sessionId": session, "prompt": prompt }),
            Sent::Prompt,
        );
        self.turn = Some(Turn {
            harness_command: compacting
                || prompt.iter().any(|block| {
                    block["text"]
                        .as_str()
                        .is_some_and(|s| s.trim_start().starts_with('/'))
                }),
            messages,
            started: false,
            open: BTreeSet::from([id]),
            initial: id,
            steered: vec![],
            stop: None,
            error: None,
            usage: None,
            since: Instant::now(),
            said: String::new(),
            held: None,
            cancelling: false,
            switch_allowed: false,
            failed_in_words: false,
            compacting,
        });
        Some(line)
    }

    /// Asks the agent to compact by its compact command, sent alone as a
    /// prompt that opens a turn of its own. It goes between turns only,
    /// since a prompt sent into a running turn steers it, and only once
    /// the conversation has a turn behind it, since the agent takes the
    /// command in an empty conversation as words for the model.
    fn compact(&mut self, instructions: Option<&str>) -> Result<Sending, String> {
        if self.awaiting_hold() {
            return Err("waiting for native mode confirmation".into());
        }
        let label = self.profile.label;
        let command = self
            .profile
            .compact
            .ok_or_else(|| format!("Chord does not ask {label} to compact"))?;
        if instructions.is_some_and(|words| !words.trim().is_empty()) {
            return Err(format!("{label} compacts without instructions"));
        }
        if self.session.is_none() || !self.ready {
            return Err(format!("{label} has no conversation to compact yet"));
        }
        if self.turn.is_some() {
            return Err(format!(
                "{label} compacts between turns: ask again once this one is done"
            ));
        }
        if self.unheld {
            return Err(format!(
                "{label} is not in the mode that keeps this session reading only, so Chord sends it nothing"
            ));
        }
        if !self.spoken {
            return Err(format!("{label} has nothing to compact yet"));
        }
        let prompt = vec![json!({ "type": "text", "text": command })];
        let line = self
            .open_turn(vec![], prompt, true)
            .ok_or("there is no conversation")?;
        // The turn is told as it goes, not at the agent's first word, which
        // may come only once the summary is done.
        let mut out = Reading::default();
        self.begin(&mut out);
        Ok(Sending::Begun {
            line,
            events: out.events,
        })
    }

    fn listed(&self, text: &str) -> bool {
        text.split_whitespace()
            .next()
            .and_then(|word| word.strip_prefix('/'))
            .is_some_and(|name| {
                self.commands
                    .iter()
                    .any(|c| c.name == name || c.aliases.iter().any(|a| a == name))
            })
    }

    /// A message as a prompt's content blocks: its text, then its images.
    fn content(&self, text: &str, images: &[Image]) -> Result<Vec<Value>, String> {
        if text.trim().is_empty() && images.is_empty() {
            return Err("there is nothing to send".into());
        }
        if !images.is_empty() && !self.caps.image {
            return Err(format!("{} takes no images", self.profile.label));
        }
        let mut blocks = Vec::new();
        if !text.trim().is_empty() {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        for image in images {
            if image.data.is_empty() {
                return Err("an attached image is empty".into());
            }
            blocks.push(json!({
                "type": "image",
                "mimeType": image.media_type,
                "data": image.data,
            }));
        }
        Ok(blocks)
    }

    // What the agent says in a turn.

    fn updated(&mut self, params: &Value, out: &mut Reading) {
        // Until the agent answers the opening, the conversation is the one
        // asked for, where one is.
        self.check_child_cards(params, out);
        let ours = self.session.as_deref().or(self.resume.as_deref());
        if ours.is_some() && params["sessionId"].as_str() != ours {
            return;
        }
        let update = &params["update"];
        let Some(kind) = update["sessionUpdate"].as_str() else {
            self.log("skipped an update that names no kind");
            return;
        };
        if let Some(replay) = &mut self.replay {
            replay.update(update);
        }
        // What a load sends again before it answers is the record's.
        let replaying = !self.ready;
        if !replaying {
            self.begin(out);
        }
        match kind {
            "available_commands_update" => {
                self.commands = commands(&update["availableCommands"]);
                if self.ready {
                    out.events.push(Event::Commands {
                        commands: self.commands.clone(),
                    });
                }
                return;
            }
            "session_info_update" => {
                let title = text(&update["title"])
                    .map(|title| crate::transcripts::tidy(&title))
                    .filter(|title| !title.is_empty());
                if let Some(title) = title.filter(|title| self.title.as_ref() != Some(title)) {
                    self.title = Some(title.clone());
                    out.events.push(Event::AgentTitled { title });
                }
                return;
            }
            "config_option_update" => {
                self.config.options(&update["configOptions"]);
                self.reported(out);
                return;
            }
            "current_mode_update" => {
                if let Some(mode) = text(&update["currentModeId"]) {
                    if self.policy.is_some()
                        && self.profile.modeless
                        && Some(&mode) != self.wanted_mode.as_ref()
                    {
                        out.fatal = Some((
                            ErrorKind::Agent,
                            format!("The agent left its fixed native mode for {mode:?}"),
                        ));
                        return;
                    }
                    self.config.reported(Setting::Mode, &mode);
                    self.reported(out);
                }
                return;
            }
            "usage_update" => {
                let context = (update["used"].as_u64(), update["size"].as_u64());
                if context != self.context {
                    self.context = context;
                    out.events.push(Event::Context {
                        used: context.0,
                        size: context.1,
                    });
                }
                let cost = &update["cost"];
                if cost["currency"].as_str() == Some("USD") {
                    self.cost = cost["amount"].as_f64().or(self.cost);
                }
                return;
            }
            _ if replaying => return,
            "tool_call_update" if self.late_tool(update, out) => return,
            // The agent works only on a prompt, so this is what is left of
            // a turn that is over, and begins none.
            _ if self.turn.is_none() => {
                self.skipped_kind(kind, " that came with no prompt running");
                return;
            }
            _ => {}
        }
        if matches!(
            kind,
            "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "plan"
        ) {
            // A tool update alone can belong to a cancelled turn.
            self.confirm_initial(out);
        }
        match kind {
            "agent_message_chunk" => self.chunk(false, update, out),
            "agent_thought_chunk" => self.chunk(true, update, out),
            // The window draws the user's own message.
            "user_message_chunk" => {}
            "tool_call" | "tool_call_update" => {
                self.close_block(out);
                self.tool(update, out);
            }
            "plan" => {
                self.close_block(out);
                out.events.push(Event::Plan {
                    call: None,
                    parent: None,
                    text: None,
                    steps: steps(&update["entries"]),
                });
            }
            other => self.skipped_kind(other, ""),
        }
    }

    /// Logs that updates of a kind are skipped, once for each kind.
    fn skipped_kind(&mut self, kind: &str, why: &str) {
        if self.skipped_kinds.len() < SKIPPED_KINDS_KEEP
            && self.skipped_kinds.insert(kind.to_string())
        {
            self.log(&format!("skipped updates of kind {kind:?}{why}"));
        }
    }

    fn chunk(&mut self, thinking: bool, update: &Value, out: &mut Reading) {
        let content = &update["content"];
        let Some(piece) = content["text"]
            .as_str()
            .filter(|_| content["type"] == "text")
        else {
            return;
        };
        let message = text(&update["messageId"]);
        let same = self
            .block
            .as_ref()
            .is_some_and(|block| block.thinking == thinking && block.message == message);
        if !same {
            self.close_block(out);
            self.blocks += 1;
            self.block = Some(Block {
                may_offer_command: !thinking,
                thinking,
                id: format!("acp-{}", self.blocks),
                message,
                text: String::new(),
            });
        }
        if !thinking {
            if let Some(turn) = self.turn.as_mut() {
                if !same {
                    turn.said.clear();
                }
                if turn.said.len() < SAID_KEEP {
                    turn.said.push_str(piece);
                    crate::integrated::cut(&mut turn.said, SAID_KEEP);
                }
            }
        }
        let block = self.block.as_mut().expect("a block");
        block.may_offer_command &=
            !crate::integrated::error_reply(update) && !crate::integrated::error_reply(content);
        block.text.push_str(piece);
        let id = block.id.clone();
        out.events.push(if thinking {
            Event::Thinking {
                block: id,
                parent: None,
                text: piece.to_string(),
                done: false,
            }
        } else {
            Event::Text {
                complete_reply: false,
                may_offer_command: false,
                block: id,
                parent: None,
                text: piece.to_string(),
                done: false,
            }
        });
    }

    fn close_block(&mut self, out: &mut Reading) {
        let Some(Block {
            thinking,
            id,
            text,
            may_offer_command,
            ..
        }) = self.block.take()
        else {
            return;
        };
        out.events.push(if thinking {
            Event::Thinking {
                block: id,
                parent: None,
                text,
                done: true,
            }
        } else {
            Event::Text {
                complete_reply: self
                    .turn
                    .as_ref()
                    .is_some_and(|t| t.stop.as_deref() == Some("end_turn")),
                may_offer_command: may_offer_command
                    && self.turn.as_ref().is_some_and(|t| {
                        !t.harness_command
                            && t.error.is_none()
                            && matches!(t.stop.as_deref(), None | Some("end_turn"))
                    })
                    && !self
                        .profile
                        .failed_text
                        .is_some_and(|prefix| text.trim_start().starts_with(prefix)),
                block: id,
                parent: None,
                text,
                done: true,
            }
        });
    }

    // Child calls have no local transcript entry. Only the matching session's
    // pending request can vouch for the input on its card. Where the update or
    // the request names no session, the update may concern any card of its call,
    // and one it adds to or contradicts is withdrawn.
    fn check_child_cards(&mut self, params: &Value, out: &mut Reading) {
        let update = &params["update"];
        if !matches!(
            update["sessionUpdate"].as_str(),
            Some("tool_call" | "tool_call_update")
        ) {
            return;
        }
        let session = text(&params["sessionId"]);
        let foreign = self.foreign(params);
        let ended = matches!(update["status"].as_str(), Some("completed" | "failed"));
        let key = child_key(&params["sessionId"], &update["toolCallId"])
            .filter(|_| foreign && self.policy.is_some() && self.turn.is_some());
        if let Some(key) = &key {
            self.child_calls.observe(key, update, ended);
        }
        let known = key.and_then(|key| self.child_calls.known(&key));
        let changed: Vec<_> = self
            .asked
            .iter()
            .filter_map(|(request, asked)| {
                let Asking::Permission {
                    pending: Some(p), ..
                } = &asked.asking
                else {
                    return None;
                };
                let of = text(&p.params["sessionId"]);
                let unverified = session.is_none() || of.is_none();
                if p.params["toolCall"]["toolCallId"] != update["toolCallId"]
                    || !unverified && (!foreign || of != session)
                {
                    return None;
                }
                let Some(known) = known.filter(|_| !unverified) else {
                    let mut evidence = p.evidence.clone();
                    evidence.observe(update);
                    return (ended
                        || evidence.input_changed
                        || evidence.input() != p.evidence.input())
                    .then(|| (request.clone(), false));
                };
                let mut evidence = known.clone();
                evidence.observe(&p.params["toolCall"]);
                let contradicts = evidence.input_changed;
                (contradicts || !evidence.matches_child_card(&p.evidence))
                    .then(|| (request.clone(), !contradicts))
            })
            .collect();
        // A request that waits has no card to replace: it is judged again
        // from the start, by what is known then.
        let doubted: Vec<_> = self
            .waiting
            .iter()
            .filter(|w| {
                let of = text(&w.params["sessionId"]);
                w.params["toolCall"]["toolCallId"] == update["toolCallId"]
                    && (session.is_none() || of.is_none() || foreign && of == session)
            })
            .filter(|w| {
                let before = match &w.reason {
                    WaitFor::Review(_, asked) => (**asked).clone(),
                    _ => {
                        let mut evidence = text(&update["toolCallId"])
                            .and_then(|id| self.open_call(&id)?.evidence.as_deref().cloned())
                            .unwrap_or_default();
                        evidence.observe(&w.params["toolCall"]);
                        evidence
                    }
                };
                let mut evidence = before.clone();
                evidence.observe(update);
                ended || evidence.input_changed || evidence.input() != before.input()
            })
            .map(|w| w.id.clone())
            .collect();
        for id in doubted {
            self.withdrawn(&json!({ "requestId": id }), out);
        }
        for (request, replace) in changed {
            if replace {
                self.replace_card(request, out);
            } else {
                let id = self.asked[&request].id.clone();
                self.withdrawn(&json!({"requestId":id}), out);
            }
        }
    }

    fn open_call(&self, id: &str) -> Option<&Call> {
        self.calls.get(id).or_else(|| self.left.get(id))
    }

    /// Updates permission evidence for a call from an earlier turn. Only its
    /// final status belongs in the conversation.
    fn late_tool(&mut self, update: &Value, out: &mut Reading) -> bool {
        let Some(id) = update["toolCallId"].as_str() else {
            return false;
        };
        let Some(call) = self.left.get_mut(id) else {
            return false;
        };
        if self.policy.is_some() {
            let evidence = call.evidence.get_or_insert_with(Default::default);
            evidence.observe(update);
            call.read_only_tool = evidence.read_only_tool(&self.project);
        }
        call.observe_progress(update, (self.now)());
        if let Some(error) = call.took(update) {
            let call = self.left.remove(id).expect("the call");
            self.finished.insert(id.to_owned());
            self.tool_ran(id, &call);
            out.events.push(finished(id, &call, error));
            self.reconsider(id, false, out);
        } else if self.policy.is_some() {
            self.reconsider(id, true, out);
        }
        true
    }

    /// A call finished. One that may have changed something leaves no
    /// earlier verdict to be used again.
    fn tool_ran(&mut self, id: &str, call: &Call) {
        let writer = self.writers.remove(&Some(id.to_owned())).is_some();
        if writer || !(call.read_only_tool || self.requested.contains(id)) {
            self.desk.get_mut().changed();
        }
    }

    fn subagent_open(&self) -> bool {
        self.calls
            .values()
            .any(|c| c.evidence.as_ref().is_some_and(|e| e.subagent))
    }

    fn tool(&mut self, update: &Value, out: &mut Reading) {
        let registry = self.registry.current();
        let Some(id) = text(&update["toolCallId"]) else {
            return;
        };
        if self.finished.contains(&id) {
            return;
        }
        let names = self.profile.own_tools.and_then(|own| own.names_call);
        // A call begun under the id of one left open takes the id over.
        self.left.remove(&id);
        let call = self.calls.entry(id.clone()).or_default();
        if self.policy.is_some() {
            let evidence = call.evidence.get_or_insert_with(Default::default);
            evidence.observe(update);
            call.read_only_tool = evidence.read_only_tool(&self.project);
            call.observe_progress(update, (self.now)());
        }
        let error = call.update(&registry, &id, update, names, &mut out.events);
        if call.evidence.as_ref().is_some_and(|e| e.subagent)
            && !call.warned_subagent
            && !self.writers.contains_key(&Some(id.clone()))
            // ACP can announce in_progress before asking for permission.
            && (error == Some(false) || (error.is_none() && update.get("rawOutput").is_some_and(|v|!v.is_null())))
        {
            call.warned_subagent = true;
            out.events.push(Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message:
                    "Chord did not approve this subagent. Its actions can run without asking Chord."
                        .into(),
            });
        }
        if self.policy.is_some() && error.is_none() {
            self.reconsider(&id, true, out);
        }
        let Some(error) = error else {
            return;
        };
        let call = self.calls.remove(&id).expect("the call");
        if self.cancel_by.is_some() && !self.subagent_open() {
            self.cancel_by = None;
        }
        self.tool_ran(&id, &call);
        self.finished.insert(id.clone());
        self.reconsider(&id, false, out);
        out.events.push(finished(&id, &call, error));
        if !error {
            if let (Some(tools), Some((_, input))) =
                (self.profile.own_tools, renamed(&registry, names, &call))
            {
                use crate::mcp_apps::Source;
                let raw = call.raw_input.as_ref().unwrap_or(&Value::Null);
                let name = call.name.as_deref().unwrap_or_default();
                let source = match (tools.server_tool)(&json!(name), raw) {
                    Some((server, tool)) => Source::Server(server, tool),
                    None => Source::Direct(name),
                };
                let mut result = call
                    .raw_output
                    .clone()
                    .filter(Value::is_object)
                    .unwrap_or(json!({}));
                if !result["content"].is_array() {
                    let mut blocks: Vec<_> = call
                        .content
                        .iter()
                        .filter(|b| b["type"] == "content")
                        .map(|b| b["content"].clone())
                        .collect();
                    if blocks.is_empty() {
                        if let Some(Value::String(text)) = &call.raw_output {
                            blocks.push(json!({"type":"text","text":text}));
                        }
                    }
                    result["content"] = Value::Array(blocks);
                }
                let own_server = matches!(
                    source,
                    Source::Server(crate::adapter::SERVER_NAME, "present_app")
                ) && self.approving.as_deref().is_some_and(|home| {
                    (tools.own_server)(home, std::slice::from_ref(&self.project))
                });
                out.events.extend(
                    self.embedded
                        .capture(&id, source, own_server, &input, &result),
                );
            }
        }
    }

    /// Work on this turn confirms its first prompt. A steer still needs
    /// the agent's acknowledgement because the work can predate it.
    fn confirm_initial(&mut self, out: &mut Reading) {
        if let Some(turn) = &self.turn {
            self.results.confirm(turn.initial, out);
        }
    }

    // The agent's requests of the client.

    fn asked(&mut self, id: Value, method: &str, params: &Value, out: &mut Reading) {
        if self.asked.values().any(|asked| asked.id == id)
            || self.waiting.iter().any(|w| w.id == id)
        {
            out.writes.push(acp_rpc::refuse(
                &id,
                acp_rpc::INVALID_REQUEST,
                "a request of this id waits for its answer already",
            ));
            return;
        }
        // Nobody is to answer a request outside a turn, or in one being
        // stopped: the protocol has those answered cancelled.
        let live = self.ready && self.turn.as_ref().is_some_and(|turn| !turn.cancelling);
        if live
            && !self.foreign(params)
            && matches!(method, "session/request_permission" | "elicitation/create")
        {
            // A request can be the first sign that the agent took the
            // prompt. A move at that request must leave the prompt here.
            self.begin(out);
            self.confirm_initial(out);
        }
        match method {
            "session/request_permission" if !live => {
                self.log("cancelled a permission request that came with no turn to ask in");
                out.writes.push(acp_rpc::answer(&id, asks::cancelled()));
            }
            "elicitation/create" if !live => {
                self.log("cancelled a question that came with no turn to ask in");
                out.writes.push(acp_rpc::answer(&id, asks::dismissed()));
            }
            "session/request_permission" => self.permission(id, params, out),
            "elicitation/create" => self.question(id, params, out),
            _ => {
                self.log(&format!("refused a request it was not offered, {method:?}"));
                out.writes.push(acp_rpc::refuse(
                    &id,
                    METHOD_NOT_FOUND,
                    "not handled by Chord",
                ));
            }
        }
    }

    /// A new key for a request put to the user.
    fn ask_key(&mut self) -> String {
        self.asks += 1;
        format!("acp-ask-{}-{}", self.mark, self.asks)
    }

    /// Whether a request is not shown to be of this conversation: a
    /// subagent's, which the agent forwards, or one that names no session.
    fn foreign(&self, params: &Value) -> bool {
        let ours = self.session.as_deref().or(self.resume.as_deref());
        params["sessionId"]
            .as_str()
            .is_none_or(|of| Some(of) != ours)
    }

    /// Answers a request without asking, and says why: once a turn, since
    /// an agent that asks again and again would fill the conversation. The
    /// rest are counted at the turn's end.
    fn turn_down(&mut self, line: String, why: String, out: &mut Reading) {
        out.writes.push(line);
        if self.refusals == 0 {
            out.events.push(Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: why,
            });
        }
        self.refusals += 1;
    }

    fn analysis_host(&self) -> crate::command_effects::Host {
        let mut roots = vec![self.project.clone()];
        if let Some(main) = crate::git::main_worktree(&self.project) {
            if self.projects.lock().expect("open projects").contains(&main) {
                roots.push(main)
            }
        }
        roots.retain(|p| {
            p.is_absolute() && dunce::canonicalize(p).is_ok_and(|current| current == *p)
        });
        permissions::host(
            &self.project,
            roots,
            self.environment.clone(),
            self.profile.binary,
            self.profile.config_paths,
        )
    }

    // A file system may take names that differ in case or Unicode form for one
    // file, and a file not made yet has no identity to compare. Such names
    // count as one everywhere, so that where this is unknown the user is asked.
    // So do names of such files that differ in characters a file system may
    // ignore, such as a zero width joiner.
    fn folded(path: &Path) -> PathBuf {
        use icu_properties::{props::DefaultIgnorableCodePoint, CodePointSetData};
        let form = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
        let mut name = path.to_string_lossy().into_owned();
        if path.symlink_metadata().is_err() {
            let ignored = CodePointSetData::new::<DefaultIgnorableCodePoint>();
            name.retain(|c| !ignored.contains(c));
        }
        let name = form.normalize(&name).to_lowercase();
        PathBuf::from(form.normalize(&name.to_uppercase()).into_owned())
    }

    // Canonical paths collapse symbolic links. Hard links have different
    // canonical paths but share a file identity.
    fn share_file(a: &Path, b: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            match (a.metadata(), b.metadata()) {
                (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
                (Err(e), _) | (_, Err(e)) => e.kind() != std::io::ErrorKind::NotFound,
            }
        }
        #[cfg(windows)]
        {
            same_file::is_same_file(a, b)
                .unwrap_or_else(|e| e.kind() != std::io::ErrorKind::NotFound)
        }
    }

    fn overlaps(
        &self,
        call: &Option<String>,
        candidate: &permissions::Snapshot,
    ) -> (HashSet<String>, bool) {
        // Only direct edits of independent targets may proceed alongside another writer.
        let target = candidate.edit_target().map(|a| (a, Self::folded(a)));
        let conflicts = |other: Option<&Path>| match (&target, other) {
            (Some((a, one)), Some(b)) => {
                let other = Self::folded(b);
                one.starts_with(&other) || other.starts_with(one) || Self::share_file(a, b)
            }
            _ => true,
        };
        let mut blockers = HashSet::new();
        for (key, target) in &self.writers {
            if key != call && conflicts(target.as_deref()) {
                if let Some(id) = key {
                    blockers.insert(id.clone());
                }
            }
        }
        let mut announced = false;
        for (id, open) in self.calls.iter().chain(&self.left) {
            if Some(id) == call.as_ref() || self.requested.contains(id) || open.read_only_tool {
                continue;
            }
            if target.is_some() && open.kind.as_deref() == Some("edit") {
                if let Some(evidence) = &open.evidence {
                    let edit = evidence.inspect_request(self.analysis_host(), false, false, false);
                    if !conflicts(edit.edit_target()) {
                        continue;
                    }
                }
            }
            if open.progress >= 2 {
                blockers.insert(id.clone());
            } else if open.probe_until.is_some_and(|until| (self.now)() < until) {
                announced = true;
            } else if open.kind.as_deref() != Some("execute")
                || !open
                    .raw_input
                    .as_ref()
                    .is_some_and(|raw| raw["command"].is_string())
            {
                // A shell call reports progress again at execution. An MCP tool,
                // edit or subagent can finish its work without a second update.
                blockers.insert(id.clone());
            }
        }
        (blockers, announced)
    }

    fn assess(&self, p: &PendingPermission) -> (permissions::Decision, permissions::Snapshot) {
        let state = self.policy_state().expect("permission policy");
        let registry = self.registry.current();
        let held = p
            .command
            .as_ref()
            .zip(self.run.as_ref())
            .and_then(|(cmd, (home, token))| crate::run::command_held(&registry, home, token, cmd));
        let host = self.analysis_host();
        let snapshot = p.evidence.inspect_request(
            host,
            p.foreign || p.incomplete,
            self.profile.binary == "opencode",
            p.limited_search,
        );
        let held = held.or_else(|| {
            self.run
                .as_ref()
                .and_then(|(home, token)| snapshot.held(&registry, home, token))
        });
        if let (Some(_), Some((home, token))) = (&held, &self.run) {
            if !p.refused.replace(true) {
                crate::run::refused(home, token)
            }
        }
        let team = snapshot.publishes
            && self.run.as_ref().is_some_and(|(home, token)| {
                crate::run::lead_of(home, token).map_or(true, |lead| lead.is_some())
            });
        let decision = snapshot.decide(state.effective, state.reads_only, held, team);
        (decision, snapshot)
    }

    fn permission(&mut self, id: Value, params: &Value, out: &mut Reading) {
        if self.policy.is_some() && !self.foreign(params) {
            if let Some(call) = text(&params["toolCall"]["toolCallId"]) {
                self.requested.insert(call);
            }
        }
        self.judge_permission(id, params, out, Check::Initial)
    }

    /// Judges a card's request again. A replacement gets a fresh key so a click
    /// on the earlier card cannot approve it.
    fn replace_card(&mut self, request: String, out: &mut Reading) {
        let Some(Asked {
            id,
            asking: Asking::Permission {
                pending: Some(p), ..
            },
        }) = self.asked.remove(&request)
        else {
            unreachable!("only a pending permission is replaced");
        };
        if let Some(at) = self.paused.iter().position(|(key, _)| key == &request) {
            self.paused.remove(at);
        } else {
            out.events.push(Event::Withdrawn { request });
        }
        self.judge_permission(id, &p.params, out, Check::Refresh);
    }

    fn reconsider(&mut self, id: &str, input: bool, out: &mut Reading) {
        let cards: Vec<_> = self
            .asked
            .iter()
            .filter_map(|(key, asked)| {
                let Asking::Permission {
                    pending: Some(p), ..
                } = &asked.asking
                else {
                    return None;
                };
                if input {
                    if p.call.as_deref() != Some(id) {
                        return None;
                    }
                    let mut evidence = self.open_call(id)?.evidence.as_deref()?.clone();
                    evidence.observe(&p.params["toolCall"]);
                    if evidence.matches_card(&p.evidence) {
                        return None;
                    }
                } else if !p.blockers.contains(id) {
                    return None;
                }
                Some(key.clone())
            })
            .collect();
        for request in cards {
            self.replace_card(request, out);
        }
        let mut ready = Vec::new();
        for w in std::mem::take(&mut self.waiting) {
            if match &w.reason {
                WaitFor::Progress(_) => false,
                WaitFor::Input => {
                    input
                        && w.params["toolCall"]["toolCallId"] == id
                        && self
                            .open_call(id)
                            .and_then(|c| c.evidence.as_deref())
                            .is_some_and(|e| {
                                let mut evidence = e.clone();
                                evidence.observe(&w.params["toolCall"]);
                                !evidence.needs_input(true, &w.params["toolCall"])
                            })
                }
                WaitFor::Writers(ids) => !input && ids.contains(id),
                WaitFor::Review(_, asked) => self.review_moved(id, input, &w.params, asked),
            } {
                ready.push(w);
            } else {
                self.waiting.push(w);
            }
        }
        for w in ready {
            let check = match w.reason {
                WaitFor::Writers(_) => Check::Retry(w.deadline),
                WaitFor::Review(running, _) => {
                    self.desk.get_mut().reassessing = Some(running.pin.clone());
                    Check::Reassess(w.deadline)
                }
                _ => Check::InputReady,
            };
            self.judge_permission(w.id, &w.params, out, check);
            self.desk.get_mut().reassessing = None;
        }
    }

    fn judge_permission(&mut self, id: Value, params: &Value, out: &mut Reading, check: Check) {
        let registry = self.registry.current();
        let label = self.profile.label;
        use crate::conversation_policy::{Decision as Record, Outcome, Review, Rule};
        let started = std::time::Instant::now();
        let began = (self.now)();
        let call = &params["toolCall"];
        let call_id = text(&call["toolCallId"]);
        let foreign = self.foreign(params);
        let record = |out: &mut Reading, outcome, rule, targets| {
            if let (Some(state), Some(call)) =
                (self.policy_state(), call_id.as_ref().filter(|_| !foreign))
            {
                out.events.push(Event::PermissionDecision {
                    mode_label: state.effective.label(),
                    call: call.clone(),
                    decision: Record {
                        mode: state.effective,
                        outcome,
                        rule,
                        targets,
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        review: None,
                    },
                });
            }
        };
        let open = call_id
            .as_ref()
            .filter(|_| !foreign)
            .and_then(|id| self.open_call(id));
        let child_key = child_key(&params["sessionId"], &call["toolCallId"]).filter(|_| foreign);
        let child = child_key
            .as_ref()
            .and_then(|key| self.child_calls.known(key));
        let kind = text(&call["kind"])
            .or_else(|| open.and_then(|open| open.kind.clone()))
            .or_else(|| child.and_then(|child| child.kind()).map(str::to_string));
        let title = text(&call["title"]).map(|title| crate::transcripts::tidy(&title));
        let named = text(&call["name"]).or_else(|| open.and_then(|open| open.name.clone()));
        let home = self.approving.as_deref().filter(|_| !foreign);
        let evidence = self.policy.as_ref().map(|_| {
            let mut evidence = open
                .and_then(|o| o.evidence.as_deref())
                .or(child)
                .cloned()
                .unwrap_or_default();
            evidence.observe(call);
            evidence
        });
        let input = permission_input(call, open, evidence.as_ref());
        let own = self
            .profile
            .own_tools
            .and_then(|own| own.names_asked)
            // A subagent's earlier input is not in the call this would rename.
            .filter(|_| input.is_ok() && child.is_none())
            .zip(named.as_deref())
            .and_then(|(names, name)| {
                let raw = given_input(call).or_else(|| open.and_then(|o| o.raw_input.as_ref()));
                names(home, name, raw.unwrap_or(&Value::Null), &self.project)
            })
            .and_then(|(name, shown)| {
                let mut shown = as_fields(Some(shown));
                for (key, value) in places(call, open) {
                    if shown.insert(key, value).is_some() {
                        return None;
                    }
                }
                Some((name, Value::Object(shown)))
            });
        let tool = own
            .as_ref()
            .map(|(name, _)| name.clone())
            .or(named)
            .or_else(|| title.clone())
            .map(|tool| crate::transcripts::tidy(&tool))
            .unwrap_or_else(|| "a tool".to_string());
        let mut options = match asks::options(&params["options"], label) {
            Ok(options) => options,
            Err(why) => {
                let why = format!("{label} asked to use {tool}, which Chord turned down: {why}.");
                record(out, Outcome::Refused, Rule::Invalid, vec![]);
                self.turn_down(acp_rpc::answer(&id, asks::cancelled()), why, out);
                return;
            }
        };
        let refuse =
            |why: &str| format!("{label} asked to use {tool}, which Chord refused: {why}.");
        let edits = matches!(kind.as_deref(), Some("edit" | "delete" | "move"));
        if self.policy.is_some() {
            options
                .picks
                .retain(|(choice, _)| *choice != Choice::AllowAlways);
            options
                .offers
                .retain(|offer| offer.choice != Choice::AllowAlways);
            if kind.as_deref() == Some("switch_mode")
                || open.is_some_and(|o| o.kind.as_deref() == Some("switch_mode"))
                || child.is_some_and(|child| child.kind() == Some("switch_mode"))
            {
                record(out, Outcome::Refused, Rule::NativeMode, vec![]);
                self.turn_down(
                    acp_rpc::answer(&id, options.refusal()),
                    refuse("Chord must hold the required native mode"),
                    out,
                );
                return;
            }
        }
        if self.policy.is_none() && self.plan() && edits {
            let why = refuse("this session reads only");
            self.turn_down(acp_rpc::answer(&id, options.refusal()), why, out);
            return;
        }
        let input = match input {
            Ok(input) => input,
            Err(why) => {
                record(out, Outcome::Refused, Rule::Invalid, vec![]);
                let why = refuse(why);
                self.turn_down(acp_rpc::answer(&id, options.refusal()), why, out);
                return;
            }
        };
        let command = command_of(&input, kind.as_deref(), title.as_deref());
        let held = command
            .as_ref()
            .zip(self.run.as_ref())
            .and_then(|(command, (home, token))| {
                crate::run::command_held(&registry, home, token, command)
            });
        if let Some(held) = held {
            if let Some((home, token)) = &self.run {
                crate::run::refused(home, token);
            }
            record(out, Outcome::Refused, Rule::Gate, vec![]);
            self.desk.borrow_mut().changed();
            self.turn_down(acp_rpc::answer(&id, options.refusal()), held, out);
            return;
        }
        if command
            .as_ref()
            .is_some_and(|command| command.len() > SHOWN_KEEP)
        {
            record(out, Outcome::Refused, Rule::TooLong, vec![]);
            let why = refuse(&format!(
                "the command is longer than the {} KB Chord can show whole, and a part not shown could do anything",
                SHOWN_KEEP / 1024
            ));
            self.turn_down(acp_rpc::answer(&id, options.refusal()), why, out);
            return;
        }
        let mut pending = None;
        let mut review = None;
        if let Some(state) = self.policy_state() {
            use permissions::Decision;
            if check != Check::Initial
                && !foreign
                && call_id
                    .as_ref()
                    .is_some_and(|id| self.finished.contains(id))
            {
                out.writes.push(acp_rpc::answer(&id, asks::cancelled()));
                return;
            }
            let evidence = evidence.expect("policy evidence");
            let incomplete =
                !foreign && call_id.is_some() && evidence.needs_input(open.is_some(), call);
            if incomplete
                && check == Check::Initial
                && self.asked.len() + self.waiting.len() < ASKED_KEEP
            {
                let delay = std::time::Duration::from_millis(if self.plan() { 2000 } else { 250 });
                self.waiting.push(WaitingInput {
                    reason: WaitFor::Input,
                    id,
                    params: params.clone(),
                    deadline: (self.now)() + delay,
                });
                out.again = Some(delay);
                return;
            }
            let mut p = Box::new(PendingPermission {
                params: params.clone(),
                may_write: true,
                blockers: HashSet::new(),
                incomplete,
                refused: Default::default(),
                doubt: child_key.and_then(|key| self.child_calls.doubt(&key, call, &evidence)),
                evidence,
                call: call_id.clone().filter(|_| !foreign),
                foreign: foreign || call_id.is_none(),
                command,
                limited_search: false,
                fingerprints: Vec::new(),
            });
            let (mut decision, mut snapshot) = self.assess(&p);

            let reused = p.call.is_some() && self.writers.contains_key(&p.call);
            let reused_only = reused && decision == Decision::AllowOnce;
            if reused_only {
                decision = Decision::Ask;
            }
            let (blockers, announced) = self.overlaps(&p.call, &snapshot);
            let overlap = !blockers.is_empty()
                || self.writers.contains_key(&None)
                || announced && check.last();
            let probe = announced && !check.last() && check != Check::Refresh;
            if (overlap || probe)
                && !incomplete
                && !reused
                && !matches!(decision, Decision::Refuse(_))
                && !p.foreign
                && !p.evidence.subagent
                && state.effective != crate::conversation_policy::Policy::AskFirst
                && options.answer(Choice::Allow).is_some()
                && self.asked.len() + self.waiting.len() < ASKED_KEEP
            {
                let now = (self.now)();
                let deadline = match check {
                    _ if probe => now + std::time::Duration::from_millis(100),
                    Check::Retry(d) => d,
                    Check::Initial | Check::InputReady | Check::Probe => {
                        now + std::time::Duration::from_secs(2)
                    }
                    _ => now,
                };
                if deadline > now {
                    self.waiting.push(WaitingInput {
                        reason: if probe {
                            WaitFor::Progress(if let Check::Retry(d) = check {
                                Some(d)
                            } else {
                                None
                            })
                        } else {
                            WaitFor::Writers(blockers)
                        },
                        id,
                        params: params.clone(),
                        deadline,
                    });
                    let delay = deadline - now;
                    if probe || !matches!(check, Check::Retry(_)) {
                        out.again = Some(out.again.map_or(delay, |other| other.min(delay)));
                    }
                    return;
                }
            }
            if overlap {
                p.blockers = blockers;
            }
            if decision == Decision::AllowOnce
                && !p.evidence.input_changed
                && !self.awaiting_hold()
                && !overlap
                && !announced
                && check != Check::Refresh
            {
                if let Some(allow) = options.answer(Choice::Allow) {
                    let original = snapshot.fingerprints();
                    (decision, snapshot) = self.assess(&p);
                    if decision == Decision::AllowOnce && snapshot.fingerprints() == original {
                        let (rule, paths) = snapshot.summary(&self.project);
                        record(out, Outcome::Allowed, rule, paths);
                        if snapshot.may_write() {
                            self.writers
                                .insert(p.call.clone(), snapshot.edit_target().map(Path::to_owned));
                        }
                        out.writes.push(acp_rpc::answer(&id, allow));
                        return;
                    }
                }
            }
            p.limited_search = snapshot.search_limited();
            p.fingerprints = snapshot.fingerprints();
            p.may_write = snapshot.may_write();
            let (rule, paths) = snapshot.summary(&self.project);
            let mut reviewed = review::Review::Rules;
            if decision == Decision::Review
                && state.effective == crate::conversation_policy::Policy::Auto
                && !p.evidence.input_changed
                && !self.awaiting_hold()
                && !overlap
                && !announced
                && !reused
                && check != Check::Refresh
                && self.asked.len() + self.waiting.len() < ASKED_KEEP
            {
                if let Some(allow) = options.answer(Choice::Allow) {
                    reviewed = self.consult(&p, &snapshot, check, began, out);
                    match reviewed {
                        review::Review::Wait(running) => {
                            self.waiting.push(WaitingInput {
                                deadline: running.since + crate::review_worker::LIMIT,
                                reason: WaitFor::Review(running, Box::new(p.evidence)),
                                id,
                                params: params.clone(),
                            });
                            return;
                        }
                        review::Review::Allow(by, running) => {
                            // Dependencies are read once more, as for the rules' own yes.
                            let (still, now) = self.assess(&p);
                            let same =
                                still == Decision::Review && now.fingerprints() == p.fingerprints;
                            let took = (self.now)().saturating_duration_since(running.since);
                            let lapsed = if same {
                                self.lapsed(&running)
                            } else {
                                Some(review::CHANGED)
                            };
                            let Some(why) = lapsed else {
                                record(out, Outcome::Allowed, rule, paths);
                                review::attribute(out, by, took);
                                self.desk.get_mut().changed();
                                self.writers.insert(p.call.clone(), None);
                                out.writes.push(acp_rpc::answer(&id, allow));
                                return;
                            };
                            reviewed = review::Review::Ask(why.into(), None);
                        }
                        _ => {}
                    }
                }
            }
            if let Decision::Refuse(reason) = decision {
                self.desk.borrow_mut().changed();
                record(
                    out,
                    Outcome::Refused,
                    if p.refused.get() {
                        Rule::Gate
                    } else {
                        Rule::ReadOnly
                    },
                    paths,
                );
                self.turn_down(acp_rpc::answer(&id, options.refusal()), reason, out);
                return;
            }
            let reason = if p.evidence.input_changed {
                "The tool input changed. Chord cannot approve this request."
            } else if let Some(doubt) = p.doubt {
                doubt
            } else if p.evidence.subagent {
                "Chord will not be asked about what this subagent does."
            } else if options.answer(Choice::Allow).is_none() {
                "The agent offers no one-time approval. Chord cannot grant persistent access."
            } else if reused_only {
                "Chord already approved a possible change under this tool call ID."
            } else if snapshot.search_limited() {
                "Chord could not check every search result. Allow covers the whole search, including any protected files."
            } else if overlap {
                "Another tool may still be changing the files this request depends on."
            } else if incomplete {
                "The agent has not confirmed the final tool input. The working directory may differ."
            } else if state.effective == crate::conversation_policy::Policy::AskFirst {
                "Ask first sends every permission request to you."
            } else if matches!(rule, Rule::Publish | Rule::Push) {
                match p
                    .command
                    .as_deref()
                    .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>())
                    .as_deref()
                {
                    Some(["git", "push", "origin"])
                        if state.effective == crate::conversation_policy::Policy::Auto =>
                    {
                        "This publishes commits to origin. Chord always asks before a push in Auto."
                    }
                    Some(["git", "push", ..]) => {
                        "This publishes commits. Chord needs your approval before this push."
                    }
                    _ => "This may publish changes. Chord needs your approval before sharing them.",
                }
            } else if p.foreign {
                "Chord cannot verify the source of this request."
            } else {
                match rule {
                    Rule::Outside => "This accesses a path outside the project.",
                    Rule::Sensitive => {
                        "This may access secrets, protected settings or elevated privileges."
                    }
                    Rule::Network => "This request uses the network.",
                    Rule::Unknown => "Chord could not verify all the effects of this request.",
                    _ if state.effective == crate::conversation_policy::Policy::AcceptEdits
                        && p.command.is_some() =>
                    {
                        "Accept edits requires approval for commands."
                    }
                    _ => "Chord could not approve this request under the current rules.",
                }
            };
            let (reason, reviewed) = match reviewed {
                review::Review::Ask(why, by) => (why, by),
                _ => (reason.to_string(), None),
            };
            if let Some((by, took)) = &reviewed {
                record(out, Outcome::Asked, rule, paths);
                review::attribute(out, by.clone(), *took);
            }
            review = Some(Box::new(Review {
                mode_label: state.effective.label(),
                reason,
                mode: state.effective,
                rule,
                project: self
                    .project
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                branch: crate::git::branch(&self.project),
                harness: label.into(),
                reviewed: reviewed.map(|(by, _)| by),
            }));
            pending = Some(p);
        } else if let Some(allow) = self.approved(call, foreign, &options) {
            out.writes.push(acp_rpc::answer(&id, allow));
            return;
        }
        if self.asked.len() + self.waiting.len() >= ASKED_KEEP {
            record(out, Outcome::Refused, Rule::QueueFull, vec![]);
            let why = format!(
                "{label} asked to use {tool} while {ASKED_KEEP} of its requests wait for you, so Chord refused it."
            );
            self.turn_down(acp_rpc::answer(&id, options.refusal()), why, out);
            return;
        }
        let paths = paths_of(&input, self.profile.path_keys);
        // The window is shown what the profile shows of a renamed call,
        // with the places it names; the checks above and the approval read
        // the agent's raw call.
        let input = match own {
            Some((_, shown)) => shown,
            None => input,
        };
        let subagent = foreign && text(&params["sessionId"]).is_some();
        let mut description = match (subagent, title) {
            (true, title) => Some(format!(
                "Asked by one of {label}'s subagents: {}",
                title.as_deref().unwrap_or(&tool)
            )),
            (false, title) => title,
        };
        if self.policy.is_some() && options.answer(Choice::Allow).is_none() {
            description = Some(format!(
                "{} The agent offers only persistent approval. Chord requires a one-time approval.",
                description.unwrap_or_default()
            ));
        }
        if paths.len() > 1 {
            let named = format!("It names more than one path: {}", paths.join(", "));
            description = Some(match description {
                Some(description) => format!("{description}. {named}"),
                None => named,
            });
        }
        let key = self.ask_key();
        let card = Event::PermissionAsked {
            request: key.clone(),
            call: call_id.filter(|_| !foreign),
            parent: None,
            tool,
            requested: None,
            input,
            truncated: false,
            description,
            path: paths.into_iter().next(),
            reads_only: self.plan(),
            choices: options.offers.clone(),
            page: None,
            review,
            before_restart: false,
            mark: None,
        };
        if self.awaiting_hold() {
            self.paused.push((key.clone(), card));
        } else {
            out.events.push(card);
        }
        self.asked.insert(
            key,
            Asked {
                id,
                asking: Asking::Permission {
                    options,
                    edits,
                    pending,
                    switches: kind.as_deref() == Some("switch_mode"),
                },
            },
        );
    }

    /// The answer that allows a request once without asking, for a call of
    /// one of Chord's own tools that runs unasked, as the profile's rule
    /// says, from the conversation itself and not a subagent's. None where
    /// the request is put to the user, or where it offers no way to allow
    /// it once: one that would allow always is never chosen for the user.
    fn approved(&self, call: &Value, foreign: bool, options: &asks::Options) -> Option<Value> {
        let tools = self.profile.own_tools?;
        let home = self.approving.as_deref().filter(|_| !foreign)?;
        if !(tools.approves)(home, call, &self.project) {
            return None;
        }
        options.answer(Choice::Allow)
    }

    fn question(&mut self, id: Value, params: &Value, out: &mut Reading) {
        let label = self.profile.label;
        let read = asks::form(params).and_then(|read| {
            if self.asked.len() + self.waiting.len() >= ASKED_KEEP {
                Err(format!("{ASKED_KEEP} of its requests wait for you"))
            } else {
                Ok(read)
            }
        });
        let (questions, form) = match read {
            Ok(read) => read,
            Err(why) => {
                let why = format!(
                    "{label} asked something Chord cannot show, so it was declined: {why}."
                );
                self.turn_down(acp_rpc::answer(&id, asks::declined()), why, out);
                return;
            }
        };
        let call = text(&params["toolCallId"]).filter(|_| !self.foreign(params));
        let key = self.ask_key();
        out.events.push(Event::QuestionAsked {
            request: key.clone(),
            call,
            parent: None,
            questions: questions.clone(),
            before_restart: false,
            mark: None,
        });
        self.asked.insert(
            key,
            Asked {
                id,
                asking: Asking::Question { form, questions },
            },
        );
    }

    /// The agent withdrew a request of its own: it is answered cancelled, as
    /// the protocol asks, and the window stops asking.
    fn withdrawn(&mut self, params: &Value, out: &mut Reading) {
        let id = &params["requestId"];
        if let Some(at) = self.waiting.iter().position(|w| w.id == *id) {
            self.waiting.remove(at);
            out.writes.push(acp_rpc::answer(id, asks::cancelled()));
            return;
        }
        let found = self
            .asked
            .iter()
            .find(|(_, asked)| asked.id == *id)
            .map(|(key, _)| key.clone());
        if let Some(asked) = found.as_ref().and_then(|key| self.asked.remove(key)) {
            out.writes.push(asked.cancelled());
            let request = found.expect("the key");
            if let Some(at) = self.paused.iter().position(|(key, _)| *key == request) {
                self.paused.remove(at);
            } else {
                out.events.push(Event::Withdrawn { request });
            }
        }
    }

    /// Stops the running turn: `session/cancel`, then every request that
    /// waits for the user answered cancelled, as the protocol has it. The
    /// turn ends once the agent answers its prompts.
    fn interrupt(&mut self) -> Vec<String> {
        let Some(session) = self.session.clone() else {
            return vec![];
        };
        let Some(turn) = self.turn.as_mut() else {
            return vec![];
        };
        if !turn.cancelling
            && self
                .calls
                .values()
                .any(|c| c.evidence.as_ref().is_some_and(|e| e.subagent))
        {
            self.cancel_by = Some((self.now)() + std::time::Duration::from_secs(5));
        }
        turn.cancelling = true;
        let mut lines = vec![acp_rpc::notification(
            "session/cancel",
            json!({ "sessionId": session }),
        )];
        lines.extend(self.cancel_asked());
        // The rows of the reviews that ended are told as the driver looks.
        self.desk.get_mut().look();
        lines
    }

    fn cancel_paused(&mut self, out: &mut Reading) {
        for w in self.waiting.drain(..) {
            out.writes.push(acp_rpc::answer(&w.id, asks::cancelled()));
        }
        for (request, _) in self.paused.drain(..) {
            if let Some(asked) = self.asked.remove(&request) {
                out.writes.push(asked.cancelled());
            }
        }
    }

    /// Answers every request that waits for the user as cancelled; the
    /// window is told at the next line read.
    fn cancel_asked(&mut self) -> Vec<String> {
        let mut out = Reading::default();
        self.cancel_paused(&mut out);
        let asked = std::mem::take(&mut self.asked);
        out.writes
            .into_iter()
            .chain(asked.into_iter().map(|(request, asked)| {
                self.withdrawn.push(request);
                asked.cancelled()
            }))
            .collect()
    }
}

/// What a permission request is for, as the window is given it: the tool's
/// input, the places it touches and the diffs it would make. A request
/// whose `rawInput` and `args` both hold an input, and differ, is not
/// shown: the user would approve the one that may not run.
fn permission_input(
    call: &Value,
    open: Option<&Call>,
    evidence: Option<&permissions::Evidence>,
) -> Result<Value, &'static str> {
    let given = |key: &str| call.get(key).filter(|given| !given.is_null());
    if let (Some(raw), Some(args)) = (given("rawInput"), given("args")) {
        if !permissions::same_value(raw, args) {
            return Err("the input it shows differs from the one it gives the tool");
        }
    }
    if let Some(evidence) = evidence {
        return evidence.input();
    }
    let raw = given_input(call)
        .cloned()
        .or_else(|| open.and_then(|o| o.raw_input.clone()));
    let mut input = as_fields(raw);
    for (key, value) in places(call, open) {
        input.entry(key).or_insert(value);
    }
    Ok(Value::Object(input))
}

/// The session and call that name a subagent's call.
fn child_key(session: &Value, call: &Value) -> Option<(String, String)> {
    Some((text(session)?, text(call)?))
}

/// What a permission request names beside the tool's input: the places it
/// touches under `locations` and the diffs it would make under `diffs`.
fn places(call: &Value, open: Option<&Call>) -> Map<String, Value> {
    let mut places = Map::new();
    let locations = call["locations"]
        .as_array()
        .filter(|locations| !locations.is_empty())
        .map(|locations| Value::Array(locations.clone()))
        .or_else(|| open.and_then(|open| open.locations.clone()));
    if let Some(locations) = locations {
        places.insert("locations".to_string(), locations);
    }
    let diffs: Vec<Value> = call["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "diff")
        .map(|item| json!({ "path": item["path"], "oldText": item["oldText"], "newText": item["newText"] }))
        .collect();
    if !diffs.is_empty() {
        places.insert("diffs".to_string(), Value::Array(diffs));
    }
    places
}

/// The paths a permission request names, each once: those of its diffs,
/// which are the ones written, then those under the profile's keys for a
/// written file, then the places the call names.
fn paths_of(input: &Value, keys: &[&str]) -> Vec<String> {
    let listed = |list: &Value| {
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| text(&item["path"]))
            .collect::<Vec<_>>()
    };
    let mut paths: Vec<String> = vec![];
    let named = keys.iter().filter_map(|key| text(&input[*key]));
    for path in listed(&input["diffs"])
        .into_iter()
        .chain(named)
        .chain(listed(&input["locations"]))
    {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// The command a permission request would run, for the team's run to
/// judge: the input's command, else the title of a call that executes.
fn command_of(input: &Value, kind: Option<&str>, title: Option<&str>) -> Option<String> {
    let named = ["command", "CommandLine", "commandLine", "cmd"]
        .iter()
        .find_map(|key| match &input[*key] {
            Value::String(command) => Some(command.clone()),
            Value::Array(parts) => Some(
                parts
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            _ => None,
        })
        .filter(|command| !command.trim().is_empty());
    named.or_else(|| {
        title
            .filter(|_| kind == Some("execute"))
            .map(str::to_string)
    })
}

/// The mode of the profile's table of this id.
fn table(profile: &Profile, id: &str) -> Option<&'static PermissionMode> {
    profile.modes.iter().find(|mode| mode.id == id)
}

/// The agent's words, as long as a notice shows them.
fn cut_words(words: &str) -> String {
    let mut words = words.to_string();
    crate::integrated::cut(&mut words, NOTICE_KEEP);
    words
}

/// `value` under the keys of `path`, each an object holding the next.
fn nested(path: &[&str], value: Value) -> Value {
    path.iter()
        .rev()
        .fold(value, |inner, key| json!({ *key: inner }))
}

/// The member at `path` inside `value`, or None where any key is missing.
fn nested_get<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(value, |inner, key| inner.get(*key))
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
}

/// The tokens a prompt took. The agent counts its input apart from what
/// it read from a cache and wrote to one, so all it read is the three
/// together; its output has the thinking among it.
fn usage(value: &Value) -> Option<Usage> {
    if !value.is_object() {
        return None;
    }
    let count = |key: &str| value[key].as_u64().unwrap_or_default();
    Some(Usage {
        input_tokens: count("inputTokens") + count("cachedReadTokens") + count("cachedWriteTokens"),
        cached_tokens: count("cachedReadTokens"),
        output_tokens: count("outputTokens"),
        reasoning_tokens: count("thoughtTokens"),
    })
}

fn commands(list: &Value) -> Vec<CommandInfo> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|command| {
            Some(CommandInfo {
                name: text(&command["name"])?.trim_start_matches('/').to_string(),
                aliases: vec![],
                description: text(&command["description"]),
                hint: text(&command["input"]["hint"]),
                skill: false,
                builtin: false,
                source: None,
            })
        })
        .collect()
}

fn steps(entries: &Value) -> Vec<PlanStep> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(PlanStep {
                text: text(&entry["content"])?,
                status: match entry["status"].as_str() {
                    Some("in_progress") => StepStatus::Active,
                    Some("completed") => StepStatus::Done,
                    _ => StepStatus::Pending,
                },
            })
        })
        .collect()
}

fn tool_kind(kind: Option<&str>) -> ToolKind {
    match kind {
        Some("read") => ToolKind::Read,
        Some("edit" | "delete" | "move") => ToolKind::Edit,
        Some("search") => ToolKind::Search,
        Some("execute") => ToolKind::Command,
        Some("fetch") => ToolKind::Web,
        _ => ToolKind::Other,
    }
}

/// How a profile identifies the origin of a call from its name and input.
pub type ServerTool = for<'a> fn(&Value, &'a Value) -> Option<(&'a str, &'a str)>;

/// How a profile renames a call of an MCP server's tool, as
/// [`OwnTools::names_call`] holds it.
pub type NamesCall = fn(&crate::adapter::Registry, &str, &Value) -> Option<(String, Value)>;

/// How a profile renames a call of an MCP server's tool in a permission
/// request, as [`OwnTools::names_asked`] holds it.
pub type NamesAsked = fn(Option<&Path>, &str, &Value, &Path) -> Option<(String, Value)>;

/// That a call started, by the name Chord gives it, which marks it told.
fn started(
    registry: &crate::adapter::Registry,
    id: &str,
    call: &mut Call,
    names: Option<NamesCall>,
) -> Event {
    call.started = true;
    let own = renamed(registry, names, call);
    Event::ToolStarted {
        call: id.to_string(),
        parent: None,
        name: own
            .as_ref()
            .map(|(name, _)| name.clone())
            .or_else(|| call.name.clone())
            .or_else(|| call.title.clone())
            .unwrap_or_else(|| "tool".to_string()),
        kind: match own {
            Some(_) => ToolKind::Mcp,
            None => tool_kind(call.kind.as_deref()),
        },
    }
}

/// The name and arguments Chord gives a call of an MCP server's tool, by
/// the profile's rule, where it is one.
fn renamed(
    registry: &crate::adapter::Registry,
    names: Option<NamesCall>,
    call: &Call,
) -> Option<(String, Value)> {
    names?(
        registry,
        call.name.as_deref()?,
        call.raw_input.as_ref().unwrap_or(&Value::Null),
    )
}

/// The input an update or a permission request gives a tool: its
/// `rawInput`, else its `args`.
fn given_input(update: &Value) -> Option<&Value> {
    [&update["rawInput"], &update["args"]]
        .into_iter()
        .find(|input| !input.is_null())
}

/// An input as the fields the window reads: an object's own, any other
/// value under `input`.
fn as_fields(input: Option<Value>) -> Map<String, Value> {
    match input {
        Some(Value::Object(fields)) => fields,
        Some(other) => Map::from_iter([("input".to_string(), other)]),
        None => Map::new(),
    }
}

/// A call's input as the window is given it: the agent's own input, or
/// the tool's own arguments of a call the profile renames, with the
/// places the call touches under `locations` where the agent named them;
/// the call's title stands in for an input the agent did not give.
fn tool_input(
    registry: &crate::adapter::Registry,
    call: &Call,
    update: &Value,
    names: Option<NamesCall>,
) -> Value {
    let raw = renamed(registry, names, call)
        .map(|(_, arguments)| arguments)
        .or_else(|| call.raw_input.clone());
    let mut input = as_fields(raw);
    if call.raw_input.is_none() {
        if let Some(title) = text(&update["title"]) {
            input.insert("title".into(), json!(title));
        }
    }
    if let Some(locations) = &call.locations {
        input
            .entry("locations")
            .or_insert_with(|| locations.clone());
    }
    // A command the agent runs itself is under `command` for whatever reads
    // the call, as a window and the plugins that hear commands do, wherever
    // the agent keeps it. A call the profile renames is a tool's, not a
    // command.
    if call.kind.as_deref() == Some("execute")
        && renamed(registry, names, call).is_none()
        && !input.get("command").is_some_and(Value::is_string)
    {
        let fields = Value::Object(input.clone());
        if let Some(command) = command_of(&fields, None, None) {
            input.insert("command".into(), json!(command));
        }
    }
    Value::Object(input)
}

/// The end of a call, with its output and the files it changed.
pub(crate) fn finished(id: &str, call: &Call, error: bool) -> Event {
    Event::ToolFinished {
        call: id.to_string(),
        parent: None,
        output: tool_output(call),
        error,
        truncated: false,
        changes: changes(call),
    }
}

/// A finished call's output as text: the text of its content, else its
/// raw output.
fn tool_output(call: &Call) -> String {
    let texts: Vec<&str> = call
        .content
        .iter()
        .filter(|item| item["type"] == "content" && item["content"]["type"] == "text")
        .filter_map(|item| item["content"]["text"].as_str())
        .collect();
    if !texts.is_empty() {
        return texts.join("\n");
    }
    match &call.raw_output {
        Some(Value::String(output)) => output.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// The files a finished call changed, from the diffs in its content. A
/// diff without the old text made the file. In a call of the kind
/// `delete` every diff is told as a deletion, and in one of the kind
/// `move` as an update in place: ACP's diff names no destination.
fn changes(call: &Call) -> Vec<FileChange> {
    let deletes = call.kind.as_deref() == Some("delete");
    call.content
        .iter()
        .filter(|item| item["type"] == "diff")
        .filter_map(|item| {
            let path = item["path"].as_str()?.to_string();
            let new = item["newText"].as_str().unwrap_or_default();
            let change = match item["oldText"].as_str() {
                _ if deletes => FileChange {
                    path,
                    kind: ChangeKind::Delete,
                    to: None,
                    hunks: vec![],
                    content: None,
                    truncated: false,
                },
                None => FileChange {
                    path,
                    kind: ChangeKind::Create,
                    to: None,
                    hunks: vec![],
                    content: Some(new.to_string()),
                    truncated: false,
                },
                // A change too large to show whole is not diffed: the core
                // would cut its hunks anyway, after the diff had held up
                // the session's reading.
                Some(old) if old.len() + new.len() > CONTENT_KEEP => FileChange {
                    path,
                    kind: ChangeKind::Update,
                    to: None,
                    hunks: vec![],
                    content: None,
                    truncated: true,
                },
                Some(old) => FileChange {
                    path,
                    kind: ChangeKind::Update,
                    to: None,
                    hunks: hunks(old, new),
                    content: None,
                    truncated: false,
                },
            };
            Some(change)
        })
        .collect()
}

/// The hunks that take `old` to `new`, with three lines around each.
fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    let Ok(patch) = git2::Patch::from_buffers(old.as_bytes(), None, new.as_bytes(), None, None)
    else {
        return vec![];
    };
    (0..patch.num_hunks())
        .filter_map(|at| {
            let (hunk, count) = patch.hunk(at).ok()?;
            let lines = (0..count)
                .filter_map(|line| patch.line_in_hunk(at, line).ok())
                .filter_map(|line| {
                    let sign = match line.origin() {
                        sign @ ('+' | '-' | ' ') => sign,
                        _ => return None,
                    };
                    let content = String::from_utf8_lossy(line.content());
                    let content = content.strip_suffix('\n').unwrap_or(&content);
                    Some(format!("{sign}{content}"))
                })
                .collect();
            Some(Hunk {
                old_start: u64::from(hunk.old_start()),
                old_lines: u64::from(hunk.old_lines()),
                new_start: u64::from(hunk.new_start()),
                new_lines: u64::from(hunk.new_lines()),
                lines,
            })
        })
        .collect()
}

impl AcpDriver {
    fn approval_held(&self, request: &str) -> Option<String> {
        let Asking::Permission {
            pending: Some(p), ..
        } = &self.asked.get(request)?.asking
        else {
            return None;
        };
        if p.evidence.input_changed || p.call.as_ref().is_some_and(|id| self.finished.contains(id))
        {
            return Some("Chord refused the request because the tool input changed while waiting for approval.".into());
        }
        if let Some(doubt) = p.doubt {
            return Some(doubt.into());
        }
        let (decision, current) = self.assess(p);
        if let permissions::Decision::Refuse(reason) = decision {
            return Some(reason);
        }
        (current.fingerprints() != p.fingerprints).then(|| {
            "Chord refused the request because its targets changed while waiting for approval."
                .into()
        })
    }

    /// The option the user chose goes back. Cancelling stops the turn, and
    /// every other request that waits is answered cancelled with it. The
    /// protocol takes no words with a refusal.
    fn permission_line(
        &mut self,
        request: &str,
        choice: Choice,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        let Some(Asked {
            id,
            asking:
                Asking::Permission {
                    options,
                    switches,
                    edits,
                    pending,
                },
        }) = self.asked.get(request)
        else {
            return Err("the agent is not waiting on that request".into());
        };
        if self.policy.is_some()
            && choice == Choice::Allow
            && (self.awaiting_hold() || (*edits && self.plan()))
        {
            return Err("the session cannot approve this request in its current mode".into());
        }
        let answer = options
            .answer(choice)
            .ok_or_else(|| format!("{} did not offer that choice", self.profile.label))?;
        let line = acp_rpc::answer(id, answer);
        commit()?;
        let switches = *switches;
        if choice == Choice::Allow {
            if let Some(p) = pending.as_ref().filter(|p| p.may_write) {
                self.writers.insert(p.call.clone(), None);
            }
        }
        self.asked.remove(request);
        self.reassess();
        if switches && matches!(choice, Choice::Allow | Choice::AllowAlways) {
            if let Some(turn) = self.turn.as_mut() {
                turn.switch_allowed = true;
            }
        }
        if choice != Choice::Cancel {
            return Ok(line);
        }
        // The cancel goes before the answer, as the protocol has it.
        let mut lines = self.interrupt();
        let at = lines.len().min(1);
        lines.insert(at, line);
        Ok(lines.join("\n"))
    }
}

impl Driver for AcpDriver {
    fn opening(&mut self) -> Vec<String> {
        let (line, _) = self.rpc.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false,
                    "elicitation": { "form": {} },
                },
                "clientInfo": {
                    "name": CLIENT_NAME,
                    "title": "Chord",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
            Sent::Initialize,
        );
        vec![line]
    }

    fn awaiting_hold(&self) -> bool {
        self.policy.is_some()
            && (!self.ready
                || self.rpc_waits_on_mode()
                || self.current_mode() != self.mode_for_agent())
    }

    fn interrupt_timeout(&self) -> Option<std::time::Duration> {
        self.cancel_by
            .map(|due| due.saturating_duration_since((self.now)()))
    }

    fn later(&mut self) -> Reading {
        let mut out = Reading::default();
        if let Some(deadline) = self.reassert_by {
            match deadline
                .checked_duration_since((self.now)())
                .filter(|left| !left.is_zero())
            {
                Some(left) => out.again = Some(left),
                None => {
                    out.fatal = Some((
                        ErrorKind::Agent,
                        "Timed out restoring the required native mode".into(),
                    ))
                }
            }
        }
        let now = (self.now)();
        if self.cancel_by.is_some_and(|deadline| now >= deadline) && self.subagent_open() {
            out.fatal=Some((ErrorKind::Agent,"The agent did not stop its subagent after cancellation. Chord stopped the session.".into()));
        }
        if out.fatal.is_none() {
            self.settle_reviews(&mut out);
        }
        while out.fatal.is_none() {
            let Some(at) = self
                .waiting
                .iter()
                .position(|w| w.deadline <= now && !matches!(w.reason, WaitFor::Review(..)))
            else {
                break;
            };
            let w = self.waiting.remove(at);
            let check = match w.reason {
                WaitFor::Progress(Some(deadline)) => Check::Retry(deadline),
                WaitFor::Progress(None) => Check::Probe,
                _ => Check::Expired,
            };
            self.judge_permission(w.id, &w.params, &mut out, check);
        }
        if out.fatal.is_some() {
            self.cancel_paused(&mut out);
        }
        self.tell_checked(&mut out);
        out
    }

    fn read(&mut self, line: &str) -> Reading {
        let mut out = Reading::default();
        for request in std::mem::take(&mut self.withdrawn) {
            out.events.push(Event::Withdrawn { request });
        }
        match self.rpc.read(line) {
            Incoming::Invalid(what) => {
                let head: String = line.chars().take(80).collect();
                self.log(&format!("skipped a line that is {what}: {head}"));
            }
            Incoming::Stray => {}
            Incoming::Unaddressed(method) => {
                out.writes.push(acp_rpc::refuse(
                    &Value::Null,
                    acp_rpc::INVALID_REQUEST,
                    &format!(
                        "the request {method:?} has an id that is neither a number nor a string"
                    ),
                ));
            }
            Incoming::Request { id, method, params } => self.asked(id, &method, &params, &mut out),
            Incoming::Notification { method, params } => match method.as_str() {
                "session/update" => self.updated(&params, &mut out),
                "$/cancel_request" => self.withdrawn(&params, &mut out),
                other => self.log(&format!("skipped a notification, {other:?}")),
            },
            Incoming::Answer { id, sent, outcome } => match (sent, outcome) {
                (Sent::Initialize, Ok(result)) => self.initialized(result, &mut out),
                (Sent::Initialize, Err(error)) => {
                    self.refused("begin", &error, &mut out);
                }
                (Sent::Open(_), Ok(result)) => self.opened(result, &mut out),
                (Sent::Open(opening), Err(error)) => {
                    self.refused(opening.doing(), &error, &mut out);
                }
                (Sent::Prompt, outcome) => self.prompt_answered(id, outcome, &mut out),
                (Sent::Set(setting, why, value), outcome) => {
                    self.set_answered(id, (setting, why, value), outcome, &mut out);
                }
                (Sent::Close, _) => {}
            },
        }
        if out.fatal.is_some() {
            self.cancel_paused(&mut out);
        }
        self.tell_checked(&mut out);
        out
    }

    /// The core holds a message sent while a turn runs; sending it now
    /// goes as the profile says the agent takes one, by [`Driver::steer`].
    fn takes_while_busy(&self) -> bool {
        false
    }

    fn message(&mut self, message: &str, text: &str, images: &[Image]) -> Result<String, String> {
        if self.awaiting_hold() {
            return Err("waiting for native mode confirmation".into());
        }
        if self.session.is_none() {
            return Err(format!(
                "{} has no conversation to take the message yet",
                self.profile.label
            ));
        }
        if self.turn.is_some() {
            return Err("a turn runs".into());
        }
        if self.unheld {
            return Err(format!(
                "{} is not in the mode that keeps this session reading only, so Chord sends it nothing. Turn reading only on again to put it back, or off to go on without it.",
                self.profile.label
            ));
        }
        let content = self.content(text, images)?;
        let combine = self.combine.take().as_deref() == Some(message);
        if self.listed(text) {
            return self
                .open_turn(vec![message.to_string()], content, false)
                .ok_or_else(|| "there is no conversation".into());
        }
        let batch = self.results.take(true, combine);
        self.prompt(vec![message.to_string()], content, batch)
            .ok_or_else(|| "there is no conversation".to_string())
    }

    fn steer(&mut self, message: &str, text: &str, images: &[Image]) -> Result<String, String> {
        if self.awaiting_hold() {
            return Err("waiting for native mode confirmation".into());
        }
        if self.unheld {
            return Err("the agent is outside the required read-only mode".into());
        }
        let prompt = self.content(text, images)?;
        let session = self.session.clone().ok_or("there is no conversation")?;
        if self.turn.is_none() {
            return Err("no turn runs to send the message into".into());
        }
        if self.turn.as_ref().is_some_and(|turn| turn.cancelling) {
            return Err("the turn is being stopped".into());
        }
        match self.profile.busy {
            Busy::Steers => {
                let batch = self.results.take(!self.listed(text), false);
                let mut blocks = prompt;
                blocks.splice(0..0, batch.iter().map(|e| e["commandResult"].clone()));
                let (line, id) = self.rpc.request(
                    "session/prompt",
                    json!({ "sessionId": session, "prompt": blocks }),
                    Sent::Prompt,
                );
                let turn = self.turn.as_mut().expect("the turn");
                turn.harness_command |= text.trim_start().starts_with('/');
                turn.open.insert(id);
                self.results.track(id, batch);
                turn.steered.push((id, message.to_string()));
                Ok(line)
            }
            Busy::Aborts => {
                if self.after_cancel.is_some() {
                    return Err("a message waits for the turn to stop already".into());
                }
                self.after_cancel = Some(message.to_string());
                self.combine = Some(message.to_string());
                Ok(self.interrupt().join("\n"))
            }
        }
    }

    fn ran(
        &mut self,
        command: &str,
        ran: &crate::integrated::Ran,
    ) -> Result<Option<String>, String> {
        if !self.ready || self.session.is_none() {
            return Err("there is no open conversation".into());
        }
        if self.unheld {
            return Err("the agent is outside the required read-only mode".into());
        }
        self.results.push(command, ran)?;
        Ok(None)
    }

    fn recording(&self) -> bool {
        !self.unheld && self.combine.is_none() && self.results.offered()
    }

    fn command_turn(&mut self, next: Option<&str>) -> Option<(String, Vec<Event>)> {
        // The core can have withdrawn the message the agent stopped for.
        if self.turn.is_none() && self.combine.as_deref() != next {
            self.combine = None;
        }
        if !self.recording() || self.turn.is_some() || !self.ready {
            return None;
        }
        let batch = self.results.take(false, true);
        let line = self.prompt(vec![], vec![], batch)?;
        let mut out = Reading::default();
        self.begin(&mut out);
        Some((line, out.events))
    }

    fn before_prompt(&mut self) -> Option<crate::integrated::BeforePrompt> {
        self.results.writing()
    }

    fn command_queue(&self) -> Result<Vec<Value>, String> {
        self.results.carried()
    }

    fn pending_commands(&self) -> bool {
        self.results.pending()
    }

    fn permission_host(
        &mut self,
        projects: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>,
        command: &std::process::Command,
    ) {
        self.projects = projects;
        self.environment = command
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
    }

    fn review_host(
        &mut self,
        host: std::sync::Arc<crate::review_worker::Host>,
        wake: std::sync::mpsc::Sender<Instant>,
        account: Option<String>,
    ) {
        self.desk.get_mut().context = crate::reviewer::automatic::Context {
            route: self.profile.name.into(),
            account,
        };
        self.open_reviews(host, wake);
    }

    fn requested(&mut self, text: &str) {
        self.review_requested(text);
    }

    fn answer_or_refuse_checked(
        &mut self,
        request: &str,
        choice: Choice,
        _message: Option<&str>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<(String, Option<String>), crate::integrated::Unused> {
        if choice == Choice::Allow {
            if let Some(reason) = self.approval_held(request) {
                return Ok((
                    self.permission_line(request, Choice::Deny, commit)?,
                    Some(reason),
                ));
            }
        }
        Ok((self.permission_line(request, choice, commit)?, None))
    }

    fn answer_checked(
        &mut self,
        request: &str,
        choice: Choice,
        _message: Option<&str>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        if choice == Choice::Allow {
            if let Some(reason) = self.approval_held(request) {
                return Err(reason.into());
            }
        }
        self.permission_line(request, choice, commit)
    }

    /// The answers go back by the values the form gave for the labels
    /// picked; none declines it.
    fn reply_checked(
        &mut self,
        request: &str,
        answers: Option<&[Vec<String>]>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        let Some(Asked {
            id,
            asking: Asking::Question { form, questions },
        }) = self.asked.get(request)
        else {
            return Err("the agent is not waiting on that question".into());
        };
        let answer = match answers {
            Some(answers) => form.content(questions, answers)?,
            None => asks::declined(),
        };
        let line = acp_rpc::answer(id, answer);
        commit()?;
        self.asked.remove(request);
        Ok(line)
    }

    fn at_rest(&self) -> bool {
        self.turn.is_none()
    }

    fn control(&mut self, control: &Control) -> Result<Sending, String> {
        let label = self.profile.label;
        match control {
            Control::Interrupt => match (self.session.clone(), &self.turn) {
                (Some(_), Some(_)) => Ok(Sending::Line {
                    line: self.interrupt().join("\n"),
                }),
                _ => Ok(Sending::Local {
                    reply: Value::Null,
                    events: vec![],
                }),
            },
            Control::SendNow | Control::Withdraw(_) => {
                Err(format!("{label} has the message already"))
            }
            Control::Compact { instructions } => self.compact(instructions.as_deref()),
            Control::SetModel(model) => self.change(Setting::Model, model.trim()),
            Control::SetEffort(effort) => self.change(Setting::Effort, effort.trim()),
            Control::SetPolicy(policy) => self.change_policy(Some(*policy), self.reads_only),
            Control::SetMode(_) if self.policy.is_some() => {
                Err("Chord holds the native mode".into())
            }
            Control::SetReadsOnly(on) if self.policy.is_some() => self.change_policy(None, *on),
            Control::SetMode(mode) => self.change_mode(mode.trim()),
            Control::SetReadsOnly(on) => Ok(self.change_reads_only(*on)),
            Control::RewindFiles { .. } | Control::Revert { .. } => {
                Err(format!("{label} cannot go back through Chord"))
            }
            Control::Goal { .. } => Err(format!("{label} runs no goal of its own here")),
            Control::Review { .. } => Err(format!("Chord does not ask {label} to review")),
            Control::McpApp { token, action } => self.embedded.read(token, action),
            Control::SignIn { .. } => Err(format!("{label} signs in to no MCP server here")),
            Control::SetAgentSetting { key, .. } => Err(format!("{label} has no setting {key:?}")),
        }
    }

    fn forget(&mut self, key: &str) {
        if let Ok(id) = key.parse::<i64>() {
            self.rpc.forget(id);
        }
    }

    /// What still waits for the user is answered cancelled first.
    fn closing(&mut self) -> Vec<String> {
        let mut lines = self.cancel_asked();
        self.withdrawn.clear();
        // Shutdown drains the writer in order before closing stdin. No
        // subsequent notification should reassert Plan over the reset.
        if self.policy.is_some() && !self.profile.modeless {
            self.ready = false;
            if self.rpc_waits_on_mode() || self.current_mode() != self.wanted_mode {
                if let Some(target) = self.wanted_mode.clone() {
                    if let Some((line, _)) = self.set(Setting::Mode, &target, Why::HeldBack) {
                        lines.push(line);
                    }
                }
            }
        }
        if let Some(session) = self.session.clone().filter(|_| self.caps.close) {
            let (line, _) = self.rpc.request(
                "session/close",
                json!({ "sessionId": session }),
                Sent::Close,
            );
            lines.push(line);
        }
        lines
    }

    fn skipping(&mut self, bytes: &[u8]) {
        let room = HEAD_KEEP.saturating_sub(self.skipped_head.len());
        self.skipped_head
            .extend_from_slice(&bytes[..bytes.len().min(room)]);
        let bytes = &bytes[bytes.len().saturating_sub(TAIL_KEEP)..];
        let over = (self.skipped_tail.len() + bytes.len()).saturating_sub(TAIL_KEEP);
        self.skipped_tail.drain(..over);
        self.skipped_tail.extend_from_slice(bytes);
    }

    /// A request too long to read is answered as one that cannot be read,
    /// a permission request cancelled, so the agent does not wait on it;
    /// an answer too long to read is taken as an error, so nothing waits
    /// on that either. Its id and method are looked for in the line's head
    /// and in its tail.
    fn skipped(&mut self) -> Reading {
        let mut out = Reading::default();
        let head = String::from_utf8_lossy(&std::mem::take(&mut self.skipped_head)).to_string();
        let tail = std::mem::take(&mut self.skipped_tail);
        let (head_id, head_method) = acp_rpc::head_fields(&head);
        let (tail_id, tail_method) = acp_rpc::tail_fields(&tail);
        match (head_id.or(tail_id), head_method.or(tail_method)) {
            (Some(id), Some(method)) => {
                out.writes.push(match method.as_str() {
                    "session/request_permission" => acp_rpc::answer(&id, asks::cancelled()),
                    "elicitation/create" => acp_rpc::answer(&id, asks::declined()),
                    _ => {
                        acp_rpc::refuse(&id, acp_rpc::INTERNAL_ERROR, "too long for Chord to read")
                    }
                });
            }
            (Some(id), None) => {
                let id = match &id {
                    Value::String(id) => id.parse().ok(),
                    id => id.as_i64(),
                };
                let Some(id) = id else {
                    return out;
                };
                let Some(sent) = self.rpc.forget(id) else {
                    return out;
                };
                let error = RpcError {
                    code: acp_rpc::INTERNAL_ERROR,
                    message: "the agent's answer was too long to read".into(),
                    data: None,
                };
                match sent {
                    Sent::Initialize => self.refused("begin", &error, &mut out),
                    Sent::Open(opening) => self.refused(opening.doing(), &error, &mut out),
                    Sent::Prompt => self.prompt_answered(id, Err(error), &mut out),
                    Sent::Set(setting, why, value) => {
                        self.set_answered(id, (setting, why, value), Err(error), &mut out);
                    }
                    Sent::Close => {}
                }
            }
            _ => {}
        }
        out
    }
}

#[cfg(test)]
#[path = "acp_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "acp_contract.rs"]
mod contract;

#[cfg(all(test, unix))]
#[path = "acp_stand_in.rs"]
pub(crate) mod stand_in;

#[cfg(all(test, unix))]
#[path = "acp_upgrade_check.rs"]
mod upgrade_check;
