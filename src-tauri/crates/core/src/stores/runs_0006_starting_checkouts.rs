//! Checkouts seen before the lead could write. Older runs have no record.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(conn, "runs", &[("checkouts", "TEXT")])
}
