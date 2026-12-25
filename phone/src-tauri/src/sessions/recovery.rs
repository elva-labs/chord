//! Restores saved rows without claiming a live connection during retries.
//! The phone keeps its display independently of the link used for calls.
use super::List;

/// Older computers give full paths in their held rows, on either OS.
/// A synced project id alone cannot establish that it is the chat folder.
pub(super) fn chat_folder(path: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']).filter(|part| !part.is_empty());
    parts.next() == Some("chats") && matches!(parts.next(), Some(".chord" | ".agent-workbench"))
}

#[derive(Default)]
pub struct Recovery {
    last_read: Option<super::last_read::LastRead>,
}

impl Recovery {
    pub fn remember_in(&mut self, cache: std::sync::Arc<crate::history_cache::Cache>) {
        self.last_read = Some(super::last_read::LastRead::new(cache));
    }

    pub fn project_sessions(
        &mut self,
        sessions: Vec<(String, String, String)>,
        projects: Vec<String>,
    ) {
        if let Some(saved) = &mut self.last_read {
            saved.project_sessions(sessions, projects);
        }
    }

    pub fn account_devices(&mut self, devices: Option<Vec<String>>) {
        if let Some(remembered) = &mut self.last_read {
            remembered.account_devices(devices);
        }
    }

    pub fn apply(&mut self, mut list: List) -> List {
        let mut chats: std::collections::HashSet<_> = list
            .sessions
            .iter()
            .filter(|row| chat_folder(&row.project))
            .map(|row| row.token.clone())
            .collect();
        if let Some(remembered) = &mut self.last_read {
            chats.extend(remembered.chat_tokens().cloned());
            remembered.apply(&mut list);
        }
        if !chats.is_empty() {
            list.sessions.retain(|row| !chats.contains(&row.token));
            for row in &mut list.sessions {
                if row.starter.as_ref().is_some_and(|s| chats.contains(s)) {
                    row.starter = None;
                }
            }
        }
        list
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sessions::follow::tests::{following, machine, serving, FakeRelay};
    use crate::sessions::machine::tests::until;
    use crate::sessions::Follows;
    use std::sync::{Arc, Mutex};

    pub(crate) fn live() -> List {
        let relay = FakeRelay::new();
        relay.set(vec![machine("studio", "online")]);
        relay
            .far
            .lock()
            .unwrap()
            .insert("studio".into(), serving(&["one"]));
        let latest = Arc::new(Mutex::new(None::<List>));
        let copy = Arc::clone(&latest);
        let _following = following(
            &relay,
            Arc::new(move |list| *copy.lock().unwrap() = Some(list.clone())),
        );
        until("live rows", || {
            latest
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|list| list.machines[0].follows == Follows::Held)
        });
        let result = latest.lock().unwrap().clone().unwrap();
        result
    }
}

#[cfg(test)]
mod saved_tests {
    use super::*;
    use crate::history_cache::tests::{cache, flush};
    use crate::sessions::Follows;
    use chord_link::scratch::Scratch;

    #[test]
    fn chat_paths_are_hidden_live_and_after_recovery_but_project_children_stay() {
        let folder = Scratch::new("phone-chat");
        let mut recovery = Recovery::default();
        let first = cache(&folder, 1);
        recovery.remember_in(first.clone());
        let mut list = super::tests::live();
        let row = &mut list.sessions[0];
        row.project = "/work/chats".into();
        row.project_name = "chats".into();
        row.starter = Some("private".into());
        let mut chat = row.clone();
        chat.token = "private".into();
        chat.title = Some("Private title".into());
        chat.project = r"C:\home\.chord\chats".into();
        list.sessions.push(chat);
        let live = recovery.apply(list.clone());
        assert_eq!(live.sessions.len(), 1);
        assert!(live.sessions[0].starter.is_none());
        let kept = first.read(String::new(), String::new()).unwrap();
        assert!(!kept.to_string().contains("Private title"));
        list.sessions.retain(|row| row.token != "private");
        recovery.apply(list.clone());
        flush(&first);
        let reopened = cache(&folder, 1);
        recovery.remember_in(reopened.clone());
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Synced;
        list.sessions.clear();
        let restored = recovery.apply(list.clone());
        assert_eq!(restored.sessions.len(), 1);
        assert_eq!(restored.sessions[0].project, "/work/chats");
        let mut synced = restored.sessions[0].clone();
        synced.project = "#id".into();
        synced.token = "private".into();
        list.sessions.push(synced);
        assert!(recovery
            .apply(list)
            .sessions
            .iter()
            .all(|row| row.token != "private"));
        flush(&reopened);
        assert!(chat_folder("/home/.agent-workbench/chats/"));
        assert!(!chat_folder("/home/.chord/chats/project"));
    }

    #[test]
    fn offline_restart_restores_last_listed_rows_and_titles_without_live_claims() {
        let folder = Scratch::new("last-listed-restart");
        let first = cache(&folder, 1);
        let mut recovery = Recovery::default();
        recovery.remember_in(first.clone());
        let live = super::tests::live();
        recovery.apply(live.clone());
        assert!(first.read(String::new(), String::new()).is_some());
        flush(&first);
        let mut offline = live.clone();
        offline.machines[0].follows = Follows::Synced;
        offline.machines[0].state = "offline";
        offline.sessions.clear();
        let reopened = cache(&folder, 1);
        let mut recovery = Recovery::default();
        recovery.remember_in(reopened.clone());
        let read = recovery.apply(offline.clone());
        assert_eq!(read.sessions.len(), live.sessions.len());
        assert_eq!(read.sessions[0].title, live.sessions[0].title);
        assert!(!read.sessions[0].held && !read.sessions[0].live);
        assert!(read.sessions[0].run.is_none() && read.sessions[0].waits.is_none());
        // A live empty list is authoritative, including after another restart.
        offline.machines[0].follows = Follows::Held;
        recovery.apply(offline.clone());
        assert!(reopened.read(String::new(), String::new()).is_some());
        flush(&reopened);
        let third = cache(&folder, 1);
        let mut recovery = Recovery::default();
        recovery.remember_in(third.clone());
        offline.machines[0].follows = Follows::Synced;
        assert!(recovery.apply(offline.clone()).sessions.is_empty());
        flush(&third);
        // Another account cannot read these rows.
        let other = cache(&folder, 2);
        let mut recovery = Recovery::default();
        recovery.remember_in(other.clone());
        assert!(recovery.apply(offline).sessions.is_empty());
        flush(&other);
    }
}
