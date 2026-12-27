//! Scratch folders for tests: one under the system temp folder per call,
//! named so that no other test, test binary or run on the machine can share
//! it, and removed again when the value is dropped.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};

/// What a test isolates beyond the variables that name a repository, which
/// the core's own list holds: the config an identity and a caller's settings
/// come from, and the directory Claude Code keeps its state in, which a
/// developer's terminal may name. A test run from inside a git command (a
/// rebase `--exec`, a hook, a bisect) inherits them, and git would then act on the caller's repository.
/// Also the variables the workbench names a session's token, role and view
/// by: a test run from inside a session the workbench runs inherits them,
/// and the tool server would then speak as it does to that session.
const ALSO_ISOLATED: &[&str] = &[
    "GIT_CONFIG",
    "GIT_CONFIG_COUNT",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_DATE",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_COMMITTER_DATE",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    crate::adapter::SESSION_VAR,
    crate::adapter::ROLE_VAR,
    crate::adapter::VIEW_VAR,
    crate::adapter::WAKE_VAR,
    crate::adapter::USER_HOME_VAR,
];

fn is_isolated(name: &str) -> bool {
    crate::git::REPOSITORY_VARIABLES.contains(&name)
        || ALSO_ISOLATED.contains(&name)
        || name.starts_with("GIT_CONFIG_KEY_")
        || name.starts_with("GIT_CONFIG_VALUE_")
}

static ISOLATE: Once = Once::new();

/// The home this process's tests run in, while it runs.
static HOME: OnceLock<PathBuf> = OnceLock::new();

/// Whether this run is one of the checks against the user's own agents,
/// logins and containers, which are found in the user's home: the ignored
/// tests, run by asking for them alone, and the login through a real sshd.
pub(crate) fn runs_the_users_own() -> bool {
    std::env::args_os().any(|arg| arg == "--ignored")
        || std::env::var_os("CHORD_REAL_SSH").is_some()
}

/// Gives this process, and what it starts, a home of its own under the temp
/// folder, removed again as the process ends.
fn own_home() {
    let home = HOME.get_or_init(|| {
        std::env::temp_dir().join(format!("chord-test-{}", uuid::Uuid::new_v4().simple()))
    });
    std::fs::create_dir_all(home).unwrap();
    std::env::set_var(crate::adapter::HOME_VAR, home);
    #[cfg(unix)]
    {
        extern "C" fn remove() {
            if let Some(home) = HOME.get() {
                let _ = std::fs::remove_dir_all(home);
            }
        }
        // SAFETY: the handler takes nothing and unwinds nowhere, and what it
        // reads is never freed.
        unsafe { libc::atexit(remove) };
    }
}

/// Cuts every git this process starts off from the caller's repository and
/// config, every shell off from the developer's own, every `chord-remote`
/// off from the system keychain, and the process off from the developer's
/// home. It runs once, before the first scratch folder or test core is made
/// and before the environment is first read, so any test that runs git,
/// reads the environment, starts a shell or makes a core in no home it
/// names has had it done.
/// Discovery cannot climb out of the temp folder, where every scratch folder
/// lives.
///
/// The home matters most: a core made with no home named takes this
/// process's, and the stores it opens there gain the tables of the code
/// under test, which on a developer's machine would be the Chord they work
/// in. Only a run that asks for the checks against the user's own agents
/// keeps the user's home.
///
/// With no `SHELL`, the core asks no login shell for the environment and
/// takes this process's own, and on Unix the shell it starts for a terminal
/// is the system's `sh`, which reads no startup file while `ENV` names none.
///
/// The environment is read once for the whole process, so this has to come
/// before the first core: a test makes its core after a scratch folder or
/// through a helper that calls this, never bare.
pub fn isolate() {
    ISOLATE.call_once(|| {
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy();
            if is_isolated(&name) {
                std::env::remove_var(&*name);
            }
        }
        let nothing = if cfg!(windows) { "NUL" } else { "/dev/null" };
        std::env::set_var("GIT_CONFIG_GLOBAL", nothing);
        std::env::set_var("GIT_CONFIG_SYSTEM", nothing);
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("GIT_CEILING_DIRECTORIES", std::env::temp_dir());
        std::env::remove_var("SHELL");
        std::env::remove_var("ENV");
        std::env::set_var(crate::account_store::keychain::FILES_ONLY_VAR, "1");
        if !runs_the_users_own() {
            own_home();
        }
    });
}

/// Panics where a test would open one of Chord's own stores in `dir` outside
/// the temp folder. Even a run that keeps the user's home, as the checks
/// against the user's own agents do, never opens the stores of the Chord the
/// user works in, which the code under test would give its own schema.
pub fn own_store(dir: &Path) {
    assert!(
        dir.starts_with(std::env::temp_dir()),
        "a test opened a store of Chord's outside the temp folder: {}",
        dir.display()
    );
}

/// A folder of the caller's own. Dropping it removes the folder and whatever
/// is in it.
#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    /// A new, empty folder. `label` says what it is for and shows up in its
    /// name.
    pub fn new(label: &str) -> Scratch {
        let scratch = Scratch::absent(label);
        std::fs::create_dir_all(&scratch.0).unwrap();
        scratch
    }

    /// A name under the temp folder where nothing exists yet, for tests that
    /// look at a path that is not there or make it themselves.
    pub fn absent(label: &str) -> Scratch {
        isolate();
        let label: String = label
            .trim_start_matches("workbench-")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        Scratch(std::env::temp_dir().join(format!(
            "workbench-{label}-{}",
            uuid::Uuid::new_v4().simple()
        )))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variable_the_core_clears_is_isolated_in_tests() {
        for name in crate::git::REPOSITORY_VARIABLES {
            assert!(is_isolated(name), "{name}");
        }
        for name in ["GIT_CONFIG_KEY_0", "GIT_CONFIG_VALUE_3", "GIT_AUTHOR_NAME"] {
            assert!(is_isolated(name), "{name}");
        }
        assert!(!is_isolated("GIT_SSH_COMMAND"));
        assert!(!is_isolated("PATH"));
    }

    #[test]
    fn a_core_made_in_no_home_named_is_in_one_of_this_runs_own() {
        let home = crate::api::home_directory().unwrap();
        if runs_the_users_own() {
            return;
        }
        assert!(home.starts_with(std::env::temp_dir()), "{}", home.display());
        assert!(crate::run::folder(&home).starts_with(HOME.get().unwrap()));
        // What a test starts is in it too.
        assert_eq!(
            std::env::var_os(crate::adapter::HOME_VAR),
            Some(home.clone().into_os_string())
        );
        assert!(std::env::var_os(crate::adapter::USER_HOME_VAR).is_none());
    }

    #[test]
    fn a_chord_remote_a_test_starts_never_asks_the_system_keychain() {
        isolate();
        assert!(crate::account_store::keychain::files_only());
    }

    #[test]
    #[should_panic(expected = "outside the temp folder")]
    fn no_test_opens_the_run_store_of_a_home_outside_the_temp_folder() {
        let _ = crate::run::Runs::open(Path::new("/chord-no-such-home"));
    }

    #[test]
    #[should_panic(expected = "outside the temp folder")]
    fn no_test_opens_the_notes_of_a_home_outside_the_temp_folder() {
        let _ = crate::notes::Notes::open(Path::new("/chord-no-such-home"));
    }
}
