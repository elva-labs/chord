//! Local rows used to settle moves, and account device changes.
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;

use super::Inner;
use crate::account_crypto::wire::Id;

/// One session the window holds, as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub token: String,
    /// The project's folder.
    pub project: String,
    pub title: Option<String>,
    pub harness: String,
    pub conversation: Option<String>,
    pub briefing_from: Option<String>,
    pub harness_account: Option<String>,
    pub running: bool,
    /// The folder it works in, when it is not the project's.
    pub cwd: Option<String>,
    /// The token of the session that started it, for one another session
    /// started.
    #[serde(default)]
    pub starter: Option<String>,
}

impl From<&crate::sessions_held::HeldRow> for SessionRow {
    /// The fields used to hold a session and settle its departure.
    fn from(row: &crate::sessions_held::HeldRow) -> Self {
        SessionRow {
            token: row.token.clone(),
            project: row.project.clone(),
            title: row.title.clone(),
            harness: row.harness.clone(),
            conversation: row.conversation.clone(),
            briefing_from: row.briefing_from.clone(),
            harness_account: row.harness_account.clone(),
            running: row.running.unwrap_or(false),
            cwd: row.cwd.clone(),
            starter: row.starter.clone(),
        }
    }
}

/// What a listing of the machines said of them.
#[derive(Debug, Clone, Default)]
pub(super) struct Machines {
    /// When the listing was taken, in milliseconds.
    pub at: Option<u64>,
    /// When each machine was last seen, in seconds.
    pub seen: BTreeMap<Id, u64>,
    /// The account's clock at the listing, as this machine's own last
    /// sighting, and this machine's clock then, in milliseconds.
    pub clock: Option<(u64, u64)>,
    /// A listing is under way.
    pub listing: bool,
    /// The account's machine list needs refreshing.
    pub wanted: bool,
    /// The engine's count of `device` changes the machines were last
    /// listed again for.
    pub devices: u64,
    /// The listing wanted is for a `device` change.
    pub for_devices: bool,
    /// How many listings for a `device` change have ended in this run.
    pub read: u64,
}

/// The sessions the window holds, and when they are written.
#[derive(Debug, Clone, Default)]
pub(super) struct Held {
    pub rows: Vec<SessionRow>,

    pub removed: Vec<String>,
}
impl super::AccountHere {
    pub fn sessions_here(&self, mut rows: Vec<SessionRow>) -> Result<(), String> {
        let chats = crate::chats::path(&self.inner.home);
        rows.retain(|r| Path::new(&r.project) != chats);
        let tokens: Vec<_> = rows.iter().map(|r| r.token.clone()).collect();
        let engine = {
            let mut slot = self.inner.slot();
            if slot.held.rows != rows {
                slot.held
                    .removed
                    .retain(|token| !rows.iter().any(|r| &r.token == token));
                slot.held.rows = rows;
                drop(slot);
                self.inner.poke();
                slot = self.inner.slot();
            }
            slot.engine.clone()
        };
        // The list stands whether or not the account can be reached.
        if let Some(engine) = engine.filter(|_| !tokens.is_empty()) {
            let _ = engine.resume_homes(&tokens, self.inner.time.now());
        }
        Ok(())
    }
    pub fn sessions_gone(&self, tokens: Vec<String>) -> Result<(), String> {
        {
            let mut slot = self.inner.slot();
            slot.held.rows.retain(|row| !tokens.contains(&row.token));
            for token in &tokens {
                if !slot.held.removed.contains(token) {
                    slot.held.removed.push(token.clone());
                }
            }
            let drop = slot.held.removed.len().saturating_sub(256);
            slot.held.removed.drain(..drop);
        }
        self.inner.not_moved_back(&tokens);
        let engine = self.inner.slot().engine.clone();
        if let Some(engine) = engine {
            engine.archive_homes(&tokens).map_err(|e| e.to_string())?;
            if let Some(runner) = self.inner.runner() {
                runner.wake();
            }
        }
        self.inner.sink.emit(
            crate::sessions_held::SESSIONS_HELD,
            serde_json::json!({"rows":[],"gone":[],"removed":tokens}),
        );
        self.inner.poke();
        Ok(())
    }

    pub(crate) fn removed_sessions(&self) -> Vec<String> {
        self.inner.slot().held.removed.clone()
    }

    /// The window closed and holds no sessions.
    pub fn window_closed(&self) {
        let _ = self.sessions_here(Vec::new());
    }
}
impl Inner {
    /// Wants the machines listed again when the feed carried a machine
    /// registered, renamed or removed since they last were for one, so
    /// their names, this machine's among them, are the account's.
    pub(super) fn want_machines_if_devices_moved(&self) {
        let mut slot = self.slot();
        let Some(changes) = slot.engine.as_ref().map(|engine| engine.device_changes()) else {
            return;
        };
        if changes == slot.machines.devices {
            return;
        }
        slot.machines.devices = changes;
        slot.machines.wanted = true;
        slot.machines.for_devices = true;
    }

    /// Lists the account's machines on a thread of its own, for their
    /// names and when each was last seen, when showing another machine's
    /// session wants it.
    pub(super) fn list_machines_if_wanted(self: &Arc<Self>) {
        let for_devices = {
            let mut slot = self.slot();
            if !slot.machines.wanted || slot.machines.listing {
                return;
            }
            slot.machines.wanted = false;
            slot.machines.listing = true;
            std::mem::take(&mut slot.machines.for_devices)
        };
        let inner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("account-machines".into())
            .spawn(move || {
                let listed = inner.machines();
                let mut slot = inner.slot();
                slot.machines.listing = false;
                // A listing for a `device` change is told whether or not
                // it was had, so the window reads the machines for itself.
                if for_devices {
                    slot.machines.read += 1;
                }
                if listed.is_err() {
                    slot.machines.at = Some(inner.time.now());
                    slot.machines.seen.clear();
                    slot.machines.clock = None;
                }
                if for_devices || listed.is_err() {
                    slot.poked = true;
                    drop(slot);
                    inner.poked.notify_all();
                }
            });
        if spawned.is_err() {
            let mut slot = self.slot();
            slot.machines.listing = false;
            slot.machines.for_devices |= for_devices;
        }
    }
}

pub(super) fn worktree_of(project: &Path, checkout: &Path) -> Option<String> {
    let root = crate::git::workdir(project).unwrap_or_else(|_| project.to_path_buf());
    let clean = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (root, checkout) = (clean(&root), clean(checkout));
    if root == checkout {
        return None;
    }
    match checkout.strip_prefix(&root) {
        Ok(inside) => Some(inside.to_string_lossy().replace('\\', "/")),
        Err(_) => checkout
            .file_name()
            .map(|name| name.to_string_lossy().to_string()),
    }
}
