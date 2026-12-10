//! Conversations Antigravity CLI has already had in a project, from its
//! index of them.
//!
//! Antigravity CLI keeps a summary of each conversation in a SQLite
//! database of its own, `conversation_summaries.db` in its folder under the
//! home: the conversation's id, the title it was given, a preview of its
//! first prompt, its number of steps, when it last moved, and the folders it
//! ran in as a JSON list of `file://` URIs. That is what the past sessions
//! pane needs.
//!
//! The database is another program's, written while it is read and of a
//! schema that moves with its versions. So it is opened read-only for each
//! read and closed after it, never waited on for more than a moment, and
//! every column is looked up by its name: a column not known here is passed
//! over, a known one that is missing leaves its field empty, and a database
//! that is absent, locked or not of this shape lists nothing rather than
//! failing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::ValueRef;
use rusqlite::Connection;

use crate::foreign_db::open_read_only;
use crate::transcripts::{epoch_seconds, tidy, Transcript};

/// Antigravity CLI's own folder, under its folder in the home.
pub const CLI_DIR: &str = "antigravity-cli";
/// The index of its conversations, in its own folder.
const INDEX: &str = "conversation_summaries.db";
/// The table of the index that holds a row per conversation.
const TABLE: &str = "conversation_summaries";
/// How long a read waits on a write under way before it lists nothing.
const BUSY_WAIT: Duration = Duration::from_millis(100);
/// The most conversations one read lists, the newest where the index says
/// when each last moved.
const MOST: usize = 5000;
/// The columns read, by the names the index gives them.
const ID: &str = "conversation_id";
const TITLE: &str = "title";
const PREVIEW: &str = "preview";
const STEPS: &str = "step_count";
const MODIFIED: &str = "last_modified_time";
const ACTIVE: &str = "last_user_input_time";
const WORKSPACES: &str = "workspace_uris";
const DEPTH: &str = "nesting_depth";
const PARENT: &str = "parent_conversation_id";
const KNOWN: [&str; 9] = [
    ID, TITLE, PREVIEW, STEPS, MODIFIED, ACTIVE, WORKSPACES, DEPTH, PARENT,
];

/// The index under `dir`, Antigravity CLI's folder in the home, opened so
/// that reading it writes nothing beside it. None where the index is not
/// there or cannot be opened.
fn open(dir: &Path) -> Option<Connection> {
    let connection = open_read_only(&dir.join(CLI_DIR).join(INDEX))?;
    connection.busy_timeout(BUSY_WAIT).ok()?;
    Some(connection)
}

/// One conversation's row, with the fields read from the columns it has.
#[derive(Debug, Default)]
struct Row {
    id: String,
    title: Option<String>,
    preview: Option<String>,
    /// How many steps it has. None where the index does not say.
    steps: Option<i64>,
    /// When it last moved, in seconds since the epoch.
    modified: Option<u64>,
    /// When the user last prompted it, in seconds since the epoch.
    active: Option<u64>,
    /// The folders it ran in, as the index writes them.
    workspaces: Vec<String>,
    /// Whether it is a subagent's conversation, started by another.
    nested: bool,
}

impl Row {
    /// Whether it is a conversation the user had: prompted at least once,
    /// as no conversation without a step is, and not a subagent's.
    fn listed(&self) -> bool {
        self.steps.is_none_or(|steps| steps > 0) && !self.nested
    }

    /// What it is called: the title it was given, else its first prompt.
    fn name(&self) -> Option<String> {
        [self.title.as_deref(), self.preview.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|text| !text.is_empty())
            .map(tidy)
    }
}

/// Text from a column, whatever type it was stored as. None for a null.
fn text(value: ValueRef) -> Option<String> {
    match value {
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => {
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
        ValueRef::Integer(number) => Some(number.to_string()),
        ValueRef::Real(number) => Some(number.to_string()),
        ValueRef::Null => None,
    }
}

/// A number from a column, stored as one or as its text.
fn number(value: ValueRef) -> Option<i64> {
    match value {
        ValueRef::Integer(number) => Some(number),
        ValueRef::Real(number) => Some(number as i64),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        _ => None,
    }
}

/// A time from a column, in seconds since the epoch: the text the index
/// writes, `2026-12-01 08:57:59.710811+00:00`, or a number of seconds or
/// of milliseconds. None for a time before 1971, which is how the index
/// writes one it has not set.
fn time(value: ValueRef) -> Option<u64> {
    let seconds = match value {
        ValueRef::Integer(number) if number > 100_000_000_000 => (number / 1000) as u64,
        ValueRef::Integer(number) => u64::try_from(number).ok()?,
        ValueRef::Text(bytes) => epoch_seconds(std::str::from_utf8(bytes).ok()?.trim())?,
        _ => return None,
    };
    (seconds >= 365 * 86_400).then_some(seconds)
}

/// The known columns the index's table has, in its order. Empty where it
/// has no such table or cannot be read.
fn columns(connection: &Connection) -> Vec<&'static str> {
    let Ok(mut statement) = connection.prepare(&format!("PRAGMA table_info({TABLE})")) else {
        return Vec::new();
    };
    let Ok(names) = statement.query_map([], |row| row.get::<_, String>("name")) else {
        return Vec::new();
    };
    let names: Vec<String> = names.filter_map(Result::ok).collect();
    KNOWN
        .into_iter()
        .filter(|known| names.iter().any(|name| name == known))
        .collect()
}

/// Every conversation the index holds, up to the most a read lists, or
/// only `id`'s, read from the known columns it has. Empty where the index
/// cannot be read.
fn rows(dir: &Path, id: Option<&str>) -> Vec<Row> {
    let Some(connection) = open(dir) else {
        return Vec::new();
    };
    let present = columns(&connection);
    if !present.contains(&ID) {
        return Vec::new();
    }
    let selected = present
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let query = match id {
        Some(_) => format!("SELECT {selected} FROM {TABLE} WHERE {ID} = ?1"),
        None if present.contains(&MODIFIED) => {
            format!("SELECT {selected} FROM {TABLE} ORDER BY {MODIFIED} DESC LIMIT {MOST}")
        }
        None => format!("SELECT {selected} FROM {TABLE} LIMIT {MOST}"),
    };
    let Ok(mut statement) = connection.prepare(&query) else {
        return Vec::new();
    };
    let at = |name: &str| present.iter().position(|known| *known == name);
    let id_at = at(ID);
    let (title_at, preview_at, steps_at) = (at(TITLE), at(PREVIEW), at(STEPS));
    let (modified_at, active_at, workspaces_at) = (at(MODIFIED), at(ACTIVE), at(WORKSPACES));
    let (depth_at, parent_at) = (at(DEPTH), at(PARENT));
    let read = |row: &rusqlite::Row| -> rusqlite::Result<Option<Row>> {
        let value = |at: Option<usize>| at.and_then(|at| row.get_ref(at).ok());
        let Some(id) = value(id_at).and_then(text).filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        Ok(Some(Row {
            id,
            title: value(title_at).and_then(text),
            preview: value(preview_at).and_then(text),
            steps: value(steps_at).and_then(number),
            modified: value(modified_at).and_then(time),
            active: value(active_at).and_then(time),
            workspaces: value(workspaces_at)
                .and_then(text)
                .and_then(|list| serde_json::from_str::<Vec<serde_json::Value>>(&list).ok())
                .into_iter()
                .flatten()
                .filter_map(|uri| uri.as_str().map(str::to_string))
                .collect(),
            nested: value(depth_at)
                .and_then(number)
                .is_some_and(|depth| depth > 0)
                || value(parent_at)
                    .and_then(text)
                    .is_some_and(|parent| !parent.is_empty()),
        }))
    };
    let found = match id {
        Some(id) => statement.query_map([id], read),
        None => statement.query_map([], read),
    };
    match found {
        Ok(found) => found.filter_map(Result::ok).flatten().collect(),
        Err(_) => Vec::new(),
    }
}

/// The path a workspace URI names, or none for one that is not a file URI.
fn workspace_path(uri: &str) -> Option<PathBuf> {
    url::Url::parse(uri).ok()?.to_file_path().ok()
}

/// A folder as given and as resolved, so that one written through a
/// symlinked folder, such as `/tmp` on macOS, matches one written through
/// its target, `/private/tmp`, either way round. On Windows, a folder whose
/// drive letter is lower case is also given with it in upper case, as
/// resolving it does where the folder is still there.
pub(crate) fn forms(path: &Path) -> Vec<PathBuf> {
    let mut forms = vec![path.to_path_buf()];
    if cfg!(windows) {
        forms.extend(upper_drive(path));
    }
    if let Ok(resolved) = dunce::canonicalize(path) {
        if !forms.contains(&resolved) {
            forms.push(resolved);
        }
    }
    forms
}

/// The path with its drive letter in upper case, for a path that starts
/// with one in lower case.
fn upper_drive(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    let mut chars = text.chars();
    let (letter, colon) = (chars.next()?, chars.next()?);
    (letter.is_ascii_lowercase() && colon == ':')
        .then(|| PathBuf::from(format!("{}{}", letter.to_ascii_uppercase(), &text[1..])))
}

/// Where a folder lies in the project: None where it is not in it, and the
/// path under the project otherwise, empty for the project itself.
fn within(project_forms: &[PathBuf], folder_forms: &[PathBuf]) -> Option<PathBuf> {
    folder_forms.iter().find_map(|folder| {
        project_forms
            .iter()
            .find_map(|project| folder.strip_prefix(project).ok().map(Path::to_path_buf))
    })
}

/// Newest first. A project Antigravity CLI has never been used in has none.
pub fn list(dir: &Path, project: &Path) -> Vec<Transcript> {
    list_many(dir, &[project.to_path_buf()])
        .pop()
        .unwrap_or_default()
}

/// The conversations of every project given, in the order given, from one
/// read of the index. A conversation belongs to the project where the
/// folder it was started in, the first it names, is the project or under
/// it, a worktree most of all, and resumes there. A folder it was given
/// besides does not list it. Each folder is resolved once for the whole
/// read.
pub fn list_many(dir: &Path, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
    let mut rows: Vec<Row> = rows(dir, None).into_iter().filter(Row::listed).collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.modified));
    let mut resolved: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for row in &rows {
        if let Some(uri) = row.workspaces.first() {
            if !resolved.contains_key(uri) {
                let found = workspace_path(uri).map(|path| forms(&path));
                resolved.insert(uri.clone(), found.unwrap_or_default());
            }
        }
    }
    projects
        .iter()
        .map(|project| {
            let project_forms = forms(project);
            rows.iter()
                .filter_map(|row| {
                    let started = row.workspaces.first()?;
                    let under = within(&project_forms, &resolved[started])?;
                    Some(Transcript {
                        id: row.id.clone(),
                        modified: row.modified.unwrap_or(0),
                        active: row.active,
                        size: transcript_path(dir, &row.id)
                            .and_then(|path| std::fs::metadata(path).ok())
                            .map_or(0, |meta| meta.len()),
                        title: row.name(),
                        cwd: (!under.as_os_str().is_empty())
                            .then(|| project.join(&under).to_string_lossy().into_owned()),
                    })
                })
                .collect()
        })
        .collect()
}

/// What a conversation is called now: its title, else its first prompt.
/// None for a conversation the index does not hold or that has neither.
pub fn title_of(dir: &Path, id: &str) -> Option<String> {
    rows(dir, Some(id)).first().and_then(Row::name)
}

/// Whether `id` is a single safe path component for a conversation folder
/// or file.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.contains(['/', '\\', '\0'])
        && !id.contains("..")
}

/// Whether `id` has a stored conversation database (`.db` or legacy `.pb`)
/// inside `convs`.
fn stored_in(convs: &Path, id: &str) -> bool {
    plain_id(id)
        && (convs.join(format!("{id}.db")).is_file() || convs.join(format!("{id}.pb")).is_file())
}

/// Whether the CLI's own `conversations/` folder holds a stored
/// conversation for `id`: `Some(true)` if its `.db` or `.pb` is there,
/// `Some(false)` if the folder is readable and holds neither, and `None`
/// where `conversations/` is absent or unreadable.
pub(crate) fn conversation_stored(dir: &Path, id: &str) -> Option<bool> {
    let convs = dir.join(CLI_DIR).join("conversations");
    std::fs::read_dir(&convs).ok()?;
    Some(stored_in(&convs, id))
}

/// Whether `conversation_summaries.db` holds a row for `id`: `Some(true)`
/// if it does, `Some(false)` if the index is readable and holds none, and
/// `None` where the index is absent, unreadable, or lacks its table.
fn indexed(dir: &Path, id: &str) -> Option<bool> {
    let connection = open(dir)?;
    if !columns(&connection).contains(&ID) {
        return None;
    }
    let query = format!("SELECT 1 FROM {TABLE} WHERE {ID} = ?1 LIMIT 1");
    let mut statement = connection.prepare(&query).ok()?;
    match statement.query_row([id], |_| Ok(())) {
        Ok(()) => Some(true),
        Err(rusqlite::Error::QueryReturnedNoRows) => Some(false),
        Err(_) => None,
    }
}

/// The folder a conversation is bound to, as its row in the index says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Binding {
    /// The index holds no row of it, or there is no index.
    Unindexed,
    /// Its row names no folder.
    Unbound,
    /// The first folder its row names, the one it was started in.
    Folder(PathBuf),
}

/// The folder the index binds the conversation `id` to. Err where the
/// index is there but cannot be read.
pub(crate) fn binding(dir: &Path, id: &str) -> Result<Binding, String> {
    match indexed(dir, id) {
        Some(true) => {}
        Some(false) => return Ok(Binding::Unindexed),
        None if dir.join(CLI_DIR).join(INDEX).exists() => {
            return Err("Antigravity CLI's index of conversations could not be read".into())
        }
        None => return Ok(Binding::Unindexed),
    }
    let row = rows(dir, Some(id))
        .into_iter()
        .next()
        .ok_or("Antigravity CLI's index of conversations could not be read")?;
    Ok(row
        .workspaces
        .first()
        .and_then(|uri| workspace_path(uri))
        .map_or(Binding::Unbound, Binding::Folder))
}

/// Whether a conversation was removed by `agy conversations clean`:
/// `conversations/` is readable and holds no `.db` or `.pb` for `id`, AND
/// `conversation_summaries.db` is readable and holds no row for `id`. Both
/// are required so a fresh conversation whose `.db` has not been written
/// yet while its index row is present is not taken for cleaned, even when
/// `brain/<id>/.system_generated/logs/transcript.jsonl` remains on disk.
pub fn cleaned(dir: &Path, id: &str) -> bool {
    conversation_stored(dir, id) == Some(false) && indexed(dir, id) == Some(false)
}

/// Whether the folder Antigravity CLI keeps conversations in is there under
/// `dir` and can be read.
pub fn conversations_kept(dir: &Path) -> bool {
    std::fs::read_dir(dir.join(CLI_DIR).join("brain")).is_ok()
}

/// Where Antigravity CLI writes the readable record of a conversation,
/// under `dir`, its folder in the home. None for an id that is not one
/// name of a folder, which could reach outside its folder.
pub fn transcript_path(dir: &Path, id: &str) -> Option<PathBuf> {
    plain_id(id).then(|| {
        dir.join(CLI_DIR)
            .join("brain")
            .join(id)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl")
    })
}

#[cfg(test)]
#[path = "antigravity_index_tests.rs"]
mod tests;
