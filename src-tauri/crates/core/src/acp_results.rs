//! Command results belong to a conversation. Its queue lives beside the
//! move queue, whose token and message-only entries cannot identify a
//! conversation when a window reads its history.

use super::commands;
use crate::integrated::{Event, History, NoticeLevel, Ran, Reading, Said};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const UNCERTAIN: &str =
    "Chord could not confirm that the agent received this command result. It won’t be sent again.";
pub(crate) const LEFT: &str =
    "The other computer’s version of Chord could not take this command result. It stayed here.";

pub(crate) fn file(home: &Path, harness: &str, conversation: &str) -> PathBuf {
    crate::held_moves::file(home, &format!("{harness}\0{conversation}")).with_extension("results")
}

pub(crate) fn load(path: &Path) -> Result<Vec<Value>, String> {
    match std::fs::read(path) {
        Ok(data) => {
            serde_json::from_slice(&data).map_err(|e| format!("Cannot read command results: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("Cannot read command results: {e}")),
    }
}

fn edit(path: &Path, change: impl FnOnce(&mut Vec<Value>)) -> Result<(), String> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = load(path)?;
    change(&mut entries);
    if entries.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    crate::kept_asks::write_own(
        path,
        &serde_json::to_string(&entries).map_err(|e| e.to_string())?,
    )
}

pub(crate) fn result(entry: &Value) -> bool {
    entry.get("commandResult").is_some()
}

pub(crate) fn import(path: &Path, entries: &[Value]) -> Result<(), String> {
    if entries.is_empty() {
        return Ok(());
    }
    edit(path, |all| *all = crate::held_moves::joined(all, entries))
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
                return true;
            }
            false
        });
    })
}

fn requeue(path: &Path, entries: &[Value]) -> Result<(), String> {
    edit(path, |all| {
        for entry in all {
            if entries.iter().any(|e| e["message"] == entry["message"]) {
                entry["warning"] = Value::Null;
            }
        }
    })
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
    let entries = load(path);
    let mut history = match history {
        Ok(history) => history,
        Err(error) if entries.as_ref().is_ok_and(|entries| !entries.is_empty()) => History {
            items: vec![Said {
                at: 0,
                model: None,
                event: notice(&error),
            }],
            cut: true,
        },
        Err(error) => return Err(error),
    };
    let entries = match entries {
        Ok(entries) if entries.is_empty() => return Ok(history),
        Ok(entries) => entries,
        Err(error) => {
            history.items.push(Said {
                at: 0,
                model: None,
                event: notice(&error),
            });
            return Ok(history);
        }
    };
    for entry in entries {
        let Some(text) = entry["commandResult"]["text"].as_str() else {
            continue;
        };
        let at = entry["at"].as_u64().unwrap_or_default();
        let Some(event @ Event::Command { .. }) = commands::read(text).0.pop() else {
            continue;
        };
        if let Event::Command { command, .. } = &event {
            if !history
                .items
                .iter()
                .any(|s| matches!(&s.event, Event::Command { command: id, .. } if id == command))
            {
                history.items.push(Said {
                    at,
                    model: None,
                    event: History::kept(event),
                });
            }
        }
        if let Some(message) = entry["warning"].as_str() {
            history.items.push(Said {
                at,
                model: None,
                event: notice(message),
            });
        }
    }
    history.keep_within();
    Ok(history)
}

#[derive(Default)]
pub(super) struct Queue {
    home: Option<PathBuf>,
    path: Option<PathBuf>,
    waiting: Vec<Value>,
    prompts: BTreeMap<i64, Vec<Value>>,
    writing: Option<i64>,
}

impl Queue {
    pub fn new(home: Option<&Path>) -> Self {
        Self {
            home: home.map(Path::to_owned),
            ..Self::default()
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
            import(path, std::slice::from_ref(&entry))?;
        }
        self.waiting.push(entry);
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

    pub fn confirm(&mut self, id: i64, out: &mut Reading) {
        let Some(entries) = self.prompts.remove(&id) else {
            return;
        };
        if let Some(path) = &self.path {
            if let Err(error) = update(path, &entries, None) {
                out.events.push(notice(&error));
            }
        }
    }

    pub fn refused(&mut self, id: i64, steer: bool, out: &mut Reading) {
        let Some(mut entries) = self.prompts.remove(&id) else {
            return;
        };
        if !steer {
            out.events.push(notice(UNCERTAIN));
            return;
        }
        if let Some(path) = &self.path {
            if let Err(error) = requeue(path, &entries) {
                out.events.push(notice(&error));
            }
        }
        entries.append(&mut self.waiting);
        self.waiting = entries;
    }
}
