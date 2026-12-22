//! Local history known at startup and the repository of each reviewed tree.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(conn, "runs", &[("branch_tips", "TEXT")])?;
    add_columns(conn, "verdicts", &[("repository", "TEXT")])
}
