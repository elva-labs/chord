//! The messages other devices sent to this machine's sessions, each kept so
//! that it is taken at most once.

use rusqlite::Connection;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS taken_messages (
            message TEXT PRIMARY KEY,
            phone TEXT NOT NULL,
            session TEXT NOT NULL,
            state TEXT NOT NULL,
            written INTEGER,
            taken INTEGER NOT NULL,
            handed INTEGER,
            given INTEGER,
            harness TEXT NOT NULL,
            conversation TEXT,
            agent TEXT,
            body TEXT
        );
        CREATE INDEX IF NOT EXISTS taken_messages_session
            ON taken_messages(session, state);",
    )
}
