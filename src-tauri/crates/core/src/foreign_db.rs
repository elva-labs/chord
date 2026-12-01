//! Opening a SQLite database that another program owns.
//!
//! Such a database is read and never written, and reading it must not put a
//! file in its folder. A database in WAL mode keeps a log and a shared
//! memory file beside it while its owner has it open and removes both when
//! the owner closes it. A plain read-only open of one with no shared memory
//! file beside it makes both and leaves them behind.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

/// The database at `path`, opened so that reading it writes nothing beside
/// it. With no log beside it, nothing is mid-write, and the file is opened
/// as immutable, which takes no lock and makes no file. With one, a
/// read-only open uses the log and the shared memory already there. None
/// where the file is not there or cannot be opened.
pub fn open_read_only(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    if Path::new(&log).exists() {
        Connection::open_with_flags(path, flags)
    } else {
        let mut uri = url::Url::from_file_path(path).ok()?;
        uri.set_query(Some("mode=ro&immutable=1"));
        Connection::open_with_flags(uri.as_str(), flags | OpenFlags::SQLITE_OPEN_URI)
    }
    .ok()
}
