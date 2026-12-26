//! Taking a conversation out of a harness on one machine and placing it on
//! another, through one optional part of [`crate::adapter::Harness`].
//!
//! The shared sync and continue flow holds no harness ids and never reads a
//! harness's files directly. It looks up the harness by its registered id,
//! asks [`Carry::conversation`] to mint the harness's opaque [`Conversation`]
//! handle from a local session id and folder, stores that handle and the
//! harness's [`Version`] in the encrypted session record, asks
//! [`Carry::take_out`] for the conversation's files and snapshots, and on
//! another machine asks [`Carry::can_place`], hands the decrypted payload to
//! [`Carry::place`] with a callback that persists a [`Receipt`] before any
//! harness file is touched, and undoes the placement through
//! [`Carry::unplace`] if continuing fails or is interrupted before resuming.
//!
//! Every [`Carry::place`] implementation upholds five rules:
//!
//! 1. It validates the conversation id read from [`Conversation`] (it is
//!    untrusted and reaches both paths and the resume command line) and
//!    accepts only paths that this conversation's own [`Carry::take_out`]
//!    could produce for that id, refusing the whole payload on any other path
//!    or on case-fold duplicates before writing anything.
//! 2. It writes only inside the harness's own folders for the target account
//!    and never follows an existing symbolic link anywhere below that root.
//! 3. It persists its [`Receipt`] through the caller's callback before
//!    modifying any harness file or index outside its own staging, stages
//!    writes so a failure or crash leaves no unrecoverable partial state, and
//!    commits the primary file or index entry last.
//! 4. It handles an existing local conversation explicitly: older (every
//!    local append file is a prefix of the carried one and replaceable files
//!    are older) is extended or replaced so [`Carry::unplace`] can restore
//!    it; identical places nothing; any local content the carried
//!    conversation lacks is refused with [`Error::Conflict`], untouched.
//! 5. It runs no hooks or other side-effecting commands the harness would
//!    trigger on its own.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Machine context handed to [`Carry`] calls on this machine.
pub struct CarryCtx<'a> {
    /// The harness's directory for the account on this machine, resolved from
    /// the harness's description and the account's configuration directory.
    pub account_dir: &'a Path,
    /// The core's own state folder, outside the harness's folders. A
    /// placing's receipt is kept here until the conversation is resumed or
    /// the placing is undone.
    pub state_dir: &'a Path,
    /// The captured environment on this machine, used when a harness needs to
    /// locate or invoke its binary (for example to read its version).
    pub vars: &'a HashMap<String, String>,
}

impl CarryCtx<'_> {
    /// Where the receipt of a placing of `conversation` into this account is
    /// kept while the placing is neither resumed nor undone. A harness reads
    /// a receipt left there to undo an interrupted placing.
    pub fn receipt_path(&self, conversation: &Conversation) -> Result<PathBuf, Error> {
        use sha2::{Digest, Sha256};
        let account = dunce::canonicalize(self.account_dir)
            .map_err(|e| Error::io("resolve carry account", e))?;
        let bytes = serde_json::to_vec(&(account, conversation))
            .map_err(|e| Error::Failed(e.to_string()))?;
        let key: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(self.state_dir.join("carry").join(format!("{key}.json")))
    }

    /// The version the harness program at `binary` prints, read again only
    /// when the program changed or three minutes have passed.
    pub fn version_of(&self, binary: &Path) -> Option<Version> {
        use std::collections::BTreeMap;
        use std::sync::{Mutex, OnceLock};
        use std::time::{Duration, Instant};
        static CACHE: OnceLock<Mutex<BTreeMap<PathBuf, CachedVersion>>> = OnceLock::new();
        let cache = CACHE.get_or_init(Mutex::default);
        let meta = std::fs::metadata(binary).ok()?;
        let held = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = held.get(binary).filter(|c| {
            c.modified == meta.modified().ok()
                && c.length == meta.len()
                && c.read_at.elapsed() < Duration::from_secs(180)
        }) {
            return cached.version.clone();
        }
        drop(held);
        let fallback = std::env::temp_dir();
        let cwd = if self.account_dir.is_dir() {
            self.account_dir
        } else {
            &fallback
        };
        let version = crate::setup::version_of(binary, cwd, self.vars).map(Version::new);
        let mut held = cache.lock().unwrap_or_else(|e| e.into_inner());
        held.insert(
            binary.to_path_buf(),
            CachedVersion {
                modified: meta.modified().ok(),
                length: meta.len(),
                read_at: Instant::now(),
                version: version.clone(),
            },
        );
        version
    }

    /// Forgets the receipt of a placing once its conversation has resumed;
    /// a resumed conversation is never unplaced. A receipt kept for another
    /// placing of the same conversation stays.
    pub fn discard_receipt(&self, placed: &Placed) -> Result<(), Error> {
        let path = self.receipt_path(&placed.conversation)?;
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(Error::io("read placement receipt", e)),
        };
        let held: Receipt =
            serde_json::from_slice(&bytes).map_err(|e| Error::Failed(e.to_string()))?;
        if held != placed.receipt {
            return Err(Error::Conflict("A different placement is pending".into()));
        }
        std::fs::remove_file(path).map_err(|e| Error::io("discard placement receipt", e))
    }
}

/// A harness program's version as last read, with what its file was then.
struct CachedVersion {
    modified: Option<std::time::SystemTime>,
    length: u64,
    read_at: std::time::Instant,
    version: Option<Version>,
}

/// A harness's own versioned handle on a conversation, opaque to everything
/// outside that harness.
///
/// Stored verbatim in the encrypted session record and passed back to the
/// same harness's [`Carry`] methods. The version number lets a harness evolve
/// the shape of its handle across releases without misreading older or newer
/// records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    version: u32,
    data: Value,
}

impl Conversation {
    /// Builds an opaque conversation handle tagged with its harness-defined
    /// format version.
    pub fn new(version: u32, data: Value) -> Self {
        Self { version, data }
    }

    /// The harness-defined format version of this handle.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The harness-defined payload carried inside this handle.
    pub fn data(&self) -> &Value {
        &self.data
    }
}

/// The version of a harness that wrote a conversation, or that is installed
/// on this machine.
///
/// `release` is the harness's own version string (for example `"1.5.24"`).
/// `format` is an optional harness-specific storage format or schema tag (for
/// example a state database generation) when compatibility depends on more
/// than the release number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub release: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

impl Version {
    /// A version identified by its release string alone.
    pub fn new(release: impl Into<String>) -> Self {
        Self {
            release: release.into(),
            format: None,
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.format {
            Some(format) => write!(f, "{} ({format})", self.release),
            None => f.write_str(&self.release),
        }
    }
}

/// Whether a conversation written by another machine's harness version can be
/// placed on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanPlace {
    /// Compatible with no caveat.
    Yes,
    /// Can be placed, with a plain-words warning shown before continuing.
    Warn(String),
    /// Cannot be placed, with a plain-words reason shown instead of
    /// continuing.
    No(String),
}

/// How a carried file changes from one turn to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Growth {
    /// Bytes are only added to the end (such as a JSONL transcript), so the
    /// uploader can send only what was appended since the last upload.
    Append,
    /// The file is rewritten when it changes (such as a SQLite database), so
    /// the uploader sends a fresh copy whenever it changes.
    Replace,
}

/// A validated relative file path inside a carried conversation, normalised
/// to `/` separators.
///
/// Guaranteed on every platform to be non-empty, relative, never climbing out
/// of its root (`.` or `..`), free of backslashes, control characters,
/// Windows-forbidden characters (`:`, `<`, `>`, `"`, `|`, `?`, `*`),
/// trailing dots or spaces on any segment, and Windows reserved device names
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`, with or without
/// an extension). Deserialisation enforces the same checks.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct RelativePath(String);

impl RelativePath {
    /// Validates and wraps a `/`-separated relative path.
    pub fn new(raw: impl Into<String>) -> Result<Self, Error> {
        let path = raw.into();
        validate_relative(&path)?;
        Ok(Self(path))
    }

    /// The normalised `/`-separated path string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Joins each validated path segment under `root` using the host
    /// platform's path separators.
    pub fn join_under(&self, root: &Path) -> PathBuf {
        let mut out = root.to_path_buf();
        for part in self.0.split('/') {
            out.push(part);
        }
        out
    }
}

impl fmt::Display for RelativePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RelativePath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        RelativePath::new(raw).map_err(serde::de::Error::custom)
    }
}

fn validate_relative(path: &str) -> Result<(), Error> {
    let invalid = |reason: &str| Error::InvalidPath {
        path: path.to_string(),
        reason: reason.to_string(),
    };
    if path.is_empty() {
        return Err(invalid("path must not be empty"));
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return Err(invalid("path must be relative, not absolute"));
    }
    if path.contains('\\') {
        return Err(invalid("path must use `/` separators"));
    }
    for component in path.split('/') {
        if component.is_empty() {
            return Err(invalid("path must not contain empty segments"));
        }
        if component == "." {
            return Err(invalid("path must not contain `.` components"));
        }
        if component == ".." {
            return Err(invalid("path must not climb out of its root"));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(invalid("path segment must not end with a dot or space"));
        }
        if component
            .chars()
            .any(|c| c.is_control() || matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(invalid("path contains a forbidden character"));
        }
        if is_windows_device_name(component) {
            return Err(invalid("path segment uses a reserved device name"));
        }
    }
    Ok(())
}

fn is_windows_device_name(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or(component);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Where a taken-out entry's bytes come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// A regular file at [`Entry::path`] under [`TakenOut::root`], read from
    /// disk by the uploader (incrementally for [`Growth::Append`]). Every
    /// component from `root` to the file must be a real directory or regular
    /// file; symbolic links anywhere along the path are refused.
    File,
    /// Consistent bytes produced by the harness during [`Carry::take_out`],
    /// such as a SQLite backup snapshot of a live database or a serialised
    /// index row that is not a standalone file on disk. The harness is
    /// responsible for producing a consistent copy rather than reading a live
    /// database file raw.
    Bytes(Vec<u8>),
}

/// One file belonging to a conversation, named relative to
/// [`TakenOut::root`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: RelativePath,
    pub growth: Growth,
    pub content: Content,
}

/// The files and harness-produced snapshots that make up a conversation on
/// this machine, as returned by [`Carry::take_out`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenOut {
    /// The directory on this machine that every [`Content::File`] entry is
    /// relative to.
    pub root: PathBuf,
    /// The conversation's entries, each with how it grows and whether its
    /// bytes live on disk or were produced directly by the harness.
    pub entries: Vec<Entry>,
}

/// Reads a single regular file at `path` under `root`, refusing any symbolic
/// link on any intermediate directory or on the final component, and refusing
/// non-regular files such as directories, sockets or FIFOs.
pub fn read_regular_under(root: &Path, path: &RelativePath) -> Result<Vec<u8>, Error> {
    let mut file = open_regular_under(root, path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|err| Error::io(format!("could not read {path}"), err))?;
    Ok(bytes)
}

/// Opens a carried regular file without following links below its root.
/// The returned handle pins the file even when the harness renames it.
pub fn open_regular_under(root: &Path, path: &RelativePath) -> Result<std::fs::File, Error> {
    Ok(open_under(root, path, false)?.file)
}

struct Opened {
    file: std::fs::File,
    #[cfg(windows)]
    parents: Vec<std::sync::Arc<std::fs::File>>,
}

/// A directory and the handles that keep its traversal inside the carry root.
pub(crate) struct Directory {
    opened: Opened,
    #[cfg(windows)]
    path: PathBuf,
}

pub(crate) fn open_directory_under(root: &Path, path: &RelativePath) -> Result<Directory, Error> {
    #[cfg(windows)]
    let root = &dunce::canonicalize(root).map_err(|e| open_error(path, e))?;
    Ok(Directory {
        opened: open_under(root, path, true)?,
        #[cfg(windows)]
        path: path.join_under(root),
    })
}

fn open_error(path: impl fmt::Display, error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::NotFound {
        Error::NotFound(format!("{path} is not available"))
    } else {
        Error::io(path, error)
    }
}

fn open_under(root: &Path, path: &RelativePath, directory: bool) -> Result<Opened, Error> {
    open_components(root, path.as_str(), directory)
}

/// Native Unix names may contain characters a portable carry path cannot.
#[cfg(unix)]
pub(crate) fn open_native_under(root: &Path, relative: &str) -> Result<std::fs::File, Error> {
    if relative
        .split('/')
        .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(Error::Failed("Expected a relative file name".into()));
    }
    Ok(open_components(root, relative, false)?.file)
}

fn open_components(root: &Path, path: &str, directory: bool) -> Result<Opened, Error> {
    let invalid = || Error::InvalidPath {
        path: path.to_string(),
        reason: "carried path must be a regular file or directory without links".into(),
    };
    #[cfg(unix)]
    {
        use std::os::fd::{AsRawFd, FromRawFd};
        use std::os::unix::fs::OpenOptionsExt;
        let mut current = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
            .open(root)
            .map_err(|e| open_error("carry root", e))?;
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            let is_dir = parts.peek().is_some() || directory;
            let name = std::ffi::CString::new(part).map_err(|_| invalid())?;
            let flags = libc::O_RDONLY
                | libc::O_NOFOLLOW
                | libc::O_CLOEXEC
                | libc::O_NONBLOCK
                | if is_dir { libc::O_DIRECTORY } else { 0 };
            // Each lookup is relative to the pinned parent, never a path that
            // can be redirected by exchanging an intermediate directory.
            let fd = unsafe { libc::openat(current.as_raw_fd(), name.as_ptr(), flags) };
            if fd < 0 {
                let error = std::io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) {
                    return Err(invalid());
                }
                return Err(open_error(path, error));
            }
            current = unsafe { std::fs::File::from_raw_fd(fd) };
        }
        let meta = current.metadata().map_err(|e| open_error(path, e))?;
        if (directory && !meta.is_dir()) || (!directory && !meta.is_file()) {
            return Err(invalid());
        }
        Ok(Opened { file: current })
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        // Holding each parent without FILE_SHARE_DELETE prevents a rename or
        // junction exchange while descendants are opened. Reparse points,
        // including junctions, are opened themselves and refused.
        let mut parents = Vec::new();
        let mut current = dunce::canonicalize(root).map_err(|e| open_error(path, e))?;
        let parts: Vec<_> = path.split('/').collect();
        for idx in 0..=parts.len() {
            let is_dir = idx < parts.len() || directory;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(if is_dir { 3 } else { 7 })
                .custom_flags(0x00200000 | 0x02000000)
                .open(&current)
                .map_err(|e| open_error(path, e))?;
            let meta = file.metadata().map_err(|e| open_error(path, e))?;
            if meta.file_attributes() & 0x400 != 0
                || (is_dir && !meta.is_dir())
                || (!is_dir && !meta.is_file())
            {
                return Err(invalid());
            }
            if idx == parts.len() {
                return Ok(Opened { file, parents });
            }
            parents.push(std::sync::Arc::new(file));
            current.push(parts[idx]);
        }
        Err(invalid())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (root, directory);
        Err(invalid())
    }
}

fn single_name(name: &str) -> Result<(), Error> {
    RelativePath::new(name)?;
    if name.contains('/') {
        return Err(Error::Failed("Expected one entry name".into()));
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// Makes [`Directory::sync`] fail on this thread, for tests.
    pub(crate) static FAIL_SYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn rename_error(target: &str, error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::AlreadyExists {
        Error::Conflict(format!("A file is already here: {target}"))
    } else {
        Error::io("install conversation file without replacement", error)
    }
}

/// `path` as a NUL-terminated verbatim (`\\?\`) path for wide Windows calls.
#[cfg(windows)]
fn verbatim(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let utf16 = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let mut out = if wide.starts_with(&utf16(r"\\?\")) {
        wide
    } else if wide.starts_with(&utf16(r"\\")) {
        let mut out = utf16(r"\\?\UNC\");
        out.extend_from_slice(&wide[2..]);
        out
    } else {
        let mut out = utf16(r"\\?\");
        out.extend(wide);
        out
    };
    out.push(0);
    out
}

impl Directory {
    pub(crate) fn root(root: &Path) -> Result<Self, Error> {
        #[cfg(not(windows))]
        let file = std::fs::File::open(root).map_err(|e| Error::io("open carry root", e))?;
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .custom_flags(0x02000000)
                .open(root)
                .map_err(|e| Error::io("open carry root", e))?
        };
        if !file
            .metadata()
            .map_err(|e| Error::io("carry root", e))?
            .is_dir()
        {
            return Err(Error::Failed("Carry root is not a directory".into()));
        }
        Ok(Self {
            opened: Opened {
                file,
                #[cfg(windows)]
                parents: Vec::new(),
            },
            #[cfg(windows)]
            path: dunce::canonicalize(root).map_err(|e| Error::io("carry root", e))?,
        })
    }

    pub(crate) fn ensure_child(&self, name: &str) -> Result<Self, Error> {
        let path = RelativePath::new(name)?;
        if name.contains('/') {
            return Err(Error::Failed("Expected one directory name".into()));
        }
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let name = std::ffi::CString::new(path.as_str()).unwrap();
            if unsafe { libc::mkdirat(self.opened.file.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(Error::io("create carry directory", e));
                }
            }
        }
        #[cfg(windows)]
        {
            match std::fs::create_dir(self.path.join(path.as_str())) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(Error::io("create carry directory", e)),
            }
        }
        self.child(path.as_str())
    }

    pub(crate) fn create_file(&self, name: &str, bytes: &[u8]) -> Result<(), Error> {
        use std::io::Write;
        let path = RelativePath::new(name)?;
        if name.contains('/') {
            return Err(Error::Failed("Expected one file name".into()));
        }
        #[cfg(unix)]
        let mut file = {
            use std::os::fd::{AsRawFd, FromRawFd};
            let name = std::ffi::CString::new(path.as_str()).unwrap();
            let fd = unsafe {
                libc::openat(
                    self.opened.file.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_WRONLY
                        | libc::O_CREAT
                        | libc::O_EXCL
                        | libc::O_NOFOLLOW
                        | libc::O_CLOEXEC,
                    0o600,
                )
            };
            if fd < 0 {
                return Err(Error::io(
                    "create conversation file",
                    std::io::Error::last_os_error(),
                ));
            }
            unsafe { std::fs::File::from_raw_fd(fd) }
        };
        #[cfg(windows)]
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path.join(path.as_str()))
            .map_err(|e| Error::io("create conversation file", e))?;
        #[cfg(not(any(unix, windows)))]
        return Err(Error::Unavailable(
            "Conversation placement is unavailable".into(),
        ));
        #[cfg(any(unix, windows))]
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| Error::io("write conversation file", e))
    }

    pub(crate) fn remove_file(&self, name: &str) -> Result<(), Error> {
        let path = RelativePath::new(name)?;
        if name.contains('/') {
            return Err(Error::Failed("Expected one file name".into()));
        }
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let name = std::ffi::CString::new(path.as_str()).unwrap();
            if unsafe { libc::unlinkat(self.opened.file.as_raw_fd(), name.as_ptr(), 0) } != 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(Error::io("remove conversation file", e));
                }
            }
        }
        #[cfg(windows)]
        {
            match std::fs::remove_file(self.path.join(path.as_str())) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(Error::io("remove conversation file", e)),
            }
        }
        Ok(())
    }

    /// Moves a staged file without replacing an existing destination. An
    /// existing destination is a [`Error::Conflict`].
    pub(crate) fn rename_new(&self, source: &Self, name: &str, target: &str) -> Result<(), Error> {
        for name in [name, target] {
            single_name(name)?;
        }
        self.rename_exclusive(source, name, target)
    }

    pub(crate) fn install_project(&self, source: &Self, target: &str) -> Result<(), Error> {
        crate::project::folder_name(target).map_err(Error::Failed)?;
        self.rename_exclusive(source, "checkout", target)
    }

    fn rename_exclusive(&self, source: &Self, name: &str, target: &str) -> Result<(), Error> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            use std::os::fd::AsRawFd;
            let from = std::ffi::CString::new(name).unwrap();
            let to = std::ffi::CString::new(target).unwrap();
            #[cfg(target_os = "macos")]
            let result = unsafe {
                libc::renameatx_np(
                    source.opened.file.as_raw_fd(),
                    from.as_ptr(),
                    self.opened.file.as_raw_fd(),
                    to.as_ptr(),
                    libc::RENAME_EXCL,
                )
            };
            // The system call itself, as the musl the daemon links has no
            // `renameat2` wrapper.
            #[cfg(target_os = "linux")]
            let result = unsafe {
                libc::syscall(
                    libc::SYS_renameat2,
                    source.opened.file.as_raw_fd(),
                    from.as_ptr(),
                    self.opened.file.as_raw_fd(),
                    to.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            if result != 0 {
                return Err(rename_error(target, std::io::Error::last_os_error()));
            }
        }
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
            }
            // Verbatim paths are not limited to 260 characters.
            let from = verbatim(&source.path.join(name));
            let to = verbatim(&self.path.join(target));
            // Flags zero refuses an existing destination, including directories.
            if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
                return Err(rename_error(target, std::io::Error::last_os_error()));
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        return Err(Error::Unavailable(
            "No-replace rename is unavailable".into(),
        ));
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        Ok(())
    }

    /// Makes the directory's entries durable where the platform allows it.
    pub(crate) fn sync(&self) -> Result<(), Error> {
        #[cfg(test)]
        if FAIL_SYNC.with(|fail| fail.get()) {
            return Err(Error::Io("sync refused for a test".into()));
        }
        #[cfg(unix)]
        self.opened
            .file
            .sync_all()
            .map_err(|e| Error::io("sync a conversation folder", e))?;
        Ok(())
    }

    pub(crate) fn file(&self, name: &str, write: bool) -> Result<std::fs::File, Error> {
        single_name(name)?;
        #[cfg(unix)]
        {
            use std::os::fd::{AsRawFd, FromRawFd};
            let name = std::ffi::CString::new(name).unwrap();
            let flags = libc::O_NOFOLLOW
                | libc::O_NONBLOCK
                | libc::O_CLOEXEC
                | if write {
                    libc::O_RDWR | libc::O_APPEND
                } else {
                    libc::O_RDONLY
                };
            let fd = unsafe { libc::openat(self.opened.file.as_raw_fd(), name.as_ptr(), flags) };
            if fd < 0 {
                return Err(open_error(
                    "conversation file",
                    std::io::Error::last_os_error(),
                ));
            }
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            if !file
                .metadata()
                .map_err(|e| Error::io("conversation file", e))?
                .is_file()
            {
                return Err(Error::Failed(
                    "Conversation entry is not a regular file".into(),
                ));
            }
            Ok(file)
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(write)
                .share_mode(if write { 0 } else { 1 })
                .custom_flags(0x00200000)
                .open(self.path.join(name))
                .map_err(|e| open_error("conversation file", e))?;
            let metadata = file
                .metadata()
                .map_err(|e| Error::io("conversation file", e))?;
            if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
                return Err(Error::Failed(
                    "Conversation entry is not a regular file without links".into(),
                ));
            }
            Ok(file)
        }
        #[cfg(not(any(unix, windows)))]
        Err(Error::Unavailable(
            "Conversation files are unavailable".into(),
        ))
    }

    pub(crate) fn remove_directory(&self, name: &str) -> Result<(), Error> {
        single_name(name)?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let name = std::ffi::CString::new(name).unwrap();
            if unsafe {
                libc::unlinkat(
                    self.opened.file.as_raw_fd(),
                    name.as_ptr(),
                    libc::AT_REMOVEDIR,
                )
            } != 0
            {
                return Err(open_error(
                    "remove staging directory",
                    std::io::Error::last_os_error(),
                ));
            }
        }
        #[cfg(windows)]
        std::fs::remove_dir(self.path.join(name))
            .map_err(|e| open_error("remove staging directory", e))?;
        Ok(())
    }

    /// Enumerates the pinned directory, refusing links and special files.
    pub(crate) fn entries(&self, most: usize) -> Result<Vec<(String, bool)>, Error> {
        let mut entries = Vec::new();
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let fd = unsafe { libc::fcntl(self.opened.file.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
            if fd < 0 {
                return Err(Error::io(
                    "duplicate directory",
                    std::io::Error::last_os_error(),
                ));
            }
            struct Dir(*mut libc::DIR);
            impl Drop for Dir {
                fn drop(&mut self) {
                    unsafe {
                        libc::closedir(self.0);
                    }
                }
            }
            let raw = unsafe { libc::fdopendir(fd) };
            if raw.is_null() {
                let error = std::io::Error::last_os_error();
                unsafe {
                    libc::close(fd);
                }
                return Err(Error::io("list directory", error));
            }
            let dir = Dir(raw);
            unsafe {
                libc::rewinddir(dir.0);
            }
            loop {
                // readdir's null result distinguishes end from failure by errno.
                #[cfg(target_os = "macos")]
                unsafe {
                    *libc::__error() = 0;
                }
                #[cfg(target_os = "linux")]
                unsafe {
                    *libc::__errno_location() = 0;
                }
                let item = unsafe { libc::readdir(dir.0) };
                if item.is_null() {
                    let error = std::io::Error::last_os_error();
                    if error.raw_os_error().is_some_and(|e| e != 0) {
                        return Err(Error::io("list directory", error));
                    }
                    break;
                }
                let name = unsafe { std::ffi::CStr::from_ptr((*item).d_name.as_ptr()) };
                if name.to_bytes() == b"." || name.to_bytes() == b".." {
                    continue;
                }
                if entries.len() >= most {
                    return Err(Error::Failed("Too many conversation files".into()));
                }
                let mut meta = std::mem::MaybeUninit::<libc::stat>::uninit();
                if unsafe {
                    libc::fstatat(
                        self.opened.file.as_raw_fd(),
                        name.as_ptr(),
                        meta.as_mut_ptr(),
                        libc::AT_SYMLINK_NOFOLLOW,
                    )
                } != 0
                {
                    return Err(Error::io(
                        "read directory entry",
                        std::io::Error::last_os_error(),
                    ));
                }
                let mode = unsafe { meta.assume_init() }.st_mode & libc::S_IFMT;
                if mode != libc::S_IFDIR && mode != libc::S_IFREG {
                    return Err(Error::InvalidPath {
                        path: name.to_string_lossy().into(),
                        reason: "carried entry is a link or special file".into(),
                    });
                }
                let name = name
                    .to_str()
                    .map_err(|_| Error::Failed("Conversation filename is not Unicode".into()))?;
                RelativePath::new(name)?;
                entries.push((name.into(), mode == libc::S_IFDIR));
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            for item in std::fs::read_dir(&self.path).map_err(|e| Error::io("list directory", e))? {
                if entries.len() >= most {
                    return Err(Error::Failed("Too many conversation files".into()));
                }
                let item = item.map_err(|e| Error::io("read directory entry", e))?;
                let meta = std::fs::symlink_metadata(item.path())
                    .map_err(|e| Error::io("read directory entry", e))?;
                if meta.file_attributes() & 0x400 != 0 || (!meta.is_file() && !meta.is_dir()) {
                    return Err(Error::InvalidPath {
                        path: item.path().display().to_string(),
                        reason: "carried entry is a link or special file".into(),
                    });
                }
                let name = item
                    .file_name()
                    .into_string()
                    .map_err(|_| Error::Failed("Conversation filename is not Unicode".into()))?;
                RelativePath::new(&name)?;
                entries.push((name, meta.is_dir()));
            }
        }
        Ok(entries)
    }

    pub(crate) fn child(&self, name: &str) -> Result<Self, Error> {
        let path = RelativePath::new(name)?;
        if name.contains('/') {
            return Err(Error::InvalidPath {
                path: name.into(),
                reason: "expected one directory name".into(),
            });
        }
        #[cfg(unix)]
        {
            use std::os::fd::{AsRawFd, FromRawFd};
            let name = std::ffi::CString::new(path.as_str())
                .map_err(|_| Error::Failed("invalid directory name".into()))?;
            let fd = unsafe {
                libc::openat(
                    self.opened.file.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                let error = std::io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) {
                    return Err(Error::InvalidPath {
                        path: path.to_string(),
                        reason: "linked directory or non-directory entry".into(),
                    });
                }
                return Err(open_error(&path, error));
            }
            Ok(Self {
                opened: Opened {
                    file: unsafe { std::fs::File::from_raw_fd(fd) },
                },
            })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            let current = self.path.join(path.as_str());
            let file = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(3)
                .custom_flags(0x00200000 | 0x02000000)
                .open(&current)
                .map_err(|e| open_error(&path, e))?;
            let meta = file.metadata().map_err(|e| open_error(&path, e))?;
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                return Err(Error::InvalidPath {
                    path: path.to_string(),
                    reason: "linked directory".into(),
                });
            }
            let mut parents = self.opened.parents.clone();
            parents.push(std::sync::Arc::new(
                self.opened
                    .file
                    .try_clone()
                    .map_err(|e| open_error(&path, e))?,
            ));
            Ok(Self {
                opened: Opened { file, parents },
                path: current,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            Err(Error::Unavailable(
                "directory traversal is unavailable".into(),
            ))
        }
    }
}

/// One carried file's relative path and decrypted bytes, handed to
/// [`Carry::place`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedFile {
    pub path: RelativePath,
    pub bytes: Vec<u8>,
}

/// A conversation's decrypted files, handle and harness version as handed to
/// [`Carry::place`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub conversation: Conversation,
    pub version: Version,
    pub files: Vec<CarriedFile>,
}

impl Carried {
    /// Refuses duplicate paths that would collide on case-insensitive
    /// filesystems (macOS and Windows). Every [`Carry::place`] implementation
    /// checks this before writing any file.
    pub fn check_unique_paths(&self) -> Result<(), Error> {
        let mut seen = HashSet::with_capacity(self.files.len());
        for file in &self.files {
            let folded = file.path.as_str().to_lowercase();
            if !seen.insert(folded) {
                return Err(Error::InvalidPath {
                    path: file.path.as_str().to_string(),
                    reason: "duplicate carried path under case folding".into(),
                });
            }
        }
        Ok(())
    }
}

/// Serialisable undo record built by [`Carry::place`] and persisted by the
/// caller before any harness file or index is modified.
///
/// Keeping the receipt durable before writes begin lets the next startup undo
/// (or cleanly retry) a placement interrupted by a crash or quit, as well as
/// roll back a placement whose later continue steps fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    version: u32,
    data: Value,
}

impl Receipt {
    /// Builds a harness-private receipt tagged with its format version.
    pub fn new(version: u32, data: Value) -> Self {
        Self { version, data }
    }

    /// The harness-defined format version of this receipt.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The harness-defined payload carried inside this receipt.
    pub fn data(&self) -> &Value {
        &self.data
    }
}

/// The result of placing a carried conversation on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placed {
    /// The conversation handle to store in the session record and pass to
    /// later [`Carry::take_out`] calls on this machine.
    pub conversation: Conversation,
    /// The session id to hand to the harness's resume path
    /// ([`crate::adapter::Harness::resume`] or its integrated driver).
    pub session: String,
    /// The serialisable undo receipt already persisted before any harness
    /// file was written.
    pub receipt: Receipt,
}

/// Operating system of the origin or target machine, used for path separator
/// conversion and prefix matching rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Macos,
    Linux,
    Windows,
    #[serde(other)]
    Unknown,
}

impl Platform {
    /// The operating system this binary was built for.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Platform::Macos
        } else if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Unknown
        }
    }

    /// Whether this platform uses Windows path semantics (`\` or `/`
    /// separators and case-insensitive prefix matching).
    pub const fn is_windows(self) -> bool {
        matches!(self, Platform::Windows)
    }
}

/// Where a conversation originally ran, stored in the encrypted session
/// record and used only to map paths onto another machine.
///
/// Paths are strings rather than `PathBuf` because the origin may be another
/// operating system whose path syntax differs from this machine's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    /// The project root on the origin machine.
    pub project_root: String,
    /// The folder the session ran in on the origin machine (the project root,
    /// a worktree, or a subfolder).
    pub folder: String,
    /// The user's home folder on the origin machine.
    pub home: String,
    /// The operating system of the origin machine.
    pub platform: Platform,
}

/// Where a carried conversation is being placed on this machine, and what
/// the user agreed it may cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The project root on this machine.
    pub project_root: PathBuf,
    /// The folder the continued session will run in on this machine (the
    /// project root, a worktree, or a subfolder).
    pub folder: PathBuf,
    /// The user's home folder on this machine.
    pub home: PathBuf,
    /// The operating system of this machine (normally [`Platform::current`]).
    pub platform: Platform,
    /// The costs [`Carry::placing_costs`] warned of that the user went on
    /// past, in its words. [`Carry::place`] does nothing it warns of that is
    /// not among them.
    pub agreed: Vec<String>,
}

/// Shared path rewriter a harness may call inside [`Carry::place`].
///
/// Rewrites single-path strings that start with [`Origin`]'s session folder
/// (worktree or checkout), project root, or home folder to [`Target`]'s
/// corresponding path, matching the longest prefix first (with the session
/// folder winning ties over the project root, and the project root over the
/// home folder). Every rule requires an absolute path with at least one
/// segment (never `/` or a bare drive root). On Windows, verbatim `\\?\`
/// prefixes are stripped from origin, target and candidate paths and matching
/// is case-insensitive.
///
/// When a longer rule matches textually but fails its path-boundary check,
/// shorter rules are not tried, so strings like `<project>:12` or
/// `<project> is the repo` are left alone rather than rewritten through home.
/// Strings containing newlines, NUL bytes or URL schemes (`://`) are never
/// rewritten.
#[derive(Debug, Clone)]
pub struct PathMap {
    from_platform: Platform,
    to_platform: Platform,
    rules: Vec<PathRule>,
}

#[derive(Debug, Clone)]
struct PathRule {
    from: String,
    to: String,
    priority: u8,
}

impl PathMap {
    /// Builds a path mapper from `from` on the origin machine to `to` on this
    /// machine. Relative paths and bare filesystem roots (`/` or `C:\`) are
    /// ignored.
    pub fn new(from: &Origin, to: &Target) -> Self {
        let mut rules = Vec::new();
        let candidates = [
            (0u8, from.folder.as_str(), to.folder.to_string_lossy()),
            (
                1u8,
                from.project_root.as_str(),
                to.project_root.to_string_lossy(),
            ),
            (2u8, from.home.as_str(), to.home.to_string_lossy()),
        ];
        for (priority, raw_from, raw_to) in candidates {
            let Some(clean_from) = normalise_root_path(raw_from, from.platform) else {
                continue;
            };
            let Some(clean_to) = normalise_root_path(&raw_to, to.platform) else {
                continue;
            };
            rules.push(PathRule {
                from: clean_from,
                to: clean_to,
                priority,
            });
        }
        // Longest origin prefix matches first; on equal length (for example
        // when the origin ran in its project root while the target continues
        // in a new worktree), the session folder wins over project root,
        // which wins over home.
        rules.sort_by(|a, b| {
            b.from
                .len()
                .cmp(&a.from.len())
                .then_with(|| a.priority.cmp(&b.priority))
        });
        Self {
            from_platform: from.platform,
            to_platform: to.platform,
            rules,
        }
    }

    /// Rewrites `value` if it is a single path starting with one of the
    /// mapped origin paths at a path boundary, returning `Some(rewritten)`.
    /// Returns `None` when no rule matches or when `value` contains newlines,
    /// NUL bytes or a URL scheme.
    pub fn rewrite_path(&self, value: &str) -> Option<String> {
        if value.contains(['\n', '\r', '\0']) || value.contains("://") {
            return None;
        }
        let candidate = if self.from_platform.is_windows() {
            strip_windows_verbatim(value)
        } else {
            value.into()
        };
        for rule in &self.rules {
            match match_prefix_for_platform(&candidate, &rule.from, self.from_platform) {
                PrefixMatch::AtBoundary(rest) => {
                    return Some(join_rewritten(
                        &rule.to,
                        rest,
                        self.from_platform,
                        self.to_platform,
                    ));
                }
                // A longer rule matched textually but was not followed by a
                // path boundary; do not fall back to a shorter rule such as
                // home.
                PrefixMatch::NoBoundary => return None,
                PrefixMatch::None => continue,
            }
        }
        None
    }

    /// Rewrites every JSON string value inside `value` (recursing into arrays
    /// and object values, leaving object keys unchanged) via
    /// [`Self::rewrite_path`]. Callers must pass only known path-bearing
    /// fields (such as `cwd` and tool inputs), never free-form prompts,
    /// assistant prose or command output. Returns the number of strings
    /// rewritten.
    pub fn rewrite_json(&self, value: &mut Value) -> usize {
        match value {
            Value::String(text) => match self.rewrite_path(text) {
                Some(rewritten) => {
                    *text = rewritten;
                    1
                }
                None => 0,
            },
            Value::Array(items) => items.iter_mut().map(|item| self.rewrite_json(item)).sum(),
            Value::Object(map) => map.values_mut().map(|v| self.rewrite_json(v)).sum(),
            Value::Null | Value::Bool(_) | Value::Number(_) => 0,
        }
    }
}

enum PrefixMatch<'a> {
    None,
    NoBoundary,
    AtBoundary(&'a str),
}

/// Strips a Windows verbatim prefix (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\server\share\...` -> `\\server\share\...`).
fn strip_windows_verbatim(path: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return std::borrow::Cow::Owned(format!(r"\\{rest}"));
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        return std::borrow::Cow::Borrowed(rest);
    }
    std::borrow::Cow::Borrowed(path)
}

/// Normalises an origin or target root path, returning `None` if it is
/// relative or a bare root with no segments (such as `/` or `C:\`).
fn normalise_root_path(raw: &str, platform: Platform) -> Option<String> {
    if platform.is_windows() {
        let stripped = strip_windows_verbatim(raw);
        let mut s = stripped.as_ref();
        while s.ends_with(['\\', '/']) {
            s = &s[..s.len() - 1];
        }
        let bytes = s.as_bytes();
        // Drive path with at least one segment: `C:\dir` or `C:/dir`.
        if bytes.len() >= 4
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && is_win_sep(bytes[2] as char)
            && !s[3..].is_empty()
        {
            return Some(s.replace('/', "\\"));
        }
        // UNC path with server and share: `\\server\share`.
        if let Some(rest) = s.strip_prefix(r"\\") {
            let mut parts = rest.split(['\\', '/']).filter(|part| !part.is_empty());
            if parts.next().is_some() && parts.next().is_some() {
                return Some(s.replace('/', "\\"));
            }
        }
        None
    } else {
        if !raw.starts_with('/') {
            return None;
        }
        let mut s = raw;
        while s.len() > 1 && s.ends_with('/') {
            s = &s[..s.len() - 1];
        }
        if s == "/" {
            return None;
        }
        Some(s.to_string())
    }
}

fn is_win_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

fn match_prefix_for_platform<'a>(
    candidate: &'a str,
    prefix: &str,
    platform: Platform,
) -> PrefixMatch<'a> {
    if platform.is_windows() {
        let mut cand_chars = candidate.char_indices();
        for p in prefix.chars() {
            let Some((_, c)) = cand_chars.next() else {
                return PrefixMatch::None;
            };
            let same = if is_win_sep(p) {
                is_win_sep(c)
            } else {
                p.to_lowercase().eq(c.to_lowercase())
            };
            if !same {
                return PrefixMatch::None;
            }
        }
        let rest = match cand_chars.next() {
            Some((idx, _)) => &candidate[idx..],
            None => "",
        };
        if rest.is_empty() || rest.starts_with(['\\', '/']) {
            PrefixMatch::AtBoundary(rest)
        } else {
            PrefixMatch::NoBoundary
        }
    } else {
        let Some(rest) = candidate.strip_prefix(prefix) else {
            return PrefixMatch::None;
        };
        if rest.is_empty() || rest.starts_with('/') {
            PrefixMatch::AtBoundary(rest)
        } else {
            PrefixMatch::NoBoundary
        }
    }
}

fn join_rewritten(
    to_prefix: &str,
    rest: &str,
    from_platform: Platform,
    to_platform: Platform,
) -> String {
    if rest.is_empty() {
        return to_prefix.to_string();
    }
    let mut out = String::with_capacity(to_prefix.len() + rest.len());
    out.push_str(to_prefix);
    if to_platform.is_windows() {
        for c in rest.chars() {
            out.push(if c == '/' { '\\' } else { c });
        }
    } else if from_platform.is_windows() {
        for c in rest.chars() {
            out.push(if c == '\\' { '/' } else { c });
        }
    } else {
        out.push_str(rest);
    }
    out
}

/// Why a carrying operation could not be completed, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A carried file path or conversation id is empty, absolute, escapes its
    /// root, collides under case folding, traverses a symlink, or is outside
    /// the harness's allow-list.
    InvalidPath { path: String, reason: String },
    /// The conversation could not be found in the harness's storage on this
    /// machine.
    NotFound(String),
    /// The conversation was written by a harness version or format that this
    /// machine cannot place.
    Incompatible(String),
    /// The carried conversation is not whole, or does not read as one of
    /// its harness's.
    Malformed(String),
    /// The conversation can go on in no folder of this machine.
    NotHere(String),
    /// Placing would overwrite a conversation already on this machine that
    /// has content the carried conversation lacks.
    Conflict(String),
    /// The harness binary or its version is not available on this machine.
    Unavailable(String),
    /// A filesystem read, write or removal failed.
    Io(String),
    /// Another harness-specific failure, described in plain words.
    Failed(String),
}

impl Error {
    /// Formats a filesystem error with plain-words context.
    pub fn io(context: impl fmt::Display, err: std::io::Error) -> Self {
        Self::Io(format!("{context}: {err}"))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidPath { path, reason } => {
                write!(f, "cannot carry path {path:?}: {reason}")
            }
            Error::NotFound(reason)
            | Error::Incompatible(reason)
            | Error::Malformed(reason)
            | Error::NotHere(reason)
            | Error::Conflict(reason)
            | Error::Unavailable(reason)
            | Error::Io(reason)
            | Error::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for Error {}

/// Optional part of [`crate::adapter::Harness`] for carrying a conversation
/// from one machine to another.
///
/// A harness that does not implement this part returns `None` from
/// [`crate::adapter::Harness::carry`] and sets `caps.carries` to `false`.
pub trait Carry: Send + Sync {
    /// Builds the harness's opaque [`Conversation`] handle from what the
    /// shared flow holds for a session on this machine: the harness's session
    /// id and the folder the session ran in.
    ///
    /// Read-only: must not modify any files or run hooks. Fails with
    /// [`Error::NotFound`] when no such conversation exists under
    /// `ctx.account_dir`, or [`Error::InvalidPath`] when `session` is not a
    /// valid id for this harness.
    fn conversation(
        &self,
        ctx: &CarryCtx,
        session: &str,
        folder: &Path,
    ) -> Result<Conversation, Error>;

    /// Returns the version of this harness installed on this machine, used
    /// both to stamp newly uploaded sessions and as `here` in
    /// [`Self::can_place`].
    ///
    /// Fails with [`Error::Unavailable`] when the harness is not installed or
    /// its version cannot be read. Must not modify any harness state or run
    /// hooks.
    fn version(&self, ctx: &CarryCtx) -> Result<Version, Error>;

    /// Reports whether a conversation written by harness version `from` can
    /// be placed onto a machine running version `here`.
    ///
    /// Pure and side-effect free: returns [`CanPlace::Yes`] when compatible,
    /// [`CanPlace::Warn`] with a plain-words caveat when placement can
    /// proceed with a warning, or [`CanPlace::No`] with a plain-words reason
    /// when placement must be refused.
    fn can_place(&self, from: &Version, here: &Version) -> CanPlace;

    /// Whether `conversation`, once placed, can go on in `folder` on this
    /// machine, or the plain-words reason it cannot, which the card shows
    /// as the harness not carrying it. Pure and side-effect free. A harness
    /// whose conversations go on in any folder keeps the default, yes.
    fn goes_on_in(&self, _conversation: &Conversation, _folder: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Whether this machine is ready to have `conversation` placed into
    /// `ctx.account_dir`, or the plain-words reason it is not. The card asks
    /// with no `carried`, before anything moves; the run asks again with the
    /// carried conversation once it is fetched, before the work is taken
    /// in, so a copy here can be weighed against it. Read-only: it writes,
    /// moves and removes nothing. [`Self::place`] still refuses on its own
    /// whatever this would. A harness with nothing to ask keeps the
    /// default, yes.
    fn ready_here(
        &self,
        _ctx: &CarryCtx,
        _conversation: &Conversation,
        _carried: Option<&Carried>,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Returns the files and harness-produced snapshots that make up
    /// `conversation` under `ctx.account_dir`, with how each entry grows.
    ///
    /// Read-only: must never create, modify or delete files on this machine,
    /// and must run no hooks. For a live database file (such as SQLite), the
    /// harness produces a consistent snapshot in [`Content::Bytes`] rather
    /// than exposing a raw file read that could tear or miss a WAL. Fails
    /// with [`Error::NotFound`] when the conversation does not exist under
    /// `ctx.account_dir`.
    fn take_out(&self, ctx: &CarryCtx, conversation: &Conversation) -> Result<TakenOut, Error>;

    /// Reports what placing `carried` under `ctx.account_dir` would cost
    /// beyond what [`Self::place`] promises, read once the carried files are
    /// here and before anything is changed.
    ///
    /// Read-only, and runs no hooks. [`CanPlace::Warn`] names in plain words
    /// what the user loses here by placing it; the caller shows that before
    /// going on, and [`Self::place`] may then do what it warned of once
    /// [`Target::agreed`] holds the warning.
    /// [`CanPlace::No`] says why it cannot be placed here.
    fn placing_costs(&self, ctx: &CarryCtx, carried: &Carried) -> CanPlace {
        let _ = (ctx, carried);
        CanPlace::Yes
    }

    /// Writes a carried conversation into this harness's folders under
    /// `ctx.account_dir` for `to`, rewrites known path fields from `from` to
    /// `to` (typically through [`PathMap`]), makes the harness able to find
    /// and resume the conversation (for example updating its index or
    /// database), and returns a [`Placed`] value ready to resume or undo.
    ///
    /// Promises every implementation keeps:
    /// - Validates the conversation id extracted from `carried.conversation`
    ///   (untrusted input that reaches paths and the resume command line).
    /// - Accepts only the paths this conversation's own [`Self::take_out`]
    ///   could produce for that validated id, refusing the whole payload with
    ///   [`Error::InvalidPath`] on any other path or on case-fold duplicates
    ///   ([`Carried::check_unique_paths`]) before writing anything.
    /// - Writes only inside the harness's own folders under `ctx.account_dir`
    ///   and never follows an existing symbolic link anywhere below that root.
    /// - Refuses incompatible versions with [`Error::Incompatible`] without
    ///   writing anything.
    /// - Handles an existing local conversation explicitly:
    ///   - older (local append files are byte prefixes of the carried files
    ///     and replaceable files are older, as when bringing a continued
    ///     session back to its home machine): extends or replaces them so
    ///     [`Self::unplace`] can restore them. A harness whose files only grow
    ///     appends the missing tails and replaces nothing;
    ///   - identical: either succeeds with nothing changed, or, for a harness
    ///     whose files only grow, refuses with [`Error::Conflict`] saying an
    ///     equal or newer copy is here;
    ///   - diverged or newer (local files contain anything the carried
    ///     conversation lacks): refuses with [`Error::Conflict`], untouched.
    /// - Calls `record_receipt(&receipt)?` before modifying any harness file
    ///   or index outside its own staging folder, so a crash or quit
    ///   mid-placement can be undone on the next start, stages writes so
    ///   validation or parsing errors never leave partial files, and commits
    ///   the primary file or index entry last.
    /// - Runs no harness hooks or side-effecting commands.
    fn place(
        &self,
        ctx: &CarryCtx,
        carried: &Carried,
        from: &Origin,
        to: &Target,
        record_receipt: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    ) -> Result<Placed, Error>;

    /// Undoes a [`Self::place`] that was not resumed (including one
    /// interrupted by a crash or quit after `record_receipt` succeeded).
    ///
    /// Removes files and index rows created by the placement, restores any
    /// older local files it replaced or extended, leaves every other
    /// conversation untouched, leaves a conversation that has grown since
    /// placement untouched, runs no hooks, and is safe to call again once
    /// already undone. What it leaves because it changed is named in an
    /// [`Error::Conflict`]. The caller never calls this after resuming the
    /// conversation, and calls [`Self::keep`] once it has resumed.
    fn unplace(&self, ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error>;

    /// Whether two handles name one conversation: the one placed and the one
    /// read back from this machine's folders. A harness whose handle holds a
    /// path that may be spelt more than one way compares it as one.
    fn same_conversation(&self, one: &Conversation, other: &Conversation) -> bool {
        one == other
    }

    /// Keeps a placing for good once its conversation has resumed or its
    /// home is claimed: nothing undoes it after this. The receipt is
    /// discarded ([`CarryCtx::discard_receipt`]), and a harness that kept
    /// earlier copies of replaced files for an undo removes them.
    fn keep(&self, ctx: &CarryCtx, placed: &Placed) -> Result<(), Error> {
        ctx.discard_receipt(placed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use serde_json::json;

    #[test]
    fn conversation_receipt_version_and_origin_round_trip_through_json() {
        let conv = Conversation::new(2, json!({ "id": "abc-123" }));
        assert_eq!(
            serde_json::from_str::<Conversation>(&serde_json::to_string(&conv).unwrap()).unwrap(),
            conv
        );
        assert_eq!(conv.version(), 2);
        assert_eq!(conv.data()["id"], "abc-123");

        let receipt = Receipt::new(1, json!({ "created": ["a.jsonl"] }));
        assert_eq!(
            serde_json::from_str::<Receipt>(&serde_json::to_string(&receipt).unwrap()).unwrap(),
            receipt
        );
        assert_eq!(receipt.version(), 1);

        let placed = Placed {
            conversation: conv,
            session: "abc-123".into(),
            receipt,
        };
        assert_eq!(
            serde_json::from_str::<Placed>(&serde_json::to_string(&placed).unwrap()).unwrap(),
            placed
        );

        let version = Version {
            release: "0.156.0".into(),
            format: Some("state_5".into()),
        };
        assert_eq!(version.to_string(), "0.156.0 (state_5)");
        assert_eq!(
            serde_json::from_str::<Version>(&serde_json::to_string(&version).unwrap()).unwrap(),
            version
        );

        let origin = Origin {
            project_root: "/Users/sam/code/chord".into(),
            folder: "/Users/sam/code/chord/.claude/worktrees/carry".into(),
            home: "/Users/sam".into(),
            platform: Platform::Macos,
        };
        assert_eq!(
            serde_json::from_str::<Origin>(&serde_json::to_string(&origin).unwrap()).unwrap(),
            origin
        );
        assert_eq!(
            serde_json::from_str::<Platform>("\"plan9\"").unwrap(),
            Platform::Unknown
        );
    }

    #[test]
    fn relative_path_validates_cross_platform_safety_and_case_fold_duplicates() {
        let good = RelativePath::new("projects/repo/session-1.jsonl").unwrap();
        assert_eq!(good.as_str(), "projects/repo/session-1.jsonl");
        assert_eq!(
            good.join_under(Path::new("base")),
            PathBuf::from("base")
                .join("projects")
                .join("repo")
                .join("session-1.jsonl")
        );

        for bad in [
            "",
            "/etc/passwd",
            "\\windows\\system32",
            "a\\b",
            "a/",
            "a//b",
            ".",
            "..",
            "...",
            ".. ",
            "./a",
            "a/./b",
            "a/../b",
            "../secret",
            "C:foo",
            "C:/foo",
            "file:stream",
            "bad\0name",
            "bad\nname",
            "a/bad<name>",
            "a/bad\"name",
            "a/bad|name",
            "a/bad?name",
            "a/bad*name",
            "x.jsonl.",
            "x.jsonl ",
            "CON",
            "con.jsonl",
            "dir/nul.txt",
            "dir/AUX",
            "dir/prn.db",
            "com1",
            "COM9.log",
            "lpt1.txt",
            "LPT9",
        ] {
            assert!(
                RelativePath::new(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
            let json = serde_json::to_string(bad).unwrap();
            assert!(
                serde_json::from_str::<RelativePath>(&json).is_err(),
                "expected deserialising {bad:?} to fail"
            );
        }

        let carried = Carried {
            conversation: Conversation::new(1, json!("id")),
            version: Version::new("1.0.0"),
            files: vec![
                CarriedFile {
                    path: RelativePath::new("sub/Chat.jsonl").unwrap(),
                    bytes: b"a".to_vec(),
                },
                CarriedFile {
                    path: RelativePath::new("sub/chat.jsonl").unwrap(),
                    bytes: b"b".to_vec(),
                },
            ],
        };
        assert!(matches!(
            carried.check_unique_paths(),
            Err(Error::InvalidPath { .. })
        ));
    }

    #[test]
    fn read_regular_under_reads_files_and_refuses_dirs_and_symlinks() {
        let dir = Scratch::new("carry-read-regular");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("chat.jsonl"), b"{\"ok\":true}\n").unwrap();

        let bytes =
            read_regular_under(dir.path(), &RelativePath::new("sub/chat.jsonl").unwrap()).unwrap();
        assert_eq!(bytes, b"{\"ok\":true}\n");

        // Refuses a directory named as a file.
        assert!(matches!(
            read_regular_under(dir.path(), &RelativePath::new("sub").unwrap()),
            Err(Error::InvalidPath { .. })
        ));

        // Refuses symlinks on both the leaf and any intermediate directory.
        #[cfg(unix)]
        {
            let outside = Scratch::new("carry-outside");
            std::fs::write(outside.join("secret.txt"), b"nope").unwrap();

            std::os::unix::fs::symlink(outside.join("secret.txt"), dir.join("leaf-link.txt"))
                .unwrap();
            assert!(matches!(
                read_regular_under(dir.path(), &RelativePath::new("leaf-link.txt").unwrap()),
                Err(Error::InvalidPath { .. })
            ));

            std::os::unix::fs::symlink(outside.path(), dir.join("dir-link")).unwrap();
            assert!(matches!(
                read_regular_under(
                    dir.path(),
                    &RelativePath::new("dir-link/secret.txt").unwrap(),
                ),
                Err(Error::InvalidPath { .. })
            ));
        }
    }

    #[test]
    fn path_map_rewrites_prefixes_without_falling_back_past_a_longer_textual_match() {
        let origin = Origin {
            project_root: "/Users/sam/code/chord".into(),
            folder: "/Users/sam/code/chord/.claude/worktrees/feat".into(),
            home: "/Users/sam".into(),
            platform: Platform::Macos,
        };
        let target = Target {
            project_root: PathBuf::from("/home/alex/dev/chord"),
            folder: PathBuf::from("/home/alex/dev/chord"),
            home: PathBuf::from("/home/alex"),
            platform: Platform::Linux,
            agreed: Vec::new(),
        };
        let map = PathMap::new(&origin, &target);

        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/.claude/worktrees/feat/src/lib.rs")
                .as_deref(),
            Some("/home/alex/dev/chord/src/lib.rs")
        );
        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/docs/README.md")
                .as_deref(),
            Some("/home/alex/dev/chord/docs/README.md")
        );
        assert_eq!(
            map.rewrite_path("/Users/sam/.config/tool.toml").as_deref(),
            Some("/home/alex/.config/tool.toml")
        );
        // Must not match partial directory names, commands, or fall back to
        // home when the project prefix matched textually without a boundary.
        assert_eq!(map.rewrite_path("/Users/samantha/notes.md"), None);
        assert_eq!(map.rewrite_path("/Users/sam/code/chord:12"), None);
        assert_eq!(map.rewrite_path("/Users/sam/code/chord is the repo"), None);
        assert_eq!(
            map.rewrite_path("cat /Users/sam/code/chord/README.md"),
            None
        );
        // Must not rewrite multi-line text or values containing URLs.
        assert_eq!(map.rewrite_path("/Users/sam/code/chord/a.rs\nline 2"), None);
        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/a.rs fails against https://host/x"),
            None
        );
    }

    #[test]
    fn path_map_prefers_target_folder_and_ignores_relative_or_bare_roots() {
        let map = PathMap::new(
            &Origin {
                project_root: "/Users/sam/code/chord/".into(),
                folder: "/Users/sam/code/chord".into(),
                home: "/".into(),
                platform: Platform::Macos,
            },
            &Target {
                project_root: PathBuf::from("/home/alex/chord"),
                folder: PathBuf::from("/home/alex/chord/.claude/worktrees/storage-meter"),
                home: PathBuf::from("/home/alex"),
                platform: Platform::Linux,
                agreed: Vec::new(),
            },
        );

        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/src/main.rs")
                .as_deref(),
            Some("/home/alex/chord/.claude/worktrees/storage-meter/src/main.rs")
        );
        // Bare `/` home was ignored, so unrelated absolute paths stay intact.
        assert_eq!(map.rewrite_path("/etc/hosts"), None);

        let relative = PathMap::new(
            &Origin {
                project_root: "relative/chord".into(),
                folder: "relative/chord".into(),
                home: "".into(),
                platform: Platform::Linux,
            },
            &Target {
                project_root: PathBuf::from("/home/alex/chord"),
                folder: PathBuf::from("/home/alex/chord"),
                home: PathBuf::from("/home/alex"),
                platform: Platform::Linux,
                agreed: Vec::new(),
            },
        );
        assert_eq!(relative.rewrite_path("relative/chord/a.rs"), None);
    }

    #[test]
    fn path_map_handles_cross_platform_separators_verbatim_prefixes_and_unicode_case() {
        let to_win = PathMap::new(
            &Origin {
                project_root: "/Users/sam/code/chord".into(),
                folder: "/Users/sam/code/chord".into(),
                home: "/Users/sam".into(),
                platform: Platform::Macos,
            },
            &Target {
                project_root: PathBuf::from(r"\\?\C:\Users\alex\code\chord"),
                folder: PathBuf::from(r"\\?\C:\Users\alex\code\chord"),
                home: PathBuf::from(r"C:\Users\alex"),
                platform: Platform::Windows,
                agreed: Vec::new(),
            },
        );
        // Verbatim `\\?\` on Target is stripped rather than leaked into transcripts.
        assert_eq!(
            to_win
                .rewrite_path("/Users/sam/code/chord/src/lib/core.ts")
                .as_deref(),
            Some(r"C:\Users\alex\code\chord\src\lib\core.ts")
        );

        let to_mac = PathMap::new(
            &Origin {
                project_root: r"\\?\C:\Users\Åsa\code\chord".into(),
                folder: r"C:\Users\Åsa\code\chord".into(),
                home: r"C:\Users\Åsa".into(),
                platform: Platform::Windows,
            },
            &Target {
                project_root: PathBuf::from("/Users/sam/code/chord"),
                folder: PathBuf::from("/Users/sam/code/chord"),
                home: PathBuf::from("/Users/sam"),
                platform: Platform::Macos,
                agreed: Vec::new(),
            },
        );
        // Matches verbatim prefix, forward slashes, and Unicode case folding.
        assert_eq!(
            to_mac
                .rewrite_path(r"\\?\C:\Users\åsa\code\chord\src\lib\core.ts")
                .as_deref(),
            Some("/Users/sam/code/chord/src/lib/core.ts")
        );
        assert_eq!(
            to_mac
                .rewrite_path("c:/users/åsa/code/chord/src/lib/core.ts")
                .as_deref(),
            Some("/Users/sam/code/chord/src/lib/core.ts")
        );
        assert_eq!(to_mac.rewrite_path(r"C:\Users\Åsa\code\chord:12"), None);
    }

    #[test]
    fn path_map_rewrites_nested_json_strings_and_leaves_keys_and_commands_alone() {
        let map = PathMap::new(
            &Origin {
                project_root: "/Users/sam/code/chord".into(),
                folder: "/Users/sam/code/chord".into(),
                home: "/Users/sam".into(),
                platform: Platform::Macos,
            },
            &Target {
                project_root: PathBuf::from("/home/alex/chord"),
                folder: PathBuf::from("/home/alex/chord"),
                home: PathBuf::from("/home/alex"),
                platform: Platform::Linux,
                agreed: Vec::new(),
            },
        );
        let mut record = json!({
            "cwd": "/Users/sam/code/chord",
            "tool": {
                "path": "/Users/sam/code/chord/src/adapter.rs",
                "command": "cargo test --manifest-path /Users/sam/code/chord/Cargo.toml",
                "files": ["/Users/sam/.gitconfig", 42, true, null],
            },
            "/Users/sam/code/chord": "keep-key",
        });

        assert_eq!(map.rewrite_json(&mut record), 3);
        assert_eq!(record["cwd"], "/home/alex/chord");
        assert_eq!(record["tool"]["path"], "/home/alex/chord/src/adapter.rs");
        assert_eq!(
            record["tool"]["command"],
            "cargo test --manifest-path /Users/sam/code/chord/Cargo.toml"
        );
        assert_eq!(record["tool"]["files"][0], "/home/alex/.gitconfig");
        assert_eq!(record["/Users/sam/code/chord"], "keep-key");
    }
}

#[cfg(all(test, unix))]
mod directory_review_tests {
    use super::*;
    use crate::scratch::Scratch;
    #[test]
    fn enumeration_and_recursion_stay_on_the_pinned_directory_after_a_swap() {
        let root = Scratch::new("carry-pinned-enumeration");
        std::fs::create_dir_all(root.join("own/nested")).unwrap();
        std::fs::write(root.join("own/nested/kept"), b"own").unwrap();
        std::fs::create_dir(root.join("outside")).unwrap();
        std::fs::write(root.join("outside/secret"), b"outside").unwrap();
        let directory = open_directory_under(&root, &RelativePath::new("own").unwrap()).unwrap();
        std::fs::rename(root.join("own"), root.join("moved")).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("own")).unwrap();
        assert_eq!(
            directory.entries(10).unwrap(),
            vec![("nested".into(), true)]
        );
        assert_eq!(
            directory.entries(10).unwrap(),
            vec![("nested".into(), true)],
            "enumeration rewinds the shared directory offset"
        );
        assert_eq!(
            directory.child("nested").unwrap().entries(10).unwrap(),
            vec![("kept".into(), false)]
        );
        assert!(open_regular_under(&root, &RelativePath::new("own/secret").unwrap()).is_err());
    }

    #[test]
    fn a_child_swapped_for_a_link_is_an_invalid_path() {
        let root = Scratch::new("carry-child-swap");
        std::fs::create_dir_all(root.join("own/child")).unwrap();
        std::fs::create_dir(root.join("outside")).unwrap();
        let directory = open_directory_under(&root, &RelativePath::new("own").unwrap()).unwrap();
        assert_eq!(directory.entries(10).unwrap(), vec![("child".into(), true)]);
        std::fs::rename(root.join("own/child"), root.join("kept")).unwrap();
        std::os::unix::fs::symlink(root.join("outside"), root.join("own/child")).unwrap();
        assert!(matches!(
            directory.child("child"),
            Err(Error::InvalidPath { .. })
        ));
    }
}

#[cfg(all(test, windows))]
mod sharing_review_tests {
    use super::*;
    use crate::scratch::Scratch;
    #[test]
    fn an_open_transcript_can_be_renamed_by_the_harness() {
        let root = Scratch::new("carry-leaf-sharing");
        std::fs::write(root.join("chat.jsonl"), b"{}\n").unwrap();
        let mut file =
            open_regular_under(&root, &RelativePath::new("chat.jsonl").unwrap()).unwrap();
        std::fs::rename(root.join("chat.jsonl"), root.join("old.jsonl")).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"{}\n");
    }

    #[test]
    fn a_staged_file_moves_without_replacing_into_a_folder_past_the_path_limit() {
        use std::io::Read;
        let root = crate::scratch::Scratch::new("carry-long-path");
        let mut directory = Directory::root(&root).unwrap();
        for _ in 0..3 {
            directory = directory.ensure_child(&"f".repeat(100)).unwrap();
        }
        let stage = Directory::root(&root)
            .unwrap()
            .ensure_child(".stage")
            .unwrap();
        stage.create_file("0", b"placed").unwrap();
        directory.rename_new(&stage, "0", "agent.jsonl").unwrap();
        stage.create_file("1", b"other").unwrap();
        assert!(matches!(
            directory.rename_new(&stage, "1", "agent.jsonl"),
            Err(Error::Conflict(_))
        ));
        let mut placed = String::new();
        directory
            .file("agent.jsonl", false)
            .unwrap()
            .read_to_string(&mut placed)
            .unwrap();
        assert_eq!(placed, "placed");
    }
}
