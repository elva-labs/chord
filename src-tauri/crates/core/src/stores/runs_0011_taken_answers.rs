//! The answers phones gave the requests of this machine's sessions, each
//! kept so that it is used at most once. What was answered is never here.

use rusqlite::Connection;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS taken_answers (
            answer TEXT PRIMARY KEY,
            phone TEXT NOT NULL,
            signed INTEGER NOT NULL,
            session TEXT NOT NULL,
            request TEXT NOT NULL,
            state TEXT NOT NULL,
            claimed INTEGER NOT NULL,
            taken INTEGER NOT NULL,
            process TEXT NOT NULL
        );",
    )
}
