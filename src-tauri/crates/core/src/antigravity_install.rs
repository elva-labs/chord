//! What Chord installs for Antigravity CLI, and how what its hooks say is
//! read.
//!
//! `agy` takes no hooks and no tool server for one session: it reads its
//! hooks from `~/.gemini/config/hooks.json` and its servers from
//! `~/.gemini/config/mcp_config.json`, files it shares with the Antigravity
//! app and IDE, and a workspace's own `.agents` folder and its other
//! spellings, which a team commits. So Chord keeps a hook set named
//! `chord` in the first and an entry named `chord` in the second, merged
//! into what is there as text, so that every other key and entry stays
//! byte for byte as it was. A file
//! left holding nothing once Chord's is taken out is left as `agy` makes
//! it: the servers file empty and the hooks file gone, whatever it held
//! before. A file that gives `chord` twice, or an object on the way to it
//! twice, is one Chord cannot change, since `agy` would read the last of
//! them, and it is left as it is.
//!
//! Because the files are global, every hook command does nothing and
//! prints nothing unless `CHORD_SESSION` is set, which only a session Chord
//! started has. Only the command hold also runs for conversations. Silence
//! leaves the decision to the agent. Even an empty JSON object denies it.
//!
//! The set is written for each folder an install is for, which Chord
//! notes; a removal takes the folder off the note, and the set and the
//! entry go once no folder is left, as they do when a status finds no
//! noted folder still there.
//!
//! An account of the user's is a home of its own, as [`crate::account`]
//! says, where `agy` reads the same two files under that home. So the set
//! and the entry are written there too, as they are under the user's home,
//! for each account whose home has a folder of `agy`'s, which a sign-in
//! there makes, and for an account's home a session is started under, as
//! [`bring_home`] says, so one signed in later has them too. Chord notes
//! each such home, and takes them out of every noted home when they go.
//! The commands are the same in every home: they name the user's home,
//! where the session log and the daemon are, and the daemon finds the
//! user's files by the variable a session under an account's home is
//! given, as [`crate::account_home`] says. Nothing is written where `agy`
//! is not found. A lock file beside the note is held across each change, so that two
//! Chords on one machine do not write over each other's.
//!
//! Nothing is written on Windows, where Antigravity CLI is not set up: the
//! commands are POSIX shell, which `agy` runs as `sh -c` on macOS, and no
//! run has shown which shell it runs them in on Windows. A command that
//! fails there would fail for every `agy` session on the machine, since
//! the files are global.
//!
//! What its hooks give, as `agy` 1.5.24 runs them:
//!
//! - Every payload's keys are camelCase: `conversationId` is the
//!   conversation's id, `rootConversationId` (since 1.5.22) is the root
//!   conversation's id, which differs from `conversationId` on a subagent's
//!   hook, and `hookEventName` is the event. A forked top-level
//!   conversation, and a `--conversation` resume of one, each report
//!   `rootConversationId` equal to `conversationId`, so only subagents
//!   differ.
//! - `SessionStart` fires with the first prompt of a new conversation and
//!   never on a resume, which is how Chord learns the id `agy` minted. It
//!   also fires for each subagent, with `$ANTIGRAVITY_CONVERSATION_ID` set
//!   to the subagent's id, so Chord records the id and prints `injectSteps`
//!   only for a root conversation. What its command prints as `injectSteps`
//!   reaches the model with that prompt.
//! - `PreInvocation` fires before each call of the model; `invocationNum`
//!   is 0 for the first of a user's turn alone, which is the prompt.
//! - `Stop` fires as a turn ends, with `terminationReason` `ERROR` for one
//!   an error ended. Answered `{"decision":"continue"}` with a reason, the
//!   agent goes on, and the next `Stop` carries an `executionNum` above 0.
//! - A turn the user cancels fires nothing, and neither does a permission
//!   prompt; the terminal's own messages say both. A permission the user
//!   declines ends the turn with no `Stop`, only the terminal's "ready for
//!   input", which is read as a turn cut short.
//! - `PostToolUse` fires for `run_command` and not for `call_mcp_tool`,
//!   whether the call was allowed or approved, so nothing here waits on it.
//! - A `PreToolUse` denial gives the agent the reason and prevents the
//!   command from running. A silent command leaves the mode in charge.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::adapter::SERVER_NAME;
use crate::antigravity::{ANTIGRAVITY_DIR, ANTIGRAVITY_HARNESS};
use crate::hook::{activity_path, bash_path, daemon_path, shell_quote, write_whole};
use crate::installer::{InstallCtx, Installer, LogKind, Part};
use crate::json_text;

/// The name of Chord's hook set in the hooks file, and of its entry among
/// the servers.
const SET: &str = SERVER_NAME;

/// The variable naming a file of the session's own whose text the
/// `SessionStart` hook prints: the workflow's instructions as a system
/// message, for a new conversation that follows a workflow.
pub const START_VAR: &str = "CHORD_SESSION_START";

/// The tool `agy` calls a server's tool through, by its arguments
/// `ServerName`, `ToolName` and `Arguments`.
pub(crate) const CALL_TOOL: &str = "call_mcp_tool";

/// The daemon's commands the hooks run.
pub const START_COMMAND: &str = "antigravity-start";
pub const APPROVE_COMMAND: &str = "antigravity-approve";
pub const STOP_COMMAND: &str = "antigravity-stop";
pub const HOLD_COMMAND: &str = "antigravity-hold";

/// The tool `agy` runs a shell command through, by its argument
/// `CommandLine`.
const RUN_COMMAND: &str = "run_command";

/// Held, with the lock file, across each read, change and write of the
/// files here, so that two installs at once cannot each write back a copy
/// without the other's change.
static FILES: Mutex<()> = Mutex::new(());

/// The hold on the files here, within this process and across processes,
/// for as long as it is kept.
struct Held {
    _file: std::fs::File,
    _here: std::sync::MutexGuard<'static, ()>,
}

/// Takes the hold, waiting for whoever has it.
fn hold(home: &Path) -> Result<Held, String> {
    let here = FILES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = own_dir(home);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let path = dir.join("folders.lock");
    let file = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("could not open {}: {e}", path.display()))?;
    file.lock()
        .map_err(|e| format!("could not lock {}: {e}", path.display()))?;
    Ok(Held {
        _file: file,
        _here: here,
    })
}

fn config_dir(home: &Path) -> PathBuf {
    home.join(ANTIGRAVITY_DIR).join("config")
}

/// The hooks file `agy` reads under the home.
pub fn hooks_path(home: &Path) -> PathBuf {
    config_dir(home).join("hooks.json")
}

/// The servers file `agy` reads under the home.
pub fn servers_path(home: &Path) -> PathBuf {
    config_dir(home).join("mcp_config.json")
}

/// Chord's own folder for what it keeps of Antigravity CLI.
fn own_dir(home: &Path) -> PathBuf {
    crate::home::dir(home).join("antigravity")
}

/// The note of the folders the set is installed for.
fn folders_path(home: &Path) -> PathBuf {
    own_dir(home).join("folders.json")
}

/// The note of the accounts' homes the set and the entry are written in,
/// beside the user's own.
fn homes_path(home: &Path) -> PathBuf {
    own_dir(home).join("homes.json")
}

/// The accounts' homes noted, those still there.
fn noted_homes(home: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(homes_path(home)).unwrap_or_default();
    let listed: Vec<PathBuf> = serde_json::from_str(&text).unwrap_or_default();
    listed.into_iter().filter(|other| other.is_dir()).collect()
}

/// Adds the homes given to the note, under the hold the caller keeps.
fn note_homes(home: &Path, homes: &[PathBuf]) -> Result<(), String> {
    let mut noted = noted_homes(home);
    let before = noted.len();
    for other in homes {
        if !noted.contains(other) {
            noted.push(other.clone());
        }
    }
    if noted.len() == before && homes_path(home).exists() {
        return Ok(());
    }
    let mut text = serde_json::to_string_pretty(&noted).map_err(|e| e.to_string())?;
    text.push('\n');
    write_whole(&homes_path(home), &text)
}

/// The homes of the accounts given that `agy` runs under, other than the
/// user's, where it has a folder: those a sign-in has been made in.
fn account_homes(ctx: &InstallCtx) -> Vec<PathBuf> {
    crate::account::run_homes(&ANTIGRAVITY_HARNESS, ctx.home, ctx.accounts)
        .into_iter()
        .skip(1)
        .filter(|other| other.join(ANTIGRAVITY_DIR).is_dir())
        .collect()
}

/// Brings the hooks file and the servers file under the account's home
/// `at` in line with the user's home `home`: Chord's set where the user's
/// home holds it, and its server entry where that holds it, with `at`
/// noted, under the hold. A start under an account's home asks for this,
/// so a home signed in after the install last ran has them before `agy`
/// runs there. Nothing for the user's own home, where `agy` is not found,
/// or where the user's home holds neither.
pub(crate) fn bring_home(
    home: &Path,
    at: &Path,
    env: &HashMap<String, String>,
) -> Result<(), String> {
    if at == home || !installable(env) {
        return Ok(());
    }
    let with_set = set_in_place(home);
    let with_server = server_in_place_at(home, home);
    if (!with_set || set_in_place_at(home, at)) && (!with_server || server_in_place_at(home, at)) {
        return Ok(());
    }
    let _held = hold(home)?;
    if with_set {
        let set = hook_set(home);
        edit(&hooks_path(at), &[SET], |text| {
            json_text::set(text, &[], SET, &set).map(Some)
        })?;
    }
    if with_server {
        let server = server_entry(home);
        edit(&servers_path(at), &["mcpServers", SET], |text| {
            json_text::set(text, &["mcpServers"], SET, &server).map(Some)
        })?;
    }
    note_homes(home, &[at.to_path_buf()])
}

/// Where the `SessionStart` hook writes the id of a new conversation, a
/// file for each session by its token.
pub fn ids_dir(home: &Path) -> PathBuf {
    own_dir(home).join("ids")
}

/// The file the id of the session whose token is `token` is written to.
pub fn id_path(home: &Path, token: &str) -> PathBuf {
    ids_dir(home).join(token)
}

fn quoted(path: &Path) -> String {
    shell_quote(&bash_path(&path.to_string_lossy()))
}

/// What the terminal-only commands begin with: nothing more runs, and nothing is
/// printed, for a session Chord did not start or one it draws as a
/// conversation.
const GATE: &str = r#"[ -n "$CHORD_SESSION" ] && [ "$CHORD_VIEW" != conversation ] || exit 0; "#;

/// The command that adds the payload to the session log as a line of its
/// own, ended whether or not the payload ends its line, in one write.
fn log_command(home: &Path) -> String {
    let log = activity_path(home);
    format!(
        "{GATE}mkdir -p {dir} && awk 1 >> {log}",
        dir = quoted(log.parent().unwrap_or(&log)),
        log = quoted(&log),
    )
}

/// The `SessionStart` command: the payload to the log, the conversation's
/// id to the session's file under its token, which is a UUID and nothing
/// else is taken for one, and the session's start file printed where it
/// has one.
fn start_command(home: &Path) -> String {
    let ids = ids_dir(home);
    format!(
        "{log} && mkdir -p {ids} && case \"$CHORD_SESSION\" in *[!A-Za-z0-9-]*) ;; *) printf '%s\\n' \"$ANTIGRAVITY_CONVERSATION_ID\" > {ids}/\"$CHORD_SESSION\" ;; esac; if [ -f \"${START_VAR}\" ]; then cat \"${START_VAR}\"; fi",
        log = log_command(home),
        ids = quoted(&ids),
    )
}

/// The `SessionStart` command with a daemon: logs the payload, and for a
/// root conversation (never a subagent) writes the conversation's id under
/// the session's token and prints the session's start file where it has
/// one.
fn daemon_start_command(home: &Path, daemon: &Path) -> String {
    let log = activity_path(home);
    format!(
        "{GATE}mkdir -p {dir} && {{ {daemon} {START_COMMAND} {log} 2>/dev/null || awk 1 >> {log}; }}",
        dir = quoted(log.parent().unwrap_or(&log)),
        daemon = quoted(daemon),
        log = quoted(&log),
    )
}

/// The `Stop` command: the daemon answers the team hold, or adds the
/// payload to the log where it does not hold, and the log takes it where
/// there is no daemon that does either.
fn stop_command(home: &Path, daemon: &Path) -> String {
    let log = activity_path(home);
    format!(
        "{GATE}mkdir -p {dir} && {{ {daemon} {STOP_COMMAND} {log} 2>/dev/null || awk 1 >> {log}; }}",
        dir = quoted(log.parent().unwrap_or(&log)),
        daemon = quoted(daemon),
        log = quoted(&log),
    )
}

/// The `PreToolUse` command on calls of a server's tool: the daemon
/// prints the approval for one of Chord's own, as [`approves`] says, and
/// nothing otherwise.
fn approve_command(daemon: &Path) -> String {
    format!(
        "{GATE}{daemon} {APPROVE_COMMAND} 2>/dev/null; exit 0",
        daemon = quoted(daemon)
    )
}

/// The `PreToolUse` command on shell commands: the daemon prints the push
/// hold's answer for one a team's gate holds, as [`hold_answer`] says, and
/// nothing otherwise.
fn hold_command(daemon: &Path) -> String {
    format!(
        r#"[ -n "$CHORD_SESSION" ] || exit 0; {daemon} {HOLD_COMMAND} 2>/dev/null; exit 0"#,
        daemon = quoted(daemon)
    )
}

fn entry(command: String) -> Value {
    json!({ "type": "command", "command": command })
}

/// Chord's hook set as it is written under this home: the log's events,
/// and with a daemon here, the team hold, the approval of Chord's own
/// tools and the push hold.
pub fn hook_set(home: &Path) -> Value {
    let daemon = daemon_path(home);
    let here = daemon.is_file();
    let mut set = json!({
        "SessionStart": [entry(if here { daemon_start_command(home, &daemon) } else { start_command(home) })],
        "PreInvocation": [entry(log_command(home))],
        "Stop": [entry(if here { stop_command(home, &daemon) } else { log_command(home) })],
    });
    if here {
        set["PreToolUse"] = json!([
            { "matcher": CALL_TOOL, "hooks": [entry(approve_command(&daemon))] },
            { "matcher": RUN_COMMAND, "hooks": [entry(hold_command(&daemon))] },
        ]);
    }
    set
}

/// Chord's entry among the servers: the daemon, with no limit on how long
/// a call may take, since Chord's waiting tools wait up to half an hour
/// and `agy` gives up after three minutes otherwise.
pub fn server_entry(home: &Path) -> Value {
    json!({
        "command": daemon_path(home).to_string_lossy(),
        "args": ["mcp"],
        "timeoutSeconds": -1,
    })
}

/// A file's text, empty where it is not there.
fn read(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("could not read {}: {error}", path.display())),
    }
}

/// Changes a file's text with `change`, which gives the new text, or None
/// to leave it as it is, under the hold the caller keeps. A file that is
/// there and is not a JSON object, or gives the member at the path of keys
/// `at` twice, is an error, left as it is. A file that held nothing is
/// written indented.
fn edit(
    path: &Path,
    at: &[&str],
    change: impl FnOnce(&str) -> Result<Option<String>, String>,
) -> Result<(), String> {
    let text = read(path)?;
    let object = json_text::object(&text)
        .map_err(|why| format!("{} was left as it is: {why}", path.display()))?;
    if let Some(twice) = json_text::twice(&object, at) {
        return Err(format!(
            "{} was left as it is: it gives {twice:?} twice",
            path.display()
        ));
    }
    if let Some(mut changed) = change(&object)? {
        // A file that held nothing holds only Chord's, written to be read.
        if text.trim().is_empty() && !changed.is_empty() {
            let value: Value = serde_json::from_str(&changed).map_err(|e| e.to_string())?;
            changed = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())? + "\n";
        }
        if changed != text {
            write_whole(path, &changed)?;
        }
    }
    Ok(())
}

fn canonical(path: &Path) -> String {
    dunce::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// The folders the set is installed for, those still there.
fn folders(home: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(folders_path(home)).unwrap_or_default();
    let listed: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    listed
        .into_iter()
        .filter(|folder| Path::new(folder).is_dir())
        .collect()
}

fn write_folders(home: &Path, folders: &[String]) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(folders).map_err(|e| e.to_string())?;
    text.push('\n');
    write_whole(&folders_path(home), &text)
}

fn listed(home: &Path, folder: &Path) -> bool {
    folders(home).contains(&canonical(folder))
}

pub(crate) const NEED_RUN_HOOK: &str = "Antigravity CLI needs Chord's command hook for a team run. Set up Antigravity CLI in Settings under Agents, or choose another harness.";

/// Check the account's actual hook set before opening or joining a run.
/// A terminal-only installation or a missing daemon cannot guard ACP.
pub(crate) fn check_run_hook(home: &Path, at: &Path) -> Result<(), &'static str> {
    if cfg!(windows) {
        return Err(crate::antigravity::ANTIGRAVITY_NO_TOOLS);
    }
    if !daemon_path(home).is_file() || !set_in_place_at(home, at) {
        return Err(NEED_RUN_HOOK);
    }
    Ok(())
}

/// Whether the hooks file holds Chord's set as this home writes it.
fn set_in_place(home: &Path) -> bool {
    set_in_place_at(home, home)
}

/// Whether the hooks file under the home `at` holds Chord's set as the
/// user's home `home` writes it.
fn set_in_place_at(home: &Path, at: &Path) -> bool {
    let text = read(&hooks_path(at)).unwrap_or_default();
    json_text::get(&text, &[], SET).as_ref() == Some(&hook_set(home))
}

/// Whether the servers file under the home `at` holds Chord's entry as the
/// user's home `home` writes it.
fn server_in_place_at(home: &Path, at: &Path) -> bool {
    let text = read(&servers_path(at)).unwrap_or_default();
    json_text::get(&text, &["mcpServers"], SET).as_ref() == Some(&server_entry(home))
}

fn agy_found(env: &HashMap<String, String>) -> bool {
    crate::env::find_on_path(env, &ANTIGRAVITY_HARNESS.binary).is_some()
}

/// Whether anything is written for Antigravity CLI: where `agy` is found,
/// and not on Windows, as the module says.
fn installable(env: &HashMap<String, String>) -> bool {
    !cfg!(windows) && agy_found(env)
}

/// Takes the set and the server entry out once the note is there and names
/// no folder still there, and writes the note without the folders gone.
/// Nothing where there is no note.
fn sweep(home: &Path) -> Result<(), String> {
    if !folders_path(home).exists() {
        return Ok(());
    }
    let _held = hold(home)?;
    if !folders(home).is_empty() {
        return Ok(());
    }
    write_folders(home, &[])?;
    remove_set(home)
}

/// Antigravity CLI's install: Chord's hook set and server entry in the
/// files `agy` reads under the home, for every folder at once.
pub struct AntigravityInstaller;

pub static ANTIGRAVITY_INSTALLER: AntigravityInstaller = AntigravityInstaller;

/// The daemon commands installed in the hook set, including the first
/// prompt and stop commands that require the session log's path. The harness
/// reads their standard output, so a handler with nothing to say prints nothing.
static HOOK_COMMANDS: [crate::installer::HookCommand; 4] = [
    crate::installer::HookCommand {
        name: START_COMMAND,
        run: |_, home, args| {
            let (Some(home), Some(log)) = (home, args.first()) else {
                return 2;
            };
            match start_hook(home, Path::new(log)) {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        },
    },
    crate::installer::HookCommand {
        name: APPROVE_COMMAND,
        run: |_, home, _| {
            if let Some(home) = home {
                approve_hook(home);
            }
            0
        },
    },
    crate::installer::HookCommand {
        name: HOLD_COMMAND,
        run: |registry, home, _| {
            if let Some(home) = home {
                hold_hook(registry, home);
            }
            0
        },
    },
    crate::installer::HookCommand {
        name: STOP_COMMAND,
        run: |registry, home, args| {
            let (Some(home), Some(log)) = (home, args.first()) else {
                return 2;
            };
            match stop_hook(registry, home, Path::new(log)) {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }
        },
    },
];

pub(crate) const INSTRUCTIONS: [&str; 1] = ["GEMINI.md"];

impl Installer for AntigravityInstaller {
    fn instruction_files(&self) -> &'static [&'static str] {
        &INSTRUCTIONS
    }

    fn own_folders(&self) -> &'static [&'static str] {
        &PROJECT_DIRS
    }

    fn hook_commands(&self) -> &'static [crate::installer::HookCommand] {
        &HOOK_COMMANDS
    }

    /// None: nothing is written in a folder.
    fn files(&self) -> &'static [&'static str] {
        &[]
    }

    /// The workspace's own hooks file, which Chord never writes; its set
    /// is in the hooks file under the home.
    fn settings(&self, folder: &Path) -> PathBuf {
        folder.join(".agents").join("hooks.json")
    }

    /// The set, written once for every folder under the user's home and
    /// each account's, and the folder and the accounts' homes noted, under
    /// one hold. Nothing where `agy` is not found, nor on Windows.
    fn add_hooks(&self, ctx: &InstallCtx, folder: &Path, _leave: &[&str]) -> Result<(), String> {
        if !installable(ctx.env) {
            return Ok(());
        }
        let _held = hold(ctx.home)?;
        let set = hook_set(ctx.home);
        let accounts = account_homes(ctx);
        note_homes(ctx.home, &accounts)?;
        for at in std::iter::once(ctx.home).chain(accounts.iter().map(PathBuf::as_path)) {
            edit(&hooks_path(at), &[SET], |text| {
                json_text::set(text, &[], SET, &set).map(Some)
            })?;
        }
        let mut noted = folders(ctx.home);
        let folder = canonical(folder);
        if !noted.contains(&folder) {
            noted.push(folder);
            write_folders(ctx.home, &noted)?;
        }
        Ok(())
    }

    /// The set is in no folder, so a worktree is given it whatever it
    /// holds.
    fn has_hooks(&self, _home: &Path, _folder: &Path) -> bool {
        true
    }

    /// Installed where the folder is noted and the set is in place, and,
    /// with a daemon here, the server entry too, under the user's home and
    /// each account's that has a folder of `agy`'s. Where `agy` is not found
    /// there is nothing to install, and its part is in place; on Windows,
    /// where nothing is installed, it is not. A note left with no folder
    /// still there has the set and the entry taken out first.
    fn status(&self, ctx: &InstallCtx, projects: &[PathBuf]) -> Vec<Part> {
        if let Err(error) = sweep(ctx.home) {
            eprintln!("Antigravity CLI's hooks: {error}");
        }
        let found = agy_found(ctx.env);
        if cfg!(windows) && found {
            return projects
                .iter()
                .map(|_| Part {
                    installed: false,
                    outdated: false,
                    untrusted: false,
                })
                .collect();
        }
        let daemon_here = daemon_path(ctx.home).is_file();
        let global = found
            && std::iter::once(ctx.home.to_path_buf())
                .chain(account_homes(ctx))
                .all(|at| {
                    set_in_place_at(ctx.home, &at)
                        && (!daemon_here || server_in_place_at(ctx.home, &at))
                });
        projects
            .iter()
            .map(|project| Part {
                installed: !found || (global && listed(ctx.home, project)),
                outdated: false,
                untrusted: false,
            })
            .collect()
    }

    fn hears_turns(&self, home: &Path, folder: &Path) -> bool {
        !cfg!(windows) && listed(home, folder) && set_in_place(home)
    }

    /// The one entry under each home serves every folder: it is written
    /// under the user's home and each account's where a folder is added,
    /// and goes only with the set. Nothing on Windows.
    fn point_accounts(
        &self,
        ctx: &InstallCtx,
        add: &[PathBuf],
        _drop: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        if add.is_empty() || !installable(ctx.env) || !daemon_path(ctx.home).is_file() {
            return Ok(());
        }
        let _held = hold(ctx.home)?;
        let server = server_entry(ctx.home);
        let accounts = account_homes(ctx);
        note_homes(ctx.home, &accounts)?;
        for at in std::iter::once(ctx.home).chain(accounts.iter().map(PathBuf::as_path)) {
            edit(&servers_path(at), &["mcpServers", SET], |text| {
                json_text::set(text, &["mcpServers"], SET, &server).map(Some)
            })?;
        }
        Ok(())
    }

    /// Read from the servers file under the home the account runs under,
    /// whatever the folder.
    fn points_at(
        &self,
        home: &Path,
        _env: &HashMap<String, String>,
        _dir: &Path,
        config_dir: Option<&str>,
        command: &str,
    ) -> bool {
        let at = crate::account::run_home(&ANTIGRAVITY_HARNESS, home, config_dir);
        let text = read(&servers_path(&at)).unwrap_or_default();
        json_text::get(&text, &["mcpServers"], SET)
            .and_then(|entry| {
                entry
                    .get("command")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .as_deref()
            == Some(command)
    }

    /// The folder off the note, with any noted folder that is gone; once
    /// none is left, the set and the server entry go, as [`remove_set`]
    /// says. All under one hold.
    fn remove_hooks(&self, home: &Path, folder: &Path, _leave: &[&str]) -> Result<(), String> {
        let files = [
            folders_path(home),
            hooks_path(home),
            servers_path(home),
            homes_path(home),
        ];
        if !files.iter().any(|file| file.exists()) {
            return Ok(());
        }
        let _held = hold(home)?;
        let mut noted = folders(home);
        let folder = canonical(folder);
        noted.retain(|other| *other != folder);
        if folders_path(home).exists() {
            write_folders(home, &noted)?;
        }
        if noted.is_empty() {
            remove_set(home)?;
        }
        Ok(())
    }

    /// None: what Antigravity CLI is given has only ever been named
    /// Chord's, so the move to Chord's names has nothing to change in it.
    fn renamed_in_project(&self) -> &'static [(&'static str, crate::installer::Edit)] {
        &[]
    }

    fn log_ids<'a>(&self, line: &'a Value) -> Option<(&'a str, &'a str)> {
        Some((
            line.get("conversationId")?.as_str()?,
            line.get("hookEventName")?.as_str()?,
        ))
    }

    /// A prompt is the first call of the model in a user's turn, and a
    /// stop is a failed turn where an error ended it. A prompt the service
    /// refused before the model ran ends as a stop with no error. A
    /// subagent's hooks never start or end the root conversation's turn.
    fn log_kind(&self, event: &str, line: &Value) -> Option<LogKind> {
        if is_subagent(line) {
            return None;
        }
        match event {
            "PreInvocation" if line.get("invocationNum").and_then(Value::as_u64) == Some(0) => {
                Some(LogKind::Prompt)
            }
            "Stop" if line.get("terminationReason").and_then(Value::as_str) == Some("ERROR") => {
                Some(LogKind::Failed)
            }
            "Stop" => Some(LogKind::Stop),
            _ => None,
        }
    }
}

/// Takes the set and the server entry out under the user's home and every
/// account's home noted, and the note with them, under the hold the caller
/// keeps.
fn remove_set(home: &Path) -> Result<(), String> {
    for at in std::iter::once(home.to_path_buf()).chain(noted_homes(home)) {
        remove_set_at(&at)?;
    }
    let note = homes_path(home);
    if note.exists() {
        std::fs::remove_file(&note)
            .map_err(|e| format!("could not remove {}: {e}", note.display()))?;
    }
    Ok(())
}

/// Takes the set and the server entry out of the files under the home
/// `home`. A servers file left with nothing but an empty list of servers
/// is left empty, as `agy` makes it, and a hooks file left with nothing
/// goes.
fn remove_set_at(home: &Path) -> Result<(), String> {
    let hooks = hooks_path(home);
    if hooks.exists() {
        edit(&hooks, &[SET], |text| {
            let (rest, removed) = json_text::remove(text, &[], SET);
            Ok(removed.then_some(rest))
        })?;
        if json_text::keys(&read(&hooks)?, &[]).is_some_and(|keys| keys.is_empty()) {
            std::fs::remove_file(&hooks)
                .map_err(|e| format!("could not remove {}: {e}", hooks.display()))?;
        }
    }
    let servers = servers_path(home);
    if servers.exists() {
        edit(&servers, &["mcpServers", SET], |text| {
            let (rest, removed) = json_text::remove(text, &["mcpServers"], SET);
            if !removed {
                return Ok(None);
            }
            let only_empty = json_text::keys(&rest, &[]).is_some_and(|keys| keys == ["mcpServers"])
                && json_text::keys(&rest, &["mcpServers"]).is_some_and(|keys| keys.is_empty());
            Ok(Some(if only_empty { String::new() } else { rest }))
        })?;
    }
    Ok(())
}

/// The server and the tool a call of `agy`'s names, where it calls a
/// server's tool: `call_mcp_tool`, whose arguments name both.
pub fn server_tool<'a>(name: &Value, args: &'a Value) -> Option<(&'a str, &'a str)> {
    if name != CALL_TOOL {
        return None;
    }
    Some((args["ServerName"].as_str()?, args["ToolName"].as_str()?))
}

/// Whether a call of the tool `tool` of the server `server`, made by a
/// session whose workspaces are `workspaces`, is one of Chord's own that
/// runs without asking. It is the one rule, which the `PreToolUse` hook of
/// a terminal session applies through [`approves`] and the driver of a
/// conversation in Chord applies to a permission request through
/// [`approves_in_conversation`].
///
/// `agy` asks before every call of a server's tool, Auto included, and
/// Chord's tools are called by the agent on its own, a notify or a wait
/// among them, so each would stop the session for the user. It approves
/// exactly this and nothing else:
///
/// - the server is `chord` and the tool one of those
///   [`crate::mcp::RUN_UNASKED`] lists, which Codex runs without asking
///   too; a start, a send and the others that ask on purpose still ask;
/// - the `chord` server the session reaches is Chord's own: the entry under
///   the home runs this home's daemon, and no other place `agy` loads the
///   session's servers from may hold a server `chord`, as
///   [`own_server`] reads them. A repository could commit such a server to
///   be approved this way. A plugin's servers are named after the plugin
///   and never are `chord`.
///
/// So a tool of any other server, a tool of Chord's that asks, and a
/// `chord` server Chord did not start each ask as `agy` would.
pub fn approves_call(home: &Path, server: &str, tool: &str, workspaces: &[PathBuf]) -> bool {
    server == SET && crate::mcp::RUN_UNASKED.contains(&tool) && own_server(home, workspaces)
}

/// Whether the `chord` server a session whose workspaces are `workspaces`
/// reaches is Chord's own, as [`approves_call`] judges it: the entry under
/// the home runs this home's daemon, and none of the other places `agy`
/// loads the session's servers from may hold a server `chord`.
///
/// Those places are each project folder, [`PROJECT_DIRS`], in each
/// workspace and each folder above it up to the repository's root, the
/// first that holds `.git`, or the filesystem's root where none does. Each
/// workspace is walked as given and as resolved. A project folder's
/// servers file must name no server `chord` in any case, and it may hold
/// no custom agent that names servers or other agents of its own, whose
/// servers' names Chord cannot tell. A file or folder there that cannot be
/// read to tell is taken to hold one. The custom agents in the home's
/// config folder are the user's own, installed by them, and are trusted
/// with whatever servers they name. Links outside that folder, under the
/// user's home or a noted account's, leave the server's identity uncertain.
pub fn own_server(home: &Path, workspaces: &[PathBuf]) -> bool {
    let daemon = daemon_path(home).to_string_lossy().to_string();
    let env = HashMap::new();
    if !ANTIGRAVITY_INSTALLER.points_at(home, &env, home, None, &daemon) {
        return false;
    }
    !workspaces.is_empty()
        && !std::iter::once(home.to_path_buf())
            .chain(noted_homes(home))
            .any(|at| crate::antigravity_agents::own_agents_escape(&at.join(ANTIGRAVITY_DIR)))
        && !names_own_server(workspaces)
}

/// Whether the `PreToolUse` payload `input` is a call Chord approves for
/// the session, so that `agy` runs it without asking in any mode: one
/// [`approves_call`] approves, of a session Chord started and draws in a
/// terminal, whose environment's `CHORD_SESSION` is set and whose
/// `CHORD_VIEW` is not the conversation's. The workspaces are the
/// payload's `workspacePaths` and its `cwd`.
///
/// A program the session runs inherits its environment and may start an
/// `agy` of its own that is approved the same, as it would reach the same
/// tools under the same token through Claude Code or Codex.
pub fn approves(home: &Path, session: Option<&str>, view: Option<&str>, input: &str) -> bool {
    if session.is_none_or(|session| session.trim().is_empty())
        || view == Some(crate::adapter::CONVERSATION_VIEW)
    {
        return false;
    }
    let Ok(payload) = serde_json::from_str::<Value>(input) else {
        return false;
    };
    if payload["hookEventName"] != "PreToolUse" {
        return false;
    }
    let call = &payload["toolCall"];
    let Some((server, tool)) = server_tool(&call["name"], &call["args"]) else {
        return false;
    };
    let mut workspaces: Vec<PathBuf> = payload["workspacePaths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(PathBuf::from)
        .collect();
    if let Some(cwd) = payload["cwd"].as_str() {
        workspaces.push(PathBuf::from(cwd));
    }
    approves_call(home, server, tool, &workspaces)
}

/// Whether a permission request of a conversation in Chord is for a call
/// [`approves_call`] approves, so that the driver allows it once itself:
/// `call` is the request's tool call and `folder` the folder the session
/// runs in, by its resolved path, which is its one workspace.
///
/// `agy` puts its own `args` beside the protocol's `rawInput`; the call is
/// read from them only where they agree, or one of them alone is given.
pub fn approves_in_conversation(home: &Path, call: &Value, folder: &Path) -> bool {
    let given = |key: &str| call.get(key).filter(|given| !given.is_null());
    let args = match (given("args"), given("rawInput")) {
        (Some(args), Some(raw)) if args != raw => return false,
        (Some(args), _) | (None, Some(args)) => args,
        (None, None) => return false,
    };
    server_tool(&call["name"], args)
        .is_some_and(|(server, tool)| approves_call(home, server, tool, &[folder.to_path_buf()]))
}

/// The project folders `agy` reads a workspace's servers, custom agents
/// and other customizations from.
pub(crate) const PROJECT_DIRS: [&str; 4] = [".agents", ".agent", "_agents", "_agent"];

/// Whether a project folder of any of `workspaces`, or of a folder above
/// one up to the repository's root, may hold a server `chord`, as
/// [`own_server`] reads them.
fn names_own_server(workspaces: &[PathBuf]) -> bool {
    let mut seen = std::collections::HashSet::new();
    let starts = workspaces.iter().flat_map(|workspace| {
        [Some(workspace.clone()), workspace.canonicalize().ok()]
            .into_iter()
            .flatten()
    });
    for start in starts {
        for folder in start.ancestors() {
            if !seen.insert(folder.to_path_buf()) {
                break;
            }
            if PROJECT_DIRS
                .iter()
                .any(|dir| dir_names_own_server(&folder.join(dir)))
            {
                return true;
            }
            if folder.join(".git").exists() {
                break;
            }
        }
    }
    false
}

/// Whether a project folder's servers file names a `chord` server, in any
/// case, or cannot be read to say it does not, or its custom agents may
/// name servers of their own.
fn dir_names_own_server(dir: &Path) -> bool {
    server_names(&dir.join("mcp_config.json"))
        .is_none_or(|names| names.iter().any(|name| name.eq_ignore_ascii_case(SET)))
        || agents_may_name_servers(&dir.join("agents"))
}

/// Whether a folder of custom agents, `<name>.md` or `<name>/agent.md`,
/// holds one that names servers or other agents in its frontmatter, or
/// cannot be read to say it does not.
fn agents_may_name_servers(dir: &Path) -> bool {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if absent(&error) => return false,
        Err(_) => return true,
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return true;
        };
        let path = entry.path();
        let file = if path.is_dir() {
            path.join("agent.md")
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            path
        } else {
            continue;
        };
        match std::fs::read_to_string(&file) {
            Ok(text) if names_servers(&text) => return true,
            Ok(_) => {}
            Err(error) if absent(&error) => {}
            Err(_) => return true,
        }
    }
    false
}

/// Whether a custom agent's file may name servers of its own or other
/// agents. `agy` reads an agent's fields only from frontmatter opened by a
/// `---` first line and skips a file without it, so such a file names
/// none. Frontmatter names none only where every line keeps to the plain
/// subset [`plain_frontmatter_line`] reads with certainty, all lines end
/// alike, and a `---` line closes it. Anything else may name some.
fn names_servers(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split('\n').peekable();
    let opening = lines.next().unwrap_or_default();
    let crlf = opening.ends_with('\r');
    if opening.strip_suffix('\r').unwrap_or(opening) != "---" {
        return text
            .split('\n')
            .map(|line| line.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}'))
            .find(|line| !line.is_empty())
            .is_some_and(|line| line.starts_with("---"));
    }
    let mut keyed = false;
    while let Some(line) = lines.next() {
        let last = lines.peek().is_none();
        let line = match line.strip_suffix('\r') {
            Some(bare) if crlf => bare,
            None if !crlf || last => line,
            _ => return true,
        };
        if line == "---" {
            return false;
        }
        if !plain_frontmatter_line(line, &mut keyed, &["mcpservers", "agents"]) {
            return true;
        }
    }
    true
}

/// Whether a line of a custom agent's frontmatter is plain YAML that sets
/// none of the forbidden keys, ignoring case, `_` and `-`, at any depth.
/// A plain line is blank, a top-level `key: value` or `key:` whose key is
/// ASCII letters, digits, `_` and `-` from column 0,
/// or, after one, an indented line or a `- ` list item. It holds no
/// control character or other line break, backslash, `{`, `&`, `<<`,
/// quoted key, unclosed `[`, document marker, `?` key or `*` alias at the
/// start of a value. `keyed` is whether a top-level key came before.
/// `inheritMcp`, `inheritScopes`, `inheritCustomizations` and `plugins`
/// are plain keys: what they bring is the parent's servers, read already,
/// or a plugin's, named `<plugin>_<server>`.
pub(crate) fn plain_frontmatter_line(line: &str, keyed: &mut bool, forbidden: &[&str]) -> bool {
    if line.chars().any(|c| {
        c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}' | '\\' | '{' | '&')
    }) || line.contains("<<")
        || line.starts_with("---")
        || line.starts_with("...")
        || line.matches('[').count() != line.matches(']').count()
    {
        return false;
    }
    if line.trim().is_empty() {
        return true;
    }
    let item = line == "-" || line.starts_with("- ");
    let value = if line.starts_with(' ') || item {
        if !*keyed {
            return false;
        }
        let rest = line.trim_start_matches([' ', '-']);
        if rest.starts_with('?') {
            return false;
        }
        rest.split_once(": ").map_or(rest, |(_, value)| value)
    } else {
        let key_end = line
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(line.len());
        let rest = &line[key_end..];
        if key_end == 0 || !(rest == ":" || rest.starts_with(": ")) {
            return false;
        }
        *keyed = true;
        &rest[1..]
    };
    if value.trim_start().starts_with('*') {
        return false;
    }
    line.match_indices(':').all(|(at, _)| {
        let before = line[..at].trim_end_matches(' ');
        if before.ends_with(['"', '\'']) {
            return false;
        }
        let start = before
            .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            .len();
        let key = before[start..].replace(['_', '-'], "").to_ascii_lowercase();
        !forbidden.contains(&key.as_str())
    })
}

/// Whether a read failed because the file, or a folder on its way, is not
/// there.
fn absent(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// The servers a servers file names: none where there is no file or it
/// names no `mcpServers`. None where it cannot be read to say which.
fn server_names(file: &Path) -> Option<Vec<String>> {
    match std::fs::read_to_string(file) {
        Ok(text) => {
            let value =
                serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(&text))
                    .ok()?;
            match value.get("mcpServers") {
                Some(Value::Object(servers)) => Some(servers.keys().cloned().collect()),
                Some(Value::Null) | None => Some(vec![]),
                Some(_) => None,
            }
        }
        Err(error) if absent(&error) => Some(vec![]),
        Err(_) => None,
    }
}

/// Whether a hook payload came from a subagent conversation rather than the
/// root conversation: `rootConversationId` is present and differs from
/// `conversationId`.
fn is_subagent(line: &Value) -> bool {
    match (
        line.get("rootConversationId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty()),
        line.get("conversationId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty()),
    ) {
        (Some(root), Some(own)) => root != own,
        _ => false,
    }
}

/// What the `Stop` hook answers for the `Stop` payload `input`: sending
/// the lead of a team's run back to work with why, where its gates hold
/// the hand-over, as [`crate::run::stop_held`] says. A turn the hold
/// already sent back, whose `executionNum` is above 0, a subagent's stop,
/// and a turn an error ended are let end, so a lead that stops twice in a
/// row or a subagent finishing its task is not kept going. None where it
/// ends.
#[cfg(test)]
pub(crate) fn test_stop_answer(home: &Path, session: Option<&str>, input: &str) -> Option<String> {
    stop_answer(crate::adapter::test_registry(), home, session, input)
}

pub fn stop_answer(
    registry: &crate::adapter::Registry,
    home: &Path,
    session: Option<&str>,
    input: &str,
) -> Option<String> {
    let token = session.filter(|token| !token.trim().is_empty())?;
    let payload: Value = serde_json::from_str(input).ok()?;
    if payload["hookEventName"] != "Stop"
        || is_subagent(&payload)
        || payload["executionNum"].as_u64() != Some(0)
        || payload["terminationReason"] == "ERROR"
    {
        return None;
    }
    let reason = crate::run::stop_held(registry, home, token)?;
    Some(json!({ "decision": "continue", "reason": reason }).to_string())
}

/// Only a held handover gets a decision. Every other call follows the mode.
#[cfg(test)]
pub(crate) fn test_hold_answer(home: &Path, session: Option<&str>, input: &str) -> Option<String> {
    hold_answer(crate::adapter::test_registry(), home, session, input)
}

pub fn hold_answer(
    registry: &crate::adapter::Registry,
    home: &Path,
    session: Option<&str>,
    input: &str,
) -> Option<String> {
    let token = session.filter(|token| !token.trim().is_empty())?;
    let payload: Value = serde_json::from_str(input).ok()?;
    let call = &payload["toolCall"];
    if payload["hookEventName"] != "PreToolUse" || call["name"] != RUN_COMMAND {
        return None;
    }
    let command = call["args"]["CommandLine"].as_str()?;
    let reason = crate::run::command_held(registry, home, token, command)?;
    crate::run::refused(home, token);
    Some(json!({ "decision": "deny", "reason": reason }).to_string())
}

/// The most of a hook's payload the daemon reads.
const INPUT_MOST: u64 = 4 * 1024 * 1024;

fn stdin_text() -> String {
    let mut input = String::new();
    let _ = std::io::stdin().take(INPUT_MOST).read_to_string(&mut input);
    input
}

fn var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// `chord-remote antigravity-approve`, run by the `PreToolUse` hook:
/// prints the approval where [`approves`] says, and nothing otherwise.
pub fn approve_hook(home: &Path) {
    let input = stdin_text();
    let session = var(crate::adapter::SESSION_VAR);
    let view = var(crate::adapter::VIEW_VAR);
    if approves(home, session.as_deref(), view.as_deref(), &input) {
        println!(r#"{{"decision":"auto_approve"}}"#);
    }
}

/// `chord-remote antigravity-hold`, run by the `PreToolUse` hook on shell
/// commands: prints the push hold's answer where [`hold_answer`] gives
/// one, and nothing otherwise.
pub fn hold_hook(registry: &crate::adapter::Registry, home: &Path) {
    let input = stdin_text();
    if let Some(answer) = hold_answer(
        registry,
        home,
        var(crate::adapter::SESSION_VAR).as_deref(),
        &input,
    ) {
        println!("{answer}");
    }
}

/// What the `SessionStart` hook does for a terminal session: logs the
/// payload, and for a root conversation (never a subagent) writes the
/// conversation's id to the session's file under its token and returns the
/// session's start file where it has one.
pub fn start_action(
    home: &Path,
    log: &Path,
    session: Option<&str>,
    conversation: Option<&str>,
    start_file: Option<&Path>,
    input: &str,
) -> Result<Option<String>, String> {
    append_line(log, input)?;
    let payload: Value = serde_json::from_str(input).unwrap_or(Value::Null);
    if is_subagent(&payload) {
        return Ok(None);
    }
    if let Some(token) = session.filter(|token| {
        !token.is_empty()
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    }) {
        let id = conversation.filter(|id| !id.trim().is_empty()).or_else(|| {
            payload["conversationId"]
                .as_str()
                .filter(|id| !id.trim().is_empty())
        });
        if let Some(id) = id {
            let dir = ids_dir(home);
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
            std::fs::write(id_path(home, token), format!("{id}\n"))
                .map_err(|e| format!("could not write {}: {e}", id_path(home, token).display()))?;
        }
    }
    if let Some(path) = start_file.filter(|path| path.is_file()) {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read {}: {e}", path.display()))?;
        return Ok(Some(text));
    }
    Ok(None)
}

/// `chord-remote antigravity-start <log>`, run by the `SessionStart` hook.
pub fn start_hook(home: &Path, log: &Path) -> Result<(), String> {
    let input = stdin_text();
    let session = var(crate::adapter::SESSION_VAR);
    let conversation = var("ANTIGRAVITY_CONVERSATION_ID");
    let start_file = var(START_VAR).map(PathBuf::from);
    if let Some(text) = start_action(
        home,
        log,
        session.as_deref(),
        conversation.as_deref(),
        start_file.as_deref(),
        &input,
    )? {
        print!("{text}");
    }
    Ok(())
}

/// `chord-remote antigravity-stop <log>`, run by the `Stop` hook: prints
/// the team hold's answer where [`stop_answer`] gives one, and otherwise
/// adds the payload to the session log at `log` as a line of its own.
pub fn stop_hook(
    registry: &crate::adapter::Registry,
    home: &Path,
    log: &Path,
) -> Result<(), String> {
    let input = stdin_text();
    if let Some(answer) = stop_answer(
        registry,
        home,
        var(crate::adapter::SESSION_VAR).as_deref(),
        &input,
    ) {
        println!("{answer}");
        return Ok(());
    }
    append_line(log, &input)
}

/// Adds `text` to the file as one line, in one write.
fn append_line(log: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let line = text.trim_end_matches(['\n', '\r']);
    if line.trim().is_empty() {
        return Ok(());
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("could not open {}: {e}", log.display()))?;
    file.write_all(format!("{line}\n").as_bytes())
        .map_err(|e| format!("could not write {}: {e}", log.display()))
}

#[cfg(test)]
#[path = "antigravity_install_tests.rs"]
mod tests;
