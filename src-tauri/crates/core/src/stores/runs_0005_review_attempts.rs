//! Durable reviewer attempts and the identity that owns each verdict.
use rusqlite::Connection;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_attempts (
            token TEXT PRIMARY KEY,
            lead TEXT NOT NULL,
            review TEXT NOT NULL,
            state TEXT NOT NULL,
            data TEXT NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS review_attempt_owner
            ON review_attempts(lead, review) WHERE state = 'active';",
    )
}
