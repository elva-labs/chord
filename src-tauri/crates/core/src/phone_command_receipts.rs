//! A check can wait for an agent to resume. A status query can close it
//! meanwhile. Only the transition from checking to queued permits a run.
use super::{Request, Ticket};
use crate::{api::now_secs, session_store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path, sync::Mutex};
use uuid::Uuid;

/// A late write failure cannot leave a receipt looking queued while
/// this process still knows the outcome. Retry on the next access.
#[derive(Default)]
pub(super) struct Updates(Mutex<HashMap<String, (State, Option<&'static str>)>>);

impl Updates {
    pub(super) fn record(
        &self,
        home: &Path,
        device: &str,
        id: &str,
        host: &str,
        state: State,
        reason: Option<&'static str>,
    ) {
        let mut pending = self.0.lock().unwrap();
        let result = edit(home, device, id, host, |r, new| {
            if new || r.host != host {
                return Err("Missing phone command reservation.".into());
            }
            r.update(state, reason);
            Ok(())
        });
        if let Err(error) = result {
            pending.insert(id.to_owned(), (state, reason));
            eprintln!("chord: cannot save phone command state: {error}");
        } else {
            pending.remove(id);
        }
    }

    pub(super) fn access<T>(
        &self,
        home: &Path,
        device: &str,
        id: &str,
        host: &str,
        change: impl FnOnce(&mut Receipt, bool) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut pending = self.0.lock().unwrap();
        let result = edit(home, device, id, host, |r, new| {
            if let Some(&(state, reason)) = pending.get(id) {
                if new || r.host != host {
                    return Err("Missing phone command reservation.".into());
                }
                r.update(state, reason);
            }
            change(r, new)
        })?;
        pending.remove(id);
        Ok(result)
    }
}

pub(super) const LIFETIME: u64 = 30 * 86400;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum State {
    Checking,
    Queued,
    Running,
    Ended,
    NotRun,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Receipt {
    id: String,
    device: String,
    at: u64,
    host: String,
    request: Option<Request>,
    user_command: Option<String>,
    conversation: Option<String>,
    state: State,
    reason: Option<String>,
}

impl Receipt {
    fn new(device: &str, id: &str, host: &str) -> Self {
        Self {
            id: id.into(),
            device: device.into(),
            at: now_secs(),
            host: host.into(),
            request: None,
            user_command: None,
            conversation: None,
            state: State::NotRun,
            reason: None,
        }
    }

    fn answer(&self, host: &str) -> Value {
        let state = match self.state {
            State::Checking => json!("unknown"),
            State::NotRun if self.request.is_some() && self.reason.is_none() => json!("unknown"),
            State::Queued | State::Running if self.host != host => json!("unknown"),
            other => json!(other),
        };
        json!({"state": state, "reason": self.reason})
    }

    pub(super) fn begin(
        &mut self,
        fresh: bool,
        request: &Request,
        host: &str,
    ) -> Result<Option<Value>, String> {
        if fresh {
            self.request = Some(request.clone());
            self.state = State::Checking;
            return Ok(None);
        }
        if self.request.as_ref().is_some_and(|prior| prior != request) {
            return Err("That request id was used for another command.".into());
        }
        Ok(Some(self.answer(host)))
    }

    pub(super) fn reserve(&mut self, ticket: &Ticket) -> Result<(), String> {
        if self.state != State::Checking {
            return Err("This request is closed.".into());
        }
        self.user_command = Some(ticket.line.text.clone());
        self.conversation = Some(ticket.scope.conversation.clone());
        self.state = State::Queued;
        Ok(())
    }

    fn update(&mut self, state: State, reason: Option<&str>) {
        if matches!(self.state, State::Queued | State::Running) {
            self.state = state;
            self.reason = reason.map(str::to_owned);
        }
    }

    pub(super) fn report(&mut self, host: &str, reason: Option<&str>) -> Value {
        if self.state == State::Checking {
            self.state = State::NotRun;
            self.reason = Some(reason.unwrap_or("cancelled").to_owned());
        }
        self.answer(host)
    }
}

/// No lock spans a session lookup, resume or handoff. A damaged or full
/// record must never look like permission to start again.
pub(super) fn edit<T>(
    home: &Path,
    device: &str,
    id: &str,
    host: &str,
    change: impl FnOnce(&mut Receipt, bool) -> Result<T, String>,
) -> Result<T, String> {
    if !Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id && !uuid.is_nil()) {
        return Err("Invalid command id.".into());
    }
    with_record(home, |entries| {
        let at = entries.iter().position(|entry| entry.id == id);
        let entry = if let Some(i) = at {
            if entries[i].device != device {
                return Err("This command id belongs to another device.".into());
            }
            &mut entries[i]
        } else {
            if entries.iter().filter(|r| r.device == device).count() >= 4096 {
                return Err("The phone command record is full.".into());
            }
            entries.push(Receipt::new(device, id, host));
            entries.last_mut().unwrap()
        };
        let before = entry.clone();
        let result = change(entry, at.is_none())?;
        Ok((result, at.is_none() || *entry != before))
    })
}

pub(super) fn removed(home: &Path, gone: impl Fn(&str) -> bool) -> Result<(), String> {
    with_record(home, |entries| {
        entries.retain(|r| r.request.is_some() || !gone(&r.device));
        Ok(((), false))
    })
}

fn with_record<T>(
    home: &Path,
    change: impl FnOnce(&mut Vec<Receipt>) -> Result<(T, bool), String>,
) -> Result<T, String> {
    let path = session_store::store_path(home).with_file_name("phone-runs.json");
    let _lock = session_store::lock_resolved(&path)?;
    let mut entries: Vec<Receipt> = match std::fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|_| "Cannot read phone command receipts.")?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.to_string()),
    };
    let now = now_secs();
    let count = entries.len();
    entries.retain(|entry| now.saturating_sub(entry.at) < LIFETIME);
    let expired = count != entries.len();
    let (result, changed) = change(&mut entries)?;
    if changed || expired || count != entries.len() {
        session_store::write_atomic_resolved(
            &path,
            &serde_json::to_string(&entries).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(result)
}
