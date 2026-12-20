//! Restores saved rows without claiming a live connection during retries.
//! The phone keeps its display independently of the link used for calls.
use super::List;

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
        if let Some(remembered) = &mut self.last_read {
            remembered.apply(&mut list);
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
