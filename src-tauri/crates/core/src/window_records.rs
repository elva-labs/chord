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
//!
//! A file that is damaged is set aside beside the new one that is begun, and
//! the window is told its name. A file that cannot be read for any other
//! reason, such as another program holding it, is left as it is.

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

/// What a read finds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Read {
    pub records: BTreeMap<String, Record>,
    /// The name a damaged file was set aside under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_aside: Option<String>,
}

pub struct WindowRecords {
    file: PathBuf,
    /// The damaged file set aside, told with each read until the window
    /// has written, since an answer can come too late to be heard.
    set_aside: Mutex<Option<String>>,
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
            set_aside: Mutex::new(None),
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

    /// The records, from a new file where the one there was damaged.
    pub fn read(&self) -> Result<Read, String> {
        let _using = self.using.lock().unwrap_or_else(|e| e.into_inner());
        let mut set_aside = self.set_aside.lock().unwrap_or_else(|e| e.into_inner());
        let records = match self.records() {
            Err(_) if damaged(&self.file) => {
                *set_aside = Some(put_aside(&self.file).map_err(failed)?);
                self.records()?
            }
            read => read?,
        };
        Ok(Read {
            records,
            set_aside: set_aside.clone(),
        })
    }

    fn records(&self) -> Result<BTreeMap<String, Record>, String> {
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
        change.commit().map_err(failed)?;
        *self.set_aside.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

/// Whether the file holds no sound database. One that is busy, or cannot be
/// opened or read by the system, is not said to be damaged.
fn damaged(file: &Path) -> bool {
    let check = || -> rusqlite::Result<bool> {
        let conn = rusqlite::Connection::open_with_flags(
            file,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        conn.busy_timeout(crate::stores::BUSY)?;
        let said: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        Ok(said != "ok")
    };
    check().unwrap_or_else(|error| {
        matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
        )
    })
}

/// Moves a damaged file out of the way, and answers its new name. What
/// SQLite keeps beside it goes first, so none of it is ever taken for the
/// new file's.
fn put_aside(file: &Path) -> std::io::Result<String> {
    let folder = file.parent().unwrap_or(Path::new(""));
    let at = crate::notes::now();
    let name = (0..)
        .map(|n: u32| match n {
            0 => format!("window.damaged-{at}.db"),
            n => format!("window.damaged-{at}-{n}.db"),
        })
        .find(|name| !folder.join(name).exists())
        .unwrap_or_default();
    for beside in ["-wal", "-shm", ""] {
        let from = folder.join(format!("{FILE}{beside}"));
        match std::fs::rename(from, folder.join(format!("{name}{beside}"))) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !beside.is_empty() => {}
            moved => moved?,
        }
    }
    Ok(name)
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
        assert_eq!(kept.read().unwrap(), Read::default());
        kept.write(&write("a", 1, &[("x", text("1")), ("y", text("é"))]))
            .unwrap();
        let gone = Record {
            text: None,
            taken: None,
        };
        kept.write(&write("a", 2, &[("x", gone.clone())])).unwrap();
        let read = WindowRecords::new(home.path()).read().unwrap().records;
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
        let read = kept.read().unwrap().records;
        assert_eq!((&read["x"], &read["y"]), (&text("new"), &text("only")));
        // Another run counts its turns from the start.
        kept.write(&write("b", 1, &[("x", text("next"))])).unwrap();
        assert_eq!(kept.read().unwrap().records["x"], text("next"));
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
            kept.read().unwrap().records["x"],
            Record {
                text: Some("later".into()),
                taken: Some("digest".into()),
            }
        );
    }

    #[test]
    fn a_damaged_file_is_set_aside_as_it_was_and_a_new_one_begun() {
        // Not a database at all, and one whose pages are overwritten.
        for cut in [false, true] {
            let home = Scratch::new("window-records-broken");
            let folder = crate::home::dir(home.path());
            let file = folder.join(FILE);
            let kept = WindowRecords::new(home.path());
            std::fs::create_dir_all(&folder).unwrap();
            if cut {
                let long = text(&"long ".repeat(20_000));
                kept.write(&write("a", 1, &[("x", long)])).unwrap();
                let mut held = std::fs::read(&file).unwrap();
                assert!(held.len() > 50_000, "the write is in the file itself");
                held[4096..].fill(0xa5);
                std::fs::write(&file, held).unwrap();
            } else {
                std::fs::write(&file, "not a database, whatever its name says").unwrap();
            }
            let was = std::fs::read(&file).unwrap();
            let read = kept.read().unwrap();
            assert_eq!(read.records, BTreeMap::new());
            let name = read.set_aside.clone().unwrap();
            assert!(name.starts_with("window.damaged-"), "{name}");
            assert_eq!(std::fs::read(folder.join(&name)).unwrap(), was);
            // Told until the window has written, then no more.
            assert_eq!(kept.read().unwrap(), read);
            kept.write(&write("b", 1, &[("x", text("1"))])).unwrap();
            let after = kept.read().unwrap();
            assert_eq!((after.set_aside, &after.records["x"]), (None, &text("1")));
        }
    }

    #[test]
    fn a_sound_file_that_cannot_be_read_is_left_alone() {
        let home = Scratch::new("window-records-later");
        let folder = crate::home::dir(home.path());
        let kept = WindowRecords::new(home.path());
        kept.write(&write("a", 1, &[("x", text("1"))])).unwrap();
        let set = |version: i64| {
            rusqlite::Connection::open(folder.join(FILE))
                .unwrap()
                .execute_batch(&format!("PRAGMA user_version = {version}"))
                .unwrap()
        };
        // As a later Chord with a breaking migration leaves it.
        set(99);
        assert!(kept.read().is_err());
        assert!(kept.write(&write("a", 2, &[("x", text("2"))])).is_err());
        set(crate::stores::WINDOW.level());
        let read = kept.read().unwrap();
        assert_eq!((read.set_aside, &read.records["x"]), (None, &text("1")));
        assert!(!std::fs::read_dir(&folder).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("damaged")));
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
