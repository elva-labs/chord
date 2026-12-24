//! The sealed parts of the images of a message from the account's mailbox,
//! as its phone signed them: `sealed` is null until the part is read, and
//! `claiming` is 1 from before the message is claimed, after which the
//! account may have deleted its own. They go with the envelope of their
//! message, whatever it is that lets go of that.

use rusqlite::Connection;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS taken_parts (
            message TEXT NOT NULL,
            part INTEGER NOT NULL,
            sha256 BLOB NOT NULL,
            size INTEGER NOT NULL,
            sealed BLOB,
            claiming INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (message, part)
        );
        CREATE TRIGGER IF NOT EXISTS taken_parts_opened
        AFTER UPDATE OF sealed ON taken_messages WHEN NEW.sealed IS NULL
        BEGIN
            DELETE FROM taken_parts WHERE message = NEW.message;
        END;
        CREATE TRIGGER IF NOT EXISTS taken_parts_forgotten
        AFTER DELETE ON taken_messages
        BEGIN
            DELETE FROM taken_parts WHERE message = OLD.message;
        END;",
    )
}
