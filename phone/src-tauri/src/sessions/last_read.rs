//! The last listed rows, kept with the phone's sealed history.
use super::{Follows, List, SessionView};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    rows: HashMap<String, Vec<SessionView>>,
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
        if !list.in_account {
            return;
        }
        let before = serde_json::to_value(&self.kept).ok();
        // An absent machine may still be being discovered. Only an authoritative
        // live listing removes rows that were last read.
        for machine in &list.machines {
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
    row.held = false;
    row.live = false;
    row.running = None;
    row.run = None;
    row.instance = None;
    row.waits = None;
    row.waits_for = None;
    row
}
