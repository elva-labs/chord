//! The account a session runs under.
//!
//! An account is a login kept apart from the others: for each harness, a
//! directory of its own, which the harness is pointed at through its
//! directory variable (`CLAUDE_CONFIG_DIR` for Claude Code, `CODEX_HOME` for
//! Codex). Each directory holds that harness's login, its settings and its
//! record of past sessions, so the sessions an account has had are read from
//! the same place the harness is pointed at.
//!
//! The window keeps the accounts, by name, in the settings of the machine
//! it runs on, and gives the core directories rather than names: a session
//! on a remote machine runs under directories on that machine, spelled with
//! `~` for its home. A harness the account names no directory for runs on
//! its own, its default directory under the home.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::adapter::{Description, CLAUDE_CODE_HARNESS, CLAUDE_CONFIG_VAR};

/// The directories of one account, by harness id, each as the window gives
/// it. A harness with no entry runs on its own directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Dirs(pub BTreeMap<String, String>);

impl Dirs {
    /// An account that names a directory for one harness alone.
    pub fn one(harness: &str, dir: &str) -> Self {
        Self(BTreeMap::from([(harness.to_string(), dir.to_string())]))
    }

    /// An account with a directory for each harness given.
    #[cfg(test)]
    pub(crate) fn each(given: &[(&str, &str)]) -> Self {
        Self(
            given
                .iter()
                .map(|(harness, dir)| (harness.to_string(), dir.to_string()))
                .collect(),
        )
    }

    /// The directory the account names for a harness, or none for its own.
    /// One left blank is none.
    pub fn of(&self, harness: &str) -> Option<&str> {
        self.0
            .get(harness)
            .map(String::as_str)
            .filter(|dir| !dir.trim().is_empty())
    }
}

/// A directory as the user wrote it, with `~` standing for the home.
pub fn expand(home: &Path, text: &str) -> PathBuf {
    let text = text.trim();
    if text == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        return home.join(rest);
    }
    PathBuf::from(text)
}

/// A path as the user would write it: under the home, with `~` standing
/// for the home. Windows names a folder in any case, so there the home is
/// matched whatever the case it is written in.
pub fn shown(home: &Path, path: &Path) -> String {
    let mut rest = path.components();
    for part in home.components() {
        match rest.next() {
            Some(own) if same_name(part.as_os_str(), own.as_os_str()) => {}
            _ => return path.display().to_string(),
        }
    }
    let rest = rest.as_path();
    if rest.as_os_str().is_empty() {
        "~".to_string()
    } else {
        format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
    }
}

fn same_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// The directory an agent process started with `env` runs with when no
/// account names one: the absolute value of `var` in that environment, `~`
/// standing for the home. An empty value is none, as the agents treat it. A
/// relative value is not one: the agent resolves it against its working
/// directory, and the workbench does not follow it there. Everything that
/// reads or writes an agent's own state asks here, so the app's environment,
/// which differs from a login shell's when it is launched from the Dock, is
/// never the one consulted.
fn launch_dir(home: &Path, env: &HashMap<String, String>, var: &str) -> Option<PathBuf> {
    env.get(var)
        .map(|dir| expand(home, dir))
        .filter(|dir| dir.is_absolute())
}

/// Where a harness keeps its configuration and its records: the account's
/// directory, else the one a process started with `env` runs with, as the
/// harness's directory variable names it, else its default directory under
/// the home. A harness that no variable moves is always in its default
/// directory, whatever an account names for it.
pub fn harness_dir(
    harness: &Description,
    home: &Path,
    dir: Option<&str>,
    env: &HashMap<String, String>,
) -> PathBuf {
    if !harness.takes_account_dir() {
        return home.join(harness.default_dir.as_ref());
    }
    match dir.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => expand(home, dir),
        None => launch_dir(home, env, &harness.dir_var)
            .unwrap_or_else(|| home.join(harness.default_dir.as_ref())),
    }
}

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

/// A harness's directory for its own account and for each account given,
/// each once.
pub fn harness_dirs(
    harness: &Description,
    home: &Path,
    accounts: &[Dirs],
    env: &HashMap<String, String>,
) -> Vec<PathBuf> {
    let mut dirs = vec![harness_dir(harness, home, None, env)];
    for account in accounts {
        let dir = harness_dir(harness, home, account.of(&harness.id), env);
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{CODEX_HARNESS, CODEX_HOME_VAR};

    fn claude_dir(home: &Path, dir: Option<&str>, env: &HashMap<String, String>) -> PathBuf {
        harness_dir(&CLAUDE_CODE_HARNESS, home, dir, env)
    }

    fn codex_home(home: &Path, dir: Option<&str>, env: &HashMap<String, String>) -> PathBuf {
        harness_dir(&CODEX_HARNESS, home, dir, env)
    }

    fn codex_homes(home: &Path, accounts: &[Dirs], env: &HashMap<String, String>) -> Vec<PathBuf> {
        harness_dirs(&CODEX_HARNESS, home, accounts, env)
    }

    #[test]
    fn a_tilde_stands_for_the_home() {
        let home = Path::new("/home/ada");
        assert_eq!(expand(home, "~"), PathBuf::from("/home/ada"));
        assert_eq!(expand(home, "~/.claude-work"), home.join(".claude-work"));
        assert_eq!(expand(home, " ~/.claude-work "), home.join(".claude-work"));
        assert_eq!(expand(home, "/srv/claude"), PathBuf::from("/srv/claude"));
        assert_eq!(expand(home, "~ada/x"), PathBuf::from("~ada/x"));
    }

    #[test]
    fn shows_a_path_under_the_home_from_a_tilde() {
        let home = Path::new("/home/ada");
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            shown(home, &home.join(".claude-work")),
            format!("~{sep}.claude-work")
        );
        assert_eq!(shown(home, home), "~");
        assert_eq!(shown(home, Path::new("/srv/claude")), "/srv/claude");
        assert_eq!(
            shown(home, Path::new("/home/adam/.claude")),
            "/home/adam/.claude"
        );
    }

    #[test]
    fn the_agents_own_directories_stand_in_for_a_missing_one() {
        let home = Path::new("/home/ada");
        let none = HashMap::new();
        assert_eq!(claude_dir(home, None, &none), home.join(".claude"));
        assert_eq!(claude_dir(home, Some(""), &none), home.join(".claude"));
        assert_eq!(
            claude_dir(home, Some("~/.claude-work"), &none),
            home.join(".claude-work")
        );
        assert_eq!(claude_json(home, None, &none), home.join(".claude.json"));
        assert_eq!(
            claude_json(home, Some("~/.claude-work"), &none),
            home.join(".claude-work").join(".claude.json")
        );
        assert_eq!(codex_home(home, None, &none), home.join(".codex"));
        assert_eq!(
            codex_home(home, Some("~/.codex-work"), &none),
            home.join(".codex-work")
        );
    }

    #[test]
    fn lists_each_state_file_once_with_the_agents_own_first() {
        let home = Path::new("/home/ada");
        let none = HashMap::new();
        let accounts = [
            Dirs::each(&[("claude-code", "~/.claude-work")]),
            Dirs::each(&[
                ("claude-code", "~/.claude-work"),
                ("codex", "~/.codex-work"),
            ]),
            Dirs::default(),
        ];
        assert_eq!(
            claude_jsons(home, &accounts, &none),
            vec![
                home.join(".claude.json"),
                home.join(".claude-work").join(".claude.json")
            ]
        );
        let homes = codex_homes(home, &accounts, &none);
        assert_eq!(homes.len(), 2);
        assert_eq!(homes[1], home.join(".codex-work"));
    }

    #[test]
    fn the_launch_environment_names_the_agents_own_directory() {
        // Absolute where the test runs: a path with no drive is relative on
        // Windows.
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let home = &Path::new(root).join("home").join("ada");
        let shell = Path::new(root).join("srv").join("shell-claude");
        let named = |dir: &str| HashMap::from([(CLAUDE_CONFIG_VAR.to_string(), dir.to_string())]);
        let env = named(&shell.to_string_lossy());
        assert_eq!(claude_dir(home, None, &env), shell);
        assert_eq!(claude_json(home, None, &env), shell.join(".claude.json"));
        let tilde = named("~/.claude-shell");
        assert_eq!(claude_dir(home, None, &tilde), home.join(".claude-shell"));

        // An empty or relative value is no directory at all.
        for unset in [named(""), named("relative")] {
            assert_eq!(claude_dir(home, None, &unset), home.join(".claude"));
            assert_eq!(claude_json(home, None, &unset), home.join(".claude.json"));
        }

        // An account's directory wins over the environment's.
        assert_eq!(
            claude_json(home, Some("~/.claude-work"), &env),
            home.join(".claude-work").join(".claude.json")
        );
        let accounts = [Dirs::each(&[("claude-code", "~/.claude-work")])];
        assert_eq!(
            claude_jsons(home, &accounts, &env),
            vec![
                shell.join(".claude.json"),
                home.join(".claude-work").join(".claude.json")
            ]
        );
    }

    #[test]
    fn the_launch_environment_names_codexs_home() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let home = &Path::new(root).join("home").join("ada");
        let shell = Path::new(root).join("srv").join("shell-codex");
        let named = |dir: &str| HashMap::from([(CODEX_HOME_VAR.to_string(), dir.to_string())]);
        let env = named(&shell.to_string_lossy());
        assert_eq!(codex_home(home, None, &env), shell);
        assert_eq!(codex_home(home, Some(""), &env), shell);
        let tilde = named("~/.codex-shell");
        assert_eq!(codex_home(home, None, &tilde), home.join(".codex-shell"));

        // An empty or relative value is no home at all.
        for unset in [named(""), named("relative")] {
            assert_eq!(codex_home(home, None, &unset), home.join(".codex"));
        }

        // An account's home wins over the environment's.
        assert_eq!(
            codex_home(home, Some("~/.codex-work"), &env),
            home.join(".codex-work")
        );
        let accounts = [Dirs::each(&[("codex", "~/.codex-work")])];
        assert_eq!(
            codex_homes(home, &accounts, &env),
            vec![shell, home.join(".codex-work")]
        );
    }

    /// An account names a directory for a harness by its id; one it names
    /// none for, or a blank one, is the harness's own. On the wire it is
    /// the map by id alone.
    #[test]
    fn an_account_names_a_directory_by_harness_id() {
        let account = Dirs::each(&[("claude-code", "~/.claude-work"), ("third", "  ")]);
        assert_eq!(account.of("claude-code"), Some("~/.claude-work"));
        assert_eq!(account.of("third"), None);
        assert_eq!(account.of("codex"), None);
        assert_eq!(Dirs::one("codex", "~/x"), Dirs::each(&[("codex", "~/x")]));
        let wire = serde_json::json!({ "claude-code": "~/.claude-work", "third": "  " });
        assert_eq!(serde_json::to_value(&account).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Dirs>(wire).unwrap(), account);
    }

    /// Nothing but the home moves Antigravity CLI's folder, so an account
    /// that names a directory for it, as a hand-edited file may, still has
    /// it in its own, and so does an environment that sets a variable.
    #[test]
    fn a_harness_no_variable_moves_is_always_in_its_own_directory() {
        let home = Path::new("/home/ada");
        let harness = &crate::antigravity::ANTIGRAVITY_HARNESS;
        assert!(!harness.takes_account_dir());
        assert!(CLAUDE_CODE_HARNESS.takes_account_dir() && CODEX_HARNESS.takes_account_dir());
        let env = HashMap::from([(String::new(), "/elsewhere".to_string())]);
        let own = home.join(".gemini");
        assert_eq!(harness_dir(harness, home, None, &env), own);
        assert_eq!(harness_dir(harness, home, Some("~/.agy-work"), &env), own);
        let accounts = [Dirs::each(&[("antigravity", "~/.agy-work")])];
        assert_eq!(harness_dirs(harness, home, &accounts, &env), vec![own]);
    }
}
