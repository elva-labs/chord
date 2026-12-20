//! Keeps the last live rows visible while the first reconnect is attempted.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::{Follows, List, MachineView, SessionView};

/// One broker connect (30s), discovery (31s), session open (20s), hello
/// (20s), four initial list reads (60s each), and the first retry pause
/// (1s), with eighteen seconds of margin.
pub const GRACE: Duration = Duration::from_secs(360);

#[derive(Default)]
pub struct Recovery {
    kept: HashMap<String, Kept>,
    failed: HashSet<String>,
    last_read: Option<super::last_read::LastRead>,
}

struct Kept {
    machine: MachineView,
    sessions: Vec<SessionView>,
    since: Option<Instant>,
    seeking: Option<Instant>,
    waiting: Option<Instant>,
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
        if let Some(devices) = &devices {
            self.kept.retain(|d, _| devices.contains(d));
        }
        if let Some(remembered) = &mut self.last_read {
            remembered.account_devices(devices);
        }
    }

    pub fn retry_failed(&mut self, device: &str) {
        self.failed.insert(device.to_string());
    }

    pub fn resumed(&mut self) {
        self.failed.clear();
        for kept in self.kept.values_mut() {
            kept.since = None;
            kept.seeking = None;
            kept.waiting = None;
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.kept
            .values()
            .filter_map(|kept| {
                kept.since.map(|since| {
                    let bound = kept.waiting.map_or(since + GRACE, |at| {
                        (at + Duration::from_secs(30)).min(since + GRACE)
                    });
                    kept.seeking
                        .map_or(bound, |since| bound.min(since + Duration::from_secs(31)))
                })
            })
            .min()
    }

    pub fn apply(&mut self, mut list: List, now: Instant) -> List {
        if let Some(remembered) = &mut self.last_read {
            remembered.apply(&mut list);
        }
        let relay = list.relay["state"].as_str().unwrap_or("");
        let reconnecting = matches!(relay, "starting" | "connecting" | "waiting");
        let connected = relay == "connected";
        self.kept.retain(|device, kept| {
            let row = list.machines.iter().find(|row| row.device == *device);
            if connected && row.is_some_and(|row| row.follows == Follows::Held) {
                return true;
            }
            // Authorization and explicit sleep/refusal take effect immediately.
            let eligible = match row {
                Some(row) => {
                    (reconnecting || connected)
                        && row.follows != Follows::Update
                        && matches!(row.state, "online" | "looking" | "offline")
                }
                None => reconnecting,
            };
            if relay == "waiting" {
                let at = *kept.waiting.get_or_insert(now);
                if now >= at + Duration::from_secs(30) {
                    return false;
                }
            } else {
                kept.waiting = None;
            }
            let since = *kept.since.get_or_insert(now);
            let seeking =
                connected && row.is_some_and(|row| matches!(row.state, "looking" | "offline"));
            if seeking {
                let started = *kept.seeking.get_or_insert(now);
                if now >= started + Duration::from_secs(31) {
                    return false;
                }
            } else {
                kept.seeking = None;
            }
            eligible && !self.failed.contains(device) && now < since + GRACE
        });
        let current: Vec<_> = list
            .machines
            .iter()
            .filter(|row| connected && row.follows == Follows::Held)
            .cloned()
            .collect();
        for machine in current {
            self.failed.remove(&machine.device);
            self.kept.insert(
                machine.device.clone(),
                Kept {
                    sessions: list
                        .sessions
                        .iter()
                        .filter(|row| row.machine == machine.device)
                        .cloned()
                        .collect(),
                    machine,
                    since: None,
                    seeking: None,
                    waiting: None,
                },
            );
        }
        for (device, kept) in &self.kept {
            if list
                .machines
                .iter()
                .any(|row| row.device == *device && row.follows == Follows::Held)
            {
                continue;
            }
            list.machines.retain(|row| row.device != *device);
            list.machines.push(kept.machine.clone());
            list.sessions.retain(|row| row.machine != *device);
            list.sessions.extend(kept.sessions.clone());
        }
        if !self.kept.is_empty() && reconnecting {
            list.relay = serde_json::json!({"state": "connected"});
        }
        list
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sessions::follow::tests::{following, machine, serving, FakeRelay};
    use crate::sessions::machine::tests::until;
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

    #[test]
    fn a_drop_and_background_restart_keep_live_rows_until_a_real_retry_fails() {
        let now = Instant::now();
        let live = live();
        let mut recovery = Recovery::default();
        assert_eq!(recovery.apply(live.clone(), now), live);
        let mut dropped = live.clone();
        dropped.relay = serde_json::json!({"state": "connecting"});
        dropped.machines[0].follows = Follows::Synced;
        dropped.machines[0].state = "looking";
        dropped.sessions.clear();
        assert_eq!(recovery.apply(dropped.clone(), now), live);
        recovery.resumed();
        assert_eq!(
            recovery.apply(dropped.clone(), now + Duration::from_secs(45)),
            live
        );
        recovery.retry_failed("studio");
        assert_eq!(
            recovery.apply(dropped.clone(), now + Duration::from_secs(46)),
            dropped
        );
    }

    #[test]
    fn a_relay_change_before_the_rows_change_still_keeps_the_conversation_usable() {
        let now = Instant::now();
        let live = live();
        let mut recovery = Recovery::default();
        recovery.apply(live.clone(), now);
        let mut intermediate = live.clone();
        intermediate.relay = serde_json::json!({"state": "connecting"});
        assert_eq!(recovery.apply(intermediate.clone(), now), live);
        assert_eq!(
            recovery.apply(intermediate.clone(), now + GRACE - Duration::from_secs(1)),
            live
        );
        assert_eq!(
            recovery.apply(intermediate.clone(), now + GRACE),
            intermediate
        );
    }

    #[test]
    fn explicit_sleep_refusal_and_version_failures_end_grace_even_during_reconnect() {
        let now = Instant::now();
        let live = live();
        for relay in ["connected", "connecting"] {
            for (state, follows) in [
                ("asleep", Follows::Synced),
                ("closed", Follows::Synced),
                ("online", Follows::Update),
                ("app_update", Follows::Update),
            ] {
                let mut recovery = Recovery::default();
                recovery.apply(live.clone(), now);
                let mut away = live.clone();
                away.relay = serde_json::json!({"state": relay});
                away.machines[0].state = state;
                away.machines[0].follows = follows;
                away.sessions.clear();
                assert_eq!(recovery.apply(away.clone(), now), away);
            }
        }
    }

    #[test]
    fn discovery_gets_thirty_one_seconds_after_the_broker_returns() {
        let now = Instant::now();
        let live = live();
        let mut recovery = Recovery::default();
        recovery.apply(live.clone(), now);
        let mut away = live.clone();
        away.relay = serde_json::json!({"state": "connecting"});
        away.machines[0].follows = Follows::Synced;
        away.machines[0].state = "looking";
        away.sessions.clear();
        assert_eq!(recovery.apply(away.clone(), now), live);
        away.relay = serde_json::json!({"state": "connected"});
        assert_eq!(
            recovery.apply(away.clone(), now + Duration::from_secs(30)),
            live
        );
        assert_eq!(
            recovery.apply(away.clone(), now + Duration::from_secs(60)),
            live
        );
        assert_eq!(
            recovery.apply(away.clone(), now + Duration::from_secs(61)),
            away
        );
    }

    #[test]
    fn an_unanswered_reconnect_has_a_bound_and_sleep_and_removal_are_immediate() {
        let now = Instant::now();
        let live = live();
        for state in ["connecting", "asleep", "removed"] {
            let mut recovery = Recovery::default();
            recovery.apply(live.clone(), now);
            let mut away = live.clone();
            away.sessions.clear();
            away.machines[0].follows = Follows::Synced;
            if state == "connecting" {
                away.relay = serde_json::json!({"state": "connecting"});
                assert_eq!(recovery.apply(away.clone(), now), live);
                assert_eq!(recovery.apply(away.clone(), now + GRACE), away);
            } else {
                if state == "removed" {
                    away.machines.clear();
                } else {
                    away.machines[0].state = "asleep";
                }
                assert_eq!(recovery.apply(away.clone(), now), away);
            }
        }
    }
    /// A tunnel or a lift: the relay's first try to connect fails at once (no
    /// DNS yet), its next one works two seconds later.
    #[test]
    fn a_first_broker_try_that_fails_at_once_does_not_turn_the_list_grey() {
        let now = Instant::now();
        let live = live();
        let mut recovery = Recovery::default();
        recovery.apply(live.clone(), now);
        let mut dropped = live.clone();
        dropped.machines[0].follows = Follows::Synced;
        dropped.machines[0].state = "offline";
        dropped.sessions.clear();
        dropped.relay = serde_json::json!({"state": "connecting"});
        assert_eq!(recovery.apply(dropped.clone(), now), live);
        // Standing::Waiting, between two tries of the relay client.
        dropped.relay = serde_json::json!({"state": "waiting", "detail": "no route"});
        assert_eq!(
            recovery.apply(dropped.clone(), now + Duration::from_secs(1)),
            live,
            "grey after one second"
        );
        assert_eq!(recovery.deadline(), Some(now + Duration::from_secs(31)));
        assert_eq!(
            recovery.apply(dropped.clone(), now + Duration::from_secs(31)),
            dropped
        );
    }
}

#[cfg(test)]
mod saved_tests {
    use super::*;
    use crate::history_cache::tests::{cache, flush};
    use chord_link::scratch::Scratch;

    #[test]
    fn offline_restart_restores_last_listed_rows_and_titles_without_live_claims() {
        let folder = Scratch::new("last-listed-restart");
        let first = cache(&folder, 1);
        let mut recovery = Recovery::default();
        recovery.remember_in(first.clone());
        let live = super::tests::live();
        recovery.apply(live.clone(), Instant::now());
        assert!(first.read(String::new(), String::new()).is_some());
        flush(&first);
        let mut offline = live.clone();
        offline.machines[0].follows = Follows::Synced;
        offline.machines[0].state = "offline";
        offline.sessions.clear();
        let reopened = cache(&folder, 1);
        let mut recovery = Recovery::default();
        recovery.remember_in(reopened.clone());
        let read = recovery.apply(offline.clone(), Instant::now());
        assert_eq!(read.sessions.len(), live.sessions.len());
        assert_eq!(read.sessions[0].title, live.sessions[0].title);
        assert!(!read.sessions[0].held && !read.sessions[0].live);
        assert!(read.sessions[0].run.is_none() && read.sessions[0].waits.is_none());
        // A live empty list is authoritative, including after another restart.
        offline.machines[0].follows = Follows::Held;
        recovery.apply(offline.clone(), Instant::now());
        assert!(reopened.read(String::new(), String::new()).is_some());
        flush(&reopened);
        let third = cache(&folder, 1);
        let mut recovery = Recovery::default();
        recovery.remember_in(third.clone());
        offline.machines[0].follows = Follows::Synced;
        assert!(recovery
            .apply(offline.clone(), Instant::now())
            .sessions
            .is_empty());
        flush(&third);
        // Another account cannot read these rows.
        let other = cache(&folder, 2);
        let mut recovery = Recovery::default();
        recovery.remember_in(other.clone());
        assert!(recovery.apply(offline, Instant::now()).sessions.is_empty());
        flush(&other);
    }
}
