//! Exporting what the account holds, as one zip the user can read.
//!
//! The account's server holds nothing it can read, so the export is made
//! here: every record is listed and opened with the keys this machine
//! holds, and written with the facts the account returns about itself,
//! its machines, the versions it keeps, its transcripts and its assets.
//! The zip is written beside its final name and moved there once whole,
//! so a cancelled or failed export leaves nothing that looks finished.
//!
//! Inside one folder named as the zip:
//!
//! - `README.md`, saying what each file holds.
//! - `account.json`: the account, its usage, limits and settings.
//! - `machines.json`: the machines, with their names opened.
//! - `records.json`: every record's kind, id, version, schema, size, when
//!   and by which machine and Chord it was written, and whether it is
//!   deleted.
//! - `settings/<kind>.json` for a kind with one record, and
//!   `settings/<kind>/<id>.json` for a kind with one per name: the values
//!   the record holds, by field.
//! - `other/<kind>/<id>.json`: a record of a kind this Chord does not
//!   know, as it opened.
//! - `history.json`, `transcripts.json` and `assets.json`: the versions
//!   kept, the transcripts and the assets, as the account lists them.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map, Value};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use super::{AccountHere, Inner};
use crate::account_api::{self, HistoryQuery};
use crate::account_crypto;
use crate::account_crypto::envelope::{open_record, RecordPlace};
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::{Id, Record};
use crate::account_signin::Cancel;
use crate::account_sync::body::Body;
use crate::account_sync::kinds;

/// The most pages of one listing read, so an account that lists without
/// end cannot keep the export going.
const MOST_PAGES: usize = 10_000;

/// What the export is doing, as the window says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportStage {
    Account,
    Settings,
    History,
    Transcripts,
    Writing,
}

/// How far the export is: the stage, and how many of its items are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgress {
    pub stage: ExportStage,
    pub done: u64,
}

/// Where the export was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    pub path: String,
    /// The file's name.
    pub name: String,
    pub bytes: u64,
}

/// What the export read from the account, before it is written.
#[derive(Default)]
struct Gathered {
    account: Value,
    machines: Value,
    records: Vec<Value>,
    /// Files by their path inside the folder.
    files: BTreeMap<String, Value>,
    history: Vec<Value>,
    transcripts: Vec<Value>,
    assets: Value,
}

impl AccountHere {
    /// Writes everything the account holds into a zip in `folder`, named
    /// for `day` (`YYYY-MM-DD`), telling `progress` as it goes. Answers
    /// none when `cancel` was set first.
    pub fn export(
        &self,
        folder: &Path,
        day: &str,
        progress: impl Fn(ExportProgress),
        cancel: &Cancel,
    ) -> Result<Option<Exported>, String> {
        self.inner.ask_keychain_again();
        self.inner.export(folder, day, &progress, cancel)
    }
}

/// Whether `day` reads as `YYYY-MM-DD`.
fn is_day(day: &str) -> bool {
    let bytes = day.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(at, byte)| match at {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// The first name in `folder` no file has: `<stem>.zip`, then
/// `<stem>-2.zip` and on.
fn free_name(folder: &Path, stem: &str) -> String {
    let mut name = format!("{stem}.zip");
    let mut n = 2;
    while folder.join(&name).exists() {
        name = format!("{stem}-{n}.zip");
        n += 1;
    }
    name
}

impl Inner {
    fn export(
        &self,
        folder: &Path,
        day: &str,
        progress: &dyn Fn(ExportProgress),
        cancel: &Cancel,
    ) -> Result<Option<Exported>, String> {
        if !is_day(day) {
            return Err(format!("{day} is not a day"));
        }
        let account = self.account()?;
        let wiring = self.wiring()?.clone();
        let keys = wiring
            .store
            .account(&account)
            .map_err(|error| error.to_string())?
            .and_then(|record| record.epoch_keys().cloned())
            .ok_or("this machine does not hold the account's keys")?;
        let Some(gathered) = self.gather(&account, &keys, progress, cancel)? else {
            return Ok(None);
        };
        progress(ExportProgress {
            stage: ExportStage::Writing,
            done: 0,
        });
        let stem = format!("chord-export-{day}");
        fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        let part = folder.join(format!(".{stem}.zip.part"));
        let written = write_zip(&part, &stem, &gathered);
        if written.is_err() || cancel.is_cancelled() {
            let _ = fs::remove_file(&part);
            return written.map(|()| None);
        }
        let name = free_name(folder, &stem);
        let path: PathBuf = folder.join(&name);
        fs::rename(&part, &path).map_err(|error| error.to_string())?;
        let bytes = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        Ok(Some(Exported {
            path: path.to_string_lossy().into_owned(),
            name,
            bytes,
        }))
    }

    /// Reads everything the account returns, opening what it can. None
    /// once `cancel` is set.
    fn gather(
        &self,
        account: &Id,
        keys: &EpochKeys,
        progress: &dyn Fn(ExportProgress),
        cancel: &Cancel,
    ) -> Result<Option<Gathered>, String> {
        let api = self.wiring()?.api()?;
        let failed = |error: account_api::Error| error.to_string();
        let mut gathered = Gathered::default();

        progress(ExportProgress {
            stage: ExportStage::Account,
            done: 0,
        });
        gathered.account = to_value(&api.account().map_err(failed)?);
        gathered.machines = to_value(&self.machines()?);

        let mut after: Option<String> = None;
        for _ in 0..MOST_PAGES {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            let page = api.records(None, after.as_deref()).map_err(failed)?;
            for record in &page.records {
                gathered.records.push(record_facts(record, keys, account));
                if let Some((path, file)) = record_file(record, keys, account) {
                    gathered.files.insert(path, file);
                }
            }
            progress(ExportProgress {
                stage: ExportStage::Settings,
                done: gathered.records.len() as u64,
            });
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }

        let mut cursor: Option<String> = None;
        for _ in 0..MOST_PAGES {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            let page = api
                .history(&HistoryQuery {
                    limit: Some(500),
                    cursor: cursor.as_deref(),
                    ..HistoryQuery::default()
                })
                .map_err(failed)?;
            gathered.history.extend(page.entries.iter().map(to_value));
            progress(ExportProgress {
                stage: ExportStage::History,
                done: gathered.history.len() as u64,
            });
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }

        let mut after: Option<String> = None;
        for _ in 0..MOST_PAGES {
            if cancel.is_cancelled() {
                return Ok(None);
            }
            let page = api.transcripts(after.as_deref()).map_err(failed)?;
            gathered
                .transcripts
                .extend(page.transcripts.iter().map(to_value));
            progress(ExportProgress {
                stage: ExportStage::Transcripts,
                done: gathered.transcripts.len() as u64,
            });
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        gathered.assets = to_value(&api.assets().map_err(failed)?);
        Ok((!cancel.is_cancelled()).then_some(gathered))
    }
}

fn to_value(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// What the account says of `record` in clear, with whether it opened.
fn record_facts(record: &Record, keys: &EpochKeys, account: &Id) -> Value {
    let opened = match opened(record, keys, account) {
        _ if record.deleted => "deleted",
        Ok(Some(_)) => "opened",
        Ok(None) => "empty",
        Err(account_crypto::Error::UnknownEpoch(_)) => "sealed under a key this machine lacks",
        Err(_) => "does not open",
    };
    json!({
        "kind": record.kind,
        "id": record.id,
        "version": record.version,
        "schema": record.schema,
        "size": record.size,
        "written": record.updated,
        "writtenBy": record.updated_by,
        "chordVersion": record.chord_version,
        "deleted": record.deleted,
        "contents": opened,
    })
}

/// The body of `record` opened, none when it has none.
fn opened(
    record: &Record,
    keys: &EpochKeys,
    account: &Id,
) -> Result<Option<Vec<u8>>, account_crypto::Error> {
    let Some(envelope) = record.body.as_ref().filter(|_| !record.deleted) else {
        return Ok(None);
    };
    let place = RecordPlace {
        account,
        kind: &record.kind,
        id: &record.id,
        version: record.version,
        schema: record.schema,
    };
    open_record(keys, &place, envelope.as_slice()).map(Some)
}

/// Whether `name`, a record's kind or id as the account gives it, is
/// safe as a name in the zip: letters, digits, `_` and `-`, 43 at most.
fn plain_name(name: &str) -> bool {
    (1..=43).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// The file `record` is written as, and where, none when it is deleted,
/// does not open, or its kind or id is not a plain name; such a record is
/// listed in `records.json` alone.
fn record_file(record: &Record, keys: &EpochKeys, account: &Id) -> Option<(String, Value)> {
    if !plain_name(&record.kind) || !plain_name(&record.id) {
        return None;
    }
    let json = opened(record, keys, account).ok()??;
    let Some(kind) = kinds::find(&record.kind) else {
        let value = serde_json::from_slice(&json)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&json).into_owned()));
        return Some((format!("other/{}/{}.json", record.kind, record.id), value));
    };
    let body = Body::read(&json).ok()?;
    let values: Map<String, Value> = body
        .fields
        .into_iter()
        .map(|(field, entry)| (field, entry.value))
        .collect();
    let path = if kind.named() {
        format!("settings/{}/{}.json", record.kind, record.id)
    } else {
        format!("settings/{}.json", record.kind)
    };
    Some((path, Value::Object(values)))
}

const README: &str = "# Your Chord account

Everything your Chord account holds. The files under `settings/` and `other/` were opened on your machine with your account key; Chord's server cannot read them. The rest is what the server knows about your account in clear.

- `account.json`: the account, what it uses of its limits, and its settings.
- `machines.json`: the machines signed in to it.
- `settings/`: your look, preferences, agents, teams, workflows, themes and style sheet, one file each, by the fields they hold.
- `other/`: anything of a kind this version of Chord does not know, as it opened.
- `records.json`: every record the account holds, with when and from which machine it was last written. Records are named by id, so a file under `settings/` is found here by its name.
- `history.json`: the earlier versions the account keeps for 30 days after a change.
- `transcripts.json` and `assets.json`: the session transcripts and background images the account holds, by id and size.
";

fn write_zip(path: &Path, stem: &str, gathered: &Gathered) -> Result<(), String> {
    let file = File::create(path).map_err(|error| error.to_string())?;
    let mut zip = ZipWriter::new(BufWriter::new(file));
    let options = SimpleFileOptions::default();
    let mut put = |name: &str, bytes: &[u8]| -> Result<(), String> {
        zip.start_file(format!("{stem}/{name}"), options)
            .map_err(|error| error.to_string())?;
        zip.write_all(bytes).map_err(|error| error.to_string())
    };
    let pretty = |value: &Value| serde_json::to_vec_pretty(value).unwrap_or_default();
    put("README.md", README.as_bytes())?;
    put("account.json", &pretty(&gathered.account))?;
    put("machines.json", &pretty(&gathered.machines))?;
    put(
        "records.json",
        &pretty(&Value::Array(gathered.records.clone())),
    )?;
    for (name, value) in &gathered.files {
        put(name, &pretty(value))?;
    }
    put(
        "history.json",
        &pretty(&Value::Array(gathered.history.clone())),
    )?;
    put(
        "transcripts.json",
        &pretty(&Value::Array(gathered.transcripts.clone())),
    )?;
    put("assets.json", &pretty(&gathered.assets))?;
    let writer = zip.finish().map_err(|error| error.to_string())?;
    writer
        .into_inner()
        .map_err(|error| error.to_string())?
        .sync_all()
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_four_two_and_two_digits() {
        assert!(is_day("2026-12-05"));
        assert!(!is_day("2026-12-5"));
        assert!(!is_day("../../x-12"));
    }

    #[test]
    fn only_plain_kinds_and_ids_name_a_file() {
        assert!(plain_name("key-chords"));
        assert!(plain_name("0123456789abcdef0123456789abcdef"));
        assert!(!plain_name(""));
        assert!(!plain_name("../look"));
        assert!(!plain_name("a/b"));
        assert!(!plain_name("main.json"));
        assert!(!plain_name(&"a".repeat(44)));
    }
}
