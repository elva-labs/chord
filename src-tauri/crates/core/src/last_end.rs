//! The run of the app that last ended in order, and whether it ended for an
//! update.
//!
//! A quit, the window's close and the system's own way of ending the app
//! are ends the app hears of, and it writes its run here as each begins. A
//! crash or a kill writes nothing. An end is for an update where a newer
//! version of the app is in place of the running one on the disk by then,
//! as a package manager leaves it: the next start is on that version. So
//! the next start can tell the turns an update cut, which go on by
//! themselves, from those any other end cut, which wait for the user.
//!
//! Kept in `last-end.json` under Chord's home. A version that does not
//! know the file leaves it, and a run it names is then no longer the last
//! one, which reads as a run that did not end in order.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file's name under Chord's home directory.
pub const FILE: &str = "last-end.json";

/// A run of the app that ended in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    pub run: String,
    /// It ended for an update. A file that does not say reads as not.
    #[serde(default)]
    pub update: bool,
}

fn path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(FILE)
}

/// Writes how a run of the app ends, through a file beside the one kept
/// that is renamed into place.
pub fn ended(home: &Path, end: &Ended) -> Result<(), String> {
    let file = path(home);
    let dir = crate::home::dir(home);
    let text = serde_json::to_string(end).map_err(|e| e.to_string())?;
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
pub fn last(home: &Path) -> Option<Ended> {
    let text = std::fs::read_to_string(path(home)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether the version `disk` of the app, as found on the disk, is an
/// update of the version `running`. One that is missing or cannot be read
/// is none.
pub fn updates(running: &str, disk: Option<&str>) -> bool {
    disk.is_some_and(|disk| crate::version::precedes(running, disk))
}

/// The version of the macOS bundle the program at `exe` is in, as its
/// `Info.plist` says now, which is not the running version once another
/// bundle was put in its place.
pub fn bundle_version(exe: &Path) -> Option<String> {
    let contents = exe.parent()?.parent()?;
    let text = std::fs::read_to_string(contents.join("Info.plist")).ok()?;
    let (_, after) = text.split_once("<key>CFBundleShortVersionString</key>")?;
    let (version, _) = after
        .trim_start()
        .strip_prefix("<string>")?
        .split_once("</string>")?;
    let version = version.trim();
    (!version.is_empty()).then(|| version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn end(run: &str, update: bool) -> Ended {
        Ended {
            run: run.into(),
            update,
        }
    }

    #[test]
    fn says_the_run_that_last_ended_in_order_and_whether_for_an_update() {
        let home = Scratch::new("last-end");
        assert_eq!(last(&home), None, "no run has ended yet");
        ended(&home, &end("run-1", true)).unwrap();
        assert_eq!(last(&home), Some(end("run-1", true)));
        ended(&home, &end("run-2", false)).unwrap();
        ended(&home, &end("run-2", false)).unwrap();
        assert_eq!(last(&home), Some(end("run-2", false)));
    }

    #[test]
    fn a_file_it_cannot_read_names_no_run_and_one_that_does_not_say_is_no_update() {
        let home = Scratch::new("last-end-torn");
        ended(&home, &end("run-1", true)).unwrap();
        std::fs::write(path(&home), "{\"run\":").unwrap();
        assert_eq!(last(&home), None);
        std::fs::write(path(&home), "{\"run\":\"run-3\",\"later\":true}").unwrap();
        assert_eq!(last(&home), Some(end("run-3", false)));
    }

    #[test]
    fn only_a_newer_version_on_the_disk_is_an_update() {
        assert!(updates("1.0.0-beta.9", Some("1.0.0-beta.10")));
        assert!(updates("1.0.0-beta.26", Some("1.0.0")));
        assert!(!updates("1.0.0", Some("1.0.0")));
        assert!(!updates("1.0.0", Some("1.0.0-beta.26")));
        assert!(!updates("1.0.0", Some("not a version")));
        assert!(!updates("1.0.0", None));
    }

    #[test]
    fn reads_the_version_of_the_bundle_in_place_now() {
        let dir = Scratch::new("last-end-bundle");
        let contents = dir.join("Chord.app").join("Contents");
        let exe = contents.join("MacOS").join("chord");
        assert_eq!(bundle_version(&exe), None, "no bundle there");
        std::fs::create_dir_all(&contents).unwrap();
        let says = |version: &str| {
            let text = format!(
                "<plist version=\"1.0\">\n<dict>\n  <key>CFBundleName</key>\n  <string>Chord</string>\n  <key>CFBundleShortVersionString</key>\n  <string>{version}</string>\n  <key>CFBundleVersion</key>\n  <string>7</string>\n</dict>\n</plist>\n"
            );
            std::fs::write(contents.join("Info.plist"), text).unwrap();
        };
        says("1.0.0-beta.26");
        assert_eq!(bundle_version(&exe).as_deref(), Some("1.0.0-beta.26"));
        says("1.0.0-beta.27");
        assert_eq!(bundle_version(&exe).as_deref(), Some("1.0.0-beta.27"));
        says("");
        assert_eq!(bundle_version(&exe), None);
        std::fs::write(contents.join("Info.plist"), "bplist00").unwrap();
        assert_eq!(bundle_version(&exe), None);
    }
}
