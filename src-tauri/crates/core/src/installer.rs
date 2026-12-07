//! What Chord installs into a harness's own configuration, and takes out
//! of it again, through one trait.
//!
//! Chord hears a harness's sessions through hooks in the harness's own
//! files in a project, and points the harness at its tool server where the
//! harness keeps its servers: Claude Code in the project's local settings
//! and in each account's state, Codex in the project's hooks file and
//! config. Through [`Installer`], reached from its adapter, the core adds
//! and removes the hooks, points the harness at the tool server and takes
//! it away, reads the status, asks whether a harness's turns are heard,
//! copies the trust a project was given to its worktrees, asks whether a
//! harness's file holds more than Chord wrote there, learns which of a
//! harness's files the move to Chord's names edits and how, and maps each
//! harness's hook events onto the session log's kinds. None of these
//! chooses a file, a format or an event by the harness's name. A harness
//! whose adapter gives no installer has nothing installed for it: its turns
//! in a terminal are not heard, a session that needs the tool server has it
//! named on its command line, nothing is removed or trusted for it, and no
//! event in the session log is read as its own.
//!
//! The writing itself lives beside the other hook files' handling, which
//! reads and writes defensively: a file that cannot be read is left alone,
//! never replaced. The implementations here only hand it what it writes
//! where.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::account::{self, Dirs};
use crate::adapter::{CLAUDE_CODE_HARNESS, CODEX_HARNESS};
use crate::hook;

/// What an install, a status or a share is made with, for one call.
pub struct InstallCtx<'a> {
    /// The user's home.
    pub home: &'a Path,
    /// The accounts the user keeps, each by its directories as the window
    /// gives them. What a harness keeps per account goes into every one.
    pub accounts: &'a [Dirs],
    /// The captured environment, which the harnesses' programs run with.
    pub env: &'a HashMap<String, String>,
}

/// A harness's part in the status of a project, as [`Installer::status`]
/// answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// Whether what Chord installs for the harness is in place.
    pub installed: bool,
    /// Whether it is in place in a form the next install brings up to
    /// date. Asked only where every harness's part is installed.
    pub outdated: bool,
    /// Whether the hooks are in place where the harness does not yet trust
    /// them to run, which the next install brings about as well.
    pub untrusted: bool,
}

/// A daemon subcommand supplied by an installer. The handler receives the
/// captured home and remaining arguments, writes its diagnostics, and returns
/// the process exit status.
pub struct HookCommand {
    pub name: &'static str,
    pub run: fn(&crate::adapter::Registry, Option<&Path>, &[String]) -> i32,
}

/// How Chord's hooks and its tool server are installed for a harness, read
/// back and taken out, and what else Chord does in the harness's own
/// configuration.
pub trait Installer: Send + Sync {
    /// The folders the harness reads project customizations from, including
    /// ones Chord writes nothing in.
    fn own_folders(&self) -> &'static [&'static str] {
        &[]
    }

    /// Daemon subcommands run by the harness's hooks.
    fn hook_commands(&self) -> &'static [HookCommand] {
        &[]
    }

    /// The files the hooks write in a folder, as paths inside it. They are
    /// kept out of the repository's diffs, and one the folder's checkout
    /// tracks is neither read nor written.
    fn files(&self) -> &'static [&'static str];

    /// The file in a folder the harness keeps its hooks in.
    fn settings(&self, folder: &Path) -> PathBuf;

    /// Adds the hooks to the harness's files in `folder`, but to those
    /// named in `leave`, which are not read or written. What else is in
    /// them stays, and a file that cannot be read is an error, left as it
    /// is.
    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String>;

    /// Whether the folder holds the harness's hooks, whatever else is or is
    /// not in place, which is what a worktree is given its project's hooks
    /// by.
    fn has_hooks(&self, home: &Path, folder: &Path) -> bool;

    /// The harness's part in the status of each project: one entry for
    /// each project, in the order given. A shorter answer reads as not
    /// installed for the projects it leaves out.
    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part>;

    /// Whether a turn of the harness's in a terminal in `folder` is heard
    /// to end: its hooks there write the stop to the session log.
    fn hears_turns(&self, home: &Path, folder: &Path) -> bool;

    /// Points the harness at the daemon as its tool server in what it keeps
    /// per account, under every account: for each folder in `add`, and no
    /// longer for each other folder whose key `drop` picks. Nothing for a
    /// harness that keeps no servers per account, by default.
    fn point_accounts(
        &self,
        _ctx: &InstallCtx,
        _add: &[PathBuf],
        _drop: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Points the harness at the daemon as its tool server in the folder's
    /// own configuration, unless `leave` names the file it is kept in.
    /// Nothing for a harness that keeps no servers in a folder, by default.
    fn point_folder(
        &self,
        _ctx: &InstallCtx,
        _folder: &Path,
        _leave: &[&str],
    ) -> Result<(), String> {
        Ok(())
    }

    /// Whether the harness's own configuration for a session in `dir`,
    /// under the account whose directory for it is `config_dir` as the
    /// settings spell it, already points at the daemon `command`. `env` is
    /// the environment the harness is started with.
    fn points_at(
        &self,
        home: &Path,
        env: &HashMap<String, String>,
        dir: &Path,
        config_dir: Option<&str>,
        command: &str,
    ) -> bool;

    /// Takes the hooks out of the harness's files in `folder`, but out of
    /// those named in `leave`, which are not read or written. What else is
    /// in them stays, and a file that cannot be read is an error, left as
    /// it is. Nothing, by default.
    fn remove_hooks(&self, _home: &Path, _folder: &Path, _leave: &[&str]) -> Result<(), String> {
        Ok(())
    }

    /// Takes the daemon out of the folder's own configuration as a tool
    /// server, unless `leave` names the file it is kept in. What else is in
    /// it stays. Nothing, by default.
    fn unpoint_folder(&self, _folder: &Path, _leave: &[&str]) -> Result<(), String> {
        Ok(())
    }

    /// Has the harness trust the hooks [`Installer::add_hooks`] wrote in a
    /// folder, for a harness that runs a folder's hooks only once trusted,
    /// all but those in the files `leave` names. Called where the hooks are
    /// installed for good, never for a folder that is only looked at.
    /// Nothing, by default.
    fn trust_hooks(
        &self,
        _ctx: &InstallCtx,
        _folder: &Path,
        _leave: &[&str],
    ) -> Result<(), String> {
        Ok(())
    }

    /// Takes away the trust [`Installer::trust_hooks`] gave the hooks of a
    /// folder that is gone, under every account. Nothing, by default.
    fn untrust_hooks(&self, _ctx: &InstallCtx, _folder: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Gives the folder `to` the trust the harness's own trust question
    /// recorded for the folder `from`, under every account, where that
    /// says yes. Both are resolved paths. A file that cannot be read is
    /// left alone. Nothing, by default.
    fn trust_like(&self, _ctx: &InstallCtx, _from: &str, _to: &str) -> Result<(), String> {
        Ok(())
    }

    /// The harness's files in a project that the move to Chord's names
    /// edits, as paths inside it, each with how. A file that several
    /// installers name is edited and noted once, as the first installer
    /// in the order the harnesses are offered names it. None, by default.
    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[]
    }

    /// Each account's file of the harness's that keeps its servers and its
    /// records of the folders it ran in, each once, with how the move to
    /// Chord's names edits it. The folders it has records of are the
    /// projects the move looks in. A file that several installers name is
    /// edited and noted once, as the first installer in the order the
    /// harnesses are offered names it. None, by default.
    fn account_states(&self, _ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        Vec::new()
    }

    /// Each account's other files of the harness's that can name Chord's
    /// server, each once, with how the move to Chord's names edits it. A
    /// file that several installers name is edited and noted once, as the
    /// first installer in the order the harnesses are offered names it.
    /// None, by default.
    fn account_settings(&self, _ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        Vec::new()
    }

    /// Where the harness keeps records of each folder it ran in under a
    /// name made from the folder's path, each such directory once, with
    /// the names it gives `from` and `to`, which a folder that moves from
    /// one to the other takes with it. None, by default.
    fn records(
        &self,
        _ctx: &InstallCtx,
        _from: &Path,
        _to: &Path,
    ) -> Vec<(PathBuf, String, String)> {
        Vec::new()
    }

    /// The session's id and the event's name in a line of the session log,
    /// as the harness's hooks write them, or None for a line they do not
    /// write. By default `session_id` and `hook_event_name`, as Claude Code
    /// and Codex give them.
    fn log_ids<'a>(&self, line: &'a serde_json::Value) -> Option<(&'a str, &'a str)> {
        Some((
            line.get("session_id")?.as_str()?,
            line.get("hook_event_name")?.as_str()?,
        ))
    }

    /// The kind of the session log's line that a hook of the harness's
    /// wrote for `event`, the hook's own name for it, with the whole line
    /// as `line`. None for an event the harness does not have, or one the
    /// log has no kind for, which is every event by default.
    fn log_kind(&self, _event: &str, _line: &serde_json::Value) -> Option<LogKind> {
        None
    }
}

/// How the move to Chord's names edits a file of a harness's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// JSON settings, hooks or state: the server's entries, the names in
    /// lists of servers, the permission rules and the hooks' commands.
    Json,
    /// A TOML config: the server's table with its tools' approvals, and
    /// the records of folders.
    Toml,
    /// A file the project shares with its team: only the strings that are
    /// the server's name or a rule for it, as text in place.
    Text,
}

/// What a line of the session log says, as the window is told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    /// The user sent a prompt and the agent is at work.
    Prompt,
    /// The agent ended its turn.
    Stop,
    /// The turn ended on an error.
    Failed,
    /// The agent asks for a permission.
    Permission,
    /// The agent has waited for the user a while.
    Idle,
}

impl LogKind {
    /// The kind's name in the event the window is sent.
    pub fn name(self) -> &'static str {
        match self {
            LogKind::Prompt => "prompt",
            LogKind::Stop => "stop",
            LogKind::Failed => "failed",
            LogKind::Permission => "permission",
            LogKind::Idle => "idle",
        }
    }
}

/// Claude Code's install: the hooks in the folder's local settings, the
/// untracked one, and the server in each account's state, filed under the
/// folder's resolved path.
pub struct ClaudeCodeInstaller;

pub static CLAUDE_CODE_INSTALLER: ClaudeCodeInstaller = ClaudeCodeInstaller;

impl Installer for ClaudeCodeInstaller {
    fn files(&self) -> &'static [&'static str] {
        &[hook::CLAUDE_LOCAL]
    }

    fn settings(&self, folder: &Path) -> PathBuf {
        hook::settings_path(folder)
    }

    /// With the failed-turn hook only where the Claude Code the environment
    /// finds knows it.
    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        hook::add_claude_hooks(ctx.home, ctx.env, folder, leave)
    }

    fn has_hooks(&self, home: &Path, folder: &Path) -> bool {
        hook::claude_has_hooks(home, folder)
    }

    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
        hook::claude_status(ctx, projects)
    }

    fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
        hook::hears_stop_in(home, &hook::settings_path(folder))
    }

    /// Each account's state is read and written once, however many
    /// folders there are, and one that is not there is made only to add
    /// to.
    fn point_accounts(
        &self,
        ctx: &InstallCtx,
        add: &[PathBuf],
        drop: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        hook::claude_servers(ctx.home, ctx.accounts, ctx.env, add, drop)
    }

    /// Read from the state of the account named, or of the one the
    /// environment names, or beside `.claude` under the home.
    fn points_at(
        &self,
        home: &Path,
        env: &HashMap<String, String>,
        dir: &Path,
        config_dir: Option<&str>,
        command: &str,
    ) -> bool {
        hook::claude_points_at(home, env, dir, config_dir, command)
    }

    /// The failed-turn hook among them, wherever the Claude Code here is
    /// of a version that knows it or not.
    fn remove_hooks(&self, home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
        hook::remove_claude_hooks(home, folder, leave)
    }

    /// In each account's state, where the answer is filed under the
    /// folder's resolved path.
    fn trust_like(&self, ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
        hook::claude_trust_like(ctx, from, to)
    }

    /// The local settings, and the two files a project shares with its
    /// team, which Chord writes nothing else into.
    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[
            (hook::CLAUDE_LOCAL, Edit::Json),
            (CLAUDE_SHARED, Edit::Text),
            (MCP_SHARED, Edit::Text),
        ]
    }

    fn account_states(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        account::claude_jsons(ctx.home, ctx.accounts, ctx.env)
            .into_iter()
            .map(|state| (state, Edit::Json))
            .collect()
    }

    /// Each account's shared and local settings.
    fn account_settings(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        account::harness_dirs(&CLAUDE_CODE_HARNESS, ctx.home, ctx.accounts, ctx.env)
            .iter()
            .flat_map(|dir| {
                ["settings.json", "settings.local.json"].map(|file| (dir.join(file), Edit::Json))
            })
            .collect()
    }

    /// Its transcripts, a folder for each folder it ran in under each
    /// account's `projects`.
    fn records(&self, ctx: &InstallCtx, from: &Path, to: &Path) -> Vec<(PathBuf, String, String)> {
        let (from, to) = (
            crate::transcripts::mangle(from),
            crate::transcripts::mangle(to),
        );
        account::harness_dirs(&CLAUDE_CODE_HARNESS, ctx.home, ctx.accounts, ctx.env)
            .into_iter()
            .map(|dir| (dir.join("projects"), from.clone(), to.clone()))
            .collect()
    }

    /// A notification is a permission prompt or the agent waiting for the
    /// user, by its type; one of another type has no kind.
    fn log_kind(&self, event: &str, line: &serde_json::Value) -> Option<LogKind> {
        match event {
            "UserPromptSubmit" => Some(LogKind::Prompt),
            "Stop" => Some(LogKind::Stop),
            hook::FAILED_TURN_EVENT => Some(LogKind::Failed),
            "Notification" => match line.get("notification_type").and_then(|v| v.as_str()) {
                Some("permission_prompt") => Some(LogKind::Permission),
                Some("idle_prompt") => Some(LogKind::Idle),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The files a project shares with its team that Claude Code reads, as
/// paths inside it.
const CLAUDE_SHARED: &str = ".claude/settings.json";
const MCP_SHARED: &str = ".mcp.json";

/// Codex's install: the hooks in the folder's hooks file, and the server
/// in the folder's own config beside it.
pub struct CodexInstaller;

pub static CODEX_INSTALLER: CodexInstaller = CodexInstaller;

impl Installer for CodexInstaller {
    fn files(&self) -> &'static [&'static str] {
        &[hook::CODEX_HOOKS, hook::CODEX_CONFIG]
    }

    fn settings(&self, folder: &Path) -> PathBuf {
        hook::codex_hooks_path(folder)
    }

    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        hook::add_codex_hooks(ctx.home, folder, leave)
    }

    /// Codex runs a project's hooks only once trusted, so each account's
    /// config is given the trust of the hooks Chord wrote, and of none the
    /// user wrote.
    fn trust_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&hook::CODEX_HOOKS) {
            return Ok(());
        }
        hook::trust_codex_hooks(ctx, folder)
    }

    fn untrust_hooks(&self, ctx: &InstallCtx, folder: &Path) -> Result<(), String> {
        hook::untrust_codex_hooks(ctx, folder)
    }

    /// Codex's hooks are written alongside Claude Code's and not asked
    /// about, since a project without Codex has none.
    fn has_hooks(&self, _home: &Path, _folder: &Path) -> bool {
        true
    }

    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
        hook::codex_status(ctx, projects)
    }

    fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
        hook::hears_stop_in(home, &hook::codex_hooks_path(folder))
    }

    /// Made where there is none, and an entry for the daemon is given the
    /// approvals the hooks write and keeps the rest of what it says.
    fn point_folder(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&hook::CODEX_CONFIG) {
            return Ok(());
        }
        hook::point_codex(ctx.home, folder)
    }

    /// Read from the folder's own config, whatever the account.
    fn points_at(
        &self,
        _home: &Path,
        _env: &HashMap<String, String>,
        dir: &Path,
        _config_dir: Option<&str>,
        command: &str,
    ) -> bool {
        hook::codex_points_at(dir, command)
    }

    /// A hooks file that held nothing but the hooks goes with them.
    fn remove_hooks(&self, home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
        hook::remove_codex_hooks(home, folder, leave)
    }

    /// A config that held nothing but the server goes with it. A
    /// `[mcp_servers]` header the user wrote stays, with whatever is said
    /// above it, though no server is left under it.
    fn unpoint_folder(&self, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&hook::CODEX_CONFIG) {
            return Ok(());
        }
        hook::unpoint_codex(folder)
    }

    /// In each account's config, where the answer is filed under the
    /// folder's resolved path. A config that is not there is not made.
    fn trust_like(&self, ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
        hook::codex_trust_like(ctx, from, to)
    }

    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[
            (hook::CODEX_HOOKS, Edit::Json),
            (hook::CODEX_CONFIG, Edit::Toml),
        ]
    }

    /// Each account's config, which keeps the servers and the folders'
    /// trust.
    fn account_states(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        account::harness_dirs(&CODEX_HARNESS, ctx.home, ctx.accounts, ctx.env)
            .into_iter()
            .map(|codex| (codex.join("config.toml"), Edit::Toml))
            .collect()
    }

    fn log_kind(&self, event: &str, _line: &serde_json::Value) -> Option<LogKind> {
        match event {
            "UserPromptSubmit" => Some(LogKind::Prompt),
            "Stop" => Some(LogKind::Stop),
            "PermissionRequest" => Some(LogKind::Permission),
            _ => None,
        }
    }
}
