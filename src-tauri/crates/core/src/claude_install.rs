//! What Chord installs for Claude Code, and the state of Claude Code's it
//! reads and writes.
//!
//! Claude Code takes Chord's hooks in a folder's local settings,
//! `.claude/settings.local.json`, the untracked one, so nobody finds them
//! in a diff they did not ask for. It keeps the servers it is pointed at,
//! and the answers to its own trust question, per folder in each account's
//! state file, `.claude.json`, filed under the folder's resolved path.
//! The reading and writing of hook files that every harness shares lives
//! with the hooks; what is here is what only Claude Code has.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::account::{self, expand, launch_dir, Dirs};
use crate::adapter::{CLAUDE_CONFIG_VAR, SERVER_NAME};
use crate::claude_harness::CLAUDE_CODE_HARNESS;
use crate::hook::{
    activity_command, add_entry, command, daemon_path, has_command, hears_commands, hears_stop_in,
    read_for_writing, read_settings, remove_command, remove_entries, reports_command,
    reports_entry, session_entry, state_key, update_settings, write_settings, PROMPT_EVENT,
};
use crate::installer::{Edit, InstallCtx, Installer, LogKind, Part};

/// The file the hooks write in a folder for Claude Code, as a path inside
/// it.
pub(crate) const CLAUDE_LOCAL: &str = ".claude/settings.local.json";

/// Claude Code's install: the hooks in the folder's local settings, the
/// untracked one, and the server in each account's state, filed under the
/// folder's resolved path.
pub struct ClaudeCodeInstaller;

pub static CLAUDE_CODE_INSTALLER: ClaudeCodeInstaller = ClaudeCodeInstaller;

impl Installer for ClaudeCodeInstaller {
    fn own_folders(&self) -> &'static [&'static str] {
        &[".claude"]
    }

    /// Its instructions, and the servers a project shares with its team.
    fn instruction_files(&self) -> &'static [&'static str] {
        &["CLAUDE.md", "CLAUDE.local.md", MCP_SHARED]
    }

    fn instructions_above(&self) -> &'static [&'static str] {
        &["CLAUDE.md", "CLAUDE.local.md"]
    }

    /// In its local settings, the rules it keeps there when the user allows
    /// a tool at its own prompt.
    fn tidy_before_compare(&self, file: &str, held: &mut Value) {
        if file == CLAUDE_LOCAL {
            drop_prompt_rules(held);
        }
    }

    fn files(&self) -> &'static [&'static str] {
        &[CLAUDE_LOCAL]
    }

    fn settings(&self, folder: &Path) -> PathBuf {
        settings_path(folder)
    }

    /// With the failed-turn hook only where the Claude Code the environment
    /// finds knows it.
    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        add_claude_hooks(ctx.home, ctx.env, folder, leave)
    }

    fn has_hooks(&self, home: &Path, folder: &Path) -> bool {
        claude_has_hooks(home, folder)
    }

    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
        claude_status(ctx, projects)
    }

    fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
        hears_stop_in(home, &settings_path(folder))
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
        claude_servers(ctx.home, ctx.accounts, ctx.env, add, drop)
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
        claude_points_at(home, env, dir, config_dir, command)
    }

    /// The failed-turn hook among them, wherever the Claude Code here is
    /// of a version that knows it or not.
    fn remove_hooks(&self, home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
        remove_claude_hooks(home, folder, leave)
    }

    /// In each account's state, where the answer is filed under the
    /// folder's resolved path.
    fn trust_like(&self, ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
        claude_trust_like(ctx, from, to)
    }

    /// The local settings, and the two files a project shares with its
    /// team, which Chord writes nothing else into.
    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[
            (CLAUDE_LOCAL, Edit::Json),
            (CLAUDE_SHARED, Edit::Text),
            (MCP_SHARED, Edit::Text),
        ]
    }

    fn account_states(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        claude_jsons(ctx.home, ctx.accounts, ctx.env)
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
        let target = crate::claude_records::writing_name(to);
        let mut sources = crate::claude_records::folder_names(from);
        sources.retain(|source| *source != target);
        // The account's records directory is returned even when its key stays the same.
        if sources.is_empty() {
            sources.push(target.clone());
        }
        account::harness_dirs(&CLAUDE_CODE_HARNESS, ctx.home, ctx.accounts, ctx.env)
            .into_iter()
            .flat_map(|dir| {
                sources
                    .iter()
                    .cloned()
                    .map(|source| (dir.join("projects"), source, target.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// A notification is a permission prompt or the agent waiting for the
    /// user, by its type; one of another type has no kind.
    fn log_kind(&self, event: &str, line: &serde_json::Value) -> Option<LogKind> {
        match event {
            "UserPromptSubmit" => Some(LogKind::Prompt),
            "Stop" => Some(LogKind::Stop),
            FAILED_TURN_EVENT => Some(LogKind::Failed),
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

/// Claude Code's file of per-project state, where the trust it was given
/// and the servers it was pointed at are kept: `.claude.json` inside a
/// configuration directory, and beside `.claude` under the home when there
/// is none.
pub fn claude_json(home: &Path, dir: Option<&str>, env: &HashMap<String, String>) -> PathBuf {
    match dir.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => expand(home, dir).join(CLAUDE_STATE),
        None => match launch_dir(home, env, CLAUDE_CONFIG_VAR) {
            Some(dir) => dir.join(CLAUDE_STATE),
            None => home.join(CLAUDE_STATE),
        },
    }
}

const CLAUDE_STATE: &str = ".claude.json";

/// Claude Code's state file for its own account and for each account
/// given, each once. What is written for a project goes into every one, so
/// a session under any account finds it.
pub fn claude_jsons(home: &Path, accounts: &[Dirs], env: &HashMap<String, String>) -> Vec<PathBuf> {
    let mut paths = vec![claude_json(home, None, env)];
    for account in accounts {
        let path = claude_json(home, account.of(&CLAUDE_CODE_HARNESS.id), env);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Only the tools that change files. Reacting to a Read would be noise.
const MATCHER: &str = "Edit|Write|MultiEdit|NotebookEdit";

/// The tool that runs shell commands, whose calls go to the session log
/// for the plugins that listen for commands.
const COMMAND_MATCHER: &str = "Bash";

/// The session events Claude Code reports, by its own names for them; a
/// permission prompt comes as a `Notification`.
const CLAUDE_SESSION_EVENTS: &[&str] = &["UserPromptSubmit", "Stop", "Notification"];

/// The event Claude Code reports a turn an error ended with, a usage limit
/// among them, in place of its stop, and the first version that knows it.
/// A Claude Code older than that reads an event it does not know as a
/// broken settings file and ignores the whole file, the user's own
/// permissions with it, so the entry goes in only where the Claude Code on
/// the machine knows the event. Codex has no such event.
pub(crate) const FAILED_TURN_EVENT: &str = "StopFailure";
const FAILED_TURN_SINCE: (u64, u64, u64) = (2, 1, 78);

/// What `claude --version` was found to say of each binary, by its path,
/// its size and when it last changed, so it is asked once for each.
type Known = Vec<(PathBuf, Option<(u64, std::time::SystemTime)>, bool)>;
static KNOWN: Mutex<Known> = Mutex::new(Vec::new());

/// How long `claude --version` is given to answer. The chats folder's
/// check and the hooks' status wait on it, and the window's projects wait
/// on the chats folder.
const VERSION_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether the Claude Code the environment finds knows the failed-turn
/// event: it says a version of that one's or later. False where none is
/// found, or it says no version, or it does not answer in time, so nothing
/// it cannot read goes in.
fn claude_knows_failed_turns(home: &Path, env: &HashMap<String, String>) -> bool {
    let Some(binary) = crate::env::find_on_path(env, "claude") else {
        return false;
    };
    let stamp = std::fs::metadata(&binary)
        .ok()
        .and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, _, knows)) = known
        .iter()
        .find(|(path, at, _)| path == &binary && at == &stamp)
    {
        return *knows;
    }
    let mut command = crate::adapter::process(&binary, env);
    crate::adapter::prepare_process(&mut command, home, env);
    command
        .arg("--version")
        .stdout(std::process::Stdio::piped());
    // A claude that does not answer in time is asked again next time
    // rather than remembered as one too old for the event.
    let Some((_, text)) = crate::setup::run_until(&mut command, VERSION_DEADLINE) else {
        return false;
    };
    let knows = text
        .split_whitespace()
        .find_map(crate::version::numbers)
        .is_some_and(|version| version >= FAILED_TURN_SINCE);
    known.retain(|(path, _, _)| path != &binary);
    known.push((binary, stamp, knows));
    knows
}

/// Whether the Claude Code state of the account whose directory is
/// `config_dir` points Claude Code at the daemon `command` for `dir`.
pub(crate) fn claude_points_at(
    home: &Path,
    env: &HashMap<String, String>,
    dir: &Path,
    config_dir: Option<&str>,
    command: &str,
) -> bool {
    let key = dunce::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .to_string();
    read_settings(&claude_json(home, config_dir, env))
        .get("projects")
        .and_then(|projects| projects.get(&key))
        .and_then(|project| project.get("mcpServers"))
        .and_then(|servers| servers.get(SERVER_NAME))
        .and_then(|server| server.get("command"))
        .and_then(Value::as_str)
        == Some(command)
}

/// Claude Code's local settings in a folder, where the hooks go.
pub(crate) fn settings_path(project: &Path) -> PathBuf {
    project.join(".claude").join("settings.local.json")
}

/// Claude Code's part of the status of each project: installed where its
/// local settings hold every hook and, with a daemon here, the prompt hook
/// that asks through it and the server in every account's state; out of
/// date where they hold a tool hook on the shell tool while no enabled
/// plugin listens for commands, or none while one does. Each account's
/// state, which can be large, is read and parsed once for all of them, and
/// only when a project with the hooks in place needs it.
pub(crate) fn claude_status(ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
    let home = ctx.home;
    let daemon_here = daemon_path(home).is_file();
    let hears = hears_commands(home);
    let failures = claude_knows_failed_turns(home, ctx.env);
    let mut servers: Option<Vec<Map<String, Value>>> = None;
    projects
        .iter()
        .map(|project| {
            let read = read_settings(&settings_path(project));
            let hooks = has_hooks_in(&read, home, failures);
            // With a daemon here the server and the prompt hook that asks
            // through it are part of what is installed: a project that got
            // the hooks before there was either is brought up to date by the
            // next install.
            let installed = hooks
                && (!daemon_here
                    || has_command(&read, PROMPT_EVENT, &reports_command(home)) && {
                        let states = servers
                            .get_or_insert_with(|| read_servers(home, ctx.accounts, ctx.env));
                        has_server(states, home, project)
                    });
            Part {
                installed,
                outdated: has_command(&read, "PostToolUse", &activity_command(home)) != hears,
                untrusted: false,
            }
        })
        .collect()
}

/// Gives the folder `to` Claude Code's trust where `from` has it, in each
/// account's state.
pub(crate) fn claude_trust_like(ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
    let files = claude_jsons(ctx.home, ctx.accounts, ctx.env);
    crate::hook::copy_trust(files.iter().map(|file| trust_claude(file, from, to)))
}

fn trust_claude(claude: &Path, from: &str, to: &str) -> Result<(), String> {
    update_settings(claude, |state| {
        let Some(projects) = state.get("projects").and_then(Value::as_object) else {
            return Ok(false);
        };
        if accepted(projects, from) {
            accept_trust(state, to)
        } else {
            Ok(false)
        }
    })
}

/// Sets the record Claude Code's trust question writes for a folder, and
/// says whether it was not set already.
fn accept_trust(state: &mut Map<String, Value>, key: &str) -> Result<bool, String> {
    let entry = state
        .entry("projects")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("Claude's projects state is not an object")?
        .entry(key.to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("Claude's project state is not an object")?;
    if entry.get("hasTrustDialogAccepted") == Some(&Value::Bool(true)) {
        return Ok(false);
    }
    entry.insert("hasTrustDialogAccepted".into(), Value::Bool(true));
    Ok(true)
}

/// Decide the target from this attempt's state and edit only its trust flag.
fn edit_trust<T>(
    path: &Path,
    mut check: impl FnMut() -> Result<T, String>,
    target: impl Fn(&Map<String, Value>, T) -> Result<String, String>,
) -> Result<(), String> {
    const FLAG: &str = "hasTrustDialogAccepted";
    crate::hook::edit_prepared_text(
        path,
        || Ok((None, check()?)),
        |text, checked| {
            let mut state = crate::hook::settings_object(path, text)?;
            let key = target(&state, checked)?;
            if let Some(duplicate) = crate::json_text::twice(text, &["projects", &key, FLAG]) {
                return Err(format!("{} gives {duplicate:?} twice", path.display()));
            }
            if !accept_trust(&mut state, &key)? {
                return Ok(None);
            }
            if text.trim().is_empty() {
                return crate::hook::settings_text(&state).map(Some);
            }
            crate::json_text::set(text, &["projects", &key], FLAG, &Value::Bool(true))
                .map(Some)
                .map_err(|why| format!("{} was left as it is: {why}", path.display()))
        },
    )
}

fn claude_key(path: &Path) -> String {
    let name = path.to_string_lossy();
    #[cfg(windows)]
    {
        name.replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        name.into_owned()
    }
}

/// The keys Claude Code may file a folder's trust under: the path as given
/// and as resolved, using forward slashes for directory separators.
fn claude_keys(folder: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    for path in [
        folder.to_path_buf(),
        dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf()),
    ] {
        let key = claude_key(&path);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// Claude Code can create a project with a default false before asking.
/// Only true records an answer.
fn accepted(projects: &Map<String, Value>, key: &str) -> bool {
    projects
        .get(key)
        .and_then(|p| p.get("hasTrustDialogAccepted"))
        == Some(&Value::Bool(true))
}

struct TrustFolders {
    resolved: PathBuf,
    worktree: Option<(Vec<String>, PathBuf)>,
}

impl TrustFolders {
    fn lookup(home: &Path, folder: &Path) -> Self {
        Self {
            resolved: crate::trust::resolved(folder),
            worktree: crate::trust::offer(home, folder)
                .map(|repo| (claude_keys(repo.path), repo.root)),
        }
    }

    fn target(self, state: &Map<String, Value>, folder: &Path) -> PathBuf {
        let projects = state.get("projects").and_then(Value::as_object);
        let trusted = |key: &str| projects.is_some_and(|p| accepted(p, key));
        if trusted(&claude_key(folder)) {
            return folder.to_owned();
        }
        if let Some((keys, root)) = self.worktree {
            if !trusted(&claude_key(&self.resolved))
                && !keys.iter().any(|key| trusted(key))
                && !trusted(&claude_key(&root))
            {
                return root;
            }
        }
        self.resolved
    }
}

pub(crate) fn claude_trust_target(home: &Path, state: &Path, folder: &Path) -> PathBuf {
    TrustFolders::lookup(home, folder).target(&read_settings(state), folder)
}

pub(crate) fn confirm_trust(
    home: &Path,
    state: &Path,
    folder: &Path,
    expected: &Path,
) -> Result<(), String> {
    let mut lookup = crate::trust::Lookup::new();
    edit_trust(
        state,
        || {
            let home = home.to_owned();
            lookup.read(folder, move |path| TrustFolders::lookup(&home, path))
        },
        |read, folders| {
            let target = folders.target(read, folder);
            crate::integrated::check_trust_target(&target, expected)?;
            Ok(claude_key(&target))
        },
    )
}

pub(crate) fn record_exact(
    state: &Path,
    folder: &Path,
    check: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), String> {
    edit_trust(state, check, |_, ()| Ok(claude_key(folder)))
}

/// Whether Claude Code holds a folder as trusted, by the record its own
/// trust question writes in the state file given. It can trust a folder
/// directly, through a parent, or through a linked worktree's main checkout.
pub fn claude_trusts(state: &Path, folder: &Path) -> bool {
    claude_trusts_apart_from(state, folder, None)
}

/// Whether Claude Code holds a folder as trusted, as [`claude_trusts`]
/// says, but by no record of the folder `apart`, as given or resolved.
pub fn claude_trusts_apart_from(state: &Path, folder: &Path, apart: Option<&Path>) -> bool {
    let skipped = apart.map(claude_keys).unwrap_or_default();
    let read = read_settings(state);
    let Some(projects) = read.get("projects").and_then(Value::as_object) else {
        return false;
    };
    let says_yes = |key: &str| !skipped.iter().any(|s| s == key) && accepted(projects, key);
    if let Some(repo) = crate::trust::linked(folder) {
        if claude_keys(&repo.root).iter().any(|key| says_yes(key)) {
            return true;
        }
    }
    claude_keys(folder).iter().any(|key| {
        let mut at = Some(Path::new(key));
        while let Some(path) = at {
            let key = claude_key(path);
            if !key.is_empty() && says_yes(&key) {
                return true;
            }
            at = path.parent();
        }
        false
    })
}

/// Records in the state file given that the user trusts a folder, as
/// Claude Code's own trust question does when the answer is yes.
pub fn claude_trust(state: &Path, folder: &Path) -> Result<(), String> {
    let mut lookup = crate::trust::Lookup::new();
    edit_trust(
        state,
        || lookup.read(folder, crate::trust::resolved),
        |_, path| Ok(claude_key(&path)),
    )
}

/// Whether Claude Code's local settings in the folder hold the hooks,
/// whatever else is or is not in place, the failed-turn hook among them.
pub(crate) fn claude_has_hooks(home: &Path, folder: &Path) -> bool {
    has_hooks_in(&read_settings(&settings_path(folder)), home, false)
}

/// Whether Claude Code's settings hold the tool hook and every session
/// hook, and the failed-turn hook where `failures` says the Claude Code on
/// the machine knows it.
fn has_hooks_in(settings: &Map<String, Value>, home: &Path, failures: bool) -> bool {
    has_command(settings, "PostToolUse", &command(home))
        && CLAUDE_SESSION_EVENTS
            .iter()
            .all(|event| has_command(settings, event, &activity_command(home)))
        && (!failures || has_command(settings, FAILED_TURN_EVENT, &activity_command(home)))
}

/// Adds the hooks to Claude Code's local settings in a folder, unless
/// `leave` names them. The prompt hook that asks through the daemon goes
/// in only where there is a daemon, and the failed-turn hook only where
/// the Claude Code the environment finds knows it.
pub(crate) fn add_claude_hooks(
    home: &Path,
    env: &HashMap<String, String>,
    folder: &Path,
    leave: &[&str],
) -> Result<(), String> {
    let failures = claude_knows_failed_turns(home, env);
    let asks = daemon_path(home).is_file();
    if !leave.contains(&CLAUDE_LOCAL) {
        let path = settings_path(folder);
        let (_guard, mut settings) = read_for_writing(&path)?;
        let mut changed = add_entry(
            &mut settings,
            "PostToolUse",
            json!({
                "matcher": MATCHER,
                "hooks": [{ "type": "command", "command": command(home) }],
            }),
        )?;
        if hears_commands(home) {
            changed |= add_entry(
                &mut settings,
                "PostToolUse",
                json!({
                    "matcher": COMMAND_MATCHER,
                    "hooks": [{ "type": "command", "command": activity_command(home) }],
                }),
            )?;
        } else {
            changed |= remove_command(&mut settings, "PostToolUse", &activity_command(home));
        }
        for event in CLAUDE_SESSION_EVENTS {
            changed |= add_entry(&mut settings, event, session_entry(home))?;
        }
        if failures {
            changed |= add_entry(&mut settings, FAILED_TURN_EVENT, session_entry(home))?;
        }
        if asks {
            changed |= add_entry(&mut settings, PROMPT_EVENT, reports_entry(home))?;
        }
        if changed {
            write_settings(&path, &settings)?;
        }
    }
    Ok(())
}

/// The `projects` of each account's Claude Code state, in the order of the
/// accounts, each file read and parsed once.
fn read_servers(
    home: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Vec<Map<String, Value>> {
    claude_jsons(home, accounts, env)
        .iter()
        .map(|claude| {
            #[cfg(test)]
            tests::STATE_READS.with(|reads| reads.set(reads.get() + 1));
            match read_settings(claude).remove("projects") {
                Some(Value::Object(projects)) => projects,
                _ => Map::new(),
            }
        })
        .collect()
}

/// Whether every account's state points Claude Code at the daemon here for
/// the project.
fn has_server(states: &[Map<String, Value>], home: &Path, project: &Path) -> bool {
    let key = dunce::canonicalize(project)
        .unwrap_or_else(|_| project.to_path_buf())
        .to_string_lossy()
        .to_string();
    let daemon = daemon_path(home).to_string_lossy().to_string();
    states.iter().all(|projects| {
        projects
            .get(&key)
            .and_then(|project| project.get("mcpServers"))
            .and_then(|servers| servers.get(SERVER_NAME))
            .and_then(|server| server.get("command"))
            .and_then(Value::as_str)
            == Some(daemon.as_str())
    })
}

/// Changes where every account's Claude Code state points Claude Code at
/// the daemon: at it for each folder in `add`, and no longer for each other
/// folder whose key `drop` picks. Each state file is read and written once,
/// however many folders there are, and one that is not there is made only
/// to add to.
pub(crate) fn claude_servers(
    home: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
    add: &[PathBuf],
    drop: impl Fn(&str) -> bool,
) -> Result<(), String> {
    let daemon = daemon_path(home).to_string_lossy().to_string();
    let entry = json!({ "type": "stdio", "command": daemon, "args": ["mcp"] });
    let add: Vec<String> = add.iter().map(|folder| state_key(folder)).collect();
    for claude in claude_jsons(home, accounts, env) {
        if add.is_empty() && !claude.exists() {
            continue;
        }
        update_settings(&claude, |state| {
            let mut changed = false;
            if let Some(projects) = state.get_mut("projects").and_then(Value::as_object_mut) {
                for (key, project) in projects.iter_mut() {
                    if add.contains(key) || !drop(key) {
                        continue;
                    }
                    changed |= project
                        .get_mut("mcpServers")
                        .and_then(Value::as_object_mut)
                        .is_some_and(|servers| servers.remove(SERVER_NAME).is_some());
                }
            }
            for key in &add {
                let servers = state
                    .entry("projects")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or("Claude's projects state is not an object")?
                    .entry(key.clone())
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or("Claude's project state is not an object")?
                    .entry("mcpServers")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or("Claude's mcpServers state is not an object")?;
                if servers.get(SERVER_NAME) != Some(&entry) {
                    servers.insert(SERVER_NAME.into(), entry.clone());
                    changed = true;
                }
            }
            Ok(changed)
        })?;
    }
    Ok(())
}

/// Takes our entries out of Claude Code's local settings in a folder,
/// unless `leave` names them.
pub(crate) fn remove_claude_hooks(
    home: &Path,
    folder: &Path,
    leave: &[&str],
) -> Result<(), String> {
    let path = settings_path(folder);
    if path.exists() && !leave.contains(&CLAUDE_LOCAL) {
        let (_guard, mut settings) = read_for_writing(&path)?;
        for event in ["PostToolUse", FAILED_TURN_EVENT]
            .iter()
            .chain(CLAUDE_SESSION_EVENTS)
        {
            remove_entries(&mut settings, event, home);
        }
        write_settings(&path, &settings)?;
    }
    Ok(())
}

/// Takes out of Claude Code's local settings the `allow` rules of the
/// shapes its own prompt writes when the user says yes and not to ask
/// again: a tool with what it is allowed for, one server's tool, and a web
/// search. A `permissions` left with nothing goes. Any other rule, and any
/// other permission setting, stays to be counted.
fn drop_prompt_rules(settings: &mut Value) {
    let Some(permissions) = settings
        .get_mut("permissions")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    if let Some(allow) = permissions.get_mut("allow").and_then(Value::as_array_mut) {
        allow.retain(|rule| !rule.as_str().is_some_and(is_prompt_rule));
        if allow.is_empty() {
            permissions.remove("allow");
        }
    }
    if permissions.is_empty() {
        if let Some(settings) = settings.as_object_mut() {
            settings.remove("permissions");
        }
    }
}

/// Whether a rule is of a shape Claude Code's prompt writes: `Tool(what)`
/// for something narrower than everything, `mcp__server__tool`, or
/// `WebSearch`.
fn is_prompt_rule(rule: &str) -> bool {
    if rule == "WebSearch" {
        return true;
    }
    if let Some(rest) = rule.strip_prefix("mcp__") {
        return rest.split_once("__").is_some_and(|(server, tool)| {
            !server.is_empty() && !tool.is_empty() && !tool.contains('*')
        });
    }
    let Some((tool, what)) = rule.split_once('(') else {
        return false;
    };
    let Some(what) = what.strip_suffix(')') else {
        return false;
    };
    let what = what.trim();
    !tool.is_empty()
        && tool.chars().all(|c| c.is_ascii_alphanumeric())
        && !what.is_empty()
        && !matches!(what, "*" | ":*" | "**" | "//**" | "/**" | "~/**")
}

#[cfg(test)]
#[path = "claude_install_tests.rs"]
pub(crate) mod tests;
