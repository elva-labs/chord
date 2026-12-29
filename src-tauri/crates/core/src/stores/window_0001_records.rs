use rusqlite::Connection;

pub(super) fn run(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS records(
            key TEXT PRIMARY KEY, text TEXT, taken TEXT,
            run TEXT NOT NULL DEFAULT '', turn INTEGER NOT NULL DEFAULT 0
        );",
    )
}
