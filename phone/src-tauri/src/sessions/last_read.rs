//! The last listed rows, kept with the phone's sealed history.
use super::{Follows, List, SessionView};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    rows: HashMap<String, Vec<SessionView>>,
    #[serde(default)]
    seen: HashMap<String, u64>,
}

pub struct LastRead {
    cache: Arc<crate::history_cache::Cache>,
    kept: Kept,
}

impl LastRead {
    pub fn new(cache: Arc<crate::history_cache::Cache>) -> Self {
        let kept = cache
            .read(String::new(), String::new())
            .and_then(|value| serde_json::from_value(value["listed"].clone()).ok())
            .unwrap_or_default();
        Self { cache, kept }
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
        let before = serde_json::to_value(&self.kept).ok();
        // An absent machine may still be being discovered. Only an authoritative
        // live listing removes rows that were last read.
        for machine in &mut list.machines {
            let seen = self.kept.seen.entry(machine.device.clone()).or_default();
            if machine.state == "online" {
                *seen = (*seen).max(now);
            }
            machine.last_seen = machine.last_seen.max(*seen);
            if machine.follows == Follows::Held {
                let rows = list
                    .sessions
                    .iter()
                    .filter(|row| row.machine == machine.device)
                    .cloned()
                    .map(as_last_read)
                    .collect();
                self.kept.rows.insert(machine.device.clone(), rows);
            } else if let Some(rows) = self.kept.rows.get(&machine.device) {
                for row in rows {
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
        let after = serde_json::to_value(&self.kept).ok();
        if after != before {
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
