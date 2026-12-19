//! One running copy of the app on macOS.
//!
//! WebKit names the folder it keeps the window's storage in by the bundle's
//! identifier, and two processes that write one storage at the same time
//! can break it: WebKit goes on answering the first one's window that its
//! writes are kept, and drops every one of them until that process ends,
//! also once the other is gone. What is then on the disk is what the other
//! copy wrote, so the next start brings back its sessions. The second copy
//! would also resume the sessions that run in the first.
//!
//! `open`, Finder and the Dock go to the running app, but running the
//! program inside the bundle starts another, whatever its arguments, as
//! does `open -n`. So a copy ends before it opens anything while another
//! with its identifier runs, of whatever version. On Linux and Windows the
//! single instance plugin does this; see the launch module.
//!
//! A program outside a bundle, as `tauri dev` runs, has no identifier and
//! a storage of its own, and is let through.

use std::time::{Duration, Instant};

/// How long the other copy is given to go, as one that restarts the app
/// starts the next before it has ended.
const PATIENCE: Duration = Duration::from_secs(5);
const BETWEEN: Duration = Duration::from_millis(100);

/// Whether another copy of this app is running, and still is after
/// [`PATIENCE`].
pub fn another_runs() -> bool {
    stays(PATIENCE, another)
}

/// Whether `running` goes on saying so for all of `patience`.
fn stays(patience: Duration, mut running: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while running() {
        if started.elapsed() >= patience {
            return true;
        }
        std::thread::sleep(BETWEEN);
    }
    false
}

fn another() -> bool {
    use objc2_app_kit::NSRunningApplication;
    let Some(identifier) = objc2_foundation::NSBundle::mainBundle().bundleIdentifier() else {
        return false;
    };
    let own = std::process::id();
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier)
        .iter()
        .any(|app| u32::try_from(app.processIdentifier()).is_ok_and(|pid| pid != own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_goes_on_running_keeps_this_one_out() {
        assert!(stays(Duration::ZERO, || true));
    }

    #[test]
    fn a_copy_that_ends_meanwhile_lets_this_one_start() {
        let mut asked = 0;
        assert!(!stays(Duration::from_secs(60), || {
            asked += 1;
            asked < 3
        }));
        assert_eq!(asked, 3);
    }

    #[test]
    fn a_program_outside_a_bundle_is_let_through() {
        assert!(!another());
    }
}
