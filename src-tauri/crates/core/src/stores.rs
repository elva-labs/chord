//! Chord's own databases: how each is opened, and how its tables change
//! from one version of Chord to the next.
//!
//! A store has an ordered list of [`Migration`]s. Its tables are what those
//! make when run one after another on an empty database, and nothing else
//! says what they are. Opening a store runs those it has not had, in order
//! and in one transaction, and records each in a table of the store's own,
//! [`RECORD`]. A build that stops midway, or a migration that fails, leaves
//! the store as it was.
//!
//! **The version before.** A pre-release and the stable app share the
//! stores, so a store changed by one Chord is opened by an older one. The
//! database's `user_version` says what a build must know to do so: an older
//! build refuses a store whose `user_version` is above its own. Only a
//! migration that says it is [`breaking`](Migration::breaking) raises it. Any
//! other leaves it, and has to leave a store the builds before can go on
//! reading and writing: it adds tables, indexes and columns, and a column it
//! adds may be empty or has a default, since those builds write rows without
//! it. Which migrations have run is in the store's record instead, which the
//! builds that know of none never look at.
//!
//! **What a build finds.** Once no migration is left to run, the store's
//! tables, columns and indexes are compared with what the migrations make. A
//! table, an index, and a column that may be empty or has a default are
//! added where they are missing, so a store an unfinished build made comes
//! right by itself. A column that can be added in neither way is said to be
//! missing as the store is opened. What a store holds beyond what is
//! expected is left alone: a later Chord put it there.
//!
//! **The backup.** Before a store that was there is changed, what it held is
//! written beside it, in place of the backup before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use rusqlite::{params, Connection, Transaction, TransactionBehavior};

mod notes_0001_as_released;
mod notes_0002_brief_history;
mod notifications_0001_waits;
mod notifications_0002_chat_tokens;
mod notifications_0003_turn_question;
mod notifications_0004_question_identity;
pub static NOTIFICATIONS: Store = Store::new(
    "notifications",
    "notifications could not be read or written",
    &[
        Migration {
            number: 1,
            name: "waits",
            breaking: false,
            run: notifications_0001_waits::run,
        },
        Migration {
            number: 2,
            name: "chat tokens",
            breaking: false,
            run: notifications_0002_chat_tokens::run,
        },
        Migration {
            number: 3,
            name: "turn question",
            breaking: false,
            run: notifications_0003_turn_question::run,
        },
        Migration {
            number: 4,
            name: "question identity",
            breaking: false,
            run: notifications_0004_question_identity::run,
        },
    ],
);
mod runs_0001_as_released;
mod runs_0002_followed_branch;
mod runs_0003_turn_starts;
mod runs_0004_other_repositories;
mod runs_0005_review_attempts;
mod runs_0006_starting_checkouts;
mod runs_0007_push_evidence;
mod runs_0008_taken_messages;
mod runs_0009_mailed_messages;
mod runs_0010_messages_that_moved;
mod runs_0011_taken_answers;
mod runs_0012_taken_parts;
mod runs_0013_untold_messages;
mod runs_0014_approval_rounds;
mod window_0001_records;

/// The table in a store that says which migrations it has had.
const RECORD: &str = "migrations";

/// How long a write waits for another process's write to finish.
pub(crate) const BUSY: Duration = Duration::from_secs(5);

/// One change to a store's tables. Once a Chord with it is released it is
/// never edited: a store that had it does not have it again.
///
/// It runs on whatever store has not recorded it, which may be one an
/// unfinished build gave some of it, so it looks before it adds: `CREATE
/// TABLE IF NOT EXISTS`, and [`add_columns`] for a column.
pub struct Migration {
    /// Its place in the list, counted from 1.
    pub number: i64,
    /// What it does, in a few words.
    pub name: &'static str,
    /// Whether a build that does not know it can no longer read or write
    /// the store. Such a build then refuses the store and says why.
    pub breaking: bool,
    pub run: fn(&Connection) -> rusqlite::Result<()>,
}

/// One of Chord's databases.
pub struct Store {
    /// What it keeps, as a message names it.
    pub name: &'static str,
    /// What a message says could not be done when reading or writing fails.
    pub failed: &'static str,
    pub migrations: &'static [Migration],
    shape: OnceLock<Shape>,
}

/// The teams' runs. See the run module.
pub static RUNS: Store = Store::new(
    "the runs",
    "the run could not be read or written",
    &[
        Migration {
            number: 1,
            name: "as released",
            breaking: false,
            run: runs_0001_as_released::run,
        },
        Migration {
            number: 2,
            name: "followed branch",
            breaking: false,
            run: runs_0002_followed_branch::run,
        },
        Migration {
            number: 3,
            name: "turn starts",
            breaking: false,
            run: runs_0003_turn_starts::run,
        },
        Migration {
            number: 4,
            name: "other repositories",
            breaking: false,
            run: runs_0004_other_repositories::run,
        },
        Migration {
            number: 5,
            name: "review attempts",
            breaking: false,
            run: runs_0005_review_attempts::run,
        },
        Migration {
            number: 6,
            name: "starting checkouts",
            breaking: false,
            run: runs_0006_starting_checkouts::run,
        },
        Migration {
            number: 7,
            name: "push evidence",
            breaking: false,
            run: runs_0007_push_evidence::run,
        },
        Migration {
            number: 8,
            name: "taken messages",
            breaking: false,
            run: runs_0008_taken_messages::run,
        },
        Migration {
            number: 9,
            name: "mailed messages",
            breaking: false,
            run: runs_0009_mailed_messages::run,
        },
        Migration {
            number: 10,
            name: "messages that moved",
            breaking: false,
            run: runs_0010_messages_that_moved::run,
        },
        Migration {
            number: 11,
            name: "taken answers",
            breaking: false,
            run: runs_0011_taken_answers::run,
        },
        Migration {
            number: 12,
            name: "taken parts",
            breaking: false,
            run: runs_0012_taken_parts::run,
        },
        Migration {
            number: 13,
            name: "untold messages",
            breaking: false,
            run: runs_0013_untold_messages::run,
        },
        Migration {
            number: 14,
            name: "approval rounds",
            breaking: false,
            run: runs_0014_approval_rounds::run,
        },
    ],
);

/// The notes sessions keep. See the notes module.
pub static NOTES: Store = Store::new(
    "the notes",
    "the notes could not be read or written",
    &[
        Migration {
            number: 1,
            name: "as released",
            breaking: false,
            run: notes_0001_as_released::run,
        },
        Migration {
            number: 2,
            name: "brief history",
            breaking: false,
            run: notes_0002_brief_history::run,
        },
    ],
);

/// What the app's window remembers. See the window records module.
pub static WINDOW: Store = Store::new(
    "the window's records",
    "the window's records could not be read or written",
    &[Migration {
        number: 1,
        name: "records",
        breaking: false,
        run: window_0001_records::run,
    }],
);

impl Store {
    pub const fn new(
        name: &'static str,
        failed: &'static str,
        migrations: &'static [Migration],
    ) -> Store {
        Store {
            name,
            failed,
            migrations,
            shape: OnceLock::new(),
        }
    }

    /// The `user_version` a store with all the migrations has: 1, which
    /// every Chord that keeps runs knows, and one more for each migration
    /// that breaks the builds before it.
    pub fn level(&self) -> i64 {
        1 + self.migrations.iter().filter(|m| m.breaking).count() as i64
    }

    /// Opens the store in `file`, making it where it is empty or not there,
    /// and brings its tables to what this build expects.
    pub fn open(&self, file: &Path) -> Result<Connection, String> {
        let failed = |error: rusqlite::Error| format!("{}: {error}", self.failed);
        let conn = Connection::open(file).map_err(failed)?;
        conn.busy_timeout(BUSY).map_err(failed)?;
        // Several sessions' tool servers write at once, each a moment.
        let _ = conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()));
        self.refuse_later(&conn, file)?;
        if self.settled(&conn).map_err(failed)? {
            return Ok(conn);
        }
        self.bring_up(&conn, file)?;
        Ok(conn)
    }

    /// Reads an existing store without changing its journal mode or migrating it.
    pub(crate) fn open_read_only(&self, file: &Path) -> Result<Connection, String> {
        let failed = |error: rusqlite::Error| format!("{}: {error}", self.failed);
        let conn = Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(failed)?;
        conn.busy_timeout(BUSY).map_err(failed)?;
        self.refuse_later(&conn, file)?;
        Ok(conn)
    }

    /// Refuses a store whose `user_version` is above what this build knows.
    pub(crate) fn refuse_later(&self, conn: &Connection, file: &Path) -> Result<(), String> {
        let version = user_version(conn).map_err(|e| format!("{}: {e}", self.failed))?;
        if version > self.level() {
            return Err(format!(
                "{} in {} were kept by a later Chord, and this one cannot read them",
                self.name,
                folder_of(file)
            ));
        }
        Ok(())
    }

    /// Whether the store has every migration and everything they make.
    fn settled(&self, conn: &Connection) -> rusqlite::Result<bool> {
        // Read at one moment, so another process's migration is seen whole
        // or not at all.
        let moment = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)?;
        Ok(self.owed(&moment)?.is_empty()
            && user_version(&moment)? >= self.level()
            && self
                .expected()?
                .missing_from(&Shape::of(&moment)?)
                .is_empty())
    }

    /// The migrations the store has no record of, in order. One recorded
    /// under another name is owed: an unfinished build gave its number to
    /// something else.
    fn owed(&self, conn: &Connection) -> rusqlite::Result<Vec<&'static Migration>> {
        let mut had: BTreeMap<i64, String> = BTreeMap::new();
        if has_table(conn, RECORD)? {
            let mut statement = conn.prepare(&format!("SELECT number, name FROM {RECORD}"))?;
            let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            for row in rows {
                let (number, name) = row?;
                had.insert(number, name);
            }
        }
        Ok(self
            .migrations
            .iter()
            .filter(|m| had.get(&m.number).is_none_or(|name| name != m.name))
            .collect())
    }

    /// Runs the migrations the store is owed and adds what it lacks, all in
    /// one write. Another process may have done it since the store was
    /// looked at, so it is looked at again once this one has the write.
    fn bring_up(&self, conn: &Connection, file: &Path) -> Result<(), String> {
        let left = |why: String| {
            format!(
                "{} in {} could not be brought up to date for this Chord, so they were left as they were and nothing was lost: {why}",
                self.name,
                folder_of(file)
            )
        };
        // Held in memory until the commit, so the backup can read what the
        // store held whatever way its journal is kept.
        let _ = conn.execute_batch("PRAGMA cache_spill=OFF");
        let brought = self.bring_up_held(conn, file, &left);
        let _ = conn.execute_batch("PRAGMA cache_spill=ON");
        brought
    }

    fn bring_up_held(
        &self,
        conn: &Connection,
        file: &Path,
        left: &dyn Fn(String) -> String,
    ) -> Result<(), String> {
        let write = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
            .map_err(|e| left(e.to_string()))?;
        self.refuse_later(&write, file)?;
        let was_there = !Shape::of(&write)
            .map_err(|e| left(e.to_string()))?
            .tables
            .is_empty();
        let changed = self.change(&write).map_err(left)?;
        if was_there && changed {
            back_up(file).map_err(|e| {
                left(format!(
                    "what they held could not be backed up first, in {}: {e}",
                    backup_of(file).display()
                ))
            })?;
        }
        write.commit().map_err(|e| left(e.to_string()))
    }

    /// Runs what the store is owed and adds what it then lacks, within the
    /// caller's write. Answers whether anything was changed.
    fn change(&self, conn: &Connection) -> Result<bool, String> {
        let said = |e: rusqlite::Error| e.to_string();
        let before: i64 = changes_to_tables(conn).map_err(said)?;
        let owed = self.owed(conn).map_err(said)?;
        if !owed.is_empty() {
            conn.execute_batch(&format!(
                "CREATE TABLE IF NOT EXISTS {RECORD} (
                    number INTEGER PRIMARY KEY,
                    name TEXT NOT NULL,
                    at INTEGER NOT NULL
                )"
            ))
            .map_err(said)?;
        }
        for migration in &owed {
            let named = |e: rusqlite::Error| {
                format!("change {}, {}: {e}", migration.number, migration.name)
            };
            (migration.run)(conn).map_err(named)?;
            conn.execute(
                &format!("INSERT OR REPLACE INTO {RECORD} (number, name, at) VALUES (?1, ?2, ?3)"),
                params![migration.number, migration.name, crate::notes::now()],
            )
            .map_err(named)?;
        }
        self.mend(conn)?;
        if user_version(conn).map_err(said)? < self.level() {
            conn.execute_batch(&format!("PRAGMA user_version = {}", self.level()))
                .map_err(said)?;
        }
        Ok(!owed.is_empty() || changes_to_tables(conn).map_err(said)? != before)
    }

    /// Adds what the store lacks of what is expected and can be added to it
    /// as it is.
    fn mend(&self, conn: &Connection) -> Result<(), String> {
        let said = |e: rusqlite::Error| e.to_string();
        let expected = self.expected().map_err(said)?;
        for missing in expected.missing_from(&Shape::of(conn).map_err(said)?) {
            match missing {
                Missing::Table(sql) | Missing::Index(sql) => {
                    conn.execute_batch(sql).map_err(said)?
                }
                Missing::Column(table, column) => {
                    if !column.can_be_added() {
                        return Err(format!(
                            "the table {table} has no column {}, which it cannot be given without knowing what each row should hold",
                            column.name
                        ));
                    }
                    add_columns(conn, table, &[(&column.name, &column.declared())])
                        .map_err(said)?;
                }
            }
        }
        Ok(())
    }

    /// What the migrations make of an empty database.
    fn expected(&self) -> rusqlite::Result<&Shape> {
        if let Some(shape) = self.shape.get() {
            return Ok(shape);
        }
        let empty = Connection::open_in_memory()?;
        for migration in self.migrations {
            (migration.run)(&empty)?;
        }
        let shape = Shape::of(&empty)?;
        Ok(self.shape.get_or_init(|| shape))
    }
}

fn folder_of(file: &Path) -> std::path::Display<'_> {
    file.parent().unwrap_or(file).display()
}

fn user_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

/// A number the database raises whenever its tables, columns or indexes
/// change.
fn changes_to_tables(conn: &Connection) -> rusqlite::Result<i64> {
    conn.query_row("PRAGMA schema_version", [], |row| row.get(0))
}

fn has_table(conn: &Connection, table: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![table],
        |row| row.get(0),
    )
}

/// Where what the store held before its last change is kept.
pub fn backup_of(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(".backup");
    PathBuf::from(name)
}

/// Writes what `file` holds beside it, in place of the backup before. Read
/// on a connection of its own, which sees what was last committed and
/// nothing of a write under way. The backup before is replaced only once
/// the new one is whole on disk, and what a backup cut off left is taken
/// away: the caller holds the store's write, so no other backup of it is
/// under way.
fn back_up(file: &Path) -> Result<(), String> {
    let backup = backup_of(file);
    let mut parts = backup.as_os_str().to_os_string();
    parts.push(".");
    let parts = PathBuf::from(parts);
    if let (Some(folder), Some(start)) = (parts.parent(), parts.file_name()) {
        let start = start.to_string_lossy();
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with(&*start) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let mut part = parts.into_os_string();
    part.push(uuid::Uuid::new_v4().simple().to_string());
    let part = PathBuf::from(part);
    let made = make_own(&part).map_err(|e| e.to_string()).and_then(|()| {
        let conn = Connection::open(file).map_err(|e| e.to_string())?;
        conn.busy_timeout(BUSY).map_err(|e| e.to_string())?;
        conn.execute("VACUUM INTO ?1", params![part.to_string_lossy()])
            .map_err(|e| e.to_string())?;
        // SQLite does not sync what VACUUM INTO writes. Windows flushes
        // only a file opened for writing.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&part)
            .and_then(|written| written.sync_all())
            .map_err(|e| e.to_string())?;
        // A journal left beside the backup before would be played into
        // this one when it is opened.
        for end in ["-journal", "-wal", "-shm"] {
            let mut beside = backup.as_os_str().to_os_string();
            beside.push(end);
            match std::fs::remove_file(PathBuf::from(beside)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        std::fs::rename(&part, &backup).map_err(|e| e.to_string())?;
        sync_folder(&backup);
        Ok(())
    });
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

/// Makes a rename into the folder of `file` last through a power cut, where
/// the system allows it.
fn sync_folder(file: &Path) {
    #[cfg(unix)]
    if let Some(folder) = file.parent() {
        let _ = std::fs::File::open(folder).and_then(|folder| folder.sync_all());
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// Makes `file` the user's alone, empty, where it is not there.
pub fn make_own(file: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file).map(|_| ())
}

/// Adds to `table` each of `columns`, a name and how it is declared, it
/// lacks.
pub fn add_columns(
    conn: &Connection,
    table: &str,
    columns: &[(&str, &str)],
) -> rusqlite::Result<()> {
    let has = columns_of(conn, table)?;
    for (name, declared) in columns {
        if !has.iter().any(|column| column.name == *name) {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {declared}"))?;
        }
    }
    Ok(())
}

/// Makes `table` again as `made` creates it, where its columns are not
/// declared as that has them, with every row it holds. A column it lacked
/// takes what `fill` gives for it, an expression over the row, or nothing.
/// One that `made` does not know stays, with what it holds.
fn remake(
    conn: &Connection,
    table: &str,
    made: &str,
    fill: &[(&str, &str)],
) -> rusqlite::Result<()> {
    let wanted = {
        let empty = Connection::open_in_memory()?;
        empty.execute_batch(made)?;
        columns_of(&empty, table)?
    };
    let has = columns_of(conn, table)?;
    if has.starts_with(&wanted) {
        return Ok(());
    }
    let before = format!("{table}_before");
    let sequence: Option<i64> = conn
        .query_row(
            "SELECT MAX(seq) FROM sqlite_sequence WHERE name = ?1",
            params![table],
            |row| row.get(0),
        )
        .unwrap_or(None);
    conn.execute_batch(&format!("ALTER TABLE {table} RENAME TO {before}"))?;
    conn.execute_batch(made)?;
    let mut into = Vec::new();
    let mut from = Vec::new();
    for column in &has {
        if !wanted.iter().any(|known| known.name == column.name) {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {} {}",
                column.name, column.kind
            ))?;
        }
        into.push(column.name.as_str());
        from.push(column.name.as_str());
    }
    for (name, value) in fill {
        if !has.iter().any(|column| column.name == *name) {
            into.push(name);
            from.push(value);
        }
    }
    conn.execute_batch(&format!(
        "INSERT INTO {table} ({}) SELECT {} FROM {before};
         DROP TABLE {before}",
        into.join(", "),
        from.join(", ")
    ))?;
    // An id once given is not given again, its row deleted or not.
    if let Some(sequence) = sequence {
        conn.execute(
            "DELETE FROM sqlite_sequence WHERE name = ?1",
            params![table],
        )?;
        conn.execute(
            "INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)",
            params![table, sequence],
        )?;
    }
    Ok(())
}

/// A table's column, as the database declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Column {
    name: String,
    kind: String,
    required: bool,
    default: Option<String>,
    key: i64,
}

impl Column {
    /// Whether a table with rows can be given it as it is: they hold its
    /// default, or nothing.
    fn can_be_added(&self) -> bool {
        self.key == 0 && (!self.required || self.default.is_some())
    }

    fn declared(&self) -> String {
        let mut declared = self.kind.clone();
        if self.required {
            declared.push_str(" NOT NULL");
        }
        if let Some(default) = &self.default {
            declared.push_str(&format!(" DEFAULT {default}"));
        }
        declared
    }
}

fn column_in(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Column> {
    Ok(Column {
        name: row.get(first)?,
        kind: row.get(first + 1)?,
        required: row.get(first + 2)?,
        default: row.get(first + 3)?,
        key: row.get(first + 4)?,
    })
}

/// A table's columns in order, none where there is no such table.
fn columns_of(conn: &Connection, table: &str) -> rusqlite::Result<Vec<Column>> {
    conn.prepare_cached(
        "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1) ORDER BY cid",
    )?
    .query_map(params![table], |row| column_in(row, 0))?
    .collect()
}

/// A database's tables with their columns, and its indexes, each with the
/// statement that makes it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Shape {
    tables: BTreeMap<String, (String, Vec<Column>)>,
    indexes: BTreeMap<String, String>,
}

/// What a store lacks of what is expected.
enum Missing<'a> {
    Table(&'a str),
    Column(&'a str, &'a Column),
    Index(&'a str),
}

impl Shape {
    fn of(conn: &Connection) -> rusqlite::Result<Shape> {
        let mut shape = Shape::default();
        let mut statement = conn.prepare(
            "SELECT m.name, m.sql, p.name, p.type, p.\"notnull\", p.dflt_value, p.pk
             FROM sqlite_master m JOIN pragma_table_info(m.name) p
             WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite\\_%' ESCAPE '\\'
             ORDER BY m.name, p.cid",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let table: String = row.get(0)?;
            if table == RECORD {
                continue;
            }
            let made: String = row.get(1)?;
            let column = column_in(row, 2)?;
            shape
                .tables
                .entry(table)
                .or_insert_with(|| (made, Vec::new()))
                .1
                .push(column);
        }
        let mut statement = conn.prepare(
            "SELECT name, sql FROM sqlite_master WHERE type = 'index' AND sql IS NOT NULL",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        for row in rows {
            let (name, made) = row?;
            shape.indexes.insert(name, made);
        }
        Ok(shape)
    }

    /// What `found` lacks of this one, the tables and columns before the
    /// indexes over them.
    fn missing_from<'a>(&'a self, found: &Shape) -> Vec<Missing<'a>> {
        let mut missing = Vec::new();
        for (table, (made, columns)) in &self.tables {
            match found.tables.get(table) {
                None => missing.push(Missing::Table(made)),
                Some((_, has)) => missing.extend(
                    columns
                        .iter()
                        .filter(|column| !has.iter().any(|known| known.name == column.name))
                        .map(|column| Missing::Column(table, column)),
                ),
            }
        }
        missing.extend(
            self.indexes
                .iter()
                .filter(|(name, _)| !found.indexes.contains_key(*name))
                .map(|(_, made)| Missing::Index(made)),
        );
        missing
    }
}

#[cfg(test)]
#[path = "stores/tests.rs"]
pub(crate) mod tests;
