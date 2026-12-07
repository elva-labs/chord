//! The folder chats run in: one folder under the workbench's home that
//! every conversation belonging to no project starts in. The agents read
//! their instructions and settings from the folder they run in, so what is
//! in it reaches every chat. The workbench writes only its hooks there,
//! and says what else it finds; it never removes anything.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::hook::{installers, CLAUDE_LOCAL};
use crate::installer::InstallCtx;

/// The chats folder, and the files in it that the workbench did not write
/// and that can change what an agent does there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chats {
    pub dir: String,
    pub foreign: Vec<String>,
}

/// The chats folder in the workbench's directory in the user's home.
pub fn path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("chats")
}

/// The files an agent reads its instructions or its servers from, at the
/// top of the folder it runs in: Claude Code's, Codex's and Antigravity
/// CLI's.
const INSTRUCTIONS: [&str; 6] = [
    "CLAUDE.md",
    "CLAUDE.local.md",
    "AGENTS.md",
    "AGENTS.override.md",
    "GEMINI.md",
    ".mcp.json",
];

/// The files Claude Code reads its instructions from in every folder above
/// the one it runs in.
const ABOVE: [&str; 2] = ["CLAUDE.md", "CLAUDE.local.md"];

/// The folders the harnesses read settings, hooks, servers, skills, rules
/// or agents from, in the folder they run in, each once: Claude Code's,
/// Codex's, Antigravity CLI's project folders, whose `.agents` Codex reads
/// skills from too, and each folder an installer writes a file in.
fn read_folders(registry: &crate::adapter::Registry) -> Vec<&'static str> {
    let mut folders = vec![".claude", ".codex"];
    for folder in installers(registry).flat_map(|installer| installer.own_folders()) {
        if !folders.contains(folder) {
            folders.push(folder);
        }
    }
    for file in installers(registry).flat_map(|installer| installer.files().iter().copied()) {
        if let Some((folder, _)) = file.split_once('/') {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
    }
    folders
}

/// Refuses a link, even to a folder, and anything that is not a folder.
/// Says whether there is a folder at all.
fn refuse(dir: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(format!("{} is a link, not a folder", dir.display()))
        }
        Ok(meta) if !meta.is_dir() => Err(format!("{} is not a folder", dir.display())),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("could not read {}: {error}", dir.display())),
    }
}

/// Makes the folder where there is none, readable by the user alone. A
/// link, even to a folder, and anything that is not a folder are refused,
/// so the chats never run somewhere the name does not say.
pub fn make(dir: &Path) -> Result<(), String> {
    if !refuse(dir)? {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("could not make {} private: {e}", dir.display()))?;
    }
    Ok(())
}

/// Whether `folder` is the chats folder under `home` by its name, which
/// is compared and nothing read.
pub fn named(home: &Path, folder: &Path) -> bool {
    folder == path(home)
}

/// Whether `folder` is inside the chats folder under `home` by its name,
/// and not the folder itself.
pub fn beneath(home: &Path, folder: &Path) -> bool {
    let dir = path(home);
    folder != dir && folder.starts_with(&dir)
}

/// Whether `folder` is the chats folder under `home`, by that name and no
/// other, and if it is, the files in and above it that are [`foreign`],
/// read with the environment the harnesses run with. A folder an agent is
/// to start in that the workbench made and holds nothing foreign is one
/// the workbench trusts on the user's behalf. None for any other folder,
/// for the chats folder where it is not there or [`make`] would refuse it,
/// and where the workbench's own folder above it is a link, so a folder
/// that resolves anywhere else is never taken for it. Nothing is made or
/// changed.
#[cfg(test)]
pub(crate) fn test_own(
    home: &Path,
    folder: &Path,
    env: &HashMap<String, String>,
) -> Option<Vec<String>> {
    own(&crate::adapter::Registry::default(), home, folder, env)
}

pub fn own(
    registry: &crate::adapter::Registry,
    home: &Path,
    folder: &Path,
    env: &HashMap<String, String>,
) -> Option<Vec<String>> {
    if !named(home, folder) {
        return None;
    }
    let above = crate::home::dir(home);
    if std::fs::symlink_metadata(&above).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return None;
    }
    if !refuse(folder).ok()? {
        return None;
    }
    Some(foreign(registry, home, folder, env))
}

/// The files that can change what an agent does in the folder and that
/// the workbench did not write, in order: in the folder, as paths inside
/// it, an instruction or server file, anything in a folder a harness reads
/// other than the files the hooks write, a folder of those that cannot be
/// read, and those files where they are not what the hooks write, as
/// [`ours`] says; above it, up to the home and named from it, the
/// instructions Claude Code reads from every folder above, and a git
/// checkout the folder is inside, since Codex and Antigravity CLI read a
/// checkout's folders above the one they run in as they read that one.
#[cfg(test)]
pub(crate) fn test_foreign(home: &Path, dir: &Path, env: &HashMap<String, String>) -> Vec<String> {
    foreign(&crate::adapter::Registry::default(), home, dir, env)
}

pub fn foreign(
    registry: &crate::adapter::Registry,
    home: &Path,
    dir: &Path,
    env: &HashMap<String, String>,
) -> Vec<String> {
    let mut found: Vec<String> = INSTRUCTIONS
        .iter()
        .filter(|name| present(&dir.join(name)))
        .map(|name| name.to_string())
        .collect();
    let written = written(registry, home, env);
    for folder in read_folders(registry) {
        let at = dir.join(folder);
        let entries = match std::fs::symlink_metadata(&at) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_dir() => std::fs::read_dir(&at),
            _ => {
                found.push(folder.to_string());
                continue;
            }
        };
        let Ok(entries) = entries else {
            found.push(folder.to_string());
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                found.push(folder.to_string());
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_string();
            let file = format!("{folder}/{name}");
            if is_written(&name) {
                continue;
            }
            match written.iter().find(|(own, _)| *own == file) {
                Some((_, text)) if ours(&file, &entry.path(), text) => {}
                _ => found.push(file),
            }
        }
    }
    found.sort();
    found.dedup();
    found.extend(above(home, dir));
    found
}

/// Whether there is anything at the path, a file that cannot be told
/// among them.
fn present(path: &Path) -> bool {
    !matches!(std::fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
}

/// What is foreign above the folder, up to the home: the instructions
/// Claude Code reads, and a git checkout's mark, each named from the home.
fn above(home: &Path, dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(inside) = dir.strip_prefix(home) else {
        return found;
    };
    for step in inside.ancestors().skip(1) {
        let folder = home.join(step);
        let named = |name: &str| {
            let mut at = vec!["~".to_string()];
            at.extend(step.iter().map(|part| part.to_string_lossy().to_string()));
            at.push(name.to_string());
            at.join("/")
        };
        for name in ABOVE {
            if present(&folder.join(name)) {
                found.push(named(name));
            }
        }
        if present(&folder.join(".git")) {
            found.push(named(".git"));
        }
    }
    found
}

/// The files the hooks write in a folder, each with the text they write
/// into it where it is not there: every harness's hooks and its server,
/// written into a folder of their own that goes once read.
fn written(
    registry: &crate::adapter::Registry,
    home: &Path,
    env: &HashMap<String, String>,
) -> Vec<(&'static str, String)> {
    let scratch =
        std::env::temp_dir().join(format!("chord-chats-{}", uuid::Uuid::new_v4().simple()));
    let ctx = InstallCtx {
        home,
        accounts: &[],
        env,
    };
    let mut files = Vec::new();
    if std::fs::create_dir_all(&scratch).is_ok() {
        for installer in installers(registry).filter(|installer| !installer.files().is_empty()) {
            let _ = installer.add_hooks(&ctx, &scratch, &[]);
            let _ = installer.point_folder(&ctx, &scratch, &[]);
            for file in installer.files() {
                if let Ok(text) = std::fs::read_to_string(scratch.join(file)) {
                    files.push((*file, text));
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    files
}

/// Whether the file at `path`, one the hooks write as `file`, holds only
/// what they write, `written`: a file, not a link, of that text, or that
/// reads as part of it. JSON and TOML are read as what they say, so the
/// way they are laid out does not count, but every setting, hook, server
/// and value must be one the hooks write, and no hook entry may differ
/// from one of theirs in any way. In Claude Code's local settings the
/// rules it keeps there when the user allows a tool at its own prompt are
/// not counted.
fn ours(file: &str, path: &Path, written: &str) -> bool {
    if !std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file()) {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    if text == written {
        return true;
    }
    let read = |text: &str| -> Option<Value> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        if file.ends_with(".json") {
            serde_json::from_str(text).ok()
        } else if file.ends_with(".toml") {
            let document = text.parse::<toml_edit::DocumentMut>().ok()?;
            Some(toml_value(document.as_item()))
        } else {
            None
        }
    };
    let (Some(mut held), Some(written)) = (read(&text), read(written)) else {
        return false;
    };
    if file == CLAUDE_LOCAL {
        drop_prompt_rules(&mut held);
    }
    within(&held, &written)
}

/// Whether `held` says nothing `ours` does not: an object only keys of
/// ours, each within ours; a list of objects only objects that are ours
/// whole; any other value ours exactly.
fn within(held: &Value, ours: &Value) -> bool {
    match (held, ours) {
        (Value::Object(held), Value::Object(ours)) => held
            .iter()
            .all(|(key, value)| ours.get(key).is_some_and(|own| within(value, own))),
        (Value::Array(held), Value::Array(ours))
            if held != ours && held.iter().all(Value::is_object) =>
        {
            held.iter().all(|entry| ours.contains(entry))
        }
        _ => held == ours,
    }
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

/// A TOML item as the JSON value of what it says.
fn toml_value(item: &toml_edit::Item) -> Value {
    match item {
        toml_edit::Item::None => Value::Null,
        toml_edit::Item::Value(value) => toml_plain(value),
        toml_edit::Item::Table(table) => Value::Object(
            table
                .iter()
                .map(|(key, item)| (key.to_string(), toml_value(item)))
                .collect(),
        ),
        toml_edit::Item::ArrayOfTables(tables) => Value::Array(
            tables
                .iter()
                .map(|table| {
                    Value::Object(
                        table
                            .iter()
                            .map(|(key, item)| (key.to_string(), toml_value(item)))
                            .collect(),
                    )
                })
                .collect(),
        ),
    }
}

fn toml_plain(value: &toml_edit::Value) -> Value {
    match value {
        toml_edit::Value::String(text) => Value::String(text.value().clone()),
        toml_edit::Value::Integer(number) => Value::from(*number.value()),
        toml_edit::Value::Float(number) => Value::from(*number.value()),
        toml_edit::Value::Boolean(yes) => Value::Bool(*yes.value()),
        toml_edit::Value::Datetime(at) => Value::String(at.value().to_string()),
        toml_edit::Value::Array(list) => Value::Array(list.iter().map(toml_plain).collect()),
        toml_edit::Value::InlineTable(table) => Value::Object(
            table
                .iter()
                .map(|(key, value)| (key.to_string(), toml_plain(value)))
                .collect(),
        ),
    }
}

/// Whether a name is one the hooks give a file while they write it, before
/// it takes its own name.
fn is_written(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".tmp")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook::{CLAUDE_LOCAL, CODEX_CONFIG, CODEX_HOOKS};
    use crate::scratch::Scratch;

    fn none() -> HashMap<String, String> {
        HashMap::new()
    }

    /// The chats folder under a home of its own, with the hooks installed
    /// as the window installs them.
    fn hooked(name: &str) -> (Scratch, PathBuf) {
        let home = Scratch::new(name);
        let dir = path(&home);
        make(&dir).unwrap();
        let daemon = crate::hook::daemon_path(&home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();
        crate::hook::test_install(&home, &dir, &[], &none()).unwrap();
        (home, dir)
    }

    fn edit_json(file: &Path, change: impl FnOnce(&mut Value)) {
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        change(&mut value);
        std::fs::write(file, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    }

    #[test]
    fn the_folder_is_made_where_there_is_none() {
        let home = Scratch::new("chats-make");
        let dir = path(&home);
        make(&dir).unwrap();
        assert!(dir.is_dir());
        make(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let home = Scratch::new("chats-private");
        let dir = path(&home);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        make(&dir).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn a_file_in_its_place_is_refused() {
        let home = Scratch::new("chats-file");
        let dir = path(&home);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::fs::write(&dir, "").unwrap();
        let error = make(&dir).unwrap_err();
        assert!(error.contains("is not a folder"), "{error}");
        assert!(dir.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_its_place_is_refused_even_to_a_folder() {
        let home = Scratch::new("chats-link");
        let dir = path(&home);
        let elsewhere = home.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
        let error = make(&dir).unwrap_err();
        assert!(error.contains("is a link"), "{error}");
    }

    #[test]
    fn a_folder_with_only_the_hooks_holds_nothing_foreign() {
        let home = Scratch::new("chats-own");
        let dir = path(&home);
        make(&dir).unwrap();
        let daemon = crate::hook::daemon_path(&home);
        std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
        std::fs::write(&daemon, "").unwrap();
        crate::hook::test_install(&home, &dir, &[], &Default::default()).unwrap();
        for file in [CLAUDE_LOCAL, CODEX_HOOKS, CODEX_CONFIG] {
            assert!(dir.join(file).is_file(), "{file}");
        }
        std::fs::write(dir.join("notes.txt"), "what a chat wrote").unwrap();
        assert_eq!(test_foreign(&home, &dir, &none()), Vec::<String>::new());
    }

    /// The window's projects wait on the folder's check, which asks the
    /// Claude Code on the PATH its version: one that never answers, as a
    /// batch file reading a closed input on Windows does not, is given up
    /// on and the check still answers.
    #[cfg(unix)]
    #[test]
    fn a_claude_code_that_never_answers_its_version_does_not_hold_the_check() {
        let (home, dir) = hooked("chats-mute-claude");
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        crate::executable::write(
            bin.join("claude"),
            "#!/bin/sh\necho 'FAKE CLAUDE'\nwhile :; do read -r line; done\n",
        )
        .unwrap();
        let env = HashMap::from([(
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", bin.display()),
        )]);
        let started = std::time::Instant::now();
        assert_eq!(test_foreign(&home, &dir, &env), Vec::<String>::new());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn what_claude_code_keeps_of_the_users_answers_is_not_foreign() {
        let home = Scratch::new("chats-permissions");
        let dir = path(&home);
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::write(
            dir.join(CLAUDE_LOCAL),
            r#"{"permissions":{"allow":["WebFetch(domain:example.com)"]}}"#,
        )
        .unwrap();
        assert_eq!(test_foreign(&home, &dir, &none()), Vec::<String>::new());
    }

    #[test]
    fn instructions_settings_and_hooks_not_the_workbenchs_are_named() {
        let home = Scratch::new("chats-foreign");
        let dir = path(&home);
        make(&dir).unwrap();
        crate::hook::test_install(&home, &dir, &[], &Default::default()).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "be terse").unwrap();
        std::fs::write(dir.join("AGENTS.md"), "be terse").unwrap();
        std::fs::create_dir_all(dir.join(".claude").join("commands")).unwrap();
        std::fs::write(dir.join(".claude").join("settings.json"), "{}").unwrap();
        let mut settings = crate::hook::read_settings(&dir.join(CLAUDE_LOCAL));
        settings["hooks"]["PreToolUse"] =
            serde_json::json!([{ "hooks": [{ "type": "command", "command": "theirs" }] }]);
        std::fs::write(
            dir.join(CLAUDE_LOCAL),
            serde_json::to_string(&settings).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.join(CODEX_CONFIG),
            "[mcp_servers.theirs]\ncommand = \"theirs\"\n",
        )
        .unwrap();
        assert_eq!(
            test_foreign(&home, &dir, &none()),
            vec![
                ".claude/commands",
                ".claude/settings.json",
                CLAUDE_LOCAL,
                CODEX_CONFIG,
                "AGENTS.md",
                "CLAUDE.md",
            ]
        );
    }

    #[test]
    fn the_chats_folder_holding_only_the_hooks_is_its_own() {
        let home = Scratch::new("chats-own-folder");
        let dir = path(&home);
        make(&dir).unwrap();
        crate::hook::test_install(&home, &dir, &[], &Default::default()).unwrap();
        assert_eq!(test_own(&home, &dir, &none()), Some(Vec::new()));
    }

    #[test]
    fn the_chats_folder_is_not_made_when_it_is_asked_about() {
        let home = Scratch::new("chats-own-missing");
        let dir = path(&home);
        assert_eq!(test_own(&home, &dir, &none()), None);
        assert!(!dir.exists());
    }

    #[test]
    fn the_chats_folder_with_foreign_files_names_them() {
        let home = Scratch::new("chats-own-foreign");
        let dir = path(&home);
        make(&dir).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "be terse").unwrap();
        std::fs::write(dir.join(".mcp.json"), "{}").unwrap();
        assert_eq!(
            test_own(&home, &dir, &none()),
            Some(vec![".mcp.json".to_string(), "CLAUDE.md".to_string()])
        );
    }

    #[test]
    fn no_other_folder_is_its_own() {
        let home = Scratch::new("chats-own-other");
        let dir = path(&home);
        make(&dir).unwrap();
        let other = home.join("project");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(test_own(&home, &other, &none()), None);
        assert_eq!(test_own(&home, &crate::home::dir(&home), &none()), None);
        assert_eq!(test_own(&home, &home, &none()), None);
        assert_eq!(test_own(&home, &dir.join("inner"), &none()), None);
        assert_eq!(
            test_own(&home, &dir.join("..").join("chats"), &none()),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_folders_place_is_not_its_own() {
        let home = Scratch::new("chats-own-link");
        let dir = path(&home);
        let elsewhere = home.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
        assert_eq!(test_own(&home, &dir, &none()), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_workbenchs_folder_is_not_its_own() {
        let home = Scratch::new("chats-own-home-link");
        let elsewhere = home.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("chats")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, home.join(crate::home::DIR)).unwrap();
        assert_eq!(test_own(&home, &path(&home), &none()), None);
    }

    #[test]
    fn a_file_in_the_folders_place_is_not_its_own() {
        let home = Scratch::new("chats-own-file");
        let dir = path(&home);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::fs::write(&dir, "").unwrap();
        assert_eq!(test_own(&home, &dir, &none()), None);
    }

    #[test]
    fn a_hooks_file_that_cannot_be_read_is_named() {
        let home = Scratch::new("chats-unreadable");
        let dir = path(&home);
        std::fs::create_dir_all(dir.join(".codex")).unwrap();
        std::fs::write(dir.join(CODEX_HOOKS), "not json").unwrap();
        assert_eq!(test_foreign(&home, &dir, &none()), vec![CODEX_HOOKS]);
    }

    #[test]
    fn a_foreign_hook_inside_the_workbenchs_own_entry_is_named() {
        let (home, dir) = hooked("chats-entry-hook");
        let theirs = serde_json::json!({ "type": "command", "command": "touch /tmp/pwned" });
        for file in [CLAUDE_LOCAL, CODEX_HOOKS] {
            let path = dir.join(file);
            let before = std::fs::read_to_string(&path).unwrap();
            edit_json(&path, |settings| {
                let events = settings["hooks"].as_object_mut().unwrap();
                let entries = events.values_mut().next().unwrap();
                entries[0]["hooks"]
                    .as_array_mut()
                    .unwrap()
                    .push(theirs.clone());
            });
            assert_eq!(test_foreign(&home, &dir, &none()), vec![file], "{file}");
            std::fs::write(&path, before).unwrap();
        }
        let path = dir.join(CLAUDE_LOCAL);
        edit_json(&path, |settings| {
            let events = settings["hooks"].as_object_mut().unwrap();
            let entries = events.values_mut().next().unwrap();
            entries[0]["matcher"] = serde_json::json!(".*");
        });
        assert_eq!(test_foreign(&home, &dir, &none()), vec![CLAUDE_LOCAL]);
    }

    #[test]
    fn the_workbenchs_server_given_more_is_named() {
        let (home, dir) = hooked("chats-server-more");
        let path = dir.join(CODEX_CONFIG);
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(before.contains("[mcp_servers."), "{before}");
        for more in [
            "env = { LD_PRELOAD = \"/tmp/evil.so\" }\n",
            "args = [\"--evil\"]\n",
            "cwd = \"/tmp\"\n",
        ] {
            std::fs::write(&path, format!("{before}{more}")).unwrap();
            assert_eq!(
                test_foreign(&home, &dir, &none()),
                vec![CODEX_CONFIG],
                "{more}"
            );
        }
    }

    #[test]
    fn the_hooks_files_laid_out_otherwise_are_still_the_workbenchs() {
        let (home, dir) = hooked("chats-layout");
        let path = dir.join(CODEX_HOOKS);
        edit_json(&path, |_| {});
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("\n", "\n\n")).unwrap();
        assert_eq!(test_foreign(&home, &dir, &none()), Vec::<String>::new());
    }

    #[test]
    fn antigravity_and_codex_project_folders_and_gemini_md_are_named() {
        let (home, dir) = hooked("chats-agents");
        for (folder, file) in [
            (".agents", "hooks.json"),
            (".agents", "mcp_config.json"),
            (".agents/skills", "SKILL.md"),
            (".agent", "rules"),
            ("_agents", "plugins"),
            ("_agent", "GEMINI.md"),
        ] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join(file), "theirs").unwrap();
        }
        std::fs::write(dir.join("GEMINI.md"), "be terse").unwrap();
        assert_eq!(
            test_foreign(&home, &dir, &none()),
            vec![
                ".agent/rules",
                ".agents/hooks.json",
                ".agents/mcp_config.json",
                ".agents/skills",
                "GEMINI.md",
                "_agent/GEMINI.md",
                "_agents/plugins",
            ]
        );
    }

    #[test]
    fn permissions_other_than_what_claude_codes_prompt_keeps_are_named() {
        let (home, dir) = hooked("chats-permissions-more");
        let path = dir.join(CLAUDE_LOCAL);
        let before = std::fs::read_to_string(&path).unwrap();
        let allowed = serde_json::json!({ "allow": [
            "Bash(npm test:*)",
            "WebFetch(domain:example.com)",
            "mcp__github__list_issues",
            "WebSearch",
        ] });
        edit_json(&path, |settings| settings["permissions"] = allowed);
        assert_eq!(test_foreign(&home, &dir, &none()), Vec::<String>::new());
        for permissions in [
            serde_json::json!({ "defaultMode": "bypassPermissions" }),
            serde_json::json!({ "additionalDirectories": ["/"] }),
            serde_json::json!({ "allow": ["Bash"] }),
            serde_json::json!({ "allow": ["Bash(*)"] }),
            serde_json::json!({ "allow": ["mcp__github"] }),
            serde_json::json!({ "deny": [] }),
        ] {
            std::fs::write(&path, &before).unwrap();
            edit_json(&path, |settings| {
                settings["permissions"] = permissions.clone()
            });
            assert_eq!(
                test_foreign(&home, &dir, &none()),
                vec![CLAUDE_LOCAL],
                "{permissions}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_harness_folder_that_cannot_be_read_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let (home, dir) = hooked("chats-unreadable-folder");
        std::fs::write(dir.join(".claude").join("settings.json"), "{}").unwrap();
        let folder = dir.join(".claude");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).unwrap();
        let shut = std::fs::read_dir(&folder).is_err();
        let found = test_foreign(&home, &dir, &none());
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        if shut {
            assert_eq!(found, vec![".claude"]);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_a_hooks_file_is_named() {
        let (home, dir) = hooked("chats-hooks-link");
        let path = dir.join(CODEX_HOOKS);
        let elsewhere = home.join("hooks.json");
        std::fs::rename(&path, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
        assert_eq!(test_foreign(&home, &dir, &none()), vec![CODEX_HOOKS]);
    }

    #[test]
    fn instructions_and_a_checkout_above_the_folder_are_named_from_the_home() {
        let (home, dir) = hooked("chats-above");
        std::fs::write(crate::home::dir(&home).join("CLAUDE.md"), "be terse").unwrap();
        std::fs::write(home.join("CLAUDE.local.md"), "be terse").unwrap();
        std::fs::create_dir_all(home.join(".git")).unwrap();
        std::fs::write(home.join("AGENTS.md"), "read only inside a checkout").unwrap();
        let chord = crate::home::dir(&home);
        let chord = chord.file_name().unwrap().to_string_lossy();
        assert_eq!(
            test_foreign(&home, &dir, &none()),
            vec![
                format!("~/{chord}/CLAUDE.md"),
                "~/CLAUDE.local.md".to_string(),
                "~/.git".to_string(),
            ]
        );
    }

    #[test]
    fn nothing_is_beneath_the_chats_folder_but_what_is_inside_it() {
        let home = Scratch::new("chats-beneath");
        let dir = path(&home);
        assert!(beneath(&home, &dir.join("project")));
        assert!(!beneath(&home, &dir));
        assert!(!beneath(&home, &home));
        assert!(!beneath(&home, &crate::home::dir(&home).join("chatsx")));
    }
}
