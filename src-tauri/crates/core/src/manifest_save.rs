//! A harness manifest written for the user by an agent, through the
//! settings tools: the manifest's keys become one TOML text, which is
//! checked with the loader the settings read the folder with, shown to the
//! user whole, and written only as it was shown.
//!
//! A new file is written off. A changed file is off too, since the switch
//! it was turned on with holds the hash of the bytes it had then. Nothing
//! here turns a switch on: that is the user's own step, in the settings.
//!
//! A file already in the folder is changed only when the call names it, and
//! the write refuses a file that moved since it was checked, so what is
//! written is always over what the user was shown.

use std::path::Path;

use serde::Serialize;
use serde_json::Value as Json;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

use crate::manifest::{self, code, Manifest, EXTENSION, LARGEST};

/// The keys of a manifest in the order the file is written in: the top
/// level's, then each table's, as the manifest docs list them.
const TOP: &[&str] = &[
    "id",
    "product",
    "name",
    "binary",
    "version",
    "oldest",
    "dir_var",
    "default_dir",
    "install",
    "docs",
    "efforts",
    "sign_in",
    "terminal",
    "conversation",
    "hooks",
    "records",
    "limits",
    "modes",
    "models",
];

/// The order of each table's keys, by the table's name.
fn order(table: &str) -> &'static [&'static str] {
    match table {
        "sign_in" => &["terminal", "browser", "status", "page"],
        "terminal" => &["new", "resume", "model", "effort", "mode", "prompt"],
        "conversation" => &[
            "protocol",
            "args",
            "busy",
            "compact",
            "reads_only_mode",
            "env",
        ],
        "hooks" => &["shape", "file", "events", "trust"],
        "events" => &["prompt", "stop", "failed", "asks"],
        "records" | "limits" => &["from"],
        "modes" => &[
            "id",
            "label",
            "description",
            "standing",
            "startable",
            "kept",
            "asks_first",
        ],
        "models" => &["id", "label"],
        _ => &[],
    }
}

/// The keys of `object` in the order `known` lists them, then any other in
/// the order they came, which the loader then names as not known.
fn ordered<'a>(
    object: &'a serde_json::Map<String, Json>,
    known: &[&str],
) -> Vec<(&'a str, &'a Json)> {
    let mut keys: Vec<(&str, &Json)> = object.iter().map(|(k, v)| (k.as_str(), v)).collect();
    keys.sort_by_key(|(key, _)| known.iter().position(|k| k == key).unwrap_or(known.len()));
    keys
}

/// A value as TOML writes it, inside a table: a list stays a list and an
/// object becomes an inline table.
fn value(path: &str, json: &Json) -> Result<Value, String> {
    Ok(match json {
        Json::Null => {
            return Err(format!("{} is null; leave it out to give none", code(path)));
        }
        Json::Bool(flag) => Value::from(*flag),
        Json::Number(number) => match number.as_i64() {
            Some(whole) => Value::from(whole),
            None => Value::from(number.as_f64().unwrap_or_default()),
        },
        Json::String(text) => Value::from(text.as_str()),
        Json::Array(items) => {
            let mut array = Array::new();
            for (at, item) in items.iter().enumerate() {
                array.push(value(&format!("{path}[{at}]"), item)?);
            }
            Value::Array(array)
        }
        Json::Object(object) => {
            let name = path.rsplit('.').next().unwrap_or(path);
            let mut table = InlineTable::new();
            for (key, item) in ordered(object, order(name)) {
                table.insert(key, value(&format!("{path}.{key}"), item)?);
            }
            Value::InlineTable(table)
        }
    })
}

/// A table of the manifest, `[name]`, its keys in the docs' order.
fn table(name: &str, object: &serde_json::Map<String, Json>) -> Result<Table, String> {
    let mut table = Table::new();
    for (key, item) in ordered(object, order(name)) {
        table.insert(key, Item::Value(value(&format!("{name}.{key}"), item)?));
    }
    table.decor_mut().set_prefix("\n");
    Ok(table)
}

/// The manifest's keys as the TOML text of its file, under `heading`, a
/// comment line. A key that holds an object is a table, and a list of
/// objects a list of tables; everything else is written as it is, so the
/// loader reads exactly what the keys say.
pub fn render(fields: &Json, heading: &str) -> Result<String, String> {
    let Json::Object(top) = fields else {
        return Err("the manifest is an object of its keys, as the TOML file has them".into());
    };
    let mut document = DocumentMut::new();
    for (key, item) in ordered(top, TOP) {
        match item {
            Json::Object(object) => {
                document.insert(key, Item::Table(table(key, object)?));
            }
            Json::Array(items) if !items.is_empty() && items.iter().all(Json::is_object) => {
                let mut tables = ArrayOfTables::new();
                for item in items {
                    if let Json::Object(object) = item {
                        tables.push(table(key, object)?);
                    }
                }
                document.insert(key, Item::ArrayOfTables(tables));
            }
            _ => {
                document.insert(key, Item::Value(value(key, item)?));
            }
        }
    }
    Ok(format!("{heading}\n{document}"))
}

/// What a harness runs, as the settings show it: the commands it starts
/// a session with first, then the arguments a start adds, its checks and
/// sign-in commands, its hooks file and what its conversation sets in the
/// environment, where it has each.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Commands {
    pub conversation: Option<String>,
    pub terminal: String,
    pub resume: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub prompt: Option<String>,
    pub version: Option<String>,
    pub sign_in: Option<String>,
    pub sign_in_browser: Option<String>,
    pub status: Option<String>,
    pub hooks_file: Option<String>,
    pub env: Option<String>,
}

impl Commands {
    fn of(manifest: &Manifest) -> Self {
        let template = |pick: fn(&manifest::Terminal) -> &Option<Vec<String>>| {
            manifest::template(Some(manifest), pick)
        };
        Self {
            conversation: manifest.conversation_command(),
            terminal: manifest.terminal_command(),
            resume: manifest.resume_command(),
            model: template(|terminal| &terminal.model),
            effort: template(|terminal| &terminal.effort),
            mode: template(|terminal| &terminal.mode),
            prompt: template(|terminal| &terminal.prompt),
            version: Some(manifest.version_command()),
            sign_in: Some(manifest.sign_in_command()),
            sign_in_browser: manifest.sign_in_browser_command(),
            status: manifest.status_command(),
            hooks_file: manifest.hooks.as_ref().map(|hooks| hooks.file.clone()),
            env: manifest.env_line(),
        }
    }
}

/// The file a change replaces, as it is now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Previous {
    pub text: String,
    pub hash: String,
    /// Its commands, where it reads.
    pub commands: Option<Commands>,
    /// Whether its switch is on.
    pub on: bool,
}

/// A manifest checked and ready to be shown: the file it is written to,
/// its text whole and the hash of it, which the write gives back.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub file: String,
    /// The folder it is written in, and its whole path there.
    pub folder: String,
    pub path: String,
    pub text: String,
    pub hash: String,
    pub product: String,
    pub binary: String,
    pub commands: Commands,
    /// The file it changes, for a change.
    pub previous: Option<Previous>,
}

/// Whether `date` is a day written as `2026-12-10`.
fn is_day(date: &str) -> bool {
    date.len() == 10
        && date.char_indices().all(|(at, c)| match at {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        })
}

/// A manifest's file name, or why `file` is not one.
fn file_stem(file: &str) -> Result<&str, String> {
    file.strip_suffix(&format!(".{EXTENSION}"))
        .filter(|stem| {
            !stem.is_empty() && !stem.contains(['/', '\\']) && *stem != "." && *stem != ".."
        })
        .ok_or_else(|| format!("{} is not a manifest's file name", code(file)))
}

/// Refuses `file` at `path` where it is a link or anything but a plain
/// file: a change or an undo writes only a file that is in the folder
/// itself. A file that is not there passes.
fn plain(path: &Path, file: &str) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_file() => Err(format!(
            "{file} is a link or not a plain file, so Chord does not write it; the user can change it themselves"
        )),
        _ => Ok(()),
    }
}

/// Checks `fields`, a manifest's keys, as the file they would be written
/// to on the machine whose home is `home`, on the day `today`. A new
/// file's name must be free; `replaces` names the file a change replaces,
/// which must be the one its id is kept in and must be there. Answers with
/// the text to show and write, or why it will not do, in the loader's own
/// words where it is the loader that refuses it.
pub fn check(
    home: &Path,
    registry: &crate::adapter::Registry,
    fields: &Json,
    replaces: Option<&str>,
    today: &str,
) -> Result<Checked, String> {
    if !is_day(today) {
        return Err(format!("{} is not a day such as 2026-12-10", code(today)));
    }
    let verb = if replaces.is_some() {
        "Changed"
    } else {
        "Added"
    };
    let heading = format!("# {verb} by an agent in Chord on {today}, allowed by you.");
    let text = render(fields, &heading)?;
    if text.len() as u64 > LARGEST {
        return Err(format!(
            "the manifest is larger than {} KB, which no manifest needs",
            LARGEST / 1024
        ));
    }
    let stem = fields.get("id").and_then(Json::as_str).unwrap_or_default();
    let manifest = manifest::parse(&text, stem)?;
    let file = format!("{}.{EXTENSION}", manifest.id);
    let dir = manifest::folder(home);
    let path = dir.join(&file);
    let there = std::fs::symlink_metadata(&path).is_ok();
    let previous = match replaces {
        None if there => {
            return Err(format!(
                "{file} is already in {}. Name it in replaces to change it, only when the user asked to change that harness.",
                dir.display()
            ));
        }
        None => None,
        Some(named) if named != file => {
            return Err(format!(
                "replaces names {}, but this manifest's id {} is kept in {}; a change keeps the file's id",
                code(named),
                code(&manifest.id),
                code(&file)
            ));
        }
        Some(_) if !there => {
            return Err(format!(
                "{file} is not in {}, so there is nothing to change; leave out replaces to add it",
                dir.display()
            ));
        }
        Some(_) => {
            plain(&path, &file)?;
            let found = manifest::read_one(&path);
            let Some(hash) = found.hash.clone() else {
                let why = found.manifest.err().unwrap_or_default();
                return Err(format!("{file} cannot be changed: {why}"));
            };
            if found.manifest.as_ref().is_ok_and(|was| *was == manifest) {
                return Err(format!("Nothing to change: {file} is already so."));
            }
            let bytes = std::fs::read(&path).unwrap_or_default();
            if manifest::hash(&bytes) != hash {
                return Err(format!("{file} changed while it was read; try again"));
            }
            let text = String::from_utf8_lossy(&bytes).to_string();
            let on = manifest::is_on(&manifest::switches(home), &found);
            Some(Previous {
                text,
                hash,
                commands: found.manifest.as_ref().ok().map(Commands::of),
                on,
            })
        }
    };
    let others = manifest::found(home)
        .into_iter()
        .filter(|found| found.file != file)
        .filter(|found| {
            found
                .manifest
                .as_ref()
                .is_ok_and(|other| other.id == manifest.id)
        })
        .count();
    if let Some(taken) = manifest::taken(registry, &manifest, others + 1) {
        return Err(taken);
    }
    Ok(Checked {
        hash: manifest::hash(text.as_bytes()),
        folder: dir.to_string_lossy().to_string(),
        path: path.to_string_lossy().to_string(),
        product: manifest.product.clone(),
        binary: manifest.binary.clone(),
        commands: Commands::of(&manifest),
        file,
        text,
        previous,
    })
}

/// Writes `text`, checked as `hash`, to `file` in the manifests' folder on
/// the machine whose home is `home`. A new file, `previous` none, is
/// created only where no file has that name, and any switch its id still
/// has is cleared once it is, so it is off. A change, `previous` the hash
/// of the file it replaces, is written only over those bytes, and only
/// where the file is a plain file in the folder, never through a link; its
/// switch stays, holding the old bytes' hash, so it is off, unless it holds
/// the new bytes' hash, which is cleared.
pub fn write(
    home: &Path,
    file: &str,
    text: &str,
    hash: &str,
    previous: Option<&str>,
) -> Result<(), String> {
    let stem = file_stem(file)?;
    if manifest::hash(text.as_bytes()) != hash {
        return Err("the manifest is not the one that was checked; nothing was written".into());
    }
    let manifest = manifest::parse(text, stem)?;
    let dir = manifest::folder(home);
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let path = dir.join(file);
    let mut switches = manifest::switches(home);
    match previous {
        None => {
            if std::fs::symlink_metadata(&path).is_ok() {
                return Err(format!(
                    "{file} appeared in {} meanwhile. Nothing was written.",
                    dir.display()
                ));
            }
            use std::io::Write;
            let mut created = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::AlreadyExists => format!(
                        "{file} appeared in {} meanwhile. Nothing was written.",
                        dir.display()
                    ),
                    _ => format!("could not write {}: {error}", path.display()),
                })?;
            created
                .write_all(text.as_bytes())
                .and_then(|()| created.sync_all())
                .map_err(|error| format!("could not write {}: {error}", path.display()))?;
            if switches.on.remove(&manifest.id).is_some() {
                if let Err(error) = manifest::save_switches(home, &switches) {
                    let _ = std::fs::remove_file(&path);
                    return Err(error);
                }
            }
            Ok(())
        }
        Some(previous) => {
            let moved = || format!("{file} changed meanwhile. Nothing was written.");
            plain(&path, file).map_err(|why| format!("{why}. Nothing was written."))?;
            let bytes = std::fs::read(&path).map_err(|_| moved())?;
            if manifest::hash(&bytes) != previous {
                return Err(moved());
            }
            let old = String::from_utf8(bytes).map_err(|_| moved())?;
            if switches.on.get(&manifest.id).map(String::as_str) == Some(hash) {
                switches.on.remove(&manifest.id);
                manifest::save_switches(home, &switches)?;
            }
            if crate::hook::write_whole_at(&path, text, Some(&old))? {
                Ok(())
            } else {
                Err(moved())
            }
        }
    }
}

/// Takes back a write of `file`, while its bytes still hash as `hash`, the
/// hash of what was written: an added file is removed, with any switch
/// its id was given meanwhile, and a changed one gets back `previous`, the
/// text it had, and so is on again where its switch still holds that
/// text's hash. A file that moved since, or is now a link, is left as it
/// is.
pub fn undo(home: &Path, file: &str, hash: &str, previous: Option<&str>) -> Result<(), String> {
    let stem = file_stem(file)?;
    let path = manifest::folder(home).join(file);
    let moved = || format!("{file} changed since it was written, so it was left as it is");
    plain(&path, file).map_err(|_| moved())?;
    let bytes = std::fs::read(&path).map_err(|_| moved())?;
    if manifest::hash(&bytes) != hash {
        return Err(moved());
    }
    match previous {
        None => {
            std::fs::remove_file(&path)
                .map_err(|error| format!("could not remove {}: {error}", path.display()))?;
            let mut switches = manifest::switches(home);
            if switches.on.remove(stem).is_some() {
                manifest::save_switches(home, &switches)?;
            }
            Ok(())
        }
        Some(text) => {
            let now = String::from_utf8(bytes).map_err(|_| moved())?;
            if crate::hook::write_whole_at(&path, text, Some(&now))? {
                Ok(())
            } else {
                Err(moved())
            }
        }
    }
}

#[cfg(test)]
#[path = "manifest_save_tests.rs"]
mod tests;
