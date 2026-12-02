//! The engine: what moves a record between this machine's settings and the
//! account, one step at a time, each told the time. Nothing here waits or
//! starts a thread; [`super::run`] drives it.
//!
//! # From settings to records
//!
//! [`Engine::note_local`] compares each synced field of the settings with
//! the value last synced for it. A field that differs is stamped with the
//! clock and marked to send. [`Engine::flush`] writes each record whose
//! last change is at least [`DEBOUNCE_MS`] old: the body as merged, sealed
//! for the version the write will give it, naming the version it replaces.
//! A `409` is merged into the mirror and applied, the account's current
//! version is taken whatever its order, and the write is made again, at
//! most [`ATTEMPTS`] times. A record that fails to write does not hold up
//! the others. A record the account holds at a newer schema than this
//! build writes is neither stamped nor written until the build is updated.
//!
//! A settings file that is missing after it was there was lost or moved
//! aside: nothing is stamped from it and no record is laid over it, so its
//! defaults are not sent to every machine. Records wait until it is back.
//! A machine that never had the file syncs the defaults as its values.
//!
//! # From records to settings
//!
//! A record from the account is opened, read and merged field by field
//! into the mirror, and the fields whose winning value is not what the
//! settings hold are laid over the settings through the settings store, so
//! the windows hear of it as of any change. This happens under the settings
//! store's write lock with this machine's own changes stamped first, so a
//! change made on this machine is never overwritten unstamped. A value this
//! build does not take for its field is kept in the mirror and not applied.
//!
//! Nothing is taken in for a part whose switch is off, from the feed, a
//! listing or a conflict.
//!
//! Everything read from the account is untrusted. A record that does not
//! open, does not read as a body, is over [`MOST_BODY`], has another id
//! than a single record's, a newer schema or an older version than the one
//! kept is skipped and reported in a [`Skipped`], and never applied. A
//! record of a newer schema is noted, and listed again once the build
//! reads it; see [`Engine::catch_up`]. A deleted record read from the feed
//! changes nothing: its version is taken only from a conflict.
//!
//! A record sealed under a key epoch this machine does not hold, or a
//! feed change saying the account has new keys, stops the reading before
//! the position moves past it, and nothing is written until the machine
//! holds the new keys: see [`Error::NewKeys`].
//!
//! # Stopping
//!
//! [`Engine::halt`] makes a reading of the feed stop between pages and a
//! write between attempts, answering [`Error::Halted`]. A call to the
//! account already made runs to its end.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{Map, Value};

use super::body::{Body, Entry};
use super::kinds::{self, Part, Single, MAIN, SCHEMA, SINGLES};
use super::run::stops;
use super::state::{self, Folder, Setup, State};
use crate::account_api::{self, Api};
use crate::account_crypto;
use crate::account_crypto::envelope::{open_record, seal_record, RecordPlace};
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::{Change, Id, PutRecord, Record};
use crate::account_store::{self, AccountStore};
use crate::settings::{self, Settings};

/// How long after the last change to a record it is written.
pub const DEBOUNCE_MS: u64 = 2_000;
/// The largest record body, as an envelope, written or taken in.
pub const MOST_BODY: usize = 256 * 1024;
/// How many times a write is made at most when the record keeps changing
/// under it.
pub const ATTEMPTS: u32 = 5;
/// How many pages of the change feed one reading goes through at most.
const MOST_PAGES: u32 = 64;
const MISSING: &str = "the settings file is missing; synced settings are taken in once it is back";

/// The settings of this machine, as the engine reads and changes them.
pub trait Local: Send + Sync {
    /// The settings as they are: the defaults, not stored, when there is
    /// no file, and unreadable when the file cannot be read.
    fn read(&self) -> settings::Stored;
    /// Lays a change made from the settings as they are over them, with no
    /// other change between, telling the change whether they are the
    /// file's; see [`settings::Store::update`].
    fn update(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
    ) -> Result<Settings, String>;
}

impl Local for settings::Store {
    fn read(&self) -> settings::Stored {
        self.load()
    }

    fn update(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
    ) -> Result<Settings, String> {
        settings::Store::update(self, change)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Api(account_api::Error),
    State(state::Error),
    Store(account_store::Error),
    /// The settings could not be read or written; the text says why.
    Settings(String),
    /// The machine holds no account key, epoch keys or device id for the
    /// account.
    KeysNotHeld,
    /// A record of this kind sealed is over [`MOST_BODY`].
    TooLarge(&'static str),
    /// The account holds a newer schema of this kind than this build
    /// writes.
    SchemaNewer(&'static str),
    /// The record kept changing under [`ATTEMPTS`] writes.
    KeepsChanging(&'static str),
    /// The feed says this machine was removed from the account.
    Removed,
    /// The account has keys of this epoch, which the machine does not
    /// hold: the feed is not read past them and nothing is written until
    /// the machine has fetched them.
    NewKeys(u32),
    /// The records are not waiting for the user's choice.
    NotChoosing,
    /// [`Engine::halt`] was called.
    Halted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::State(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Settings(why) => write!(f, "the settings could not be synced: {why}"),
            Error::KeysNotHeld => f.write_str("this machine does not hold the account's keys"),
            Error::TooLarge(kind) => {
                write!(f, "the {kind} record is over the account's size limit")
            }
            Error::SchemaNewer(kind) => write!(
                f,
                "the account holds a newer form of the {kind} record; update Chord to sync it"
            ),
            Error::KeepsChanging(kind) => {
                write!(f, "the {kind} record kept changing while it was written")
            }
            Error::Removed => f.write_str("this machine was removed from the account"),
            Error::NewKeys(epoch) => write!(
                f,
                "the account has new keys (epoch {epoch}) this machine has not fetched yet"
            ),
            Error::NotChoosing => f.write_str("the account's records are not waiting for a choice"),
            Error::Halted => f.write_str("syncing was stopped"),
        }
    }
}

impl std::error::Error for Error {}

impl From<account_api::Error> for Error {
    fn from(error: account_api::Error) -> Self {
        Error::Api(error)
    }
}

impl From<state::Error> for Error {
    fn from(error: state::Error) -> Self {
        Error::State(error)
    }
}

impl From<account_store::Error> for Error {
    fn from(error: account_store::Error) -> Self {
        Error::Store(error)
    }
}

/// Why a record read from the account was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Its envelope does not open with the account's keys for its place.
    DoesNotOpen,
    /// It opened to something that is not a body.
    NotABody,
    /// Its body is over [`MOST_BODY`].
    TooLarge,
    /// A single kind's record with another id than `main`.
    WrongId,
    /// A schema newer than this build reads.
    NewerSchema,
    /// A version below the one this machine already has.
    Older,
}

/// A record read from the account and not applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub kind: String,
    pub id: String,
    pub version: u64,
    pub why: Why,
}

/// What one reading of the feed did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pulled {
    /// The kinds whose fields were laid over the settings.
    pub applied: Vec<&'static str>,
    pub skipped: Vec<Skipped>,
}

/// What taking a record in did.
enum Taken {
    Applied(bool),
    Skipped(Skipped),
}

/// The version a body is taken in at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    /// Read from the feed or a listing: passed over when below the version
    /// kept, and nothing new when the same.
    Read(u64),
    /// The account's current version, from a conflict: kept whatever its
    /// order, since it is the only version a write can name.
    Current(u64),
    /// The version kept, with the mirror's body laid over the settings
    /// again.
    Kept,
}

/// The record sync of one account on this machine.
pub struct Engine {
    account: Id,
    folder: Folder,
    store: AccountStore,
    api: Arc<Api>,
    pub(super) local: Arc<dyn Local>,
    halted: AtomicBool,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Engine({}, ..)", self.account)
    }
}

/// Whether a part's switch is on.
pub(crate) fn switched_on(state: &State, part: Part) -> bool {
    match part {
        Part::Look => state.switches.look,
        Part::AgentsAndPreferences => state.switches.agents_and_preferences,
    }
}

/// Stamps each synced field of `settings` that differs from the value last
/// synced for it, in the kinds whose switch is on and that this build
/// writes. Settings not `stored` are the defaults of a missing file, and
/// stamp nothing when the file was there before. Answers whether any was
/// stamped.
pub(crate) fn stamp_local(
    state: &mut State,
    settings: &Settings,
    stored: bool,
    device: Id,
    now: u64,
) -> bool {
    stamp(state, settings, stored, device, now, false)
}

/// Stamps every synced field of `settings` fresh, in the kinds whose switch
/// is on and that this build writes, so this machine's values win over
/// every entry there is.
pub(crate) fn stamp_every(state: &mut State, settings: &Settings, device: Id, now: u64) {
    stamp(state, settings, true, device, now, true);
}

fn stamp(
    state: &mut State,
    settings: &Settings,
    stored: bool,
    device: Id,
    now: u64,
    every: bool,
) -> bool {
    if !stored && state.settings_file {
        return false;
    }
    state.settings_file |= stored;
    let values = kinds::values(settings);
    let mut stamped = false;
    for single in SINGLES {
        if !switched_on(state, single.part)
            || state
                .mirror(single.kind, MAIN)
                .is_some_and(|mirror| mirror.held_newer())
        {
            continue;
        }
        let State { clock, records, .. } = state;
        let mirror = records
            .entry(single.kind.to_string())
            .or_default()
            .entry(MAIN.to_string())
            .or_default();
        for field in single.fields {
            let current = values.get(*field).cloned().unwrap_or(Value::Null);
            let entry = mirror.body.fields.get(*field);
            if !every {
                if mirror.seen.get(*field) == Some(&current) {
                    continue;
                }
                if entry.is_some_and(|entry| entry.value == current) {
                    mirror.seen.insert(field.to_string(), current);
                    continue;
                }
            }
            let stamp = clock.stamp_over(entry, now);
            mirror
                .body
                .set(field, Entry::new(current.clone(), stamp, device));
            mirror.seen.insert(field.to_string(), current);
            mirror.pending.insert(field.to_string());
            mirror.changed_at = now;
            stamped = true;
        }
    }
    stamped
}

/// Merges `incoming`, at `version`, into the mirror of `single`, and
/// answers with the change that lays its winning values over `current`,
/// and the fields it sets.
fn merge_in(
    state: &mut State,
    single: &Single,
    version: u64,
    incoming: &Body,
    current: &Settings,
    now: u64,
) -> (Value, Vec<&'static str>) {
    for entry in incoming.fields.values() {
        state.clock.observe(entry.stamp, now);
    }
    let mirror = state.mirror_mut(single.kind, MAIN);
    mirror.body.merge(incoming);
    mirror.version = version;
    let body = &mirror.body;
    mirror.pending.retain(|field| {
        let sent = incoming.fields.get(field);
        !sent.is_some_and(|sent| {
            body.fields
                .get(field)
                .is_some_and(|kept| kept.same_write(sent))
        })
    });
    let values = kinds::values(current);
    let mut change = Map::new();
    let mut fields = Vec::new();
    for field in single.fields {
        let Some(entry) = mirror.body.fields.get(*field) else {
            continue;
        };
        if mirror.pending.contains(*field) {
            continue;
        }
        let wanted = if entry.value.is_null() {
            kinds::removed_value(field)
        } else {
            entry.value.clone()
        };
        if values.get(*field) == Some(&wanted) {
            mirror.seen.insert(field.to_string(), wanted);
            continue;
        }
        if kinds::accepts(current, field, &wanted) {
            change.insert(field.to_string(), wanted);
            fields.push(*field);
        } else if let Some(value) = values.get(*field) {
            // Kept in the mirror and not applied: the value here is what a
            // change on this machine is told apart from.
            mirror.seen.insert(field.to_string(), value.clone());
        }
    }
    (Value::Object(change), fields)
}

impl Engine {
    pub fn new(
        home: &Path,
        account: Id,
        store: AccountStore,
        api: Arc<Api>,
        local: Arc<dyn Local>,
    ) -> Self {
        Engine {
            account,
            folder: Folder::new(home, &account),
            store,
            api,
            local,
            halted: AtomicBool::new(false),
        }
    }

    /// Makes the engine's reading and writing stop at the next page or
    /// attempt with [`Error::Halted`], until [`resume`](Self::resume).
    pub fn halt(&self) {
        self.halted.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.halted.store(false, Ordering::SeqCst);
    }

    fn go_on(&self) -> Result<(), Error> {
        if self.halted.load(Ordering::SeqCst) {
            Err(Error::Halted)
        } else {
            Ok(())
        }
    }

    /// Sets this account's sync state back to that of an account never
    /// set up, so the next start lists the account's records and, when
    /// they differ, asks the user again. Kept are the clock, the switches
    /// and what was set aside. Called when the account's keys change, as
    /// when the account was reset and joined again.
    pub fn start_over(&self) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        locked.start_over();
        locked.save()?;
        Ok(())
    }

    /// The single kinds the account holds at a newer schema than this
    /// build writes, which are neither written nor taken in until Chord
    /// is updated.
    pub fn newer_kinds(&self) -> Result<Vec<&'static str>, Error> {
        let state = self.folder.peek()?;
        Ok(SINGLES
            .iter()
            .filter(|single| {
                state
                    .mirror(single.kind, MAIN)
                    .is_some_and(|mirror| mirror.held_newer())
            })
            .map(|single| single.kind)
            .collect())
    }

    pub fn account(&self) -> &Id {
        &self.account
    }

    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    /// This machine's device id and the account's epoch keys, from the
    /// keychain.
    fn keys(&self) -> Result<(Id, EpochKeys), Error> {
        let record = self
            .store
            .account(&self.account)?
            .ok_or(Error::KeysNotHeld)?;
        if record.key().is_none() {
            return Err(Error::KeysNotHeld);
        }
        let device = *record.device().ok_or(Error::KeysNotHeld)?;
        let keys = record.epoch_keys().ok_or(Error::KeysNotHeld)?.clone();
        Ok((device, keys))
    }

    pub(super) fn this_device(&self) -> Result<Id, Error> {
        self.keys().map(|(device, _)| device)
    }

    /// Stamps the changes made to the synced settings on this machine since
    /// they were last synced. Answers whether there were any. Nothing is
    /// stamped before the records are set up, nor in a part switched off.
    pub fn note_local(&self, now: u64) -> Result<bool, Error> {
        let mut locked = self.folder.lock()?;
        if locked.state.setup != Setup::Done {
            return Ok(false);
        }
        let read = self.local.read();
        if read.unreadable {
            return Ok(false);
        }
        let device = self.this_device()?;
        let file_before = locked.state.settings_file;
        let stamped = stamp_local(&mut locked.state, &read.settings, read.stored, device, now);
        if stamped || locked.state.settings_file != file_before {
            locked.save()?;
        }
        Ok(stamped)
    }

    /// When the next write is due, in milliseconds, if any is waiting.
    pub fn next_write(&self) -> Result<Option<u64>, Error> {
        let state = self.folder.peek()?;
        if state.setup != Setup::Done {
            return Ok(None);
        }
        Ok(SINGLES
            .iter()
            .filter(|single| switched_on(&state, single.part))
            .filter_map(|single| state.mirror(single.kind, MAIN))
            .filter(|mirror| !mirror.pending.is_empty() && !mirror.held_newer())
            .map(|mirror| mirror.changed_at.saturating_add(DEBOUNCE_MS))
            .min())
    }

    /// Writes each record with changes waiting whose last change is at
    /// least [`DEBOUNCE_MS`] old, or every one when `now_regardless`.
    /// Answers with the kinds written. A record that fails to write does
    /// not keep the others from being written: the first failure is
    /// answered once every record was tried, unless it ends syncing.
    pub fn flush(&self, now: u64, now_regardless: bool) -> Result<Vec<&'static str>, Error> {
        let state = self.folder.peek()?;
        if state.setup != Setup::Done {
            return Ok(Vec::new());
        }
        let due: Vec<&Single> = SINGLES
            .iter()
            .filter(|single| switched_on(&state, single.part))
            .filter(|single| {
                state.mirror(single.kind, MAIN).is_some_and(|mirror| {
                    !mirror.pending.is_empty()
                        && !mirror.held_newer()
                        && (now_regardless || now >= mirror.changed_at.saturating_add(DEBOUNCE_MS))
                })
            })
            .collect();
        let mut written = Vec::new();
        let mut failed = None;
        for single in due {
            match self.write(single, now) {
                Ok(true) => written.push(single.kind),
                Ok(false) => {}
                Err(error) if stops(&error) => return Err(error),
                Err(error) => {
                    failed.get_or_insert(error);
                }
            }
        }
        match failed {
            Some(error) => Err(error),
            None => Ok(written),
        }
    }

    /// Notes that the account holds `kind` at `schema`, newer than this
    /// build writes.
    fn passed_over(&self, kind: &str, schema: u32) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        let mirror = locked.state.mirror_mut(kind, MAIN);
        if schema > mirror.passed_schema {
            mirror.passed_schema = schema;
            locked.save()?;
        }
        Ok(())
    }

    /// The epoch keys, unless the feed announced an epoch they do not
    /// hold yet.
    fn keys_for_writing(&self) -> Result<EpochKeys, Error> {
        let wanted = self.folder.peek()?.epoch_wanted;
        let (_, keys) = self.keys()?;
        if wanted > keys.latest().epoch() {
            return Err(Error::NewKeys(wanted));
        }
        Ok(keys)
    }

    /// Writes one record, merging and writing again on a conflict. Answers
    /// whether anything was written.
    fn write(&self, single: &Single, now: u64) -> Result<bool, Error> {
        for _ in 0..ATTEMPTS {
            self.go_on()?;
            let (version, body) = {
                let state = self.folder.peek()?;
                let Some(mirror) = state.mirror(single.kind, MAIN) else {
                    return Ok(false);
                };
                if mirror.pending.is_empty() || mirror.held_newer() {
                    return Ok(false);
                }
                (mirror.version, mirror.body.clone())
            };
            let keys = self.keys_for_writing()?;
            let Some(next) = version.checked_add(1) else {
                // No version follows the one kept: the account's is read.
                self.take_current(single, None, now)?;
                continue;
            };
            let place = RecordPlace {
                account: &self.account,
                kind: single.kind,
                id: MAIN,
                version: next,
                schema: SCHEMA,
            };
            let sealed = seal_record(&keys, &place, &body.to_json())
                .map_err(|_| Error::TooLarge(single.kind))?;
            if sealed.len() > MOST_BODY {
                return Err(Error::TooLarge(single.kind));
            }
            let put = PutRecord {
                if_version: version,
                schema: SCHEMA,
                body: sealed.into(),
            };
            match self.api.put_record(single.kind, MAIN, &put) {
                Ok(_) => {
                    // A write that names a version is answered with the
                    // one after it.
                    let mut locked = self.folder.lock()?;
                    let mirror = locked.state.mirror_mut(single.kind, MAIN);
                    mirror.version = next;
                    let kept = &mirror.body;
                    mirror.pending.retain(|field| {
                        let sent = body.fields.get(field);
                        !sent.is_some_and(|sent| {
                            kept.fields
                                .get(field)
                                .is_some_and(|kept| kept.same_write(sent))
                        })
                    });
                    locked.save()?;
                    return Ok(true);
                }
                Err(account_api::Error::Conflict { current }) => {
                    let current = current.map(|current| current.into_record());
                    self.take_current(single, current, now)?;
                }
                Err(account_api::Error::SchemaNewer) => {
                    self.passed_over(single.kind, SCHEMA + 1)?;
                    return Err(Error::SchemaNewer(single.kind));
                }
                Err(account_api::Error::TooLarge) => return Err(Error::TooLarge(single.kind)),
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::KeepsChanging(single.kind))
    }

    /// Takes in the account's current record of `single` after a write
    /// was refused, as the conflict named it or, when it named none or
    /// another record, as read again. The next write names its version.
    fn take_current(&self, single: &Single, named: Option<Record>, now: u64) -> Result<(), Error> {
        let current = match named {
            Some(record) if record.kind == single.kind && record.id == MAIN => Some(record),
            _ => match self.api.record(single.kind, MAIN) {
                Ok(record) => Some(record),
                Err(account_api::Error::NotFound) => None,
                Err(error) => return Err(error.into()),
            },
        };
        match current {
            Some(record) => {
                if let Taken::Skipped(skipped) = self.take_in(record, true, now)? {
                    if skipped.why == Why::NewerSchema {
                        return Err(Error::SchemaNewer(single.kind));
                    }
                }
            }
            None => {
                let mut locked = self.folder.lock()?;
                locked.state.mirror_mut(single.kind, MAIN).version = 0;
                locked.save()?;
            }
        }
        Ok(())
    }

    /// Opens a record read from the account and merges it in: from the
    /// feed, or the account's current one after a conflict when
    /// `current`. A record of no kind this build syncs, or of a part
    /// switched off, is left alone.
    fn take_in(&self, record: Record, current: bool, now: u64) -> Result<Taken, Error> {
        let Some(single) = kinds::single(&record.kind) else {
            return Ok(Taken::Applied(false));
        };
        if !switched_on(&self.folder.peek()?, single.part) {
            return Ok(Taken::Applied(false));
        }
        let skipped = |why| {
            Ok(Taken::Skipped(Skipped {
                kind: record.kind.clone(),
                id: record.id.clone(),
                version: record.version,
                why,
            }))
        };
        if record.id != MAIN {
            return skipped(Why::WrongId);
        }
        if record.schema > SCHEMA {
            self.passed_over(single.kind, record.schema)?;
            return skipped(Why::NewerSchema);
        }
        let envelope = match &record.body {
            Some(body) if !record.deleted => body,
            _ => {
                // A deleted record keeps its version, which the next write
                // names.
                if current {
                    let mut locked = self.folder.lock()?;
                    locked.state.mirror_mut(single.kind, MAIN).version = record.version;
                    locked.save()?;
                }
                return Ok(Taken::Applied(false));
            }
        };
        if envelope.as_slice().len() > MOST_BODY {
            return skipped(Why::TooLarge);
        }
        let (_, keys) = self.keys()?;
        let place = RecordPlace {
            account: &self.account,
            kind: single.kind,
            id: MAIN,
            version: record.version,
            schema: record.schema,
        };
        let json = match open_record(&keys, &place, envelope.as_slice()) {
            Ok(json) => json,
            Err(account_crypto::Error::UnknownEpoch(epoch)) => {
                return Err(self.wants_keys(epoch)?);
            }
            Err(_) => return skipped(Why::DoesNotOpen),
        };
        let Ok(body) = Body::read(&json) else {
            return skipped(Why::NotABody);
        };
        let at = if current {
            At::Current(record.version)
        } else {
            At::Read(record.version)
        };
        match self.apply(single, at, &body, true, now)? {
            Some(applied) => Ok(Taken::Applied(applied)),
            None => skipped(Why::Older),
        }
    }

    /// Notes that the account has keys of `epoch`, and answers the error
    /// that says so.
    fn wants_keys(&self, epoch: u32) -> Result<Error, Error> {
        let mut locked = self.folder.lock()?;
        if epoch > locked.state.epoch_wanted {
            locked.state.epoch_wanted = epoch;
            locked.save()?;
        }
        Ok(Error::NewKeys(epoch))
    }

    /// Merges a body taken in `at` a version into the mirror and lays what
    /// wins over the settings, with this machine's own changes stamped
    /// first when `stamp`. Answers whether anything was laid over the
    /// settings, or none when the version is below the one kept. Nothing
    /// is taken in for a part switched off.
    pub(super) fn apply(
        &self,
        single: &Single,
        at: At,
        body: &Body,
        stamp: bool,
        now: u64,
    ) -> Result<Option<bool>, Error> {
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, single.part) {
            return Ok(Some(false));
        }
        let mirror = locked.state.mirror(single.kind, MAIN);
        let kept = mirror.map_or(0, |mirror| mirror.version);
        let version = match at {
            At::Read(version) if version < kept => return Ok(None),
            At::Read(version) if version == kept && kept != 0 => return Ok(Some(false)),
            At::Read(version) | At::Current(version) => version,
            At::Kept if mirror.is_none() => return Ok(Some(false)),
            At::Kept => kept,
        };
        let device = self.this_device()?;
        let base = locked.state.clone();
        let stamp = stamp && base.setup == Setup::Done;
        let mut merged: Option<(State, Vec<&'static str>)> = None;
        let written = self
            .local
            .update(&mut |current, stored| {
                if base.settings_file && !stored {
                    // A file of the defaults would be sent as this
                    // machine's change.
                    return Err(MISSING.into());
                }
                let mut state = base.clone();
                state.settings_file |= stored;
                if stamp {
                    stamp_local(&mut state, current, stored, device, now);
                }
                let (change, fields) = merge_in(&mut state, single, version, body, current, now);
                merged = Some((state, fields));
                Ok(change)
            })
            .map_err(Error::Settings)?;
        let Some((mut state, fields)) = merged else {
            return Ok(Some(false));
        };
        let values = kinds::values(&written);
        let mirror = state.mirror_mut(single.kind, MAIN);
        for field in &fields {
            if let Some(value) = values.get(*field) {
                mirror.seen.insert(field.to_string(), value.clone());
            }
        }
        locked.state = state;
        locked.save()?;
        Ok(Some(!fields.is_empty()))
    }

    /// Reads the change feed from the position kept and takes in each
    /// record of a kind this build syncs whose switch is on. Everything else
    /// is passed over. The position is kept after each page, once what the
    /// page holds has been applied. A change of keys or a record sealed
    /// under an epoch the machine does not hold ends the reading with
    /// [`Error::NewKeys`] before the position moves past it.
    pub fn pull(&self, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let (device, keys) = self.keys()?;
        for _ in 0..MOST_PAGES {
            self.go_on()?;
            let state = self.folder.peek()?;
            if state.setup != Setup::Done {
                return Ok(pulled);
            }
            if state.epoch_wanted > keys.latest().epoch() {
                return Err(Error::NewKeys(state.epoch_wanted));
            }
            let page = match self.api.changes(state.feed, None) {
                Ok(page) => page,
                Err(account_api::Error::CursorExpired) => {
                    let parts = parts_on(&state);
                    self.relist(&parts, true, now, &mut pulled)?;
                    return Ok(pulled);
                }
                Err(error) => return Err(error.into()),
            };
            for change in page.changes {
                match change {
                    Change::Record { record, .. } => {
                        let Some(single) = kinds::single(&record.kind) else {
                            continue;
                        };
                        self.note(self.take_in(record, false, now)?, single, &mut pulled);
                    }
                    Change::Device {
                        device_id,
                        removed: true,
                        ..
                    } if device_id == device => return Err(Error::Removed),
                    Change::Keys { epoch, .. } if epoch > keys.latest().epoch() => {
                        return Err(self.wants_keys(epoch)?);
                    }
                    _ => {}
                }
            }
            let mut locked = self.folder.lock()?;
            if page.next_since > locked.state.feed {
                locked.state.feed = page.next_since;
                locked.save()?;
            }
            if !page.more || page.next_since <= state.feed {
                break;
            }
        }
        Ok(pulled)
    }

    fn note(&self, taken: Taken, single: &Single, pulled: &mut Pulled) {
        match taken {
            Taken::Applied(true) if !pulled.applied.contains(&single.kind) => {
                pulled.applied.push(single.kind);
            }
            Taken::Applied(_) => {}
            Taken::Skipped(skipped) => pulled.skipped.push(skipped),
        }
    }

    /// Every live record of the single kinds whose part is among `parts`,
    /// as the account lists them, and the feed position when the first
    /// listing began. Records that do not open are reported and left out.
    pub(super) fn list(
        &self,
        parts: &[Part],
        skipped: &mut Vec<Skipped>,
    ) -> Result<Listing, Error> {
        let kinds: Vec<&Single> = SINGLES
            .iter()
            .filter(|single| parts.contains(&single.part))
            .collect();
        self.list_kinds(&kinds, skipped)
    }

    fn list_kinds(&self, kinds: &[&Single], skipped: &mut Vec<Skipped>) -> Result<Listing, Error> {
        let mut listing = Listing::default();
        let mut feed: Option<u64> = None;
        for single in kinds {
            let mut after: Option<String> = None;
            for _ in 0..MOST_PAGES {
                self.go_on()?;
                let page = self.api.records(Some(single.kind), after.as_deref())?;
                feed = Some(feed.map_or(page.feed, |feed| feed.min(page.feed)));
                for record in page.records {
                    if record.kind != single.kind {
                        continue;
                    }
                    match self.open(single, &record)? {
                        Ok(Some(body)) => {
                            listing.records.insert(single.kind, (record, body));
                        }
                        Ok(None) => {}
                        Err(why) => skipped.push(Skipped {
                            kind: record.kind.clone(),
                            id: record.id.clone(),
                            version: record.version,
                            why,
                        }),
                    }
                }
                match page.next {
                    Some(next) => after = Some(next),
                    None => break,
                }
            }
        }
        listing.feed = match feed {
            Some(feed) => feed,
            // Listing nothing, the account's position is read from an
            // empty listing.
            None => self.api.records(Some(SINGLES[0].kind), None)?.feed,
        };
        Ok(listing)
    }

    /// The body of a live record, none for a deleted one, or why it is
    /// skipped. A record of a newer schema is noted; one sealed under an
    /// epoch the machine does not hold is [`Error::NewKeys`].
    fn open(&self, single: &Single, record: &Record) -> Result<Opened, Error> {
        if record.id != MAIN {
            return Ok(Err(Why::WrongId));
        }
        if record.schema > SCHEMA {
            self.passed_over(single.kind, record.schema)?;
            return Ok(Err(Why::NewerSchema));
        }
        let Some(envelope) = record.body.as_ref().filter(|_| !record.deleted) else {
            return Ok(Ok(None));
        };
        if envelope.as_slice().len() > MOST_BODY {
            return Ok(Err(Why::TooLarge));
        }
        let (_, keys) = self.keys()?;
        let place = RecordPlace {
            account: &self.account,
            kind: single.kind,
            id: MAIN,
            version: record.version,
            schema: record.schema,
        };
        let json = match open_record(&keys, &place, envelope.as_slice()) {
            Ok(json) => json,
            Err(account_crypto::Error::UnknownEpoch(epoch)) => {
                return Err(self.wants_keys(epoch)?);
            }
            Err(_) => return Ok(Err(Why::DoesNotOpen)),
        };
        Ok(Body::read(&json).map(Some).map_err(|_| Why::NotABody))
    }

    /// Lists the records of `parts` again and merges each in by time.
    /// When `move_feed`, the feed position becomes the one the listing
    /// began at.
    pub(super) fn relist(
        &self,
        parts: &[Part],
        move_feed: bool,
        now: u64,
        pulled: &mut Pulled,
    ) -> Result<(), Error> {
        let listing = self.list(parts, &mut pulled.skipped)?;
        self.merge_listing(&listing, now, pulled)?;
        if move_feed {
            let mut locked = self.folder.lock()?;
            locked.state.feed = listing.feed;
            locked.save()?;
        }
        Ok(())
    }

    fn merge_listing(&self, listing: &Listing, now: u64, pulled: &mut Pulled) -> Result<(), Error> {
        for (kind, (record, body)) in &listing.records {
            let Some(single) = kinds::single(kind) else {
                continue;
            };
            if let Some(applied) = self.apply(single, At::Read(record.version), body, true, now)? {
                self.note(Taken::Applied(applied), single, pulled);
            }
        }
        Ok(())
    }

    /// Takes in what an older build left alone, once the records are set
    /// up: lays each mirror's winning values over the settings again, so a
    /// value an older build did not take is taken once this one does, and
    /// lists again each kind passed over for a schema this build reads.
    /// The feed position stays where it is.
    pub fn catch_up(&self, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let readable: Vec<&Single> = {
            let mut locked = self.folder.lock()?;
            if locked.state.setup != Setup::Done {
                return Ok(pulled);
            }
            let readable: Vec<&Single> = SINGLES
                .iter()
                .filter(|single| {
                    locked
                        .state
                        .mirror(single.kind, MAIN)
                        .is_some_and(|mirror| mirror.passed_and_readable())
                })
                .collect();
            for single in &readable {
                locked.state.mirror_mut(single.kind, MAIN).passed_schema = 0;
            }
            if !readable.is_empty() {
                locked.save()?;
            }
            readable
        };
        for single in SINGLES.iter() {
            if let Some(applied) = self.apply(single, At::Kept, &Body::default(), true, now)? {
                self.note(Taken::Applied(applied), single, &mut pulled);
            }
        }
        let state = self.folder.peek()?;
        let readable: Vec<&Single> = readable
            .into_iter()
            .filter(|single| switched_on(&state, single.part))
            .collect();
        if !readable.is_empty() {
            let listing = self.list_kinds(&readable, &mut pulled.skipped)?;
            self.merge_listing(&listing, now, &mut pulled)?;
        }
        Ok(pulled)
    }
}

/// The parts whose switch is on.
pub(super) fn parts_on(state: &State) -> Vec<Part> {
    [Part::Look, Part::AgentsAndPreferences]
        .into_iter()
        .filter(|part| switched_on(state, *part))
        .collect()
}

/// A live record's body, none for a deleted one, or why it is skipped.
type Opened = Result<Option<Body>, Why>;

/// The account's live single records, by kind, with their bodies.
#[derive(Default)]
pub(super) struct Listing {
    pub(super) records: BTreeMap<&'static str, (Record, Body)>,
    pub(super) feed: u64,
}
