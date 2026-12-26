//! The engine: what moves a record between this machine and the account,
//! one step at a time, each told the time. Nothing here waits or starts a
//! thread; [`super::run`] drives it.
//!
//! # From this machine to records
//!
//! [`Engine::note_local`] compares each item this machine holds (see
//! [`super::items`]) with the values last synced for it. A field that
//! differs is stamped with the clock and marked to send. For a kind that
//! waits for approval other than `plugins`, a change here stamps every
//! field in which the item differs from the record, so this machine's item
//! wins whole. A named thing removed here marks its record to delete, and
//! a plugin removed here is written as removed. [`Engine::flush`] writes
//! each record whose last change is at least [`DEBOUNCE_MS`] old: the body
//! as merged, sealed for the version the write will give it, naming the
//! version it replaces, or a deletion naming that version, written as a
//! sealed tombstone whose time is later than every time of the copy it
//! deletes. A `409` is merged
//! into the mirror and applied, the account's current version is taken
//! whatever its order, and the write is made again, at most [`ATTEMPTS`]
//! times. A record that fails to write does not hold up the others; one
//! over [`MOST_BODY`], or a style sheet over [`MOST_STYLE`], is not tried
//! again until it changes here. Deleting a record changed elsewhere since
//! it was read, as a rename here that meets an edit there, first sets the
//! account's copy aside. A kind the
//! account holds at a newer schema than this build writes is neither
//! stamped nor written until the build is updated.
//!
//! A settings file that is missing after it was there was lost or moved
//! aside: nothing is stamped from it and no record is laid over it, so its
//! defaults are not sent to every machine. Records wait until it is back.
//! A machine that never had the file syncs the defaults as its values.
//!
//! # From records to this machine
//!
//! A record from the account is opened, read and merged field by field
//! into the mirror, and what wins is laid over this machine: the fields of
//! a `look`, `key-chords` or `prefs` record one by one, and the item of any
//! other record whole, through the settings store, so the windows hear of
//! it as of any change. This happens under the settings store's write lock
//! with this machine's own changes stamped first, so a change made on this
//! machine is never overwritten unstamped. What this build does not take
//! is kept in the mirror and not applied. A named record deleted on the
//! account removes its thing here only when its tombstone opens and is
//! later than every time this machine holds for the record, unless this
//! machine changed it and has not yet written the change, which then
//! writes the record again whole at new times. Any other deletion, and a
//! record a whole listing leaves out, marks the record gone and keeps the
//! thing here, listed by [`Engine::kept`] until the user removes it here
//! too or writes it back. A thing made again, or changed, here while its
//! record is gone is written whole at new times. A thing
//! made here, not yet written, whose name meets a record made elsewhere is
//! merged by field and listed by [`Engine::met`] for the user to be told.
//! The style sheet, plugins and harness manifests are laid only while
//! they are still what they were when the record was merged.
//!
//! A harness manifest file that is there and does not read is held back:
//! nothing is stamped from it and nothing laid over it, so a file being
//! edited neither spreads nor is overwritten. A manifests' folder that is
//! gone after it was there removes nothing anywhere: what was seen of it
//! is forgotten, and the records are laid again as onto a new machine.
//!
//! A record of a kind that waits for approval is laid over this machine
//! only when what it holds is what this machine holds already, or what the
//! user approved here; anything else waits, see [`super::approval`]. Every
//! way in goes through the one step that decides this: the feed, a
//! listing, a conflict, joining, a switch turned on and catching up.
//!
//! Nothing is taken in for a part whose switch is off, from the feed, a
//! listing or a conflict.
//!
//! Everything read from the account is untrusted. A record that does
//! not open, does not read as a body, is over [`MOST_BODY`], has an id
//! that is not well formed or another than a single record's, a newer
//! schema or an older version than the one kept is skipped and reported
//! in a [`Skipped`], and never applied. A named record whose name does
//! not draw its id is kept and never applied. A record of a newer
//! schema is noted, and listed again once the build reads it; see
//! [`Engine::catch_up`]. A deletion is decided before the schema. A
//! deleted single record read from the feed changes nothing: its
//! version is taken only from a conflict. A deleted named record this
//! machine never held changes nothing either.
//!
//! A record sealed under a key epoch this machine does not hold, or a
//! feed change saying the account has new keys, stops the reading before
//! the position moves past it, and nothing is written until the machine
//! holds the new keys: see [`Error::NewKeys`].
//!
//! # After a new account key
//!
//! The machine that made a new key writes every record sealed under an
//! older epoch again under the new one, as an ordinary write naming the
//! version it replaces: see [`Engine::rewrite`]. The keychain holds the
//! mark that asks for it from the save that takes the new key until a
//! whole listing finds nothing left, so a restart goes on where it was.
//!
//! # Stopping
//!
//! [`Engine::halt`] makes a reading of the feed stop between pages and a
//! write between attempts, answering [`Error::Halted`]. A call to the
//! account already made runs to its end.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Map, Value};

use super::approval::{self, Gate};
use super::body::{Body, Entry, Stamp};
use super::clock::Clock;
use super::items::{self, Fields, Harnesses, Here, Ids, Lay, Plugin, ProjectRecord};
use super::kinds::{self, Kind, Part, Shape, KINDS, MAIN, SCHEMA};
use super::projects;
use super::run::stops;
use super::state::{self, Folder, Mirror, Setup, State};
use crate::account_api::{self, Api};
use crate::account_crypto;
use crate::account_crypto::envelope::{
    open_record, open_tombstone, seal_record, seal_tombstone, RecordPlace,
};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::{
    is_valid_record_id, Change, Id, PutRecord, Record, TOMBSTONE_BYTES,
};
use crate::account_store::{self, AccountStore};
use crate::project::ProjectIdentity;
use crate::settings::{self, Settings};
use chord_link::account_sync::{open_body, Unopened};

/// How long after the last change to a record it is written.
pub const DEBOUNCE_MS: u64 = 2_000;
/// The largest record body, as an envelope, written or taken in.
pub const MOST_BODY: usize = 256 * 1024;
/// The schema a tombstone is sealed and sent with, whatever the record's.
pub const TOMBSTONE_SCHEMA: u32 = 1;
/// The longest style sheet that syncs, in bytes. Its record holds it as
/// JSON, where a quote, a backslash or a line break takes two bytes, with
/// padding and the envelope around it, all under [`MOST_BODY`].
pub const MOST_STYLE: usize = 96 * 1024;
/// How many times a write is made at most when the record keeps changing
/// under it.
pub const ATTEMPTS: u32 = 5;
/// How many pages of the change feed one reading goes through at most.
const MOST_PAGES: u32 = 64;
const MISSING: &str = "the settings file is missing; synced settings are taken in once it is back";

/// This machine, as the engine reads and changes it.
pub trait Local: Send + Sync {
    fn registry(&self) -> std::sync::Arc<crate::adapter::Registry>;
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
    /// The user's style sheet, empty for none, or why it is not synced.
    fn style(&self) -> Result<String, String> {
        Err("the style sheet is not synced here".into())
    }
    /// Writes the user's style sheet, empty to take it away.
    fn set_style(&self, _css: &str) -> Result<(), String> {
        Err("the style sheet is not synced here".into())
    }
    /// A page of the account's feed was read, which said whether messages
    /// wait for this machine.
    fn feed_read(&self, _mail: bool) {}
    /// The plugins installed, or none when they are not synced here.
    fn plugins(&self) -> Option<Vec<Plugin>> {
        None
    }
    /// Turns an installed plugin on or off.
    fn set_plugin(&self, _id: &str, _on: bool) -> Result<(), String> {
        Err("plugins are not synced here".into())
    }
    /// The harness manifests, or none when they are not synced here.
    fn harnesses(&self) -> Option<Harnesses> {
        None
    }
    /// Writes the harness manifest `id` with `text`, or removes it and its
    /// switch for none, where its file's bytes still hash as `was`, none
    /// for no file. It never turns one on.
    fn set_harness(
        &self,
        _id: &str,
        _text: Option<&str>,
        _was: Option<&str>,
    ) -> Result<(), String> {
        Err("harness manifests are not synced here".into())
    }
}

impl Local for settings::Store {
    fn registry(&self) -> std::sync::Arc<crate::adapter::Registry> {
        self.registry()
    }
    fn read(&self) -> settings::Stored {
        self.load()
    }

    fn update(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
    ) -> Result<Settings, String> {
        settings::Store::update(self, change)
    }

    fn style(&self) -> Result<String, String> {
        let styles = self.styles();
        match styles.problem {
            Some(problem) => Err(problem),
            None => Ok(styles.css),
        }
    }

    fn set_style(&self, css: &str) -> Result<(), String> {
        self.set_styles(css).map(|_| ())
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
    /// A record could not be sealed for its place.
    Seal(String),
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
    /// Nothing of that kind, id and digest waits for approval: it was
    /// approved, declined or changed since.
    NotWaiting,
    /// An answer to a change that waited can no longer be taken back: the
    /// change or this machine's copy moved since.
    NotAnswered,
    /// [`Engine::halt`] was called.
    Halted,
    /// Nothing of that kind and id is kept here over a record gone from
    /// the account.
    NotKept,
    /// The machine does not hold the account's epoch 1 key, which named
    /// records' ids are drawn from.
    NoFirstKey,
    /// The style sheet is over [`MOST_STYLE`] bytes, the most that syncs.
    /// It stays on this machine.
    StyleTooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Api(error) => error.fmt(f),
            Error::State(error) => error.fmt(f),
            Error::Store(error) => error.fmt(f),
            Error::Settings(why) => write!(f, "the settings could not be synced: {why}"),
            Error::KeysNotHeld => f.write_str("this machine does not hold the account's keys"),
            Error::Seal(why) => write!(f, "the record could not be sealed: {why}"),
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
            Error::NotWaiting => f.write_str("that change no longer waits for approval"),
            Error::NotAnswered => f.write_str("that answer can no longer be taken back"),
            Error::Halted => f.write_str("syncing was stopped"),
            Error::NotKept => f.write_str("that copy is no longer kept apart from the account"),
            Error::NoFirstKey => f.write_str("this machine does not hold the account's first key"),
            Error::StyleTooLarge => write!(
                f,
                "the style sheet is over {} KiB, the most that syncs; it stays on this machine",
                MOST_STYLE / 1024
            ),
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
    /// A single kind's record with another id than `main`, or a record kept
    /// in the mirror alone whose body does not read as one of its id.
    WrongId,
    /// A schema newer than this build reads.
    NewerSchema,
    /// A version below the one this machine already has.
    Older,
    /// A deleted record whose tombstone opened to something that is not
    /// one.
    NotATombstone,
    /// A deleted record whose tombstone is not later than every time this
    /// machine holds for the record.
    OlderTombstone,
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
    /// The kinds of the records laid over this machine.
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
    /// The version kept, with the mirror laid over this machine again.
    Kept,
}

/// What a record taken in holds.
#[derive(Debug, Clone, Copy)]
pub(super) enum Incoming<'a> {
    Body(&'a Body),
    /// The account's record is deleted by a tombstone that opened, made at
    /// this time.
    Deleted(Stamp),
    /// A deletion this machine acted on before, laid again.
    Gone,
    /// The account's record is gone without a deletion this machine acts
    /// on: one with no tombstone or one that did not open, or a record a
    /// whole listing leaves out. The copy here is kept.
    Unsealed,
}

impl Incoming<'_> {
    fn is_deletion(&self) -> bool {
        !matches!(self, Incoming::Body(_))
    }
}

/// What a deleted record's tombstone came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deletion {
    /// It opened, holding the time of the deletion.
    Sealed(Stamp),
    /// There was none, or it did not open: why, when it was there.
    Unsealed(Option<Why>),
}

/// Whether a tombstone made at `t` is later than every time `mirror`
/// holds: the copy last read and the changes not yet written alike.
pub(super) fn later_than_held(mirror: &Mirror, t: Stamp) -> bool {
    mirror.body.fields.values().all(|entry| t > entry.stamp)
}

/// Gives every field of `mirror`'s body a new time from `clock`, later
/// than `after` when given, and marks each to send, so the copy is
/// written whole and wins over any deletion it overrides.
pub(super) fn stamp_whole(
    mirror: &mut Mirror,
    clock: &mut Clock,
    device: Id,
    now: u64,
    after: Option<Stamp>,
) {
    let fields: Vec<String> = mirror.body.fields.keys().cloned().collect();
    for field in fields {
        let entry = mirror.body.fields[&field].clone();
        let mut stamp = clock.stamp_over(Some(&entry), now);
        if let Some(after) = after.filter(|after| stamp <= *after) {
            stamp = after.next();
        }
        mirror
            .body
            .set(&field, Entry::new(entry.value.clone(), stamp, device));
        mirror.pending.insert(field);
    }
    mirror.changed_at = now;
    mirror.too_large = false;
}

/// The time to seal a deletion of `body` at: later than every entry it
/// holds, one past an entry outside the margin.
fn deletion_time(clock: &mut Clock, body: &Body, now: u64) -> Stamp {
    body.fields
        .values()
        .map(|entry| clock.stamp_over(Some(entry), now))
        .max()
        .unwrap_or_else(|| clock.tick(now))
}

/// A tombstone's plaintext.
fn tombstone_json(t: Stamp) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "t": t.to_string() })).unwrap_or_default()
}

/// The time a tombstone's plaintext holds, none when it is not one.
fn read_tombstone(json: &[u8]) -> Option<Stamp> {
    let value: Value = serde_json::from_slice(json).ok()?;
    Stamp::parse(value.as_object()?.get("t")?.as_str()?)
}

/// The record sync of one account on this machine.
pub struct Engine {
    pub(super) home: PathBuf,
    account: Id,
    pub(super) folder: Folder,
    store: AccountStore,
    api: Arc<Api>,
    pub(super) local: Arc<dyn Local>,
    halted: AtomicBool,
    /// How many `pairing` changes the feed has carried since the engine
    /// was made, for the service to read the pairings when it moves.
    pairing_changes: AtomicU64,
    /// How many `transcript` or `account` changes the feed has carried
    /// since the engine was made, so storage usage refreshes when it moves.
    storage_changes: AtomicU64,
    /// How many `device` changes the feed has carried since the engine was
    /// made, for the service to read the machines' names when it moves.
    device_changes: AtomicU64,
    pub(crate) notification_changes: AtomicU64,
    /// Held through setting up the records, by the runner's start and the
    /// user's choice alike, so the runner does not finish a setup a
    /// choice is in the middle of.
    pub(super) setting_up: Mutex<()>,
    pub(super) starter_checks: Mutex<super::sessions::StarterChecks>,
    /// Where the rewrite goes on from in the next pass, once a pass read
    /// its most pages.
    rewriting: Mutex<Option<Rewriting>>,
    /// The harness manifests a deletion from the account removed here, by
    /// record id, with the machine the account says deleted it, for the
    /// settings to say. A label only: records are not signed per machine.
    harnesses_removed: Mutex<BTreeMap<String, Id>>,
}

/// A file lock protecting an upload from cleanup in any local process. It is
/// let go of as the lease drops, whoever else has the file open: a child
/// process forked on another thread holds a copy of the descriptor until it
/// execs, and closing the file here would leave the lock with that copy.
pub struct StreamLease {
    file: std::fs::File,
}

#[cfg(test)]
impl StreamLease {
    /// Another descriptor of the lock's open file, as a forked child has.
    pub(super) fn copied(&self) -> std::fs::File {
        self.file.try_clone().unwrap()
    }
}

impl Drop for StreamLease {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// One read of the persistent stream scheduler state.
pub struct StreamTasks {
    pub sessions_on: bool,
    pub delete_retry: (Option<u64>, u32),
    pub pending_deletes: Vec<Id>,
}

/// A rewrite part way through the listing.
struct Rewriting {
    /// The epoch the keychain's mark names.
    marked: u32,
    /// The cursor of the next page.
    after: String,
    /// Whether every record listed so far was written or left for good.
    done: bool,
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
        Part::Sessions => state.switches.sessions,
    }
}

/// Whether the account holds a record of `kind` at a newer schema than
/// this build writes.
pub(super) fn held_newer(state: &State, kind: &str) -> bool {
    state
        .records
        .get(kind)
        .is_some_and(|mirrors| mirrors.values().any(Mirror::held_newer))
}

/// Which records are stamped whole, every field fresh, whatever they held.
pub(super) type Fresh<'a> = &'a dyn Fn(&Kind, &str) -> bool;

/// Stamps each item of this machine that differs from the values last
/// synced for it, in the kinds whose switch is on and that this build
/// writes, and every field of the records `fresh` names. Settings not
/// `stored` are the defaults of a missing file, and stamp nothing when the
/// file was there before. Answers whether any was stamped.
pub(super) fn stamp(
    state: &mut State,
    here: &Here,
    ids: &Ids,
    device: Id,
    now: u64,
    fresh: Fresh<'_>,
) -> bool {
    if !here.stored && state.settings_file {
        return false;
    }
    state.settings_file |= here.stored;
    forget_lost_harnesses(state, here);
    let mut stamped = false;
    for kind in KINDS.iter() {
        if !switched_on(state, kind.part) || held_newer(state, kind.kind) {
            continue;
        }
        let Some(items) = items::items(kind, here, ids) else {
            continue;
        };
        let mut record_ids: BTreeSet<String> = items.keys().cloned().collect();
        if kind.named() {
            if let Some(mirrors) = state.records.get(kind.kind) {
                record_ids.extend(
                    mirrors
                        .iter()
                        .filter(|(_, mirror)| !mirror.seen.is_empty())
                        .map(|(id, _)| id.clone()),
                );
            }
        }
        for id in record_ids {
            if kind.shape == Shape::Harness && items::harness_held_back(here, ids, &id) {
                continue;
            }
            let State { clock, records, .. } = state;
            let mirror = records
                .entry(kind.kind.to_string())
                .or_default()
                .entry(id.clone())
                .or_default();
            if kind.shape == Shape::Team && !mirror.seen.is_empty() {
                // A team seen as an earlier version wrote it is compared
                // as this version writes it, so an upgrade alone writes
                // nothing.
                let seen: Fields = std::mem::take(&mut mirror.seen).into_iter().collect();
                mirror.seen = items::normal(kind, here, seen).into_iter().collect();
            }
            let every = fresh(kind, &id);
            stamped |= stamp_record(kind, &id, mirror, clock, items.get(&id), device, now, every);
        }
    }
    stamped
}

/// Forgets what was seen of the harness manifests when their folder is
/// gone, so its loss removes nothing anywhere and the records are laid
/// again as onto a machine that never had them.
fn forget_lost_harnesses(state: &mut State, here: &Here) {
    if here
        .harnesses
        .as_ref()
        .is_none_or(|harnesses| harnesses.folder)
    {
        return;
    }
    for mirror in state
        .records
        .get_mut(kinds::HARNESS.kind)
        .into_iter()
        .flat_map(|mirrors| mirrors.values_mut())
    {
        mirror.seen.clear();
        mirror.deleting = false;
    }
}

/// Stamps one record's fields from this machine's item; see [`stamp`].
/// For a kind that waits for approval, what this machine holds after a
/// change here is what stands approved, and nothing stands declined: an
/// approval or a decline given before the change answers nothing after it.
#[allow(clippy::too_many_arguments)]
fn stamp_record(
    kind: &Kind,
    id: &str,
    mirror: &mut Mirror,
    clock: &mut Clock,
    item: Option<&Fields>,
    device: Id,
    now: u64,
    every: bool,
) -> bool {
    let Some(item) = item else {
        if mirror.seen.is_empty() || mirror.deleting {
            return false;
        }
        mirror.seen.clear();
        mirror.pending.clear();
        mirror.deleting = true;
        mirror.too_large = false;
        mirror.changed_at = now;
        mirror.approved = None;
        mirror.declined = None;
        return true;
    };
    let mut fields: BTreeSet<String> = item.keys().cloned().collect();
    // A plugin seen here and gone from the item was removed here.
    fields.extend(
        mirror
            .seen
            .keys()
            .filter(|field| items::owns(kind, field))
            .cloned(),
    );
    if every {
        fields.extend(
            mirror
                .body
                .fields
                .keys()
                .filter(|field| items::owns(kind, field) && kind.shape != Shape::Plugins)
                .cloned(),
        );
    }
    let current = |field: &str| item.get(field).cloned().unwrap_or(Value::Null);
    let seen_is = |mirror: &Mirror, field: &str, value: &Value| match mirror.seen.get(field) {
        Some(seen) => seen == value,
        None => kind.named() && value.is_null(),
    };
    let held_is = |mirror: &Mirror, field: &str, value: &Value| match mirror.body.fields.get(field)
    {
        Some(entry) => entry.value == *value,
        None => kind.named() && value.is_null(),
    };
    let changed_here = fields
        .iter()
        .any(|field| !seen_is(mirror, field, &current(field)));
    if !every && !changed_here && !mirror.deleting {
        return false;
    }
    // A thing changed or made again here while its record is gone from
    // the account is written whole at new times, later than any deletion.
    let every = every || (mirror.gone && changed_here);
    if every {
        fields.extend(
            mirror
                .body
                .fields
                .keys()
                .filter(|field| items::owns(kind, field) && kind.shape != Shape::Plugins)
                .cloned(),
        );
    }
    if kind.approval {
        // A plugin approval is pinned to what is turned on, never to the
        // whole list, so a change here leaves none standing.
        mirror.approved =
            (kind.shape != Shape::Plugins).then(|| items::digest(kind, id, Some(item), 0));
        mirror.declined = None;
    }
    if kind.approval || every || mirror.deleting {
        // This machine's item wins whole.
        fields.extend(
            mirror
                .body
                .fields
                .keys()
                .filter(|field| items::owns(kind, field) && kind.shape != Shape::Plugins)
                .cloned(),
        );
    }
    // The plugins record is stamped by field: a plugin changed here is
    // written, not every plugin this machine holds.
    let whole = (kind.approval && kind.shape != Shape::Plugins) || mirror.deleting;
    mirror.deleting = false;
    let mut stamped = false;
    for field in &fields {
        let value = current(field);
        if !every {
            let changed = !seen_is(mirror, field, &value);
            if !changed && !whole {
                continue;
            }
            if held_is(mirror, field, &value) {
                if !value.is_null() || mirror.seen.contains_key(field.as_str()) {
                    mirror.seen.insert(field.clone(), value);
                }
                continue;
            }
        }
        let mut stamp = clock.stamp_over(mirror.body.fields.get(field.as_str()), now);
        if let Some(after) = mirror.deleted_at.filter(|after| every && stamp <= *after) {
            stamp = after.next();
        }
        mirror
            .body
            .set(field, Entry::new(value.clone(), stamp, device));
        if value.is_null() && (kind.named() || kind.shape == Shape::Plugins) {
            mirror.seen.remove(field.as_str());
        } else {
            mirror.seen.insert(field.clone(), value);
        }
        mirror.pending.insert(field.clone());
        stamped = true;
    }
    if stamped {
        mirror.changed_at = now;
        mirror.too_large = false;
    }
    stamped
}

/// What deciding on a record laid over this machine came to.
struct Decided {
    /// The settings change to make, an empty object for none.
    change: Value,
    /// What else to lay: the style sheet or plugins.
    other: Option<Lay>,
    /// The fields of a single record of settings fields laid.
    fields: Vec<&'static str>,
    /// Whether the item of a record is laid whole.
    whole: bool,
    gate: Option<Gate>,
}

/// Merges what came in for `kind`'s record `id`, at `version`, into the
/// mirror, and decides what of it to lay over this machine `here`.
#[allow(clippy::too_many_arguments)]
fn merge_in(
    state: &mut State,
    kind: &'static Kind,
    id: &str,
    version: u64,
    incoming: Incoming<'_>,
    here: &Here,
    ids: &Ids,
    device: Id,
    now: u64,
) -> Decided {
    let nothing = Decided {
        change: Value::Object(Map::new()),
        other: None,
        fields: Vec::new(),
        whole: false,
        gate: None,
    };
    forget_lost_harnesses(state, here);
    let mirror = state.mirror_mut(kind.kind, id);
    let local_wins = !mirror.pending.is_empty() || mirror.deleting;
    let made_here = kind.named() && mirror.version == 0 && !mirror.pending.is_empty();
    let incoming = match incoming {
        Incoming::Deleted(t) if !later_than_held(mirror, t) => Incoming::Unsealed,
        incoming => incoming,
    };
    match incoming {
        Incoming::Body(body) => {
            if made_here {
                met(state, kind, id, body, here, ids);
            }
            for entry in body.fields.values() {
                state.clock.observe(entry.stamp, now);
            }
            let mirror = state.mirror_mut(kind.kind, id);
            mirror.body.merge(body);
            mirror.version = version;
            mirror.gone = false;
            mirror.kept = false;
            let kept = &mirror.body;
            mirror.pending.retain(|field| {
                let sent = body.fields.get(field);
                !sent.is_some_and(|sent| {
                    kept.fields
                        .get(field)
                        .is_some_and(|kept| kept.same_write(sent))
                })
            });
        }
        Incoming::Deleted(t) => {
            mirror.deleted_at = Some(mirror.deleted_at.map_or(t, |held| held.max(t)));
            mirror.version = version;
            mirror.gone = true;
            mirror.kept = false;
            let again = local_wins && !mirror.deleting;
            if !local_wins {
                mirror.body = Body::default();
            }
            state.clock.observe(t, now);
            if again {
                // Written again whole, later than the deletion it
                // overrides.
                let State { clock, records, .. } = state;
                if let Some(mirror) = records.get_mut(kind.kind).and_then(|m| m.get_mut(id)) {
                    stamp_whole(mirror, clock, device, now, Some(t));
                }
            }
        }
        Incoming::Gone => {
            mirror.version = version;
            mirror.gone = true;
            if !local_wins {
                mirror.body = Body::default();
            }
        }
        Incoming::Unsealed => {
            mirror.version = version;
            mirror.gone = true;
            let removed_here = mirror.deleting;
            let body = mirror.body.clone();
            let item = items::items(kind, here, ids).and_then(|items| items.get(id).cloned());
            let name = item
                .as_ref()
                .and_then(|item| items::name_of(kind, item))
                .or_else(|| {
                    items::winning(kind, id, &body, ids)
                        .and_then(|item| items::name_of(kind, &item))
                });
            state.mirror_mut(kind.kind, id).kept = !removed_here;
            if item.is_some() && !removed_here {
                state.keep_copy(kind.kind, id, name.unwrap_or_default(), now);
            }
            return nothing;
        }
    }
    if matches!(incoming, Incoming::Body(_) | Incoming::Deleted(_)) {
        state.forget_copy(kind.kind, id);
    }
    if let Shape::Fields(fields) = kind.shape {
        let (change, laid) = merge_fields(
            &here.registry,
            state.mirror_mut(kind.kind, id),
            fields,
            &here.settings,
        );
        return Decided {
            change,
            fields: laid,
            ..nothing
        };
    }
    let Some(items) = items::items(kind, here, ids) else {
        return nothing;
    };
    if kind.shape == Shape::Harness && items::harness_held_back(here, ids, id) {
        return nothing;
    }
    let here_item = items.get(id);
    let mirror = state.mirror_mut(kind.kind, id);
    let keep_seen = |mirror: &mut Mirror| {
        mirror.seen = here_item.cloned().unwrap_or_default().into_iter().collect();
    };
    if mirror.gone && local_wins {
        return nothing;
    }
    if mirror.deleting {
        return nothing;
    }
    let winning = if mirror.gone {
        None
    } else {
        match items::winning_here(kind, id, &mirror.body, ids, here) {
            Some(item) => Some(item),
            None => {
                // A record whose name does not draw its id is kept and
                // never laid.
                keep_seen(mirror);
                return nothing;
            }
        }
    };
    let gate = approval::decide(kind, id, mirror, winning.as_ref(), here_item);
    match &gate {
        Gate::Lay(item, _) => match items::lay(kind, here, ids, id, item.as_ref()) {
            Ok(Some(Lay::Settings(mut change))) => {
                if kind.shape == Shape::Workflow {
                    let gone = &mut state.default_gone;
                    items::follow_default(
                        &here.settings,
                        ids,
                        id,
                        item.as_ref(),
                        &mut change,
                        gone,
                    );
                }
                Decided {
                    change,
                    whole: true,
                    gate: Some(gate),
                    ..nothing
                }
            }
            Ok(Some(other)) => Decided {
                other: Some(other),
                whole: true,
                gate: Some(gate),
                ..nothing
            },
            Ok(None) => {
                keep_seen(mirror);
                Decided {
                    gate: Some(Gate::Same(None)),
                    ..nothing
                }
            }
            Err(_) => {
                // Kept in the mirror and not applied.
                keep_seen(mirror);
                Decided {
                    gate: Some(Gate::NotTaken),
                    ..nothing
                }
            }
        },
        Gate::Wait(_) | Gate::Declined if kind.shape == Shape::Plugins => {
            // Turning a plugin off is laid while turning others on waits.
            let mut offs = winning.clone().unwrap_or_default();
            for (plugin, _) in approval::turned_on(winning.as_ref(), here_item) {
                if let Some(value) = here_item.and_then(|item| item.get(&plugin)) {
                    offs.insert(plugin, value.clone());
                }
            }
            match items::lay(kind, here, ids, id, Some(&offs)) {
                Ok(Some(other)) => Decided {
                    other: Some(other),
                    whole: true,
                    gate: Some(gate),
                    ..nothing
                },
                _ => {
                    keep_seen(mirror);
                    Decided {
                        gate: Some(gate),
                        ..nothing
                    }
                }
            }
        }
        _ => {
            keep_seen(mirror);
            Decided {
                gate: Some(gate),
                ..nothing
            }
        }
    }
}

/// Notes a thing made here, not yet written, whose name met a record made
/// elsewhere holding something else: the two are merged by field, and the
/// user is to be told.
fn met(state: &mut State, kind: &Kind, id: &str, body: &Body, here: &Here, ids: &Ids) {
    let Some(theirs) = items::winning_here(kind, id, body, ids, here) else {
        return;
    };
    let ours = items::items(kind, here, ids).and_then(|items| items.get(id).cloned());
    let Some(ours) = ours else {
        return;
    };
    if items::same(kind, Some(&theirs), Some(&ours)) {
        return;
    }
    if state
        .met
        .iter()
        .any(|met| met.kind == kind.kind && met.id == id)
    {
        return;
    }
    state.met.push(state::Met {
        kind: kind.kind.to_string(),
        id: id.to_string(),
        name: items::name_of(kind, &ours).unwrap_or_default(),
    });
}

/// Lays the winning fields of a single record of settings fields over
/// `current` one by one, and answers with the change and the fields it
/// sets.
fn merge_fields(
    registry: &crate::adapter::Registry,
    mirror: &mut Mirror,
    fields: &'static [&'static str],
    current: &Settings,
) -> (Value, Vec<&'static str>) {
    let values = kinds::values(current);
    let mut change = Map::new();
    let mut laid = Vec::new();
    for field in fields {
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
        if kinds::accepts(registry, current, field, &wanted) {
            change.insert(field.to_string(), wanted);
            laid.push(*field);
        } else if let Some(value) = values.get(*field) {
            // Kept in the mirror and not applied: the value here is what a
            // change on this machine is told apart from.
            mirror.seen.insert(field.to_string(), value.clone());
        }
    }
    (Value::Object(change), laid)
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
            home: home.to_owned(),
            folder: Folder::new(home, &account),
            store,
            api,
            local,
            halted: AtomicBool::new(false),
            pairing_changes: AtomicU64::new(0),
            storage_changes: AtomicU64::new(0),
            device_changes: AtomicU64::new(0),
            notification_changes: AtomicU64::new(0),
            setting_up: Mutex::new(()),
            starter_checks: Mutex::default(),
            rewriting: Mutex::new(None),
            harnesses_removed: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn account_id(&self) -> Id {
        self.account
    }

    pub fn api(&self) -> &Arc<Api> {
        &self.api
    }

    /// Epoch keys currently held in the keychain for this account.
    pub fn epoch_keys(&self) -> Result<EpochKeys, Error> {
        self.store
            .account(&self.account)?
            .and_then(|record| record.epoch_keys().cloned())
            .ok_or(Error::KeysNotHeld)
    }

    /// How many `pairing` changes the feed has carried since the engine
    /// was made. A machine asking to join, or a pairing moving on, moves
    /// it.
    pub fn pairing_changes(&self) -> u64 {
        self.pairing_changes.load(Ordering::SeqCst)
    }

    /// How many `transcript` or `account` changes the feed has carried
    /// since the engine was made.
    pub fn storage_changes(&self) -> u64 {
        self.storage_changes.load(Ordering::SeqCst)
    }

    /// How many `device` changes the feed has carried since the engine was
    /// made. A machine registered, renamed or removed moves it.
    pub fn device_changes(&self) -> u64 {
        self.device_changes.load(Ordering::SeqCst)
    }

    /// Records stream ids known to be removed (or restored) on the account
    /// so `Elsewhere` views reflect evicted snapshots.
    pub fn set_removed_streams(&self, removed: &[Id], live: &[Id]) -> Result<(), Error> {
        if removed.is_empty() && live.is_empty() {
            return Ok(());
        }
        let mut locked = self.folder.lock()?;
        let mut changed = false;
        for id in removed {
            changed |= locked.state.removed_streams.insert(*id);
        }
        for id in live {
            changed |= locked.state.removed_streams.remove(id);
        }
        if changed {
            locked.save()?;
        }
        Ok(())
    }

    /// Pins a stream against orphan cleanup in every engine and process on
    /// this machine. A fixed set of stripes bounds the number of lock files.
    pub fn lease_stream(&self, id: Id) -> Result<StreamLease, Error> {
        let file = self.stream_lock(id)?;
        file.lock().map_err(|e| state::Error::Io(e.to_string()))?;
        Ok(StreamLease { file })
    }

    /// The lease of `id`'s stripe, or none while someone else holds it.
    fn try_lease_stream(&self, id: Id) -> Result<Option<StreamLease>, Error> {
        let file = self.stream_lock(id)?;
        Ok(file.try_lock().is_ok().then(|| StreamLease { file }))
    }

    fn stream_lock(&self, id: Id) -> Result<std::fs::File, Error> {
        let directory = self.folder.path().join("stream-locks");
        std::fs::create_dir_all(&directory).map_err(|e| state::Error::Io(e.to_string()))?;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(format!("{:02x}", id.as_bytes()[0] % 64)))
            .map_err(|e| state::Error::Io(e.to_string()).into())
    }

    /// Superseded or aborted streams waiting for deletion, those in their
    /// grace period among them. Locked stripes wait until their uploads have
    /// ended, including in another process.
    pub fn pending_delete_streams(&self) -> Result<Vec<Id>, Error> {
        self.available_delete_streams(self.folder.peek()?.pending_delete_streams.clone())
    }

    fn available_delete_streams(
        &self,
        ids: impl IntoIterator<Item = Id>,
    ) -> Result<Vec<Id>, Error> {
        let mut available = Vec::new();
        for id in ids {
            if self.try_lease_stream(id)?.is_some() {
                available.push(id);
            }
        }
        Ok(available)
    }

    /// Claims cleanup ownership before checking the live journal. A candidate
    /// read before an uploader adopted its stream cannot authorize deletion,
    /// nor can one still in its grace period, by `now` and `fed` as
    /// [`State::stream_deletable`] reads them. A stream a `work` record names
    /// is taken out of the journal instead.
    pub(crate) fn claim_pending_stream_delete(
        &self,
        id: Id,
        now: u64,
        fed: Option<u64>,
    ) -> Result<Option<StreamLease>, Error> {
        self.claim_delete(id, now, fed, false)
    }

    pub(crate) fn claim_delete_on_sign_out(
        &self,
        id: Id,
        now: u64,
    ) -> Result<Option<StreamLease>, Error> {
        self.claim_delete(id, now, None, true)
    }

    fn claim_delete(
        &self,
        id: Id,
        now: u64,
        fed: Option<u64>,
        signing_out: bool,
    ) -> Result<Option<StreamLease>, Error> {
        let Some(lease) = self.try_lease_stream(id)? else {
            return Ok(None);
        };
        let state = self.folder.peek()?;
        if !state.pending_delete_streams.contains(&id)
            || (!signing_out && state.stream_delete_retry.0.is_some_and(|at| now < at))
            || !state.stream_deletable(&id, now, fed)
        {
            return Ok(None);
        }
        if state.work_names_stream(&id) {
            let mut locked = self.folder.lock()?;
            if locked.state.work_names_stream(&id) && locked.state.keep_stream(&id) {
                locked.save()?;
            }
            return Ok(None);
        }
        Ok(Some(lease))
    }

    /// Completes one cleanup pass without overwriting a newer pass's backoff.
    /// Locked pending streams still count as work waiting for cleanup.
    pub(crate) fn finish_stream_deletes(
        &self,
        expected: (Option<u64>, u32),
        failed_retry: Option<(Option<u64>, u32)>,
    ) -> Result<(Option<u64>, u32), Error> {
        let mut locked = self.folder.lock()?;
        let state = &mut *locked.state;
        let held = state.stream_delete_not_before.len();
        let pending = &state.pending_delete_streams;
        state
            .stream_delete_not_before
            .retain(|id, _| pending.contains(id));
        if state.stream_delete_not_before.len() != held {
            locked.save()?;
        }
        if locked.state.stream_delete_retry == expected {
            let next = if locked.state.pending_delete_streams.is_empty() {
                (None, 0)
            } else {
                failed_retry.unwrap_or(expected)
            };
            if next != expected {
                locked.state.stream_delete_retry = next;
                locked.save()?;
            }
        }
        Ok(locked.state.stream_delete_retry)
    }

    /// Starts the deletion backoff unless one is already running, so a
    /// backoff persisted by another cleanup pass is kept.
    pub(crate) fn start_stream_delete_backoff(
        &self,
        retry: (Option<u64>, u32),
    ) -> Result<(Option<u64>, u32), Error> {
        let mut locked = self.folder.lock()?;
        if locked.state.stream_delete_retry.0.is_none() && locked.state.stream_delete_retry != retry
        {
            locked.state.stream_delete_retry = retry;
            locked.save()?;
        }
        Ok(locked.state.stream_delete_retry)
    }

    /// Reads the scheduler state once, without the window's state lock.
    /// `fed` is when the latest feed read began whose moves were acted on,
    /// which superseded streams wait for as well as their time.
    pub fn stream_tasks(&self, now: u64, fed: Option<u64>) -> Result<StreamTasks, Error> {
        let state = self.folder.peek()?;
        let sessions_on = switched_on(&state, kinds::Part::Sessions);
        let mut pending = state.pending_delete_streams.clone();
        let missing: Vec<_> = if sessions_on {
            self.deleting_work_streams_in(&state)?
                .into_iter()
                .filter(|id| pending.insert(*id))
                .collect()
        } else {
            Vec::new()
        };
        if !missing.is_empty() {
            let mut locked = self.folder.lock()?;
            locked.state.pending_delete_streams.extend(missing);
            locked.save()?;
        }
        let pending_deletes = if state.stream_delete_retry.0.is_none_or(|at| now >= at) {
            pending.retain(|id| state.stream_deletable(id, now, fed));
            self.available_delete_streams(pending)?
        } else {
            Vec::new()
        };
        Ok(StreamTasks {
            sessions_on,
            delete_retry: state.stream_delete_retry,
            pending_deletes,
        })
    }

    /// Persists a snapshot stream id to be deleted from the server on retry.
    pub fn add_pending_delete_stream(&self, id: Id) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        if locked.state.pending_delete_streams.insert(id) {
            locked.save()?;
        }
        Ok(())
    }

    /// The shared deletion backoff, persisted so restarting does not retry early.
    pub fn stream_delete_retry(&self) -> Result<(Option<u64>, u32), Error> {
        Ok(self.folder.peek()?.stream_delete_retry)
    }

    pub fn set_stream_delete_retry(&self, retry: (Option<u64>, u32)) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        if locked.state.stream_delete_retry != retry {
            locked.state.stream_delete_retry = retry;
            locked.save()?;
        }
        Ok(())
    }

    /// Clears snapshot stream ids that have been deleted from the server.
    pub fn remove_pending_delete_streams(&self, ids: &[Id]) -> Result<(), Error> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut locked = self.folder.lock()?;
        let mut changed = false;
        for id in ids {
            changed |= locked.state.keep_stream(id);
        }
        if changed {
            locked.save()?;
        }
        Ok(())
    }

    /// Makes the engine's reading and writing stop at the next page or
    /// attempt with [`Error::Halted`], until [`resume`](Self::resume).
    pub fn halt(&self) {
        self.halted.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.halted.store(false, Ordering::SeqCst);
    }

    pub(super) fn go_on(&self) -> Result<(), Error> {
        if self.halted.load(Ordering::SeqCst) {
            Err(Error::Halted)
        } else {
            Ok(())
        }
    }

    /// Sets this account's sync state back to that of an account never
    /// set up, so the next start lists the account's records and, when
    /// they differ, asks the user again. Kept are the clock, the switches
    /// and what was set aside; what waited for approval is dropped. Called
    /// when the account's keys change, as when the account was reset and
    /// joined again.
    pub fn start_over(&self) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        locked.start_over();
        locked.drop_every_pending()?;
        locked.save()?;
        Ok(())
    }

    /// The kinds the account holds at a newer schema than this build
    /// writes, which are neither written nor taken in until Chord is
    /// updated.
    pub fn newer_kinds(&self) -> Result<Vec<&'static str>, Error> {
        let state = self.folder.peek()?;
        Ok(KINDS
            .iter()
            .filter(|kind| held_newer(&state, kind.kind))
            .map(|kind| kind.kind)
            .collect())
    }

    pub fn account(&self) -> &Id {
        &self.account
    }

    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    /// The store the account's keys and tokens are kept in.
    pub fn store(&self) -> &AccountStore {
        &self.store
    }

    /// This machine's device id, the account key and the account's epoch keys,
    /// from the keychain.
    fn credentials(&self) -> Result<(Id, AccountKey, EpochKeys), Error> {
        let record = self
            .store
            .account(&self.account)?
            .ok_or(Error::KeysNotHeld)?;
        let account_key = record.key().ok_or(Error::KeysNotHeld)?.clone();
        let device = *record.device().ok_or(Error::KeysNotHeld)?;
        let keys = record.epoch_keys().ok_or(Error::KeysNotHeld)?.clone();
        Ok((device, account_key, keys))
    }

    /// This machine's device id and the account's epoch keys, from the
    /// keychain.
    fn keys(&self) -> Result<(Id, EpochKeys), Error> {
        let (device, _, keys) = self.credentials()?;
        Ok((device, keys))
    }

    pub(crate) fn this_device(&self) -> Result<Id, Error> {
        self.keys().map(|(device, _)| device)
    }

    /// What named records' ids are drawn with.
    pub(super) fn ids(&self) -> Result<Ids, Error> {
        self.device_and_ids().map(|(_, ids)| ids)
    }

    /// The device and record ids from one reading of the account's credentials.
    pub(super) fn device_and_ids(&self) -> Result<(Id, Ids), Error> {
        let (device, account_key, keys) = self.credentials()?;
        let ids =
            Ids::with_account_key(&keys, &account_key, &self.account).ok_or(Error::NoFirstKey)?;
        Ok((device, ids))
    }

    /// The `project` record id `identity` goes by: its record's, or the one
    /// a record made now is given when it has none.
    pub fn project_id(&self, identity: &ProjectIdentity) -> Result<String, Error> {
        let ids = self.ids()?;
        Ok(projects::id_for(&*self.folder.peek()?, &ids, identity))
    }

    /// The projects with a live `project` record mirrored on this machine,
    /// one for each identity, sorted by name then identity. Records whose
    /// identity cannot have drawn their id are ignored.
    pub fn projects(&self) -> Result<Vec<ProjectRecord>, Error> {
        let state = self.folder.peek()?;
        let ids = self.ids()?;
        let identities: BTreeSet<ProjectIdentity> = state
            .records
            .get(kinds::PROJECT.kind)
            .into_iter()
            .flatten()
            .filter(|(_, mirror)| !mirror.gone && !mirror.deleting)
            .filter_map(|(id, mirror)| items::project_identity(id, &mirror.body, &ids))
            .collect();
        let mut projects: Vec<ProjectRecord> = identities
            .iter()
            .filter_map(|identity| project_in(&state, &ids, identity))
            .collect();
        projects.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.identity.cmp(&b.identity))
        });
        Ok(projects)
    }

    /// Turns syncing on or off for the project identified by `identity`.
    /// A record is created only once a project is switched on; turning off a
    /// project that has no record does nothing and returns `Ok(None)`.
    pub fn set_project_sync(
        &self,
        identity: &ProjectIdentity,
        name: &str,
        sync: bool,
        now: u64,
    ) -> Result<Option<ProjectRecord>, Error> {
        if !identity.is_valid() {
            return Err(Error::Settings("the project has no remote identity".into()));
        }
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        if held_newer(&locked.state, kinds::PROJECT.kind) {
            return Err(Error::SchemaNewer(kinds::PROJECT.kind));
        }
        let mut record_ids = projects::written_to(&locked.state, &ids, identity);
        if record_ids.is_empty() {
            if !sync {
                return Ok(None);
            }
            record_ids.push(ids.project_id(identity));
        }
        let never =
            projects::fields_for(&locked.state, &ids, identity).and_then(|mut f| f.remove("never"));
        let display_name = {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                identity.default_name()
            } else {
                trimmed.to_string()
            }
        };
        let identity_value = serde_json::to_value(identity).expect("ProjectIdentity serializes");
        let mut stamped = false;
        for id in record_ids {
            let State { clock, records, .. } = &mut *locked.state;
            let mirror = records
                .entry(kinds::PROJECT.kind.to_string())
                .or_default()
                .entry(id)
                .or_default();
            let need_identity =
                mirror.body.fields.get("identity").map(|e| &e.value) != Some(&identity_value);
            let need_name = !mirror.body.fields.contains_key("name");
            let need_never =
                !mirror.body.fields.contains_key("never") && (need_identity || never.is_some());
            let need_sync = mirror.gone
                || mirror
                    .body
                    .fields
                    .get("sync")
                    .and_then(|e| e.value.as_bool())
                    != Some(sync);
            let mut stamped_here = false;
            let mut stamp_field = |field: &str, value: Value| {
                let stamp = clock.stamp_over(mirror.body.fields.get(field), now);
                mirror.body.set(field, Entry::new(value, stamp, device));
                mirror.pending.insert(field.to_string());
                stamped_here = true;
            };
            // `projects::never_unset` tells the empty `never` a record is made
            // with by this order: `never` takes its time after `identity`,
            // with at most `name` between them.
            if need_identity {
                stamp_field("identity", identity_value.clone());
            }
            if need_name {
                stamp_field("name", Value::String(display_name.clone()));
            }
            if need_never {
                stamp_field(
                    "never",
                    never.clone().unwrap_or_else(|| Value::Array(Vec::new())),
                );
            }
            if need_sync {
                stamp_field("sync", Value::Bool(sync));
            }
            if stamped_here {
                stamped = true;
                mirror.gone = false;
                mirror.deleting = false;
                mirror.too_large = false;
                mirror.changed_at = now;
            }
        }
        let forgot = !sync && self.forget_unsynced(&mut locked.state, &ids, now)?;
        if stamped || forgot {
            locked.save()?;
        }
        Ok(project_in(&locked.state, &ids, identity))
    }

    /// Updates the `never` patterns for an existing `project` record.
    /// Returns `Ok(None)` when the project has no record yet.
    pub fn set_project_never(
        &self,
        identity: &ProjectIdentity,
        never: &[String],
        now: u64,
    ) -> Result<Option<ProjectRecord>, Error> {
        if !identity.is_valid() {
            return Ok(None);
        }
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        if held_newer(&locked.state, kinds::PROJECT.kind) {
            return Err(Error::SchemaNewer(kinds::PROJECT.kind));
        }
        if project_in(&locked.state, &ids, identity).is_none() {
            return Ok(None);
        }
        let record_ids = projects::written_to(&locked.state, &ids, identity);
        let wanted = Value::Array(never.iter().map(|p| Value::String(p.clone())).collect());
        let mut stamped = false;
        for id in record_ids {
            let State { clock, records, .. } = &mut *locked.state;
            let mirror = records
                .entry(kinds::PROJECT.kind.to_string())
                .or_default()
                .entry(id)
                .or_default();
            let held = mirror.body.fields.get("never");
            if held.map(|entry| &entry.value) == Some(&wanted) {
                continue;
            }
            let stamp = clock.stamp_over(held, now);
            mirror
                .body
                .set("never", Entry::new(wanted.clone(), stamp, device));
            mirror.pending.insert("never".to_string());
            mirror.too_large = false;
            mirror.changed_at = now;
            stamped = true;
        }
        if stamped {
            locked.save()?;
        }
        Ok(project_in(&locked.state, &ids, identity))
    }

    /// The record id of the thing of `kind` called `name`.
    pub fn record_id(&self, kind: &str, name: &str) -> Result<Option<String>, Error> {
        let Some(kind) = kinds::find(kind).filter(|kind| kind.named()) else {
            return Ok(None);
        };
        Ok(Some(self.ids()?.id(kind, name)))
    }

    /// The style sheet and the plugins as this machine holds them, beside
    /// `settings`.
    pub(super) fn here_with(&self, settings: Settings, stored: bool) -> Here {
        Here {
            registry: (*self.local.registry()).clone(),
            settings,
            stored,
            style: self.local.style().ok(),
            plugins: self.local.plugins(),
            harnesses: self.local.harnesses(),
        }
    }

    /// Everything this machine holds that syncs, the settings' defaults
    /// when there is no file.
    pub(super) fn here(&self) -> Result<Here, Error> {
        let read = self.local.read();
        if read.unreadable {
            return Err(Error::Settings("the settings file cannot be read".into()));
        }
        Ok(self.here_with(read.settings, read.stored))
    }

    /// Stamps the changes made on this machine since they were last
    /// synced. Answers whether there were any. Nothing is stamped before
    /// the records are set up, nor in a part switched off.
    pub fn note_local(&self, now: u64) -> Result<bool, Error> {
        let mut locked = self.folder.lock()?;
        if locked.state.setup != Setup::Done {
            return Ok(false);
        }
        let Ok(here) = self.here() else {
            return Ok(false);
        };
        let device = self.this_device()?;
        let ids = self.ids()?;
        let before = locked.state.text();
        let stamped = stamp(&mut locked.state, &here, &ids, device, now, &|_, _| false);
        // A change here to what the record holds already stamps nothing to
        // write, and still moves what was seen and what stands approved.
        if locked.state.text() != before {
            approval::prune(&locked, &ids, &here)?;
            locked.save()?;
        }
        Ok(stamped)
    }

    /// The records with changes waiting to be written, by kind and id, with
    /// the time of the last change.
    fn waiting_writes(state: &State) -> Vec<(&'static Kind, String, u64)> {
        let mut due = Vec::new();
        for kind in KINDS.iter() {
            if !switched_on(state, kind.part) || held_newer(state, kind.kind) {
                continue;
            }
            for (id, mirror) in state.records.get(kind.kind).into_iter().flatten() {
                if (!mirror.pending.is_empty() || mirror.deleting) && !mirror.too_large {
                    due.push((kind, id.clone(), mirror.changed_at));
                }
            }
        }
        due
    }

    /// When the next write is due, in milliseconds, if any is waiting.
    pub fn next_write(&self) -> Result<Option<u64>, Error> {
        let state = self.folder.peek()?;
        if state.setup != Setup::Done {
            return Ok(None);
        }
        Ok(Self::waiting_writes(&state)
            .into_iter()
            .map(|(_, _, changed_at)| changed_at.saturating_add(DEBOUNCE_MS))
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
        let due: Vec<(&'static Kind, String)> = Self::waiting_writes(&state)
            .into_iter()
            .filter(|(_, _, changed_at)| {
                now_regardless || now >= changed_at.saturating_add(DEBOUNCE_MS)
            })
            .map(|(kind, id, _)| (kind, id))
            .collect();
        let mut written = Vec::new();
        let mut failed = None;
        for (kind, id) in due {
            match self.write(kind, &id, now) {
                Ok(true) => {
                    if !written.contains(&kind.kind) {
                        written.push(kind.kind);
                    }
                }
                Ok(false) => {}
                Err(error) if stops(&error) => return Err(error),
                Err(error) => {
                    if error == Error::TooLarge(kind.kind) || error == Error::StyleTooLarge {
                        let mut locked = self.folder.lock()?;
                        locked.state.mirror_mut(kind.kind, &id).too_large = true;
                        locked.save()?;
                    }
                    failed.get_or_insert(error);
                }
            }
        }
        match failed {
            Some(error) => Err(error),
            None => Ok(written),
        }
    }

    /// Writes every record sealed under an epoch older than the newest
    /// again, sealed under the newest, while the keychain says a new key
    /// made here leaves records to write again. Each is written as it is,
    /// whatever its kind or schema, naming the version it replaces; one
    /// written meanwhile elsewhere is left to the next pass, and one that
    /// does not open or is refused for good is left as it is. A pass reads
    /// at most `MOST_PAGES * 16` pages, and the next pass goes on from the
    /// page after. Once a whole listing leaves none to write, the
    /// keychain's mark is cleared, so that a run cut short goes on after a
    /// restart. Transcript segments
    /// and assets stay on their epoch. Answers whether it is done.
    pub fn rewrite(&self) -> Result<bool, Error> {
        let Some(marked) = self
            .store
            .account(&self.account)?
            .and_then(|record| record.rewrite())
        else {
            return Ok(true);
        };
        let keys = self.keys_for_writing()?;
        let newest = keys.latest().epoch();
        let rewriting = || {
            self.rewriting
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        let went = rewriting()
            .as_ref()
            .filter(|went| went.marked == marked)
            .map(|went| (Some(went.after.clone()), went.done));
        let (mut after, mut done) = went.unwrap_or((None, newest >= marked));
        let mut whole = false;
        for _ in 0..MOST_PAGES * 16 {
            self.go_on()?;
            let page = self.api.records(None, after.as_deref())?;
            for record in page.records {
                match self.write_again(&keys, &record)? {
                    Again::Written | Again::Left => {}
                    Again::Later => done = false,
                }
            }
            let Some(next) = page.next else {
                whole = true;
                break;
            };
            *rewriting() = Some(Rewriting {
                marked,
                after: next.clone(),
                done,
            });
            after = Some(next);
        }
        if !whole {
            return Ok(false);
        }
        *rewriting() = None;
        if !done {
            return Ok(false);
        }
        self.store.update_waiting(&self.account, |record| {
            if record.rewrite() != Some(marked) {
                return Ok::<_, account_store::Error>(account_store::Change::Leave(()));
            }
            record.set_rewrite(None);
            Ok(account_store::Change::Save(()))
        })?;
        Ok(true)
    }

    /// Writes `record` again under the newest of `keys` when it is sealed
    /// under an older epoch.
    fn write_again(&self, keys: &EpochKeys, record: &Record) -> Result<Again, Error> {
        let Some(envelope) = record.body.as_ref().filter(|_| !record.deleted) else {
            return Ok(Again::Left);
        };
        let envelope = envelope.as_slice();
        let older = account_crypto::envelope::epoch_of(envelope)
            .is_ok_and(|epoch| epoch < keys.latest().epoch());
        if !older || !is_valid_record_id(&record.id) {
            return Ok(Again::Left);
        }
        let Some(next) = record.version.checked_add(1) else {
            return Ok(Again::Left);
        };
        let place = |version| RecordPlace {
            account: &self.account,
            kind: &record.kind,
            id: &record.id,
            version,
            schema: record.schema,
        };
        let Ok(json) = open_record(keys, &place(record.version), envelope) else {
            return Ok(Again::Left);
        };
        let Ok(sealed) = seal_record(keys, &place(next), &json) else {
            return Ok(Again::Left);
        };
        let put = PutRecord {
            if_version: record.version,
            schema: record.schema,
            body: sealed.into(),
            deleted: false,
        };
        self.go_on()?;
        match self.api.put_record(&record.kind, &record.id, &put) {
            Ok(_) => {
                let mut locked = self.folder.lock()?;
                let held = locked
                    .state
                    .mirror(&record.kind, &record.id)
                    .is_some_and(|mirror| mirror.version == record.version);
                if held {
                    if let Some(kind) = kinds::find(&record.kind) {
                        locked.state.mirror_mut(kind.kind, &record.id).version = next;
                        locked.save()?;
                    }
                }
                Ok(Again::Written)
            }
            Err(account_api::Error::Conflict { .. }) => Ok(Again::Later),
            Err(
                account_api::Error::NotFound
                | account_api::Error::SchemaNewer
                | account_api::Error::TooLarge
                | account_api::Error::NotSent(_)
                | account_api::Error::BadRequest,
            ) => Ok(Again::Left),
            Err(error) => Err(error.into()),
        }
    }

    /// Notes that the account holds `kind`'s record `id` at `schema`,
    /// newer than this build writes.
    fn passed_over(&self, kind: &str, id: &str, schema: u32) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        let mirror = locked.state.mirror_mut(kind, id);
        if schema > mirror.passed_schema {
            mirror.passed_schema = schema;
            locked.save()?;
        }
        Ok(())
    }

    /// The epoch keys, unless the feed announced an epoch they do not
    /// hold yet.
    pub(super) fn keys_for_writing(&self) -> Result<EpochKeys, Error> {
        let wanted = self.folder.peek()?.epoch_wanted;
        let (_, keys) = self.keys()?;
        if wanted > keys.latest().epoch() {
            return Err(Error::NewKeys(wanted));
        }
        Ok(keys)
    }

    /// Writes one record, or deletes it, merging and trying again on a
    /// conflict. Answers whether anything was written.
    fn write(&self, kind: &'static Kind, id: &str, now: u64) -> Result<bool, Error> {
        let session = (kind.kind == kinds::SESSION.kind)
            .then(|| self.device_and_ids())
            .transpose()?;
        // A session's home is read again before each try at deleting it, as
        // the record holds it by then.
        let left_alone = |state: &mut State| {
            session
                .as_ref()
                .is_some_and(|(device, ids)| self.leave_to_its_home(state, ids, *device, id))
        };
        for _ in 0..ATTEMPTS {
            self.go_on()?;
            let (version, body, deleting, gone) = {
                let mut locked = self.folder.lock()?;
                if left_alone(&mut locked.state) {
                    locked.save()?;
                    return Ok(false);
                }
                let state = &mut *locked.state;
                let blocked = held_newer(state, kind.kind);
                let State { clock, records, .. } = state;
                if let Some(mirror) = records
                    .get_mut(kind.kind)
                    .and_then(|records| records.get_mut(id))
                {
                    if mirror.gone && !mirror.deleting && !mirror.pending.is_empty() && !blocked {
                        stamp_whole(mirror, clock, self.this_device()?, now, mirror.deleted_at);
                        locked.save()?;
                    }
                }
                let state = &locked.state;
                let Some(mirror) = state.mirror(kind.kind, id) else {
                    return Ok(false);
                };
                if (mirror.pending.is_empty() && !mirror.deleting) || held_newer(state, kind.kind) {
                    return Ok(false);
                }
                (
                    mirror.version,
                    mirror.body.clone(),
                    mirror.deleting,
                    mirror.gone,
                )
            };
            let keys = self.keys_for_writing()?;
            if deleting {
                if version == 0 || gone {
                    // Never written, or gone from the account already.
                    let mut locked = self.folder.lock()?;
                    let mirror = locked.state.mirror_mut(kind.kind, id);
                    mirror.deleting = false;
                    mirror.kept = false;
                    mirror.body = Body::default();
                    if mirror.version == 0 {
                        if let Some(mirrors) = locked.state.records.get_mut(kind.kind) {
                            mirrors.remove(id);
                        }
                    }
                    locked.state.forget_copy(kind.kind, id);
                    locked.save()?;
                    return Ok(false);
                }
                let Some(next) = version.checked_add(1) else {
                    self.take_current(kind, id, None, now)?;
                    continue;
                };
                let t = {
                    let mut locked = self.folder.lock()?;
                    let t = deletion_time(&mut locked.state.clock, &body, now);
                    locked.save()?;
                    t
                };
                let place = RecordPlace {
                    account: &self.account,
                    kind: kind.kind,
                    id,
                    version: next,
                    schema: TOMBSTONE_SCHEMA,
                };
                let sealed = seal_tombstone(&keys, &place, &tombstone_json(t))
                    .map_err(|error| Error::Seal(error.to_string()))?;
                let put = PutRecord {
                    if_version: version,
                    schema: TOMBSTONE_SCHEMA,
                    body: sealed.into(),
                    deleted: true,
                };
                match self.api.put_record(kind.kind, id, &put) {
                    Ok(written) => {
                        let mut locked = self.folder.lock()?;
                        let mirror = locked.state.mirror_mut(kind.kind, id);
                        mirror.deleting = false;
                        mirror.gone = true;
                        mirror.kept = false;
                        mirror.version = written.version;
                        // An answer other than the version after the one
                        // named says this write laid no deletion: the
                        // record was gone already, without one this
                        // machine sealed.
                        let laid = written.version == next;
                        if laid {
                            mirror.deleted_at =
                                Some(mirror.deleted_at.map_or(t, |held| held.max(t)));
                            mirror.body = Body::default();
                        }
                        locked.state.forget_copy(kind.kind, id);
                        locked.save()?;
                        return Ok(laid);
                    }
                    Err(account_api::Error::Conflict { current }) => {
                        let current = current.map(|current| current.into_record());
                        self.take_current(kind, id, current, now)?;
                        {
                            let mut locked = self.folder.lock()?;
                            if left_alone(&mut locked.state) {
                                locked.save()?;
                                return Ok(false);
                            }
                        }
                        self.set_aside_before_deleting(kind, id, now)?;
                        continue;
                    }
                    Err(account_api::Error::NotFound) => {
                        let mut locked = self.folder.lock()?;
                        let mirror = locked.state.mirror_mut(kind.kind, id);
                        mirror.deleting = false;
                        mirror.gone = true;
                        mirror.kept = false;
                        locked.state.forget_copy(kind.kind, id);
                        locked.save()?;
                        return Ok(false);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            let Some(next) = version.checked_add(1) else {
                // No version follows the one kept: the account's is read.
                self.take_current(kind, id, None, now)?;
                continue;
            };
            if kind.shape == Shape::Style {
                let css = body
                    .fields
                    .get("css")
                    .and_then(|entry| entry.value.as_str());
                if css.is_some_and(|css| css.len() > MOST_STYLE) {
                    return Err(Error::StyleTooLarge);
                }
            }
            let place = RecordPlace {
                account: &self.account,
                kind: kind.kind,
                id,
                version: next,
                schema: SCHEMA,
            };
            let sealed = seal_record(&keys, &place, &body.to_json())
                .map_err(|error| Error::Seal(error.to_string()))?;
            if sealed.len() > MOST_BODY {
                return Err(Error::TooLarge(kind.kind));
            }
            let put = PutRecord {
                if_version: version,
                schema: SCHEMA,
                body: sealed.into(),
                deleted: false,
            };
            match self.api.put_record(kind.kind, id, &put) {
                Ok(_) => {
                    // A write that names a version is answered with the
                    // one after it.
                    let mut locked = self.folder.lock()?;
                    let mirror = locked.state.mirror_mut(kind.kind, id);
                    mirror.version = next;
                    mirror.gone = false;
                    mirror.kept = false;
                    let kept = &mirror.body;
                    mirror.pending.retain(|field| {
                        let sent = body.fields.get(field);
                        !sent.is_some_and(|sent| {
                            kept.fields
                                .get(field)
                                .is_some_and(|kept| kept.same_write(sent))
                        })
                    });
                    locked.state.forget_copy(kind.kind, id);
                    locked.save()?;
                    return Ok(true);
                }
                Err(account_api::Error::Conflict { current }) => {
                    let current = current.map(|current| current.into_record());
                    self.take_current(kind, id, current, now)?;
                }
                Err(account_api::Error::SchemaNewer) => {
                    self.passed_over(kind.kind, id, SCHEMA + 1)?;
                    return Err(Error::SchemaNewer(kind.kind));
                }
                Err(account_api::Error::TooLarge) => return Err(Error::TooLarge(kind.kind)),
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::KeepsChanging(kind.kind))
    }

    /// Keeps what the account's record of `kind` and `id` holds in the list
    /// set aside, before this machine deletes it over a change made
    /// elsewhere since it last read it, as when a rename here meets an
    /// edit there: the edit is not lost.
    fn set_aside_before_deleting(&self, kind: &Kind, id: &str, now: u64) -> Result<(), Error> {
        let ids = self.ids()?;
        let locked = self.folder.lock()?;
        let Some(mirror) = locked.state.mirror(kind.kind, id) else {
            return Ok(());
        };
        if !mirror.deleting || mirror.gone {
            return Ok(());
        }
        let Some(item) = items::winning(kind, id, &mirror.body, &ids) else {
            return Ok(());
        };
        let name = items::name_of(kind, &item).unwrap_or_else(|| id.to_string());
        let mut named = Map::new();
        named.insert(name, Value::Object(item));
        let mut values = Map::new();
        values.insert(kind.kind.to_string(), Value::Object(named));
        locked.set_aside(now / 1000, Value::Object(values))?;
        Ok(())
    }

    /// Takes in the account's current record of `kind` and `id` after a
    /// write was refused, as the conflict named it or, when it named none
    /// or another record, as read again. The next write names its version.
    fn take_current(
        &self,
        kind: &'static Kind,
        id: &str,
        named: Option<Record>,
        now: u64,
    ) -> Result<(), Error> {
        let current = match named {
            Some(record) if record.kind == kind.kind && record.id == id => Some(record),
            _ => match self.api.record(kind.kind, id) {
                Ok(record) => Some(record),
                Err(account_api::Error::NotFound) => None,
                Err(error) => return Err(error.into()),
            },
        };
        match current {
            Some(record) => {
                if let Taken::Skipped(skipped) = self.take_in(record, true, now)? {
                    if skipped.why == Why::NewerSchema {
                        return Err(Error::SchemaNewer(kind.kind));
                    }
                }
            }
            None => {
                // The record is made again: its copy is written whole at
                // new times, so no earlier deletion is later than it.
                let device = self.this_device()?;
                let mut locked = self.folder.lock()?;
                let State { clock, records, .. } = &mut *locked.state;
                let mirror = records
                    .entry(kind.kind.to_string())
                    .or_default()
                    .entry(id.to_string())
                    .or_default();
                mirror.version = 0;
                mirror.gone = false;
                mirror.kept = false;
                if kind.named() && !mirror.deleting {
                    stamp_whole(mirror, clock, device, now, mirror.deleted_at);
                }
                locked.state.forget_copy(kind.kind, id);
                locked.save()?;
            }
        }
        Ok(())
    }

    /// Merges in the account's current record, read after this machine
    /// asked for it; one at a newer schema than this build writes is an
    /// error.
    pub(super) fn take_in_current(&self, record: Record, now: u64) -> Result<(), Error> {
        let kind = record.kind.clone();
        match self.take_in(record, true, now)? {
            Taken::Skipped(skipped) if skipped.why == Why::NewerSchema => Err(Error::SchemaNewer(
                kinds::find(&kind).map_or("record", |kind| kind.kind),
            )),
            _ => Ok(()),
        }
    }

    /// Opens a record read from the account and merges it in: from the
    /// feed, or the account's current one after a conflict when
    /// `current`. A record of no kind this build syncs, or of a part
    /// switched off, is left alone.
    fn take_in(&self, record: Record, current: bool, now: u64) -> Result<Taken, Error> {
        let Some(kind) = kinds::find(&record.kind) else {
            return Ok(Taken::Applied(false));
        };
        if !switched_on(&*self.folder.peek()?, kind.part) {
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
        if (!kind.named() && record.id != MAIN) || !is_valid_record_id(&record.id) {
            return skipped(Why::WrongId);
        }
        let at = if current {
            At::Current(record.version)
        } else {
            At::Read(record.version)
        };
        // A deletion is decided before the schema: its tombstone's form
        // goes by its label, never by the record's schema.
        let envelope = match &record.body {
            Some(body) if !record.deleted => body,
            _ if kind.named() => {
                let deletion = self.deletion(kind, &record)?;
                let (incoming, why) = self.weigh(kind, &record.id, at, deletion)?;
                let applied = self.apply(kind, &record.id, at, incoming, true, now)?;
                if kind.shape == Shape::Harness && applied == Some(true) && why.is_none() {
                    self.harnesses_removed
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(record.id.clone(), record.updated_by);
                }
                return match applied {
                    Some(applied) => match why {
                        Some(why) => skipped(why),
                        None => Ok(Taken::Applied(applied)),
                    },
                    None => skipped(Why::Older),
                };
            }
            _ => {
                // A deleted single record keeps its version, which the
                // next write names.
                if current {
                    let mut locked = self.folder.lock()?;
                    locked.state.mirror_mut(kind.kind, MAIN).version = record.version;
                    locked.save()?;
                }
                return Ok(Taken::Applied(false));
            }
        };
        if record.schema > SCHEMA {
            self.passed_over(kind.kind, &record.id, record.schema)?;
            return skipped(Why::NewerSchema);
        }
        if envelope.as_slice().len() > MOST_BODY {
            return skipped(Why::TooLarge);
        }
        let (_, keys) = self.keys()?;
        let place = RecordPlace {
            account: &self.account,
            kind: kind.kind,
            id: &record.id,
            version: record.version,
            schema: record.schema,
        };
        let body = match open_body(&keys, &place, envelope.as_slice()) {
            Ok(body) => body,
            Err(Unopened::Sealed(account_crypto::Error::UnknownEpoch(epoch))) => {
                return Err(self.wants_keys(epoch)?);
            }
            Err(Unopened::Sealed(_)) => return skipped(Why::DoesNotOpen),
            Err(Unopened::NotABody) => return skipped(Why::NotABody),
        };
        if kind.mirrored() {
            let ids = self.ids()?;
            if !projects::takes(&*self.folder.peek()?, kind, &record.id, &body, &ids) {
                if current {
                    // Keep transport-version bookkeeping separate from
                    // accepted content so a valid local write can advance past
                    // a rejected server version without observing clocks or
                    // merging any field.
                    let mut locked = self.folder.lock()?;
                    if let Some(mirror) = locked
                        .state
                        .records
                        .get_mut(kind.kind)
                        .and_then(|mirrors| mirrors.get_mut(&record.id))
                    {
                        mirror.version = record.version;
                        locked.save()?;
                    }
                }
                return skipped(Why::WrongId);
            }
        }
        match self.apply(kind, &record.id, at, Incoming::Body(&body), true, now)? {
            Some(applied) => Ok(Taken::Applied(applied)),
            None => skipped(Why::Older),
        }
    }

    /// What a deleted record's tombstone comes to: the time it holds when
    /// it opens for the record's place as stored and reads as one. One
    /// sealed under an epoch this machine does not hold is
    /// [`Error::NewKeys`].
    fn deletion(&self, kind: &Kind, record: &Record) -> Result<Deletion, Error> {
        let Some(envelope) = record.body.as_ref().filter(|_| record.deleted) else {
            return Ok(Deletion::Unsealed(None));
        };
        if envelope.as_slice().len() > TOMBSTONE_BYTES {
            return Ok(Deletion::Unsealed(Some(Why::TooLarge)));
        }
        let (_, keys) = self.keys()?;
        let place = RecordPlace {
            account: &self.account,
            kind: kind.kind,
            id: &record.id,
            version: record.version,
            schema: record.schema,
        };
        match open_tombstone(&keys, &place, envelope.as_slice()) {
            Ok(json) => Ok(match read_tombstone(&json) {
                Some(t) => Deletion::Sealed(t),
                None => Deletion::Unsealed(Some(Why::NotATombstone)),
            }),
            Err(account_crypto::Error::UnknownEpoch(epoch)) => Err(self.wants_keys(epoch)?),
            Err(_) => Ok(Deletion::Unsealed(Some(Why::DoesNotOpen))),
        }
    }

    /// What a deletion of `kind`'s record `id` is taken in as, with why it
    /// is not acted on when it is not: a tombstone that opened is acted
    /// on only when it is later than every time this machine holds for
    /// the record.
    fn weigh(
        &self,
        kind: &Kind,
        id: &str,
        at: At,
        deletion: Deletion,
    ) -> Result<(Incoming<'static>, Option<Why>), Error> {
        Ok(match deletion {
            Deletion::Sealed(t) => {
                let mut locked = self.folder.lock()?;
                let mut held = true;
                if let Some(mirror) = locked
                    .state
                    .records
                    .get_mut(kind.kind)
                    .and_then(|records| records.get_mut(id))
                {
                    if kind.kind == kinds::SESSION.kind
                        && !matches!(at, At::Read(version) if version <= mirror.version)
                    {
                        cancel_starter_repair(mirror);
                    }
                    held = later_than_held(mirror, t);
                    mirror.deleted_at = Some(mirror.deleted_at.map_or(t, |held| held.max(t)));
                    locked.save()?;
                }
                if held {
                    (Incoming::Deleted(t), None)
                } else {
                    (Incoming::Unsealed, Some(Why::OlderTombstone))
                }
            }
            Deletion::Unsealed(why) => (Incoming::Unsealed, why),
        })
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

    /// Merges what came in for a record `at` a version into the mirror and
    /// lays what wins over this machine, with this machine's own changes
    /// stamped first when `stamp`. Answers whether anything was laid, or
    /// none when the version is below the one kept. Nothing is taken in
    /// for a part switched off.
    pub(super) fn apply(
        &self,
        kind: &'static Kind,
        id: &str,
        at: At,
        incoming: Incoming<'_>,
        stamp: bool,
        now: u64,
    ) -> Result<Option<bool>, Error> {
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, kind.part) {
            return Ok(Some(false));
        }
        let mirror = locked.state.mirror(kind.kind, id);
        let kept = mirror.map_or(0, |mirror| mirror.version);
        let gone_kept = mirror.is_some_and(|mirror| mirror.gone);
        let copy_kept = mirror.is_some_and(|mirror| mirror.gone && mirror.kept);
        let is_gone = incoming.is_deletion();
        if is_gone && mirror.is_none() {
            // A deleted record this machine never held changes nothing.
            return Ok(Some(false));
        }
        // A body at the version kept is nothing new, unless the copy here
        // is kept over a record found gone: a body that opens says the
        // record is live.
        let same = if is_gone { gone_kept } else { !copy_kept };
        let (version, incoming) = match at {
            At::Read(version) if version < kept => return Ok(None),
            At::Read(version) if version == kept && kept != 0 && same => {
                return Ok(Some(false));
            }
            At::Read(version) | At::Current(version) => (version, incoming),
            At::Kept if mirror.is_none() => return Ok(Some(false)),
            At::Kept if copy_kept => (kept, Incoming::Unsealed),
            At::Kept if gone_kept => (kept, Incoming::Gone),
            At::Kept => (kept, incoming),
        };
        let device = self.this_device()?;
        let ids = self.ids()?;
        if kind.mirrored() {
            if matches!(at, At::Kept) {
                return Ok(Some(false));
            }
            let (saved, laid) = merge_mirrored(
                &mut locked.state,
                kind,
                id,
                at,
                version,
                incoming,
                &ids,
                now,
            );
            if saved {
                locked.save()?;
            }
            return Ok(Some(laid));
        }
        let base = locked.state.clone();
        let stamp_first = stamp && base.setup == Setup::Done;
        let style = self.local.style().ok();
        let plugins = self.local.plugins();
        let harnesses = self.local.harnesses();
        let mut merged: Option<(State, Decided)> = None;
        let written = self
            .local
            .update(&mut |current, stored| {
                if base.settings_file && !stored {
                    // A file of the defaults would be sent as this
                    // machine's change.
                    return Err(MISSING.into());
                }
                let here = Here {
                    registry: (*self.local.registry()).clone(),
                    settings: current.clone(),
                    stored,
                    style: style.clone(),
                    plugins: plugins.clone(),
                    harnesses: harnesses.clone(),
                };
                let mut state = base.clone();
                state.settings_file |= stored;
                if stamp_first {
                    self::stamp(&mut state, &here, &ids, device, now, &|_, _| false);
                }
                let decided = merge_in(
                    &mut state, kind, id, version, incoming, &here, &ids, device, now,
                );
                let change = decided.change.clone();
                merged = Some((state, decided));
                Ok(change)
            })
            .map_err(Error::Settings)?;
        let Some((mut state, decided)) = merged else {
            return Ok(Some(false));
        };
        let mut laid = !decided.fields.is_empty();
        let other_failed = match &decided.other {
            Some(other) => !self.lay_other(other, style.as_deref(), plugins.as_deref()),
            None => false,
        };
        let after = self.here_with(written.clone(), true);
        let mirror = state.mirror_mut(kind.kind, id);
        if let Shape::Fields(_) = kind.shape {
            let values = kinds::values(&written);
            for field in &decided.fields {
                if let Some(value) = values.get(*field) {
                    mirror.seen.insert(field.to_string(), value.clone());
                }
            }
        } else if decided.whole && !other_failed {
            let item = items::items(kind, &after, &ids).and_then(|items| items.get(id).cloned());
            mirror.seen = item.unwrap_or_default().into_iter().collect();
            laid = true;
        }
        // A style sheet or plugin not laid keeps what was seen before, so
        // a change made here meanwhile is stamped as one.
        if let Some(gate) = &decided.gate {
            approval::settle(&locked, kind, id, mirror, gate, laid)?;
        } else if mirror.gone && mirror.kept {
            locked.drop_pending(kind.kind, id)?;
        }
        locked.state = state.into();
        approval::prune(&locked, &ids, &after)?;
        locked.save()?;
        Ok(Some(laid))
    }

    /// Lays the style sheet, plugins or a harness manifest over this
    /// machine, each only while it is still what it was when the record
    /// was merged, `style`, `plugins` and the hash a manifest's lay names:
    /// one changed here meanwhile is left as it is. Answers whether all of
    /// it was laid.
    pub(super) fn lay_other(
        &self,
        other: &Lay,
        style: Option<&str>,
        plugins: Option<&[Plugin]>,
    ) -> bool {
        match other {
            Lay::Style(css) => {
                self.local.style().ok().as_deref() == style && self.local.set_style(css).is_ok()
            }
            Lay::Plugins(turns) => {
                let now = self.local.plugins();
                let was = |id: &str, list: Option<&[Plugin]>| {
                    list.and_then(|list| list.iter().find(|plugin| plugin.id == id))
                        .map(|plugin| plugin.on)
                };
                let mut all = true;
                for (plugin, on) in turns {
                    if was(plugin, now.as_deref()) != was(plugin, plugins) {
                        all = false;
                        continue;
                    }
                    all &= self.local.set_plugin(plugin, *on).is_ok();
                }
                all
            }
            Lay::Harness { id, text, was } => self
                .local
                .set_harness(id, text.as_deref(), was.as_deref())
                .is_ok(),
            Lay::Settings(_) => true,
        }
    }

    /// Reads the change feed from the position kept and takes in each
    /// record of a kind this build syncs whose switch is on, and counts the
    /// `pairing` and `device` changes, a position the account no longer
    /// holds as a device change. Everything else is passed over. The position is
    /// kept after each page, once what the page holds has been applied. A
    /// change of keys or a record sealed under an epoch the machine does
    /// not hold ends the reading with [`Error::NewKeys`] before the
    /// position moves past it.
    pub fn pull(&self, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let (device, keys) = self.keys()?;
        // Only a `project` record can switch a project's sync off.
        let mut projects_moved = false;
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
                    // The device changes passed over may have renamed any
                    // machine, so they count as one.
                    self.device_changes.fetch_add(1, Ordering::SeqCst);
                    let parts = parts_on(&state);
                    self.relist(&parts, true, now, &mut pulled)?;
                    self.forget_switched_off(now)?;
                    return Ok(pulled);
                }
                Err(error) => return Err(error.into()),
            };
            self.local.feed_read(page.mail);
            let mut removed_streams: Vec<Id> = Vec::new();
            let mut restored_streams: Vec<Id> = Vec::new();
            for change in page.changes {
                match change {
                    Change::Record { record, .. } => {
                        if record.kind == "notifications" {
                            self.notification_changes.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        let Some(kind) = kinds::find(&record.kind) else {
                            continue;
                        };
                        projects_moved |= kind.kind == kinds::PROJECT.kind;
                        self.note(self.take_in(record, false, now)?, kind, &mut pulled);
                    }
                    Change::Device {
                        device_id,
                        removed: true,
                        ..
                    } if device_id == device => return Err(Error::Removed),
                    Change::Device { .. } => {
                        self.device_changes.fetch_add(1, Ordering::SeqCst);
                    }
                    Change::Keys { epoch, .. } if epoch > keys.latest().epoch() => {
                        return Err(self.wants_keys(epoch)?);
                    }
                    Change::Pairing { .. } => {
                        self.pairing_changes.fetch_add(1, Ordering::SeqCst);
                    }
                    Change::Transcript {
                        session_id,
                        removed,
                        ..
                    } => {
                        if removed {
                            removed_streams.push(session_id);
                        } else {
                            restored_streams.push(session_id);
                        }
                        self.storage_changes.fetch_add(1, Ordering::SeqCst);
                    }
                    Change::Account { .. } => {
                        self.storage_changes.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => {}
                }
            }
            let mut locked = self.folder.lock()?;
            let mut save = false;
            for id in removed_streams {
                save |= locked.state.removed_streams.insert(id);
            }
            for id in restored_streams {
                save |= locked.state.removed_streams.remove(&id);
            }
            if page.next_since > locked.state.feed {
                locked.state.read_feed_to(page.next_since);
                save = true;
            }
            if save {
                locked.save()?;
            }
            if !page.more || page.next_since <= state.feed {
                break;
            }
        }
        if projects_moved {
            self.forget_switched_off(now)?;
        }
        Ok(pulled)
    }

    fn note(&self, taken: Taken, kind: &Kind, pulled: &mut Pulled) {
        match taken {
            Taken::Applied(true) if !pulled.applied.contains(&kind.kind) => {
                pulled.applied.push(kind.kind);
            }
            Taken::Applied(_) => {}
            Taken::Skipped(skipped) => pulled.skipped.push(skipped),
        }
    }

    /// Every record of the kinds whose part is among `parts`, as the
    /// account lists them, and the feed position when the first listing
    /// began. Records that do not open are reported and left out.
    pub(super) fn list(
        &self,
        parts: &[Part],
        skipped: &mut Vec<Skipped>,
    ) -> Result<Listing, Error> {
        let kinds: Vec<&'static Kind> = KINDS
            .iter()
            .filter(|kind| parts.contains(&kind.part))
            .collect();
        self.list_kinds(&kinds, skipped)
    }

    fn list_kinds(
        &self,
        kinds: &[&'static Kind],
        skipped: &mut Vec<Skipped>,
    ) -> Result<Listing, Error> {
        let mut listing = Listing::default();
        let mut feed: Option<u64> = None;
        for kind in kinds {
            let mut after: Option<String> = None;
            let mut whole = false;
            for _ in 0..MOST_PAGES {
                self.go_on()?;
                let page = self.api.records(Some(kind.kind), after.as_deref())?;
                feed = Some(feed.map_or(page.feed, |feed| feed.min(page.feed)));
                for record in page.records {
                    if record.kind != kind.kind {
                        continue;
                    }
                    match self.open(kind, &record)? {
                        Opened::Live(body) => {
                            listing.order.push((kind, record.id.clone()));
                            listing
                                .records
                                .insert((kind.kind, record.id.clone()), (record, body));
                        }
                        Opened::Deleted(deletion) => {
                            listing.seen.insert((kind.kind, record.id.clone()));
                            if !kind.named() {
                                continue;
                            }
                            if let Deletion::Unsealed(Some(why)) = deletion {
                                skipped.push(Skipped {
                                    kind: record.kind.clone(),
                                    id: record.id.clone(),
                                    version: record.version,
                                    why,
                                });
                            }
                            listing
                                .gone
                                .push((kind, record.id.clone(), record.version, deletion));
                        }
                        Opened::Skip(why) => {
                            listing.seen.insert((kind.kind, record.id.clone()));
                            skipped.push(Skipped {
                                kind: record.kind.clone(),
                                id: record.id.clone(),
                                version: record.version,
                                why,
                            });
                        }
                    }
                }
                match page.next {
                    Some(next) => after = Some(next),
                    None => {
                        whole = true;
                        break;
                    }
                }
            }
            if whole {
                listing.whole.push(kind);
            }
        }
        listing.feed = match feed {
            Some(feed) => feed,
            // Listing nothing, the account's position is read from an
            // empty listing.
            None => self.api.records(Some(KINDS[0].kind), None)?.feed,
        };
        Ok(listing)
    }

    /// The body of a live record, what a deleted one's tombstone comes to,
    /// or why it is skipped. A deletion is decided before the schema. A
    /// record of a newer schema is noted; one sealed under an epoch the
    /// machine does not hold is [`Error::NewKeys`].
    fn open(&self, kind: &Kind, record: &Record) -> Result<Opened, Error> {
        if (!kind.named() && record.id != MAIN) || !is_valid_record_id(&record.id) {
            return Ok(Opened::Skip(Why::WrongId));
        }
        let Some(envelope) = record.body.as_ref().filter(|_| !record.deleted) else {
            return Ok(Opened::Deleted(self.deletion(kind, record)?));
        };
        if record.schema > SCHEMA {
            self.passed_over(kind.kind, &record.id, record.schema)?;
            return Ok(Opened::Skip(Why::NewerSchema));
        }
        if envelope.as_slice().len() > MOST_BODY {
            return Ok(Opened::Skip(Why::TooLarge));
        }
        let (_, keys) = self.keys()?;
        let place = RecordPlace {
            account: &self.account,
            kind: kind.kind,
            id: &record.id,
            version: record.version,
            schema: record.schema,
        };
        let body = match open_body(&keys, &place, envelope.as_slice()) {
            Ok(body) => body,
            Err(Unopened::Sealed(account_crypto::Error::UnknownEpoch(epoch))) => {
                return Err(self.wants_keys(epoch)?);
            }
            Err(Unopened::Sealed(_)) => return Ok(Opened::Skip(Why::DoesNotOpen)),
            Err(Unopened::NotABody) => return Ok(Opened::Skip(Why::NotABody)),
        };
        if kind.mirrored() {
            let ids = self.ids()?;
            if !projects::takes(&*self.folder.peek()?, kind, &record.id, &body, &ids) {
                return Ok(Opened::Skip(Why::WrongId));
            }
        }
        Ok(Opened::Live(body))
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
            self.notification_changes.fetch_add(1, Ordering::Relaxed);
            let mut locked = self.folder.lock()?;
            locked.state.listed_to(listing.feed);
            locked.save()?;
        }
        Ok(())
    }

    /// Merges a listing in by time. A named record this machine had from
    /// the account that a whole listing of its kind leaves out is gone
    /// from the account, and its copy here is kept.
    pub(super) fn merge_listing(
        &self,
        listing: &Listing,
        now: u64,
        pulled: &mut Pulled,
    ) -> Result<(), Error> {
        for (kind, id) in &listing.order {
            let (record, body) = &listing.records[&(kind.kind, id.clone())];
            let at = At::Read(record.version);
            if let Some(applied) = self.apply(kind, id, at, Incoming::Body(body), true, now)? {
                self.note(Taken::Applied(applied), kind, pulled);
            }
        }
        let mut gone = listing.gone.clone();
        let state = self.folder.peek()?;
        for kind in &listing.whole {
            if !kind.named() {
                continue;
            }
            for (id, mirror) in state.records.get(kind.kind).into_iter().flatten() {
                let listed = listing.records.contains_key(&(kind.kind, id.clone()))
                    || listing.seen.contains(&(kind.kind, id.clone()));
                if !listed && mirror.version > 0 && !mirror.gone {
                    gone.push((kind, id.clone(), mirror.version, Deletion::Unsealed(None)));
                }
            }
        }
        for (kind, id, version, deletion) in gone {
            let at = At::Read(version);
            let (incoming, why) = self.weigh(kind, &id, at, deletion)?;
            if let Some(applied) = self.apply(kind, &id, at, incoming, true, now)? {
                self.note(Taken::Applied(applied), kind, pulled);
                if why == Some(Why::OlderTombstone) {
                    pulled.skipped.push(Skipped {
                        kind: kind.kind.to_string(),
                        id: id.clone(),
                        version,
                        why: Why::OlderTombstone,
                    });
                }
            }
        }
        Ok(())
    }

    /// Takes in what an older build left alone, once the records are set
    /// up: lays each mirror over this machine again, so a value an older
    /// build did not take is taken once this one does, and lists again
    /// each kind passed over for a schema this build reads and each kind
    /// the feed was not read for, every kind when a build that does not
    /// say what it read moved the feed: see [`State::kinds_unread`]. Each
    /// kind is listed and merged on its own, and is noted read once it
    /// listed to the end or its part is off, which lists it on switching
    /// on. The feed position stays where it is.
    pub fn catch_up(&self, now: u64) -> Result<Pulled, Error> {
        let mut pulled = Pulled::default();
        let readable: Vec<&'static Kind> =
            {
                let mut locked = self.folder.lock()?;
                if locked.state.setup != Setup::Done {
                    return Ok(pulled);
                }
                if !locked.state.deletions_checked {
                    self.keep_gone_copies(&mut locked, now)?;
                }
                KINDS
                    .iter()
                    .filter(|kind| {
                        locked.state.records.get(kind.kind).is_some_and(|mirrors| {
                            mirrors.values().any(Mirror::passed_and_readable)
                        })
                    })
                    .collect()
            };
        let state = self.folder.peek()?;
        for kind in KINDS.iter() {
            let record_ids: Vec<String> = state
                .records
                .get(kind.kind)
                .map(|mirrors| mirrors.keys().cloned().collect())
                .unwrap_or_default();
            for id in record_ids {
                let empty = Body::default();
                let incoming = Incoming::Body(&empty);
                if let Some(applied) = self.apply(kind, &id, At::Kept, incoming, true, now)? {
                    self.note(Taken::Applied(applied), kind, &mut pulled);
                }
            }
        }
        let state = self.folder.peek()?;
        let unread = state.kinds_unread();
        let due = KINDS
            .iter()
            .filter(|kind| readable.contains(kind) || unread.contains(kind));
        for kind in due {
            if switched_on(&state, kind.part) {
                let listing = self.list_kinds(&[kind], &mut pulled.skipped)?;
                self.merge_listing(&listing, now, &mut pulled)?;
                if !listing.whole.contains(&kind) {
                    continue;
                }
            }
            let mut locked = self.folder.lock()?;
            if let Some(mirrors) = locked.state.records.get_mut(kind.kind) {
                for mirror in mirrors.values_mut() {
                    if mirror.passed_and_readable() {
                        mirror.passed_schema = 0;
                    }
                }
            }
            if locked.state.feed == state.feed {
                locked.state.read_kinds(&[kind]);
            }
            locked.save()?;
        }
        Ok(pulled)
    }

    /// The plugins on in the account's record that are not installed
    /// here, by id, with where to install each from when the record says
    /// so in a form this machine trusts: see [`trusted_location`]. One
    /// whose location is not trusted is offered by id alone. They are
    /// offered, never installed.
    pub fn offered_plugins(&self) -> Result<Vec<Plugin>, Error> {
        let state = self.folder.peek()?;
        if !switched_on(&state, Part::AgentsAndPreferences) {
            return Ok(Vec::new());
        }
        let Some(installed) = self.local.plugins() else {
            return Ok(Vec::new());
        };
        let Some(mirror) = state.mirror(kinds::PLUGINS.kind, MAIN) else {
            return Ok(Vec::new());
        };
        let text = |value: &Value, key: &str| value.get(key)?.as_str().map(str::to_string);
        Ok(mirror
            .body
            .fields
            .iter()
            .filter(|(id, _)| !installed.iter().any(|plugin| &plugin.id == *id))
            .filter(|(_, entry)| entry.value.get("on").and_then(Value::as_bool) == Some(true))
            .map(|(id, entry)| {
                let location = text(&entry.value, "location")
                    .filter(|location| trusted_location(id, location));
                let reference = location
                    .as_ref()
                    .and_then(|_| text(&entry.value, "reference"));
                Plugin {
                    id: id.clone(),
                    on: true,
                    location,
                    reference,
                }
            })
            .collect())
    }

    /// Once, for records found gone before this machine checked the
    /// deletions it acts on: a thing still here whose record is gone is
    /// kept, as for a deletion without a tombstone, and nothing waits for
    /// approval to remove it. A copy unavailable here is listed when it
    /// becomes available again.
    fn keep_gone_copies(&self, locked: &mut state::Locked, now: u64) -> Result<(), Error> {
        let here = self.here()?;
        let ids = self.ids()?;
        let mut found = Vec::new();
        for kind in KINDS.iter().filter(|kind| kind.named()) {
            let items = items::items(kind, &here, &ids);
            for (id, mirror) in locked.state.records.get(kind.kind).into_iter().flatten() {
                if !mirror.gone || mirror.kept || mirror.deleting {
                    continue;
                }
                let item = items.as_ref().and_then(|items| items.get(id));
                found.push((
                    kind,
                    id.clone(),
                    item.map(|item| items::name_of(kind, item)),
                ));
            }
        }
        for (kind, id, name) in found {
            locked.state.mirror_mut(kind.kind, &id).kept = true;
            if let Some(name) = name {
                locked
                    .state
                    .keep_copy(kind.kind, &id, name.unwrap_or_default(), now);
            }
            locked.drop_pending(kind.kind, &id)?;
        }
        locked.state.deletions_checked = true;
        locked.save()?;
        Ok(())
    }

    /// The things kept here whose records are gone from the account
    /// without a deletion this machine acts on, in the parts whose switch
    /// is on, until the user removes them here or writes them back.
    pub fn kept(&self) -> Result<Vec<state::KeptCopy>, Error> {
        let state = self.folder.peek()?;
        Ok(state
            .kept
            .iter()
            .filter(|kept| {
                kinds::find(&kept.kind).is_some_and(|kind| switched_on(&state, kind.part))
                    && state
                        .mirror(&kept.kind, &kept.id)
                        .is_some_and(|mirror| mirror.gone && mirror.kept)
            })
            .cloned()
            .collect())
    }

    /// The kind and mirror of a thing kept here, for an answer to it.
    fn kept_one(state: &State, kind: &str, id: &str) -> Result<&'static Kind, Error> {
        let kind = kinds::find(kind).ok_or(Error::NotKept)?;
        let kept = state
            .mirror(kind.kind, id)
            .is_some_and(|mirror| mirror.gone && mirror.kept);
        if !kept || state.setup != Setup::Done || !switched_on(state, kind.part) {
            return Err(Error::NotKept);
        }
        Ok(kind)
    }

    /// Writes a thing kept here back to the account: every field at a new
    /// time, so the record is live again at the next write, also over
    /// a deletion it overrides.
    pub fn write_back(&self, kind: &str, id: &str, now: u64) -> Result<(), Error> {
        let device = self.this_device()?;
        let mut locked = self.folder.lock()?;
        let kind = Self::kept_one(&locked.state, kind, id)?;
        let here = self.here()?;
        let ids = self.ids()?;
        let item = items::items(kind, &here, &ids)
            .and_then(|items| items.get(id).cloned())
            .ok_or(Error::NotKept)?;
        let State { clock, records, .. } = &mut *locked.state;
        let mirror = records
            .get_mut(kind.kind)
            .and_then(|m| m.get_mut(id))
            .ok_or(Error::NotKept)?;
        stamp_record(kind, id, mirror, clock, Some(&item), device, now, true);
        locked.state.forget_copy(kind.kind, id);
        locked.save()?;
        Ok(())
    }

    /// Removes a thing kept here from this machine too, as a removal made
    /// here. Nothing is sent, since the account's record is gone already.
    pub fn remove_kept(&self, kind: &str, id: &str, now: u64) -> Result<(), Error> {
        let kind = Self::kept_one(&*self.folder.peek()?, kind, id)?;
        let ids = self.ids()?;
        let style = self.local.style().ok();
        let plugins = self.local.plugins();
        let harnesses = self.local.harnesses();
        let mut other = None;
        self.local
            .update(&mut |current, stored| {
                let here = Here {
                    registry: (*self.local.registry()).clone(),
                    settings: current.clone(),
                    stored,
                    style: style.clone(),
                    plugins: plugins.clone(),
                    harnesses: harnesses.clone(),
                };
                match items::lay(kind, &here, &ids, id, None)? {
                    Some(Lay::Settings(change)) => Ok(change),
                    laid => {
                        other = laid;
                        Ok(Value::Object(Map::new()))
                    }
                }
            })
            .map_err(Error::Settings)?;
        if let Some(other) = &other {
            if !self.lay_other(other, style.as_deref(), plugins.as_deref()) {
                return Err(Error::Settings("the thing changed here meanwhile".into()));
            }
        }
        self.note_local(now)?;
        let mut locked = self.folder.lock()?;
        locked.state.forget_copy(kind.kind, id);
        locked.save()?;
        Ok(())
    }

    /// The harness manifests a deletion from the account removed here
    /// since the engine was made, by record id, with the machine the
    /// account says deleted each.
    pub fn harnesses_removed(&self) -> BTreeMap<String, Id> {
        self.harnesses_removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The harness manifests whose record's text was last written by
    /// another machine, by id, with that text and the machine. The machine
    /// is a label only: records are not signed per machine.
    pub fn harnesses_from_elsewhere(&self) -> Result<BTreeMap<String, (String, Id)>, Error> {
        let state = self.folder.peek()?;
        let device = self.this_device()?;
        let ids = self.ids()?;
        let kind = &kinds::HARNESS;
        let mut found = BTreeMap::new();
        for (id, mirror) in state.records.get(kind.kind).into_iter().flatten() {
            if mirror.gone {
                continue;
            }
            let Some(item) = items::winning(kind, id, &mirror.body, &ids) else {
                continue;
            };
            let (Some(name), Some(text)) = (
                items::name_of(kind, &item),
                item.get("toml").and_then(Value::as_str),
            ) else {
                continue;
            };
            let Some(entry) = mirror.body.fields.get("toml") else {
                continue;
            };
            if entry.device != device {
                found.insert(name, (text.to_string(), entry.device));
            }
        }
        Ok(found)
    }

    /// The names made on this machine and on another apart whose records
    /// met and were merged by field, until [`dismiss_met`](Self::dismiss_met).
    pub fn met(&self) -> Result<Vec<state::Met>, Error> {
        Ok(self.folder.peek()?.met.clone())
    }

    /// Forgets that the record of `kind` and `id` met another, once the
    /// user was told.
    pub fn dismiss_met(&self, kind: &str, id: &str) -> Result<(), Error> {
        let mut locked = self.folder.lock()?;
        let before = locked.state.met.len();
        locked
            .state
            .met
            .retain(|met| !(met.kind == kind && met.id == id));
        if locked.state.met.len() != before {
            locked.save()?;
        }
        Ok(())
    }
}

/// What writing a record again under the newest epoch did.
enum Again {
    Written,
    /// Not sealed under an older epoch, or not to be written again.
    Left,
    /// Written meanwhile elsewhere: looked at again on the next pass.
    Later,
}

/// Whether a plugin's location from the account is one an offer may name:
/// an `https` or `ssh` URL with a host, nothing a shell or git reads as an
/// option, and the source it makes the one the plugin's id names.
pub fn trusted_location(id: &str, location: &str) -> bool {
    let Some((source, name)) = id.split_once('/') else {
        return false;
    };
    if source.is_empty() || name.is_empty() {
        return false;
    }
    let Some(rest) = location
        .strip_prefix("https://")
        .or_else(|| location.strip_prefix("ssh://"))
    else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default();
    let clean = |c: char| c.is_ascii_alphanumeric() || "-._~:/@%+".contains(c);
    !host.is_empty()
        && !host.starts_with('-')
        && rest.chars().all(clean)
        && !rest.contains("..")
        && crate::plugins::source_id(location) == source
}

/// The parts whose switch is on.
pub(super) fn parts_on(state: &State) -> Vec<Part> {
    [Part::Look, Part::AgentsAndPreferences, Part::Sessions]
        .into_iter()
        .filter(|part| switched_on(state, *part))
        .collect()
}

/// The project `identity` as its records in `state` hold it together.
fn project_in(state: &State, ids: &Ids, identity: &ProjectIdentity) -> Option<ProjectRecord> {
    let item = projects::fields_for(state, ids, identity)?;
    items::project_record(&projects::id_for(state, ids, identity), &item)
}

/// What a record listed comes to.
enum Opened {
    Live(Body),
    Deleted(Deletion),
    Skip(Why),
}

fn cancel_starter_repair(mirror: &mut Mirror) {
    let repaired = mirror.body.fields.get("starter").is_some_and(|field| {
        mirror
            .rest
            .get("starterChecked")
            .is_some_and(|mark| mark == &field.stamp.to_string())
    });
    if repaired && mirror.pending.remove("starter") {
        mirror.body.fields.remove("starter");
        mirror.rest.remove("starterChecked");
    }
}

/// Merges an incoming record of a kind kept in the mirror alone into the
/// mirror in `state`, without touching `settings.json`. Validates the
/// incoming body (a project's identity against `id`) before observing any
/// clocks or merging any fields. Answers `(state_changed, item_changed)`.
#[allow(clippy::too_many_arguments)]
fn merge_mirrored(
    state: &mut State,
    kind: &'static Kind,
    id: &str,
    at: At,
    version: u64,
    incoming: Incoming<'_>,
    ids: &Ids,
    now: u64,
) -> (bool, bool) {
    // A repair is evidence about an existing session, never a request
    // to restore it or to override a claim racing the upload.
    if kind.kind == kinds::SESSION.kind
        && match incoming {
            Incoming::Body(body) => {
                body.fields
                    .get("starter")
                    .is_some_and(|entry| !entry.value.is_null())
                    || body.fields.contains_key("moved")
                    || body
                        .fields
                        .get("detached")
                        .is_some_and(|entry| entry.value == true)
            }
            _ => true,
        }
    {
        if let Some(mirror) = state
            .records
            .get_mut(kind.kind)
            .and_then(|records| records.get_mut(id))
        {
            cancel_starter_repair(mirror);
        }
    }
    match incoming {
        Incoming::Body(body) => {
            if !projects::takes(state, kind, id, body, ids) {
                if matches!(at, At::Current(_)) {
                    if let Some(mirror) = state
                        .records
                        .get_mut(kind.kind)
                        .and_then(|mirrors| mirrors.get_mut(id))
                    {
                        mirror.version = version;
                        return (true, false);
                    }
                }
                return (false, false);
            }
            for entry in body.fields.values() {
                state.clock.observe(entry.stamp, now);
            }
            let mirror = state.mirror_mut(kind.kind, id);
            let before = items::winning(kind, id, &mirror.body, ids);
            let was_gone = mirror.gone;
            mirror.body.merge(body);
            mirror.version = version;
            mirror.gone = false;
            mirror.kept = false;
            let kept = &mirror.body;
            mirror.pending.retain(|field| {
                let sent = body.fields.get(field);
                !sent.is_some_and(|sent| {
                    kept.fields
                        .get(field)
                        .is_some_and(|kept| kept.same_write(sent))
                })
            });
            let after = items::winning(kind, id, &mirror.body, ids);
            (true, after.is_some() && (before != after || was_gone))
        }
        Incoming::Deleted(t) => {
            let mirror = state.mirror_mut(kind.kind, id);
            if !later_than_held(mirror, t) {
                return merge_mirrored(state, kind, id, at, version, Incoming::Unsealed, ids, now);
            }
            let local_wins = !mirror.pending.is_empty() || mirror.deleting;
            let had = !mirror.gone && items::winning(kind, id, &mirror.body, ids).is_some();
            mirror.deleted_at = Some(mirror.deleted_at.map_or(t, |held| held.max(t)));
            mirror.version = version;
            mirror.gone = true;
            mirror.kept = false;
            if !local_wins {
                mirror.body = Body::default();
            }
            state.clock.observe(t, now);
            (true, !local_wins && had)
        }
        Incoming::Gone => {
            let mirror = state.mirror_mut(kind.kind, id);
            let local_wins = !mirror.pending.is_empty() || mirror.deleting;
            let had = !mirror.gone && items::winning(kind, id, &mirror.body, ids).is_some();
            mirror.version = version;
            mirror.gone = true;
            if !local_wins {
                mirror.body = Body::default();
            }
            (true, !local_wins && had)
        }
        Incoming::Unsealed => {
            let mirror = state.mirror_mut(kind.kind, id);
            mirror.version = version;
            mirror.gone = true;
            mirror.kept = !mirror.deleting;
            (true, false)
        }
    }
}

/// The account's records of some kinds, with their bodies.
#[derive(Default)]
pub(super) struct Listing {
    /// Live records, by kind and id.
    pub(super) records: BTreeMap<(&'static str, String), (Record, Body)>,
    /// The live records in the order listed: kind by kind as [`KINDS`]
    /// has them.
    pub(super) order: Vec<(&'static Kind, String)>,
    /// Deleted named records, with their versions and what their
    /// tombstones came to.
    pub(super) gone: Vec<(&'static Kind, String, u64, Deletion)>,
    /// Records listed that are not live or did not open.
    pub(super) seen: BTreeSet<(&'static str, String)>,
    /// The kinds listed to the end.
    pub(super) whole: Vec<&'static Kind>,
    pub(super) feed: u64,
}

impl Engine {
    pub(crate) fn notification_project(
        &self,
        ids: &Ids,
        identity: &ProjectIdentity,
    ) -> Option<Vec<String>> {
        let state = self.folder.peek().ok()?;
        if !state.switches.sessions {
            return None;
        }
        let project = project_in(&state, ids, identity)?;
        if !project.sync {
            return None;
        }
        let mut aliases = projects::written_to(&state, ids, identity);
        aliases.insert(0, project.id);
        Some(aliases)
    }
}
