//! Whether a message came along as its session moved here, for which this
//! machine need not be open to other devices, and the machine one that left
//! with its session went to.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(
        conn,
        "taken_messages",
        &[("along", "INTEGER"), ("went", "TEXT")],
    )
}
