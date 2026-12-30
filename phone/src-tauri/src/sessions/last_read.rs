//! The last listed rows, kept with the phone's sealed history.
use super::{Follows, List, MachineView, SessionView};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    rows: HashMap<String, Vec<SessionView>>,
    #[serde(default)]
    seen: HashMap<String, u64>,
    #[serde(default)]
    machines: HashMap<String, SavedMachine>,
    /// Only the tokens are needed to recognise chats in saved rows.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    chats: HashMap<String, HashSet<String>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedMachine {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jobs: Option<Vec<serde_json::Value>>,
    name: Option<String>,
    platform: String,
}

pub struct LastRead {
    cache: Arc<crate::history_cache::Cache>,
    kept: Kept,
    online: HashSet<String>,
    checkpoint: u64,
    authorized: Option<HashSet<String>>,
    dirty: bool,
}

fn take_chats(rows: &mut Vec<SessionView>) -> HashSet<String> {
    let mut chats = HashSet::new();
    rows.retain(|row| {
        if super::recovery::chat_folder(&row.project) {
            chats.insert(row.token.clone());
            return false;
        }
        true
    });
    chats
}

impl LastRead {
    pub fn new(cache: Arc<crate::history_cache::Cache>) -> Self {
        let mut kept: Kept = cache
            .read(String::new(), String::new())
            .and_then(|value| serde_json::from_value(value["listed"].clone()).ok())
            .unwrap_or_default();
        let mut dirty = false;
        for (device, rows) in &mut kept.rows {
            let chats = take_chats(rows);
            if !chats.is_empty() {
                kept.chats.entry(device.clone()).or_default().extend(chats);
                dirty = true;
            }
        }
        Self {
            cache,
            kept,
            online: HashSet::new(),
            checkpoint: 0,
            authorized: None,
            dirty,
        }
    }

    pub fn account_devices(&mut self, devices: Option<Vec<String>>) {
        let Some(devices) = devices else {
            return;
        };
        let allowed: HashSet<_> = devices.into_iter().collect();
        let count = self.kept.rows.len() + self.kept.seen.len() + self.kept.machines.len();
        self.dirty |= self.kept.chats.keys().any(|d| !allowed.contains(d));
        self.kept.chats.retain(|d, _| allowed.contains(d));
        self.kept.machines.retain(|d, _| allowed.contains(d));
        self.kept.rows.retain(|d, _| allowed.contains(d));
        self.kept.seen.retain(|d, _| allowed.contains(d));
        self.dirty |=
            count != self.kept.rows.len() + self.kept.seen.len() + self.kept.machines.len();
        self.authorized = Some(allowed);
    }

    pub(super) fn chat_tokens(&self) -> impl Iterator<Item = &String> {
        self.kept.chats.values().flatten()
    }

    pub fn apply(&mut self, list: &mut List) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.apply_at(list, now);
    }

    fn apply_at(&mut self, list: &mut List, now: u64) {
        if !list.in_account {
            return;
        }
        if let Some(allowed) = &self.authorized {
            list.machines.retain(|m| allowed.contains(&m.device));
            list.sessions.retain(|s| allowed.contains(&s.machine));
        }
        let before = serde_json::to_value((&self.kept.rows, &self.kept.machines)).ok();
        let devices: std::collections::BTreeSet<_> = self
            .kept
            .machines
            .keys()
            .chain(self.kept.rows.keys())
            .cloned()
            .collect();
        for device in &devices {
            let saved = self.kept.machines.get(device);
            if !list.machines.iter().any(|m| m.device == *device) {
                list.machines.push(MachineView {
                    phone_commands: false,
                    phone_approvals: false,
                    phone_start: false,
                    phone_make_projects: false,
                    phone_open_folders: false,
                    project_jobs: None,
                    phone_presentations: false,
                    device: device.clone(),
                    name: saved.and_then(|m| m.name.clone()),
                    platform: saved
                        .map(|m| m.platform.clone())
                        .unwrap_or_else(|| "unknown".into()),
                    state: "offline",
                    notifications: None,
                    removed: Vec::new(),
                    follows: Follows::Away,
                    last_seen: self.kept.seen.get(device).copied().unwrap_or(0),
                });
            }
        }
        let online: HashSet<_> = list
            .machines
            .iter()
            .filter(|m| m.state == "online")
            .map(|m| m.device.clone())
            .collect();
        let stopped = self.online.iter().any(|device| !online.contains(device));
        self.online = online;
        // An absent machine may still be being discovered. Only an authoritative
        // live listing removes rows that were last read.
        let listing: HashSet<_> = list
            .machines
            .iter()
            .filter(|m| m.follows == Follows::Held)
            .map(|m| m.device.as_str())
            .collect();
        let live: HashSet<_> = list
            .sessions
            .iter()
            .filter(|row| row.held && listing.contains(row.machine.as_str()))
            .map(|row| row.token.clone())
            .collect();
        for rows in self.kept.rows.values_mut() {
            rows.retain(|row| !live.contains(&row.token));
        }
        let mut saved = HashMap::<String, usize>::new();
        for machine in &mut list.machines {
            if machine.state == "closed" {
                self.dirty |= self.kept.chats.remove(&machine.device).is_some();
                self.dirty |= self.kept.rows.remove(&machine.device).is_some();
            }
            if let Some(saved) = self.kept.machines.get(&machine.device) {
                if machine.follows != Follows::Held && machine.state != "closed" {
                    machine.project_jobs.clone_from(&saved.jobs);
                }
                if machine.name.as_ref().is_none_or(|name| name.is_empty()) {
                    machine.name = saved.name.clone();
                }
                if machine.platform.is_empty() || machine.platform == "unknown" {
                    machine.platform = saved.platform.clone();
                }
            }
            self.kept.machines.insert(
                machine.device.clone(),
                SavedMachine {
                    jobs: machine.project_jobs.clone(),
                    name: machine.name.clone(),
                    platform: machine.platform.clone(),
                },
            );
            let seen = self.kept.seen.entry(machine.device.clone()).or_default();
            if machine.state == "online" {
                *seen = (*seen).max(now);
            }
            if machine.state != "online" {
                machine.last_seen = machine.last_seen.max(*seen);
            }
            if machine.follows == Follows::Held {
                let mut rows = list
                    .sessions
                    .iter()
                    .filter(|row| row.machine == machine.device)
                    .cloned()
                    .map(as_last_read)
                    .collect();
                let chats = take_chats(&mut rows);
                if !chats.is_empty() {
                    let known = self.kept.chats.entry(machine.device.clone()).or_default();
                    let before = known.len();
                    known.extend(chats);
                    self.dirty |= known.len() != before;
                }
                self.kept.rows.insert(machine.device.clone(), rows);
            } else if matches!(
                machine.state,
                "offline" | "asleep" | "looking" | "update" | "app_update"
            ) || (machine.state == "online" && machine.follows == Follows::Connecting)
            {
                let Some(rows) = self.kept.rows.get(&machine.device) else {
                    continue;
                };
                for row in rows {
                    if let Some(&index) = saved.get(&row.token) {
                        let known = &list.sessions[index];
                        let rank = |r: &SessionView| {
                            (
                                r.last_turn.or(r.started),
                                self.kept.seen.get(&r.machine).copied(),
                                r.machine.clone(),
                            )
                        };
                        if rank(row) > rank(known) {
                            list.sessions[index] = as_last_read(row.clone());
                        }
                        continue;
                    }
                    if list.sessions.iter().any(|known| known.token == row.token) {
                        continue;
                    }
                    saved.insert(row.token.clone(), list.sessions.len());
                    list.sessions.push(as_last_read(row.clone()));
                }
            }
        }
        let after = serde_json::to_value(&self.kept).ok();
        if self.dirty
            || serde_json::to_value((&self.kept.rows, &self.kept.machines)).ok() != before
            || stopped
            || now.saturating_sub(self.checkpoint) >= 180
        {
            self.checkpoint = now;
            self.dirty = false;
            self.cache.save(
                String::new(),
                String::new(),
                serde_json::json!({"items": [], "listed": after}),
            );
        }
    }
}

fn as_last_read(mut row: SessionView) -> SessionView {
    row.unread = false;
    row.conduct.clear();
    row.held = false;
    row.live = false;
    row.running = None;
    row.run = None;
    row.instance = None;
    row.waits = None;
    row.waits_for = None;
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history_cache::tests::{cache, flush},
        sessions::recovery::tests::live,
    };
    use chord_link::scratch::Scratch;

    #[test]
    fn closed_then_restart_then_offline_cannot_restore_private_rows() {
        let folder = Scratch::new("closed-restart");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        saved.apply_at(&mut list, 1000);
        list.machines[0].state = "closed";
        list.machines[0].follows = Follows::Away;
        list.sessions.clear();
        saved.apply_at(&mut list, 1001);
        flush(&cache);
        let mut reopened = LastRead::new(cache.clone());
        list.machines[0].state = "offline";
        reopened.apply_at(&mut list, 1002);
        assert!(list.sessions.is_empty());
        flush(&cache);
    }

    #[test]
    fn unknown_offline_labels_do_not_erase_saved_labels() {
        let folder = Scratch::new("offline-labels");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        list.machines[0].name = Some("Studio".into());
        list.machines[0].platform = "macos".into();
        saved.apply_at(&mut list, 1000);
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Away;
        list.machines[0].name = None;
        list.machines[0].platform = "unknown".into();
        saved.apply_at(&mut list, 1001);
        assert_eq!(list.machines[0].name.as_deref(), Some("Studio"));
        assert_eq!(list.machines[0].platform, "macos");
        flush(&cache);
        assert_eq!(
            LastRead::new(cache.clone())
                .kept
                .machines
                .values()
                .next()
                .unwrap()
                .name
                .as_deref(),
            Some("Studio")
        );
        flush(&cache);
    }

    #[test]
    fn older_saved_rows_without_computer_labels_remain_reachable_offline() {
        let folder = Scratch::new("last-read-legacy-labels");
        let cache = cache(&folder, 1);
        let live = live();
        cache.save(String::new(), String::new(), serde_json::json!({"items": [], "listed": {"rows": {live.machines[0].device.clone(): live.sessions}, "seen": {}}}));
        flush(&cache);
        let mut reopened = LastRead::new(cache.clone());
        let mut list = List::signed_out();
        list.in_account = true;
        reopened.apply_at(&mut list, 1000);
        assert_eq!(list.sessions.len(), 1);
        assert_eq!(list.machines.len(), 1);
        flush(&cache);
    }

    #[test]
    fn cold_start_without_network_restores_computer_and_rows() {
        let folder = Scratch::new("last-read-cold-start");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        let live = live();
        remembered.apply_at(&mut live.clone(), 1000);
        flush(&cache);
        let mut reopened = LastRead::new(cache.clone());
        let mut list = List::signed_out();
        list.in_account = true;
        list.relay = serde_json::json!({"state": "waiting"});
        reopened.apply_at(&mut list, 1001);
        assert_eq!(list.machines.len(), live.machines.len());
        assert_eq!(list.sessions.len(), live.sessions.len());
        assert_eq!(list.machines[0].name, live.machines[0].name);
        flush(&cache);
    }

    #[test]
    fn successful_empty_listing_forgets_removed_computers() {
        let folder = Scratch::new("last-read-removal");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        remembered.apply_at(&mut live(), 1000);
        remembered.account_devices(None);
        assert!(!remembered.kept.rows.is_empty());
        remembered.account_devices(Some(vec![]));
        remembered.apply_at(&mut live(), 1001);
        assert!(remembered.kept.rows.is_empty());
        assert!(remembered.kept.seen.is_empty());
        flush(&cache);
        let reopened = LastRead::new(crate::history_cache::tests::cache(&folder, 1));
        assert!(reopened.kept.rows.is_empty());
        flush(&reopened.cache);
    }

    #[test]
    fn live_home_replaces_the_sleeping_home_across_restarts() {
        let folder = Scratch::new("last-read-move");
        let store = cache(&folder, 1);
        let mut list = live();
        LastRead::new(store.clone()).apply_at(&mut list, 1000);
        flush(&store);
        let store = cache(&folder, 1);
        let mut laptop = list.machines[0].clone();
        laptop.device = "laptop".into();
        list.machines[0].state = "asleep";
        list.machines[0].follows = Follows::Away;
        list.machines.push(laptop);
        list.sessions[0].machine = "laptop".into();
        LastRead::new(store.clone()).apply_at(&mut list, 1001);
        assert_eq!(list.sessions.len(), 1);
        assert!(list.sessions[0].held);
        flush(&store);
        let store = cache(&folder, 1);
        let mut saved = LastRead::new(store.clone());
        assert!(saved.kept.rows["studio"].is_empty());
        list.sessions.clear();
        list.machines[1].state = "offline";
        list.machines[1].follows = Follows::Away;
        saved.apply_at(&mut list, 1002);
        assert_eq!(list.sessions.len(), 1);
        assert_eq!(list.sessions[0].machine, "laptop");
        let mut older = list.sessions[0].clone();
        older.machine = "studio".into();
        older.last_turn = Some(1);
        saved.kept.rows.insert("studio".into(), vec![older]);
        saved.kept.rows.get_mut("laptop").unwrap()[0].last_turn = Some(2);
        for _ in 0..2 {
            list.sessions.clear();
            list.machines.reverse();
            saved.apply_at(&mut list, 1003);
            assert_eq!(list.sessions.len(), 1);
            assert_eq!(list.sessions[0].machine, "laptop");
        }
        flush(&store);
    }

    #[test]
    fn updates_keep_last_read_rows_until_access_is_closed() {
        let folder = Scratch::new("last-read-refusal");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        let live = live();
        remembered.apply_at(&mut live.clone(), 1000);
        for state in ["app_update", "update"] {
            let mut list = live.clone();
            list.machines[0].state = state;
            list.machines[0].follows = Follows::Update;
            list.sessions.clear();
            remembered.apply_at(&mut list, 1001);
            assert_eq!(list.sessions.len(), 1);
            assert!(!list.sessions[0].held);
            assert_eq!(list.machines[0].state, state);
        }
        for state in ["closed", "app_update", "update"] {
            let mut list = live.clone();
            list.machines[0].state = state;
            list.machines[0].follows = Follows::Away;
            list.sessions.clear();
            remembered.apply_at(&mut list, 1001);
            assert!(list.sessions.is_empty(), "{state}");
        }
        flush(&cache);
    }

    #[test]
    fn last_clone_progress_survives_sleep_until_the_next_live_list() {
        let folder = Scratch::new("last-clone");
        let store = cache(&folder, 1);
        let mut list = live();
        let jobs = Some(vec![serde_json::json!({"state":"cloning","percent":71})]);
        list.machines[0].project_jobs = jobs.clone();
        LastRead::new(store.clone()).apply_at(&mut list, 1000);
        flush(&store);
        let store = cache(&folder, 1);
        let mut saved = LastRead::new(store.clone());
        list.machines[0].state = "asleep";
        list.machines[0].follows = Follows::Away;
        list.machines[0].project_jobs = None;
        saved.apply_at(&mut list, 1001);
        assert_eq!(list.machines[0].project_jobs, jobs);
        saved.apply_at(&mut live(), 1002);
        assert_eq!(saved.kept.machines["studio"].jobs, None);
        flush(&store);
    }

    #[test]
    fn online_ticks_do_not_change_the_list_or_checkpoint_every_second() {
        let folder = Scratch::new("last-seen-checkpoint");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        let original = live();
        let mut first = original.clone();
        remembered.apply_at(&mut first, 1000);
        let saved = cache.read(String::new(), String::new()).unwrap();
        for now in 1001..1011 {
            let mut tick = original.clone();
            remembered.apply_at(&mut tick, now);
            assert_eq!(tick, original);
            assert_eq!(cache.read(String::new(), String::new()).unwrap(), saved);
        }
        let mut away = original.clone();
        away.machines[0].state = "offline";
        away.machines[0].follows = Follows::Away;
        remembered.apply_at(&mut away, 1011);
        assert_eq!(away.machines[0].last_seen, 1010);
        assert_ne!(cache.read(String::new(), String::new()).unwrap(), saved);
        flush(&cache);
    }

    #[test]
    fn a_saved_team_keeps_its_standing_without_a_live_answer() {
        let folder = Scratch::new("last-team");
        let store = cache(&folder, 1);
        let mut list = live();
        let summary = serde_json::json!({
            "lead":"lead","team":"Checks","waiting":[],"at":1217,
            "planner":null,"builder":"Developer","hasPlan":true,"hasChange":true,
            "handedOver":{"line":"Ready for review.","at":1216},
            "approvals":[
                {"id":1,"who":"Planner","when":"plan","standing":"waived"},
                {"id":2,"who":"Reviewer","when":"change","standing":"approved"}
            ]
        });
        list.sessions[0].team_run = Some(summary.clone());
        list.machines[0].phone_approvals = true;
        LastRead::new(store.clone()).apply_at(&mut list, 1000);
        flush(&store);
        list.sessions.clear();
        list.machines.clear();
        LastRead::new(cache(&folder, 1)).apply_at(&mut list, 1001);
        assert_eq!(list.sessions[0].team_run, Some(summary));
        assert!(!list.sessions[0].held);
        assert!(!list.machines[0].phone_approvals);
    }

    #[test]
    fn restored_rows_have_no_unread_attention() {
        let mut row = live().sessions.remove(0);
        row.unread = true;
        assert!(!as_last_read(row).unread);
    }

    #[test]
    fn last_seen_uses_the_latest_live_observation_also_after_restart() {
        let folder = Scratch::new("last-seen");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        let mut list = live();
        list.machines[0].last_seen = 100;
        remembered.apply_at(&mut list, 1000);
        remembered.apply_at(&mut list, 2000);
        let device = list.machines[0].device.clone();
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Away;
        list.machines[0].last_seen = 100;
        remembered.apply_at(&mut list, 2100);
        assert_eq!(list.machines[0].last_seen, 2000);
        flush(&cache);
        let mut reopened = LastRead::new(crate::history_cache::tests::cache(&folder, 1));
        list.machines[0].last_seen = 100;
        reopened.apply_at(&mut list, 3000);
        flush(&reopened.cache);
        assert_eq!(
            list.machines
                .iter()
                .find(|m| m.device == device)
                .unwrap()
                .last_seen,
            2000
        );
    }
}
