use rusqlite::Connection;

pub(super) fn run(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS turns(
            token TEXT PRIMARY KEY, last INTEGER NOT NULL, seen INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS waits(
            session TEXT NOT NULL, conversation TEXT NOT NULL,
            request TEXT NOT NULL, turn INTEGER, seen INTEGER NOT NULL DEFAULT 0,
            event TEXT UNIQUE, PRIMARY KEY(session,request)
        );
        CREATE TABLE IF NOT EXISTS outbox(
            seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT UNIQUE NOT NULL,
            account TEXT NOT NULL, host TEXT NOT NULL, created INTEGER NOT NULL,
            sealed BLOB, operation TEXT, due INTEGER NOT NULL, tries INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS due_notifications ON outbox(due) WHERE operation IS NOT NULL;",
    )
}
