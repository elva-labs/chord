//! The account's `hints` record on a phone: which one-time hints were
//! shown on any device, and the one switch for them.
//!
//! A phone reads the record through its [`Reader`] and may write two
//! things to it: that a hint was shown, and the switch. What it writes is
//! kept sealed in a file of its own until the records it has read hold it,
//! so it stands at once, with no network, and across a restart.
//! [`send`] writes it to the account and is safe to call again.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::account_api::Error;
use crate::account_crypto::envelope::{open_record, seal_record, RecordPlace};
use crate::account_crypto::wire::{Bytes, Id, PutRecord};
use crate::account_phone::keys;
use crate::account_records::{Reader, HINTS, MAIN, SCHEMA};
use crate::account_signin::Client;
use crate::account_store::Account;
use crate::account_sync::body::{Body, Entry};
use crate::account_sync::clock::Clock;
use crate::account_sync::open_body;

/// The file of what is still to be sent, in the folder of the store.
pub const FILE: &str = "hints.json";

const ON: &str = "on";
const SHOWN: &str = "shown.";
const LONGEST_ID: usize = 64;

/// Held while the file is read and written again, never across a network
/// call.
static FILE_TURN: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Hints {
    /// None where nobody chose.
    pub on: Option<bool>,
    pub shown: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Change {
    pub on: Option<bool>,
    /// The hint that was shown, or whose feature was used.
    pub shown: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Pending {
    account: Id,
    body: Bytes,
}

/// What the account says of the hints, with what this phone still has to
/// send. None until the account's record has been read once, and while a
/// later Chord wrote it in a way this build does not read.
pub fn read(reader: &Reader) -> Result<Option<Hints>, Error> {
    let held = held(reader.client())?;
    let Some(mut body) = reader.hints().map_err(|_| Error::Invalid("records"))? else {
        return Ok(None);
    };
    if let Some(pending) = load(&path(reader.client()), &held) {
        body.merge(&unsent(&pending, &body));
    }
    Ok(Some(Hints {
        on: body.fields.get(ON).and_then(|entry| entry.value.as_bool()),
        shown: body
            .fields
            .iter()
            .filter(|(_, entry)| entry.value == Value::Bool(true))
            .filter_map(|(field, _)| field.strip_prefix(SHOWN))
            .map(String::from)
            .collect(),
    }))
}

/// Keeps `change` on this phone, to be sent.
pub fn change(reader: &Reader, change: &Change) -> Result<(), Error> {
    let client = reader.client();
    let held = held(client)?;
    let device = *held.device().ok_or(Error::NotSignedIn)?;
    let known = reader
        .hints()
        .map_err(|_| Error::Invalid("records"))?
        .unwrap_or_default();
    let now = client.phone_now().saturating_mul(1000);
    let _turn = turn();
    let path = path(client);
    let mut pending = load(&path, &held).unwrap_or_default();
    let mut fields = Vec::new();
    if let Some(on) = change.on {
        fields.push((ON.to_string(), on));
    }
    if let Some(id) = &change.shown {
        if !(1..=LONGEST_ID).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Invalid("hint"));
        }
        fields.push((format!("{SHOWN}{id}"), true));
    }
    let mut clock = Clock::default();
    for (field, value) in fields {
        let current = match (known.fields.get(&field), pending.fields.get(&field)) {
            (Some(known), Some(pending)) if known.beats(pending) => Some(known),
            (known, pending) => pending.or(known),
        };
        if current.is_some_and(|entry| entry.value == value) {
            continue;
        }
        let stamp = clock.stamp_over(current, now);
        pending.set(&field, Entry::new(value.into(), stamp, device));
    }
    save(&path, &held, &pending)
}

/// Writes to the account what it does not have yet, and forgets what the
/// records read from it hold.
pub fn send(reader: &Reader) -> Result<(), Error> {
    let client = reader.client();
    let path = path(client);
    if !path.exists() {
        return Ok(());
    }
    let (held, api, _) = client.account_snapshot()?;
    let Some(known) = reader.hints().map_err(|_| Error::Invalid("records"))? else {
        return Ok(());
    };
    let pending = {
        let _turn = turn();
        let left = unsent(&load(&path, &held).unwrap_or_default(), &known);
        save(&path, &held, &left)?;
        left
    };
    if pending.fields.is_empty() {
        return Ok(());
    }
    let api = api.asking_once();
    let keys = held.epoch_keys().ok_or(Error::NotSignedIn)?;
    for _ in 0..4 {
        let (version, mut body) = match api.record(HINTS, MAIN) {
            Ok(record) if record.schema != SCHEMA => return Err(Error::Invalid("hints record")),
            Ok(record) if record.deleted => (record.version, Body::default()),
            Ok(record) => {
                let raw = record.body.ok_or(Error::Invalid("hints record"))?;
                let body = open_body(keys, &place(held.id(), record.version), raw.as_slice())
                    .map_err(|_| Error::Invalid("hints record"))?;
                (record.version, body)
            }
            Err(Error::NotFound) => (0, Body::default()),
            Err(error) => return Err(error),
        };
        if body.merge(&unsent(&pending, &body)).is_empty() {
            return Ok(());
        }
        let next = version.checked_add(1).ok_or(Error::Invalid("version"))?;
        let sealed = seal_record(keys, &place(held.id(), next), &body.to_json())
            .map_err(|_| Error::Invalid("hints"))?;
        let put = PutRecord {
            if_version: version,
            schema: SCHEMA,
            body: sealed.into(),
            deleted: false,
        };
        match api.put_record(HINTS, MAIN, &put) {
            Ok(_) => return Ok(()),
            Err(Error::Conflict { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Err(Error::Invalid("concurrent hints edits"))
}

/// The entries of `pending` that `known` does not hold. A hint that is
/// known as shown needs no second word of it.
fn unsent(pending: &Body, known: &Body) -> Body {
    let mut left = Body::default();
    for (field, entry) in &pending.fields {
        let has = known.fields.get(field).is_some_and(|known| {
            !entry.beats(known) || (field != ON && known.value == entry.value)
        });
        if !has {
            left.set(field, entry.clone());
        }
    }
    left
}

fn held(client: &Client) -> Result<Account, Error> {
    keys::held(client).map_err(|error| match error {
        keys::Error::Removed | keys::Error::NotPaired => Error::NotSignedIn,
        _ => Error::Invalid("account store"),
    })
}

fn place(account: &Id, version: u64) -> RecordPlace<'_> {
    RecordPlace {
        account,
        kind: HINTS,
        id: MAIN,
        version,
        schema: SCHEMA,
    }
}

/// The place the file's body is sealed at, which no record of the account
/// has.
fn file_place(account: &Id) -> RecordPlace<'_> {
    RecordPlace {
        kind: "phone-hints",
        ..place(account, 1)
    }
}

fn path(client: &Client) -> PathBuf {
    client.store().folder().join(FILE)
}

fn turn() -> MutexGuard<'static, ()> {
    FILE_TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the file holds for the account `held`. None for no file, or one
/// that does not open.
fn load(path: &Path, held: &Account) -> Option<Body> {
    let pending: Pending = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if pending.account != *held.id() {
        return None;
    }
    let place = file_place(held.id());
    Body::read(&open_record(held.epoch_keys()?, &place, pending.body.as_slice()).ok()?).ok()
}

/// Keeps `body` sealed, or no file where it holds nothing.
fn save(path: &Path, held: &Account, body: &Body) -> Result<(), Error> {
    let failed = |_| Error::Invalid("hints file");
    if body.fields.is_empty() {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(failed(error)),
            _ => Ok(()),
        };
    }
    let keys = held.epoch_keys().ok_or(Error::NotSignedIn)?;
    let sealed = seal_record(keys, &file_place(held.id()), &body.to_json())
        .map_err(|_| Error::Invalid("hints"))?;
    let pending = Pending {
        account: *held.id(),
        body: sealed.into(),
    };
    let write = || -> std::io::Result<()> {
        let partial = path.with_extension("json.partial");
        let mut file = File::create(&partial)?;
        file.write_all(&serde_json::to_vec(&pending)?)?;
        file.sync_all()?;
        fs::rename(partial, path)
    };
    write().map_err(failed)
}

#[cfg(test)]
#[path = "account_hints/tests.rs"]
mod tests;
