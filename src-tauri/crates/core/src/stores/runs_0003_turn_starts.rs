//! How a lead's run stood when its lead was last let stop, or as its first
//! turn began, which the end of a turn is compared with, and whether a push
//! or a pull request was refused since.

use rusqlite::Connection;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS turn_starts (
            lead TEXT PRIMARY KEY,
            stood TEXT NOT NULL,
            refused INTEGER NOT NULL DEFAULT 0
        );",
    )
}
