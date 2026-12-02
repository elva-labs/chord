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
//! A `409` is merged into the mirror and applied, and the write is made
//! again, at most [`ATTEMPTS`] times.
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
//! Everything read from the account is untrusted. A record that does not
//! open, does not read as a body, is over [`MOST_BODY`], has another id
//! than a single record's, a newer schema or an older version than the one
//! kept is skipped and reported in a [`Skipped`], and never applied.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Map, Value};

use super::body::{Body, Entry};
use super::kinds::{self, Part, Single, MAIN, SCHEMA, SINGLES};
use super::state::{self, Folder, Setup, State};
use crate::account_api::{self, Api};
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

/// The settings of this machine, as the engine reads and changes them.
pub trait Local: Send + Sync {
    /// The settings as they are, or none when the file cannot be read.
    fn read(&self) -> Option<Settings>;
    /// Lays a change made from the settings as they are over them, with no
    /// other change between; see [`settings::Store::update`].
    fn update(
        &self,
        change: &mut dyn FnMut(&Settings) -> Result<Value, String>,
    ) -> Result<Settings, String>;
}

impl Local for settings::Store {
    fn read(&self) -> Option<Settings> {
        let stored = self.load();
        (!stored.unreadable).then_some(stored.settings)
    }

    fn update(
        &self,
        change: &mut dyn FnMut(&Settings) -> Result<Value, String>,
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

/// The record sync of one account on this machine.
pub struct Engine {
    account: Id,
    folder: Folder,
    store: AccountStore,
    api: Arc<Api>,
    pub(super) local: Arc<dyn Local>,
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
/// synced for it, in the kinds whose switch is on. Answers whether any was.
pub(crate) fn stamp_local(state: &mut State, settings: &Settings, device: Id, now: u64) -> bool {
    stamp(state, settings, device, now, false)
}

/// Stamps every synced field of `settings` fresh, in the kinds whose switch
/// is on, so this machine's values win over every entry there is.
pub(crate) fn stamp_every(state: &mut State, settings: &Settings, device: Id, now: u64) {
    stamp(state, settings, device, now, true);
}

fn stamp(state: &mut State, settings: &Settings, device: Id, now: u64, every: bool) -> bool {
    let values = kinds::values(settings);
    let mut stamped = false;
    for single in SINGLES {
        if !switched_on(state, single.part) {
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
            mirror.body.fields.insert(
                field.to_string(),
                Entry::new(current.clone(), stamp, device),
            );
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
    mirror.version = mirror.version.max(version);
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
        }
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
        let Some(settings) = self.local.read() else {
            return Ok(false);
        };
        let device = self.this_device()?;
        let stamped = stamp_local(&mut locked.state, &settings, device, now);
        if stamped {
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
            .filter(|mirror| !mirror.pending.is_empty())
            .map(|mirror| mirror.changed_at.saturating_add(DEBOUNCE_MS))
            .min())
    }

    /// Writes each record with changes waiting whose last change is at
    /// least [`DEBOUNCE_MS`] old, or every one when `now_regardless`.
    /// Answers with the kinds written.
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
                        && (now_regardless || now >= mirror.changed_at.saturating_add(DEBOUNCE_MS))
                })
            })
            .collect();
        let mut written = Vec::new();
        for single in due {
            if self.write(single, now)? {
                written.push(single.kind);
            }
        }
        Ok(written)
    }

    /// Writes one record, merging and writing again on a conflict. Answers
    /// whether anything was written.
    fn write(&self, single: &Single, now: u64) -> Result<bool, Error> {
        for _ in 0..ATTEMPTS {
            let (version, body) = {
                let state = self.folder.peek()?;
                let Some(mirror) = state.mirror(single.kind, MAIN) else {
                    return Ok(false);
                };
                if mirror.pending.is_empty() {
                    return Ok(false);
                }
                (mirror.version, mirror.body.clone())
            };
            let (_, keys) = self.keys()?;
            let place = RecordPlace {
                account: &self.account,
                kind: single.kind,
                id: MAIN,
                version: version + 1,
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
                Ok(result) => {
                    let mut locked = self.folder.lock()?;
                    let mirror = locked.state.mirror_mut(single.kind, MAIN);
                    mirror.version = mirror.version.max(result.version);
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
                    let current = match current {
                        Some(current) => Some(current.into_record()),
                        None => match self.api.record(single.kind, MAIN) {
                            Ok(record) => Some(record),
                            Err(account_api::Error::NotFound) => None,
                            Err(error) => return Err(error.into()),
                        },
                    };
                    match current {
                        Some(record) => {
                            if let Taken::Skipped(skipped) = self.take_in(record, now)? {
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
                }
                Err(account_api::Error::SchemaNewer) => {
                    return Err(Error::SchemaNewer(single.kind));
                }
                Err(account_api::Error::TooLarge) => return Err(Error::TooLarge(single.kind)),
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::KeepsChanging(single.kind))
    }

    /// Opens a record read from the account and merges it in. A record of
    /// no kind this build syncs is left alone.
    fn take_in(&self, record: Record, now: u64) -> Result<Taken, Error> {
        let Some(single) = kinds::single(&record.kind) else {
            return Ok(Taken::Applied(false));
        };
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
            return skipped(Why::NewerSchema);
        }
        let envelope = match &record.body {
            Some(body) if !record.deleted => body,
            _ => {
                // A deleted record keeps its version, which the next write
                // replaces.
                let mut locked = self.folder.lock()?;
                let mirror = locked.state.mirror_mut(single.kind, MAIN);
                if record.version > mirror.version {
                    mirror.version = record.version;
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
        let Ok(json) = open_record(&keys, &place, envelope.as_slice()) else {
            return skipped(Why::DoesNotOpen);
        };
        let Ok(body) = Body::read(&json) else {
            return skipped(Why::NotABody);
        };
        match self.apply(single, record.version, &body, true, now)? {
            Some(applied) => Ok(Taken::Applied(applied)),
            None => skipped(Why::Older),
        }
    }

    /// Merges a body read at `version` into the mirror and lays what wins
    /// over the settings, with this machine's own changes stamped first
    /// when `stamp`. Answers whether anything was laid over the settings,
    /// or none when the version is below the one kept.
    pub(super) fn apply(
        &self,
        single: &Single,
        version: u64,
        body: &Body,
        stamp: bool,
        now: u64,
    ) -> Result<Option<bool>, Error> {
        let mut locked = self.folder.lock()?;
        let kept = locked
            .state
            .mirror(single.kind, MAIN)
            .map_or(0, |mirror| mirror.version);
        if version < kept {
            return Ok(None);
        }
        if version == kept && kept != 0 {
            return Ok(Some(false));
        }
        let device = self.this_device()?;
        let base = locked.state.clone();
        let stamp = stamp && base.setup == Setup::Done;
        let mut merged: Option<(State, Vec<&'static str>)> = None;
        let written = self
            .local
            .update(&mut |current| {
                let mut state = base.clone();
                if stamp {
                    stamp_local(&mut state, current, device, now);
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
    /// page holds has been applied.
    pub fn pull(&self, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let device = self.this_device()?;
        for _ in 0..MOST_PAGES {
            let state = self.folder.peek()?;
            if state.setup != Setup::Done {
                return Ok(pulled);
            }
            let page = match self.api.changes(state.feed, None) {
                Ok(page) => page,
                Err(account_api::Error::CursorExpired) => {
                    let parts = [Part::Look, Part::AgentsAndPreferences];
                    self.relist(&parts, now, &mut pulled)?;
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
                        if !switched_on(&self.folder.peek()?, single.part) {
                            continue;
                        }
                        self.note(self.take_in(record, now)?, single, &mut pulled);
                    }
                    Change::Device {
                        device_id,
                        removed: true,
                        ..
                    } if device_id == device => return Err(Error::Removed),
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
        let mut listing = Listing::default();
        let mut feed: Option<u64> = None;
        for single in SINGLES.iter().filter(|single| parts.contains(&single.part)) {
            let mut after: Option<String> = None;
            for _ in 0..MOST_PAGES {
                let page = self.api.records(Some(single.kind), after.as_deref())?;
                feed = Some(feed.map_or(page.feed, |feed| feed.min(page.feed)));
                for record in page.records {
                    if record.kind != single.kind {
                        continue;
                    }
                    match self.open(single, &record) {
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
        listing.feed = feed.unwrap_or(0);
        Ok(listing)
    }

    /// The body of a live record, none for a deleted one.
    fn open(&self, single: &Single, record: &Record) -> Result<Option<Body>, Why> {
        if record.id != MAIN {
            return Err(Why::WrongId);
        }
        if record.schema > SCHEMA {
            return Err(Why::NewerSchema);
        }
        let Some(envelope) = record.body.as_ref().filter(|_| !record.deleted) else {
            return Ok(None);
        };
        if envelope.as_slice().len() > MOST_BODY {
            return Err(Why::TooLarge);
        }
        let (_, keys) = self.keys().map_err(|_| Why::DoesNotOpen)?;
        let place = RecordPlace {
            account: &self.account,
            kind: single.kind,
            id: MAIN,
            version: record.version,
            schema: record.schema,
        };
        let json = open_record(&keys, &place, envelope.as_slice()).map_err(|_| Why::DoesNotOpen)?;
        Body::read(&json).map(Some).map_err(|_| Why::NotABody)
    }

    /// Lists the records of `parts` again and merges each in by time, then
    /// keeps the feed position the listing began at.
    pub(super) fn relist(
        &self,
        parts: &[Part],
        now: u64,
        pulled: &mut Pulled,
    ) -> Result<(), Error> {
        let listing = self.list(parts, &mut pulled.skipped)?;
        for (kind, (record, body)) in &listing.records {
            let Some(single) = kinds::single(kind) else {
                continue;
            };
            if let Some(applied) = self.apply(single, record.version, body, true, now)? {
                self.note(Taken::Applied(applied), single, pulled);
            }
        }
        let mut locked = self.folder.lock()?;
        locked.state.feed = listing.feed;
        locked.save()?;
        Ok(())
    }
}

/// The account's live single records, by kind, with their bodies.
#[derive(Default)]
pub(super) struct Listing {
    pub(super) records: BTreeMap<&'static str, (Record, Body)>,
    pub(super) feed: u64,
}
