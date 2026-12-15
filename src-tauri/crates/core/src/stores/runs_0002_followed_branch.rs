//! The default branch a run follows: what was recorded of it as the run
//! began, the newest commit known to be on it since, and a commit pushed to
//! it from a repository of the run. All are empty for a run begun by a
//! Chord that records none.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(
        conn,
        "runs",
        &[("followed", "TEXT"), ("landed", "TEXT"), ("pushed", "TEXT")],
    )
}
