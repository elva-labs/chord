//! The daemon the app keeps on this machine for its hooks and its agents'
//! tools, copied from the build the app carries.

use std::path::{Path, PathBuf};
use std::process::Command;

const DAEMON_NAME: &str = "chord-remote";

/// Where the bundle keeps the daemon's build, in a folder named for the
/// machine it runs on, inside the app's resource folder. The bundle keeps
/// the path its configuration names it by.
const BUNDLED_DAEMONS: &str = "resources/remote";

/// This app's daemon build, when there is one: named outright for a
/// developer, or bundled with the app.
fn daemon_build(target: &str, resources: Option<&Path>) -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("CHORD_REMOTE_BIN") {
        let named = PathBuf::from(named);
        if named.is_file() {
            return Some(named);
        }
    }
    let bundled = resources.map(|dir| dir.join(BUNDLED_DAEMONS).join(target).join(DAEMON_NAME));
    if let Some(bundled) = bundled.filter(|path| path.is_file()) {
        return Some(bundled);
    }
    // A development run carries no bundle; the daemon is built beside the
    // app.
    let beside = std::env::current_exe().ok()?.parent()?.join(DAEMON_NAME);
    beside.is_file().then_some(beside)
}

/// The daemon's build for this machine in the app's resource folder, where
/// the bundle carries one.
#[cfg(target_os = "linux")]
pub fn bundled(resources: &Path) -> Option<PathBuf> {
    let path = resources
        .join(BUNDLED_DAEMONS)
        .join(daemon_target()?)
        .join(DAEMON_NAME);
    path.is_file().then_some(path)
}

/// The name the release gives the daemon's build for this machine, or none
/// where there is no such build.
fn daemon_target() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("macos", "aarch64") => "darwin-aarch64",
        _ => return None,
    })
}

/// Puts this app's own daemon build where the hooks and the agents look
/// for it on this machine, when it is missing or another version. A
/// machine kind with no build, Windows today, gets nothing and the hooks
/// go in without the server.
pub fn ensure_local_daemon(home: &Path, resources: Option<&Path>) -> Result<(), String> {
    let Some(target) = daemon_target() else {
        return Ok(());
    };
    let Some(source) = daemon_build(target, resources) else {
        return Ok(());
    };
    let destination = chord_core::hook::daemon_path(home);
    let current = Command::new(&destination)
        .arg("version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
    if current.as_deref() == Some(env!("CARGO_PKG_VERSION")) {
        return Ok(());
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not create {parent:?}: {e}"))?;
    }
    let staged = destination.with_extension("new");
    // Copied by a process of its own, so no session this app starts
    // meanwhile can hold the daemon open for writing as a hook starts it.
    chord_core::executable::copy(&source, &staged)
        .map_err(|e| format!("could not copy the daemon to {}: {e}", staged.display()))?;
    std::fs::rename(&staged, &destination)
        .map_err(|e| format!("could not put the daemon at {}: {e}", destination.display()))?;
    Ok(())
}

/// Whether this app's daemon build is known to be in place on this machine.
/// Asking costs a subprocess, so a first answer stands until something says
/// the daemon may have changed: an install, or a call that failed.
#[derive(Default)]
pub struct LocalDaemon {
    checked: std::sync::Mutex<bool>,
}

impl LocalDaemon {
    /// Runs `check` unless the daemon was already found in place. Callers
    /// that arrive while it runs wait for its answer rather than asking
    /// again. A check that fails is asked again next time.
    pub fn ensure(&self, check: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        if *checked {
            return Ok(());
        }
        let result = check();
        *checked = result.is_ok();
        result
    }

    /// Runs `check` whether or not the daemon was found in place, for an
    /// install, which is what puts it there.
    pub fn ensure_again(&self, check: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        let result = check();
        *checked = result.is_ok();
        result
    }

    /// Something went wrong: the next `ensure` asks again.
    pub fn forget(&self) {
        *self.checked.lock().unwrap_or_else(|e| e.into_inner()) = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chord_core::scratch::Scratch;
    use std::cell::Cell;

    // The check is a subprocess; thirty projects asking is one.
    #[test]
    fn the_local_daemon_is_asked_after_once_however_many_projects_ask() {
        let daemon = LocalDaemon::default();
        let asked = Cell::new(0);
        for _ in 0..30 {
            daemon
                .ensure(|| {
                    asked.set(asked.get() + 1);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn an_install_a_failure_or_a_forgetting_asks_again() {
        let daemon = LocalDaemon::default();
        let asked = Cell::new(0);
        let count = || {
            asked.set(asked.get() + 1);
            Ok(())
        };
        daemon.ensure(count).unwrap();
        daemon.ensure_again(count).unwrap();
        assert_eq!(asked.get(), 2);
        daemon.ensure(count).unwrap();
        assert_eq!(asked.get(), 2);

        daemon.forget();
        daemon.ensure(count).unwrap();
        assert_eq!(asked.get(), 3);

        let failing = DaemonFailure::default();
        let daemon = LocalDaemon::default();
        assert!(daemon.ensure(|| failing.run()).is_err());
        assert!(daemon.ensure(|| failing.run()).is_ok());
        daemon.ensure(|| failing.run()).unwrap();
        assert_eq!(failing.runs.get(), 2);
    }

    /// Fails the first time it is run and works after.
    #[derive(Default)]
    struct DaemonFailure {
        runs: Cell<usize>,
    }

    impl DaemonFailure {
        fn run(&self) -> Result<(), String> {
            self.runs.set(self.runs.get() + 1);
            if self.runs.get() == 1 {
                Err("could not copy the daemon".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn the_build_the_bundle_carries_for_this_machine_is_found() {
        let dir = Scratch::new("local-daemon-build");
        let folder = dir.join(BUNDLED_DAEMONS).join("linux-x86_64");
        std::fs::create_dir_all(&folder).unwrap();
        let bundled = folder.join(DAEMON_NAME);
        std::fs::write(&bundled, "").unwrap();
        assert_eq!(daemon_build("linux-x86_64", Some(&dir)), Some(bundled));
    }

    #[test]
    fn looks_for_the_daemons_where_the_bundle_puts_them() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let resources = config["bundle"]["resources"].as_array().unwrap();
        assert!(resources
            .iter()
            .any(|glob| glob.as_str() == Some(&format!("{BUNDLED_DAEMONS}/*/*"))));
    }
}
