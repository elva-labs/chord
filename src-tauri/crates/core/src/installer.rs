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
//! The writing itself lives beside the other hook files' handling, or in
//! the harness's own module, and reads and writes defensively: a file that
//! cannot be read is left alone, never replaced. The implementations here
//! only hand it what it writes where.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::account::Dirs;
use crate::migrate::{Changes, Renames};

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

    /// The files at the top of a folder the harness reads its instructions
    /// or its servers from.
    fn instruction_files(&self) -> &'static [&'static str] {
        &[]
    }

    /// The files the harness reads its instructions from in every folder
    /// above the one it runs in.
    fn instructions_above(&self) -> &'static [&'static str] {
        &[]
    }

    /// Takes out of `held`, what the harness's file `file` in a folder says
    /// read as JSON, what the harness itself writes there in the ordinary
    /// course of a session, so that what is left is compared with what the
    /// hooks write. Nothing, by default.
    fn tidy_before_compare(&self, _file: &str, _held: &mut serde_json::Value) {}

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

    /// Renames Chord's earlier server, daemon and folder in a file of the
    /// harness's that it names with `edit`, noting what changed, or could
    /// not, in `changes`. By default as `edit` says, an [`Edit::Own`] file
    /// left as it is.
    fn rename_state(&self, path: &Path, edit: Edit, renames: &Renames, changes: &mut Changes) {
        crate::migrate::rename_in(path, edit, renames, changes);
    }

    /// The folders a file among [`Installer::account_states`], named with
    /// `edit`, has records of. By default a JSON state's entries under
    /// `projects`, and none in a file of any other kind.
    fn state_folders(&self, path: &Path, edit: Edit) -> Vec<PathBuf> {
        crate::migrate::folders_in(path, edit)
    }

    /// Moves a folder's records in a file among
    /// [`Installer::account_states`], named with `edit`, from each first
    /// key of `pairs` to its second, noting what changed, or could not, in
    /// `changes`. By default a JSON state's entry under `projects`, merged
    /// into one already there, and nothing in a file of any other kind.
    fn move_folder_records(
        &self,
        path: &Path,
        edit: Edit,
        pairs: &[(String, String)],
        changes: &mut Changes,
    ) {
        crate::migrate::move_records(path, edit, pairs, changes);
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
    /// A file the project shares with its team: only the strings that are
    /// the server's name or a rule for it, as text in place.
    Text,
    /// A file only the harness's installer knows how to edit, through its
    /// own [`Installer::rename_state`], [`Installer::state_folders`] and
    /// [`Installer::move_folder_records`]. Left as it is by default.
    Own,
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
