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
    #[serde(default)]
    project_records: HashMap<String, HashMap<String, String>>,
    /// Only the tokens are needed to recognise chats in older records.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    chats: HashMap<String, HashSet<String>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct SavedMachine {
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
    project_sessions: Vec<(String, String, String)>,
    synced_projects: HashSet<String>,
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
            project_sessions: Vec::new(),
            synced_projects: HashSet::new(),
        }
    }

    pub fn project_sessions(
        &mut self,
        sessions: Vec<(String, String, String)>,
        projects: Vec<String>,
    ) {
        self.synced_projects = projects.into_iter().collect();
        for folders in self.kept.project_records.values_mut() {
            let before = folders.len();
            folders.retain(|_, record| self.synced_projects.contains(record));
            self.dirty |= folders.len() != before;
        }
        self.project_sessions = sessions;
        self.learn_projects();
    }

    fn learn_projects(&mut self) {
        for (device, token, record) in &self.project_sessions {
            if !self.synced_projects.contains(record) {
                continue;
            }
            if let Some(row) = self
                .kept
                .rows
                .get(device)
                .and_then(|rows| rows.iter().find(|r| r.token == *token))
            {
                let previous = self
                    .kept
                    .project_records
                    .entry(device.clone())
                    .or_default()
                    .insert(row.project.clone(), record.clone());
                self.dirty |= previous.as_ref() != Some(record);
            }
        }
    }

    pub fn account_devices(&mut self, devices: Option<Vec<String>>) {
        let Some(devices) = devices else {
            return;
        };
        let allowed: HashSet<_> = devices.into_iter().collect();
        let count = self.kept.rows.len() + self.kept.seen.len() + self.kept.machines.len();
        self.dirty |= self
            .kept
            .project_records
            .keys()
            .any(|d| !allowed.contains(d));
        self.dirty |= self.kept.chats.keys().any(|d| !allowed.contains(d));
        self.kept.chats.retain(|d, _| allowed.contains(d));
        self.kept.project_records.retain(|d, _| allowed.contains(d));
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
                    phone_start: false,
                    phone_presentations: false,
                    device: device.clone(),
                    name: saved.and_then(|m| m.name.clone()),
                    platform: saved
                        .map(|m| m.platform.clone())
                        .unwrap_or_else(|| "unknown".into()),
                    state: "offline",
                    notifications: None,
                    removed: Vec::new(),
                    follows: Follows::Synced,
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
        for machine in &mut list.machines {
            if machine.state == "closed" {
                self.dirty |= self.kept.chats.remove(&machine.device).is_some();
                self.dirty |= self.kept.rows.remove(&machine.device).is_some();
                self.dirty |= self.kept.project_records.remove(&machine.device).is_some();
            }
            if let Some(saved) = self.kept.machines.get(&machine.device) {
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
            } else if matches!(machine.state, "offline" | "asleep" | "looking")
                || (machine.state == "online" && machine.follows == Follows::Connecting)
            {
                let Some(rows) = self.kept.rows.get(&machine.device) else {
                    continue;
                };
                // A held row knows when a project session stands on its own.
                // The shared record can still name its private chat starter.
                let roots: HashSet<_> = rows
                    .iter()
                    .filter(|row| row.starter.is_none())
                    .map(|row| &row.token)
                    .collect();
                // Nor does the record say what was under Earlier or
                // Inactive. A turn since then took the session out again.
                let known: HashMap<_, _> = rows.iter().map(|row| (&row.token, row)).collect();
                for row in &mut list.sessions {
                    if row.machine == machine.device {
                        if roots.contains(&row.token) {
                            row.starter = None;
                        }
                        if let Some(known) = known
                            .get(&row.token)
                            .filter(|known| row.last_turn <= known.last_turn)
                        {
                            row.earlier = known.earlier;
                            row.inactive = known.inactive;
                        }
                    }
                }
                let synced: Vec<_> = list
                    .sessions
                    .iter()
                    .filter(|s| s.machine == machine.device && s.project.starts_with('#'))
                    .collect();
                let covered: HashSet<_> = rows
                    .iter()
                    .filter(|r| synced.iter().any(|s| s.token == r.token))
                    .map(|r| r.project.clone())
                    .collect();
                // Keep the same fold when a held folder gives way to
                // its synced record. Several checkouts can share an id.
                if let Some(records) = self.kept.project_records.get(&machine.device) {
                    let mut folders = HashMap::new();
                    for (path, id) in records {
                        if super::recovery::chat_folder(path) {
                            continue;
                        }
                        folders
                            .entry(id.as_str())
                            .and_modify(|folder| *folder = None)
                            .or_insert(Some(path));
                    }
                    for row in list
                        .sessions
                        .iter_mut()
                        .filter(|row| row.machine == machine.device)
                    {
                        if let Some(Some(folder)) =
                            row.project.strip_prefix('#').and_then(|id| folders.get(id))
                        {
                            row.project.clone_from(folder);
                        }
                    }
                }
                for row in rows {
                    if covered.contains(&row.project)
                        || self
                            .kept
                            .project_records
                            .get(&machine.device)
                            .is_some_and(|p| p.contains_key(&row.project))
                    {
                        continue;
                    }
                    if list
                        .sessions
                        .iter()
                        .any(|known| known.machine == row.machine && known.token == row.token)
                    {
                        continue;
                    }
                    list.sessions.push(as_last_read(row.clone()));
                }
            }
        }
        self.learn_projects();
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
    fn a_project_that_stops_syncing_restores_its_last_live_rows_offline() {
        let folder = Scratch::new("unsynced-offline");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        saved.project_sessions(
            vec![(
                list.machines[0].device.clone(),
                list.sessions[0].token.clone(),
                "record".into(),
            )],
            vec!["record".into()],
        );
        saved.apply_at(&mut list, 1000);
        saved.project_sessions(vec![], vec![]);
        saved.apply_at(&mut list, 1001);
        list.sessions.clear();
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Synced;
        saved.apply_at(&mut list, 1002);
        assert_eq!(list.sessions.len(), 1);
        flush(&cache);
    }

    #[test]
    fn deleted_last_synced_session_stays_deleted_after_restart() {
        let folder = Scratch::new("last-synced-deleted");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        saved.project_sessions(
            vec![(
                list.machines[0].device.clone(),
                list.sessions[0].token.clone(),
                "record".into(),
            )],
            vec!["record".into()],
        );
        saved.apply_at(&mut list, 1000);
        flush(&cache);
        let mut reopened = LastRead::new(cache.clone());
        reopened.project_sessions(vec![], vec!["record".into()]);
        list.sessions.clear();
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Synced;
        reopened.apply_at(&mut list, 1001);
        assert!(list.sessions.is_empty());
        flush(&cache);
    }

    #[test]
    fn offline_folds_keep_the_known_folder_of_a_synced_record() {
        let folder = Scratch::new("synced-fold");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        let held = list.sessions[0].clone();
        saved.project_sessions(
            vec![(held.machine.clone(), held.token.clone(), "record".into())],
            vec!["record".into()],
        );
        saved.apply_at(&mut list, 1000);
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Synced;
        list.sessions[0].project = "#record".into();
        list.sessions[0].starter = Some("closed-chat".into());
        list.sessions[0].held = false;
        saved.apply_at(&mut list, 1001);
        assert_eq!(list.sessions.len(), 1);
        assert_eq!(list.sessions[0].project, held.project);
        assert!(list.sessions[0].starter.is_none());
        flush(&cache);
    }

    #[test]
    fn a_synced_row_stays_in_earlier_and_inactive_offline_until_a_later_turn() {
        let folder = Scratch::new("synced-earlier");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        list.sessions[0].earlier = true;
        list.sessions[0].inactive = Some(true);
        list.sessions[0].last_turn = Some(5);
        saved.apply_at(&mut list, 1000);
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Synced;
        list.sessions[0].project = "#record".into();
        list.sessions[0].held = false;
        for (turn, earlier) in [(5, true), (6, false)] {
            list.sessions[0].earlier = false;
            list.sessions[0].inactive = None;
            list.sessions[0].last_turn = Some(turn);
            saved.apply_at(&mut list, 1001);
            assert_eq!(list.sessions[0].earlier, earlier);
            assert_eq!(list.sessions[0].inactive, earlier.then_some(true));
        }
        flush(&cache);
    }

    #[test]
    fn same_named_unsynced_folder_is_not_hidden() {
        let folder = Scratch::new("same-name");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        saved.apply_at(&mut list, 1000);
        let mut synced = list.sessions[0].clone();
        synced.token = "other".into();
        synced.project = "#record".into();
        list.sessions = vec![synced];
        list.machines[0].state = "offline";
        list.machines[0].follows = Follows::Synced;
        saved.apply_at(&mut list, 1001);
        assert_eq!(list.sessions.len(), 2);
        flush(&cache);
    }

    #[test]
    fn closed_then_restart_then_offline_cannot_restore_private_rows() {
        let folder = Scratch::new("closed-restart");
        let cache = cache(&folder, 1);
        let mut saved = LastRead::new(cache.clone());
        let mut list = live();
        saved.apply_at(&mut list, 1000);
        list.machines[0].state = "closed";
        list.machines[0].follows = Follows::Synced;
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
        list.machines[0].follows = Follows::Synced;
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
    fn cold_start_without_network_restores_unsynced_computer_and_rows() {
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
    fn synced_projects_suppress_restored_deleted_sessions() {
        let folder = Scratch::new("last-read-synced");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        let mut live = live();
        let mut deleted = live.sessions[0].clone();
        deleted.token = "deleted".into();
        live.sessions.push(deleted);
        remembered.apply_at(&mut live.clone(), 1000);
        live.machines[0].state = "offline";
        live.machines[0].follows = Follows::Synced;
        live.sessions.truncate(1);
        live.sessions[0].project = "#record".into();
        live.sessions[0].held = false;
        remembered.apply_at(&mut live, 1001);
        assert_eq!(live.sessions.len(), 1);
        flush(&cache);
    }

    #[test]
    fn refusing_machines_do_not_restore_private_rows() {
        let folder = Scratch::new("last-read-refusal");
        let cache = cache(&folder, 1);
        let mut remembered = LastRead::new(cache.clone());
        let live = live();
        remembered.apply_at(&mut live.clone(), 1000);
        for state in ["closed", "app_update", "update"] {
            let mut list = live.clone();
            list.machines[0].state = state;
            list.machines[0].follows = Follows::Synced;
            list.sessions.clear();
            remembered.apply_at(&mut list, 1001);
            assert!(list.sessions.is_empty(), "{state}");
        }
        flush(&cache);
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
        away.machines[0].follows = Follows::Synced;
        remembered.apply_at(&mut away, 1011);
        assert_eq!(away.machines[0].last_seen, 1010);
        assert_ne!(cache.read(String::new(), String::new()).unwrap(), saved);
        flush(&cache);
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
        list.machines[0].follows = Follows::Synced;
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
