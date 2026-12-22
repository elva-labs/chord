//! What Chord installs for Codex, and the state of Codex's it reads and
//! writes.
//!
//! Codex takes Chord's hooks in a folder's `.codex/hooks.json` and the tool
//! server in the folder's own `.codex/config.toml` beside it. It runs a
//! folder's hooks only once each is trusted, by a hash it keeps in each
//! account's config, where it also keeps the answers to its own trust
//! question, filed under the folder's resolved path. The reading and
//! writing of hook files that every harness shares lives with the hooks;
//! what is here is what only Codex has.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::account;
use crate::adapter::{
    CODEX_APPROVAL_SETTING, CODEX_APPROVE, CODEX_SERVER_KEY, CODEX_TOOLS, CODEX_TOOL_APPROVAL,
};
use crate::codex_harness::CODEX_HARNESS;
use crate::hook::{
    activity_command, add_entry, daemon_path, edit_toml, hears_stop_in, lock_state,
    read_for_writing, read_settings, remove_entries, reports_command, reports_entry, session_entry,
    write_settings, PROMPT_EVENT,
};
use crate::installer::{Edit, InstallCtx, Installer, LogKind, Part};
use crate::mcp::RUN_UNASKED;
use crate::migrate::{self, Changes, Renames};

/// Codex's install: the hooks in the folder's hooks file, and the server
/// in the folder's own config beside it.
pub struct CodexInstaller;

pub static CODEX_INSTALLER: CodexInstaller = CodexInstaller;

impl Installer for CodexInstaller {
    fn hook_commands(&self) -> &'static [crate::installer::HookCommand] {
        &[crate::installer::HookCommand {
            name: HOLD,
            run: hold_hook,
        }]
    }

    /// Its own folder, and the one it reads skills from.
    fn own_folders(&self) -> &'static [&'static str] {
        &[".codex", ".agents"]
    }

    /// Its instructions, and the ones that override them.
    fn instruction_files(&self) -> &'static [&'static str] {
        &["AGENTS.md", "AGENTS.override.md"]
    }

    fn files(&self) -> &'static [&'static str] {
        &[CODEX_HOOKS, CODEX_CONFIG]
    }

    fn settings(&self, folder: &Path) -> PathBuf {
        codex_hooks_path(folder)
    }

    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        add_codex_hooks(ctx.home, folder, leave)
    }

    /// Codex runs a project's hooks only once trusted, so each account's
    /// config is given the trust of the hooks Chord wrote, and of none the
    /// user wrote.
    fn trust_hooks(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&CODEX_HOOKS) {
            return Ok(());
        }
        trust_codex_hooks(ctx, folder)
    }

    fn untrust_hooks(&self, ctx: &InstallCtx, folder: &Path) -> Result<(), String> {
        untrust_codex_hooks(ctx, folder)
    }

    /// Codex's hooks are written alongside Claude Code's and not asked
    /// about, since a project without Codex has none.
    fn has_hooks(&self, _home: &Path, _folder: &Path) -> bool {
        true
    }

    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
        codex_status(ctx, projects)
    }

    fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
        hears_stop_in(home, &codex_hooks_path(folder))
    }

    /// Made where there is none, and an entry for the daemon is given the
    /// approvals the hooks write and keeps the rest of what it says.
    fn point_folder(&self, ctx: &InstallCtx, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&CODEX_CONFIG) {
            return Ok(());
        }
        point_codex(ctx.home, folder)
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
        codex_points_at(dir, command)
    }

    /// A hooks file that held nothing but the hooks goes with them.
    fn remove_hooks(&self, home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
        remove_codex_hooks(home, folder, leave)
    }

    /// A config that held nothing but the server goes with it. A
    /// `[mcp_servers]` header the user wrote stays, with whatever is said
    /// above it, though no server is left under it.
    fn unpoint_folder(&self, folder: &Path, leave: &[&str]) -> Result<(), String> {
        if leave.contains(&CODEX_CONFIG) {
            return Ok(());
        }
        unpoint_codex(folder)
    }

    /// In each account's config, where the answer is filed under the
    /// folder's resolved path. A config that is not there is not made.
    fn trust_like(&self, ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
        codex_trust_like(ctx, from, to)
    }

    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[(CODEX_HOOKS, Edit::Json), (CODEX_CONFIG, Edit::Own)]
    }

    /// Each account's config, which keeps the servers and the folders'
    /// trust.
    fn account_states(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        account::harness_dirs(&CODEX_HARNESS, ctx.home, ctx.accounts, ctx.env)
            .into_iter()
            .map(|codex| (codex.join("config.toml"), Edit::Own))
            .collect()
    }

    /// A config, named with [`Edit::Own`], has the server's table renamed
    /// with its tools' approvals, its command pointed at the daemon.
    fn rename_state(&self, path: &Path, edit: Edit, renames: &Renames, changes: &mut Changes) {
        match edit {
            Edit::Own => migrate::edit_named(
                path,
                changes,
                "the tool server's table renamed, its tools' approvals as they were",
                |text| {
                    edited_config(text, |document| {
                        rename_server_table(
                            document,
                            migrate::OLD_SERVER_KEY,
                            |command| renames.daemon_renamed(command),
                            |command| renames.daemon_repointed(command),
                        )
                    })
                },
            ),
            _ => migrate::rename_in(path, edit, renames, changes),
        }
    }

    /// A config's folders are those under its `projects`.
    fn state_folders(&self, path: &Path, edit: Edit) -> Vec<PathBuf> {
        match edit {
            Edit::Own => config_folders(path),
            _ => migrate::folders_in(path, edit),
        }
    }

    /// A config's record of a folder moves unless the new key has one.
    fn move_folder_records(
        &self,
        path: &Path,
        edit: Edit,
        pairs: &[(String, String)],
        changes: &mut Changes,
    ) {
        match edit {
            Edit::Own => migrate::edit_named(
                path,
                changes,
                "the orchestrator folder's trust moved to its new path",
                |text| edited_config(text, |document| move_folders(document, pairs)),
            ),
            _ => migrate::move_records(path, edit, pairs, changes),
        }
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

/// The session events Codex reports, by its own names for them; a
/// permission prompt comes as a `PermissionRequest`.
pub(crate) const CODEX_SESSION_EVENTS: &[&str] = &["UserPromptSubmit", "Stop", "PermissionRequest"];

pub(crate) fn codex_config_path(project: &Path) -> PathBuf {
    project.join(".codex").join("config.toml")
}

/// The files the hooks write in a folder for Codex, as paths inside it.
pub(crate) const CODEX_HOOKS: &str = ".codex/hooks.json";

pub(crate) const CODEX_CONFIG: &str = ".codex/config.toml";

/// Whether the Codex config in `dir` points Codex at the daemon `command`.
pub(crate) fn codex_points_at(dir: &Path, command: &str) -> bool {
    std::fs::read_to_string(codex_config_path(dir))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .is_some_and(|document| {
            document
                .get("mcp_servers")
                .and_then(|servers| servers.get(CODEX_SERVER_KEY))
                .and_then(|server| server.as_table_like())
                .is_some_and(|server| runs_daemon(server, command))
        })
}

pub(crate) fn codex_hooks_path(project: &Path) -> PathBuf {
    project.join(".codex").join("hooks.json")
}

/// Codex's part of the status of each project. Its files are written
/// alongside Claude Code's and not asked about, since a project without
/// Codex has none, so its part is always installed. It is untrusted where
/// an account's Codex config lacks the trust of a hook Chord wrote in the
/// project's hooks file, and out of date there too, since an install
/// writes it. It is untrusted, and not out of date, where a hook of
/// Chord's that the user changed is not trusted as it stands, since Chord
/// gives such a hook no trust. It is out of date too where, with a
/// daemon here, the project's Codex entry for the server says nothing of
/// its tools' approval. Each account's config is read once for all the
/// projects.
pub(crate) fn codex_status(ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
    let daemon_here = daemon_path(ctx.home).is_file();
    let configs: Vec<Option<toml_edit::DocumentMut>> = codex_configs(ctx)
        .iter()
        .map(|config| {
            std::fs::read_to_string(config)
                .ok()
                .and_then(|text| text.parse().ok())
        })
        .collect();
    projects
        .iter()
        .map(|project| {
            let trust = codex_hooks_trust(ctx.home, project, &configs);
            Part {
                installed: true,
                outdated: trust.missing || (daemon_here && !codex_current(ctx.home, project)),
                untrusted: trust.missing || trust.edited,
            }
        })
        .collect()
}

/// Gives the folder `to` Codex's trust where `from` has it, in each
/// account's config.
pub(crate) fn codex_trust_like(ctx: &InstallCtx, from: &str, to: &str) -> Result<(), String> {
    for codex in account::harness_dirs(&CODEX_HARNESS, ctx.home, ctx.accounts, ctx.env) {
        trust_codex(&codex.join("config.toml"), from, to)?;
    }
    Ok(())
}

/// The keys Codex may file a folder's trust under in its configuration,
/// in the order it looks them up: the path as resolved, then as given.
fn codex_keys(folder: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    for path in [
        dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf()),
        folder.to_path_buf(),
    ] {
        let key = path.to_string_lossy().to_string();
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// The most of a git metadata file Codex reads.
const CODEX_GIT_FILE_LIMIT: u64 = 64 * 1024;

/// A git metadata file's text, as Codex reads one: a plain file, not a
/// link, and no larger than its limit.
fn codex_git_file(path: &Path) -> Option<String> {
    let link = std::fs::symlink_metadata(path).ok()?;
    let metadata = std::fs::metadata(path).ok()?;
    if link.file_type().is_symlink() || !metadata.is_file() || metadata.len() > CODEX_GIT_FILE_LIMIT
    {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (bytes.len() as u64 <= CODEX_GIT_FILE_LIMIT)
        .then(|| String::from_utf8_lossy(&bytes).trim_ascii().to_string())
        .filter(|text| !text.is_empty())
}

/// Where a `.git` file points, from the folder it is in.
fn codex_gitdir(dot_git: &Path) -> Option<PathBuf> {
    let text = codex_git_file(dot_git)?;
    let target = text.strip_prefix("gitdir:")?.trim_ascii();
    if target.is_empty() {
        return None;
    }
    Some(lexical(&dot_git.parent()?.join(target)))
}

/// A path with its `.` and `..` parts worked out by name alone.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(part);
                }
            }
            _ => out.push(part),
        }
    }
    out
}

/// The repository root Codex takes a folder's trust from when the folder
/// has no record of its own, or None, by Codex's own rule:
///
/// - The checkout is the nearest folder, the given one or above, with a
///   `.git`; a `.git` folder with no `HEAD` in it is passed over.
/// - A checkout with a `.git` folder is its own root.
/// - A checkout with a `.git` file is a root only through a linked
///   worktree: its git directory is in a `worktrees` folder of a common
///   directory, records this checkout and that common directory, and the
///   folder holding the common directory has a `.git` that leads to it.
///   That folder is the root. A checkout whose git directory is kept
///   elsewhere, a submodule among them, has none.
fn codex_repository_root(folder: &Path) -> Option<PathBuf> {
    let canonical = |path: &Path| dunce::canonicalize(path).ok();
    let mut from = if folder.is_dir() {
        folder
    } else {
        folder.parent()?
    };
    let checkout = loop {
        let found = from.ancestors().find(|at| at.join(".git").exists())?;
        let dot_git = found.join(".git");
        if !dot_git.is_dir() || dot_git.join("HEAD").exists() {
            break found;
        }
        from = found.parent()?;
    };
    let dot_git = checkout.join(".git");
    if dot_git.is_dir() {
        return Some(checkout.to_path_buf());
    }
    let git_dir = codex_gitdir(&dot_git)?;
    if !std::fs::metadata(&git_dir).ok()?.is_dir()
        || std::fs::symlink_metadata(&git_dir)
            .ok()?
            .file_type()
            .is_symlink()
    {
        return None;
    }
    let resolved = canonical(&git_dir)?;
    let worktrees = resolved.parent()?;
    if worktrees.file_name()? != "worktrees" {
        return None;
    }
    let common = worktrees.parent()?;
    let registered = lexical(&resolved.join(codex_git_file(&resolved.join("gitdir"))?));
    if registered.file_name()? != ".git" {
        return None;
    }
    let linked = resolved.join(codex_git_file(&resolved.join("commondir"))?);
    if canonical(registered.parent()?)? != canonical(checkout)?
        || canonical(&linked)?.as_path() != common
    {
        return None;
    }
    let root = git_dir.parent()?.parent()?.parent()?;
    let main = root.join(".git");
    let main_git_dir = if main.is_dir() {
        main
    } else {
        codex_gitdir(&main)?
    };
    (canonical(&main_git_dir)?.as_path() == common).then(|| root.to_path_buf())
}

/// The first key Codex finds for this folder, including records without
/// a trust level. The resolved spelling takes precedence.
fn project_key(document: &toml_edit::DocumentMut, folder: &Path) -> Option<String> {
    let projects = document.get("projects")?.as_table_like()?;
    codex_keys(folder)
        .into_iter()
        .find(|key| projects.contains_key(key))
}

fn trust_key(document: &toml_edit::DocumentMut, folder: &Path) -> String {
    if let Some(key) = project_key(document, folder) {
        return key;
    }
    // Only a linked checkout offers its main checkout for confirmation.
    // A root with its own refusal must keep it.
    if folder.join(".git").is_file() {
        if let Some(root) = codex_repository_root(folder) {
            if project_key(document, &root).is_none() {
                return codex_keys(&root).remove(0);
            }
        }
    }
    codex_keys(folder).remove(0)
}

pub(crate) fn codex_trust_target(config: &Path, folder: &Path) -> PathBuf {
    let document = std::fs::read_to_string(config)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    trust_key(&document, folder).into()
}

/// Whether Codex holds a folder as trusted, by the records its own trust
/// question writes in the configuration given. The folder's own record
/// decides when there is one, whatever it says; else the record of the
/// repository it is in, as [`codex_repository_root`] finds it. A folder
/// between the two counts for nothing, and only a `trust_level` of
/// `trusted` is a yes.
pub fn codex_trusts(config: &Path, folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(config) else {
        return false;
    };
    let Ok(document) = text.parse::<toml_edit::DocumentMut>() else {
        return false;
    };
    let record = |folder: &Path| {
        let key = project_key(&document, folder)?;
        let level = document["projects"][&key]
            .get("trust_level")
            .and_then(|item| item.as_str());
        Some(level == Some("trusted"))
    };
    if let Some(trusted) = record(folder) {
        return trusted;
    }
    codex_repository_root(folder)
        .and_then(|root| record(&root))
        .unwrap_or(false)
}

/// The setting, for `-c`, that has Codex trust a folder for one session
/// alone, under the key it looks the folder up by. A JSON string is a TOML
/// basic string as well.
pub(crate) fn codex_trust_setting(folder: &Path) -> String {
    let key = serde_json::Value::from(codex_keys(folder).remove(0)).to_string();
    format!("projects={{{key}={{trust_level=\"trusted\"}}}}")
}

/// Records in the configuration given that the user trusts a folder, as
/// Codex's own trust question does when the answer is yes, as
/// [`edit_toml`] changes a file. Everything else in the file is kept as it
/// was written; a file that cannot be read is left alone.
pub fn codex_trust(config: &Path, folder: &Path) -> Result<(), String> {
    record_trust(config, folder, None)
}

pub(crate) fn record_trust(
    config: &Path,
    folder: &Path,
    expected: Option<&Path>,
) -> Result<(), String> {
    edit_toml(config, |document| {
        let key = match expected {
            Some(expected) => {
                let key = trust_key(document, folder);
                crate::integrated::check_trust_target(Path::new(&key), expected)?;
                key
            }
            None => codex_keys(folder).remove(0),
        };
        let projects =
            document["projects"].or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
        let Some(projects) = projects.as_table_like_mut() else {
            return Err(format!(
                "projects in {} is not a table; leaving it alone",
                config.display()
            ));
        };
        if projects
            .get(&key)
            .and_then(|project| project.get("trust_level"))
            .and_then(|level| level.as_str())
            == Some("trusted")
        {
            return Ok(false);
        }
        match projects.get_mut(&key).and_then(|p| p.as_table_like_mut()) {
            Some(project) => {
                project.insert("trust_level", toml_edit::value("trusted"));
            }
            None => {
                let mut table = toml_edit::Table::new();
                table["trust_level"] = toml_edit::value("trusted");
                projects.insert(&key, toml_edit::Item::Table(table));
            }
        }
        Ok(true)
    })
}

fn trust_codex(codex: &Path, from: &str, to: &str) -> Result<(), String> {
    let _state = lock_state();
    let Ok(text) = std::fs::read_to_string(codex) else {
        return Ok(());
    };
    let mut document = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| format!("could not read {}: {e}", codex.display()))?;
    let level = document
        .get("projects")
        .and_then(|projects| projects.get(from))
        .and_then(|project| project.get("trust_level"))
        .and_then(|level| level.as_str())
        .map(str::to_string);
    if level.as_deref() == Some("trusted") {
        let projects =
            document["projects"].or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
        // A reused worktree path may already have its own decision.
        if projects.get(to).is_none() {
            let mut table = toml_edit::Table::new();
            table["trust_level"] = toml_edit::value("trusted");
            projects[to] = toml_edit::Item::Table(table);
            std::fs::write(codex, document.to_string())
                .map_err(|e| format!("could not write {}: {e}", codex.display()))?;
        }
    }
    Ok(())
}

/// Codex's name for an event Chord hooks, as it spells it in the key it
/// files a hook's trust under.
fn codex_event_label(event: &str) -> Option<&'static str> {
    match event {
        "UserPromptSubmit" => Some("user_prompt_submit"),
        "Stop" => Some("stop"),
        "PermissionRequest" => Some("permission_request"),
        _ => None,
    }
}

const HOLD: &str = "codex-hold";
const BASH: &str = "^Bash$";

const RUN_KEY: &str = "/<session-flags>/config.toml:pre_tool_use:0:0";

fn run_command(daemon: &Path) -> String {
    let path = crate::hook::bash_path(&daemon.to_string_lossy());
    format!("{} {HOLD}", crate::hook::shell_quote(&path))
}

/// Check the thread's effective configuration, including managed restrictions.
pub(crate) fn confirms_run_hook(daemon: &Path, result: &Value) -> bool {
    let command = run_command(daemon);
    result["data"].as_array().is_some_and(|entries| {
        entries.iter().any(|entry| {
            entry["hooks"].as_array().is_some_and(|hooks| {
                hooks.iter().any(|hook| {
                    hook["key"] == RUN_KEY
                        && hook["command"] == command
                        && hook["eventName"] == "preToolUse"
                        && hook["matcher"] == BASH
                        && hook["async"] == false
                        && hook["enabled"] == true
                        && hook["trustStatus"] == "trusted"
                        && hook["source"] == "sessionFlags"
                })
            })
        })
    })
}

/// Codex loads inline hooks as a separate layer. Trust only our command
/// in that layer, for the lifetime of this app-server.
pub(crate) fn run_hook_settings(daemon: &Path) -> [String; 2] {
    let command = run_command(daemon);
    let hash = command_hash("pre_tool_use", &command, 600, false, Some(BASH));
    let command = toml_edit::Value::from(command);
    let key = toml_edit::Value::from(RUN_KEY);
    [
        format!(
            r#"hooks.PreToolUse=[{{matcher="{BASH}",hooks=[{{type="command",command={command}}}]}}]"#
        ),
        format!(r#"hooks.state={{{key}={{trusted_hash="{hash}"}}}}"#),
    ]
}

fn hold_hook(registry: &crate::adapter::Registry, home: Option<&Path>, _: &[String]) -> i32 {
    let (Some(home), Ok(token)) = (home, std::env::var(crate::adapter::SESSION_VAR)) else {
        return 2;
    };
    let Ok(payload) = serde_json::from_reader::<_, Value>(std::io::stdin().lock()) else {
        return 2;
    };
    if let Some(answer) = hold_answer(registry, home, &token, &payload) {
        println!("{answer}");
    }
    0
}

fn hold_answer(
    registry: &crate::adapter::Registry,
    home: &Path,
    token: &str,
    payload: &Value,
) -> Option<Value> {
    if payload["hook_event_name"] != "PreToolUse" || payload["tool_name"] != "Bash" {
        return None;
    }
    let command = payload["tool_input"]["command"].as_str()?;
    let reason = crate::run::command_held(registry, home, token, command)?;
    crate::run::refused(home, token);
    Some(serde_json::json!({"hookSpecificOutput":{
        "hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":reason
    }}))
}

/// The hash Codex trusts a hook by, for a command hook with no matcher and
/// nothing but its command set: SHA-256 of the hook as Codex normalises
/// it, its timeout filled in at Codex's default of 600 seconds, written as
/// compact JSON with every object's keys sorted.
pub(crate) fn codex_hook_hash(label: &str, command: &str) -> String {
    codex_command_hash(label, command, 600, false)
}

/// The hash Codex trusts a command hook by, as [`codex_hook_hash`] makes
/// it, for a hook with no matcher and nothing set but its command, its
/// timeout and whether it runs in the background.
fn codex_command_hash(label: &str, command: &str, timeout: u64, background: bool) -> String {
    command_hash(label, command, timeout, background, None)
}

fn command_hash(
    label: &str,
    command: &str,
    timeout: u64,
    background: bool,
    matcher: Option<&str>,
) -> String {
    use sha2::{Digest, Sha256};
    let text = |value: &str| Value::from(value).to_string();
    let matcher = matcher
        .map(|m| format!(r#","matcher":{}"#, text(m)))
        .unwrap_or_default();
    let identity = format!(
        r#"{{"event_name":{},"hooks":[{{"async":{background},"command":{},"timeout":{timeout},"type":"command"}}]{matcher}}}"#,
        text(label),
        text(command),
    );
    let hash = Sha256::digest(identity.as_bytes());
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// The hash Codex trusts the one hook of a group by, where Chord can make
/// it: a command hook with nothing set but its command, its timeout,
/// whether it runs in the background and its command for Windows, which
/// Codex leaves out of the hash, in a group whose matcher, if any, Codex
/// ignores for the event. None for any other group.
fn codex_group_hash(label: &str, group: &Value) -> Option<String> {
    let group = group.as_object()?;
    let matcher_ignored = matches!(label, "user_prompt_submit" | "stop");
    if group
        .keys()
        .any(|key| key != "hooks" && !(key == "matcher" && matcher_ignored))
    {
        return None;
    }
    let [hook] = group.get("hooks")?.as_array()?.as_slice() else {
        return None;
    };
    let hook = hook.as_object()?;
    let known = ["type", "command", "timeout", "async", "commandWindows"];
    if hook.keys().any(|key| !known.contains(&key.as_str()))
        || hook.get("type")?.as_str()? != "command"
    {
        return None;
    }
    let timeout = match hook.get("timeout") {
        None => 600,
        Some(timeout) => timeout.as_u64()?,
    };
    let background = match hook.get("async") {
        None => false,
        Some(background) => background.as_bool()?,
    };
    Some(codex_command_hash(
        label,
        hook.get("command")?.as_str()?,
        timeout,
        background,
    ))
}

/// Whether a group in a hooks file is one Chord writes: a group with
/// nothing but one hook, which runs `command` and says nothing else.
fn is_bare_group(group: &Value, command: &str) -> bool {
    let Some(group) = group.as_object() else {
        return false;
    };
    let Some([hook]) = group
        .get("hooks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        return false;
    };
    group.len() == 1
        && hook.as_object().is_some_and(|hook| {
            hook.len() == 2
                && hook.get("type").and_then(Value::as_str) == Some("command")
                && hook.get("command").and_then(Value::as_str) == Some(command)
        })
}

/// The trust Codex needs to run the hooks Chord wrote in a folder's hooks
/// file, as the key and the hash its configuration files each under. A
/// key is the hooks file's path, the event, the group's place under the
/// event and the hook's place in the group. Only a group exactly as Chord
/// writes it counts, wherever it sits; anything else in the file, the
/// user's own hooks and Chord's commands with settings the user added,
/// gets no trust from Chord. Each path Codex may name the folder by, as
/// [`codex_keys`] gives them, has its own keys.
pub(crate) fn codex_hook_trust(home: &Path, folder: &Path) -> Vec<(String, String)> {
    let hooks = read_settings(&codex_hooks_path(folder));
    let Some(events) = hooks.get("hooks").and_then(Value::as_object) else {
        return Vec::new();
    };
    let session = activity_command(home);
    let reports = reports_command(home);
    let mut found = Vec::new();
    for (event, groups) in events {
        let Some(label) = codex_event_label(event) else {
            continue;
        };
        let commands: &[&String] = if event == PROMPT_EVENT {
            &[&session, &reports]
        } else {
            &[&session]
        };
        for (n, group) in groups.as_array().into_iter().flatten().enumerate() {
            if let Some(command) = commands.iter().find(|own| is_bare_group(group, own)) {
                found.push((format!("{label}:{n}:0"), codex_hook_hash(label, command)));
            }
        }
    }
    let mut trust = Vec::new();
    for spelling in codex_keys(folder) {
        let file = Path::new(&spelling).join(".codex").join("hooks.json");
        for (place, hash) in &found {
            trust.push((format!("{}:{place}", file.display()), hash.clone()));
        }
    }
    trust
}

/// The Codex configuration of each account whose Codex directory is
/// there. One that is not there has never run Codex and is not made.
fn codex_configs(ctx: &InstallCtx) -> Vec<PathBuf> {
    account::harness_dirs(&CODEX_HARNESS, ctx.home, ctx.accounts, ctx.env)
        .into_iter()
        .filter(|dir| dir.is_dir())
        .map(|dir| dir.join("config.toml"))
        .collect()
}

/// Records in each account's Codex configuration the trust of the hooks
/// Chord wrote in the folder's hooks file, as Codex's own review of hooks
/// does when the user trusts them, as [`codex_hook_trust`] finds them and
/// [`edit_toml`] changes a file. Everything else in a configuration is
/// kept as written. One that cannot be changed, not TOML or with its hooks
/// in a shape Chord does not write, is left alone and the rest are still
/// changed; the error then says Codex will not run the hooks until they
/// are trusted, and names each configuration left alone.
pub(crate) fn trust_codex_hooks(ctx: &InstallCtx, folder: &Path) -> Result<(), String> {
    let trust = codex_hook_trust(ctx.home, folder);
    if trust.is_empty() {
        return Ok(());
    }
    let failed: Vec<String> = codex_configs(ctx)
        .iter()
        .filter_map(|config| trust_hooks_in(config, &trust).err())
        .collect();
    if failed.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Codex will not run Chord's hooks in {} until they are trusted, and Chord could not trust them: {}. Trust them in Codex's /hooks, or fix the file and install the hooks again.",
        folder.display(),
        failed.join("; ")
    ))
}

fn trust_hooks_in(config: &Path, trust: &[(String, String)]) -> Result<(), String> {
    let not_table = || {
        format!(
            "hooks.state in {} is not a table; leaving it alone",
            config.display()
        )
    };
    edit_toml(config, |document| {
        let hooks = document["hooks"].or_insert(implicit_table());
        let state = hooks
            .as_table_mut()
            .ok_or_else(not_table)?
            .entry("state")
            .or_insert(implicit_table())
            .as_table_mut()
            .ok_or_else(not_table)?;
        let mut changed = false;
        for (key, hash) in trust {
            let entry = state
                .entry(key)
                .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
            let Some(entry) = entry.as_table_like_mut() else {
                return Err(not_table());
            };
            if entry.get("trusted_hash").and_then(|held| held.as_str()) != Some(hash) {
                entry.insert("trusted_hash", toml_edit::value(hash.as_str()));
                changed = true;
            }
        }
        Ok(changed)
    })
}

/// Takes out of each account's Codex configuration the trust of every
/// hook in a folder's hooks file, under each path Codex may name the
/// folder by, for a folder that is gone. A configuration that cannot be
/// changed is left alone and the rest are still changed; the error names
/// each one left alone.
pub(crate) fn untrust_codex_hooks(ctx: &InstallCtx, folder: &Path) -> Result<(), String> {
    let prefixes: Vec<String> = codex_keys(folder)
        .iter()
        .map(|spelling| {
            let file = Path::new(spelling).join(".codex").join("hooks.json");
            format!("{}:", file.display())
        })
        .collect();
    let failed: Vec<String> = codex_configs(ctx)
        .iter()
        .filter_map(|config| {
            edit_toml(config, |document| {
                let Some(state) = document
                    .get_mut("hooks")
                    .and_then(|hooks| hooks.get_mut("state"))
                    .and_then(|state| state.as_table_like_mut())
                else {
                    return Ok(false);
                };
                let gone: Vec<String> = state
                    .iter()
                    .map(|(key, _)| key.to_string())
                    .filter(|key| prefixes.iter().any(|prefix| key.starts_with(prefix)))
                    .collect();
                for key in &gone {
                    state.remove(key);
                }
                Ok(!gone.is_empty())
            })
            .err()
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

/// A table that has no header of its own until it holds a value directly.
fn implicit_table() -> toml_edit::Item {
    let mut table = toml_edit::Table::new();
    table.set_implicit(true);
    toml_edit::Item::Table(table)
}

/// What the accounts' Codex configurations lack of the trust of Chord's
/// hooks in a folder's hooks file. Codex keys a hook by the path it loaded
/// the file from, which is the folder resolved; [`codex_hook_trust`]
/// writes the folder as given as well only for a Codex that does not
/// resolve links, so only the resolved path is asked about. `configs`
/// holds each account's configuration as read, and one that cannot be
/// read counts as one with no trust in it.
struct CodexHookTrust {
    /// Some trust Chord writes is not there.
    missing: bool,
    /// A hook running one of Chord's commands, in a group the user changed
    /// and Chord gives no trust, is not trusted as it now stands: its
    /// trust is not there, holds the hash of the group as Chord wrote it,
    /// or, where Chord can make the hash Codex gives the group as it
    /// stands, as [`codex_group_hash`] does, holds another.
    edited: bool,
}

fn codex_hooks_trust(
    home: &Path,
    folder: &Path,
    configs: &[Option<toml_edit::DocumentMut>],
) -> CodexHookTrust {
    let resolved = codex_keys(folder).remove(0);
    let prefix = Path::new(&resolved).join(".codex").join("hooks.json");
    let prefix = format!("{}:", prefix.display());
    let held = |config: &Option<toml_edit::DocumentMut>, key: &str| {
        config
            .as_ref()
            .and_then(|config| config.get("hooks"))
            .and_then(|hooks| hooks.get("state"))
            .and_then(|state| state.get(key))
            .and_then(|entry| entry.get("trusted_hash"))
            .and_then(|held| held.as_str())
            .map(str::to_string)
    };
    let missing = codex_hook_trust(home, folder)
        .into_iter()
        .filter(|(key, _)| key.starts_with(&prefix))
        .any(|(key, hash)| {
            configs
                .iter()
                .any(|config| held(config, &key).as_deref() != Some(hash.as_str()))
        });
    let hooks = read_settings(&codex_hooks_path(folder));
    let session = activity_command(home);
    let reports = reports_command(home);
    let mut edited = false;
    for (event, groups) in hooks
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let Some(label) = codex_event_label(event) else {
            continue;
        };
        for (n, group) in groups.as_array().into_iter().flatten().enumerate() {
            let handlers = group.get("hooks").and_then(Value::as_array);
            for (j, handler) in handlers.into_iter().flatten().enumerate() {
                let Some(command) = handler
                    .get("command")
                    .and_then(Value::as_str)
                    .filter(|command| *command == session || *command == reports)
                else {
                    continue;
                };
                if is_bare_group(group, command) {
                    continue;
                }
                let key = format!("{prefix}{label}:{n}:{j}");
                let standing = (j == 0).then(|| codex_group_hash(label, group)).flatten();
                let as_written = codex_hook_hash(label, command);
                edited |= configs
                    .iter()
                    .any(|config| match (held(config, &key), &standing) {
                        (None, _) => true,
                        (Some(held), Some(standing)) => held != *standing,
                        (Some(held), None) => held == as_written,
                    });
            }
        }
    }
    CodexHookTrust { missing, edited }
}

/// Adds the hooks to Codex's hooks file in a folder, unless `leave` names
/// it. The prompt hook that asks through the daemon goes in only where
/// there is a daemon.
pub(crate) fn add_codex_hooks(home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
    let asks = daemon_path(home).is_file();
    if !leave.contains(&CODEX_HOOKS) {
        let codex = codex_hooks_path(folder);
        let mut hooks = read_for_writing(&codex)?;
        let mut changed = false;
        for event in CODEX_SESSION_EVENTS {
            changed |= add_entry(&mut hooks, event, session_entry(home))?;
        }
        if asks {
            changed |= add_entry(&mut hooks, PROMPT_EVENT, reports_entry(home))?;
        }
        if changed {
            write_settings(&codex, &hooks)?;
        }
    }
    Ok(())
}

/// Whether a server's entry in a Codex config is the daemon's, by its
/// command.
fn runs_daemon(server: &dyn toml_edit::TableLike, daemon: &str) -> bool {
    server.get("command").and_then(|command| command.as_str()) == Some(daemon)
}

/// A Codex config's text as TOML, past a byte order mark.
fn parse_codex(text: &str) -> Result<toml_edit::DocumentMut, String> {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())
}

/// A Codex config written back as the user's file was: with its byte
/// order mark, and with a carriage return before each line feed where
/// every line of it had one. The parser writes a bare line feed.
fn as_the_file_was(file: &str, text: String) -> String {
    let crlf = file.contains("\r\n") && !file.replace("\r\n", "").contains('\n');
    let text = if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text
    };
    if file.starts_with('\u{feff}') {
        format!("\u{feff}{text}")
    } else {
        text
    }
}

/// What the hooks make of a folder's Codex config.
struct Pointed {
    /// Whether it already had an entry for the daemon.
    had_entry: bool,
    /// Its text with the entry as the hooks write it, or None where it has
    /// that already.
    text: Option<String>,
}

/// A table holding a tool's approval to run without asking, made in the
/// form of the table of tools it goes into: inline in an inline one, as
/// dotted keys where its siblings are written so or under a header of the
/// table's own, and under a header of its own beside headers.
fn approving(tools: &toml_edit::Item) -> toml_edit::Item {
    if tools.is_inline_table() {
        let mut one = toml_edit::InlineTable::new();
        one.set_dotted(true);
        one.insert(CODEX_TOOL_APPROVAL, toml_edit::Value::from(CODEX_APPROVE));
        return toml_edit::Item::Value(toml_edit::Value::InlineTable(one));
    }
    let mut one = toml_edit::Table::new();
    one.set_dotted(
        tools
            .as_table()
            .is_none_or(|table| table.is_dotted() || !table.is_implicit()),
    );
    one[CODEX_TOOL_APPROVAL] = toml_edit::value(CODEX_APPROVE);
    toml_edit::Item::Table(one)
}

/// Gives the workbench's entry the approvals the hooks write: each tool
/// of [`RUN_UNASKED`] that has no approval of its own is given one to run
/// without asking, and the hooks write none for the whole server, so every
/// other tool asks as the user's approval policy says. An approval for the
/// whole server is the user's own, of whatever value, and the entry is then
/// left as it is; so is an approval a tool already has. Says whether
/// anything changed, or that the entry cannot take them.
fn approve_tools(server: &mut toml_edit::Item) -> Result<bool, String> {
    let inline = server.is_inline_table();
    let entry = server
        .as_table_like_mut()
        .ok_or("the server's entry is not a table")?;
    if entry.contains_key(CODEX_APPROVAL_SETTING) {
        return Ok(false);
    }
    let mut changed = false;
    if !entry.contains_key(CODEX_TOOLS) {
        let tools = if inline {
            let mut tools = toml_edit::InlineTable::new();
            tools.set_dotted(true);
            toml_edit::Item::Value(toml_edit::Value::InlineTable(tools))
        } else {
            let mut tools = toml_edit::Table::new();
            tools.set_dotted(true);
            toml_edit::Item::Table(tools)
        };
        entry.insert(CODEX_TOOLS, tools);
    }
    let tools = entry
        .get_mut(CODEX_TOOLS)
        .ok_or("the server's tools are not a table")?;
    let one = approving(tools);
    let tools = tools
        .as_table_like_mut()
        .ok_or("the server's tools are not a table")?;
    for tool in RUN_UNASKED {
        match tools.get_mut(tool) {
            Some(item) => {
                let own = item
                    .as_table_like_mut()
                    .ok_or_else(|| format!("the server's tool {tool} is not a table"))?;
                if !own.contains_key(CODEX_TOOL_APPROVAL) {
                    own.insert(CODEX_TOOL_APPROVAL, toml_edit::value(CODEX_APPROVE));
                    changed = true;
                }
            }
            None => {
                tools.insert(tool, one.clone());
                changed = true;
            }
        }
    }
    // An inline entry is spaced afresh so what was added sits as the rest
    // does. Only the spaces between its keys and values move; a comment
    // inside an array in it stays where it is.
    if changed {
        if let Some(inline) = server.as_inline_table_mut() {
            inline.fmt();
        }
    }
    Ok(changed)
}

/// A Codex config's text with the daemon's entry as the hooks write it:
/// the entry is made where there is none, and an entry for the daemon is
/// given the approvals [`approve_tools`] says and keeps the rest of what
/// it says. Everything else in the file stays as it was, and an error
/// says it cannot be written to: it is not TOML, or its servers, the
/// entry or its tools are not tables.
fn pointed(daemon: &str, file: &str) -> Result<Pointed, String> {
    let mut document = parse_codex(file)?;
    // A table of servers the hooks make holds only their entry, and is
    // written as the entry's header alone; one the user wrote keeps its
    // own header and whatever is said above it.
    let made = !document.contains_key("mcp_servers");
    let servers = document
        .entry("mcp_servers")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    if made {
        if let Some(table) = servers.as_table_mut() {
            table.set_implicit(true);
        }
    }
    let inline = servers.is_inline_table();
    let servers = servers
        .as_table_like_mut()
        .ok_or("the mcp_servers setting is not a table")?;
    let ours = servers.get_mut(CODEX_SERVER_KEY).filter(|item| {
        item.as_table_like()
            .is_some_and(|server| runs_daemon(server, daemon))
    });
    let had_entry = ours.is_some();
    match ours {
        Some(server) => {
            if !approve_tools(server)? {
                return Ok(Pointed {
                    had_entry,
                    text: None,
                });
            }
        }
        None => {
            let mut server = toml_edit::Table::new();
            server["command"] = toml_edit::value(daemon);
            let mut args = toml_edit::Array::new();
            args.push("mcp");
            server["args"] = toml_edit::value(args);
            // Servers the user wrote inline take the entry inline too.
            let entry = if inline {
                toml_edit::Item::Value(toml_edit::Value::InlineTable(server.into_inline_table()))
            } else {
                toml_edit::Item::Table(server)
            };
            servers.insert(CODEX_SERVER_KEY, entry);
            let made = servers
                .get_mut(CODEX_SERVER_KEY)
                .ok_or("the server's entry was not made")?;
            approve_tools(made)?;
            // Inline servers are spaced afresh so the entry sits as the
            // others do, as an inline entry is.
            if inline {
                servers.fmt();
            }
        }
    }
    Ok(Pointed {
        had_entry,
        text: Some(as_the_file_was(file, document.to_string())),
    })
}

/// Whether the folder's Codex config is as [`point_codex`] writes it, as
/// far as an entry for the daemon there goes: one that says nothing of its
/// tools' approval is out of date, and the next install adds the setting.
/// A config with no such entry, or one the install could not write to, has
/// nothing of the hooks' to bring up to date.
fn codex_current(home: &Path, folder: &Path) -> bool {
    let daemon = daemon_path(home).to_string_lossy().to_string();
    let Ok(file) = std::fs::read_to_string(codex_config_path(folder)) else {
        return true;
    };
    !matches!(
        pointed(&daemon, &file),
        Ok(Pointed {
            had_entry: true,
            text: Some(_),
        })
    )
}

/// Points Codex at the daemon as an MCP server in the folder's own config,
/// beside its hooks file, as [`pointed`] says.
pub(crate) fn point_codex(home: &Path, folder: &Path) -> Result<(), String> {
    let daemon = daemon_path(home).to_string_lossy().to_string();
    let codex = codex_config_path(folder);
    let file = std::fs::read_to_string(&codex).unwrap_or_default();
    let pointed =
        pointed(&daemon, &file).map_err(|e| format!("could not read {}: {e}", codex.display()))?;
    if let Some(text) = pointed.text {
        if let Some(parent) = codex.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("could not create {parent:?}: {e}"))?;
        }
        std::fs::write(&codex, text)
            .map_err(|e| format!("could not write {}: {e}", codex.display()))?;
    }
    Ok(())
}

/// Takes the server out of the folder's Codex config, and a config that
/// held nothing but it goes too. A `[mcp_servers]` header the user wrote
/// stays, with whatever is said above it, though no server is left under
/// it.
pub(crate) fn unpoint_codex(folder: &Path) -> Result<(), String> {
    let codex = codex_config_path(folder);
    if !codex.exists() {
        return Ok(());
    }
    let file = std::fs::read_to_string(&codex).unwrap_or_default();
    let mut document =
        parse_codex(&file).map_err(|e| format!("could not read {}: {e}", codex.display()))?;
    let mut changed = false;
    if let Some(item) = document.get_mut("mcp_servers") {
        let written = item
            .as_table()
            .is_some_and(|table| !table.is_implicit() && !table.is_dotted());
        if let Some(servers) = item.as_table_like_mut() {
            changed = servers.remove(CODEX_SERVER_KEY).is_some();
            if servers.is_empty() && !written {
                document.remove("mcp_servers");
            }
        }
    }
    if changed {
        if document.as_table().is_empty() {
            std::fs::remove_file(&codex).map_err(|e| format!("could not remove {codex:?}: {e}"))?;
        } else {
            std::fs::write(&codex, as_the_file_was(&file, document.to_string()))
                .map_err(|e| format!("could not write {}: {e}", codex.display()))?;
        }
    }
    Ok(())
}

/// Takes our entries out of Codex's hooks file in a folder, unless `leave`
/// names it, and a file that held nothing but ours goes with them.
pub(crate) fn remove_codex_hooks(home: &Path, folder: &Path, leave: &[&str]) -> Result<(), String> {
    let codex = codex_hooks_path(folder);
    if codex.exists() && !leave.contains(&CODEX_HOOKS) {
        let mut hooks = read_for_writing(&codex)?;
        for event in CODEX_SESSION_EVENTS {
            remove_entries(&mut hooks, event, home);
        }
        if hooks.is_empty() {
            std::fs::remove_file(&codex).map_err(|e| format!("could not remove {codex:?}: {e}"))?;
        } else {
            write_settings(&codex, &hooks)?;
        }
    }
    Ok(())
}

/// A Codex config's text with `change` made to it, written back as the
/// file was, or None where `change` changed nothing. An error says the
/// text is not TOML.
fn edited_config(
    text: &str,
    change: impl FnOnce(&mut toml_edit::DocumentMut) -> bool,
) -> Result<Option<String>, String> {
    let mut document =
        parse_codex(text).map_err(|error| format!("could not be read as TOML: {error}"))?;
    Ok(change(&mut document).then(|| as_the_file_was(text, document.to_string())))
}

/// The folders a Codex config has records of, under `projects`.
fn config_folders(config: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(config)
        .ok()
        .and_then(|text| parse_codex(&text).ok())
        .and_then(|document| {
            document
                .get("projects")
                .and_then(|item| item.as_table_like())
                .map(|projects| projects.iter().map(|(key, _)| PathBuf::from(key)).collect())
        })
        .unwrap_or_default()
}

/// Moves a folder's record in a Codex config from each first key of
/// `pairs` to its second, unless the second has one already. Says whether
/// anything moved.
fn move_folders(document: &mut toml_edit::DocumentMut, pairs: &[(String, String)]) -> bool {
    let Some(projects) = document
        .get_mut("projects")
        .and_then(|item| item.as_table_like_mut())
    else {
        return false;
    };
    let mut changed = false;
    for (from, to) in pairs {
        if let Some(entry) = projects.remove(from) {
            if projects.get(to).is_none() {
                projects.insert(to, entry);
            }
            changed = true;
        }
    }
    changed
}

fn table_command(table: &dyn toml_edit::TableLike) -> Option<String> {
    table
        .get("command")
        .and_then(|command| command.as_str())
        .map(str::to_string)
}

/// Sets a server table's command, keeping how the line was laid out.
fn set_command(table: &mut dyn toml_edit::TableLike, command: &str) {
    if let Some(item) = table.get_mut("command") {
        let decor = item.as_value().map(|value| value.decor().clone());
        *item = toml_edit::value(command);
        if let (Some(decor), Some(value)) = (decor, item.as_value_mut()) {
            *value.decor_mut() = decor;
        }
    }
}

/// Renames the server's table in a Codex config from `old_key` to the
/// server's key, with its tools' approvals. The old table's command is
/// set to what `renamed` gives for it, and the table under the server's
/// key then has its command set to what `repointed` gives, where either
/// gives one. Where both names have a table, the new one keeps its own and
/// takes the approvals it lacks from the old. Says whether anything
/// changed.
fn rename_server_table(
    document: &mut toml_edit::DocumentMut,
    old_key: &str,
    renamed: impl Fn(&str) -> Option<String>,
    repointed: impl Fn(&str) -> Option<String>,
) -> bool {
    let Some(servers) = document
        .get_mut("mcp_servers")
        .and_then(|item| item.as_table_like_mut())
    else {
        return false;
    };
    let mut changed = false;
    if let Some(mut entry) = servers.remove(old_key) {
        if let Some(table) = entry.as_table_like_mut() {
            if let Some(renamed) = table_command(table).and_then(|command| renamed(&command)) {
                set_command(table, &renamed);
            }
        }
        match servers
            .get_mut(CODEX_SERVER_KEY)
            .and_then(|item| item.as_table_like_mut())
        {
            Some(there) => take_approvals(&entry, there),
            None => {
                servers.insert(CODEX_SERVER_KEY, entry);
            }
        }
        changed = true;
    }
    if let Some(table) = servers
        .get_mut(CODEX_SERVER_KEY)
        .and_then(|item| item.as_table_like_mut())
    {
        if let Some(renamed) = table_command(table).and_then(|c| repointed(&c)) {
            set_command(table, &renamed);
            changed = true;
        }
    }
    changed
}

/// Gives a server's table the tool approvals of `from` it lacks.
fn take_approvals(from: &toml_edit::Item, into: &mut dyn toml_edit::TableLike) {
    let Some(tools) = from
        .as_table_like()
        .and_then(|table| table.get("tools"))
        .and_then(|tools| tools.as_table_like())
    else {
        return;
    };
    if into.get("tools").is_none() {
        let mut table = toml_edit::Table::new();
        table.set_implicit(true);
        into.insert("tools", toml_edit::Item::Table(table));
    }
    let Some(theirs) = into
        .get_mut("tools")
        .and_then(|tools| tools.as_table_like_mut())
    else {
        return;
    };
    for (tool, setting) in tools.iter() {
        if theirs.get(tool).is_none() {
            theirs.insert(tool, setting.clone());
        }
    }
}

#[cfg(test)]
#[path = "codex_install_tests.rs"]
mod tests;
