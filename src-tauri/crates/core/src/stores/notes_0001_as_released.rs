//! The notes' tables as the first Chord with numbered migrations finds or
//! makes them. A store from before open items has no table of them.

use rusqlite::Connection;

pub fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS briefs (
            owner TEXT PRIMARY KEY,
            text TEXT NOT NULL,
            at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS notes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner TEXT NOT NULL,
            title TEXT NOT NULL,
            summary TEXT NOT NULL,
            body TEXT NOT NULL,
            at INTEGER NOT NULL,
            replaces INTEGER,
            replaced_by INTEGER,
            reads INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS notes_by_owner ON notes (owner, id);
        CREATE TABLE IF NOT EXISTS items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            owner TEXT NOT NULL,
            text TEXT NOT NULL,
            at INTEGER NOT NULL,
            closed INTEGER
        );
        CREATE INDEX IF NOT EXISTS items_by_owner ON items (owner, id);",
    )
}
