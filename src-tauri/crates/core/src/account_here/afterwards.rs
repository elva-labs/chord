//! Settle departures locally and preserve work changed since the move.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Inner, SessionRow};
use crate::account_crypto::wire::Id;
use crate::account_sync::moving::{MovedAway, Took};

use crate::continue_work::{self, KeptName};
use crate::newer_keys::{self, EACH};
use crate::work_snapshot::{self, SnapshotLimits, SnapshotOutcome};

/// The file in the state folder the moves acted on are written to.
const MOVED_FILE: &str = "moved-away.json";

/// What is said of a session the machine it went on on deleted.
const DELETED_THERE: &str = "That machine deleted the session from the account.";

/// How often the sessions that moved away are looked for, in
/// milliseconds.
pub const MOVES_EVERY_MS: u64 = 2_000;

/// How far acting on a move has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// A turn of it still runs here.
    Turn,
    /// Its checkout is being read and kept.
    #[serde(alias = "laying")]
    Keeping,
    Done,
}

/// A move acted on, as the state folder holds it, by token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Move {
    /// The machine it went on on, and when, by that machine's clock.
    to: String,
    at: u64,
    stage: Stage,
    /// The local branch that keeps changes the destination did not take.
    #[serde(default)]
    kept: Option<String>,
    /// Why this checkout could not be kept.
    #[serde(default)]
    why: Option<String>,
}

/// The moves acted on, and the looking for them.
#[derive(Debug, Default)]
pub(super) struct Moves {
    /// Read from the state folder.
    read: bool,
    entries: BTreeMap<String, Move>,
    /// When the sessions that moved away were last looked for.
    checked_at: Option<u64>,
    /// A worker is settling departures.
    working: bool,
}

/// Clears `working` and `acting` when the work it guards ends, a panic
/// included, so a worker that dies holds back no move and no snapshot.
struct WorkingGuard<'a> {
    inner: &'a Inner,
    armed: bool,
}

impl<'a> WorkingGuard<'a> {
    fn new(inner: &'a Inner) -> Self {
        Self { inner, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WorkingGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            {
                let mut slot = self.inner.slot();
                slot.moves.working = false;
            }
            self.inner.poke();
        }
    }
}

/// A session of this machine that went on on another, as the window shows
/// its row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedAwayView {
    pub token: String,
    pub machine_id: String,
    /// The machine's name, when the machines were listed.
    pub machine: Option<String>,
    /// When it went on there, in milliseconds.
    pub at: u64,
    pub stage: Stage,
    /// The branch this checkout's own work was kept on.
    pub kept: Option<String>,
    pub why: Option<String>,
    /// That machine deleted the session's record, so it can only be started
    /// here again on the user's word.
    pub deleted: bool,
}

impl super::AccountHere {
    /// Has the moves read from the state folder again.
    #[cfg(test)]
    pub(crate) fn reads_moves_again(&self) {
        self.inner.slot().moves.read = false;
    }

    #[cfg(test)]
    pub(crate) fn settle_departures(&self) {
        self.inner.slot().moves.checked_at = None;
        self.inner.act_on_moves_if_due();
    }

    #[cfg(test)]
    pub(crate) fn settling(&self) -> bool {
        self.inner.slot().moves.working
    }

    /// This machine's session `token` as it went on on another machine,
    /// if it has.
    pub fn moved_away(&self, token: &str) -> Option<MovedAwayView> {
        self.inner
            .moved_away_views()
            .into_iter()
            .find(|one| one.token == token)
    }
}

/// The moves acted on as the state folder holds them, by token.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
struct MovesFile {
    #[serde(deserialize_with = "newer_keys::table")]
    entries: BTreeMap<String, Move>,
}

/// The moves the file at `path` holds. One that does not read costs no
/// other.
fn read_moves(path: &Path) -> BTreeMap<String, Move> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<MovesFile>(&bytes).ok())
        .unwrap_or_default()
        .entries
}

/// Writes the moves to the file at `path`, with those that do not read here
/// as they are, or removes it where none is left.
fn write_moves(path: &Path, entries: &BTreeMap<String, Move>) {
    let moves = MovesFile {
        entries: entries.clone(),
    };
    let Ok(kept) = newer_keys::kept(path, &[&[], &[EACH]], &moves) else {
        return;
    };
    if kept.as_object().is_none_or(|kept| kept.is_empty()) {
        let _ = std::fs::remove_file(path);
        return;
    }
    let _ = crate::hook::write_whole(path, &kept.to_string());
}

impl Inner {
    /// The new home can start the session as soon as the claim succeeds.
    pub(super) fn brought_back(&self, token: &str) {
        let mut slot = self.moves();
        if slot.moves.entries.remove(token).is_some() {
            self.write_moves(&slot.moves.entries);
        }
    }

    /// Whether the state folder lists the session `token` as gone on on
    /// another machine.
    pub(super) fn move_saved(&self, token: &str) -> bool {
        let slot = self.moves();
        slot.moves
            .entries
            .get(token)
            .is_some_and(|entry| read_moves(&self.moved_path()).get(token) == Some(entry))
    }

    /// Lists the session `token` as gone on on the machine `to`, which
    /// deleted its record since, where it is not listed yet.
    pub(super) fn list_deleted_there(&self, token: &str, to: &str) {
        if !self.moves().moves.entries.contains_key(token) {
            let entry = Move {
                stage: Stage::Done,
                why: Some(DELETED_THERE.into()),
                ..fresh(to, self.time.now())
            };
            self.save_move(token, entry);
        }
    }

    /// Has the mailbox read, since what waits in the account for a session
    /// that left is refused so that its phone sends it on.
    fn mail_goes_on(&self) {
        if let Some(taken) = self.taken.get() {
            taken.waits_outside();
        }
    }

    fn moved_path(&self) -> PathBuf {
        crate::home::dir(&self.home).join(MOVED_FILE)
    }

    /// The moves acted on, read from the state folder the first time.
    fn moves(&self) -> std::sync::MutexGuard<'_, super::Slot> {
        let mut slot = self.slot();
        if !slot.moves.read {
            slot.moves.read = true;
            slot.moves.entries = read_moves(&self.moved_path());
        }
        slot
    }

    fn write_moves(&self, entries: &BTreeMap<String, Move>) {
        write_moves(&self.moved_path(), entries);
    }

    /// Writes the move of `token` as it stands now. The file is written
    /// under the lock, so no stage is seen before the state folder holds it
    /// and no write lands over a newer one.
    fn save_move(&self, token: &str, entry: Move) {
        let mut slot = self.moves();
        let known = slot.moves.entries.insert(token.to_string(), entry);
        self.write_moves(&slot.moves.entries);
        drop(slot);
        if known.is_none() {
            self.mail_goes_on();
        }
        self.poke();
    }

    /// The sessions of this machine that went on on another, as their
    /// rows show it.
    pub(super) fn moved_away_views(&self) -> Vec<MovedAwayView> {
        let marks = crate::held_moves::marks(&self.home);
        let slot = self.moves();
        slot.moves
            .entries
            .iter()
            .map(|(token, entry)| {
                let machine = entry
                    .to
                    .parse::<Id>()
                    .ok()
                    .and_then(|id| slot.labels.get(&id).cloned());
                MovedAwayView {
                    token: token.clone(),
                    machine_id: entry.to.clone(),
                    machine,
                    at: entry.at,
                    stage: entry.stage,
                    kept: entry.kept.clone(),
                    why: entry.why.clone(),
                    deleted: slot.engine.as_ref().is_some_and(|e| e.home_deleted(token))
                        || marks.iter().any(|m| m.deleted && &m.token == token),
                }
            })
            .collect()
    }

    /// Looks for sessions the window holds that went on on another machine,
    /// at most every [`MOVES_EVERY_MS`], and acts on each new move on a
    /// thread of its own.
    pub(super) fn act_on_moves_if_due(self: &Arc<Self>) {
        let now = self.time.now();
        let engine = {
            let mut slot = self.moves();
            if slot.moves.working
                || slot
                    .moves
                    .checked_at
                    .is_some_and(|at| now.saturating_sub(at) < MOVES_EVERY_MS)
            {
                return;
            }
            slot.moves.checked_at = Some(now);
            let Some(engine) = slot.engine.clone() else {
                return;
            };
            engine
        };
        self.take_up_homes(&engine);
        let Ok(mut away) = engine.moved_away() else {
            return;
        };
        // A session held under an earlier device id of this machine has not
        // gone anywhere.
        let marks = crate::held_moves::marks(&self.home);
        away.retain(|one| {
            !marks
                .iter()
                .any(|mark| mark.token == one.token && mark.source == one.to.to_string())
        });
        let home = engine.homed_here().unwrap_or_default();
        let mut went = Vec::new();
        let mut seen = false;
        let (todo, rows, changed) = {
            let mut slot = self.moves();
            let rows = slot.held.rows.clone();
            let before = slot.moves.entries.clone();
            let entries = &mut slot.moves.entries;
            // A deleted home stays listed until the user reclaims it,
            // even before the window reports its rows on startup.
            entries.retain(|token, _| {
                away.iter().any(|one| &one.token == token)
                    || (!home.contains(token)
                        && (marks.iter().any(|m| m.deleted && &m.token == token)
                            || rows.iter().any(|row| &row.token == token)
                            || engine.home_deleted(token)))
            });
            // Undo restores the requests kept on departure.
            for token in before.keys().filter(|token| home.contains(token)) {
                let row = rows.iter().find(|row| &row.token == token);
                if let Some(conversation) = row.and_then(|row| row.conversation.as_ref()) {
                    let path = crate::kept_asks::path(&self.home);
                    use crate::account_sync::moving::RequestSource;
                    let restored = match engine.request_source(token) {
                        Ok(RequestSource::Offer) => Ok(()),
                        Ok(RequestSource::Undo) => {
                            crate::kept_asks::undo_departure(&path, conversation)
                        }
                        Err(error) => Err(error.to_string()),
                    };
                    if restored.is_err() {
                        entries.insert(token.clone(), before[token].clone());
                    }
                }
            }
            let mut todo = Vec::new();
            for one in &away {
                let Some(row) = rows.iter().find(|row| row.token == one.token) else {
                    continue;
                };
                let to = one.to.to_string();
                let held = entries
                    .get(&one.token)
                    .filter(|entry| entry.to == to && entry.at == one.at)
                    .cloned();
                if held
                    .as_ref()
                    .is_some_and(|entry| entry.stage == Stage::Done)
                {
                    continue;
                }
                // Seen for the first time: what the conversation waited on
                // the user for went with it, so it is let go here at once,
                // a turn still running or not.
                // Kept before the move is, so that a stop in between does
                // not leave them.
                if let Some(conversation) = row.conversation.as_ref().filter(|_| held.is_none()) {
                    let _ = crate::kept_asks::went_elsewhere(
                        &crate::kept_asks::path(&self.home),
                        conversation,
                    );
                    went.push(conversation.clone());
                }
                if row.running {
                    let mut entry = held.unwrap_or_else(|| fresh(&to, one.at));
                    entry.stage = Stage::Turn;
                    seen |= !entries.contains_key(&one.token);
                    entries.insert(one.token.clone(), entry);
                    continue;
                }
                todo.push(one.clone());
            }
            let changed = *entries != before;
            if changed {
                self.write_moves(entries);
            }
            if !todo.is_empty() {
                slot.moves.working = true;
            }
            (todo, rows, changed)
        };
        if changed {
            self.poke();
        }
        if let Some(told) = self.went_elsewhere.get() {
            for conversation in went {
                told(&conversation);
            }
        }
        if seen {
            self.mail_goes_on();
        }
        if let Some(taken) = self.taken.get() {
            // The mark of a move from here settles what went along itself.
            for one in &todo {
                if marks.iter().any(|mark| mark.token == one.token) {
                    continue;
                }
                match taken.stays_behind(&one.token) {
                    Ok(behind) => self.stayed_behind(behind),
                    Err(error) => eprintln!("chord: {error}"),
                }
            }
        }
        if todo.is_empty() {
            return;
        }
        let mut guard = WorkingGuard::new(self);
        let inner = self.clone();
        let spawned = {
            std::thread::Builder::new()
                .name("account-moved-away".into())
                .spawn(move || {
                    let _working = WorkingGuard::new(&inner);
                    for one in todo {
                        inner.act_on_move(&one, &rows);
                    }
                })
                .map(|_| ())
        };
        if spawned.is_ok() {
            guard.disarm();
        }
    }

    /// Keeps the work of the checkout of the session `one` that is newer
    /// than what the other machine took.
    fn act_on_move(&self, one: &MovedAway, rows: &[SessionRow]) {
        let Some(row) = rows.iter().find(|row| row.token == one.token) else {
            return;
        };
        let to = one.to.to_string();
        // A move a restart stopped part way goes on from what was saved, so
        // a branch already made is not made again.
        let mut entry = self
            .moves()
            .moves
            .entries
            .get(&one.token)
            .filter(|entry| entry.to == to && entry.at == one.at)
            .cloned()
            .unwrap_or_else(|| fresh(&to, one.at));
        entry.stage = Stage::Keeping;
        let now = self.time.now();
        self.save_move(&one.token, entry.clone());

        let checkout = checkout_of(row);
        let newer = newer_here(&checkout, one.took.as_ref());
        let here = self.machine_name();
        let kept_name = |branch: Option<&str>| continue_work::kept_name(branch, &here, now);
        if newer && entry.kept.is_none() {
            self.keep_apart(&checkout, one, &mut entry, &kept_name);
        }

        entry.stage = Stage::Done;
        self.save_move(&one.token, entry);
    }

    /// Keeps what the checkout holds on a branch of its own, saving the
    /// name the moment it is made, so a restart does not make another.
    fn keep_apart(
        &self,
        checkout: &Path,
        one: &MovedAway,
        entry: &mut Move,
        kept_name: &KeptName<'_>,
    ) {
        match continue_work::keep(checkout, kept_name) {
            Ok(name) => {
                entry.kept = Some(name.clone());
                self.save_move(&one.token, entry.clone());
            }
            Err(error) => {
                entry.why = Some(format!("This checkout's work could not be kept: {error}."));
                self.save_move(&one.token, entry.clone());
            }
        }
    }
}
fn fresh(to: &str, at: u64) -> Move {
    Move {
        to: to.to_string(),
        at,
        stage: Stage::Keeping,
        kept: None,
        why: None,
    }
}

/// The checkout the session of `row` runs in.
fn checkout_of(row: &SessionRow) -> PathBuf {
    let dir = PathBuf::from(row.cwd.as_deref().unwrap_or(&row.project));
    let checkout = crate::git::workdir(&dir).unwrap_or(dir);
    dunce::canonicalize(&checkout).unwrap_or(checkout)
}

fn newer_here(dir: &Path, took: Option<&Took>) -> bool {
    let Some(took) = took else {
        return continue_work::has_changes(dir).unwrap_or(true)
            || crate::work_state::read(dir).is_none_or(|state| state.unpushed > 0);
    };
    let Ok(head) = continue_work::head_and_tree(dir) else {
        return true;
    };
    if head.as_ref().map(|(commit, _)| commit) != took.head.as_ref() {
        return true;
    }
    let differs = |work: &str, staged: &str| work != took.tree || staged != took.staged;
    match work_snapshot::build(dir, &[], SnapshotLimits::default(), None) {
        Ok(SnapshotOutcome::Ready(built)) => differs(&built.key.work_tree, &built.key.staged_tree),
        Ok(SnapshotOutcome::TooLarge { key, .. }) => {
            key.work_tree.is_empty() || differs(&key.work_tree, &key.staged_tree)
        }
        Ok(SnapshotOutcome::NothingToCarry) => match &head {
            Some((_, tree)) => differs(tree, tree),
            None => false,
        },
        _ => true,
    }
}
