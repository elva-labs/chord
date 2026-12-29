//! Command results belong to a conversation. Its queue lives beside the
//! move queue, whose token and message-only entries cannot identify a
//! conversation when a window reads its history.

use super::commands;
use crate::integrated::{Event, History, NoticeLevel, Ran, Reading, Said};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const UNCERTAIN: &str =
    "Chord could not confirm that the agent received this command result. It won’t be sent again.";
pub(crate) const LEFT: &str =
    "The other computer’s version of Chord could not take this command result. It stayed here.";

pub(crate) fn file(home: &Path, harness: &str, conversation: &str) -> PathBuf {
    crate::held_moves::file(home, &format!("{harness}\0{conversation}")).with_extension("results")
}

// The account's 256 KiB envelope also holds the session and its messages.
pub(super) const KEEP: usize = 64 * 1024;
const WEEK: u64 = 7 * 24 * 60 * 60 * 1000;
const OMITTED: &str = "Command output was not kept.";

// The writer and the history reader can run while the driver waits for
// the agent. Only the reservation survives a process exit.
static OPEN: Mutex<BTreeSet<(PathBuf, String)>> = Mutex::new(BTreeSet::new());

fn key(path: &Path, entry: &Value) -> (PathBuf, String) {
    (
        path.to_owned(),
        entry["message"].as_str().unwrap_or_default().into(),
    )
}

fn read(path: &Path) -> Result<Vec<Value>, String> {
    let error = match std::fs::read(path) {
        Ok(data) => match serde_json::from_slice(&data) {
            Ok(entries) => return Ok(entries),
            Err(error) => error.to_string(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => e.to_string(),
    };
    let id = uuid::Uuid::new_v4();
    let aside = path.with_added_extension(format!("unreadable-{id}"));
    std::fs::rename(path, &aside)
        .map_err(|e| format!("Cannot set aside {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if aside.symlink_metadata().is_ok_and(|m| m.is_file()) {
            let _ = std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o600));
        }
    }
    // A move may be the first reader. Carry the notice to the next thread.
    Ok(vec![
        json!({"message": format!("command:{id}"), "commandResult": null,
        "once": true, "at": crate::integrated::now_millis(),
        "warning": format!("Chord could not read saved command results ({error}). The file was set aside at {}.", aside.display())}),
    ])
}

fn shorten(entry: &mut Value) -> bool {
    let Some(original) = entry["commandResult"]["text"].as_str() else {
        return false;
    };
    let Some(Event::Command {
        command,
        text,
        exit_code,
        ..
    }) = commands::read(original).0.pop()
    else {
        return false;
    };
    let block = commands::block(
        &command,
        &Ran {
            text: &text,
            stdout: OMITTED,
            stderr: "",
            exit_code,
            offered: entry["offered"] == true,
        },
    );
    if block["text"].as_str().unwrap().len() >= original.len() {
        return false;
    }
    entry["commandResult"] = block;
    true
}

/// Count the escaped JSON, including the space taken by earlier notices.
fn limit(entries: &mut Vec<Value>) {
    if entries.is_empty() {
        return;
    }
    entries.sort_by_key(|e| e["at"].as_u64());
    let mut bytes = serde_json::to_vec(entries).expect("results").len();
    if bytes <= KEEP {
        return;
    }
    for entry in entries.iter_mut() {
        let size = entry.to_string().len();
        if shorten(entry) {
            bytes = bytes - size + entry.to_string().len();
            if bytes <= KEEP {
                return;
            }
        }
    }
    // Even the command lines alone can exceed the budget.
    summarize(entries);
}

/// A full message queue may leave no room for individual commands.
/// Keep offered and typed results separate so only an offer starts a turn.
pub(crate) fn summarize(entries: &mut Vec<Value>) {
    let mut seen = BTreeSet::new();
    entries.retain_mut(|entry| {
        if !result(entry) || entry["once"] == true {
            return true;
        }
        let offered = entry["offered"] == true;
        if !seen.insert((offered, entry["warning"].is_null())) {
            return false;
        }
        let id = entry["message"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches("command:");
        entry["commandResult"] = commands::block(
            id,
            &Ran {
                text: OMITTED,
                stdout: "",
                stderr: "",
                exit_code: None,
                offered,
            },
        );
        true
    });
}

pub(crate) fn load(path: &Path) -> Result<Vec<Value>, String> {
    edit(path, |_| {})
}

fn edit(path: &Path, change: impl FnOnce(&mut Vec<Value>)) -> Result<Vec<Value>, String> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = read(path)?;
    let before = entries.clone();
    let oldest = crate::integrated::now_millis().saturating_sub(WEEK);
    entries.retain(|entry| {
        entry["warning"].is_null()
            || entry["warnedAt"]
                .as_u64()
                .or_else(|| entry["at"].as_u64())
                .is_some_and(|at| at >= oldest)
    });
    change(&mut entries);
    limit(&mut entries);
    if entries == before && (!entries.iter().any(|e| e["once"] == true) || path.exists()) {
        return Ok(entries);
    }
    if entries.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    } else {
        crate::kept_asks::write_own(
            path,
            &serde_json::to_string(&entries).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(entries)
}

pub(crate) fn result(entry: &Value) -> bool {
    entry.get("commandResult").is_some()
}

pub(crate) fn import(path: &Path, entries: &[Value]) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    edit(path, |all| *all = crate::held_moves::joined(all, entries)).map(|_| ())
}

fn update(path: &Path, entries: &[Value], warning: Option<&str>) -> Result<(), String> {
    edit(path, |all| {
        all.retain_mut(|held| {
            if !entries
                .iter()
                .any(|entry| entry["message"] == held["message"])
            {
                return true;
            }
            if let Some(reason) = warning {
                held["warning"] = reason.into();
                held["warnedAt"] = crate::integrated::now_millis().into();
                return true;
            }
            false
        });
    })
    .map(|_| ())
}

fn requeue(path: &Path, entries: &[Value]) -> Result<(), String> {
    edit(path, |all| {
        for entry in all {
            if entries.iter().any(|e| e["message"] == entry["message"]) {
                entry["warning"] = Value::Null;
            }
        }
    })
    .map(|_| ())
}

pub(crate) fn moved(path: &Path, entries: &[Value], carried: bool) -> Result<(), String> {
    update(path, entries, (!carried).then_some(LEFT))
}

fn notice(message: &str) -> Event {
    Event::Notice {
        level: NoticeLevel::Warning,
        message: message.into(),
        reviewer_outage: None,
    }
}

/// An agent may have no transcript yet when the first thing the user
/// did was run a command. Keep the error beside the results in that case.
pub(crate) fn with_history(
    path: &Path,
    history: Result<History, String>,
) -> Result<History, String> {
    let mut added = vec![];
    let entries = edit(path, |saved| {
        if saved.is_empty() {
            return;
        }
        let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        let items = history.as_ref().map_or(&[][..], |h| h.items.as_slice());
        let latest = items
            .iter()
            .filter(|s| matches!(s.event, Event::Message { .. } | Event::TurnStarted { .. }))
            .map(|s| s.at)
            .max()
            .unwrap_or_default();
        saved.retain(|entry| {
            let at = entry["at"].as_u64().unwrap_or_default();
            let live = open.contains(&key(path, entry));
            let once = entry["once"] == true;
            if let Some(text) = entry["commandResult"]["text"].as_str() {
                let Some(event) = commands::read(text).0.pop() else {
                    return true;
                };
                let Event::Command { command, .. } = &event else {
                    return true;
                };
                if items.iter().any(
                    |s| matches!(&s.event, Event::Command { command: id, .. } if id == command),
                ) {
                    return false;
                }
                if !live && entry["warning"].is_string() && latest > at {
                    return false;
                }
                added.push(Said {
                    at,
                    model: None,
                    event: History::kept(event),
                });
            }
            if let Some(message) = entry["warning"].as_str().filter(|_| !live) {
                added.push(Said {
                    at,
                    model: None,
                    event: notice(message),
                });
            }
            !once
        });
    });
    let mut history = match history {
        Ok(history) => history,
        Err(error) if !added.is_empty() => History {
            items: vec![Said {
                at: 0,
                model: None,
                event: notice(&error),
            }],
            cut: true,
        },
        Err(error) => return Err(error),
    };
    if let Err(error) = entries {
        added.push(Said {
            at: crate::integrated::now_millis(),
            model: None,
            event: notice(&error),
        });
    }
    if added.is_empty() {
        return Ok(history);
    }
    // Preserve transcript order, including events with no timestamp.
    for said in added {
        let index = history
            .items
            .iter()
            .position(|item| item.at > said.at)
            .unwrap_or(history.items.len());
        history.items.insert(index, said);
    }
    history.keep_within();
    Ok(history)
}

#[derive(Default)]
pub(super) struct Queue {
    home: Option<PathBuf>,
    path: Option<PathBuf>,
    waiting: Vec<Value>,
    earlier: Vec<Value>,
    prompts: BTreeMap<i64, Vec<Value>>,
    writing: Option<i64>,
}

impl Queue {
    pub fn new(home: Option<&Path>) -> Self {
        Self {
            home: home.map(Path::to_owned),
            path: None,
            waiting: vec![],
            earlier: vec![],
            prompts: BTreeMap::new(),
            writing: None,
        }
    }

    pub fn open(&mut self, harness: &str, session: &str, out: &mut Reading) {
        let Some(home) = &self.home else { return };
        let path = file(home, harness, session);
        match load(&path) {
            Ok(entries) => {
                for entry in entries {
                    if entry["warning"].is_null()
                        && entry["offered"].is_boolean()
                        && entry["commandResult"]["text"].as_str().is_some_and(|text| {
                            let (events, rest) = commands::read(text);
                            rest.is_empty() && events.len() == 1
                        })
                    {
                        self.waiting.push(entry);
                    } else if entry["warning"].is_string() && entry["once"] != true {
                        self.earlier.push(entry);
                    }
                }
            }
            Err(error) => out.events.push(notice(&error)),
        }
        self.path = Some(path);
    }

    pub fn push(&mut self, id: &str, ran: &Ran) -> Result<(), String> {
        let entry = json!({
            "message": format!("command:{id}"), "offered": ran.offered,
            "at": crate::integrated::now_millis(), "commandResult": commands::block(id, ran)
        });
        if let Some(path) = &self.path {
            // Use the same budget for the prompt and the saved thread.
            // Other saved entries can still belong to an open prompt.
            let mut saved = edit(path, |all| all.push(entry.clone()))?;
            saved.retain(|e| {
                e["message"] == entry["message"]
                    || self.waiting.iter().any(|w| w["message"] == e["message"])
            });
            self.waiting = saved;
        } else {
            self.waiting.push(entry);
            limit(&mut self.waiting);
        }
        Ok(())
    }

    pub fn offered(&self) -> bool {
        self.waiting.iter().any(|e| e["offered"] == true)
    }

    pub fn pending(&self) -> bool {
        !self.waiting.is_empty() || !self.prompts.is_empty()
    }

    pub fn carried(&self) -> Result<Vec<Value>, String> {
        match &self.path {
            Some(path) => load(path),
            None => Ok(self.waiting.clone()),
        }
    }

    pub fn take(&mut self, typed: bool, offered: bool) -> Vec<Value> {
        let (batch, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|e| if e["offered"] == true { offered } else { typed });
        self.waiting = waiting;
        batch
    }

    pub fn track(&mut self, id: i64, entries: Vec<Value>) {
        if !entries.is_empty() {
            if let Some(path) = &self.path {
                let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
                open.extend(entries.iter().map(|entry| key(path, entry)));
            }
            self.writing = Some(id);
            self.prompts.insert(id, entries);
        }
    }

    pub fn writing(&mut self) -> Option<crate::integrated::BeforePrompt> {
        let id = self.writing.take()?;
        let path = self.path.clone()?;
        let entries = self.prompts.get(&id)?.clone();
        Some(Box::new(move |writer| {
            // Reserve the ids before the agent can answer. A crash at the
            // pipe boundary leaves the warning instead of risking a retry.
            update(&path, &entries, Some(UNCERTAIN)).map_err(std::io::Error::other)?;
            if let Err(error) = writer.write_all(b"\n") {
                requeue(&path, &entries).map_err(std::io::Error::other)?;
                return Err(error);
            }
            Ok(())
        }))
    }

    fn closed(&self, entries: &[Value]) {
        if let Some(path) = &self.path {
            let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
            for entry in entries {
                open.remove(&key(path, entry));
            }
        }
    }

    pub fn confirm(&mut self, id: i64, out: &mut Reading) {
        // The next turn also retires warnings from a previous run,
        // including for agents whose history has no timestamps.
        let mut entries = self.prompts.remove(&id).unwrap_or_default();
        entries.append(&mut self.earlier);
        if entries.is_empty() {
            return;
        }
        if let Some(path) = &self.path {
            if let Err(error) = update(path, &entries, None) {
                out.events.push(notice(&error));
            }
        }
        self.closed(&entries);
    }

    pub fn refused(&mut self, id: i64, steer: bool, out: &mut Reading) {
        let Some(mut entries) = self.prompts.remove(&id) else {
            return;
        };
        if !steer {
            self.closed(&entries);
            out.events.push(notice(UNCERTAIN));
            self.earlier.extend(entries);
            return;
        }
        if let Some(path) = &self.path {
            if let Err(error) = requeue(path, &entries) {
                out.events.push(notice(&error));
            }
        }
        self.closed(&entries);
        entries.append(&mut self.waiting);
        self.waiting = entries;
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        for entries in self.prompts.values() {
            self.closed(entries);
        }
    }
}
