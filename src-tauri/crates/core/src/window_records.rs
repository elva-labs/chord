//! What the app's window remembers that grows with the user's sessions: the
//! copies it keeps of session names and tokens, what each caller started,
//! what was presented. The web view limits what a page may store itself to
//! a few MiB, so these are kept in a database of the core's.
//!
//! A record is a text under the window's own key. The core does not read
//! what is in one. A key taken away keeps its row with no text.
//!
//! A record the window moves here out of its own storage names the text it
//! took in, by a digest the window makes. Both are written in one
//! transaction, so a start that still finds that text in the window's
//! storage knows it was taken in, whatever was written here since.
//!
//! The window sends what changed without waiting for the write before when
//! it is about to go, so writes can arrive out of turn. Each names the run
//! of the window it is from and its turn in it, and a record is never
//! replaced by an earlier turn of the same run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

/// The database's name under Chord's home directory.
pub const FILE: &str = "window.db";

/// One record as it is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Absent for a key the window took away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The digest of the text last taken in from the window's own storage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<String>,
}

/// The records one write changes, all of them or none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    pub run: String,
    pub turn: i64,
    pub records: BTreeMap<String, Record>,
}

pub struct WindowRecords {
    file: PathBuf,
    /// One read or write at a time, so a window that reloads reads what the
    /// page before it had sent.
    using: Mutex<()>,
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("{}: {error}", crate::stores::WINDOW.failed)
}

impl WindowRecords {
    pub fn new(home: &Path) -> Self {
        Self {
            file: crate::home::dir(home).join(FILE),
            using: Mutex::new(()),
        }
    }

    fn open(&self) -> Result<rusqlite::Connection, String> {
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        // The records hold session tokens.
        crate::stores::make_own(&self.file).map_err(failed)?;
        crate::stores::WINDOW.open(&self.file)
    }

    pub fn read(&self) -> Result<BTreeMap<String, Record>, String> {
        let _using = self.using.lock().unwrap_or_else(|e| e.into_inner());
        let conn = self.open()?;
        let mut statement = conn
            .prepare("SELECT key, text, taken FROM records")
            .map_err(failed)?;
        let records = statement
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    Record {
                        text: row.get(1)?,
                        taken: row.get(2)?,
                    },
                ))
            })
            .map_err(failed)?
            .collect::<rusqlite::Result<_>>()
            .map_err(failed)?;
        Ok(records)
    }

    /// Answers once the records are on disk.
    pub fn write(&self, write: &Write) -> Result<(), String> {
        let _using = self.using.lock().unwrap_or_else(|e| e.into_inner());
        let conn = self.open()?;
        let takes = write.records.values().any(|record| record.taken.is_some());
        // The window removes its own copy of what was taken in, so that
        // write has to outlast a power cut. macOS leaves an ordinary sync
        // in the drive's cache.
        conn.execute_batch(if takes {
            "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON;"
        } else {
            "PRAGMA synchronous=FULL;"
        })
        .map_err(failed)?;
        let change =
            Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).map_err(failed)?;
        for (key, record) in &write.records {
            change
                .execute(
                    "INSERT INTO records(key, text, taken, run, turn) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(key) DO UPDATE SET text = excluded.text,
                         taken = COALESCE(excluded.taken, records.taken),
                         run = excluded.run, turn = excluded.turn
                     WHERE records.run <> excluded.run OR records.turn <= excluded.turn",
                    params![key, record.text, record.taken, write.run, write.turn],
                )
                .map_err(failed)?;
        }
        change.commit().map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn text(text: &str) -> Record {
        Record {
            text: Some(text.to_owned()),
            taken: None,
        }
    }

    fn write(run: &str, turn: i64, records: &[(&str, Record)]) -> Write {
        Write {
            run: run.to_owned(),
            turn,
            records: records
                .iter()
                .map(|(key, record)| (key.to_string(), record.clone()))
                .collect(),
        }
    }

    #[test]
    fn what_is_written_is_read_by_the_next_run() {
        let home = Scratch::new("window-records");
        let kept = WindowRecords::new(home.path());
        assert_eq!(kept.read().unwrap(), BTreeMap::new());
        kept.write(&write("a", 1, &[("x", text("1")), ("y", text("é"))]))
            .unwrap();
        let gone = Record {
            text: None,
            taken: None,
        };
        kept.write(&write("a", 2, &[("x", gone.clone())])).unwrap();
        let read = WindowRecords::new(home.path()).read().unwrap();
        assert_eq!(read["x"], gone);
        assert_eq!(read["y"], text("é"));
    }

    #[test]
    fn a_write_that_arrives_late_replaces_nothing_newer_of_its_run() {
        let home = Scratch::new("window-records-turns");
        let kept = WindowRecords::new(home.path());
        kept.write(&write("a", 7, &[("x", text("new"))])).unwrap();
        kept.write(&write("a", 6, &[("x", text("old")), ("y", text("only"))]))
            .unwrap();
        let read = kept.read().unwrap();
        assert_eq!((&read["x"], &read["y"]), (&text("new"), &text("only")));
        // Another run counts its turns from the start.
        kept.write(&write("b", 1, &[("x", text("next"))])).unwrap();
        assert_eq!(kept.read().unwrap()["x"], text("next"));
    }

    #[test]
    fn what_was_taken_in_stays_named_through_later_writes() {
        let home = Scratch::new("window-records-taken");
        let kept = WindowRecords::new(home.path());
        let taken = Record {
            text: Some("moved".into()),
            taken: Some("digest".into()),
        };
        kept.write(&write("a", 1, &[("x", taken)])).unwrap();
        kept.write(&write("a", 2, &[("x", text("later"))])).unwrap();
        assert_eq!(
            kept.read().unwrap()["x"],
            Record {
                text: Some("later".into()),
                taken: Some("digest".into()),
            }
        );
    }

    #[test]
    fn a_store_that_cannot_be_opened_says_so_and_is_left_alone() {
        let home = Scratch::new("window-records-broken");
        let kept = WindowRecords::new(home.path());
        let file = crate::home::dir(home.path()).join(FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "not a database, whatever its name says").unwrap();
        assert!(kept.read().is_err());
        assert!(kept.write(&write("a", 1, &[("x", text("1"))])).is_err());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "not a database, whatever its name says"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_records_are_the_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let home = Scratch::new("window-records-mode");
        let kept = WindowRecords::new(home.path());
        kept.write(&write("a", 1, &[("x", text("1"))])).unwrap();
        let mode = std::fs::metadata(crate::home::dir(home.path()).join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
