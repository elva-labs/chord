//! The run of the app that last ended in order.
//!
//! A quit, the window's close and the system's own way of ending the app
//! are ends the app hears of, and it writes its run here as each begins. A
//! crash or a kill writes nothing. So the next start can tell a run that
//! was ended from one that stopped unexpectedly: a turn cut by an end in
//! order goes on by itself where the app came back on a newer version,
//! and one cut otherwise waits for the user.
//!
//! Kept in `last-end.json` under Chord's home. A version that does not
//! know the file leaves it, and a run it names is then no longer the last
//! one, which reads as a run that did not end in order.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file's name under Chord's home directory.
pub const FILE: &str = "last-end.json";

#[derive(Serialize, Deserialize)]
struct Ended {
    run: String,
}

fn path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(FILE)
}

/// Writes that the app's run `run` ends in order, through a file beside
/// the one kept that is renamed into place.
pub fn ended(home: &Path, run: &str) -> Result<(), String> {
    let file = path(home);
    let dir = crate::home::dir(home);
    let text = serde_json::to_string(&Ended { run: run.into() }).map_err(|e| e.to_string())?;
    let beside = dir.join(format!("{FILE}.{}.tmp", std::process::id()));
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(&beside, text))
        .and_then(|()| std::fs::rename(&beside, &file))
        .map_err(|e| {
            let _ = std::fs::remove_file(&beside);
            format!("could not write {}: {e}", file.display())
        })
}

/// The run that last ended in order, where one is known.
pub fn last(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path(home)).ok()?;
    Some(serde_json::from_str::<Ended>(&text).ok()?.run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn says_the_run_that_last_ended_in_order() {
        let home = Scratch::new("last-end");
        assert_eq!(last(&home), None, "no run has ended yet");
        ended(&home, "run-1").unwrap();
        assert_eq!(last(&home).as_deref(), Some("run-1"));
        ended(&home, "run-2").unwrap();
        ended(&home, "run-2").unwrap();
        assert_eq!(last(&home).as_deref(), Some("run-2"));
    }

    #[test]
    fn a_file_it_cannot_read_names_no_run() {
        let home = Scratch::new("last-end-torn");
        ended(&home, "run-1").unwrap();
        std::fs::write(path(&home), "{\"run\":").unwrap();
        assert_eq!(last(&home), None);
        std::fs::write(path(&home), "{\"run\":\"run-3\",\"later\":true}").unwrap();
        assert_eq!(last(&home).as_deref(), Some("run-3"));
    }
}
