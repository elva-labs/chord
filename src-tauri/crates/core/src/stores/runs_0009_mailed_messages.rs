//! What a message has of the account's mailbox: the envelope it came in,
//! the phone that signed it and when, the message it names before it, and
//! whether it was claimed there: null where it is not known to be in the
//! mailbox, 0 where the claim is owed and 1 once it was answered.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(
        conn,
        "taken_messages",
        &[
            ("sealed", "BLOB"),
            ("sender", "TEXT"),
            ("signed", "INTEGER"),
            ("after", "TEXT"),
            ("claimed", "INTEGER"),
        ],
    )
}
