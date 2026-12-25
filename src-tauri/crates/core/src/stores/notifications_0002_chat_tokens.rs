use rusqlite::Connection;

pub(super) fn run(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS chat_tokens(token TEXT PRIMARY KEY NOT NULL);")
}
