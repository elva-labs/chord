//! An answer belongs to one life of a run. Even an older writer can
//! restart a lead in the same second or reopen its record unchanged.

use rusqlite::Connection;

use super::add_columns;

pub(super) fn run(conn: &Connection) -> rusqlite::Result<()> {
    add_columns(conn, "runs", &[("approval_epoch", "TEXT")])?;
    conn.execute_batch(
        "UPDATE runs SET approval_epoch = hex(randomblob(16)) WHERE approval_epoch IS NULL;
         CREATE TRIGGER IF NOT EXISTS approval_begin AFTER INSERT ON runs
         WHEN NEW.approval_epoch IS NULL BEGIN
           UPDATE runs SET approval_epoch = hex(randomblob(16)) WHERE lead = NEW.lead;
         END;
         CREATE TRIGGER IF NOT EXISTS approval_end AFTER INSERT ON ended BEGIN
           UPDATE runs SET approval_epoch = hex(randomblob(16)) WHERE lead = NEW.lead;
         END;",
    )
}
