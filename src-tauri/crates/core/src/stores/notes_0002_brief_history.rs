//! Brief versions superseded by a local edit or resolved by a merge.
use rusqlite::Connection;

pub fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS brief_history (
            owner TEXT NOT NULL,
            version TEXT NOT NULL,
            PRIMARY KEY (owner, version)
        );",
    )
}
