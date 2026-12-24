//! That the phone of a message that went to no agent is still to be told of
//! it: why, and until when. It is written with what became of the message,
//! and null once the notice waits to be sent or where nothing is to be told.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(conn, "taken_messages", &[("untold", "TEXT")])
}
