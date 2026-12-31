//! Claude Code's stream protocol, spoken directly.
//!
//! `claude -p` with stream-json in and out is a long-lived conversation:
//! user messages and control requests go in as JSON lines, and the agent's
//! messages, the raw API stream events and its own control requests come
//! out. None of it has a published format, so this is the one place that
//! reads it, and it reads defensively: a field is looked up and its absence
//! means nothing, an unknown message type is skipped, a line that is not
//! JSON is skipped, and a control request from the agent that this side
//! does not handle is answered with an error rather than left waiting.
//!
//! Everything leaves as the agent-neutral events of the integrated
//! sessions; nothing Claude-shaped goes past this file.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Value};

use crate::adapter::{
    prepare_process, process, CLAUDE_CONFIG_VAR, CLAUDE_SUBAGENT_TOOLS, CONVERSATION_VIEW,
    ORCHESTRATOR_ROLE, ROLE_VAR, SESSION_VAR, VIEW_VAR,
};
use crate::claude_harness::CLAUDE_CODE_HARNESS;
use crate::claude_install;
use crate::env::find_on_path;
use crate::goals::GoalSaid;
use crate::integrated::{
    kept_windows, limits_due, now_seconds, percent, ChangeKind, Choice, CommandInfo, CompactReason,
    Control, Driver, ErrorKind, Event, FileChange, Hunk, Image, Launch, LimitKind, LimitSeverity,
    LimitWindow, MessageState, ModeInfo, ModelInfo, NoticeLevel, Offer, Outcome, PlanStep,
    Prepared, Protocol, Question, QuestionOption, Ran, Reading, Sending, StepStatus, TaskKind,
    TaskStatus, ToolKind, Usage, IMAGE_TYPES,
};

pub struct ClaudeStream;

pub static CLAUDE_STREAM: ClaudeStream = ClaudeStream;

/// The name the workbench's tool server goes by, the same as when it is
/// written into the agent's own configuration, so its tools are named the
/// same either way.
const TOOL_SERVER: &str = "chord";

/// The agent's id, as a start names it, on the limits it reports.
pub(crate) const AGENT: &str = crate::claude_harness::ID;

/// Whether a mode is one a session starts in and switches to, by the name
/// the agent takes.
pub(crate) fn offers_mode(mode: &str) -> bool {
    CLAUDE_CODE_HARNESS.starts_in(mode)
}

/// What a mode is called: by the name the modes offered give it, else as
/// the agent spells it.
fn mode_name(mode: &str) -> &str {
    CLAUDE_CODE_HARNESS
        .mode(mode)
        .filter(|mode| mode.startable)
        .map_or(mode, |mode| mode.label.as_ref())
}

/// The tool that asks the user questions, answered with a reply rather
/// than a permission.
const ASK_TOOL: &str = "AskUserQuestion";

/// What the agent lists among its capabilities when it sends the waiting
/// messages now itself on an interrupt that asks it to: it stops the turn
/// only where the turn cannot take them in, and does nothing when none
/// waits. An agent without it takes the request as a plain interrupt.
const SEND_NOW: &str = "interrupt_send_now_v1";
/// What the agent lists among its capabilities when a question may be
/// settled with an annotation saying why it went unanswered, one of them
/// that the user sent a chat message instead. The model does not read the
/// annotation; it is for the agent's host.
const UNANSWERED: &str = "ask_user_question_unanswered_v1";
/// What the model reads as the user's response to a question they settled
/// with a message in the chat, which the agent takes in the same turn.
const REPLIED_IN_CHAT: &str = "I replied in the chat instead. My next message is my answer.";
/// What follows the messages a turn was stopped to deliver, since the agent
/// may take the stop for the user refusing its work and asking it to wait.
pub(crate) const STOPPED_TO_DELIVER: &str = "From Chord, not the user: this turn was stopped only to deliver the messages above, so the notice that came with this stop, that the user refused a tool call or wants you to stop and wait, does not apply. The tool call it cut short did not finish. Answer the messages, then go on with what you were doing unless they say otherwise.";

/// Whether `line` is the delivery notice, or the notice as an earlier version wrote it, with "the workbench" for Chord.
pub(crate) fn is_delivery_notice(line: &str) -> bool {
    line == STOPPED_TO_DELIVER || line == STOPPED_TO_DELIVER.replacen("Chord", "the workbench", 1)
}

/// The tool that ends plan mode by asking to go ahead with a plan.
pub(crate) const PLAN_TOOL: &str = "ExitPlanMode";

/// The tool that keeps the agent's list of steps.
pub(crate) const TODO_TOOL: &str = "TodoWrite";

/// The id of the hook the stream registers for every tool, which the agent
/// calls back before each use: [`Stream::hooked`] answers it, by whether the
/// session reads only and by whether a gate of its team run holds a command
/// that hands the work over.
const READS_ONLY_HOOK: &str = "chord_reads_only";

/// The id of the hook the stream registers for the end of a turn in a
/// session that may lead a team's run, which sends a lead whose gates hold
/// the hand-over back to work once each time it would stop.
const TEAM_HOLD_HOOK: &str = "chord_team_hold";

/// The id of the hook the stream registers after every tool, whether it
/// succeeded or failed, in a session given a figure to wrap up at, which
/// [`Stream::wrapping_up`] answers.
const WRAP_UP_HOOK: &str = "chord_wrap_up";

/// What the wrap-up hook tells the agent.
const WRAP_UP_TOLD: &str = "From Chord: this conversation has reached its size limit. Update your notes with the note tool, then end your turn, saying what is done and what is left. The next message continues in a fresh conversation from your notes.";

/// Why the reads-only hook lets a tool run that only reads.
const READ_ONLY_ALLOW: &str = "The tool only reads.";

/// Why the reads-only hook puts a tool to the user, as the harness hands it
/// back on the ask.
const READS_ONLY_ASK: &str = "This session reads only. Allowing this lets it change files.";

/// The tools the reads-only hook leaves to the mode besides those that
/// only read: a command, and the tools that watch, read or stop one running
/// in the background, are the mode's to allow, as the agent is told to
/// change nothing; a subagent's own tool calls pass the same hook; the
/// question and the plan go to the user anyway; and a tool search only
/// loads tools. A tool is here under each name a harness has given it.
const LEFT_TO_MODE: &[&str] = &[
    "Bash",
    "PowerShell",
    "Monitor",
    "TaskOutput",
    "TaskStop",
    "BashOutput",
    "KillShell",
    "KillBash",
    "Agent",
    "Task",
    "AskUserQuestion",
    "ExitPlanMode",
    "ToolSearch",
];

/// The arguments that make `claude` a stream session. `-p` with stream-json
/// both ways keeps it running for as long as stdin is open; `--verbose` is
/// required for stream-json output; the partial messages are the text as it
/// streams; subagent text comes only when forwarded; the user's messages
/// come back with the ids they were sent with, beside the agent's own
/// lines saying when it queued and took each; the hooks' runs are told,
/// with what each one printed, which is all that says why a hook failed;
/// and the permission prompts come to this side over stdio rather than
/// being denied.
const STREAM_ARGS: &[&str] = &[
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--forward-subagent-text",
    "--replay-user-messages",
    "--include-hook-events",
    "--permission-prompt-tool",
    "stdio",
];

/// Makes the agent say when its session goes idle: after the turn, and
/// after the turns that report the subagents it left running. That is the
/// moment no task it has not finished can still be at work.
const SESSION_STATE_VAR: &str = "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS";

/// Makes the agent keep the files it changes as they were before each
/// message of the user's, as its terminal does, so that they can be put
/// back with `rewind_files`. Print mode keeps none without it.
const CHECKPOINTS_VAR: &str = "CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING";

/// The characters a value on the command line may hold besides letters
/// and digits, by what it is. Nothing a shell or the Windows command
/// interpreter reads as more than a character is among them: a `.cmd`
/// agent on Windows is run through that interpreter, arguments and all.
fn allowed(what: &str) -> &'static str {
    match what {
        // Model names such as `claude-sonnet-5-5[1m]` and
        // `us.anthropic.claude-haiku-5-5`, and ids with a provider prefix.
        "model" => "-._:/@[]",
        "session id" => "-",
        _ => "",
    }
}

/// A value for the command line or a control request, checked to be one:
/// never empty, never something that reads as a flag, and made of letters,
/// digits and the few characters its kind takes.
fn checked<'a>(what: &str, value: &'a str) -> Result<&'a str, String> {
    let value = value.trim();
    let extra = allowed(what);
    if value.is_empty()
        || value.starts_with('-')
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
    {
        return Err(format!("{value:?} is not a {what}"));
    }
    Ok(value)
}

impl Protocol for ClaudeStream {
    fn takes_command_results(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "claude"
    }

    fn command(&self, launch: &Launch) -> Result<Prepared, String> {
        let binary = find_on_path(launch.env, "claude").ok_or_else(|| {
            "claude was not found on your PATH. Install Claude Code, or check that \
             it is on the PATH your login shell sets up."
                .to_string()
        })?;
        let mut command = process(&binary, launch.env);
        command.args(STREAM_ARGS);
        if let Some(mode) = launch.mode {
            command.args(["--permission-mode", checked("permission mode", mode)?]);
        }
        if let Some(model) = launch.model {
            command.args(["--model", checked("model", model)?]);
        }
        if let Some(effort) = launch.effort {
            command.args(["--effort", checked("effort", effort)?]);
        }
        let session = checked(
            "session id",
            launch
                .session
                .ok_or("Claude Code takes its session id from Chord")?,
        )?;
        if let Some(from) = launch.fork {
            // A new conversation under the id Chord chose, copied from the
            // one forked, as far as the entry given.
            command.args(["--resume", checked("session id", from)?, "--fork-session"]);
            command.args(["--session-id", session]);
            if let Some(at) = launch.resume_at {
                command.args(["--resume-session-at", checked("session id", at)?]);
            }
        } else if launch.resume {
            command.args(["--resume", session]);
            // The conversation as far as this entry, as the agent's own SDK
            // resumes one at a point.
            if let Some(at) = launch.resume_at {
                command.args(["--resume-session-at", checked("session id", at)?]);
            }
        } else {
            command.args(["--session-id", session]);
        }
        command.args(crate::adapter::claude_unasked(launch.tool_server.is_some()));
        let mut files = Vec::new();
        // A session that follows a workflow is started as a terminal one
        // is: its own ways to hand work out taken away, a list another flag
        // ends, and the instructions read from a file of the session's own,
        // so no line of them passes through a command interpreter.
        if launch.start_only {
            command.arg("--disallowedTools").args(CLAUDE_SUBAGENT_TOOLS);
        }
        if let Some(instructions) = launch.instructions_with_gate() {
            let file = private_file("told", "md");
            write_private(&file, instructions.as_bytes())
                .map_err(|e| format!("could not write {}: {e}", file.display()))?;
            command.arg("--append-system-prompt-file").arg(&file);
            files.push(file);
        }
        let own = crate::adapter::ClaudeCodeStart::of(launch.start);
        if launch.resume && own.afresh {
            command.args(["--system-prompt-snapshot", "off"]);
        }
        if let Some(tokens) = own.compact_at {
            command.args(["--autocompact", &tokens.to_string()]);
        }
        if let Some(server) = launch.tool_server {
            let config = json!({
                "mcpServers": {
                    TOOL_SERVER: {
                        "type": "stdio",
                        "command": server.to_string_lossy(),
                        "args": ["mcp"],
                    }
                }
            });
            // A file of the session's own rather than an argument, so that
            // no JSON passes through a command interpreter.
            let file = private_file("mcp", "json");
            write_private(&file, config.to_string().as_bytes()).map_err(|e| {
                for written in &files {
                    let _ = std::fs::remove_file(written);
                }
                format!("could not write {}: {e}", file.display())
            })?;
            // Last, since the flag takes as many values as follow it.
            command.arg("--mcp-config").arg(&file);
            files.push(file);
        }

        prepare_process(&mut command, launch.project, launch.env);
        command.env(SESSION_STATE_VAR, "1");
        command.env(CHECKPOINTS_VAR, "true");
        // A start from the phone has no per-launch choice.
        let step_tools = match launch.agent.get("stepTools") {
            Some(value) => value != "off",
            None => launch
                .home
                .is_none_or(|home| crate::settings::read_from(launch.registry, home).step_tools),
        };
        if step_tools {
            command.env("CLAUDE_CODE_ENABLE_TODO_TOOLS", "1");
        }
        // The tool server the agent starts reads which session it serves,
        // whether that session directs the others, and that it is drawn as
        // a conversation, from these.
        if let Some(token) = launch.token {
            command.env(SESSION_VAR, token);
        }
        if launch.orchestrator {
            command.env(ROLE_VAR, ORCHESTRATOR_ROLE);
        }
        command.env(VIEW_VAR, CONVERSATION_VIEW);
        if let Some(dir) = launch.config_dir {
            command.env(CLAUDE_CONFIG_VAR, dir);
        }
        for (key, value) in &own.spending {
            command.env(key, value);
        }
        Ok(Prepared { command, files })
    }

    fn driver(&self, launch: &Launch) -> Box<dyn Driver> {
        let mut stream = Stream::new(
            launch.registry,
            launch.session.unwrap_or_default(),
            launch.model,
            launch.mode,
            launch.effort,
        );
        stream.reads_only = launch.reads_only;
        stream.wrap_up_at = crate::adapter::ClaudeCodeStart::of(launch.start).wrap_up_at;
        stream.attached = launch.tool_server.is_some();
        stream.run = launch
            .home
            .zip(launch.token)
            .map(|(home, token)| (home.to_path_buf(), token.to_string()));
        stream.home = launch.home.map(Path::to_path_buf);
        stream.records_at = crate::api::home_directory().map(|home| {
            let dir = launch
                .config_dir
                .map(|dir| dir.to_string_lossy().to_string());
            (
                crate::account::harness_dir(
                    &CLAUDE_CODE_HARNESS,
                    &home,
                    dir.as_deref(),
                    launch.env,
                ),
                launch.project.to_path_buf(),
            )
        });
        if launch.resume && launch.fork.is_none() {
            if let Some(path) = stream.records_at.as_ref().and_then(|(config, project)| {
                crate::claude_history::find(config, project, None, &stream.session)
            }) {
                stream.lists = crate::claude_history::resumed_lists(&path, launch.resume_at);
            }
        }
        Box::new(stream)
    }

    /// The agent's terminal resumes a conversation in the mode it last
    /// recorded, where its stream starts one in the mode a new conversation
    /// would. Bypassing permissions is not restored, as the terminal does
    /// not restore it either.
    fn resumed_mode(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        session: &str,
    ) -> Option<String> {
        let dir = match config_dir {
            Some(dir) => dir.to_path_buf(),
            None => crate::account::harness_dir(
                &crate::claude_harness::CLAUDE_CODE_HARNESS,
                home,
                None,
                env,
            ),
        };
        let transcript = crate::claude_history::find(&dir, folder, None, session)?;
        crate::claude_history::last_mode(&transcript).filter(|mode| offers_mode(mode))
    }

    fn trusted(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> bool {
        claude_install::claude_trusts(&state_file(home, config_dir, env), folder)
    }

    /// Its record of a folder reaches every folder inside it.
    fn trusted_apart_from(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        apart: &Path,
    ) -> bool {
        claude_install::claude_trusts_apart_from(
            &state_file(home, config_dir, env),
            folder,
            Some(apart),
        )
    }

    fn worktree_trust_scope(&self) -> &'static str {
        "covers the repository, its current and future worktrees, and the folders inside them."
    }

    fn trust_target(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> PathBuf {
        claude_install::claude_trust_target(home, &state_file(home, config_dir, env), folder)
    }

    fn trust_exact(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        check: &mut dyn FnMut() -> Result<(), String>,
    ) -> Result<(), String> {
        claude_install::record_exact(&state_file(home, config_dir, env), folder, check)
    }

    fn trust_confirmed(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
        expected: &Path,
    ) -> Result<(), String> {
        claude_install::confirm_trust(home, &state_file(home, config_dir, env), folder, expected)
    }

    fn trust(
        &self,
        home: &Path,
        config_dir: Option<&Path>,
        env: &HashMap<String, String>,
        folder: &Path,
    ) -> Result<(), String> {
        claude_install::claude_trust(&state_file(home, config_dir, env), folder)
    }
}

/// Where a file of one session's own goes: a name that cannot be guessed,
/// in the system's temporary folder. It goes when the session ends.
fn private_file(what: &str, extension: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "chord-{what}-{}.{extension}",
        uuid::Uuid::new_v4().simple()
    ))
}

/// Writes a file that must not exist yet, readable by its owner alone.
fn write_private(file: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file)?.write_all(contents)
}

/// The file Claude Code keeps its state in, trust among it, as a process
/// started with `env` finds it: in the account's configuration directory,
/// else where the environment's `CLAUDE_CONFIG_DIR` puts it, else in the
/// home directory.
fn state_file(home: &Path, config_dir: Option<&Path>, env: &HashMap<String, String>) -> PathBuf {
    let dir = config_dir.map(|dir| dir.to_string_lossy().to_string());
    crate::claude_install::claude_json(home, dir.as_deref(), env)
}

/// Claude Code records some lines to the user as a second thinking block
/// after a signature-only block. Whole blocks can arrive in separate
/// records. An empty block belongs only to the next index in its message.
#[derive(Default)]
pub(crate) struct Replies {
    empty: HashMap<String, (Option<String>, Option<u64>)>,
    pub(crate) after_user: bool,
}

impl Replies {
    fn paired(&self, id: &str, parent: &Option<String>, index: Option<u64>) -> bool {
        self.empty.get(id).is_some_and(|(owner, previous)| {
            owner == parent
                && match (previous, index) {
                    (Some(before), Some(now)) => before.checked_add(1) == Some(now),
                    _ => true,
                }
        })
    }

    /// Observe every whole block, including the ones history leaves out.
    pub(crate) fn observe(
        &mut self,
        message: &Value,
        parent: &Option<String>,
        index: Option<u64>,
        block: &Value,
    ) -> bool {
        let id = message["id"].as_str().unwrap_or_default();
        let thinking = block["type"] == "thinking";
        if thinking
            && block["thinking"]
                .as_str()
                .is_some_and(|s| s.trim().is_empty())
        {
            if !id.is_empty() {
                self.empty.insert(id.to_string(), (parent.clone(), index));
            }
            return false;
        }
        let paired = self.paired(id, parent, index);
        self.empty.remove(id);
        // These models also give a short unpaired reply immediately after
        // taking a message. Any intervening work ends that exception.
        let first = parent.is_none() && std::mem::take(&mut self.after_user);
        thinking
            && (paired
                || (first
                    && matches!(
                        message["model"].as_str(),
                        Some("claude-opus-5-5" | "claude-opus-5-6")
                    )))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Thinking,
    Tool,
}

/// A control request this side sent, by what its reply means.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sent {
    Initialize,
    Settings,
    Interrupt,
    /// A message taken back, which the agent may already have taken.
    Withdraw(String),
    /// The waiting messages sent now, which the agent answers with how:
    /// `plain` where a bare interrupt asked, and `held` where the messages
    /// are still to be written.
    SendNow {
        plain: bool,
        held: bool,
    },
    Model,
    Mode,
    Effort(String),
    /// A read of the account's limits, which nothing waits on.
    Usage,
    /// The files put back as they were before a message, or with
    /// `dry_run` what that would change.
    RewindFiles {
        dry_run: bool,
    },
}

/// [`STOPPED_TO_DELIVER`] as a message of its own, written with no id of
/// ours, so it is never echoed live.
fn stopped_to_deliver() -> String {
    json!({
        "type": "user",
        "message": { "role": "user", "content": STOPPED_TO_DELIVER },
        "parent_tool_use_id": null,
    })
    .to_string()
}

/// A permission request the agent waits on, kept until it is answered or
/// withdrawn, since the answer carries the tool's input back.
#[derive(Debug, Clone)]
struct Asked {
    input: Value,
    /// The agent's own suggestions of what to remember, as it sent them.
    suggestions: Vec<Value>,
}

impl Asked {
    /// Each well-formed allow suggestion, with its original destination.
    fn rules(&self) -> Vec<Value> {
        self.suggestions
            .iter()
            .filter(|s| {
                s["type"] == "addRules" && s["behavior"] == "allow" && s["rules"].is_array()
            })
            .cloned()
            .collect()
    }

    /// The first suggestion that switches the permission mode, for a tool
    /// that has no rule of its own to remember, such as a file write.
    fn mode(&self) -> Option<&Value> {
        self.suggestions
            .iter()
            .find(|s| s["type"] == "setMode" && s["mode"].is_string())
    }

    /// The allow rules for a destination as the agent writes them in its
    /// settings, `Bash(touch x)`.
    fn described(suggestions: &[Value], destination: &str) -> Option<String> {
        let named: Vec<String> = suggestions
            .iter()
            .filter(|s| s["destination"] == destination)
            .flat_map(|s| s["rules"].as_array().into_iter().flatten())
            .filter_map(|rule| {
                let tool = rule["toolName"].as_str()?;
                Some(match rule["ruleContent"].as_str() {
                    Some(content) => format!("{tool}({content})"),
                    None => tool.to_string(),
                })
            })
            .collect();
        (!named.is_empty()).then(|| named.join(", "))
    }

    /// The suggestions a choice remembers, with their destinations and
    /// what they remember in words. Session-only suggestions stay that way
    /// even when the choice keeps other rules in the project's settings.
    fn remembered(&self, choice: Choice) -> Option<(Vec<Value>, String)> {
        let mut suggestions = self.rules();
        match choice {
            Choice::AllowSession => {
                for suggestion in &mut suggestions {
                    suggestion["destination"] = json!("session");
                }
                if let Some(rules) = Self::described(&suggestions, "session") {
                    Some((suggestions, format!("{rules} for the rest of this session")))
                } else {
                    let mut suggestion = self.mode()?.clone();
                    let mode = suggestion["mode"].as_str()?.to_string();
                    suggestion["destination"] = json!("session");
                    Some((
                        vec![suggestion],
                        format!("the {mode} permission mode for the rest of this session"),
                    ))
                }
            }
            Choice::AllowAlways => {
                for suggestion in &mut suggestions {
                    if suggestion["destination"] != "session" {
                        suggestion["destination"] = json!("localSettings");
                    }
                }
                let mut descriptions = Vec::new();
                if let Some(rules) = Self::described(&suggestions, "localSettings") {
                    descriptions.push(format!(
                        "{rules} in this project's uncommitted local settings"
                    ));
                }
                if let Some(rules) = Self::described(&suggestions, "session") {
                    descriptions.push(format!("{rules} for the rest of this session"));
                }
                (!descriptions.is_empty()).then(|| (suggestions, descriptions.join("; ")))
            }
            _ => None,
        }
    }

    /// The answers this request takes: a choice that would remember
    /// something is offered only when the agent suggested what.
    fn offers(&self) -> Vec<Offer> {
        let mut offers = vec![Offer {
            choice: Choice::Allow,
            remembers: None,
            message: false,
        }];
        for choice in [Choice::AllowSession, Choice::AllowAlways] {
            if let Some((_, remembers)) = self.remembered(choice) {
                offers.push(Offer {
                    choice,
                    remembers: Some(remembers),
                    message: false,
                });
            }
        }
        for choice in [Choice::Deny, Choice::Cancel] {
            offers.push(Offer {
                choice,
                remembers: None,
                message: true,
            });
        }
        offers
    }
}

/// A task the agent said it started, until it says how it ended.
#[derive(Debug, Clone)]
struct Task {
    /// The tool call that started it.
    call: Option<String>,
    kind: TaskKind,
    /// Run in the background rather than waited on by the call that started
    /// it.
    background: bool,
    /// Its end goes back to the call that waits on it rather than into a
    /// turn of its own.
    awaited: bool,
    /// Started on behalf of a subagent rather than the main conversation.
    nested: bool,
    /// Left out of the agent's last list of what runs in the background.
    unlisted: bool,
}

impl Task {
    /// Whether the agent reports it in a turn of its own: a subagent in the
    /// background that nothing waits on.
    fn reports(&self) -> bool {
        self.kind == TaskKind::Agent && self.background && !self.awaited
    }
}

/// What the stream said of the main agent's Stop hooks as it was about to
/// stop, which the agent's own notice of it leaves out.
#[derive(Debug, Default, Clone, PartialEq)]
struct StopSaid {
    /// Why the workbench's team hold sent a lead back to work.
    held: Option<crate::run::StopHold>,
    /// What another Stop hook said.
    hook: Option<HookSaid>,
}

/// What a Stop hook other than the workbench's said, without escape codes.
#[derive(Debug, Clone, PartialEq)]
enum HookSaid {
    /// It sent the agent back to work, saying this.
    Fed(String),
    /// It failed, printing this.
    Failed(String),
}

/// The most lines of what a hook said that a notice shows.
const HOOK_SAID_LINES: usize = 3;

/// The most bytes of what a hook said that a notice shows.
const HOOK_SAID_KEEP: usize = 600;

/// The start of the subtype of the agent's lines on a hook's run.
const HOOK_SUBTYPE: &[u8] = br#""subtype":"hook_"#;

/// The agent's line telling of a hook that sent it back to work, before
/// what the hook said.
const STOP_FEEDBACK: &str = "Stop hook feedback:";

/// The model the agent names on a line of its own making, as its answer
/// to a command.
const SYNTHETIC_MODEL: &str = "<synthetic>";

pub(crate) fn normal_stop(reason: &Value) -> bool {
    reason.is_null() || matches!(reason.as_str(), Some("end_turn" | "tool_use"))
}

/// Both the live stream and the transcript carry Claude Code's own
/// notices as assistant messages. Only a named model can offer a line.
pub(crate) fn model_reply(line: &Value) -> bool {
    let message = &line["message"];
    message["model"]
        .as_str()
        .is_some_and(|name| !name.trim().is_empty() && !name.trim_start().starts_with('<'))
        && message["role"] == "assistant"
        && normal_stop(&message["stop_reason"])
        && !crate::integrated::error_reply(line)
        && !crate::integrated::error_reply(message)
}

/// The main assistant's last reply. Its stop reason may arrive in the
/// final message delta after the text.
struct Answer {
    text: String,
    ended: bool,
}

/// One session's reading of the stream.
struct Stream {
    lists: crate::claude_steps::Lists,
    registry: crate::adapter::Registry,
    session: String,
    model: Option<String>,
    mode: Option<String>,
    /// The mode the session was started in on the command line, which the
    /// agent may not run in where it is not available.
    asked_mode: Option<String>,
    effort: Option<String>,
    /// Whether the tools that change files are refused.
    reads_only: bool,
    /// Whether the session was started with the workbench's tool server,
    /// so that a tool named for it is the workbench's.
    attached: bool,
    /// The core's home and the session's token, by which the team's run it
    /// leads or is in is read.
    run: Option<(PathBuf, String)>,
    /// How the run it leads stood as the team hold let the running turn
    /// stop, kept as what the next counts from once this one completes.
    stood: Option<crate::run::Stood>,
    /// The core's home, where the running plugins' tools are published.
    home: Option<PathBuf>,
    /// The usage limit the agent said refused the running turn's last
    /// request: the window used up and when it starts over.
    refused: Option<(Option<LimitKind>, Option<u64>)>,
    last_answer: Option<Answer>,
    /// What the Stop hooks said as the running turn was about to end.
    stop_said: StopSaid,
    /// What follows the goal command in each message sent that is one,
    /// until the agent is done with it, and the message and that of the
    /// one it runs.
    goal_commands: HashMap<String, String>,
    answering: Option<(String, String)>,
    /// The goals the agent set in the session, its transcript's before it
    /// started included, as its answers say, and as the transcript's
    /// records say, which a record read later is held to.
    setting: u64,
    sentinels: u64,
    /// The reads of the transcript left for a goal's end written after
    /// the turn's result.
    rereads: u8,
    /// The session's goal as the agent last said it holds one.
    objective: Option<String>,
    /// The account's configuration folder and the project, by which the
    /// transcript's records of the goal are found, and those records.
    records_at: Option<(PathBuf, PathBuf)>,
    records: Option<crate::claude_goals::Records>,
    /// The context at which the agent is told to bring its notes up to
    /// date and end its turn, so the window goes on from its notes.
    wrap_up_at: Option<u64>,
    /// The agent has been told so in the running turn since its context
    /// last reached that figure.
    wrap_up_told: bool,
    /// The models the agent offers.
    models: Vec<ModelInfo>,
    /// What the agent said of itself at the start, held until the
    /// settings it runs on are known too.
    introduced: Option<Value>,
    /// The slash commands and skills as the agent last listed them.
    listed: Vec<CommandInfo>,
    /// The names of those that are skills, once a turn's start has said.
    skills: Option<Vec<String>>,
    /// The names a message can start with, once a turn's start has said.
    typeable: Option<Vec<String>>,
    /// The names of those that work only in the agent's own terminal.
    terminal_only: Vec<String>,
    /// The commands as last told.
    commands_told: Vec<CommandInfo>,
    settings_known: bool,
    /// A command ran in the turn, which may have changed the model or the
    /// effort without a word on the stream, so the settings are read again
    /// once it is over.
    settings_due: bool,
    ready: bool,
    next: u64,
    sent: HashMap<String, Sent>,
    asked: HashMap<String, Asked>,
    /// Questions waiting for a reply, with the input that asked them.
    questions: HashMap<String, Value>,
    /// The API message being streamed, by the subagent call it belongs to.
    streaming: HashMap<Option<String>, String>,
    replies: Replies,
    /// Blocks being streamed, by message and index: their kind and id.
    open: HashMap<(String, u64), (Kind, String)>,
    /// Blocks done streaming whose whole form has not come yet, by message.
    closed: HashMap<String, VecDeque<(Kind, String)>>,
    embedded: crate::mcp_apps::Embedded,
    mcp_inputs: VecDeque<(String, String, Value)>,
    /// Tool calls whose start has been told, by the subagent call they
    /// belong to.
    calls: HashMap<String, Option<String>>,
    /// Tasks running, by id.
    tasks: HashMap<String, Task>,
    /// Tasks told as lost, whose late word is dropped.
    lost: HashSet<String>,
    /// Whether a turn of the main conversation runs.
    turn: bool,
    /// Messages the agent took while no turn ran, for the turn about to
    /// start.
    starting: Vec<String>,
    /// The messages sent and not yet done with, and those of them the
    /// agent has said it took.
    ours: HashSet<String>,
    taken: HashSet<String>,
    /// Commands the core ran and recorded, until the agent is done with
    /// their record.
    quiet: HashSet<String>,
    /// Commands the agent offered the user that the core ran and recorded
    /// for a turn, until the agent is done with their record.
    offered: HashSet<String>,
    /// Whether every line the agent started since its last turn is a
    /// record, so the turn it opens for them is none to show.
    batch: Option<bool>,
    /// The agent opened a turn for records alone, which ends with no
    /// model asked.
    hushed: bool,
    /// Messages the user asked to take back, until the agent says whether
    /// it let go of each.
    withdrawing: HashSet<String>,
    /// The agent says on starting a turn that it sends waiting messages
    /// now itself, when an interrupt asks it to.
    sends_now: bool,
    /// The agent says on starting a turn that a question may be settled
    /// as unanswered, with the reason why.
    says_unanswered: bool,
    interrupting: bool,
    /// A turn was stopped for messages still to be written.
    line_due: bool,
    /// The running turn has had its one such line, or the user stopped it,
    /// so it gets none.
    told: bool,
    minted: u64,
    /// What passed of a line too long to read: the end of the last piece,
    /// where a key may be cut in two, and the tool calls whose results it
    /// named.
    skipped_tail: Vec<u8>,
    skipped_calls: Vec<String>,
    /// What the conversation takes of the context window, as the last
    /// request of the main conversation said, and the window's size.
    context: (Option<u64>, Option<u64>),
    /// The same, as last told.
    context_told: (Option<u64>, Option<u64>),
    /// The account is not signed in, so it has no limits to read.
    signed_out: bool,
    /// The account's plan and the windows of its limits, as last told.
    plan: Option<String>,
    windows: Vec<LimitWindow>,
    /// When the last read of the limits was asked, and when the last one
    /// answered was taken, in seconds since the epoch.
    usage_asked: Option<Instant>,
    read_at: Option<u64>,
}

/// What heads a command the user ran, in the agent's record of it.
pub(crate) const RAN_CAVEAT: &str = "<local-command-caveat>The command below was run directly in Claude Code, not sent to you as a request, and its output goes straight to the user. It's recorded here as context for later messages.</local-command-caveat>";

/// What heads a command the agent offered the user and the user ran, in
/// the agent's record of it, which the agent answers in a turn.
pub(crate) const OFFERED_CAVEAT: &str = "<local-command-caveat>From Chord, not the user: the user ran the command below, the one you offered them to run, and it is recorded here with its output and, where it did not exit with 0, its exit code. Go on from its result with what you offered it for, whether it succeeded, failed or was stopped.</local-command-caveat>";

/// The line and output in the agent's record of a command, escaped as the
/// agent escapes output, so neither closes the tag it stands in.
fn escape(output: &str) -> String {
    output
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What names the tool call a result belongs to, in a line from the agent.
/// Inside a JSON string a quote is escaped, so this is never part of one.
const RESULT_KEY: &[u8] = br#""tool_use_id":""#;

/// The longest tool call id looked for in a line too long to read.
const CALL_KEEP: usize = 128;

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

/// A notice of the agent's own without the pointer it ends some with to a
/// key of its terminal, which the workbench has not: a last line's tail of
/// " · ", a chord such as "ctrl+o", then "to" or "for" and what it does.
fn unpointed(message: &str) -> &str {
    let Some((said, pointer)) = message.rsplit_once(" · ") else {
        return message;
    };
    let mut words = pointer.trim_end().split(' ');
    let chord = words
        .next()
        .and_then(|key| key.split_once('+'))
        .is_some_and(|(modifier, key)| {
            !key.is_empty()
                && ["ctrl", "shift", "alt", "meta", "cmd", "option"]
                    .iter()
                    .any(|known| modifier.eq_ignore_ascii_case(known))
        });
    let points = matches!(words.next(), Some("to" | "for"));
    if chord && points && !pointer.contains('\n') {
        said.trim_end()
    } else {
        message
    }
}

/// Text a hook wrote, without the escape codes that colour a terminal.
fn unescaped(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
            continue;
        }
        match chars.next() {
            // A control sequence ends at its final byte.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&c) {
                        break;
                    }
                }
            }
            // An operating system command ends at a bell or at ESC \.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' {
                        break;
                    }
                    if c == '\x1b' {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    plain
}

/// What a notice shows of what a hook said: its first few lines that hold
/// anything, at most [`HOOK_SAID_KEEP`] bytes, marked when there was more.
fn hook_shown(said: &str) -> String {
    let mut lines = said
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty());
    let mut shown = lines
        .by_ref()
        .take(HOOK_SAID_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    let more = lines.next().is_some();
    if crate::integrated::cut(&mut shown, HOOK_SAID_KEEP) || more {
        shown.push('…');
    }
    shown
}

pub(crate) fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect()
}

/// Where Claude Code says a command that is not its own comes from, in
/// brackets at the end of its description.
const SOURCES: &[&str] = &["project", "user", "claude.ai sync"];

/// How Claude Code names an MCP server's prompt in a message: this, the
/// server's name, two underscores and the prompt's name, each with what is
/// not a letter, a digit, an underscore or a dash made an underscore.
const MCP_PREFIX: &str = "mcp__";

/// What the Claude apps put before the name of a connector they add to an
/// account's MCP servers, which says nothing to a person.
const CONNECTOR_PREFIX: &str = "claude_ai_";

/// A tool's name as the window is given it: an MCP server's tool as
/// `mcp__<server>__<tool>`, the form Chord gives such a call of any
/// harness, with a connector's server named without the prefix the Claude
/// apps give it. A connector whose bare name is one Chord's own tool server
/// has gone by keeps the prefix, so the window never takes its tools for
/// Chord's. Any other name is Claude Code's own.
pub(crate) fn shown_tool(name: &str) -> String {
    let own = |server: &str| {
        [
            crate::adapter::SERVER_NAME,
            crate::migrate::OLD_SERVER,
            crate::migrate::OLD_SERVER_KEY,
        ]
        .iter()
        .any(|own| server.eq_ignore_ascii_case(own))
    };
    match name.strip_prefix(MCP_PREFIX) {
        Some(rest) => match rest.strip_prefix(CONNECTOR_PREFIX) {
            Some(bare)
                if bare
                    .split_once("__")
                    .is_some_and(|(server, _)| !server.is_empty() && !own(server)) =>
            {
                format!("{MCP_PREFIX}{bare}")
            }
            _ => name.to_string(),
        },
        None => name.to_string(),
    }
}

/// What Claude Code lists after an MCP server's prompt, whose listed name
/// is the server's and the prompt's joined by a colon.
const MCP_SUFFIX: &str = " (MCP)";

fn mcp_part(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The slash commands and skills as the agent lists them, with where each
/// comes from taken out of its description: a plugin's name in brackets
/// before it, or one of [`SOURCES`] after it. An MCP server's prompt takes
/// the name a message gives it, with the server as its source. One whose
/// name begins with an underscore is the agent's own business, and one
/// whose name holds a space cannot be typed, so both are left out. Of two
/// by one name, the agent's own is kept, or else the first. The other names
/// the agent takes as a command are kept with it, by the same rules.
fn listed_commands(value: &Value) -> Vec<CommandInfo> {
    let mut kept: Vec<CommandInfo> = Vec::new();
    for command in value.as_array().into_iter().flatten() {
        let Some(info) = listed_command(command) else {
            continue;
        };
        match kept.iter_mut().find(|known| known.name == info.name) {
            Some(known) if info.builtin && !known.builtin => *known = info,
            Some(_) => {}
            None => kept.push(info),
        }
    }
    kept
}

fn listed_command(command: &Value) -> Option<CommandInfo> {
    let listed = command["name"].as_str()?.trim();
    let mut source = None;
    let name = match listed
        .strip_suffix(MCP_SUFFIX)
        .and_then(|prompt| prompt.split_once(':'))
    {
        Some((server, prompt)) => {
            source = Some(server.trim().to_string());
            format!(
                "{MCP_PREFIX}{}__{}",
                mcp_part(server.trim()),
                mcp_part(prompt.trim())
            )
        }
        None => listed.to_string(),
    };
    if name.is_empty() || name.starts_with('_') || name.contains(char::is_whitespace) {
        return None;
    }
    let mut description = command["description"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_string();
    if let Some((plugin, _)) = name.split_once(':') {
        if let Some(rest) = description.strip_prefix(&format!("({plugin})")) {
            description = rest.trim_start().to_string();
            source = Some(plugin.to_string());
        }
    }
    for known in SOURCES {
        if let Some(rest) = description.strip_suffix(&format!("({known})")) {
            description = rest.trim_end().to_string();
            source.get_or_insert_with(|| known.to_string());
            break;
        }
    }
    let mut aliases: Vec<String> = Vec::new();
    for alias in command["aliases"].as_array().into_iter().flatten() {
        let Some(alias) = alias.as_str().map(str::trim) else {
            continue;
        };
        if alias.is_empty()
            || alias.starts_with('_')
            || alias.contains(char::is_whitespace)
            || alias == name
            || aliases.iter().any(|known| known == alias)
        {
            continue;
        }
        aliases.push(alias.to_string());
    }
    Some(CommandInfo {
        name,
        aliases,
        description: Some(description).filter(|d| !d.is_empty()),
        hint: text(&command["argumentHint"]).filter(|h| !h.trim().is_empty()),
        skill: false,
        builtin: command["builtin"] == true,
        source,
    })
}

/// The tokens the model read: the agent counts those it read from its
/// cache and those it wrote to it apart from the rest.
fn read_tokens(value: &Value) -> u64 {
    [
        "input_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
    ]
    .iter()
    .filter_map(|key| value[key].as_u64())
    .sum()
}

fn usage(value: &Value) -> Option<Usage> {
    value.is_object().then(|| Usage {
        input_tokens: read_tokens(value),
        cached_tokens: value["cache_read_input_tokens"].as_u64().unwrap_or(0),
        output_tokens: value["output_tokens"].as_u64().unwrap_or(0),
        reasoning_tokens: value["output_tokens_details"]["thinking_tokens"]
            .as_u64()
            .unwrap_or(0),
    })
}

/// What sort of tool the agent's tool of this name is.
pub(crate) fn tool_kind(name: &str) -> ToolKind {
    match name {
        "Bash" | "BashOutput" | "KillShell" | "KillBash" | "PowerShell" => ToolKind::Command,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => ToolKind::Edit,
        "Read" | "NotebookRead" => ToolKind::Read,
        "Grep" | "Glob" | "LS" => ToolKind::Search,
        "WebFetch" | "WebSearch" => ToolKind::Web,
        "Agent" | "Task" => ToolKind::Agent,
        name if name.starts_with("mcp__") => ToolKind::Mcp,
        _ => ToolKind::Other,
    }
}

/// The files a tool changed, from the structured result the agent gives
/// beside the plain one: a new file with its content, or an edit with its
/// patch.
pub(crate) fn file_changes(result: &Value) -> Vec<FileChange> {
    let Some(path) = result["filePath"].as_str() else {
        return vec![];
    };
    let created = result["type"] == "create";
    let hunks = result["structuredPatch"].as_array();
    if !created && hunks.is_none() {
        return vec![];
    }
    let hunks = hunks
        .into_iter()
        .flatten()
        .filter_map(|hunk| {
            Some(Hunk {
                old_start: hunk["oldStart"].as_u64()?,
                old_lines: hunk["oldLines"].as_u64()?,
                new_start: hunk["newStart"].as_u64()?,
                new_lines: hunk["newLines"].as_u64()?,
                lines: strings(&hunk["lines"]),
            })
        })
        .collect();
    vec![FileChange {
        path: path.to_string(),
        kind: if created {
            ChangeKind::Create
        } else {
            ChangeKind::Update
        },
        to: None,
        hunks,
        content: created.then(|| text(&result["content"])).flatten(),
        truncated: false,
    }]
}

/// The steps of the agent's list, from the list tool's input.
pub(crate) fn steps(input: &Value) -> Vec<PlanStep> {
    input["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|todo| {
            Some(PlanStep {
                text: todo["content"].as_str()?.to_string(),
                status: match todo["status"].as_str() {
                    Some("in_progress") => StepStatus::Active,
                    Some("completed") => StepStatus::Done,
                    _ => StepStatus::Pending,
                },
            })
        })
        .collect()
}

/// The questions the question tool asks, from its input.
fn questions(input: &Value) -> Vec<Question> {
    input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|question| {
            Some(Question {
                header: text(&question["header"]),
                question: question["question"].as_str()?.to_string(),
                options: question["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|option| {
                        Some(QuestionOption {
                            label: option["label"].as_str()?.to_string(),
                            description: text(&option["description"]),
                        })
                    })
                    .collect(),
                multiple: question["multiSelect"].as_bool().unwrap_or(false),
                // The agent's question tool always takes words of the user's
                // own, asks for nothing secret and wants every answer.
                secret: false,
                other: true,
                optional: false,
            })
        })
        .collect()
}

/// The window one of the agent's names for a window stands for. The
/// windows of one model are not among them: their names say nothing of the
/// model the server shows.
fn window_kind(name: &str) -> Option<LimitKind> {
    match name {
        "five_hour" => Some(LimitKind::Session),
        "seven_day" => Some(LimitKind::Weekly),
        _ => None,
    }
}

/// The agent's name for a request the account's own usage limit refused:
/// a plan limit or a spend cap. No other refusal carries it, a throttle,
/// a capacity switch-off and an organization's policy among them.
const USAGE_LIMIT: &str = "usage_limit_reached";

/// The usage limit that refused the request an assistant line stands for:
/// the window used up, where it is one told apart here, and when it starts
/// over, where the agent says. None for a line that is no such refusal.
/// A refusal that names no window, one from the credits bought beyond the
/// plan, and one held until the next day by a daily cap name no window.
/// The stream names the fields in snake case and the transcript's entry
/// for the same line in camel case; either is read.
pub(crate) fn usage_limit(line: &Value) -> Option<(Option<LimitKind>, Option<u64>)> {
    let field = |snake: &str, camel: &str| {
        if line[snake].is_null() {
            line[camel].clone()
        } else {
            line[snake].clone()
        }
    };
    if line["error"] != "rate_limit" || field("api_error", "apiError") != USAGE_LIMIT {
        return None;
    }
    let params = field("api_error_params", "apiErrorParams");
    let info = &params["rate_limit_info"];
    if info["status"] != "rejected" {
        return None;
    }
    let capped = info["dailyCapPaused"] == true || info["isUsingOverage"] == true;
    let window = match info["rateLimitType"].as_str() {
        _ if capped => None,
        Some("five_hour") => Some(LimitKind::Session),
        Some("seven_day") => Some(LimitKind::Weekly),
        Some(name) if name.starts_with("seven_day_") => Some(LimitKind::WeeklyScoped),
        _ => None,
    };
    Some((window, info["resetsAt"].as_u64()))
}

/// The plan and the windows of a reply to a read of the usage, from the
/// server's own rows of limits, kept as an event may carry them. A row of a
/// kind not known here, or of one model with no model named, is left out.
/// None for a reply with no rows.
pub(crate) fn usage_limits(body: &Value) -> Option<(Option<String>, Vec<LimitWindow>)> {
    let rows = body["rate_limits"]["limits"].as_array()?;
    let windows = rows.iter().filter_map(|row| {
        let (kind, model) = match row["kind"].as_str()? {
            "session" => (LimitKind::Session, None),
            "weekly_all" => (LimitKind::Weekly, None),
            "weekly_scoped" => (
                LimitKind::WeeklyScoped,
                Some(text(&row["scope"]["model"]["display_name"])?),
            ),
            _ => return None,
        };
        Some(LimitWindow {
            kind,
            model,
            percent: percent(row["percent"].as_f64()?)?,
            resets_at: moment(&row["resets_at"]),
            severity: match row["severity"].as_str() {
                Some("normal") => Some(LimitSeverity::Normal),
                // The server reads a window as critical close to its end
                // as well as past it; only the percent says which.
                Some("warning" | "critical") => Some(LimitSeverity::Warning),
                _ => None,
            },
        })
    });
    Some((text(&body["subscription_type"]), kept_windows(windows)))
}

/// Seconds since the epoch of a time the agent gave: a number of them, or
/// an ISO 8601 time with its offset, such as `2030-01-02T03:04:05.5+00:00`.
/// Text that is not ASCII, or a year past 9999, is no time.
fn moment(value: &Value) -> Option<u64> {
    if let Some(seconds) = value.as_u64() {
        return Some(seconds);
    }
    let text = value.as_str().filter(|text| text.is_ascii())?;
    let (date, time) = text.split_once(['T', 't', ' '])?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: i64 = date.next()?.parse().ok()?;
    let day: i64 = date.next()?.parse().ok()?;
    if date.next().is_some()
        || !(0..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }
    let (clock, offset) = match time.strip_suffix(['Z', 'z']) {
        Some(clock) => (clock, 0),
        None => {
            let at = time.rfind(['+', '-'])?;
            let (clock, zone) = time.split_at(at);
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let zone = &zone[1..];
            let (hours, minutes) = match zone.split_once(':') {
                Some(parts) => parts,
                None if zone.len() == 4 => zone.split_at(2),
                None => (zone, "0"),
            };
            let hours: i64 = hours.parse().ok()?;
            let minutes: i64 = minutes.parse().ok()?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            (clock, sign * (hours * 3600 + minutes * 60))
        }
    };
    let mut clock = clock.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second = clock.next().unwrap_or("0");
    let second: i64 = second.split('.').next()?.parse().ok()?;
    if clock.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Days from 1970-01-01 to the date, by the proleptic Gregorian
    // calendar, counting years from March so the leap day falls last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset;
    u64::try_from(seconds).ok()
}

/// Whether the account the agent reported at the start has no way to sign
/// in: no token, no key, and the agent's own API to reach.
fn signed_out(account: &Value) -> bool {
    account["tokenSource"] == "none"
        && account.get("apiKeySource").is_none()
        && account["apiProvider"] == "firstParty"
}

const NOT_LOGGED_IN: &str =
    "This account is not signed in to Claude Code. Run claude auth login in a terminal to sign in.";

/// Claude Code labels a flattened resource with its server and URI. Only
/// restore one whose label agrees with the result metadata.
fn claude_result(name: &str, raw: &Value, content: &Value) -> Value {
    if !crate::mcp_apps::fits(raw, 512 * 1024) || !crate::mcp_apps::fits(content, 512 * 1024) {
        return Value::Null;
    }
    let mut result = if raw.is_object() {
        raw.clone()
    } else {
        json!({})
    };
    if !result["content"].is_array() {
        result["content"] = if content.is_string() {
            json!([{"type":"text","text":content}])
        } else {
            content.clone()
        };
    }
    if let (Some((server, _)), Some(uri)) = (
        name.strip_prefix("mcp__").and_then(|n| n.split_once("__")),
        result["_meta"]["ui"]["resourceUri"]
            .as_str()
            .filter(|s| crate::mcp_apps::valid_uri(s))
            .map(str::to_owned),
    ) {
        let prefix = format!("[Resource from {server} at {uri}] ");
        if let Some(blocks) = result["content"].as_array_mut() {
            for block in blocks {
                if block["type"] == "text" {
                    if let Some(text) = block["text"].as_str().and_then(|s| s.strip_prefix(&prefix))
                    {
                        *block = json!({"type":"resource","resource":{"mimeType":crate::mcp_apps::MIME,"uri":uri,"text":text}});
                    }
                }
            }
        }
    }
    result
}

impl Stream {
    fn new(
        registry: &crate::adapter::Registry,
        session: &str,
        model: Option<&str>,
        mode: Option<&str>,
        effort: Option<&str>,
    ) -> Self {
        Self {
            lists: Default::default(),
            registry: registry.clone(),
            session: session.to_string(),
            model: model.map(str::to_string),
            mode: mode.map(str::to_string),
            asked_mode: mode.map(str::to_string),
            effort: effort.map(str::to_string),
            reads_only: false,
            wrap_up_at: None,
            wrap_up_told: false,
            attached: false,
            run: None,
            stood: None,
            home: None,
            refused: None,
            last_answer: None,
            stop_said: StopSaid::default(),
            goal_commands: HashMap::new(),
            answering: None,
            setting: 0,
            sentinels: 0,
            rereads: 0,
            objective: None,
            records_at: None,
            records: None,
            models: Vec::new(),
            introduced: None,
            listed: Vec::new(),
            skills: None,
            typeable: None,
            terminal_only: Vec::new(),
            commands_told: Vec::new(),
            settings_known: false,
            settings_due: false,
            ready: false,
            next: 0,
            sent: HashMap::new(),
            asked: HashMap::new(),
            questions: HashMap::new(),
            streaming: HashMap::new(),
            replies: Replies::default(),
            open: HashMap::new(),
            closed: HashMap::new(),
            mcp_inputs: Default::default(),
            embedded: Default::default(),
            calls: HashMap::new(),
            tasks: HashMap::new(),
            lost: HashSet::new(),
            quiet: HashSet::new(),
            offered: HashSet::new(),
            batch: None,
            hushed: false,
            turn: false,
            starting: Vec::new(),
            ours: HashSet::new(),
            taken: HashSet::new(),
            withdrawing: HashSet::new(),
            sends_now: false,
            says_unanswered: false,
            interrupting: false,
            line_due: false,
            told: false,
            minted: 0,
            skipped_tail: Vec::new(),
            skipped_calls: Vec::new(),
            context: (None, None),
            context_told: (None, None),
            signed_out: false,
            plan: None,
            windows: Vec::new(),
            usage_asked: None,
            read_at: None,
        }
    }

    fn request(&mut self, sent: Sent, request: Value) -> (String, String) {
        self.next += 1;
        let id = format!("wb-{}", self.next);
        self.sent.insert(id.clone(), sent);
        let line = json!({ "type": "control_request", "request_id": id, "request": request });
        (line.to_string(), id)
    }

    /// The efforts the model now on takes.
    fn efforts(&self) -> Vec<String> {
        let Some(model) = &self.model else {
            return vec![];
        };
        self.models
            .iter()
            .find(|info| &info.value == model || info.resolved.as_ref() == Some(model))
            .map(|info| info.efforts.clone())
            .unwrap_or_default()
    }

    /// Takes a model, a mode or an effort as the agent now reports it, and
    /// says so when any changed.
    fn configure(
        &mut self,
        model: Option<String>,
        mode: Option<String>,
        effort: Option<String>,
        out: &mut Reading,
    ) {
        let mut changed = false;
        for (now, new) in [
            (&mut self.model, model),
            (&mut self.mode, mode),
            (&mut self.effort, effort),
        ] {
            if new.is_some() && new != *now {
                *now = new;
                changed = true;
            }
        }
        if changed && self.ready {
            out.events.push(Event::Configured {
                model: self.model.clone(),
                mode: self.mode.clone(),
                effort: self.effort.clone(),
                efforts: self.efforts(),
            });
        }
    }

    /// The commands and skills as now known: which are skills by the last
    /// turn's word, or until one has said, those that are not the agent's
    /// own; without those that work only in its own terminal, nor an MCP
    /// server's prompt that the last turn's start did not name. A prompt is
    /// never a skill.
    fn commands(&self) -> Vec<CommandInfo> {
        self.listed
            .iter()
            .filter(|command| !self.terminal_only.contains(&command.name))
            .filter(|command| {
                !command.name.starts_with(MCP_PREFIX)
                    || self
                        .typeable
                        .as_ref()
                        .is_none_or(|names| names.contains(&command.name))
            })
            .map(|command| CommandInfo {
                skill: match &self.skills {
                    _ if command.name.starts_with(MCP_PREFIX) => false,
                    // A skill of the user's synced from elsewhere is listed
                    // under a plugin's prefix there, and without it here.
                    Some(skills) => skills.iter().any(|skill| {
                        *skill == command.name
                            || (!command.builtin
                                && skill
                                    .rsplit_once(':')
                                    .is_some_and(|(_, name)| name == command.name))
                    }),
                    None => !command.builtin,
                },
                ..command.clone()
            })
            .collect()
    }

    /// Tells the commands, once the agent is ready, when they changed.
    fn tell_commands(&mut self, out: &mut Reading) {
        if !self.ready {
            return;
        }
        let commands = self.commands();
        if commands != self.commands_told {
            self.commands_told = commands.clone();
            out.events.push(Event::Commands { commands });
        }
    }

    /// Says the agent is ready, once it has said both what it is and what
    /// it runs on.
    fn introduce(&mut self, out: &mut Reading) {
        if self.ready || !self.settings_known {
            return;
        }
        let Some(body) = self.introduced.take() else {
            return;
        };
        self.models = body["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|model| {
                Some(ModelInfo {
                    value: model["value"].as_str()?.to_string(),
                    name: text(&model["displayName"]),
                    description: text(&model["description"]),
                    efforts: strings(&model["supportedEffortLevels"]),
                    effort_descriptions: Default::default(),
                    resolved: text(&model["resolvedModel"]),
                    is_default: false,
                })
            })
            .collect();
        if let Some(mode) = text(&body["current_permission_mode"]) {
            self.mode = Some(mode);
        }
        self.ready = true;
        out.events.push(Event::Ready {
            session_id: self.session.clone(),
            model: self.model.clone(),
            mode: self.mode.clone(),
            effort: self.effort.clone(),
            version: text(&body["claude_code_version"]),
            models: self.models.clone(),
            modes: CLAUDE_CODE_HARNESS
                .startable_modes()
                .map(ModeInfo::from)
                .collect(),
            efforts: self.efforts(),
            commands: {
                self.listed = listed_commands(&body["commands"]);
                self.commands_told = self.commands();
                self.commands_told.clone()
            },
            default_model: None,
        });
        self.tell_goal_held(out);
        if signed_out(&body["account"]) {
            self.signed_out = true;
            out.events.push(Event::Error {
                kind: ErrorKind::NotLoggedIn,
                message: NOT_LOGGED_IN.to_string(),
            });
        }
        // A mode the agent cannot run in here, such as auto on a model or
        // an account that has none, starts it in another of its own
        // choosing, which is said rather than passed over.
        if let (Some(asked), Some(mode)) = (&self.asked_mode, &self.mode) {
            if asked != mode {
                out.events.push(Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: format!(
                        "{} mode is not available here, so the session runs in {} mode.",
                        mode_name(asked),
                        mode_name(mode)
                    ),
                });
            }
        }
        self.ask_usage(out);
    }

    /// A send now by a bare interrupt, which stops the turn like any other.
    fn stop(&mut self, held: bool) -> Sending {
        // An interrupt with no turn running ends nothing, so the next
        // failure is not taken for one.
        self.interrupting = self.turn;
        let sent = Sent::SendNow { plain: true, held };
        let (line, key) = self.request(sent, json!({ "subtype": "interrupt" }));
        Sending::Request { line, key }
    }

    /// Asks the agent for the account's limits, once it is ready and then
    /// after a turn once the last read is old enough. The agent answers its
    /// control requests one at a time, and a read can take it seconds, with
    /// whatever the window sends next waiting behind it, so none is asked
    /// while a message waits for the agent to take it.
    fn ask_usage(&mut self, out: &mut Reading) {
        if self.signed_out || !limits_due(self.usage_asked) {
            return;
        }
        if self
            .ours
            .iter()
            .any(|message| !self.taken.contains(message))
        {
            return;
        }
        self.usage_asked = Some(Instant::now());
        // The behaviours a full read adds come from a scan of the past
        // week's transcripts, which the limits do not need.
        let (line, _) = self.request(
            Sent::Usage,
            json!({ "subtype": "get_usage", "skip_behaviors": true }),
        );
        out.writes.push(line);
    }

    /// Reads the settings again after a turn that ran a command, which says
    /// nothing on the stream of a model or an effort it set.
    fn ask_settings(&mut self, out: &mut Reading) {
        if !self.ready || !std::mem::take(&mut self.settings_due) {
            return;
        }
        let (line, _) = self.request(Sent::Settings, json!({ "subtype": "get_settings" }));
        out.writes.push(line);
    }

    /// The limits as they now stand, the last figure of them taken at
    /// `taken_at`.
    fn limits(&self, taken_at: u64) -> Event {
        Event::Limits {
            agent: AGENT.to_string(),
            plan: self.plan.clone(),
            windows: self.windows.clone(),
            read_at: self.read_at,
            taken_at,
        }
    }

    /// What the agent says of the limits as each response of the model
    /// comes: the window that limits it now, and every window at once where
    /// it gives them all, each as a fraction used. Told when it changes what
    /// was told before. A window of one model is left out, since only a
    /// read names the model as the server does.
    fn rate_limited(&mut self, info: &Value, out: &mut Reading) {
        let mut changed = false;
        if let Some(kind) = info["rateLimitType"].as_str().and_then(window_kind) {
            changed |= self.window(
                kind,
                &info["utilization"],
                &info["resetsAt"],
                &info["status"],
            );
        }
        for (name, window) in info["unifiedWindows"].as_object().into_iter().flatten() {
            if let Some(kind) = window_kind(name) {
                changed |= self.window(
                    kind,
                    &window["utilization"],
                    &window["resetsAt"],
                    &window["status"],
                );
            }
        }
        if changed {
            out.events.push(self.limits(now_seconds()));
        }
    }

    /// Takes one window as a response reported it, and says whether that
    /// changed it. What the response leaves out stays as it was.
    fn window(
        &mut self,
        kind: LimitKind,
        utilization: &Value,
        resets_at: &Value,
        status: &Value,
    ) -> bool {
        let Some(used) = utilization.as_f64().and_then(|used| percent(used * 100.0)) else {
            return false;
        };
        let at = self
            .windows
            .iter()
            .position(|window| window.kind == kind && window.model.is_none());
        let mut window = match at {
            Some(at) => self.windows[at].clone(),
            None => LimitWindow {
                kind,
                model: None,
                percent: used,
                resets_at: None,
                severity: None,
            },
        };
        window.percent = used;
        if let Some(resets_at) = resets_at.as_u64() {
            window.resets_at = Some(resets_at);
        }
        if let Some(severity) = match status.as_str() {
            Some("allowed") => Some(LimitSeverity::Normal),
            Some("allowed_warning") => Some(LimitSeverity::Warning),
            Some("rejected") => Some(LimitSeverity::Reached),
            _ => None,
        } {
            window.severity = Some(severity);
        }
        match at {
            Some(at) if self.windows[at] == window => false,
            Some(at) => {
                self.windows[at] = window;
                true
            }
            None => {
                self.windows.push(window);
                self.windows.sort_by_key(|window| window.kind);
                true
            }
        }
    }

    /// The agent began a turn of the main conversation, if one is not
    /// running yet: the messages it took since the last one are what it
    /// answers. The run it leads is read here as its first turn begins:
    /// Claude Code asks this side's hook before every tool, so none runs
    /// until this is done.
    fn begin(&mut self, out: &mut Reading) {
        if self.turn {
            return;
        }
        self.turn = true;
        self.replies.after_user = false;
        if let Some((home, token)) = &self.run {
            crate::run::turn_began(home, token);
        }
        self.interrupting = false;
        out.events.push(Event::TurnStarted {
            messages: std::mem::take(&mut self.starting),
        });
    }

    /// The agent says it took a message of ours: into the turn running, or
    /// for the turn about to start.
    fn took(&mut self, message: &str, out: &mut Reading) {
        if !self.ours.contains(message) || !self.taken.insert(message.to_string()) {
            return;
        }
        if self.turn {
            self.replies.after_user = true;
            out.events
                .push(Event::message(message, MessageState::Taken, None));
        } else {
            self.starting.push(message.to_string());
        }
    }

    /// The agent is done with a message of ours.
    fn done_with(&mut self, message: &str, out: &mut Reading, dropped: bool) {
        self.goal_commands.remove(message);
        if !self.ours.remove(message) {
            return;
        }
        let withdrawn = self.withdrawing.remove(message);
        if !self.taken.remove(message) && dropped {
            self.starting.retain(|m| m != message);
            out.events.push(if withdrawn {
                Event::message(message, MessageState::Withdrawn, None)
            } else {
                Event::message(
                    message,
                    MessageState::Dropped,
                    Some("the agent cancelled the message".into()),
                )
            });
        }
    }

    /// The id of a whole block that arrived after streaming: the first
    /// streamed block of its kind in the same message not yet matched, or
    /// a fresh one for a block that was never streamed.
    fn block_id(&mut self, message: &str, kind: Kind) -> String {
        if let Some(closed) = self.closed.get_mut(message) {
            if let Some(at) = closed.iter().position(|(k, _)| *k == kind) {
                let (_, id) = closed.remove(at).expect("position is in range");
                if closed.is_empty() {
                    self.closed.remove(message);
                }
                return id;
            }
        }
        let open = self
            .open
            .iter()
            .filter(|((m, _), (k, _))| m == message && *k == kind)
            .map(|((_, index), _)| *index)
            .min();
        if let Some(index) = open {
            let (_, id) = self
                .open
                .remove(&(message.to_string(), index))
                .expect("found above");
            return id;
        }
        self.minted += 1;
        format!("{message}#whole-{}", self.minted)
    }

    fn tool_started(&mut self, call: &str, name: &str, parent: &Option<String>, out: &mut Reading) {
        self.calls.insert(call.to_string(), parent.clone());
        out.events.push(Event::ToolStarted {
            call: call.to_string(),
            parent: parent.clone(),
            name: shown_tool(name),
            kind: tool_kind(name),
        });
    }

    fn stream_event(&mut self, event: &Value, parent: Option<String>, out: &mut Reading) {
        if parent.is_none() {
            self.begin(out);
        }
        match event["type"].as_str() {
            Some("message_start") => {
                if parent.is_none() {
                    self.last_answer = None;
                }
                if let Some(id) = event["message"]["id"].as_str() {
                    self.streaming.insert(parent, id.to_string());
                }
            }
            Some("message_delta") if parent.is_none() => {
                out.refuse_offers |= !normal_stop(&event["delta"]["stop_reason"]);
                if let Some(answer) = &mut self.last_answer {
                    answer.ended = event["delta"]["stop_reason"] == "end_turn";
                }
            }
            Some("content_block_start") => {
                let Some(index) = event["index"].as_u64() else {
                    return;
                };
                let message = self.streaming.get(&parent).cloned().unwrap_or_default();
                let block = &event["content_block"];
                let (kind, id) = match block["type"].as_str() {
                    Some("text") => (Kind::Text, format!("{message}#{index}")),
                    Some("thinking") => (Kind::Thinking, format!("{message}#{index}")),
                    Some("tool_use") => {
                        let Some(call) = block["id"].as_str() else {
                            return;
                        };
                        let name = block["name"].as_str().unwrap_or_default();
                        self.tool_started(call, name, &parent, out);
                        (Kind::Tool, call.to_string())
                    }
                    _ => return,
                };
                self.open.insert((message, index), (kind, id));
            }
            Some("content_block_delta") => {
                let Some(index) = event["index"].as_u64() else {
                    return;
                };
                let message = self.streaming.get(&parent).cloned().unwrap_or_default();
                let paired = self.replies.paired(&message, &parent, Some(index));
                let Some((_, id)) = self.open.get(&(message, index)) else {
                    return;
                };
                let id = id.clone();
                let delta = &event["delta"];
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        if let Some(text) = delta["text"].as_str().filter(|t| !t.is_empty()) {
                            out.events.push(Event::Text {
                                complete_reply: false,
                                may_offer_command: false,
                                block: id,
                                parent,
                                text: text.to_string(),
                                done: false,
                            });
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(text) = delta["thinking"].as_str().filter(|t| !t.is_empty()) {
                            if paired {
                                out.events.push(Event::Text {
                                    complete_reply: false,
                                    may_offer_command: false,
                                    block: id,
                                    parent,
                                    text: text.to_string(),
                                    done: false,
                                });
                                return;
                            }
                            out.events.push(Event::Thinking {
                                block: id,
                                parent,
                                text: text.to_string(),
                                done: false,
                            });
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(json) = delta["partial_json"].as_str().filter(|t| !t.is_empty())
                        {
                            out.events.push(Event::ToolInput {
                                call: id,
                                parent,
                                delta: Some(json.to_string()),
                                input: None,
                                truncated: false,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                let Some(index) = event["index"].as_u64() else {
                    return;
                };
                let message = self.streaming.get(&parent).cloned().unwrap_or_default();
                if let Some((kind, id)) = self.open.remove(&(message.clone(), index)) {
                    if kind != Kind::Tool {
                        self.closed
                            .entry(message)
                            .or_default()
                            .push_back((kind, id));
                    }
                }
            }
            _ => {}
        }
    }

    fn assistant(&mut self, line: &Value, parent: Option<String>, out: &mut Reading) {
        if parent.is_none() {
            self.begin(out);
        }
        let message = &line["message"];
        let id = message["id"].as_str().unwrap_or_default().to_string();
        if parent.is_none() && message["usage"].is_object() {
            let usage = &message["usage"];
            self.context.0 =
                Some(read_tokens(usage) + usage["output_tokens"].as_u64().unwrap_or(0));
        }
        if parent.is_none() {
            out.refuse_offers |= !normal_stop(&message["stop_reason"]);
            self.refused = usage_limit(line);
            let ended = message["stop_reason"] == "end_turn";
            let streaming =
                message["stop_reason"].is_null() && self.streaming.get(&None) == Some(&id);
            self.last_answer = ((ended || streaming)
                && message["model"] != SYNTHETIC_MODEL
                && line["error"].is_null()
                && line["is_error"] != true
                && line["api_error"].is_null()
                && line["apiError"].is_null()
                && line["is_api_error_message"] != true
                && line["isApiErrorMessage"] != true)
                .then(|| text_of(&message["content"]))
                .filter(|text| !text.trim().is_empty())
                .map(|text| Answer { text, ended });
        }
        if parent.is_none() && message["model"] == SYNTHETIC_MODEL {
            if let Some((said, command)) = self.goal_answer(&text_of(&message["content"])) {
                if matches!(said, GoalSaid::Set { .. }) {
                    self.setting += 1;
                }
                out.events.push(Event::Goal {
                    said,
                    command: Some(command),
                    setting: Some(self.setting),
                });
                return;
            }
        }
        if let Some(error) = line["error"].as_str() {
            let said = text_of(&message["content"]);
            let (kind, message) = if error == "authentication_failed" {
                (ErrorKind::NotLoggedIn, NOT_LOGGED_IN.to_string())
            } else if said.is_empty() {
                (ErrorKind::Agent, error.to_string())
            } else {
                (ErrorKind::Agent, said)
            };
            out.events.push(Event::Error { kind, message });
        }
        for block in message["content"].as_array().into_iter().flatten() {
            let reply =
                self.replies
                    .observe(message, &parent, line["apiBlockIndex"].as_u64(), block);
            match block["type"].as_str() {
                Some("text") => {
                    let block_id = self.block_id(&id, Kind::Text);
                    out.events.push(Event::Text {
                        complete_reply: !message["stop_reason"].is_null(),
                        may_offer_command: model_reply(line)
                            && !crate::integrated::error_reply(block),
                        block: block_id,
                        parent: parent.clone(),
                        text: block["text"].as_str().unwrap_or_default().to_string(),
                        done: true,
                    });
                }
                Some("thinking") => {
                    let thinking = block["thinking"].as_str().unwrap_or_default();
                    let block_id = self.block_id(&id, Kind::Thinking);
                    if thinking.trim().is_empty() {
                        continue;
                    }
                    if reply {
                        out.events.push(Event::Text {
                            complete_reply: false,
                            may_offer_command: false,
                            block: block_id,
                            parent: parent.clone(),
                            text: thinking.to_string(),
                            done: true,
                        });
                    } else {
                        out.events.push(Event::Thinking {
                            block: block_id,
                            parent: parent.clone(),
                            text: thinking.to_string(),
                            done: true,
                        });
                    }
                }
                Some("tool_use") => {
                    let Some(call) = block["id"].as_str() else {
                        continue;
                    };
                    let name = block["name"].as_str().unwrap_or_default();
                    if !self.calls.contains_key(call) {
                        self.tool_started(call, name, &parent, out);
                    }
                    out.events.push(Event::ToolInput {
                        call: call.to_string(),
                        parent: parent.clone(),
                        delta: None,
                        input: Some(block["input"].clone()),
                        truncated: false,
                    });
                    if parent.is_none()
                        && name.starts_with("mcp__")
                        && crate::mcp_apps::fits(
                            &block["input"],
                            (384usize * 1024).saturating_sub(name.len() + call.len()),
                        )
                    {
                        if self.mcp_inputs.len() >= 16 {
                            self.mcp_inputs.pop_front();
                        }
                        self.mcp_inputs.push_back((
                            call.into(),
                            name.into(),
                            block["input"].clone(),
                        ));
                    }
                    self.lists
                        .input(parent.as_deref(), call, name, &block["input"]);
                    if name == TODO_TOOL {
                        out.events.push(Event::Plan {
                            call: Some(call.to_string()),
                            parent: parent.clone(),
                            text: None,
                            steps: steps(&block["input"]),
                        });
                    }
                }
                _ => {}
            }
        }
    }

    fn user(&mut self, line: &Value, parent: Option<String>, out: &mut Reading) {
        // The user's own message, sent back with the id it went with.
        if line["isReplay"] == true && parent.is_none() {
            if let Some(uuid) = line["uuid"].as_str() {
                self.took(uuid, out);
            }
            if text_of(&line["message"]["content"])
                .trim_start()
                .starts_with("<command-name>")
            {
                self.settings_due = true;
            }
        }
        let results: Vec<&Value> = line["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_result")
            .collect();
        // The structured result is the line's, so it belongs to its only
        // tool result.
        let single = results.len() == 1;
        for block in results {
            let Some(call) = block["tool_use_id"].as_str() else {
                continue;
            };
            self.calls.remove(call);
            let result = if single {
                &line["tool_use_result"]
            } else {
                &Value::Null
            };
            if let Some(plan) = self.lists.result(call, result, block) {
                out.events.push(plan);
            }
            out.events.push(Event::ToolFinished {
                call: call.to_string(),
                parent: parent.clone(),
                output: text_of(&block["content"]),
                error: block["is_error"].as_bool().unwrap_or(false),
                truncated: false,
                changes: if single {
                    file_changes(&line["tool_use_result"])
                } else {
                    vec![]
                },
            });
            if let Some(at) = self.mcp_inputs.iter().position(|(id, _, _)| id == call) {
                let (_, name, input) = self.mcp_inputs.remove(at).unwrap();
                if parent.is_none() && block["is_error"] != true {
                    let raw = if single {
                        &line["tool_use_result"]
                    } else {
                        &Value::Null
                    };
                    let result = claude_result(&name, raw, &block["content"]);
                    if let Some((server, tool)) = name
                        .strip_prefix(MCP_PREFIX)
                        .and_then(|n| n.split_once("__"))
                    {
                        out.events.extend(self.embedded.capture(
                            call,
                            crate::mcp_apps::Source::Server(server, tool),
                            self.attached,
                            &input,
                            &result,
                        ));
                    }
                }
            }
        }
        self.fed(line, parent.as_deref(), out);
    }

    /// What the agent's own answer `said` says of the goal, with the
    /// message of the command it answers, where it answers the goal
    /// command it runs.
    fn goal_answer(&mut self, said: &str) -> Option<(GoalSaid, String)> {
        let (message, args) = self.answering.take()?;
        match crate::claude_goals::answered(&args, said) {
            Some(said) => {
                self.heard(&said);
                Some((said, message))
            }
            None => {
                self.answering = Some((message, args));
                None
            }
        }
    }

    /// Keeps the goal the agent holds as `said` says it.
    fn heard(&mut self, said: &GoalSaid) {
        match said {
            GoalSaid::Set { objective } | GoalSaid::NotMet { objective, .. } => {
                self.objective = Some(objective.clone());
            }
            GoalSaid::Cleared { .. } | GoalSaid::Met { .. } | GoalSaid::Failed { .. } => {
                self.objective = None;
            }
            GoalSaid::Refused { .. } | GoalSaid::Shown { .. } | GoalSaid::Holds { .. } => {}
        }
    }

    /// The goal's records the transcript gained since last read, opened
    /// once the session is known; None where it could not be read.
    fn goal_records(&mut self) -> Option<Vec<crate::claude_goals::Entry>> {
        if self.records.is_none() && !self.session.is_empty() {
            if let Some((dir, project)) = &self.records_at {
                self.records = Some(crate::claude_goals::Records::new(
                    dir.clone(),
                    project.clone(),
                    &self.session,
                ));
            }
        }
        match self.records.as_mut() {
            Some(records) => records.since(),
            None => Some(Vec::new()),
        }
    }

    /// Tells what the transcript holds of the goal as the session starts,
    /// its last setting and what became of it, which Chord's goal and the
    /// agent's are made to agree by, and whether this Claude Code has the
    /// goal command at all.
    fn tell_goal_held(&mut self, out: &mut Reading) {
        let takes =
            self.listed.is_empty() || self.listed.iter().any(|command| command.name == "goal");
        if self.records_at.is_none() && takes {
            return;
        }
        let records = if self.records_at.is_some() {
            self.goal_records()
        } else {
            None
        };
        let readable = records.is_some();
        let records = records.unwrap_or_default();
        self.sentinels += records
            .iter()
            .filter(|entry| {
                matches!(
                    entry,
                    crate::claude_goals::Entry::Said(GoalSaid::Set { .. }, _)
                )
            })
            .count() as u64;
        self.setting = self.sentinels;
        let held = crate::claude_goals::held(&records);
        match &held {
            Some(held) if held.ended.is_none() => self.objective = Some(held.objective.clone()),
            _ => self.objective = None,
        }
        out.events.push(Event::Goal {
            said: GoalSaid::Holds {
                held,
                readable,
                takes,
            },
            command: None,
            setting: Some(self.setting),
        });
    }

    /// Tells how the goal's checks ended, met or failed, which only the
    /// transcript records, each for the setting of the goal it ended.
    fn tell_goal_ended(&mut self, out: &mut Reading) {
        if self.records_at.is_none() {
            return;
        }
        for entry in self.goal_records().unwrap_or_default() {
            let crate::claude_goals::Entry::Said(said, _) = entry else {
                continue;
            };
            match said {
                GoalSaid::Set { .. } => self.sentinels += 1,
                GoalSaid::Met { .. } | GoalSaid::Failed { .. } => {
                    if self.sentinels == self.setting {
                        self.heard(&said);
                    }
                    out.events.push(Event::Goal {
                        said,
                        command: None,
                        setting: Some(self.sentinels),
                    });
                }
                _ => {}
            }
        }
    }

    /// How long after a turn's result the transcript is read again for a
    /// goal's end written after it, and how many times.
    const REREAD_AFTER: std::time::Duration = std::time::Duration::from_millis(400);
    const REREADS: u8 = 3;

    /// Reads the transcript again for the goal's end, as a turn's result
    /// asked, while the goal goes on and reads are left.
    fn reread(&mut self, out: &mut Reading) {
        if self.rereads == 0 {
            return;
        }
        self.tell_goal_ended(out);
        self.rereads = if self.objective.is_some() {
            self.rereads - 1
        } else {
            0
        };
        if self.rereads > 0 {
            out.again = Some(Self::REREAD_AFTER);
        }
    }

    /// Keeps what the Stop hooks said in sending the agent back to work,
    /// which comes as a message of the user's the agent made itself, less
    /// the workbench's own reason when its team hold was one of them.
    fn fed(&mut self, line: &Value, parent: Option<&str>, out: &mut Reading) {
        if line["isSynthetic"] != true || parent.is_some() {
            return;
        }
        let said = text_of(&line["message"]["content"]);
        let Some(said) = said.trim_start().strip_prefix(STOP_FEEDBACK) else {
            return;
        };
        let mut said = unescaped(said);
        // The goal's own check is a goal line, apart from what the other
        // hooks said.
        if let Some(objective) = self.objective.clone() {
            if let Some((reason, rest)) = crate::claude_goals::fed(&said, &objective) {
                out.events.push(Event::Goal {
                    said: GoalSaid::NotMet { objective, reason },
                    command: None,
                    setting: Some(self.setting),
                });
                if rest.is_empty() {
                    return;
                }
                said = rest;
            }
        }
        if let Some(hold) = &self.stop_said.held {
            said = said.replacen(&hold.told, "", 1);
            if said.trim().is_empty() {
                return;
            }
        }
        self.stop_said.hook = Some(HookSaid::Fed(said.trim().to_string()));
    }

    fn system(&mut self, line: &Value, out: &mut Reading) {
        match line["subtype"].as_str() {
            // Every turn opens with the agent describing itself.
            Some("init") => {
                if !self.turn && self.batch == Some(true) {
                    self.hushed = true;
                } else {
                    self.begin(out);
                }
                if let Some(capabilities) = line["capabilities"].as_array() {
                    self.sends_now = capabilities.iter().any(|c| c == SEND_NOW);
                    self.says_unanswered = capabilities.iter().any(|c| c == UNANSWERED);
                }
                self.configure(
                    text(&line["model"]),
                    text(&line["permissionMode"]),
                    None,
                    out,
                );
                // Only a turn's start says which commands are skills.
                if line["skills"].is_array() {
                    self.skills = Some(strings(&line["skills"]));
                }
                if line["slash_commands"].is_array() {
                    self.typeable = Some(strings(&line["slash_commands"]));
                }
                self.terminal_only = strings(&line["terminal_slash_commands"]);
                self.tell_commands(out);
            }
            // The user named the session, by its rename command.
            Some("session_title_changed") => {
                if let Some(title) = text(&line["title"])
                    .map(|title| crate::transcripts::tidy(&title))
                    .filter(|title| !title.is_empty())
                {
                    out.events.push(Event::Titled { title });
                }
            }
            Some("commands_changed") => {
                self.listed = listed_commands(&line["commands"]);
                self.tell_commands(out);
            }
            Some("status") => {
                if line["status"] == "compacting" {
                    self.begin(out);
                    out.events.push(Event::Compacting);
                }
                if line["compact_result"] == "failed" {
                    out.events.push(Event::CompactFailed {
                        error: text(&line["compact_error"]).filter(|e| !e.trim().is_empty()),
                    });
                }
                for message in strings(&line["user_message_uuids"]) {
                    self.took(&message, out);
                }
                self.configure(None, text(&line["permissionMode"]), None, out);
            }
            Some("compact_boundary") => {
                let meta = &line["compact_metadata"];
                out.events.push(Event::Compacted {
                    reason: match meta["trigger"].as_str() {
                        Some("manual") => Some(CompactReason::Asked),
                        Some("auto") => Some(CompactReason::Full),
                        _ => None,
                    },
                    tokens_before: meta["pre_tokens"].as_u64(),
                    tokens_after: meta["post_tokens"].as_u64(),
                });
                if let Some(after) = meta["post_tokens"].as_u64() {
                    self.context.0 = Some(after);
                    self.tell_context(out);
                }
            }
            Some("api_retry") => {
                let error = &line["error"];
                let message = text(&error["message"])
                    .or_else(|| text(error))
                    .or_else(|| {
                        line["error_status"]
                            .as_u64()
                            .map(|status| format!("the API answered {status}"))
                    })
                    .unwrap_or_else(|| "the API request failed".into());
                out.events.push(Event::Retrying {
                    message,
                    attempt: line["attempt"].as_u64(),
                    attempts: line["max_retries"].as_u64(),
                });
            }
            Some("task_started") => {
                let Some(task) = line["task_id"].as_str() else {
                    return;
                };
                let call = text(&line["tool_use_id"]);
                let background = line["is_backgrounded"].as_bool().unwrap_or(true);
                let kind = match line["task_type"].as_str() {
                    Some("local_agent" | "remote_agent") => TaskKind::Agent,
                    Some("local_bash") => TaskKind::Shell,
                    _ => TaskKind::Other,
                };
                let nested = line["parent_task_id"].is_string()
                    || call
                        .as_ref()
                        .and_then(|call| self.calls.get(call))
                        .is_some_and(Option::is_some);
                self.lost.remove(task);
                self.tasks.insert(
                    task.to_string(),
                    Task {
                        call: call.clone(),
                        kind,
                        background,
                        awaited: line["awaited"] == true,
                        nested,
                        unlisted: false,
                    },
                );
                out.events.push(Event::TaskStarted {
                    task: task.to_string(),
                    call,
                    kind,
                    description: text(&line["description"]),
                    prompt: text(&line["prompt"]),
                    background,
                    ambient: line["ambient"] == true || line["skip_transcript"] == true,
                    role: None,
                    nickname: None,
                    thread: None,
                });
            }
            Some("task_progress") => {
                let Some(task) = line["task_id"].as_str() else {
                    return;
                };
                out.events.push(Event::TaskProgress {
                    task: task.to_string(),
                    call: text(&line["tool_use_id"])
                        .or_else(|| self.tasks.get(task).and_then(|known| known.call.clone())),
                    tool: text(&line["last_tool_name"]),
                    description: text(&line["description"]),
                    role: None,
                    nickname: None,
                });
            }
            // What runs in the background, whole. It comes in no promised
            // order with the start and the end of each task, so a task it
            // leaves out is only marked: it is lost if that still holds,
            // with no word of how it ended, once the turn is over.
            Some("background_tasks_changed") => {
                let Some(listed) = line["tasks"].as_array() else {
                    return;
                };
                let listed: HashSet<&str> = listed
                    .iter()
                    .filter_map(|task| task["task_id"].as_str())
                    .collect();
                for (id, task) in &mut self.tasks {
                    task.unlisted = task.background && !listed.contains(id.as_str());
                }
            }
            Some("task_updated") => {
                let (Some(task), Some(background)) = (
                    line["task_id"].as_str(),
                    line["patch"]["is_backgrounded"].as_bool(),
                ) else {
                    return;
                };
                if let Some(task) = self.tasks.get_mut(task) {
                    task.background = background;
                }
            }
            Some("task_notification") => {
                let Some(task) = line["task_id"].as_str() else {
                    return;
                };
                if self.lost.remove(task) {
                    return;
                }
                let known = self.tasks.remove(task);
                out.events.push(Event::TaskFinished {
                    task: task.to_string(),
                    call: text(&line["tool_use_id"])
                        .or_else(|| known.as_ref().and_then(|known| known.call.clone())),
                    status: match line["status"].as_str() {
                        Some("completed") | None => TaskStatus::Completed,
                        Some("stopped" | "killed") => TaskStatus::Stopped,
                        Some(_) => TaskStatus::Failed,
                    },
                    summary: text(&line["summary"]),
                    reports: known.as_ref().is_some_and(Task::reports),
                });
            }
            Some("notification") if line["key"] == "stop-hook-error" => {
                let (level, message) = self.stop_notice();
                self.notice(level, Some(message), out);
            }
            Some("notification") => {
                let level = match line["priority"].as_str() {
                    Some("high" | "immediate") => NoticeLevel::Warning,
                    _ => NoticeLevel::Info,
                };
                let message = text(&line["text"]).map(|said| unpointed(&said).to_string());
                self.notice(level, message, out);
            }
            // A subagent's Stop hook gives the same lines with nothing to
            // tell them from the main agent's by, so only the main agent's
            // are kept. A hook that sent the agent back fails as well, and
            // what it fed the agent tells more.
            Some("hook_response")
                if line["hook_event"] == "Stop"
                    && line["outcome"] == "error"
                    && self.stop_said.hook.is_none() =>
            {
                let printed = text(&line["output"])
                    .map(|output| unescaped(&output).trim().to_string())
                    .filter(|output| !output.is_empty());
                let said = printed.unwrap_or_else(|| match line["exit_code"].as_i64() {
                    Some(code) => format!("it exited with code {code}"),
                    None => "it said nothing".to_string(),
                });
                self.stop_said.hook = Some(HookSaid::Failed(said));
            }
            Some("informational") => {
                let level = match line["level"].as_str() {
                    Some("warning") => NoticeLevel::Warning,
                    Some("notice" | "suggestion") => NoticeLevel::Info,
                    // Shown only in the terminal's transcript view.
                    _ => return,
                };
                let message = text(&line["content"]).map(|said| unpointed(&said).to_string());
                self.notice(level, message, out);
            }
            Some("model_fallback") => {
                let said = text(&line["content"]).filter(|said| !said.is_empty());
                let message = said.or_else(|| {
                    Some(format!(
                        "{} is unavailable, so this turn uses {}",
                        line["original_model"].as_str()?,
                        line["fallback_model"].as_str()?
                    ))
                });
                self.notice(NoticeLevel::Warning, message, out);
            }
            // The agent's own word that its work is over, its subagents'
            // reports included: no task it has not finished, other than
            // what it still lists in the background, is running.
            Some("session_state_changed") if line["state"] == "idle" => {
                self.lose(out, |task| !task.background || task.unlisted);
                if self.objective.is_some() {
                    self.tell_goal_ended(out);
                }
            }
            _ => {}
        }
    }

    /// Where the agent stands with a message: queued, started or done.
    /// A message it cancelled, discarded or refused before taking it is
    /// dropped.
    fn lifecycle(&mut self, line: &Value, out: &mut Reading) {
        let Some(message) = line["command_uuid"].as_str() else {
            return;
        };
        match line["state"].as_str() {
            Some("started") => {
                if !self.turn {
                    let record = self.quiet.contains(message);
                    self.batch = Some(self.batch.unwrap_or(true) && record);
                }
                // An offered command's record is read once its turn takes
                // it: what is sent after it goes into that turn as into any.
                self.offered.remove(message);
                if let Some(args) = self.goal_commands.get(message) {
                    self.answering = Some((message.to_string(), args.clone()));
                }
                self.took(message, out);
            }
            Some("completed") => {
                self.quiet.remove(message);
                self.offered.remove(message);
                self.done_with(message, out, false);
            }
            Some("cancelled" | "discarded" | "refused") => {
                if self.quiet.remove(message) | self.offered.remove(message) {
                    self.notice(
                        NoticeLevel::Warning,
                        Some("The agent dropped the output of a command you ran, so it has not seen it".into()),
                        out,
                    );
                }
                self.done_with(message, out, true);
            }
            _ => {}
        }
    }

    fn result(&mut self, line: &Value, out: &mut Reading) {
        // A turn opened for records alone asks no model and is not shown,
        // unless it failed.
        let hushed = std::mem::take(&mut self.hushed);
        self.batch = None;
        if hushed && !self.turn && line["num_turns"].as_u64() == Some(0) && line["is_error"] != true
        {
            return;
        }
        self.begin(out);
        // A task of the main conversation that its call waited on is over
        // with the turn, and so is one gone from the background that has no
        // report to come. One that reports may still be told of after the
        // result, so it is left for the agent's word that it is idle.
        self.lose(out, |task| {
            (!task.background && !task.nested) || (task.unlisted && !task.reports())
        });
        let failed = line["is_error"].as_bool().unwrap_or(false);
        // The agent names an abort as the reason its loop ended; an older
        // one says only that the turn failed during execution.
        let aborted = matches!(
            line["terminal_reason"].as_str(),
            Some("aborted_streaming" | "aborted_tools")
        );
        // A success can carry the error flag even when the result just
        // repeats the answer the agent finished normally.
        let repeats_answer = self
            .last_answer
            .take()
            .is_some_and(|answer| answer.ended && line["result"] == answer.text)
            && line["api_error"].is_null()
            && (line["errors"].is_null() || line["errors"].as_array().is_some_and(Vec::is_empty))
            && !aborted
            && !self.interrupting;
        let outcome = match line["subtype"].as_str() {
            Some("success") if !failed || repeats_answer => Outcome::Done,
            Some("error_during_execution") if self.interrupting || aborted => Outcome::Interrupted,
            _ => Outcome::Failed,
        };
        out.refuse_offers |= aborted || self.interrupting || !normal_stop(&line["stop_reason"]);
        let stopped = std::mem::take(&mut self.interrupting);
        self.told = false;
        self.wrap_up_told = false;
        self.turn = false;
        // An interrupted or failed turn leaves what the next counts from.
        let stood = self.stood.take().filter(|_| outcome == Outcome::Done);
        if let (Some(stood), Some((home, token))) = (stood, &self.run) {
            crate::run::let_stop(home, token, &stood);
        }
        self.forget_turn();
        if let Some(models) = line["modelUsage"].as_object() {
            let window = |entry: &Value| entry["contextWindow"].as_u64();
            let size = self
                .model
                .as_ref()
                .and_then(|model| models.get(model))
                .and_then(window)
                .or_else(|| models.values().filter_map(window).max());
            if size.is_some() {
                self.context.1 = size;
            }
        }
        self.tell_context(out);
        // The turn ended on a usage limit only where the agent names that
        // as what ended it, on the turn's end and on the last message of
        // the turn alike, and the user had not asked it to stop: a stop
        // that lands as the refusal does is the user's all the same.
        let refused = self.refused.take();
        if outcome == Outcome::Failed && !stopped && line["api_error"] == USAGE_LIMIT {
            if let Some((window, resets_at)) = refused {
                out.events.push(Event::LimitReached { window, resets_at });
            }
        }
        let error = (outcome == Outcome::Failed).then(|| {
            self.log_failure(line);
            let said = line["result"].as_str().unwrap_or_default();
            let errors = strings(&line["errors"]);
            if !said.is_empty() {
                said.to_string()
            } else if !errors.is_empty() {
                errors.join("\n")
            } else {
                line["subtype"]
                    .as_str()
                    .unwrap_or("the turn failed")
                    .to_string()
            }
        });
        // Met before the turn's end, which counts what it spent only
        // towards a goal still active. One written after the result is
        // read for a few times more.
        self.tell_goal_ended(out);
        if self.objective.is_some() && self.records_at.is_some() {
            self.rereads = Self::REREADS;
            out.again = Some(Self::REREAD_AFTER);
        }
        out.events.push(Event::TurnEnded {
            outcome,
            error,
            total_cost_usd: line["total_cost_usd"].as_f64(),
            duration_ms: line["duration_ms"].as_u64(),
            usage: usage(&line["usage"]),
            activity: None,
        });
        self.ask_settings(out);
        self.ask_usage(out);
    }

    fn log_failure(&self, line: &Value) {
        let Some((home, token)) = &self.run else {
            return;
        };
        // Only protocol codes belong in the usage log. Both result and
        // errors can contain the conversation itself.
        let code = |field: &str| {
            line[field].as_str().filter(|s| {
                s.len() <= 128
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
        };
        let Value::Object(entry) = json!({
            "kind": "turnFailure", "id": self.session, "agent": AGENT,
            "surface": "integrated", "model": self.model,
            "subtype": code("subtype"), "is_error": line["is_error"].as_bool(),
            "api_error": code("api_error"), "terminal_reason": code("terminal_reason"),
        }) else {
            return;
        };
        let _ = crate::usage::append(home, token, entry, crate::integrated::now_millis());
    }

    fn notice(&mut self, level: NoticeLevel, message: Option<String>, out: &mut Reading) {
        if let Some(message) = message.filter(|message| !message.trim().is_empty()) {
            out.events.push(Event::Notice {
                level,
                message,
                reviewer_outage: None,
            });
        }
    }

    /// The notice for the agent's word that a Stop hook blocked or failed,
    /// in place of its own, which only points at its terminal's transcript:
    /// what the hook said, or why the workbench sent a lead back to work.
    fn stop_notice(&mut self) -> (NoticeLevel, String) {
        let StopSaid { held, hook } = std::mem::take(&mut self.stop_said);
        let held = held.map(|hold| hold.held);
        let level = match (&held, &hook) {
            (_, Some(HookSaid::Failed(_))) | (None, None) => NoticeLevel::Warning,
            _ => NoticeLevel::Info,
        };
        let message = match (held, hook) {
            (Some(held), Some(HookSaid::Fed(said) | HookSaid::Failed(said))) => format!(
                "Chord sent this lead back to work. {held} Another stop hook also spoke: {}",
                hook_shown(&said)
            ),
            (Some(held), None) => format!("Chord sent this lead back to work. {held}"),
            (None, Some(HookSaid::Fed(said))) => match hook_shown(&said) {
                shown if shown.is_empty() => "A stop hook sent the agent back to work.".to_string(),
                shown => format!("A stop hook sent the agent back to work: {shown}"),
            },
            (None, Some(HookSaid::Failed(said))) => {
                format!("A stop hook failed: {}", hook_shown(&said))
            }
            (None, None) => "A stop hook reported a problem.".to_string(),
        };
        (level, message)
    }

    /// Tells what the conversation takes of the context window, when that
    /// changed.
    fn tell_context(&mut self, out: &mut Reading) {
        if self.context != self.context_told && self.context != (None, None) {
            self.context_told = self.context;
            out.events.push(Event::Context {
                used: self.context.0,
                size: self.context.1,
            });
        }
    }

    /// Finishes as lost the tasks `which` picks: their end was never told.
    fn lose(&mut self, out: &mut Reading, which: impl Fn(&Task) -> bool) {
        let mut gone: Vec<String> = self
            .tasks
            .iter()
            .filter(|(_, task)| which(task))
            .map(|(id, _)| id.clone())
            .collect();
        gone.sort();
        for id in gone {
            let task = self.tasks.remove(&id).expect("picked above");
            self.lost.insert(id.clone());
            out.events.push(Event::TaskFinished {
                task: id,
                call: task.call,
                status: TaskStatus::Lost,
                summary: None,
                reports: false,
            });
        }
    }

    /// Lets go of what was kept of the turn that ended: its streams and its
    /// calls. What belongs to a subagent still at work is kept.
    fn forget_turn(&mut self) {
        let working: HashSet<String> = self
            .tasks
            .values()
            .filter_map(|task| task.call.clone())
            .collect();
        let kept = |parent: &Option<String>| parent.as_ref().is_some_and(|p| working.contains(p));
        self.streaming.retain(|parent, _| kept(parent));
        self.calls.retain(|_, parent| kept(parent));
        let messages: HashSet<String> = self.streaming.values().cloned().collect();
        self.open
            .retain(|(message, _), _| messages.contains(message));
        self.closed.retain(|message, _| messages.contains(message));
        self.replies
            .empty
            .retain(|message, _| messages.contains(message));
        self.stop_said = StopSaid::default();
    }

    /// The answer to the reads-only hook for one tool use. A command that
    /// hands the work over is refused while the session's team run holds
    /// that, whether the session reads only or not. Where the workbench's
    /// server is attached, its own tools listed read-only and a plugin's
    /// tool that says it only reads are allowed in every mode, reading only
    /// or not; a deny rule of the user's own still wins, as Claude Code
    /// takes a denied tool off the list before any hook is asked. While the
    /// session reads only, a tool that edits files is refused; one that only
    /// reads, a command, and the workbench's own tools that change no file
    /// and reach nothing outside it, where its server is attached, are left
    /// to the mode, as is a start in a session that leads a team's run, and
    /// a send or a stop there to a member of that run; and any other is put
    /// to the user whatever the mode or the allow rules say. Off, every
    /// other tool is left to the mode.
    fn hooked(&mut self, id: &str, input: &Value) -> Value {
        let registry = self.registry.current();
        let tool = input["tool_name"].as_str().unwrap_or_default();
        let handing_over = (tool == "Bash")
            .then(|| input["tool_input"]["command"].as_str())
            .flatten()
            .zip(self.run.as_ref())
            .and_then(|(command, (home, token))| {
                crate::run::command_held(&registry, home, token, command)
            });
        let decided = |decision: &str, reason: &str| {
            json!({
                "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": decision,
                    "permissionDecisionReason": reason,
                },
            })
        };
        let decision = if let Some(held) = handing_over {
            if let Some((home, token)) = &self.run {
                crate::run::refused(home, token);
            }
            decided("deny", &held)
        } else if self.attached && (crate::show::read_only_tool(tool) || self.plugin_reads(tool)) {
            decided("allow", READ_ONLY_ALLOW)
        } else if !self.reads_only
            || crate::agents::READING_TOOLS.contains(&tool)
            || LEFT_TO_MODE.contains(&tool)
            || (self.attached && crate::show::contained_tool(tool))
            || (self.attached && self.delegates(tool, input))
        {
            json!({})
        } else if crate::agents::CHANGING_TOOLS.contains(&tool) {
            decided("deny", "This session reads only: it does not change files.")
        } else {
            decided("ask", READS_ONLY_ASK)
        };
        json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": id, "response": decision },
        })
    }

    /// Whether `tool` is a running plugin's that the plugin said only reads.
    fn plugin_reads(&self, tool: &str) -> bool {
        self.home
            .as_deref()
            .is_some_and(|home| crate::show::reading_plugin_tool(home, tool))
    }

    /// Whether a call is one the session delegates with as the lead of a
    /// team's run that holds: a start, or a send or a stop to a member of
    /// that run, named as the tool server takes it. Read from the run's
    /// store at each call.
    fn delegates(&self, tool: &str, input: &Value) -> bool {
        let registry = self.registry.current();
        let Some((home, token)) = self.run.as_ref() else {
            return false;
        };
        match crate::show::lead_tool(tool) {
            Some("start") => crate::run::leads(&registry, home, token),
            Some(_) => input["tool_input"]["session"]
                .as_str()
                .is_some_and(|session| crate::run::leads_member(&registry, home, token, session)),
            None => false,
        }
    }

    /// The answer to the team hold for a turn about to end: a lead whose
    /// run's gates hold the hand-over, where something it does can move
    /// them on and something they are for was done since it was last let
    /// stop, is sent back to work with why. A turn the hook already sent
    /// back ends, so a lead that stops twice in a row, to ask the user or
    /// because it is stuck, is not kept going.
    fn stopping(&mut self, id: &str, input: &Value) -> Value {
        let registry = self.registry.current();
        let stopping = match &self.run {
            Some((home, token)) if input["stop_hook_active"] != true => {
                crate::run::stopping(&registry, home, token)
            }
            Some((home, token)) => crate::run::Stopping {
                hold: None,
                stood: crate::run::stood(home, token),
            },
            None => crate::run::Stopping::default(),
        };
        self.stood = stopping.stood.filter(|_| stopping.hold.is_none());
        let decision = match stopping.hold {
            Some(hold) => {
                let reason = hold.told.clone();
                self.stop_said.held = Some(hold);
                json!({ "decision": "block", "reason": reason })
            }
            None => json!({}),
        };
        json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": id, "response": decision },
        })
    }

    /// The answer to the wrap-up hook after one tool use of the main
    /// conversation: once its context has reached the figure, the agent is
    /// told to bring its notes up to date and end its turn, once until the
    /// context is seen below the figure again or the turn ends. A
    /// subagent's tool use is told nothing, as the subagent is not the one
    /// to stop, and neither is a lead while a gate it can move holds the
    /// hand-over, whatever the turn did so far: it has the gate's verdict to
    /// ask for before it stops.
    fn wrapping_up(&mut self, id: &str, input: &Value) -> Value {
        let registry = self.registry.current();
        let in_subagent = input["agent_id"]
            .as_str()
            .is_some_and(|agent| !agent.is_empty())
            || input["tool_use_id"]
                .as_str()
                .and_then(|call| self.calls.get(call))
                .is_some_and(Option::is_some);
        let reached = self
            .wrap_up_at
            .zip(self.context.0)
            .is_some_and(|(at, used)| used >= at);
        if !reached {
            self.wrap_up_told = false;
        }
        let held = || match &self.run {
            Some((home, token)) => crate::run::stop_held(&registry, home, token).is_some(),
            None => false,
        };
        let tell = reached && !in_subagent && !self.wrap_up_told && !held();
        if tell {
            self.wrap_up_told = true;
        }
        let response = if tell {
            json!({
                "hookSpecificOutput": {
                    "hookEventName": input["hook_event_name"].as_str().unwrap_or("PostToolUse"),
                    "additionalContext": WRAP_UP_TOLD,
                },
            })
        } else {
            json!({})
        };
        json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": id, "response": response },
        })
    }

    /// A control request from the agent: a permission or a question to
    /// ask, the reads-only hook or the team hold, or something this side
    /// does not do, which is answered as such.
    fn asked(&mut self, line: &Value, out: &mut Reading) {
        let Some(id) = line["request_id"].as_str() else {
            return;
        };
        let request = &line["request"];
        if request["subtype"] == "hook_callback" && request["callback_id"] == READS_ONLY_HOOK {
            out.writes
                .push(self.hooked(id, &request["input"]).to_string());
            return;
        }
        if request["subtype"] == "hook_callback" && request["callback_id"] == TEAM_HOLD_HOOK {
            out.writes
                .push(self.stopping(id, &request["input"]).to_string());
            return;
        }
        if request["subtype"] == "hook_callback" && request["callback_id"] == WRAP_UP_HOOK {
            out.writes
                .push(self.wrapping_up(id, &request["input"]).to_string());
            return;
        }
        if request["subtype"] != "can_use_tool" {
            out.writes.push(
                json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "error",
                        "request_id": id,
                        "error": "not handled by Chord",
                    },
                })
                .to_string(),
            );
            return;
        }
        let tool = request["tool_name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let input = request["input"].clone();
        let call = text(&request["tool_use_id"]);
        let parent = call
            .as_deref()
            .and_then(|call| self.calls.get(call).cloned().flatten());
        if tool == ASK_TOOL {
            out.events.push(Event::QuestionAsked {
                request: id.to_string(),
                call,
                parent,
                questions: questions(&input),
                before_restart: false,
                mark: None,
            });
            self.questions.insert(id.to_string(), input);
            return;
        }
        if tool == PLAN_TOOL {
            out.events.push(Event::Plan {
                call: call.clone(),
                parent: parent.clone(),
                text: text(&input["plan"]),
                steps: vec![],
            });
        }
        let asked = Asked {
            input,
            suggestions: request["permission_suggestions"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        };
        let shown = shown_tool(&tool);
        out.events.push(Event::PermissionAsked {
            request: id.to_string(),
            call,
            parent,
            requested: (shown != tool).then_some(tool),
            tool: shown,
            input: asked.input.clone(),
            truncated: false,
            description: text(&request["description"])
                .or_else(|| text(&request["input"]["description"])),
            path: text(&request["blocked_path"]),
            reads_only: request["decision_reason"] == READS_ONLY_ASK,
            choices: asked.offers(),
            page: None,
            review: None,
            before_restart: false,
            mark: None,
        });
        self.asked.insert(id.to_string(), asked);
    }

    fn answered(&mut self, line: &Value, out: &mut Reading) {
        let response = &line["response"];
        let Some(id) = response["request_id"].as_str() else {
            return;
        };
        let Some(sent) = self.sent.remove(id) else {
            // An answer of this side's own, sent back with the user's
            // messages.
            return;
        };
        if sent == Sent::Usage {
            // Nothing waits on it, and a read that fails or answers in a
            // shape not known here leaves the limits as they were.
            if response["subtype"] == "success" {
                if let Some((plan, windows)) = usage_limits(&response["response"]) {
                    self.plan = plan;
                    self.windows = windows;
                    let now = now_seconds();
                    self.read_at = Some(now);
                    out.events.push(self.limits(now));
                }
            }
            return;
        }
        let mut reply = if response["subtype"] == "success" {
            Ok(response["response"].clone())
        } else {
            Err(response["error"]
                .as_str()
                .unwrap_or("the agent refused")
                .to_string())
        };
        let body = reply.as_ref().ok();
        match sent {
            Sent::Initialize => {
                self.introduced = Some(body.cloned().unwrap_or(Value::Null));
                self.introduce(out);
            }
            Sent::Settings => {
                if let Some(applied) = body.map(|b| &b["applied"]) {
                    self.configure(text(&applied["model"]), None, text(&applied["effort"]), out);
                }
                self.settings_known = true;
                self.introduce(out);
            }
            Sent::Model => {
                if let Some(model) = body.and_then(|b| text(&b["model"])) {
                    self.configure(Some(model), None, None, out);
                }
            }
            Sent::Mode => {
                if let Some(mode) = body.and_then(|b| text(&b["mode"])) {
                    self.configure(None, Some(mode), None, out);
                }
            }
            Sent::Effort(effort) => {
                if reply.is_ok() {
                    self.configure(None, None, Some(effort), out);
                }
            }
            Sent::Interrupt => {
                if reply.is_err() {
                    self.interrupting = false;
                }
            }
            // A request the agent refused stops nothing.
            Sent::SendNow { plain, held } => {
                if plain && reply.is_err() {
                    self.interrupting = false;
                } else if let Some(body) = body {
                    let how = match body["send_now"].as_str() {
                        Some("delivering") => "delivering",
                        Some("nothing_waiting") => "nothingWaiting",
                        _ => "stopped",
                    };
                    // Its result follows a stop, which ends the turn as
                    // interrupted; a turn that takes the messages in goes on.
                    if how == "stopped" {
                        self.interrupting = self.turn;
                        if self.turn && !self.told {
                            self.told = true;
                            if held {
                                self.line_due = true;
                            } else {
                                out.writes.push(stopped_to_deliver());
                            }
                        }
                    }
                    reply = Ok(json!({ "sendNow": how }));
                }
            }
            Sent::Withdraw(message) => {
                let cancelled = body.is_some_and(|b| b["cancelled"] == true);
                if cancelled {
                    // The agent says its own cancelled line before this;
                    // where it did not, the message is let go here.
                    if self.ours.contains(&message) {
                        self.done_with(&message, out, true);
                    }
                } else {
                    self.withdrawing.remove(&message);
                    if reply.is_ok() {
                        reply = Err("the agent has taken the message already".into());
                    }
                }
            }
            // The agent answers a dry run with what would change, and
            // one it cannot make, or a run it made, with whether it can.
            Sent::RewindFiles { dry_run } => {
                if let Some(body) = body {
                    reply = if body["canRewind"] == false {
                        Err(body["error"]
                            .as_str()
                            .unwrap_or("the files cannot go back to before that message")
                            .to_string())
                    } else if dry_run {
                        Ok(json!({
                            "files": strings(&body["filesChanged"]),
                            "insertions": body["insertions"].as_u64().unwrap_or(0),
                            "deletions": body["deletions"].as_u64().unwrap_or(0),
                        }))
                    } else {
                        Ok(Value::Null)
                    };
                }
            }
            Sent::Usage => {}
        }
        out.replies.push((id.to_string(), reply));
    }
}

impl Driver for Stream {
    fn opening(&mut self) -> Vec<String> {
        // Both optional for the agent, and what it answers with is what the
        // window needs before the first turn: what the agent is, and the
        // model and effort it runs on. The reads-only hook is registered on
        // every session for every tool, since reading only can be turned on at
        // any time. The team hold is registered on a session the workbench
        // gave a token and a home, since a run it leads is read by them.
        // The wrap-up hook is registered on a session given a figure to
        // wrap up at, after each tool that succeeds or fails.
        let mut hooks = json!({
            "PreToolUse": [{
                "matcher": "*",
                "hookCallbackIds": [READS_ONLY_HOOK],
            }],
        });
        if self.run.is_some() {
            hooks["Stop"] = json!([{ "hookCallbackIds": [TEAM_HOLD_HOOK] }]);
        }
        if self.wrap_up_at.is_some() {
            let hook = json!([{ "matcher": "*", "hookCallbackIds": [WRAP_UP_HOOK] }]);
            hooks["PostToolUse"] = hook.clone();
            hooks["PostToolUseFailure"] = hook;
        }
        let (initialize, _) = self.request(
            Sent::Initialize,
            json!({ "subtype": "initialize", "hooks": hooks }),
        );
        let (settings, _) = self.request(Sent::Settings, json!({ "subtype": "get_settings" }));
        vec![initialize, settings]
    }

    fn read(&mut self, line: &str) -> Reading {
        let mut out = Reading::default();
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return out;
        };
        let parent = text(&value["parent_tool_use_id"]);
        match value["type"].as_str() {
            Some("stream_event") => self.stream_event(&value["event"], parent, &mut out),
            Some("assistant") => self.assistant(&value, parent, &mut out),
            Some("user") => self.user(&value, parent, &mut out),
            Some("system") => self.system(&value, &mut out),
            Some("result") => self.result(&value, &mut out),
            Some("command_lifecycle") => self.lifecycle(&value, &mut out),
            Some("control_request") => self.asked(&value, &mut out),
            Some("control_cancel_request") => {
                if let Some(id) = value["request_id"].as_str() {
                    if self.asked.remove(id).is_some() || self.questions.remove(id).is_some() {
                        out.events.push(Event::Withdrawn {
                            request: id.to_string(),
                        });
                    }
                }
            }
            Some("control_response") => self.answered(&value, &mut out),
            Some("rate_limit_event") => self.rate_limited(&value["rate_limit_info"], &mut out),
            _ => {}
        }
        out
    }

    fn takes_while_busy(&self) -> bool {
        true
    }

    /// The command goes in as the agent records one the user ran in its
    /// own terminal: a caveat, the command and its output, taken as
    /// written. A command of the user's own is context for the next
    /// message, with no turn of its own; one the agent offered asks the
    /// agent for a turn, after any that runs, with a caveat that says to go
    /// on from it.
    fn ran(&mut self, command: &str, ran: &Ran) -> Result<Option<String>, String> {
        let caveat = if ran.offered {
            OFFERED_CAVEAT
        } else {
            RAN_CAVEAT
        };
        let mut content = format!(
            "{caveat}\n<bash-input>{}</bash-input>\n<bash-stdout>{}</bash-stdout><bash-stderr>{}</bash-stderr>",
            escape(ran.text),
            escape(ran.stdout),
            escape(ran.stderr),
        );
        if let Some(code) = ran.exit_code.filter(|&code| code != 0) {
            content.push_str(&format!("\n<bash-exit-code>{code}</bash-exit-code>"));
        }
        let mut line = json!({
            "type": "user",
            "message": { "role": "user", "content": content },
            "parent_tool_use_id": null,
            "uuid": command,
            "priority": "later",
            "client_composed": true,
        });
        if ran.offered {
            self.offered.insert(command.to_string());
        } else {
            self.quiet.insert(command.to_string());
            line["shouldQuery"] = json!(false);
        }
        Ok(Some(line.to_string()))
    }

    fn recording(&self) -> bool {
        !self.quiet.is_empty() || !self.offered.is_empty()
    }

    fn goal_command(&self, text: &str) -> bool {
        crate::claude_goals::args(text).is_some()
    }

    fn later(&mut self) -> Reading {
        let mut out = Reading::default();
        self.reread(&mut out);
        out
    }

    fn message(&mut self, message: &str, text: &str, images: &[Image]) -> Result<String, String> {
        if text.trim().is_empty() && images.is_empty() {
            return Err("there is nothing to send".into());
        }
        let content = if images.is_empty() {
            json!(text)
        } else {
            let mut blocks = Vec::new();
            if !text.trim().is_empty() {
                blocks.push(json!({ "type": "text", "text": text }));
            }
            for image in images {
                if !IMAGE_TYPES.contains(&image.media_type.as_str()) {
                    return Err(format!(
                        "{} is not an image the agent takes",
                        image.media_type
                    ));
                }
                if image.data.is_empty() {
                    return Err("an attached image is empty".into());
                }
                blocks.push(json!({
                    "type": "image",
                    "source": { "type": "base64", "media_type": image.media_type, "data": image.data },
                }));
            }
            Value::Array(blocks)
        };
        self.ours.insert(message.to_string());
        if let Some(args) = images
            .is_empty()
            .then(|| crate::claude_goals::args(text))
            .flatten()
        {
            self.goal_commands
                .insert(message.to_string(), args.to_string());
        }
        Ok(json!({
            "type": "user",
            "message": { "role": "user", "content": content },
            "parent_tool_use_id": null,
            "uuid": message,
        })
        .to_string())
    }

    fn answer_checked(
        &mut self,
        request: &str,
        choice: Choice,
        message: Option<&str>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        let asked = self
            .asked
            .get(request)
            .ok_or("the agent is not waiting on that request")?;
        let said = message.map(str::trim).filter(|m| !m.is_empty());
        let response = match choice {
            Choice::Allow => json!({ "behavior": "allow", "updatedInput": asked.input }),
            Choice::AllowSession | Choice::AllowAlways => {
                let (suggestions, _) = asked
                    .remembered(choice)
                    .ok_or("that choice was not offered for this request")?;
                json!({
                    "behavior": "allow",
                    "updatedInput": asked.input,
                    "updatedPermissions": suggestions,
                })
            }
            Choice::Deny => json!({
                "behavior": "deny",
                "message": said.unwrap_or("The user declined this."),
            }),
            Choice::Cancel => {
                json!({
                    "behavior": "deny",
                    "message": said.unwrap_or("The user declined this and stopped the turn."),
                    "interrupt": true,
                })
            }
        };
        commit()?;
        if choice == Choice::Cancel {
            self.interrupting = self.turn;
            self.line_due = false;
            self.told = self.turn;
        }
        self.asked.remove(request);
        Ok(json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request, "response": response },
        })
        .to_string())
    }

    fn reply_checked(
        &mut self,
        request: &str,
        answers: Option<&[Vec<String>]>,
        commit: &dyn Fn() -> Result<(), crate::integrated::Unused>,
    ) -> Result<String, crate::integrated::Unused> {
        let input = self
            .questions
            .get(request)
            .ok_or("the agent is not waiting on that question")?;
        let response = match answers {
            None => json!({
                "behavior": "deny",
                "message": "The user declined to answer.",
            }),
            Some(answers) => {
                let asked = questions(input);
                if answers.len() != asked.len() {
                    return Err(
                        format!("{} answers for {} questions", answers.len(), asked.len()).into(),
                    );
                }
                let mut by_question = serde_json::Map::new();
                for (question, answer) in asked.iter().zip(answers) {
                    let answer: Vec<&str> = answer
                        .iter()
                        .map(|a| a.trim())
                        .filter(|a| !a.is_empty())
                        .collect();
                    if answer.is_empty() {
                        return Err(format!("no answer to {:?}", question.question).into());
                    }
                    by_question.insert(question.question.clone(), json!(answer.join(", ")));
                }
                let mut updated = input.clone();
                updated["answers"] = Value::Object(by_question);
                json!({ "behavior": "allow", "updatedInput": updated })
            }
        };
        commit()?;
        self.questions.remove(request);
        Ok(json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request, "response": response },
        })
        .to_string())
    }

    /// Settles the question with no answers and a response in the user's
    /// voice saying their next message is the answer, which the model reads
    /// in place of the user not answering. The message written just before
    /// reaches the model after the question's result, in the same turn. An
    /// agent that says it takes the reason is also told, in an annotation
    /// the model does not read, that the user replied in the chat.
    fn reply_in_chat(&mut self, request: &str) -> Result<String, String> {
        let input = self
            .questions
            .get(request)
            .ok_or("the agent is not waiting on that question")?;
        let mut updated = input.clone();
        updated["answers"] = json!({});
        updated["response"] = json!(REPLIED_IN_CHAT);
        if self.says_unanswered {
            let annotations: serde_json::Map<String, Value> = questions(input)
                .into_iter()
                .map(|question| {
                    (
                        question.question,
                        json!({ "unanswered": "replied_in_chat" }),
                    )
                })
                .collect();
            updated["annotations"] = Value::Object(annotations);
        }
        self.questions.remove(request);
        Ok(json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": request,
                "response": { "behavior": "allow", "updatedInput": updated },
            },
        })
        .to_string())
    }

    /// The agent's own send now, on an interrupt naming the last message
    /// that waits, where it says it has one: it stops the turn only where
    /// the turn cannot take the messages in, and does nothing when none
    /// waits, so an interrupt that comes as the turn ends does not stop the
    /// turn that answers them. Otherwise a plain interrupt, after which the
    /// agent takes them all.
    fn send_now(&mut self, last: &str) -> Result<Sending, String> {
        if !self.sends_now {
            return Ok(self.stop(false));
        }
        let mut request = json!({ "subtype": "interrupt", "send_now": true });
        if !last.is_empty() {
            request["message_uuid"] = json!(last);
        }
        let sent = Sent::SendNow {
            plain: false,
            held: false,
        };
        let (line, key) = self.request(sent, request);
        Ok(Sending::Request { line, key })
    }

    fn stop_to_deliver(&mut self) -> Result<Sending, String> {
        Ok(self.stop(true))
    }

    fn after_delivery(&mut self) -> Option<String> {
        std::mem::take(&mut self.line_due).then(stopped_to_deliver)
    }

    fn control(&mut self, control: &Control) -> Result<Sending, String> {
        let (line, key) = match control {
            // The agent compacts when told so in a message of its own, which
            // starts a turn that names no message of the window's.
            Control::Compact { instructions } => {
                let content = match instructions {
                    Some(words) => format!("/compact {words}"),
                    None => "/compact".to_string(),
                };
                let line = json!({
                    "type": "user",
                    "message": { "role": "user", "content": content },
                    "parent_tool_use_id": null,
                    "uuid": uuid::Uuid::new_v4().to_string(),
                });
                return Ok(Sending::Line {
                    line: line.to_string(),
                });
            }
            Control::SendNow => return self.send_now(""),
            Control::Interrupt => {
                // An interrupt with no turn running ends nothing, so the
                // next failure is not taken for one.
                self.interrupting = self.turn;
                self.line_due = false;
                self.told = self.turn;
                self.request(Sent::Interrupt, json!({ "subtype": "interrupt" }))
            }
            Control::Withdraw(message) => {
                if !self.ours.contains(message) || self.taken.contains(message) {
                    return Err("the agent has taken the message already".into());
                }
                self.withdrawing.insert(message.clone());
                self.request(
                    Sent::Withdraw(message.clone()),
                    json!({ "subtype": "cancel_async_message", "message_uuid": message }),
                )
            }
            Control::SetModel(model) => {
                let model = checked("model", model)?.to_string();
                self.request(
                    Sent::Model,
                    json!({ "subtype": "set_model", "model": model }),
                )
            }
            Control::SetPolicy(_) => return Err("this harness uses native modes".into()),
            Control::SetMode(mode) => {
                let mode = checked("permission mode", mode)?.to_string();
                self.request(
                    Sent::Mode,
                    json!({ "subtype": "set_permission_mode", "mode": mode }),
                )
            }
            Control::SetEffort(effort) => {
                let effort = checked("effort", effort)?.to_string();
                self.request(
                    Sent::Effort(effort.clone()),
                    json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": effort } }),
                )
            }
            // The hook asks this side before every use of a tool that
            // changes files, so the change holds from the next use on.
            Control::SetReadsOnly(on) => {
                self.reads_only = *on;
                return Ok(Sending::Local {
                    reply: json!({ "readsOnly": on }),
                    events: vec![Event::ReadsOnly { on: *on }],
                });
            }
            Control::RewindFiles { message, dry_run } => self.request(
                Sent::RewindFiles { dry_run: *dry_run },
                json!({
                    "subtype": "rewind_files",
                    "user_message_id": checked("session id", message)?,
                    "dry_run": dry_run,
                }),
            ),
            // No request takes the conversation of a running process back:
            // the session is started again from an entry of the transcript.
            Control::Revert { .. } => {
                return Err("Claude Code goes back by starting again".into());
            }
            Control::Goal { .. } => {
                return Err("Claude Code takes no goal request in its stream".into());
            }
            Control::Review { .. } => {
                return Err("Claude Code reviews through its own commands".into());
            }
            Control::McpApp { token, action } => return self.embedded.read(token, action),
            Control::SignIn { .. } => {
                return Err("Claude Code signs in to its MCP servers from /mcp".into());
            }
            Control::SetAgentSetting { key, .. } => {
                return Err(format!("Claude Code has no setting {key:?}"));
            }
        };
        Ok(Sending::Request { line, key })
    }

    fn forget(&mut self, key: &str) {
        match self.sent.remove(key) {
            Some(Sent::Interrupt) => self.interrupting = false,
            Some(Sent::SendNow {
                plain: true, held, ..
            }) => {
                self.interrupting = false;
                if held {
                    self.line_due = false;
                }
            }
            Some(Sent::Withdraw(message)) => {
                self.withdrawing.remove(&message);
            }
            _ => {}
        }
    }

    fn skipping(&mut self, bytes: &[u8]) {
        let mut seen = std::mem::take(&mut self.skipped_tail);
        seen.extend_from_slice(bytes);
        let mut from = 0;
        while let Some(at) = seen[from..]
            .windows(RESULT_KEY.len())
            .position(|window| window == RESULT_KEY)
        {
            let start = from + at + RESULT_KEY.len();
            let Some(length) = seen[start..].iter().position(|&byte| byte == b'"') else {
                // The id runs past what has come: keep the key for the
                // next piece.
                from = start - RESULT_KEY.len();
                break;
            };
            if length <= CALL_KEEP {
                let call = String::from_utf8_lossy(&seen[start..start + length]).to_string();
                if !self.skipped_calls.contains(&call) {
                    self.skipped_calls.push(call);
                }
            }
            from = start + length;
        }
        // Enough of the end to hold a key and an id cut by the next piece.
        let keep = seen
            .len()
            .saturating_sub(RESULT_KEY.len() + CALL_KEEP)
            .max(from);
        self.skipped_tail = seen[keep.min(seen.len())..].to_vec();
    }

    /// A hook's run, which the stream tells only for the Stop hooks'
    /// failures and which says too little to want past a cut.
    fn does_without(&self, head: &[u8]) -> bool {
        head.starts_with(br#"{"type":"system""#)
            && head
                .windows(HOOK_SUBTYPE.len())
                .any(|window| window == HOOK_SUBTYPE)
    }

    /// A result too long to read finishes its call as cut short, with no
    /// output, so the call does not wait for the end of the turn.
    fn skipped(&mut self) -> Reading {
        let mut out = Reading::default();
        self.skipped_tail.clear();
        for call in std::mem::take(&mut self.skipped_calls) {
            if let Some(parent) = self.calls.remove(&call) {
                out.events.push(Event::ToolFinished {
                    call,
                    parent,
                    output: String::new(),
                    error: true,
                    truncated: true,
                    changes: vec![],
                });
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "claude_stream_goal_fixtures.rs"]
mod goal_fixtures;

#[cfg(test)]
mod tests {
    use super::*;

    const M1: &str = "11111111-1111-4111-8111-111111111111";
    const M2: &str = "22222222-2222-4222-8222-222222222222";
    const M3: &str = "33333333-3333-4333-8333-333333333333";

    pub(super) fn stream_for_fixtures() -> Stream {
        stream()
    }

    fn stream() -> Stream {
        Stream::new(
            crate::adapter::test_registry(),
            "s-1",
            Some("haiku"),
            None,
            None,
        )
    }

    fn events(stream: &mut Stream, lines: &[Value]) -> Vec<Event> {
        lines
            .iter()
            .flat_map(|line| stream.read(&line.to_string()).events)
            .collect()
    }

    fn lifecycle(message: &str, state: &str) -> Value {
        json!({"type":"command_lifecycle","command_uuid":message,"state":state})
    }

    fn init() -> Value {
        json!({"type":"system","subtype":"init","model":"haiku","permissionMode":"default"})
    }

    fn result() -> Value {
        json!({"type":"result","subtype":"success","is_error":false,"result":"ok","total_cost_usd":0.01})
    }

    fn started(out: &[Event]) -> Vec<Vec<String>> {
        out.iter()
            .filter_map(|event| match event {
                Event::TurnStarted { messages } => Some(messages.clone()),
                _ => None,
            })
            .collect()
    }

    fn sent(stream: &mut Stream, message: &str) {
        stream.message(message, "hi", &[]).unwrap();
    }

    #[test]
    fn a_line_that_is_not_json_or_not_known_means_nothing() {
        let mut stream = stream();
        for line in [
            "not json",
            "{",
            "[]",
            r#"{"type":"from_the_future","x":1}"#,
            "null",
        ] {
            let reading = stream.read(line);
            assert!(reading.events.is_empty(), "{line}");
            assert!(reading.writes.is_empty(), "{line}");
        }
    }

    #[test]
    fn a_turn_names_the_messages_the_agent_said_it_took() {
        let mut stream = stream();
        sent(&mut stream, M1);
        let out = events(
            &mut stream,
            &[
                lifecycle(M1, "queued"),
                lifecycle(M1, "started"),
                init(),
                json!({"type":"user","message":{"role":"user","content":"hi"},"parent_tool_use_id":null,"uuid":M1,"isReplay":true}),
                result(),
                lifecycle(M1, "completed"),
            ],
        );
        assert_eq!(started(&out), [vec![M1.to_string()]]);
        assert!(
            !out.iter().any(|e| matches!(e, Event::Message { .. })),
            "{out:?}"
        );
        assert!(stream.ours.is_empty() && stream.taken.is_empty());
    }

    #[test]
    fn messages_the_agent_took_together_start_one_turn() {
        // As the real agent does with two messages sent while a turn ran.
        let mut stream = stream();
        sent(&mut stream, M1);
        events(&mut stream, &[lifecycle(M1, "started"), init()]);
        sent(&mut stream, M2);
        sent(&mut stream, M3);
        let out = events(
            &mut stream,
            &[
                lifecycle(M2, "queued"),
                lifecycle(M3, "queued"),
                result(),
                lifecycle(M1, "completed"),
                lifecycle(M2, "started"),
                lifecycle(M3, "started"),
                init(),
                json!({"type":"system","subtype":"status","status":"requesting","user_message_uuids":[M2, M3]}),
                result(),
            ],
        );
        assert_eq!(started(&out), [vec![M2.to_string(), M3.to_string()]]);
    }

    const C1: &str = "44444444-4444-4444-8444-444444444444";

    fn ran(stream: &mut Stream, command: &str, exit_code: Option<i32>) -> Value {
        let line = stream
            .ran(
                command,
                &Ran {
                    text: "ls nope",
                    stdout: "a <b> & c\n",
                    stderr: "",
                    exit_code,
                    offered: false,
                },
            )
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// The agent's lines for a record it took while no turn ran: a turn
    /// that asks no model.
    fn recorded(command: &str) -> Vec<Value> {
        vec![
            lifecycle(command, "queued"),
            lifecycle(command, "started"),
            init(),
            json!({"type":"user","message":{"role":"user","content":"<bash-input>ls nope</bash-input>"},"parent_tool_use_id":null,"uuid":command,"isReplay":true}),
            json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"total_cost_usd":0}),
            lifecycle(command, "completed"),
        ]
    }

    fn turns(out: &[Event]) -> usize {
        out.iter()
            .filter(|e| matches!(e, Event::TurnStarted { .. } | Event::TurnEnded { .. }))
            .count()
    }

    #[test]
    fn a_command_is_recorded_as_the_agent_records_one_the_user_ran() {
        let mut stream = stream();
        let line = ran(&mut stream, C1, Some(2));
        assert_eq!(line["uuid"], C1);
        assert_eq!(line["shouldQuery"], false);
        assert_eq!(line["priority"], "later");
        assert_eq!(line["client_composed"], true);
        assert_eq!(
            line["message"]["content"],
            format!(
                "{RAN_CAVEAT}\n<bash-input>ls nope</bash-input>\n<bash-stdout>a &lt;b&gt; &amp; c\n</bash-stdout><bash-stderr></bash-stderr>\n<bash-exit-code>2</bash-exit-code>"
            )
        );
        let line = ran(&mut stream, C1, Some(0));
        assert!(!line["message"]["content"]
            .as_str()
            .unwrap()
            .contains("bash-exit-code"));
    }

    /// The record of a command the agent offered, which ended with `exit_code`.
    fn ran_offered(stream: &mut Stream, command: &str, exit_code: Option<i32>) -> Value {
        let line = stream
            .ran(
                command,
                &Ran {
                    text: "git push origin :refs/tags/v1",
                    stdout: "",
                    stderr: "denied\n",
                    exit_code,
                    offered: true,
                },
            )
            .unwrap()
            .unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn a_command_the_agent_offered_is_recorded_to_ask_the_agent() {
        let mut stream = stream();
        let line = ran_offered(&mut stream, C1, Some(1));
        assert_eq!(line["uuid"], C1);
        assert_eq!(line["shouldQuery"], Value::Null, "{line}");
        assert_eq!(line["priority"], "later");
        assert_eq!(
            line["message"]["content"],
            format!(
                "{OFFERED_CAVEAT}\n<bash-input>git push origin :refs/tags/v1</bash-input>\n<bash-stdout></bash-stdout><bash-stderr>denied\n</bash-stderr>\n<bash-exit-code>1</bash-exit-code>"
            )
        );
    }

    #[test]
    fn an_offered_record_is_answered_in_a_turn_that_is_shown() {
        let mut stream = stream();
        ran_offered(&mut stream, C1, Some(0));
        assert!(
            stream.recording(),
            "a message waits until the turn takes it"
        );
        let out = events(
            &mut stream,
            &[
                lifecycle(C1, "started"),
                init(),
                json!({"type":"assistant","message":{"id":"a1","role":"assistant","content":[{"type":"text","text":"Gone."}]},"parent_tool_use_id":null}),
                result(),
            ],
        );
        assert_eq!(turns(&out), 2, "{out:?}");
        assert!(
            out.iter()
                .any(|e| matches!(e, Event::Text { text, .. } if text == "Gone.")),
            "{out:?}"
        );
        assert!(
            !stream.recording(),
            "a message sent now goes in as into any turn"
        );
    }

    #[test]
    fn an_offered_record_the_agent_drops_is_told_and_waits_no_longer() {
        for how in ["cancelled", "discarded", "refused"] {
            let mut stream = stream();
            ran_offered(&mut stream, C1, Some(1));
            assert!(stream.recording());
            let out = events(&mut stream, &[lifecycle(C1, how)]);
            assert!(
                matches!(&out[..], [Event::Notice { level: NoticeLevel::Warning, message, .. }]
                    if message.contains("has not seen it")),
                "{how}: {out:?}"
            );
            assert!(!stream.recording(), "{how}");
        }
    }

    #[test]
    fn the_line_in_a_record_is_escaped_as_its_output_is() {
        let mut stream = stream();
        let line = stream
            .ran(
                C1,
                &Ran {
                    text: "grep '</bash-input>' a && echo '<bash-stdout>'",
                    stdout: "",
                    stderr: "",
                    exit_code: Some(0),
                    offered: false,
                },
            )
            .unwrap()
            .unwrap();
        let line: Value = serde_json::from_str(&line).unwrap();
        assert!(line["message"]["content"].as_str().unwrap().contains(
            "<bash-input>grep '&lt;/bash-input&gt;' a &amp;&amp; echo '&lt;bash-stdout&gt;'</bash-input>"
        ));
    }

    #[test]
    fn a_record_s_turn_that_fails_is_shown() {
        let mut stream = stream();
        ran(&mut stream, C1, Some(0));
        let out = events(
            &mut stream,
            &[
                lifecycle(C1, "started"),
                init(),
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"total_cost_usd":0}),
            ],
        );
        assert_eq!(turns(&out), 2, "{out:?}");
        assert!(
            out.iter().any(|e| matches!(
                e,
                Event::TurnEnded {
                    outcome: Outcome::Failed,
                    ..
                }
            )),
            "{out:?}"
        );
    }

    #[test]
    fn a_record_the_agent_drops_is_told() {
        let mut stream = stream();
        ran(&mut stream, C1, Some(0));
        let out = events(&mut stream, &[lifecycle(C1, "cancelled")]);
        assert!(
            matches!(&out[..], [Event::Notice { level: NoticeLevel::Warning, message, .. }]
                if message.contains("has not seen it")),
            "{out:?}"
        );
        assert!(!stream.recording());
    }

    #[test]
    fn a_record_taken_while_no_turn_runs_shows_no_turn() {
        let mut stream = stream();
        ran(&mut stream, C1, Some(0));
        assert!(stream.recording());
        let lines = recorded(C1);
        let out = events(&mut stream, &lines[..lines.len() - 1]);
        assert_eq!(turns(&out), 0, "{out:?}");
        assert!(stream.recording());
        events(&mut stream, &lines[lines.len() - 1..]);
        assert!(!stream.recording());
        // The next message starts its turn as before.
        sent(&mut stream, M1);
        let out = events(&mut stream, &[lifecycle(M1, "started"), init(), result()]);
        assert_eq!(started(&out), [vec![M1.to_string()]]);
        assert_eq!(turns(&out), 2);
    }

    #[test]
    fn a_record_sent_while_a_turn_runs_is_taken_after_it_with_no_turn_of_its_own() {
        let mut stream = stream();
        sent(&mut stream, M1);
        let mut out = events(&mut stream, &[lifecycle(M1, "started"), init()]);
        ran(&mut stream, C1, None);
        out.extend(events(
            &mut stream,
            &[
                lifecycle(C1, "queued"),
                result(),
                lifecycle(M1, "completed"),
            ],
        ));
        let lines = recorded(C1);
        out.extend(events(&mut stream, &lines[1..]));
        assert_eq!(started(&out), [vec![M1.to_string()]]);
        assert_eq!(turns(&out), 2, "{out:?}");
        assert!(!stream.recording());
    }

    #[test]
    fn a_record_taken_with_a_message_starts_the_message_s_turn() {
        let mut stream = stream();
        ran(&mut stream, C1, Some(0));
        sent(&mut stream, M1);
        let out = events(
            &mut stream,
            &[
                lifecycle(C1, "started"),
                lifecycle(M1, "started"),
                init(),
                json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,"total_cost_usd":0.01}),
            ],
        );
        assert_eq!(started(&out), [vec![M1.to_string()]]);
        assert_eq!(turns(&out), 2);
    }

    #[test]
    fn a_message_taken_while_a_turn_runs_is_taken_into_it() {
        let mut stream = stream();
        events(&mut stream, &[init()]);
        sent(&mut stream, M1);
        let out = events(&mut stream, &[lifecycle(M1, "started")]);
        assert_eq!(out, [Event::message(M1, MessageState::Taken, None)]);
    }

    #[test]
    fn without_the_agent_s_own_lines_the_echo_names_the_message() {
        let mut stream = stream();
        sent(&mut stream, M1);
        let out = events(
            &mut stream,
            &[
                json!({"type":"user","message":{"role":"user","content":"hi"},"parent_tool_use_id":null,"uuid":M1,"isReplay":true}),
                init(),
            ],
        );
        assert_eq!(started(&out), [vec![M1.to_string()]]);
        // An echo of something that is not one of this side's messages,
        // such as the summary compaction writes, names nothing.
        let out = events(
            &mut stream,
            &[
                result(),
                json!({"type":"user","message":{"role":"user","content":"summary"},"parent_tool_use_id":null,"uuid":"99999999-9999-4999-8999-999999999999","isReplay":true}),
                init(),
            ],
        );
        assert_eq!(started(&out), [Vec::<String>::new()]);
    }

    #[test]
    fn a_turn_the_agent_began_itself_names_nothing() {
        let mut stream = stream();
        let out = events(&mut stream, &[init(), result()]);
        assert_eq!(started(&out), [Vec::<String>::new()]);
    }

    #[test]
    fn a_cancelled_message_is_dropped() {
        let mut stream = stream();
        sent(&mut stream, M1);
        let out = events(&mut stream, &[lifecycle(M1, "cancelled")]);
        assert!(matches!(
            &out[0],
            Event::Message { message, state: MessageState::Dropped, .. } if message == M1
        ));
    }

    #[test]
    fn a_refused_or_discarded_message_is_dropped() {
        let mut stream = stream();
        sent(&mut stream, M1);
        sent(&mut stream, M2);
        // Refused before it was queued, and discarded from the queue.
        let out = events(
            &mut stream,
            &[
                lifecycle(M1, "refused"),
                lifecycle(M2, "queued"),
                lifecycle(M2, "discarded"),
            ],
        );
        let dropped: Vec<&str> = out
            .iter()
            .filter_map(|event| match event {
                Event::Message {
                    message,
                    state: MessageState::Dropped,
                    ..
                } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(dropped, [M1, M2]);
        assert!(stream.ours.is_empty());
    }

    #[test]
    fn cancelling_a_permission_ends_the_turn_as_interrupted() {
        // As the real agent ends it: an error during execution, aborted at
        // the tools, and the message it was answering cancelled.
        for reason in [Some("aborted_tools"), None] {
            let mut stream = stream();
            sent(&mut stream, M1);
            events(
                &mut stream,
                &[
                    lifecycle(M1, "started"),
                    init(),
                    json!({"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch x"}}}),
                ],
            );
            stream.answer("p1", Choice::Cancel, None).unwrap();
            let mut ended = json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["[ede_diagnostic] result_type=user"]});
            if let Some(reason) = reason {
                ended["terminal_reason"] = json!(reason);
            }
            let out = events(&mut stream, &[ended, lifecycle(M1, "cancelled")]);
            assert!(
                matches!(
                    out[0],
                    Event::TurnEnded {
                        outcome: Outcome::Interrupted,
                        error: None,
                        ..
                    }
                ),
                "{reason:?}: {out:?}"
            );
            assert_eq!(out.len(), 1, "the message was answered: {out:?}");
        }
        // An abort the agent reports needs no interrupt of this side's.
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_streaming"}),
            ],
        );
        assert!(matches!(
            out[1],
            Event::TurnEnded {
                outcome: Outcome::Interrupted,
                ..
            }
        ));
    }

    #[test]
    fn claude_present_app_needs_the_attached_server_to_start() {
        for attached in [false, true] {
            let mut driver = stream();
            driver.attached = attached;
            let input = json!({"resource":{"uri":"ui://demo/app","mimeType":crate::mcp_apps::MIME,"text":"<button>View</button>"}});
            let ack = crate::mcp_apps::present(&input).unwrap();
            let out = events(
                &mut driver,
                &[
                    init(),
                    json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"c","name":"mcp__chord__present_app","input":input}]}}),
                    json!({"type":"user","message":{"role":"user","content":[{"tool_use_id":"c","type":"tool_result","content":ack["content"]}]}}),
                ],
            );
            assert!(out
                .iter()
                .any(|e| matches!(e, Event::McpApp { auto_open, .. } if *auto_open == attached)));
        }
    }

    #[test]
    fn claude_mcp_app_matches_the_flattened_resource_to_its_metadata() {
        for uri in ["ui://echo/view", "ui://other/view", "https://example.com"] {
            let mut driver = stream();
            let content = json!([{"type":"text","text":"[Resource from demo at ui://echo/view] <button>View</button>"},{"type":"text","text":"5"}]);
            let out = events(
                &mut driver,
                &[
                    init(),
                    json!({"type":"assistant","message":{"id":"m","content":[{"type":"tool_use","id":"c","name":"mcp__demo__echo","input":{"x":3}}]}}),
                    json!({"type":"user","message":{"role":"user","content":[{"tool_use_id":"c","type":"tool_result","content":content}]},"tool_use_result":{"content":content,"_meta":{"ui":{"resourceUri":uri}},"structuredContent":{"n":5}}}),
                ],
            );
            let app = out.iter().find_map(|e| {
                if let Event::McpApp { token, .. } = e {
                    Some(token)
                } else {
                    None
                }
            });
            if uri != "ui://echo/view" {
                assert!(app.is_none());
                continue;
            }
            let Sending::Local { reply, .. } = driver
                .control(&Control::McpApp {
                    token: app.unwrap().clone(),
                    action: json!("read"),
                })
                .unwrap()
            else {
                panic!()
            };
            assert_eq!(reply["input"], json!({"x":3}));
            assert_eq!(reply["result"]["structuredContent"], json!({"n":5}));
            assert_eq!(reply["html"], "<button>View</button>");
            assert_eq!(reply["tools"], json!([]));
        }
    }

    #[test]
    fn a_result_too_long_to_read_finishes_its_call_as_cut_short() {
        let mut stream = stream();
        events(
            &mut stream,
            &[
                init(),
                json!({"type":"assistant","message":{"id":"m1","content":[
                    {"type":"tool_use","id":"toolu_read","name":"Read","input":{}},
                    {"type":"tool_use","id":"toolu_other","name":"Read","input":{}}]},"parent_tool_use_id":null}),
            ],
        );
        // As the agent writes it: the content first, then the call's id,
        // the line passing in pieces that cut the key and the id apart.
        let line = format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","content":"{}","tool_use_id":"toolu_read"}}]}},"parent_tool_use_id":null,"tool_use_result":{{"note":"\"tool_use_id\":\"toolu_other\""}}}}"#,
            "x".repeat(5000)
        );
        let bytes = line.as_bytes();
        let cut = line.find("toolu_read").unwrap();
        for piece in [
            &bytes[..cut - 7],
            &bytes[cut - 7..cut + 3],
            &bytes[cut + 3..cut + 4],
            &bytes[cut + 4..],
        ] {
            stream.skipping(piece);
        }
        let out = stream.skipped().events;
        assert_eq!(
            out,
            [Event::ToolFinished {
                call: "toolu_read".into(),
                parent: None,
                output: String::new(),
                error: true,
                truncated: true,
                changes: vec![],
            }],
            "only the call the result names, not one quoted inside a string"
        );
        assert!(stream.calls.contains_key("toolu_other"));
        assert!(stream.skipped().events.is_empty(), "said once");
    }

    #[test]
    fn compacting_is_asked_for_in_a_message_that_names_no_turn_of_the_window_s() {
        let mut stream = stream();
        let Sending::Line { line } = stream
            .control(&Control::Compact { instructions: None })
            .unwrap()
        else {
            panic!("the agent answers with events alone");
        };
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(line["message"]["content"], "/compact");
        let uuid = line["uuid"].as_str().unwrap();
        let out = events(
            &mut stream,
            &[
                lifecycle(uuid, "started"),
                json!({"type":"system","subtype":"status","status":"compacting"}),
            ],
        );
        assert_eq!(out[0], Event::TurnStarted { messages: vec![] });
        assert_eq!(out[1], Event::Compacting);
    }

    #[test]
    fn the_context_window_is_told_when_its_use_or_size_changes() {
        let mut stream = stream();
        let assistant = |input: u64| {
            json!({"type":"assistant","message":{"id":"m1","content":[],"usage":{
                "input_tokens":input,"cache_read_input_tokens":100,"cache_creation_input_tokens":10,"output_tokens":5}},
                "parent_tool_use_id":null})
        };
        let ended = json!({"type":"result","subtype":"success","is_error":false,
            "usage":{"input_tokens":3,"cache_read_input_tokens":100,"cache_creation_input_tokens":10,"output_tokens":7,"output_tokens_details":{"thinking_tokens":2}},
            "modelUsage":{"haiku":{"contextWindow":200000},"other":{"contextWindow":1000000}}});
        let out = events(&mut stream, &[assistant(1), ended.clone()]);
        let told = |out: &[Event]| -> Vec<Event> {
            out.iter()
                .filter(|e| matches!(e, Event::Context { .. }))
                .cloned()
                .collect()
        };
        assert_eq!(
            told(&out),
            [Event::Context {
                used: Some(116),
                size: Some(200_000)
            }],
            "the window of the model the session runs on"
        );
        let Some(Event::TurnEnded {
            usage: Some(usage), ..
        }) = out.last()
        else {
            panic!("{out:?}");
        };
        assert_eq!(
            usage,
            &Usage {
                input_tokens: 113,
                cached_tokens: 100,
                output_tokens: 7,
                reasoning_tokens: 2
            }
        );
        // The same again is no news; a subagent's use is not the
        // conversation's.
        let out = events(
            &mut stream,
            &[
                assistant(1),
                json!({"type":"assistant","message":{"id":"m2","content":[],"usage":{"input_tokens":9000}},"parent_tool_use_id":"t1"}),
                ended,
            ],
        );
        assert!(told(&out).is_empty(), "{out:?}");
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":116,"post_tokens":20}}),
            ],
        );
        assert_eq!(
            out,
            [
                Event::Compacted {
                    reason: Some(CompactReason::Full),
                    tokens_before: Some(116),
                    tokens_after: Some(20)
                },
                Event::Context {
                    used: Some(20),
                    size: Some(200_000)
                }
            ]
        );
    }

    #[test]
    fn notices_are_told_apart_from_errors_and_turns() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"notification","key":"k","text":"Update available","priority":"low"}),
                json!({"type":"system","subtype":"notification","key":"k","text":"Usage limit soon","priority":"high"}),
                json!({"type":"system","subtype":"informational","content":"Only in the transcript","level":"info"}),
                json!({"type":"system","subtype":"informational","content":"Instructions are long","level":"warning"}),
                json!({"type":"system","subtype":"model_fallback","trigger":"overloaded","original_model":"opus","fallback_model":"sonnet","content":""}),
            ],
        );
        assert_eq!(
            out,
            [
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Info,
                    message: "Update available".into()
                },
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "Usage limit soon".into()
                },
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "Instructions are long".into()
                },
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "opus is unavailable, so this turn uses sonnet".into()
                },
            ]
        );
        assert!(!stream.turn, "a notice starts no turn");
    }

    /// The agent's notice that a Stop hook blocked or failed, as it says it.
    fn stop_hook_error() -> Value {
        json!({"type":"system","subtype":"notification","key":"stop-hook-error","text":"stop hook problem · ctrl+o to see","priority":"immediate","uuid":"5c0e7c1a-0000-4000-8000-000000000001","session_id":"s1"})
    }

    /// The message the agent makes itself of what a Stop hook sent it back
    /// to work with.
    fn stop_feedback(said: &str) -> Value {
        json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":format!("Stop hook feedback:\n{said}")}]},"parent_tool_use_id":null,"session_id":"s1","uuid":"5c0e7c1a-0000-4000-8000-000000000002","isSynthetic":true})
    }

    fn notices(out: &[Event]) -> Vec<Event> {
        out.iter()
            .filter(|event| matches!(event, Event::Notice { .. }))
            .cloned()
            .collect()
    }

    #[test]
    fn a_stop_hook_that_sends_the_agent_back_is_told_in_its_own_words() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_started","hook_id":"h1","hook_name":"Stop","hook_event":"Stop","session_id":"s1"}),
                json!({"type":"system","subtype":"hook_response","hook_id":"h1","hook_name":"Stop","hook_event":"Stop","output":"lint failed: 3 errors in main.rs\n","stdout":"","stderr":"lint failed: 3 errors in main.rs\n","exit_code":2,"outcome":"error","session_id":"s1"}),
                stop_feedback("[/tmp/hooks/lint.sh]: lint failed: 3 errors in main.rs\n"),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Info,
                message: "A stop hook sent the agent back to work: [/tmp/hooks/lint.sh]: lint failed: 3 errors in main.rs".into()
            }]
        );
        let out = events(
            &mut stream,
            &[
                stop_feedback("Tests are failing, fix them first."),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Info,
                message:
                    "A stop hook sent the agent back to work: Tests are failing, fix them first."
                        .into()
            }]
        );
    }

    #[test]
    fn a_stop_hook_that_fails_is_told_by_what_it_printed() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_response","hook_id":"h1","hook_name":"Stop","hook_event":"Stop","output":"some stdout from hook\nboom: config missing\n","stdout":"some stdout from hook\n","stderr":"boom: config missing\n","exit_code":1,"outcome":"error","session_id":"s1"}),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: "A stop hook failed: some stdout from hook\nboom: config missing".into()
            }]
        );

        let long = "x".repeat(HOOK_SAID_KEEP * 3);
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":long,"exit_code":1,"outcome":"error"}),
                stop_hook_error(),
            ],
        );
        let [Event::Notice { message, .. }] = &notices(&out)[..] else {
            panic!("one notice: {out:?}");
        };
        assert!(message.len() < HOOK_SAID_KEEP + 64, "{}", message.len());
        assert!(message.ends_with('…'));

        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"","exit_code":1,"outcome":"error"}),
                stop_hook_error(),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "A stop hook failed: it exited with code 1".into()
                },
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "A stop hook reported a problem.".into()
                },
            ],
            "what a hook said is told once"
        );
    }

    #[test]
    fn a_hook_is_told_by_its_first_lines_without_the_terminals_colours() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"\u{1b}[31mone\u{1b}[0m\n\u{1b}]8;;https://x.dev\u{7}two\u{1b}]8;;\u{1b}\\\n\nthree\nfour\n","exit_code":1,"outcome":"error"}),
                stop_hook_error(),
                stop_feedback("\u{1b}[1mfix it\u{1b}[22m\n"),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "A stop hook failed: one\ntwo\nthree…".into()
                },
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Info,
                    message: "A stop hook sent the agent back to work: fix it".into()
                },
            ]
        );
    }

    #[test]
    fn a_subagents_stop_hook_is_not_told_as_the_agents() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_response","hook_name":"SubagentStop","hook_event":"SubagentStop","output":"subagent hook broke\n","exit_code":1,"outcome":"error"}),
                stop_hook_error(),
                json!({"type":"system","subtype":"hook_response","hook_name":"SubagentStop","hook_event":"SubagentStop","output":"subagent hook broke\n","exit_code":1,"outcome":"error"}),
                json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"main hook broke\n","exit_code":1,"outcome":"error"}),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "A stop hook reported a problem.".into()
                },
                Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "A stop hook failed: main hook broke".into()
                },
            ]
        );
    }

    #[test]
    fn what_a_stop_hook_said_ends_with_the_turn() {
        let failed = || json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"stale\n","exit_code":1,"outcome":"error"});
        for ended in [
            json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,"total_cost_usd":0}),
            json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":1,"terminal_reason":"aborted_streaming"}),
        ] {
            let mut stream = stream();
            let out = events(&mut stream, &[failed(), ended.clone(), stop_hook_error()]);
            assert_eq!(
                notices(&out),
                [Event::Notice {
                    reviewer_outage: None,
                    level: NoticeLevel::Warning,
                    message: "A stop hook reported a problem.".into()
                }],
                "{ended}"
            );
        }
    }

    #[test]
    fn two_stop_hooks_in_one_stop_are_told_together() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"boom\n","exit_code":1,"outcome":"error"}),
                stop_feedback("[/tmp/hooks/lint.sh]: lint failed"),
                stop_hook_error(),
            ],
        );
        assert_eq!(
            notices(&out),
            [Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Info,
                message:
                    "A stop hook sent the agent back to work: [/tmp/hooks/lint.sh]: lint failed"
                        .into()
            }],
            "what a hook fed the agent tells more than a failure"
        );

        let (mut stream, _home, _folder) = in_a_run("stream-stop-two", "lead");
        let stop = json!({ "hook_event_name": "Stop", "stop_hook_active": false });
        type Beside = fn(&str) -> Value;
        let cases: [(Beside, NoticeLevel, &str); 2] = [
            (
                stop_feedback_of_both,
                NoticeLevel::Info,
                "[/tmp/hooks/lint.sh]: lint failed",
            ),
            (failed_beside, NoticeLevel::Warning, "boom"),
        ];
        for (other, level, words) in cases {
            let sent_back = called_back(&mut stream, TEAM_HOLD_HOOK, stop.clone());
            let reason = sent_back["reason"].as_str().unwrap().to_string();
            let out = events(&mut stream, &[other(&reason), stop_hook_error()]);
            let [Event::Notice {
                level: told,
                message,
                ..
            }] = &notices(&out)[..]
            else {
                panic!("one notice: {out:?}");
            };
            assert_eq!(*told, level);
            assert!(
                message.starts_with("Chord sent this lead back to work. Handing over is held: "),
                "{message}"
            );
            assert!(
                message.ends_with(&format!(" Another stop hook also spoke: {words}")),
                "{message}"
            );
            assert!(!message.contains("gates tool"), "{message}");
        }
    }

    /// The agent's feedback line when the team hold and another hook both
    /// sent it back.
    fn stop_feedback_of_both(reason: &str) -> Value {
        stop_feedback(&format!("{reason}\n\n[/tmp/hooks/lint.sh]: lint failed"))
    }

    /// A Stop hook that failed beside the team hold's block.
    fn failed_beside(_reason: &str) -> Value {
        json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"boom\n","exit_code":1,"outcome":"error"})
    }

    #[test]
    fn a_hooks_run_too_long_to_read_is_done_without() {
        let stream = stream();
        assert!(stream.does_without(
            br#"{"type":"system","subtype":"hook_response","hook_id":"h1","output":"xxxx"#
        ));
        assert!(stream.does_without(br#"{"type":"system","subtype":"hook_progress","stdout":"x"#));
        assert!(!stream.does_without(br#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"\"subtype\":\"hook_"#));
        assert!(!stream.does_without(br#"{"type":"system","subtype":"init","x":"#));
    }

    #[test]
    fn no_notice_points_at_a_key_of_the_terminal() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                stop_hook_error(),
                json!({"type":"system","subtype":"notification","key":"summarize-ctrl-o-hint","text":"Conversation compacted · ctrl+o for history","priority":"low"}),
                json!({"type":"system","subtype":"notification","key":"k","text":"Something new · Shift+Tab to switch","priority":"low"}),
                json!({"type":"system","subtype":"notification","key":"k","text":"Plan · Build · Ship","priority":"low"}),
                json!({"type":"system","subtype":"notification","key":"k","text":"Rebound · Ctrl+K now opens search","priority":"low"}),
                json!({"type":"system","subtype":"informational","level":"notice","content":"Two lines · ctrl+o to see\nthen more"}),
                json!({"type":"system","subtype":"hook_response","hook_name":"Stop","hook_event":"Stop","output":"waiting · ctrl+c to cancel","exit_code":1,"outcome":"error"}),
                stop_hook_error(),
            ],
        );
        let said: Vec<String> = notices(&out)
            .into_iter()
            .map(|notice| match notice {
                Event::Notice { message, .. } => message,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            said,
            [
                "A stop hook reported a problem.",
                "Conversation compacted",
                "Something new",
                "Plan · Build · Ship",
                "Rebound · Ctrl+K now opens search",
                "Two lines · ctrl+o to see\nthen more",
                "A stop hook failed: waiting · ctrl+c to cancel",
            ],
            "only the agent's own pointer is dropped, never a hook's words"
        );
    }

    #[test]
    fn compacting_by_hand_is_a_turn_from_start_to_finish() {
        // As the real agent answers `/compact`: no init before compacting.
        let mut stream = stream();
        stream.message(M1, "/compact", &[]).unwrap();
        let out = events(
            &mut stream,
            &[
                lifecycle(M1, "started"),
                json!({"type":"system","subtype":"status","status":"compacting"}),
                json!({"type":"system","subtype":"status","status":null,"compact_result":"success"}),
                init(),
                json!({"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":100,"post_tokens":10}}),
                json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}),
            ],
        );
        assert_eq!(
            out[0],
            Event::TurnStarted {
                messages: vec![M1.into()]
            }
        );
        assert_eq!(out[1], Event::Compacting);
        assert!(out.contains(&Event::Compacted {
            reason: Some(CompactReason::Asked),
            tokens_before: Some(100),
            tokens_after: Some(10)
        }));
        assert!(matches!(
            out.last(),
            Some(Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            })
        ));
        assert_eq!(started(&out).len(), 1);
    }

    #[test]
    fn streamed_text_and_its_whole_block_share_an_id() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}},"parent_tool_use_id":null}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_stop","index":0}}),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Hello"}]},"parent_tool_use_id":null}),
            ],
        );
        let blocks: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::Text {
                    block, text, done, ..
                } => Some((block.clone(), text.clone(), *done)),
                Event::TurnStarted { .. } => None,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            blocks,
            [
                ("m1#0".into(), "Hel".into(), false),
                ("m1#0".into(), "lo".into(), false),
                ("m1#0".into(), "Hello".into(), true),
            ]
        );
        assert!(stream.closed.is_empty() && stream.open.is_empty());
    }

    #[test]
    fn streamed_thinking_is_told_like_text() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"x"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_stop","index":0}}),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"hmm","signature":"x"}]}}),
                // A block that never streamed and carries no text is not told.
                json!({"type":"assistant","message":{"id":"m2","content":[{"type":"thinking","thinking":"","signature":"y"}]}}),
            ],
        );
        let thinking: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::Thinking {
                    block, text, done, ..
                } => Some((block.as_str(), text.as_str(), *done)),
                _ => None,
            })
            .collect();
        assert_eq!(thinking, [("m1#0", "hmm", false), ("m1#0", "hmm", true)]);
    }

    #[test]
    fn paired_reply_between_calls_after_a_mid_turn_message() {
        let mut stream = stream();
        sent(&mut stream, M1);
        let call = |id: &str| json!({"type":"assistant","message":{"id":id,"content":[{"type":"tool_use","id":id,"name":"Bash","input":{}}]}});
        let out = events(
            &mut stream,
            &[
                init(),
                json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"begin"}}}),
                lifecycle(M1, "started"),
                call("one"),
                call("two"),
                json!({"type":"assistant","message":{"id":"reply","content":[{"type":"thinking","thinking":""}]}}),
                json!({"type":"assistant","message":{"id":"reply","content":[{"type":"thinking","thinking":"The build passed."}]}}),
                call("three"),
                json!({"type":"assistant","message":{"id":"end","content":[{"type":"text","text":"Tests passed."}]}}),
            ],
        );
        let order: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::Message {
                    state: MessageState::Taken,
                    ..
                } => Some("taken"),
                Event::ToolStarted { call, .. } => Some(call.as_str()),
                Event::Text { text, .. } => Some(text.as_str()),
                Event::Thinking { .. } => panic!("the reply is text"),
                _ => None,
            })
            .collect();
        assert_eq!(
            order,
            [
                "taken",
                "one",
                "two",
                "The build passed.",
                "three",
                "Tests passed."
            ]
        );
    }

    #[test]
    fn only_adjacent_thinking_in_one_message_pairs_and_only_recent_opus_gets_the_unpaired_exception(
    ) {
        let mut replies = Replies::default();
        let empty = json!({"type":"thinking","thinking":""});
        let words = json!({"type":"thinking","thinking":"A line."});
        let old = json!({"id":"old","model":"claude-opus-4-5"});
        let opus = json!({"id":"new","model":"claude-opus-5-6"});
        replies.observe(&old, &None, Some(0), &empty);
        assert!(!replies.observe(&opus, &None, Some(1), &words));
        assert!(!replies.observe(&old, &None, Some(2), &words));
        replies.after_user = true;
        assert!(!replies.observe(&old, &None, Some(0), &words));
        replies.after_user = true;
        assert!(replies.observe(&opus, &None, Some(0), &words));
        assert!(!replies.observe(&opus, &None, Some(1), &words));
        replies.after_user = true;
        replies.observe(&opus, &None, Some(0), &json!({"type":"tool_use"}));
        assert!(!replies.observe(&opus, &None, Some(1), &words));
        replies.observe(&opus, &None, Some(0), &empty);
        assert!(replies.observe(&opus, &None, Some(1), &words));
    }

    #[test]
    fn whole_blocks_sent_before_their_stop_keep_their_streamed_ids() {
        // The real agent's order: each block's whole form before the block's
        // stop, and a message's text in one burst once its thinking is done.
        // A message taken mid-turn ends a call, and the turn goes on with a
        // message of two thinking blocks and no text, then one that answers.
        let mut stream = stream();
        sent(&mut stream, M1);
        let event =
            |event: Value| json!({"type":"stream_event","event":event,"parent_tool_use_id":null});
        let whole = |id: &str, block: Value| json!({"type":"assistant","message":{"id":id,"content":[block]},"parent_tool_use_id":null});
        let thinking = |id: &str, index: u64, text: &str| {
            [
                event(
                    json!({"type":"content_block_start","index":index,"content_block":{"type":"thinking","thinking":"","signature":""}}),
                ),
                event(
                    json!({"type":"content_block_delta","index":index,"delta":{"type":"thinking_delta","thinking":text}}),
                ),
                event(
                    json!({"type":"content_block_delta","index":index,"delta":{"type":"signature_delta","signature":"s"}}),
                ),
                whole(
                    id,
                    json!({"type":"thinking","thinking":text,"signature":"s"}),
                ),
                event(json!({"type":"content_block_stop","index":index})),
            ]
        };
        let mut lines = vec![
            json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"wait-1","content":"ok"}]},"parent_tool_use_id":null}),
            json!({"type":"user","message":{"role":"user","content":"hi"},"parent_tool_use_id":null,"uuid":M1,"isReplay":true}),
            lifecycle(M1, "started"),
            event(json!({"type":"message_start","message":{"id":"m2"}})),
        ];
        lines.extend(thinking("m2", 0, ""));
        lines.extend(thinking("m2", 1, "A short summary."));
        lines.extend([
            event(json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"wait-2","name":"wait","input":{}}})),
            whole("m2", json!({"type":"tool_use","id":"wait-2","name":"wait","input":{}})),
            event(json!({"type":"content_block_stop","index":2})),
            event(json!({"type":"message_start","message":{"id":"m3"}})),
        ]);
        lines.extend(thinking("m3", 0, ""));
        lines.extend([
            event(json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}})),
            event(json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"The "}})),
            event(json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"answer"}})),
            whole("m3", json!({"type":"text","text":"The answer"})),
            event(json!({"type":"content_block_stop","index":1})),
        ]);
        events(&mut stream, &[init()]);
        let out = events(&mut stream, &lines);
        let said: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::Text {
                    block, text, done, ..
                } => Some(("text", block.as_str(), text.as_str(), *done)),
                Event::Thinking {
                    block, text, done, ..
                } => Some(("thinking", block.as_str(), text.as_str(), *done)),
                _ => None,
            })
            .collect();
        assert_eq!(
            said,
            [
                ("text", "m2#1", "A short summary.", false),
                ("text", "m2#1", "A short summary.", true),
                ("text", "m3#1", "The ", false),
                ("text", "m3#1", "answer", false),
                ("text", "m3#1", "The answer", true),
            ]
        );
        assert!(out.contains(&Event::message(M1, MessageState::Taken, None)));
        assert!(stream.closed.is_empty() && stream.open.is_empty());
    }

    #[test]
    fn text_a_tool_and_text_in_one_message_keep_their_own_ids() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"first"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_stop","index":0}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"Read"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_stop","index":1}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":2,"content_block":{"type":"text"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"second"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_stop","index":2}}),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"first"}]}}),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/a"}}]}}),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"second"}]}}),
            ],
        );
        let whole: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::Text {
                    block,
                    text,
                    done: true,
                    ..
                } => Some((block.as_str(), text.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(whole, [("m1#0", "first"), ("m1#2", "second")]);
        assert!(out.contains(&Event::ToolStarted {
            call: "t1".into(),
            parent: None,
            name: "Read".into(),
            kind: ToolKind::Read
        }));
        assert!(stream.closed.is_empty() && stream.open.is_empty());
    }

    #[test]
    fn parallel_tool_calls_stream_their_input_apart() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"a","name":"Grep"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"b","name":"Bash"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"command\""}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"pattern\""}}}),
            ],
        );
        let deltas: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::ToolInput {
                    call,
                    delta: Some(delta),
                    ..
                } => Some((call.as_str(), delta.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, [("b", "{\"command\""), ("a", "{\"pattern\"")]);
        let kinds: Vec<_> = out
            .iter()
            .filter_map(|event| match event {
                Event::ToolStarted { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, [ToolKind::Search, ToolKind::Command]);
    }

    #[test]
    fn a_tool_result_after_a_stopped_turn_goes_to_its_call_and_begins_none() {
        let mut stream = stream();
        events(
            &mut stream,
            &[
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"swift test"}}]}}),
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":1,"terminal_reason":"aborted_tools"}),
            ],
        );
        let out = events(
            &mut stream,
            &[
                json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}),
            ],
        );
        assert!(
            matches!(out.as_slice(), [Event::ToolFinished { call, .. }] if call == "t1"),
            "{out:?}"
        );
        assert!(!stream.turn);
    }

    #[test]
    fn a_tool_call_streams_its_input_and_ends_with_a_patch() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}),
                json!({"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"t1","name":"Edit","input":{}}}}),
                json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"file_path\":"}}}),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/p/a.txt"}}]}}),
                json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]},
                    "tool_use_result":{"filePath":"/p/a.txt","oldString":"one","newString":"two","structuredPatch":[{"oldStart":1,"oldLines":1,"newStart":1,"newLines":1,"lines":["-one","+two"]}]}}),
            ],
        );
        assert_eq!(out[0], Event::TurnStarted { messages: vec![] });
        assert_eq!(
            out[1],
            Event::ToolStarted {
                call: "t1".into(),
                parent: None,
                name: "Edit".into(),
                kind: ToolKind::Edit
            }
        );
        assert!(
            matches!(&out[2], Event::ToolInput { delta: Some(d), .. } if d == "{\"file_path\":")
        );
        assert!(
            matches!(&out[3], Event::ToolInput { input: Some(i), delta: None, .. } if i["file_path"] == "/p/a.txt")
        );
        let Event::ToolFinished {
            output,
            changes,
            error: false,
            ..
        } = &out[4]
        else {
            panic!("{:?}", out[4]);
        };
        assert_eq!(output, "ok");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, ChangeKind::Update);
        assert_eq!(changes[0].hunks[0].lines, ["-one", "+two"]);
        assert_eq!(out.len(), 5, "{out:?}");
    }

    #[test]
    fn a_new_file_comes_with_its_content() {
        let changes = file_changes(
            &json!({"type":"create","filePath":"/p/n.txt","content":"one\n","structuredPatch":[],"originalFile":null}),
        );
        assert_eq!(changes[0].kind, ChangeKind::Create);
        assert_eq!(changes[0].content.as_deref(), Some("one\n"));
        // A tool that only read a file changed nothing.
        assert!(file_changes(&json!({"type":"text","file":{"filePath":"/p/n.txt"}})).is_empty());
        assert!(file_changes(&json!("Error: no")).is_empty());
    }

    #[test]
    fn tools_are_sorted_by_what_they_do() {
        for (name, kind) in [
            ("Bash", ToolKind::Command),
            ("Write", ToolKind::Edit),
            ("Read", ToolKind::Read),
            ("Glob", ToolKind::Search),
            ("WebFetch", ToolKind::Web),
            ("Agent", ToolKind::Agent),
            ("mcp__chord__show", ToolKind::Mcp),
            ("Skill", ToolKind::Other),
        ] {
            assert_eq!(tool_kind(name), kind, "{name}");
        }
    }

    #[test]
    fn session_steps_from_live_results() {
        let lines = crate::claude_steps::tests::live();
        crate::claude_steps::tests::check(events(&mut stream(), &lines));
        let fork: Vec<Value> = include_str!("../fixtures/claude-steps/fork-live.jsonl")
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        crate::claude_steps::tests::check_fork(events(&mut stream(), &fork));
    }

    #[test]
    fn the_snapshot_tells_the_main_agent_s_list_and_no_subagent_s() {
        let mut heard = vec![Event::TurnStarted {
            messages: vec!["m1".into()],
        }];
        heard.extend(events(&mut stream(), &crate::claude_steps::tests::live()));
        let plans = |subagent: bool| {
            heard
                .iter()
                .rev()
                .find_map(|event| match event {
                    Event::Plan { parent, steps, .. } if parent.is_some() == subagent => {
                        Some(steps.clone())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let (main, subagent) = (plans(false), plans(true));
        assert_ne!(main, subagent);
        let plan = crate::integrated::tests::snapshot_after(&["m1"], heard)
            .plan
            .unwrap();
        assert_eq!(plan.steps, main);
    }

    #[test]
    fn session_steps_resume_at_compaction_with_the_creators_lists() {
        let (_home, path) = crate::claude_steps::tests::session();
        let lines = crate::claude_steps::tests::live();
        let at = lines
            .iter()
            .position(|line| line["subtype"] == "compact_boundary")
            .unwrap()
            + 1;
        let mut seen = events(&mut stream(), &lines[..at]);
        let mut resumed = stream();
        resumed.lists = crate::claude_history::resumed_lists(&path, Some("u10"));
        seen.extend(events(&mut resumed, &lines[at..]));
        crate::claude_steps::tests::check(seen);
    }

    #[test]
    fn only_a_successful_deletion_removes_a_task() {
        let mut stream = stream();
        let lines = crate::claude_steps::tests::live();
        events(&mut stream, &lines[..6]);
        for success in [false, true] {
            let removed = events(
                &mut stream,
                &[
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"remove","name":"TaskUpdate","input":{"taskId":"1","status":"deleted"}}]}}),
                    json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"remove"}]},"tool_use_result":{"success":success}}),
                ],
            );
            let lists: Vec<_> = removed
                .iter()
                .filter_map(|event| match event {
                    Event::Plan { steps, .. } => Some(steps),
                    _ => None,
                })
                .collect();
            if success {
                assert_eq!(lists[0].len(), 1);
                assert_eq!(lists[0][0].text, "Beta");
            } else {
                assert!(lists.is_empty());
            }
        }
    }

    #[test]
    fn the_list_of_steps_and_a_plan_to_go_ahead_with_are_plans() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"TodoWrite","input":{"todos":[
                    {"content":"read","status":"completed","activeForm":"Reading"},
                    {"content":"write","status":"in_progress","activeForm":"Writing"},
                    {"content":"test","status":"pending","activeForm":"Testing"}]}}]}}),
                json!({"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"1. do it"},"tool_use_id":"t2",
                    "permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}}),
            ],
        );
        let plans: Vec<_> = out
            .iter()
            .filter(|e| matches!(e, Event::Plan { .. }))
            .collect();
        assert_eq!(
            plans[0],
            &Event::Plan {
                call: Some("t1".into()),
                parent: None,
                text: None,
                steps: vec![
                    PlanStep {
                        text: "read".into(),
                        status: StepStatus::Done
                    },
                    PlanStep {
                        text: "write".into(),
                        status: StepStatus::Active
                    },
                    PlanStep {
                        text: "test".into(),
                        status: StepStatus::Pending
                    },
                ],
            }
        );
        assert_eq!(
            plans[1],
            &Event::Plan {
                call: Some("t2".into()),
                parent: None,
                text: Some("1. do it".into()),
                steps: vec![],
            }
        );
        // Going ahead with the plan is a permission: allowing it is the
        // answer, with the input as it was.
        assert!(
            matches!(out.last(), Some(Event::PermissionAsked { tool, .. }) if tool == "ExitPlanMode")
        );
        let line: Value =
            serde_json::from_str(&stream.answer("p1", Choice::Allow, None).unwrap()).unwrap();
        assert_eq!(
            line["response"]["response"]["updatedInput"]["plan"],
            "1. do it"
        );
    }

    #[test]
    fn a_question_is_asked_and_answered_apart_from_permissions() {
        let mut stream = stream();
        let asked = json!({"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","requires_user_interaction":true,
            "input":{"questions":[
                {"question":"Which colour?","header":"Colour","options":[{"label":"Red","description":"warm"},{"label":"Blue","description":"cool"}],"multiSelect":false},
                {"question":"Which sizes?","header":"Size","options":[{"label":"S"},{"label":"M"}],"multiSelect":true}]}}});
        let out = events(&mut stream, std::slice::from_ref(&asked));
        let Event::QuestionAsked {
            request,
            call,
            questions,
            ..
        } = &out[0]
        else {
            panic!("{out:?}");
        };
        assert_eq!((request.as_str(), call.as_deref()), ("q1", Some("t1")));
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0].header.as_deref(), Some("Colour"));
        assert_eq!(questions[0].options[1].label, "Blue");
        assert!(!questions[0].multiple && questions[1].multiple);
        assert!(
            questions.iter().all(|q| !q.secret && q.other),
            "the agent's questions take the user's own words and keep nothing secret"
        );
        assert!(
            stream.answer("q1", Choice::Allow, None).is_err(),
            "not a permission"
        );
        assert!(
            stream.reply("q1", Some(&[vec!["Red".into()]])).is_err(),
            "one answer short"
        );
        assert!(stream
            .reply("q1", Some(&[vec!["Red".into()], vec![" ".into()]]))
            .is_err());

        let line: Value = serde_json::from_str(
            &stream
                .reply(
                    "q1",
                    Some(&[vec!["Teal, my own".into()], vec!["S".into(), "M".into()]]),
                )
                .unwrap(),
        )
        .unwrap();
        let response = &line["response"]["response"];
        assert_eq!(response["behavior"], "allow");
        assert_eq!(
            response["updatedInput"]["answers"],
            json!({"Which colour?": "Teal, my own", "Which sizes?": "S, M"})
        );
        assert_eq!(response["updatedInput"]["questions"][0]["header"], "Colour");
        assert!(stream.reply("q1", None).is_err(), "answered once");

        events(&mut stream, &[asked]);
        let line: Value = serde_json::from_str(&stream.reply("q1", None).unwrap()).unwrap();
        assert_eq!(line["response"]["response"]["behavior"], "deny");
    }

    #[test]
    fn a_question_is_settled_by_a_reply_in_the_chat() {
        let mut stream = stream();
        let asked = json!({"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1",
            "input":{"questions":[
                {"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false},
                {"question":"Which sizes?","header":"Size","options":[{"label":"S"},{"label":"M"}],"multiSelect":true}]}}});
        events(&mut stream, std::slice::from_ref(&asked));
        let line: Value = serde_json::from_str(&stream.reply_in_chat("q1").unwrap()).unwrap();
        let response = &line["response"]["response"];
        assert_eq!(response["behavior"], "allow");
        assert_eq!(response["updatedInput"]["answers"], json!({}));
        assert_eq!(response["updatedInput"]["response"], REPLIED_IN_CHAT);
        assert_eq!(response["updatedInput"]["questions"][1]["header"], "Size");
        assert!(
            response["updatedInput"].get("annotations").is_none(),
            "an agent that does not say it takes the reason is not given one"
        );
        assert!(stream.reply_in_chat("q1").is_err(), "settled once");
        assert!(stream.reply("q1", None).is_err(), "settled once");

        events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"init","model":"claude-haiku","permissionMode":"default","session_id":"s","capabilities":[UNANSWERED]}),
            ],
        );
        events(&mut stream, &[asked]);
        let line: Value = serde_json::from_str(&stream.reply_in_chat("q1").unwrap()).unwrap();
        let updated = &line["response"]["response"]["updatedInput"];
        assert_eq!(updated["answers"], json!({}));
        assert_eq!(
            updated["annotations"],
            json!({
                "Which colour?": {"unanswered": "replied_in_chat"},
                "Which sizes?": {"unanswered": "replied_in_chat"},
            })
        );
    }

    #[test]
    fn a_withdrawn_question_is_withdrawn() {
        let mut stream = stream();
        events(
            &mut stream,
            &[
                json!({"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[]}}}),
            ],
        );
        let out = events(
            &mut stream,
            &[json!({"type":"control_cancel_request","request_id":"q1"})],
        );
        assert_eq!(
            out,
            [Event::Withdrawn {
                request: "q1".into()
            }]
        );
        assert!(stream.reply("q1", None).is_err());
    }

    fn offered(out: &[Event]) -> Vec<(Choice, Option<String>)> {
        let Event::PermissionAsked { choices, .. } = &out[0] else {
            panic!("{out:?}");
        };
        choices
            .iter()
            .map(|offer| (offer.choice, offer.remembers.clone()))
            .collect()
    }

    fn answered(
        stream: &mut Stream,
        request: &str,
        choice: Choice,
        message: Option<&str>,
    ) -> Value {
        let line: Value =
            serde_json::from_str(&stream.answer(request, choice, message).unwrap()).unwrap();
        assert_eq!(line["response"]["request_id"], request);
        line["response"]["response"].clone()
    }

    #[test]
    fn remembered_permissions_keep_separate_suggestions_and_their_scopes() {
        let command = "head -c 15000 /dev/urandom | base64 | fold -w 100";
        let mut stream = stream();
        let bash = json!({"type":"addRules","rules":[{"toolName":"Bash","ruleContent":command}],"behavior":"allow","destination":"localSettings"});
        let read = json!({"type":"addRules","rules":[{"toolName":"Read","ruleContent":"//dev/**"}],"behavior":"allow","destination":"session"});
        let asked = json!({"type":"control_request","request_id":"pipeline","request":{
        "subtype":"can_use_tool","tool_name":"Bash","input":{"command":command},
        "permission_suggestions":[bash, read,
            {"type":"setMode","mode":"acceptEdits","destination":"session"}
        ]}});
        for (choice, destination, description) in [
            (Choice::AllowSession, "session", format!("Bash({command}), Read(//dev/**) for the rest of this session")),
            (Choice::AllowAlways, "localSettings", format!("Bash({command}) in this project's uncommitted local settings; Read(//dev/**) for the rest of this session")),
        ] {
            let out = events(&mut stream, std::slice::from_ref(&asked));
            assert_eq!(offered(&out).into_iter().find(|(c, _)| *c == choice).unwrap().1, Some(description));
            let response = answered(&mut stream, "pipeline", choice, None);
            let mut expected_bash = bash.clone();
            expected_bash["destination"] = json!(destination);
            assert_eq!(response["updatedInput"]["command"], command);
            assert_eq!(response["updatedPermissions"], json!([expected_bash, read]));
        }
    }

    #[test]
    fn malformed_rule_suggestions_do_not_hide_valid_rules() {
        let good = json!({"type":"addRules","rules":[{"toolName":"Read","ruleContent":"//dev/**"}],"behavior":"allow","destination":"session"});
        for bad in [
            json!({"type":"addRules","behavior":"allow"}),
            json!({"type":"addRules","behavior":"allow","rules":"invalid"}),
        ] {
            for suggestions in [vec![good.clone(), bad.clone()], vec![bad, good.clone()]] {
                let mut stream = stream();
                let asked = json!({"type":"control_request","request_id":"p","request":{
                    "subtype":"can_use_tool","tool_name":"Bash","input":{"command":"head /dev/urandom"},
                    "permission_suggestions":suggestions}});
                for choice in [Choice::AllowSession, Choice::AllowAlways] {
                    let out = events(&mut stream, std::slice::from_ref(&asked));
                    assert_eq!(
                        offered(&out)
                            .into_iter()
                            .find(|(c, _)| *c == choice)
                            .unwrap()
                            .1,
                        Some("Read(//dev/**) for the rest of this session".into())
                    );
                    assert_eq!(
                        answered(&mut stream, "p", choice, None)["updatedPermissions"],
                        json!([good])
                    );
                }
            }
        }
    }

    #[test]
    fn permission_answers_carry_the_input_back_and_only_the_chosen_rule() {
        let mut stream = stream();
        let asked = json!({"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch c.txt"},"tool_use_id":"t9","blocked_path":"/p/c.txt",
            "permission_suggestions":[
                {"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"touch c.txt"}],"behavior":"allow","destination":"localSettings"},
                {"type":"addDirectories","directories":["/p"],"destination":"session"},
                {"type":"setMode","mode":"acceptEdits","destination":"session"}]}});
        let out = events(&mut stream, std::slice::from_ref(&asked));
        let Event::PermissionAsked {
            request,
            path,
            call,
            ..
        } = &out[0]
        else {
            panic!("{out:?}");
        };
        assert_eq!(request, "p1");
        assert_eq!(path.as_deref(), Some("/p/c.txt"));
        assert_eq!(call.as_deref(), Some("t9"));
        assert_eq!(
            offered(&out),
            [
                (Choice::Allow, None),
                (
                    Choice::AllowSession,
                    Some("Bash(touch c.txt) for the rest of this session".into())
                ),
                (
                    Choice::AllowAlways,
                    Some("Bash(touch c.txt) in this project's uncommitted local settings".into())
                ),
                (Choice::Deny, None),
                (Choice::Cancel, None),
            ]
        );

        let response = answered(&mut stream, "p1", Choice::AllowSession, None);
        assert_eq!(response["updatedInput"]["command"], "touch c.txt");
        assert_eq!(
            response["updatedPermissions"],
            json!([{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"touch c.txt"}],"behavior":"allow","destination":"session"}]),
            "the rule alone, never the mode or the directory beside it"
        );
        assert!(
            stream.answer("p1", Choice::Allow, None).is_err(),
            "answered once"
        );

        events(&mut stream, std::slice::from_ref(&asked));
        let response = answered(&mut stream, "p1", Choice::AllowAlways, None);
        assert_eq!(response["updatedPermissions"].as_array().unwrap().len(), 1);
        assert_eq!(
            response["updatedPermissions"][0]["destination"],
            "localSettings"
        );

        events(&mut stream, std::slice::from_ref(&asked));
        let response = answered(&mut stream, "p1", Choice::Allow, None);
        assert!(response.get("updatedPermissions").is_none());

        events(&mut stream, std::slice::from_ref(&asked));
        let response = answered(&mut stream, "p1", Choice::Deny, Some("not now"));
        assert_eq!(response["behavior"], "deny");
        assert_eq!(response["message"], "not now");
        assert!(response.get("interrupt").is_none());

        events(&mut stream, &[asked]);
        let response = answered(&mut stream, "p1", Choice::Cancel, None);
        assert_eq!(response["behavior"], "deny");
        assert_eq!(response["interrupt"], true);
    }

    #[test]
    fn a_request_that_suggests_a_mode_remembers_the_mode_for_the_session_alone() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"control_request","request_id":"p2","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/p/x"},
                "permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}}),
            ],
        );
        assert_eq!(
            offered(&out),
            [
                (Choice::Allow, None),
                (
                    Choice::AllowSession,
                    Some("the acceptEdits permission mode for the rest of this session".into())
                ),
                (Choice::Deny, None),
                (Choice::Cancel, None),
            ]
        );
        assert!(stream.answer("p2", Choice::AllowAlways, None).is_err());
        let response = answered(&mut stream, "p2", Choice::AllowSession, None);
        assert_eq!(
            response["updatedPermissions"],
            json!([{"type":"setMode","mode":"acceptEdits","destination":"session"}])
        );
    }

    #[test]
    fn a_request_that_suggests_nothing_remembers_nothing() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"control_request","request_id":"p3","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"rm -rf build"}}}),
            ],
        );
        assert_eq!(
            offered(&out),
            [
                (Choice::Allow, None),
                (Choice::Deny, None),
                (Choice::Cancel, None),
            ]
        );
        assert!(
            stream.answer("p3", Choice::AllowSession, None).is_err(),
            "no rule is made up for the whole tool"
        );
        assert!(stream.answer("p3", Choice::AllowAlways, None).is_err());
        let response = answered(&mut stream, "p3", Choice::Allow, None);
        assert!(response.get("updatedPermissions").is_none());
    }

    #[test]
    fn a_control_request_this_side_does_not_handle_is_refused_not_left_waiting() {
        let mut stream = stream();
        let reading = stream.read(
            &json!({"type":"control_request","request_id":"h1","request":{"subtype":"hook_callback"}})
                .to_string(),
        );
        assert!(reading.events.is_empty());
        let answer: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        assert_eq!(answer["response"]["subtype"], "error");
        assert_eq!(answer["response"]["request_id"], "h1");
    }

    #[test]
    fn the_opening_registers_the_reads_only_hook_for_every_tool() {
        let mut stream = stream();
        let initialize: Value = serde_json::from_str(&stream.opening()[0]).unwrap();
        let hook = &initialize["request"]["hooks"]["PreToolUse"][0];
        assert_eq!(hook["matcher"], "*");
        assert_eq!(hook["hookCallbackIds"], json!([READS_ONLY_HOOK]));
    }

    /// What the reads-only hook decides for one use of `tool`.
    fn hook(stream: &mut Stream, tool: &str) -> Value {
        let reading = stream.read(
            &json!({
                "type": "control_request",
                "request_id": "h1",
                "request": {
                    "subtype": "hook_callback",
                    "callback_id": READS_ONLY_HOOK,
                    "input": { "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": {} },
                    "tool_use_id": "c1",
                },
            })
            .to_string(),
        );
        assert!(reading.events.is_empty());
        let answer: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        assert_eq!(answer["response"]["subtype"], "success");
        assert_eq!(answer["response"]["request_id"], "h1");
        answer["response"]["response"].clone()
    }

    /// A stream of the session `token` in a run of Quick fix, begun by
    /// "lead" with "rev" its reviewer, and the home and folder it is in.
    fn in_a_run(
        label: &str,
        token: &str,
    ) -> (Stream, crate::scratch::Scratch, crate::scratch::Scratch) {
        let (home, folder) =
            crate::run::tests::started(label, crate::team::QUICK_FIX, &[("rev", "Reviewer", true)]);
        let mut stream = stream();
        stream.run = Some((home.to_path_buf(), token.to_string()));
        (stream, home, folder)
    }

    /// What the hooks decide for one call back of `callback` with `input`.
    fn called_back(stream: &mut Stream, callback: &str, input: Value) -> Value {
        let reading = stream.read(
            &json!({
                "type": "control_request",
                "request_id": "h1",
                "request": { "subtype": "hook_callback", "callback_id": callback, "input": input },
            })
            .to_string(),
        );
        let answer: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        assert_eq!(answer["response"]["subtype"], "success");
        answer["response"]["response"].clone()
    }

    fn bash(command: &str) -> Value {
        json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": command } })
    }

    #[test]
    fn a_session_in_a_held_run_is_refused_a_push_or_a_pull_request() {
        for token in ["lead", "rev"] {
            let (mut stream, _home, _folder) = in_a_run(&format!("stream-push-{token}"), token);
            let refused = called_back(&mut stream, READS_ONLY_HOOK, bash("git push origin main"));
            assert_eq!(refused["hookSpecificOutput"]["permissionDecision"], "deny");
            let reason = refused["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap();
            assert!(reason.starts_with("Handing over is held: "), "{reason}");
            assert_eq!(
                called_back(&mut stream, READS_ONLY_HOOK, bash("git status")),
                json!({})
            );
        }
        let (mut stream, home, _folder) = in_a_run("stream-push-waived", "lead");
        crate::run::tests::waived(&home, 1, "Checked it myself.").unwrap();
        assert_eq!(
            called_back(&mut stream, READS_ONLY_HOOK, bash("gh pr create --fill")),
            json!({}),
            "a waived gate holds nothing"
        );
        let mut outside = self::stream();
        assert_eq!(
            called_back(&mut outside, READS_ONLY_HOOK, bash("git push")),
            json!({}),
            "a session in no run pushes"
        );
    }

    /// Claude Code calls the session's PreToolUse hook for a subagent's
    /// tool calls too, naming the subagent, in the shape 2.1.330 sends: a
    /// lead's subagent is held from handing over as the lead is.
    #[test]
    fn a_subagent_of_a_held_lead_is_refused_a_pull_request() {
        let (mut stream, _home, _folder) = in_a_run("stream-subagent-push", "lead");
        let reading = stream.read(
            &json!({
                "type": "control_request",
                "request_id": "h1",
                "request": {
                    "subtype": "hook_callback",
                    "callback_id": READS_ONLY_HOOK,
                    "input": {
                        "hook_event_name": "PreToolUse",
                        "tool_name": "Bash",
                        "tool_input": { "command": "gh pr create --fill" },
                        "agent_id": "a91f5de28f08fa653",
                        "agent_type": "general-purpose",
                    },
                    "tool_use_id": "toolu_sub",
                },
            })
            .to_string(),
        );
        let answer: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        let decided = &answer["response"]["response"]["hookSpecificOutput"];
        assert_eq!(decided["permissionDecision"], "deny");
        assert!(decided["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .starts_with("Handing over is held: "));
    }

    #[test]
    fn reading_only_in_a_held_run_is_refused_a_push_and_left_its_other_commands() {
        let (mut stream, home, _folder) = in_a_run("stream-push-reads-only", "rev");
        stream.control(&Control::SetReadsOnly(true)).unwrap();
        let refused = called_back(&mut stream, READS_ONLY_HOOK, bash("git push origin main"));
        assert_eq!(refused["hookSpecificOutput"]["permissionDecision"], "deny");
        let reason = refused["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap();
        assert!(reason.starts_with("Handing over is held: "), "{reason}");
        assert_eq!(
            called_back(&mut stream, READS_ONLY_HOOK, bash("git diff")),
            json!({}),
            "a command that hands nothing over is left to the mode"
        );
        crate::run::tests::waived(&home, 1, "Checked it myself.").unwrap();
        assert_eq!(
            called_back(&mut stream, READS_ONLY_HOOK, bash("git push origin main")),
            json!({}),
            "a waived gate holds nothing, and a command is the mode's"
        );
        assert_eq!(
            hook(&mut stream, "Edit")["hookSpecificOutput"]["permissionDecision"],
            "deny"
        );
    }

    #[test]
    fn a_held_lead_is_sent_back_once_each_time_it_would_stop() {
        let (mut stream, home, _folder) = in_a_run("stream-stop", "lead");
        let initialize: Value = serde_json::from_str(&stream.opening()[0]).unwrap();
        assert_eq!(
            initialize["request"]["hooks"]["Stop"][0]["hookCallbackIds"],
            json!([TEAM_HOLD_HOOK])
        );
        let stop = |active: bool| json!({ "hook_event_name": "Stop", "stop_hook_active": active });
        let sent_back = called_back(&mut stream, TEAM_HOLD_HOOK, stop(false));
        assert_eq!(sent_back["decision"], "block");
        assert!(sent_back["reason"]
            .as_str()
            .unwrap()
            .starts_with("Handing over is held: "));
        assert_eq!(
            called_back(&mut stream, TEAM_HOLD_HOOK, stop(true)),
            json!({}),
            "a turn already sent back ends"
        );
        let (mut member, _home, _folder) = in_a_run("stream-stop-member", "rev");
        assert_eq!(
            called_back(&mut member, TEAM_HOLD_HOOK, stop(false)),
            json!({})
        );
        crate::run::tests::waived(&home, 1, "Checked it myself.").unwrap();
        assert_eq!(
            called_back(&mut stream, TEAM_HOLD_HOOK, stop(false)),
            json!({})
        );

        let mut outside = self::stream();
        let initialize: Value = serde_json::from_str(&outside.opening()[0]).unwrap();
        assert!(initialize["request"]["hooks"].get("Stop").is_none());
    }

    #[test]
    fn a_held_lead_is_sent_back_only_where_something_the_gate_is_for_was_done() {
        use crate::run::tests::{commit, write};
        let (mut stream, home, folder) = in_a_run("stream-stop-work", "lead");
        write(&folder, "src/main.rs", "fn main() { before() }\n");
        let stop = |stream: &mut Stream, active: bool| {
            let input = json!({ "hook_event_name": "Stop", "stop_hook_active": active });
            called_back(stream, TEAM_HOLD_HOOK, input)
        };
        // A turn's end: sent back once, then let stop, or let stop at once.
        let ends = |stream: &mut Stream| {
            let held = stop(stream, false)["decision"] == "block";
            if held {
                assert_eq!(stop(stream, true), json!({}), "sent back once");
            }
            events(stream, &[result()]);
            held
        };

        events(&mut stream, &[init()]);
        assert!(
            !ends(&mut stream),
            "a turn that only answered a question ends"
        );
        events(&mut stream, &[init()]);
        write(&folder, "src/main.rs", "fn main() { edited() }\n");
        assert!(ends(&mut stream));
        events(&mut stream, &[init()]);
        assert!(!ends(&mut stream), "a question after a stop");

        events(&mut stream, &[init()]);
        commit(&folder);
        assert!(ends(&mut stream), "a turn that only committed is sent back");

        events(&mut stream, &[init()]);
        let refused = called_back(&mut stream, READS_ONLY_HOOK, bash("git push origin main"));
        assert_eq!(refused["hookSpecificOutput"]["permissionDecision"], "deny");
        assert!(ends(&mut stream));
        events(&mut stream, &[init()]);
        assert!(
            !ends(&mut stream),
            "a push refused before the last stop counts no more"
        );

        // Turns cut short, one even after its stop was let through, leave
        // their change to the next.
        let interrupted = json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":1,"terminal_reason":"aborted_streaming"});
        let limited = json!({"type":"result","subtype":"success","is_error":true,"api_error":USAGE_LIMIT,"result":"limit"});
        for (at, cut) in [interrupted, limited].into_iter().enumerate() {
            events(&mut stream, &[init()]);
            write(&folder, "src/main.rs", &format!("// cut short {at}\n"));
            assert_eq!(stop(&mut stream, true), json!({}));
            events(&mut stream, &[cut, init()]);
            assert!(ends(&mut stream), "continued with no change");
            events(&mut stream, &[init()]);
            assert!(!ends(&mut stream));
        }

        // A change between turns, and a session started again since.
        write(&folder, "src/main.rs", "fn main() { between() }\n");
        let mut stream = self::stream();
        stream.run = Some((home.to_path_buf(), "lead".into()));
        events(&mut stream, &[init()]);
        assert!(ends(&mut stream));
        events(&mut stream, &[init()]);
        assert!(!ends(&mut stream), "held once");
    }

    fn tool_used(call: &str, agent: Option<&str>) -> Value {
        let mut input =
            json!({ "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_use_id": call });
        if let Some(agent) = agent {
            input["agent_id"] = json!(agent);
        }
        input
    }

    #[test]
    fn the_wrap_up_hook_is_registered_only_with_a_figure() {
        let mut stream = stream();
        let initialize: Value = serde_json::from_str(&stream.opening()[0]).unwrap();
        assert!(initialize["request"]["hooks"].get("PostToolUse").is_none());
        let mut wrapping = self::stream();
        wrapping.wrap_up_at = Some(300_000);
        let initialize: Value = serde_json::from_str(&wrapping.opening()[0]).unwrap();
        for event in ["PostToolUse", "PostToolUseFailure"] {
            let hook = &initialize["request"]["hooks"][event][0];
            assert_eq!(hook["matcher"], "*", "{event}");
            assert_eq!(hook["hookCallbackIds"], json!([WRAP_UP_HOOK]), "{event}");
        }
    }

    #[test]
    fn a_failed_tool_past_the_figure_is_told_to_wrap_up_in_its_own_event() {
        let mut stream = stream();
        stream.wrap_up_at = Some(300_000);
        stream.context.0 = Some(305_000);
        let mut failed = tool_used("c1", None);
        failed["hook_event_name"] = json!("PostToolUseFailure");
        let told = called_back(&mut stream, WRAP_UP_HOOK, failed);
        assert_eq!(
            told["hookSpecificOutput"]["hookEventName"],
            "PostToolUseFailure"
        );
        assert_eq!(
            told["hookSpecificOutput"]["additionalContext"],
            WRAP_UP_TOLD
        );
    }

    #[test]
    fn a_turn_that_ends_past_the_figure_without_going_on_is_told_again_in_the_next() {
        let mut stream = stream();
        stream.wrap_up_at = Some(300_000);
        stream.context.0 = Some(305_000);
        assert!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c1", None))["hookSpecificOutput"]
                .is_object()
        );
        stream.read(&result().to_string());
        assert!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c2", None))["hookSpecificOutput"]
                .is_object(),
            "a turn woken past the figure, by a background task, is told too"
        );
    }

    #[test]
    fn a_lead_its_team_holds_is_not_told_to_wrap_up() {
        let (mut stream, _home, _folder) = in_a_run("stream-wrap-up-held", "lead");
        stream.wrap_up_at = Some(300_000);
        stream.context.0 = Some(305_000);
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c1", None)),
            json!({}),
            "its stop would be refused"
        );
        assert!(!stream.wrap_up_told, "told once the hold lets it stop");
    }

    #[test]
    fn a_lead_woken_with_a_gate_open_is_not_told_to_wrap_up_at_its_first_tool() {
        let (mut stream, home, folder) = in_a_run("stream-wrap-up-woken", "lead");
        crate::run::tests::write(&folder, "src/main.rs", "fn main() { before() }\n");
        stream.wrap_up_at = Some(300_000);
        events(&mut stream, &[init()]);
        stream.context.0 = Some(305_000);
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c1", None)),
            json!({}),
            "it has the verdict to ask for, though the turn changed nothing"
        );
        crate::run::tests::waived(&home, 1, "Checked it myself.").unwrap();
        assert!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c2", None))["hookSpecificOutput"]
                .is_object(),
            "no gate holds it any more"
        );
    }

    #[test]
    fn a_turn_past_its_figure_is_told_to_wrap_up_once_for_each_crossing() {
        let mut stream = stream();
        stream.wrap_up_at = Some(300_000);
        stream.context.0 = Some(299_999);
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c1", None)),
            json!({})
        );
        stream.context.0 = Some(300_500);
        let told = called_back(&mut stream, WRAP_UP_HOOK, tool_used("c2", None));
        assert_eq!(told["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert_eq!(
            told["hookSpecificOutput"]["additionalContext"],
            WRAP_UP_TOLD
        );
        stream.context.0 = Some(320_000);
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c3", None)),
            json!({}),
            "told once while it stays past the figure"
        );
        stream.context.0 = Some(60_000);
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c4", None)),
            json!({})
        );
        stream.context.0 = Some(301_000);
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c5", None))["hookSpecificOutput"]
                ["additionalContext"],
            WRAP_UP_TOLD,
            "a new crossing after a compaction is told again"
        );
    }

    #[test]
    fn a_subagent_past_the_figure_is_not_told_to_wrap_up() {
        let mut stream = stream();
        stream.wrap_up_at = Some(300_000);
        stream.context.0 = Some(310_000);
        stream
            .calls
            .insert("sub-call".to_string(), Some("task-1".to_string()));
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("sub-call", None)),
            json!({})
        );
        assert_eq!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c9", Some("agent-1"))),
            json!({})
        );
        assert!(
            called_back(&mut stream, WRAP_UP_HOOK, tool_used("c10", None))["hookSpecificOutput"]
                .is_object(),
            "the main conversation is still told"
        );
        let mut none = self::stream();
        none.context.0 = Some(900_000);
        assert_eq!(
            called_back(&mut none, WRAP_UP_HOOK, tool_used("c1", None)),
            json!({})
        );
    }

    #[test]
    fn a_lead_sent_back_by_its_team_is_told_why_in_chords_words() {
        let (mut stream, _home, _folder) = in_a_run("stream-stop-told", "lead");
        let stop = json!({ "hook_event_name": "Stop", "stop_hook_active": false });
        let sent_back = called_back(&mut stream, TEAM_HOLD_HOOK, stop);
        let reason = sent_back["reason"].as_str().unwrap().to_string();
        let out = events(&mut stream, &[stop_feedback(&reason), stop_hook_error()]);
        let [Event::Notice { level, message, .. }] = &notices(&out)[..] else {
            panic!("one notice: {out:?}");
        };
        assert_eq!(*level, NoticeLevel::Info);
        assert!(
            message.starts_with("Chord sent this lead back to work. Handing over is held: "),
            "{message}"
        );
        assert!(!message.contains("gates tool"), "{message}");
        assert!(!message.contains("ctrl+"), "{message}");
    }

    #[test]
    fn reading_only_refuses_writes_leaves_reads_and_puts_the_rest_to_the_user() {
        let mut stream = stream();
        for tool in ["Edit", "Bash", "mcp__workbench__send"] {
            assert_eq!(
                hook(&mut stream, tool),
                json!({}),
                "off, the mode decides {tool}"
            );
        }

        let Sending::Local { reply, events } =
            stream.control(&Control::SetReadsOnly(true)).unwrap()
        else {
            panic!("reading only is this side's to keep");
        };
        assert_eq!(reply, json!({ "readsOnly": true }));
        assert_eq!(events, vec![Event::ReadsOnly { on: true }]);
        for tool in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
            let decided = hook(&mut stream, tool);
            assert_eq!(
                decided["hookSpecificOutput"]["permissionDecision"], "deny",
                "{tool}"
            );
            assert_eq!(decided["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        }
        for tool in ["mcp__chord__send", "mcp__github__create_issue", "Unheard"] {
            let decided = hook(&mut stream, tool);
            assert_eq!(
                decided["hookSpecificOutput"]["permissionDecision"], "ask",
                "{tool}"
            );
            assert_eq!(
                decided["hookSpecificOutput"]["permissionDecisionReason"],
                READS_ONLY_ASK
            );
        }
        for tool in [
            "Read",
            "Grep",
            "WebFetch",
            "Agent",
            "Task",
            "AskUserQuestion",
        ] {
            assert_eq!(
                hook(&mut stream, tool),
                json!({}),
                "{tool} is left to the mode"
            );
        }

        stream.control(&Control::SetReadsOnly(false)).unwrap();
        assert_eq!(hook(&mut stream, "Write"), json!({}));
        assert_eq!(hook(&mut stream, "Bash"), json!({}));
    }

    #[test]
    fn reading_only_leaves_a_command_and_the_workbench_s_contained_tools_to_the_mode() {
        let mut stream = stream();
        stream.attached = true;
        stream.control(&Control::SetReadsOnly(true)).unwrap();
        for tool in [
            "Bash",
            "Monitor",
            "TaskOutput",
            "TaskStop",
            "BashOutput",
            "KillShell",
            "mcp__chord__notes",
            "mcp__chord__note",
            "mcp__chord__sessions",
            "mcp__chord__wait",
            "mcp__chord__read",
            "mcp__chord__selection",
        ] {
            assert_eq!(
                hook(&mut stream, tool),
                json!({}),
                "{tool} is left to the mode"
            );
        }
        for tool in [
            "mcp__chord__start",
            "mcp__chord__send",
            "mcp__chord__stop",
            "mcp__chord__terminal",
            "mcp__chord__browser_snapshot",
            "mcp__chord__browser_console",
            "mcp__chord__browser_screenshot",
            "mcp__github__create_issue",
            "mcp__other__notes",
        ] {
            assert_eq!(
                hook(&mut stream, tool)["hookSpecificOutput"]["permissionDecision"],
                "ask",
                "{tool}"
            );
        }
    }

    /// A plugin's tool the plugin said only reads, and the workbench's own
    /// tools listed read-only, are allowed, reading only or not; a plugin's
    /// tool that said nothing is asked while reading only and left to the
    /// mode otherwise, and none is allowed where the workbench's server is
    /// not attached.
    #[test]
    fn a_tool_that_only_reads_is_allowed_in_every_mode() {
        let home = crate::scratch::Scratch::new("stream-plugin-reads");
        let path = crate::plugins::tools_path(&home);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let tool = |name: &str, read_only: bool| {
            json!({
                "name": format!("github_{name}"),
                "description": "",
                "inputSchema": { "type": "object", "properties": {} },
                "source": "chord-plugins-1",
                "plugin": "github",
                "tool": name,
                "readOnly": read_only,
            })
        };
        let tools = json!([tool("watch", true), tool("merge", false)]);
        std::fs::write(&path, tools.to_string()).unwrap();
        let reading = [
            "mcp__chord__github_watch",
            "mcp__chord__show",
            "mcp__chord__diff",
            "mcp__chord__present",
        ];
        let mut stream = stream();
        stream.home = Some(home.to_path_buf());
        stream.control(&Control::SetReadsOnly(true)).unwrap();
        for tool in reading {
            assert_eq!(decided(&mut stream, tool), "ask", "{tool} unattached");
        }
        stream.attached = true;
        for reads_only in [true, false] {
            stream.control(&Control::SetReadsOnly(reads_only)).unwrap();
            for tool in reading {
                assert_eq!(decided(&mut stream, tool), "allow", "{tool} {reads_only}");
            }
            let asked = if reads_only { "ask" } else { "" };
            assert_eq!(decided(&mut stream, "mcp__chord__github_merge"), asked);
            assert_eq!(decided(&mut stream, "mcp__other__github_watch"), asked);
            assert_eq!(decided(&mut stream, "mcp__other__show"), asked);
            assert_eq!(decided(&mut stream, "mcp__chord__notes"), "");
        }
        stream.home = None;
        assert_eq!(decided(&mut stream, "mcp__chord__github_watch"), "");
        assert_eq!(decided(&mut stream, "mcp__chord__show"), "allow");
    }

    #[test]
    fn reading_only_asks_a_tool_named_for_the_workbench_where_its_server_is_not_attached() {
        let mut stream = stream();
        stream.control(&Control::SetReadsOnly(true)).unwrap();
        for tool in ["mcp__chord__notes", "mcp__chord__read"] {
            assert_eq!(
                hook(&mut stream, tool)["hookSpecificOutput"]["permissionDecision"],
                "ask",
                "{tool}"
            );
        }
        assert_eq!(hook(&mut stream, "Bash"), json!({}));
    }

    /// What the reads-only hook decides for `tool`: "" where it leaves the
    /// tool to the mode, otherwise "deny" or "ask".
    fn decided(stream: &mut Stream, tool: &str) -> String {
        hook(stream, tool)["hookSpecificOutput"]["permissionDecision"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    #[test]
    fn reading_only_leaves_the_tools_of_a_team_s_run_to_the_mode() {
        for token in ["lead", "rev"] {
            let (mut stream, _home, _folder) =
                in_a_run(&format!("stream-run-tools-{token}"), token);
            stream.attached = true;
            stream.control(&Control::SetReadsOnly(true)).unwrap();
            for tool in ["plan", "gate_add", "keep", "hand_over", "verdict", "gates"] {
                assert_eq!(
                    decided(&mut stream, &format!("mcp__chord__{tool}")),
                    "",
                    "{token} {tool}"
                );
                assert_eq!(
                    decided(&mut stream, &format!("mcp__other__{tool}")),
                    "ask",
                    "{token} {tool}"
                );
            }
        }
    }

    /// What the reads-only hook decides for `tool` called with `session`
    /// as the session it names, from the session or from a subagent of it.
    fn delegated(stream: &mut Stream, tool: &str, session: Option<&str>, subagent: bool) -> String {
        let mut input =
            json!({ "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": {} });
        if let Some(session) = session {
            input["tool_input"]["session"] = json!(session);
        }
        if subagent {
            input["agent_id"] = json!("a91f5de28f08fa653");
            input["agent_type"] = json!("general-purpose");
        }
        called_back(stream, READS_ONLY_HOOK, input)["hookSpecificOutput"]["permissionDecision"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    const MEMBER: &str = "5e55a0de-0000-4000-8000-000000000001";

    /// A stream of the lead that reads only with the workbench's server
    /// attached, in a run whose reviewer "rev" is known as [`MEMBER`].
    fn a_lead_reading_only(
        label: &str,
    ) -> (Stream, crate::scratch::Scratch, crate::scratch::Scratch) {
        let (mut lead, home, folder) = in_a_run(label, "lead");
        crate::run::join(
            &home,
            "lead",
            "rev",
            "Reviewer",
            &folder,
            Some(MEMBER),
            true,
            "brief",
        )
        .unwrap();
        lead.attached = true;
        lead.control(&Control::SetReadsOnly(true)).unwrap();
        (lead, home, folder)
    }

    #[test]
    fn a_lead_reading_only_starts_writes_to_and_stops_its_members_unasked() {
        let delegating = ["mcp__chord__start", "mcp__chord__send", "mcp__chord__stop"];
        let (mut lead, home, _folder) = a_lead_reading_only("stream-lead-delegates");
        assert_eq!(decided(&mut lead, "mcp__chord__start"), "");
        for tool in ["mcp__chord__send", "mcp__chord__stop"] {
            assert_eq!(
                delegated(&mut lead, tool, Some(MEMBER), false),
                "",
                "{tool}"
            );
            assert_eq!(
                delegated(&mut lead, tool, Some("5e55a0de"), false),
                "",
                "{tool} prefix"
            );
        }
        assert_eq!(decided(&mut lead, "mcp__other__start"), "ask");
        assert_eq!(decided(&mut lead, "mcp__chord__terminal"), "ask");
        assert_eq!(decided(&mut lead, "mcp__chord__browser_snapshot"), "ask");
        assert_eq!(decided(&mut lead, "Edit"), "deny");
        assert_eq!(decided(&mut lead, "Write"), "deny");

        // A member that reads only, and a session in no run, are asked.
        let (mut member, _member_home, _member_folder) = in_a_run("stream-member-delegates", "rev");
        member.attached = true;
        member.control(&Control::SetReadsOnly(true)).unwrap();
        let mut outside = stream();
        outside.attached = true;
        outside.control(&Control::SetReadsOnly(true)).unwrap();
        for tool in delegating {
            assert_eq!(
                delegated(&mut member, tool, Some(MEMBER), false),
                "ask",
                "member {tool}"
            );
            assert_eq!(
                delegated(&mut outside, tool, Some(MEMBER), false),
                "ask",
                "outside {tool}"
            );
        }

        // Where the workbench attached no server, the names may be the
        // project's.
        lead.attached = false;
        for tool in delegating
            .into_iter()
            .chain(["mcp__chord__plan", "mcp__chord__gates"])
        {
            assert_eq!(decided(&mut lead, tool), "ask", "unattached {tool}");
        }
        lead.attached = true;

        // While agents are switched off the run holds nothing, and once it
        // ends the session leads none.
        crate::run::tests::agents_switched(&home, false);
        for tool in delegating {
            assert_eq!(decided(&mut lead, tool), "ask", "agents off {tool}");
        }
        crate::run::tests::agents_switched(&home, true);
        assert_eq!(
            delegated(&mut lead, "mcp__chord__send", Some(MEMBER), false),
            ""
        );
        assert!(crate::run::end(&home, "lead").unwrap());
        for tool in delegating {
            assert_eq!(
                delegated(&mut lead, tool, Some(MEMBER), false),
                "ask",
                "ended {tool}"
            );
        }
    }

    #[test]
    fn a_lead_reading_only_is_asked_before_a_send_or_a_stop_to_a_session_outside_its_run() {
        let (mut lead, home, folder) = a_lead_reading_only("stream-lead-outside");
        for tool in ["mcp__chord__send", "mcp__chord__stop"] {
            // Named by no one, by too little of an id, or by an id no
            // member of the run has: a session it started outside the run.
            for session in [
                None,
                Some(""),
                Some("5e55a0d"),
                Some("0badc0de-0000-4000-8000-000000000002"),
            ] {
                assert_eq!(
                    delegated(&mut lead, tool, session, false),
                    "ask",
                    "{tool} {session:?}"
                );
            }
        }
        // A start that names more than one member names none.
        let other = "5e55a0de-0000-4000-8000-000000000003";
        crate::run::join(
            &home,
            "lead",
            "rev2",
            "Reviewer",
            &folder,
            Some(other),
            true,
            "brief",
        )
        .unwrap();
        for tool in ["mcp__chord__send", "mcp__chord__stop"] {
            assert_eq!(
                delegated(&mut lead, tool, Some("5e55a0de"), false),
                "ask",
                "{tool}"
            );
            assert_eq!(delegated(&mut lead, tool, Some(other), false), "", "{tool}");
        }
        // A member of another lead's run is not this lead's.
        let elsewhere = "e15e0000-0000-4000-8000-000000000004";
        let team = crate::run::tests::team(crate::team::QUICK_FIX);
        crate::run::test_begin(&home, "lead2", &team, &folder).unwrap();
        crate::run::join(
            &home,
            "lead2",
            "rev3",
            "Reviewer",
            &folder,
            Some(elsewhere),
            true,
            "brief",
        )
        .unwrap();
        assert_eq!(
            delegated(&mut lead, "mcp__chord__send", Some(elsewhere), false),
            "ask"
        );
        assert_eq!(
            delegated(&mut lead, "mcp__chord__send", Some(MEMBER), false),
            ""
        );
    }

    #[test]
    fn a_lead_reading_only_writes_unasked_to_a_member_that_went_on_under_a_new_id() {
        let (mut lead, home, _folder) = a_lead_reading_only("stream-lead-went-on");
        let fresh = "9e990c1d-0000-4000-8000-000000000002";
        crate::run::went_on(&home, "rev", fresh).unwrap();
        for tool in ["mcp__chord__send", "mcp__chord__stop"] {
            for session in [fresh, MEMBER, &fresh[..8], &MEMBER[..8]] {
                assert_eq!(
                    delegated(&mut lead, tool, Some(session), false),
                    "",
                    "{tool} {session}"
                );
            }
            for session in ["9e990c1", "0badc0de-0000-4000-8000-000000000003"] {
                assert_eq!(
                    delegated(&mut lead, tool, Some(session), false),
                    "ask",
                    "{tool} {session}"
                );
            }
        }
    }

    #[test]
    fn a_subagent_of_a_lead_reading_only_delegates_as_the_lead_does() {
        let (mut lead, _home, _folder) = a_lead_reading_only("stream-lead-subagent");
        assert_eq!(delegated(&mut lead, "mcp__chord__start", None, true), "");
        assert_eq!(
            delegated(&mut lead, "mcp__chord__send", Some(MEMBER), true),
            ""
        );
        assert_eq!(
            delegated(
                &mut lead,
                "mcp__chord__send",
                Some("0badc0de-0000-4000-8000-000000000002"),
                true
            ),
            "ask"
        );
        assert_eq!(delegated(&mut lead, "Edit", None, true), "deny");
    }

    #[test]
    fn a_lead_reading_only_is_asked_where_its_run_cannot_be_read() {
        let (mut lead, home, _folder) = a_lead_reading_only("stream-lead-unread");
        let store = crate::run::folder(&home);
        for entry in std::fs::read_dir(&store).unwrap().flatten() {
            std::fs::remove_file(entry.path()).unwrap();
        }
        std::fs::write(store.join(crate::run::FILE), "not a database, not at all").unwrap();
        assert_eq!(
            delegated(&mut lead, "mcp__chord__start", None, false),
            "ask"
        );
        for tool in ["mcp__chord__send", "mcp__chord__stop"] {
            assert_eq!(
                delegated(&mut lead, tool, Some(MEMBER), false),
                "ask",
                "{tool}"
            );
        }
        assert_eq!(decided(&mut lead, "mcp__chord__gates"), "");
    }

    #[test]
    fn a_connector_s_tools_are_named_without_the_claude_apps_prefix() {
        for (name, shown) in [
            (
                "mcp__claude_ai_Linear__list_issues",
                "mcp__Linear__list_issues",
            ),
            ("mcp__github__create_issue", "mcp__github__create_issue"),
            ("mcp__claude_ai___x", "mcp__claude_ai___x"),
            ("mcp__claude_ai_Linear", "mcp__claude_ai_Linear"),
            ("claude_ai_Linear", "claude_ai_Linear"),
            ("mcp__claude_ai_chord__wait", "mcp__claude_ai_chord__wait"),
            ("mcp__claude_ai_Chord__send", "mcp__claude_ai_Chord__send"),
            ("Bash", "Bash"),
        ] {
            assert_eq!(shown_tool(name), shown, "{name}");
        }
        for earlier in [crate::migrate::OLD_SERVER, crate::migrate::OLD_SERVER_KEY] {
            let name = format!("mcp__claude_ai_{earlier}__start");
            assert_eq!(shown_tool(&name), name);
        }
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[json!({"type":"assistant","message":{"id":"m1","content":[
                {"type":"tool_use","id":"t1","name":"mcp__claude_ai_Linear__list_issues","input":{}}]}})],
        );
        assert!(
            out.iter().any(|event| matches!(event, Event::ToolStarted { name, kind: ToolKind::Mcp, .. } if name == "mcp__Linear__list_issues")),
            "{out:?}"
        );
        let asked = stream.read(
            &json!({
                "type": "control_request",
                "request_id": "r1",
                "request": {
                    "subtype": "can_use_tool",
                    "tool_name": "mcp__claude_ai_Linear__list_issues",
                    "input": {},
                    "tool_use_id": "t1",
                },
            })
            .to_string(),
        );
        assert!(
            matches!(
                &asked.events[..],
                [Event::PermissionAsked { tool, requested: Some(requested), .. }]
                    if tool == "mcp__Linear__list_issues"
                        && requested == "mcp__claude_ai_Linear__list_issues"
            ),
            "{:?}",
            asked.events
        );
    }

    #[test]
    fn an_ask_the_reads_only_hook_made_says_so() {
        let mut stream = stream();
        let ask = |stream: &mut Stream, id: &str, reason: Value| {
            stream.read(
                &json!({
                    "type": "control_request",
                    "request_id": id,
                    "request": {
                        "subtype": "can_use_tool",
                        "tool_name": "mcp__github__create_issue",
                        "input": { "title": "x" },
                        "tool_use_id": "c1",
                        "decision_reason": reason,
                        "decision_reason_type": "hook",
                    },
                })
                .to_string(),
            )
        };
        let reading = ask(&mut stream, "r1", json!(READS_ONLY_ASK));
        assert!(
            matches!(&reading.events[..], [Event::PermissionAsked { reads_only: true, tool, .. }] if tool == "mcp__github__create_issue"),
            "{:?}",
            reading.events
        );
        let reading = ask(&mut stream, "r2", Value::Null);
        assert!(
            matches!(
                &reading.events[..],
                [Event::PermissionAsked {
                    reads_only: false,
                    ..
                }]
            ),
            "{:?}",
            reading.events
        );
    }

    fn interrupt(stream: &mut Stream) -> String {
        let Sending::Request { key, .. } = stream.control(&Control::Interrupt).unwrap() else {
            panic!("an interrupt asks the agent");
        };
        key
    }

    /// A turn of `M1` running, `M2` and `M3` waiting, on an agent that says
    /// it sends now itself.
    fn sending_now_agent() -> Stream {
        let mut stream = stream();
        sent(&mut stream, M1);
        events(
            &mut stream,
            &[
                lifecycle(M1, "started"),
                json!({"type":"system","subtype":"init","model":"haiku","permissionMode":"default",
                       "capabilities":["interrupt_receipt_v1","interrupt_send_now_v1"]}),
            ],
        );
        sent(&mut stream, M2);
        sent(&mut stream, M3);
        stream
    }

    fn send_now(stream: &mut Stream, last: &str) -> (Value, String) {
        let Sending::Request { line, key } = stream.send_now(last).unwrap() else {
            panic!("sending now asks the agent");
        };
        (serde_json::from_str(&line).unwrap(), key)
    }

    #[test]
    fn the_agent_s_own_send_now_names_the_last_waiting_message() {
        let mut stream = sending_now_agent();
        let (line, key) = send_now(&mut stream, M3);
        assert_eq!(
            line["request"],
            json!({"subtype": "interrupt", "send_now": true, "message_uuid": M3})
        );
        // As the real agent answers it for a command in the foreground:
        // the turn stops, and both start the next together.
        let reading = readings(
            &mut stream,
            &[
                json!({"type":"control_response","response":{"subtype":"success","request_id":key,
                       "response":{"still_queued":[M2, M3],"send_now":"stopped"}}}),
                json!({"type":"result","subtype":"error_during_execution","is_error":false}),
                lifecycle(M2, "started"),
                lifecycle(M3, "started"),
                init(),
            ],
        );
        assert_eq!(
            reading.replies,
            vec![(key, Ok(json!({"sendNow": "stopped"})))]
        );
        assert_eq!(go_on_lines(&reading.writes), 1, "{:?}", reading.writes);
        assert!(
            reading.events.iter().any(|e| matches!(
                e,
                Event::TurnEnded {
                    outcome: Outcome::Interrupted,
                    ..
                }
            )),
            "{:?}",
            reading.events
        );
        assert_eq!(
            started(&reading.events),
            vec![vec![M2.to_string(), M3.to_string()]]
        );
    }

    #[test]
    fn a_send_now_the_agent_refuses_stops_nothing() {
        let mut stream = sending_now_agent();
        let (_, key) = send_now(&mut stream, M3);
        let reading = readings(
            &mut stream,
            &[
                json!({"type":"control_response","response":{"subtype":"error","request_id":key,
                       "error":"the agent is busy"}}),
                // The turn then fails on its own, as an older agent says it.
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["the API failed"]}),
            ],
        );
        assert_eq!(go_on_lines(&reading.writes), 0);
        assert_eq!(
            reading.replies,
            vec![(key, Err("the agent is busy".to_string()))]
        );
        assert!(
            reading.events.iter().any(|e| matches!(
                e,
                Event::TurnEnded {
                    outcome: Outcome::Failed,
                    ..
                }
            )),
            "{:?}",
            reading.events
        );
    }

    #[test]
    fn a_send_now_the_turn_takes_in_or_finds_nothing_for_stops_nothing() {
        for (said, told) in [
            ("delivering", "delivering"),
            ("nothing_waiting", "nothingWaiting"),
        ] {
            let mut stream = sending_now_agent();
            let (_, key) = send_now(&mut stream, M3);
            let reading = readings(
                &mut stream,
                &[
                    json!({"type":"control_response","response":{"subtype":"success","request_id":key,
                           "response":{"still_queued":[M2, M3],"send_now":said}}}),
                    // A turn that then fails is not taken for one stopped.
                    json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["the API failed"]}),
                ],
            );
            assert_eq!(go_on_lines(&reading.writes), 0);
            assert_eq!(reading.replies, vec![(key, Ok(json!({"sendNow": told})))]);
            assert!(
                reading.events.iter().any(|e| matches!(
                    e,
                    Event::TurnEnded {
                        outcome: Outcome::Failed,
                        ..
                    }
                )),
                "{said}: {:?}",
                reading.events
            );
        }
    }

    #[test]
    fn sending_now_interrupts_the_turn_and_the_waiting_message_starts_the_next() {
        // As the real agent does: the interrupt leaves the message queued,
        // the turn ends aborted, and the message starts a turn at once.
        let mut stream = stream();
        sent(&mut stream, M1);
        events(&mut stream, &[lifecycle(M1, "started"), init()]);
        sent(&mut stream, M2);
        let Sending::Request { line, key } = stream.control(&Control::SendNow).unwrap() else {
            panic!("sending now asks the agent");
        };
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(line["request"]["subtype"], "interrupt");
        let reading = readings(
            &mut stream,
            &[
                lifecycle(M2, "queued"),
                json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"still_queued":[M2]}}}),
                json!({"type":"result","subtype":"error_during_execution","is_error":false,"terminal_reason":"aborted_tools"}),
                lifecycle(M1, "cancelled"),
                lifecycle(M2, "started"),
                init(),
            ],
        );
        assert_eq!(go_on_lines(&reading.writes), 1, "{:?}", reading.writes);
        let line: Value = serde_json::from_str(
            reading
                .writes
                .iter()
                .find(|line| line.contains(STOPPED_TO_DELIVER))
                .unwrap(),
        )
        .unwrap();
        // A user message with no id of ours.
        assert_eq!(line["type"], "user");
        assert_eq!(line["uuid"], Value::Null);
        let out = reading.events;
        assert!(
            out.iter().any(|e| matches!(
                e,
                Event::TurnEnded {
                    outcome: Outcome::Interrupted,
                    ..
                }
            )),
            "{out:?}"
        );
        assert_eq!(started(&out), vec![vec![M2.to_string()]]);
    }

    /// How many of the lines written say why a turn was stopped.
    fn go_on_lines(writes: &[String]) -> usize {
        writes
            .iter()
            .filter(|line| line.contains(STOPPED_TO_DELIVER))
            .count()
    }

    /// What the agent says as it stops a turn of `M1` for an interrupt.
    fn stopped_turn(key: &str) -> [Value; 2] {
        [
            json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"still_queued":[]}}}),
            json!({"type":"result","subtype":"error_during_execution","is_error":false,"terminal_reason":"aborted_tools"}),
        ]
    }

    #[test]
    fn a_plain_interrupt_says_nothing_more() {
        let mut stream = sending_now_agent();
        let key = interrupt(&mut stream);
        let reading = readings(&mut stream, &stopped_turn(&key));
        assert_eq!(go_on_lines(&reading.writes), 0, "{:?}", reading.writes);
        assert_eq!(stream.after_delivery(), None);
    }

    #[test]
    fn a_stop_for_held_messages_says_why_once_they_are_written() {
        let mut stream = sending_now_agent();
        let Sending::Request { key, .. } = stream.stop_to_deliver().unwrap() else {
            panic!("stopping asks the agent");
        };
        let reading = readings(&mut stream, &stopped_turn(&key));
        assert_eq!(go_on_lines(&reading.writes), 0, "{:?}", reading.writes);
        let line = stream.after_delivery().expect("a line");
        assert!(line.contains(STOPPED_TO_DELIVER), "{line}");
        assert_eq!(stream.after_delivery(), None);
    }

    fn withdraw(stream: &mut Stream, message: &str) -> (Value, String) {
        let Sending::Request { line, key } =
            stream.control(&Control::Withdraw(message.into())).unwrap()
        else {
            panic!("taking a message back asks the agent");
        };
        (serde_json::from_str(&line).unwrap(), key)
    }

    #[test]
    fn a_message_taken_back_is_withdrawn_once_the_agent_lets_go_of_it() {
        let mut stream = stream();
        sent(&mut stream, M1);
        events(&mut stream, &[lifecycle(M1, "started"), init()]);
        sent(&mut stream, M2);
        let (line, key) = withdraw(&mut stream, M2);
        assert_eq!(line["request"]["subtype"], "cancel_async_message");
        assert_eq!(line["request"]["message_uuid"], M2);
        let reading = readings(
            &mut stream,
            &[
                lifecycle(M2, "cancelled"),
                json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"cancelled":true}}}),
            ],
        );
        assert_eq!(
            reading.events,
            vec![Event::message(M2, MessageState::Withdrawn, None)]
        );
        assert_eq!(reading.replies, vec![(key, Ok(json!({"cancelled":true})))]);
    }

    #[test]
    fn a_message_the_agent_took_before_it_could_be_taken_back_says_so() {
        let mut stream = stream();
        sent(&mut stream, M1);
        events(&mut stream, &[lifecycle(M1, "started"), init()]);
        sent(&mut stream, M2);
        let (_, key) = withdraw(&mut stream, M2);
        let reading = readings(
            &mut stream,
            &[
                lifecycle(M2, "started"),
                json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"cancelled":false}}}),
            ],
        );
        assert_eq!(
            reading.replies,
            vec![(key, Err("the agent has taken the message already".into()))]
        );
        // Taken now, and refused before the agent is asked.
        assert!(stream.control(&Control::Withdraw(M2.into())).is_err());
        // A cancel the agent makes later is its own: dropped, not withdrawn.
        sent(&mut stream, M3);
        let out = events(&mut stream, &[lifecycle(M3, "cancelled")]);
        assert!(
            matches!(
                &out[0],
                Event::Message {
                    state: MessageState::Dropped,
                    ..
                }
            ),
            "{out:?}"
        );
    }

    #[test]
    fn an_interrupted_turn_says_so_and_a_failed_one_says_why() {
        let mut stream = stream();
        events(&mut stream, &[init()]);
        interrupt(&mut stream);
        let out = events(
            &mut stream,
            &[
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"result":""}),
            ],
        );
        assert!(matches!(
            out[0],
            Event::TurnEnded {
                outcome: Outcome::Interrupted,
                error: None,
                ..
            }
        ));
        let out = events(
            &mut stream,
            &[
                json!({"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login","total_cost_usd":0,"usage":{"input_tokens":3}}),
            ],
        );
        let Event::TurnEnded {
            outcome,
            error,
            usage,
            ..
        } = &out[1]
        else {
            panic!("{out:?}");
        };
        assert_eq!(*outcome, Outcome::Failed);
        assert_eq!(error.as_deref(), Some("Not logged in · Please run /login"));
        assert_eq!(usage.as_ref().unwrap().input_tokens, 3);
    }

    fn finished_answer() -> Value {
        json!({"type":"assistant","message":{"id":"a","stop_reason":"end_turn",
            "content":[{"type":"text","text":"All done."}]}})
    }

    fn flagged_result() -> Value {
        json!({"type":"result","subtype":"success","is_error":true,"result":"All done.","errors":[]})
    }

    fn turn_end(stream: &mut Stream, lines: &[Value]) -> (Outcome, Option<String>) {
        events(stream, lines)
            .into_iter()
            .find_map(|event| match event {
                Event::TurnEnded { outcome, error, .. } => Some((outcome, error)),
                _ => None,
            })
            .expect("turn ended")
    }

    #[test]
    fn a_flagged_result_repeating_the_finished_main_answer_is_done() {
        let mut stream = stream();
        let mut child = synthetic("child");
        child["parent_tool_use_id"] = json!("call");
        assert_eq!(
            turn_end(&mut stream, &[finished_answer(), child, flagged_result()]),
            (Outcome::Done, None)
        );
        assert_eq!(
            turn_end(&mut stream, &[flagged_result()]).0,
            Outcome::Failed
        );
    }

    #[test]
    fn a_flagged_result_can_follow_the_main_messages_final_delta() {
        let mut answer = finished_answer();
        answer["message"]["stop_reason"] = Value::Null;
        let start =
            json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"a"}}});
        for (parent, expected) in [(None, Outcome::Done), (Some("child"), Outcome::Failed)] {
            let delta = json!({"type":"stream_event","parent_tool_use_id":parent,
                "event":{"type":"message_delta","delta":{"stop_reason":"end_turn"}}});
            let lines = [start.clone(), answer.clone(), delta, flagged_result()];
            assert_eq!(turn_end(&mut stream(), &lines).0, expected);
        }
    }

    #[test]
    fn a_flagged_result_needs_a_normal_last_answer_and_no_other_error() {
        let mut child = finished_answer();
        child["parent_tool_use_id"] = json!("child");
        assert_eq!(
            turn_end(&mut stream(), &[child, flagged_result()]).0,
            Outcome::Failed
        );

        let mut tool = finished_answer();
        tool["message"]["stop_reason"] = json!("tool_use");
        let mut notice = synthetic("All done.");
        notice["message"]["stop_reason"] = json!("end_turn");
        let mut api = finished_answer();
        api["error"] = json!("authentication_failed");
        let mut marked = finished_answer();
        marked["isApiErrorMessage"] = json!(true);
        for last in [tool, notice, api, marked] {
            let end = turn_end(&mut stream(), &[finished_answer(), last, flagged_result()]);
            assert_eq!(end, (Outcome::Failed, Some("All done.".into())));
        }
        for (key, value) in [
            ("result", json!("Not logged in")),
            ("api_error", json!(USAGE_LIMIT)),
            ("errors", json!(["the API failed"])),
            ("terminal_reason", json!("aborted_tools")),
            ("subtype", json!("error_during_execution")),
        ] {
            let mut end = flagged_result();
            end[key] = value;
            assert_eq!(
                turn_end(&mut stream(), &[finished_answer(), end]).0,
                Outcome::Failed,
                "{key}"
            );
        }
    }

    #[test]
    fn a_failed_result_logs_only_its_codes_and_flag() {
        let home = crate::scratch::Scratch::new("claude-failed-result");
        let mut stream = stream();
        stream.run = Some((home.to_path_buf(), "session".into()));
        events(
            &mut stream,
            &[json!({
                "type":"result","subtype":"success","is_error":true,
                "api_error":"rate_limit","terminal_reason":"api_error",
                "result":"private answer","errors":["private detail"]
            })],
        );
        let log =
            std::fs::read_to_string(crate::usage::folder(&home).join("session.jsonl")).unwrap();
        assert!(!log.contains("private"));
        let entry: Value = serde_json::from_str(&log).unwrap();
        assert_eq!(entry["subtype"], "success");
        assert_eq!(entry["is_error"], true);
        assert_eq!(entry["api_error"], "rate_limit");
        assert_eq!(entry["terminal_reason"], "api_error");
    }

    /// The assistant line the agent writes for a request its API refused.
    fn refusal(api_error: Option<&str>, info: Value) -> Value {
        let mut line = json!({"type":"assistant","error":"rate_limit","parent_tool_use_id":null,
            "message":{"id":"e1","content":[{"type":"text","text":"You've hit your limit"}]}});
        if let Some(api_error) = api_error {
            line["api_error"] = json!(api_error);
            line["api_error_params"] = json!({ "rate_limit_info": info });
        }
        line
    }

    /// The end of a turn the API's refusal ended.
    fn refused_result(api_error: Option<&str>) -> Value {
        let mut line = json!({"type":"result","subtype":"success","is_error":true,
            "result":"You've hit your limit","api_error_status":429});
        if let Some(api_error) = api_error {
            line["api_error"] = json!(api_error);
        }
        line
    }

    fn five_hour() -> Value {
        json!({"status":"rejected","rateLimitType":"five_hour","resetsAt":1_893_480_000u64})
    }

    fn limits_reached(out: &[Event]) -> Vec<(Option<LimitKind>, Option<u64>)> {
        out.iter()
            .filter_map(|event| match event {
                Event::LimitReached { window, resets_at } => Some((*window, *resets_at)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_turn_the_usage_limit_refused_says_which_window_and_when_it_resets() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                refusal(Some("usage_limit_reached"), five_hour()),
                refused_result(Some("usage_limit_reached")),
            ],
        );
        assert_eq!(
            limits_reached(&out),
            vec![(Some(LimitKind::Session), Some(1_893_480_000))]
        );
        // Told just before the end of the turn, which failed.
        let at = out
            .iter()
            .position(|event| matches!(event, Event::LimitReached { .. }))
            .unwrap();
        assert!(
            matches!(
                out[at + 1],
                Event::TurnEnded {
                    outcome: Outcome::Failed,
                    ..
                }
            ),
            "{out:?}"
        );
        // The turn after it ends by itself and says nothing of a limit.
        let out = events(&mut stream, &[result()]);
        assert_eq!(limits_reached(&out), vec![]);
    }

    #[test]
    fn the_window_a_usage_limit_names_is_told_apart() {
        for (info, window) in [
            (
                json!({"status":"rejected","rateLimitType":"seven_day","resetsAt":5}),
                Some(LimitKind::Weekly),
            ),
            (
                json!({"status":"rejected","rateLimitType":"seven_day_opus","resetsAt":5}),
                Some(LimitKind::WeeklyScoped),
            ),
            (
                json!({"status":"rejected","rateLimitType":"overage","resetsAt":5}),
                None,
            ),
            (json!({"status":"rejected","resetsAt":5}), None),
            (
                json!({"status":"rejected","rateLimitType":"five_hour","resetsAt":5,"dailyCapPaused":true}),
                None,
            ),
            (
                json!({"status":"rejected","rateLimitType":"five_hour","resetsAt":5,"isUsingOverage":true}),
                None,
            ),
        ] {
            let mut stream = stream();
            let out = events(
                &mut stream,
                &[
                    init(),
                    refusal(Some("usage_limit_reached"), info.clone()),
                    refused_result(Some("usage_limit_reached")),
                ],
            );
            assert_eq!(limits_reached(&out), vec![(window, Some(5))], "{info}");
        }
        // A window with no time to start over at says none.
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                refusal(
                    Some("usage_limit_reached"),
                    json!({"status":"rejected","rateLimitType":"five_hour"}),
                ),
                refused_result(Some("usage_limit_reached")),
            ],
        );
        assert_eq!(limits_reached(&out), vec![(Some(LimitKind::Session), None)]);
    }

    #[test]
    fn no_other_end_of_a_turn_reads_as_the_usage_limit() {
        let limit = || refusal(Some("usage_limit_reached"), five_hour());
        let rejected = json!({"type":"rate_limit_event","rate_limit_info":
            {"status":"rejected","rateLimitType":"five_hour","resetsAt":1_893_480_000u64,"utilization":1.0}});
        let endings: Vec<(&str, Vec<Value>)> = vec![
            // A throttle, a capacity switch-off or a policy: a refusal the
            // agent does not name as the account's usage limit.
            (
                "another refusal",
                vec![refusal(None, json!(null)), refused_result(None)],
            ),
            (
                "another named refusal",
                vec![
                    refusal(Some("model_requires_usage_credits"), five_hour()),
                    refused_result(Some("model_requires_usage_credits")),
                ],
            ),
            // The agent's own word on the windows, with no refusal of the
            // turn's request.
            ("a rejected window alone", vec![rejected.clone(), result()]),
            (
                "a rejected window and another failure",
                vec![
                    rejected,
                    json!({"type":"result","subtype":"error_during_execution","is_error":true,"result":"boom"}),
                ],
            ),
            // The limit on the turn's end with no message of the turn's
            // saying so, and on a message with no end saying so.
            (
                "the end alone",
                vec![refused_result(Some("usage_limit_reached"))],
            ),
            ("the message alone", vec![limit(), refused_result(None)]),
            // A turn that went on after the refusal and ended by itself, or
            // failed on something else.
            (
                "a turn that went on",
                vec![
                    limit(),
                    json!({"type":"assistant","parent_tool_use_id":null,"message":{"id":"m2","content":[{"type":"text","text":"on"}]}}),
                    result(),
                ],
            ),
            (
                "a later failure",
                vec![
                    limit(),
                    json!({"type":"assistant","parent_tool_use_id":null,"message":{"id":"m2","content":[{"type":"text","text":"on"}]}}),
                    refused_result(Some("usage_limit_reached")),
                ],
            ),
            ("a turn that finished", vec![limit(), result()]),
            // A window the refusal does not say was refused.
            (
                "a window not rejected",
                vec![
                    refusal(
                        Some("usage_limit_reached"),
                        json!({"status":"allowed_warning","rateLimitType":"five_hour","resetsAt":5}),
                    ),
                    refused_result(Some("usage_limit_reached")),
                ],
            ),
            // A subagent's request refused, in a turn that fails after it.
            (
                "a subagent's refusal",
                vec![
                    {
                        let mut line = limit();
                        line["parent_tool_use_id"] = json!("call-1");
                        line
                    },
                    refused_result(Some("usage_limit_reached")),
                ],
            ),
        ];
        for (name, lines) in endings {
            let mut stream = stream();
            events(&mut stream, &[init()]);
            let out = events(&mut stream, &lines);
            assert_eq!(limits_reached(&out), vec![], "{name}: {out:?}");
            assert!(
                out.iter()
                    .any(|event| matches!(event, Event::TurnEnded { .. })),
                "{name}: {out:?}"
            );
        }
    }

    #[test]
    fn a_turn_the_user_stopped_at_the_usage_limit_is_a_stop() {
        let mut stream = stream();
        events(
            &mut stream,
            &[init(), refusal(Some("usage_limit_reached"), five_hour())],
        );
        interrupt(&mut stream);
        let mut end =
            json!({"type":"result","subtype":"error_during_execution","is_error":true,"result":""});
        end["api_error"] = json!("usage_limit_reached");
        let out = events(&mut stream, &[end]);
        assert_eq!(limits_reached(&out), vec![]);
        assert!(matches!(
            out[0],
            Event::TurnEnded {
                outcome: Outcome::Interrupted,
                ..
            }
        ));
        // A stop asked for as the refusal's own end of the turn lands.
        events(
            &mut stream,
            &[refusal(Some("usage_limit_reached"), five_hour())],
        );
        interrupt(&mut stream);
        let out = events(&mut stream, &[refused_result(Some("usage_limit_reached"))]);
        assert_eq!(limits_reached(&out), vec![]);
        assert!(out
            .iter()
            .any(|event| matches!(event, Event::TurnEnded { .. })));
        // The turn after it, refused with no stop, is the limit's.
        let out = events(
            &mut stream,
            &[
                refusal(Some("usage_limit_reached"), five_hour()),
                refused_result(Some("usage_limit_reached")),
            ],
        );
        assert_eq!(limits_reached(&out).len(), 1);
    }

    #[test]
    fn an_interrupt_with_no_turn_running_marks_nothing() {
        // The real agent answers it and says nothing more.
        let mut stream = stream();
        let key = interrupt(&mut stream);
        let reading = stream.read(
            &json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"still_queued":[]}}}).to_string(),
        );
        assert!(reading.events.is_empty());
        let out = events(
            &mut stream,
            &[
                init(),
                json!({"type":"result","subtype":"error_during_execution","is_error":true,"errors":["the API failed"]}),
            ],
        );
        assert!(
            matches!(&out[1], Event::TurnEnded { outcome: Outcome::Failed, error: Some(e), .. } if e == "the API failed"),
            "{out:?}"
        );
    }

    #[test]
    fn an_interrupt_the_agent_refused_or_never_answered_marks_nothing() {
        let mut stream = stream();
        events(&mut stream, &[init()]);
        let key = interrupt(&mut stream);
        stream.read(
            &json!({"type":"control_response","response":{"subtype":"error","request_id":key,"error":"no"}}).to_string(),
        );
        let failed = json!({"type":"result","subtype":"error_during_execution","is_error":true});
        let out = events(&mut stream, std::slice::from_ref(&failed));
        assert!(matches!(
            out[0],
            Event::TurnEnded {
                outcome: Outcome::Failed,
                ..
            }
        ));

        events(&mut stream, &[init()]);
        let key = interrupt(&mut stream);
        stream.forget(&key);
        let out = events(&mut stream, &[failed]);
        assert!(matches!(
            out[0],
            Event::TurnEnded {
                outcome: Outcome::Failed,
                ..
            }
        ));
    }

    #[test]
    fn a_send_now_the_agent_never_answered_marks_nothing() {
        for held in [false, true] {
            let mut stream = stream();
            events(&mut stream, &[init()]);
            let sending = if held {
                stream.stop_to_deliver()
            } else {
                stream.send_now("")
            };
            let Sending::Request { key, .. } = sending.unwrap() else {
                panic!("sending now asks the agent");
            };
            stream.forget(&key);
            let failed =
                json!({"type":"result","subtype":"error_during_execution","is_error":true});
            let out = events(&mut stream, &[failed]);
            assert!(
                matches!(
                    out[0],
                    Event::TurnEnded {
                        outcome: Outcome::Failed,
                        ..
                    }
                ),
                "{held}: {out:?}"
            );
            assert_eq!(stream.after_delivery(), None);
        }
    }

    #[test]
    fn a_turn_stopped_twice_to_deliver_says_why_once() {
        let mut stream = stream();
        events(&mut stream, &[init()]);
        let (_, first) = send_now(&mut stream, "");
        let (_, second) = send_now(&mut stream, "");
        let [reply, result] = stopped_turn(&first);
        let [again, _] = stopped_turn(&second);
        let reading = readings(&mut stream, &[reply, again, result]);
        assert_eq!(go_on_lines(&reading.writes), 1, "{:?}", reading.writes);

        // The next turn stopped for a message has its own.
        events(&mut stream, &[init()]);
        let (_, key) = send_now(&mut stream, "");
        let reading = readings(&mut stream, &stopped_turn(&key));
        assert_eq!(go_on_lines(&reading.writes), 1, "{:?}", reading.writes);
    }

    #[test]
    fn a_plain_stop_drops_the_line_about_a_stop_to_deliver() {
        for answered in [false, true] {
            let mut stream = sending_now_agent();
            let Sending::Request { key, .. } = stream.stop_to_deliver().unwrap() else {
                panic!("stopping asks the agent");
            };
            let [reply, result] = stopped_turn(&key);
            if answered {
                readings(&mut stream, std::slice::from_ref(&reply));
                interrupt(&mut stream);
                readings(&mut stream, &[result]);
            } else {
                interrupt(&mut stream);
                readings(&mut stream, &[reply, result]);
            }
            assert_eq!(stream.after_delivery(), None, "{answered}");
        }
    }

    fn opened(stream: &mut Stream, account: Value, applied: Value) -> Vec<Event> {
        opened_offering(
            stream,
            account,
            applied,
            json!([{"name":"compact","description":"Compact","argumentHint":""},
                   {"name":"goal","description":"Goal","argumentHint":"[condition]"}]),
        )
    }

    /// [`opened`], with the agent offering `commands`.
    fn opened_offering(
        stream: &mut Stream,
        account: Value,
        applied: Value,
        commands: Value,
    ) -> Vec<Event> {
        let lines = stream.opening();
        assert!(lines[0].contains("\"initialize\"") && lines[1].contains("\"get_settings\""));
        let mut out = events(
            stream,
            &[
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-1","response":{
                "account":account,
                "current_permission_mode":"default","claude_code_version":"9.9.9",
                "models":[
                    {"value":"haiku","resolvedModel":"claude-haiku","displayName":"Haiku","description":"fast"},
                    {"value":"sonnet","resolvedModel":"claude-sonnet","displayName":"Sonnet","supportedEffortLevels":["low","high"]}],
                "commands":commands}}}),
            ],
        );
        assert!(out.is_empty(), "ready waits for the settings: {out:?}");
        out.extend(events(
            stream,
            &[json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-2","response":{"applied":applied}}})],
        ));
        out
    }

    #[test]
    fn a_rename_names_the_conversation() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"session_title_changed","title":"Shared ARM64 host"}),
                json!({"type":"system","subtype":"session_title_changed","title":"  "}),
                json!({"type":"system","subtype":"session_title_changed","title":"two\nlines"}),
                json!({"type":"system","subtype":"session_title_changed","title":"x".repeat(5000)}),
            ],
        );
        assert_eq!(out.len(), 3);
        assert_eq!(
            out[0],
            Event::Titled {
                title: "Shared ARM64 host".into()
            }
        );
        assert_eq!(
            out[1],
            Event::Titled {
                title: "two lines".into()
            }
        );
        let Event::Titled { title } = &out[2] else {
            panic!("{:?}", out[2]);
        };
        assert!(title.chars().count() <= 81, "{title}");
    }

    #[test]
    fn a_command_s_turn_reads_the_settings_again() {
        let mut stream = stream();
        opened(
            &mut stream,
            json!({"apiProvider":"firstParty","subscriptionType":"pro"}),
            json!({"model":"claude-haiku","effort":"low"}),
        );
        sent(&mut stream, M1);
        stream.read(&json!({"type":"user","isReplay":true,"uuid":M1,"message":{"role":"user","content":"<command-name>/effort</command-name>\n<command-args>high</command-args>"}}).to_string());
        let ended = stream.read(&result().to_string());
        let asked: Vec<&String> = ended
            .writes
            .iter()
            .filter(|line| line.contains("\"get_settings\""))
            .collect();
        assert_eq!(asked.len(), 1, "{:?}", ended.writes);
        let id = serde_json::from_str::<Value>(asked[0]).unwrap()["request_id"].clone();
        let out = events(
            &mut stream,
            &[
                json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":{"applied":{"model":"claude-sonnet","effort":"high"}}}}),
            ],
        );
        assert_eq!(
            out,
            [Event::Configured {
                model: Some("claude-sonnet".into()),
                mode: Some("default".into()),
                effort: Some("high".into()),
                efforts: vec!["low".into(), "high".into()],
            }]
        );
        // A turn of a plain message reads nothing again.
        sent(&mut stream, M2);
        stream.read(&json!({"type":"user","isReplay":true,"uuid":M2,"message":{"role":"user","content":"Fix the build"}}).to_string());
        let ended = stream.read(&result().to_string());
        assert!(!ended
            .writes
            .iter()
            .any(|line| line.contains("\"get_settings\"")));
    }

    #[test]
    fn ready_says_what_the_agent_is_and_offers() {
        let mut stream = stream();
        let out = opened(
            &mut stream,
            json!({"apiProvider":"firstParty","subscriptionType":"pro"}),
            json!({"model":"claude-sonnet","effort":"high"}),
        );
        let Event::Ready {
            model,
            mode,
            effort,
            version,
            models,
            modes,
            efforts,
            commands,
            ..
        } = &out[0]
        else {
            panic!("{out:?}");
        };
        assert_eq!(model.as_deref(), Some("claude-sonnet"));
        assert_eq!(mode.as_deref(), Some("default"));
        assert_eq!(effort.as_deref(), Some("high"));
        assert_eq!(version.as_deref(), Some("9.9.9"));
        assert_eq!(models[1].efforts, ["low", "high"]);
        assert_eq!(
            efforts,
            &["low", "high"],
            "the efforts of the model it runs on"
        );
        assert!(modes.iter().any(|mode| mode.value == "plan"));
        assert!(!modes.iter().any(|mode| mode.value == "bypassPermissions"));
        // The menu is the descriptor's modes a session starts in, in its
        // order and by its names.
        let offered: Vec<(&str, &str)> = modes
            .iter()
            .map(|mode| (mode.value.as_str(), mode.name.as_str()))
            .collect();
        assert_eq!(
            offered,
            [
                ("default", "Default"),
                ("acceptEdits", "Accept edits"),
                ("plan", "Plan"),
                ("auto", "Auto"),
                ("dontAsk", "Don't ask"),
            ]
        );
        assert!(modes.iter().all(|mode| mode.description.is_some()));
        assert_eq!(commands[0].hint, None);
        assert_eq!(out.len(), 1, "signed in: {out:?}");
    }

    #[test]
    fn ready_says_which_model_each_offer_stands_for() {
        let mut stream = Stream::new(crate::adapter::test_registry(), "s-1", None, None, None);
        let out = opened(&mut stream, json!({"apiProvider":"firstParty"}), json!({}));
        let Event::Ready { models, .. } = &out[0] else {
            panic!("{out:?}");
        };
        let resolved: Vec<_> = models
            .iter()
            .map(|model| model.resolved.as_deref())
            .collect();
        assert_eq!(resolved, [Some("claude-haiku"), Some("claude-sonnet")]);
    }

    #[test]
    fn a_mode_the_agent_did_not_start_in_is_said_after_ready() {
        // Asked for auto, which the agent has not got here: it starts in
        // its default, and the session says so in a line of its own.
        let mut stream = Stream::new(
            crate::adapter::test_registry(),
            "s-1",
            None,
            Some("auto"),
            None,
        );
        let out = opened(&mut stream, json!({"apiProvider":"firstParty"}), json!({}));
        assert!(
            matches!(&out[0], Event::Ready { mode, .. } if mode.as_deref() == Some("default")),
            "{out:?}"
        );
        assert!(
            matches!(&out[1], Event::Notice { level: NoticeLevel::Warning, message, .. }
                if message == "Auto mode is not available here, so the session runs in Default mode."),
            "{out:?}"
        );
        // Asked for the mode it starts in, nothing more is said; nor where
        // no mode was asked for and the agent chose by its own settings.
        for asked in [Some("default"), None] {
            let mut stream = Stream::new(crate::adapter::test_registry(), "s-1", None, asked, None);
            let out = opened(&mut stream, json!({"apiProvider":"firstParty"}), json!({}));
            assert_eq!(out.len(), 1, "{asked:?}: {out:?}");
        }
    }

    #[test]
    fn a_resumed_conversation_starts_in_the_mode_its_transcript_last_ran_in() {
        use crate::claude_records::directory_for;
        use crate::scratch::Scratch;
        let home = Scratch::new("claude-stream-resumed-mode");
        let config = home.join("account");
        let folder = Path::new("/projects/demo");
        let dir = directory_for(&config, folder);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |session: &str, mode: &str| {
            std::fs::write(
                dir.join(format!("{session}.jsonl")),
                format!("{{\"type\":\"permission-mode\",\"permissionMode\":\"{mode}\"}}\n"),
            )
            .unwrap();
        };
        write("plain", "acceptEdits");
        write("bypass", "bypassPermissions");
        write("odd", "everything");
        let env = HashMap::new();
        let resumed =
            |session: &str| CLAUDE_STREAM.resumed_mode(&home, Some(&config), &env, folder, session);
        assert_eq!(resumed("plain").as_deref(), Some("acceptEdits"));
        // Bypassing permissions is not taken back up, nor a mode no session
        // can switch to: the agent's own settings decide.
        assert_eq!(resumed("bypass"), None);
        assert_eq!(resumed("odd"), None);
        assert_eq!(resumed("missing"), None);
        // Under no account, the configuration directory the environment
        // names is the one read.
        let env = HashMap::from([(
            CLAUDE_CONFIG_VAR.to_string(),
            config.to_string_lossy().to_string(),
        )]);
        assert_eq!(
            CLAUDE_STREAM
                .resumed_mode(&home, None, &env, folder, "plain")
                .as_deref(),
            Some("acceptEdits")
        );
    }

    /// The commands a stream is ready with, after an initialize listing
    /// these.
    fn ready_with(stream: &mut Stream, commands: Value) -> Vec<CommandInfo> {
        stream.opening();
        let out = events(
            stream,
            &[
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-1","response":{
                    "account":{"apiProvider":"firstParty","subscriptionType":"pro"},"commands":commands}}}),
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-2","response":{"applied":{}}}}),
            ],
        );
        let Some(Event::Ready { commands, .. }) = out.first() else {
            panic!("{out:?}");
        };
        commands.clone()
    }

    fn told_commands(out: &[Event]) -> Vec<Vec<CommandInfo>> {
        out.iter()
            .filter_map(|event| match event {
                Event::Commands { commands } => Some(commands.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn commands_say_where_they_come_from() {
        let mut stream = stream();
        let commands = ready_with(
            &mut stream,
            json!([
                {"name":"compact","description":"Free up context","argumentHint":"<instructions>","builtin":true},
                {"name":"release","description":"Bump and tag a release (project)","argumentHint":"<version>"},
                {"name":"tidy","description":"Tidy up (user)","argumentHint":" "},
                {"name":"kit:deploy","description":"(kit) Ship it to production","argumentHint":""},
                {"name":"pdf","description":"Read a PDF. (claude.ai sync)\n"},
                {"name":"plain","description":"Says (something) in brackets"},
                {"name":"__internal","description":"Not for people","builtin":true},
                {"description":"No name"},
            ]),
        );
        let seen: Vec<_> = commands
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.description.as_deref(),
                    c.hint.as_deref(),
                    c.builtin,
                    c.source.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "compact",
                    Some("Free up context"),
                    Some("<instructions>"),
                    true,
                    None
                ),
                (
                    "release",
                    Some("Bump and tag a release"),
                    Some("<version>"),
                    false,
                    Some("project")
                ),
                ("tidy", Some("Tidy up"), None, false, Some("user")),
                (
                    "kit:deploy",
                    Some("Ship it to production"),
                    None,
                    false,
                    Some("kit")
                ),
                (
                    "pdf",
                    Some("Read a PDF."),
                    None,
                    false,
                    Some("claude.ai sync")
                ),
                (
                    "plain",
                    Some("Says (something) in brackets"),
                    None,
                    false,
                    None
                ),
            ]
        );
        assert_eq!(
            commands.iter().map(|c| c.skill).collect::<Vec<_>>(),
            [false, true, true, true, true, true],
            "until a turn says, those that are not the agent's own are skills"
        );
    }

    #[test]
    fn commands_keep_the_other_names_the_agent_takes() {
        let mut stream = stream();
        let commands = ready_with(
            &mut stream,
            json!([
                {"name":"rename","description":"Rename the conversation","builtin":true,
                    "aliases":["name"," title ","rename","","_hidden","two words","name",7]},
                {"name":"deploy","description":"(kit) Ship it","aliases":["kit:deploy"]},
                {"name":"compact","description":"Compact","builtin":true},
            ]),
        );
        assert_eq!(
            commands
                .iter()
                .map(|c| (c.name.as_str(), c.aliases.clone()))
                .collect::<Vec<_>>(),
            [
                ("rename", vec!["name".to_string(), "title".to_string()]),
                ("deploy", vec!["kit:deploy".to_string()]),
                ("compact", vec![]),
            ]
        );
    }

    #[test]
    fn a_turn_s_start_says_which_commands_are_skills() {
        let mut stream = stream();
        ready_with(
            &mut stream,
            json!([
                {"name":"compact","description":"Compact","builtin":true},
                {"name":"code-review","description":"Review the diff","builtin":true},
                {"name":"color","description":"Colour the prompt","builtin":true},
                {"name":"release","description":"Release (project)"},
                {"name":"pdf","description":"Read a PDF (claude.ai sync)"},
            ]),
        );
        let start = json!({"type":"system","subtype":"init","model":"haiku","permissionMode":"default",
            "skills":["code-review","anthropic-skills:pdf"],
            "slash_commands":["compact","code-review","color","release","anthropic-skills:pdf"],
            "terminal_slash_commands":["color"]});
        let out = events(&mut stream, std::slice::from_ref(&start));
        let told = told_commands(&out);
        assert_eq!(told.len(), 1, "{out:?}");
        assert_eq!(
            told[0]
                .iter()
                .map(|c| (c.name.as_str(), c.skill))
                .collect::<Vec<_>>(),
            [
                ("compact", false),
                ("code-review", true),
                ("release", false),
                ("pdf", true)
            ],
            "a skill of the agent's own, a command of a project's, and one \
             listed under a prefix are told apart; one for the terminal goes"
        );
        let out = events(&mut stream, &[result(), start]);
        assert!(told_commands(&out).is_empty(), "the same again is no news");
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"commands_changed","commands":[
                    {"name":"compact","description":"Compact","builtin":true},
                    {"name":"new-skill","description":"Found in a folder (project)"},
                ]}),
            ],
        );
        assert_eq!(
            told_commands(&out)[0]
                .iter()
                .map(|c| (c.name.as_str(), c.skill))
                .collect::<Vec<_>>(),
            [("compact", false), ("new-skill", false)],
            "a list the agent pushes takes the place of the last, marked by \
             the skills the last turn named"
        );
    }

    #[test]
    fn a_turn_s_start_before_the_agent_is_ready_tells_nothing_of_commands() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[json!({"type":"system","subtype":"init","model":"haiku","skills":["review"]})],
        );
        assert!(told_commands(&out).is_empty(), "{out:?}");
        let commands = ready_with(
            &mut stream,
            json!([{"name":"review","description":"Review","builtin":true}]),
        );
        assert!(commands[0].skill, "the ready event says what was heard");
    }

    #[test]
    fn a_compaction_that_fails_says_why() {
        // As Claude Code 2.1.325 answers `/compact` with too little to
        // compact.
        let mut stream = stream();
        stream
            .control(&Control::Compact {
                instructions: Some("keep the notes".into()),
            })
            .unwrap();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"status","status":"compacting"}),
                json!({"type":"system","subtype":"status","status":null,"compact_result":"failed","compact_error":"Not enough messages to compact."}),
                json!({"type":"assistant","message":{"id":"s1","model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"Error: Not enough messages to compact."}]},"parent_tool_use_id":null}),
                json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":""}),
            ],
        );
        assert_eq!(out[1], Event::Compacting);
        assert_eq!(
            out[2],
            Event::CompactFailed {
                error: Some("Not enough messages to compact.".into())
            }
        );
        assert!(!out.iter().any(|e| matches!(e, Event::Compacted { .. })));
        assert!(matches!(
            out.last(),
            Some(Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            })
        ));
    }

    #[test]
    fn an_mcp_server_s_prompt_takes_the_name_a_message_gives_it() {
        let mut stream = stream();
        let commands = ready_with(
            &mut stream,
            json!([
                {"name":"probe:greet (MCP)","description":"Greets someone","argumentHint":""},
                {"name":"claude.ai Home Assistant:automation_review (MCP)","description":"Reviews an automation","argumentHint":""},
                {"name":"has space","description":"Cannot be typed"},
                {"name":"ship","description":"Ship it (project)"},
                {"name":"ship","description":"Ship it","builtin":true},
                {"name":"ship","description":"Ship it again (user)"},
            ]),
        );
        assert_eq!(
            commands
                .iter()
                .map(|c| (c.name.as_str(), c.source.as_deref(), c.skill, c.builtin))
                .collect::<Vec<_>>(),
            [
                ("mcp__probe__greet", Some("probe"), false, false),
                (
                    "mcp__claude_ai_Home_Assistant__automation_review",
                    Some("claude.ai Home Assistant"),
                    false,
                    false
                ),
                ("ship", None, false, true),
            ],
            "a prompt is a command under its server; a name with a space goes; \
             of two by one name the agent's own stays"
        );
        let out = events(
            &mut stream,
            &[json!({"type":"system","subtype":"init","model":"haiku",
                "skills":[],"slash_commands":["ship","mcp__probe__greet"]})],
        );
        assert_eq!(
            told_commands(&out)[0]
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["mcp__probe__greet", "ship"],
            "a prompt the turn's start does not name cannot be typed"
        );
    }

    #[test]
    fn compacting_takes_what_the_summary_should_keep() {
        let mut stream = stream();
        let Sending::Line { line } = stream
            .control(&Control::Compact {
                instructions: Some("keep the API notes".into()),
            })
            .unwrap()
        else {
            panic!("the agent answers with events alone");
        };
        let line: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(line["message"]["content"], "/compact keep the API notes");
    }

    #[test]
    fn signed_out_is_told_at_the_start_and_on_the_first_message() {
        let mut stream = stream();
        let out = opened(
            &mut stream,
            json!({"tokenSource":"none","apiProvider":"firstParty"}),
            json!({}),
        );
        assert!(matches!(out[0], Event::Ready { .. }));
        assert!(matches!(
            out[1],
            Event::Error {
                kind: ErrorKind::NotLoggedIn,
                ..
            }
        ));

        let out = events(
            &mut stream,
            &[
                json!({"type":"assistant","error":"authentication_failed","message":{"id":"x","content":[{"type":"text","text":"Not logged in · Please run /login"}]}}),
            ],
        );
        assert!(matches!(
            out[1],
            Event::Error {
                kind: ErrorKind::NotLoggedIn,
                ..
            }
        ));

        // An account with a login says nothing of the kind.
        assert!(!signed_out(
            &json!({"apiProvider":"firstParty","subscriptionType":"pro"})
        ));
    }

    #[test]
    fn subagent_lines_name_the_call_that_started_them() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"t1","description":"look","task_type":"local_agent","is_backgrounded":true,"prompt":"find it"}),
                json!({"type":"assistant","parent_tool_use_id":"t1","message":{"id":"m9","content":[{"type":"text","text":"banana"}]}}),
                json!({"type":"system","subtype":"task_progress","task_id":"a1","last_tool_name":"Grep"}),
                json!({"type":"system","subtype":"task_notification","task_id":"a1","status":"stopped","summary":"found"}),
            ],
        );
        assert!(
            matches!(&out[0], Event::TaskStarted { kind: TaskKind::Agent, background: true, call: Some(c), .. } if c == "t1")
        );
        assert!(matches!(&out[1], Event::Text { parent: Some(p), done: true, .. } if p == "t1"));
        assert!(
            matches!(&out[2], Event::TaskProgress { call: Some(c), tool: Some(t), .. } if c == "t1" && t == "Grep")
        );
        assert!(
            matches!(&out[3], Event::TaskFinished { call: Some(c), summary: Some(s), status: TaskStatus::Stopped, .. } if c == "t1" && s == "found")
        );
        assert!(!stream.turn, "a subagent's lines start no turn");
    }

    fn finished(out: &[Event]) -> Vec<(String, TaskStatus)> {
        out.iter()
            .filter_map(|event| match event {
                Event::TaskFinished { task, status, .. } => Some((task.clone(), *status)),
                _ => None,
            })
            .collect()
    }

    fn background_agent(task: &str, call: &str) -> Value {
        json!({"type":"system","subtype":"task_started","task_id":task,"tool_use_id":call,"description":"look","task_type":"local_agent","is_backgrounded":true})
    }

    fn listed(tasks: &[&str]) -> Value {
        let tasks: Vec<Value> = tasks
            .iter()
            .map(|task| json!({"task_id":task,"task_type":"local_agent","description":"look"}))
            .collect();
        json!({"type":"system","subtype":"background_tasks_changed","tasks":tasks})
    }

    fn notified(task: &str, status: &str) -> Value {
        json!({"type":"system","subtype":"task_notification","task_id":task,"status":status,"summary":"done"})
    }

    #[test]
    fn a_task_the_list_drops_before_its_notification_is_not_lost() {
        // The list and the notification come in no promised order.
        for list_first in [true, false] {
            let mut stream = stream();
            let mut lines = vec![
                init(),
                background_agent("a1", "t1"),
                listed(&["a1"]),
                result(),
            ];
            if list_first {
                lines.extend([listed(&[]), notified("a1", "completed")]);
            } else {
                lines.extend([notified("a1", "completed"), listed(&[])]);
            }
            let out = events(&mut stream, &lines);
            assert_eq!(
                finished(&out),
                [("a1".to_string(), TaskStatus::Completed)],
                "list first: {list_first}"
            );
        }
    }

    #[test]
    fn a_task_unlisted_with_no_word_when_the_turn_ends_is_lost_once() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                json!({"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"t1","description":"look","task_type":"local_agent","is_backgrounded":true,"awaited":true}),
                listed(&["a1"]),
                listed(&[]),
            ],
        );
        assert!(finished(&out).is_empty(), "not lost while the turn runs");
        let out = events(&mut stream, &[result()]);
        assert_eq!(finished(&out), [("a1".to_string(), TaskStatus::Lost)]);
        assert!(
            matches!(out.last(), Some(Event::TurnEnded { .. })),
            "lost before the turn ends: {out:?}"
        );
        let out = events(&mut stream, &[notified("a1", "completed")]);
        assert!(finished(&out).is_empty(), "a late word of it is dropped");
    }

    #[test]
    fn a_subagent_that_reports_is_left_for_idle_when_the_list_drops_it_mid_turn() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                background_agent("a1", "t1"),
                listed(&["a1"]),
                listed(&[]),
                result(),
                notified("a1", "completed"),
            ],
        );
        assert_eq!(
            finished(&out),
            [("a1".to_string(), TaskStatus::Completed)],
            "its own word, not lost at the result"
        );
        // With no word of it by the time the agent is idle, it is lost.
        let out = events(
            &mut stream,
            &[init(), background_agent("a2", "t2"), listed(&[]), result()],
        );
        assert!(finished(&out).is_empty(), "{out:?}");
        let out = events(&mut stream, &[idle()]);
        assert_eq!(finished(&out), [("a2".to_string(), TaskStatus::Lost)]);
    }

    fn foreground_agent(task: &str, call: &str) -> Value {
        json!({"type":"system","subtype":"task_started","task_id":task,"tool_use_id":call,"description":"look","task_type":"local_agent","is_backgrounded":false})
    }

    fn idle() -> Value {
        json!({"type":"system","subtype":"session_state_changed","state":"idle"})
    }

    #[test]
    fn a_foreground_subagent_with_no_word_is_lost_when_its_turn_ends() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Agent","input":{}}]},"parent_tool_use_id":null}),
                foreground_agent("a1", "t1"),
                // One its own subagent started waits on that subagent, not
                // on the main turn.
                json!({"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t2","name":"Agent","input":{}}]},"parent_tool_use_id":"t1"}),
                foreground_agent("a2", "t2"),
                result(),
            ],
        );
        assert_eq!(finished(&out), [("a1".to_string(), TaskStatus::Lost)]);
        // Once the agent says its work is over, nothing it began still runs.
        let out = events(&mut stream, &[idle()]);
        assert_eq!(finished(&out), [("a2".to_string(), TaskStatus::Lost)]);
    }

    #[test]
    fn idle_loses_what_is_gone_from_the_background_and_keeps_what_runs() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                background_agent("a1", "t1"),
                json!({"type":"system","subtype":"task_started","task_id":"b1","tool_use_id":"t2","description":"serve","task_type":"local_bash","is_backgrounded":true}),
                json!({"type":"system","subtype":"background_tasks_changed","tasks":[
                    {"task_id":"a1","task_type":"local_agent","description":"look"},
                    {"task_id":"b1","task_type":"local_bash","description":"serve"}]}),
                result(),
                json!({"type":"system","subtype":"background_tasks_changed","tasks":[
                    {"task_id":"b1","task_type":"local_bash","description":"serve"}]}),
                idle(),
            ],
        );
        assert_eq!(finished(&out), [("a1".to_string(), TaskStatus::Lost)]);
        assert!(stream.tasks.contains_key("b1"), "the server still runs");
    }

    #[test]
    fn a_background_subagent_nothing_waits_on_reports_in_a_turn_of_its_own() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                background_agent("a1", "t1"),
                json!({"type":"system","subtype":"task_started","task_id":"a2","tool_use_id":"t2","description":"look","task_type":"local_agent","is_backgrounded":true,"awaited":true}),
                json!({"type":"system","subtype":"task_started","task_id":"b1","tool_use_id":"t3","description":"sleep","task_type":"local_bash","is_backgrounded":true}),
                notified("a1", "stopped"),
                notified("a2", "completed"),
                notified("b1", "completed"),
            ],
        );
        let reports: Vec<(String, bool)> = out
            .iter()
            .filter_map(|event| match event {
                Event::TaskFinished { task, reports, .. } => Some((task.clone(), *reports)),
                _ => None,
            })
            .collect();
        assert_eq!(
            reports,
            [
                ("a1".to_string(), true),
                ("a2".to_string(), false),
                ("b1".to_string(), false)
            ]
        );
    }

    #[test]
    fn housekeeping_tasks_are_marked_ambient() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"task_started","task_id":"a1","description":"tidy","task_type":"local_agent","ambient":true}),
                json!({"type":"system","subtype":"task_started","task_id":"a2","description":"tidy","task_type":"local_agent","skip_transcript":true}),
                background_agent("a3", "t3"),
            ],
        );
        let ambient: Vec<bool> = out
            .iter()
            .filter_map(|event| match event {
                Event::TaskStarted { ambient, .. } => Some(*ambient),
                _ => None,
            })
            .collect();
        assert_eq!(ambient, [true, true, false]);
    }

    fn rewind_files(stream: &mut Stream, dry_run: bool) -> (Value, String) {
        let Sending::Request { line, key } = stream
            .control(&Control::RewindFiles {
                message: M1.into(),
                dry_run,
            })
            .unwrap()
        else {
            panic!("putting files back asks the agent");
        };
        (serde_json::from_str(&line).unwrap(), key)
    }

    fn replied(stream: &mut Stream, key: &str, response: Value) -> Result<Value, String> {
        let mut reading = stream.read(
            &json!({"type": "control_response", "response": response})
                .to_string()
                .replace("@ID@", key),
        );
        assert_eq!(reading.replies.len(), 1);
        reading.replies.pop().unwrap().1
    }

    #[test]
    fn files_go_back_with_the_agent_s_own_request_and_a_dry_run_says_what_would_change() {
        let mut stream = stream();
        let (line, key) = rewind_files(&mut stream, true);
        assert_eq!(
            line["request"],
            json!({"subtype": "rewind_files", "user_message_id": M1, "dry_run": true})
        );
        assert_eq!(
            replied(
                &mut stream,
                &key,
                json!({"subtype": "success", "request_id": "@ID@", "response": {
                    "canRewind": true, "filesChanged": ["/w/a.txt"], "insertions": 2, "deletions": 5}}),
            ),
            Ok(json!({"files": ["/w/a.txt"], "insertions": 2, "deletions": 5}))
        );
        // A message it kept no files for, in its words.
        let (_, key) = rewind_files(&mut stream, true);
        assert_eq!(
            replied(
                &mut stream,
                &key,
                json!({"subtype": "success", "request_id": "@ID@", "response": {
                    "canRewind": false, "error": "No file checkpoint found for this message."}}),
            ),
            Err("No file checkpoint found for this message.".into())
        );
        // The real one says only whether it could.
        let (line, key) = rewind_files(&mut stream, false);
        assert_eq!(line["request"]["dry_run"], false);
        assert_eq!(
            replied(
                &mut stream,
                &key,
                json!({"subtype": "success", "request_id": "@ID@", "response": {
                    "canRewind": true, "skippedLinks": 0}}),
            ),
            Ok(Value::Null)
        );
        let (_, key) = rewind_files(&mut stream, false);
        assert_eq!(
            replied(
                &mut stream,
                &key,
                json!({"subtype": "error", "request_id": "@ID@", "error": "File rewinding is not enabled."}),
            ),
            Err("File rewinding is not enabled.".into())
        );
        // An id that could be read as more than an id is not sent.
        assert!(stream
            .control(&Control::RewindFiles {
                message: "--all".into(),
                dry_run: true
            })
            .is_err());
        // The conversation of a running process does not go back.
        assert!(stream
            .control(&Control::Revert { turn: "t".into() })
            .is_err());
    }

    fn control_key(stream: &mut Stream, control: Control) -> String {
        let Sending::Request { key, .. } = stream.control(&control).unwrap() else {
            panic!("asks the agent");
        };
        key
    }

    #[test]
    fn the_model_the_mode_and_the_effort_change_and_are_told_once_each() {
        let mut stream = stream();
        opened(
            &mut stream,
            json!({"apiProvider":"firstParty","subscriptionType":"pro"}),
            json!({"model":"claude-haiku"}),
        );
        let key = control_key(&mut stream, Control::SetModel("sonnet".into()));
        let reading = stream.read(
            &json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"model":"claude-sonnet"}}}).to_string(),
        );
        assert_eq!(reading.replies[0].0, key);
        assert_eq!(
            reading.events,
            [Event::Configured {
                model: Some("claude-sonnet".into()),
                mode: Some("default".into()),
                effort: None,
                efforts: vec!["low".into(), "high".into()],
            }]
        );
        // The same model again from the next turn's description is no news.
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"init","model":"claude-sonnet","permissionMode":"default"}),
            ],
        );
        assert_eq!(out, [Event::TurnStarted { messages: vec![] }]);

        let key = control_key(&mut stream, Control::SetEffort("low".into()));
        let reading = stream.read(
            &json!({"type":"control_response","response":{"subtype":"success","request_id":key}})
                .to_string(),
        );
        assert!(
            matches!(&reading.events[0], Event::Configured { effort: Some(e), .. } if e == "low")
        );

        let key = control_key(&mut stream, Control::SetMode("plan".into()));
        let reading = stream.read(
            &json!({"type":"control_response","response":{"subtype":"success","request_id":key,"response":{"mode":"plan"}}}).to_string(),
        );
        assert!(
            matches!(&reading.events[0], Event::Configured { mode: Some(m), .. } if m == "plan")
        );

        let key = control_key(&mut stream, Control::SetModel("nope".into()));
        let reading = stream.read(
            &json!({"type":"control_response","response":{"subtype":"error","request_id":key,"error":"Model 'nope' not found"}}).to_string(),
        );
        assert_eq!(reading.replies[0].1, Err("Model 'nope' not found".into()));
        assert!(reading.events.is_empty());
        assert!(stream.control(&Control::SetModel("--bare".into())).is_err());
    }

    #[test]
    fn a_mode_change_the_agent_reports_by_itself_is_told() {
        let mut stream = stream();
        opened(
            &mut stream,
            json!({"apiProvider":"firstParty","subscriptionType":"pro"}),
            json!({}),
        );
        let out = events(
            &mut stream,
            &[
                json!({"type":"system","subtype":"status","status":null,"permissionMode":"acceptEdits"}),
            ],
        );
        assert!(
            matches!(&out[..], [Event::Configured { mode: Some(m), .. }] if m == "acceptEdits")
        );
    }

    #[test]
    fn a_retry_is_told_and_the_turn_goes_on() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[
                init(),
                json!({"type":"system","subtype":"api_retry","attempt":2,"max_retries":10,"retry_delay_ms":500,"error_status":529,"error":{"message":"Overloaded"}}),
            ],
        );
        assert_eq!(
            out[1],
            Event::Retrying {
                message: "Overloaded".into(),
                attempt: Some(2),
                attempts: Some(10)
            }
        );
        assert!(stream.turn);
    }

    #[test]
    fn images_go_as_content_blocks_beside_the_text() {
        let mut stream = stream();
        let line: Value = serde_json::from_str(
            &stream
                .message(
                    M1,
                    "look",
                    &[Image {
                        media_type: "image/png".into(),
                        data: "AAAA".into(),
                        at: None,
                        picture: None,
                    }],
                )
                .unwrap(),
        )
        .unwrap();
        let content = &line["message"]["content"];
        assert_eq!(content[0]["text"], "look");
        assert_eq!(content[1]["source"]["media_type"], "image/png");
        assert_eq!(line["uuid"], M1);
        assert!(stream.message(M2, "  ", &[]).is_err());
        assert!(stream
            .message(
                M2,
                "x",
                &[Image {
                    media_type: "text/html".into(),
                    data: "AAAA".into(),
                    at: None,
                    picture: None,
                }]
            )
            .is_err());
        let plain: Value = serde_json::from_str(&stream.message(M3, "hi", &[]).unwrap()).unwrap();
        assert_eq!(plain["message"]["content"], "hi");
    }

    #[test]
    fn trust_is_read_and_written_in_the_directory_the_claude_process_runs_with() {
        let base = crate::scratch::Scratch::new("claude-trust-dir");
        let home = base.join("home");
        let shell = base.join("shell-claude");
        let folder = base.join("work");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&shell).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let env = HashMap::from([(
            "CLAUDE_CONFIG_DIR".to_string(),
            shell.to_string_lossy().to_string(),
        )]);
        // The home's own state trusts the folder; the one the launch
        // environment names does not.
        claude_install::claude_trust(&home.join(".claude.json"), &folder).unwrap();
        assert!(!CLAUDE_STREAM.trusted(&home, None, &env, &folder));
        CLAUDE_STREAM.trust(&home, None, &env, &folder).unwrap();
        assert!(shell.join(".claude.json").exists());
        assert!(CLAUDE_STREAM.trusted(&home, None, &env, &folder));

        // With no variable, or an empty one, the home's own.
        assert!(CLAUDE_STREAM.trusted(&home, None, &HashMap::new(), &folder));
        let empty = HashMap::from([("CLAUDE_CONFIG_DIR".to_string(), String::new())]);
        assert!(CLAUDE_STREAM.trusted(&home, None, &empty, &folder));

        // An account's directory wins over the environment.
        let account = base.join("account");
        std::fs::create_dir_all(&account).unwrap();
        assert!(!CLAUDE_STREAM.trusted(&home, Some(&account), &env, &folder));
    }

    /// What each line meant, writes and all.
    fn readings(stream: &mut Stream, lines: &[Value]) -> Reading {
        let mut all = Reading::default();
        for line in lines {
            let reading = stream.read(&line.to_string());
            all.events.extend(reading.events);
            all.writes.extend(reading.writes);
            all.replies.extend(reading.replies);
        }
        all
    }

    /// The reads of the usage among lines written, by request id.
    fn usage_reads(writes: &[String]) -> Vec<String> {
        writes
            .iter()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["request"]["subtype"] == "get_usage")
            .map(|line| {
                assert_eq!(line["request"]["skip_behaviors"], true);
                line["request_id"].as_str().unwrap().to_string()
            })
            .collect()
    }

    /// A stream that is ready, and the id of the read of the usage it
    /// asked for then.
    fn ready_reading() -> (Stream, String) {
        let mut stream = stream();
        stream.opening();
        let reading = readings(
            &mut stream,
            &[
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-1","response":{
                    "account":{"apiProvider":"firstParty","subscriptionType":"max"},"models":[]}}}),
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-2","response":{"applied":{}}}}),
            ],
        );
        assert!(matches!(reading.events[0], Event::Ready { .. }));
        let reads = usage_reads(&reading.writes);
        assert_eq!(reads.len(), 1, "read once ready: {:?}", reading.writes);
        (stream, reads[0].clone())
    }

    /// Makes the last read asked as old as a read stands for. A clock that
    /// cannot go back that far forgets the read, which is older still.
    fn aged(stream: &mut Stream) {
        stream.usage_asked = stream
            .usage_asked
            .and_then(|asked| asked.checked_sub(crate::integrated::LIMITS_AGE));
    }

    /// A turn of a message, from its start to its end.
    fn turn_of(stream: &mut Stream, message: &str) -> Reading {
        sent(stream, message);
        readings(stream, &[lifecycle(message, "started"), init(), result()])
    }

    /// A reply to a read of the usage, in the shape Claude Code 2.1.323
    /// answers one, with the rows given.
    fn usage_reply(request: &str, limits: Value) -> Value {
        json!({"type":"control_response","response":{"subtype":"success","request_id":request,"response":{
            "session":{"total_cost_usd":0,"model_usage":{}},
            "subscription_type":"max","rate_limits_available":true,"behaviors":null,
            "rate_limits":{
                "five_hour":{"utilization":20,"resets_at":"2030-01-01T05:00:00.5+00:00"},
                "seven_day_opus":null,"something_new":{"a":1},
                "limits":limits}}}})
    }

    fn rows() -> Value {
        json!([
            {"kind":"session","group":"session","percent":20,"severity":"normal",
             "resets_at":"2030-01-01T05:00:00.5+00:00","scope":null,"is_active":false},
            {"kind":"weekly_all","group":"weekly","percent":40,"severity":"warning",
             "resets_at":"2030-01-05T00:00:00+00:00","scope":null,"is_active":false},
            {"kind":"weekly_scoped","group":"weekly","percent":60,"severity":"critical",
             "resets_at":"2030-01-05T00:00:00Z",
             "scope":{"model":{"id":null,"display_name":"Fable"},"surface":null},"is_active":true},
            {"kind":"weekly_scoped","group":"weekly","percent":5,"severity":"normal",
             "resets_at":null,"scope":{"model":null,"surface":{"display_name":"Elsewhere"}}},
            {"kind":"monthly_spend","percent":10,"severity":"normal"},
            {"kind":"session","percent":"lots"}
        ])
    }

    /// The limits told: the plan, the windows, when the last read was
    /// taken and when the last figure moved.
    type Told = (Option<String>, Vec<LimitWindow>, Option<u64>, u64);

    fn limits_of(events: &[Event]) -> Vec<Told> {
        events
            .iter()
            .filter_map(|event| match event {
                Event::Limits {
                    agent,
                    plan,
                    windows,
                    read_at,
                    taken_at,
                } => {
                    assert_eq!(agent, "claude-code");
                    assert!(taken_at.abs_diff(now_seconds()) < 60);
                    assert!(read_at.is_none_or(|read_at| read_at <= *taken_at));
                    Some((plan.clone(), windows.clone(), *read_at, *taken_at))
                }
                _ => None,
            })
            .collect()
    }

    fn window(
        kind: LimitKind,
        model: Option<&str>,
        percent: f64,
        resets_at: Option<u64>,
        severity: Option<LimitSeverity>,
    ) -> LimitWindow {
        LimitWindow {
            kind,
            model: model.map(str::to_string),
            percent,
            resets_at,
            severity,
        }
    }

    #[test]
    fn the_limits_are_read_once_ready_and_after_a_turn_once_the_last_read_is_old() {
        let (mut stream, read) = ready_reading();
        let reading = readings(&mut stream, &[usage_reply(&read, rows())]);
        assert!(reading.replies.is_empty(), "nothing waits on the read");
        let told = limits_of(&reading.events);
        assert_eq!(told.len(), 1, "{:?}", reading.events);
        let (plan, windows, read_at, taken_at) = &told[0];
        assert_eq!(plan.as_deref(), Some("max"));
        assert_eq!(*read_at, Some(*taken_at), "a read gives every figure");
        assert_eq!(
            windows,
            &[
                window(
                    LimitKind::Session,
                    None,
                    20.0,
                    Some(1_893_474_000),
                    Some(LimitSeverity::Normal)
                ),
                window(
                    LimitKind::Weekly,
                    None,
                    40.0,
                    Some(1_893_801_600),
                    Some(LimitSeverity::Warning)
                ),
                // The server's critical is near the end as well as past
                // it, so it reads as a warning.
                window(
                    LimitKind::WeeklyScoped,
                    Some("Fable"),
                    60.0,
                    Some(1_893_801_600),
                    Some(LimitSeverity::Warning)
                ),
            ],
            "a row of no model, of a kind not known or with no percent is left out"
        );

        // A turn that ends soon after asks nothing: what the agent pushed
        // during it moved the session window and the week.
        let reading = turn_of(&mut stream, M1);
        assert!(usage_reads(&reading.writes).is_empty());

        // Once the last read is old, the end of a turn reads again, and
        // the figures are told again whole even where nothing moved.
        aged(&mut stream);
        let reading = turn_of(&mut stream, M2);
        let reads = usage_reads(&reading.writes);
        assert_eq!(reads.len(), 1, "{:?}", reading.writes);
        let told = limits_of(&readings(&mut stream, &[usage_reply(&reads[0], rows())]).events);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].1.len(), 3);
    }

    #[test]
    fn two_turns_in_quick_succession_ask_once() {
        let (mut stream, read) = ready_reading();
        readings(&mut stream, &[usage_reply(&read, rows())]);
        aged(&mut stream);
        let first = usage_reads(&turn_of(&mut stream, M1).writes);
        assert_eq!(first.len(), 1);
        readings(&mut stream, &[usage_reply(&first[0], rows())]);
        let second = turn_of(&mut stream, M2);
        assert!(
            usage_reads(&second.writes).is_empty(),
            "answered, and too young to ask again"
        );
    }

    #[test]
    fn a_read_never_answered_holds_back_none_past_its_age() {
        let (mut stream, _) = ready_reading();
        let reading = turn_of(&mut stream, M1);
        assert!(usage_reads(&reading.writes).is_empty(), "still young");
        aged(&mut stream);
        let reading = turn_of(&mut stream, M2);
        assert_eq!(
            usage_reads(&reading.writes).len(),
            1,
            "the lost read is gone"
        );
    }

    #[test]
    fn no_read_while_a_message_waits() {
        let (mut stream, read) = ready_reading();
        readings(&mut stream, &[usage_reply(&read, rows())]);
        aged(&mut stream);
        // A message sent during a turn waits for the next one, which the
        // agent starts as soon as this one ends: nothing is read before
        // it, so nothing the window sends waits behind the read.
        sent(&mut stream, M1);
        let reading = readings(&mut stream, &[lifecycle(M1, "started"), init()]);
        assert_eq!(started(&reading.events), [vec![M1.to_string()]]);
        sent(&mut stream, M2);
        let reading = readings(&mut stream, &[result()]);
        assert!(usage_reads(&reading.writes).is_empty());
        let reading = readings(&mut stream, &[lifecycle(M2, "started"), init(), result()]);
        assert_eq!(usage_reads(&reading.writes).len(), 1);
    }

    #[test]
    fn a_read_that_fails_or_is_not_understood_tells_nothing_and_the_session_goes_on() {
        for reply in [
            json!({"subtype":"error","error":"get_usage is not supported in this context"}),
            json!({"subtype":"success","response":{"rate_limits":null,"subscription_type":null}}),
            json!({"subtype":"success","response":{"rate_limits":{"limits":"soon"}}}),
            json!({"subtype":"success","response":"what"}),
        ] {
            let (mut stream, read) = ready_reading();
            let mut reply = reply.clone();
            reply["request_id"] = json!(read);
            let reading = readings(
                &mut stream,
                &[json!({"type":"control_response","response":reply})],
            );
            assert!(reading.events.is_empty(), "{:?}", reading.events);
            assert!(reading.replies.is_empty());
            let reading = turn_of(&mut stream, M1);
            assert!(reading.events.iter().any(|event| matches!(
                event,
                Event::TurnEnded {
                    outcome: Outcome::Done,
                    ..
                }
            )));
            assert!(
                usage_reads(&reading.writes).is_empty(),
                "a read that failed counts towards the next one's age"
            );
            aged(&mut stream);
            assert_eq!(usage_reads(&turn_of(&mut stream, M2).writes).len(), 1);
        }
        // A server with no rows to give has no windows to tell.
        let (mut stream, read) = ready_reading();
        let told = limits_of(&readings(&mut stream, &[usage_reply(&read, json!([]))]).events);
        assert_eq!(told.len(), 1);
        assert!(told[0].1.is_empty());
    }

    #[test]
    fn the_windows_told_are_one_of_each_and_few_with_short_names() {
        let (mut stream, read) = ready_reading();
        let mut rows = vec![
            json!({"kind":"weekly_scoped","percent":10,"scope":{"model":{"display_name":"Fable"}}}),
            json!({"kind":"session","percent":20}),
            json!({"kind":"session","percent":30}),
            json!({"kind":"weekly_scoped","percent":40,"scope":{"model":{"display_name":"Fable"}}}),
            json!({"kind":"weekly_scoped","percent":50,"scope":{"model":{"display_name":"é".repeat(100)}}}),
        ];
        for model in 0..12 {
            rows.push(json!({"kind":"weekly_scoped","percent":1,
                "scope":{"model":{"display_name":format!("Model {model}")}}}));
        }
        let told = limits_of(&readings(&mut stream, &[usage_reply(&read, json!(rows))]).events);
        let windows = &told[0].1;
        assert_eq!(windows.len(), 8, "{windows:?}");
        assert_eq!(windows[0].kind, LimitKind::Session, "kinds in order");
        assert_eq!(windows[0].percent, 20.0, "the first of a kind is kept");
        assert_eq!(windows[1].model.as_deref(), Some("Fable"));
        assert_eq!(windows[1].percent, 10.0);
        let long = windows[2].model.as_deref().unwrap();
        assert_eq!(long, "é".repeat(32), "cut short on a character's edge");
        assert!(
            windows
                .iter()
                .filter(|window| window.model.as_deref() == Some("Fable"))
                .count()
                == 1
        );
    }

    #[test]
    fn an_account_that_is_not_signed_in_is_not_read() {
        let mut stream = stream();
        stream.opening();
        let reading = readings(
            &mut stream,
            &[
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-1","response":{
                    "account":{"tokenSource":"none","apiProvider":"firstParty"},"models":[]}}}),
                json!({"type":"control_response","response":{"subtype":"success","request_id":"wb-2","response":{"applied":{}}}}),
            ],
        );
        assert!(usage_reads(&reading.writes).is_empty());
        let reading = readings(&mut stream, &[init(), result()]);
        assert!(usage_reads(&reading.writes).is_empty());
    }

    fn rate_limit(info: Value) -> Value {
        json!({"type":"rate_limit_event","rate_limit_info":info,"uuid":"u","session_id":"s"})
    }

    #[test]
    fn what_each_response_says_of_the_limits_moves_the_windows_it_names() {
        let (mut stream, read) = ready_reading();
        let read_at = limits_of(&readings(&mut stream, &[usage_reply(&read, rows())]).events)[0].2;
        let out = events(
            &mut stream,
            &[
                // The window that limits the agent now, as a fraction.
                rate_limit(json!({"status":"allowed_warning","resetsAt":1_893_480_000,
                    "rateLimitType":"five_hour","utilization":0.5,"isUsingOverage":false})),
                // The same again moves nothing.
                rate_limit(json!({"status":"allowed_warning","resetsAt":1_893_480_000,
                    "rateLimitType":"five_hour","utilization":0.5})),
                // Every window at once; one of a model, and one past its
                // end, which is held at a hundred.
                rate_limit(
                    json!({"status":"allowed","rateLimitType":"seven_day_opus","utilization":0.9,
                    "unifiedWindows":{
                        "seven_day":{"utilization":1.25,"resetsAt":1_893_900_000,"status":"rejected","surpassedThreshold":1},
                        "seven_day_overage_included":{"utilization":0.1,"resetsAt":1_893_900_000}}}),
                ),
                // Nothing it can read.
                rate_limit(json!({"status":"allowed"})),
                rate_limit(json!("limited")),
                json!({"type":"rate_limit_event"}),
            ],
        );
        let told = limits_of(&out);
        assert_eq!(told.len(), 2, "{out:?}");
        assert_eq!(told[0].0.as_deref(), Some("max"), "the plan stays");
        assert_eq!(told[0].2, read_at, "the read is as old as it was");
        assert_eq!(
            told[0].1[0],
            window(
                LimitKind::Session,
                None,
                50.0,
                Some(1_893_480_000),
                Some(LimitSeverity::Warning)
            )
        );
        assert_eq!(told[0].1[1].percent, 40.0, "the week as the read said");
        assert_eq!(
            told[1].1[1],
            window(
                LimitKind::Weekly,
                None,
                100.0,
                Some(1_893_900_000),
                Some(LimitSeverity::Reached)
            )
        );
        assert_eq!(
            told[1].1[2],
            window(
                LimitKind::WeeklyScoped,
                Some("Fable"),
                60.0,
                Some(1_893_801_600),
                Some(LimitSeverity::Warning)
            ),
            "a window of one model moves only with a read"
        );
        assert_eq!(told[1].1.len(), 3);
    }

    #[test]
    fn a_response_before_any_read_tells_the_windows_it_names() {
        let mut stream = stream();
        let out = events(
            &mut stream,
            &[rate_limit(
                json!({"status":"allowed","rateLimitType":"seven_day","utilization":0.25,
                "unifiedWindows":{"five_hour":{"utilization":0.75,"resetsAt":1_893_480_000}}}),
            )],
        );
        let told = limits_of(&out);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].0, None);
        assert_eq!(told[0].2, None, "no read yet");
        assert_eq!(
            told[0].1,
            [
                window(LimitKind::Session, None, 75.0, Some(1_893_480_000), None),
                window(
                    LimitKind::Weekly,
                    None,
                    25.0,
                    None,
                    Some(LimitSeverity::Normal)
                ),
            ]
        );
    }

    #[test]
    fn times_are_read_with_their_offsets() {
        let at = |value: Value| moment(&value);
        assert_eq!(at(json!("1970-01-01T00:00:00Z")), Some(0));
        assert_eq!(
            at(json!("2030-01-02T03:04:05.123456+00:00")),
            Some(1_893_553_445)
        );
        assert_eq!(at(json!("2030-01-02T05:04:05+02:00")), Some(1_893_553_445));
        assert_eq!(at(json!("2030-01-01T22:34:05-0430")), Some(1_893_553_445));
        assert_eq!(at(json!("2024-02-29T00:00:00Z")), Some(1_709_164_800));
        assert_eq!(at(json!("2000-03-01T00:00:00Z")), Some(951_868_800));
        assert_eq!(at(json!(1_893_553_445)), Some(1_893_553_445));
        for wrong in [
            json!("2030-01-02T03:04:05"),
            json!("2030-13-02T03:04:05Z"),
            json!("2030-01-02 25:00:00Z"),
            json!("soon"),
            json!("1969-12-31T23:59:59Z"),
            json!("2026-11-19T18:00:00+1é1"),
            json!("999999999999-01-01T00:00:00Z"),
            json!("10000-01-01T00:00:00Z"),
            json!(-5),
            Value::Null,
        ] {
            assert_eq!(at(wrong.clone()), None, "{wrong}");
        }
    }

    // Goals, from the lines of a real session on Claude Code 2.1.337.

    const GOAL: &str = "The file c.txt exists and contains the word three";

    #[test]
    fn a_late_limit_revokes_text_even_if_the_result_says_success() {
        let mut reply = synthetic("`! whole`");
        reply["message"]["model"] = json!("claude-sonnet");
        for reason in ["end_turn", "max_tokens", "refusal"] {
            let mut s = stream();
            let mut blocks = crate::api::phone_command_offers::Blocks::default();
            for line in [
                &reply,
                &json!({"type":"stream_event", "event":{"type":"message_delta","delta":{"stop_reason":reason}}}),
                &result(),
            ] {
                let reading = s.read(&line.to_string());
                if reading.refuse_offers {
                    blocks.refuse_turn();
                }
                for event in reading.events {
                    blocks.observe(&event);
                }
            }
            assert_eq!(
                blocks.lines().count(),
                usize::from(reason == "end_turn"),
                "{reason}"
            );
        }
    }

    #[test]
    fn the_last_saved_part_can_disqualify_the_whole_model_reply() {
        let home = crate::scratch::Scratch::new("claude-offer-parts");
        let mut first = synthetic("`! earlier`");
        first["message"]["model"] = json!("claude-sonnet");
        first["uuid"] = json!("a");
        let mut last = first.clone();
        last["uuid"] = json!("b");
        last["parentUuid"] = json!("a");
        last["message"]["content"][0]["text"] = json!("~~~sh\n! cut");
        for reason in ["end_turn", "max_tokens"] {
            last["message"]["stop_reason"] = json!(reason);
            let path = home.join(format!("{reason}.jsonl"));
            std::fs::write(&path, format!("{first}\n{last}\n")).unwrap();
            let mut blocks = crate::api::phone_command_offers::Blocks::default();
            for item in crate::claude_history::read(&path).items {
                blocks.observe(&item.event);
            }
            assert_eq!(
                blocks.lines().count(),
                usize::from(reason == "end_turn"),
                "{reason}"
            );
        }
    }

    #[test]
    fn only_a_model_reply_can_offer_a_command_live_or_saved() {
        use crate::scratch::Scratch;
        let home = Scratch::new("claude-offer");
        for (i, marker) in [
            "model",
            "max_tokens",
            "refusal",
            "synthetic",
            "missing",
            "error",
            "is_api_error_message",
            "isApiErrorMessage",
            "api_error",
            "is_error",
            "nested",
        ]
        .iter()
        .enumerate()
        {
            let mut line = synthetic(".claude/rules/a`! touch pwned`b.md");
            line["uuid"] = json!("a");
            line["message"]["model"] = json!("claude-sonnet");
            match *marker {
                "model" => {}
                "max_tokens" | "refusal" => line["message"]["stop_reason"] = json!(marker),
                "missing" => line["message"]["model"] = Value::Null,
                "synthetic" => line["message"]["model"] = json!("<synthetic>"),
                "nested" => line["message"]["isApiErrorMessage"] = json!(true),
                "error" => line["error"] = json!("api_error"),
                key => line[key] = json!(true),
            }
            let path = home.join(format!("{i}.jsonl"));
            std::fs::write(&path, format!("{line}\n")).unwrap();
            let saved = crate::claude_history::read(&path)
                .items
                .into_iter()
                .map(|item| item.event)
                .collect::<Vec<_>>();
            let live = stream().read(&line.to_string()).events;
            for events in [live, saved] {
                assert!(
                    events.iter().any(|e| matches!(e, Event::Text { .. })),
                    "{marker}: {events:?}"
                );
                assert_eq!(
                    events.iter().any(|e| matches!(
                        e,
                        Event::Text {
                            may_offer_command: true,
                            ..
                        }
                    )),
                    *marker == "model",
                    "{marker}: {events:?}"
                );
            }
        }
    }

    fn synthetic(said: &str) -> Value {
        json!({"type":"assistant","message":{"id":"8e33f020-8fff-4087-822a-cc678f3c95db","model":"<synthetic>","role":"assistant","type":"message","content":[{"type":"text","text":said}]},"parent_tool_use_id":null})
    }

    fn goal_replay(message: &str, args: &str) -> Value {
        json!({"type":"user","message":{"role":"user","content":format!("<command-name>/goal</command-name>\n            <command-message>goal</command-message>\n            <command-args>{args}</command-args>")},"parent_tool_use_id":null,"uuid":message,"isReplay":true})
    }

    fn hook_feedback(said: &str) -> Value {
        json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":format!("Stop hook feedback:\n{said}")}]},"parent_tool_use_id":null,"isSynthetic":true})
    }

    fn goals_said(out: &[Event]) -> Vec<GoalSaid> {
        out.iter()
            .filter_map(|event| match event {
                Event::Goal { said, .. } => Some(said.clone()),
                _ => None,
            })
            .collect()
    }

    /// A goal set in `stream` by the message `M1`.
    fn goal_set(stream: &mut Stream) -> Vec<Event> {
        stream.message(M1, &format!("/goal {GOAL}"), &[]).unwrap();
        events(
            stream,
            &[
                lifecycle(M1, "started"),
                init(),
                synthetic(&format!("Goal set: {GOAL}")),
                goal_replay(M1, GOAL),
            ],
        )
    }

    #[test]
    fn a_goal_command_is_one_and_its_answer_is_a_goal_line() {
        let mut stream = stream();
        assert!(stream.goal_command("/goal ship it"));
        assert!(!stream.goal_command("/goals"));
        let out = goal_set(&mut stream);
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Set {
                objective: GOAL.into()
            }]
        );
        assert!(
            !out.iter().any(|event| matches!(event, Event::Text { .. })),
            "the answer is no text of the thread: {out:?}"
        );
        assert_eq!(started(&out), [vec![M1.to_string()]]);
        // Another command's answer is text as before.
        stream.message(M2, "/effort high", &[]).unwrap();
        let out = events(
            &mut stream,
            &[
                lifecycle(M2, "started"),
                synthetic("Set effort level to high"),
            ],
        );
        assert!(goals_said(&out).is_empty());
        assert!(out.iter().any(|event| matches!(event, Event::Text { .. })));
    }

    #[test]
    fn a_refused_goal_is_said_as_refused() {
        let mut stream = stream();
        stream
            .message(M1, "/goal The file e.txt exists", &[])
            .unwrap();
        let refused = "/goal can't run while hooks are restricted (disableAllHooks or allowManagedHooksOnly is set in settings or by policy).";
        let out = events(
            &mut stream,
            &[
                lifecycle(M1, "started"),
                init(),
                synthetic(refused),
                goal_replay(M1, "The file e.txt exists"),
                json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":refused,"total_cost_usd":0}),
                lifecycle(M1, "completed"),
            ],
        );
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Refused {
                objective: "The file e.txt exists".into(),
                reason: refused.into(),
            }]
        );
        assert!(stream.objective.is_none());
    }

    #[test]
    fn a_check_not_met_is_a_goal_line_and_no_hook_s_notice() {
        let mut stream = stream();
        goal_set(&mut stream);
        let reason =
            "insufficient evidence in transcript: the only assistant message is \"Acknowledged\"";
        let out = events(
            &mut stream,
            &[hook_feedback(&format!("[{GOAL}]: {reason}"))],
        );
        assert_eq!(
            goals_said(&out),
            [GoalSaid::NotMet {
                objective: GOAL.into(),
                reason: reason.into(),
            }]
        );
        assert_eq!(stream.stop_said.hook, None);
        // Another hook that spoke with it keeps its say.
        let out = events(
            &mut stream,
            &[hook_feedback(&format!(
                "[{GOAL}]: {reason}\n\n[/tmp/hooks/lint.sh]: lint failed"
            ))],
        );
        assert_eq!(goals_said(&out).len(), 1);
        assert_eq!(
            stream.stop_said.hook,
            Some(HookSaid::Fed("[/tmp/hooks/lint.sh]: lint failed".into()))
        );
    }

    #[test]
    fn a_cleared_goal_feeds_no_goal_line_after() {
        let mut stream = stream();
        goal_set(&mut stream);
        events(&mut stream, &[result(), lifecycle(M1, "completed")]);
        stream.message(M2, "/goal clear", &[]).unwrap();
        let out = events(
            &mut stream,
            &[
                lifecycle(M2, "started"),
                synthetic(&format!("Goal cleared: {GOAL}")),
                goal_replay(M2, "clear"),
            ],
        );
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Cleared {
                objective: Some(GOAL.into())
            }]
        );
        let out = events(&mut stream, &[hook_feedback(&format!("[{GOAL}]: not yet"))]);
        assert!(goals_said(&out).is_empty());
    }

    /// A stream whose transcript is the file it returns, under `home`.
    fn with_transcript(home: &Path) -> (Stream, PathBuf) {
        let project = home.join("project");
        let folder = home
            .join("projects")
            .join(crate::claude_records::mangle(&project));
        std::fs::create_dir_all(&folder).unwrap();
        let mut stream = stream();
        stream.records_at = Some((home.to_path_buf(), project));
        (stream, folder.join("s-1.jsonl"))
    }

    fn goal_status(status: Value) -> String {
        format!(
            "{}\n",
            json!({"type":"attachment","timestamp":"2026-12-08T10:41:41.000Z","attachment":status})
        )
    }

    #[test]
    fn a_met_goal_is_read_from_the_transcript_before_the_turn_ends() {
        let home = crate::scratch::Scratch::new("claude-stream-goal-met");
        let (mut stream, transcript) = with_transcript(&home);
        goal_set(&mut stream);
        std::fs::write(
            &transcript,
            goal_status(json!({"type":"goal_status","met":false,"sentinel":true,"condition":GOAL}))
                + &goal_status(json!({"type":"goal_status","met":true,"condition":GOAL,"reason":"c.txt holds three","iterations":2,"durationMs":9400,"tokens":997})),
        )
        .unwrap();
        let out = events(&mut stream, &[result()]);
        let met = out
            .iter()
            .position(|event| {
                matches!(
                    event,
                    Event::Goal {
                        said: GoalSaid::Met { .. },
                        setting: Some(1),
                        ..
                    }
                )
            })
            .expect("met is told");
        let ended = out
            .iter()
            .position(|event| matches!(event, Event::TurnEnded { .. }))
            .unwrap();
        assert!(met < ended);
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Met {
                objective: GOAL.into(),
                reason: "c.txt holds three".into(),
                iterations: Some(2),
                tokens: Some(997),
                seconds: Some(9),
            }]
        );
        assert!(stream.objective.is_none());
        // Read once.
        assert!(goals_said(&events(&mut stream, &[result()])).is_empty());
    }

    /// A stream that has told what its transcript holds, offering the goal
    /// command.
    fn opened_with_goals(stream: &mut Stream) -> Vec<Event> {
        opened_offering(
            stream,
            json!({"apiProvider":"firstParty"}),
            json!({}),
            json!([{"name":"compact","description":"Compact","argumentHint":""},
                   {"name":"goal","description":"Goal","argumentHint":"[condition]"}]),
        )
    }

    #[test]
    fn a_goal_command_s_answer_names_its_message_and_the_setting() {
        let home = crate::scratch::Scratch::new("claude-stream-goal-settings");
        let (mut stream, transcript) = with_transcript(&home);
        std::fs::write(
            &transcript,
            goal_status(
                json!({"type":"goal_status","met":false,"sentinel":true,"condition":"old"}),
            ),
        )
        .unwrap();
        let out = opened_with_goals(&mut stream);
        assert!(out.iter().any(|event| matches!(
            event,
            Event::Goal {
                said: GoalSaid::Holds { .. },
                setting: Some(1),
                ..
            }
        )));
        let out = goal_set(&mut stream);
        assert!(out.iter().any(|event| matches!(
            event,
            Event::Goal { said: GoalSaid::Set { .. }, command: Some(command), setting: Some(2) }
                if command == M1
        )));
        // Its check is of that setting.
        let out = events(&mut stream, &[hook_feedback(&format!("[{GOAL}]: not yet"))]);
        assert!(out.iter().any(|event| matches!(
            event,
            Event::Goal {
                said: GoalSaid::NotMet { .. },
                command: None,
                setting: Some(2)
            }
        )));
        // A met record of the setting before, written only now, is that
        // setting's, and leaves the goal the agent holds.
        std::fs::write(
            &transcript,
            goal_status(
                json!({"type":"goal_status","met":false,"sentinel":true,"condition":"old"}),
            ) + &goal_status(
                json!({"type":"goal_status","met":true,"condition":"old","reason":"done"}),
            ) + &goal_status(
                json!({"type":"goal_status","met":false,"sentinel":true,"condition":GOAL}),
            ),
        )
        .unwrap();
        let out = events(&mut stream, &[result()]);
        assert!(out.iter().any(|event| matches!(
            event,
            Event::Goal {
                said: GoalSaid::Met { .. },
                setting: Some(1),
                ..
            }
        )));
        assert_eq!(stream.objective.as_deref(), Some(GOAL));
    }

    #[test]
    fn a_goal_s_end_written_after_the_result_is_read_again_until_it_is_there() {
        let home = crate::scratch::Scratch::new("claude-stream-goal-late");
        let (mut stream, transcript) = with_transcript(&home);
        opened_with_goals(&mut stream);
        goal_set(&mut stream);
        let set =
            goal_status(json!({"type":"goal_status","met":false,"sentinel":true,"condition":GOAL}));
        std::fs::write(&transcript, &set).unwrap();
        let mut out = Reading::default();
        stream.result(&result(), &mut out);
        assert!(goals_said(&out.events)
            .iter()
            .all(|said| !matches!(said, GoalSaid::Met { .. })));
        assert_eq!(out.again, Some(Stream::REREAD_AFTER));
        // Half the line is there: nothing yet, and it looks again.
        let met = goal_status(
            json!({"type":"goal_status","met":true,"condition":GOAL,"reason":"done","iterations":1,"durationMs":1000,"tokens":10}),
        );
        let (head, tail) = met.split_at(30);
        std::fs::write(&transcript, set.clone() + head).unwrap();
        let later = stream.later();
        assert!(later.events.is_empty());
        assert_eq!(later.again, Some(Stream::REREAD_AFTER));
        std::fs::write(&transcript, set.clone() + head + tail).unwrap();
        let later = stream.later();
        assert!(matches!(
            later.events.as_slice(),
            [Event::Goal {
                said: GoalSaid::Met { .. },
                setting: Some(1),
                ..
            }]
        ));
        // Read once, and no more looking once the goal is done.
        assert_eq!(later.again, None);
        let later = stream.later();
        assert!(later.events.is_empty() && later.again.is_none());

        // A goal that never ends there is looked for a bounded number of
        // times.
        let home = crate::scratch::Scratch::new("claude-stream-goal-late-none");
        let (mut stream, transcript) = with_transcript(&home);
        opened_with_goals(&mut stream);
        goal_set(&mut stream);
        std::fs::write(&transcript, &set).unwrap();
        let mut out = Reading::default();
        stream.result(&result(), &mut out);
        let mut looks = 0;
        while stream.later().again.is_some() {
            looks += 1;
            assert!(looks < 10);
        }
        assert_eq!(looks, usize::from(Stream::REREADS) - 1);
        // The agent going idle reads it too.
        std::fs::write(&transcript, set + &met).unwrap();
        let out = events(
            &mut stream,
            &[json!({"type":"system","subtype":"session_state_changed","state":"idle"})],
        );
        assert!(matches!(
            goals_said(&out).as_slice(),
            [GoalSaid::Met { .. }]
        ));
    }

    #[test]
    fn an_agent_without_the_goal_command_says_it_takes_no_goal() {
        let home = crate::scratch::Scratch::new("claude-stream-goal-none-offered");
        let (mut stream, _) = with_transcript(&home);
        let out = opened_offering(
            &mut stream,
            json!({"apiProvider":"firstParty"}),
            json!({}),
            json!([{"name":"compact","description":"Compact","argumentHint":""}]),
        );
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Holds {
                held: None,
                readable: true,
                takes: false,
            }]
        );
        // Its chat goes on as ever.
        stream.message(M1, "hello", &[]).unwrap();
        let out = events(&mut stream, &[lifecycle(M1, "started"), init(), result()]);
        assert!(out
            .iter()
            .any(|event| matches!(event, Event::TurnEnded { .. })));
        assert!(goals_said(&out).is_empty());
    }

    #[test]
    fn a_session_starts_telling_what_its_transcript_holds_of_the_goal() {
        let home = crate::scratch::Scratch::new("claude-stream-goal-holds");
        let (mut stream, transcript) = with_transcript(&home);
        std::fs::write(
            &transcript,
            goal_status(json!({"type":"goal_status","met":false,"sentinel":true,"condition":GOAL}))
                + &goal_status(
                    json!({"type":"goal_status","met":false,"condition":GOAL,"reason":"not yet"}),
                ),
        )
        .unwrap();
        let out = opened_with_goals(&mut stream);
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Holds {
                held: Some(crate::goals::Held {
                    objective: GOAL.into(),
                    at: Some(1_796_726_501_000),
                    by: None,
                    checks: 1,
                    check: Some("not yet".into()),
                    check_at: Some(1_796_726_501_000),
                    check_after: None,
                    tries: 0,
                    ended: None,
                    ended_at: None,
                    ended_after: None,
                }),
                readable: true,
                takes: true,
            }]
        );
        // The goal the transcript holds is the one its checks are of.
        let out = events(
            &mut stream,
            &[hook_feedback(&format!("[{GOAL}]: still not"))],
        );
        assert_eq!(goals_said(&out).len(), 1);

        // A session with no transcript yet holds none.
        let home = crate::scratch::Scratch::new("claude-stream-goal-none");
        let (mut stream, _) = with_transcript(&home);
        let out = opened_with_goals(&mut stream);
        assert_eq!(
            goals_said(&out),
            [GoalSaid::Holds {
                held: None,
                readable: true,
                takes: true,
            }]
        );
        // One whose transcript is there and cannot be read says nothing
        // either way.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let home = crate::scratch::Scratch::new("claude-stream-goal-unreadable");
            let (mut stream, transcript) = with_transcript(&home);
            std::fs::write(&transcript, "").unwrap();
            std::fs::set_permissions(&transcript, std::fs::Permissions::from_mode(0o000)).unwrap();
            let out = opened_with_goals(&mut stream);
            assert!(matches!(
                goals_said(&out).as_slice(),
                [GoalSaid::Holds {
                    readable: false,
                    ..
                }]
            ));
        }
    }
}
