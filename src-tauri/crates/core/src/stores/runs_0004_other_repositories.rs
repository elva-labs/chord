//! For a member that works in another repository than its lead's, what the
//! run knows of that repository's default branch. Empty for a member in the
//! lead's repository, and for one recorded by a Chord that records none.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(conn, "members", &[("apart", "TEXT")])
}
