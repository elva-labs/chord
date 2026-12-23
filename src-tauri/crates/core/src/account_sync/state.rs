//! What this machine keeps of its sync with one account, in a folder of
//! that account's own under the app's folder, `account/<account id in
//! hex>`, so signing out or switching accounts mixes nothing.
//!
//! The folder holds `sync.json`: the mirror, which is the last synced
//! body and version of each record, the settings values last seen beside
//! it, and which fields wait to be sent; this machine's position in the
//! change feed; its clock; and its sync switches. Nothing in it is secret:
//! the account key and the tokens stay in the keychain.
//!
//! The file is written whole to a file beside it and moved into place, so a
//! reader finds the state before a change or after it. Every change is made
//! under a lock on `sync.lock` in the same folder, which keeps apart every
//! engine on the account, in this process and in any other.
//!
//! The state as parsed is kept in memory and used for as long as the file is
//! the one it was read from, so looking at it costs a look at the file and
//! not a reading of it.
//!
//! What a build does not know in the file, a newer build's, is kept as it
//! came and written back. A file whose format is newer than this build's is
//! not used and not written.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{Read, Write};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::body::Body;
use super::clock::Clock;
use super::kinds::{Kind, KINDS, PROJECT, SCHEMA};
use crate::account_crypto::wire::is_valid_record_id;
use crate::account_crypto::wire::Id;
use crate::home;

/// The form of `sync.json` this build writes. A form a build cannot read
/// is a new number; adding a field is not.
pub const FORMAT: u32 = 1;

const STATE_FILE: &str = "sync.json";
const LOCK_FILE: &str = "sync.lock";
const ASIDE_FILE: &str = "set-aside.json";
const PENDING_DIR: &str = "pending";

/// Why the state could not be read or kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The folder or a file in it could not be read, written or locked.
    Io(String),
    /// `sync.json` is not the state this build writes, or is damaged.
    Corrupt,
    /// `sync.json` was written by a newer build in a form this one does
    /// not read.
    Newer(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(why) => write!(f, "the sync state could not be used: {why}"),
            Error::Corrupt => f.write_str("the sync state is damaged"),
            Error::Newer(format) => write!(
                f,
                "the sync state was written by a newer version of Chord (format {format})"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The folder kept for an account.
pub fn folder(home: &Path, account: &Id) -> PathBuf {
    home::account_folder(home, account)
}

/// Whether the machine has set its single records up with the account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setup {
    /// Nothing has been read from the account yet.
    #[default]
    Fresh,
    /// The account holds single records that differ from this machine's,
    /// and the user has not said which win.
    Choosing,
    /// Synced: records move both ways.
    Done,
}

/// This machine's switches for what it syncs, each on unless turned off.
/// The switches this build does not know are kept in `rest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Switches {
    #[serde(default = "on")]
    pub look: bool,
    #[serde(default = "on")]
    pub agents_and_preferences: bool,
    #[serde(default = "on", skip_serializing_if = "is_true")]
    pub sessions: bool,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Default for Switches {
    fn default() -> Self {
        Switches {
            look: true,
            agents_and_preferences: true,
            sessions: true,
            rest: Map::new(),
        }
    }
}

fn on() -> bool {
    true
}

fn is_true(flag: &bool) -> bool {
    *flag
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

fn is_false(flag: &bool) -> bool {
    !flag
}

/// What is kept of one record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mirror {
    /// The version last read or written, 0 for none.
    #[serde(default)]
    pub version: u64,
    /// The body as last merged: what the account held with this machine's
    /// changes laid over it.
    #[serde(default)]
    pub body: Body,
    /// Each field's value in the settings when it was last synced, which a
    /// change on this machine is told apart from.
    #[serde(default)]
    pub seen: BTreeMap<String, Value>,
    /// The fields changed on this machine and not yet written.
    #[serde(default)]
    pub pending: BTreeSet<String>,
    /// When the last of them was changed, in milliseconds.
    #[serde(default)]
    pub changed_at: u64,
    /// The highest schema the account was found to hold this record at
    /// above the one the build that read it writes, 0 for none. While it is
    /// above [`SCHEMA`] the record is neither stamped nor written; once a
    /// build writes it, the record is listed again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub passed_schema: u32,
    /// Whether the thing was removed on this machine and the record is yet
    /// to be deleted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleting: bool,
    /// Whether the account's record is deleted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    /// The latest opened deletion time, retained for re-creation even
    /// when it is outside the clock's margin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<super::body::Stamp>,
    /// Whether the account's record is gone without a deletion this
    /// machine acts on, and this machine keeps its copy. Only set with
    /// `gone`; the body is kept, so the copy can be written back whole.
    #[serde(default, skip_serializing_if = "is_false")]
    pub kept: bool,
    /// Whether the record as it waits to be written is over the size limit.
    /// It is not tried again until it changes on this machine.
    #[serde(default, skip_serializing_if = "is_false")]
    pub too_large: bool,
    /// The digest of what was last approved or applied here, for a kind
    /// that waits for approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<String>,
    /// The digest of what was last declined here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declined: Option<String>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Mirror {
    /// Whether the account holds this record at a schema newer than this
    /// build writes.
    pub fn held_newer(&self) -> bool {
        self.passed_schema > SCHEMA
    }

    /// Whether the record was passed over for a schema this build writes.
    pub fn passed_and_readable(&self) -> bool {
        self.passed_schema != 0 && self.passed_schema <= SCHEMA
    }
}

/// The whole of `sync.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub format: u32,
    #[serde(default)]
    pub setup: Setup,
    /// The position in the change feed everything before has been applied
    /// up to.
    #[serde(default)]
    pub feed: u64,
    #[serde(default)]
    pub clock: Clock,
    #[serde(default)]
    pub switches: Switches,
    /// The newest key epoch the feed announced. The feed is not read past
    /// it, and nothing is written, until the machine holds its key.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub epoch_wanted: u32,
    /// Whether the settings file was there when the records last met the
    /// settings. A file missing after that was lost or moved aside, and
    /// its defaults are not this machine's values.
    #[serde(default, skip_serializing_if = "is_false")]
    pub settings_file: bool,
    /// By kind, and within a kind by record id.
    #[serde(default)]
    pub records: BTreeMap<String, BTreeMap<String, Mirror>>,
    /// The content of the default workflow removed by a record from
    /// elsewhere, which a new workflow of the same content takes the
    /// default from; see [`super::items::follow_default`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_gone: Option<String>,
    /// Names made on this machine and on another apart, whose records met
    /// and were merged, until the user is told.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub met: Vec<Met>,
    /// Things whose records are gone from the account without a deletion
    /// this machine acts on, kept here, until the user removes them here
    /// or writes them back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<KeptCopy>,
    /// Whether the records gone before this machine checked deletions
    /// were looked at once: those whose things are still here are kept.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deletions_checked: bool,
    /// Transcript or work-snapshot stream ids reported removed from the account.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub removed_streams: BTreeSet<Id>,
    /// Superseded or aborted snapshot stream ids waiting to be deleted from
    /// the account, retried with backoff across restarts.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pending_delete_streams: BTreeSet<Id>,
    /// Shared cleanup retry deadline and failure count, in milliseconds.
    #[serde(default, skip_serializing_if = "no_delete_retry")]
    pub stream_delete_retry: (Option<u64>, u32),
    /// When each superseded work snapshot stream among the pending deletes
    /// may first be deleted, in milliseconds. Until then a machine that
    /// continued a session from it can still fetch it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stream_delete_not_before: BTreeMap<Id, u64>,
    /// Local upload checkpoints keyed by the encrypted session record's id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub conversations: BTreeMap<String, super::conversations::Checkpoint>,
    /// The kinds every build that read the feed up to `feed` knew. A
    /// build that does not know this field keeps it as it came while it
    /// moves the feed, so a position other than the one kept here means a
    /// build that may have passed over any kind read the feed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds_read: Option<KindsRead>,
    /// The device id this machine last synced under. Each sign-in after a
    /// sign-out gives it another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub this_device: Option<Id>,
    /// The device ids this machine synced under before, whose sessions are
    /// its own.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub earlier_devices: BTreeSet<Id>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// The kinds the feed was read for up to a position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindsRead {
    pub kinds: Vec<String>,
    pub feed: u64,
    /// Whether the `project` records read were taken under any id an
    /// earlier account key drew. A build that takes them only under the id
    /// its own key draws leaves this out when it moves the feed, and the
    /// projects count as unread.
    #[serde(default, skip_serializing_if = "is_false")]
    pub any_project_id: bool,
}

fn no_delete_retry(retry: &(Option<u64>, u32)) -> bool {
    *retry == (None, 0)
}

/// A thing kept on this machine whose record is gone from the account
/// without a deletion this machine acts on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptCopy {
    pub kind: String,
    pub id: String,
    pub name: String,
    /// When the record was found gone, in milliseconds.
    pub at: u64,
}

/// A name made on this machine and on another apart, whose two things
/// were merged into one record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Met {
    pub kind: String,
    pub id: String,
    pub name: String,
}

impl Default for State {
    fn default() -> Self {
        State {
            format: FORMAT,
            setup: Setup::default(),
            feed: 0,
            clock: Clock::default(),
            switches: Switches::default(),
            epoch_wanted: 0,
            settings_file: false,
            records: BTreeMap::new(),
            default_gone: None,
            met: Vec::new(),
            kept: Vec::new(),
            deletions_checked: false,
            removed_streams: BTreeSet::new(),
            pending_delete_streams: BTreeSet::new(),
            conversations: BTreeMap::new(),
            stream_delete_retry: (None, 0),
            stream_delete_not_before: BTreeMap::new(),
            kinds_read: None,
            this_device: None,
            earlier_devices: BTreeSet::new(),
            rest: Map::new(),
        }
    }
}

impl State {
    /// Journals `id` to be deleted no sooner than `not_before`. A stream
    /// already journaled keeps the time it was given first.
    pub fn delete_stream_after(&mut self, id: Id, not_before: u64) {
        self.pending_delete_streams.insert(id);
        self.stream_delete_not_before
            .entry(id)
            .or_insert(not_before);
    }

    /// Takes `id` out of the pending deletes. Answers whether it was in.
    pub fn keep_stream(&mut self, id: &Id) -> bool {
        self.stream_delete_not_before.remove(id);
        self.pending_delete_streams.remove(id)
    }

    /// Whether `id` may be deleted at `now` as far as its grace goes: once
    /// its not-before time has passed and a feed read that began at or
    /// after it, at `fed`, had its moves acted on.
    pub fn stream_deletable(&self, id: &Id, now: u64, fed: Option<u64>) -> bool {
        self.stream_delete_not_before
            .get(id)
            .is_none_or(|at| now >= *at && fed.is_some_and(|fed| fed >= *at))
    }

    /// Whether a `work` record that is not being deleted names `id` as its
    /// snapshot's stream.
    pub fn work_names_stream(&self, id: &Id) -> bool {
        self.records
            .get(super::kinds::WORK.kind)
            .into_iter()
            .flatten()
            .filter(|(_, mirror)| !mirror.deleting && !mirror.gone)
            .filter_map(|(_, mirror)| mirror.body.fields.get("snapshot"))
            .filter_map(|entry| entry.value.get("stream")?.as_str()?.parse::<Id>().ok())
            .any(|stream| stream == *id)
    }

    /// Moves the feed position to `feed` once this build has read the
    /// feed from the position kept: the kinds read up to `feed` are those
    /// read up to the position kept that this build knows as well, none
    /// when what was read up to it is not known.
    pub fn read_feed_to(&mut self, feed: u64) {
        let (kinds, any_project_id) = match &self.kinds_read {
            Some(read) if read.feed == self.feed => (
                read.kinds
                    .iter()
                    .filter(|kind| super::kinds::find(kind).is_some())
                    .cloned()
                    .collect(),
                read.any_project_id,
            ),
            _ => (Vec::new(), false),
        };
        self.feed = feed;
        self.kinds_read = Some(KindsRead {
            kinds,
            feed,
            any_project_id,
        });
    }

    /// Moves the feed position to `feed` once every kind this build knows
    /// was listed from a listing that began at it or before.
    pub fn listed_to(&mut self, feed: u64) {
        self.feed = feed;
        self.listed_all();
    }

    /// Notes that every kind this build knows was taken in up to the
    /// position kept.
    pub fn listed_all(&mut self) {
        let every: Vec<&'static Kind> = KINDS.iter().collect();
        self.read_kinds(&every);
    }

    /// Notes that `kinds` were taken in up to the position kept, beside
    /// those already read up to it.
    pub fn read_kinds(&mut self, kinds: &[&'static Kind]) {
        let unread = self.kinds_unread();
        let kinds: Vec<String> = KINDS
            .iter()
            .filter(|kind| !unread.contains(kind) || kinds.contains(kind))
            .map(|kind| kind.kind.to_string())
            .collect();
        self.kinds_read = Some(KindsRead {
            any_project_id: kinds.iter().any(|kind| kind == PROJECT.kind),
            kinds,
            feed: self.feed,
        });
    }

    /// The kinds this build knows that the feed was not read for up to
    /// the position kept: every kind when what was read is not known, and
    /// `project` when it was not read under every id.
    pub fn kinds_unread(&self) -> Vec<&'static Kind> {
        let (read, any_project_id): (&[String], bool) = match &self.kinds_read {
            Some(read) if read.feed == self.feed => (&read.kinds, read.any_project_id),
            _ => (&[], false),
        };
        KINDS
            .iter()
            .filter(|kind| {
                !read.iter().any(|known| known == kind.kind)
                    || (kind.kind == PROJECT.kind && !any_project_id)
            })
            .collect()
    }

    pub fn mirror(&self, kind: &str, id: &str) -> Option<&Mirror> {
        self.records.get(kind)?.get(id)
    }

    /// Notes that the thing of `kind` and `id` is kept here while its
    /// record is gone from the account.
    pub fn keep_copy(&mut self, kind: &str, id: &str, name: String, at: u64) {
        if self
            .kept
            .iter()
            .any(|kept| kept.kind == kind && kept.id == id)
        {
            return;
        }
        self.kept.push(KeptCopy {
            kind: kind.to_string(),
            id: id.to_string(),
            name,
            at,
        });
    }

    /// Forgets that the thing of `kind` and `id` is kept here.
    pub fn forget_copy(&mut self, kind: &str, id: &str) {
        self.kept
            .retain(|kept| !(kept.kind == kind && kept.id == id));
    }

    pub fn mirror_mut(&mut self, kind: &str, id: &str) -> &mut Mirror {
        self.records
            .entry(kind.to_string())
            .or_default()
            .entry(id.to_string())
            .or_default()
    }

    /// Reads a state from the text of `sync.json`.
    pub fn read(text: &str) -> Result<State, Error> {
        let value: Value = serde_json::from_str(text).map_err(|_| Error::Corrupt)?;
        let format = value
            .get("format")
            .and_then(Value::as_u64)
            .ok_or(Error::Corrupt)?;
        if format > u64::from(FORMAT) {
            return Err(Error::Newer(u32::try_from(format).unwrap_or(u32::MAX)));
        }
        serde_json::from_value(value).map_err(|_| Error::Corrupt)
    }

    pub fn text(&self) -> String {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        format!("{text}\n")
    }
}

/// The state folder of one account, and the lock that keeps its changes
/// apart. Clones share the state as last parsed.
#[derive(Debug, Clone)]
pub struct Folder {
    path: PathBuf,
    parsed: Parsed,
}

/// The state, read under the lock, which is held until this is dropped.
pub struct Locked {
    _file: File,
    path: PathBuf,
    parsed: Parsed,
    pub state: Draft,
}

/// The state under the lock: the one kept in memory until it is first
/// changed, and a copy of its own from then on, so a change that is not
/// saved is seen by no one else.
pub struct Draft(Arc<State>);

impl Deref for Draft {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

impl DerefMut for Draft {
    fn deref_mut(&mut self) -> &mut State {
        Arc::make_mut(&mut self.0)
    }
}

impl From<State> for Draft {
    fn from(state: State) -> Self {
        Draft(Arc::new(state))
    }
}

/// The state as last parsed, with the file it was parsed from.
#[derive(Debug, Clone, Default)]
struct Parsed(Arc<Mutex<Option<Known>>>);

type Known = (Stamp, Arc<State>);

impl Parsed {
    /// The state in the file at `path`, parsed only when the file is not
    /// the one parsed last: the defaults when there is no file.
    fn read(&self, path: &Path) -> Result<Arc<State>, Error> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Arc::default());
            }
            Err(error) => return Err(io(error)),
        };
        let stamp = Stamp::of(&file.metadata().map_err(io)?);
        // Held while the file is parsed, so those who ask at once parse it
        // once between them.
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, state)) = kept.as_ref() {
            if stamp.is_some() && stamp.as_ref() == Some(of) {
                return Ok(state.clone());
            }
        }
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(io)?;
        crate::tally::read(path);
        let state = Arc::new(State::read(&text)?);
        *kept = stamp.map(|stamp| (stamp, state.clone()));
        Ok(state)
    }

    /// Keeps `state` as what the file at `path` holds, for the one who
    /// wrote it there and still has the lock.
    fn wrote(&self, path: &Path, state: &Arc<State>) {
        let stamp = std::fs::metadata(path)
            .ok()
            .and_then(|meta| Stamp::of(&meta));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            stamp.map(|stamp| (stamp, state.clone()));
    }
}

/// What one written `sync.json` is told from another by.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    length: u64,
    #[cfg(unix)]
    file: (u64, u64),
    #[cfg(unix)]
    changed: (i64, i64),
}

impl Stamp {
    /// None for a file that cannot be told from one written after it.
    fn of(meta: &std::fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        let modified = meta.modified().ok()?;
        // Without the file's number, two files written within one tick of
        // the system's clock can look the same.
        if cfg!(not(unix)) {
            let age = SystemTime::now().duration_since(modified).ok()?;
            if age < Duration::from_millis(100) {
                return None;
            }
        }
        Some(Stamp {
            modified,
            length: meta.len(),
            #[cfg(unix)]
            file: (meta.dev(), meta.ino()),
            #[cfg(unix)]
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

impl Folder {
    pub fn new(home: &Path, account: &Id) -> Self {
        Folder {
            path: folder(home, account),
            parsed: Parsed::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Takes the lock, waiting for whoever holds it, and reads the state:
    /// the defaults when there is no file yet.
    pub fn lock(&self) -> Result<Locked, Error> {
        std::fs::create_dir_all(&self.path).map_err(io)?;
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.join(LOCK_FILE))
            .map_err(io)?;
        file.lock().map_err(io)?;
        let state = Draft(self.parsed.read(&self.path.join(STATE_FILE))?);
        Ok(Locked {
            _file: file,
            path: self.path.clone(),
            parsed: self.parsed.clone(),
            state,
        })
    }

    /// The state as it is, without waiting for the lock.
    pub fn peek(&self) -> Result<Arc<State>, Error> {
        self.parsed.read(&self.path.join(STATE_FILE))
    }

    /// What was set aside, oldest first.
    pub fn aside(&self) -> Vec<Value> {
        read_aside(&self.path)
    }

    /// Each record waiting for approval, as kept in `pending/`, by kind
    /// and id. A file that does not read is passed over.
    pub fn pending(&self) -> Vec<Value> {
        read_pending(&self.path)
    }

    /// The record of `kind` and `id` waiting for approval, if one is.
    pub fn waiting(&self, kind: &str, id: &str) -> Option<Value> {
        let text = std::fs::read_to_string(pending_path(&self.path, kind, id)?).ok()?;
        serde_json::from_str(&text).ok()
    }
}

fn read_pending(folder: &Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(folder.join(PENDING_DIR)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .filter_map(|text| serde_json::from_str(&text).ok())
        .collect()
}

/// The file a record waiting for approval is kept in, none for a kind or
/// record id that is not well formed. Neither holds a dot or a slash, so
/// the name is the record's alone.
fn pending_path(folder: &Path, kind: &str, id: &str) -> Option<PathBuf> {
    let kind_ok = !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    if !kind_ok || !is_valid_record_id(id) {
        return None;
    }
    Some(folder.join(PENDING_DIR).join(format!("{kind}.{id}.json")))
}

impl Locked {
    /// Writes the state whole and moves it into place.
    pub fn save(&self) -> Result<(), Error> {
        let path = self.path.join(STATE_FILE);
        write_whole(&path, &self.state.text())?;
        self.parsed.wrote(&path, &self.state.0);
        Ok(())
    }

    /// Adds what this machine held of the single records before taking
    /// the account's, with the time it was set aside, to the list kept in
    /// the folder.
    pub fn set_aside(&self, at: u64, values: Value) -> Result<(), Error> {
        let mut list = read_aside(&self.path);
        list.push(serde_json::json!({ "at": at, "values": values }));
        let text = serde_json::to_string_pretty(&list).unwrap_or_default();
        write_whole(&self.path.join(ASIDE_FILE), &text)
    }

    /// Keeps a record waiting for approval, in place of what waited for it
    /// before.
    pub fn keep_pending(&self, kind: &str, id: &str, waiting: &Value) -> Result<(), Error> {
        let Some(path) = pending_path(&self.path, kind, id) else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(waiting).unwrap_or_default();
        write_whole(&path, &text)
    }

    /// Each record waiting for approval; see [`Folder::pending`].
    pub fn pending(&self) -> Vec<Value> {
        read_pending(&self.path)
    }

    /// Drops what waits for approval of a record, if anything does.
    pub fn drop_pending(&self, kind: &str, id: &str) -> Result<(), Error> {
        let Some(path) = pending_path(&self.path, kind, id) else {
            return Ok(());
        };
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io(error)),
        }
    }

    /// Drops everything that waits for approval.
    pub fn drop_every_pending(&self) -> Result<(), Error> {
        match std::fs::remove_dir_all(self.path.join(PENDING_DIR)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io(error)),
        }
    }

    /// Sets the state back to that of an account never set up, keeping
    /// the clock, which never goes back, and the switches. Saves nothing.
    pub fn start_over(&mut self) {
        self.state = State {
            clock: self.state.clock,
            switches: self.state.switches.clone(),
            ..State::default()
        }
        .into();
    }
}

fn read_aside(folder: &Path) -> Vec<Value> {
    std::fs::read_to_string(folder.join(ASIDE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes `text` to a file beside `path`, on to disk, and moves it into
/// place. Under test it is not waited on to reach the disk, since a test's
/// folder is thrown away with it.
fn write_whole(path: &Path, text: &str) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let staged = path.with_extension("json.tmp");
    let written = File::create(&staged).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        if cfg!(test) {
            Ok(())
        } else {
            file.sync_all()
        }
    });
    if let Err(error) = written {
        let _ = std::fs::remove_file(&staged);
        return Err(io(error));
    }
    std::fs::rename(&staged, path).map_err(|error| {
        let _ = std::fs::remove_file(&staged);
        io(error)
    })
}

fn io(error: std::io::Error) -> Error {
    Error::Io(error.to_string())
}
