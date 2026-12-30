use rusqlite::Connection;

pub(super) fn run(db: &Connection) -> rusqlite::Result<()> {
    super::add_columns(db, "waits", &[("question_since", "INTEGER")])
}
