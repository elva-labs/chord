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
    entries: Mutex<Entries>,
}

#[derive(Default)]
struct Entries {
    by_id: HashMap<String, Entry>,
    /// The client that first started a run under each conversation token,
    /// kept while anything under the token is: a start again, as a restart
    /// is, never moves it.
    first: HashMap<String, String>,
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
        let mut entries = self.lock();
        let token = entry.about.get("token").and_then(Value::as_str);
        let client = entry.started_by.as_ref().map(|by| by.client.as_str());
        if let (Some(token), Some(client)) = (token, client.filter(|c| !c.is_empty())) {
            entries
                .first
                .entry(token.to_string())
                .or_insert_with(|| client.to_string());
        }
        entries.by_id.insert(id.to_string(), entry.clone());
        entry
    }

    /// The entry kept for `id`, if one is.
    pub fn get(&self, id: &str) -> Option<Entry> {
        self.lock().by_id.get(id).cloned()
    }

    /// The client that first started what runs under the conversation
    /// token `token`, where a client of a daemon did, whoever started it
    /// again since.
    pub fn starter_of(&self, token: &str) -> Option<String> {
        self.lock().first.get(token).cloned()
    }

    /// Drops every entry whose id `alive` does not hold, and hands back
    /// those left.
    pub fn keep(&self, alive: impl Fn(&str) -> bool) -> HashMap<String, Entry> {
        let mut entries = self.lock();
        entries.by_id.retain(|id, _| alive(id));
        let tokens: std::collections::HashSet<String> = entries
            .by_id
            .values()
            .filter_map(|entry| entry.about.get("token").and_then(Value::as_str))
            .map(str::to_string)
            .collect();
        entries.first.retain(|token, _| tokens.contains(token));
        entries.by_id.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Entries> {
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

    #[test]
    fn a_run_started_again_by_another_client_keeps_its_first_starter() {
        let running = Running::default();
        let by = |client: &str| By {
            client: client.into(),
            label: client.into(),
        };
        crate::caller::acting(Some(by("studio")), || {
            running.started("integrated", "int-1", json!({ "token": "lead" }))
        });
        // Laptop starts it again, as a restart does: the run is still
        // studio's to conduct, though laptop is named as its starter.
        crate::caller::acting(Some(by("laptop")), || {
            running.started("integrated", "int-2", json!({ "token": "lead" }))
        });
        running.keep(|id| id == "int-2");
        assert_eq!(running.starter_of("lead").as_deref(), Some("studio"));
        assert_eq!(running.get("int-2").unwrap().started_by, Some(by("laptop")));
        // Once nothing runs under the token, the next start is its first.
        running.keep(|_| false);
        crate::caller::acting(Some(by("laptop")), || {
            running.started("integrated", "int-3", json!({ "token": "lead" }))
        });
        assert_eq!(running.starter_of("lead").as_deref(), Some("laptop"));
    }
}
