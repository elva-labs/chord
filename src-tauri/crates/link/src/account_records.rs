//! The account's projects, sessions, look and themes on a device that only
//! reads them, which a phone does.
//!
//! [`Reader::refresh`] asks the account what changed and keeps the records
//! as they came, sealed, in one file in the app's folder. [`Reader::read`]
//! opens them in memory with the epoch keys the store holds, so nothing
//! opened is ever written, and works with no network. Nothing here writes
//! to the account, and nothing starts a loop or a timer.
//!
//! # Following the account
//!
//! The first refresh lists each kind whole and keeps the feed position the
//! first listing began at. Later ones read the change feed from there, and
//! list again when the account no longer has that position. A record never
//! goes back to an earlier version than the one held, deletions included,
//! so the account cannot bring an old one back. A record a whole listing
//! leaves out is dropped.
//!
//! When the feed says the account has a new key, or a record is sealed
//! under an epoch later than the ones held, the key is taken up through
//! [`keys::take_up`] before the position moves past it. A phone the account
//! removed, or a new key left out, loses its keys there, and its records
//! are deleted with them.
//!
//! # Reading
//!
//! Sessions are shown only of projects whose record has `sync` on. An
//! account that has had a new key can hold several `project` records of one
//! project, as the key takes part in the ids of those made under it. They
//! are read as one project, each field from the record that wrote it last,
//! and a session may name it by any of their ids.
//!
//! A project's identity, and the id each record is under, are held to the
//! same rules as on a computer, with the code of
//! [`account_sync`](crate::account_sync): a record is read only under an id
//! drawn from what it says it is.
//!
//! A record that cannot be used is left out and named in
//! [`Synced::skipped`]. The values of the look and the themes are given as
//! they are, and it is for the app to check what it draws with.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::account_api::{self, Api};
use crate::account_crypto::envelope::{epoch_of, RecordPlace};
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::{Change, Id, Record};
use crate::account_phone::keys;
use crate::account_signin::{self, Client, SignedOut, UnkeptKey};
use crate::account_sync::body::{Body, Stamp};
use crate::account_sync::ids::Ids;
use crate::account_sync::project::ProjectIdentity;
use crate::account_sync::session::Session;
use crate::account_sync::{open_body, Unopened};

const PROJECT: &str = "project";
const SESSION: &str = "session";
const LOOK: &str = "look";
const THEME: &str = "theme";

/// The kinds of record a reader keeps.
pub const KINDS: [&str; 4] = [PROJECT, SESSION, LOOK, THEME];

/// The id of the one `look` record.
const MAIN: &str = "main";

/// The latest schema of these kinds this build reads.
const SCHEMA: u32 = 1;

/// The shape of the file the records are kept in.
const FORMAT: u32 = 1;

/// The most pages one refresh reads of the feed, or of one kind's listing.
const MOST_PAGES: u32 = 64;

/// Why the records could not be refreshed or read. None of it holds a key
/// or anything from inside a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The phone has no keys to go on with.
    Keys(keys::Error),
    Api(account_api::Error),
    /// The account has an epoch that asking for its keys did not give.
    /// Nothing sealed under it is kept, and the next refresh asks again.
    UnknownEpoch(u32),
    /// The file the records are kept in could not be written or deleted.
    File(String),
    SignOut(account_signin::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Keys(error) => error.fmt(f),
            Error::Api(error) => error.fmt(f),
            Error::UnknownEpoch(epoch) => {
                write!(f, "the account did not give this device its epoch {epoch}")
            }
            Error::File(error) => write!(f, "the synced records' file: {error}"),
            Error::SignOut(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<keys::Error> for Error {
    fn from(error: keys::Error) -> Self {
        Error::Keys(error)
    }
}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        Error::Api(error)
    }
}

/// What a refresh brought.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// A record kept here was added, changed or dropped, or a key that
    /// opens more of them was taken up.
    pub records: bool,
    /// The account's devices may have changed since the last refresh.
    pub devices: bool,
}

/// A project of the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The id of its record, of the first made when it has several.
    pub id: String,
    /// The id of every record of it, `id` among them, and of a deleted one
    /// known to have been of it. Another device may name the project by any
    /// of these.
    pub ids: Vec<String>,
    pub name: String,
    /// The git remote that says which project it is, and the folder in the
    /// repository when it is not the whole of it.
    pub remote: String,
    pub subpath: Option<String>,
    /// Whether its sessions sync.
    pub sync: bool,
}

/// A theme made in the account's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Theme {
    pub name: String,
    /// Every field of the record that holds a value, as written.
    pub fields: Map<String, Value>,
}

/// What the records held here say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Synced {
    /// By name.
    pub projects: Vec<Project>,
    /// Of the projects that sync, the last used first. `project` is the
    /// [`Project::id`] of one of `projects`.
    pub sessions: Vec<Session>,
    /// Every field of the `look` record that holds a value, as written.
    pub look: Option<Map<String, Value>>,
    /// By name.
    pub themes: Vec<Theme>,
    pub skipped: Vec<Skipped>,
}

/// A record that is held and was left out of [`Synced`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub kind: String,
    pub id: String,
    pub version: u64,
    pub why: Why,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// A later Chord wrote it in a way this build does not read.
    NewerSchema,
    /// It does not open with the account's keys at its place.
    Sealed,
    /// It opens to something that is not a body, to one that does not hold
    /// what its kind must, or to one whose id is not drawn from what it is
    /// of.
    Malformed,
}

/// Which version of a record is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// 0 when the account has held no such record.
    pub version: u64,
    pub deleted: bool,
}

/// The records held, as they are kept in the file.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    format: u32,
    account: Id,
    /// The feed position the records are read up to.
    feed: u64,
    #[serde(with = "as_list")]
    records: BTreeMap<(String, String), Record>,
}

/// The records as a list, each of which names its own kind and id.
mod as_list {
    use super::{BTreeMap, Record};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        records: &BTreeMap<(String, String), Record>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(records.values())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<(String, String), Record>, D::Error> {
        Ok(Vec::<Record>::deserialize(deserializer)?
            .into_iter()
            .map(|record| ((record.kind.clone(), record.id.clone()), record))
            .collect())
    }
}

impl Kept {
    /// The records kept at `path` for `account`. None when there is no
    /// file, or one of another account or another format, or one that does
    /// not read; the account then lists them again.
    fn load(path: &Path, account: &Id) -> Option<Kept> {
        let kept: Kept = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (kept.format == FORMAT && kept.account == *account).then_some(kept)
    }

    /// Writes the records at `path`, replacing what was there whole.
    fn save(&self, path: &Path) -> Result<(), Error> {
        let write = || -> std::io::Result<()> {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let partial = path.with_extension("json.partial");
            let mut file = File::create(&partial)?;
            file.write_all(&serde_json::to_vec(self)?)?;
            file.sync_all()?;
            fs::rename(partial, path)
        };
        write().map_err(|error| Error::File(error.to_string()))
    }

    /// Takes in `record` unless the version held is the same or a later
    /// one. Answers whether it did.
    fn take(&mut self, record: Record) -> bool {
        let key = (record.kind.clone(), record.id.clone());
        let newer = self
            .records
            .get(&key)
            .is_none_or(|held| record.version > held.version);
        if newer {
            self.records.insert(key, record);
        }
        newer
    }
}

/// The records of the kinds this reads, from the account of a phone's
/// client. One is made for the app's folder and shared.
pub struct Reader {
    client: Client,
    path: PathBuf,
    /// Held through a refresh, so that they follow one another.
    turn: Mutex<()>,
    /// The records as last kept. Never held across a network call.
    kept: Mutex<Option<Arc<Kept>>>,
}

impl Reader {
    /// A reader of the account `client`, which must be a phone's, is in. Its
    /// file goes in the folder of the client's store.
    pub fn new(client: Client) -> Self {
        let path = client.store().folder().join("records.json");
        Reader {
            client,
            path,
            turn: Mutex::new(()),
            kept: Mutex::new(None),
        }
    }

    pub fn inbox_enabled(&self) -> bool {
        crate::account_inbox::enabled(&self.client)
    }

    /// Merge fresh project aliases in memory. Only the foreground reader
    /// advances the feed or writes the shared snapshot.
    pub(crate) fn fresh_projects(
        &self,
        api: &Api,
        account: &crate::account_store::Account,
    ) -> Result<Vec<Project>, account_api::Error> {
        use account_api::Error as ApiError;
        let mut listing = Kept::load(&self.path, account.id()).unwrap_or_else(|| Kept {
            format: FORMAT,
            account: *account.id(),
            feed: 0,
            records: BTreeMap::new(),
        });
        listing.records.retain(|(kind, _), _| kind == PROJECT);
        let mut after = None;
        for _ in 0..MOST_PAGES {
            let page = api.records(Some(PROJECT), after.as_deref())?;
            for record in page.records.into_iter().filter(|r| r.kind == PROJECT) {
                listing.take(record);
            }
            after = page.next;
            if after.is_none() {
                let keys = account
                    .epoch_keys()
                    .ok_or(ApiError::Invalid("project keys"))?;
                let key = account.key().ok_or(ApiError::Invalid("account key"))?;
                let ids = Ids::with_account_key(keys, key, account.id())
                    .ok_or(ApiError::Invalid("project ids"))?;
                let synced = opened(&listing, keys, Some(&ids));
                if !synced.skipped.is_empty() {
                    return Err(ApiError::Invalid("project aliases"));
                }
                return Ok(synced.projects);
            }
        }
        Err(ApiError::TooLarge)
    }

    /// Asks the account what changed since the last refresh and keeps it.
    /// Refreshes run one at a time, and [`read`](Self::read) goes on
    /// answering meanwhile. What came before a failure is kept.
    pub fn refresh(&self) -> Result<Refreshed, Error> {
        let _turn = lock(&self.turn);
        let mut refreshed = Refreshed::default();
        match self.follow(&mut refreshed) {
            Ok(()) => Ok(refreshed),
            Err(error) => match keys::held(&self.client) {
                Err(gone @ (keys::Error::Removed | keys::Error::NotPaired)) => {
                    self.delete()?;
                    Err(gone.into())
                }
                _ => Err(error),
            },
        }
    }

    /// Opens the records held and says what they hold. Empty before the
    /// first refresh. It makes no network call.
    pub fn read(&self) -> Result<Synced, Error> {
        self.read_cached().map(Option::unwrap_or_default)
    }

    /// Reads only an available record cache, distinguishing it from no readable file.
    pub fn read_cached(&self) -> Result<Option<Synced>, Error> {
        let record = keys::held(&self.client)?;
        Ok(
            match (self.kept(record.id()), record.epoch_keys(), record.key()) {
                (Some(kept), Some(keys), Some(key)) => {
                    let ids = Ids::with_account_key(keys, key, record.id());
                    Some(opened(&kept, keys, ids.as_ref()))
                }
                _ => None,
            },
        )
    }

    /// The version held of each record of `records`, named by kind and id,
    /// a deleted one's too, in the order asked. None for a kind that is not
    /// kept here. The keys and the records are read once for all of them.
    pub fn versions(&self, records: &[(&str, &str)]) -> Result<Vec<Option<Version>>, Error> {
        let record = keys::held(&self.client)?;
        let kept = self.kept(record.id());
        Ok(records
            .iter()
            .map(|&(kind, id)| {
                if !KINDS.contains(&kind) {
                    return None;
                }
                let held = kept
                    .as_ref()
                    .and_then(|kept| kept.records.get(&(kind.to_string(), id.to_string())));
                Some(Version {
                    version: held.map_or(0, |held| held.version),
                    deleted: held.is_some_and(|held| held.deleted),
                })
            })
            .collect())
    }

    /// Deletes the records held, so that the next refresh lists them anew.
    pub fn forget(&self) -> Result<(), Error> {
        let _turn = lock(&self.turn);
        self.delete()
    }

    /// Signs this phone out, which removes it from the account and deletes
    /// its keys, as [`Client::sign_out`] does, and deletes the records. It
    /// waits for a refresh under way.
    pub fn sign_out(&self) -> Result<SignedOut, Error> {
        let _turn = lock(&self.turn);
        let signed_out = self.client.sign_out(UnkeptKey::Delete);
        let deleted = self.delete();
        let signed_out = signed_out.map_err(Error::SignOut)?;
        deleted.map(|()| signed_out)
    }

    /// The records held of `account`, from the file the first time.
    fn kept(&self, account: &Id) -> Option<Arc<Kept>> {
        let mut kept = lock(&self.kept);
        if kept.as_ref().is_none_or(|kept| kept.account != *account) {
            *kept = Kept::load(&self.path, account).map(Arc::new);
        }
        kept.clone()
    }

    /// Keeps `next`, and writes the file when it is `new`: when its records
    /// or its feed position are not the ones the file has. A position left
    /// out of the file would have a restart read the same changes again,
    /// and list everything again once the account no longer has it.
    fn keep(&self, next: Kept, new: bool) -> Result<(), Error> {
        // The phone may have left the account while the network was asked.
        if *keys::held(&self.client)?.id() != next.account {
            return Err(keys::Error::NotPaired.into());
        }
        if new {
            next.save(&self.path)?;
        }
        *lock(&self.kept) = Some(Arc::new(next));
        Ok(())
    }

    fn delete(&self) -> Result<(), Error> {
        let mut kept = lock(&self.kept);
        *kept = None;
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(Error::File(error.to_string()))
            }
            _ => Ok(()),
        }
    }

    fn follow(&self, refreshed: &mut Refreshed) -> Result<(), Error> {
        let record = keys::held(&self.client)?;
        let account = *record.id();
        let mut latest = match record.epoch_keys() {
            Some(keys) => keys.latest().epoch(),
            None => self.take_up(refreshed)?,
        };
        let (_, api, _) = self.client.account_snapshot()?;
        let Some(mut held) = self.kept(&account) else {
            return self.list(&api, account, None, latest, refreshed);
        };
        for _ in 0..MOST_PAGES {
            let page = match api.changes(held.feed, None) {
                Ok(page) => page,
                Err(account_api::Error::CursorExpired) => {
                    return self.list(&api, account, Some(&held), latest, refreshed);
                }
                Err(error) => return Err(error.into()),
            };
            let more = page.more && page.next_since > held.feed;
            let mut next = Kept::clone(&held);
            let mut changed = false;
            let mut devices = false;
            let mut epoch = 0;
            for change in page.changes {
                match change {
                    Change::Record { record, .. } if KINDS.contains(&record.kind.as_str()) => {
                        epoch = epoch.max(sealed_under(&record));
                        changed |= next.take(record);
                    }
                    Change::Keys { epoch: new, .. } => {
                        epoch = epoch.max(new);
                        devices = true;
                    }
                    Change::Device { .. } => devices = true,
                    _ => {}
                }
            }
            if epoch > latest {
                latest = self.take_up_to(epoch, refreshed)?;
            }
            next.feed = next.feed.max(page.next_since);
            let moved = next.feed > held.feed;
            self.keep(next, changed || moved)?;
            refreshed.records |= changed;
            refreshed.devices |= devices;
            if !more {
                break;
            }
            match self.kept(&account) {
                Some(kept) => held = kept,
                None => break,
            }
        }
        Ok(())
    }

    /// Lists every kind and keeps what the account has, with the versions
    /// of `before` that are later. A kind whose listing does not end within
    /// [`MOST_PAGES`] drops nothing.
    fn list(
        &self,
        api: &Api,
        account: Id,
        before: Option<&Kept>,
        latest: u32,
        refreshed: &mut Refreshed,
    ) -> Result<(), Error> {
        let mut feed: Option<u64> = None;
        let mut epoch = 0;
        let mut listed = Kept {
            format: FORMAT,
            account,
            feed: 0,
            records: BTreeMap::new(),
        };
        let mut unfinished = Vec::new();
        for kind in KINDS {
            let mut after: Option<String> = None;
            let mut whole = false;
            for _ in 0..MOST_PAGES {
                let page = api.records(Some(kind), after.as_deref())?;
                feed = Some(feed.map_or(page.feed, |feed| feed.min(page.feed)));
                for record in page.records {
                    if record.kind == kind {
                        epoch = epoch.max(sealed_under(&record));
                        listed.take(record);
                    }
                }
                after = page.next;
                if after.is_none() {
                    whole = true;
                    break;
                }
            }
            if !whole {
                unfinished.push(kind);
            }
        }
        if epoch > latest {
            self.take_up_to(epoch, refreshed)?;
        }
        listed.feed = feed.unwrap_or(0);
        for (key, record) in before.into_iter().flat_map(|before| &before.records) {
            if listed.records.contains_key(key) || unfinished.contains(&key.0.as_str()) {
                listed.take(record.clone());
            }
        }
        let changed = before.is_none_or(|before| before.records != listed.records);
        // The position is kept with the listing: the file's own is one the
        // account no longer has.
        self.keep(listed, true)?;
        refreshed.records |= changed;
        refreshed.devices = true;
        Ok(())
    }

    /// Takes up the account's newest key, and answers its epoch.
    fn take_up(&self, refreshed: &mut Refreshed) -> Result<u32, Error> {
        keys::take_up(&self.client)?;
        refreshed.records = true;
        let record = keys::held(&self.client)?;
        Ok(record.epoch_keys().map_or(0, |keys| keys.latest().epoch()))
    }

    fn take_up_to(&self, epoch: u32, refreshed: &mut Refreshed) -> Result<u32, Error> {
        let latest = self.take_up(refreshed)?;
        if latest < epoch {
            return Err(Error::UnknownEpoch(epoch));
        }
        Ok(latest)
    }
}

impl fmt::Debug for Reader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reader").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The epoch a record is sealed under, 0 when it holds no envelope.
fn sealed_under(record: &Record) -> u32 {
    record
        .body
        .as_ref()
        .and_then(|body| epoch_of(body.as_slice()).ok())
        .unwrap_or(0)
}

/// The fields of `body` that hold a value.
pub(crate) fn values(body: &Body) -> Map<String, Value> {
    body.fields
        .iter()
        .filter(|(_, entry)| !entry.value.is_null())
        .map(|(field, entry)| (field.clone(), entry.value.clone()))
        .collect()
}

/// The records of one project, read as one.
struct Group {
    /// When the record its id is from was made, and the id.
    first: (Stamp, String),
    ids: Vec<String>,
    body: Body,
}

/// Opens the live records of `kept` and reads them. With no `ids`, which is
/// with no key of epoch 1, only the look is read: no other record's id can
/// be checked.
fn opened(kept: &Kept, keys: &EpochKeys, ids: Option<&Ids>) -> Synced {
    let mut synced = Synced::default();
    let mut groups: BTreeMap<ProjectIdentity, Group> = BTreeMap::new();
    let mut of_record: BTreeMap<String, ProjectIdentity> = BTreeMap::new();
    let drawn = |kind: &str, name: &str, id: &str| ids.is_some_and(|ids| ids.id(kind, name) == id);
    let mut sessions = Vec::new();
    for record in kept.records.values().filter(|record| !record.deleted) {
        let mut take = || -> Result<(), Why> {
            let body = open(kept, keys, record)?;
            let item = values(&body);
            match record.kind.as_str() {
                PROJECT => {
                    let entry = body.fields.get("identity").ok_or(Why::Malformed)?;
                    let identity = ProjectIdentity::from_value(&entry.value)
                        .filter(|of| ids.is_some_and(|ids| ids.draws(&record.id, of)))
                        .ok_or(Why::Malformed)?;
                    let made = (entry.stamp, record.id.clone());
                    of_record.insert(record.id.clone(), identity.clone());
                    match groups.get_mut(&identity) {
                        Some(group) => {
                            group.body.merge(&body);
                            group.ids.push(record.id.clone());
                            if made < group.first {
                                group.first = made;
                            }
                        }
                        None => {
                            let ids = vec![record.id.clone()];
                            let first = made;
                            groups.insert(identity, Group { first, ids, body });
                        }
                    }
                }
                SESSION => sessions.push(
                    Session::read(&item)
                        .filter(|session| drawn(SESSION, &session.token, &record.id))
                        .ok_or(Why::Malformed)?,
                ),
                LOOK if record.id == MAIN => synced.look = Some(item),
                THEME => {
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|name| drawn(THEME, name, &record.id))
                        .ok_or(Why::Malformed)?;
                    synced.themes.push(Theme {
                        name: name.to_string(),
                        fields: item,
                    });
                }
                _ => return Err(Why::Malformed),
            }
            Ok(())
        };
        if let Err(why) = take() {
            synced.skipped.push(Skipped {
                kind: record.kind.clone(),
                id: record.id.clone(),
                version: record.version,
                why,
            });
        }
    }
    // A deleted record no longer says what it was of. One under the id the
    // account key draws for a project held here was of that project.
    for (identity, group) in &mut groups {
        let Some(id) = ids.map(|ids| ids.project_id(identity)) else {
            continue;
        };
        let deleted = kept
            .records
            .get(&(PROJECT.to_string(), id.clone()))
            .is_some_and(|record| record.deleted);
        if deleted {
            of_record.insert(id.clone(), identity.clone());
            group.ids.push(id);
        }
    }
    let projects: BTreeMap<ProjectIdentity, Project> = groups
        .into_iter()
        .map(|(identity, group)| (identity.clone(), project(identity, group)))
        .collect();
    synced.sessions = sessions
        .into_iter()
        .filter_map(|mut session| {
            let project = projects.get(of_record.get(session.project.as_str())?)?;
            session.project = project.id.clone();
            project.sync.then_some(session)
        })
        .collect();
    synced
        .sessions
        .sort_by(|a, b| (b.used(), &a.token).cmp(&(a.used(), &b.token)));
    synced.projects = projects.into_values().collect();
    synced.projects.sort_by(|a, b| a.name.cmp(&b.name));
    synced.themes.sort_by(|a, b| a.name.cmp(&b.name));
    synced
}

fn open(kept: &Kept, keys: &EpochKeys, record: &Record) -> Result<Body, Why> {
    if record.schema > SCHEMA {
        return Err(Why::NewerSchema);
    }
    let envelope = record.body.as_ref().ok_or(Why::Sealed)?;
    let place = RecordPlace {
        account: &kept.account,
        kind: &record.kind,
        id: &record.id,
        version: record.version,
        schema: record.schema,
    };
    open_body(keys, &place, envelope.as_slice()).map_err(|error| match error {
        Unopened::Sealed(_) => Why::Sealed,
        Unopened::NotABody => Why::Malformed,
    })
}

fn project(identity: ProjectIdentity, group: Group) -> Project {
    let value = |field: &str| group.body.fields.get(field).map(|entry| &entry.value);
    Project {
        name: value("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map_or_else(|| identity.default_name(), str::to_string),
        sync: value("sync").and_then(Value::as_bool).unwrap_or(false),
        id: group.first.1,
        ids: group.ids,
        remote: identity.remote().to_string(),
        subpath: identity.subpath().map(str::to_string),
    }
}

#[cfg(test)]
#[path = "account_records/tests.rs"]
pub(crate) mod tests;

/// Opens a host's project listing with the same identity checks and merge
/// rules as a follower. No record or opened field is cached here.
pub fn listed_projects(
    account: Id,
    keys: &EpochKeys,
    ids: &Ids,
    records: Vec<Record>,
) -> Vec<Project> {
    let mut listing = Kept {
        format: FORMAT,
        account,
        feed: 0,
        records: BTreeMap::new(),
    };
    for record in records.into_iter().filter(|r| r.kind == PROJECT) {
        listing.take(record);
    }
    opened(&listing, keys, Some(ids)).projects
}
