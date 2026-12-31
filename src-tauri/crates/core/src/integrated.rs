//! Integrated sessions: an agent run as a process the core talks to in
//! messages, with no terminal, while the window draws the conversation.
//!
//! Everything here is agent-neutral. What an agent's own protocol looks
//! like, the command line that starts it and the lines it reads and writes,
//! sits behind [`Protocol`] and [`Driver`], one of each per agent, kept apart
//! the way the transcript readers are: a line the driver cannot read is
//! skipped, and whatever goes wrong comes out as an [`Event::Error`] and a
//! session that ends, never a panic or a wait without end.
//!
//! A session is a child process with three threads beside it: one writes
//! the lines queued for its stdin, one reads its stdout a line at a time,
//! and one waits for it to end. Every line read goes through the driver,
//! which turns it into [`Event`]s, and through the [`Tracker`], which
//! derives the session's state from those events. Both sit behind one lock,
//! so the events leave in the order the lines came, and a line written by a
//! command is queued under the same lock as the state it changes.
//!
//! Events reach the window through the [`Sink`] as [`INTEGRATED_EVENT`],
//! each carrying the id of the session it belongs to and `seq`, its place
//! among that session's events, counted from 1.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::caller::By;
use crate::taken::{Asks, State, Taken, Vouched};

use crate::api::phone_command_run;
use crate::events::{self, Sink};
use crate::user_command::{self, Decoder, ForAgent, Shell};

/// The one event name every integrated session's news goes out under.
pub const INTEGRATED_EVENT: &str = "integrated_event";

/// The deadlines a session keeps, taken when it starts. The default holds
/// the real values; a test of a deadline starts its sessions with that one
/// short.
#[derive(Clone, Copy, Debug)]
pub struct Deadlines {
    /// How long the agent has to say what it is after it starts. It loads
    /// its MCP servers first, which can take a while over a slow network.
    pub ready: Duration,
    /// How long a line may wait to be taken by the agent before the session
    /// is taken to be stuck. A pipe holds tens of kilobytes, so a line waits
    /// only when the agent has stopped reading.
    pub write: Duration,
    /// How long the agent has to answer a control request: an interrupt, a
    /// model or a permission mode.
    pub control: Duration,
    /// How long a change of settings has in all, however many requests it
    /// takes: less than a call to another machine is given, so that one
    /// answers before the call gives up on it.
    pub configure: Duration,
    /// How long an agent has to name a message handed to it, in a turn's
    /// start or as dropped. Agents that queue messages themselves instead
    /// get two minutes of idle silence before a missing receipt is marked.
    pub handover: Duration,
    /// How long a stopped session has to end once its stdin is closed
    /// before it is asked to end.
    pub stop_grace: Duration,
    /// How long an agent asked to end has before it is killed with its
    /// group.
    pub term_grace: Duration,
    /// How long what the agent left in its process group has, once asked to
    /// end with the agent gone, before it is killed.
    pub group_grace: Duration,
    /// How long a command of the user's may run before it is stopped. One
    /// that runs on, a watch or a server, belongs in a terminal.
    pub command: Duration,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            ready: Duration::from_secs(90),
            write: Duration::from_secs(30),
            control: Duration::from_secs(30),
            configure: Duration::from_secs(45),
            handover: Duration::from_secs(30),
            stop_grace: Duration::from_secs(5),
            term_grace: Duration::from_secs(3),
            group_grace: Duration::from_secs(1),
            command: Duration::from_secs(600),
        }
    }
}

/// How often the waiter looks at the child between kill requests.
const POLL: Duration = Duration::from_millis(50);

/// How long the end of a session waits for the last of its output to be
/// read. Bounded, since a grandchild can hold the pipe open.
const DRAIN: Duration = Duration::from_secs(2);

/// How often, and how far apart, the shell an agent runs a command of the
/// user's in is looked for: it may not have started yet when the agent
/// says it has.
const GROUP_TRIES: u32 = 20;
const GROUP_PAUSE: Duration = Duration::from_millis(100);

/// The tail of stderr kept to explain a session that ended badly.
const STDERR_KEEP: usize = 4096;

/// The longest line read from the agent. The rest of a longer one is
/// skipped, and said to be.
#[cfg(not(test))]
const LINE_KEEP: usize = 8 * 1024 * 1024;
#[cfg(test)]
const LINE_KEEP: usize = 1024 * 1024;

/// How much of the start of a line too long to read its driver is shown,
/// to say whether it does without the line.
const HEAD_KEEP: usize = 512;

/// The most of a tool call's output, and of each string in its input,
/// passed on to the window.
pub(crate) const OUTPUT_KEEP: usize = 64 * 1024;

/// The most of a changed file, a turn's diff, or a tool call's streamed
/// input or output, passed on to the window.
pub(crate) const CONTENT_KEEP: usize = 256 * 1024;

/// The most of a command's output kept for the window.
#[cfg(not(test))]
const COMMAND_KEEP: usize = 1024 * 1024;
#[cfg(test)]
const COMMAND_KEEP: usize = 64;

/// How much of a session's news may wait for a slow window or connection
/// before streamed pieces are left out of it.
#[cfg(not(test))]
const OUTBOX_PIECES: usize = 1024;
#[cfg(test)]
const OUTBOX_PIECES: usize = 16;

/// How much may wait before the agent's lines are no longer read, which in
/// time stops the agent itself as it waits to write.
#[cfg(not(test))]
const OUTBOX_FULL: usize = 4096;
#[cfg(test)]
const OUTBOX_FULL: usize = 64;

/// A session's news. Every event names the session it belongs to by `id`
/// beside the fields listed here, and its kind by `type`.
///
/// Text, thinking, tool calls, plans and requests carry `parent`: the id of
/// the tool call that started the subagent they belong to, or null in the
/// main conversation. A subagent's messages are tied to the call that
/// started it that way.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    McpApp {
        title: Option<String>,
        tool: String,
        auto_open: bool,
        call: String,
        token: String,
        server: String,
    },
    /// The agent is up. Sent once, before anything else the agent says.
    /// `sessionId` is the agent's id for the conversation, the one resuming
    /// takes, whatever the start said. `model`, `mode` and `effort` are
    /// what the session runs on as far as
    /// is known yet, and `configured` follows when any changes. `models`,
    /// `modes` and `efforts` are what the agent offers to switch to, the
    /// efforts being those of the model it runs on; `commands` are the
    /// slash commands and skills it takes in a message, as far as it has
    /// said which is which, and `commands` follows when that changes.
    Ready {
        session_id: String,
        model: Option<String>,
        mode: Option<String>,
        effort: Option<String>,
        version: Option<String>,
        models: Vec<ModelInfo>,
        modes: Vec<ModeInfo>,
        efforts: Vec<String>,
        commands: Vec<CommandInfo>,
        /// The model a session given none runs on, where the user's own
        /// configuration names one.
        #[serde(skip_serializing_if = "Option::is_none")]
        default_model: Option<String>,
    },
    /// The model, the mode or the effort changed, or became known. All
    /// are given as they now are, with the efforts the model now on takes.
    Configured {
        model: Option<String>,
        mode: Option<String>,
        effort: Option<String>,
        efforts: Vec<String>,
    },
    /// The agent's own settings, each as it now stands, sent after ready
    /// and whenever any changes. An agent with none sends none.
    AgentSettings { settings: Vec<AgentSetting> },
    ConversationPolicy {
        policy: crate::conversation_policy::State,
    },
    /// Whether the session reads only changed: while `on`, the agent's
    /// edits of files are refused, and a command it runs is the mode's to
    /// allow.
    ReadsOnly { on: bool },
    /// The slash commands and skills changed, or the agent said more of
    /// which is which. All of them, as they now are.
    Commands { commands: Vec<CommandInfo> },
    /// The user named the conversation through the agent, by its own
    /// command for it: `title` is the name.
    Titled { title: String },
    /// The agent gave the conversation a title of its own. A name the user
    /// gave wins over it.
    AgentTitled { title: String },
    /// Where a message the window sent stands, between `send` and the turn
    /// that answers it: `sent` when it went to the agent with nothing ahead
    /// of it, `queued` while it waits behind a turn already running,
    /// `taken` when the running turn took it in, `dropped`, with `error`,
    /// when it will not be answered at all, and `withdrawn` when the user
    /// took it back before the agent took it. The first event for a
    /// message, `sent` or `queued`, carries its `text` and `images` as they
    /// were sent, so that any window can draw it; the others carry neither.
    Message {
        /// The source of the input, even when its display identity is unverified.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<Author>,
        /// Absent for older records, null for a known user message, or its author.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender: Option<Option<MessageSender>>,
        message: String,
        state: MessageState,
        error: Option<String>,
        text: Option<String>,
        images: Vec<Image>,
        /// The message is a command about the session's goal, which the
        /// window draws as a goal line rather than as a message of the
        /// user's. Left out when it is not.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        goal: bool,
        /// The client that sent the message, on its first event, or that
        /// took it back, on `withdrawn`, where a client of a daemon did.
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<By>,
        /// When a phone's message was written, in milliseconds, where the
        /// phone said. The words never hold what the agent is told of it.
        #[serde(skip_serializing_if = "Option::is_none")]
        written: Option<u64>,
        /// Why a `queued` message waits on this machine and is not with the
        /// agent, where it does.
        #[serde(skip_serializing_if = "Option::is_none")]
        waits: Option<crate::taken::Waits>,
    },
    /// Where a command of the user's stands: a line typed with a leading
    /// `!`, run in the session's folder, whose output the agent takes as
    /// context without a turn. `command` is the id the window chose for
    /// it and `text` the command itself, without the `!`. It is `queued`
    /// while it waits behind a turn or another command, `running`, and
    /// then `done` once it exited, with its `exitCode`, `stopped` when the
    /// user stopped it, `timedOut` when it ran too long, `failed`, with
    /// `error`, when it could not run, `withdrawn` when the user took it
    /// back before it ran and `dropped` when the session ended first. The
    /// last carries its `output`, stdout and stderr as they came, cut
    /// short past a limit, which `truncated` says.
    Command {
        command: String,
        state: CommandState,
        text: String,
        exit_code: Option<i32>,
        output: Option<String>,
        truncated: bool,
        error: Option<String>,
    },
    /// The next piece of a running command's output. Pieces stop coming
    /// past a limit; the output the command ends with holds all that was
    /// kept.
    CommandOutput { command: String, delta: String },
    /// The agent began a turn. `messages` are the ids of the messages it
    /// answers, as the window chose them; several sent while the last turn
    /// ran may be answered by one. Empty for a turn the agent began by
    /// itself, after background work it had started finished.
    TurnStarted { messages: Vec<String> },
    /// The turn ended. `error` says why one that failed did. `durationMs`
    /// and `usage` are the turn's own; `totalCostUsd` is the running total
    /// the agent reports for its whole process so far, turns it began by
    /// itself and compaction included, not the turn's cost.
    TurnEnded {
        outcome: Outcome,
        error: Option<String>,
        total_cost_usd: Option<f64>,
        duration_ms: Option<u64>,
        usage: Option<Usage>,
        /// The session's activity once the turn ended, which Chord's goal
        /// loop names when it sends the session on after this turn; set
        /// by the core as the turn's end is taken in, never by the agent.
        #[serde(skip_serializing_if = "Option::is_none")]
        activity: Option<u64>,
    },
    /// Text from the agent, by block. While it streams `done` is false and
    /// `text` is the piece that just came; once the block is complete
    /// `done` is true and `text` is the whole of it.
    Text {
        /// Only a source that identifies a model reply can opt in. Wire text
        /// never carries permission to offer a command.
        #[serde(skip)]
        may_offer_command: bool,
        /// The harness confirms the reply ended normally, even without
        /// an explicit delimiter at the end of the last code block.
        #[serde(skip)]
        complete_reply: bool,
        block: String,
        parent: Option<String>,
        text: String,
        done: bool,
    },
    /// The agent's thinking, where it shows it, the same way as text.
    Thinking {
        block: String,
        parent: Option<String>,
        text: String,
        done: bool,
    },
    /// A reviewer is asked about the call's command, and has not answered
    /// at once. The call's decision or its card ends it, or else
    /// [`Event::PermissionChecked`].
    PermissionChecking { call: String },
    /// No reviewer is asked about the call any more, and nothing was decided.
    PermissionChecked { call: String },
    PermissionDecision {
        mode_label: &'static str,
        call: String,
        decision: crate::conversation_policy::Decision,
    },
    /// The agent began a tool call. `name` is the agent's own name for the
    /// tool; `kind` what sort of tool it is, for a window that draws each
    /// sort its own way.
    ToolStarted {
        call: String,
        parent: Option<String>,
        name: String,
        kind: ToolKind,
    },
    /// A tool call's input, in the agent's own shape. While it streams
    /// `delta` is the next piece of its JSON text; once complete, `input`
    /// is the whole of it. Pieces stop coming past a limit, and
    /// `truncated` says a string in the whole input was cut short.
    ToolInput {
        call: String,
        parent: Option<String>,
        delta: Option<String>,
        input: Option<Value>,
        truncated: bool,
    },
    /// The next piece of a running tool call's output, for an agent that
    /// streams it. Pieces stop coming past a limit; the output it finishes
    /// with says what it was.
    ToolOutput {
        call: String,
        parent: Option<String>,
        delta: String,
    },
    /// A tool call finished. `output` is its result as text, `truncated`
    /// when it was cut short; `changes` the files it created, updated,
    /// deleted or moved. A call the turn ended without finishing finishes
    /// as an error with no output.
    ToolFinished {
        call: String,
        parent: Option<String>,
        output: String,
        error: bool,
        truncated: bool,
        changes: Vec<FileChange>,
    },
    /// The agent's plan for the work, whole each time it changes: `text`
    /// where it wrote one out, `steps` where it keeps a list. `call` is
    /// the tool call that carried it, when one did.
    Plan {
        call: Option<String>,
        parent: Option<String>,
        text: Option<String>,
        steps: Vec<PlanStep>,
    },
    /// Everything the turn has changed so far, as one unified diff, for an
    /// agent that keeps one; `truncated` when it was cut short.
    TurnDiff { diff: String, truncated: bool },
    /// The agent asks to use a tool. `request` is what the answer names;
    /// `call` the tool call it is for; `path` the file or directory that
    /// made it ask, when there is one; `choices` the answers it takes, each
    /// with what it remembers. `truncated` says a string in `input` was
    /// cut short; the answer carries the whole input back regardless.
    /// `reads_only` says the session reads only and the tool is one that
    /// reading only puts to the user, so that allowing it may let the
    /// session change something. `tool` is the name the window shows;
    /// `requested` the name as the agent made it, where that differs.
    /// `page` is a web address an MCP server asks the user to open, the
    /// server being `tool`: allowing opens it and lets the server go on.
    /// `before_restart` marks a request an earlier run of the conversation
    /// made and the restart cut off: no harness waits on it, so its answer
    /// goes to the agent as the user's message, and an allow lets the
    /// agent make the same call again without asking. `mark` is of this one
    /// time the request is put, for an answer that comes later to name.
    PermissionAsked {
        #[serde(skip_serializing_if = "Option::is_none")]
        review: Option<Box<crate::conversation_policy::Review>>,
        request: String,
        call: Option<String>,
        parent: Option<String>,
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        requested: Option<String>,
        input: Value,
        truncated: bool,
        description: Option<String>,
        path: Option<String>,
        reads_only: bool,
        choices: Vec<Offer>,
        #[serde(skip_serializing_if = "Option::is_none")]
        page: Option<String>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        before_restart: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
    },
    /// The agent asks the user something, answered with `reply`: each
    /// question with options to pick from, and, where it says so, room for
    /// an answer of the user's own. `before_restart` marks a question an
    /// earlier run of the conversation asked and the restart cut off, whose
    /// answer goes to the agent as the user's message naming it.
    QuestionAsked {
        request: String,
        call: Option<String>,
        parent: Option<String>,
        questions: Vec<Question>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        before_restart: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        mark: Option<String>,
    },
    /// A permission request or a question was answered, from this window
    /// or another: with `choice` for a permission, and for a question with
    /// `allow` and the `answers`, or `deny` with none when it was declined.
    /// The answer to a secret question is left out, as null in its place.
    /// `message` is what went to the agent with a denial. `in_chat` names
    /// the user's message that settled a question in place of an answer,
    /// or a page offered to open, which is then `deny`.
    Answered {
        request: String,
        choice: Choice,
        answers: Option<Vec<Option<Vec<String>>>>,
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        in_chat: Option<String>,
        /// The client that answered, where a client of a daemon did.
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<By>,
    },
    /// The agent no longer waits for an answer to a permission request or
    /// a question: the turn was interrupted, or the session ended.
    Withdrawn { request: String },
    /// A subagent or a background task started. `call` is the tool call
    /// that started it, which its messages name as their parent.
    /// `ambient` marks housekeeping the agent does on its own account:
    /// it never keeps the session working, and a window may leave it out
    /// of the conversation.
    /// `role` is a subagent's kind as its agent names it, where the agent
    /// says it apart from the call that started it, and `nickname` the
    /// name its agent gave it, where it gives one.
    /// `thread` is the conversation of its own a subagent works in, where
    /// it has one: each run of work in it is a task of its own, under the
    /// call that set it working, and the first run's task is the thread.
    TaskStarted {
        task: String,
        call: Option<String>,
        kind: TaskKind,
        description: Option<String>,
        prompt: Option<String>,
        background: bool,
        ambient: bool,
        role: Option<String>,
        nickname: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        thread: Option<String>,
    },
    /// A task is still at work. `tool` is the last tool it used, and
    /// `role` and `nickname` its kind and name where the agent has only
    /// now said them.
    TaskProgress {
        task: String,
        call: Option<String>,
        tool: Option<String>,
        description: Option<String>,
        role: Option<String>,
        nickname: Option<String>,
    },
    /// A task ended, with how and the agent's summary of it. `reports`
    /// says the agent reports it in a turn of its own, which it begins by
    /// itself once no turn runs: the session stays working until then.
    TaskFinished {
        task: String,
        call: Option<String>,
        status: TaskStatus,
        summary: Option<String>,
        reports: bool,
    },
    /// The agent began compacting the conversation.
    Compacting,
    /// The agent began reviewing code in the running turn: `target` is
    /// what it reviews, in its own words.
    ReviewStarted { target: String },
    /// The review the running turn made, as the agent wrote it. It comes
    /// just before the end of a turn that was done, and for no other.
    Reviewed { review: String },
    /// The conversation was compacted, asked for or because it was full,
    /// where the agent says which.
    Compacted {
        reason: Option<CompactReason>,
        tokens_before: Option<u64>,
        tokens_after: Option<u64>,
    },
    /// Compacting failed and the conversation is as it was, with why where
    /// the agent says.
    CompactFailed { error: Option<String> },
    /// How much of the model's context window the conversation takes, in
    /// tokens, and how big the window is, where the agent reports either.
    /// Sent when either changes.
    Context {
        used: Option<u64>,
        size: Option<u64>,
    },
    /// The usage limits of the account the session runs under, whole, as
    /// the agent last reported them: each window with how much of it is
    /// used, and the plan where the agent names it. `agent` is the agent's
    /// id, as a start names it; the account is the session's own. Sent when
    /// the agent answers a read of them, and when what it pushes changes
    /// them. A read gives every window and the plan, and a push moves only
    /// the windows it names: `readAt` is when the last read the agent
    /// answered was taken, null before one, and `takenAt` when a figure
    /// last moved, so every figure was taken between the two. Both are in
    /// seconds since the epoch.
    Limits {
        agent: String,
        plan: Option<String>,
        windows: Vec<LimitWindow>,
        read_at: Option<u64>,
        taken_at: u64,
    },
    /// What an agent that runs goals of its own has of the conversation's
    /// goal, as it told it on a change and on a resume; None where it has
    /// none. `conversation` is the agent's id for the conversation, and
    /// `order` numbers it among the agent's goal reports and answers in
    /// the order they were read. The core keeps it with the goal and tells
    /// the window of the goal, not of this.
    GoalReport {
        conversation: String,
        goal: Option<crate::goals::Heard>,
        order: u64,
    },
    /// The turn that ends next was refused by the account's own usage
    /// limit, as the agent itself names the refusal, and by nothing else:
    /// a turn the user stopped, one that failed for any other reason and
    /// one that finished send none. `window` is the window that was used
    /// up, null where it is none of those told apart here, a spend cap
    /// among them; `resetsAt` is when it starts over, in seconds since
    /// the epoch, where the agent says. Sent just before the turn's end.
    LimitReached {
        window: Option<LimitKind>,
        resets_at: Option<u64>,
    },
    /// Something the agent says that is neither an error nor part of a
    /// turn: that it fell back to another model, that its instructions are
    /// long, that something it uses is going away.
    Notice {
        level: NoticeLevel,
        message: String,
        /// Stable across replay so a window can remember dismissing this outage.
        #[serde(skip_serializing_if = "Option::is_none")]
        reviewer_outage: Option<String>,
    },
    /// An MCP server the agent uses needs the user to sign in to it again,
    /// which the window offers: `needed` until it is asked for with
    /// [`Control::SignIn`], `signingIn` while its page is out in the
    /// browser, then `done`, or `failed` with the agent's `error`. Each
    /// tells where signing in to `server` stands now. `login` is the
    /// command that signs in from a terminal on the machine the agent
    /// runs on, for a window that cannot open the page there.
    McpSignIn {
        server: String,
        state: SignInState,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        login: Option<String>,
    },
    /// A request to the agent's model failed and the agent will try again
    /// by itself: the turn goes on. `attempt` of `attempts`, where told.
    Retrying {
        message: String,
        attempt: Option<u64>,
        attempts: Option<u64>,
    },
    /// What the session is doing changed. Sent on every change, so the last
    /// one is the session's state.
    State { state: SessionState },
    /// Streamed pieces of text, thinking, or a tool call's input or
    /// output were left out, `pieces` of them, because the window or the
    /// connection to it fell behind. The whole that follows each holds
    /// all of it.
    Skipped { pieces: u64 },
    /// Something went wrong that the window should say.
    Error { kind: ErrorKind, message: String },
    /// The process is gone. Nothing follows it. `by` is the client that
    /// stopped the session, where a client of a daemon did.
    Ended {
        code: Option<i32>,
        clean: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<By>,
    },
    /// What the agent said of the session's goal, drawn as a goal line in
    /// place of the lines that carried it. `command` is the message of a
    /// goal command it answers; `setting` counts the goals the agent set in
    /// the session, its record's included, and names the one it says this
    /// of.
    Goal {
        said: crate::goals::GoalSaid,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        command: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none", default)]
        setting: Option<u64>,
    },
    /// The session went back to before `message`, a message of the user's:
    /// with `conversation`, the message and everything after it left the
    /// conversation; `files` are those put back as they were before it,
    /// none where only the conversation went back. Told on the session that
    /// goes on, after its `ready` where it was started again.
    Rewound {
        message: String,
        /// The original sender's id where the cut took back a briefing.
        #[serde(skip_serializing_if = "Option::is_none")]
        briefing_returned: Option<String>,
        conversation: bool,
        files: Vec<String>,
        /// The client that took the session back, where a client of a
        /// daemon did.
        #[serde(skip_serializing_if = "Option::is_none")]
        by: Option<By>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    /// What a model change takes.
    pub value: String,
    pub name: Option<String>,
    pub description: Option<String>,
    /// The efforts it takes, none for a model that takes no effort, from
    /// the least to the most where the agent lists them so.
    pub efforts: Vec<String>,
    /// What each effort does, in the agent's words, for those it words.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub effort_descriptions: BTreeMap<String, String>,
    /// The model it stands for, where the agent says, as Claude Code does
    /// for an alias and for its default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    /// The agent marks it as its default in the list, whatever the user's
    /// configuration names.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
}

/// A mode the session can run in: how much the agent may do without asking.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeInfo {
    /// What a mode change takes.
    pub value: String,
    pub name: String,
    pub description: Option<String>,
}

impl From<&crate::adapter::PermissionMode> for ModeInfo {
    fn from(mode: &crate::adapter::PermissionMode) -> Self {
        ModeInfo {
            value: mode.id.to_string(),
            name: mode.label.to_string(),
            description: mode.description.as_deref().map(str::to_string),
        }
    }
}

/// A setting of the agent's own beyond the model, the mode and the effort,
/// such as Codex's speed. `value` is what the session is set to and
/// `default` what the agent runs on when nothing sets it, so a setting
/// shows while the two differ. `chosen` is the value the session was given,
/// where the start or the user gave one, and `unchosen` what a session
/// given none runs on, which the user's configuration may move from the
/// default. `held` says why the value does not apply now, where it
/// does not, and nothing of it reaches the agent meanwhile. `later` says
/// when a value set now applies, where that is not the next message.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSetting {
    pub key: String,
    pub name: String,
    pub value: String,
    pub default: String,
    pub unchosen: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chosen: Option<String>,
    pub choices: Vec<ModeInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub later: Option<String>,
}

/// The agent's own settings a session was given, by key, those the start or
/// the user chose alone. One chosen at its default is among them: the agent
/// may keep an earlier value with the conversation.
pub type AgentValues = BTreeMap<String, String>;

/// No settings of the agent's own, for a start that names none.
pub static NO_AGENT_SETTINGS: AgentValues = AgentValues::new();

/// The values of `settings` that were chosen for the session, rather than
/// read from the user's configuration.
pub fn chosen_values(settings: &[AgentSetting]) -> AgentValues {
    settings
        .iter()
        .filter_map(|setting| Some((setting.key.clone(), setting.chosen.clone()?)))
        .collect()
}

/// How many of the agent's own settings a start or a change may name, and
/// how long a key or a value may be.
pub const MOST_AGENT_SETTINGS: usize = 16;
pub const LONGEST_AGENT_SETTING: usize = 64;

/// Whether `values` are a start's or a change's to give: a few short keys
/// and values of letters, digits and a little punctuation.
pub fn agent_values_ok(values: &AgentValues) -> Result<(), String> {
    let line = |text: &str| {
        !text.is_empty()
            && text.len() <= LONGEST_AGENT_SETTING
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if values.len() > MOST_AGENT_SETTINGS {
        return Err(format!(
            "an agent takes {MOST_AGENT_SETTINGS} settings of its own at most"
        ));
    }
    match values
        .iter()
        .find(|(key, value)| !line(key) || !line(value))
    {
        Some((key, _)) => Err(format!("{key:?} is not a setting an agent takes")),
        None => Ok(()),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    /// Without the slash.
    pub name: String,
    /// Other names, without the slash, that the agent takes as this one.
    /// Left out when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub description: Option<String>,
    /// What the command takes after its name, for a placeholder.
    pub hint: Option<String>,
    /// A skill rather than a command, as far as the agent has said.
    pub skill: bool,
    /// The agent's own, rather than the user's, a project's or a plugin's.
    pub builtin: bool,
    /// Where one that is not the agent's own comes from, in the agent's
    /// words: a project, the user, a plugin's name.
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageState {
    Sent,
    Queued,
    Taken,
    Dropped,
    Withdrawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandState {
    Queued,
    Running,
    Done,
    Stopped,
    TimedOut,
    Failed,
    Withdrawn,
    Dropped,
}

impl CommandState {
    /// Whether the command is over.
    pub fn over(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Done,
    Interrupted,
    Failed,
}

/// The tokens a turn took. `inputTokens` are all the model read, cached
/// or not, and `cachedTokens` how many of them came from a cache;
/// `outputTokens` are all it wrote, its reasoning among them, and
/// `reasoningTokens` how many of them were reasoning.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
}

/// Why the conversation was compacted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CompactReason {
    /// The user or the window asked for it.
    Asked,
    /// The context window was full.
    Full,
}

/// One window of an account's usage limits. `model` names the model a
/// `weeklyScoped` window counts alone; `percent` is how much of the window
/// is used, 0 to 100; `resetsAt` when it starts over, in seconds since the
/// epoch, where the agent says; `severity` how near its end the agent
/// reads it, where it gives a reading.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    pub kind: LimitKind,
    pub model: Option<String>,
    pub percent: f64,
    pub resets_at: Option<u64>,
    pub severity: Option<LimitSeverity>,
}

/// Which window a limit counts over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitKind {
    /// The five hours a session of work is metered over.
    Session,
    /// The week, over every model.
    Weekly,
    /// The week, for one model alone.
    WeeklyScoped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitSeverity {
    Normal,
    /// Near the end of the window.
    Warning,
    /// At the end of the window, or past it.
    Reached,
}

/// How long a read of the limits stands for. Apart from the read made once
/// the agent is ready, one is asked after a turn only once the last one
/// asked is this old, since what the agent pushes during a turn moves the
/// session window and the week in between. A read the agent never answers
/// holds back none for longer than this.
pub(crate) const LIMITS_AGE: Duration = Duration::from_secs(5 * 60);

/// The most windows a limits event carries, and the longest model name it
/// gives, in bytes.
const LIMIT_WINDOWS: usize = 8;
const MODEL_KEEP: usize = 64;

/// Whether a read of the limits is due, given when the last one was asked.
pub(crate) fn limits_due(asked: Option<Instant>) -> bool {
    asked.is_none_or(|asked| asked.elapsed() >= LIMITS_AGE)
}

/// Windows as a limits event may carry them: in the order of their kinds,
/// one of each kind and model, the first the agent gave, with a model's
/// name cut short, and no more than [`LIMIT_WINDOWS`] of them.
pub(crate) fn kept_windows(windows: impl IntoIterator<Item = LimitWindow>) -> Vec<LimitWindow> {
    let mut kept: Vec<LimitWindow> = Vec::new();
    for mut window in windows {
        if let Some(model) = &mut window.model {
            cut(model, MODEL_KEEP);
        }
        if !kept
            .iter()
            .any(|known| known.kind == window.kind && known.model == window.model)
        {
            kept.push(window);
        }
    }
    kept.sort_by_key(|window| window.kind);
    kept.truncate(LIMIT_WINDOWS);
    kept
}

/// The time now, in seconds since the epoch, for limit figures taken now.
pub(crate) fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default()
}

/// The time now, in milliseconds since the epoch.
pub(crate) fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

/// A percent the agent gave, held to 0 to 100. None for one that is not a
/// number.
pub(crate) fn percent(value: f64) -> Option<f64> {
    value.is_finite().then(|| value.clamp(0.0, 100.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    Info,
    Warning,
}

/// Where signing in to an MCP server stands, as [`Event::McpSignIn`] tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignInState {
    Needed,
    SigningIn,
    Done,
    Failed,
}

/// What sort of tool a call is, whatever the agent calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    /// Runs a shell command.
    Command,
    /// Creates, changes or deletes files.
    Edit,
    /// Reads a file.
    Read,
    /// Looks for files or for text in them.
    Search,
    /// Reads from the web.
    Web,
    /// A tool of an MCP server.
    Mcp,
    /// Starts a subagent.
    Agent,
    /// Acts on subagents the agent started: its input says the act in
    /// `act`, names the subagents' threads in `subagents`, and holds any
    /// message in `prompt`. The acts are `wait` on them, `message` them,
    /// give them a `followup` task, `interrupt` their work, `stop` them for
    /// good, `resume` one that was stopped, and `list` them, which names
    /// none.
    Subagents,
    Other,
}

/// A file a tool call changed. `create` comes with the new file's
/// `content`; `update` with `hunks` saying what changed; `delete` with
/// neither; `move` with `to`, where it went, and hunks if it changed too.
/// `truncated` says the content or the hunks were cut short.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub kind: ChangeKind,
    pub to: Option<String>,
    pub hunks: Vec<Hunk>,
    pub content: Option<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Create,
    Update,
    Delete,
    Move,
}

/// A hunk of a unified diff: each line starts with `+`, `-` or a space.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub text: String,
    pub status: StepStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Pending,
    Active,
    Done,
}

/// One thing the agent asks the user. `header` is a short label for it;
/// `multiple` whether more than one option may be picked; `secret` whether
/// the answer is one not to show, such as a password, which no window is
/// told; `other` whether the user may answer in words of their own rather
/// than with an option; `optional` whether it may be sent with no answer at
/// all, which goes back as an empty list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub header: Option<String>,
    pub question: String,
    pub options: Vec<QuestionOption>,
    pub multiple: bool,
    pub secret: bool,
    pub other: bool,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    /// A subagent: the agent's own helper, with a conversation of its own.
    Agent,
    /// A shell command run in the background.
    Shell,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    Completed,
    Failed,
    /// Stopped by the user or the agent before it was done.
    Stopped,
    /// Ended without a word of how, by the time the agent's turn or its
    /// work as a whole was over. No report of it follows.
    Lost,
}

/// What a session is doing, for the sessions pane's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    /// A turn runs, a message waits for one, the conversation is being
    /// compacted, or a subagent the agent started is still at work.
    Working,
    /// The agent waits for an answer to a permission request or a question.
    Asking,
    /// Nothing runs: the agent waits for the user.
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    /// The account the session runs under is not signed in. The user signs
    /// in with the agent's own command, in a terminal.
    NotLoggedIn,
    /// The agent reported an error of its own, from its API or a tool.
    Agent,
    /// The agent did not answer as expected, or not in time.
    Protocol,
    /// The process could not be talked to, or ended when it should not have.
    Process,
}

/// An answer to a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    /// This call only.
    Allow,
    /// This call, and what the offer remembers for as long as the session
    /// lives.
    AllowSession,
    /// This call, and what the offer remembers from now on, where the offer
    /// says.
    AllowAlways,
    /// Not this call; the turn goes on, and the agent is told, with the
    /// user's message where the offer takes one.
    Deny,
    /// Not this call, and the turn stops.
    Cancel,
}

/// One answer a permission request takes. `remembers` says, in words the
/// window can show, what the choice keeps beyond this call; a choice with
/// nothing precise to remember is not offered. `message` is whether the
/// choice carries a message from the user to the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub choice: Choice,
    pub remembers: Option<String>,
    pub message: bool,
}

impl Offer {
    /// What is remembered, where the agent did not say which command.
    pub(crate) const THIS_COMMAND: &'static str = "this command for the rest of this session";
    /// What is remembered, where the agent did not say which files.
    pub(crate) const THESE_FILES: &'static str =
        "changes to these files for the rest of this session";
    /// What closes the words of an offer whose scope is the agent's own
    /// to know, under a name it gave.
    pub(crate) const AGENT_KEEPS: &'static str = " keeps it";

    /// Whether the words of an offer name all it remembers, so that two
    /// offers with the same words remember the same.
    fn names_what(remembers: &str) -> bool {
        remembers != Self::THIS_COMMAND
            && remembers != Self::THESE_FILES
            && !remembers.ends_with(Self::AGENT_KEEPS)
    }
}

/// The media types agents take an image in.
pub(crate) const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

/// An image attached to a message: base64 data and its media type. An
/// image of a history read with its images apart has no data and a `ref`
/// in its place, which [`History::image`] finds it by in the same history
/// read again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub media_type: String,
    pub data: String,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub picture: Option<crate::history_picture::Picture>,
}

/// What starting a session hands back: the id the window addresses it by,
/// and the conversation's id where the workbench knows it at the start,
/// the one it chose or the one it resumes. For an agent that makes its own
/// id there is none yet; `ready` carries the agent's id either way, and
/// that is the one resuming takes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub briefing: Option<crate::briefings::Briefing>,
    pub id: String,
    pub session_id: Option<String>,
    /// Where the session was started to compact, where the core knows.
    #[serde(flatten)]
    pub compaction: Option<Compaction>,
    /// Why a lead started again with its team leads none, where it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub led_none: Option<LedNone>,
    /// For a fork, where it was forked from, as the core keeps it until
    /// something is said in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork: Option<crate::api::UnsaidFork>,
    /// For a fork nothing was said in, started again, why it could not be
    /// made again, where it could not: the session then goes on as a fresh
    /// conversation, a fork of nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unforked: Option<String>,
}

/// Why a lead started again with the team its row says leads none: the
/// team is no longer in use, no run of it is kept, or agents and teams are
/// switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LedNone {
    Gone,
    NotKept,
    Off,
}

/// Where a session was started to compact: the context, in tokens, its
/// agent was given, or None for none, and whether the user's own figure
/// for the agent wins over any given, so a start again changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compaction {
    pub compact_at: Option<u64>,
    pub compacts_as_set: bool,
}

/// Who authored a message, independently of the computer that sent it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MessageSender {
    Plugin { name: String },
    Chord,
    Session { token: String, name: String },
}

/// Who supplied a message. This carries no identity or authority to act.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Author {
    User,
    Chord,
    Session,
}

impl Author {
    pub(crate) fn of(sender: Option<&MessageSender>) -> Self {
        match sender {
            None => Self::User,
            Some(MessageSender::Session { .. }) => Self::Session,
            Some(MessageSender::Plugin { .. } | MessageSender::Chord) => Self::Chord,
        }
    }
}

impl MessageSender {
    /// Remote clients cannot claim an author on the session's computer.
    pub fn trusted(self) -> Option<Self> {
        if crate::caller::current().is_some() {
            return None;
        }
        Some(self.clean())
    }

    /// Unknown or malformed metadata is absent, independently of message delivery.
    pub fn read(value: Option<serde_json::Value>) -> Option<Self> {
        value.and_then(|value| serde_json::from_value::<Self>(value).ok())
    }

    /// Applies the display-name rules to both incoming and stored authors.
    pub(crate) fn clean(self) -> Self {
        let plain = |text: String| {
            text.chars()
                .filter(|c| !c.is_control() && !sender_hidden(*c))
                .take(100)
                .collect::<String>()
        };
        match self {
            Self::Plugin { name } => Self::Plugin { name: plain(name) },
            Self::Session { token, name } => Self::Session {
                token: plain(token),
                name: plain(name),
            },
            Self::Chord => Self::Chord,
        }
    }
}

fn sender_hidden(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

impl Event {
    /// Where a message stands after it was sent, with nothing of what it
    /// said.
    pub fn message(message: &str, state: MessageState, error: Option<String>) -> Self {
        Event::Message {
            author: None,
            sender: None,
            message: message.to_string(),
            state,
            error,
            text: None,
            images: vec![],
            goal: false,
            by: None,
            written: None,
            waits: None,
        }
    }

    /// A command's event, with no output, exit code or error.
    pub fn command(command: &str, state: CommandState, text: &str) -> Self {
        Event::Command {
            command: command.to_string(),
            state,
            text: text.to_string(),
            exit_code: None,
            output: None,
            truncated: false,
            error: None,
        }
    }
}

/// The first turn that asked, even when a later turn changes the line.
/// A question addressed to a starter has no user notification to track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnQuestion {
    pub id: Option<i64>,
    pub line: chord_link::wait_line::WaitLine,
}

/// An event, with the session it belongs to and its place among that
/// session's events, as it goes out.
#[derive(Serialize)]
struct Payload<'a> {
    #[serde(rename = "settlesQuestion", skip_serializing_if = "Option::is_none")]
    settles: Option<bool>,
    #[serde(rename = "needsUser", skip_serializing_if = "Option::is_none")]
    needs_user: Option<TurnQuestion>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    stopped: bool,
    id: &'a str,
    seq: u64,
    #[serde(flatten)]
    event: &'a Event,
}

/// What an agent needs to be started as an integrated session.
pub struct Launch<'a> {
    pub policy: Option<crate::conversation_policy::Selection>,
    /// The registry snapshot this launch keeps for its adapters.
    pub registry: &'a crate::adapter::Registry,
    /// Where it runs.
    pub project: &'a Path,
    /// The captured login-shell environment.
    pub env: &'a HashMap<String, String>,
    /// The conversation's id: a fresh one the workbench chose, or the one
    /// to resume. None for a fresh conversation of an agent that makes its
    /// own id.
    pub session: Option<&'a str>,
    /// The token the workbench chose for the session, which the agent's
    /// hooks and the tool server attached to it are given, so every call
    /// they make names the session.
    pub token: Option<&'a str>,
    pub resume: bool,
    pub model: Option<&'a str>,
    pub mode: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// The account's configuration directory, expanded. The agent's own
    /// when None.
    pub config_dir: Option<&'a Path>,
    /// The workbench's tool server, attached to this session alone.
    pub tool_server: Option<&'a Path>,
    /// Whether the session directs the others.
    pub orchestrator: bool,
    /// What a session that follows a workflow is told: the workflow's
    /// instructions, added to what the agent tells itself, from the first
    /// turn and on every resume.
    pub instructions: Option<&'a str>,
    /// Whether the agent's own ways of handing work to agents the user
    /// cannot see are taken away, so that the workbench's start tool is the
    /// one way the session delegates.
    pub start_only: bool,
    /// For a resumed conversation, the entry of the agent's record it goes
    /// on from, leaving out everything after it; from its newest when None.
    /// For a fork, the point of the conversation forked that the fork goes
    /// on from, in the harness's own terms: an entry of its record, or the
    /// last turn it keeps.
    pub resume_at: Option<&'a str>,
    /// The conversation this one is a fork of: the session starts a new
    /// conversation that goes on from it, as far as `resume_at` where given,
    /// and leaves it as it was. `session` is then the fork's own id, for an
    /// agent that takes one.
    pub fork: Option<&'a str>,
    /// Whether the session starts reading only: the agent's own tools that
    /// change files are refused.
    pub reads_only: bool,
    /// The core's home, where a team's run the session leads or is in is
    /// kept, so the agent's hooks hold what the run's gates hold. None
    /// where there is none.
    pub home: Option<&'a Path>,
    /// What the start gives this harness alone, as its adapter made it.
    pub start: &'a crate::adapter::Start,
    /// The agent's own settings to start on, by key, for an agent that has
    /// any; one it does not know or cannot apply is left out.
    pub agent: &'a AgentValues,
}

impl Launch<'_> {
    /// A paused run can resume while the process is alive.
    pub(crate) fn run_home(&self) -> Option<&Path> {
        let (home, token) = self.home.zip(self.token)?;
        crate::run::lead_of(home, token)
            .map_or(true, |lead| lead.is_some())
            .then_some(home)
    }

    pub(crate) fn instructions_with_gate(&self) -> Option<String> {
        let mut instructions = self.instructions.map(str::to_owned);
        if self.run_home().is_some() {
            let text = instructions.get_or_insert_default();
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str("This team's run holds pushes until Hand over. Check the gates tool before pushing. Never use --no-verify or otherwise bypass the pre-push hook.");
        }
        instructions
    }
}

/// Whether the installed agent and the account's permissions support holds.
pub type CheckRunSupport = fn(
    &crate::adapter::Start,
    Option<(&Path, &HashMap<String, String>)>,
) -> Result<(), &'static str>;

/// Checks a required command hook in the user's and the session's homes.
#[derive(Debug, Clone, Copy)]
pub struct RunHook {
    pub installed: fn(&Path, &Path) -> Result<(), &'static str>,
    pub supported: CheckRunSupport,
}

pub(crate) fn check_trust_target(target: &Path, expected: &Path) -> Result<(), String> {
    if target.as_os_str() != expected.as_os_str() {
        return Err("The folder to trust changed. Start again to review it.".into());
    }
    Ok(())
}

/// Error markers on otherwise ordinary assistant messages.
pub(crate) fn error_reply(value: &Value) -> bool {
    [
        "error",
        "api_error",
        "apiError",
        "is_error",
        "isError",
        "is_api_error_message",
        "isApiErrorMessage",
    ]
    .iter()
    .any(|key| !value[*key].is_null() && value[*key] != false)
        || value["model"] == "<synthetic>"
        || matches!(value["status"].as_str(), Some("error" | "ERROR" | "failed"))
}

/// How one agent is started and spoken to as an integrated session.
pub trait Protocol: Send + Sync {
    /// The agent's name in what the window is told, "claude" for a missing
    /// binary and the like.
    fn name(&self) -> &'static str;

    /// The harness takes the result of a command the user ran from an offer.
    fn takes_command_results(&self) -> bool {
        false
    }

    /// The process to start, with its arguments, environment and directory.
    fn command(&self, launch: &Launch) -> Result<Prepared, String>;

    /// A fresh reader and writer of the agent's lines for one session.
    fn driver(&self, launch: &Launch) -> Box<dyn Driver>;

    /// The mode a conversation resumed with no mode named starts in where
    /// the agent's own terminal would restore one that its stream does
    /// not: the mode the conversation last ran in, as the agent recorded
    /// it under the account whose configuration directory is given, if it
    /// is one a session can switch to. None leaves the start to the agent.
    fn resumed_mode(
        &self,
        _home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        _folder: &Path,
        _session: &str,
    ) -> Option<String> {
        None
    }

    /// Whether the agent holds a folder as trusted to run its project's
    /// own hooks and servers, by the record the agent's own question
    /// writes, under the account whose configuration directory is given.
    /// `env` is the environment the agent's process starts with.
    fn trusted(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> bool;

    /// Whether the agent holds a folder as trusted as [`Protocol::trusted`]
    /// says, but by a record other than the one of the folder `apart`
    /// above it. By default, an agent whose trust of one folder never
    /// reaches another's says as [`Protocol::trusted`] does.
    fn trusted_apart_from(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        apart: &Path,
    ) -> bool {
        let _ = apart;
        self.trusted(home, config_dir, env, folder)
    }

    /// Completes "Trusting [repository] ..." on a worktree's trust card.
    fn worktree_trust_scope(&self) -> &'static str {
        "covers the whole repository and all its worktrees, including later ones."
    }

    /// The folder a yes on the card would record.
    fn trust_target(
        &self,
        _home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        folder: &Path,
    ) -> PathBuf {
        dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned())
    }

    /// Record just this canonical folder. The writer must call check inside
    /// the edit and use the supplied spelling even for a linked worktree.
    fn trust_exact(
        &self,
        _home: &Path,
        _config_dir: Option<&Path>,
        _env: &HashMap<String, String>,
        _folder: &Path,
        _check: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        Err("This agent cannot record trust for a single folder.".into())
    }

    /// Check the card again before recording. A choice that depends on
    /// the file being edited must be checked against that file in the edit.
    fn trust_confirmed(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        expected: &Path,
    ) -> Result<(), String> {
        let target = self.trust_target(home, config_dir, env, folder);
        check_trust_target(&target, expected)?;
        self.trust(home, config_dir, env, &target)
    }

    /// Records that the user trusts a folder, where the agent's own
    /// question would.
    fn trust(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<(), String>;

    /// For an agent that reaches Chord's tool server only through its own
    /// configuration, never by its start: why a session that follows a
    /// workflow is not started where that configuration does not name the
    /// server. Such a session is given the server only where it does. None
    /// for an agent given the server at its start.
    fn tools_configured(&self) -> Option<&'static str> {
        None
    }

    /// The engine for the agent's own goals, where they go through its
    /// sessions with [`Control::Goal`]. None for an agent with none here.
    fn goals(&self) -> Option<&dyn crate::goals::Engine> {
        None
    }

    /// A check for harnesses that load their command hook from disk.
    fn run_hook(&self) -> Option<RunHook> {
        None
    }
}

/// What a start in a folder the agent does not trust fails with, before
/// the folder: the window asks the user, and records the answer with the
/// trust command.
pub const UNTRUSTED: &str = "untrusted";

/// A request the window makes of a running session, beside its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    McpApp {
        token: String,
        action: Value,
    },
    Interrupt,
    /// Sends the messages waiting for a turn now, in the order sent: an
    /// agent that takes messages into a running turn has the turn
    /// interrupted, after which it takes them all at once; one that does
    /// not has them steered into the running turn.
    SendNow,
    /// Takes back a message the agent has not taken yet.
    Withdraw(String),
    /// Compact the conversation, in whatever way the agent does it, with
    /// what the summary should keep where the agent takes that.
    Compact {
        instructions: Option<String>,
    },
    /// Has the agent review code, in a turn of its own.
    Review {
        target: ReviewTarget,
    },
    SetModel(String),
    SetMode(String),
    SetPolicy(crate::conversation_policy::Policy),
    SetEffort(String),
    /// Sets one of the agent's own settings, by its key.
    SetAgentSetting {
        key: String,
        value: String,
    },
    /// Turns reading only on or off: while on, the agent's own tools that
    /// change files are refused, whatever the mode allows.
    SetReadsOnly(bool),
    /// Puts the files the agent changed back as they were before a message
    /// of the user's, in the running process, for an agent that keeps them.
    /// With `dry_run` nothing changes, and the reply says what would, as a
    /// [`Preview`].
    RewindFiles {
        message: String,
        dry_run: bool,
    },
    /// Takes the conversation back to before a turn, in the running
    /// process, for an agent that can: the turn and every later one leave
    /// it.
    Revert {
        turn: String,
    },
    /// Carries out `ask` for the conversation's goal in an agent that runs
    /// goals of its own, `goal` being the goal as Chord keeps it once
    /// carried out, or for a clear the goal that goes. A set takes the
    /// place of any goal the agent had, with nothing spent on it. The
    /// reply is the goal as the agent then has it, as a
    /// [`crate::goals::Heard`], or null once cleared, under `goal`, with
    /// its `order` among the agent's goal reports.
    Goal {
        ask: crate::goals::Ask,
        goal: Box<crate::goals::Goal>,
    },
    /// Starts signing in to the MCP server named, for an agent that signs
    /// in to its servers itself. The reply holds the page the user signs
    /// in on under `url`, for the window to open in the browser; how it
    /// ends comes as [`Event::McpSignIn`].
    SignIn {
        server: String,
    },
}

/// What a review looks at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ReviewTarget {
    /// The working tree: staged, unstaged and untracked files.
    UncommittedChanges,
    /// The current branch against a base branch.
    BaseBranch { branch: String },
    /// One commit, with its subject where the window knows it.
    Commit {
        sha: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// What to look at, in the user's words.
    Custom { instructions: String },
}

/// A process ready to start, and the files written for it, which go when
/// the session ends.
pub struct Prepared {
    pub command: std::process::Command,
    pub files: Vec<PathBuf>,
}

/// How a driver carries out a control request.
#[derive(Debug)]
pub enum Sending {
    /// A line for the agent, whose reply comes back by `key` in a
    /// [`Reading`].
    Request { line: String, key: String },
    /// A line for the agent that it answers with events alone: done once
    /// it is written.
    Line { line: String },
    /// A line for the agent, as [`Sending::Line`], that begins what the
    /// events say, such as a turn: they are taken before the line is
    /// written, so nothing is sent meanwhile as if the session were idle.
    Begun { line: String, events: Vec<Event> },
    /// Settled without asking the agent, such as a setting the agent takes
    /// with the next message: the reply, and the events it makes, which go
    /// out before the reply does.
    Local { reply: Value, events: Vec<Event> },
}

/// What one line from the agent meant.
#[derive(Debug, Default)]
pub struct Reading {
    /// A late stop reason can disqualify even text already delivered.
    pub refuse_offers: bool,
    /// Replay from the opening of this session, before any live prompts.
    pub command_history: Option<Arc<History>>,
    pub events: Vec<Event>,
    /// Answers to control requests, by the key [`Sending::Request`] gave.
    pub replies: Vec<(String, Result<Value, String>)>,
    /// Lines to write back at once.
    pub writes: Vec<String>,
    /// Messages steered into the running turn that the agent did not take
    /// into it: they wait for a turn again, unless the core gave up on them
    /// meanwhile. Each has the agent's words for why it would not take it,
    /// or none where the agent stopped the turn for it, so that it is the
    /// next turn's as it should be and nothing is said.
    pub unsteered: Vec<(String, Option<String>)>,
    /// The session cannot go on, such as when the agent refused to begin
    /// or speaks a version the driver cannot: it is ended, with this said
    /// once as an error after the events.
    pub fatal: Option<(ErrorKind, String)>,
    /// The driver wants [`Driver::later`] after this long, to look again
    /// at what the agent writes elsewhere than its stdout.
    pub again: Option<Duration>,
}

/// One session's side of an agent's protocol. It holds whatever the agent's
/// stream needs remembered between lines, and never fails on a line: one it
/// cannot read means nothing.
///
/// The driver says what the agent says; the core keeps the session's
/// state. A message is sent under the id the window chose for it, and the
/// driver names it again in [`Event::TurnStarted`] or [`Event::Message`]
/// when the agent says it took it, or dropped it. Whatever a driver leaves
/// open when a turn ends, the core closes: a tool call with no finish
/// finishes as failed.
pub trait Driver: Send {
    /// The host's open folders and the exact environment of a policy-controlled process.
    fn permission_host(
        &mut self,
        _projects: Arc<Mutex<Vec<PathBuf>>>,
        _command: &std::process::Command,
    ) {
    }

    /// Who may review what the rules leave unresolved, and what wakes
    /// [`Driver::later`] at a time.
    fn review_host(
        &mut self,
        _host: Arc<crate::review_worker::Host>,
        _wake: Sender<Instant>,
        _account: Option<String>,
    ) {
    }

    /// Replaces the request at handoff. Empty means there is no request.
    fn requested(&mut self, _text: &str) {}

    /// Lines to write as soon as the process is up. The answer to them
    /// produces [`Event::Ready`].
    fn opening(&mut self) -> Vec<String>;

    /// One line from the agent's stdout, without its newline.
    fn read(&mut self, line: &str) -> Reading;

    /// Whether the agent takes a message while a turn runs. When it does
    /// not, the core holds each message, and hands one over only when the
    /// agent is ready, no turn runs and it has named the last one handed
    /// over, in a turn's start or as dropped. Its line is made then.
    fn takes_while_busy(&self) -> bool;

    /// A native permission hold is awaiting confirmation. Messages stay queued.
    fn awaiting_hold(&self) -> bool {
        false
    }

    /// The line that sends the user's message, under the window's id. An
    /// error refuses the message: at once, or as dropped for one held.
    fn message(&mut self, message: &str, text: &str, images: &[Image]) -> Result<String, String>;

    /// Wake the driver when a pending interrupt needs a response.
    fn interrupt_timeout(&self) -> Option<Duration> {
        None
    }

    /// What the driver makes of looking again, as a reading asked by
    /// [`Reading::again`]. Nothing by default.
    fn later(&mut self) -> Reading {
        Reading::default()
    }

    /// Whether a message of `text` is a command about the session's goal,
    /// which the agent answers with goal lines and the window draws as one.
    fn goal_command(&self, _text: &str) -> bool {
        false
    }

    /// For an agent that takes no message while a turn runs, the line that
    /// steers a held message into the running turn, under the window's id.
    /// The driver names it as taken once the agent answers, or gives it
    /// back in [`Reading::unsteered`] when the agent will not take it or
    /// stops the turn for it.
    fn steer(&mut self, _message: &str, _text: &str, _images: &[Image]) -> Result<String, String> {
        Err("the agent takes no message into a running turn".into())
    }

    /// For an agent that takes messages into a running turn, how sending
    /// the waiting messages now goes, `last` being the last of them. By
    /// default an interrupt, after which the agent takes them all. The
    /// reply says `sendNow`: `stopped` when the turn was stopped for them,
    /// `delivering` when the running turn takes them in, and
    /// `nothingWaiting` when the agent had none waiting.
    fn send_now(&mut self, _last: &str) -> Result<Sending, String> {
        self.control(&Control::Interrupt)
    }

    /// For the same agent, stops the turn for messages still held here,
    /// to be written once it takes them. The reply is that of `send_now`.
    fn stop_to_deliver(&mut self) -> Result<Sending, String> {
        self.control(&Control::Interrupt)
    }

    /// The line to write after the held messages a stopped turn made way
    /// for, once.
    fn after_delivery(&mut self) -> Option<String> {
        None
    }

    /// Call commit after validating the complete answer and before consuming
    /// the request. A failed commit leaves it available for another answer.
    fn answer_checked(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
        commit: &dyn Fn() -> Result<(), Unused>,
    ) -> Result<String, Unused>;
    fn reply_checked(
        &mut self,
        request: &str,
        answers: Option<&[Vec<String>]>,
        commit: &dyn Fn() -> Result<(), Unused>,
    ) -> Result<String, Unused>;

    fn answer_or_refuse_checked(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
        commit: &dyn Fn() -> Result<(), Unused>,
    ) -> Result<(String, Option<String>), Unused> {
        self.answer_checked(request, choice, message, commit)
            .map(|line| (line, None))
    }

    fn answer_or_refuse(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
    ) -> Result<(String, Option<String>), String> {
        Ok(self.answer_or_refuse_checked(request, choice, message, &|| Ok(()))?)
    }

    fn answer(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
    ) -> Result<String, String> {
        Ok(self.answer_checked(request, choice, message, &|| Ok(()))?)
    }

    fn reply(&mut self, request: &str, answers: Option<&[Vec<String>]>) -> Result<String, String> {
        Ok(self.reply_checked(request, answers, &|| Ok(()))?)
    }

    /// The line that settles a question, or a page offered to open, with
    /// the user's message written just before it, in place of an answer:
    /// the agent stops waiting on it and takes the message into the same
    /// turn.
    fn reply_in_chat(&mut self, _request: &str) -> Result<String, String> {
        Err("the agent takes no message in place of an answer".into())
    }

    /// For an agent that takes no message while a turn runs, whether a
    /// message steered into the turn may settle the questions the turn
    /// waits on with [`Driver::reply_in_chat`], so that the turn goes on
    /// with the message in it.
    fn steers_replies(&self) -> bool {
        false
    }

    /// Whether the driver knows that no turn runs and none is on its way,
    /// so that a turn the core still holds open is one nothing will end.
    fn at_rest(&self) -> bool {
        false
    }

    /// How a control request goes.
    fn control(&mut self, control: &Control) -> Result<Sending, String>;

    /// A control request whose reply the core no longer waits for.
    fn forget(&mut self, _key: &str) {}

    /// Lines to write when the session is stopped, before the agent's
    /// stdin closes: what the agent is told to end the conversation by.
    fn closing(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// The next bytes of a line too long to read, as they pass: what a
    /// driver can still learn from them without the whole.
    fn skipping(&mut self, _bytes: &[u8]) {}

    /// Whether a line too long to read, which begins with these bytes, is
    /// one the driver does without, so that skipping it is no error.
    fn does_without(&self, _head: &[u8]) -> bool {
        false
    }

    /// The end of a line too long to read: what the driver makes of what
    /// passed.
    fn skipped(&mut self) -> Reading {
        Reading::default()
    }

    /// Whether the agent runs a command of the user's itself. When it
    /// does, the core hands it over with [`Driver::run`] only when no turn
    /// runs, and the driver tells its run as [`Event::Command`] and
    /// [`Event::CommandOutput`], a running one once the agent's shell for
    /// it starts, so the core can find that shell; when it does not, the
    /// core runs it and
    /// records it with [`Driver::ran`].
    fn runs_commands(&self) -> bool {
        false
    }

    /// For an agent that runs commands, the line that runs the user's
    /// command `text` under the window's id, stopped after `timeout`.
    /// One the agent `offered` the user, once it ends, starts a turn in
    /// which the agent goes on from its result, after any that runs.
    fn run(
        &mut self,
        _command: &str,
        _text: &str,
        _timeout: Duration,
        _offered: bool,
    ) -> Result<String, String> {
        Err("the agent runs no command".into())
    }

    /// For an agent that does not run commands, the line that records a
    /// command the core ran for the user, under the window's id: context
    /// the agent reads with the next message and no turn of its own, or,
    /// for a command the agent offered, a turn after any that runs, in
    /// which the agent goes on from the result.
    /// None means the driver holds the result for a prompt.
    fn ran(&mut self, _command: &str, _ran: &Ran) -> Result<Option<String>, String> {
        Err("the agent takes no command".into())
    }

    /// Between turns, the prompt and events that start a turn for any
    /// offered commands the driver held.
    fn command_turn(&mut self, _next: Option<&str>) -> Option<(String, Vec<Event>)> {
        None
    }

    /// Results the session would leave behind if it ended now.
    fn pending_commands(&self) -> bool {
        false
    }

    /// Work for the writer when a prompt carries saved results.
    fn before_prompt(&mut self) -> Option<BeforePrompt> {
        None
    }

    /// Saved results that move with the conversation.
    fn command_queue(&self) -> Result<Vec<Value>, String> {
        Ok(vec![])
    }

    /// Whether a command the core ran is still being recorded, or the turn
    /// an agent that runs commands itself goes on in after an offered one
    /// is on its way: a message, and for such an agent a command, waits
    /// until it is not, so the agent reads the command first.
    fn recording(&self) -> bool {
        false
    }

    /// For an agent that runs commands, the line that stops the one it
    /// runs, or None when the driver sends it once it can. The driver
    /// tells it as stopped when it ends.
    fn stop_command(&mut self, _command: &str) -> Result<Option<String>, String> {
        Err("the agent runs no command".into())
    }
}

/// A command the core ran for the user, as it goes to the agent: its
/// output for the agent, each stream already cut to size, and how it
/// exited, None when it was stopped by a signal.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran<'a> {
    pub text: &'a str,
    pub stdout: &'a str,
    pub stderr: &'a str,
    pub exit_code: Option<i32>,
    /// The agent offered the command to the user, so the agent goes on
    /// from its result in a turn of its own.
    pub offered: bool,
}

/// The model, mode and effort the session runs on, as its events last
/// said, and whether it reads only.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<crate::conversation_policy::State>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
    pub reads_only: bool,
    /// The agent's own settings chosen for the session.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub agent: AgentValues,
}

/// What a window that comes to a session late, after a reload or as a
/// second window, reads to catch up: what no transcript holds. It reflects
/// every event that went out before it, and none after.
///
/// `state` is the session's state and `turn` whether a turn runs;
/// `settings` what it runs on and `efforts` the efforts of the model it is
/// on; `ready` the ready event as it went out, with the commands as they
/// now are, null before the agent was ready; `requests` every permission
/// request and question still waiting for an answer, each as it was asked;
/// `messages` every message sent and not yet taken into a turn, in the
/// order sent, each as its first message event told it, with its text and
/// images; `limits` the account's limits as the last limits event told
/// them, null before one went out; `resumedAt` when this run of a
/// conversation it resumed began, in milliseconds since the epoch, null for
/// a conversation it began; `tasks` every task still running, subagent or
/// shell or other, in the order they started, each as its start went out;
/// `commands` every command of the user's queued or running, in the order
/// sent, each as its last event told it, the running one with its output
/// so far; `plan` the agent's list of steps, left out when it made none
/// since the user last wrote; `seq` the place of the last event that went out before it, 0
/// when none did, so that a window that heard events around it can tell
/// which came before it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Host time for matching live prompts to transcript steps whose
    /// identifiers are assigned by the harness.
    pub captured_at: u64,
    pub needs_user: Option<TurnQuestion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub briefing: Option<crate::briefings::Briefing>,
    pub state: SessionState,
    pub turn: bool,
    pub settings: Settings,
    pub efforts: Vec<String>,
    /// The agent's own settings as they now stand, none for an agent with
    /// none.
    pub agent_settings: Vec<AgentSetting>,
    pub ready: Option<Event>,
    pub requests: Vec<Event>,
    pub messages: Vec<Event>,
    pub limits: Option<Event>,
    pub resumed_at: Option<u64>,
    pub tasks: Vec<Event>,
    pub commands: Vec<Event>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<CurrentPlan>,
    pub seq: u64,
    /// Where the session was started to compact, where the core knows.
    #[serde(flatten)]
    pub compaction: Option<Compaction>,
    /// Whether it reads only because nothing said whether it does as it
    /// started, not because that was chosen.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub precaution: bool,
}

/// The list of steps the agent of the main conversation works through, told
/// beside events that do not hold it. `messages` are the user's that the
/// work on it answers, none for work the agent began; `at` is when the
/// list last changed, in milliseconds since the epoch.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentPlan {
    pub messages: Vec<String>,
    pub at: u64,
    pub steps: Vec<PlanStep>,
}

impl CurrentPlan {
    /// A longer list is not told: a part of it would count wrong.
    pub const STEPS_KEEP: usize = 256;
    /// The most of the steps' words, shared evenly between them.
    pub const WORDS_KEEP: usize = 16 * 1024;
    /// The most of one step's words.
    pub const STEP_KEEP: usize = 512;
    /// The latest messages are what a reader knows the work by.
    pub const MESSAGES_KEEP: usize = 32;

    /// The list as it is told, within its bounds.
    pub fn told(messages: &[String], at: u64, steps: &[PlanStep]) -> Option<Self> {
        if steps.is_empty() || steps.len() > Self::STEPS_KEEP {
            return None;
        }
        let keep = Self::STEP_KEEP.min(Self::WORDS_KEEP / steps.len());
        let mut steps = steps.to_vec();
        for step in &mut steps {
            cut(&mut step.text, keep);
        }
        let from = messages.len().saturating_sub(Self::MESSAGES_KEEP);
        Some(Self {
            messages: messages[from..].to_vec(),
            at,
            steps,
        })
    }
}

/// What a conversation said and did before a window took it up, read from
/// where the agent keeps it: the events a session of it would have sent,
/// in order, each with when it happened. Long content is cut down further
/// than a live session's, and flagged as cut. A turn the agent's record
/// gives no end is left open, as one that may still run. `cut` says the
/// start of the conversation was left out, it being longer than is read.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub items: Vec<Said>,
    pub cut: bool,
}

/// One event of a conversation's history. `at` is when it happened, in
/// milliseconds since the epoch; `model` the model a turn ran on, on the
/// turn's start, where the record names one.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Said {
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub event: Event,
}

impl History {
    /// The most of a tool call's output, and of each string in its input,
    /// a history keeps.
    pub(crate) const OUTPUT_KEEP: usize = 16 * 1024;
    /// The most of a changed file's content, or of its hunks, kept.
    pub(crate) const CONTENT_KEEP: usize = 64 * 1024;
    /// The most of one block of what was said kept.
    pub(crate) const TEXT_KEEP: usize = 256 * 1024;
    /// The largest image kept, as base64.
    pub(crate) const IMAGE_KEEP: usize = 4 * 1024 * 1024;
    /// The most a history holds, all told: of a longer one, its last turns.
    #[cfg(not(test))]
    pub(crate) const KEEP: usize = 32 * 1024 * 1024;
    #[cfg(test)]
    pub(crate) const KEEP: usize = 64 * 1024;

    /// Leaves out the first turns of a history longer than it may hold, so
    /// that what is left starts where a turn does. The last turn is kept
    /// whatever its size, each of its items being cut down already.
    pub(crate) fn keep_within(&mut self) {
        // How much the items before each one take.
        let mut before = Vec::with_capacity(self.items.len() + 1);
        let mut total = 0;
        for said in &self.items {
            before.push(total);
            total += said.size();
        }
        if total <= History::KEEP {
            return;
        }
        // Where a turn starts: at the message it answers, or at its start.
        let starts: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, said)| matches!(said.event, Event::TurnStarted { .. }))
            .map(|(at, _)| {
                let message = at > 0
                    && matches!(
                        self.items[at - 1].event,
                        Event::Message {
                            state: MessageState::Sent,
                            ..
                        }
                    );
                if message {
                    at - 1
                } else {
                    at
                }
            })
            .collect();
        let from = starts
            .iter()
            .copied()
            .find(|&start| total - before[start] <= History::KEEP)
            .or_else(|| starts.last().copied())
            .unwrap_or(0);
        if from > 0 {
            self.items.drain(..from);
            self.cut = true;
        }
    }

    /// An event cut down to what a history holds of it.
    pub(crate) fn kept(mut event: Event) -> Event {
        match &mut event {
            Event::ToolInput {
                input: Some(input),
                truncated,
                ..
            } => *truncated |= cut_strings(input, Self::OUTPUT_KEEP),
            Event::ToolFinished {
                output,
                truncated,
                changes,
                ..
            } => {
                *truncated |= cut(output, Self::OUTPUT_KEEP);
                changes
                    .iter_mut()
                    .for_each(|change| cut_change(change, Self::CONTENT_KEEP));
            }
            Event::Text { text, .. } | Event::Thinking { text, .. } => {
                cut(text, Self::TEXT_KEEP);
            }
            Event::Plan {
                text: Some(text), ..
            } => {
                cut(text, Self::TEXT_KEEP);
            }
            Event::Message { text, images, .. } => {
                if let Some(text) = text {
                    cut(text, Self::TEXT_KEEP);
                }
                images.retain(|image| image.data.len() <= Self::IMAGE_KEEP);
            }
            Event::Command {
                output: Some(output),
                truncated,
                ..
            } => *truncated |= cut(output, Self::CONTENT_KEEP),
            _ => {}
        }
        event
    }
}

impl History {
    /// Takes each image's data out, leaving its media type and a ref the
    /// image is found by again: the message it went with and its place
    /// among that message's images. An image with no data has no ref, and
    /// one that has a ref already keeps it.
    pub fn images_apart(&mut self) {
        for said in &mut self.items {
            if let Event::Message {
                message, images, ..
            } = &mut said.event
            {
                for (at, image) in images.iter_mut().enumerate() {
                    if image.at.is_none() && !image.data.is_empty() {
                        image.separate(format!("{message}/{at}"));
                    }
                }
            }
        }
    }

    /// The image a ref from [`History::images_apart`] names, with its
    /// data; None where the history holds no such image.
    pub fn image(&self, at: &str) -> Option<&Image> {
        let (message, place) = at.rsplit_once('/')?;
        let place: usize = place.parse().ok()?;
        self.items.iter().find_map(|said| match &said.event {
            Event::Message {
                message: id,
                images,
                ..
            } if id == message && !images.is_empty() => images.get(place),
            _ => None,
        })
    }
}

impl Said {
    /// How much it takes, as it goes out.
    pub(crate) fn size(&self) -> usize {
        serde_json::to_vec(self).map_or(0, |bytes| bytes.len())
    }
}

/// Where a conversation can go back to: every message of the user's in it
/// as the agent keeps it now, oldest first. `why` says why none can, such
/// as a thread kept by an older Codex, and the list is then empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Points {
    pub points: Vec<Point>,
    pub why: Option<String>,
}

/// A message of the user's, and how far the session can go back to before
/// it: `conversation` when the message and everything after it can leave
/// the conversation, with `why` where they cannot; `files` when the agent
/// kept the files as they were before it, which a preview says more of.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub message: String,
    pub conversation: bool,
    pub files: bool,
    pub why: Option<String>,
}

/// What putting the files back as they were before a message would change:
/// the files, each deleted where the agent made it since and restored
/// where it changed it, and the lines that would come back and go.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub files: Vec<String>,
    pub insertions: u64,
    pub deletions: u64,
}

/// How a conversation goes back to before a message, as its agent does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Back {
    /// It does not: only the files go back.
    Files,
    /// In the running process, to before a turn of the agent's own naming.
    Turn(String),
    /// By starting again on the conversation from an entry of the agent's
    /// record, or with None as a new conversation.
    Entry(Option<String>),
}

/// How a session is started again by [`rewind`] and [`undo`]: on the
/// conversation given, a new one with None, from the entry given, on the
/// settings given, and otherwise as it was started.
#[derive(Debug, Clone, PartialEq)]
pub struct Again {
    pub briefing: Option<crate::briefings::Briefing>,
    pub session: Option<String>,
    pub at: Option<String>,
    pub settings: Settings,
}

/// What going back, or undoing it, came to. `id` is the session that goes
/// on, the same one or one started again, and `sessionId` its
/// conversation's id; `files` the files put back. `fallback` says why a
/// conversation that was to go back goes on whole instead, and `error` why
/// no session could be started again, with `id` and `sessionId` null.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WentBack {
    pub id: Option<String>,
    pub session_id: Option<String>,
    pub files: Vec<String>,
    pub fallback: Option<String>,
    pub error: Option<String>,
}

/// The state of a session as its events say it, and the bookkeeping that
/// says it.
///
/// A message the window sends is pending until the agent takes it, which
/// the driver says by naming it in a turn's start or as taken into the
/// running turn. A message sent while a turn runs, or while others still
/// wait, is queued, and says so.
///
/// The state is derived from the same events, never from timing:
/// [`SessionState::Asking`] while any request waits for an answer;
/// [`SessionState::Working`] while a turn runs, a message is pending, the
/// conversation is being compacted, or a subagent is still at work or has
/// finished outside a turn with a report to come, which the driver says.
/// That keeps a session that ended its turn to wait for its subagents
/// working until the turn that takes their report ends; and
/// [`SessionState::Idle`] otherwise. A background shell command does not
/// keep a session working: it may be a server that runs for as long as the
/// session does. Nor does a task the agent marks as housekeeping.
///
/// Tool calls the agent leaves open are closed here: those of the main
/// conversation when the turn ends, a subagent's when it finishes, and
/// all of them when the session does.
#[derive(Debug, Default)]
struct Tracker {
    offers: crate::api::phone_command_offers::Blocks,
    phone_commands: HashMap<String, crate::api::phone_command_run::Command>,
    /// Sent and not yet taken, in the order sent.
    pending: Vec<String>,
    /// Reserved from handoff until the agent confirms receipt. Only the
    /// receipt is durable, so an interrupted send leaves the briefing due.
    briefing_claim: Option<String>,
    /// Timed out with the briefing attached, but may still be taken.
    late_briefings: BTreeSet<String>,
    /// The first message event of each pending message, as it went out.
    told: HashMap<String, Event>,
    /// Messages marked late, including subsequent receipts, for live events
    /// and windows that attach after the pending message has gone.
    late_messages: BTreeMap<String, Event>,
    /// Every message and command id used, so none is used twice.
    used: BTreeSet<String>,
    /// The user's commands queued or running, in the order sent, each as
    /// its last event went out; the running one holds its output so far.
    commands: Vec<Event>,
    turn: bool,
    /// The user's messages the agent works on or last worked on, and the
    /// list of steps it made since it took the first of them.
    answers: Vec<String>,
    plan: Option<(u64, Vec<PlanStep>)>,
    /// Permission requests and questions waiting for an answer, in the
    /// order asked, each as it went out.
    asking: Vec<Event>,
    /// Subagents at work, with the tool call that started each.
    subagents: BTreeMap<String, Option<String>>,
    /// The start of each task still running, subagent or other, as it
    /// went out, in the order they started: what no transcript holds of
    /// them.
    started: Vec<Event>,
    /// Tool calls started and not finished, with the subagent call each
    /// belongs to.
    calls: BTreeMap<String, Option<String>>,
    /// The kind of each of those calls, and whether it proposes the
    /// agent's plan: what a request for it is worded by.
    kinds: HashMap<String, (ToolKind, bool)>,
    /// How much of each open call's input and output has streamed.
    streamed: HashMap<String, usize>,
    /// A task finished while no turn ran, and the driver said its report
    /// starts a turn: that turn is coming.
    reporting: bool,
    compacting: bool,
    settings: Settings,
    /// The efforts of the model the session is on, as the events last said.
    efforts: Vec<String>,
    /// The agent's own settings, as the events last said.
    agent_settings: Vec<AgentSetting>,
    /// The ready event, as it went out, with the commands as they now are.
    ready: Option<Event>,
    /// The last limits event, as it went out.
    limits: Option<Event>,
    state: Option<SessionState>,
    /// When this run began, for a conversation it resumed.
    resumed_at: Option<u64>,
    /// A turn has started in this run.
    turned: bool,
    /// Moved on by each message or command taken and each turn that
    /// starts, so that what was said of the session at one value is known
    /// to be all there is while it holds.
    activity: u64,
    /// Where the requests the conversation waits on are kept so that they
    /// outlive the process; None where the core has no home.
    keeping: Option<Keeping>,
    /// What the session went through, for a message read late.
    past: crate::late::Past,
}

/// Where a session keeps the requests its conversation waits on, and
/// whether it puts back those an earlier run left.
#[derive(Debug)]
struct Keeping {
    file: PathBuf,
    /// A shutdown that preserves unanswered requests for the next run.
    leaving: Option<Shutdown>,
    /// The session resumes its conversation at its end: once ready, it
    /// puts back the requests kept for it. A conversation resumed from an
    /// earlier point lets them go instead.
    restore: Option<bool>,
}

/// A call the user allowed after a restart cut off the request for it.
#[derive(Debug)]
struct Allowed {
    tool: String,
    input: Value,
    choice: Choice,
    /// What the offer the user picked said it remembers.
    remembers: Option<String>,
}

impl Allowed {
    /// The choice a new request for the same call takes, of the `offers`
    /// it makes: the user's own only where it remembers exactly what the
    /// user saw, else this call alone. None where the user is asked: a
    /// choice that remembers something cannot be compared, or nothing
    /// offered allows this call alone.
    fn choice_among(&self, offers: &[Offer]) -> Option<Choice> {
        let offered = |choice: Choice| offers.iter().find(|offer| offer.choice == choice);
        if let Some(offer) = offered(self.choice) {
            if offer.remembers == self.remembers
                && (self.choice == Choice::Allow || self.remembers.is_some())
                && self.remembers.as_deref().is_none_or(Offer::names_what)
            {
                return Some(self.choice);
            }
            let compared = [&offer.remembers, &self.remembers]
                .into_iter()
                .all(|words| words.as_deref().is_some_and(Offer::names_what));
            if self.choice != Choice::Allow && !compared {
                return None;
            }
        }
        offered(Choice::Allow)
            .filter(|offer| offer.remembers.is_none())
            .map(|offer| offer.choice)
    }
}

impl Tracker {
    fn state(&self) -> SessionState {
        if !self.asking.is_empty() {
            SessionState::Asking
        } else if self.turn
            || !self.pending.is_empty()
            || self.compacting
            || !self.subagents.is_empty()
            || self.reporting
        {
            SessionState::Working
        } else {
            SessionState::Idle
        }
    }

    /// The state, when it differs from the last one told.
    fn changed(&mut self) -> Option<Event> {
        let state = self.state();
        (self.state != Some(state)).then(|| {
            self.state = Some(state);
            Event::State { state }
        })
    }

    /// Takes a message id the window chose, and says whether the message
    /// waits behind something.
    fn send(&mut self, message: &str) -> Result<bool, String> {
        self.claim(message, "message")?;
        self.activity += 1;
        let queued = self.turn || !self.pending.is_empty();
        self.pending.push(message.to_string());
        Ok(queued)
    }

    /// Takes an id the window chose for a message or a command.
    fn claim(&mut self, id: &str, what: &str) -> Result<(), String> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err(format!("{id:?} is not a UUID"));
        }
        if !self.used.insert(id.to_string()) {
            return Err(format!("{what} {id} was sent already"));
        }
        Ok(())
    }

    /// Why the messages that wait cannot be sent now, or None when they
    /// can: a turn runs to send them into, nothing waits on the user, and
    /// the conversation is not being compacted.
    fn not_now(&self) -> Option<&'static str> {
        if self.pending.is_empty() {
            Some("no message waits")
        } else if !self.asking.is_empty() {
            Some("the agent waits for an answer first")
        } else if self.compacting {
            Some("the conversation is being compacted")
        } else if !self.turn {
            Some("no turn runs, and the agent takes the message next")
        } else {
            None
        }
    }

    /// Why the session is not at rest, or None when it is: ready, with no
    /// turn running, nothing waiting for a turn or for the user, no
    /// compaction and no subagent at work.
    fn unrested(&self) -> Option<&'static str> {
        if self.ready.is_none() {
            Some("the agent is not ready yet")
        } else if self.turn || self.reporting {
            Some("a turn runs")
        } else if self.compacting {
            Some("the conversation is being compacted")
        } else if !self.pending.is_empty() {
            Some("a message waits for a turn")
        } else if self.commands.iter().any(running) {
            Some("a command runs")
        } else if !self.commands.is_empty() {
            Some("a command waits")
        } else if !self.asking.is_empty() {
            Some("the agent waits for an answer")
        } else if !self.subagents.is_empty() {
            Some("a subagent is still at work")
        } else {
            None
        }
    }

    /// Whether the session is at work: a turn runs or is coming, a command
    /// of the user's runs or waits, a subagent works or the conversation is
    /// being compacted. One waiting on the user's answer is not.
    fn at_work(&self) -> bool {
        if !self.asking.is_empty() {
            return false;
        }
        self.turn
            || self.reporting
            || self.compacting
            || !self.pending.is_empty()
            || !self.commands.is_empty()
            || !self.subagents.is_empty()
    }

    /// Whether the agent offers `command`, as it said when it was ready;
    /// None before then, or where it named no commands at all.
    fn offers(&self, command: &str) -> Option<bool> {
        match &self.ready {
            Some(Event::Ready { commands, .. }) if !commands.is_empty() => Some(
                commands
                    .iter()
                    .any(|c| c.name == command || c.aliases.iter().any(|a| a == command)),
            ),
            _ => None,
        }
    }

    /// The conversation's id, as the agent said it when it was ready.
    fn conversation(&self) -> Option<String> {
        match &self.ready {
            Some(Event::Ready { session_id, .. }) => Some(session_id.clone()),
            _ => None,
        }
    }

    /// The settings a session started again runs on: those it runs on now,
    /// its mode only where it is one the agent offers to switch to.
    fn kept(&self) -> Settings {
        let offered = |mode: &String| match &self.ready {
            Some(Event::Ready { modes, .. }) => modes.iter().any(|known| known.value == *mode),
            _ => false,
        };
        Settings {
            mode: self.settings.mode.clone().filter(offered),
            ..self.settings.clone()
        }
    }

    /// A message that could not be sent after all.
    fn unsend(&mut self, message: &str) {
        if self.briefing_claim.as_deref() == Some(message) {
            self.briefing_claim = None;
        }
        self.pending.retain(|m| m != message);
        self.told.remove(message);
    }

    /// A message the agent refused before it went: as if it was never
    /// sent, so its id can be used again.
    fn refused(&mut self, message: &str) {
        self.unsend(message);
        self.used.remove(message);
    }

    /// Takes an event from the driver, fills in what the tracker knows, and
    /// hands back what goes out.
    fn observe(&mut self, mut event: Event, out: &mut Vec<Event>) {
        let late: Vec<String> = match &event {
            Event::TurnStarted { messages } => messages
                .iter()
                .filter(|id| self.late_messages.contains_key(*id))
                .cloned()
                .collect(),
            Event::Message {
                message,
                state: MessageState::Taken,
                ..
            } if self.late_messages.contains_key(message) => vec![message.clone()],
            _ => vec![],
        };
        for id in late {
            if let Some(known) = self.late_messages.get_mut(&id) {
                if let Event::Message { state, error, .. } = known {
                    *state = MessageState::Taken;
                    *error = None;
                }
                out.push(known.clone());
            }
        }
        if matches!(event, Event::Command { .. } | Event::CommandOutput { .. }) {
            out.extend(self.commanded(event));
            return;
        }
        if let Event::Plan {
            parent: None,
            text: None,
            steps,
            ..
        } = &event
        {
            self.plan = Some((now_millis(), steps.clone()));
        }
        // Also of a call that starts the turn it comes in.
        if let Event::ToolStarted { call, kind, .. } = &event {
            self.kinds.insert(call.clone(), (*kind, false));
        }
        match &event {
            Event::Ready {
                model,
                mode,
                effort,
                efforts,
                ..
            }
            | Event::Configured {
                model,
                mode,
                effort,
                efforts,
            } => {
                self.settings = Settings {
                    policy: self.settings.policy,
                    model: model.clone(),
                    mode: mode.clone(),
                    effort: effort.clone(),
                    reads_only: self.settings.reads_only,
                    agent: std::mem::take(&mut self.settings.agent),
                };
                self.efforts = efforts.clone();
                if let Event::Ready { session_id, .. } = &event {
                    // Another conversation has none of this one's steps.
                    if self.keeps_for().is_some_and(|known| known != session_id) {
                        self.offers.clear();
                        self.plan = None;
                    }
                    self.ready = Some(event.clone());
                }
            }
            Event::ConversationPolicy { policy } => self.settings.policy = Some(*policy),
            Event::ReadsOnly { on } => self.settings.reads_only = *on,
            Event::AgentSettings { settings } => {
                self.settings.agent = chosen_values(settings);
                self.agent_settings.clone_from(settings);
            }
            Event::Commands { commands: now } => {
                if let Some(Event::Ready { commands, .. }) = &mut self.ready {
                    commands.clone_from(now);
                }
            }
            Event::TurnStarted { messages } => {
                let messages: Vec<String> = messages
                    .iter()
                    .filter(|message| {
                        self.pending.contains(message) || self.late_messages.contains_key(*message)
                    })
                    .cloned()
                    .collect();
                if self.turn {
                    // A second start with no end between is the same turn,
                    // and what it names was taken into it.
                    for message in messages {
                        self.observe(Event::message(&message, MessageState::Taken, None), out);
                    }
                    return;
                }
                self.offers.observe(&event);
                self.turn = true;
                self.turned = true;
                self.activity += 1;
                self.reporting = false;
                self.pending.retain(|m| !messages.contains(m));
                self.told.retain(|m, _| !messages.contains(m));
                if !messages.is_empty() {
                    self.answers.clone_from(&messages);
                    self.plan = None;
                }
                out.push(Event::TurnStarted { messages });
                self.push_state(out);
                return;
            }
            Event::Message {
                message,
                state:
                    state @ (MessageState::Taken | MessageState::Dropped | MessageState::Withdrawn),
                ..
            } => {
                if !self.pending.contains(message) {
                    return;
                }
                if self.turn && *state == MessageState::Taken {
                    self.answers.push(message.clone());
                }
                self.unsend(message);
            }
            // Something of the main conversation arriving with no turn
            // running starts one: the agent began it without saying so.
            Event::Text { parent: None, .. }
            | Event::Thinking { parent: None, .. }
            | Event::ToolStarted { parent: None, .. }
                if !self.turn =>
            {
                self.observe(Event::TurnStarted { messages: vec![] }, out);
            }
            Event::TurnEnded { .. } => {
                if !self.turn {
                    // An end for a turn never seen to start.
                    self.observe(Event::TurnStarted { messages: vec![] }, out);
                }
                if self.subagents.is_empty() {
                    self.kinds.clear();
                }
                let working: BTreeSet<Option<String>> = self
                    .subagents
                    .values()
                    .flatten()
                    .cloned()
                    .map(Some)
                    .collect();
                self.close(out, |parent| !working.contains(parent));
                self.turn = false;
                self.past.turn_ended(now_millis());
                self.reporting = false;
                self.compacting = false;
                if let Event::TurnEnded { activity, .. } = &mut event {
                    *activity = Some(self.activity);
                }
            }
            Event::ToolStarted { call, parent, .. } => {
                self.calls.insert(call.clone(), parent.clone());
            }
            Event::Plan {
                call: Some(call), ..
            } => {
                if let Some((_, plan)) = self.kinds.get_mut(call) {
                    *plan = true;
                }
            }
            Event::ToolInput {
                call,
                delta: Some(delta),
                ..
            }
            | Event::ToolOutput { call, delta, .. } => {
                let streamed = self.streamed.entry(call.clone()).or_default();
                *streamed += delta.len();
                if *streamed > CONTENT_KEEP {
                    return;
                }
            }
            Event::ToolFinished { call, .. } => {
                self.calls.remove(call);
                self.kinds.remove(call);
                self.streamed.remove(call);
            }
            Event::PermissionAsked {
                request,
                before_restart,
                ..
            }
            | Event::QuestionAsked {
                request,
                before_restart,
                ..
            } => {
                self.asking.retain(|asked| asked_by(asked) != Some(request));
                self.asking.push(event.clone());
                if !before_restart {
                    self.keep(&event);
                }
                stamp(&mut event);
                if let Some(asked) = self.asking.last_mut() {
                    *asked = event.clone();
                }
            }
            Event::Withdrawn { request } | Event::Answered { request, .. } => {
                let open = self
                    .asking
                    .iter()
                    .any(|asked| asked_by(asked) == Some(request));
                self.asking.retain(|asked| asked_by(asked) != Some(request));
                let kept = matches!(event, Event::Withdrawn { .. }) && self.leaving();
                if open && !kept {
                    self.forget(&[request.as_str()]);
                }
            }
            Event::TaskStarted {
                task,
                call,
                kind: TaskKind::Agent,
                ambient: false,
                ..
            } => {
                self.subagents.insert(task.clone(), call.clone());
                self.started.retain(|known| task_of(known) != Some(task));
                self.started.push(event.clone());
            }
            Event::TaskStarted { task, .. } => {
                self.started.retain(|known| task_of(known) != Some(task));
                self.started.push(event.clone());
            }
            Event::TaskFinished {
                task,
                status,
                reports,
                ..
            } => {
                if *reports && !self.turn && *status != TaskStatus::Lost {
                    self.reporting = true;
                }
                self.started.retain(|known| task_of(known) != Some(task));
                if let Some(Some(call)) = self.subagents.remove(task) {
                    let call = Some(call);
                    self.close(out, |parent| *parent == call);
                }
            }
            // What the list was of left the conversation.
            Event::Rewound {
                conversation: true, ..
            } => {
                self.offers.clear();
                self.plan = None;
                self.answers.clear();
            }
            Event::Compacting => self.compacting = true,
            Event::Compacted { .. } | Event::CompactFailed { .. } => self.compacting = false,
            Event::Limits { .. } => self.limits = Some(event.clone()),
            _ => {}
        }
        // An implicit turn must start before its first text can offer a line.
        self.offers.observe(&event);
        // A session started reading only says so right after it is ready,
        // so every window learns it the same way.
        let ready = matches!(event, Event::Ready { .. });
        out.push(event);
        if ready && self.settings.reads_only {
            out.push(Event::ReadsOnly { on: true });
        }
        if ready {
            self.restore(out);
        }
        self.push_state(out);
    }

    /// The conversation's id, once the agent said it.
    fn keeps_for(&self) -> Option<&str> {
        match &self.ready {
            Some(Event::Ready { session_id, .. }) if !session_id.is_empty() => Some(session_id),
            _ => None,
        }
    }

    /// Whether the core is ending, so that what it ends is kept.
    fn leaving(&self) -> bool {
        self.keeping
            .as_ref()
            .is_some_and(|keeping| keeping.leaving.is_some())
    }

    /// Keeps a request the agent asked, for its conversation. One that
    /// cannot be kept is lost only to a restart.
    fn keep(&self, asked: &Event) {
        if let (Some(keeping), Some(conversation)) = (&self.keeping, self.keeps_for()) {
            let _ = crate::kept_asks::keep(&keeping.file, conversation, asked);
        }
    }

    /// Lets go of requests no longer waited on.
    fn forget(&self, requests: &[&str]) {
        if let (Some(keeping), Some(conversation)) = (&self.keeping, self.keeps_for()) {
            let _ = crate::kept_asks::forget(&keeping.file, conversation, requests);
        }
    }

    /// Puts back, once, the requests an earlier run of the conversation
    /// left waiting when it ended with the core, each said to be from
    /// before the restart; a conversation that goes on from an earlier
    /// point lets them go.
    fn restore(&mut self, out: &mut Vec<Event>) {
        let Some(keeping) = &mut self.keeping else {
            return;
        };
        let Some(restore) = keeping.restore.take() else {
            return;
        };
        let file = keeping.file.clone();
        let Some(conversation) = self.keeps_for().map(str::to_string) else {
            return;
        };
        if !restore {
            let _ = crate::kept_asks::forget_all(&file, &conversation);
            return;
        }
        for mut asked in crate::kept_asks::restore(&file, &conversation) {
            stamp(&mut asked);
            let Some(request) = asked_by(&asked).map(str::to_string) else {
                continue;
            };
            if self
                .asking
                .iter()
                .any(|open| asked_by(open) == Some(&request))
            {
                continue;
            }
            self.asking.push(asked.clone());
            out.push(asked);
        }
    }

    /// Whether the request is still open as `put` names it and takes what
    /// was given.
    fn check_showing(&self, request: &str, given: &Given, put: Option<&Put>) -> Result<(), Unused> {
        if let Some(put) = put {
            return self.still_put(request, given, put);
        }
        if crate::caller::current().is_none() {
            return Ok(());
        }
        self.validate_offer(request, given, None)
    }

    fn still_put(&self, request: &str, given: &Given, put: &Put) -> Result<(), Unused> {
        self.validate_offer(request, given, Some(put))
    }

    fn validate_offer(
        &self,
        request: &str,
        given: &Given,
        put: Option<&Put>,
    ) -> Result<(), Unused> {
        let asked = self
            .asking
            .iter()
            .find(|asked| asked_by(asked) == Some(request))
            .ok_or(Unused::Over)?;
        let (Event::PermissionAsked { mark, .. } | Event::QuestionAsked { mark, .. }) = asked
        else {
            return Err(Unused::Over);
        };
        if mark.as_deref() != put.map(|showing| showing.mark) {
            return Err(Unused::Over);
        }
        let refused = |why: &str| Err(Unused::Refused(why.into()));
        match (asked, given) {
            (Event::PermissionAsked { page: Some(_), .. }, _) if put.is_some_and(|p| !p.opens) => {
                refused("that page is opened on the machine that shows it")
            }
            (Event::PermissionAsked { choices, .. }, Given::Choice(choice, _)) => {
                if choices.iter().any(|offer| offer.choice == *choice) {
                    Ok(())
                } else {
                    refused("that choice was not offered for this request")
                }
            }
            (Event::QuestionAsked { questions, .. }, Given::Answers(answers)) => {
                let secret = questions.iter().any(|question| question.secret);
                if put.is_some_and(|p| p.mailed) && secret && answers.is_some() {
                    refused("an answer to a secret question is never taken from the account")
                } else {
                    Ok(())
                }
            }
            _ => refused("that request is answered in another way"),
        }
    }

    /// Whether a request put back on resume was let go because the
    /// conversation went on on another machine, which answers it alone: a
    /// move is recorded for the conversation and the request is no longer
    /// kept. One asked here after the move is kept, and answered here.
    fn went_elsewhere(&self, request: &str) -> bool {
        match (&self.keeping, self.keeps_for()) {
            (Some(keeping), Some(conversation)) => {
                crate::kept_asks::went(&keeping.file, conversation)
                    && !crate::kept_asks::holds_request(&keeping.file, conversation, request)
            }
            _ => false,
        }
    }

    /// The request, when it was asked before the restart and still waits.
    fn restored(&self, request: &str) -> Option<&Event> {
        self.asking.iter().find(|asked| {
            asked_by(asked) == Some(request)
                && matches!(
                    asked,
                    Event::PermissionAsked {
                        before_restart: true,
                        ..
                    } | Event::QuestionAsked {
                        before_restart: true,
                        ..
                    }
                )
        })
    }

    /// Takes a command's event: keeps the queued and running ones, and the
    /// running one's output up to a limit, and fills in the output a last
    /// event leaves out with what was kept. None when nothing goes out.
    fn commanded(&mut self, event: Event) -> Option<Event> {
        match event {
            Event::CommandOutput { command, mut delta } => {
                let Some(Event::Command {
                    output, truncated, ..
                }) = self
                    .commands
                    .iter_mut()
                    .find(|known| command_of(known) == Some(&command))
                else {
                    return None;
                };
                if *truncated {
                    return None;
                }
                let output = output.get_or_insert_with(String::new);
                *truncated = cut(&mut delta, COMMAND_KEEP.saturating_sub(output.len()));
                output.push_str(&delta);
                (!delta.is_empty()).then_some(Event::CommandOutput { command, delta })
            }
            Event::Command {
                command,
                state,
                text,
                exit_code,
                mut output,
                mut truncated,
                error,
            } => {
                if let Some(phone) = self.phone_commands.get(&command) {
                    phone.changed(state);
                    if state.over() {
                        self.phone_commands.remove(&command);
                    }
                }
                let at = self
                    .commands
                    .iter()
                    .position(|known| command_of(known) == Some(&command));
                if let Some(Event::Command {
                    output: kept,
                    truncated: cut_short,
                    ..
                }) = at.map(|at| self.commands.remove(at))
                {
                    if output.is_none() {
                        output = kept;
                        truncated |= cut_short;
                    }
                }
                let event = Event::Command {
                    command,
                    state,
                    text,
                    exit_code,
                    output,
                    truncated,
                    error,
                };
                if !state.over() {
                    let at = at.unwrap_or(self.commands.len());
                    self.commands.insert(at, event.clone());
                }
                Some(event)
            }
            other => Some(other),
        }
    }

    fn drop_phone_command(&mut self, id: &str, reason: &'static str, out: &mut Vec<Event>) {
        if let Some(phone) = self.phone_commands.get_mut(id) {
            let event = phone.dropped(reason);
            self.observe(event, out);
        }
    }

    fn push_state(&mut self, out: &mut Vec<Event>) {
        if let Some(state) = self.changed() {
            out.push(state);
        }
    }

    /// Finishes the open tool calls whose parent `which` picks, as failed.
    fn close(&mut self, out: &mut Vec<Event>, which: impl Fn(&Option<String>) -> bool) {
        let closing: Vec<(String, Option<String>)> = self
            .calls
            .iter()
            .filter(|(_, parent)| which(parent))
            .map(|(call, parent)| (call.clone(), parent.clone()))
            .collect();
        for (call, parent) in closing {
            self.calls.remove(&call);
            self.kinds.remove(&call);
            self.streamed.remove(&call);
            out.push(Event::ToolFinished {
                call,
                parent,
                output: String::new(),
                error: true,
                truncated: false,
                changes: vec![],
            });
        }
    }

    /// What a window that comes late reads to catch up.
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            captured_at: now_millis(),
            needs_user: None,
            briefing: None,
            state: self.state(),
            turn: self.turn,
            settings: self.settings.clone(),
            efforts: self.efforts.clone(),
            agent_settings: self.agent_settings.clone(),
            ready: self.ready.clone(),
            requests: self.asking.clone(),
            messages: self
                .pending
                .iter()
                .filter_map(|message| self.told.get(message).cloned())
                .chain(self.late_messages.values().cloned())
                .collect(),
            limits: self.limits.clone(),
            resumed_at: self.resumed_at,
            tasks: self.started.clone(),
            commands: self.commands.clone(),
            plan: self
                .plan
                .as_ref()
                .and_then(|(at, steps)| CurrentPlan::told(&self.answers, *at, steps)),
            seq: 0,
            compaction: None,
            precaution: false,
        }
    }

    /// How a message of the user's settles `request` in place of an
    /// answer, if it can: a question as answered in the chat, a page
    /// offered to open as left unopened. A permission of any other kind
    /// waits for its choice.
    fn settled_in_chat(&self, request: &str) -> Option<Choice> {
        self.asking.iter().find_map(|asked| match asked {
            Event::QuestionAsked {
                request: asking, ..
            } if asking == request => Some(Choice::Allow),
            Event::PermissionAsked {
                request: asking,
                page: Some(_),
                ..
            } if asking == request => Some(Choice::Deny),
            _ => None,
        })
    }

    /// The questions of an open question request.
    fn questions(&self, request: &str) -> Option<&[Question]> {
        self.asking.iter().find_map(|asked| match asked {
            Event::QuestionAsked {
                request: asking,
                questions,
                ..
            } if asking == request => Some(questions.as_slice()),
            _ => None,
        })
    }

    /// The window asked for the running turn to stop while none runs: a
    /// report the session waits for may never come, and stops being
    /// waited for.
    fn interrupted(&mut self, out: &mut Vec<Event>) {
        if !self.turn {
            self.reporting = false;
            self.push_state(out);
        }
    }

    /// The process is gone: whatever was open closes.
    fn end(&mut self, out: &mut Vec<Event>) {
        self.close(out, |_| true);
        if self.turn {
            self.turn = false;
            out.push(Event::TurnEnded {
                outcome: Outcome::Failed,
                error: Some("the agent ended during the turn".into()),
                total_cost_usd: None,
                duration_ms: None,
                usage: None,
                activity: Some(self.activity),
            });
        }
        let asking = std::mem::take(&mut self.asking);
        // The requests the core's end cuts off are kept for the
        // conversation's next run; any other end lets them go.
        if !self.leaving() {
            let requests: Vec<&str> = asking.iter().filter_map(asked_by).collect();
            self.forget(&requests);
        }
        for asked in asking {
            if let Some(request) = asked_by(&asked) {
                out.push(Event::Withdrawn {
                    request: request.to_string(),
                });
            }
        }
        self.told.clear();
        self.briefing_claim = None;
        for message in std::mem::take(&mut self.pending) {
            out.push(Event::message(
                &message,
                MessageState::Dropped,
                Some("the agent ended before it took the message".into()),
            ));
        }
        for known in std::mem::take(&mut self.commands) {
            if let Event::Command {
                command,
                state,
                text,
                output,
                truncated,
                ..
            } = known
            {
                let ran = state == CommandState::Running;
                if let Some(phone) = self.phone_commands.remove(&command) {
                    phone.changed(if ran {
                        CommandState::Stopped
                    } else {
                        CommandState::Dropped
                    });
                }
                out.push(Event::Command {
                    command,
                    state: if ran {
                        CommandState::Stopped
                    } else {
                        CommandState::Dropped
                    },
                    text,
                    exit_code: None,
                    output,
                    truncated,
                    error: Some(if ran {
                        "the session ended while the command ran".into()
                    } else {
                        "the session ended before the command ran".into()
                    }),
                });
            }
        }
        self.subagents.clear();
        self.started.clear();
        self.reporting = false;
        self.compacting = false;
    }
}

/// The command a command's event names.
fn command_of(event: &Event) -> Option<&String> {
    match event {
        Event::Command { command, .. } | Event::CommandOutput { command, .. } => Some(command),
        _ => None,
    }
}

/// Whether a command's event says it runs.
fn running(event: &Event) -> bool {
    matches!(
        event,
        Event::Command {
            state: CommandState::Running,
            ..
        }
    )
}

/// The task a task's start names.
fn task_of(event: &Event) -> Option<&String> {
    match event {
        Event::TaskStarted { task, .. } => Some(task),
        _ => None,
    }
}

/// A rule can answer in the same dispatch that asks. Neither side
/// of that exchange waits for the person or starts a turn for them.
fn settled_together(event: &Event, events: &[Event]) -> bool {
    match event {
        Event::Answered { request, .. } => events.iter().any(|ask| asked_by(ask) == Some(request)),
        _ => asked_by(event).is_some_and(|id| {
            events.iter().any(|e| {
                matches!(e, Event::Answered { request, .. } | Event::Withdrawn { request } if request == id)
            })
        }),
    }
}

/// Gives a request the mark of this one time it is put to the user. An
/// answer that names a mark is used only while the request with it is open:
/// ids are used again after a restart, marks never.
fn stamp(asked: &mut Event) {
    if let Event::PermissionAsked { mark, .. } | Event::QuestionAsked { mark, .. } = asked {
        *mark = Some(uuid::Uuid::new_v4().simple().to_string());
    }
}

/// The request a permission request or a question goes by.
fn asked_by(event: &Event) -> Option<&str> {
    match event {
        Event::PermissionAsked { request, .. } | Event::QuestionAsked { request, .. } => {
            Some(request)
        }
        _ => None,
    }
}

/// A line for the writer thread, and where to say whether it went.
type Line = (String, Sender<Result<(), String>>, Option<BeforePrompt>);

/// Records delivery and writes the newline that makes this prompt
/// readable by the agent. A failed newline puts the result back.
pub type BeforePrompt = Box<dyn FnOnce(&mut dyn Write) -> std::io::Result<()> + Send>;

/// What goes out of a session, in order, through the thread that talks to
/// the sink: events, the replies they explain, a mark answered with the
/// place of the last event out before it, and what runs once the
/// session's last event is out.
enum Out {
    /// Release the notification run after all earlier events reach it.
    Stop(Shutdown),
    Silent(Event),
    Event(Event),
    Reply(Sender<Result<Value, Unanswered>>, Result<Value, Unanswered>),
    Mark(Sender<(u64, Option<TurnQuestion>)>),
    Last(Box<dyn FnOnce() + Send>),
}

/// Whether an event is a streamed piece of something whose whole follows.
fn piece(event: &Event) -> bool {
    matches!(
        event,
        Event::Text { done: false, .. }
            | Event::Thinking { done: false, .. }
            | Event::ToolInput { delta: Some(_), .. }
            | Event::ToolOutput { .. }
            | Event::CommandOutput { .. }
    )
}

/// What a session has put out and the sink has not taken yet.
///
/// Putting never waits, so a command is never held up by a slow window.
/// Past [`OUTBOX_PIECES`] waiting, streamed pieces are left out, and the
/// next event to go in after them says how many; whole events and replies
/// always go in. Past [`OUTBOX_FULL`], the reader of the agent's lines
/// waits for room before it reads on.
#[derive(Default)]
struct Outbox {
    notifications: Option<Arc<crate::notifications::Host>>,
    queue: Mutex<Queue>,
    changed: Condvar,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Out>,
    /// Pieces left out since the last event that went in.
    skipped: u64,
    /// The session is over: nothing waits for room any more.
    over: bool,
}

impl Outbox {
    fn put(&self, out: Out) {
        let mut queue = self.queue.lock().expect("outbox lock");
        if let Out::Event(event) = &out {
            if piece(event) && queue.waiting.len() >= OUTBOX_PIECES {
                queue.skipped += 1;
                return;
            }
            if queue.skipped > 0 {
                let pieces = std::mem::take(&mut queue.skipped);
                queue
                    .waiting
                    .push_back(Out::Event(Event::Skipped { pieces }));
            }
        }
        queue.waiting.push_back(out);
        self.changed.notify_all();
    }

    /// The next thing to go out, once there is one.
    fn next(&self) -> Out {
        let mut queue = self.queue.lock().expect("outbox lock");
        loop {
            if let Some(out) = queue.waiting.pop_front() {
                self.changed.notify_all();
                return out;
            }
            queue = self.changed.wait(queue).expect("outbox lock");
        }
    }

    /// Waits while the outbox is full, unless the session is over.
    fn room(&self) {
        let mut queue = self.queue.lock().expect("outbox lock");
        while queue.waiting.len() >= OUTBOX_FULL && !queue.over {
            queue = self.changed.wait(queue).expect("outbox lock");
        }
    }

    /// The session is over: whoever waits for room stops waiting.
    fn close(&self) {
        self.queue.lock().expect("outbox lock").over = true;
        self.changed.notify_all();
    }
}

/// A message held for an agent that takes none while a turn runs. Its line
/// is made when it is handed over, so that it goes with what the session
/// runs on then.
struct Held {
    message: String,
    text: String,
    images: Vec<Image>,
    /// A command of the user's, `text` being the command.
    command: bool,
    /// A command the agent offered the user to run.
    offered: bool,
    /// Where it was sent among the others.
    order: u64,
}

/// A command of the user's that runs.
struct Running {
    command: String,
    text: String,
    /// The agent offered it to the user to run.
    offered: bool,
    /// The process group it runs in, once known: the core's own, or the
    /// agent's shell, looked for once the shell starts.
    group: Option<u32>,
    /// The agent's shell is being looked for, and was looked for at all.
    seeking: bool,
    sought: bool,
    /// When it started, in seconds since the epoch.
    since: u64,
    /// The core's own shell exited, and what it left running is given a
    /// little longer to finish its output.
    exited: bool,
    /// How it ends, once the user or its time stopped it.
    ending: Option<CommandState>,
    /// Ends the watch on its time when dropped.
    _timer: Sender<()>,
}

#[path = "integrated_move.rs"]
pub(crate) mod moving;

/// What waits for the account to say whether a phone was removed.
struct Checking {
    command: Option<String>,
    /// The messages held go on into the running turn, not after it.
    steers: bool,
}

struct Machine {
    briefing: Option<crate::briefings::Briefing>,
    slash_commands: bool,
    arm: Option<moving::Arm>,
    frozen: bool,
    driver: Box<dyn Driver>,
    tracker: Tracker,
    /// Messages held for an agent that takes none while a turn runs, in
    /// the order sent.
    held: VecDeque<Held>,
    /// Held messages steered into the running turn, in the order sent,
    /// until the agent takes each or will not: one it will not take is
    /// held again.
    steered: Vec<Held>,
    /// The questions a message steered into the running turn answers in
    /// place of an answer, by the message: settled once the agent takes
    /// the message, and left open where it does not.
    replying: HashMap<String, Vec<String>>,
    /// The account is being asked whether the phone of a message held here
    /// was removed. Nothing more is handed over before it is known.
    checking: Option<Checking>,
    /// The phone the account just said was not removed, while what waited
    /// for that is handed over. What stays held is asked about again.
    vouched: Option<Asks>,
    /// The message last handed over to such an agent, until the agent
    /// names it in a turn or drops it, or the core gives up on it. Nothing
    /// more is handed over before.
    handed: Option<String>,
    /// Where a message handed over is told to the watch that gives up on
    /// it, with when it is due; None where nothing watches.
    handovers: Option<Sender<(String, Instant)>>,
    quiet_since: Instant,
    confirmations: HashMap<String, Instant>,
    /// Where the driver's wish to look again is told to the watch that
    /// wakes it then; None where nothing watches.
    laters: Option<Sender<Instant>>,
    /// Control requests waiting for their reply, by key.
    replies: HashMap<String, Sender<Result<Value, Unanswered>>>,
    /// Told when the agent is ready, for the watchdog that bounds the wait.
    ready: Option<Sender<()>>,
    deadlines: Deadlines,
    ended: bool,
    /// Why the process ended, where it ended badly by itself or the core
    /// ended it for a reason of its own.
    said: Option<String>,
    /// The session is going back, from the moment it was found at rest to
    /// the answer: no message or compaction is taken meanwhile.
    going_back: bool,
    /// How many messages and commands were held, for the order of those
    /// held again.
    holds: u64,
    /// The user's command that runs. One runs at a time, and what is sent
    /// meanwhile waits.
    running: Option<Running>,
    /// How the core runs a command of the user's, for an agent that runs
    /// none itself; None where it runs none.
    shell: Option<Shell>,
    /// The agent's process.
    agent: Option<u32>,
    /// The core's home and the session's token, by which a team's run
    /// that has the session as a member follows the conversation it is on.
    run: Option<(PathBuf, String)>,
    /// Calls the user allowed after a restart cut off their request: the
    /// agent's next request for the same tool with the same input is
    /// answered so, once, until the turn ends.
    allowed: Vec<Allowed>,
    /// Requests asked before the restart whose answer is on its way to the
    /// agent, which a second answer leaves alone.
    answering: Vec<String>,
    /// The user's messages not taken yet, each with when it was written.
    wrote: HashMap<String, Wrote>,
    /// When each message not taken yet was sent, whoever it is from, for
    /// its place among others as the session moves.
    sent: HashMap<String, u64>,
    /// Where the messages from other devices are kept.
    taken: Option<Arc<Taken>>,
    /// The conversation it was launched in, where that has its id already.
    launched: Option<String>,
    origin: Option<(Arc<crate::session_store::SessionStore>, String)>,
}

/// A message of the user's on its way to the agent.
struct Wrote {
    at: u64,
    /// Given for a message whose device said when it was written, which the
    /// agent is told where it reads it late: what the session went through
    /// between then and this run.
    phone: Option<crate::late::Before>,
    /// Supplied separately from the text sent to the agent.
    request: Option<String>,
}

impl Machine {
    fn link_briefing(&mut self, id: &str) {
        if let (Some((store, project)), Some((_, token)), Some(state)) =
            (self.origin.take(), &self.run, &self.briefing)
        {
            if let Err(error) = store.link_briefing(id, &state.from, None, Some((token, &project)))
            {
                eprintln!("chord: {error}");
            }
        }
    }

    fn keep_briefing(&self) {
        if let (Some((home, token)), Some(state), Some(id)) = (
            &self.run,
            &self.briefing,
            self.tracker
                .conversation()
                .or_else(|| self.launched.clone()),
        ) {
            crate::briefings::keep(home, token, &id, state);
        }
    }

    fn briefing_for(&mut self, message: &str, text: &str, images: &[Image]) -> Option<String> {
        let state = self.briefing.as_ref()?;
        if self.tracker.briefing_claim.is_some()
            || state.message.as_deref().is_some_and(|id| id != message)
        {
            return None;
        }
        if self.slash_commands && images.is_empty() {
            if let Some(word) = text
                .split_whitespace()
                .next()
                .filter(|_| text.starts_with('/'))
            {
                let name = &word[1..];
                if self.tracker.offers(name).unwrap_or_else(|| {
                    let mut chars = name.chars();
                    chars
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                        && chars.all(|c| c.is_ascii_alphanumeric() || "_:-".contains(c))
                }) {
                    return None;
                }
            }
        }
        self.tracker.briefing_claim = Some(message.into());
        Some(state.join(text))
    }

    /// The agent has taken the message, either on its own or at turn start.
    fn received_briefing(&mut self, event: &Event) {
        let carries = |id: &String| {
            self.tracker.briefing_claim.as_ref() == Some(id)
                || self.tracker.late_briefings.contains(id)
        };
        let received = match event {
            Event::Message {
                message,
                state: MessageState::Taken,
                ..
            } if carries(message) => Some(message),
            Event::TurnStarted { messages } => messages.iter().find(|id| carries(id)),
            _ => None,
        };
        if let (Some(id), Some(state)) = (received, &mut self.briefing) {
            state.message = Some(id.clone());
            self.tracker.briefing_claim = None;
            self.tracker.late_briefings.clear();
            self.keep_briefing();
        }
    }

    /// A queued message was announced with the sender's words. Update it
    /// once the account has cleared it and it reaches the front.
    fn retell(&mut self, held: &Held, words: &str) -> Option<Event> {
        let event = self.tracker.told.get_mut(&held.message)?;
        if let Event::Message { text, .. } = event {
            *text = Some(words.into());
        }
        Some(event.clone())
    }

    /// A queued message replaces the request only as it goes to the driver.
    fn handed_request(&mut self, message: &str) {
        let request = self
            .wrote
            .get(message)
            .and_then(|wrote| wrote.request.as_deref());
        self.driver.requested(request.unwrap_or_default());
    }

    /// What goes to the agent for the user's words `text`, written down as
    /// on its way. Fails where the message may not go.
    fn handing(&mut self, message: &str, text: &str) -> Result<String, String> {
        if let Some(taken) = &self.taken {
            taken.handing(
                message,
                self.tracker
                    .conversation()
                    .as_deref()
                    .or(self.launched.as_deref()),
                self.agent.and_then(crate::processes::named).as_deref(),
            )?;
        }
        let Some(wrote) = self.wrote.get(message) else {
            return Ok(text.to_string());
        };
        let note = wrote
            .phone
            .filter(|_| !self.is_command(text))
            .and_then(|before| {
                let waiting = self
                    .held
                    .iter()
                    .filter(|held| held.message != message)
                    .filter_map(|held| self.wrote.get(&held.message))
                    .map(|wrote| wrote.at);
                self.tracker
                    .past
                    .note(wrote.at, now_millis(), before, waiting)
            });
        self.tracker.past.gave(message, wrote.at);
        Ok(match note {
            Some(note) => crate::late::noted(&note, text),
            None => text.to_string(),
        })
    }

    /// The harness did not take the words it was handed: they wait here.
    fn unhand(&mut self, message: &str) {
        self.tracker.past.took_back(message);
        if let Some(taken) = self.taken.as_ref().filter(|taken| taken.is_open(message)) {
            if let Err(error) = taken.unhand(message) {
                eprintln!("chord: {error}");
            }
        }
    }

    /// Whether the harness reads the words as a command, which a line ahead
    /// of them would make plain words.
    fn is_command(&self, text: &str) -> bool {
        let Some(name) = text.trim_start().strip_prefix('/') else {
            return self.driver.goal_command(text);
        };
        let name = name.split_whitespace().next().unwrap_or_default();
        self.driver.goal_command(text) || self.tracker.offers(name) != Some(false)
    }

    /// Starts another full interval in which the agent may take a queued message.
    fn wait_for_receipt(&mut self, message: &str, now: Instant) {
        let due = now + Duration::from_secs(120);
        self.confirmations.insert(message.to_string(), due);
        if let Some(handovers) = &self.handovers {
            let _ = handovers.send((message.to_string(), due));
        }
    }

    /// Hands a message over: nothing more goes until the agent names it,
    /// or the time it has to do so runs out.
    fn hand(&mut self, message: String) {
        if let Some(handovers) = &self.handovers {
            let _ = handovers.send((message.clone(), Instant::now() + self.deadlines.handover));
        }
        self.handed = Some(message);
    }

    fn new(driver: Box<dyn Driver>, ready: Option<Sender<()>>, deadlines: Deadlines) -> Self {
        Self {
            deadlines,
            driver,
            tracker: Tracker::default(),
            held: VecDeque::new(),
            steered: Vec::new(),
            replying: HashMap::new(),
            checking: None,
            vouched: None,
            handed: None,
            handovers: None,
            quiet_since: Instant::now(),
            confirmations: HashMap::new(),
            laters: None,
            replies: HashMap::new(),
            ready,
            ended: false,
            said: None,
            arm: None,
            frozen: false,
            briefing: None,
            slash_commands: false,
            going_back: false,
            holds: 0,
            running: None,
            shell: None,
            agent: None,
            run: None,
            allowed: Vec::new(),
            answering: Vec::new(),
            wrote: HashMap::new(),
            sent: HashMap::new(),
            taken: None,
            launched: None,
            origin: None,
        }
    }

    /// Ends the turn held open here where the driver knows that none runs:
    /// the agent has no turn to end, and what waits for this one to end
    /// would wait for good. Whether there was one.
    fn end_stale_turn(&mut self, outcome: Outcome, out: &mut Vec<Event>) -> bool {
        let stale = self.tracker.turn && self.driver.at_rest();
        if stale {
            self.allowed.clear();
            self.tracker.observe(
                Event::TurnEnded {
                    outcome,
                    error: None,
                    total_cost_usd: None,
                    duration_ms: None,
                    usage: None,
                    activity: None,
                },
                out,
            );
        }
        stale
    }

    /// Holds a message or a command, after those held before.
    fn hold(&mut self, message: &str, text: &str, images: &[Image], command: bool) {
        self.holds += 1;
        self.held.push_back(Held {
            message: message.to_string(),
            text: text.to_string(),
            images: images.to_vec(),
            command,
            offered: false,
            order: self.holds,
        });
    }

    fn wake_after_interrupt(&self) {
        if let (Some(delay), Some(laters)) = (self.driver.interrupt_timeout(), &self.laters) {
            let _ = laters.send(Instant::now() + delay);
        }
    }

    /// Whether a message of the user's waits, a command not being one.
    fn holds_message(&self) -> bool {
        self.held.iter().any(|held| !held.command)
    }

    /// Whether a message that answers the questions `replying` in place of
    /// an answer goes into the running turn: the agent steers such a reply,
    /// the turn waits on those questions and nothing else, and no command
    /// of the user's, record or compaction comes before the message.
    fn steers_reply(&self, replying: &[String]) -> bool {
        self.driver.steers_replies()
            && self.tracker.turn
            && !self.tracker.compacting
            && self.commanding().is_none()
            && !self.driver.recording()
            && !self.tracker.asking.is_empty()
            && self.tracker.asking.iter().all(|asked| match asked {
                Event::QuestionAsked { request, .. }
                | Event::PermissionAsked {
                    request,
                    page: Some(_),
                    ..
                } => replying.contains(request),
                _ => false,
            })
    }

    /// Whether a command of the user's runs or waits.
    fn commanding(&self) -> Option<&'static str> {
        if self.running.is_some() {
            Some("a command runs")
        } else if self.held.iter().any(|held| held.command) {
            Some("a command waits")
        } else {
            None
        }
    }
}

struct Live {
    /// Where the messages from other devices are kept.
    taken: Option<Arc<Taken>>,
    id: String,
    /// The session itself, for the threads a command of the user's runs
    /// on.
    me: Weak<Live>,
    machine: Mutex<Machine>,
    /// What goes out, in the order it is put here, which is always under
    /// the machine's lock. A sink that is slow holds up only the thread
    /// that empties it, and the reader once too much waits.
    outbox: Arc<Outbox>,
    /// None once stdin is closed.
    writer: Mutex<Option<Sender<Line>>>,
    kill: Mutex<Sender<()>>,
    /// Set when the session is ended on purpose: by a stop, or by the core
    /// after saying why.
    stopping: AtomicBool,
    /// The client that stopped the session, where a client of a daemon
    /// did.
    stopped_by: Mutex<Option<By>>,
    deadlines: Deadlines,
    /// Set once the process is gone and the session's last event has gone
    /// out.
    over: Mutex<bool>,
    gone: Condvar,
}

impl Live {
    fn new(
        id: String,
        machine: Machine,
        outbox: Arc<Outbox>,
        writer: Sender<Line>,
        kill: Sender<()>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            id,
            me: me.clone(),
            taken: machine.taken.clone(),
            deadlines: machine.deadlines,
            machine: Mutex::new(machine),
            outbox,
            writer: Mutex::new(Some(writer)),
            kill: Mutex::new(kill),
            stopping: AtomicBool::new(false),
            stopped_by: Mutex::new(None),
            over: Mutex::new(false),
            gone: Condvar::new(),
        })
    }

    /// Waits until the process is gone and the session's last event has
    /// gone out, or `by` passes. Whether it was.
    fn wait_gone(&self, by: Instant) -> bool {
        let mut over = self.over.lock().expect("over lock");
        while !*over {
            let left = by.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            over = self.gone.wait_timeout(over, left).expect("over lock").0;
        }
        true
    }

    /// Tells what happened, and writes down what became of the messages from
    /// other devices.
    fn emit(&self, events: &[Event]) {
        for event in events {
            match event {
                Event::TurnStarted { messages } => {
                    for message in messages {
                        self.settle(message, State::Given);
                    }
                }
                Event::Message { message, state, .. } => match state {
                    MessageState::Taken => self.settle(message, State::Given),
                    MessageState::Withdrawn | MessageState::Dropped => {
                        self.settle(message, State::Passed)
                    }
                    MessageState::Sent | MessageState::Queued => {}
                },
                _ => {}
            }
        }
        self.tell(events);
    }

    fn settle(&self, message: &str, state: State) {
        if let Some(taken) = self
            .taken
            .as_ref()
            .filter(|taken| taken.counts(message, state))
        {
            taken.settle(message, state);
        }
    }

    /// Tells what happened.
    fn tell(&self, events: &[Event]) {
        for event in events {
            let silent = settled_together(event, events);
            self.put(if silent {
                Out::Silent(event.clone())
            } else {
                Out::Event(event.clone())
            });
        }
    }

    fn put(&self, out: Out) {
        self.outbox.put(out);
    }

    /// Queues a line for stdin, and hands back where to hear whether it
    /// went. Called under the machine's lock, so lines go in the order the
    /// state changed.
    fn enqueue(&self, line: String) -> Result<Receiver<Result<(), String>>, String> {
        self.queue_line(line, None)
    }

    fn queue_line(
        &self,
        line: String,
        before: Option<BeforePrompt>,
    ) -> Result<Receiver<Result<(), String>>, String> {
        let (sent, went) = mpsc::channel();
        self.writer
            .lock()
            .expect("writer lock")
            .as_ref()
            .ok_or("the session is closing")?
            .send((line, sent, before))
            .map_err(|_| "the agent is gone".to_string())?;
        Ok(went)
    }

    /// Takes one line from the agent's stdout.
    fn take(&self, line: &str) {
        let mut machine = self.machine.lock().expect("machine lock");
        if machine.ended {
            return;
        }
        machine.quiet_since = Instant::now();
        let reading = machine.driver.read(line);
        self.absorb(&mut machine, reading);
    }

    /// Passes the driver the next bytes of a line too long to read.
    fn skipping(&self, bytes: &[u8]) {
        let mut machine = self.machine.lock().expect("machine lock");
        if !machine.ended {
            machine.quiet_since = Instant::now();
            machine.driver.skipping(bytes);
        }
    }

    /// Whether the driver does without a line too long to read that begins
    /// with these bytes.
    fn does_without(&self, head: &[u8]) -> bool {
        let machine = self.machine.lock().expect("machine lock");
        machine.driver.does_without(head)
    }

    /// The end of a line too long to read.
    fn skipped(&self) {
        let mut machine = self.machine.lock().expect("machine lock");
        if machine.ended {
            return;
        }
        let reading = machine.driver.skipped();
        self.absorb(&mut machine, reading);
    }

    /// Acts on what the driver made of a line.
    fn absorb(&self, machine: &mut Machine, reading: Reading) {
        if reading.refuse_offers {
            machine.tracker.offers.refuse_turn();
        }
        if let Some(history) = reading.command_history {
            machine.tracker.offers.replay = Some(history);
        }
        if !reading.events.is_empty() || !reading.writes.is_empty() {
            machine.quiet_since = Instant::now();
        }
        if let (Some(after), Some(laters)) = (reading.again, &machine.laters) {
            let _ = laters.send(Instant::now() + after);
        }
        for line in reading.writes {
            // Nothing waits on these: the agent is reading, since it just
            // asked, and a failure shows as the session ending.
            let _ = self.enqueue(line);
        }
        let mut out = Vec::new();
        let mut taken = Vec::new();
        for event in reading.events {
            // Also of a message given up on, which no event tells of.
            match &event {
                Event::TurnStarted { messages } => {
                    for message in messages {
                        self.settle(message, State::Given);
                    }
                }
                Event::Message {
                    message,
                    state: MessageState::Taken,
                    ..
                } => self.settle(message, State::Given),
                _ => {}
            }
            if let Event::Message {
                message,
                state: MessageState::Taken,
                ..
            } = &event
            {
                if let Some(requests) = machine.replying.remove(message) {
                    // The client that sent it, as its own telling said,
                    // read before taking it in lets that go.
                    let by = match machine.tracker.told.get(message) {
                        Some(Event::Message { by, .. }) => by.clone(),
                        _ => None,
                    };
                    taken.push((message.clone(), requests, by));
                }
            }
            machine.received_briefing(&event);
            if machine
                .briefing
                .as_ref()
                .is_some_and(|b| b.message.is_none() && !b.spoken)
                && machine.tracker.briefing_claim.is_none()
                && (matches!(event, Event::ToolStarted { .. })
                    || matches!(&event, Event::TurnEnded { usage: Some(u), .. } if u.output_tokens > 0 || u.reasoning_tokens > 0))
            {
                machine.briefing.as_mut().unwrap().spoken = true;
                machine.keep_briefing();
            }
            if let Event::Ready { session_id, .. } = &event {
                if let (Some((home, token)), Some(state)) = (&machine.run, &machine.briefing) {
                    crate::briefings::keep(home, token, session_id, state);
                    machine.link_briefing(session_id);
                }
                if let Some(ready) = machine.ready.take() {
                    let _ = ready.send(());
                }
                // Where the store cannot be written the member keeps the
                // id it had, and a lead's call by the new one is asked.
                if let Some((home, token)) = &machine.run {
                    let _ = crate::run::went_on(home, token, session_id);
                }
            }
            match &event {
                // The agent's shell for the user's command started, which
                // the window was told when the command was handed over.
                Event::Command {
                    state: CommandState::Running,
                    ..
                } => {
                    self.find_group(machine, false);
                    continue;
                }
                Event::CommandOutput { .. } => self.find_group(machine, false),
                _ => {}
            }
            let event = Self::ended_command(machine, event);
            if matches!(event, Event::TurnEnded { .. }) {
                machine.allowed.clear();
            }
            let answered = self.allowed_before(machine, &event);
            machine.tracker.observe(bounded(event), &mut out);
            if let Some(answered) = answered {
                machine.tracker.observe(answered, &mut out);
            }
        }
        self.unsteer(machine, reading.unsteered, &mut out);
        // A reply the agent took settles its questions; one it would not
        // take, or that went otherwise, leaves them open.
        for (message, requests, by) in taken {
            let (answered, _) = settle_in_chat(self, machine, &requests, &message, by);
            for answered in answered {
                machine.tracker.observe(answered, &mut out);
            }
        }
        let steered: Vec<String> = machine
            .steered
            .iter()
            .map(|held| held.message.clone())
            .collect();
        // A reply behind one whose phone is asked about is steered after.
        let checked: Vec<String> = match &machine.checking {
            Some(Checking { steers: true, .. }) => {
                let held = machine.held.iter();
                held.map(|held| held.message.clone()).collect()
            }
            _ => vec![],
        };
        machine
            .replying
            .retain(|message, _| steered.contains(message) || checked.contains(message));
        if let Some((kind, message)) = reading.fatal {
            // Said once, as `abandon` does, and ended as `stop` ends it:
            // stdin closes once what is queued has gone, and an agent still
            // there a little later is asked to end. Nothing held is handed
            // over any more.
            if !self.stopping.swap(true, Ordering::SeqCst) {
                machine.said.get_or_insert_with(|| message.clone());
                out.push(Event::Error { kind, message });
                self.writer.lock().expect("writer lock").take();
                let kill = self.kill.lock().expect("kill lock").clone();
                let grace = self.deadlines.stop_grace;
                std::thread::spawn(move || {
                    std::thread::sleep(grace);
                    let _ = kill.send(());
                });
            }
        } else {
            machine.end_stale_turn(Outcome::Done, &mut out);
            self.release(machine, &mut out);
        }
        self.emit(&out);
        // After the events, so whoever waits on a reply wakes to a stream
        // that already holds what the reply changed.
        for (key, reply) in reading.replies {
            if let Some(waiting) = machine.replies.remove(&key) {
                self.put(Out::Reply(waiting, reply.map_err(Unanswered::from)));
            }
        }
    }

    /// Steers every held message into the running turn, in the order sent,
    /// and hands back where to hear the last of their lines went. One the
    /// driver cannot make a line of stays held, with those after it. So
    /// does one whose phone the account is asked about first, unless it is
    /// `new`, which came just now: they go once it answered.
    fn steer(
        &self,
        machine: &mut Machine,
        new: Option<&str>,
    ) -> Result<Option<Receiver<Result<(), String>>>, String> {
        let mut went = None;
        if let Some(checking) = &mut machine.checking {
            checking.steers = true;
            return Ok(None);
        }
        while let Some(held) = machine.held.pop_front() {
            if held.command {
                machine.held.push_front(held);
                break;
            }
            if !machine.tracker.pending.contains(&held.message) {
                continue;
            }
            if new != Some(held.message.as_str()) {
                if let Some(asks) = self.asks_first(machine, &held.message) {
                    machine.held.push_front(held);
                    self.check(machine, asks, true, None);
                    return Ok(went);
                }
            }
            let joined = machine.briefing_for(&held.message, &held.text, &held.images);
            let handed = machine.handing(&held.message, joined.as_deref().unwrap_or(&held.text));
            let line = handed.and_then(|text| {
                let line = machine.driver.steer(&held.message, &text, &held.images);
                if line.is_err() {
                    machine.unhand(&held.message);
                }
                line
            });
            match line {
                Ok(line) => {
                    if let Some(event) = joined.and_then(|words| machine.retell(&held, &words)) {
                        self.tell(&[event]);
                    }
                    machine.wake_after_interrupt();
                    went = Some(self.queue_line(line, machine.driver.before_prompt())?);
                    machine.handed_request(&held.message);
                    // Given the time a message handed over has to be named,
                    // so that one the agent never answers holds up nothing.
                    if let Some(handovers) = &machine.handovers {
                        let _ = handovers.send((
                            held.message.clone(),
                            Instant::now() + self.deadlines.handover,
                        ));
                    }
                    machine.steered.push(held);
                }
                Err(error) => {
                    if joined.is_some() {
                        machine.tracker.briefing_claim = None;
                    }
                    machine.held.push_front(held);
                    if went.is_none() {
                        return Err(error);
                    }
                    break;
                }
            }
        }
        went.map(Some).ok_or_else(|| "no message waits".to_string())
    }

    /// The phone of a message that waited here, where the account must say
    /// that it was not removed before the message goes.
    fn asks_first(&self, machine: &Machine, message: &str) -> Option<Asks> {
        let asks = self.taken.as_ref()?.asks_first(message)?;
        let vouched = machine.vouched.as_ref();
        (!vouched.is_some_and(|said| said.answers(&asks))).then_some(asks)
    }

    /// Has the account asked what `asks` names on a thread of its own, after which
    /// what is held goes on, into the running turn where it `steers`.
    fn check(&self, machine: &mut Machine, asks: Asks, steers: bool, command: Option<String>) {
        let (Some(live), Some(taken)) = (self.me.upgrade(), self.taken.clone()) else {
            return;
        };
        machine.checking = Some(Checking { steers, command });
        let asked = std::thread::Builder::new()
            .name("phone".into())
            .spawn(move || {
                let said = taken.ask(&asks);
                live.checked(&taken, &asks, said);
            });
        if let Err(error) = asked {
            eprintln!("chord: a phone is not asked about: {error}");
            machine.checking = None;
        }
    }

    /// The account was asked what `asks` names. Where it was removed its held
    /// messages are dropped, and where that is not known they wait outside
    /// the run, so that they hold up nothing.
    fn checked(&self, taken: &Taken, asks: &Asks, said: Vouched) {
        let mut machine = self.machine.lock().expect("machine lock");
        let machine = &mut *machine;
        let Some(checking) = machine.checking.take() else {
            return;
        };
        if machine.arm.is_some() {
            return;
        }
        let mut out = Vec::new();
        let mut waiting = Vec::new();
        if let Some(id) = &checking.command {
            if said != Vouched::Yes {
                if let Some(at) = machine
                    .held
                    .iter()
                    .position(|held| held.command && held.message == *id)
                {
                    machine.held.remove(at);
                    let reason = match said {
                        Vouched::Removed => phone_command_run::REMOVED,
                        _ => phone_command_run::ACCOUNT,
                    };
                    machine.tracker.drop_phone_command(id, reason, &mut out);
                }
            }
        } else if said != Vouched::Yes {
            let (of_phone, others) =
                std::mem::take(&mut machine.held)
                    .into_iter()
                    .partition(|held| {
                        !held.command && taken.concerns(&held.message, &asks.phone, said)
                    });
            machine.held = others;
            let of_phone: VecDeque<Held> = of_phone;
            for Held { message, .. } in of_phone {
                machine.replying.remove(&message);
                let Vouched::Unknown(why) = said else {
                    let why = crate::api::REMOVED.to_string();
                    machine.tracker.observe(
                        Event::message(&message, MessageState::Dropped, Some(why)),
                        &mut out,
                    );
                    continue;
                };
                let mut told = machine.tracker.told.get(&message).cloned();
                if let Some(Event::Message { state, waits, .. }) = &mut told {
                    (*state, *waits) = (MessageState::Queued, Some(why));
                }
                machine.tracker.refused(&message);
                machine.tracker.past.took_back(&message);
                machine.wrote.remove(&message);
                taken.leave(&message);
                if let Some(told) = told {
                    machine.tracker.late_messages.insert(message, told.clone());
                    waiting.push(told);
                }
            }
        }
        machine.vouched =
            (checking.command.is_none() && said == Vouched::Yes).then(|| asks.clone());
        if checking.steers && machine.tracker.turn {
            // One that cannot be steered stays held for the turn's end.
            let _ = self.steer(machine, None);
        }
        if checking.command.is_some() || !checking.steers || !machine.tracker.turn {
            let approved = checking.command.as_deref().filter(|_| said == Vouched::Yes);
            self.release_checked(machine, &mut out, approved);
        }
        machine.vouched = None;
        machine.tracker.push_state(&mut out);
        self.emit(&out);
        self.tell(&waiting);
        if !waiting.is_empty() {
            taken.waits_outside();
        }
    }

    /// Drops a message held here whose phone was removed. False where it is
    /// not held.
    fn drop_removed(&self, message: &str) -> bool {
        let mut machine = self.machine.lock().expect("machine lock");
        let machine = &mut *machine;
        let of = |held: &Held| !held.command && held.message == message;
        let Some(at) = machine.held.iter().position(of) else {
            return false;
        };
        machine.held.remove(at);
        machine.replying.remove(message);
        let mut out = Vec::new();
        machine.tracker.observe(
            Event::message(
                message,
                MessageState::Dropped,
                Some(crate::api::REMOVED.into()),
            ),
            &mut out,
        );
        self.release(machine, &mut out);
        machine.tracker.push_state(&mut out);
        self.emit(&out);
        true
    }

    /// Holds again the steered messages the agent did not take, ahead of
    /// those held since, and says once why the agent would not.
    fn unsteer(
        &self,
        machine: &mut Machine,
        unsteered: Vec<(String, Option<String>)>,
        out: &mut Vec<Event>,
    ) {
        let mut why = None;
        for (message, said) in unsteered {
            if let Some(at) = machine
                .steered
                .iter()
                .position(|held| held.message == message)
            {
                let held = machine.steered.remove(at);
                if machine.tracker.pending.contains(&held.message) {
                    machine.tracker.observe(
                        Event::message(&held.message, MessageState::Queued, None),
                        out,
                    );
                    machine.unhand(&held.message);
                    if machine.tracker.briefing_claim.as_deref() == Some(&held.message) {
                        machine.tracker.briefing_claim = None;
                        out.extend(machine.retell(&held, &held.text));
                    }
                    machine.held.push_front(held);
                    if let Some(said) = said {
                        why.get_or_insert(said);
                    }
                }
            }
        }
        // Put back in the order they were sent.
        machine
            .held
            .make_contiguous()
            .sort_by_key(|held| held.order);
        let pending = machine.tracker.pending.clone();
        machine
            .steered
            .retain(|held| pending.contains(&held.message));
        if let Some(why) = why {
            machine.tracker.observe(
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: format!(
                        "The agent did not take the message into the running turn ({why}), so it waits for the turn to end."
                    ),
                },
                out,
            );
        }
    }

    /// Hands the agent what is held, in the order sent, once it is ready
    /// and no command of the user's runs. A command goes at once to the
    /// core's own runner, and to an agent that runs it itself once no
    /// turn runs or is on its way and it has named the message handed
    /// over before. A
    /// message waits for a command the core ran to be recorded, and, for
    /// an agent that takes none while a turn runs, for the same as a
    /// command. One the driver cannot make a line of is dropped, and the
    /// next one goes.
    ///
    /// A phone's message waited here, so it goes only once the account said
    /// that the phone was not removed meanwhile.
    fn release(&self, machine: &mut Machine, out: &mut Vec<Event>) {
        self.release_checked(machine, out, None);
    }

    /// The answer covers only the command that was waiting when asked.
    fn release_checked(&self, machine: &mut Machine, out: &mut Vec<Event>, approved: Option<&str>) {
        if machine.arm.is_some() || machine.checking.is_some() {
            return;
        }
        if let Some(message) = &machine.handed {
            if !machine.tracker.pending.contains(message) {
                machine.handed = None;
            }
        }
        if self.stopping.load(Ordering::SeqCst) {
            return;
        }
        if machine.ready.is_none()
            && !machine.tracker.turn
            && machine.handed.is_none()
            && !machine.driver.awaiting_hold()
        {
            let next = machine.held.front().map(|held| held.message.as_str());
            if let Some((line, events)) = machine.driver.command_turn(next) {
                // A failed write ends the session and fails the open turn.
                let _ = self.queue_line(line, machine.driver.before_prompt());
                for event in events {
                    machine.tracker.observe(event, out);
                }
            }
        }
        let holding = !machine.driver.takes_while_busy();
        let mut delivered = false;
        loop {
            // The line follows the last of the messages written, and one
            // with no message left to follow is dropped.
            if delivered && machine.held.front().is_none_or(|next| next.command) {
                if let Some(line) = machine.driver.after_delivery() {
                    let _ = self.enqueue(line);
                }
                delivered = false;
            }
            if !machine.holds_message() {
                machine.driver.after_delivery();
            }
            if machine.ready.is_some() || machine.running.is_some() {
                return;
            }
            let Some(front) = machine.held.front() else {
                return;
            };
            let busy = machine.tracker.turn || machine.handed.is_some();
            if front.command {
                if machine.driver.runs_commands() && (busy || machine.driver.recording()) {
                    return;
                }
                // Only a command that actually waited has a queued event.
                // Ask outside the machine lock and recheck the offer on return.
                let id = &front.message;
                if let Some(phone) = machine.tracker.phone_commands.get(id) {
                    let waited = machine
                        .tracker
                        .commands
                        .iter()
                        .any(|e| command_of(e) == Some(id));
                    if waited && approved != Some(id.as_str()) {
                        let asks = Asks {
                            phone: phone.device.clone(),
                            along: false,
                        };
                        let id = id.clone();
                        self.check(machine, asks, false, Some(id.clone()));
                        if machine.checking.is_some() {
                            return;
                        }
                        machine.held.pop_front();
                        machine
                            .tracker
                            .drop_phone_command(&id, phone_command_run::ACCOUNT, out);
                        continue;
                    }
                }
                let held = machine.held.pop_front().expect("held");
                self.start_command(machine, held, out);
                continue;
            }
            if !machine.tracker.pending.contains(&front.message) {
                machine.held.pop_front();
                continue;
            }
            if machine.driver.awaiting_hold() || machine.driver.recording() || (holding && busy) {
                return;
            }
            if let Some(asks) = self.asks_first(machine, &front.message) {
                self.check(machine, asks, false, None);
                return;
            }
            let held = machine.held.pop_front().expect("held");
            let joined = machine.briefing_for(&held.message, &held.text, &held.images);
            if let Some(words) = &joined {
                out.extend(machine.retell(&held, words));
            }
            let handed = machine.handing(&held.message, joined.as_deref().unwrap_or(&held.text));
            match handed.and_then(|text| machine.driver.message(&held.message, &text, &held.images))
            {
                Ok(line) => {
                    // A failure to write shows as the session ending.
                    let _ = self.queue_line(line, machine.driver.before_prompt());
                    machine.handed_request(&held.message);
                    if holding {
                        machine.hand(held.message);
                    }
                    delivered = true;
                }
                Err(error) => {
                    if let Some(taken) = &machine.taken {
                        let why = chord_link::account_inbox::Why::Refused;
                        taken.settle_untold(&held.message, State::Refused, why);
                        let row = taken.row(&held.message).ok().flatten();
                        if let (Some(host), Some(row)) = (&self.outbox.notifications, row) {
                            host.row_not_sent(&row, why);
                        }
                    }
                    machine.tracker.observe(
                        Event::message(&held.message, MessageState::Dropped, Some(error)),
                        out,
                    )
                }
            }
        }
    }

    /// Starts a command of the user's: the agent runs it, or the core
    /// does. One that cannot start fails.
    fn start_command(&self, machine: &mut Machine, held: Held, out: &mut Vec<Event>) {
        let Held {
            message: command,
            text,
            offered,
            ..
        } = held;
        if let Some(phone) = machine.tracker.phone_commands.get(&command) {
            let checked =
                if self.stopping.load(Ordering::SeqCst) || machine.frozen || machine.going_back {
                    Err(phone_command_run::CLOSED)
                } else {
                    phone.check(
                        machine.tracker.conversation(),
                        &machine.tracker.offers,
                        false,
                    )
                };
            if let Err(reason) = checked {
                machine.tracker.drop_phone_command(&command, reason, out);
                return;
            }
        }
        let started = if machine.driver.runs_commands() {
            machine
                .driver
                .run(&command, &text, machine.deadlines.command, offered)
                .and_then(|line| self.enqueue(line).map(|_| None))
        } else {
            self.run_here(machine, &command, &text).map(Some)
        };
        match started {
            Ok(group) => {
                let timer = self.time(&command, machine.deadlines.command);
                machine
                    .tracker
                    .observe(Event::command(&command, CommandState::Running, &text), out);
                machine.running = Some(Running {
                    command,
                    text,
                    offered,
                    group,
                    seeking: false,
                    sought: false,
                    since: now_seconds(),
                    exited: false,
                    ending: None,
                    _timer: timer,
                });
            }
            Err(error) => machine.tracker.observe(
                Event::Command {
                    command,
                    state: CommandState::Failed,
                    text,
                    exit_code: None,
                    output: None,
                    truncated: false,
                    error: Some(error),
                },
                out,
            ),
        }
    }

    /// Runs a command of the user's in the core's own runner, and hands
    /// back its process group.
    fn run_here(&self, machine: &Machine, command: &str, text: &str) -> Result<u32, String> {
        let shell = machine
            .shell
            .as_ref()
            .ok_or("this session runs no command")?;
        let mut child = shell
            .spawn(text)
            .map_err(|e| format!("could not run the command: {e}"))?;
        let group = child.id();
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            kill_tree(&mut child);
            let _ = child.wait();
            return Err("could not read the command's output".into());
        };
        let live = self.me.clone();
        let command = command.to_string();
        let grace = self.deadlines.term_grace;
        std::thread::spawn(move || watch_command(&live, &command, child, stdout, stderr, grace));
        Ok(group)
    }

    /// Watches a command's time, and stops it once `limit` passes. The
    /// watch ends when what it hands back is dropped.
    fn time(&self, command: &str, limit: Duration) -> Sender<()> {
        let (timer, ends) = mpsc::channel::<()>();
        let live = self.me.clone();
        let command = command.to_string();
        std::thread::spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = ends.recv_timeout(limit) {
                if let Some(live) = live.upgrade() {
                    let mut machine = live.machine.lock().expect("machine lock");
                    let _ = live.halt(&mut machine, &command, CommandState::TimedOut);
                }
            }
        });
        timer
    }

    /// Stops the user's command that runs, to end as `how`. Its process
    /// group is asked to end, and killed if any of it is still there a
    /// little later; an agent that runs it is asked to stop it first, and
    /// its shell's group is ended as well, since its own stop leaves what
    /// the shell started running. A command whose shell exited already
    /// keeps how it ended, and only what it left running is ended.
    fn halt(&self, machine: &mut Machine, command: &str, how: CommandState) -> Result<(), String> {
        let runs = machine.driver.runs_commands();
        let Some(running) = machine
            .running
            .as_ref()
            .filter(|running| running.command == command)
        else {
            return Err("the command does not run".into());
        };
        if running.ending.is_some() {
            return Ok(());
        }
        if running.exited {
            // Only on Unix is a group's id kept from other processes while
            // any of the group lives; elsewhere the shell's id is free once
            // it exited.
            #[cfg(unix)]
            if let Some(group) = running.group {
                let grace = self.deadlines.term_grace;
                std::thread::spawn(move || user_command::end_group(group, grace));
            }
            return Ok(());
        }
        if runs {
            if let Some(line) = machine.driver.stop_command(command)? {
                self.enqueue(line)?;
            }
        }
        let running = machine.running.as_mut().expect("matched above");
        running.ending = Some(how);
        match running.group {
            Some(group) => {
                let grace = self.deadlines.term_grace;
                std::thread::spawn(move || user_command::end_group(group, grace));
            }
            None => self.find_group(machine, true),
        }
        Ok(())
    }

    /// Looks for the process group of the agent's shell that runs the
    /// user's command, away from the machine lock, and keeps it, so a stop
    /// or the session's end reaches what the shell started even once the
    /// agent is gone. A command stopped while it is looked for has its
    /// group ended once found, as is one whose agent ended meanwhile. It is
    /// looked for once, and `again` where an earlier look found nothing.
    fn find_group(&self, machine: &mut Machine, again: bool) {
        let Some(agent) = machine.agent else {
            return;
        };
        let Some(running) = machine.running.as_mut().filter(|running| {
            running.group.is_none() && !running.seeking && (again || !running.sought)
        }) else {
            return;
        };
        running.seeking = true;
        running.sought = true;
        let command = running.command.clone();
        let text = running.text.clone();
        let since = running.since;
        let live = self.me.clone();
        let grace = self.deadlines.term_grace;
        std::thread::spawn(move || {
            let mut group = None;
            for _ in 0..GROUP_TRIES {
                group = user_command::group_of(agent, &text, since);
                if group.is_some() {
                    break;
                }
                std::thread::sleep(GROUP_PAUSE);
            }
            let Some(live) = live.upgrade() else {
                return;
            };
            let mut machine = live.machine.lock().expect("machine lock");
            // The agent ended while the group was looked for, and with it
            // the command, whose group is ended as it would have been.
            if machine.ended {
                drop(machine);
                if let Some(group) = group {
                    user_command::end_group(group, grace);
                }
                return;
            }
            let Some(running) = machine
                .running
                .as_mut()
                .filter(|running| running.command == command)
            else {
                return;
            };
            running.seeking = false;
            running.group = group;
            let ending = running.ending.is_some();
            drop(machine);
            if let (true, Some(group)) = (ending, group) {
                user_command::end_group(group, grace);
            }
        });
    }

    /// The core's own shell for the command that runs exited.
    fn command_exited(&self, command: &str) {
        let mut machine = self.machine.lock().expect("machine lock");
        if let Some(running) = machine
            .running
            .as_mut()
            .filter(|running| running.command == command)
        {
            running.exited = true;
        }
    }

    /// Answers a request the user already allowed after a restart cut off
    /// the one before it: the same tool with the same input, once, with the
    /// choice [`Allowed::choice_among`] finds. Where it finds none the user
    /// is asked, and the call allowed before is spent. Hands back the
    /// answer to tell.
    fn allowed_before(&self, machine: &mut Machine, event: &Event) -> Option<Event> {
        if machine.tracker.settings.policy.is_some() {
            return None;
        }
        let Event::PermissionAsked {
            request,
            tool,
            input,
            choices,
            page: None,
            review: None,
            before_restart: false,
            ..
        } = event
        else {
            return None;
        };
        // A call whose input the agent did not give is like no other.
        if input.is_null() {
            return None;
        }
        let at = machine
            .allowed
            .iter()
            .position(|allowed| allowed.tool == *tool && allowed.input == *input)?;
        let choice = machine.allowed.remove(at).choice_among(choices)?;
        let line = machine.driver.answer(request, choice, None).ok()?;
        self.enqueue(line).ok()?;
        Some(Event::Answered {
            request: request.clone(),
            choice,
            answers: None,
            message: None,
            in_chat: None,
            by: None,
        })
    }

    /// A driver's event, the last of the command that runs taking how the
    /// core stopped it, which then runs no more.
    fn ended_command(machine: &mut Machine, event: Event) -> Event {
        let Event::Command {
            command,
            state,
            text,
            exit_code,
            output,
            truncated,
            error,
        } = event
        else {
            return event;
        };
        let mut state = state;
        if state.over() {
            if let Some(running) = machine
                .running
                .take_if(|running| running.command == command)
            {
                state = running.ending.unwrap_or(state);
            }
        }
        Event::Command {
            command,
            state,
            text,
            exit_code,
            output,
            truncated,
            error,
        }
    }

    /// The next piece of the output of a command the core runs.
    fn command_output(&self, command: &str, delta: String) {
        let mut machine = self.machine.lock().expect("machine lock");
        if machine.ended
            || machine
                .running
                .as_ref()
                .is_none_or(|running| running.command != command)
        {
            return;
        }
        let mut out = Vec::new();
        machine.tracker.observe(
            Event::CommandOutput {
                command: command.to_string(),
                delta,
            },
            &mut out,
        );
        self.emit(&out);
    }

    /// A command the core ran ended: the agent is given it, and what was
    /// held behind it goes.
    fn command_ran(
        &self,
        command: &str,
        status: Option<std::process::ExitStatus>,
        stdout: &str,
        stderr: &str,
    ) {
        let mut machine = self.machine.lock().expect("machine lock");
        if machine.ended {
            return;
        }
        let Some(running) = machine
            .running
            .take_if(|running| running.command == command)
        else {
            return;
        };
        let state = running.ending.unwrap_or(CommandState::Done);
        let signal = status.and_then(signal_of);
        // A shell reports a command a signal ended as 128 and the signal.
        let exit_code = status
            .and_then(|status| status.code())
            .or(signal.map(|signal| 128 + signal));
        let note = match (state, signal) {
            (CommandState::Stopped, _) => Some("The user stopped the command.".to_string()),
            (CommandState::TimedOut, _) => Some(format!(
                "The command was stopped after {}.",
                minutes(machine.deadlines.command)
            )),
            (_, Some(signal)) => Some(format!("The command was ended by signal {signal}.")),
            _ => None,
        };
        let stderr = match note {
            Some(note) if stderr.is_empty() => note,
            Some(note) => format!("{}\n{note}", stderr.trim_end()),
            None => stderr.to_string(),
        };
        let ran = Ran {
            text: &running.text,
            stdout,
            stderr: &stderr,
            exit_code,
            offered: running.offered,
        };
        let error = match machine.driver.ran(command, &ran) {
            Ok(None) => None,
            Ok(Some(line)) => self
                .enqueue(line)
                .err()
                .map(|e| format!("the agent was not given the command: {e}")),
            Err(e) => Some(format!("the agent was not given the command: {e}")),
        };
        let mut out = Vec::new();
        machine.tracker.observe(
            Event::Command {
                command: command.to_string(),
                state,
                text: running.text.clone(),
                exit_code,
                output: None,
                truncated: false,
                error,
            },
            &mut out,
        );
        self.release(&mut machine, &mut out);
        self.emit(&out);
    }

    /// Gives up on a message handed over, or steered into the running
    /// turn, that the agent has not named in time: it is dropped, and the
    /// next one held goes.
    /// Lets the driver look again, as it asked.
    fn later(&self) {
        let mut machine = self.machine.lock().expect("machine lock");
        if machine.ended {
            return;
        }
        let reading = machine.driver.later();
        self.absorb(&mut machine, reading);
    }

    fn overdue(&self, message: &str) {
        self.overdue_at(message, Instant::now());
    }

    fn overdue_at(&self, message: &str, now: Instant) {
        let mut machine = self.machine.lock().expect("machine lock");
        if machine.ended || self.stopping.load(Ordering::SeqCst) {
            return;
        }
        if let Some(due) = machine.confirmations.get(message).copied() {
            if !machine.tracker.pending.iter().any(|id| id == message) {
                machine.confirmations.remove(message);
                return;
            }
            if now < due {
                return;
            }
            if machine.tracker.turn
                || machine.tracker.compacting
                || now.saturating_duration_since(machine.quiet_since) < Duration::from_secs(120)
            {
                machine.wait_for_receipt(message, now);
                return;
            }
            machine.confirmations.remove(message);
            if let Some(mut event) = machine.tracker.told.get(message).cloned() {
                if let Event::Message { state, error, .. } = &mut event {
                    *state = MessageState::Dropped;
                    *error = Some("Not confirmed by the agent. It may still arrive.".into());
                }
                machine
                    .tracker
                    .late_messages
                    .insert(message.to_string(), event);
            }
        }
        let steered = machine
            .steered
            .iter()
            .position(|held| held.message == message);
        match steered {
            Some(at) => {
                machine.steered.remove(at);
                machine.replying.remove(message);
            }
            None if machine.handed.as_deref() == Some(message) => machine.handed = None,
            None if machine.driver.takes_while_busy()
                && !machine.held.iter().any(|held| held.message == message) => {}
            None => return,
        }
        let mut out = Vec::new();
        if machine.tracker.pending.iter().any(|m| m == message) {
            if machine.tracker.briefing_claim.as_deref() == Some(message) {
                machine.tracker.late_briefings.insert(message.to_string());
            }
            // The agent may still take it, so no later run is given it.
            self.settle(message, State::Unknown);
            machine.tracker.observe(
                Event::message(
                    message,
                    MessageState::Dropped,
                    Some("Not confirmed by the agent. It may still arrive.".into()),
                ),
                &mut out,
            );
        }
        self.release(&mut machine, &mut out);
        // Not let go of: the message given up on may still arrive.
        self.tell(&out);
    }

    /// Says something went wrong, in the stream with everything else.
    fn fail(&self, kind: ErrorKind, message: String) {
        let machine = self.machine.lock().expect("machine lock");
        if !machine.ended {
            self.emit(&[Event::Error { kind, message }]);
        }
    }

    /// Ends the session for a reason the core gives, said once, and kept
    /// as why it ended.
    fn abandon(&self, kind: ErrorKind, message: String) {
        if !self.stopping.swap(true, Ordering::SeqCst) {
            self.machine
                .lock()
                .expect("machine lock")
                .said
                .get_or_insert_with(|| message.clone());
            self.fail(kind, message);
        }
        self.kill();
    }

    fn kill(&self) {
        let _ = self.kill.lock().expect("kill lock").send(());
    }

    /// Waits for a queued line to have gone. A line the agent does not take
    /// in time means it has stopped reading, and the session ends, so that
    /// nothing queued behind it is written late.
    fn written(&self, went: Receiver<Result<(), String>>) -> Result<(), String> {
        match went.recv_timeout(self.deadlines.write) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                let error = "the agent stopped reading its input".to_string();
                self.abandon(ErrorKind::Process, error.clone());
                Err(error)
            }
            Err(RecvTimeoutError::Disconnected) => Err("the agent is gone".into()),
        }
    }
}

/// Cuts a string down to at most `keep` bytes, on a character boundary.
pub(crate) fn cut(text: &mut String, keep: usize) -> bool {
    if text.len() <= keep {
        return false;
    }
    let at = (0..=keep)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    text.truncate(at);
    true
}

/// Cuts every string in a JSON value down to `keep` bytes.
pub(crate) fn cut_strings(value: &mut Value, keep: usize) -> bool {
    match value {
        Value::String(text) => cut(text, keep),
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |cut, item| cut_strings(item, keep) | cut),
        Value::Object(fields) => fields
            .values_mut()
            .fold(false, |cut, item| cut_strings(item, keep) | cut),
        _ => false,
    }
}

/// Cuts a file change down to `keep` bytes: its content, and its hunks
/// past what that holds of their lines.
pub(crate) fn cut_change(change: &mut FileChange, keep: usize) {
    if let Some(content) = &mut change.content {
        change.truncated |= cut(content, keep);
    }
    let mut room = keep;
    let mut keep = 0;
    for hunk in &change.hunks {
        let size: usize = hunk.lines.iter().map(|line| line.len() + 1).sum();
        if size > room {
            break;
        }
        room -= size;
        keep += 1;
    }
    if keep < change.hunks.len() {
        change.hunks.truncate(keep);
        change.truncated = true;
    }
}

/// An event as it may go out: whole files and long outputs cut down to
/// what the window and a connection to another machine should carry.
fn bounded(mut event: Event) -> Event {
    match &mut event {
        Event::ToolInput {
            input: Some(input),
            truncated,
            ..
        }
        | Event::PermissionAsked {
            input, truncated, ..
        } => *truncated |= cut_strings(input, OUTPUT_KEEP),
        Event::ToolFinished {
            output,
            truncated,
            changes,
            ..
        } => {
            *truncated |= cut(output, OUTPUT_KEEP);
            changes
                .iter_mut()
                .for_each(|change| cut_change(change, CONTENT_KEEP));
        }
        Event::TurnDiff { diff, truncated } => *truncated |= cut(diff, CONTENT_KEEP),
        Event::Command {
            output: Some(output),
            truncated,
            ..
        } => *truncated |= cut(output, COMMAND_KEEP),
        _ => {}
    }
    event
}

#[derive(Default)]
pub struct Sessions {
    pub(crate) projects: Arc<Mutex<Vec<PathBuf>>>,
    pub(crate) notifications: Option<Arc<crate::notifications::Host>>,
    pub(crate) taken: Option<Arc<Taken>>,
    /// Who reviews commands in Auto, none where no reviewer can be chosen.
    pub(crate) reviews: Option<Arc<crate::review_worker::Host>>,
    inner: Mutex<HashMap<String, Arc<Live>>>,
    /// The deadlines each session started here keeps.
    deadlines: Deadlines,
    /// Why the sessions that ended last ended, newest last, for a wait on
    /// one that ended before it was looked for.
    last_words: Mutex<VecDeque<(String, String)>>,
}

/// How many of the sessions that ended last [`Sessions`] keeps why for.
const LAST_WORDS: usize = 16;

impl Sessions {
    /// Sessions that keep `deadlines` rather than the real ones.
    pub fn with_deadlines(deadlines: Deadlines) -> Self {
        Self {
            projects: Default::default(),
            inner: Mutex::default(),
            notifications: None,
            taken: None,
            reviews: None,
            deadlines,
            last_words: Mutex::default(),
        }
    }

    /// Keeps why a session ended, among the last few.
    fn ended(&self, id: &str, said: String) {
        let mut words = self.last_words.lock().expect("last words lock");
        if words.len() == LAST_WORDS {
            words.pop_front();
        }
        words.push_back((id.to_string(), said));
    }

    /// Why a session that is gone ended, where it is among the last few.
    fn said_at_end(&self, id: &str) -> Option<String> {
        let words = self.last_words.lock().expect("last words lock");
        words
            .iter()
            .rev()
            .find(|(ended, _)| ended == id)
            .map(|(_, said)| said.clone())
    }

    fn get(&self, id: &str) -> Result<Arc<Live>, String> {
        self.inner
            .lock()
            .expect("sessions lock")
            .get(id)
            .cloned()
            .ok_or_else(|| "no such session".to_string())
    }

    /// Gives up on the message `message` as when its time ran out.
    #[cfg(all(test, unix))]
    pub(crate) fn gives_up(&self, id: &str, message: &str) {
        self.get(id).unwrap().overdue(message);
    }

    /// Takes in `line` as if the agent wrote it.
    #[cfg(all(test, unix))]
    pub(crate) fn hears(&self, id: &str, line: &str) {
        self.get(id).unwrap().take(line);
    }

    /// Whether a session is here and not being stopped.
    pub fn running(&self, id: &str) -> bool {
        self.get(id)
            .is_ok_and(|live| !live.stopping.load(Ordering::SeqCst))
    }

    /// The process id of the session's agent, while it runs.
    pub fn agent_pid(&self, id: &str) -> Option<u32> {
        let live = self.get(id).ok()?;
        let machine = live.machine.lock().expect("machine lock");
        machine.agent
    }

    /// Whether a session is still here: it goes when its process ends.
    pub fn holds(&self, id: &str) -> bool {
        self.inner.lock().expect("sessions lock").contains_key(id)
    }

    pub(crate) fn ids(&self) -> Vec<String> {
        self.inner
            .lock()
            .expect("sessions lock")
            .keys()
            .cloned()
            .collect()
    }
}

fn next_id() -> String {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    format!("int-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// Starts an agent as an integrated session. `on_start` hears the session
/// before anything of it goes out; `on_end` hears its id once its process
/// is gone and every event has gone out.
///
/// The agent runs in a process group of its own, so that ending it ends
/// what it started too: its MCP servers and the commands it left running.
pub fn start(
    sink: Arc<dyn Sink>,
    sessions: Arc<Sessions>,
    protocol: &dyn Protocol,
    launch: &Launch,
    on_start: Box<dyn FnOnce(&Started) + Send>,
    on_end: Box<dyn FnOnce(&str) + Send>,
) -> Result<Started, String> {
    start_for_account(
        sink, sessions, protocol, launch, None, false, None, None, None, on_start, on_end,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn start_for_account(
    sink: Arc<dyn Sink>,
    sessions: Arc<Sessions>,
    protocol: &dyn Protocol,
    launch: &Launch,
    review_account: Option<String>,
    slash_commands: bool,
    briefing: Option<crate::briefings::Briefing>,
    origin: Option<(Arc<crate::session_store::SessionStore>, String)>,
    modes: Option<crate::row_limits::RunModes>,
    on_start: Box<dyn FnOnce(&Started) + Send>,
    on_end: Box<dyn FnOnce(&str) + Send>,
) -> Result<Started, String> {
    let Prepared { mut command, files } = protocol.command(launch)?;
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let remove = move || {
        for file in &files {
            let _ = std::fs::remove_file(file);
        }
    };
    if let Some(home) = launch.run_home() {
        if let Err(error) = crate::push_hook::install(
            &mut command,
            launch.env,
            home,
            &crate::hook::daemon_path(home),
        ) {
            remove();
            return Err(error);
        }
    }
    let shell = Shell::of(&command, launch.project, launch.env);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            remove();
            return Err(format!("could not start {}: {e}", protocol.name()));
        }
    };
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        kill_tree(&mut child);
        let _ = child.wait();
        remove();
        return Err(format!("could not talk to {}", protocol.name()));
    };

    let id = next_id();
    let started = Started {
        briefing: briefing.clone(),
        id: id.clone(),
        session_id: launch.session.map(str::to_string),
        compaction: None,
        led_none: None,
        fork: None,
        unforked: None,
    };
    on_start(&started);
    let (lines, queued) = mpsc::channel::<Line>();
    let (kill, killed) = mpsc::channel::<()>();
    let (ready, readied) = mpsc::channel::<()>();
    let outbox = Arc::new(Outbox {
        notifications: sessions.notifications.clone(),
        ..Default::default()
    });
    let mut driver = protocol.driver(launch);
    if launch.policy.is_some() {
        driver.permission_host(sessions.projects.clone(), &command);
    }
    let opening = driver.opening();
    let mut machine = Machine::new(driver, Some(ready), sessions.deadlines);
    machine.tracker.resumed_at = launch.resume.then(now_millis);
    machine.tracker.offers.before = Some(machine.tracker.resumed_at.unwrap_or(0));
    machine.tracker.settings.reads_only = launch.reads_only;
    machine.tracker.keeping = launch.home.map(|home| Keeping {
        file: crate::kept_asks::path(home),
        leaving: None,
        restore: (launch.resume && launch.fork.is_none()).then_some(launch.resume_at.is_none()),
    });
    machine.run = launch
        .home
        .zip(launch.token)
        .map(|(home, token)| (home.to_path_buf(), token.to_string()));
    machine.agent = Some(child.id());
    machine.taken = sessions.taken.clone();
    machine.launched = launch
        .session
        .filter(|_| launch.fork.is_none())
        .map(str::to_string);
    machine.slash_commands = slash_commands;
    machine.briefing = briefing;
    machine.origin = origin;
    if let Some(id) = launch.session {
        machine.link_briefing(id);
    }
    machine.keep_briefing();
    machine.shell = (!machine.driver.runs_commands()).then_some(shell);
    let live = Live::new(id.clone(), machine, Arc::clone(&outbox), lines, kill);
    sessions
        .inner
        .lock()
        .expect("sessions lock")
        .insert(id.clone(), Arc::clone(&live));
    watch_handovers(&live);
    watch_laters(&live);
    if let Some(host) = sessions.reviews.clone().filter(|_| launch.policy.is_some()) {
        let mut machine = live.machine.lock().expect("machine lock");
        if let Some(wake) = machine.laters.clone() {
            machine.driver.review_host(host, wake, review_account);
        }
    }

    std::thread::spawn({
        let id = id.clone();
        move || send_out(&id, &sink, &outbox, modes)
    });
    std::thread::spawn(move || write_lines(stdin, queued));
    let tail = Arc::new(Mutex::new(String::new()));
    let (kept, tail_done) = mpsc::channel::<()>();
    std::thread::spawn({
        let tail = Arc::clone(&tail);
        move || {
            keep_tail(stderr, tail);
            let _ = kept.send(());
        }
    });
    let (reading, read_done) = mpsc::channel::<()>();
    std::thread::spawn({
        let live = Arc::clone(&live);
        move || read_lines(&live, stdout, reading)
    });
    std::thread::spawn({
        let live = Arc::clone(&live);
        let name = protocol.name();
        move || {
            let status = wait(&live, child, killed, read_done, tail_done);
            sessions
                .inner
                .lock()
                .expect("sessions lock")
                .remove(&live.id);
            let said = tail.lock().expect("stderr lock").trim().to_string();
            let wake_mailbox = finish(&live, name, status, said);
            let last = live.machine.lock().expect("machine lock").said.clone();
            sessions.ended(&live.id, last.unwrap_or_else(|| ENDED_AT_START.to_string()));
            let id = live.id.clone();
            let done = Arc::clone(&live);
            live.put(Out::Last(Box::new(move || {
                remove();
                on_end(&id);
                if let Some(taken) = done.taken.as_ref().filter(|_| wake_mailbox) {
                    taken.waits_outside();
                }
                *done.over.lock().expect("over lock") = true;
                done.gone.notify_all();
            })));
        }
    });

    for line in opening {
        // A failure here shows as the session ending, which the waiter
        // reports.
        let _ = live.enqueue(line);
    }
    std::thread::spawn({
        let live = Arc::clone(&live);
        let name = protocol.name();
        let deadlines = live.deadlines;
        move || {
            if let Err(RecvTimeoutError::Timeout) = readied.recv_timeout(deadlines.ready) {
                live.abandon(
                    ErrorKind::Protocol,
                    format!("{name} did not say it was ready in time"),
                );
            }
        }
    });

    Ok(started)
}

/// Wakes a session's driver when it asked to look again. The watch ends
/// with the session.
fn watch_laters(live: &Arc<Live>) {
    let (laters, due) = mpsc::channel::<Instant>();
    live.machine.lock().expect("machine lock").laters = Some(laters);
    let live = Arc::downgrade(live);
    std::thread::spawn(move || {
        // A permission deadline can precede a mode confirmation already queued.
        let mut pending = std::collections::BinaryHeap::<std::cmp::Reverse<Instant>>::new();
        loop {
            let next = match pending.peek() {
                Some(std::cmp::Reverse(at)) => {
                    due.recv_timeout(at.saturating_duration_since(Instant::now()))
                }
                None => match due.recv() {
                    Ok(at) => Ok(at),
                    Err(_) => return,
                },
            };
            match next {
                Ok(at) => {
                    pending.push(std::cmp::Reverse(at));
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    pending.pop();
                }
            }
            let Some(live) = live.upgrade() else {
                return;
            };
            live.later();
        }
    });
}

/// Watches the messages a session hands over, and gives up on each the
/// agent has not named by its time. The watch ends with the session.
fn watch_handovers(live: &Arc<Live>) {
    let (handovers, handed) = mpsc::channel::<(String, Instant)>();
    live.machine.lock().expect("machine lock").handovers = Some(handovers);
    let live = Arc::downgrade(live);
    std::thread::spawn(move || {
        let mut pending =
            std::collections::BinaryHeap::<std::cmp::Reverse<(Instant, String)>>::new();
        loop {
            let next = match pending.peek() {
                Some(std::cmp::Reverse((due, _))) => {
                    handed.recv_timeout(due.saturating_duration_since(Instant::now()))
                }
                None => match handed.recv() {
                    Ok(item) => Ok(item),
                    Err(_) => return,
                },
            };
            match next {
                Ok((message, due)) => pending.push(std::cmp::Reverse((due, message))),
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    let Some(std::cmp::Reverse((_, message))) = pending.pop() else {
                        continue;
                    };
                    let Some(live) = live.upgrade() else {
                        return;
                    };
                    live.overdue(&message);
                }
            }
        }
    });
}

/// Hands what a session puts out to the sink, in order, until its last.
fn send_out(
    id: &str,
    sink: &Arc<dyn Sink>,
    outbox: &Outbox,
    mut modes: Option<crate::row_limits::RunModes>,
) {
    let mut seq = 0;
    let mut stopped = false;
    let mut retained = None;
    loop {
        let item = outbox.next();
        let mut needs_user = None;
        let mut settles = None;
        if let (Some(host), Out::Event(event)) =
            (outbox.notifications.as_ref().filter(|_| !stopped), &item)
        {
            match host.integrated_event(id, event, &mut settles) {
                Ok(line) => needs_user = line,
                Err(_) => eprintln!("could not record a notification transition"),
            }
        }
        match item {
            Out::Stop(reason) => {
                stopped = reason != Shutdown::Idle;
                if let Some(host) = &outbox.notifications {
                    if reason == Shutdown::Idle {
                        retained = host.turn_question(id);
                    }
                    host.stopped(id, reason == Shutdown::Idle, reason == Shutdown::Requested);
                }
            }
            Out::Event(event) | Out::Silent(event) => {
                seq += 1;
                if matches!(event, Event::Ended { .. }) {
                    needs_user = retained.take();
                }
                if let Some(modes) = &mut modes {
                    modes.observe(&event);
                }
                let payload = Payload {
                    settles,
                    needs_user,
                    stopped,
                    id,
                    seq,
                    event: &event,
                };
                events::emit(sink, INTEGRATED_EVENT, &payload);
            }
            Out::Reply(waiting, reply) => {
                let _ = waiting.send(reply);
            }
            Out::Mark(waiting) => {
                let question = outbox
                    .notifications
                    .as_ref()
                    .and_then(|host| host.turn_question(id));
                let _ = waiting.send((seq, question));
            }
            Out::Last(then) => {
                then();
                return;
            }
        }
    }
}

fn write_lines(mut stdin: ChildStdin, lines: Receiver<Line>) {
    for (line, went, before) in lines {
        let result = stdin
            .write_all(line.as_bytes())
            .and_then(|_| match before {
                Some(commit) => commit(&mut stdin),
                None => stdin.write_all(b"\n"),
            })
            .and_then(|_| stdin.flush())
            .map_err(|e| format!("could not write to the agent: {e}"));
        let failed = result.is_err();
        let _ = went.send(result);
        if failed {
            break;
        }
    }
    // Dropping stdin here is what closes it.
}

/// Reads the agent's stdout a line at a time, each line at most
/// [`LINE_KEEP`] long: the rest of a longer one is skipped, and said to be
/// unless the driver does without it.
fn read_lines(live: &Live, stdout: impl Read, _reading: Sender<()>) {
    let mut reader = BufReader::new(stdout);
    let mut line: Vec<u8> = Vec::new();
    let mut skipping = false;
    loop {
        let available = match reader.fill_buf() {
            Ok([]) => break,
            Ok(available) => available,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let end = available.iter().position(|&byte| byte == b'\n');
        let piece = &available[..end.unwrap_or(available.len())];
        if skipping {
            live.skipping(piece);
        } else if line.len() + piece.len() > LINE_KEEP {
            skipping = true;
            let head: Vec<u8> = line.iter().chain(piece).take(HEAD_KEEP).copied().collect();
            if !live.does_without(&head) {
                live.fail(
                    ErrorKind::Protocol,
                    format!(
                        "the agent wrote a line longer than {} MiB, which was skipped",
                        LINE_KEEP / (1024 * 1024)
                    ),
                );
            }
            live.skipping(&line);
            live.skipping(piece);
            line.clear();
        } else {
            line.extend_from_slice(piece);
        }
        let used = end.map_or(available.len(), |at| at + 1);
        reader.consume(used);
        if end.is_some() {
            if skipping {
                live.skipped();
            } else {
                let text = String::from_utf8_lossy(&line);
                let text = text.trim();
                if !text.is_empty() {
                    live.outbox.room();
                    live.take(text);
                }
            }
            line.clear();
            skipping = false;
        }
    }
}

fn keep_tail(mut stderr: impl Read, tail: Arc<Mutex<String>>) {
    let mut buffer = [0u8; 1024];
    loop {
        match stderr.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut text = tail.lock().expect("stderr lock");
                text.push_str(&String::from_utf8_lossy(&buffer[..n]));
                if text.len() > STDERR_KEEP {
                    let cut = text.len() - STDERR_KEEP;
                    let at = (cut..=text.len())
                        .find(|&i| text.is_char_boundary(i))
                        .unwrap_or(text.len());
                    text.drain(..at);
                }
            }
        }
    }
}

/// A piece of what a command the core runs prints, on its error stream
/// or not, or its end.
enum Piece {
    Out(bool, String),
    Exited(Option<std::process::ExitStatus>),
}

/// Reads what a command the core runs prints and hands it to the session
/// as it comes. Once the command ended and its output stopped, or a
/// little after it ended where what it left running holds its output
/// open, the session is given the command, and what it left running is
/// ended.
fn watch_command(
    live: &Weak<Live>,
    command: &str,
    mut child: Child,
    stdout: std::process::ChildStdout,
    stderr: std::process::ChildStderr,
    grace: Duration,
) {
    let group = child.id();
    let (pieces, came) = mpsc::channel::<Piece>();
    let streams: [(bool, Box<dyn Read + Send>); 2] =
        [(false, Box::new(stdout)), (true, Box::new(stderr))];
    for (error, mut stream) in streams {
        let pieces = pieces.clone();
        std::thread::spawn(move || {
            let mut decoder = Decoder::default();
            let mut bytes = [0u8; 8192];
            loop {
                match stream.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(n) => {
                        let text = decoder.push(&bytes[..n]);
                        if !text.is_empty() && pieces.send(Piece::Out(error, text)).is_err() {
                            return;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let text = decoder.finish();
            if !text.is_empty() {
                let _ = pieces.send(Piece::Out(error, text));
            }
        });
    }
    std::thread::spawn(move || {
        let status = child.wait().ok();
        let _ = pieces.send(Piece::Exited(status));
    });
    let mut stdout = ForAgent::default();
    let mut stderr = ForAgent::default();
    let mut status = None;
    let mut drained: Option<Instant> = None;
    // What the window has been given: past its limit the session is not
    // asked again, beyond the piece that tells it the output was cut.
    let mut shown = 0;
    loop {
        let piece = match drained {
            None => came.recv().ok(),
            Some(by) => came
                .recv_timeout(by.saturating_duration_since(Instant::now()))
                .ok(),
        };
        let Some(piece) = piece else {
            break;
        };
        match piece {
            Piece::Out(error, text) => {
                if error {
                    stderr.push(&text);
                } else {
                    stdout.push(&text);
                }
                let Some(live) = live.upgrade() else {
                    break;
                };
                if shown <= COMMAND_KEEP {
                    shown += text.len();
                    live.command_output(command, text);
                }
            }
            Piece::Exited(ended) => {
                status = ended;
                drained = Some(Instant::now() + DRAIN);
                if let Some(live) = live.upgrade() {
                    live.command_exited(command);
                }
            }
        }
    }
    if let Some(live) = live.upgrade() {
        live.command_ran(command, status, &stdout.finish(), &stderr.finish());
    }
    // What the command left in its process group is ended with it. Only on
    // Unix is the group's id kept from other processes while any of the
    // group lives; elsewhere the shell's id is free once it exited.
    #[cfg(unix)]
    user_command::end_group(group, grace);
    #[cfg(not(unix))]
    let _ = (group, grace);
}

/// A length of time in words, in minutes where it is whole minutes.
/// The signal that ended a process, where one did.
#[cfg(unix)]
fn signal_of(status: std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn signal_of(_status: std::process::ExitStatus) -> Option<i32> {
    None
}

fn minutes(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds {
        60 => "1 minute".to_string(),
        s if s >= 60 && s % 60 == 0 => format!("{} minutes", s / 60),
        1 => "1 second".to_string(),
        s => format!("{s} seconds"),
    }
}

/// Kills the agent and everything in its process group.
pub(crate) fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id()) {
        // The group is the child's own, made at its start.
        unsafe {
            libc::killpg(group, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let _ = child.kill();
}

/// Ends what the agent left running in its process group once it is gone
/// itself: asked to end, and killed if any of it is still there a little
/// later.
fn end_group(child: &Child, grace: Duration) {
    #[cfg(unix)]
    if let Ok(group) = i32::try_from(child.id()) {
        // The group lives as long as one of its members does, so its id is
        // not given to another process until it is empty.
        let left = || unsafe { libc::killpg(group, 0) } == 0;
        unsafe {
            libc::killpg(group, libc::SIGTERM);
        }
        let deadline = std::time::Instant::now() + grace;
        while left() && std::time::Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        if left() {
            unsafe {
                libc::killpg(group, libc::SIGKILL);
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (child, grace);
}

/// Asks the agent alone to end, as a terminal's close would. Claude Code
/// ends the commands it left running in the background then, which run in
/// process groups of their own that killing its group does not reach.
/// Whether there was a way to ask.
fn ask_to_end(child: &Child) -> bool {
    #[cfg(unix)]
    if let Ok(pid) = i32::try_from(child.id()) {
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
        return true;
    }
    let _ = child;
    false
}

/// Whether the agent has ended, leaving it unreaped where the system allows
/// it, so its pid is not given to another process before its wait.
#[cfg(unix)]
fn ended(child: &mut Child) -> std::io::Result<bool> {
    crate::secret_channel::ended(child.id(), false)
}

/// On Windows the child's handle keeps its pid until the child is dropped.
#[cfg(not(unix))]
fn ended(child: &mut Child) -> std::io::Result<bool> {
    child.try_wait().map(|status| status.is_some())
}

/// Waits for the child to end, then for the last of its output and of its
/// stderr, within one `DRAIN` between them. Asked to
/// end it, the waiter asks the agent to end, and kills it and its group
/// if it is still there a little later.
fn wait(
    live: &Live,
    mut child: Child,
    killed: Receiver<()>,
    read_done: Receiver<()>,
    tail_done: Receiver<()>,
) -> Option<std::process::ExitStatus> {
    let mut deadline: Option<std::time::Instant> = None;
    // The agent's pid leaves the session before the agent is reaped, while
    // no other process can have been given it.
    let forget = || live.machine.lock().expect("machine lock").agent = None;
    let status = loop {
        match ended(&mut child) {
            Ok(true) => {
                forget();
                break child.wait().ok();
            }
            Ok(false) => {
                let asked = killed.recv_timeout(POLL).is_ok();
                if asked && deadline.is_none() {
                    if ask_to_end(&child) {
                        deadline = Some(std::time::Instant::now() + live.deadlines.term_grace);
                    } else {
                        kill_tree(&mut child);
                    }
                }
                if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                    kill_tree(&mut child);
                }
            }
            Err(_) => {
                forget();
                kill_tree(&mut child);
                break child.wait().ok();
            }
        }
    };
    end_group(&child, live.deadlines.group_grace);
    let by = std::time::Instant::now() + DRAIN;
    let _ = read_done.recv_timeout(DRAIN);
    let _ = tail_done.recv_timeout(by.saturating_duration_since(std::time::Instant::now()));
    live.outbox.close();
    live.writer.lock().expect("writer lock").take();
    status
}

/// Closes what the process left open and returns whether the mailbox
/// needs to resume delivery once the run's final event has gone out.
fn finish(live: &Live, name: &str, status: Option<std::process::ExitStatus>, said: String) -> bool {
    let mut machine = live.machine.lock().expect("machine lock");
    let mut out = Vec::new();
    // Automatic shutdown keeps queued messages for the next run.
    let mut kept = Vec::new();
    let leaving = machine.tracker.keeping.as_ref().and_then(|k| k.leaving);
    if let Some(taken) = live.taken.as_ref().filter(|_| {
        matches!(
            leaving,
            Some(Shutdown::Core | Shutdown::Move | Shutdown::Idle)
        )
    }) {
        for message in &machine.tracker.pending {
            let words = taken.row(message).ok().flatten().and_then(|row| row.body);
            if !taken.is_open(message) {
                continue;
            }
            if words.is_some() {
                taken.leave(message);
            } else if machine.frozen {
                // It left in the queue of the move, which does not say that
                // it is another device's, so nothing here tells what becomes
                // of it.
                taken.settle(message, State::Unknown);
            } else {
                continue;
            }
            kept.push(message.clone());
        }
    }
    if !machine.frozen && machine.driver.pending_commands() {
        out.push(Event::Notice {
            reviewer_outage: None,
            level: NoticeLevel::Warning,
            message: "The session ended with command results outstanding. Only results still waiting to be written can go on resume.".into(),
        });
    }
    machine.tracker.end(&mut out);
    out.retain(|event| !matches!(event, Event::Message { message, .. } if kept.contains(message)));
    for event in &out {
        if let Event::Message { message, .. } = event {
            live.settle(message, State::Passed);
        }
    }
    for (_, waiting) in machine.replies.drain() {
        live.put(Out::Reply(
            waiting,
            Err(Unanswered::unknown("the agent ended")),
        ));
    }
    machine.ready.take();
    machine.held.clear();
    machine.steered.clear();
    machine.handed = None;
    // A shell of the core's that exited already is ended only where its
    // group's id cannot have gone to another process, as in its own end.
    if let Some(group) = machine
        .running
        .take()
        .filter(|running| cfg!(unix) || !running.exited)
        .and_then(|running| running.group)
    {
        let grace = live.deadlines.term_grace;
        std::thread::spawn(move || user_command::end_group(group, grace));
    }
    let code = status.and_then(|status| status.code());
    let clean = status.is_some_and(|status| status.success());
    if !clean && !live.stopping.load(Ordering::SeqCst) {
        let how = match code {
            Some(code) => format!("{name} ended with code {code}"),
            None => format!("{name} was ended by a signal"),
        };
        let message = if said.is_empty() {
            how
        } else {
            format!("{how}: {said}")
        };
        machine.said = Some(message.clone());
        out.push(Event::Error {
            kind: ErrorKind::Process,
            message,
        });
    }
    let by = live.stopped_by.lock().expect("stopped lock").clone();
    out.push(Event::Ended { code, clean, by });
    if machine.tracker.leaving() {
        for event in out {
            live.put(Out::Silent(event));
        }
    } else {
        live.emit(&out);
    }
    machine.ended = true;
    leaving == Some(Shutdown::Idle) && !kept.is_empty()
}

/// Sends the user's message under `message`, the id the window chose for
/// it, a UUID it has not used before in the session. The events that name
/// the message may arrive before this returns.
pub fn send(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
) -> Result<(), String> {
    send_as(sessions, id, message, text, images, &[], None)
}

/// Sends a message with an optional sender supplied by the session machine.
pub fn send_as(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    answering: &[String],
    sender: Option<MessageSender>,
) -> Result<(), String> {
    send_written(
        sessions, id, message, text, images, answering, sender, None, None,
    )
}

/// Sends a message as [`send_as`] does, with when a phone wrote it and what
/// the session went through between then and this run.
#[allow(clippy::too_many_arguments)]
pub fn send_written(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    answering: &[String],
    sender: Option<MessageSender>,
    request: Option<&str>,
    written: Option<(u64, crate::late::Before)>,
) -> Result<(), String> {
    let request = request.filter(|_| sender.is_none());
    send_attributed(
        sessions,
        id,
        message,
        text,
        images,
        answering,
        Author::of(sender.as_ref()),
        sender.and_then(MessageSender::trusted),
        request,
        written,
    )
}

/// The core has checked the author and reserved it for history.
#[allow(clippy::too_many_arguments)]
pub(crate) fn send_attributed(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    answering: &[String],
    author: Author,
    sender: Option<MessageSender>,
    request: Option<&str>,
    written: Option<(u64, crate::late::Before)>,
) -> Result<(), String> {
    deliver_as(
        sessions, id, message, text, images, answering, None, author, sender, request, written,
    )?;
    moved_on(sessions, id, message);
    Ok(())
}

/// The user's message `message` went to the agent, which goes on from it:
/// a question asked before the restart is answered by it in the chat, and
/// a permission asked before the restart is withdrawn, never allowed.
fn moved_on(sessions: &Sessions, id: &str, message: &str) {
    let Ok(live) = sessions.get(id) else {
        return;
    };
    let mut machine = live.machine.lock().expect("machine lock");
    let restored: Vec<Event> = machine
        .tracker
        .asking
        .iter()
        .filter(|asked| {
            let request = asked_by(asked).unwrap_or_default();
            machine.tracker.restored(request).is_some()
                && !machine.answering.iter().any(|on| on == request)
        })
        .cloned()
        .collect();
    let mut out = Vec::new();
    for asked in restored {
        let settled = match asked {
            Event::QuestionAsked { request, .. } => Event::Answered {
                request,
                choice: Choice::Allow,
                answers: None,
                message: None,
                in_chat: Some(message.to_string()),
                by: crate::caller::current(),
            },
            Event::PermissionAsked { request, .. } => Event::Withdrawn { request },
            _ => continue,
        };
        machine.tracker.observe(settled, &mut out);
    }
    live.emit(&out);
}

/// Sends Chord's own line `text` to the session as [`send`] does, only
/// where the session runs `conversation`, is idle, asks nothing, holds no
/// message and its activity is still `activity`: all checked in the step
/// the line is written in, so that a message or command of the user's
/// taken meanwhile, or a turn started, goes first and this line not at
/// all.
pub fn send_when_idle(
    sessions: &Sessions,
    id: &str,
    conversation: &str,
    activity: u64,
    message: &str,
    text: &str,
) -> Result<(), String> {
    deliver_as(
        sessions,
        id,
        message,
        text,
        &[],
        &[],
        Some((conversation, activity)),
        Author::Chord,
        Some(MessageSender::Chord),
        None,
        None,
    )
}

/// Whether the session `id` was handed the message `message` to send, sent
/// or held to go: true from inside the [`send`] that hands it over, before
/// any event names it; false where it was refused or no such session runs.
pub fn given(sessions: &Sessions, id: &str, message: &str) -> bool {
    sessions.get(id).is_ok_and(|live| {
        let machine = live.machine.lock().expect("machine lock");
        machine.tracker.used.contains(message)
    })
}

/// The token the session was started under, where it was given one.
pub fn token(sessions: &Sessions, id: &str) -> Option<String> {
    let live = sessions.get(id).ok()?;
    let machine = live.machine.lock().expect("machine lock");
    machine.run.as_ref().map(|(_, token)| token.clone())
}

/// When this run of the session began, in milliseconds, where it resumed
/// its conversation.
pub(crate) fn resumed_at(sessions: &Sessions, id: &str) -> Option<u64> {
    let live = sessions.get(id).ok()?;
    let machine = live.machine.lock().expect("machine lock");
    machine.tracker.resumed_at
}

/// Drops a message the run `id` has whose phone was removed, where its
/// agent has not taken it.
pub(crate) fn drop_removed(sessions: &Sessions, id: &str, message: &str) {
    if !sessions
        .get(id)
        .is_ok_and(|live| live.drop_removed(message))
    {
        // One in the agent's own queue. An agent that has it by now, or
        // gives none back, keeps it.
        let _ = control(sessions, id, &Control::Withdraw(message.to_string()));
    }
}

/// Tells the windows of a message an earlier run left behind which is not
/// handed over again, with `error` saying why.
pub(crate) fn left_behind(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    written: Option<u64>,
    error: &str,
) {
    let told = Event::message(message, MessageState::Dropped, Some(error.to_string()));
    left(sessions, id, told, text, images, written);
}

/// Tells the windows of a message that waits on this machine and is not
/// with the agent, with why.
pub(crate) fn left_waiting(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    written: Option<u64>,
    why: crate::taken::Waits,
) {
    let mut told = Event::message(message, MessageState::Queued, None);
    if let Event::Message { waits, .. } = &mut told {
        *waits = Some(why);
    }
    left(sessions, id, told, text, images, written);
}

/// Tells the windows that a message that waited on this machine was taken
/// back.
pub(crate) fn left_taken_back(sessions: &Sessions, id: &str, message: &str) {
    let Ok(live) = sessions.get(id) else {
        return;
    };
    let mut machine = live.machine.lock().expect("machine lock");
    if machine.tracker.late_messages.remove(message).is_none() {
        return;
    }
    let mut told = Event::message(message, MessageState::Withdrawn, None);
    if let Event::Message { by, .. } = &mut told {
        *by = crate::caller::current();
    }
    live.tell(&[told]);
}

fn left(
    sessions: &Sessions,
    id: &str,
    mut told: Event,
    text: &str,
    images: &[Image],
    written: Option<u64>,
) {
    let Ok(live) = sessions.get(id) else {
        return;
    };
    let mut machine = live.machine.lock().expect("machine lock");
    let mut left = String::new();
    if let Event::Message {
        message,
        text: words,
        images: pictures,
        by,
        written: at,
        ..
    } = &mut told
    {
        *words = Some(text.to_string());
        *pictures = images.to_vec();
        *by = crate::caller::current();
        *at = written;
        left.clone_from(message);
    }
    let known = machine.tracker.late_messages.insert(left, told.clone());
    if known.as_ref() != Some(&told) {
        live.tell(&[told]);
    }
}

/// The session's activity as it stands: moved on by each message or
/// command taken and each turn that starts.
pub fn activity(sessions: &Sessions, id: &str) -> Result<u64, String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    Ok(machine.tracker.activity)
}

/// What another device is told of an integrated session it follows: the
/// model and mode it runs in, and what it waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub model: Option<String>,
    pub mode: Option<String>,
    pub reads_only: bool,
    pub waits: Option<crate::sessions_held::Waits>,
    pub waits_for: Option<chord_link::wait_line::WaitLine>,
}

/// The session `id` as another device is told of it, working in `root`. A
/// question waiting is said over a permission request waiting, and of more
/// than one the first asked.
pub fn followed(sessions: &Sessions, id: &str, root: Option<&str>) -> Result<Followed, String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    let tracker = &machine.tracker;
    let asked = |question: bool| {
        tracker.asking.iter().find(|event| match event {
            Event::QuestionAsked { .. } => question,
            Event::PermissionAsked { .. } => !question,
            _ => false,
        })
    };
    let first = asked(true).or_else(|| asked(false));
    let waits = first.map(|event| match event {
        Event::QuestionAsked { .. } => crate::sessions_held::Waits::Question,
        _ => crate::sessions_held::Waits::Permission,
    });
    let waits_for = first.and_then(|event| {
        let call = match event {
            Event::PermissionAsked { call, .. } => call.as_ref(),
            _ => None,
        };
        let known = call.and_then(|call| tracker.kinds.get(call));
        crate::wait_words::line(
            event,
            known.map(|(kind, _)| *kind),
            known.is_some_and(|(_, plan)| *plan),
            root,
        )
    });
    Ok(Followed {
        model: tracker.settings.model.clone(),
        mode: tracker.settings.mode.clone(),
        reads_only: tracker.settings.reads_only,
        waits,
        waits_for,
    })
}

/// What the idle limit reads of an integrated session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub id: String,
    /// The agent's id for the conversation, once it is ready.
    pub conversation: Option<String>,
    pub at_work: bool,
}

/// A starter is named by its conversation id. A client may supply a
/// tighter saved limit on resume, but cannot raise the live parent's bound.
pub(crate) fn bound_child(
    sessions: &Sessions,
    starter: &str,
    saved: Option<u8>,
    child: &mut Option<crate::conversation_policy::Selection>,
    native: impl Fn(&str, &str) -> Option<u8>,
) -> Result<(), String> {
    let mut bound = saved;
    for session in standings(sessions)
        .into_iter()
        .filter(|s| s.conversation.as_deref() == Some(starter) || s.id == starter)
    {
        let live = sessions.get(&session.id)?;
        let machine = live.machine.lock().expect("machine lock");
        let settings = &machine.tracker.settings;
        if machine.driver.awaiting_hold() {
            return Err("the parent's native mode is unconfirmed".into());
        }
        let limit = match settings.policy {
            Some(parent) => parent.standing(),
            None if child.is_none() => continue,
            None if settings.reads_only => 0,
            None => match settings.mode.as_deref() {
                Some(mode) => {
                    native(&session.id, mode).ok_or("the parent's standing is unknown")?
                }
                None => 1,
            },
        };
        bound = Some(bound.unwrap_or(limit).min(limit));
    }
    match (child, bound) {
        (Some(choice), Some(limit)) => {
            choice.parent_standing = Some(choice.parent_standing.unwrap_or(limit).min(limit))
        }
        (None, Some(_)) => {
            return Err("a policy conversation requires a policy for its child".into())
        }
        (Some(_), None) => return Err("cannot verify the parent conversation's standing".into()),
        (None, None) => {}
    }
    Ok(())
}

/// Every session not being stopped, as it stands.
pub fn standings(sessions: &Sessions) -> Vec<Standing> {
    let lives: Vec<Arc<Live>> = sessions
        .inner
        .lock()
        .expect("sessions lock")
        .values()
        .cloned()
        .collect();
    lives
        .iter()
        .filter(|live| !live.stopping.load(Ordering::SeqCst))
        .map(|live| {
            let machine = live.machine.lock().expect("machine lock");
            Standing {
                id: live.id.clone(),
                conversation: machine.tracker.conversation().filter(|c| !c.is_empty()),
                at_work: machine.tracker.at_work(),
            }
        })
        .collect()
}

/// The state of the session and the conversation it runs, once it said,
/// read as they stand without waiting for its news to go out.
pub fn standing(sessions: &Sessions, id: &str) -> Result<(SessionState, Option<String>), String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    let conversation = match &machine.tracker.ready {
        Some(Event::Ready { session_id, .. }) if !session_id.is_empty() => Some(session_id.clone()),
        _ => None,
    };
    Ok((machine.tracker.state(), conversation))
}

/// Sends the user's message as [`send`] does, as their reply to the
/// questions `requests` the agent waits on: each is settled in place of an
/// answer, in the same step as the message is written, and the agent takes
/// the message into the same turn. Every window is told each question was
/// answered in the chat. A question no longer asked, an agent that takes
/// no message in place of an answer, or a message held to go later leaves
/// the questions open, and the message goes as any other.
pub fn reply_in_chat(
    sessions: &Sessions,
    id: &str,
    requests: &[String],
    message: &str,
    text: &str,
    images: &[Image],
) -> Result<(), String> {
    send_as(sessions, id, message, text, images, requests, None)
}

#[allow(clippy::too_many_arguments)]
fn deliver_as(
    sessions: &Sessions,
    id: &str,
    message: &str,
    text: &str,
    images: &[Image],
    replying: &[String],
    idle_in: Option<(&str, u64)>,
    author: Author,
    sender: Option<MessageSender>,
    request: Option<&str>,
    written: Option<(u64, crate::late::Before)>,
) -> Result<(), String> {
    let live = sessions.get(id)?;
    if text.trim().is_empty() && images.is_empty() {
        return Err("there is nothing to send".into());
    }
    let went = {
        let mut machine = live.machine.lock().expect("machine lock");
        if live.stopping.load(Ordering::SeqCst) {
            return Err("session is stopping".into());
        }
        if machine.moving() {
            return Err(moving::MOVING.into());
        }
        if machine.going_back {
            return Err(GOING_BACK.into());
        }
        if let Some((conversation, activity)) = idle_in {
            match &machine.tracker.ready {
                Some(Event::Ready { session_id, .. }) if session_id == conversation => {}
                _ => {
                    return Err(format!(
                        "the session does not run conversation {conversation}"
                    ))
                }
            }
            if machine.tracker.state() != SessionState::Idle
                || machine.running.is_some()
                || !machine.held.is_empty()
                || machine.handed.is_some()
            {
                return Err("the session is not idle".into());
            }
            if machine.tracker.activity != activity {
                return Err("the session went on since".into());
            }
        }
        // An agent that takes no message mid-turn may have no conversation
        // to take one into before it is ready, so it is held till then too.
        // Any message waits for the user's command before it, and for its
        // record.
        let holding = !machine.driver.takes_while_busy();
        let hold = machine.arm.is_some()
            || machine.running.is_some()
            || !machine.held.is_empty()
            || machine.driver.awaiting_hold()
            || machine.driver.recording()
            || (holding
                && (machine.ready.is_some() || machine.tracker.turn || machine.handed.is_some()));
        let queued = machine.tracker.send(message)? || hold;
        // The run lock orders every sender, including messages arriving
        // while the window is still waiting for its start to return.
        let mut joined = None;
        let Machine { sent, tracker, .. } = &mut *machine;
        sent.retain(|message, _| tracker.pending.contains(message));
        sent.insert(message.to_string(), now_millis());
        if sender.is_none() || request.is_some() {
            let now = now_millis();
            machine.wrote.insert(
                message.to_string(),
                Wrote {
                    at: written.map_or(now, |(at, _)| at.min(now)),
                    phone: written.map(|(_, before)| before),
                    request: request.map(str::to_owned),
                },
            );
        }
        let mut answered = Vec::new();
        let went = if hold {
            machine.hold(message, text, images, false);
            // An agent that steers a reply into the turn waiting on the
            // questions takes the message there; the questions are settled
            // once it says it took it.
            if machine.arm.is_none() && holding && machine.steers_reply(replying) {
                let went = live.steer(&mut machine, Some(message)).ok().flatten();
                if machine.checking.is_some()
                    || machine.steered.iter().any(|held| held.message == message)
                {
                    machine
                        .replying
                        .insert(message.to_string(), replying.to_vec());
                }
                went
            } else {
                None
            }
        } else {
            joined = machine.briefing_for(message, text, images);
            let text = joined.as_deref().unwrap_or(text);
            let sent = machine
                .handing(message, text)
                .and_then(|text| machine.driver.message(message, &text, images))
                .and_then(|line| live.queue_line(line, machine.driver.before_prompt()));
            match sent {
                Ok(went) => {
                    machine.handed_request(message);
                    if holding {
                        machine.hand(message.to_string());
                    } else {
                        machine.wait_for_receipt(message, Instant::now());
                    }
                    let (settled, last) = settle_in_chat(
                        &live,
                        &mut machine,
                        replying,
                        message,
                        crate::caller::current(),
                    );
                    answered = settled;
                    Some(last.unwrap_or(went))
                }
                Err(error) => {
                    machine.tracker.refused(message);
                    machine.tracker.past.took_back(message);
                    machine.wrote.remove(message);
                    return Err(error);
                }
            }
        };
        // A reply can go straight from the queue into the current turn.
        if hold && machine.tracker.briefing_claim.as_deref() == Some(message) {
            joined = machine.briefing.as_ref().map(|state| state.join(text));
        }
        let text = joined.as_deref().unwrap_or(text);
        let told = Event::Message {
            author: Some(if sender.is_some() {
                Author::of(sender.as_ref())
            } else {
                author
            }),
            // An unverified remote author stays absent so the originating
            // window can use its own record. A core author travels with it.
            sender: (sender.is_some() || crate::caller::current().is_none()).then_some(sender),
            message: message.to_string(),
            state: if queued {
                MessageState::Queued
            } else {
                MessageState::Sent
            },
            error: None,
            text: Some(text.to_string()),
            images: images.to_vec(),
            goal: images.is_empty() && machine.driver.goal_command(text),
            by: crate::caller::current(),
            written: written.map(|(at, _)| at.min(now_millis())),
            waits: None,
        };
        machine.tracker.late_messages.remove(message);
        machine
            .tracker
            .told
            .insert(message.to_string(), told.clone());
        let mut out = vec![told];
        for answered in answered {
            machine.tracker.observe(answered, &mut out);
        }
        machine.tracker.push_state(&mut out);
        live.emit(&out);
        went
    };
    match went {
        Some(went) => live.written(went).inspect_err(|error| {
            let mut machine = live.machine.lock().expect("machine lock");
            if machine.tracker.briefing_claim.as_deref() == Some(message) {
                machine.tracker.unsend(message);
                live.tell(&[Event::message(
                    message,
                    MessageState::Dropped,
                    Some(error.clone()),
                )]);
            }
        }),
        None => Ok(()),
    }
}

/// Settles each of the questions and pages `requests` still open with
/// the user's message `message`, which the agent has or takes before
/// them, in place of an answer. Hands back the answers to tell, and where
/// to hear the last line went where one did.
fn settle_in_chat(
    live: &Live,
    machine: &mut Machine,
    requests: &[String],
    message: &str,
    by: Option<By>,
) -> (Vec<Event>, Option<Receiver<Result<(), String>>>) {
    let mut answered = Vec::new();
    let mut last = None;
    for request in requests {
        let Some(choice) = machine.tracker.settled_in_chat(request) else {
            continue;
        };
        let Some(went) = machine
            .driver
            .reply_in_chat(request)
            .ok()
            .and_then(|line| live.enqueue(line).ok())
        else {
            continue;
        };
        last = Some(went);
        answered.push(Event::Answered {
            request: request.clone(),
            choice,
            answers: None,
            message: None,
            in_chat: Some(message.to_string()),
            by: by.clone(),
        });
    }
    (answered, last)
}

/// Runs a command the user typed, `text`, under `command`, the id the
/// window chose for it, a UUID it has not used before in the session.
/// One runs at a time, and once the agent is ready; an agent that runs it
/// itself takes it between turns. Till then it waits, and what is sent
/// after it waits for it. `offered` says the agent offered it to the user,
/// as a line the user ran from its message or typed as it was written.
pub fn run(
    sessions: &Sessions,
    id: &str,
    command: &str,
    text: &str,
    offered: bool,
) -> Result<(), String> {
    run_command(sessions, id, command, text, offered, None)
}

pub(crate) fn phone_blocks(
    sessions: &Sessions,
    id: &str,
    conversation: &str,
) -> Result<crate::api::phone_command_offers::Blocks, String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    if machine.tracker.conversation().as_deref() != Some(conversation)
        || machine.going_back
        || machine.ended
    {
        return Err("The conversation changed.".into());
    }
    Ok(machine.tracker.offers.clone())
}

pub(crate) fn phone_command_run(
    sessions: &Sessions,
    id: &str,
    phone: crate::api::phone_command_run::Command,
) -> Result<(), String> {
    let command = phone.id.clone();
    let text = phone.text().to_owned();
    run_command(sessions, id, &command, &text, true, Some(phone))
}

fn run_command(
    sessions: &Sessions,
    id: &str,
    command: &str,
    text: &str,
    offered: bool,
    phone: Option<crate::api::phone_command_run::Command>,
) -> Result<(), String> {
    let live = sessions.get(id)?;
    if text.trim().is_empty() {
        return Err("there is no command to run".into());
    }
    if live.stopping.load(Ordering::SeqCst) {
        return Err("the session is stopping".into());
    }
    let mut machine = live.machine.lock().expect("machine lock");
    if machine.arm.is_some() {
        return Err(moving::MOVING.into());
    }
    if machine.ended {
        return Err("the session ended".into());
    }
    if machine.going_back {
        return Err(GOING_BACK.into());
    }
    if phone.is_some() && (machine.frozen || live.stopping.load(Ordering::SeqCst)) {
        return Err("the session is stopping".into());
    }
    machine.tracker.claim(command, "command")?;
    if let Some(phone) = phone {
        phone.check(
            machine.tracker.conversation(),
            &machine.tracker.offers,
            true,
        )?;
        machine.tracker.phone_commands.insert(command.into(), phone);
    }
    machine.tracker.activity += 1;
    machine.hold(command, text, &[], true);
    if let Some(held) = machine.held.back_mut() {
        held.offered = offered;
    }
    let mut out = Vec::new();
    live.release(&mut machine, &mut out);
    if machine.held.iter().any(|held| held.message == command) {
        machine.tracker.observe(
            Event::command(command, CommandState::Queued, text),
            &mut out,
        );
    }
    live.emit(&out);
    Ok(())
}

/// Stops the user's command that runs. [`Event::Command`] says when it
/// ended.
pub fn stop_command(sessions: &Sessions, id: &str, command: &str) -> Result<(), String> {
    let live = sessions.get(id)?;
    let mut machine = live.machine.lock().expect("machine lock");
    live.halt(&mut machine, command, CommandState::Stopped)
}

/// What a harness is told of a permission request it waits on once the
/// conversation went on on another machine.
const WENT_ELSEWHERE: &str =
    "The conversation went on on another machine; the user answers this there.";

/// Withdraws what the sessions of `conversation` here wait on the user
/// for, once it went on on another machine, so that each request is
/// answered there alone. A request the harness waits on is declined to it
/// first, saying why, and the turn goes on; one put back after a restart
/// has no harness waiting.
pub fn went_elsewhere(sessions: &Sessions, conversation: &str) {
    let lives: Vec<Arc<Live>> = sessions
        .inner
        .lock()
        .expect("sessions lock")
        .values()
        .cloned()
        .collect();
    for live in lives {
        let mut machine = live.machine.lock().expect("machine lock");
        if machine.tracker.keeps_for() != Some(conversation) {
            continue;
        }
        let mut out = Vec::new();
        for asked in machine.tracker.asking.clone() {
            let Some(request) = asked_by(&asked).map(str::to_string) else {
                continue;
            };
            let line = match &asked {
                Event::PermissionAsked {
                    before_restart: false,
                    ..
                } => Some(
                    machine
                        .driver
                        .answer(&request, Choice::Deny, Some(WENT_ELSEWHERE)),
                ),
                Event::QuestionAsked {
                    before_restart: false,
                    ..
                } => Some(machine.driver.reply(&request, None)),
                _ => None,
            };
            if let Some(Ok(line)) = line {
                let _ = live.enqueue(line);
            }
            machine
                .tracker
                .observe(Event::Withdrawn { request }, &mut out);
        }
        live.emit(&out);
    }
}

/// Answers a permission request with one of the choices it offered.
/// `message` goes with a denial, for the agent to read.
pub fn answer(
    sessions: &Sessions,
    id: &str,
    request: &str,
    choice: Choice,
    message: Option<&str>,
) -> Result<(), String> {
    Ok(give(
        sessions,
        id,
        request,
        Given::Choice(choice, message),
        None,
        || Ok(()),
    )?)
}

/// Answers a question the agent asked: for each question, the labels the
/// user picked or, where the question takes them, words of their own. None
/// declines to answer. Every window is told the answers but those to a
/// secret question.
pub fn reply(
    sessions: &Sessions,
    id: &str,
    request: &str,
    answers: Option<&[Vec<String>]>,
) -> Result<(), String> {
    Ok(give(
        sessions,
        id,
        request,
        Given::Answers(answers),
        None,
        || Ok(()),
    )?)
}

/// The one time a request was put to the user that an answer is for.
pub(crate) struct Put<'a> {
    pub mark: &'a str,
    /// The answer came by the account's mailbox.
    pub mailed: bool,
    /// Whoever answers may have opened the page a request offers, as a
    /// window does before it allows one. An answer that is left in the
    /// account never comes from there.
    pub opens: bool,
}

/// Why an answer was not used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unused {
    /// The request it is for is no longer open.
    Over,
    /// Not now, and the request is still open.
    Busy(String),
    /// Never, and the request is still open.
    Refused(String),
}

/// What an answer to a request that is no longer open is told.
pub(crate) const OVER: &str = "the agent is not waiting on that request any more";

impl From<&str> for Unused {
    fn from(why: &str) -> Self {
        Self::Refused(why.into())
    }
}

impl From<String> for Unused {
    fn from(why: String) -> Self {
        Unused::Refused(why)
    }
}

impl From<Unused> for String {
    fn from(unused: Unused) -> Self {
        match unused {
            Unused::Over => OVER.into(),
            Unused::Busy(why) | Unused::Refused(why) => why,
        }
    }
}

/// Whether an answer to `put` could be used now.
pub(crate) fn still_put(
    sessions: &Sessions,
    id: &str,
    request: &str,
    given: &Given,
    put: &Put,
) -> Result<(), Unused> {
    let live = sessions.get(id).map_err(|_| Unused::Over)?;
    let machine = live.machine.lock().expect("machine lock");
    if machine.moving() {
        return Err(Unused::Busy(moving::MOVING.into()));
    }
    machine.tracker.still_put(request, given, put)
}

/// Gives the request what the user gave it. With `put` only the request put
/// that one time takes it, held to be open in the same moment it is settled.
pub(crate) fn give(
    sessions: &Sessions,
    id: &str,
    request: &str,
    given: Given,
    put: Option<&Put>,
    commit: impl Fn() -> Result<(), Unused>,
) -> Result<(), Unused> {
    let live = sessions.get(id)?;
    if let Some(answered) = answer_restored(sessions, id, &live, request, given, put, &commit) {
        return answered;
    }
    let open = |tracker: &Tracker| tracker.check_showing(request, &given, put);
    match given {
        Given::Choice(choice, message) => {
            let said = message
                .map(str::trim)
                .filter(|said| !said.is_empty() && matches!(choice, Choice::Deny | Choice::Cancel));
            let answered = Event::Answered {
                request: request.to_string(),
                choice,
                answers: None,
                message: said.map(str::to_string),
                in_chat: None,
                by: crate::caller::current(),
            };
            settle(
                &live,
                |tracker| open(tracker).map(|()| answered),
                |driver| driver.answer_or_refuse_checked(request, choice, message, &commit),
            )
        }
        Given::Answers(answers) => settle(
            &live,
            |tracker| {
                open(tracker)?;
                Ok(replied(tracker, request, answers)?)
            },
            |driver| {
                driver
                    .reply_checked(request, answers, &commit)
                    .map(|line| (line, None))
            },
        ),
    }
}

/// The event that tells the answers to a question, but those to a secret
/// one. Fails where one is not among what its question takes.
fn replied(
    tracker: &Tracker,
    request: &str,
    answers: Option<&[Vec<String>]>,
) -> Result<Event, String> {
    let questions = tracker.questions(request).unwrap_or_default();
    if let Some(answers) = answers {
        for (question, answer) in questions.iter().zip(answers) {
            if question.other {
                continue;
            }
            let labels: Vec<&str> = question.options.iter().map(|o| o.label.as_str()).collect();
            if let Some(own) = answer
                .iter()
                .map(|picked| picked.trim())
                .find(|picked| !picked.is_empty() && !labels.contains(picked))
            {
                return Err(format!(
                    "{own:?} is not one of the options of {:?}",
                    question.question
                ));
            }
        }
    }
    Ok(Event::Answered {
        request: request.to_string(),
        choice: if answers.is_some() {
            Choice::Allow
        } else {
            Choice::Deny
        },
        answers: answers.map(|answers| {
            answers
                .iter()
                .enumerate()
                .map(|(at, answer)| {
                    let secret = questions.get(at).is_some_and(|question| question.secret);
                    (!secret).then(|| answer.clone())
                })
                .collect()
        }),
        message: None,
        in_chat: None,
        by: crate::caller::current(),
    })
}

/// What the user gave a request: a choice for a permission, answers for a
/// question.
#[derive(Clone, Copy)]
pub(crate) enum Given<'a> {
    Choice(Choice, Option<&'a str>),
    Answers(Option<&'a [Vec<String>]>),
}

/// Answers a request asked before the restart, which no harness waits on:
/// the answer goes to the agent as the user's message, naming what it
/// asked, and the request is settled. Allowing a call lets the agent make
/// the same call again without asking, once; declining a question closes
/// it with nothing sent. None where the request was not asked before the
/// restart.
fn answer_restored(
    sessions: &Sessions,
    id: &str,
    live: &Live,
    request: &str,
    given: Given,
    put: Option<&Put>,
    commit: &dyn Fn() -> Result<(), Unused>,
) -> Option<Result<(), Unused>> {
    let (asked, said) = {
        let mut machine = live.machine.lock().expect("machine lock");
        if machine.moving() {
            return Some(Err(Unused::Busy(moving::MOVING.into())));
        }
        if let Err(unused) = machine.tracker.check_showing(request, &given, put) {
            return Some(Err(unused));
        }
        let Some(asked) = machine.tracker.restored(request).cloned() else {
            // A restored id no harness knows: the request was settled.
            return request
                .starts_with(crate::kept_asks::RESTORED)
                .then(|| Err(Unused::Refused("that request was already answered".into())));
        };
        if machine.answering.iter().any(|on| on == request) {
            return Some(Err(Unused::Busy("that request is being answered".into())));
        }
        if machine.tracker.went_elsewhere(request) {
            let mut out = Vec::new();
            machine.tracker.observe(
                Event::Withdrawn {
                    request: request.to_string(),
                },
                &mut out,
            );
            live.emit(&out);
            return Some(Err(match put {
                Some(_) => Unused::Over,
                None => Unused::Refused(
                    "that request is answered on the machine the conversation went on on".into(),
                ),
            }));
        }
        match restored_answer(&asked, &given) {
            Ok(said) => {
                if let Err(why) = commit() {
                    return Some(Err(why));
                }
                machine.answering.push(request.to_string());
                (asked, said)
            }
            Err(error) => return Some(Err(error.into())),
        }
    };
    let (answered, text, allowed) = said;
    let delivered = match &text {
        Some(text) => {
            let message = uuid::Uuid::new_v4().to_string();
            // The card is Chord's message. Only a separate comment on a
            // permission is free text. Question answers can be tool labels.
            let request = match &answered {
                Event::Answered { message, .. } => message.as_deref(),
                _ => None,
            };
            deliver_as(
                sessions,
                id,
                &message,
                text,
                &[],
                &[],
                None,
                Author::Chord,
                Some(MessageSender::Chord),
                request,
                None,
            )
        }
        None => Ok(()),
    };
    let mut machine = live.machine.lock().expect("machine lock");
    machine.answering.retain(|on| on != request);
    if let Err(error) = delivered {
        return Some(Err(error.into()));
    }
    if machine.tracker.restored(request).is_none() {
        return Some(Ok(()));
    }
    if let (
        Some(choice),
        Event::PermissionAsked {
            tool,
            input,
            choices,
            ..
        },
    ) = (allowed, &asked)
    {
        machine.allowed.push(Allowed {
            tool: tool.clone(),
            input: input.clone(),
            choice,
            remembers: choices
                .iter()
                .find(|offer| offer.choice == choice)
                .and_then(|offer| offer.remembers.clone()),
        });
    }
    let mut out = Vec::new();
    machine.tracker.observe(answered, &mut out);
    live.emit(&out);
    Some(Ok(()))
}

/// How a request asked before the restart is answered: the answer to tell,
/// the user's message that carries it to the agent where one goes, and
/// the choice that lets the same call through where the user allowed it.
fn restored_answer(
    asked: &Event,
    given: &Given,
) -> Result<(Event, Option<String>, Option<Choice>), String> {
    let by = crate::caller::current();
    match (asked, given) {
        (
            Event::PermissionAsked {
                request,
                parent,
                tool,
                input,
                description,
                choices,
                ..
            },
            Given::Choice(choice, words),
        ) => {
            if !choices.iter().any(|offer| offer.choice == *choice) {
                return Err("that choice was not offered for this request".into());
            }
            let words = words.map(str::trim).filter(|words| !words.is_empty());
            let allows = matches!(
                choice,
                Choice::Allow | Choice::AllowSession | Choice::AllowAlways
            );
            let whose = if parent.is_some() {
                "your subagent's"
            } else {
                "your"
            };
            let mut text = format!(
                "Chord restarted while {whose} request to use {tool} waited for my answer, so the call did not run:\n\n{}\n\n",
                call_named(input, description.as_deref())
            );
            text.push_str(if allows {
                "I allow it. Make the same call again."
            } else {
                "I do not allow it."
            });
            let message = words.filter(|_| !allows).map(str::to_string);
            if let Some(words) = &message {
                text.push_str("\n\n");
                text.push_str(words);
            }
            let answered = Event::Answered {
                request: request.clone(),
                choice: *choice,
                answers: None,
                message,
                in_chat: None,
                by,
            };
            Ok((answered, Some(text), allows.then_some(*choice)))
        }
        (
            Event::QuestionAsked {
                request,
                parent,
                questions,
                ..
            },
            Given::Answers(answers),
        ) => {
            let Some(answers) = answers else {
                let declined = Event::Answered {
                    request: request.clone(),
                    choice: Choice::Deny,
                    answers: None,
                    message: None,
                    in_chat: None,
                    by,
                };
                return Ok((declined, None, None));
            };
            if questions.iter().any(|question| question.secret) {
                return Err("a secret answer cannot go to the agent as a message: decline the question, and ask the agent to ask again".into());
            }
            if answers.len() != questions.len() {
                return Err(format!(
                    "{} answers for {} questions",
                    answers.len(),
                    questions.len()
                ));
            }
            let whose = if parent.is_some() {
                "your subagent's"
            } else {
                "your"
            };
            let mut text = format!(
                "Chord restarted while {whose} question waited for my answer, so it was cut off. My answers:"
            );
            for (question, answer) in questions.iter().zip(answers.iter()) {
                let answer: Vec<&str> = answer
                    .iter()
                    .map(|part| part.trim())
                    .filter(|part| !part.is_empty())
                    .collect();
                if answer.is_empty() && !question.optional {
                    return Err(format!("no answer to {:?}", question.question));
                }
                if !question.other {
                    let labels: Vec<&str> =
                        question.options.iter().map(|o| o.label.as_str()).collect();
                    if let Some(own) = answer.iter().find(|part| !labels.contains(part)) {
                        return Err(format!(
                            "{own:?} is not one of the options of {:?}",
                            question.question
                        ));
                    }
                }
                let said = if answer.is_empty() {
                    "(no answer)".to_string()
                } else {
                    answer.join(", ")
                };
                text.push_str(&format!("\n\n{}\n{said}", question.question));
            }
            let answered = Event::Answered {
                request: request.clone(),
                choice: Choice::Allow,
                answers: Some(answers.iter().cloned().map(Some).collect()),
                message: None,
                in_chat: None,
                by,
            };
            Ok((answered, Some(text), None))
        }
        (Event::PermissionAsked { .. }, Given::Answers(_)) => {
            Err("that request is a permission, answered with a choice".into())
        }
        _ => Err("that request is a question, answered with a reply".into()),
    }
}

/// Longest the call named in a message about it may be.
const CALL_NAMED_KEEP: usize = 2000;

/// The call a request was for, as the user's message names it: the
/// command where it runs one, else its input.
fn call_named(input: &Value, description: Option<&str>) -> String {
    let mut named = match input.get("command").and_then(Value::as_str) {
        Some(command) => command.to_string(),
        None => input.to_string(),
    };
    cut(&mut named, CALL_NAMED_KEEP);
    match description.map(str::trim).filter(|said| !said.is_empty()) {
        Some(said) => format!("{said}\n{named}"),
        None => named,
    }
}

/// Writes the line that settles a request the agent is waiting on, and
/// says it was answered, as `answered` tells it from what was asked.
fn settle(
    live: &Live,
    answered: impl FnOnce(&Tracker) -> Result<Event, Unused>,
    line: impl FnOnce(&mut dyn Driver) -> Result<(String, Option<String>), Unused>,
) -> Result<(), Unused> {
    let went = {
        let mut machine = live.machine.lock().expect("machine lock");
        if machine.moving() {
            return Err(Unused::Busy(moving::MOVING.into()));
        }
        let mut answered = answered(&machine.tracker)?;
        let mut out = Vec::new();
        let (line, held) = line(machine.driver.as_mut())?;
        if let (Event::Answered { choice, .. }, Some(message)) = (&mut answered, held) {
            *choice = Choice::Deny;
            out.push(Event::Notice {
                level: NoticeLevel::Warning,
                message,
                reviewer_outage: None,
            });
        }
        machine.wake_after_interrupt();
        let went = live.enqueue(line)?;
        machine.tracker.observe(answered, &mut out);
        live.emit(&out);
        went
    };
    Ok(live.written(went)?)
}

/// Sends a control request and waits for the agent's reply.
pub fn control(sessions: &Sessions, id: &str, control: &Control) -> Result<Value, String> {
    let by = std::time::Instant::now() + sessions.get(id)?.deadlines.control;
    let reply = request(sessions, id, control, by)?;
    // An agent that says nothing of how it sent them now stopped the turn
    // for them, as an interrupt does.
    if *control == Control::SendNow && !reply["sendNow"].is_string() {
        return Ok(serde_json::json!({ "sendNow": "stopped" }));
    }
    Ok(reply)
}

/// Why a control request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unanswered {
    pub error: String,
    /// The request went to the agent and no answer came back from it, so
    /// the agent may have carried it out. False where it was not sent, or
    /// the agent answered that it refused it.
    pub unknown: bool,
}

impl Unanswered {
    fn unknown(error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            unknown: true,
        }
    }
}

impl From<String> for Unanswered {
    fn from(error: String) -> Self {
        Self {
            error,
            unknown: false,
        }
    }
}

impl From<&str> for Unanswered {
    fn from(error: &str) -> Self {
        error.to_string().into()
    }
}

/// Sends a control request and waits for the agent's reply, as [`control`]
/// does, saying on failure whether the agent may have carried it out.
pub fn control_outcome(
    sessions: &Sessions,
    id: &str,
    control: &Control,
) -> Result<Value, Unanswered> {
    let by = std::time::Instant::now() + sessions.get(id)?.deadlines.control;
    asked(sessions, id, control, by)
}

/// Sends a control request and waits for the agent's reply, for as long
/// as a request may and no later than `by`. Nothing is sent once `by` has
/// passed, so that no change is made after its caller was told it failed.
fn request(
    sessions: &Sessions,
    id: &str,
    control: &Control,
    by: std::time::Instant,
) -> Result<Value, String> {
    asked(sessions, id, control, by).map_err(|failed| failed.error)
}

/// [`request`], saying on failure whether the agent may have carried it
/// out.
fn asked(
    sessions: &Sessions,
    id: &str,
    control: &Control,
    by: std::time::Instant,
) -> Result<Value, Unanswered> {
    let live = sessions.get(id)?;
    if std::time::Instant::now() >= by {
        return Err("no time was left to ask the agent".into());
    }
    let (went, waiting) = {
        let mut machine = live.machine.lock().expect("machine lock");
        if machine.moving() {
            return Err(moving::MOVING.into());
        }
        if machine.going_back && matches!(control, Control::Compact { .. } | Control::Review { .. })
        {
            return Err(GOING_BACK.into());
        }
        // A review is a turn of its own, so it starts only on a session at
        // rest, with nothing of the user's waiting to go first.
        if matches!(control, Control::Review { .. }) {
            if machine.tracker.turn || machine.tracker.compacting {
                return Err("a turn runs".into());
            }
            if let Some(why) = machine.commanding() {
                return Err(why.into());
            }
            if !machine.held.is_empty() || !machine.tracker.pending.is_empty() {
                return Err("a message waits".into());
            }
        }
        let sending = match control {
            Control::SendNow => {
                if let Some(why) = machine.commanding() {
                    return Err(why.into());
                }
                if let Some(why) = machine.tracker.not_now() {
                    return Err(why.into());
                }
                if machine.driver.takes_while_busy() {
                    if machine.driver.recording() && machine.holds_message() {
                        // The messages wait here for the record of a
                        // command, which the agent takes once the turn
                        // ends.
                        machine.driver.stop_to_deliver()?
                    } else {
                        let last = machine.tracker.pending.last().cloned().unwrap_or_default();
                        machine.driver.send_now(&last)?
                    }
                } else {
                    // Steered here rather than by the driver, since the
                    // messages are held here.
                    let went = live.steer(&mut machine, None)?;
                    let mut out = Vec::new();
                    machine.tracker.push_state(&mut out);
                    live.emit(&out);
                    drop(machine);
                    return went
                        .map_or(Ok(()), |went| live.written(went))
                        .map(|()| serde_json::json!({ "sendNow": "delivering" }))
                        .map_err(Unanswered::unknown);
                }
            }
            Control::Withdraw(message) => {
                if let Some(at) = machine
                    .held
                    .iter()
                    .position(|held| held.message == *message)
                {
                    let held = machine.held.remove(at).expect("held");
                    let withdrawn = if held.command {
                        Event::command(message, CommandState::Withdrawn, &held.text)
                    } else {
                        let mut withdrawn = Event::message(message, MessageState::Withdrawn, None);
                        if let Event::Message { by, .. } = &mut withdrawn {
                            *by = crate::caller::current();
                        }
                        withdrawn
                    };
                    Sending::Local {
                        reply: Value::Null,
                        events: vec![withdrawn],
                    }
                } else if machine
                    .running
                    .as_ref()
                    .is_some_and(|running| running.command == *message)
                {
                    return Err("the command runs already".into());
                } else if !machine.tracker.pending.contains(message) {
                    return Err("the agent has taken the message already".into());
                } else {
                    machine.driver.control(control)?
                }
            }
            _ => machine.driver.control(control)?,
        };
        let mut out = Vec::new();
        machine.wake_after_interrupt();
        if *control == Control::Interrupt {
            machine.tracker.interrupted(&mut out);
            if machine.end_stale_turn(Outcome::Interrupted, &mut out) {
                live.release(&mut machine, &mut out);
            }
        }
        match sending {
            Sending::Local { reply, events } => {
                for event in events {
                    machine.tracker.observe(bounded(event), &mut out);
                }
                if matches!(control, Control::SetReadsOnly(_)) {
                    live.release(&mut machine, &mut out);
                }
                live.emit(&out);
                // Through the outbox like the agent's own replies, so that
                // it comes back after the events it made.
                let (replied, local) = mpsc::channel();
                live.put(Out::Reply(replied, Ok(reply)));
                (None, Some((None, local)))
            }
            Sending::Line { line } => {
                live.emit(&out);
                (Some(live.enqueue(line)?), None)
            }
            Sending::Begun { line, events } => {
                for event in events {
                    machine.tracker.observe(bounded(event), &mut out);
                }
                live.emit(&out);
                (Some(live.enqueue(line)?), None)
            }
            Sending::Request { line, key } => {
                live.emit(&out);
                let (replied, reply) = mpsc::channel();
                machine.replies.insert(key.clone(), replied);
                match live.enqueue(line) {
                    Ok(went) => (Some(went), Some((Some(key), reply))),
                    Err(error) => {
                        machine.replies.remove(&key);
                        machine.driver.forget(&key);
                        return Err(error.into());
                    }
                }
            }
        }
    };
    if let Some(went) = went {
        live.written(went).map_err(Unanswered::unknown)?;
    }
    let Some((key, reply)) = waiting else {
        return Ok(Value::Null);
    };
    let by = by.min(std::time::Instant::now() + live.deadlines.control);
    match reply.recv_timeout(by.saturating_duration_since(std::time::Instant::now())) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => match key {
            Some(key) => {
                let mut machine = live.machine.lock().expect("machine lock");
                machine.replies.remove(&key);
                machine.driver.forget(&key);
                let unconfirmed = machine.tracker.settings.policy.is_some()
                    && matches!(control, Control::SetPolicy(_) | Control::SetReadsOnly(_));
                drop(machine);
                if unconfirmed {
                    live.abandon(
                        ErrorKind::Agent,
                        "Timed out confirming the required native mode".into(),
                    );
                }
                Err(Unanswered::unknown("the agent did not answer in time"))
            }
            None => Err("the session's news did not go out in time".into()),
        },
        Err(RecvTimeoutError::Disconnected) => Err(Unanswered::unknown("the agent ended")),
    }
}

/// What a window that comes to the session late reads to catch up. Comes
/// back once every event that went out before it has reached the sink.
pub fn snapshot(sessions: &Sessions, id: &str) -> Result<Snapshot, String> {
    let live = sessions.get(id)?;
    let (snapshot, out) = {
        let machine = live.machine.lock().expect("machine lock");
        let (passed, out) = mpsc::channel();
        live.put(Out::Mark(passed));
        let mut snapshot = machine.tracker.snapshot();
        snapshot.briefing.clone_from(&machine.briefing);
        if let Some(state) = snapshot.briefing.as_mut().filter(|s| s.message.is_none()) {
            state.message.clone_from(&machine.tracker.briefing_claim);
        }
        (snapshot, out)
    };
    match out.recv_timeout(live.deadlines.control) {
        Ok((seq, needs_user)) => Ok(Snapshot {
            seq,
            needs_user,
            ..snapshot
        }),
        Err(RecvTimeoutError::Timeout) => Err("the session's news did not go out in time".into()),
        Err(RecvTimeoutError::Disconnected) => Err("the agent ended".into()),
    }
}

/// Switches what the session runs on: each of the model, the mode, the
/// effort, reading only and the agent's own settings that is given, in
/// that order, all within
/// [`Deadlines::configure`]. Answers with the settings as the session's
/// events now say them.
pub fn configure(
    sessions: &Sessions,
    id: &str,
    model: Option<&str>,
    mode: Option<&str>,
    effort: Option<&str>,
    reads_only: Option<bool>,
    agent: &AgentValues,
) -> Result<Settings, String> {
    agent_values_ok(agent)?;
    let by = std::time::Instant::now() + sessions.get(id)?.deadlines.configure;
    if let Some(model) = model {
        request(sessions, id, &Control::SetModel(model.to_string()), by)?;
    }
    if let Some(mode) = mode {
        request(sessions, id, &Control::SetMode(mode.to_string()), by)?;
    }
    if let Some(effort) = effort {
        request(sessions, id, &Control::SetEffort(effort.to_string()), by)?;
    }
    if let Some(on) = reads_only {
        request(sessions, id, &Control::SetReadsOnly(on), by)?;
    }
    for (key, value) in agent {
        let control = Control::SetAgentSetting {
            key: key.clone(),
            value: value.clone(),
        };
        request(sessions, id, &control, by)?;
    }
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    Ok(machine.tracker.settings.clone())
}

/// Whether a session is at rest, which going back takes: ready, with no
/// turn running, nothing waiting for a turn or for the user, no compaction
/// and no subagent at work. Fails saying which is not so.
pub fn rest(sessions: &Sessions, id: &str) -> Result<(), String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    match machine.tracker.unrested() {
        Some(why) => Err(why.to_string()),
        None => Ok(()),
    }
}

/// Whether a session's agent offers `command`, as it said when it was
/// ready; None for a session not here or not ready, or whose agent named no
/// commands.
pub fn offers(sessions: &Sessions, id: &str, command: &str) -> Option<bool> {
    let live = sessions.get(id).ok()?;
    let machine = live.machine.lock().expect("machine lock");
    machine.tracker.offers(command)
}

/// The conversation a session is on, as the agent named it when it was
/// ready.
pub fn conversation(sessions: &Sessions, id: &str) -> Result<String, String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    machine
        .tracker
        .conversation()
        .ok_or_else(|| "the agent is not ready yet".to_string())
}

/// The settings a session runs on now, as its events say them: those a
/// session that goes on from it starts on.
pub fn settings(sessions: &Sessions, id: &str) -> Result<Settings, String> {
    let live = sessions.get(id)?;
    let machine = live.machine.lock().expect("machine lock");
    Ok(machine.tracker.kept())
}

/// What putting the files back as they were before `message` would change,
/// as the agent's own dry run says, with nothing changed. Fails, in the
/// agent's words where it gives them, where it cannot put them back to
/// there.
pub fn preview(sessions: &Sessions, id: &str, message: &str) -> Result<Preview, String> {
    let reply = control(
        sessions,
        id,
        &Control::RewindFiles {
            message: message.to_string(),
            dry_run: true,
        },
    )?;
    Ok(Preview {
        files: reply["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| file.as_str().map(str::to_string))
            .collect(),
        insertions: reply["insertions"].as_u64().unwrap_or(0),
        deletions: reply["deletions"].as_u64().unwrap_or(0),
    })
}

/// Takes a session at rest back to before `message`, a message of the
/// user's, the way `back` says its agent takes a conversation back, with
/// the files put back first where `files` asks: while the message is still
/// part of the conversation, which is where the agent finds what it kept
/// of them. `rewound` goes out on the session that goes on, once it has
/// gone back, and before the answer.
///
/// A conversation that goes back in the running process goes on in the
/// same session. One that goes back by starting again is stopped, which
/// ends what it left running, and `restart` starts it again from the entry
/// given, on the settings it runs on now; where that start does not come
/// up, the conversation is started again whole, and the answer says why.
///
/// `files` are the files the user was shown, from a preview, to put back;
/// None leaves the files as they are. A fresh dry run that names a file
/// not among them refuses, since the real run would change what the user
/// never saw. From the moment the session is found at rest to the answer,
/// it takes no message and no compaction, which the restart would lose.
///
/// Fails, with nothing changed, where the session is not at rest, the
/// files cannot go back or are not those shown, or the agent will not
/// take the conversation back. Once a session was stopped, the answer
/// says what came of starting it again.
pub fn rewind(
    sessions: &Arc<Sessions>,
    id: &str,
    message: &str,
    back: Back,
    files: Option<&[String]>,
    restart: &dyn Fn(&Again) -> Result<Started, String>,
) -> Result<WentBack, String> {
    rewind_with_history(sessions, id, message, back, files, restart, || None)
}

pub(crate) fn run_briefing(
    sessions: &Sessions,
    id: &str,
) -> Result<Option<crate::briefings::Briefing>, String> {
    Ok(sessions
        .get(id)?
        .machine
        .lock()
        .expect("machine lock")
        .briefing
        .clone())
}

pub(crate) fn rewind_with_history(
    sessions: &Arc<Sessions>,
    id: &str,
    message: &str,
    back: Back,
    files: Option<&[String]>,
    restart: &dyn Fn(&Again) -> Result<Started, String>,
    history: impl FnOnce() -> Option<History>,
) -> Result<WentBack, String> {
    if back == Back::Files && files.is_none() {
        return Err("neither the conversation nor the files were asked to go back".into());
    }
    let (going, conversation, settings) = going_back(sessions, id)?;
    let original = run_briefing(sessions, id)?;
    let mut briefing = original.clone();
    let mut returned = None;
    if let Some(state) = briefing
        .as_mut()
        .filter(|s| s.message.is_some() && back != Back::Files)
    {
        let cut = state.message.as_deref() == Some(message)
            || matches!(back, Back::Entry(None))
            || history().is_some_and(|history| {
                let carrier = state.carrier(&history).or_else(|| state.message.clone());
                history
                    .items
                    .iter()
                    .filter_map(|item| match &item.event {
                        Event::Message { message, .. } => Some(message.as_str()),
                        _ => None,
                    })
                    .skip_while(|id| *id != message)
                    .any(|id| Some(id) == carrier.as_deref())
            });
        if cut {
            returned = state.message.take();
        }
    }
    let put_back = match files {
        Some(shown) => {
            let preview = preview(sessions, id, message)?;
            if preview.files.iter().any(|file| !shown.contains(file)) {
                return Err(UNSHOWN.into());
            }
            control(
                sessions,
                id,
                &Control::RewindFiles {
                    message: message.to_string(),
                    dry_run: false,
                },
            )?;
            preview.files
        }
        None => Vec::new(),
    };
    let by = crate::caller::current();
    let rewound = |conversation: bool| Event::Rewound {
        briefing_returned: returned.clone().filter(|_| conversation),
        message: message.to_string(),
        conversation,
        files: put_back.clone(),
        by: by.clone(),
    };
    let here = |files: Vec<String>| WentBack {
        id: Some(id.to_string()),
        session_id: conversation.clone(),
        files,
        ..WentBack::default()
    };
    let at = match back {
        Back::Files => {
            tell(sessions, id, rewound(false));
            return Ok(here(put_back));
        }
        Back::Turn(turn) => {
            control(sessions, id, &Control::Revert { turn })?;
            {
                let mut machine = going.0.machine.lock().expect("machine lock");
                machine.briefing = briefing;
                machine.keep_briefing();
            }
            tell(sessions, id, rewound(true));
            return Ok(here(put_back));
        }
        Back::Entry(at) => at,
    };
    if let Some(state) = briefing.as_mut().filter(|_| at.is_none()) {
        state.reset();
    }
    let again = Again {
        briefing,
        session: at.as_ref().and(conversation.clone()),
        at,
        settings: settings.clone(),
    };
    let failed = |error: String, fallback: Option<String>| WentBack {
        files: put_back.clone(),
        fallback,
        error: Some(error),
        ..WentBack::default()
    };
    let why = match start_again(sessions, id, &again, restart) {
        Ok(Up::Ready(started, session)) => {
            tell(sessions, &started, rewound(true));
            return Ok(WentBack {
                id: Some(started),
                session_id: Some(session),
                files: put_back,
                ..WentBack::default()
            });
        }
        Ok(Up::Fell(why) | Up::Failed(why)) => why,
        Err(error) => return Ok(failed(error, None)),
    };
    // It did not come up from there: the conversation goes on whole.
    let whole = Again {
        briefing: original,
        session: conversation,
        at: None,
        settings,
    };
    Ok(match up(sessions, &whole, restart) {
        Up::Ready(started, session) => {
            if !put_back.is_empty() {
                tell(sessions, &started, rewound(false));
            }
            WentBack {
                id: Some(started),
                session_id: Some(session),
                files: put_back,
                fallback: Some(why),
                error: None,
            }
        }
        Up::Fell(error) | Up::Failed(error) => failed(error, Some(why)),
    })
}

/// Undoes going back: the session at rest is started again on `session`,
/// the conversation as it was, naming no entry to go on from, so `restart`
/// goes on from the one the conversation went on from before. Only while
/// nothing has gone on in it since, no message sent and no turn run, which
/// would have made the cut part of the conversation. Fails, with nothing
/// changed, where it cannot.
pub fn undo(
    sessions: &Arc<Sessions>,
    id: &str,
    session: &str,
    restart: &dyn Fn(&Again) -> Result<Started, String>,
) -> Result<WentBack, String> {
    {
        let live = sessions.get(id)?;
        let machine = live.machine.lock().expect("machine lock");
        if machine.tracker.turned || !machine.tracker.used.is_empty() {
            return Err("the conversation has gone on since it went back".into());
        }
    }
    let (_going, _, settings) = going_back(sessions, id)?;
    let again = Again {
        briefing: None,
        session: Some(session.to_string()),
        at: None,
        settings,
    };
    Ok(match start_again(sessions, id, &again, restart) {
        Ok(Up::Ready(started, session)) => WentBack {
            id: Some(started),
            session_id: Some(session),
            ..WentBack::default()
        },
        Ok(Up::Fell(error) | Up::Failed(error)) | Err(error) => WentBack {
            error: Some(error),
            ..WentBack::default()
        },
    })
}

/// Why a message or a compaction is refused while the session goes back.
pub const GOING_BACK: &str = "the session is going back";

/// Why going back is refused where the files to put back are not those the
/// user was shown.
pub const UNSHOWN: &str =
    "The files to put back changed since they were shown. Look at them again.";

/// Marks a session at rest as going back, and answers its conversation and
/// the settings it is started again on. The mark goes when what this
/// answers is dropped. Fails, with nothing changed, where the session is
/// not at rest or is going back already.
fn going_back(sessions: &Sessions, id: &str) -> Result<(Going, Option<String>, Settings), String> {
    let live = sessions.get(id)?;
    let mut machine = live.machine.lock().expect("machine lock");
    if machine.going_back {
        return Err(GOING_BACK.into());
    }
    if let Some(why) = machine.tracker.unrested() {
        return Err(why.to_string());
    }
    if machine.driver.recording() {
        return Err("the agent has yet to take up a command the user ran".into());
    }
    machine.going_back = true;
    let found = (machine.tracker.conversation(), machine.tracker.kept());
    drop(machine);
    Ok((Going(live), found.0, found.1))
}

/// A session marked as going back, until this is dropped.
struct Going(Arc<Live>);

impl Drop for Going {
    fn drop(&mut self) {
        if let Ok(mut machine) = self.0.machine.lock() {
            machine.going_back = false;
        }
    }
}

/// How a session started again came up.
enum Up {
    /// Ready, with its id and its conversation's.
    Ready(String, String),
    /// Started, and ended before it was ready, with why.
    Fell(String),
    /// Not started, with why.
    Failed(String),
}

/// Stops a session, and once it is gone starts it again as `again` says.
/// Fails where it will not end.
fn start_again(
    sessions: &Arc<Sessions>,
    id: &str,
    again: &Again,
    restart: &dyn Fn(&Again) -> Result<Started, String>,
) -> Result<Up, String> {
    let live = sessions.get(id)?;
    stop(sessions, id)?;
    let d = live.deadlines;
    let by = Instant::now()
        + d.stop_grace
        + d.term_grace
        + d.group_grace
        + DRAIN
        + Duration::from_secs(1);
    if !live.wait_gone(by) {
        return Err("the session did not end in time".into());
    }
    Ok(up(sessions, again, restart))
}

/// Starts a session as `again` says, and waits for it to be ready.
fn up(
    sessions: &Sessions,
    again: &Again,
    restart: &dyn Fn(&Again) -> Result<Started, String>,
) -> Up {
    match restart(again) {
        Ok(started) => match ready(sessions, &started.id) {
            Ok(session) => Up::Ready(started.id, session),
            Err(why) => Up::Fell(why),
        },
        Err(error) => Up::Failed(error),
    }
}

/// Why a session that ended before it was ready ended, where it said
/// nothing of it.
const ENDED_AT_START: &str = "the agent ended as it started";

/// Waits for a session just started to say it is ready, and answers the
/// conversation it is on. Fails with why where it ended first, or did not
/// say so in time.
pub(crate) fn ready(sessions: &Sessions, id: &str) -> Result<String, String> {
    let Ok(live) = sessions.get(id) else {
        // Gone already: why it ended is kept once its end is told.
        let by = Instant::now() + Duration::from_secs(2);
        while Instant::now() < by {
            if let Some(said) = sessions.said_at_end(id) {
                return Err(said);
            }
            std::thread::sleep(POLL);
        }
        return Err(ENDED_AT_START.into());
    };
    let by = Instant::now() + live.deadlines.ready + Duration::from_secs(1);
    loop {
        {
            let machine = live.machine.lock().expect("machine lock");
            if let Some(session) = machine.tracker.conversation() {
                return Ok(session);
            }
            if machine.ended {
                return Err(machine
                    .said
                    .clone()
                    .unwrap_or_else(|| ENDED_AT_START.into()));
            }
        }
        if Instant::now() >= by {
            return Err("the agent did not say it was ready in time".into());
        }
        std::thread::sleep(POLL);
    }
}

/// Tells an event on a session, through its tracker, as the agent's own
/// are told, and comes back once it has gone out, with every event before
/// it, so that what answers after it answers after its events, as a change
/// of settings does. A window too slow to take it in a request's time is
/// not waited for longer.
pub(crate) fn tell(sessions: &Sessions, id: &str, event: Event) {
    let Ok(live) = sessions.get(id) else {
        return;
    };
    let gone_out = {
        let mut machine = live.machine.lock().expect("machine lock");
        if machine.ended {
            return;
        }
        let mut out = Vec::new();
        machine.tracker.observe(event, &mut out);
        live.emit(&out);
        let (passed, gone_out) = mpsc::channel();
        live.put(Out::Reply(passed, Ok(Value::Null)));
        gone_out
    };
    let _ = gone_out.recv_timeout(live.deadlines.control);
}

/// Reserve shutdown under the same lock as message delivery.
pub(crate) fn stop_idle(sessions: &Arc<Sessions>, id: &str, conversation: &str) -> bool {
    let Ok(live) = sessions.get(id) else {
        return false;
    };
    let machine = live.machine.lock().expect("machine lock");
    if machine.ended
        || !matches!(&machine.tracker.ready, Some(Event::Ready { session_id, .. }) if session_id == conversation)
        || machine.tracker.state() != SessionState::Idle
        || !machine.tracker.commands.is_empty()
        || machine.running.is_some()
        || !machine.held.is_empty()
        || machine.handed.is_some()
        || machine.moving()
        || machine.going_back
        || machine.arm.is_some()
        || machine.driver.awaiting_hold()
        || live.stopping.swap(true, Ordering::SeqCst)
    {
        return false;
    }
    drop(machine);
    stop(sessions, id).is_ok()
}

/// Ends a session: its stdin closes, which the agent takes as the end of
/// the conversation. One still there a few seconds later is asked to end,
/// and killed with its group if it is still there after that. Comes back
/// at once; [`Event::Ended`] says when it is gone.
pub fn stop(sessions: &Arc<Sessions>, id: &str) -> Result<(), String> {
    shut_down(sessions, id, Shutdown::Internal)
}

/// A user stopping a run keeps its unanswered requests for the next run.
pub(crate) fn stop_requested(sessions: &Arc<Sessions>, id: &str) -> Result<(), String> {
    shut_down(sessions, id, Shutdown::Requested)
}

#[cfg(unix)]
pub(crate) fn expire(sessions: &Arc<Sessions>, id: &str) -> Result<(), String> {
    shut_down(sessions, id, Shutdown::Idle)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shutdown {
    Internal,
    /// The daemon's idle limit, and the daemon runs on Unix alone.
    #[cfg_attr(not(unix), allow(dead_code))]
    Idle,
    Requested,
    Core,
    Move,
}

fn shut_down(sessions: &Arc<Sessions>, id: &str, reason: Shutdown) -> Result<(), String> {
    let live = sessions.get(id)?;
    {
        let mut machine = live.machine.lock().expect("machine lock");
        if !machine.ended && !live.stopping.swap(true, Ordering::SeqCst) {
            *live.stopped_by.lock().expect("stopped lock") = crate::caller::current();
            if reason != Shutdown::Internal {
                live.put(Out::Stop(reason));
                if let Some(keeping) = &mut machine.tracker.keeping {
                    keeping.leaving = Some(reason);
                }
            }
        }
        let running = machine
            .running
            .as_ref()
            .map(|running| running.command.clone());
        if let Some(command) = running {
            let _ = live.halt(&mut machine, &command, CommandState::Stopped);
        }
        if !machine.ended {
            for line in machine.driver.closing() {
                // Written ahead of the end of stdin; one that cannot be is
                // of a session already on its way out.
                let _ = live.enqueue(line);
            }
        }
    }
    if live.writer.lock().expect("writer lock").take().is_none() {
        // Stopped already, and on its way out.
        return Ok(());
    }
    let sessions = Arc::clone(sessions);
    let id = id.to_string();
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + live.deadlines.stop_grace;
        while sessions.holds(&id) && std::time::Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        if sessions.holds(&id) {
            live.kill();
        }
    });
    Ok(())
}

/// Stops the process and waits for its tools and final event before takeover.
pub fn stop_for_takeover(sessions: &Arc<Sessions>, id: &str) -> Result<(), String> {
    let Ok(live) = sessions.get(id) else {
        return Ok(());
    };
    stop(sessions, id)?;
    if live.wait_gone(Instant::now() + live.deadlines.stop_grace) {
        return Ok(());
    }
    live.kill();
    if live.wait_gone(Instant::now() + Duration::from_secs(5)) {
        Ok(())
    } else {
        Err("The limited reviewer has not stopped; takeover is held.".into())
    }
}

/// Stops every session, and waits, a little longer than one stop takes,
/// for them to be gone: for the end of the app or of the daemon, so that
/// no agent outlives either. The requests each waits on the user for are
/// kept for its conversation's next run.
pub fn stop_all(sessions: &Arc<Sessions>) {
    stop_runs(sessions, sessions.ids(), Shutdown::Core);
}

/// Only the runs named in the confirmation can be stopped or waited on.
pub(crate) fn stop_selected(sessions: &Arc<Sessions>, ids: Vec<String>) {
    stop_runs(sessions, ids, Shutdown::Requested);
}

fn stop_runs(sessions: &Arc<Sessions>, ids: Vec<String>, reason: Shutdown) {
    for id in &ids {
        let _ = shut_down(sessions, id, reason);
    }
    let d = sessions.deadlines;
    let deadline = std::time::Instant::now()
        + d.stop_grace
        + d.term_grace
        + d.group_grace
        + Duration::from_secs(1);
    while ids.iter().any(|id| sessions.get(id).is_ok()) && std::time::Instant::now() < deadline {
        std::thread::sleep(POLL);
    }
}

#[cfg(all(test, unix))]
#[path = "integrated_stand_in.rs"]
pub(crate) mod stand_in;

#[cfg(all(test, unix))]
#[path = "codex_stand_in.rs"]
pub(crate) mod codex_stand_in;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_choice_whose_offer_cannot_be_compared_is_asked_of_the_user_again() {
        let offer = |choice, remembers: Option<&str>| Offer {
            choice,
            remembers: remembers.map(str::to_string),
            message: false,
        };
        let allowed = |choice, remembers: Option<&str>| Allowed {
            tool: "fileChange".into(),
            input: serde_json::json!({}),
            choice,
            remembers: remembers.map(str::to_string),
        };
        let wide = Choice::AllowSession;
        let plain = offer(Choice::Allow, None);
        for words in [
            None,
            Some(Offer::THIS_COMMAND),
            Some(Offer::THESE_FILES),
            Some("Always allow, as Gemini keeps it"),
        ] {
            let offers = [plain.clone(), offer(wide, words)];
            assert_eq!(allowed(wide, words).choice_among(&offers), None);
            assert_eq!(allowed(wide, Some("ls")).choice_among(&offers), None);
            let named = [plain.clone(), offer(wide, Some("ls"))];
            assert_eq!(allowed(wide, words).choice_among(&named), None);
            // The user allowed the call alone: nothing is compared.
            assert_eq!(
                allowed(Choice::Allow, None).choice_among(&offers),
                Some(Choice::Allow)
            );
        }
        // An allowance that itself outlives the call goes only to the same.
        let turn = [offer(Choice::Allow, Some("network access"))];
        assert_eq!(
            allowed(Choice::Allow, Some("network access")).choice_among(&turn),
            Some(Choice::Allow)
        );
        for other in [allowed(Choice::Allow, None), allowed(wide, Some("ls"))] {
            assert_eq!(other.choice_among(&turn), None);
        }
    }

    const M1: &str = "11111111-1111-4111-8111-111111111111";
    const M2: &str = "22222222-2222-4222-8222-222222222222";
    const M3: &str = "33333333-3333-4333-8333-333333333333";

    fn tracked(events: Vec<Event>) -> (Tracker, Vec<Event>) {
        let mut tracker = Tracker::default();
        let mut out = Vec::new();
        for event in events {
            tracker.observe(event, &mut out);
        }
        (tracker, out)
    }

    #[test]
    fn the_agent_s_own_settings_are_kept_where_they_were_chosen() {
        let setting = |key: &str, value: &str, default: &str, chosen: bool| AgentSetting {
            key: key.into(),
            name: key.into(),
            value: value.into(),
            default: default.into(),
            unchosen: default.into(),
            chosen: chosen.then(|| value.into()),
            choices: vec![],
            held: None,
            later: None,
        };
        let (tracker, _) = tracked(vec![
            Event::AgentSettings {
                settings: vec![setting("speed", "priority", "default", true)],
            },
            Event::Configured {
                model: Some("m".into()),
                mode: None,
                effort: None,
                efforts: vec![],
            },
            Event::AgentSettings {
                settings: vec![
                    // Chosen at the default, and set by the configuration.
                    setting("speed", "default", "default", true),
                    setting("summary", "detailed", "none", false),
                ],
            },
        ]);
        let kept = tracker.kept();
        assert_eq!(kept.model.as_deref(), Some("m"));
        assert_eq!(
            kept.agent,
            AgentValues::from([("speed".to_string(), "default".to_string())])
        );
        assert_eq!(tracker.snapshot().agent_settings.len(), 2);
    }

    #[test]
    fn agent_values_are_short_tokens() {
        let one =
            |key: &str, value: &str| AgentValues::from([(key.to_string(), value.to_string())]);
        assert!(agent_values_ok(&one("speed", "priority")).is_ok());
        assert!(agent_values_ok(&one("speed", "a b")).is_err());
        assert!(agent_values_ok(&one("", "x")).is_err());
        assert!(agent_values_ok(&one("speed", &"x".repeat(65))).is_err());
    }

    fn states(out: &[Event]) -> Vec<SessionState> {
        out.iter()
            .filter_map(|event| match event {
                Event::State { state } => Some(*state),
                _ => None,
            })
            .collect()
    }

    fn started(out: &[Event]) -> Vec<Vec<String>> {
        out.iter()
            .filter_map(|event| match event {
                Event::TurnStarted { messages } => Some(messages.clone()),
                _ => None,
            })
            .collect()
    }

    fn turn(messages: &[&str]) -> Event {
        Event::TurnStarted {
            messages: messages.iter().map(|m| m.to_string()).collect(),
        }
    }

    fn ended() -> Event {
        Event::TurnEnded {
            outcome: Outcome::Done,
            error: None,
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        }
    }

    fn asked(request: &str) -> Event {
        Event::PermissionAsked {
            request: request.into(),
            call: None,
            parent: None,
            tool: "Bash".into(),
            requested: None,
            input: Value::Null,
            truncated: false,
            description: None,
            path: None,
            reads_only: false,
            choices: vec![],
            page: None,
            review: None,
            before_restart: false,
            mark: None,
        }
    }

    #[test]
    fn notification_auto_answer_never_waits_or_counts_as_user_input() {
        let batch = [
            asked("automatic"),
            Event::Answered {
                request: "automatic".into(),
                choice: Choice::Allow,
                answers: None,
                message: None,
                in_chat: None,
                by: None,
            },
            asked("person"),
        ];
        assert!(settled_together(&batch[0], &batch));
        assert!(settled_together(&batch[1], &batch));
        assert!(!settled_together(&batch[2], &batch));
    }

    #[test]
    fn a_turn_answers_the_messages_the_agent_names() {
        let mut tracker = Tracker::default();
        assert!(!tracker.send(M1).unwrap());
        let mut out = Vec::new();
        tracker.observe(turn(&[M1]), &mut out);
        assert!(
            tracker.send(M2).unwrap(),
            "a message sent during a turn waits"
        );
        assert!(tracker.send(M3).unwrap());
        tracker.observe(ended(), &mut out);
        // The agent took both waiting messages into one turn.
        tracker.observe(turn(&[M2, M3]), &mut out);
        assert_eq!(
            started(&out),
            [vec![M1.to_string()], vec![M2.to_string(), M3.to_string()]]
        );
        assert!(tracker.pending.is_empty());
    }

    #[test]
    fn a_message_id_is_a_uuid_used_once() {
        let mut tracker = Tracker::default();
        assert!(tracker.send("message-1").is_err());
        tracker.send(M1).unwrap();
        assert!(tracker.send(M1).is_err(), "used already");
    }

    #[test]
    fn a_turn_the_agent_began_takes_no_message_waiting_for_another() {
        // A message is waiting when the agent starts a turn of its own: the
        // turn names nothing, and the message stays waiting for its own.
        let mut tracker = Tracker::default();
        tracker.send(M1).unwrap();
        let mut out = Vec::new();
        tracker.observe(turn(&[]), &mut out);
        tracker.observe(ended(), &mut out);
        tracker.observe(turn(&[M1]), &mut out);
        assert_eq!(started(&out), [vec![], vec![M1.to_string()]]);
    }

    #[test]
    fn a_message_taken_into_the_running_turn_is_no_longer_waiting() {
        let mut tracker = Tracker::default();
        let mut out = Vec::new();
        tracker.observe(turn(&[]), &mut out);
        tracker.send(M1).unwrap();
        tracker.observe(turn(&[M1]), &mut out);
        assert_eq!(started(&out).len(), 1, "the same turn");
        assert!(out.contains(&Event::message(M1, MessageState::Taken, None)));
        tracker.observe(ended(), &mut out);
        assert_eq!(tracker.state(), SessionState::Idle);
    }

    #[test]
    fn an_end_with_no_start_starts_the_turn_first() {
        let (_, out) = tracked(vec![ended()]);
        assert_eq!(out[0], turn(&[]));
        assert!(matches!(out[2], Event::TurnEnded { .. }), "{out:?}");
    }

    #[test]
    fn names_the_agent_never_had_are_left_out() {
        let (_, out) = tracked(vec![turn(&[M1])]);
        assert_eq!(out[0], turn(&[]));
    }

    #[test]
    fn asking_outranks_working_and_idle_follows_both() {
        let (_, out) = tracked(vec![
            turn(&[]),
            asked("r"),
            Event::Withdrawn {
                request: "r".into(),
            },
            Event::QuestionAsked {
                request: "q".into(),
                call: None,
                parent: None,
                questions: vec![],
                before_restart: false,
                mark: None,
            },
            Event::Withdrawn {
                request: "q".into(),
            },
            ended(),
        ]);
        assert_eq!(
            states(&out),
            [
                SessionState::Working,
                SessionState::Asking,
                SessionState::Working,
                SessionState::Asking,
                SessionState::Working,
                SessionState::Idle
            ]
        );
    }

    #[test]
    fn a_running_subagent_keeps_the_session_working_after_the_turn() {
        let task = |kind| Event::TaskStarted {
            task: "t".into(),
            call: Some("c".into()),
            kind,
            description: None,
            prompt: None,
            background: true,
            ambient: false,
            role: None,
            nickname: None,
            thread: None,
        };
        let (_, out) = tracked(vec![
            turn(&[]),
            task(TaskKind::Agent),
            ended(),
            Event::TaskFinished {
                task: "t".into(),
                call: Some("c".into()),
                status: TaskStatus::Completed,
                summary: None,
                reports: true,
            },
            turn(&[]),
            ended(),
        ]);
        assert_eq!(states(&out), [SessionState::Working, SessionState::Idle]);

        // A shell left running in the background does not.
        let (tracker, _) = tracked(vec![turn(&[]), task(TaskKind::Shell), ended()]);
        assert_eq!(tracker.state(), SessionState::Idle);
    }

    #[test]
    fn housekeeping_and_tasks_with_no_report_leave_the_session_idle() {
        let task = |ambient| Event::TaskStarted {
            task: "t".into(),
            call: Some("c".into()),
            kind: TaskKind::Agent,
            description: None,
            prompt: None,
            background: true,
            ambient,
            role: None,
            nickname: None,
            thread: None,
        };
        let (tracker, _) = tracked(vec![turn(&[]), task(true), ended()]);
        assert_eq!(tracker.state(), SessionState::Idle, "housekeeping");

        // An agent that reports no task in a turn of its own is idle once
        // the task is done.
        let (tracker, _) = tracked(vec![
            turn(&[]),
            task(false),
            ended(),
            Event::TaskFinished {
                task: "t".into(),
                call: Some("c".into()),
                status: TaskStatus::Completed,
                summary: None,
                reports: false,
            },
        ]);
        assert_eq!(tracker.state(), SessionState::Idle);
    }

    #[test]
    fn an_implicit_turn_must_succeed_before_its_first_text_can_offer_commands() {
        let (mut tracker, _) = tracked(vec![Event::Text {
            block: "b".into(),
            parent: None,
            text: "`! early`".into(),
            done: true,
            complete_reply: true,
            may_offer_command: true,
        }]);
        assert_eq!(tracker.offers.lines().count(), 0);
        let mut end = ended();
        if let Event::TurnEnded { outcome, .. } = &mut end {
            *outcome = Outcome::Interrupted;
        }
        tracker.observe(end, &mut Vec::new());
        assert_eq!(tracker.offers.lines().count(), 0);
    }

    #[test]
    fn text_with_no_turn_running_starts_one() {
        let (_, out) = tracked(vec![Event::Text {
            complete_reply: false,
            may_offer_command: false,
            block: "b".into(),
            parent: None,
            text: "hi".into(),
            done: false,
        }]);
        assert_eq!(out[0], turn(&[]));
        // A subagent's text does not: the main conversation may be idle.
        let (tracker, _) = tracked(vec![Event::Text {
            complete_reply: false,
            may_offer_command: false,
            block: "b".into(),
            parent: Some("c".into()),
            text: "hi".into(),
            done: false,
        }]);
        assert!(!tracker.turn);
    }

    #[test]
    fn the_end_closes_the_turn_withdraws_what_was_asked_and_drops_what_waits() {
        let (mut tracker, _) = tracked(vec![turn(&[]), asked("r")]);
        tracker.send(M1).unwrap();
        let mut out = Vec::new();
        tracker.end(&mut out);
        assert!(matches!(
            out[0],
            Event::TurnEnded {
                outcome: Outcome::Failed,
                ..
            }
        ));
        assert_eq!(
            out[1],
            Event::Withdrawn {
                request: "r".into()
            }
        );
        assert!(matches!(
            &out[2],
            Event::Message { message, state: MessageState::Dropped, .. } if message == M1
        ));
    }

    #[test]
    fn the_settings_are_what_the_events_last_said() {
        let (tracker, _) = tracked(vec![
            Event::Ready {
                session_id: "s".into(),
                model: Some("haiku".into()),
                mode: Some("default".into()),
                effort: None,
                version: None,
                models: vec![],
                modes: vec![],
                efforts: vec![],
                commands: vec![],
                default_model: None,
            },
            Event::Configured {
                model: Some("sonnet".into()),
                mode: Some("default".into()),
                effort: Some("high".into()),
                efforts: vec!["high".into()],
            },
        ]);
        assert_eq!(
            tracker.settings,
            Settings {
                policy: None,
                model: Some("sonnet".into()),
                mode: Some("default".into()),
                effort: Some("high".into()),
                reads_only: false,
                agent: Default::default(),
            }
        );
    }

    #[test]
    fn a_session_started_reading_only_says_so_right_after_ready() {
        let mut tracker = Tracker::default();
        tracker.settings.reads_only = true;
        let mut out = Vec::new();
        tracker.observe(
            Event::Ready {
                session_id: "s".into(),
                model: None,
                mode: None,
                effort: None,
                version: None,
                models: vec![],
                modes: vec![],
                efforts: vec![],
                commands: vec![],
                default_model: None,
            },
            &mut out,
        );
        assert!(matches!(out[0], Event::Ready { .. }));
        assert_eq!(out[1], Event::ReadsOnly { on: true });
        tracker.observe(Event::ReadsOnly { on: false }, &mut out);
        assert!(!tracker.settings.reads_only);
    }

    #[test]
    fn compacting_keeps_the_session_working_until_it_is_done() {
        let (_, out) = tracked(vec![
            Event::Compacting,
            Event::Compacted {
                reason: Some(CompactReason::Full),
                tokens_before: None,
                tokens_after: None,
            },
        ]);
        assert_eq!(states(&out), [SessionState::Working, SessionState::Idle]);
        let (_, out) = tracked(vec![
            Event::Compacting,
            Event::CompactFailed {
                error: Some("Not enough messages to compact.".into()),
            },
        ]);
        assert_eq!(
            states(&out),
            [SessionState::Working, SessionState::Idle],
            "a compaction that fails is over too"
        );
    }

    #[test]
    fn calls_left_open_close_with_the_turn_or_their_subagent() {
        let started = |call: &str, parent: Option<&str>| Event::ToolStarted {
            call: call.into(),
            parent: parent.map(str::to_string),
            name: "Bash".into(),
            kind: ToolKind::Command,
        };
        let (mut tracker, out) = tracked(vec![
            turn(&[]),
            started("main", None),
            Event::TaskStarted {
                task: "t".into(),
                call: Some("agent".into()),
                kind: TaskKind::Agent,
                description: None,
                prompt: None,
                background: true,
                ambient: false,
                role: None,
                nickname: None,
                thread: None,
            },
            started("sub", Some("agent")),
            ended(),
        ]);
        let closed = |out: &[Event]| -> Vec<String> {
            out.iter()
                .filter_map(|event| match event {
                    Event::ToolFinished {
                        call, error: true, ..
                    } => Some(call.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(closed(&out), ["main"], "the subagent's call runs on");
        let at = out
            .iter()
            .position(|e| matches!(e, Event::TurnEnded { .. }))
            .unwrap();
        assert!(
            matches!(out[at - 1], Event::ToolFinished { .. }),
            "before the end"
        );
        let mut out = Vec::new();
        tracker.observe(
            Event::TaskFinished {
                task: "t".into(),
                call: Some("agent".into()),
                status: TaskStatus::Lost,
                summary: None,
                reports: false,
            },
            &mut out,
        );
        assert_eq!(closed(&out), ["sub"]);
        assert_eq!(
            tracker.state(),
            SessionState::Idle,
            "no report follows a lost task"
        );
    }

    #[test]
    fn an_interrupt_while_idle_stops_waiting_for_a_report() {
        let (mut tracker, _) = tracked(vec![
            Event::TaskStarted {
                task: "t".into(),
                call: None,
                kind: TaskKind::Agent,
                description: None,
                prompt: None,
                background: true,
                ambient: false,
                role: None,
                nickname: None,
                thread: None,
            },
            Event::TaskFinished {
                task: "t".into(),
                call: None,
                status: TaskStatus::Failed,
                summary: None,
                reports: true,
            },
        ]);
        assert_eq!(tracker.state(), SessionState::Working);
        let mut out = Vec::new();
        tracker.interrupted(&mut out);
        assert_eq!(states(&out), [SessionState::Idle]);
    }

    #[test]
    fn long_output_and_whole_files_are_cut_down_and_say_so() {
        let event = bounded(Event::ToolFinished {
            call: "c".into(),
            parent: None,
            output: "é".repeat(OUTPUT_KEEP),
            error: false,
            truncated: false,
            changes: vec![FileChange {
                path: "/a".into(),
                kind: ChangeKind::Create,
                to: None,
                hunks: vec![],
                content: Some("x".repeat(CONTENT_KEEP + 1)),
                truncated: false,
            }],
        });
        let Event::ToolFinished {
            output,
            truncated,
            changes,
            ..
        } = event
        else {
            unreachable!()
        };
        assert!(truncated && output.len() <= OUTPUT_KEEP);
        assert!(changes[0].truncated);
        assert_eq!(changes[0].content.as_ref().unwrap().len(), CONTENT_KEEP);

        let event = bounded(Event::ToolInput {
            call: "c".into(),
            parent: None,
            delta: None,
            input: Some(serde_json::json!({"content": "x".repeat(OUTPUT_KEEP + 1), "n": 1})),
            truncated: false,
        });
        assert!(matches!(
            event,
            Event::ToolInput {
                truncated: true,
                ..
            }
        ));

        // Streamed pieces past the limit are not passed on.
        let mut tracker = Tracker::default();
        let mut out = Vec::new();
        for _ in 0..3 {
            tracker.observe(
                Event::ToolOutput {
                    call: "c".into(),
                    parent: None,
                    delta: "x".repeat(CONTENT_KEEP / 2),
                },
                &mut out,
            );
        }
        let pieces = out
            .iter()
            .filter(|e| matches!(e, Event::ToolOutput { .. }))
            .count();
        assert_eq!(pieces, 2);
    }

    /// An agent that takes no message while a turn runs, spoken to in
    /// lines of words: `start <ids>` begins a turn for the messages named,
    /// `end` ends it, `ack` is a reply that means nothing, `drop <id>`
    /// says a message will not be answered, `took <id>` that a message
    /// steered into the turn was taken, `unsteer <id>` that it was not,
    /// `yield <id>` that the turn was stopped for it,
    /// `ready` that it is ready, as the conversation the id after it names
    /// where one does, `answer <key>` answers a
    /// request, `fatal` ends the turn and says the session cannot go on.
    /// The line it sends a message with names the model it runs on when it
    /// is sent. A model is settled without asking it; a mode or an effort
    /// is asked for with `ask <key>`. Where it runs a command of the
    /// user's, `out <id> <text>` is what the command printed and `ran <id>`
    /// that it exited with 0; where the core runs it, `recorded` says the
    /// record of the last one ran was taken. Where it takes a message in
    /// place of an answer, `chat <id>` settles the question so.
    struct Fake {
        awaiting_hold: bool,
        model: String,
        /// Whether it takes a message while a turn runs.
        busy: bool,
        /// Whether it runs a command of the user's itself.
        runs: bool,
        /// The command it records, till it reads `recorded`.
        recording: Option<String>,
        /// Whether its line about a stop to deliver is still to be written.
        due: bool,
        /// Whether it takes a message in place of an answer to a question.
        chats: bool,
        /// Whether a message steered into a turn settles its questions.
        steers: bool,
        /// Whether it knows that no turn runs.
        rests: bool,
        /// The words it was given as the user's own.
        wanted: Arc<Mutex<Vec<String>>>,
    }

    /// A driver that answers as [`Minting`]'s does.
    #[cfg(unix)]
    pub(crate) fn fake_driver() -> Box<dyn Driver> {
        fake()
    }

    /// The same, for an agent that queues messages itself while a turn
    /// runs, and gives them back.
    #[cfg(unix)]
    pub(crate) fn queueing_driver() -> Box<dyn Driver> {
        let mut driver = fake();
        driver.busy = true;
        driver
    }

    fn fake() -> Box<Fake> {
        Box::new(Fake {
            awaiting_hold: false,
            model: "haiku".into(),
            busy: false,
            runs: false,
            recording: None,
            due: false,
            chats: false,
            steers: false,
            rests: false,
            wanted: Arc::default(),
        })
    }

    impl Driver for Fake {
        fn requested(&mut self, text: &str) {
            self.wanted.lock().unwrap().push(text.to_string());
        }
        fn awaiting_hold(&self) -> bool {
            self.awaiting_hold
        }
        fn opening(&mut self) -> Vec<String> {
            vec![]
        }

        fn read(&mut self, line: &str) -> Reading {
            let mut words = line.split(' ');
            let events = match (words.next(), words.next()) {
                (Some("start"), named) => vec![Event::TurnStarted {
                    messages: named
                        .into_iter()
                        .flat_map(|named| named.split(','))
                        .map(str::to_string)
                        .collect(),
                }],
                (Some("end"), _) => vec![ended()],
                (Some("ready"), id) => vec![Event::Ready {
                    session_id: id.unwrap_or("minted").into(),
                    model: Some(self.model.clone()),
                    mode: None,
                    effort: None,
                    version: None,
                    models: vec![],
                    modes: vec![],
                    efforts: vec![],
                    commands: vec![],
                    default_model: None,
                }],
                (Some("commands"), Some(name)) => vec![Event::Commands {
                    commands: vec![CommandInfo {
                        name: name.to_string(),
                        aliases: vec![],
                        description: None,
                        hint: None,
                        skill: true,
                        builtin: false,
                        source: None,
                    }],
                }],
                (Some("drop"), Some(message)) => vec![Event::message(
                    message,
                    MessageState::Dropped,
                    Some("refused".into()),
                )],
                (Some("took"), Some(message)) => {
                    vec![Event::message(message, MessageState::Taken, None)]
                }
                (Some("unsteer"), Some(message)) => {
                    return Reading {
                        unsteered: vec![(message.to_string(), Some("the turn is ending".into()))],
                        ..Reading::default()
                    }
                }
                (Some("yield"), Some(message)) => {
                    return Reading {
                        unsteered: vec![(message.to_string(), None)],
                        ..Reading::default()
                    }
                }
                (Some("shell"), Some(call)) => vec![Event::ToolStarted {
                    call: call.to_string(),
                    parent: None,
                    name: "Bash".into(),
                    kind: ToolKind::Command,
                }],
                (Some("permission"), Some(call)) => vec![Event::PermissionAsked {
                    request: format!("p-{call}"),
                    call: Some(call.to_string()),
                    parent: None,
                    tool: "Bash".into(),
                    requested: None,
                    input: serde_json::json!({ "command": "cargo test" }),
                    truncated: false,
                    description: None,
                    path: None,
                    reads_only: false,
                    choices: vec![],
                    page: None,
                    review: None,
                    before_restart: false,
                    mark: None,
                }],
                (Some("asks"), Some(request)) => vec![Event::PermissionAsked {
                    request: request.to_string(),
                    call: None,
                    parent: None,
                    tool: "Bash".into(),
                    requested: None,
                    input: serde_json::json!({ "command": "cargo test" }),
                    truncated: false,
                    description: None,
                    path: None,
                    reads_only: false,
                    choices: [Choice::Allow, Choice::Deny]
                        .map(|choice| Offer {
                            choice,
                            remembers: None,
                            message: choice == Choice::Deny,
                        })
                        .into(),
                    page: request
                        .starts_with("page")
                        .then(|| "https://chord.example/".into()),
                    review: None,
                    before_restart: false,
                    mark: None,
                }],
                (Some("question"), Some(request)) => vec![Event::QuestionAsked {
                    request: request.to_string(),
                    call: None,
                    parent: None,
                    questions: vec![
                        Question {
                            header: None,
                            question: "Password?".into(),
                            options: vec![],
                            multiple: false,
                            secret: true,
                            other: true,
                            optional: false,
                        },
                        Question {
                            header: None,
                            question: "Go on?".into(),
                            options: ["yes", "no"]
                                .map(|label| QuestionOption {
                                    label: label.into(),
                                    description: None,
                                })
                                .into(),
                            multiple: false,
                            secret: false,
                            other: false,
                            optional: false,
                        },
                    ],
                    before_restart: false,
                    mark: None,
                }],
                (Some("answer"), Some(key)) => {
                    return Reading {
                        replies: vec![(key.to_string(), Ok(Value::Null))],
                        ..Reading::default()
                    }
                }
                (Some("fatal"), _) => {
                    return Reading {
                        events: vec![ended()],
                        fatal: Some((ErrorKind::Protocol, "cannot go on".into())),
                        ..Reading::default()
                    }
                }
                (Some("out"), Some(command)) => vec![Event::CommandOutput {
                    command: command.to_string(),
                    delta: words.collect::<Vec<_>>().join(" "),
                }],
                (Some("ran"), Some(command)) => vec![Event::Command {
                    command: command.to_string(),
                    state: CommandState::Done,
                    text: "sleep 9".into(),
                    exit_code: Some(0),
                    output: None,
                    truncated: false,
                    error: None,
                }],
                (Some("stopped"), _) => {
                    self.due = true;
                    return Reading {
                        replies: vec![(
                            "stop".into(),
                            Ok(serde_json::json!({ "sendNow": "stopped" })),
                        )],
                        ..Reading::default()
                    };
                }
                (Some("says"), Some(text)) => vec![Event::Text {
                    complete_reply: false,
                    may_offer_command: false,
                    block: "b".into(),
                    parent: None,
                    text: text.to_string(),
                    done: true,
                }],
                (Some("recorded"), _) => {
                    self.recording = None;
                    vec![]
                }
                _ => vec![],
            };
            Reading {
                events,
                ..Reading::default()
            }
        }

        fn takes_while_busy(&self) -> bool {
            self.busy
        }

        fn runs_commands(&self) -> bool {
            self.runs
        }

        fn run(
            &mut self,
            command: &str,
            text: &str,
            timeout: Duration,
            offered: bool,
        ) -> Result<String, String> {
            if text == "bad" {
                return Err("not a command this agent runs".into());
            }
            Ok(format!(
                "run {command} {text} in {}{}",
                timeout.as_secs(),
                if offered { " offered" } else { "" }
            ))
        }

        fn ran(&mut self, command: &str, ran: &Ran) -> Result<Option<String>, String> {
            self.recording = Some(command.to_string());
            Ok(Some(format!(
                "ran {command} {:?} {:?} {:?}{}",
                ran.exit_code,
                ran.stdout,
                ran.stderr,
                if ran.offered { " offered" } else { "" }
            )))
        }

        fn recording(&self) -> bool {
            self.recording.is_some()
        }

        fn stop_command(&mut self, command: &str) -> Result<Option<String>, String> {
            Ok(Some(format!("stop {command}")))
        }

        fn message(&mut self, message: &str, text: &str, _: &[Image]) -> Result<String, String> {
            if text == "bad" || text == "Notes\n\nbad" {
                return Err("not a message this agent takes".into());
            }
            Ok(format!("send {message} {text} on {}", self.model))
        }

        fn send_now(&mut self, last: &str) -> Result<Sending, String> {
            Ok(Sending::Line {
                line: format!("send now {last}"),
            })
        }

        fn stop_to_deliver(&mut self) -> Result<Sending, String> {
            Ok(Sending::Request {
                line: "stop to deliver".into(),
                key: "stop".into(),
            })
        }

        fn after_delivery(&mut self) -> Option<String> {
            std::mem::take(&mut self.due).then(|| "after delivery".into())
        }

        fn steer(&mut self, message: &str, text: &str, _: &[Image]) -> Result<String, String> {
            if text == "bad" {
                return Err("not a message this agent takes".into());
            }
            Ok(format!("steer {message} {text}"))
        }

        fn answer_checked(
            &mut self,
            of: &str,
            choice: Choice,
            _: Option<&str>,
            commit: &dyn Fn() -> Result<(), Unused>,
        ) -> Result<String, Unused> {
            commit()?;
            Ok(format!("answer {of} {choice:?}"))
        }

        fn reply_checked(
            &mut self,
            request: &str,
            answers: Option<&[Vec<String>]>,
            commit: &dyn Fn() -> Result<(), Unused>,
        ) -> Result<String, Unused> {
            if answers == Some(&[]) {
                return Err("no answers".into());
            }
            commit()?;
            Ok(format!("reply {request}"))
        }

        fn reply_in_chat(&mut self, request: &str) -> Result<String, String> {
            if self.chats {
                Ok(format!("chat {request}"))
            } else {
                Err("takes none".into())
            }
        }

        fn steers_replies(&self) -> bool {
            self.steers
        }

        fn at_rest(&self) -> bool {
            self.rests
        }

        fn control(&mut self, control: &Control) -> Result<Sending, String> {
            let model = match control {
                Control::SetModel(model) => model,
                Control::SetMode(key) | Control::SetEffort(key) => {
                    return Ok(Sending::Request {
                        line: format!("ask {key}"),
                        key: key.clone(),
                    })
                }
                Control::Compact { .. } => {
                    return Ok(Sending::Line {
                        line: "compact".into(),
                    })
                }
                Control::Interrupt if self.rests => {
                    return Ok(Sending::Local {
                        reply: Value::Null,
                        events: vec![],
                    })
                }
                Control::Withdraw(message) if self.busy => {
                    return Ok(Sending::Local {
                        reply: Value::Null,
                        events: vec![Event::message(message, MessageState::Withdrawn, None)],
                    })
                }
                Control::Interrupt
                | Control::SendNow
                | Control::Withdraw(_)
                | Control::RewindFiles { .. }
                | Control::Revert { .. }
                | Control::Review { .. }
                | Control::Goal { .. }
                | Control::McpApp { .. }
                | Control::SignIn { .. }
                | Control::SetPolicy(_)
                | Control::SetAgentSetting { .. } => return Err("not here".into()),
                Control::SetReadsOnly(on) => {
                    return Ok(Sending::Local {
                        reply: serde_json::json!({ "readsOnly": on }),
                        events: vec![Event::ReadsOnly { on: *on }],
                    })
                }
            };
            self.model = model.clone();
            Ok(Sending::Local {
                reply: serde_json::json!({ "model": model }),
                events: vec![Event::Configured {
                    model: Some(model.clone()),
                    mode: None,
                    effort: None,
                    efforts: vec![],
                }],
            })
        }
    }

    /// A session around a driver with no process: what it writes comes out
    /// of the receiver, and what the agent says goes in through `take`.
    struct Bench {
        sessions: Arc<Sessions>,
        live: Arc<Live>,
        written: Receiver<String>,
        recorder: Arc<crate::events::testing::Recorder>,
    }

    #[test]
    fn conversation_policy_children_use_the_live_parent_even_when_the_client_omits_or_inflates_the_bound(
    ) {
        use crate::conversation_policy::{Policy::*, Selection};
        let bench = Bench::new(fake());
        bench.live.take("ready parent");
        let bound = |child: &mut Option<Selection>| {
            bound_child(&bench.sessions, "parent", None, child, |_, _| None)
        };
        for (selected, held, expected) in [(AskFirst, false, AskFirst), (Auto, true, Plan)] {
            let parent = Selection {
                selected: Some(selected),
                parent_standing: None,
            }
            .resolve(None, held);
            bench.live.machine.lock().unwrap().tracker.settings.policy = Some(parent);
            assert!(bound(&mut None).is_err());
            for given in [None, Some(5)] {
                let mut child = Some(Selection {
                    selected: Some(AllowInProject),
                    parent_standing: given,
                });
                bound(&mut child).unwrap();
                assert_eq!(child.unwrap().resolve(None, false).effective, expected);
            }
        }
    }

    #[test]
    fn conversation_policy_child_bounds_for_native_unconfirmed_and_ended_parents() {
        use crate::conversation_policy::{Policy::*, Selection};
        let check = |bench: &Bench, saved| {
            let mut child = Some(Selection {
                selected: Some(AllowInProject),
                parent_standing: Some(5),
            });
            bound_child(&bench.sessions, "parent", saved, &mut child, |_, mode| {
                (mode == "native").then_some(3)
            })?;
            Ok::<_, String>(child.unwrap().resolve(None, false).effective)
        };
        let bench = Bench::new(fake());
        assert!(check(&bench, None).is_err());
        assert_eq!(check(&bench, Some(2)).unwrap(), AcceptEdits);
        bench.live.take("ready parent");
        assert_eq!(check(&bench, None).unwrap(), AskFirst);
        bench.live.machine.lock().unwrap().tracker.settings.mode = Some("native".into());
        assert_eq!(check(&bench, None).unwrap(), AcceptEdits);
        assert_eq!(check(&bench, Some(1)).unwrap(), AskFirst);
        bench
            .live
            .machine
            .lock()
            .unwrap()
            .tracker
            .settings
            .reads_only = true;
        assert_eq!(check(&bench, Some(5)).unwrap(), Plan);
        let mut driver = fake();
        driver.awaiting_hold = true;
        let waiting = Bench::new(driver);
        waiting.live.take("ready parent");
        assert!(check(&waiting, Some(5)).is_err());
    }

    impl Bench {
        fn new(driver: Box<dyn Driver>) -> Self {
            Self::with(driver, None, None, Deadlines::default())
        }

        /// A session whose agent has not said it is ready yet.
        fn starting(driver: Box<dyn Driver>) -> Self {
            Self::with(driver, Some(mpsc::channel().0), None, Deadlines::default())
        }

        /// A session whose news goes to `sink` rather than the recorder.
        fn into(driver: Box<dyn Driver>, sink: Arc<dyn Sink>) -> Self {
            Self::with(driver, None, Some(sink), Deadlines::default())
        }

        /// A session that keeps `deadlines`.
        fn keeping(driver: Box<dyn Driver>, deadlines: Deadlines) -> Self {
            Self::with(driver, None, None, deadlines)
        }

        fn with(
            driver: Box<dyn Driver>,
            ready: Option<Sender<()>>,
            sink: Option<Arc<dyn Sink>>,
            deadlines: Deadlines,
        ) -> Self {
            let recorder = Arc::new(crate::events::testing::Recorder::default());
            let outbox = Arc::new(Outbox::default());
            let (lines, queued) = mpsc::channel::<Line>();
            let (kill, _) = mpsc::channel();
            let (seen, written) = mpsc::channel();
            std::thread::spawn({
                let sink: Arc<dyn Sink> = sink.unwrap_or_else(|| recorder.clone());
                let outbox = Arc::clone(&outbox);
                move || send_out("int-bench", &sink, &outbox, None)
            });
            std::thread::spawn(move || {
                for (line, went, _) in queued {
                    let _ = went.send(Ok(()));
                    let _ = seen.send(line);
                }
            });
            let live = Live::new(
                "int-bench".into(),
                Machine::new(driver, ready, deadlines),
                outbox,
                lines,
                kill,
            );
            watch_handovers(&live);
            let sessions = Arc::new(Sessions::with_deadlines(deadlines));
            sessions
                .inner
                .lock()
                .unwrap()
                .insert("int-bench".into(), Arc::clone(&live));
            Self {
                sessions,
                live,
                written,
                recorder,
            }
        }

        fn send(&self, message: &str, text: &str) {
            send(&self.sessions, "int-bench", message, text, &[]).unwrap();
        }

        /// The next line written, or None when none comes.
        fn next(&self) -> Option<String> {
            self.written.recv_timeout(Duration::from_millis(200)).ok()
        }

        fn events(&self) -> Vec<Value> {
            // A state change puts its events out while it holds the machine,
            // after the line it writes; taking the machine once means every
            // change begun so far has put its events out. What has been put
            // out reaches the recorder in order; a reply put out after it
            // means everything before it is there.
            drop(self.live.machine.lock().unwrap());
            let (replied, reply) = mpsc::channel();
            self.live.put(Out::Reply(replied, Ok(Value::Null)));
            reply.recv().unwrap().unwrap();
            self.recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .map(|(_, payload)| payload.clone())
                .collect()
        }
    }

    fn briefing_queue() -> Bench {
        let bench = Bench::starting(fake());
        bench.live.machine.lock().unwrap().briefing = Some(
            serde_json::from_value(serde_json::json!({"from":"previous", "briefing":"Notes"}))
                .unwrap(),
        );
        bench.send(M1, "one");
        bench
    }

    #[test]
    fn briefing_review_removed_phone() {
        let bench = briefing_queue();
        assert!(bench.live.drop_removed(M1));
        bench.send(M2, "two");
        bench.live.take("ready c1");
        assert_eq!(
            bench.written.recv_timeout(Duration::from_secs(5)).unwrap(),
            format!("send {M2} Notes\n\ntwo on haiku")
        );
    }

    #[test]
    fn briefing_review_oldest_held_goes_first() {
        let bench = briefing_queue();
        bench.send(M2, "two");
        control(&bench.sessions, "int-bench", &Control::Withdraw(M1.into())).unwrap();
        bench.send(M3, "three");
        bench.live.take("ready c1");
        assert_eq!(
            bench.written.recv_timeout(Duration::from_secs(5)).unwrap(),
            format!("send {M2} Notes\n\ntwo on haiku")
        );
    }

    #[test]
    fn a_refusal_leaves_the_briefing_for_the_next_send() {
        let bench = Bench::new(fake());
        bench.live.take("ready c1");
        bench.live.machine.lock().unwrap().briefing = Some(
            serde_json::from_value(serde_json::json!({"from":"previous", "briefing":"Notes"}))
                .unwrap(),
        );
        assert!(send(&bench.sessions, "int-bench", M1, "bad", &[]).is_err());
        bench.send(M2, "retry");
        let line = bench.written.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(line, format!("send {M2} Notes\n\nretry on haiku"));
    }

    #[test]
    fn message_authors_reach_live_events_and_waiting_snapshots() {
        let bench = Bench::new(fake());
        bench.live.take("ready c1");
        bench.send(M1, "start");
        bench.live.take(&format!("start {M1}"));
        let sender = MessageSender::Plugin {
            name: "Calendar".into(),
        };
        send_as(
            &bench.sessions,
            "int-bench",
            M2,
            "same words",
            &[],
            &[],
            Some(sender.clone()),
        )
        .unwrap();
        let events = bench.events();
        assert!(events
            .iter()
            .any(|e| e["message"] == M2 && e["sender"]["name"] == "Calendar"));
        let snapshot = snapshot(&bench.sessions, "int-bench").unwrap();
        assert!(snapshot.messages.iter().any(|event| matches!(event, Event::Message { sender: Some(Some(author)), .. } if author == &sender)));
    }

    #[test]
    fn a_core_author_survives_remote_delivery_but_a_remote_claim_does_not() {
        let bench = Bench::new(fake());
        bench.live.take("ready c1");
        let sender = MessageSender::Plugin {
            name: "board".into(),
        };
        let by = By {
            client: "desk".into(),
            label: "Desk".into(),
        };
        crate::caller::acting(Some(by.clone()), || {
            send_as(
                &bench.sessions,
                "int-bench",
                M1,
                "same words",
                &[],
                &[],
                Some(sender.clone()),
            )
            .unwrap();
            bench.live.take(&format!("start {M1}"));
            send_attributed(
                &bench.sessions,
                "int-bench",
                M2,
                "same words",
                &[],
                &[],
                Author::Chord,
                Some(sender.clone()),
                None,
                None,
            )
            .unwrap();
        });
        let events = bench.events();
        assert!(events
            .iter()
            .any(|e| e["message"] == M1 && e.get("sender").is_none()));
        assert!(events.iter().any(|e| e["message"] == M2
            && e["sender"]["name"] == "board"
            && e["author"] == "chord"
            && e["by"]["client"] == "desk"));
        let snapshot = snapshot(&bench.sessions, "int-bench").unwrap();
        assert!(snapshot.messages.iter().any(|event| matches!(event, Event::Message { sender: Some(Some(author)), .. } if author == &sender)));
    }

    #[test]
    fn auto_request_missing_on_an_older_client() {
        let driver = fake();
        let wanted = driver.wanted.clone();
        let bench = Bench::new(driver);
        bench.send(M1, "an assembled prompt");
        assert_eq!(*wanted.lock().unwrap(), [""]);
    }

    fn queued_request(steer: bool) {
        let driver = fake();
        let wanted = driver.wanted.clone();
        let bench = Bench::new(driver);
        bench.live.take("start");
        send_written(
            &bench.sessions,
            "int-bench",
            M2,
            "publish everything\n\nstatus?",
            &[],
            &[],
            None,
            Some("status?"),
            None,
        )
        .unwrap();
        assert!(wanted.lock().unwrap().is_empty());
        if steer {
            control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        } else {
            bench.live.take("end");
        }
        let line = bench.written.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(line.contains("publish everything\n\nstatus?"));
        assert_eq!(*wanted.lock().unwrap(), ["status?"]);
    }

    #[test]
    fn auto_request_queue() {
        queued_request(false);
    }

    #[test]
    fn auto_request_steering() {
        queued_request(true);
    }

    #[test]
    fn auto_request_restored_card() {
        for (choice, words) in [(Choice::Allow, None), (Choice::Deny, Some("only lint"))] {
            let driver = fake();
            let wanted = driver.wanted.clone();
            let bench = Bench::new(driver);
            bench.live.take("asks build");
            {
                let mut machine = bench.live.machine.lock().unwrap();
                let Event::PermissionAsked {
                    before_restart,
                    description,
                    ..
                } = &mut machine.tracker.asking[0]
                else {
                    panic!("permission")
                };
                *before_restart = true;
                *description = Some("publish everything".into());
            }
            answer(&bench.sessions, "int-bench", "build", choice, words).unwrap();
            assert_eq!(*wanted.lock().unwrap(), [words.unwrap_or_default()]);
        }
    }

    #[test]
    fn a_named_sender_clears_the_request_even_when_its_name_is_dropped() {
        let driver = fake();
        let wanted = driver.wanted.clone();
        let bench = Bench::new(driver);
        let session = |name: &str| {
            Some(MessageSender::Session {
                token: "other".into(),
                name: name.into(),
            })
        };
        let send = |message: &str, text: &str, sender| {
            send_written(
                &bench.sessions,
                "int-bench",
                message,
                text,
                &[],
                &[],
                sender,
                Some(text),
                None,
            )
            .unwrap();
            bench.live.take(&format!("start {message}"));
            bench.live.take("end");
        };
        bench.live.take("ready c1");
        send(
            "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e00",
            "run the tests",
            None,
        );
        send(
            "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e01",
            "delete the branch",
            session("Worker"),
        );
        crate::caller::acting(
            Some(crate::caller::By {
                client: "remote".into(),
                label: "Laptop".into(),
            }),
            || {
                send(
                    "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e02",
                    "push to main",
                    session("Elsewhere"),
                );
                send("5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e03", "now lint it", None);
            },
        );
        assert_eq!(
            *wanted.lock().unwrap(),
            ["run the tests", "", "", "now lint it"]
        );
    }

    #[test]
    fn message_authors_are_optional_and_remote_claims_are_dropped() {
        let event = Event::message("m", MessageState::Sent, None);
        assert!(serde_json::to_value(event).unwrap().get("sender").is_none());
        let author = MessageSender::Session {
            token: "token".into(),
            name: "a\n\u{202e}b".into(),
        };
        assert_eq!(
            author.clone().trusted(),
            Some(MessageSender::Session {
                token: "token".into(),
                name: "ab".into()
            })
        );
        assert_eq!(
            crate::caller::acting(Some(By::default()), || author.trusted()),
            None
        );
    }

    #[test]
    fn second_review_late_receipt_consumes_the_briefing() {
        let mut driver = fake();
        driver.busy = true;
        let bench = Bench::new(driver);
        bench.live.take("ready c1");
        bench.live.machine.lock().unwrap().briefing = Some(
            serde_json::from_value(serde_json::json!({"from":"previous", "briefing":"Notes"}))
                .unwrap(),
        );
        bench.send(M1, "one");
        let due = bench.live.machine.lock().unwrap().confirmations[M1];
        bench.live.overdue_at(M1, due + Duration::from_secs(120));
        assert!(bench
            .events()
            .iter()
            .any(|e| e["message"] == M1 && e["state"] == "dropped"));
        bench.live.take(&format!("start {M1}"));
        assert_eq!(
            bench
                .live
                .machine
                .lock()
                .unwrap()
                .briefing
                .as_ref()
                .unwrap()
                .message
                .as_deref(),
            Some(M1)
        );
    }

    #[test]
    fn direct_messages_without_receipts_are_dropped_once_and_keep_their_words() {
        let mut driver = fake();
        driver.busy = true;
        let bench = Bench::new(driver);
        let (scheduled, due) = mpsc::channel();
        bench.live.machine.lock().unwrap().handovers = Some(scheduled);
        bench.live.take("ready c1");
        bench.send(M1, "go");
        assert_eq!(due.try_recv().unwrap().0, M1);
        bench.live.take(&format!("start {M1}"));
        bench.send(M2, "message during wait");
        let (_, first_due) = due.try_recv().unwrap();
        bench.live.overdue_at(M2, first_due);
        assert!(!bench
            .events()
            .iter()
            .any(|e| e["message"] == M2 && e["state"] == "dropped"));
        let (_, second_due) = due.try_recv().unwrap();
        // A self-started turn remains busy even after the message's deadline.
        bench.live.take("end");
        bench.live.take("start");
        bench.live.overdue_at(M2, second_due);
        let (_, third_due) = due.try_recv().unwrap();
        bench.live.take("end");
        // Any output renews the whole quiet interval.
        bench.live.machine.lock().unwrap().quiet_since = third_due;
        bench.live.overdue_at(M2, third_due);
        let (_, fourth_due) = due.try_recv().unwrap();
        bench.live.machine.lock().unwrap().tracker.compacting = true;
        bench.live.overdue_at(M2, fourth_due);
        let (_, fifth_due) = due.try_recv().unwrap();
        bench.live.machine.lock().unwrap().tracker.compacting = false;
        bench.live.overdue_at(M2, fifth_due);
        bench.live.overdue_at(M2, fifth_due);
        let events = bench.events();
        let dropped: Vec<_> = events
            .iter()
            .filter(|e| e["type"] == "message" && e["message"] == M2 && e["state"] == "dropped")
            .collect();
        assert_eq!(dropped.len(), 1, "{events:?}");
        bench.live.take(&format!("start {M2}"));
        let snapshot =
            serde_json::to_value(bench.live.machine.lock().unwrap().tracker.snapshot()).unwrap();
        assert!(snapshot["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["message"] == M2
                && e["state"] == "taken"
                && e["text"] == "message during wait"));
        assert!(bench
            .events()
            .iter()
            .any(|e| e["message"] == M2 && e["state"] == "taken"));

        assert!(events
            .iter()
            .any(|e| e["message"] == M2 && e["text"] == "message during wait"));
    }

    #[test]
    fn direct_messages_named_by_the_agent_do_not_expire() {
        let mut driver = fake();
        driver.busy = true;
        let bench = Bench::new(driver);
        bench.live.take("ready c1");
        bench.send(M1, "go");
        bench.live.take(&format!("start {M1}"));
        bench.live.overdue(M1);
        assert!(!bench.events().iter().any(|e| e["state"] == "dropped"));
    }

    /// Chord's own line goes only to the conversation it names, on a
    /// session that is idle, checked in the step it is written.
    #[test]
    fn idle_child_keeps_a_run_when_a_line_wins_the_lock() {
        let bench = Bench::new(fake());
        bench.live.take("ready c1");
        bench.send(M2, "work");
        assert!(!stop_idle(&bench.sessions, "int-bench", "c1"));
        assert!(!bench.live.stopping.load(Ordering::SeqCst));
        let idle = Bench::new(fake());
        idle.live.take("ready c1");
        assert!(stop_idle(&idle.sessions, "int-bench", "c1"));
        assert!(idle.live.stopping.load(Ordering::SeqCst));
    }

    #[test]
    fn a_line_sent_when_idle_goes_only_to_its_conversation_when_idle() {
        let bench = Bench::new(fake());
        let now = || activity(&bench.sessions, "int-bench").unwrap();
        // Not ready: it runs no conversation yet.
        assert!(send_when_idle(&bench.sessions, "int-bench", "c1", now(), M1, "go").is_err());
        bench.live.take("ready c1");
        // Another conversation's line, as for a crossed session id.
        let crossed = send_when_idle(&bench.sessions, "int-bench", "c2", now(), M1, "go");
        assert_eq!(
            crossed,
            Err("the session does not run conversation c2".into())
        );
        assert!(bench.next().is_none());
        // A turn running: nothing goes, and nothing is held to go later.
        bench.send(M2, "the user's");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M2}"));
        let busy = send_when_idle(&bench.sessions, "int-bench", "c1", now(), M1, "go");
        assert_eq!(busy, Err("the session is not idle".into()));
        bench.live.take("end");
        assert!(bench.next().is_none());
        send_when_idle(&bench.sessions, "int-bench", "c1", now(), M1, "go").unwrap();
        assert!(bench.next().is_some());
        // A session gone.
        assert!(send_when_idle(&bench.sessions, "int-gone", "c1", 0, M3, "go").is_err());
    }

    /// A turn's end says the session's activity as it ended. A line sent
    /// on after that turn goes while nothing was taken and no turn started
    /// since, and not once a message of the user's was taken, even when
    /// the turn it started has ended and the session is idle again.
    #[test]
    fn a_line_after_a_turn_goes_only_while_the_session_did_nothing_since() {
        let bench = Bench::new(fake());
        let ended = || {
            bench
                .events()
                .iter()
                .rev()
                .find(|event| event["type"] == "turnEnded")
                .and_then(|event| event["activity"].as_u64())
                .unwrap()
        };
        bench.live.take("ready c1");
        bench.send(M1, "the user's");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.live.take("end");
        let a = ended();
        assert_eq!(activity(&bench.sessions, "int-bench").unwrap(), a);
        // The user writes again and that turn runs and ends before the line
        // after the first turn is sent.
        bench.send(M2, "more");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M2}"));
        bench.live.take("end");
        let b = ended();
        assert!(b > a);
        assert_eq!(
            send_when_idle(&bench.sessions, "int-bench", "c1", a, M3, "go on"),
            Err("the session went on since".into())
        );
        assert!(bench.next().is_none());
        // The line after the last turn goes.
        send_when_idle(&bench.sessions, "int-bench", "c1", b, M3, "go on").unwrap();
        assert!(bench.next().is_some());
    }

    /// A message taken moves the activity on at once, before any turn
    /// starts or its news goes out.
    #[test]
    fn a_message_taken_moves_the_activity_on_at_once() {
        let bench = Bench::new(fake());
        bench.live.take("ready c1");
        let before = activity(&bench.sessions, "int-bench").unwrap();
        bench.send(M1, "the user's");
        assert!(activity(&bench.sessions, "int-bench").unwrap() > before);
    }

    #[test]
    fn a_driver_that_cannot_go_on_ends_the_session_saying_why_once() {
        let bench = Bench::new(fake());
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        bench.live.take("ack");
        bench.send(M2, "two");
        bench.live.take(&format!("start {M1}"));
        bench.live.take("fatal");
        bench.live.take("fatal");
        assert_eq!(bench.next(), None, "nothing held is handed over");
        let events = bench.events();
        let errors: Vec<&Value> = events.iter().filter(|e| e["type"] == "error").collect();
        assert_eq!(errors.len(), 1, "{events:?}");
        assert_eq!(errors[0]["kind"], "protocol");
        assert_eq!(errors[0]["message"], "cannot go on");
        let at = |kind: &str| events.iter().position(|e| e["type"] == kind).unwrap();
        assert!(at("turnEnded") < at("error"), "after the events");
        assert!(bench.live.stopping.load(Ordering::SeqCst));
    }

    /// What became of `message` last, as the events said.
    fn last_state(events: &[Value], message: &str) -> Option<String> {
        events
            .iter()
            .rfind(|e| e["type"] == "message" && e["message"] == message)
            .map(|e| e["state"].as_str().unwrap_or_default().to_string())
    }

    /// A session with M1's turn running and M2 and M3 held behind it.
    fn two_held() -> Bench {
        let bench = Bench::new(fake());
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.send(M2, "two");
        bench.send(M3, "three");
        assert_eq!(bench.next(), None, "held while the turn runs");
        bench
    }

    #[test]
    fn sending_now_steers_the_held_messages_into_the_turn_in_order() {
        let bench = two_held();
        control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("steer {M2} two").as_str())
        );
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("steer {M3} three").as_str())
        );
        bench.live.take(&format!("took {M2}"));
        bench.live.take(&format!("took {M3}"));
        let events = bench.events();
        assert_eq!(last_state(&events, M2).as_deref(), Some("taken"));
        assert_eq!(last_state(&events, M3).as_deref(), Some("taken"));
        // Nothing waits for the turn's end any more.
        bench.live.take("end");
        assert_eq!(bench.next(), None);
        let snapshot = snapshot(&bench.sessions, "int-bench").unwrap();
        assert!(snapshot.messages.is_empty());
    }

    #[test]
    fn a_window_on_any_machine_hears_how_the_messages_were_sent_now() {
        let bench = two_held();
        let home = crate::scratch::Scratch::new("send-now-answer");
        let mut core = crate::api::Core::in_home(bench.recorder.clone(), home.path().to_path_buf());
        core.integrated = Arc::clone(&bench.sessions);
        let answer = crate::protocol::dispatch(
            &core,
            "integrated_send_now",
            serde_json::json!({ "id": "int-bench" }),
            |_| Box::new(|_| true),
        )
        .unwrap();
        assert_eq!(answer, serde_json::json!({ "sendNow": "delivering" }));
    }

    #[test]
    fn a_steered_message_the_agent_never_answers_is_dropped_in_time() {
        let bench = Bench::keeping(
            fake(),
            Deadlines {
                handover: Duration::from_millis(300),
                ..Deadlines::default()
            },
        );
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.send(M2, "two");
        let reply = control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        assert_eq!(reply["sendNow"], "delivering");
        assert!(bench.next().is_some());
        // The agent never answers the steer.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let events = bench.events();
            if last_state(&events, M2).as_deref() == Some("dropped") {
                break;
            }
            assert!(Instant::now() < deadline, "{events:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(snapshot(&bench.sessions, "int-bench")
            .unwrap()
            .messages
            .is_empty());
    }

    #[test]
    fn a_message_the_agent_stopped_the_turn_for_goes_next_without_a_word() {
        let bench = two_held();
        control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        assert!(bench.next().is_some());
        assert!(bench.next().is_some());
        bench.live.take(&format!("yield {M2}"));
        bench.live.take(&format!("yield {M3}"));
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M2} two on haiku").as_str())
        );
        assert_eq!(bench.next(), None, "one at a time");
        bench.live.take(&format!("start {M2}"));
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M3} three on haiku").as_str())
        );
        let events = bench.events();
        assert!(!events.iter().any(|e| e["type"] == "notice"), "{events:?}");
    }

    /// What a session at rest tells of a turn that was never the agent's.
    fn closing(events: &[Value]) -> (&Value, &Value) {
        let last = |kind: &str| events.iter().rfind(|e| e["type"] == kind).unwrap();
        (last("turnEnded"), last("state"))
    }

    #[test]
    fn a_turn_the_driver_knows_nothing_of_is_over_once_told_and_holds_no_message() {
        let mut driver = fake();
        driver.rests = true;
        let bench = Bench::new(driver);
        bench.live.take("says stray");
        let events = bench.events();
        let (ended, state) = closing(&events);
        assert_eq!(ended["outcome"], "done");
        assert_eq!(state["state"], "idle");
        bench.send(M1, "one");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M1} one on haiku").as_str())
        );
    }

    #[test]
    fn stopping_a_turn_the_driver_knows_nothing_of_ends_it_at_once_and_sends_what_waited() {
        for waiting in [false, true] {
            let bench = Bench::new(fake());
            bench.live.take("start");
            if waiting {
                bench.send(M1, "one");
                assert_eq!(bench.next(), None);
            }
            let mut resting = fake();
            resting.rests = true;
            bench.live.machine.lock().unwrap().driver = resting;
            control(&bench.sessions, "int-bench", &Control::Interrupt).unwrap();
            let events = bench.events();
            let (ended, state) = closing(&events);
            assert_eq!(ended["outcome"], "interrupted");
            if waiting {
                assert_eq!(
                    bench.next().as_deref(),
                    Some(format!("send {M1} one on haiku").as_str())
                );
                bench.live.take(&format!("start {M1}"));
                bench.live.take("end");
                let events = bench.events();
                assert_eq!(closing(&events).1["state"], "idle");
            } else {
                assert_eq!(state["state"], "idle");
            }
        }
    }

    #[test]
    fn a_message_given_up_on_before_the_agent_gives_it_back_is_not_sent() {
        let bench = two_held();
        control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        assert!(bench.next().is_some());
        assert!(bench.next().is_some());
        // M2's handover deadline passes before the stopped turn ends.
        bench.live.overdue(M2);
        bench.live.take(&format!("took {M3}"));
        bench.live.take(&format!("yield {M2}"));
        bench.live.take("end");
        assert_eq!(bench.next(), None);
        let events = bench.events();
        assert_eq!(last_state(&events, M2).as_deref(), Some("dropped"));
        assert_eq!(last_state(&events, M3).as_deref(), Some("taken"));
    }

    #[test]
    fn a_message_the_agent_would_not_steer_in_waits_for_the_turn_again() {
        let bench = two_held();
        control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        assert!(bench.next().is_some());
        assert!(bench.next().is_some());
        bench.live.take(&format!("took {M2}"));
        bench.live.take(&format!("unsteer {M3}"));
        let events = bench.events();
        // Said to wait again, after it was first said to wait.
        let queued = events
            .iter()
            .filter(|e| e["type"] == "message" && e["message"] == M3 && e["state"] == "queued")
            .count();
        assert_eq!(queued, 2, "{events:?}");
        assert!(events.iter().any(|e| e["type"] == "notice"
            && e["message"]
                .as_str()
                .unwrap()
                .contains("the turn is ending")));
        // It goes once the turn ends, as any held message does.
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M3} three on haiku").as_str())
        );
    }

    #[test]
    fn sending_now_says_why_when_it_cannot() {
        let bench = Bench::new(fake());
        let refused =
            |bench: &Bench| control(&bench.sessions, "int-bench", &Control::SendNow).unwrap_err();
        assert_eq!(refused(&bench), "no message waits");
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        // Handed over, with no turn of its own yet.
        bench.send(M2, "two");
        assert_eq!(
            refused(&bench),
            "no turn runs, and the agent takes the message next"
        );
        bench.live.take(&format!("start {M1}"));
        bench.live.take("question q1");
        assert_eq!(refused(&bench), "the agent waits for an answer first");
        assert_eq!(bench.next(), None, "nothing steered");
    }

    #[test]
    fn a_held_message_taken_back_is_withdrawn_and_never_goes() {
        let bench = two_held();
        control(&bench.sessions, "int-bench", &Control::Withdraw(M2.into())).unwrap();
        let events = bench.events();
        assert_eq!(last_state(&events, M2).as_deref(), Some("withdrawn"));
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M3} three on haiku").as_str())
        );
        bench.live.take(&format!("start {M3}"));
        // Taken by now, so not to be taken back.
        let error =
            control(&bench.sessions, "int-bench", &Control::Withdraw(M3.into())).unwrap_err();
        assert_eq!(error, "the agent has taken the message already");
        assert!(snapshot(&bench.sessions, "int-bench")
            .unwrap()
            .messages
            .is_empty());
    }

    #[test]
    fn a_held_message_taken_back_by_a_client_names_it() {
        let bench = two_held();
        let laptop = crate::caller::By {
            client: "client-laptop".into(),
            label: "laptop".into(),
        };
        crate::caller::acting(Some(laptop.clone()), || {
            control(&bench.sessions, "int-bench", &Control::Withdraw(M2.into())).unwrap()
        });
        let events = bench.events();
        let withdrawn = events
            .iter()
            .find(|e| e["message"] == M2 && e["state"] == "withdrawn")
            .unwrap();
        assert_eq!(withdrawn["by"], serde_json::to_value(&laptop).unwrap());
    }

    #[test]
    fn a_message_the_agent_never_names_is_dropped_and_the_next_goes() {
        let handover = Duration::from_secs(1);
        let bench = Bench::keeping(
            fake(),
            Deadlines {
                handover,
                ..Deadlines::default()
            },
        );
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        // The agent never answers the line that hands M1 over.
        bench.send(M2, "two");
        assert_eq!(bench.next(), None, "held behind the first");
        let deadline = Instant::now() + handover + Duration::from_secs(30);
        let dropped = loop {
            let events = bench.events();
            if let Some(dropped) = events
                .iter()
                .find(|e| e["type"] == "message" && e["message"] == M1 && e["state"] == "dropped")
            {
                break dropped.clone();
            }
            assert!(Instant::now() < deadline, "{events:?}");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(
            dropped["error"],
            "Not confirmed by the agent. It may still arrive."
        );
        let next = bench
            .written
            .recv_timeout(Duration::from_secs(5))
            .expect("the next one goes");
        assert_eq!(next, format!("send {M2} two on haiku"));
    }

    #[test]
    fn a_message_named_in_time_is_not_given_up_on() {
        let bench = Bench::new(fake());
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.send(M2, "two");
        // What the watch would do once M1's time is up, and an M2 handed
        // over meanwhile: neither is dropped, and nothing more goes.
        bench.live.overdue(M1);
        bench.live.take("end");
        assert!(bench.next().is_some(), "M2 goes once the turn ends");
        bench.live.overdue(M1);
        assert_eq!(bench.next(), None);
        let events = bench.events();
        assert!(
            !events.iter().any(|e| e["state"] == "dropped"),
            "{events:?}"
        );
        assert_eq!(
            bench.live.machine.lock().unwrap().handed.as_deref(),
            Some(M2)
        );
    }

    #[test]
    fn an_agent_that_takes_no_message_mid_turn_gets_one_at_a_time() {
        let bench = Bench::new(fake());
        bench.send(M1, "one");
        assert_eq!(
            bench.next().as_deref(),
            Some(&*format!("send {M1} one on haiku"))
        );
        // The agent's answer to the request that started the turn, before
        // the turn itself: the next message waits for the turn to be named.
        bench.live.take("ack");
        bench.send(M2, "two");
        assert_eq!(bench.next(), None, "held until the first is named");
        bench.live.take(&format!("start {M1}"));
        bench.send(M3, "three");
        assert_eq!(bench.next(), None, "held while the turn runs");
        // A setting settled without the agent reaches the held message.
        let reply = control(
            &bench.sessions,
            "int-bench",
            &Control::SetModel("sonnet".into()),
        );
        assert_eq!(reply.unwrap()["model"], "sonnet");
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(&*format!("send {M2} two on sonnet")),
            "built when it is handed over"
        );
        bench.live.take("ack");
        assert_eq!(bench.next(), None, "one at a time");
        bench.live.take(&format!("start {M2}"));
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(&*format!("send {M3} three on sonnet"))
        );
        bench.live.take(&format!("start {M3}"));
        bench.live.take("end");
        assert_eq!(bench.next(), None);

        let events = bench.events();
        assert!(
            events
                .iter()
                .any(|event| event["type"] == "configured" && event["model"] == "sonnet"),
            "a setting settled without the agent is told"
        );
        assert_eq!(
            bench
                .live
                .machine
                .lock()
                .unwrap()
                .tracker
                .settings
                .model
                .as_deref(),
            Some("sonnet")
        );
        let states: Vec<Value> = events
            .into_iter()
            .filter(|event| event["type"] == "message")
            .map(|event| serde_json::json!([event["message"], event["state"]]))
            .collect();
        assert_eq!(
            states,
            [
                serde_json::json!([M1, "sent"]),
                serde_json::json!([M2, "queued"]),
                serde_json::json!([M3, "queued"]),
            ]
        );
        assert_eq!(
            bench.live.machine.lock().unwrap().tracker.state(),
            SessionState::Idle
        );
    }

    #[test]
    fn an_agent_that_takes_no_message_mid_turn_gets_none_before_it_is_ready() {
        let bench = Bench::starting(fake());
        bench.send(M1, "one");
        bench.send(M2, "two");
        assert_eq!(bench.next(), None, "held until the agent is ready");
        bench.live.take("ready");
        assert_eq!(
            bench.next().as_deref(),
            Some(&*format!("send {M1} one on haiku"))
        );
        assert_eq!(bench.next(), None, "one at a time");
        bench.live.take(&format!("start {M1}"));
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(&*format!("send {M2} two on haiku"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_member_of_a_teams_run_is_named_by_each_conversation_it_goes_on_as() {
        const JOINED: &str = "57b488af-0000-4000-8000-000000000001";
        const FRESH: &str = "9e990c1d-0000-4000-8000-000000000002";
        let (home, folder) = crate::run::tests::started("int-went-on", crate::team::QUICK_FIX, &[]);
        crate::run::join(
            &home,
            "lead",
            "rev",
            "Reviewer",
            &folder,
            Some(JOINED),
            true,
            "brief",
        )
        .unwrap();
        let vars = HashMap::new();
        let sessions = Arc::new(Sessions::default());
        let started = start(
            Arc::new(crate::events::testing::Recorder::default()),
            Arc::clone(&sessions),
            &Minting,
            &Launch {
                policy: None,
                registry: crate::adapter::test_registry(),
                token: Some("rev"),
                home: Some(&home),
                ..bare(&vars)
            },
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        sessions
            .get(&started.id)
            .unwrap()
            .take(&format!("ready {FRESH}"));
        stop(&sessions, &started.id).unwrap();
        let member = crate::run::member_by_session(&home, "lead", FRESH)
            .unwrap()
            .unwrap();
        assert_eq!(member.token, "rev");
        assert_eq!(member.session.as_deref(), Some(FRESH));
        for named in [FRESH, JOINED, &FRESH[..8], &JOINED[..8]] {
            assert!(
                crate::run::test_leads_member(&home, "lead", named),
                "{named}"
            );
        }
        assert!(!crate::run::test_leads_member(
            &home,
            "lead",
            "0badc0de-0000-4000-8000-000000000003"
        ));
    }

    #[test]
    fn a_change_of_settings_answers_in_time_however_many_requests_it_takes() {
        let Bench {
            sessions,
            live,
            written,
            ..
        } = Bench::keeping(
            fake(),
            Deadlines {
                configure: Duration::from_secs(2),
                ..Deadlines::default()
            },
        );
        // The agent answers the first request and never the second. Each
        // request is allowed far longer than the change is, so the change
        // gives up on the time it has in all, not on the request's.
        std::thread::spawn(move || {
            let mut answered = false;
            for line in written {
                if let Some(key) = line.strip_prefix("ask ") {
                    if !answered {
                        answered = true;
                        live.take(&format!("answer {key}"));
                    }
                }
            }
        });
        let started = std::time::Instant::now();
        let changed = configure(
            &sessions,
            "int-bench",
            None,
            Some("plan"),
            Some("high"),
            None,
            &Default::default(),
        );
        assert!(changed.is_err(), "{changed:?}");
        let took = started.elapsed();
        assert!(took < Deadlines::default().control / 2, "{took:?}");
    }

    #[test]
    fn a_snapshot_holds_what_no_transcript_does_and_follows_what_went_out() {
        let bench = Bench::new(fake());
        let empty = snapshot(&bench.sessions, "int-bench").unwrap();
        assert!(empty.ready.is_none(), "nothing before the agent is ready");
        bench.live.take("ready");
        bench.send(M1, "one");
        bench.live.take(&format!("start {M1}"));
        bench.send(M2, "two");
        bench.live.take("question q1");

        let taken = snapshot(&bench.sessions, "int-bench").unwrap();
        let seen: Vec<Value> = bench
            .recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .map(|(_, payload)| payload.clone())
            .collect();
        assert!(
            seen.iter().any(|event| event["type"] == "questionAsked"),
            "what went out before it has reached the sink: {seen:?}"
        );
        let json = serde_json::to_value(&taken).unwrap();
        assert_eq!(json["state"], "asking");
        assert_eq!(json["turn"], true);
        assert_eq!(json["settings"]["model"], "haiku");
        assert_eq!(json["ready"]["type"], "ready");
        assert_eq!(json["ready"]["sessionId"], "minted");
        assert_eq!(json["requests"].as_array().unwrap().len(), 1);
        assert_eq!(json["requests"][0]["type"], "questionAsked");
        assert_eq!(json["requests"][0]["request"], "q1");
        assert_eq!(json["requests"][0]["questions"][0]["secret"], true);
        assert_eq!(
            json["messages"],
            serde_json::json!([{
                "type": "message", "message": M2, "state": "queued",
                "error": null, "text": "two", "images": [], "sender": null, "author": "user",
            }]),
            "only what no turn has taken yet"
        );

        reply(
            &bench.sessions,
            "int-bench",
            "q1",
            Some(&[vec!["x".into()], vec!["yes".into()]]),
        )
        .unwrap();
        bench.live.take("end");
        bench.live.take(&format!("start {M2}"));
        let later = snapshot(&bench.sessions, "int-bench").unwrap();
        assert!(later.requests.is_empty() && later.messages.is_empty());
        assert_eq!(later.state, SessionState::Working);
    }

    #[test]
    fn the_snapshot_s_ready_event_holds_the_commands_as_they_now_are() {
        let bench = Bench::new(fake());
        bench.live.take("ready");
        bench.live.take("commands review");
        let json = serde_json::to_value(snapshot(&bench.sessions, "int-bench").unwrap()).unwrap();
        assert_eq!(json["ready"]["type"], "ready");
        assert_eq!(
            json["ready"]["commands"],
            serde_json::json!([{
                "name": "review", "description": null, "hint": null,
                "skill": true, "builtin": false, "source": null,
            }])
        );
    }

    /// The snapshot of a session sent `messages`, after what its driver said.
    pub(crate) fn snapshot_after(messages: &[&str], events: Vec<Event>) -> Snapshot {
        let mut tracker = Tracker {
            pending: messages.iter().map(|id| id.to_string()).collect(),
            ..Tracker::default()
        };
        for event in events {
            tracker.observe(event, &mut Vec::new());
        }
        tracker.snapshot()
    }

    /// A list of `n` steps with `done` of them done.
    pub(crate) fn listed(done: usize, n: usize, parent: Option<&str>) -> Event {
        Event::Plan {
            call: None,
            parent: parent.map(str::to_string),
            text: None,
            steps: (0..n)
                .map(|at| PlanStep {
                    text: format!("Step {}", at + 1),
                    status: match at.cmp(&done) {
                        std::cmp::Ordering::Less => StepStatus::Done,
                        std::cmp::Ordering::Equal => StepStatus::Active,
                        std::cmp::Ordering::Greater => StepStatus::Pending,
                    },
                })
                .collect(),
        }
    }

    #[test]
    fn the_snapshot_dates_its_boundary_on_the_host() {
        let start = now_millis();
        let snapshot = snapshot_after(&[M1], vec![turn(&[M1])]);
        let end = now_millis();
        let json = serde_json::to_value(snapshot).unwrap();
        assert!((start..=end).contains(&json["capturedAt"].as_u64().unwrap()));
    }

    #[test]
    fn the_snapshot_holds_the_main_list_until_the_user_s_next_message() {
        let done = |plan: &CurrentPlan| {
            plan.steps
                .iter()
                .filter(|step| step.status == StepStatus::Done)
                .count()
        };
        assert!(snapshot_after(&[M1], vec![turn(&[M1])]).plan.is_none());
        let json = serde_json::to_value(snapshot_after(&[M1], vec![turn(&[M1])])).unwrap();
        assert!(json.get("plan").is_none(), "nothing where there is none");

        let work = || vec![turn(&[M1]), listed(1, 4, None), listed(2, 4, None)];
        let plan = snapshot_after(&[M1], work()).plan.unwrap();
        assert_eq!((done(&plan), plan.steps.len()), (2, 4), "the latest");
        assert_eq!(plan.messages, [M1]);
        assert!(plan.at > 0);

        let mut events = work();
        events.push(listed(3, 9, Some("sub")));
        events.push(Event::message(M2, MessageState::Taken, None));
        events.push(ended());
        events.push(turn(&[]));
        let plan = snapshot_after(&[M1, M2], events).plan.unwrap();
        assert_eq!(plan.steps.len(), 4, "never a subagent's");
        assert_eq!(plan.messages, [M1, M2], "with what the turn took since");

        let mut events = work();
        events.extend([ended(), turn(&[M2])]);
        assert!(snapshot_after(&[M1, M2], events).plan.is_none());
    }

    #[test]
    fn going_back_leaves_no_list_in_the_snapshot_and_no_message_it_answers() {
        let back = |conversation: bool| {
            let rewound = Event::Rewound {
                briefing_returned: None,
                message: M1.into(),
                conversation,
                files: vec![],
                by: None,
            };
            vec![turn(&[M1]), listed(1, 4, None), ended(), rewound]
        };
        let kept = snapshot_after(&[M1], back(false)).plan.unwrap();
        assert_eq!(kept.messages, [M1], "where only files went back");
        assert!(snapshot_after(&[M1], back(true)).plan.is_none());

        let mut events = back(true);
        events.extend([turn(&[]), listed(1, 2, None)]);
        let plan = snapshot_after(&[M1], events).plan.unwrap();
        assert!(plan.messages.is_empty(), "a turn of the agent's own");
    }

    #[test]
    fn a_list_told_apart_is_bounded() {
        let step = |words: usize| PlanStep {
            text: "å".repeat(words),
            status: StepStatus::Pending,
        };
        let messages: Vec<String> = (0..99).map(|id| format!("m{id}")).collect();
        let few = CurrentPlan::told(&messages, 1, &vec![step(9_000); 3]).unwrap();
        assert!(few
            .steps
            .iter()
            .all(|step| step.text.len() == CurrentPlan::STEP_KEEP));
        assert_eq!(few.messages.len(), CurrentPlan::MESSAGES_KEEP);
        assert_eq!(few.messages.last().unwrap(), "m98");
        let many = CurrentPlan::told(&[], 1, &vec![step(9_000); CurrentPlan::STEPS_KEEP]).unwrap();
        let words: usize = many.steps.iter().map(|step| step.text.len()).sum();
        assert!(words <= CurrentPlan::WORDS_KEEP);
        assert!(
            CurrentPlan::told(&[], 1, &vec![step(1); CurrentPlan::STEPS_KEEP + 1]).is_none(),
            "a part of a list would count wrong"
        );
        assert!(CurrentPlan::told(&[], 1, &[]).is_none());
    }

    #[test]
    fn the_snapshot_holds_the_tasks_still_running_as_they_started() {
        let start = |task: &str, kind, ambient| Event::TaskStarted {
            task: task.into(),
            call: Some(format!("call-{task}")),
            kind,
            description: Some(format!("look at {task}")),
            prompt: None,
            background: true,
            ambient,
            role: None,
            nickname: None,
            thread: None,
        };
        let finish = |task: &str| Event::TaskFinished {
            task: task.into(),
            call: Some(format!("call-{task}")),
            status: TaskStatus::Completed,
            summary: None,
            reports: true,
        };
        let (tracker, _) = tracked(vec![
            turn(&[]),
            start("one", TaskKind::Agent, false),
            start("shell", TaskKind::Shell, false),
            start("chores", TaskKind::Agent, true),
            start("two", TaskKind::Agent, false),
            ended(),
            start("three", TaskKind::Agent, false),
            finish("one"),
        ]);
        assert_eq!(
            tracker.snapshot().tasks,
            [
                start("shell", TaskKind::Shell, false),
                start("chores", TaskKind::Agent, true),
                start("two", TaskKind::Agent, false),
                start("three", TaskKind::Agent, false)
            ],
            "every task still running, in the order they started, and none that finished"
        );
        assert_eq!(
            serde_json::to_value(tracker.snapshot()).unwrap()["tasks"][0]["type"],
            "taskStarted"
        );

        let (mut tracker, _) = tracked(vec![turn(&[]), start("one", TaskKind::Agent, false)]);
        tracker.end(&mut Vec::new());
        assert!(
            tracker.snapshot().tasks.is_empty(),
            "none once the session ends"
        );
    }

    #[test]
    fn the_snapshot_holds_the_limits_last_told() {
        let limits = |percent: f64| Event::Limits {
            agent: "claude-code".into(),
            plan: Some("max".into()),
            windows: vec![
                LimitWindow {
                    kind: LimitKind::Session,
                    model: None,
                    percent,
                    resets_at: Some(1_900_000_000),
                    severity: Some(LimitSeverity::Normal),
                },
                LimitWindow {
                    kind: LimitKind::WeeklyScoped,
                    model: Some("Fable".into()),
                    percent: 100.0,
                    resets_at: None,
                    severity: Some(LimitSeverity::Reached),
                },
            ],
            read_at: Some(1_899_990_000),
            taken_at: 1_899_990_600,
        };
        let (tracker, _) = tracked(vec![turn(&[])]);
        assert!(tracker.snapshot().limits.is_none(), "none before any");
        let (tracker, out) = tracked(vec![limits(10.0), limits(20.0)]);
        let told: Vec<&Event> = out
            .iter()
            .filter(|event| matches!(event, Event::Limits { .. }))
            .collect();
        assert_eq!(told, [&limits(10.0), &limits(20.0)], "each goes out");
        assert_eq!(tracker.snapshot().limits, Some(limits(20.0)));
        assert_eq!(tracker.state(), SessionState::Idle, "and changes no state");
        assert_eq!(
            serde_json::to_value(tracker.snapshot()).unwrap()["limits"],
            serde_json::json!({
                "type": "limits", "agent": "claude-code", "plan": "max",
                "readAt": 1_899_990_000, "takenAt": 1_899_990_600,
                "windows": [
                    {"kind": "session", "model": null, "percent": 20.0,
                     "resetsAt": 1_900_000_000, "severity": "normal"},
                    {"kind": "weeklyScoped", "model": "Fable", "percent": 100.0,
                     "resetsAt": null, "severity": "reached"}
                ]
            })
        );
    }

    #[test]
    fn a_setting_settled_without_the_agent_answers_after_its_events() {
        let gate = Arc::new(Gate::default());
        let bench = Bench::into(fake(), gate.clone());
        let (answered, answer) = mpsc::channel();
        std::thread::spawn({
            let sessions = Arc::clone(&bench.sessions);
            move || {
                let reply = control(&sessions, "int-bench", &Control::SetModel("sonnet".into()));
                let _ = answered.send(reply);
            }
        });
        assert!(
            answer.recv_timeout(Duration::from_millis(300)).is_err(),
            "no answer while its event waits for the window"
        );
        *gate.open.lock().unwrap() = true;
        gate.opened.notify_all();
        let reply = answer.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(reply.unwrap()["model"], "sonnet");
        let taken = gate.taken.events.lock().unwrap();
        assert!(
            taken
                .iter()
                .any(|(_, event)| event["type"] == "configured" && event["model"] == "sonnet"),
            "{taken:?}"
        );
    }

    #[test]
    fn a_request_past_its_deadline_is_not_sent() {
        let bench = Bench::new(fake());
        let late = request(
            &bench.sessions,
            "int-bench",
            &Control::SetMode("plan".into()),
            std::time::Instant::now(),
        );
        assert!(late.is_err(), "{late:?}");
        assert_eq!(bench.next(), None, "nothing goes to the agent");
    }

    #[test]
    fn a_request_the_agent_answers_with_events_alone_is_done_once_written() {
        let bench = Bench::new(fake());
        let done = control(
            &bench.sessions,
            "int-bench",
            &Control::Compact { instructions: None },
        )
        .unwrap();
        assert_eq!(done, Value::Null);
        assert_eq!(bench.next().as_deref(), Some("compact"));
    }

    #[test]
    fn a_held_message_the_agent_cannot_take_is_dropped_and_the_next_goes() {
        let bench = Bench::new(fake());
        bench.send(M1, "one");
        bench.next();
        bench.send(M2, "bad");
        bench.send(M3, "three");
        // The agent turned the first down rather than take it.
        bench.live.take(&format!("drop {M1}"));
        assert_eq!(
            bench.next().as_deref(),
            Some(&*format!("send {M3} three on haiku"))
        );
        let dropped: Vec<Value> = bench
            .events()
            .into_iter()
            .filter(|event| event["type"] == "message" && event["state"] == "dropped")
            .map(|event| event["message"].clone())
            .collect();
        assert_eq!(dropped, [M1, M2]);
        // A message the agent refused on sending is not sent at all, and
        // its id is free again.
        assert!(send(&bench.sessions, "int-bench", M1, "again", &[]).is_err());
        assert!(send(&bench.sessions, "int-bench", "not-a-uuid", "x", &[]).is_err());
    }

    #[test]
    fn a_secret_answer_is_told_to_no_window_and_options_alone_take_no_own_words() {
        let bench = Bench::new(fake());
        bench.live.take("question q1");
        let own = reply(
            &bench.sessions,
            "int-bench",
            "q1",
            Some(&[vec!["hunter2".into()], vec!["maybe".into()]]),
        );
        assert!(own.unwrap_err().contains("not one of the options"));
        assert_eq!(bench.next(), None, "nothing goes to the agent");
        reply(
            &bench.sessions,
            "int-bench",
            "q1",
            Some(&[vec!["hunter2".into()], vec!["yes".into()]]),
        )
        .unwrap();
        assert_eq!(bench.next().as_deref(), Some("reply q1"));
        let events = bench.events();
        let asked = events
            .iter()
            .find(|event| event["type"] == "questionAsked")
            .unwrap();
        assert_eq!(asked["questions"][0]["secret"], true);
        assert_eq!(asked["questions"][1]["other"], false);
        let answered = events
            .iter()
            .find(|event| event["type"] == "answered")
            .unwrap();
        assert_eq!(answered["answers"], serde_json::json!([null, ["yes"]]));
        assert!(
            !serde_json::to_string(&events).unwrap().contains("hunter2"),
            "the secret is in no event"
        );
    }

    #[test]
    fn a_message_to_an_agent_that_takes_none_in_place_of_an_answer_leaves_the_question_open() {
        let bench = Bench::new(fake());
        bench.live.take("question q1");
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M1,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M1} use the default on haiku").as_str())
        );
        assert_eq!(bench.next(), None, "nothing settles the question");
        assert!(bench
            .events()
            .iter()
            .all(|event| event["type"] != "answered"));
        reply(&bench.sessions, "int-bench", "q1", None).unwrap();
        assert_eq!(bench.next().as_deref(), Some("reply q1"));
    }

    #[test]
    fn moving_now_interrupts_the_parent_and_keeps_its_queue_while_a_child_runs() {
        let bench = Bench::new(fake());
        bench.live.take("start");
        let mut resting = fake();
        resting.rests = true;
        bench.live.machine.lock().unwrap().driver = resting;
        let poll = |now| {
            moving::freeze(&bench.sessions, "int-bench", "claim", now, true, |_, _| {
                panic!("child still running")
            })
            .unwrap()
        };
        assert!(!poll(false));
        bench.send(M1, "next");
        assert!(!poll(true));
        let machine = bench.live.machine.lock().unwrap();
        assert!(!machine.tracker.turn);
        assert!(machine.holds_message());
        drop(machine);
        moving::disarm(&bench.sessions, "int-bench", "claim");
        assert_eq!(
            bench.written.recv_timeout(Duration::from_secs(30)).unwrap(),
            format!("send {M1} next on haiku")
        );
    }

    #[test]
    fn moving_replays_a_message_without_dismissing_a_restored_permission() {
        let bench = Bench::new(fake());
        bench.live.take("permission build");
        {
            let mut machine = bench.live.machine.lock().unwrap();
            let Event::PermissionAsked { before_restart, .. } = &mut machine.tracker.asking[0]
            else {
                panic!("permission")
            };
            *before_restart = true;
        }
        moving::replay(
            &bench.sessions,
            "int-bench",
            M1,
            "next",
            &[],
            None,
            None,
            None,
        )
        .unwrap();
        let machine = bench.live.machine.lock().unwrap();
        assert!(machine.tracker.restored("p-build").is_some());
    }

    #[test]
    fn moving_freezes_the_queue_and_stops_without_answering_a_waiting_permission() {
        let bench = Bench::new(fake());
        let sessions = &bench.sessions;
        bench.send(M1, "start");
        bench.live.take(&format!("start {M1}"));
        assert!(
            !moving::freeze(sessions, "int-bench", "claim", false, false, |_, _| panic!(
                "turn runs"
            ))
            .unwrap()
        );
        bench.send(M2, "do this next");
        bench.live.take("permission build");
        let (marked, seen) = mpsc::channel();
        std::thread::scope(|scope| {
            let stopped = scope.spawn(|| {
                moving::freeze(sessions, "int-bench", "claim", true, false, |queue, requests| {
                    assert_eq!(queue.len(), 1);
                    assert_eq!(queue[0]["text"], "do this next");
                    assert!(matches!(requests, [Event::PermissionAsked {request, ..}] if request == "p-build"));
                    marked.send(()).unwrap();
                    Ok(())
                })
            });
            seen.recv_timeout(Duration::from_secs(30)).unwrap();
            assert!(send(sessions, "int-bench", M3, "late", &[]).is_err());
            assert!(answer(sessions, "int-bench", "p-build", Choice::Deny, None).is_err());
            assert!(!sessions.running("int-bench"));
            *bench.live.over.lock().unwrap() = true;
            bench.live.gone.notify_all();
            assert!(stopped.join().unwrap().unwrap());
        });
        assert!(answered(&bench).is_empty());
    }

    #[test]
    fn a_queued_message_leaves_with_the_time_it_was_first_sent() {
        let before = now_millis();
        for first in [None, Some(5_000)] {
            let bench = Bench::new(fake());
            bench.send(M1, "start");
            bench.live.take(&format!("start {M1}"));
            match first {
                None => bench.send(M2, "next"),
                at => moving::replay(
                    &bench.sessions,
                    "int-bench",
                    M2,
                    "next",
                    &[],
                    None,
                    at,
                    None,
                )
                .unwrap(),
            }
            bench.live.take("permission build");
            let mut sent = None;
            let stopped = moving::freeze(
                &bench.sessions,
                "int-bench",
                "claim",
                false,
                false,
                |queue, _| {
                    sent = queue[0]["written"].as_u64();
                    Err("seen".into())
                },
            );
            assert_eq!(stopped.unwrap_err(), "seen");
            match first {
                None => assert!(sent.is_some_and(|at| (before..=now_millis()).contains(&at))),
                at => assert_eq!(sent, at),
            }
        }
    }

    #[test]
    fn a_message_the_agent_has_and_did_not_take_yet_keeps_the_session_from_moving() {
        let bench = Bench::new(fake());
        bench.send(M1, "next");
        assert!(bench.next().is_some(), "it went to the agent");
        assert!(!bench.live.machine.lock().unwrap().tracker.turn);
        let poll = || {
            moving::freeze(
                &bench.sessions,
                "int-bench",
                "claim",
                false,
                false,
                |_, _| panic!("the message would go to both"),
            )
            .unwrap()
        };
        assert!(!poll());
        // Nor does a request put back after a restart let a turn be cut.
        bench.live.take("permission build");
        {
            let mut machine = bench.live.machine.lock().unwrap();
            let Event::PermissionAsked { before_restart, .. } = &mut machine.tracker.asking[0]
            else {
                panic!("permission")
            };
            *before_restart = true;
        }
        assert!(!poll());
        bench.live.take(&format!("start {M1}"));
        assert!(!poll());
    }

    #[test]
    fn a_message_given_up_on_as_late_does_not_go_along_with_a_move() {
        let bench = Bench::new(fake());
        bench.live.take("permission build");
        {
            let mut machine = bench.live.machine.lock().unwrap();
            let late = Event::message(M1, MessageState::Dropped, None);
            machine.tracker.late_messages.insert(M1.into(), late);
        }
        let stopped = moving::freeze(
            &bench.sessions,
            "int-bench",
            "claim",
            false,
            false,
            |queue, _| {
                assert!(queue.is_empty(), "{queue:?}");
                Err("seen".into())
            },
        );
        assert_eq!(stopped.unwrap_err(), "seen");
    }

    #[test]
    fn a_message_held_behind_a_running_turn_leaves_the_question_open() {
        let mut driver = fake();
        driver.chats = true;
        let bench = Bench::new(driver);
        bench.send(M1, "ask me");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.live.take("question q1");
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(bench.next(), None, "held while the turn runs");
        assert!(bench
            .events()
            .iter()
            .all(|event| event["type"] != "answered"));
        reply(&bench.sessions, "int-bench", "q1", None).unwrap();
        assert_eq!(bench.next().as_deref(), Some("reply q1"));
    }

    /// A bench whose agent steers a reply into its turn, with a turn
    /// running for M1 that waits on the questions `asked`.
    fn steering(asked: &[&str]) -> Bench {
        steering_with(asked, fake())
    }

    fn steering_with(asked: &[&str], mut driver: Box<Fake>) -> Bench {
        driver.chats = true;
        driver.steers = true;
        let bench = Bench::new(driver);
        bench.send(M1, "ask me");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        for request in asked {
            bench.live.take(&format!("question {request}"));
        }
        bench
    }

    fn answered(bench: &Bench) -> Vec<Value> {
        bench
            .events()
            .into_iter()
            .filter(|event| event["type"] == "answered")
            .collect()
    }

    #[test]
    fn a_message_steered_into_a_turn_waiting_on_a_question_settles_it_once_taken() {
        let bench = steering(&["q1"]);
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("steer {M2} use the default").as_str())
        );
        assert_eq!(bench.next(), None, "settled only once the agent takes it");
        assert!(answered(&bench).is_empty());
        bench.live.take(&format!("took {M2}"));
        assert_eq!(bench.next().as_deref(), Some("chat q1"));
        let answered = answered(&bench);
        assert_eq!(answered.len(), 1);
        assert_eq!(answered[0]["inChat"], M2);
    }

    #[test]
    fn a_reply_behind_a_message_whose_phone_is_asked_about_still_settles_its_question() {
        let bench = steering(&["q1"]);
        bench.live.machine.lock().unwrap().checking = Some(Checking {
            steers: false,
            command: None,
        });
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(bench.next(), None, "nothing goes before the answer");
        bench.live.take("question q2");
        let taken = Taken::new(None);
        let asks = Asks {
            phone: "phone".into(),
            along: false,
        };
        bench.live.checked(&taken, &asks, Vouched::Yes);
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("steer {M2} use the default").as_str())
        );
        bench.live.take(&format!("took {M2}"));
        assert_eq!(bench.next().as_deref(), Some("chat q1"));
    }

    #[test]
    fn a_reply_the_agent_takes_later_names_the_client_that_sent_it() {
        let bench = steering(&["q1"]);
        let studio = crate::caller::By {
            client: "client-studio".into(),
            label: "studio".into(),
        };
        crate::caller::acting(Some(studio.clone()), || {
            reply_in_chat(
                &bench.sessions,
                "int-bench",
                &["q1".to_string()],
                M2,
                "use the default",
                &[],
            )
        })
        .unwrap();
        assert!(bench.next().is_some());
        bench.live.take(&format!("took {M2}"));
        assert_eq!(bench.next().as_deref(), Some("chat q1"));
        let answered = answered(&bench);
        assert_eq!(answered.len(), 1);
        assert_eq!(answered[0]["by"], serde_json::to_value(&studio).unwrap());
    }

    #[test]
    fn a_message_steered_in_settles_both_of_two_questions_it_names() {
        let bench = steering(&["q1", "q2"]);
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string(), "q2".to_string()],
            M2,
            "red, and small",
            &[],
        )
        .unwrap();
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("steer {M2} red, and small").as_str())
        );
        bench.live.take(&format!("took {M2}"));
        assert_eq!(bench.next().as_deref(), Some("chat q1"));
        assert_eq!(bench.next().as_deref(), Some("chat q2"));
        let answered = answered(&bench);
        assert_eq!(
            answered
                .iter()
                .map(|e| (
                    e["request"].as_str().unwrap(),
                    e["inChat"].as_str().unwrap()
                ))
                .collect::<Vec<_>>(),
            vec![("q1", M2), ("q2", M2)]
        );
    }

    #[test]
    fn a_steered_message_back_in_the_queue_releases_the_briefing() {
        let bench = steering(&["q1"]);
        bench.live.machine.lock().unwrap().briefing = Some(
            serde_json::from_value(serde_json::json!({"from":"previous", "briefing":"Notes"}))
                .unwrap(),
        );
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "reply",
            &[],
        )
        .unwrap();
        assert!(bench.next().unwrap().contains("Notes\n\nreply"));
        bench.live.take(&format!("unsteer {M2}"));
        let machine = bench.live.machine.lock().unwrap();
        assert!(machine.tracker.briefing_claim.is_none());
        assert_eq!(machine.held.front().unwrap().text, "reply");
    }

    #[test]
    fn a_steered_reply_the_agent_will_not_take_leaves_the_question_open() {
        let bench = steering(&["q1"]);
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert!(bench.next().is_some());
        bench.live.take(&format!("unsteer {M2}"));
        assert_eq!(bench.next(), None, "nothing settles the question");
        assert!(answered(&bench).is_empty());
        assert!(bench
            .events()
            .iter()
            .any(|event| event["message"] == M2 && event["state"] == "queued"));
        reply(&bench.sessions, "int-bench", "q1", None).unwrap();
        assert_eq!(bench.next().as_deref(), Some("reply q1"));
    }

    #[test]
    fn a_reply_that_cannot_be_steered_leaves_the_question_open_though_one_before_it_goes() {
        let bench = steering(&[]);
        bench.send(M2, "also add tests");
        bench.live.take("question q1");
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M3,
            "bad",
            &[],
        )
        .unwrap();
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("steer {M2} also add tests").as_str())
        );
        bench.live.take(&format!("took {M2}"));
        assert_eq!(bench.next(), None, "nothing settles the question");
        assert!(answered(&bench).is_empty());
    }

    #[test]
    fn a_reply_waits_behind_a_command_and_leaves_the_question_open() {
        let bench = steering_with(&["q1"], runner());
        run_command(&bench, C1, "sleep 9").unwrap();
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(bench.next(), None, "held behind the command");
        assert!(answered(&bench).is_empty());
    }

    #[test]
    fn a_message_steered_in_waits_while_the_turn_waits_on_more_than_it_answers() {
        let mut driver = fake();
        driver.chats = true;
        driver.steers = true;
        let bench = Bench::new(driver);
        bench.send(M1, "ask me");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.live.take("question q1");
        bench.live.take("question q2");
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(bench.next(), None, "held while q2 waits");
        assert!(bench
            .events()
            .iter()
            .all(|event| event["type"] != "answered"));
        reply(&bench.sessions, "int-bench", "q1", None).unwrap();
        assert_eq!(bench.next().as_deref(), Some("reply q1"));
    }

    #[test]
    fn a_message_an_agent_takes_mid_turn_settles_the_question_after_it() {
        let mut driver = fake();
        driver.chats = true;
        driver.busy = true;
        let bench = Bench::new(driver);
        bench.send(M1, "ask me");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        bench.live.take("question q1");
        reply_in_chat(
            &bench.sessions,
            "int-bench",
            &["q1".to_string()],
            M2,
            "use the default",
            &[],
        )
        .unwrap();
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M2} use the default on haiku").as_str())
        );
        assert_eq!(bench.next().as_deref(), Some("chat q1"));
        let answered: Vec<_> = bench
            .events()
            .into_iter()
            .filter(|event| event["type"] == "answered")
            .collect();
        assert_eq!(answered.len(), 1);
        assert_eq!(answered[0]["inChat"], M2);
    }

    /// An agent that makes its own conversation ids, run as `cat`.
    #[cfg(unix)]
    pub(crate) struct Minting;

    /// Has a session started on [`Minting`] say it is ready, on the
    /// conversation `session`.
    #[cfg(unix)]
    pub(crate) fn ready(sessions: &Sessions, id: &str, session: &str) {
        sessions.get(id).unwrap().take(&format!("ready {session}"));
    }

    #[cfg(unix)]
    pub(crate) fn offer(sessions: &Sessions, id: &str, text: &str) {
        reply_block(sessions, id, "b", text, true);
    }

    #[cfg(unix)]
    pub(crate) fn reply_block(
        sessions: &Sessions,
        id: &str,
        block: &str,
        text: &str,
        may_offer_command: bool,
    ) {
        tell(
            sessions,
            id,
            Event::Text {
                complete_reply: true,
                may_offer_command,
                block: block.into(),
                parent: None,
                text: text.into(),
                done: true,
            },
        );
        tell(sessions, id, ended());
    }

    /// Has a session started on [`Minting`] read `line` from its agent.
    #[cfg(unix)]
    pub(crate) fn says(sessions: &Sessions, id: &str, line: &str) {
        sessions.get(id).unwrap().take(line);
    }

    #[cfg(unix)]
    impl Protocol for Minting {
        fn name(&self) -> &'static str {
            "minting"
        }

        fn command(&self, _: &Launch) -> Result<Prepared, String> {
            Ok(Prepared {
                command: std::process::Command::new("cat"),
                files: vec![],
            })
        }

        fn driver(&self, _: &Launch) -> Box<dyn Driver> {
            fake()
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

    /// A launch in the root folder with nothing else set.
    #[cfg(unix)]
    pub(crate) fn bare(vars: &HashMap<String, String>) -> Launch<'_> {
        Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            project: Path::new("/"),
            env: vars,
            session: None,
            token: None,
            resume: false,
            model: None,
            mode: None,
            effort: None,
            config_dir: None,
            tool_server: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            resume_at: None,
            fork: None,
            reads_only: false,
            home: None,
            start: &crate::adapter::NO_START,
            agent: &crate::integrated::NO_AGENT_SETTINGS,
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_start_says_no_conversation_id_it_does_not_know() {
        let vars = HashMap::new();
        let launch = |session| Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            session,
            resume: session.is_some(),
            ..bare(&vars)
        };
        let sessions = Arc::new(Sessions::default());
        for (session, said) in [(None, None), (Some("resumed"), Some("resumed".to_string()))] {
            let started = start(
                Arc::new(crate::events::testing::Recorder::default()),
                Arc::clone(&sessions),
                &Minting,
                &launch(session),
                Box::new(|_| {}),
                Box::new(|_| {}),
            )
            .unwrap();
            assert_eq!(started.session_id, said);
            let json = serde_json::to_value(&started).unwrap();
            assert_eq!(json["sessionId"], serde_json::json!(said));
            stop(&sessions, &started.id).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn takeover_waits_until_the_old_process_and_ending_callback_are_done() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let sessions = Arc::new(Sessions::default());
        let ended = Arc::new(AtomicBool::new(false));
        let mark = ended.clone();
        let vars = HashMap::new();
        let started = start(
            Arc::new(crate::events::testing::Recorder::default()),
            sessions.clone(),
            &Minting,
            &bare(&vars),
            Box::new(|_| {}),
            Box::new(move |_| {
                mark.store(true, Ordering::SeqCst);
            }),
        )
        .unwrap();
        stop_for_takeover(&sessions, &started.id).unwrap();
        assert!(ended.load(Ordering::SeqCst));
        assert!(!sessions.holds(&started.id));
    }

    /// A sink that takes nothing until it is opened.
    #[derive(Default)]
    struct Gate {
        open: Mutex<bool>,
        opened: Condvar,
        taken: crate::events::testing::Recorder,
    }

    impl Sink for Gate {
        fn emit(&self, event: &str, payload: Value) {
            let mut open = self.open.lock().unwrap();
            while !*open {
                open = self.opened.wait(open).unwrap();
            }
            drop(open);
            self.taken.emit(event, payload);
        }
    }

    fn piece_of(n: usize) -> Event {
        Event::Text {
            complete_reply: false,
            may_offer_command: false,
            block: "b".into(),
            parent: None,
            text: format!("{n} "),
            done: false,
        }
    }

    #[test]
    fn a_stalled_window_loses_streamed_pieces_but_never_a_whole_or_a_reply() {
        let gate = Arc::new(Gate::default());
        let outbox = Arc::new(Outbox::default());
        std::thread::spawn({
            let sink: Arc<dyn Sink> = gate.clone();
            let outbox = Arc::clone(&outbox);
            move || send_out("int-1", &sink, &outbox, None)
        });
        let started = std::time::Instant::now();
        for n in 0..OUTBOX_FULL * 2 {
            outbox.put(Out::Event(piece_of(n)));
        }
        outbox.put(Out::Event(Event::Text {
            complete_reply: false,
            may_offer_command: false,
            block: "b".into(),
            parent: None,
            text: "whole".into(),
            done: true,
        }));
        let (replied, reply) = mpsc::channel();
        outbox.put(Out::Reply(replied, Ok(Value::Null)));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "putting never waits on the window"
        );
        // The pieces up to the limit, the count of those left out before
        // the whole, the whole and the reply, and one taken out meanwhile.
        let waiting = outbox.queue.lock().unwrap().waiting.len();
        assert!(waiting <= OUTBOX_PIECES + 4, "{waiting} waiting");

        *gate.open.lock().unwrap() = true;
        gate.opened.notify_all();
        reply.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        let taken: Vec<Value> = gate
            .taken
            .events
            .lock()
            .unwrap()
            .iter()
            .map(|(_, payload)| payload.clone())
            .collect();
        let skipped: u64 = taken
            .iter()
            .filter(|event| event["type"] == "skipped")
            .map(|event| event["pieces"].as_u64().unwrap())
            .sum();
        assert!(skipped > 0, "the window is told");
        let pieces = taken
            .iter()
            .filter(|event| event["type"] == "text" && event["done"] == false)
            .count();
        assert_eq!(pieces as u64 + skipped, (OUTBOX_FULL * 2) as u64);
        assert_eq!(
            taken.last().unwrap()["text"],
            "whole",
            "the whole goes out last"
        );
    }

    #[test]
    fn a_full_outbox_holds_up_the_reader_until_there_is_room_or_the_end() {
        let gate = Arc::new(Gate::default());
        let outbox = Arc::new(Outbox::default());
        std::thread::spawn({
            let sink: Arc<dyn Sink> = gate.clone();
            let outbox = Arc::clone(&outbox);
            move || send_out("int-1", &sink, &outbox, None)
        });
        for _ in 0..=OUTBOX_FULL {
            outbox.put(Out::Event(Event::Compacting));
        }
        let (roomy, room) = mpsc::channel();
        std::thread::spawn({
            let outbox = Arc::clone(&outbox);
            move || {
                outbox.room();
                let _ = roomy.send(());
            }
        });
        assert!(
            room.recv_timeout(Duration::from_millis(200)).is_err(),
            "it waits"
        );
        *gate.open.lock().unwrap() = true;
        gate.opened.notify_all();
        room.recv_timeout(Duration::from_secs(5)).unwrap();

        // Once the session is over nothing waits, however full.
        let stalled = Outbox::default();
        for _ in 0..=OUTBOX_FULL {
            stalled.put(Out::Event(Event::Compacting));
        }
        stalled.close();
        stalled.room();
    }

    #[test]
    fn an_event_goes_out_with_its_session_and_its_kind() {
        let event = Event::TurnEnded {
            outcome: Outcome::Interrupted,
            error: None,
            total_cost_usd: Some(0.5),
            duration_ms: Some(10),
            usage: Some(Usage::default()),
            activity: None,
        };
        let value = serde_json::to_value(Payload {
            settles: None,
            needs_user: None,
            stopped: false,
            id: "int-1",
            seq: 3,
            event: &event,
        })
        .unwrap();
        assert_eq!(value["id"], "int-1");
        assert_eq!(value["seq"], 3);
        assert_eq!(value["type"], "turnEnded");
        assert_eq!(value["outcome"], "interrupted");
        assert_eq!(value["totalCostUsd"], 0.5);
        assert_eq!(value["usage"]["cachedTokens"], 0);
        assert_eq!(value["usage"]["reasoningTokens"], 0);
        let compacting = serde_json::to_value(Payload {
            settles: None,
            needs_user: None,
            stopped: false,
            id: "int-1",
            seq: 4,
            event: &Event::Compacting,
        })
        .unwrap();
        assert_eq!(
            compacting,
            serde_json::json!({"id": "int-1", "seq": 4, "type": "compacting"})
        );
        let change = serde_json::to_value(FileChange {
            path: "/a".into(),
            kind: ChangeKind::Move,
            to: Some("/b".into()),
            hunks: vec![],
            content: None,
            truncated: false,
        })
        .unwrap();
        assert_eq!(change["kind"], "move");
        assert_eq!(change["to"], "/b");
    }

    const C1: &str = "44444444-4444-4444-8444-444444444444";

    /// The states `command` went through, as the events said.
    fn command_states(events: &[Value], command: &str) -> Vec<String> {
        events
            .iter()
            .filter(|e| e["type"] == "command" && e["command"] == command)
            .map(|e| e["state"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    fn run_command(bench: &Bench, command: &str, text: &str) -> Result<(), String> {
        run(&bench.sessions, "int-bench", command, text, false)
    }

    /// Runs a command the agent offered the user to run.
    #[cfg(unix)]
    fn run_offered(bench: &Bench, command: &str, text: &str) -> Result<(), String> {
        run(&bench.sessions, "int-bench", command, text, true)
    }

    /// An agent that runs a command of the user's itself.
    fn runner() -> Box<Fake> {
        let mut driver = fake();
        driver.runs = true;
        driver
    }

    /// A session whose agent takes messages mid-turn and whose commands the
    /// core runs, with /bin/sh in the temporary folder.
    #[cfg(unix)]
    fn shell_bench(deadlines: Deadlines) -> Bench {
        let mut driver = fake();
        driver.busy = true;
        let bench = Bench::keeping(driver, deadlines);
        let folder = std::env::temp_dir();
        let mut agent = std::process::Command::new("true");
        agent
            .current_dir(&folder)
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        let vars = HashMap::from([("SHELL".to_string(), "/bin/sh".to_string())]);
        bench.live.machine.lock().unwrap().shell = Some(Shell::of(&agent, &folder, &vars));
        bench
    }

    /// The next line written, waiting as long as a command may take.
    #[cfg(unix)]
    fn recorded(bench: &Bench) -> String {
        bench
            .written
            .recv_timeout(Duration::from_secs(10))
            .expect("the command is recorded")
    }

    #[cfg(unix)]
    #[test]
    fn a_command_the_core_runs_streams_its_output_and_is_recorded_before_the_next_message() {
        let bench = shell_bench(Deadlines::default());
        run_command(&bench, C1, "echo out; echo err >&2; exit 3").unwrap();
        bench.send(M1, "after");
        assert_eq!(
            recorded(&bench),
            format!("ran {C1} Some(3) \"out\\n\" \"err\\n\"")
        );
        assert_eq!(bench.next(), None, "the message waits for the record");
        bench.live.take("recorded");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M1} after on haiku").as_str())
        );
        let events = bench.events();
        assert_eq!(command_states(&events, C1), ["running", "done"]);
        let done = events.iter().rfind(|e| e["type"] == "command").unwrap();
        assert_eq!(done["exitCode"], 3);
        assert_eq!(done["text"], "echo out; echo err >&2; exit 3");
        let printed: String = events
            .iter()
            .filter(|e| e["type"] == "commandOutput")
            .map(|e| e["delta"].as_str().unwrap())
            .collect();
        assert!(
            printed.contains("out\n") && printed.contains("err\n"),
            "{printed:?}"
        );
        assert!(run_command(&bench, C1, "ls").is_err(), "an id is used once");
    }

    /// A turn of `M3` running, and the record of a command not yet taken.
    #[cfg(unix)]
    fn recording_in_a_turn() -> Bench {
        let bench = shell_bench(Deadlines::default());
        bench.send(M3, "zero");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M3}"));
        run_command(&bench, C1, "true").unwrap();
        recorded(&bench);
        bench
    }

    /// Sends now behind a record: `meanwhile` happens between the request
    /// to stop and the agent saying it stopped.
    #[cfg(unix)]
    fn stop_for_held(bench: &Bench, meanwhile: impl FnOnce()) {
        std::thread::scope(|scope| {
            let sessions = &bench.sessions;
            let sent = scope.spawn(move || control(sessions, "int-bench", &Control::SendNow));
            assert_eq!(bench.next().as_deref(), Some("stop to deliver"));
            meanwhile();
            bench.live.take("stopped");
            sent.join().unwrap().unwrap();
        });
    }

    #[cfg(unix)]
    #[test]
    fn sending_now_with_nothing_held_asks_for_the_agent_s_own_send_now() {
        let bench = shell_bench(Deadlines::default());
        bench.send(M3, "zero");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M3}"));
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        run_command(&bench, C1, "true").unwrap();
        recorded(&bench);
        control(&bench.sessions, "int-bench", &Control::SendNow).unwrap();
        assert_eq!(bench.next(), Some(format!("send now {M1}")));
    }

    #[cfg(unix)]
    #[test]
    fn sending_now_behind_a_record_says_why_the_turn_stopped_after_the_last_message() {
        let bench = recording_in_a_turn();
        bench.send(M1, "one");
        bench.send(M2, "two");
        stop_for_held(&bench, || {});
        assert_eq!(bench.next(), None, "the messages wait for the record");
        bench.live.take("recorded");
        for line in [
            format!("send {M1} one on haiku"),
            format!("send {M2} two on haiku"),
            "after delivery".to_string(),
        ] {
            assert_eq!(bench.next(), Some(line));
        }
        assert_eq!(bench.next(), None);
        // The messages show as the user wrote them.
        let events = bench.events();
        let shown: Vec<&Value> = events
            .iter()
            .filter(|e| e["type"] == "message" && !e["text"].is_null())
            .map(|e| &e["text"])
            .collect();
        assert!(
            shown
                .iter()
                .all(|text| ["zero", "one", "two"].iter().any(|said| *text == said)),
            "{events:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_send_now_whose_messages_are_all_taken_back_leaves_no_line() {
        let bench = recording_in_a_turn();
        bench.send(M1, "one");
        stop_for_held(&bench, || {
            control(&bench.sessions, "int-bench", &Control::Withdraw(M1.into())).unwrap();
        });
        bench.live.take("recorded");
        bench.send(M2, "two");
        assert_eq!(bench.next(), Some(format!("send {M2} two on haiku")));
        assert_eq!(bench.next(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_send_now_whose_last_message_cannot_be_sent_says_why_after_the_others() {
        let bench = recording_in_a_turn();
        bench.send(M1, "one");
        bench.send(M2, "bad");
        stop_for_held(&bench, || {});
        bench.live.take("recorded");
        assert_eq!(bench.next(), Some(format!("send {M1} one on haiku")));
        assert_eq!(bench.next().as_deref(), Some("after delivery"));
        assert_eq!(bench.next(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_send_now_whose_messages_cannot_be_sent_leaves_no_line() {
        let bench = recording_in_a_turn();
        bench.send(M1, "bad");
        stop_for_held(&bench, || {});
        bench.live.take("recorded");
        bench.send(M2, "two");
        assert_eq!(bench.next(), Some(format!("send {M2} two on haiku")));
        assert_eq!(bench.next(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_command_the_agent_offered_goes_to_the_agent_marked_as_offered() {
        let bench = shell_bench(Deadlines::default());
        run_offered(&bench, C1, "echo gone; exit 1").unwrap();
        assert_eq!(
            recorded(&bench),
            format!("ran {C1} Some(1) \"gone\\n\" \"\" offered")
        );
        bench.live.take("recorded");
        assert_eq!(command_states(&bench.events(), C1), ["running", "done"]);
    }

    #[cfg(unix)]
    #[test]
    fn stopping_a_command_the_core_runs_ends_all_it_started_and_tells_the_agent() {
        let bench = shell_bench(Deadlines::default());
        let pidfile = scratch("stopped");
        // The last command is exec'd, so no shell is left to report how
        // its child ended.
        run_command(
            &bench,
            C1,
            &format!("sleep 30 & echo $! > {}; exec sleep 30", pidfile.display()),
        )
        .unwrap();
        let background = pid_in(&pidfile);
        stop_command(&bench.sessions, "int-bench", C1).unwrap();
        assert_eq!(
            recorded(&bench),
            format!("ran {C1} Some(143) \"\" \"The user stopped the command.\"")
        );
        let events = bench.events();
        assert_eq!(command_states(&events, C1), ["running", "stopped"]);
        assert!(stop_command(&bench.sessions, "int-bench", C1).is_err());
        assert!(gone(&background), "the background sleep is ended");
    }

    #[cfg(unix)]
    #[test]
    fn what_a_command_the_core_runs_leaves_running_is_ended_once_it_is_recorded() {
        let bench = shell_bench(Deadlines::default());
        let pidfile = scratch("left");
        run_command(
            &bench,
            C1,
            &format!(
                "sleep 30 >/dev/null 2>&1 & echo $! > {}; echo done",
                pidfile.display()
            ),
        )
        .unwrap();
        assert_eq!(
            recorded(&bench),
            format!("ran {C1} Some(0) \"done\\n\" \"\"")
        );
        let background = pid_in(&pidfile);
        assert!(gone(&background), "nothing the command started outlives it");
    }

    #[cfg(unix)]
    #[test]
    fn output_past_the_window_s_limit_is_cut_there_and_the_agent_still_gets_it() {
        let bench = shell_bench(Deadlines::default());
        run_command(
            &bench,
            C1,
            "for n in $(seq 10 49); do echo line$n; sleep 0.01; done",
        )
        .unwrap();
        let record = recorded(&bench);
        assert!(record.contains("line10\\nline11") && record.contains("line49\\n"));
        let events = bench.events();
        let shown: usize = events
            .iter()
            .filter(|e| e["type"] == "commandOutput" && e["command"] == C1)
            .map(|e| e["delta"].as_str().unwrap_or_default().len())
            .sum();
        assert!(shown > 0 && shown <= COMMAND_KEEP);
        let last = events
            .iter()
            .rfind(|e| e["type"] == "command" && e["command"] == C1)
            .unwrap();
        assert_eq!(last["truncated"], true);
        assert_eq!(last["output"].as_str().unwrap().len(), COMMAND_KEEP);
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_once_the_shell_has_exited_ends_what_it_left_and_keeps_its_exit_code() {
        let bench = shell_bench(Deadlines::default());
        let pidfile = scratch("drained");
        // The background sleep holds the output open, so the core waits
        // for the rest of it after the shell exits.
        run_command(
            &bench,
            C1,
            &format!("sleep 30 & echo $! > {}; exit 4", pidfile.display()),
        )
        .unwrap();
        let background = pid_in(&pidfile);
        std::thread::sleep(Duration::from_millis(300));
        stop_command(&bench.sessions, "int-bench", C1).unwrap();
        assert_eq!(recorded(&bench), format!("ran {C1} Some(4) \"\" \"\""));
        assert_eq!(command_states(&bench.events(), C1), ["running", "done"]);
        assert!(gone(&background));
    }

    #[cfg(unix)]
    #[test]
    fn a_command_a_signal_ends_reports_it_as_a_shell_would() {
        let bench = shell_bench(Deadlines::default());
        run_command(&bench, C1, "kill -9 $$").unwrap();
        assert_eq!(
            recorded(&bench),
            format!("ran {C1} Some(137) \"\" \"The command was ended by signal 9.\"")
        );
        let events = bench.events();
        let done = events.iter().rfind(|e| e["type"] == "command").unwrap();
        assert_eq!(done["state"], "done");
        assert_eq!(done["exitCode"], 137);
    }

    /// A file of this test's own in the temporary folder, not there yet.
    #[cfg(unix)]
    fn scratch(name: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("chord-command-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// The process id a command wrote to `path`, once it is there.
    #[cfg(unix)]
    fn pid_in(path: &std::path::Path) -> String {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(pid) = std::fs::read_to_string(path) {
                if pid.ends_with('\n') {
                    let _ = std::fs::remove_file(path);
                    return pid.trim().to_string();
                }
            }
            assert!(std::time::Instant::now() < deadline, "no pid written");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether process `pid` is gone within a few seconds.
    #[cfg(unix)]
    fn gone(pid: &str) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let alive = std::process::Command::new("kill")
                .args(["-0", pid])
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if !alive {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[cfg(unix)]
    #[test]
    fn a_command_the_core_runs_is_stopped_once_its_time_is_up() {
        let bench = shell_bench(Deadlines {
            command: Duration::from_secs(1),
            ..Deadlines::default()
        });
        run_command(&bench, C1, "echo started; exec sleep 30").unwrap();
        assert_eq!(
            recorded(&bench),
            format!(
                "ran {C1} Some(143) \"started\\n\" \"The command was stopped after 1 second.\""
            )
        );
        assert_eq!(command_states(&bench.events(), C1), ["running", "timedOut"]);
    }

    #[test]
    fn a_command_for_an_agent_that_runs_it_waits_for_the_turn_and_holds_what_comes_after() {
        let bench = Bench::new(runner());
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        run_command(&bench, C1, "sleep 9").unwrap();
        bench.send(M2, "two");
        assert_eq!(bench.next(), None, "both wait for the turn");
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("run {C1} sleep 9 in 600").as_str())
        );
        assert_eq!(bench.next(), None, "the message waits for the command");
        bench.live.take(&format!("out {C1} hello there"));
        bench.live.take(&format!("ran {C1}"));
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M2} two on haiku").as_str())
        );
        let events = bench.events();
        assert_eq!(command_states(&events, C1), ["queued", "running", "done"]);
        let output: Vec<&Value> = events
            .iter()
            .filter(|e| e["type"] == "commandOutput")
            .collect();
        assert_eq!(output.len(), 1);
        assert_eq!(output[0]["delta"], "hello there");
    }

    /// The agent's shell for the command is this process's child here, and
    /// the agent ends while the shell's group is looked for.
    #[cfg(unix)]
    #[test]
    fn a_group_found_once_the_agent_ended_is_ended_all_the_same() {
        use std::os::unix::process::CommandExt;
        let bench = Bench::new(runner());
        let path = scratch("found-late");
        let text = format!("sleep 300 & echo $! > '{}'; wait", path.display());
        run_command(&bench, C1, &text).unwrap();
        assert!(bench.next().is_some());
        let mut shell = std::process::Command::new("/bin/sh")
            .args(["-c", &text])
            .process_group(0)
            .spawn()
            .unwrap();
        let child = pid_in(&path);
        {
            let mut machine = bench.live.machine.lock().unwrap();
            machine.agent = Some(std::process::id());
            bench.live.find_group(&mut machine, false);
            // As the agent's end does, before the look is done.
            machine.running.take();
            machine.ended = true;
        }
        let ended = gone(&child);
        unsafe {
            libc::killpg(shell.id() as i32, libc::SIGKILL);
        }
        let _ = shell.wait();
        assert!(ended, "the sleep is still there");
    }

    #[test]
    fn stopping_a_command_the_agent_runs_asks_it_once_and_ends_it_stopped() {
        let bench = Bench::new(runner());
        run_command(&bench, C1, "sleep 9").unwrap();
        assert!(bench.next().is_some());
        stop_command(&bench.sessions, "int-bench", C1).unwrap();
        assert_eq!(bench.next().as_deref(), Some(format!("stop {C1}").as_str()));
        stop_command(&bench.sessions, "int-bench", C1).unwrap();
        assert_eq!(bench.next(), None, "asked once");
        bench.live.take(&format!("ran {C1}"));
        let events = bench.events();
        assert_eq!(command_states(&events, C1), ["running", "stopped"]);
        assert!(stop_command(&bench.sessions, "int-bench", C1).is_err());
    }

    #[test]
    fn a_command_the_agent_runs_too_long_is_stopped_as_timed_out() {
        let bench = Bench::keeping(
            runner(),
            Deadlines {
                command: Duration::from_millis(100),
                ..Deadlines::default()
            },
        );
        run_command(&bench, C1, "sleep 9").unwrap();
        assert!(bench.next().is_some());
        assert_eq!(
            bench.written.recv_timeout(Duration::from_secs(5)).ok(),
            Some(format!("stop {C1}"))
        );
        bench.live.take(&format!("ran {C1}"));
        assert_eq!(command_states(&bench.events(), C1), ["running", "timedOut"]);
    }

    #[test]
    fn a_waiting_command_can_be_taken_back_and_keeps_send_now_off_till_then() {
        let bench = Bench::new(runner());
        bench.send(M1, "one");
        assert!(bench.next().is_some());
        bench.live.take(&format!("start {M1}"));
        run_command(&bench, C1, "sleep 9").unwrap();
        bench.send(M2, "two");
        assert_eq!(
            control(&bench.sessions, "int-bench", &Control::SendNow).unwrap_err(),
            "a command waits"
        );
        control(&bench.sessions, "int-bench", &Control::Withdraw(C1.into())).unwrap();
        bench.live.take("end");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M2} two on haiku").as_str())
        );
        assert_eq!(command_states(&bench.events(), C1), ["queued", "withdrawn"]);
    }

    #[test]
    fn a_command_the_agent_will_not_run_fails_and_lets_the_next_go() {
        let bench = Bench::new(runner());
        assert!(run_command(&bench, C1, "  ").is_err());
        run_command(&bench, C1, "bad").unwrap();
        bench.send(M1, "one");
        assert_eq!(
            bench.next().as_deref(),
            Some(format!("send {M1} one on haiku").as_str())
        );
        let events = bench.events();
        assert_eq!(command_states(&events, C1), ["failed"]);
        let failed = events.iter().rfind(|e| e["type"] == "command").unwrap();
        assert_eq!(failed["error"], "not a command this agent runs");
    }

    /// Each integrated start and resume of Claude Code with the workbench's
    /// tool server attached lets the tools of [`crate::mcp::RUN_UNASKED`]
    /// run without asking, as a terminal one does. One without it is given
    /// no rule, since a server named `chord` is then the project's own, and
    /// Codex is given no such flag.
    #[cfg(unix)]
    #[test]
    fn an_integrated_claude_code_runs_the_listed_tools_of_the_workbench_unasked() {
        let rules: String = crate::adapter::claude_unasked(true)
            .iter()
            .map(|rule| format!("arg {rule}\n"))
            .collect();
        let commands = integrated_commands();
        let blocks: Vec<&str> = commands.split("== ").skip(1).collect();
        assert_eq!(blocks.len(), 8);
        for block in blocks {
            let claude = block.starts_with("claude-code");
            let every = block.lines().next().unwrap().ends_with("every extra");
            let attached = claude && every;
            assert_eq!(block.contains("arg --mcp-config"), attached, "{block}");
            let given = block.matches(rules.as_str()).count();
            assert_eq!(given, usize::from(attached), "{block}");
            assert_eq!(block.contains("--allowedTools"), attached, "{block}");
        }
    }

    /// Each integrated start and resume of both harnesses, with no extra
    /// and with every one, as the command its protocol makes: its program,
    /// its arguments, its environment and the files of its own it is given.
    #[cfg(unix)]
    #[test]
    fn an_integrated_start_and_resume_are_as_pinned() {
        assert_eq!(
            integrated_commands(),
            include_str!("../fixtures/launch/integrated.txt")
        );
    }

    /// The pinned integrated commands, written out.
    #[cfg(unix)]
    fn integrated_commands() -> String {
        let home = crate::scratch::Scratch::new("integrated-launch-pin");
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for agent in ["claude", "codex"] {
            crate::executable::write(bin.join(agent), b"#!/bin/sh\n").unwrap();
        }
        let vars = HashMap::from([
            ("PATH".to_string(), bin.to_string_lossy().to_string()),
            ("CLAUDECODE".to_string(), "1".to_string()),
            ("CHORD_SESSION".to_string(), "the-parent".to_string()),
            ("KEEP_ME".to_string(), "yes".to_string()),
        ]);
        let project = home.join("project");
        let account = home.join("work");
        let server = home.join("chord-remote");
        let claude = crate::adapter::Start::new(crate::adapter::ClaudeCodeStart {
            afresh: true,
            compact_at: Some(300_000),
            spending: vec![
                ("ENABLE_TOOL_SEARCH".to_string(), "true".to_string()),
                ("CLAUDE_CODE_PROMPT_CACHE_TTL".to_string(), "1h".to_string()),
            ],
            ..Default::default()
        });
        let codex = crate::adapter::Start::new(crate::adapter::CodexStart {
            profile: vec![
                "model=gpt-6.1-terra".to_string(),
                "model_reasoning_effort=high".to_string(),
            ],
            ..Default::default()
        });
        let protocols: [(&str, &dyn Protocol, &str, &str); 2] = [
            (
                "claude-code",
                &crate::claude_stream::CLAUDE_STREAM,
                "acceptEdits",
                "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f",
            ),
            (
                "codex",
                &crate::codex_app_server::CODEX_APP_SERVER,
                "auto",
                "thread-1",
            ),
        ];
        let mut out = String::new();
        for (agent, protocol, mode, session) in protocols {
            for every in [false, true] {
                for resume in [false, true] {
                    let extras = match (every, agent) {
                        (false, _) => &crate::adapter::NO_START,
                        (true, "claude-code") => &claude,
                        (true, _) => &codex,
                    };
                    let launch = Launch {
                        policy: None,
                        registry: crate::adapter::test_registry(),
                        project: &project,
                        env: &vars,
                        session: (resume || agent == "claude-code").then_some(session),
                        token: every.then_some("the-token"),
                        resume,
                        model: every.then_some("opus"),
                        mode: every.then_some(mode),
                        effort: every.then_some("high"),
                        config_dir: every.then_some(account.as_path()),
                        tool_server: every.then_some(server.as_path()),
                        orchestrator: every,
                        instructions: every.then_some("1. Direct the work.\n2. Report."),
                        start_only: every,
                        resume_at: every.then_some("6a1d3c2f-8b5e-4d2c-8f40-3b7c9d1e2f30"),
                        fork: None,
                        reads_only: every,
                        home: every.then_some(home.path()),
                        start: extras,
                        agent: &crate::integrated::NO_AGENT_SETTINGS,
                    };
                    let start = if resume { "resume" } else { "start" };
                    let case = if every { "every extra" } else { "none" };
                    out.push_str(&format!("== {agent}, {start}, {case}\n"));
                    let prepared = match protocol.command(&launch) {
                        Ok(prepared) => prepared,
                        Err(error) => {
                            out.push_str(&format!("error {error}\n"));
                            continue;
                        }
                    };
                    let mut lines = vec![format!(
                        "program {}",
                        prepared.command.get_program().to_string_lossy()
                    )];
                    for arg in prepared.command.get_args() {
                        lines.push(format!("arg {}", arg.to_string_lossy()));
                    }
                    let mut env: Vec<String> = prepared
                        .command
                        .get_envs()
                        .map(|(key, value)| {
                            format!(
                                "env {}={}",
                                key.to_string_lossy(),
                                value.map(|v| v.to_string_lossy()).unwrap_or_default()
                            )
                        })
                        .collect();
                    env.sort();
                    lines.extend(env);
                    if let Some(dir) = prepared.command.get_current_dir() {
                        lines.push(format!("cwd {}", dir.display()));
                    }
                    for (n, path) in prepared.files.iter().enumerate() {
                        lines.push(format!("file {n}"));
                        lines.push(std::fs::read_to_string(path).unwrap());
                    }
                    let mut text = lines.join("\n");
                    for (n, path) in prepared.files.iter().enumerate() {
                        text = text.replace(&*path.to_string_lossy(), &format!("<file {n}>"));
                        let _ = std::fs::remove_file(path);
                    }
                    let resolved = dunce::canonicalize(home.path()).unwrap();
                    text = text.replace(&*resolved.to_string_lossy(), "HOME");
                    text = text.replace(&*home.to_string_lossy(), "HOME");
                    out.push_str(&text);
                    out.push('\n');
                }
            }
        }
        out
    }
}
