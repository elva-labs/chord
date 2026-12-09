//! What runs, as the client that started it said, for a client that did
//! not start it.
//!
//! A window that starts an integrated session or a pty may say what it is
//! as `about`: an object the core keeps as it is, with the conversation's
//! token, the project, the agent, the kind, a title, whatever another
//! window needs to show it as a row of its own. The core adds who started
//! it and when. Every client is told of each start as a [`STARTED`] event,
//! and the hello and `running` list what runs with what was said of it.
//! An entry goes once what it names is gone.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::Serialize;
use serde_json::Value;

use crate::caller::By;

/// The event that says a session or a pty started: an [`Entry`].
pub const STARTED: &str = "started";

/// What a start said of what it started.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// The session's or the pty's id.
    pub id: String,
    /// `integrated` or `pty`.
    pub kind: &'static str,
    /// What the starting window said of it, as it said it; null where it
    /// said nothing.
    pub about: Value,
    /// The client that started it, where a client of a daemon did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_by: Option<By>,
    /// When it started, in milliseconds since the Unix epoch.
    pub started_at: u64,
}

/// The entries of what runs, by id.
#[derive(Default)]
pub struct Running {
    entries: Mutex<HashMap<String, Entry>>,
}

impl Running {
    /// Keeps what a start said of `id`, with the caller as its starter,
    /// and hands back the entry to tell.
    pub fn started(&self, kind: &'static str, id: &str, about: Value) -> Entry {
        let entry = Entry {
            id: id.to_string(),
            kind,
            about,
            started_by: crate::caller::current(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64),
        };
        self.lock().insert(id.to_string(), entry.clone());
        entry
    }

    /// The entry kept for `id`, if one is.
    pub fn get(&self, id: &str) -> Option<Entry> {
        self.lock().get(id).cloned()
    }

    /// The client that started the latest of what runs under the
    /// conversation token `token`, where a client of a daemon did.
    pub fn starter_of(&self, token: &str) -> Option<String> {
        self.lock()
            .values()
            .filter(|entry| entry.about.get("token").and_then(Value::as_str) == Some(token))
            .max_by_key(|entry| entry.started_at)
            .and_then(|entry| entry.started_by.as_ref())
            .map(|by| by.client.clone())
            .filter(|client| !client.is_empty())
    }

    /// Drops every entry whose id `alive` does not hold, and hands back
    /// those left.
    pub fn keep(&self, alive: impl Fn(&str) -> bool) -> HashMap<String, Entry> {
        let mut entries = self.lock();
        entries.retain(|id, _| alive(id));
        entries.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_start_is_kept_with_its_starter_until_it_is_gone() {
        let running = Running::default();
        let studio = By {
            client: "c-1".into(),
            label: "studio".into(),
        };
        let entry = crate::caller::acting(Some(studio.clone()), || {
            running.started("integrated", "int-1", json!({ "token": "t" }))
        });
        assert_eq!(entry.started_by, Some(studio.clone()));
        running.started("pty", "pty-1", Value::Null);
        let told = serde_json::to_value(&entry).unwrap();
        assert_eq!(told["about"]["token"], "t");
        assert_eq!(told["startedBy"]["label"], "studio");

        let left = running.keep(|id| id == "pty-1");
        assert_eq!(left.len(), 1);
        assert!(running.get("int-1").is_none());
        assert!(running.get("pty-1").unwrap().started_by.is_none());
        assert_eq!(running.starter_of("t"), None, "gone with its session");
        crate::caller::acting(Some(studio), || {
            running.started("pty", "pty-2", json!({ "token": "t2" }))
        });
        assert_eq!(running.starter_of("t2").as_deref(), Some("c-1"));
        assert_eq!(running.starter_of("t3"), None);
    }
}
