//! Optional hooks, so the panes hear from the agent rather than guess.
//!
//! Two kinds. A `PostToolUse` hook, so the changes pane hears the moment a
//! tool changed a file; and session hooks, `UserPromptSubmit`, `Stop` and
//! the permission prompt, appended to a log the core tails, so a row says
//! exactly when its agent started, stopped, or asked for permission rather
//! than reading that off the pty. While an enabled plugin listens for
//! commands, Claude Code's `PostToolUse` on its shell tool goes to the same
//! log. Beside the session hook on the prompt, where there is a daemon, a
//! second one asks the window through it what the sessions this one started
//! did, and gives the agent the answer with the user's message. Both
//! agents take the same shape: Claude Code in the project's
//! `.claude/settings.local.json`, Codex in the project's
//! `.codex/hooks.json`, with the same events and the same stdin.
//!
//! The watcher already works, and this does not replace it: a person editing
//! in another editor still has to show up. What the hook adds is immediacy and
//! provenance. Hooks receive the tool's input on stdin, which makes this a
//! supported integration point rather than a scrape.
//!
//! It writes to the workbench's own file, never into the project, and it goes
//! in `.claude/settings.local.json` because that is the untracked one. Nobody
//! should find this in a diff they did not ask for.
//!
//! The file holds the latest event only, overwritten each time. Nothing reads
//! it back yet beyond the watcher noticing it moved, so a growing log would be
//! a growing log of nothing.

#[cfg(test)]
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::account::Dirs;
use crate::installer::{InstallCtx, Installer, Part};

/// Held across each read, change and write of an account's agent state, so
/// two installs, removals or trust writes at the same moment cannot each
/// write back a copy that lacks the other's entry. It is taken where a file
/// is read for a change and released once that file is written, never
/// across a loop over files, so no path takes it twice.
static STATE: Mutex<()> = Mutex::new(());

pub(crate) fn lock_state() -> MutexGuard<'static, ()> {
    STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A trust edit checks the folder without holding the shared state lock.
/// Only proceed if the lock is immediately available after the check.
/// Waiting behind another writer invalidates the check.
fn checked_state<T>(
    check: &mut impl FnMut() -> Result<T, String>,
) -> Result<(MutexGuard<'static, ()>, T), String> {
    use std::sync::TryLockError;
    loop {
        let checked = check()?;
        match STATE.try_lock() {
            Ok(guard) => return Ok((guard, checked)),
            Err(TryLockError::Poisoned(err)) => return Ok((err.into_inner(), checked)),
            Err(TryLockError::WouldBlock) => drop(lock_state()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookStatus {
    pub installed: bool,
    /// Whether the hooks are installed with something in a form the next
    /// install brings up to date: the project's Codex entry for the server
    /// saying nothing of its tools' approval, no tool hook on the shell tool
    /// while an enabled plugin listens for commands, or one while none does,
    /// or Codex not trusting a hook Chord wrote, as [`Self::untrusted`]
    /// says. A project that should have no hooks is still uninstalled.
    pub outdated: bool,
    /// Whether the hooks are installed where a harness does not trust them
    /// to run: Codex runs a project's hooks only once each is trusted in
    /// the account's config. The next install gives them that trust.
    pub untrusted: bool,
    /// Where the first harness's hooks file is, whether or not it exists
    /// yet.
    pub settings: String,
    pub events: String,
}

/// Where session hooks append: one JSON line per event, the hook's stdin as
/// it came. The core tails it; see `activity.rs`.
pub fn activity_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(ACTIVITY_FILE)
}

const ACTIVITY_FILE: &str = "sessions.jsonl";
const EVENTS_FILE: &str = "last-tool-use.json";

pub fn events_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(EVENTS_FILE)
}

/// The file whose presence says an enabled plugin listens for commands, so
/// the hooks carry the one on the shell tool. The plugins keep it.
pub fn hears_commands_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("hears-commands")
}

/// Whether an enabled plugin listens for commands.
pub fn hears_commands(home: &Path) -> bool {
    hears_commands_path(home).is_file()
}

/// Says whether an enabled plugin listens for commands, for the next
/// install and status to read, and whether that is news.
pub fn set_hears_commands(home: &Path, on: bool) -> bool {
    let path = hears_commands_path(home);
    if on == path.is_file() {
        return false;
    }
    if on {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, "");
    } else {
        let _ = std::fs::remove_file(&path);
    }
    true
}

/// Where the daemon lives on a machine, which is also the MCP server the
/// agents are pointed at: on a remote the connection runs it from here,
/// and on the desktop the app puts its own build here when the hooks go
/// in. Without one here there is no server to name, and the hooks alone
/// are installed.
pub fn daemon_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("bin").join(DAEMON_FILE)
}

/// The daemon's file name on this kind of machine.
pub const DAEMON_FILE: &str = if cfg!(windows) {
    "chord-remote.exe"
} else {
    "chord-remote"
};

/// The files the hooks write in a folder, as paths inside it: each
/// harness's, as its installer names them, in the order the harnesses are
/// offered.
fn files(registry: &crate::adapter::Registry) -> Vec<&'static str> {
    installers(registry)
        .flat_map(|installer| installer.files().iter().copied())
        .collect()
}

/// Where a session that needs the workbench's tools finds the tool server.
#[derive(Debug, PartialEq, Eq)]
pub enum ToolServer {
    /// The agent's own configuration for the directory points at it.
    Configured,
    /// The daemon is here and the agent is not pointed at it, so it is
    /// named on the session's own command line.
    Named(PathBuf),
    /// There is no daemon on this machine to serve the tools.
    Missing,
}

/// Where a session in `dir` finds the tool server: the daemon, when there is
/// one here, named on the command line unless the agent's own configuration
/// for the directory already points at it, as the harness's installer
/// reads it. A harness with no installer is never pointed at it, so the
/// daemon is named. `config_dir` is the account's directory for the agent,
/// spelled as the settings spell it, and `env` the environment the agent is
/// started with.
#[cfg(test)]
pub(crate) fn test_tool_server(
    home: &Path,
    dir: &Path,
    agent: &str,
    config_dir: Option<&str>,
    env: &HashMap<String, String>,
) -> ToolServer {
    tool_server(
        &crate::adapter::Registry::default(),
        home,
        dir,
        agent,
        config_dir,
        env,
    )
}

pub fn tool_server(
    registry: &crate::adapter::Registry,
    home: &Path,
    dir: &Path,
    agent: &str,
    config_dir: Option<&str>,
    env: &HashMap<String, String>,
) -> ToolServer {
    let daemon = daemon_path(home);
    if !daemon.is_file() {
        return ToolServer::Missing;
    }
    let command = daemon.to_string_lossy().to_string();
    let installed = installer_for(registry, agent)
        .is_some_and(|installer| installer.points_at(home, env, dir, config_dir, &command));
    if installed {
        ToolServer::Configured
    } else {
        ToolServer::Named(daemon)
    }
}

/// Every harness's installer, in the order the harnesses are offered.
pub(crate) fn installers(
    registry: &crate::adapter::Registry,
) -> impl Iterator<Item = &dyn Installer> + '_ {
    registry
        .adapters()
        .filter_map(|adapter| adapter.installer())
}

/// The installer of the harness `agent` names, where it has one.
fn installer_for<'a>(
    registry: &'a crate::adapter::Registry,
    agent: &str,
) -> Option<&'a dyn Installer> {
    registry
        .adapter_for(agent)
        .and_then(|adapter| adapter.installer())
}

/// The event at which the agent is told what the sessions it started did,
/// as the user's message goes in.
pub(crate) const PROMPT_EVENT: &str = "UserPromptSubmit";

/// The command the prompt hook runs beside the session hook: the daemon
/// asks the window what the agent is told, and prints it for the agent.
/// It never fails the prompt: a daemon from a version without the
/// command, or one that cannot ask, says nothing and the prompt goes on.
pub(crate) fn reports_command(home: &Path) -> String {
    reports_command_of(&daemon_path(home))
}

fn reports_command_of(daemon: &Path) -> String {
    format!(
        "{daemon} reports 2>/dev/null || true",
        daemon = shell_quote(&bash_path(&daemon.to_string_lossy())),
    )
}

pub(crate) fn reports_entry(home: &Path) -> Value {
    json!({ "hooks": [{ "type": "command", "command": reports_command(home) }] })
}

/// The command a session hook runs: add what the agent said to the log.
pub(crate) fn activity_command(home: &Path) -> String {
    file_command(&activity_path(home), ">>")
}

/// A command that writes what it reads to `file`, making its folder
/// first: `>>` adds to the file, `>` replaces it.
fn file_command(file: &Path, how: &str) -> String {
    format!(
        "mkdir -p {parent} && cat {how} {file}",
        parent = shell_quote(&bash_path(&file.parent().unwrap_or(file).to_string_lossy())),
        file = shell_quote(&bash_path(&file.to_string_lossy())),
    )
}

/// The commands the hooks run, as made for the app's folder `dir` and the
/// daemon at `daemon`: the tool event's, the session events', the prompt's.
pub(crate) fn commands_at(dir: &Path, daemon: &Path) -> [String; 3] {
    [
        file_command(&dir.join(EVENTS_FILE), ">"),
        file_command(&dir.join(ACTIVITY_FILE), ">>"),
        reports_command_of(daemon),
    ]
}

/// The command the hook runs: replace our file with what the agent just did.
/// Claude Code runs hooks through a POSIX shell on every platform, Git Bash
/// on Windows, so the command is the same everywhere and the paths are
/// spelled the way that shell reads them.
pub(crate) fn command(home: &Path) -> String {
    file_command(&events_path(home), ">")
}

/// A path as Git Bash reads it: forward slashes. Elsewhere a path is already
/// that, and a backslash in one is a character, not a separator.
pub(crate) fn bash_path(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_string()
    }
}

/// Makes sure the file exists, so the watcher has something to attach to
/// before the hook has ever fired.
fn touch_events(home: &Path) -> Result<(), String> {
    for path in [events_path(home), activity_path(home)] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("could not create {parent:?}: {e}"))?;
        }
        if !path.exists() {
            std::fs::write(&path, "").map_err(|e| format!("could not create {path:?}: {e}"))?;
        }
    }
    Ok(())
}

/// Single quotes, with the one escape that needs: a path can contain anything.
pub(crate) fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A settings file read as an object, empty where it is not there or not
/// an object. A byte order mark at its start, which editors on Windows
/// write, is not part of the JSON.
pub(crate) fn read_settings(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| {
            serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()
        })
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// Project writers take turns only with writers of the same file. Resolve
/// the path before entering the table, which never covers filesystem work.
static WRITING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static AVAILABLE: Condvar = Condvar::new();

pub(crate) struct FileWrite(PathBuf);

impl FileWrite {
    pub(crate) fn new(path: &Path) -> Self {
        let path = canonical(path);
        let mut writing = WRITING.lock().unwrap();
        while writing.contains(&path) {
            writing = AVAILABLE.wait(writing).unwrap();
        }
        writing.insert(path.clone());
        Self(path)
    }
}

impl Drop for FileWrite {
    fn drop(&mut self) {
        WRITING.lock().unwrap().remove(&self.0);
        AVAILABLE.notify_all();
    }
}

/// Keep the guard through the install or removal so a rename cannot
/// replace the file between this read and the write.
pub(crate) fn read_for_writing(path: &Path) -> Result<(FileWrite, Map<String, Value>), String> {
    let guard = FileWrite::new(path);
    Ok((guard, settings_object(path, &read_text(path)?)?))
}

pub(crate) fn read_text(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path);
    #[cfg(test)]
    crate::trust::tests::before_lookup(path);
    match text {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("could not read {}: {error}", path.display())),
    }
}

pub(crate) fn settings_object(path: &Path, text: &str) -> Result<Map<String, Value>, String> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(format!(
            "{} is not a JSON object; leaving it alone",
            path.display()
        )),
        Err(error) => Err(format!(
            "{} is not JSON ({error}); leaving it alone",
            path.display()
        )),
    }
}

/// Whether an entry runs one of the commands given.
fn runs(entry: &Value, commands: &[String]) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hooks| {
            hooks.iter().any(|hook| {
                hook.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|command| commands.iter().any(|own| own == command))
            })
        })
}

pub(crate) fn is_ours(entry: &Value, home: &Path) -> bool {
    runs(
        entry,
        &[command(home), activity_command(home), reports_command(home)],
    )
}

/// Whether an event has an entry that runs this command.
pub(crate) fn has_command(settings: &Map<String, Value>, event: &str, command: &str) -> bool {
    let commands = [command.to_string()];
    settings
        .get("hooks")
        .and_then(|hooks| hooks.get(event))
        .and_then(Value::as_array)
        .is_some_and(|entries| entries.iter().any(|entry| runs(entry, &commands)))
}

/// Adds our entry under an event, leaving whatever else is there alone. An
/// event holds each of our commands once, and may hold more than one of
/// them.
pub(crate) fn add_entry(
    settings: &mut Map<String, Value>,
    event: &str,
    entry: Value,
) -> Result<bool, String> {
    let commands: Vec<String> = entry
        .get("hooks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|hook| hook.get("command").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let hooks = settings
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("the hooks setting is not an object")?;
    let entries = hooks
        .entry(event)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| format!("the {event} setting is not a list"))?;
    if entries.iter().any(|existing| runs(existing, &commands)) {
        return Ok(false);
    }
    entries.push(entry);
    Ok(true)
}

/// Removes the entries under an event that run this command, and the empty
/// scaffolding they leave. Says whether there was one.
pub(crate) fn remove_command(
    settings: &mut Map<String, Value>,
    event: &str,
    command: &str,
) -> bool {
    let commands = [command.to_string()];
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let Some(entries) = hooks.get_mut(event).and_then(Value::as_array_mut) else {
        return false;
    };
    let before = entries.len();
    entries.retain(|entry| !runs(entry, &commands));
    let removed = entries.len() != before;
    if entries.is_empty() {
        hooks.remove(event);
    }
    if hooks.is_empty() {
        settings.remove("hooks");
    }
    removed
}

/// Removes our entries under an event, and the empty scaffolding they leave.
pub(crate) fn remove_entries(settings: &mut Map<String, Value>, event: &str, home: &Path) {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    if let Some(entries) = hooks.get_mut(event).and_then(Value::as_array_mut) {
        entries.retain(|entry| !is_ours(entry, home));
        if entries.is_empty() {
            hooks.remove(event);
        }
    }
    if hooks.is_empty() {
        settings.remove("hooks");
    }
}

pub(crate) fn session_entry(home: &Path) -> Value {
    json!({ "hooks": [{ "type": "command", "command": activity_command(home) }] })
}

/// Installed is every harness's installer saying its part is in place, and
/// out of date is one of them saying its part is in a form the next install
/// brings up to date.
#[cfg(test)]
pub(crate) fn test_status(
    home: &Path,
    project: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> HookStatus {
    status(
        &crate::adapter::Registry::default(),
        home,
        project,
        accounts,
        env,
    )
}

pub fn status(
    registry: &crate::adapter::Registry,
    home: &Path,
    project: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> HookStatus {
    status_many(registry, home, &[project.to_path_buf()], accounts, env)
        .pop()
        .expect("one answer for one project")
}

/// The status of each project, in the order given, each harness's part
/// asked of its installer for all of them at once. The settings file the
/// status names is the first harness's hooks file.
#[cfg(test)]
pub(crate) fn test_status_many(
    home: &Path,
    projects: &[PathBuf],
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Vec<HookStatus> {
    status_many(
        &crate::adapter::Registry::default(),
        home,
        projects,
        accounts,
        env,
    )
}

pub fn status_many(
    registry: &crate::adapter::Registry,
    home: &Path,
    projects: &[PathBuf],
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Vec<HookStatus> {
    for project in projects {
        crate::migrate::project(registry, home, project);
    }
    let ctx = InstallCtx {
        home,
        accounts,
        env,
    };
    let parts: Vec<Vec<Part>> = installers(registry)
        .map(|installer| installer.status(&ctx, projects))
        .collect();
    let first = installers(registry).next();
    let events = events_path(home).to_string_lossy().to_string();
    projects
        .iter()
        .enumerate()
        .map(|(n, project)| {
            let installed = parts
                .iter()
                .all(|part| part.get(n).is_some_and(|one| one.installed));
            HookStatus {
                installed,
                outdated: installed
                    && parts
                        .iter()
                        .any(|part| part.get(n).is_some_and(|one| one.outdated)),
                untrusted: installed
                    && parts
                        .iter()
                        .any(|part| part.get(n).is_some_and(|one| one.untrusted)),
                settings: first
                    .map(|installer| installer.settings(project))
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string(),
                events: events.clone(),
            }
        })
        .collect()
}

/// Gives a worktree the trust its project has. A harness asks, the first
/// time it runs in a directory, whether its files are to be trusted, and a
/// worktree is the project's own files under another path: what the user
/// said of the project holds for it. Each harness's installer copies the
/// answer in its own records, under every account, in the order the
/// harnesses are offered, and only where the project's says yes.
#[cfg(test)]
pub(crate) fn test_trust_like(
    home: &Path,
    project: &Path,
    worktree: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<(), String> {
    trust_like(
        &crate::adapter::Registry::default(),
        home,
        project,
        worktree,
        accounts,
        env,
    )
}

pub fn trust_like(
    registry: &crate::adapter::Registry,
    home: &Path,
    project: &Path,
    worktree: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<(), String> {
    let from = crate::trust::Lookup::new().read(project, state_key)?;
    let to = crate::trust::Lookup::new().read(worktree, state_key)?;
    let ctx = InstallCtx {
        home,
        accounts,
        env,
    };
    copy_trust(installers(registry).map(|installer| installer.trust_like(&ctx, &from, &to)))
}

/// Each account and harness is independent. Return every failure for the
/// worktree log after trying them all.
pub(crate) fn copy_trust(copies: impl Iterator<Item = Result<(), String>>) -> Result<(), String> {
    let errors: Vec<_> = copies.filter_map(Result::err).collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// Adds the hooks, leaving every other setting and every other hook alone.
/// The server goes into every account's Claude Code state, so a session
/// under any of them has the tools. The worktrees the workbench made for
/// the project get the same, as [`share`] gives them; one whose files
/// cannot be read is left as it is, and the project's own answer stands.
/// Each account's state is read and written once, however many worktrees
/// there are, and loses the server of any worktree of the project's that
/// git no longer lists or whose folder is gone. Hooks a harness could not
/// be had to trust, in the project or a worktree, leave the rest of the
/// install to go on, and what the harness said is the error once it is
/// done.
#[cfg(test)]
pub(crate) fn test_install(
    home: &Path,
    project: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<HookStatus, String> {
    install(
        &crate::adapter::Registry::default(),
        home,
        project,
        accounts,
        env,
    )
}

pub fn install(
    registry: &crate::adapter::Registry,
    home: &Path,
    project: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<HookStatus, String> {
    let ctx = InstallCtx {
        home,
        accounts,
        env,
    };
    crate::migrate::project(registry, home, project);
    let mut untrusted = add_hooks(registry, &ctx, project, &[])?;
    let listed = sharing(project);
    let mut trees = Vec::new();
    for tree in &listed {
        crate::migrate::project(registry, home, tree);
        let leave = tracked(registry, tree);
        if let Ok(more) = add_hooks(registry, &ctx, tree, &leave) {
            untrusted.extend(more);
            trees.push((tree.clone(), leave));
        }
    }
    touch_events(home)?;

    let live: Vec<String> = listed.iter().map(|tree| state_key(tree)).collect();
    let bases = worktree_bases(project);
    let gone = |key: &str| under(&bases, key) && !live.iter().any(|tree| tree == key);
    if daemon_path(home).is_file() {
        let mut folders = vec![project.to_path_buf()];
        folders.extend(trees.iter().map(|(tree, _)| tree.clone()));
        for installer in installers(registry) {
            installer.point_accounts(&ctx, &folders, &gone)?;
        }
        for installer in installers(registry) {
            installer.point_folder(&ctx, project, &[])?;
        }
        for (tree, leave) in &trees {
            for installer in installers(registry) {
                let _ = installer.point_folder(&ctx, tree, leave);
            }
        }
    } else {
        for installer in installers(registry) {
            installer.point_accounts(&ctx, &[], &gone)?;
        }
    }
    exclude_from_git(registry, project);
    if !untrusted.is_empty() {
        return Err(untrusted.join("\n"));
    }
    Ok(status(registry, home, project, accounts, env))
}

/// Whether the project has the hooks in its own files, as every harness's
/// installer says, whatever else is or is not in place.
#[cfg(test)]
fn test_has_hooks(home: &Path, project: &Path) -> bool {
    has_hooks(&crate::adapter::Registry::default(), home, project)
}

fn has_hooks(registry: &crate::adapter::Registry, home: &Path, project: &Path) -> bool {
    installers(registry).all(|installer| installer.has_hooks(home, project))
}

/// Whether Chord hears a turn of this agent's end in a terminal in this
/// folder: the agent's own hooks there write the stop to the session log,
/// which is how the window learns a turn ended. A harness with no
/// installer has no hooks, and its turns are not heard.
#[cfg(test)]
pub(crate) fn test_hears_turns(home: &Path, folder: &Path, agent: &str) -> bool {
    hears_turns(&crate::adapter::Registry::default(), home, folder, agent)
}

pub fn hears_turns(
    registry: &crate::adapter::Registry,
    home: &Path,
    folder: &Path,
    agent: &str,
) -> bool {
    installer_for(registry, agent).is_some_and(|installer| installer.hears_turns(home, folder))
}

/// Whether the hooks file `settings` writes the stop to the session log.
pub(crate) fn hears_stop_in(home: &Path, settings: &Path) -> bool {
    has_command(&read_settings(settings), "Stop", &activity_command(home))
}

/// Gives a worktree of the project the hooks the project has, and says
/// whether it did. A worktree is a checkout of its own, and the agents read
/// their local settings from the directory they run in, so the project's
/// do not reach a session there. Nothing is written when the project has
/// no hooks, when the folder is not one of the project's worktrees that is
/// still there, or when the project does not share with its worktrees, as
/// [`sharing`] says. None of the files is written where the worktree's
/// checkout tracks it, so the worktree shows no change, and a worktree that
/// has them all is left as it is. Hooks a harness could not be had to
/// trust leave the rest to go on, as in [`install`].
#[cfg(test)]
pub(crate) fn test_share(
    home: &Path,
    project: &Path,
    worktree: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<bool, String> {
    share(
        &crate::adapter::Registry::default(),
        home,
        project,
        worktree,
        accounts,
        env,
    )
}

pub fn share(
    registry: &crate::adapter::Registry,
    home: &Path,
    project: &Path,
    worktree: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<bool, String> {
    if !has_hooks(registry, home, project) || !shares_with(project, worktree) {
        return Ok(false);
    }
    crate::migrate::project(registry, home, worktree);
    let leave = tracked(registry, worktree);
    let ctx = InstallCtx {
        home,
        accounts,
        env,
    };
    let untrusted = add_hooks(registry, &ctx, worktree, &leave)?;
    touch_events(home)?;
    if daemon_path(home).is_file() {
        for installer in installers(registry) {
            installer.point_accounts(&ctx, &[worktree.to_path_buf()], &|_| false)?;
        }
        for installer in installers(registry) {
            installer.point_folder(&ctx, worktree, &leave)?;
        }
    }
    exclude_from_git(registry, project);
    if !untrusted.is_empty() {
        return Err(untrusted.join("\n"));
    }
    Ok(true)
}

/// Takes out of the harnesses' own state what [`share`] put there for a
/// worktree that is gone: the server each harness's installer pointed it
/// at for the worktree per account, in the order the harnesses are
/// offered, and the trust each harness's records give the hooks it had.
/// Its own files went with it. The first that fails stops the rest.
#[cfg(test)]
pub(crate) fn test_forget(
    home: &Path,
    worktree: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<(), String> {
    forget(
        &crate::adapter::Registry::default(),
        home,
        worktree,
        accounts,
        env,
    )
}

pub fn forget(
    registry: &crate::adapter::Registry,
    home: &Path,
    worktree: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<(), String> {
    let key = state_key(worktree);
    let ctx = InstallCtx {
        home,
        accounts,
        env,
    };
    for installer in installers(registry) {
        installer.point_accounts(&ctx, &[], &|other| other == key)?;
    }
    for installer in installers(registry) {
        installer.untrust_hooks(&ctx, worktree)?;
    }
    Ok(())
}

/// The worktrees the workbench made for the project that it shares its
/// hooks with: those git lists that are still a checkout, a folder with its
/// `.git`, so a folder the user deleted is never made again. A project that
/// is a folder inside its repository shares with none. Its worktrees are
/// checkouts of the whole repository, with the agent run at their top
/// rather than in the project's folder, and files written there could be
/// kept out of git's view only by lines that every checkout of the
/// repository reads, the user's main one included.
fn sharing(project: &Path) -> Vec<PathBuf> {
    if !at_top(project) {
        return Vec::new();
    }
    crate::git::worktree_paths(project)
        .unwrap_or_default()
        .into_iter()
        .filter(|tree| standing(tree))
        .collect()
}

/// Whether a folder is one of the worktrees [`sharing`] gives the project's
/// hooks to, asked of the folder alone, without listing them.
fn shares_with(project: &Path, tree: &Path) -> bool {
    let tree = canonical(tree);
    standing(&tree)
        && worktree_bases(project)
            .iter()
            .any(|base| tree.parent() == Some(base.as_path()))
        && at_top(project)
}

/// Whether a worktree's folder is there with the `.git` that makes it a
/// checkout.
fn standing(tree: &Path) -> bool {
    tree.join(".git").exists()
}

/// Whether a folder is the top of its repository's checkout.
fn at_top(project: &Path) -> bool {
    let Ok(repo) = git2::Repository::discover(project) else {
        return false;
    };
    repo.workdir()
        .is_some_and(|workdir| canonical(workdir) == canonical(project))
}

/// The folder the project's worktrees are made in, as given and resolved.
fn worktree_bases(project: &Path) -> Vec<PathBuf> {
    let mut bases = vec![canonical(&project.join(crate::git::WORKTREES))];
    let resolved = canonical(project).join(crate::git::WORKTREES);
    if !bases.contains(&resolved) {
        bases.push(resolved);
    }
    bases
}

/// Whether a key of Claude Code's per-project state is a folder inside one
/// of `bases`.
fn under(bases: &[PathBuf], key: &str) -> bool {
    let key = Path::new(key);
    bases
        .iter()
        .any(|base| key != base && key.starts_with(base))
}

fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The key Claude Code files a folder's state under: its resolved path.
pub(crate) fn state_key(folder: &Path) -> String {
    canonical(folder).to_string_lossy().to_string()
}

/// Which of the files the hooks write the checkout a folder is in tracks.
/// Those are the checkout's own, and writing into one would show as a
/// change to it.
fn tracked(registry: &crate::adapter::Registry, folder: &Path) -> Vec<&'static str> {
    tracked_of(folder, &files(registry))
}

/// Which of `files`, as paths inside a folder, the checkout the folder is
/// in tracks.
pub(crate) fn tracked_of<'a>(folder: &Path, files: &[&'a str]) -> Vec<&'a str> {
    let Ok(repo) = git2::Repository::discover(folder) else {
        return Vec::new();
    };
    let (Some(workdir), Ok(index)) = (repo.workdir(), repo.index()) else {
        return Vec::new();
    };
    let workdir = canonical(workdir);
    let folder = canonical(folder);
    let Ok(inside) = folder.strip_prefix(&workdir) else {
        return Vec::new();
    };
    files
        .iter()
        .copied()
        .filter(|file| index.get_path(&inside.join(file), 0).is_some())
        .collect()
}

/// Adds the hooks to every harness's files in a folder, all but those named
/// in `leave`, which are not read or written, each harness's as its
/// installer writes them and then has its harness trust them, in the order
/// the harnesses are offered. The first that fails to write its hooks
/// stops the rest. One that cannot have its harness trust them does not,
/// and what each such says is returned.
#[cfg(test)]
pub(crate) fn test_add_hooks(
    ctx: &InstallCtx,
    folder: &Path,
    leave: &[&str],
) -> Result<Vec<String>, String> {
    add_hooks(&crate::adapter::Registry::default(), ctx, folder, leave)
}

fn add_hooks(
    registry: &crate::adapter::Registry,
    ctx: &InstallCtx,
    folder: &Path,
    leave: &[&str],
) -> Result<Vec<String>, String> {
    let mut untrusted = Vec::new();
    for installer in installers(registry) {
        installer.add_hooks(ctx, folder, leave)?;
        if let Err(error) = installer.trust_hooks(ctx, folder, leave) {
            untrusted.push(error);
        }
    }
    Ok(untrusted)
}

/// The two files, kept out of the repository's diffs and untracked list by
/// its own exclude file, the one that is never committed. Claude Code does
/// this for its local settings when it writes them first; here the app may
/// be first, and Codex does not do it at all. A project outside any
/// repository has nothing to exclude from.
fn exclude_from_git(registry: &crate::adapter::Registry, project: &Path) {
    let Ok(repo) = git2::Repository::discover(project) else {
        return;
    };
    let Some(workdir) = repo.workdir() else {
        return;
    };
    let project = dunce::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
    let workdir = dunce::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
    let Ok(inside) = project.strip_prefix(&workdir) else {
        return;
    };
    let exclude = repo.commondir().join("info").join("exclude");
    let mut text = std::fs::read_to_string(&exclude).unwrap_or_default();
    let before = text.len();
    for file in files(registry) {
        let line = format!(
            "/{}",
            inside.join(file).to_string_lossy().replace('\\', "/")
        );
        if text.lines().any(|existing| existing.trim() == line) {
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&line);
        text.push('\n');
    }
    if text.len() != before {
        if let Some(dir) = exclude.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&exclude, text);
    }
}

/// Removes only our entries, each harness's as its installer takes them
/// out. Anything else in the files stays. The worktrees the project shares
/// its hooks with lose theirs too; one whose files cannot be read keeps
/// what is in them, its server among it. What each harness keeps per
/// account loses the server of the project and of every folder in its
/// worktrees' folder, listed by git or not. Then each harness's server
/// goes from the project's own configuration, and from each worktree's.
#[cfg(test)]
pub(crate) fn test_uninstall(
    home: &Path,
    project: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<HookStatus, String> {
    uninstall(
        &crate::adapter::Registry::default(),
        home,
        project,
        accounts,
        env,
    )
}

pub fn uninstall(
    registry: &crate::adapter::Registry,
    home: &Path,
    project: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Result<HookStatus, String> {
    remove_hooks(registry, home, project, &[])?;
    let mut trees = Vec::new();
    for tree in sharing(project) {
        let leave = tracked(registry, &tree);
        if remove_hooks(registry, home, &tree, &leave).is_ok() {
            trees.push((tree, leave));
        }
    }
    let own = state_key(project);
    let bases = worktree_bases(project);
    let ctx = InstallCtx {
        home,
        accounts,
        env,
    };
    let drop = |key: &str| key == own || under(&bases, key);
    for installer in installers(registry) {
        installer.point_accounts(&ctx, &[], &drop)?;
    }
    for installer in installers(registry) {
        installer.unpoint_folder(project, &[])?;
    }
    for (tree, leave) in &trees {
        for installer in installers(registry) {
            let _ = installer.unpoint_folder(tree, leave);
        }
    }
    Ok(status(registry, home, project, accounts, env))
}

/// Takes the hooks out of every harness's files in a folder, all but those
/// named in `leave`, which are not read or written, each harness's as its
/// installer takes them out, in the order the harnesses are offered. The
/// first that fails stops the rest.
fn remove_hooks(
    registry: &crate::adapter::Registry,
    home: &Path,
    folder: &Path,
    leave: &[&str],
) -> Result<(), String> {
    for installer in installers(registry) {
        installer.remove_hooks(home, folder, leave)?;
    }
    Ok(())
}

/// Account edits share the state lock. Project edits read independently
/// and take only the file's guard for the checked replacement.
pub(crate) enum SettingsScope {
    Account,
    Project,
}

/// Each attempt applies the change to the agent's latest state.
pub(crate) fn update_settings(
    path: &Path,
    change: impl FnMut(&mut Map<String, Value>) -> Result<bool, String>,
) -> Result<(), String> {
    SettingsScope::Account.update(path, change)
}

impl SettingsScope {
    pub(crate) fn update(
        &self,
        path: &Path,
        mut change: impl FnMut(&mut Map<String, Value>) -> Result<bool, String>,
    ) -> Result<(), String> {
        let edit = |text: &str, ()| {
            #[cfg(test)]
            tests::STATE_CHANGES.with(|changes| changes.set(changes.get() + 1));
            let mut settings = settings_object(path, text)?;
            if !change(&mut settings)? {
                return Ok(None);
            }
            settings_text(&settings).map(Some)
        };
        match self {
            Self::Account => edit_prepared_text(path, || Ok((None, ())), edit),
            Self::Project => edit_text(
                path,
                || {
                    let text = read_text(path)?;
                    Ok((FileWrite::new(path), text, ()))
                },
                edit,
            ),
        }
    }
}

/// How old a file of a write's own, beside the file it writes, must be to
/// be taken for one a write cut off by a crash left behind.
const STALE_WRITE: std::time::Duration = std::time::Duration::from_secs(60);

/// The name a write of `name` gives the file it writes first.
fn written_first(name: &str) -> String {
    format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple())
}

/// Removes what writes of `name` left in `parent` when they were cut off
/// between making their own file and moving it over: files named as
/// [`written_first`] names them, and older than [`STALE_WRITE`].
fn remove_stale_writes(parent: &Path, name: &str) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let prefix = format!(".{name}.");
    for entry in entries.flatten() {
        let file = entry.file_name();
        let Some(id) = file
            .to_str()
            .and_then(|file| file.strip_prefix(&prefix))
            .and_then(|rest| rest.strip_suffix(".tmp"))
        else {
            continue;
        };
        if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE_WRITE);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Writes a JSON file whole, so that a reader never sees it half written:
/// to a file of its own beside it, then moved over it. A link is followed
/// and the file it names is replaced, and the file keeps its permissions.
/// What an earlier write cut off by a crash left beside it goes.
pub(crate) fn write_settings(path: &Path, settings: &Map<String, Value>) -> Result<(), String> {
    write_whole(path, &settings_text(settings)?)
}

pub(crate) fn settings_text(settings: &Map<String, Value>) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("could not write settings: {e}"))?;
    text.push('\n');
    Ok(text)
}

/// Writes a file whole, as [`write_settings`] describes.
pub(crate) fn write_whole(path: &Path, text: &str) -> Result<(), String> {
    write_whole_over(path, text, None).map(|_| ())
}

/// Writes a file whole, as [`write_whole`] does, where `read` is the text
/// the new text was made from: the file is read again right before its
/// new text is moved over it, and is left as it is, with false returned,
/// when its text is no longer `read`. A file that is not there reads as
/// empty.
pub(crate) fn write_whole_over(
    path: &Path,
    text: &str,
    read: Option<&str>,
) -> Result<bool, String> {
    let path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    write_whole_at(&path, text, read)
}

/// Writes a file whole, as [`write_whole_over`] does, at `path` itself:
/// a link there is replaced by the file, and what it pointed at is left
/// as it is.
pub(crate) fn write_whole_at(path: &Path, text: &str, read: Option<&str>) -> Result<bool, String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| format!("could not create {parent:?}: {e}"))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    remove_stale_writes(parent, &name);
    let temporary = parent.join(written_first(&name));
    let written = (|| -> std::io::Result<bool> {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        if let Ok(old) = std::fs::metadata(path) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        if let Some(read) = read {
            #[cfg(test)]
            tests::agent_write(path);
            let now = match std::fs::read_to_string(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                now => now?,
            };
            if now != read {
                std::fs::remove_file(&temporary)?;
                return Ok(false);
            }
        }
        // Comparison and rename are separate. A write by another process
        // after the last read and before the rename can still be lost.
        std::fs::rename(&temporary, path)?;
        Ok(true)
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("could not write {}: {e}", path.display())
    })
}

/// Changes a TOML file that other programs rewrite too, Codex's config
/// among them: the file is read, changed by `change`, which says whether
/// it changed anything, and written back only if its text is still the
/// text that was read. A file another writer changed in between is read
/// and changed again, once; one that changes under that as well is an
/// error. A file that is not there reads as empty, and one that is not
/// TOML is left alone. Each attempt holds the state lock.
pub(crate) fn edit_toml(
    path: &Path,
    change: impl Fn(&mut toml_edit::DocumentMut) -> Result<bool, String>,
) -> Result<(), String> {
    edit_checked_toml(path, &mut || Ok(()), change)
}

pub(crate) fn parse_config(config: &Path, text: &str) -> Result<toml_edit::DocumentMut, String> {
    text.parse()
        .map_err(|e| format!("{} is not TOML ({e}); leaving it alone", config.display()))
}

pub(crate) fn edit_checked_toml(
    path: &Path,
    check: &mut dyn FnMut() -> Result<(), String>,
    change: impl Fn(&mut toml_edit::DocumentMut) -> Result<bool, String>,
) -> Result<(), String> {
    edit_checked_text(path, check, |text| {
        let mut document = parse_config(path, text)?;
        Ok(change(&mut document)?.then(|| document.to_string()))
    })
}

/// The state lock serializes Chord's writers for one attempt. On a
/// conflict release it, recheck consent and rebuild from the new text.
pub(crate) fn edit_checked_text(
    path: &Path,
    check: &mut dyn FnMut() -> Result<(), String>,
    mut change: impl FnMut(&str) -> Result<Option<String>, String>,
) -> Result<(), String> {
    edit_prepared_text(path, || Ok((None, check()?)), |text, ()| change(text))
}

/// A folder lookup may need a preview of the account file to find aliases.
/// Use its result only with the same text read under the lock. A writer
/// that finished during the lookup invalidates the preview, just as a
/// writer still holding the lock invalidates the folder check.
pub(crate) fn edit_prepared_text<T>(
    path: &Path,
    mut prepare: impl FnMut() -> Result<(Option<String>, T), String>,
    change: impl FnMut(&str, T) -> Result<Option<String>, String>,
) -> Result<(), String> {
    edit_text(
        path,
        || loop {
            let (guard, (preview, prepared)) = checked_state(&mut prepare)?;
            #[cfg(test)]
            if let Some(update) = tests::WRITE_BEFORE_LOCKED_READ.take() {
                std::fs::write(path, update).unwrap();
            }
            let text = read_text(path)?;
            if preview.is_none_or(|before| before == text) {
                return Ok((guard, text, prepared));
            }
        },
        change,
    )
}

/// Keep the writer's guard through the final comparison and replacement.
/// A change since the read gets one fresh attempt.
fn edit_text<G, T>(
    path: &Path,
    mut read: impl FnMut() -> Result<(G, String, T), String>,
    mut change: impl FnMut(&str, T) -> Result<Option<String>, String>,
) -> Result<(), String> {
    for _ in 0..2 {
        let (_guard, text, prepared) = read()?;
        let Some(changed) = change(&text, prepared)? else {
            return Ok(());
        };
        if write_whole_over(path, &changed, Some(&text))? {
            return Ok(());
        }
    }
    Err(format!(
        "{} kept changing while Chord wrote it; leaving it alone",
        path.display()
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::account;
    use crate::adapter::SERVER_NAME;
    use crate::claude_install::{claude_trust, claude_trusts, settings_path};
    #[cfg(unix)]
    use crate::claude_install::{tests::claude_saying, CLAUDE_LOCAL};
    use crate::codex_harness::CODEX_HARNESS;
    #[cfg(unix)]
    use crate::codex_install::{codex_config_path, CODEX_HOOKS};
    use crate::codex_install::{codex_hooks_path, CODEX_CONFIG, CODEX_SESSION_EVENTS};
    use crate::mcp::RUN_UNASKED;
    use crate::scratch::Scratch;

    thread_local! {
        /// How many reads, changes and writes of a state file this thread
        /// has made.
        pub(super) static STATE_CHANGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(crate) static WRITE_BEFORE_LOCKED_READ: std::cell::Cell<Option<String>> = const { std::cell::Cell::new(None) };
        static AGENT_WRITES: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    #[cfg(unix)]
    thread_local! {
        static RETARGET: std::cell::Cell<Option<(PathBuf, PathBuf)>> = const { std::cell::Cell::new(None) };
    }

    pub(super) fn agent_write(path: &Path) {
        if let Some(text) = AGENT_WRITES.with(|writes| writes.borrow_mut().pop()) {
            std::fs::write(path, text).unwrap();
            #[cfg(unix)]
            if let Some((link, target)) = RETARGET.take() {
                std::fs::remove_file(&link).unwrap();
                std::os::unix::fs::symlink(target, link).unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_trust_retry_refuses_a_retargeted_link() {
        for (claude, confirmed) in [(true, true), (true, false), (false, true), (false, false)] {
            let (home, project) = fixture("trust-retarget");
            let link = home.join("link");
            let state = home.join("settings");
            let expected = dunce::canonicalize(&project).unwrap();
            std::os::unix::fs::symlink(&expected, &link).unwrap();
            let other = home.join("other");
            std::fs::create_dir(&other).unwrap();
            let edit = if claude { "{}" } else { "# agent" };
            AGENT_WRITES.with(|writes| writes.borrow_mut().push(edit));
            RETARGET.set(Some((link.clone(), other)));
            let answer = match (claude, confirmed) {
                (true, true) => {
                    crate::claude_install::confirm_trust(&home, &state, &link, &expected)
                }
                (true, false) => claude_trust(&state, &link),
                (false, true) => {
                    crate::codex_install::record_trust(&state, &link, Some((&home, &expected)))
                }
                (false, false) => crate::codex_install::codex_trust(&state, &link),
            };
            assert!(answer.unwrap_err().contains("folder to trust changed"));
            assert_eq!(std::fs::read_to_string(&state).unwrap(), edit);
        }
    }

    #[test]
    fn new_claude_trust_files_use_the_settings_indentation() {
        let (home, project) = fixture("trust-indent");
        let state = claude_json_path(&home);
        claude_trust(&state, &project).unwrap();
        let text = std::fs::read_to_string(&state).unwrap();
        assert!(text.starts_with("{\n  \"projects\": {\n"));
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn both_json_grants_recheck_and_keep_the_agents_edit_or_give_up() {
        const FIRST: &str = "{\n\t\"other\" : [ 1, 2 ]\n}\n";
        const LAST: &str = r#"{"other":3}"#;
        for claude in [true, false] {
            for twice in [false, true] {
                let (home, project) = fixture("trust-race");
                let path = if claude {
                    claude_json_path(&home)
                } else {
                    home.join(".gemini/antigravity-cli/settings.json")
                };
                AGENT_WRITES.with(|writes| {
                    *writes.borrow_mut() = if twice {
                        vec![LAST, FIRST]
                    } else {
                        vec![FIRST]
                    };
                });
                let mut checks = 0;
                let mut check = || {
                    checks += 1;
                    Ok(())
                };
                let result = if claude {
                    crate::claude_install::record_exact(&path, &project, &mut check)
                } else {
                    crate::antigravity::record_checked(&home, &project, &mut check)
                };
                assert!(checks >= 2);
                let text = std::fs::read_to_string(&path).unwrap();
                if twice {
                    let why = result.unwrap_err();
                    assert!(why.contains("kept changing"), "{why}");
                    assert_eq!(text, LAST);
                } else {
                    result.unwrap();
                    assert!(text.starts_with("{\n\t\"other\" : [ 1, 2 ],"), "{text}");
                    if claude {
                        assert!(claude_trusts(&path, &project));
                    } else {
                        assert_eq!(
                            read_settings(&path)["trustedWorkspaces"],
                            json!([&*project])
                        );
                    }
                }
            }
        }
    }

    pub(crate) fn claude_json_path(home: &Path) -> PathBuf {
        crate::claude_install::claude_json(home, None, &HashMap::new())
    }

    pub(crate) fn fixture(name: &str) -> (Scratch, Scratch) {
        (
            Scratch::new(&format!("hook-{name}-home")),
            Scratch::new(&format!("hook-{name}-project")),
        )
    }

    #[test]
    fn a_file_open_elsewhere_is_written_over_whole() {
        let dir = Scratch::new("hook-write-open");
        let path = dir.path().join("state.json");
        std::fs::write(&path, "{\"old\":true}").unwrap();
        let held = std::fs::File::open(&path).unwrap();
        write_whole(&path, "{\"new\":true}").unwrap();
        drop(held);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"new\":true}");
    }

    #[test]
    fn a_settings_file_that_starts_with_a_byte_order_mark_is_read() {
        let dir = Scratch::new("hook-byte-order-mark");
        let file = dir.join("settings.json");
        std::fs::write(&file, "\u{feff}{ \"promptCacheTtl\": \"1h\" }").unwrap();
        assert_eq!(
            read_settings(&file).get("promptCacheTtl"),
            Some(&json!("1h"))
        );
    }

    #[test]
    fn turns_are_heard_where_the_agent_has_the_hooks() {
        let (home, project) = fixture("hears-turns");
        for agent in ["claude-code", "codex"] {
            assert!(!test_hears_turns(&home, &project, agent), "{agent}");
        }
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        for agent in ["claude-code", "codex"] {
            assert!(test_hears_turns(&home, &project, agent), "{agent}");
        }
        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        for agent in ["claude-code", "codex"] {
            assert!(!test_hears_turns(&home, &project, agent), "{agent}");
        }
    }

    #[test]
    fn the_server_goes_on_the_command_line_only_where_the_agent_lacks_it() {
        let (home, project) = fixture("server-pending");
        for agent in ["claude-code", "codex"] {
            assert_eq!(
                test_tool_server(&home, &project, agent, None, &HashMap::new()),
                ToolServer::Missing,
                "{agent}"
            );
        }
        with_daemon(&home);
        for agent in ["claude-code", "codex"] {
            assert_eq!(
                test_tool_server(&home, &project, agent, None, &HashMap::new()),
                ToolServer::Named(daemon_path(&home)),
                "{agent}"
            );
        }
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        for agent in ["claude-code", "codex"] {
            assert_eq!(
                test_tool_server(&home, &project, agent, None, &HashMap::new()),
                ToolServer::Configured,
                "{agent}"
            );
        }
        // Another account's Claude Code state was not written, so a session
        // under it still needs the server named.
        assert_eq!(
            test_tool_server(
                &home,
                &project,
                "claude-code",
                Some("~/.claude-work"),
                &HashMap::new()
            ),
            ToolServer::Named(daemon_path(&home))
        );
    }

    #[test]
    fn never_writes_back_a_file_it_could_not_read() {
        let (home, project) = fixture("unreadable");
        with_daemon(&home);
        // Half a file, as one being written looks: not JSON.
        std::fs::write(
            claude_json_path(&home),
            "{\"projects\": {\"/a\": {\"hasTrust",
        )
        .unwrap();
        let error = test_install(&home, &project, &[], &HashMap::new()).unwrap_err();
        assert!(error.contains("leaving it alone"), "{error}");
        assert_eq!(
            std::fs::read_to_string(claude_json_path(&home)).unwrap(),
            "{\"projects\": {\"/a\": {\"hasTrust"
        );
        // The project's own settings, the same.
        std::fs::write(claude_json_path(&home), "{}").unwrap();
        std::fs::create_dir_all(settings_path(&project).parent().unwrap()).unwrap();
        std::fs::write(settings_path(&project), "[1, 2").unwrap();
        let error = test_install(&home, &project, &[], &HashMap::new()).unwrap_err();
        assert!(error.contains("leaving it alone"), "{error}");
        assert_eq!(
            std::fs::read_to_string(settings_path(&project)).unwrap(),
            "[1, 2"
        );
    }

    #[test]
    fn a_reader_of_the_agent_s_state_never_sees_it_half_written() {
        let (home, project) = fixture("claude-trust-race");
        let state = home.join(".claude.json");
        // Big enough that a write of it is more than one write call.
        let padding = "x".repeat(256 * 1024);
        std::fs::write(&state, json!({ "padding": padding }).to_string()).unwrap();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = std::thread::spawn({
            let (state, done) = (state.clone(), std::sync::Arc::clone(&done));
            move || {
                let mut torn = 0;
                while !done.load(std::sync::atomic::Ordering::SeqCst) {
                    // A read that fails to open the file, as one does on
                    // Windows while a rename replaces it, saw no content.
                    let Ok(text) = std::fs::read_to_string(&state) else {
                        continue;
                    };
                    if serde_json::from_str::<Value>(&text).is_err() {
                        torn += 1;
                    }
                }
                torn
            }
        });
        for n in 0..300 {
            claude_trust(&state, &project.join(format!("folder-{n}"))).unwrap();
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(reader.join().unwrap(), 0, "a reader saw a torn file");
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
        assert_eq!(written["projects"].as_object().unwrap().len(), 300);
        assert_eq!(written["padding"].as_str().unwrap().len(), padding.len());
        let left: Vec<_> = std::fs::read_dir(&home)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "nothing left beside it: {left:?}");
    }

    #[test]
    fn a_write_cut_off_by_a_crash_leaves_nothing_behind_for_long() {
        let (home, project) = fixture("claude-trust-stale");
        let state = home.join(".claude.json");
        std::fs::write(&state, "{}").unwrap();
        let left = |age: u64| {
            let file = home.join(written_first(".claude.json"));
            std::fs::write(&file, "{").unwrap();
            let then = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(then)
                .unwrap();
            file
        };
        let stale = left(STALE_WRITE.as_secs() * 2);
        let fresh = left(0);
        let other = home.join(".claude.json.backup");
        std::fs::write(&other, "{}").unwrap();
        claude_trust(&state, &project).unwrap();
        assert!(!stale.exists(), "what a crash left goes");
        assert!(fresh.exists(), "what may be another write's own stays");
        assert!(other.exists(), "nothing else is touched");
    }

    #[cfg(unix)]
    #[test]
    fn the_agent_s_state_keeps_its_link_and_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let (home, project) = fixture("claude-trust-link");
        let real = home.join("dotfiles").join("claude.json");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        std::fs::write(&real, "{}").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let state = home.join(".claude.json");
        std::os::unix::fs::symlink(&real, &state).unwrap();
        claude_trust(&state, &project).unwrap();
        assert!(std::fs::symlink_metadata(&state)
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(std::fs::read_to_string(&real)
            .unwrap()
            .contains("hasTrustDialogAccepted"));
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    /// A repository with one commit, made without running git, so that
    /// nothing outside the folder given is touched.
    pub(crate) fn repository(at: &Path) -> git2::Repository {
        let repo = git2::Repository::init(at).unwrap();
        let tree = repo.treebuilder(None).unwrap().write().unwrap();
        let tree = repo.find_tree(tree).unwrap();
        let signature = git2::Signature::now("workbench", "workbench@example.invalid").unwrap();
        repo.commit(Some("HEAD"), &signature, &signature, "one", &tree, &[])
            .unwrap();
        drop(tree);
        repo
    }

    #[test]
    fn copying_trust_reports_each_bad_account_and_continues_for_both_agents() {
        let (home, project) = fixture("trust-copy-errors");
        let tree = Scratch::new("trust-copy-tree");
        let env = HashMap::new();
        let accounts = [Dirs::each(&[
            ("claude-code", "~/work"),
            ("codex", "~/codex-work"),
        ])];
        let broken_claude = claude_json_path(&home);
        let broken_codex = home.join(".codex").join("config.toml");
        let claude = crate::claude_install::claude_json(&home, Some("~/work"), &env);
        let codex = home.join("codex-work/config.toml");
        for file in [&broken_codex, &claude, &codex] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        std::fs::write(&broken_claude, "{").unwrap();
        std::fs::write(&broken_codex, "[").unwrap();
        let state = json!({"projects": {state_key(&project): {"hasTrustDialogAccepted": true}}});
        std::fs::write(&claude, state.to_string()).unwrap();
        crate::codex_install::record_trust(&codex, &project, None).unwrap();

        let errors = test_trust_like(&home, &project, &tree, &accounts, &env).unwrap_err();
        assert!(errors.contains(broken_claude.to_str().unwrap()));
        assert!(errors.contains(broken_codex.to_str().unwrap()));
        assert_eq!(
            read_settings(&claude)["projects"][state_key(&tree)]["hasTrustDialogAccepted"],
            true
        );
        assert!(crate::codex_install::codex_trusts(&codex, &tree));
    }

    #[test]
    fn a_worktree_is_trusted_where_its_project_is_and_nowhere_else() {
        let (home, project) = fixture("trust");
        let worktree = project.join(".claude").join("worktrees").join("fix");
        std::fs::create_dir_all(&worktree).unwrap();
        let key = |path: &Path| {
            dunce::canonicalize(path)
                .unwrap()
                .to_string_lossy()
                .to_string()
        };

        // Neither agent has been told anything: nothing is written, and a
        // missing Codex config is left missing.
        test_trust_like(&home, &project, &worktree, &[], &HashMap::new()).unwrap();
        assert!(!claude_json_path(&home).exists());
        assert!(
            !account::harness_dir(&CODEX_HARNESS, &home, None, &HashMap::new())
                .join("config.toml")
                .exists()
        );

        // The project is trusted with both: the worktree is too, and the
        // rest of each file stands.
        std::fs::write(
            claude_json_path(&home),
            serde_json::to_string(&json!({
                "projects": { key(&project): { "hasTrustDialogAccepted": true, "allowedTools": ["Bash"] } },
                "theme": "dark"
            }))
            .unwrap(),
        )
        .unwrap();
        let codex =
            account::harness_dir(&CODEX_HARNESS, &home, None, &HashMap::new()).join("config.toml");
        std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
        std::fs::write(
            &codex,
            format!(
                "model = \"o3\"\n\n[projects.'{}']\ntrust_level = \"trusted\"\n",
                key(&project)
            ),
        )
        .unwrap();
        test_trust_like(&home, &project, &worktree, &[], &HashMap::new()).unwrap();
        let state = read_settings(&claude_json_path(&home));
        assert_eq!(
            state["projects"][key(&worktree)]["hasTrustDialogAccepted"],
            true
        );
        assert_eq!(state["projects"][key(&project)]["allowedTools"][0], "Bash");
        assert_eq!(state["theme"], "dark");
        let text = std::fs::read_to_string(&codex).unwrap();
        let document = text.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(document["model"].as_str(), Some("o3"));
        assert_eq!(
            document["projects"][key(&worktree)]["trust_level"].as_str(),
            Some("trusted")
        );

        // A project the user has not trusted lends nothing.
        let other = Scratch::new("hook-trust-other");
        let tree = other.join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        test_trust_like(&home, &other, &tree, &[], &HashMap::new()).unwrap();
        let state = read_settings(&claude_json_path(&home));
        assert!(state["projects"].get(key(&tree)).is_none());
    }

    pub(crate) fn settings_of(project: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(settings_path(project)).unwrap()).unwrap()
    }

    #[test]
    fn reports_not_installed_when_there_are_no_settings() {
        let (home, project) = fixture("none");
        assert!(!test_status(&home, &project, &[], &HashMap::new()).installed);
    }

    #[test]
    fn keeps_both_files_out_of_the_repository() {
        let (home, project) = fixture("exclude");
        git2::Repository::init(&project).unwrap();
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        let exclude = std::fs::read_to_string(project.join(".git/info/exclude")).unwrap();
        let ours: Vec<&str> = exclude
            .lines()
            .filter(|line| line.contains("settings.local") || line.contains("hooks.json"))
            .collect();
        assert_eq!(ours, ["/.claude/settings.local.json", "/.codex/hooks.json"]);
    }

    #[test]
    fn excludes_by_the_path_inside_the_repository() {
        let (home, project) = fixture("exclude-sub");
        git2::Repository::init(&project).unwrap();
        let sub = project.join("packages").join("app");
        std::fs::create_dir_all(&sub).unwrap();
        test_install(&home, &sub, &[], &HashMap::new()).unwrap();
        let exclude = std::fs::read_to_string(project.join(".git/info/exclude")).unwrap();
        assert!(exclude.contains("/packages/app/.claude/settings.local.json"));
    }

    pub(crate) fn with_daemon(home: &Path) {
        let daemon = daemon_path(home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();
    }

    // The server goes where each agent keeps a project's servers: Claude's
    // own state under the home, Codex's config in the project.
    #[test]
    fn points_both_agents_at_the_daemon_as_a_server_and_takes_it_back() {
        let (home, project) = fixture("server");
        with_daemon(&home);
        std::fs::create_dir_all(project.join(".codex")).unwrap();
        std::fs::write(
            project.join(".codex/config.toml"),
            "model = \"o3\"\n\n[mcp_servers.other]\ncommand = \"other\"\n",
        )
        .unwrap();
        test_install(&home, &project, &[], &HashMap::new()).unwrap();

        let key = dunce::canonicalize(&project)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let state = read_settings(&claude_json_path(&home));
        let server = &state["projects"][&key]["mcpServers"]["chord"];
        assert_eq!(server["args"], json!(["mcp"]));
        assert_eq!(
            server["command"].as_str().unwrap(),
            daemon_path(&home).to_string_lossy()
        );
        let codex = std::fs::read_to_string(project.join(".codex/config.toml")).unwrap();
        assert!(codex.contains("model = \"o3\""));
        assert!(codex.contains("[mcp_servers.other]"));
        assert!(codex.contains("[mcp_servers.chord]"));
        assert!(codex.contains("args = [\"mcp\"]"));
        // The workbench's tools that read, show or are asked about by the
        // window run without asking, each by its own approval; the rest,
        // and the other server, ask as the user's approval policy says.
        let document = codex.parse::<toml_edit::DocumentMut>().unwrap();
        let ours = &document["mcp_servers"]["chord"];
        assert!(ours.get("default_tools_approval_mode").is_none());
        for tool in RUN_UNASKED {
            assert_eq!(
                ours["tools"][tool]["approval_mode"].as_str(),
                Some("approve"),
                "{tool}"
            );
        }
        for tool in crate::mcp::ASK_AS_POLICY_SAYS {
            assert!(ours["tools"].get(tool).is_none(), "{tool}");
        }
        assert!(document["mcp_servers"]["other"].get("tools").is_none());

        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        let state = read_settings(&claude_json_path(&home));
        assert!(state["projects"][&key]["mcpServers"].get("chord").is_none());
        let codex = std::fs::read_to_string(project.join(".codex/config.toml")).unwrap();
        assert!(codex.contains("[mcp_servers.other]"));
        assert!(!codex.contains("chord"));
    }

    #[test]
    fn without_a_daemon_here_only_the_hooks_go_in() {
        let (home, project) = fixture("no-daemon");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(!claude_json_path(&home).exists());
        assert!(!project.join(".codex/config.toml").exists());
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
    }

    // Hooks from before there was a server: once a daemon is here, they
    // read as not installed until the server is put in with them.
    #[test]
    fn a_daemon_arriving_later_asks_for_the_server() {
        let (home, project) = fixture("daemon-later");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        with_daemon(&home);
        assert!(!test_status(&home, &project, &[], &HashMap::new()).installed);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
    }

    #[test]
    fn installs_and_reports_itself() {
        let (home, project) = fixture("install");
        assert!(
            test_install(&home, &project, &[], &HashMap::new())
                .unwrap()
                .installed
        );
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
    }

    #[test]
    fn writes_outside_the_project() {
        let (home, project) = fixture("outside");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();

        let command = settings_of(&project)["hooks"]["PostToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .to_string();
        // Spelled for the shell that runs it: forward slashes on Windows too.
        assert!(command.contains(&bash_path(&home.to_string_lossy())));
        assert!(!command.contains(&bash_path(&project.to_string_lossy())));
    }

    #[test]
    fn spells_paths_for_bash() {
        if cfg!(windows) {
            assert_eq!(bash_path(r"C:\Users\ada\.chord"), "C:/Users/ada/.chord");
        } else {
            assert_eq!(bash_path("/home/ada/.chord"), "/home/ada/.chord");
        }
    }

    #[test]
    fn installing_twice_adds_one_entry() {
        let (home, project) = fixture("twice");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        test_install(&home, &project, &[], &HashMap::new()).unwrap();

        assert_eq!(
            settings_of(&project)["hooks"]["PostToolUse"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn uninstalling_removes_it() {
        let (home, project) = fixture("uninstall");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(
            !test_uninstall(&home, &project, &[], &HashMap::new())
                .unwrap()
                .installed
        );
    }

    // Nothing left behind that was not there before.
    #[test]
    fn uninstalling_the_only_hook_leaves_no_empty_scaffolding() {
        let (home, project) = fixture("scaffolding");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();

        let settings = settings_of(&project);
        assert!(settings.get("hooks").is_none(), "{settings}");
    }

    #[test]
    fn uninstalling_when_it_was_never_there_is_not_an_error() {
        let (home, project) = fixture("absent");
        assert!(
            !test_uninstall(&home, &project, &[], &HashMap::new())
                .unwrap()
                .installed
        );
    }

    #[test]
    fn quotes_a_path_with_a_space_in_it() {
        assert_eq!(shell_quote("/a b/c"), "'/a b/c'");
        assert_eq!(shell_quote("/it's"), r"'/it'\''s'");
    }

    #[test]
    fn the_events_file_lives_under_the_home_directory() {
        let path = events_path(Path::new("/home/ada"));
        assert_eq!(path, Path::new("/home/ada/.chord/last-tool-use.json"));
    }

    // The watcher can only attach to a file that exists.
    #[test]
    fn installing_creates_the_events_file() {
        let (home, project) = fixture("touch");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(events_path(&home).exists());
    }

    // Latest event only: nothing reads the history, so nothing should grow.
    #[test]
    fn the_hook_overwrites_rather_than_appends() {
        let command = command(Path::new("/home/ada"));
        assert!(command.contains("cat > "), "{command}");
        assert!(!command.contains(">>"), "{command}");
    }

    pub(crate) fn codex_hooks_of(project: &Path) -> Value {
        std::fs::read_to_string(codex_hooks_path(project))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    }

    #[test]
    fn installs_the_session_hooks_for_both_agents() {
        let (home, project) = fixture("sessions");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();

        let claude = settings_of(&project);
        // No Claude Code on the PATH says it knows the failed-turn event.
        assert!(claude["hooks"].get("StopFailure").is_none());
        for event in ["UserPromptSubmit", "Stop", "Notification"] {
            let command = claude["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap();
            assert!(command.contains("sessions.jsonl"), "{event}: {command}");
            assert!(command.contains(">>"), "appends, so a burst loses nothing");
        }
        let codex = codex_hooks_of(&project);
        for event in ["UserPromptSubmit", "Stop", "PermissionRequest"] {
            assert!(codex["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("sessions.jsonl"));
        }
        assert!(activity_path(&home).exists());
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
    }

    /// The commands each of an event's entries runs, in order.
    fn commands_of(hooks: &Value, event: &str) -> Vec<String> {
        hooks["hooks"][event]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|entry| entry["hooks"].as_array().cloned().unwrap_or_default())
            .filter_map(|hook| hook["command"].as_str().map(str::to_string))
            .collect()
    }

    // With a daemon here, a second prompt hook runs it to ask the window
    // what the sessions this one started did, beside the hook that logs the
    // prompt, in both agents' files.
    #[test]
    fn puts_the_prompt_hook_that_asks_beside_the_one_that_logs() {
        let (home, project) = fixture("reports");
        with_daemon(&home);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        for hooks in [settings_of(&project), codex_hooks_of(&project)] {
            let commands = commands_of(&hooks, PROMPT_EVENT);
            assert_eq!(commands, [activity_command(&home), reports_command(&home)]);
            assert!(commands[1].contains(&bash_path(&daemon_path(&home).to_string_lossy())));
            // It can never fail the prompt, whatever the daemon makes of it.
            assert!(
                commands[1].ends_with(" reports 2>/dev/null || true"),
                "{}",
                commands[1]
            );
        }
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(settings_of(&project).get("hooks").is_none());
        assert!(!codex_hooks_path(&project).exists());
    }

    #[test]
    fn without_a_daemon_no_prompt_hook_asks() {
        let (home, project) = fixture("reports-no-daemon");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert_eq!(
            commands_of(&settings_of(&project), PROMPT_EVENT),
            [activity_command(&home)]
        );
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
    }

    // Hooks put in by a version before the prompt hook asked: they keep
    // working as they are, read as not installed, and the next install adds
    // the hook that asks and leaves the one that logs alone.
    #[test]
    fn hooks_from_before_gain_the_prompt_hook_and_keep_their_own() {
        let (home, project) = fixture("reports-later");
        with_daemon(&home);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        for path in [settings_path(&project), codex_hooks_path(&project)] {
            let mut hooks = read_settings(&path);
            let entries = hooks["hooks"][PROMPT_EVENT].as_array_mut().unwrap();
            entries.retain(|entry| !runs(entry, &[reports_command(&home)]));
            write_settings(&path, &hooks).unwrap();
        }
        assert!(!test_status(&home, &project, &[], &HashMap::new()).installed);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
        for hooks in [settings_of(&project), codex_hooks_of(&project)] {
            assert_eq!(
                commands_of(&hooks, PROMPT_EVENT),
                [activity_command(&home), reports_command(&home)]
            );
        }
    }

    #[test]
    fn is_not_installed_until_every_hook_is_there() {
        let (home, project) = fixture("partial");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        let mut settings = read_settings(&settings_path(&project));
        remove_entries(&mut settings, "Stop", &home);
        write_settings(&settings_path(&project), &settings).unwrap();
        assert!(!test_status(&home, &project, &[], &HashMap::new()).installed);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(test_status(&home, &project, &[], &HashMap::new()).installed);
    }
    /// A repository with one commit, holding `files` as given.
    fn committed(project: &Path, files: &[(&str, &str)]) {
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args(args)
                .current_dir(project)
                .output()
                .expect("git should be installed");
            assert!(done.status.success(), "git {args:?}: {done:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(project.join("a.txt"), "one\n").unwrap();
        for (file, text) in files {
            let path = project.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "first"]);
    }

    /// What `git status` says of a checkout, untracked files included.
    fn porcelain(checkout: &Path) -> String {
        let done = std::process::Command::new("git")
            .args(["status", "--porcelain", "--untracked-files=all"])
            .current_dir(checkout)
            .output()
            .unwrap();
        String::from_utf8_lossy(&done.stdout).to_string()
    }

    fn server_for(home: &Path, folder: &Path) -> Option<Value> {
        let key = dunce::canonicalize(folder)
            .unwrap_or_else(|_| folder.to_path_buf())
            .to_string_lossy()
            .to_string();
        read_settings(&claude_json_path(home))
            .get("projects")
            .and_then(|projects| projects.get(&key))
            .and_then(|project| project.get("mcpServers"))
            .and_then(|servers| servers.get(SERVER_NAME))
            .cloned()
    }

    // A worktree is a checkout of its own, and the agent run there reads
    // its local settings from it rather than from the project.
    #[test]
    fn a_worktree_gets_the_hooks_its_project_has_and_shows_no_change() {
        let (home, project) = fixture("share");
        with_daemon(&home);
        let theirs = "model = \"o3\"\n";
        committed(&project, &[(CODEX_CONFIG, theirs)]);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();

        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        assert!(test_share(&home, &project, &tree, &[], &HashMap::new()).unwrap());

        assert!(
            test_has_hooks(&home, &tree),
            "Claude Code's hooks are in the tree"
        );
        let codex = codex_hooks_of(&tree);
        for event in CODEX_SESSION_EVENTS {
            assert!(codex["hooks"][event][0]["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("sessions.jsonl"));
        }
        assert!(server_for(&home, &tree).is_some(), "the tools reach it too");
        // The checkout tracks its Codex config, so that is left as it was.
        assert_eq!(
            std::fs::read_to_string(tree.join(CODEX_CONFIG)).unwrap(),
            theirs
        );
        assert_eq!(porcelain(&tree), "", "the worktree shows no change");
        assert!(crate::git::status(&tree).unwrap().is_empty());
    }

    #[test]
    fn an_uninstall_leaves_a_worktree_s_tracked_codex_config_as_it_is() {
        let (home, project) = fixture("uninstall-tracked");
        with_daemon(&home);
        let theirs = "model = \"o3\"\n";
        committed(&project, &[(CODEX_CONFIG, theirs)]);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        assert!(test_share(&home, &project, &tree, &[], &HashMap::new()).unwrap());

        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();

        assert!(!test_has_hooks(&home, &tree));
        assert!(!codex_hooks_path(&tree).exists());
        assert_eq!(
            std::fs::read_to_string(tree.join(CODEX_CONFIG)).unwrap(),
            theirs
        );
        assert_eq!(porcelain(&tree), "", "the worktree shows no change");
    }

    #[test]
    fn a_worktree_of_a_project_without_hooks_gets_nothing() {
        let (home, project) = fixture("share-off");
        with_daemon(&home);
        committed(&project, &[]);

        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        assert!(!test_share(&home, &project, &tree, &[], &HashMap::new()).unwrap());
        assert!(!tree.join(".claude").exists());
        assert!(!tree.join(".codex").exists());
        assert!(!claude_json_path(&home).exists());
        assert_eq!(porcelain(&tree), "");
    }

    // A worktree made before the hooks were turned on has none; turning
    // them on gives it them, and turning them off takes them away again.
    #[test]
    fn hooks_turned_on_or_off_later_reach_the_project_s_worktrees() {
        let (home, project) = fixture("share-later");
        with_daemon(&home);
        committed(&project, &[]);
        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        assert!(!test_share(&home, &project, &tree, &[], &HashMap::new()).unwrap());

        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(test_has_hooks(&home, &tree));
        assert!(server_for(&home, &tree).is_some());
        assert_eq!(porcelain(&tree), "");

        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(!test_has_hooks(&home, &tree));
        assert!(!codex_hooks_path(&tree).exists());
        assert!(server_for(&home, &tree).is_none());
        assert_eq!(porcelain(&tree), "");
    }

    // What the tree held goes with it; what the agents' state held for it
    // is taken out.
    #[test]
    fn a_worktree_s_clean_up_takes_its_hooks_with_it() {
        let (home, project) = fixture("share-gone");
        with_daemon(&home);
        committed(&project, &[]);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        test_share(&home, &project, &tree, &[], &HashMap::new()).unwrap();

        // The hooks' files are no work of the tree's: it still goes.
        crate::git::worktree_remove(&project, "fix").unwrap();
        assert!(!tree.exists());
        assert!(server_for(&home, &tree).is_some());
        test_forget(&home, &tree, &[], &HashMap::new()).unwrap();
        assert!(server_for(&home, &tree).is_none());
        assert!(
            server_for(&home, &project).is_some(),
            "the project keeps its own"
        );
    }

    fn git_in(folder: &Path, args: &[&str]) {
        let done = std::process::Command::new("git")
            .args(args)
            .current_dir(folder)
            .output()
            .expect("git should be installed");
        assert!(done.status.success(), "git {args:?}: {done:?}");
    }

    // A tree the user deleted without telling git is still listed by it,
    // and writing the hooks there would make its folder again, one git can
    // then no longer take away.
    #[test]
    fn a_worktree_whose_folder_is_gone_is_never_made_again() {
        let (home, project) = fixture("share-deleted");
        with_daemon(&home);
        committed(&project, &[]);
        let gone = PathBuf::from(crate::git::worktree_add(&project, "gone").unwrap());
        let hollow = PathBuf::from(crate::git::worktree_add(&project, "hollow").unwrap());
        std::fs::remove_dir_all(&gone).unwrap();
        std::fs::remove_file(hollow.join(".git")).unwrap();

        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(!gone.exists(), "the deleted folder stays deleted");
        assert!(!hollow.join(".claude").exists());
        assert!(!hollow.join(".codex").exists());
        assert!(server_for(&home, &gone).is_none());
        assert!(server_for(&home, &hollow).is_none());
        assert!(!test_share(&home, &project, &gone, &[], &HashMap::new()).unwrap());
        assert!(!gone.exists());

        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(!gone.exists());
    }

    // A project in a folder of its repository has worktrees that are
    // checkouts of the whole repository. Keeping files at their top out of
    // git's view would take lines every checkout reads, the main one too.
    #[test]
    fn a_project_inside_its_repository_shares_nothing_and_leaves_the_checkout_alone() {
        let (home, base) = fixture("share-subfolder");
        with_daemon(&home);
        let repo = base.join("repo");
        let project = repo.join("app");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("main.rs"), "fn main() {}\n").unwrap();
        committed(&repo, &[]);
        let exclude = repo.join(".git").join("info").join("exclude");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        let excluded = std::fs::read_to_string(&exclude).unwrap();

        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        assert!(!test_share(&home, &project, &tree, &[], &HashMap::new()).unwrap());
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(!tree.join(".claude").exists());
        assert!(!tree.join(".codex").exists());
        assert!(server_for(&home, &tree).is_none());
        assert_eq!(porcelain(&tree), "", "the worktree shows no change");
        assert_eq!(
            std::fs::read_to_string(&exclude).unwrap(),
            excluded,
            "the shared exclude list holds the project's lines alone"
        );

        // A file of the user's at the top of the main checkout still shows.
        std::fs::create_dir_all(repo.join(".codex")).unwrap();
        std::fs::write(repo.join(CODEX_CONFIG), "model = \"o3\"\n").unwrap();
        assert!(porcelain(&repo).contains("?? .codex/config.toml"));

        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        assert_eq!(std::fs::read_to_string(&exclude).unwrap(), excluded);
        assert!(porcelain(&repo).contains("?? .codex/config.toml"));
    }

    fn state_with(home: &Path, key: &str, entry: Value) {
        let path = claude_json_path(home);
        let mut state = read_settings(&path);
        state
            .entry("projects")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .unwrap()
            .insert(key.to_string(), entry);
        write_settings(&path, &state).unwrap();
    }

    fn project_state(home: &Path, key: &str) -> Value {
        read_settings(&claude_json_path(home))["projects"][key].clone()
    }

    // A tree removed by hand, or lost between its removal and the clean-up
    // of what was written for it, leaves the server in the agents' state;
    // the next toggle takes it out, and only ours.
    #[test]
    fn a_toggle_drops_the_server_of_worktrees_git_no_longer_lists() {
        let (home, project) = fixture("share-stale");
        with_daemon(&home);
        committed(&project, &[]);
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        let kept = PathBuf::from(crate::git::worktree_add(&project, "kept").unwrap());
        let removed = PathBuf::from(crate::git::worktree_add(&project, "removed").unwrap());
        test_share(&home, &project, &kept, &[], &HashMap::new()).unwrap();
        test_share(&home, &project, &removed, &[], &HashMap::new()).unwrap();
        let removed_key = state_key(&removed);
        git_in(
            &project,
            &["worktree", "remove", "--force", &removed.to_string_lossy()],
        );
        let old = format!(
            "{}",
            canonical(&project)
                .join(crate::git::WORKTREES)
                .join("old")
                .display()
        );
        state_with(
            &home,
            &old,
            json!({
                "hasTrustDialogAccepted": true,
                "mcpServers": {
                    SERVER_NAME: { "type": "stdio", "command": "x", "args": ["mcp"] },
                    "theirs": { "type": "stdio", "command": "y" },
                },
            }),
        );
        let elsewhere = home.join("elsewhere");
        let elsewhere_key = elsewhere.to_string_lossy().to_string();
        state_with(
            &home,
            &elsewhere_key,
            json!({ "mcpServers": { SERVER_NAME: { "command": "z" } } }),
        );

        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(project_state(&home, &removed_key)["mcpServers"]
            .get(SERVER_NAME)
            .is_none());
        let old_state = project_state(&home, &old);
        assert!(old_state["mcpServers"].get(SERVER_NAME).is_none());
        assert!(old_state["mcpServers"].get("theirs").is_some());
        assert_eq!(old_state["hasTrustDialogAccepted"], true);
        assert!(server_for(&home, &kept).is_some());
        assert!(server_for(&home, &project).is_some());
        assert!(
            project_state(&home, &elsewhere_key)["mcpServers"]
                .get(SERVER_NAME)
                .is_some(),
            "a folder outside the project's worktrees is not the toggle's"
        );

        // Turning them off takes out every one under the worktrees' folder.
        state_with(
            &home,
            &old,
            json!({ "mcpServers": { SERVER_NAME: { "command": "x" } } }),
        );
        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(server_for(&home, &kept).is_none());
        assert!(project_state(&home, &old)["mcpServers"]
            .get(SERVER_NAME)
            .is_none());
        assert!(project_state(&home, &elsewhere_key)["mcpServers"]
            .get(SERVER_NAME)
            .is_some());
    }

    fn changes_during(run: impl FnOnce()) -> usize {
        let before = STATE_CHANGES.with(|changes| changes.get());
        run();
        STATE_CHANGES.with(|changes| changes.get()) - before
    }

    // An agent's own process rewrites its state without the workbench's
    // lock, so each rewrite of it is a chance to lose one of the agent's.
    #[test]
    fn a_toggle_changes_each_account_s_state_once_however_many_worktrees() {
        let (home, project) = fixture("share-once");
        with_daemon(&home);
        committed(&project, &[]);
        let trees: Vec<PathBuf> = (0..3)
            .map(|at| {
                PathBuf::from(crate::git::worktree_add(&project, &format!("tree-{at}")).unwrap())
            })
            .collect();
        let accounts = [Dirs::each(&[("claude-code", "~/.claude-work")])];

        assert_eq!(
            changes_during(|| {
                test_install(&home, &project, &accounts, &HashMap::new()).unwrap();
            }),
            2
        );
        for tree in &trees {
            assert!(test_has_hooks(&home, tree));
            assert!(test_status(&home, tree, &accounts, &HashMap::new()).installed);
        }
        assert_eq!(
            changes_during(|| {
                test_uninstall(&home, &project, &accounts, &HashMap::new()).unwrap();
            }),
            2
        );
        for tree in &trees {
            assert!(!test_has_hooks(&home, tree));
            assert!(server_for(&home, tree).is_none());
        }
    }

    /// Project folders that live as long as this value does.
    pub(crate) struct Projects {
        paths: Vec<PathBuf>,
        _held: Vec<Scratch>,
    }

    impl std::ops::Deref for Projects {
        type Target = Vec<PathBuf>;
        fn deref(&self) -> &Vec<PathBuf> {
            &self.paths
        }
    }

    pub(crate) fn many_projects(name: &str, count: usize) -> (Scratch, Projects) {
        let (home, first) = fixture(name);
        let mut held = vec![first];
        for at in 1..count {
            held.push(Scratch::new(&format!("hook-{name}-project-{at}")));
        }
        let paths = held.iter().map(|folder| folder.to_path_buf()).collect();
        (home, Projects { paths, _held: held })
    }

    pub(crate) fn work_account() -> Vec<Dirs> {
        vec![Dirs::each(&[("claude-code", "~/.claude-work")])]
    }

    #[test]
    fn a_batch_answers_as_each_project_would_alone() {
        let (home, projects) = many_projects("batch-same", 4);
        with_daemon(&home);
        let accounts = work_account();
        test_install(&home, &projects[0], &accounts, &HashMap::new()).unwrap();
        // Hooks without the server, as a setup from before the server has.
        test_install(&home, &projects[1], &accounts, &HashMap::new()).unwrap();
        let mut state = read_settings(&claude_json_path(&home));
        let key = dunce::canonicalize(&projects[1]).unwrap();
        state["projects"]
            .as_object_mut()
            .unwrap()
            .remove(key.to_string_lossy().as_ref());
        write_settings(&claude_json_path(&home), &state).unwrap();

        let batch = test_status_many(&home, &projects, &accounts, &HashMap::new());
        assert_eq!(batch.len(), projects.len());
        for (project, answer) in projects.iter().zip(&batch) {
            let alone = test_status(&home, project, &accounts, &HashMap::new());
            assert_eq!(answer.installed, alone.installed);
            assert_eq!(answer.settings, alone.settings);
            assert_eq!(answer.events, alone.events);
        }
        let installed: Vec<bool> = batch.iter().map(|answer| answer.installed).collect();
        assert_eq!(installed, [true, false, false, false]);
    }

    // Projects share the account's state file; a batch asked after one's
    // install or removal sees the file as it is then.
    #[test]
    fn a_batch_sees_one_projects_install_and_removal_through_the_shared_state() {
        let (home, projects) = many_projects("batch-shared", 2);
        with_daemon(&home);
        let installed = |home: &Path| -> Vec<bool> {
            test_status_many(home, &projects, &[], &HashMap::new())
                .iter()
                .map(|answer| answer.installed)
                .collect()
        };
        assert_eq!(installed(&home), [false, false]);
        test_install(&home, &projects[0], &[], &HashMap::new()).unwrap();
        assert_eq!(installed(&home), [true, false]);
        test_install(&home, &projects[1], &[], &HashMap::new()).unwrap();
        assert_eq!(installed(&home), [true, true]);
        test_uninstall(&home, &projects[0], &[], &HashMap::new()).unwrap();
        assert_eq!(installed(&home), [false, true]);
    }

    #[test]
    fn a_batch_of_none_is_none() {
        let (home, _) = fixture("batch-empty");
        assert!(test_status_many(&home, &[], &[], &HashMap::new()).is_empty());
    }

    #[test]
    fn installs_removals_and_trust_at_the_same_moment_lose_no_entry() {
        let count = 24;
        let (home, projects) = many_projects("concurrent", count);
        with_daemon(&home);
        let accounts = work_account();
        let states = crate::claude_install::claude_jsons(&home, &accounts, &HashMap::new());
        let folders: Vec<PathBuf> = (0..count * 2)
            .map(|at| home.join("trusted").join(format!("folder-{at}")))
            .collect();
        for folder in &folders {
            std::fs::create_dir_all(folder).unwrap();
        }
        // Each run of installs or removals has trust writes for half the
        // folders beside it, on every account's state.
        let run = |projects: &[PathBuf], remove: bool, folders: &[PathBuf]| {
            std::thread::scope(|scope| {
                for project in projects {
                    let (home, accounts) = (&home, &accounts);
                    scope.spawn(move || {
                        if remove {
                            test_uninstall(home, project, accounts, &HashMap::new()).unwrap();
                        } else {
                            test_install(home, project, accounts, &HashMap::new()).unwrap();
                        }
                    });
                }
                for folder in folders {
                    for state in &states {
                        scope.spawn(move || claude_trust(state, folder).unwrap());
                    }
                }
            });
        };
        let trusted = |folders: &[PathBuf]| {
            states
                .iter()
                .all(|state| folders.iter().all(|folder| claude_trusts(state, folder)))
        };
        let all = |home: &Path| -> Vec<bool> {
            test_status_many(home, &projects, &accounts, &HashMap::new())
                .iter()
                .map(|answer| answer.installed)
                .collect()
        };

        let (first, second) = folders.split_at(count);
        run(&projects, false, first);
        assert_eq!(all(&home), vec![true; count]);
        assert!(trusted(first), "a trust write was lost beside installs");

        let (gone, kept) = projects.split_at(count / 2);
        run(gone, true, second);
        let mut expected = vec![false; count / 2];
        expected.extend(vec![true; count - count / 2]);
        assert_eq!(all(&home), expected);
        assert!(kept
            .iter()
            .all(|project| test_status(&home, project, &accounts, &HashMap::new()).installed));
        assert!(trusted(&folders), "a trust write was lost beside removals");
    }

    /// A file the install wrote, with the paths of the scratch home and
    /// project, as given and resolved, written as HOME and PROJECT.
    #[cfg(unix)]
    fn written(home: &Path, project: &Path, file: &Path) -> String {
        let mut text = std::fs::read_to_string(file).unwrap();
        for (path, name) in [(project, "PROJECT"), (home, "HOME")] {
            let resolved = dunce::canonicalize(path).unwrap();
            text = text.replace(&*resolved.to_string_lossy(), name);
            text = text.replace(&*path.to_string_lossy(), name);
        }
        text
    }

    /// Every file an install writes for a project: its own three, then the
    /// Claude Code state under the home and in the account `~/work`.
    #[cfg(unix)]
    fn written_by_install(home: &Path, project: &Path) -> [String; 5] {
        [
            written(home, project, &settings_path(project)),
            written(home, project, &codex_hooks_path(project)),
            written(home, project, &codex_config_path(project)),
            written(home, project, &claude_json_path(home)),
            written(
                home,
                project,
                &crate::claude_install::claude_json(home, Some("~/work"), &HashMap::new()),
            ),
        ]
    }

    /// The accounts an install is given in the pinned tests: one named
    /// account beside the default.
    #[cfg(unix)]
    fn pinned_accounts() -> [Dirs; 1] {
        [Dirs::each(&[("claude-code", "~/work")])]
    }

    #[cfg(unix)]
    #[test]
    fn the_files_written_into_a_fresh_project_are_as_pinned() {
        let (home, project) = fixture("pinned-fresh");
        with_daemon(&home);
        let env = claude_saying(&home.join("bin-new"), "2.1.325");
        test_install(&home, &project, &pinned_accounts(), &env).unwrap();
        let files = written_by_install(&home, &project);
        assert_eq!(files, PINNED_FRESH);
    }

    #[cfg(unix)]
    #[test]
    fn the_files_written_beside_the_user_s_own_are_as_pinned() {
        let (home, project) = fixture("pinned-theirs");
        with_daemon(&home);
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::create_dir_all(project.join(".codex")).unwrap();
        std::fs::write(
            settings_path(&project),
            r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}],"PostToolUse":[{"matcher":"Read","hooks":[{"type":"command","command":"echo read"}]}]},"model":"opus"}"#,
        )
        .unwrap();
        std::fs::write(
            codex_hooks_path(&project),
            r#"{"description":"mine","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]}}"#,
        )
        .unwrap();
        std::fs::write(
            codex_config_path(&project),
            "# mine\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"other\" # theirs\n",
        )
        .unwrap();
        std::fs::write(
            claude_json_path(&home),
            r#"{"numStartups":3,"projects":{"/elsewhere":{"allowedTools":[]}},"userID":"x"}"#,
        )
        .unwrap();
        test_install(&home, &project, &pinned_accounts(), &HashMap::new()).unwrap();
        let files = written_by_install(&home, &project);
        assert_eq!(files, PINNED_THEIRS);
    }

    /// What an install writes into a fresh project, under a home with a
    /// daemon and a Claude Code that knows the failed-turn event.
    #[cfg(unix)]
    const PINNED_FRESH: [&str; 5] = [
        include_str!("../fixtures/hook-install/fresh/settings.local.json"),
        include_str!("../fixtures/hook-install/fresh/hooks.json"),
        include_str!("../fixtures/hook-install/fresh/config.toml"),
        include_str!("../fixtures/hook-install/fresh/claude.json"),
        include_str!("../fixtures/hook-install/fresh/claude-work.json"),
    ];

    /// What an install writes beside the user's own hooks, settings,
    /// servers and Claude Code state.
    #[cfg(unix)]
    const PINNED_THEIRS: [&str; 5] = [
        include_str!("../fixtures/hook-install/theirs/settings.local.json"),
        include_str!("../fixtures/hook-install/theirs/hooks.json"),
        include_str!("../fixtures/hook-install/theirs/config.toml"),
        include_str!("../fixtures/hook-install/theirs/claude.json"),
        include_str!("../fixtures/hook-install/theirs/claude-work.json"),
    ];

    /// The files named, each under its label, with what it holds or
    /// `(none)` where it is not there, as [`written`] spells the paths.
    #[cfg(unix)]
    fn listing(home: &Path, project: &Path, files: &[(&str, PathBuf)]) -> String {
        let mut text = String::new();
        for (label, file) in files {
            text.push_str(&format!("== {label}\n"));
            if file.exists() {
                text.push_str(&written(home, project, file));
            } else {
                text.push_str("(none)\n");
            }
        }
        text
    }

    /// The files of a folder the hooks write, under labels that start with
    /// `name`.
    #[cfg(unix)]
    fn folder_files(name: &str, folder: &Path) -> Vec<(String, PathBuf)> {
        [CLAUDE_LOCAL, CODEX_HOOKS, CODEX_CONFIG]
            .iter()
            .map(|file| (format!("{name}/{file}"), folder.join(file)))
            .collect()
    }

    /// A project as the pinned removals find it: the user's own hooks,
    /// settings and servers beside an install under the default account
    /// and `~/work`, given to one worktree whose files are whole and to one
    /// whose Claude Code settings cannot be read. `~/work`'s state holds
    /// the server for a folder in the worktrees' folder that git no longer
    /// lists.
    #[cfg(unix)]
    fn installed_beside_theirs(name: &str) -> (Scratch, Scratch, PathBuf, PathBuf) {
        let (home, project) = fixture(name);
        with_daemon(&home);
        committed(&project, &[]);
        let own = state_key(&project);
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::create_dir_all(project.join(".codex")).unwrap();
        std::fs::write(
            settings_path(&project),
            r#"{"permissions":{"allow":["Bash(ls)"]},"hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}],"PostToolUse":[{"matcher":"Read","hooks":[{"type":"command","command":"echo read"}]}]},"model":"opus"}"#,
        )
        .unwrap();
        std::fs::write(
            codex_hooks_path(&project),
            r#"{"description":"mine","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]}}"#,
        )
        .unwrap();
        std::fs::write(
            codex_config_path(&project),
            "# mine\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"other\" # theirs\n",
        )
        .unwrap();
        std::fs::write(
            claude_json_path(&home),
            format!(
                r#"{{"numStartups":3,"projects":{{"/elsewhere":{{"allowedTools":[],"mcpServers":{{"chord":{{"command":"elsewhere"}}}}}},"{own}":{{"hasTrustDialogAccepted":true,"mcpServers":{{"other":{{"command":"other"}}}}}}}},"userID":"x"}}"#
            ),
        )
        .unwrap();
        let work = crate::claude_install::claude_json(&home, Some("~/work"), &HashMap::new());
        std::fs::create_dir_all(work.parent().unwrap()).unwrap();
        std::fs::write(
            &work,
            format!(
                r#"{{"projects":{{"{own}/.claude/worktrees/old":{{"mcpServers":{{"chord":{{"command":"old"}},"other":{{"command":"other"}}}}}}}}}}"#
            ),
        )
        .unwrap();
        let env = claude_saying(&home.join("bin-new"), "2.1.325");
        test_install(&home, &project, &pinned_accounts(), &env).unwrap();
        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        let broken = PathBuf::from(crate::git::worktree_add(&project, "broken").unwrap());
        for folder in [&tree, &broken] {
            assert!(test_share(&home, &project, folder, &pinned_accounts(), &env).unwrap());
        }
        std::fs::write(settings_path(&broken), "not json").unwrap();
        (home, project, tree, broken)
    }

    #[cfg(unix)]
    #[test]
    fn the_files_left_by_an_uninstall_are_as_pinned() {
        let (home, project, tree, broken) = installed_beside_theirs("pinned-uninstall");
        let env = claude_saying(&home.join("bin-new"), "2.1.325");
        test_uninstall(&home, &project, &pinned_accounts(), &env).unwrap();
        let mut files: Vec<(String, PathBuf)> = folder_files("PROJECT", &project);
        files.extend(folder_files("fix", &tree));
        files.extend(folder_files("broken", &broken));
        files.push(("~/.claude.json".into(), claude_json_path(&home)));
        files.push((
            "~/work/.claude.json".into(),
            crate::claude_install::claude_json(&home, Some("~/work"), &HashMap::new()),
        ));
        let files: Vec<(&str, PathBuf)> = files
            .iter()
            .map(|(label, path)| (label.as_str(), path.clone()))
            .collect();
        assert_eq!(
            listing(&home, &project, &files),
            include_str!("../fixtures/hook-removal/uninstall.txt")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_states_left_by_forgetting_a_worktree_are_as_pinned() {
        let (home, project, tree, _broken) = installed_beside_theirs("pinned-forget");
        crate::git::worktree_remove(&project, "fix").unwrap();
        test_forget(&home, &tree, &pinned_accounts(), &HashMap::new()).unwrap();
        let files = [
            ("~/.claude.json", claude_json_path(&home)),
            (
                "~/work/.claude.json",
                crate::claude_install::claude_json(&home, Some("~/work"), &HashMap::new()),
            ),
        ];
        assert_eq!(
            listing(&home, &project, &files),
            include_str!("../fixtures/hook-removal/forget.txt")
        );
    }

    /// The trust a worktree is given from its project, under the default
    /// account, `~/work`, and an account whose files are not there: Claude
    /// Code's and Codex's where the project's says yes, nothing where it
    /// says no or has no record, and no file made where there was none.
    #[cfg(unix)]
    #[test]
    fn the_trust_copied_to_a_worktree_is_as_pinned() {
        let (home, project) = fixture("pinned-trust");
        let tree = project.join(".claude/worktrees/fix");
        std::fs::create_dir_all(&tree).unwrap();
        let (from, to) = (state_key(&project), state_key(&tree));
        let accounts = [
            Dirs::each(&[("claude-code", "~/work"), ("codex", "~/codex-work")]),
            Dirs::each(&[("claude-code", "~/never"), ("codex", "~/codex-never")]),
        ];
        let none = HashMap::new();
        let claude_work = crate::claude_install::claude_json(&home, Some("~/work"), &none);
        let codex = home.join(".codex/config.toml");
        let codex_work = home.join("codex-work/config.toml");
        for file in [&claude_work, &codex, &codex_work] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        std::fs::write(
            claude_json_path(&home),
            format!(
                r#"{{"numStartups":3,"projects":{{"{from}":{{"hasTrustDialogAccepted":true,"allowedTools":["Read"]}},"/elsewhere":{{"hasTrustDialogAccepted":true}}}},"userID":"x"}}"#
            ),
        )
        .unwrap();
        std::fs::write(
            &claude_work,
            format!(r#"{{"projects":{{"{from}":{{"hasTrustDialogAccepted":false}}}}}}"#),
        )
        .unwrap();
        std::fs::write(
            &codex,
            format!(
                "# mine\nmodel = \"o3\"\n\n[projects.\"{from}\"]\ntrust_level = \"trusted\" # yes\n\n[projects.\"/elsewhere\"]\ntrust_level = \"trusted\"\n\n[mcp_servers.other]\ncommand = \"other\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            &codex_work,
            format!("[projects.\"{from}\"]\ntrust_level = \"untrusted\"\n\n[projects.\"{to}\"]\nmodel = \"o4\"\n"),
        )
        .unwrap();
        test_trust_like(&home, &project, &tree, &accounts, &none).unwrap();
        let files = [
            ("~/.claude.json", claude_json_path(&home)),
            ("~/work/.claude.json", claude_work),
            (
                "~/never/.claude.json",
                crate::claude_install::claude_json(&home, Some("~/never"), &none),
            ),
            ("~/.codex/config.toml", codex),
            ("~/codex-work/config.toml", codex_work),
            (
                "~/codex-never/config.toml",
                home.join("codex-never/config.toml"),
            ),
        ];
        assert_eq!(
            listing(&home, &project, &files),
            include_str!("../fixtures/hook-removal/trust.txt")
        );
    }

    /// A config another writer changes between Chord's read and its write
    /// is read and changed again, so the other writer's change stays.
    #[test]
    fn a_toml_file_changed_under_an_edit_is_edited_again() {
        let dir = Scratch::new("hook-edit-toml-race");
        let config = dir.join("config.toml");
        std::fs::write(&config, "a = 1\n").unwrap();
        let reads = std::cell::Cell::new(0);
        edit_toml(&config, |document| {
            reads.set(reads.get() + 1);
            if reads.get() == 1 {
                std::fs::write(&config, "a = 1\nb = 2\n").unwrap();
            }
            document["c"] = toml_edit::value(3);
            Ok(true)
        })
        .unwrap();
        assert_eq!(reads.get(), 2);
        assert_eq!(
            std::fs::read_to_string(&config).unwrap(),
            "a = 1\nb = 2\nc = 3\n"
        );
    }

    /// A worktree whose checkout tracks its hooks file holds hooks the user
    /// wrote, whatever they run, and Codex is not told to trust them.
    #[cfg(unix)]
    #[test]
    fn a_tracked_codex_hooks_file_is_never_trusted() {
        let (home, tree) = fixture("codex-hook-trust-tracked");
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        let ctx = InstallCtx {
            home: &home,
            accounts: &[],
            env: &HashMap::new(),
        };
        std::fs::create_dir_all(tree.join(".codex")).unwrap();
        std::fs::write(
            codex_hooks_path(&tree),
            json!({"hooks": {"Stop": [session_entry(&home)]}}).to_string(),
        )
        .unwrap();
        test_add_hooks(&ctx, &tree, &[CODEX_HOOKS]).unwrap();
        assert!(!home.join(".codex/config.toml").exists());
        crate::codex_install::CODEX_INSTALLER
            .add_hooks(&ctx, &tree, &[])
            .unwrap();
        assert!(
            !home.join(".codex/config.toml").exists(),
            "writing the hooks alone, as the chats folder's look at them does, trusts nothing"
        );
    }

    /// A harness Chord does not drive, whose installer keeps its hooks and
    /// its server in files of its own in the folder, and notes in a file
    /// under the home each call to point it at the daemon per account.
    struct Staged;
    const STAGED_HARNESS: crate::adapter::Description = crate::adapter::Description {
        id: Cow::Borrowed("staged"),
        product: Cow::Borrowed("Staged"),
        name: Cow::Borrowed("Staged"),
        binary: Cow::Borrowed("staged"),
        dir_var: Cow::Borrowed("STAGED_HOME"),
        default_dir: Cow::Borrowed(".staged"),
        setup: crate::adapter::Setup {
            command: None,
            link: Cow::Borrowed("https://example.test/install"),
            oldest: None,
        },
        sign_in: crate::adapter::SignIn {
            terminal: Cow::Borrowed("staged"),
            ..crate::adapter::SignIn::GENERIC
        },
        conversation_policies: None,
        modes: Cow::Borrowed(&[]),
        caps: crate::adapter::Caps {
            resumable: false,
            titles: false,
            acp: false,
            integrated: false,
            ..crate::adapter::Caps::NONE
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
    static STAGED: Staged = Staged;
    const STAGED_HOOKS: &str = ".staged/hooks";
    const STAGED_SERVER: &str = ".staged/server";
    const STAGED_INSTRUCTIONS: &str = "STAGED.md";

    impl crate::adapter::Harness for Staged {
        fn describe(&self) -> &crate::adapter::Description {
            &STAGED_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(
            &self,
            _ctx: &crate::adapter::LaunchCtx,
            _session: &str,
        ) -> Result<crate::adapter::Surface, String> {
            Err("not started here".into())
        }
        fn resume(
            &self,
            _ctx: &crate::adapter::LaunchCtx,
            _session: &str,
        ) -> Result<crate::adapter::Surface, String> {
            Err("not started here".into())
        }
        fn installer(&self) -> Option<&dyn Installer> {
            Some(&STAGED)
        }
    }

    fn staged_write(folder: &Path, file: &str, text: &str) -> Result<(), String> {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| e.to_string())
    }

    /// Where `Staged` notes the calls to point it at the daemon per
    /// account.
    fn staged_calls(home: &Path) -> PathBuf {
        home.join("staged-calls")
    }

    impl Installer for Staged {
        fn files(&self) -> &'static [&'static str] {
            &[STAGED_HOOKS, STAGED_SERVER]
        }
        fn instruction_files(&self) -> &'static [&'static str] {
            &[STAGED_INSTRUCTIONS]
        }
        fn instructions_above(&self) -> &'static [&'static str] {
            &[STAGED_INSTRUCTIONS]
        }
        fn settings(&self, folder: &Path) -> PathBuf {
            folder.join(STAGED_HOOKS)
        }
        fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
            if leave.contains(&STAGED_HOOKS) {
                return Ok(());
            }
            staged_write(folder, STAGED_HOOKS, &activity_command(ctx.home))
        }
        fn has_hooks(&self, _home: &Path, folder: &Path) -> bool {
            folder.join(STAGED_HOOKS).is_file()
        }
        fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
            let daemon = daemon_path(ctx.home).to_string_lossy().to_string();
            projects
                .iter()
                .map(|project| Part {
                    installed: self.has_hooks(ctx.home, project)
                        && self.points_at(ctx.home, ctx.env, project, None, &daemon),
                    outdated: false,
                    untrusted: false,
                })
                .collect()
        }
        fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
            std::fs::read_to_string(folder.join(STAGED_HOOKS))
                .is_ok_and(|text| text == activity_command(home))
        }
        fn point_accounts(
            &self,
            ctx: &InstallCtx,
            add: &[PathBuf],
            drop: &dyn Fn(&str) -> bool,
        ) -> Result<(), String> {
            let mut calls = std::fs::read_to_string(staged_calls(ctx.home)).unwrap_or_default();
            calls.push_str(&format!("{add:?} {:?}\n", ctx.accounts));
            std::fs::write(staged_calls(ctx.home), calls).map_err(|e| e.to_string())?;
            let added: Vec<String> = add.iter().map(|folder| state_key(folder)).collect();
            let mut keys: Vec<String> = staged_keys(ctx.home)
                .into_iter()
                .filter(|key| added.contains(key) || !drop(key))
                .collect();
            for key in added {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            std::fs::write(staged_state(ctx.home), keys.join("\n")).map_err(|e| e.to_string())
        }
        fn point_folder(
            &self,
            ctx: &InstallCtx,
            folder: &Path,
            leave: &[&str],
        ) -> Result<(), String> {
            if leave.contains(&STAGED_SERVER) {
                return Ok(());
            }
            staged_write(
                folder,
                STAGED_SERVER,
                &daemon_path(ctx.home).to_string_lossy(),
            )
        }
        fn points_at(
            &self,
            _home: &Path,
            _env: &HashMap<String, String>,
            dir: &Path,
            _config_dir: Option<&str>,
            command: &str,
        ) -> bool {
            std::fs::read_to_string(dir.join(STAGED_SERVER)).is_ok_and(|text| text == command)
        }
        fn remove_hooks(&self, _home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
            if leave.contains(&STAGED_HOOKS) {
                return Ok(());
            }
            let _ = std::fs::remove_file(folder.join(STAGED_HOOKS));
            Ok(())
        }
        fn unpoint_folder(&self, folder: &Path, leave: &[&str]) -> Result<(), String> {
            if leave.contains(&STAGED_SERVER) {
                return Ok(());
            }
            let _ = std::fs::remove_file(folder.join(STAGED_SERVER));
            Ok(())
        }
        fn trust_like(&self, ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
            let path = ctx.home.join("staged-trust");
            let mut text = std::fs::read_to_string(&path).unwrap_or_default();
            text.push_str(&format!("{from} -> {to}\n"));
            std::fs::write(path, text).map_err(|e| e.to_string())
        }
        fn log_kind(
            &self,
            event: &str,
            _line: &serde_json::Value,
        ) -> Option<crate::installer::LogKind> {
            match event {
                "BeforeAgent" => Some(crate::installer::LogKind::Prompt),
                "AfterAgent" => Some(crate::installer::LogKind::Stop),
                _ => None,
            }
        }
    }

    /// Where `Staged` keeps, for every account, the folders it is pointed
    /// at the daemon for.
    fn staged_state(home: &Path) -> PathBuf {
        home.join("staged-state")
    }

    fn staged_keys(home: &Path) -> Vec<String> {
        std::fs::read_to_string(staged_state(home))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// A harness Chord does not drive, with no installer.
    struct Bare;
    const BARE_HARNESS: crate::adapter::Description = crate::adapter::Description {
        id: Cow::Borrowed("bare"),
        product: Cow::Borrowed("Bare"),
        name: Cow::Borrowed("Bare"),
        binary: Cow::Borrowed("bare"),
        dir_var: Cow::Borrowed("BARE_HOME"),
        default_dir: Cow::Borrowed(".bare"),
        setup: crate::adapter::Setup {
            command: None,
            link: Cow::Borrowed("https://example.test/install"),
            oldest: None,
        },
        sign_in: crate::adapter::SignIn {
            terminal: Cow::Borrowed("bare"),
            ..crate::adapter::SignIn::GENERIC
        },
        conversation_policies: None,
        modes: Cow::Borrowed(&[]),
        caps: crate::adapter::Caps {
            resumable: false,
            titles: false,
            acp: false,
            integrated: false,
            ..crate::adapter::Caps::NONE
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

    impl crate::adapter::Harness for Bare {
        fn describe(&self) -> &crate::adapter::Description {
            &BARE_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(
            &self,
            _ctx: &crate::adapter::LaunchCtx,
            _session: &str,
        ) -> Result<crate::adapter::Surface, String> {
            Err("not started here".into())
        }
        fn resume(
            &self,
            _ctx: &crate::adapter::LaunchCtx,
            _session: &str,
        ) -> Result<crate::adapter::Surface, String> {
            Err("not started here".into())
        }
    }

    /// A harness whose installer answers a status for no project at all.
    struct Short;
    const SHORT_HARNESS: crate::adapter::Description = crate::adapter::Description {
        id: Cow::Borrowed("short"),
        product: Cow::Borrowed("Short"),
        name: Cow::Borrowed("Short"),
        binary: Cow::Borrowed("short"),
        dir_var: Cow::Borrowed("SHORT_HOME"),
        default_dir: Cow::Borrowed(".short"),
        setup: crate::adapter::Setup {
            command: None,
            link: Cow::Borrowed("https://example.test/install"),
            oldest: None,
        },
        sign_in: crate::adapter::SignIn {
            terminal: Cow::Borrowed("short"),
            ..crate::adapter::SignIn::GENERIC
        },
        conversation_policies: None,
        modes: Cow::Borrowed(&[]),
        caps: crate::adapter::Caps {
            resumable: false,
            titles: false,
            acp: false,
            integrated: false,
            ..crate::adapter::Caps::NONE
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
    static SHORT: Short = Short;

    impl crate::adapter::Harness for Short {
        fn describe(&self) -> &crate::adapter::Description {
            &SHORT_HARNESS
        }
        fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(
            &self,
            _ctx: &crate::adapter::LaunchCtx,
            _session: &str,
        ) -> Result<crate::adapter::Surface, String> {
            Err("not started here".into())
        }
        fn resume(
            &self,
            _ctx: &crate::adapter::LaunchCtx,
            _session: &str,
        ) -> Result<crate::adapter::Surface, String> {
            Err("not started here".into())
        }
        fn installer(&self) -> Option<&dyn Installer> {
            Some(&SHORT)
        }
    }

    impl Installer for Short {
        fn files(&self) -> &'static [&'static str] {
            &[]
        }
        fn settings(&self, folder: &Path) -> PathBuf {
            folder.join(".short/hooks")
        }
        fn add_hooks(
            &self,
            _ctx: &InstallCtx,
            _folder: &Path,
            _leave: &[&str],
        ) -> Result<(), String> {
            Ok(())
        }
        fn has_hooks(&self, _home: &Path, _folder: &Path) -> bool {
            true
        }
        fn status(&self, _ctx: &InstallCtx, _projects: &[PathBuf]) -> Vec<Part> {
            Vec::new()
        }
        fn hears_turns(&self, _home: &Path, _folder: &Path) -> bool {
            false
        }
        fn points_at(
            &self,
            _home: &Path,
            _env: &HashMap<String, String>,
            _dir: &Path,
            _config_dir: Option<&str>,
            _command: &str,
        ) -> bool {
            false
        }
    }

    #[test]
    fn an_installer_that_answers_too_few_projects_reads_as_not_installed() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-short");
        registry.register(std::sync::Arc::new(Short)).unwrap();
        let other = project.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let answers = status_many(
            &registry,
            &home,
            &[project.to_path_buf(), other],
            &[],
            &HashMap::new(),
        );
        assert_eq!(answers.len(), 2);
        assert!(answers.iter().all(|answer| !answer.installed));
        assert!(answers.iter().all(|answer| !answer.outdated));
    }

    #[test]
    fn a_harness_s_hooks_status_server_and_turns_are_served_by_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-staged");
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        git2::Repository::init(&project).unwrap();
        let none = HashMap::new();
        let accounts = [Dirs::each(&[("claude-code", "~/.claude-work")])];

        // Nothing of its own is in place before the install.
        assert!(!hears_turns(&registry, &home, &project, "staged"));
        assert_eq!(
            tool_server(&registry, &home, &project, "staged", None, &none),
            ToolServer::Missing
        );
        with_daemon(&home);
        assert_eq!(
            tool_server(&registry, &home, &project, "staged", None, &none),
            ToolServer::Named(daemon_path(&home))
        );

        let status = install(&registry, &home, &project, &accounts, &none).unwrap();
        assert!(status.installed);
        assert_eq!(
            status.settings,
            settings_path(&project).to_string_lossy(),
            "the status names the first harness's file"
        );
        assert!(hears_turns(&registry, &home, &project, "staged"));
        assert_eq!(
            tool_server(&registry, &home, &project, "staged", None, &none),
            ToolServer::Configured
        );
        assert_eq!(
            std::fs::read_to_string(staged_calls(&home)).unwrap(),
            format!("{:?} {accounts:?}\n", [project.to_path_buf()])
        );
        // Its files are kept out of the repository with the others.
        let exclude = std::fs::read_to_string(project.join(".git/info/exclude")).unwrap();
        let lines: Vec<&str> = exclude
            .lines()
            .filter(|line| line.starts_with('/'))
            .collect();
        assert_eq!(
            lines,
            [
                "/.claude/settings.local.json",
                "/.codex/hooks.json",
                "/.codex/config.toml",
                "/.staged/hooks",
                "/.staged/server"
            ]
        );

        // Its part counts in the status, alone of the others.
        std::fs::remove_file(project.join(STAGED_SERVER)).unwrap();
        assert!(
            !status_many(&registry, &home, &[project.to_path_buf()], &accounts, &none)[0].installed
        );
        assert!(hears_turns(&registry, &home, &project, "staged"));
        install(&registry, &home, &project, &accounts, &none).unwrap();
        assert!(
            status_many(&registry, &home, &[project.to_path_buf()], &accounts, &none)[0].installed
        );
    }

    #[test]
    fn a_harness_s_hooks_reach_a_worktree_through_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-staged-share");
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        with_daemon(&home);
        committed(&project, &[(STAGED_SERVER, "theirs")]);
        install(&registry, &home, &project, &[], &HashMap::new()).unwrap();

        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        assert!(share(&registry, &home, &project, &tree, &[], &HashMap::new()).unwrap());
        assert!(hears_turns(&registry, &home, &tree, "staged"));
        // The checkout tracks its server file, so that is left as it was.
        assert_eq!(
            std::fs::read_to_string(tree.join(STAGED_SERVER)).unwrap(),
            "theirs"
        );
        assert!(std::fs::read_to_string(staged_calls(&home))
            .unwrap()
            .ends_with(&format!("{:?} []\n", std::slice::from_ref(&tree))));
        assert_eq!(porcelain(&tree), "", "the worktree shows no change");
    }

    #[test]
    fn a_harness_with_no_installer_is_named_the_server_and_its_turns_are_not_heard() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-bare");
        registry.register(std::sync::Arc::new(Bare)).unwrap();
        let none = HashMap::new();
        for agent in ["bare", "nobody"] {
            assert_eq!(
                tool_server(&registry, &home, &project, agent, None, &none),
                ToolServer::Missing,
                "{agent}"
            );
        }
        with_daemon(&home);
        install(&registry, &home, &project, &[], &none).unwrap();
        assert!(status(&registry, &home, &project, &[], &none).installed);
        for agent in ["bare", "nobody"] {
            // Claude Code's hooks and server are in the folder, and they are
            // not this harness's.
            assert!(!hears_turns(&registry, &home, &project, agent), "{agent}");
            assert_eq!(
                tool_server(&registry, &home, &project, agent, None, &none),
                ToolServer::Named(daemon_path(&home)),
                "{agent}"
            );
        }
    }

    #[test]
    fn a_harness_s_removal_and_forgetting_are_served_by_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-staged-removal");
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        with_daemon(&home);
        committed(&project, &[]);
        let none = HashMap::new();
        install(&registry, &home, &project, &[], &none).unwrap();
        let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
        let gone = PathBuf::from(crate::git::worktree_add(&project, "gone").unwrap());
        for folder in [&tree, &gone] {
            assert!(share(&registry, &home, &project, folder, &[], &none).unwrap());
        }
        assert_eq!(
            staged_keys(&home),
            [state_key(&project), state_key(&tree), state_key(&gone)]
        );

        crate::git::worktree_remove(&project, "gone").unwrap();
        forget(&registry, &home, &gone, &[], &none).unwrap();
        assert_eq!(staged_keys(&home), [state_key(&project), state_key(&tree)]);

        uninstall(&registry, &home, &project, &[], &none).unwrap();
        assert!(staged_keys(&home).is_empty());
        for folder in [project.to_path_buf(), tree] {
            let folder = &folder;
            assert!(!folder.join(STAGED_HOOKS).exists());
            assert!(!folder.join(STAGED_SERVER).exists());
            assert!(!hears_turns(&registry, &home, folder, "staged"));
        }
        assert!(!status(&registry, &home, &project, &[], &none).installed);
    }

    #[test]
    fn a_harness_s_trust_reaches_a_worktree_through_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-staged-trust");
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        let tree = project.join(".claude/worktrees/fix");
        std::fs::create_dir_all(&tree).unwrap();
        trust_like(&registry, &home, &project, &tree, &[], &HashMap::new()).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("staged-trust")).unwrap(),
            format!("{} -> {}\n", state_key(&project), state_key(&tree))
        );
    }

    #[test]
    fn a_harness_s_files_in_the_chats_folder_are_judged_by_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        let (home, _project) = fixture("installer-staged-chats");
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        with_daemon(&home);
        let dir = crate::chats::path(&home);
        crate::chats::make(&dir).unwrap();
        install(&registry, &home, &dir, &[], &HashMap::new()).unwrap();
        assert_eq!(
            crate::chats::foreign(&registry, &home, &dir, &HashMap::new()),
            Vec::<String>::new()
        );

        std::fs::write(dir.join(".staged/notes"), "theirs").unwrap();
        std::fs::write(dir.join(STAGED_HOOKS), "theirs").unwrap();
        assert_eq!(
            crate::chats::foreign(&registry, &home, &dir, &HashMap::new()),
            [STAGED_HOOKS, ".staged/notes"]
        );
    }

    #[test]
    fn a_harness_s_instructions_in_and_above_the_chats_folder_are_named_by_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        let (home, _project) = fixture("installer-staged-instructions");
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        let dir = crate::chats::path(&home);
        crate::chats::make(&dir).unwrap();
        std::fs::write(dir.join(STAGED_INSTRUCTIONS), "theirs").unwrap();
        std::fs::write(home.join(STAGED_INSTRUCTIONS), "theirs").unwrap();
        assert_eq!(
            crate::chats::foreign(&registry, &home, &dir, &HashMap::new()),
            [
                STAGED_INSTRUCTIONS.to_string(),
                format!("~/{STAGED_INSTRUCTIONS}")
            ]
        );
        assert_eq!(
            crate::chats::foreign(
                &crate::adapter::Registry::default(),
                &home,
                &dir,
                &HashMap::new()
            ),
            Vec::<String>::new(),
            "a harness not offered names none"
        );
    }

    #[test]
    fn a_harness_s_hook_events_reach_the_log_kinds_through_its_installer() {
        let mut registry = crate::adapter::Registry::default();
        registry.register(std::sync::Arc::new(Staged)).unwrap();
        let kind = |line: &str| crate::activity::classify(&registry, line).map(|event| event.kind);
        assert_eq!(
            kind(r#"{"session_id":"s1","hook_event_name":"BeforeAgent"}"#).as_deref(),
            Some("prompt")
        );
        assert_eq!(
            kind(r#"{"session_id":"s1","hook_event_name":"AfterAgent"}"#).as_deref(),
            Some("stop")
        );
        assert_eq!(
            kind(r#"{"session_id":"s1","hook_event_name":"AfterAgent","background_tasks":[{"type":"subagent"}]}"#).as_deref(),
            Some("delegated")
        );
        assert_eq!(
            kind(r#"{"session_id":"s1","hook_event_name":"AfterTool"}"#),
            None
        );
    }

    #[test]
    fn a_harness_with_no_installer_has_nothing_removed_trusted_or_named() {
        let mut registry = crate::adapter::Registry::default();
        let (home, project) = fixture("installer-bare-removal");
        registry.register(std::sync::Arc::new(Bare)).unwrap();
        let none = HashMap::new();
        let bare = project.join(".bare/hooks");
        std::fs::create_dir_all(bare.parent().unwrap()).unwrap();
        std::fs::write(&bare, activity_command(&home)).unwrap();
        install(&registry, &home, &project, &[], &none).unwrap();
        let tree = project.join("tree");
        std::fs::create_dir_all(&tree).unwrap();
        trust_like(&registry, &home, &project, &tree, &[], &none).unwrap();
        uninstall(&registry, &home, &project, &[], &none).unwrap();
        assert_eq!(
            std::fs::read_to_string(&bare).unwrap(),
            activity_command(&home)
        );
        assert_eq!(
            crate::chats::foreign(&registry, &home, &project, &HashMap::new()),
            Vec::<String>::new(),
            "its folder is not one Chord knows of"
        );
        let kind = |line: &str| crate::activity::classify(&registry, line).map(|event| event.kind);
        assert_eq!(
            kind(r#"{"session_id":"s1","hook_event_name":"AfterAgent"}"#),
            None
        );
        assert_eq!(
            kind(r#"{"session_id":"s1","hook_event_name":"Stop"}"#).as_deref(),
            Some("stop")
        );
    }
}
