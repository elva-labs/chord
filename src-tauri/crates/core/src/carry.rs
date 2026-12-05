//! Taking a conversation out of a harness on one machine and placing it on
//! another, through one optional part of [`crate::adapter::Harness`].
//!
//! The shared sync and continue flow holds no harness ids and never reads a
//! harness's files directly. It looks up the harness by its registered id,
//! stores the harness's opaque [`Conversation`] handle and [`Version`] in the
//! encrypted session record, asks [`Carry::take_out`] which files belong to
//! the conversation and how each grows, and on another machine asks
//! [`Carry::can_place`], hands the decrypted files to [`Carry::place`], and
//! undoes the placement through [`Carry::unplace`] if continuing fails before
//! the session resumes.
//!
//! Every [`Carry::place`] implementation upholds four rules:
//!
//! 1. It writes only inside the harness's own folders for the target account.
//! 2. It refuses any file path that is absolute or climbs out of its root
//!    (enforced on construction by [`RelativePath`]).
//! 3. It never overwrites a conversation it did not place, and when the same
//!    conversation is already present and newer it refuses with
//!    [`Error::Conflict`] rather than replacing it.
//! 4. It runs no hooks or other actions the harness would trigger on its own.

use std::collections::HashMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Machine context handed to [`Carry`] calls on this machine.
pub struct CarryCtx<'a> {
    /// The harness's directory for the account on this machine, resolved from
    /// the harness's description and the account's configuration directory.
    pub account_dir: &'a Path,
    /// The captured environment on this machine, used when a harness needs to
    /// locate or invoke its binary (for example to read its version).
    pub vars: &'a HashMap<String, String>,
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

    /// Unwraps the harness-defined payload.
    pub fn into_data(self) -> Value {
        self.data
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

    /// A version identified by both its release string and a storage format
    /// tag.
    pub fn with_format(release: impl Into<String>, format: impl Into<String>) -> Self {
        Self {
            release: release.into(),
            format: Some(format.into()),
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
/// Guaranteed to be non-empty, never absolute, never climbing out of its root
/// (`..` or `.`), never containing backslashes, NUL bytes, drive prefixes or
/// NTFS stream colons. Deserialisation enforces the same checks.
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

    /// Converts an OS-native relative path into a normalised
    /// [`RelativePath`]. Rejects absolute paths, drive prefixes, `.`, `..`,
    /// non-UTF-8 components and unsafe characters.
    pub fn from_path(path: &Path) -> Result<Self, Error> {
        let mut parts = Vec::new();
        for component in path.components() {
            match component {
                Component::Normal(part) => {
                    let Some(text) = part.to_str() else {
                        return Err(Error::InvalidPath {
                            path: path.to_string_lossy().into_owned(),
                            reason: "path is not valid UTF-8".into(),
                        });
                    };
                    parts.push(text);
                }
                Component::Prefix(_) | Component::RootDir => {
                    return Err(Error::InvalidPath {
                        path: path.to_string_lossy().into_owned(),
                        reason: "path must be relative, not absolute".into(),
                    });
                }
                Component::CurDir => {
                    return Err(Error::InvalidPath {
                        path: path.to_string_lossy().into_owned(),
                        reason: "path must not contain `.` components".into(),
                    });
                }
                Component::ParentDir => {
                    return Err(Error::InvalidPath {
                        path: path.to_string_lossy().into_owned(),
                        reason: "path must not climb out of its root".into(),
                    });
                }
            }
        }
        Self::new(parts.join("/"))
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
    if path.contains('\0') {
        return Err(invalid("path must not contain a NUL byte"));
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
        if component.contains(':') {
            return Err(invalid("path must not contain `:`"));
        }
    }
    Ok(())
}

/// One file belonging to a conversation, named relative to
/// [`TakenOut::root`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: RelativePath,
    pub growth: Growth,
}

/// The on-disk files that make up a conversation on this machine, as returned
/// by [`Carry::take_out`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakenOut {
    /// The directory on this machine that every entry's path is relative to.
    pub root: PathBuf,
    /// The conversation's files under `root`, with how each grows.
    pub entries: Vec<Entry>,
}

impl TakenOut {
    /// Reads every entry under [`Self::root`] into a [`Carried`] payload.
    /// Refuses symbolic links so a link inside the harness directory cannot
    /// pull files from outside [`Self::root`].
    pub fn collect(&self, conversation: Conversation, version: Version) -> Result<Carried, Error> {
        let mut files = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let full = entry.path.join_under(&self.root);
            let meta = std::fs::symlink_metadata(&full)
                .map_err(|err| Error::io(format!("could not read {}", entry.path), err))?;
            if meta.file_type().is_symlink() {
                return Err(Error::InvalidPath {
                    path: entry.path.as_str().to_string(),
                    reason: "carried files must not be symbolic links".into(),
                });
            }
            let bytes = std::fs::read(&full)
                .map_err(|err| Error::io(format!("could not read {}", entry.path), err))?;
            files.push(CarriedFile {
                path: entry.path.clone(),
                bytes,
            });
        }
        Ok(Carried {
            conversation,
            version,
            files,
        })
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

/// The result of placing a carried conversation on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// The conversation handle to store in the session record and pass to
    /// later [`Carry::take_out`] calls on this machine.
    pub conversation: Conversation,
    /// The session id to hand to the harness's resume path
    /// ([`crate::adapter::Harness::resume`] or its integrated driver).
    pub session: String,
    /// Harness-private record of what [`Carry::place`] wrote or registered,
    /// read by [`Carry::unplace`] if continuing fails before resuming.
    receipt: Value,
}

impl Placed {
    /// Builds a placement result with a harness-private undo receipt.
    pub fn new(conversation: Conversation, session: impl Into<String>, receipt: Value) -> Self {
        Self {
            conversation,
            session: session.into(),
            receipt,
        }
    }

    /// The harness-private undo receipt recorded by [`Carry::place`].
    pub fn receipt(&self) -> &Value {
        &self.receipt
    }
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

    /// The primary path separator on this platform.
    pub const fn separator(self) -> char {
        match self {
            Platform::Windows => '\\',
            Platform::Macos | Platform::Linux | Platform::Unknown => '/',
        }
    }

    /// Whether this platform uses Windows path semantics (`\` or `/`
    /// separators and ASCII case-insensitive prefix matching).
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

/// Where a carried conversation is being placed on this machine.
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
}

/// Shared path rewriter a harness may call inside [`Carry::place`].
///
/// Rewrites strings that start with [`Origin`]'s session folder (worktree or
/// checkout), project root, or home folder to [`Target`]'s corresponding
/// path, matching the longest prefix first (with the session folder winning
/// ties over the project root, and the project root over the home folder),
/// and converting path separators inside the rewritten part when crossing
/// between Windows and POSIX platforms.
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
    /// machine.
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
            let clean_from = trim_trailing_sep(raw_from, from.platform);
            let clean_to = trim_trailing_sep(&raw_to, to.platform);
            if !clean_from.is_empty() && !clean_to.is_empty() {
                rules.push(PathRule {
                    from: clean_from.to_string(),
                    to: clean_to.to_string(),
                    priority,
                });
            }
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

    /// Rewrites `value` if it starts with one of the mapped origin paths at a
    /// path boundary, returning `Some(rewritten)`. Returns `None` when no
    /// prefix matches.
    pub fn rewrite_path(&self, value: &str) -> Option<String> {
        for rule in &self.rules {
            let Some(rest) = strip_prefix_for_platform(value, &rule.from, self.from_platform)
            else {
                continue;
            };
            return Some(join_rewritten(
                &rule.from,
                &rule.to,
                rest,
                self.from_platform,
                self.to_platform,
            ));
        }
        None
    }

    /// Rewrites every JSON string value inside `value` (recursing into arrays
    /// and object values, leaving object keys unchanged) that starts with one
    /// of the mapped origin paths. Returns the number of strings rewritten.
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

fn trim_trailing_sep(path: &str, platform: Platform) -> &str {
    if platform.is_windows() {
        let mut s = path;
        while s.len() > 1 && s.ends_with(['\\', '/']) {
            // Keep a drive root such as `C:\` intact.
            if s.len() == 3 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':' {
                break;
            }
            s = &s[..s.len() - 1];
        }
        s
    } else {
        let mut s = path;
        while s.len() > 1 && s.ends_with('/') {
            s = &s[..s.len() - 1];
        }
        s
    }
}

fn is_win_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

fn strip_prefix_for_platform<'a>(
    candidate: &'a str,
    prefix: &str,
    platform: Platform,
) -> Option<&'a str> {
    if prefix.is_empty() {
        return None;
    }
    if platform.is_windows() {
        let mut cand_chars = candidate.char_indices();
        for p in prefix.chars() {
            let (_, c) = cand_chars.next()?;
            let same = if is_win_sep(p) {
                is_win_sep(c)
            } else {
                p.eq_ignore_ascii_case(&c)
            };
            if !same {
                return None;
            }
        }
        let rest = match cand_chars.next() {
            Some((idx, _)) => &candidate[idx..],
            None => "",
        };
        if rest.is_empty() || prefix.ends_with(['\\', '/']) || rest.starts_with(['\\', '/']) {
            Some(rest)
        } else {
            None
        }
    } else {
        let rest = candidate.strip_prefix(prefix)?;
        if rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/') {
            Some(rest)
        } else {
            None
        }
    }
}

fn join_rewritten(
    from_prefix: &str,
    to_prefix: &str,
    rest: &str,
    from_platform: Platform,
    to_platform: Platform,
) -> String {
    if rest.is_empty() {
        return to_prefix.to_string();
    }
    let from_ends_sep = if from_platform.is_windows() {
        from_prefix.ends_with(['\\', '/'])
    } else {
        from_prefix.ends_with('/')
    };
    let to_ends_sep = if to_platform.is_windows() {
        to_prefix.ends_with(['\\', '/'])
    } else {
        to_prefix.ends_with('/')
    };
    let rest_starts_sep = if from_platform.is_windows() {
        rest.starts_with(['\\', '/'])
    } else {
        rest.starts_with('/')
    };

    let mut out = String::with_capacity(to_prefix.len() + rest.len() + 1);
    out.push_str(to_prefix);

    let trimmed_rest = if to_ends_sep && rest_starts_sep {
        &rest[1..]
    } else {
        if from_ends_sep && !rest_starts_sep && !to_ends_sep {
            out.push(to_platform.separator());
        }
        rest
    };

    if to_platform.is_windows() {
        for c in trimmed_rest.chars() {
            out.push(if c == '/' { '\\' } else { c });
        }
    } else if from_platform.is_windows() {
        for c in trimmed_rest.chars() {
            out.push(if c == '\\' { '/' } else { c });
        }
    } else {
        out.push_str(trimmed_rest);
    }

    out
}

/// Why a carrying operation could not be completed, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A carried file path is empty, absolute, escapes its root, or uses
    /// forbidden syntax.
    InvalidPath { path: String, reason: String },
    /// The conversation could not be found in the harness's storage on this
    /// machine.
    NotFound(String),
    /// The conversation was written by a harness version or format that this
    /// machine cannot place.
    Incompatible(String),
    /// Placing would overwrite a conversation already on this machine that
    /// was not placed here or has newer local turns.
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

    /// Lists the files that make up `conversation` under `ctx.account_dir`,
    /// returning the root directory they live under and each file's validated
    /// relative path and [`Growth`] mode.
    ///
    /// Read-only: must never create, modify or delete files on this machine,
    /// and must run no hooks. Fails with [`Error::NotFound`] when the
    /// conversation does not exist under `ctx.account_dir`.
    fn take_out(&self, ctx: &CarryCtx, conversation: &Conversation) -> Result<TakenOut, Error>;

    /// Writes a carried conversation into this harness's folders under
    /// `ctx.account_dir` for `to`, rewrites paths it knows from `from` to
    /// `to` (typically through [`PathMap`]), makes the harness able to find
    /// and resume the conversation (for example updating its index or
    /// database), and returns a [`Placed`] value ready to resume or undo.
    ///
    /// Promises every implementation keeps:
    /// - Writes only inside the harness's own folders for `ctx.account_dir`.
    /// - Refuses any file path that is invalid or escapes its root.
    /// - Never overwrites a conversation it did not place; when the same
    ///   conversation is already present and newer, returns
    ///   [`Error::Conflict`] without modifying it.
    /// - Refuses incompatible versions with [`Error::Incompatible`] without
    ///   writing anything.
    /// - Runs no harness hooks or side-effecting commands.
    /// - On failure, leaves no partial files or index entries behind.
    fn place(
        &self,
        ctx: &CarryCtx,
        carried: &Carried,
        from: &Origin,
        to: &Target,
    ) -> Result<Placed, Error>;

    /// Undoes a [`Self::place`] that was not resumed (for example when a
    /// later step of continuing failed or another machine took home first).
    ///
    /// Removes only what `placed` created or registered, leaves every other
    /// conversation untouched, runs no hooks, and is safe to call again if
    /// already undone.
    fn unplace(&self, ctx: &CarryCtx, placed: &Placed) -> Result<(), Error>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use serde_json::json;

    #[test]
    fn conversation_round_trips_version_and_opaque_data() {
        let conv = Conversation::new(2, json!({ "id": "abc-123", "slot": 7 }));
        let encoded = serde_json::to_string(&conv).unwrap();
        let decoded: Conversation = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, conv);
        assert_eq!(decoded.version(), 2);
        assert_eq!(decoded.data()["id"], "abc-123");
        assert_eq!(decoded.into_data()["slot"], 7);
    }

    #[test]
    fn version_and_origin_round_trip_through_json() {
        let plain = Version::new("2.1.0");
        assert_eq!(plain.to_string(), "2.1.0");
        assert_eq!(
            serde_json::from_str::<Version>(&serde_json::to_string(&plain).unwrap()).unwrap(),
            plain
        );

        let with_fmt = Version::with_format("0.156.0", "state_5");
        assert_eq!(with_fmt.to_string(), "0.156.0 (state_5)");
        assert_eq!(
            serde_json::from_str::<Version>(&serde_json::to_string(&with_fmt).unwrap()).unwrap(),
            with_fmt
        );

        let origin = Origin {
            project_root: "/Users/sam/code/chord".into(),
            folder: "/Users/sam/code/chord/.claude/worktrees/carry".into(),
            home: "/Users/sam".into(),
            platform: Platform::Macos,
        };
        let encoded = serde_json::to_string(&origin).unwrap();
        assert_eq!(serde_json::from_str::<Origin>(&encoded).unwrap(), origin);

        let future_platform: Platform = serde_json::from_str("\"plan9\"").unwrap();
        assert_eq!(future_platform, Platform::Unknown);
    }

    #[test]
    fn relative_path_accepts_clean_paths_and_rejects_escapes() {
        let good = RelativePath::new("projects/repo/session-1.jsonl").unwrap();
        assert_eq!(good.as_str(), "projects/repo/session-1.jsonl");
        let joined = good.join_under(Path::new("base"));
        assert_eq!(
            joined,
            PathBuf::from("base")
                .join("projects")
                .join("repo")
                .join("session-1.jsonl")
        );

        let from_os =
            RelativePath::from_path(&PathBuf::from("sessions").join("2026").join("rollout.jsonl"))
                .unwrap();
        assert_eq!(from_os.as_str(), "sessions/2026/rollout.jsonl");

        for bad in [
            "",
            "/etc/passwd",
            "\\windows\\system32",
            "a\\b",
            "a/",
            "a//b",
            ".",
            "..",
            "./a",
            "a/./b",
            "a/../b",
            "../secret",
            "C:foo",
            "C:/foo",
            "file:stream",
            "bad\0name",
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

        assert!(RelativePath::from_path(Path::new("/abs/file")).is_err());
        assert!(RelativePath::from_path(Path::new("a/../b")).is_err());
        assert!(RelativePath::from_path(Path::new("./a")).is_err());
    }

    #[test]
    fn path_map_rewrites_posix_paths_with_longest_prefix_and_boundary_checks() {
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
        };
        let map = PathMap::new(&origin, &target);

        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/.claude/worktrees/feat/src/lib.rs")
                .as_deref(),
            Some("/home/alex/dev/chord/src/lib.rs")
        );
        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/.claude/worktrees/feat")
                .as_deref(),
            Some("/home/alex/dev/chord")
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
        // Must not match partial directory names or commands that merely contain a path.
        assert_eq!(map.rewrite_path("/Users/samantha/notes.md"), None);
        assert_eq!(
            map.rewrite_path("cat /Users/sam/code/chord/README.md"),
            None
        );
    }

    #[test]
    fn path_map_prefers_target_folder_when_origin_ran_in_project_root() {
        let origin = Origin {
            project_root: "/Users/sam/code/chord/".into(),
            folder: "/Users/sam/code/chord".into(),
            home: "/Users/sam".into(),
            platform: Platform::Macos,
        };
        let target = Target {
            project_root: PathBuf::from("/home/alex/chord"),
            folder: PathBuf::from("/home/alex/chord/.claude/worktrees/storage-meter"),
            home: PathBuf::from("/home/alex"),
            platform: Platform::Linux,
        };
        let map = PathMap::new(&origin, &target);

        assert_eq!(
            map.rewrite_path("/Users/sam/code/chord/src/main.rs")
                .as_deref(),
            Some("/home/alex/chord/.claude/worktrees/storage-meter/src/main.rs")
        );
    }

    #[test]
    fn path_map_converts_separators_across_platforms() {
        let mac_origin = Origin {
            project_root: "/Users/sam/code/chord".into(),
            folder: "/Users/sam/code/chord".into(),
            home: "/Users/sam".into(),
            platform: Platform::Macos,
        };
        let win_target = Target {
            project_root: PathBuf::from(r"C:\Users\alex\code\chord"),
            folder: PathBuf::from(r"C:\Users\alex\code\chord"),
            home: PathBuf::from(r"C:\Users\alex"),
            platform: Platform::Windows,
        };
        let to_win = PathMap::new(&mac_origin, &win_target);
        assert_eq!(
            to_win
                .rewrite_path("/Users/sam/code/chord/src/lib/core.ts")
                .as_deref(),
            Some(r"C:\Users\alex\code\chord\src\lib\core.ts")
        );
        assert_eq!(
            to_win.rewrite_path("/Users/sam").as_deref(),
            Some(r"C:\Users\alex")
        );

        let win_origin = Origin {
            project_root: r"C:\Users\alex\code\chord".into(),
            folder: r"C:\Users\alex\code\chord".into(),
            home: r"C:\Users\alex".into(),
            platform: Platform::Windows,
        };
        let mac_target = Target {
            project_root: PathBuf::from("/Users/sam/code/chord"),
            folder: PathBuf::from("/Users/sam/code/chord"),
            home: PathBuf::from("/Users/sam"),
            platform: Platform::Macos,
        };
        let to_mac = PathMap::new(&win_origin, &mac_target);
        assert_eq!(
            to_mac
                .rewrite_path(r"C:\Users\alex\code\chord\src\lib\core.ts")
                .as_deref(),
            Some("/Users/sam/code/chord/src/lib/core.ts")
        );
        assert_eq!(
            to_mac
                .rewrite_path("c:/users/alex/code/chord/src/lib/core.ts")
                .as_deref(),
            Some("/Users/sam/code/chord/src/lib/core.ts")
        );
        assert_eq!(to_mac.rewrite_path(r"C:\Users\alexander\file.txt"), None);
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

        let rewritten = map.rewrite_json(&mut record);
        assert_eq!(rewritten, 3);
        assert_eq!(record["cwd"], "/home/alex/chord");
        assert_eq!(record["tool"]["path"], "/home/alex/chord/src/adapter.rs");
        assert_eq!(
            record["tool"]["command"],
            "cargo test --manifest-path /Users/sam/code/chord/Cargo.toml"
        );
        assert_eq!(record["tool"]["files"][0], "/home/alex/.gitconfig");
        assert_eq!(record["/Users/sam/code/chord"], "keep-key");
    }

    #[test]
    fn taken_out_collect_reads_files_and_rejects_missing_ones() {
        let dir = Scratch::new("carry-collect");
        std::fs::write(dir.join("chat.jsonl"), b"{\"cwd\":\"/a\"}\n").unwrap();
        let taken = TakenOut {
            root: dir.path().to_path_buf(),
            entries: vec![Entry {
                path: RelativePath::new("chat.jsonl").unwrap(),
                growth: Growth::Append,
            }],
        };
        let carried = taken
            .collect(Conversation::new(1, json!("s1")), Version::new("1.0.0"))
            .unwrap();
        assert_eq!(carried.files.len(), 1);
        assert_eq!(carried.files[0].bytes, b"{\"cwd\":\"/a\"}\n");

        let missing = TakenOut {
            root: dir.path().to_path_buf(),
            entries: vec![Entry {
                path: RelativePath::new("gone.jsonl").unwrap(),
                growth: Growth::Append,
            }],
        };
        let err = missing
            .collect(Conversation::new(1, json!("s1")), Version::new("1.0.0"))
            .unwrap_err();
        assert!(matches!(err, Error::Io(_)));
        assert!(err.to_string().contains("gone.jsonl"));
    }

    #[test]
    fn errors_format_in_plain_words() {
        assert!(Error::InvalidPath {
            path: "../x".into(),
            reason: "path must not climb out of its root".into(),
        }
        .to_string()
        .contains("climb out of its root"));
        assert_eq!(
            Error::NotFound("conversation not found".into()).to_string(),
            "conversation not found"
        );
        assert_eq!(
            Error::Incompatible("harness version is too old".into()).to_string(),
            "harness version is too old"
        );
        assert_eq!(
            Error::Conflict("a newer conversation is already here".into()).to_string(),
            "a newer conversation is already here"
        );
        assert_eq!(
            Error::Unavailable("harness is not installed".into()).to_string(),
            "harness is not installed"
        );
        assert_eq!(
            Error::Failed("index could not be updated".into()).to_string(),
            "index could not be updated"
        );
    }
}
