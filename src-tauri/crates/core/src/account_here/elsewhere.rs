//! Sessions on the user's other machines: this machine's sessions written
//! to the account for the projects that sync, and the other machines'
//! sessions shown, each with its machine and how its turn and work stand
//! there.
//!
//! The window says which sessions it holds and how each stands, every one
//! of them; what is written and when is decided here. While the Sessions
//! switch is on, the sessions are written on a thread of their own
//! [`SETTLE_MS`] after they last changed, at once when a turn ended, a
//! session left the window mid-turn or one was archived or pruned off the
//! list, and [`WORK_EVERY_MS`] after the last pass ended while the window
//! holds any, so work done between turns reaches the account. A session
//! that leaves the window, closed or put away, stays written as ended,
//! since it can be resumed here; the records of one archived or pruned off
//! the list are deleted at the end of the next pass. The window closing
//! leaves no sessions held. A pass finds each session's project and skips
//! the projects that do not sync; for the rest it reads how the work of
//! each checkout stands from git, and the session's notes, and hands them
//! to the engine, which writes only what changed and writes an ended turn
//! for each session that ended or left. A pass on the timer reads a checkout again
//! only when git's own files moved since it was read, or
//! [`FULL_READ_EVERY_MS`] after it was, so edits not staged still reach
//! the account within that.
//!
//! A turn said to be running there reads as running while the account saw
//! its machine within [`SEEN_MARGIN_SECS`], and as cut off once it has
//! not, by the account's clock: this machine's own last sighting in the
//! listing, plus the time since the listing. When the machines were never
//! listed here, the time the turn was said to start stands in for when the
//! machine was seen, by this machine's clock. The overview is built again
//! when a turn shown running is due to read as cut off. The machines are
//! listed again, on a thread of their own, when the last listing is older
//! than [`MACHINES_EVERY_MS`] and another machine's session is shown. A
//! session whose machine the listing does not hold is not shown.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::Inner;
use crate::account_crypto::wire::Id;
use crate::account_sync::sessions::{
    BriefLine, Elsewhere, ItemLine, NoteLine, NotesHere, SessionHere, WorkHere, SEEN_MARGIN_SECS,
};
use crate::account_sync::Engine;
use crate::notes::{self, Notes};
use crate::work_state::{self, WorkState};

/// How long a listing of the machines stands for their names and when
/// they were last seen, in milliseconds.
pub const MACHINES_EVERY_MS: u64 = 2 * 60 * 1000;

/// How long the sessions the window holds rest unchanged before they are
/// written, in milliseconds.
pub const SETTLE_MS: u64 = 2_000;

/// How often the sessions the window holds are written again for how
/// their work stands, in milliseconds.
pub const WORK_EVERY_MS: u64 = 60_000;

/// How long a checkout's work read on the timer stands while git's own
/// files do not move, in milliseconds.
pub const FULL_READ_EVERY_MS: u64 = 5 * 60_000;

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
    pub harness_account: Option<String>,
    /// In milliseconds.
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    pub running: bool,
    /// The folder it works in, when it is not the project's.
    pub cwd: Option<String>,
    /// The token of the session that started it, for one another session
    /// started.
    #[serde(default)]
    pub starter: Option<String>,
    /// True for a manual reopen, false when the child resumes whole.
    /// A row without a decision leaves the stored link alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached: Option<bool>,
}

impl From<&crate::sessions_held::HeldRow> for SessionRow {
    /// The part of a row the window holds that the account's sync writes.
    fn from(row: &crate::sessions_held::HeldRow) -> Self {
        SessionRow {
            token: row.token.clone(),
            project: row.project.clone(),
            title: row.title.clone(),
            harness: row.harness.clone(),
            conversation: row.conversation.clone(),
            harness_account: row.harness_account.clone(),
            started: row.started,
            last_turn: row.last_turn,
            running: row.running.unwrap_or(false),
            cwd: row.cwd.clone(),
            starter: row.starter.clone(),
            detached: row.detached,
        }
    }
}

/// How a session's turn stands on its machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnThere {
    Running,
    CutOff,
    Idle,
}

/// A session of another machine, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElsewhereView {
    pub token: String,
    /// The `project` record id.
    pub project: String,
    pub title: Option<String>,
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    pub conversation: Option<String>,
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    pub machine_id: String,
    /// The machine's name, when the machines were listed and it opens.
    pub machine: Option<String>,
    pub turn: TurnThere,
    /// When the turn was said to start or end, and for a turn cut off when
    /// its machine was last seen, in milliseconds.
    pub turn_at: Option<u64>,
    pub work: Option<WorkState>,
    /// When the work there last changed, in milliseconds.
    pub work_at: Option<u64>,
    pub worktree: Option<String>,
    /// What the account holds for this checkout's work snapshot, if any.
    pub snapshot: Option<crate::work_snapshot::WorkSnapshot>,
    /// True when the snapshot's stream was removed from the account.
    pub snapshot_removed: bool,
    /// When the home machine first saw file changes after the snapshot was
    /// taken, in milliseconds.
    pub work_since: Option<u64>,
    pub notes: NotesHere,
    /// The copy of its conversation the account holds, if any.
    pub copy: Option<CopyView>,
}

/// The copy the account holds of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CopyView {
    /// Changes with each newer copy.
    pub head: String,
    /// When its machine published it, in milliseconds.
    pub at: u64,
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
    /// Showing another machine's session wants a newer listing.
    pub wanted: bool,
    /// When a turn shown running is next due to read as cut off, by this
    /// machine's clock.
    pub flip_at: Option<u64>,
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
    /// When they are next written, in milliseconds.
    pub due: Option<u64>,
    /// The sessions whose turn ended, or that left mid-turn, since the
    /// last pass, and are not running again.
    pub ended: Vec<String>,
    /// The sessions archived or pruned off the list since the last pass,
    /// whose records go.
    pub forget: Vec<String>,
    /// Those of them the window has said since, or as they were archived,
    /// that it holds no more. Holding one again brings it back.
    pub left: Vec<String>,
    /// Recent explicit removals for devices reconnecting to this host.
    pub removed: Vec<String>,
    /// When the last pass ended.
    pub written_at: Option<u64>,
    /// A pass is under way.
    pub writing: bool,
    /// Each checkout's work as last read.
    pub read: BTreeMap<PathBuf, Read>,
}

/// A checkout's work as read, with git's own files' times then.
#[derive(Debug, Clone)]
pub(super) struct Read {
    pub at: u64,
    pub fingerprint: Option<Vec<Option<std::time::SystemTime>>>,
    pub state: Option<WorkState>,
}

/// What one pass writes.
#[derive(Debug, Clone)]
pub(super) struct Pass {
    pub rows: Vec<SessionRow>,
    pub ended: Vec<String>,
    pub forget: Vec<String>,
    /// The rows changed, so every checkout is read again.
    pub fresh: bool,
    pub read: BTreeMap<PathBuf, Read>,
}

impl Held {
    /// Takes the rows the window holds. Answers whether they changed.
    pub fn report(&mut self, rows: Vec<SessionRow>, now: u64) -> bool {
        self.removed
            .retain(|token| !rows.iter().any(|row| row.token == *token));
        // The window can still hold one for a moment as it is archived.
        for token in &self.forget {
            if !rows.iter().any(|row| row.token == *token) && !self.left.contains(token) {
                self.left.push(token.clone());
            }
        }
        let left = &self.left;
        self.forget
            .retain(|token| !left.contains(token) || !rows.iter().any(|row| row.token == *token));
        if self.rows == rows {
            return false;
        }
        let ended: Vec<String> = self
            .rows
            .iter()
            .filter(|before| before.running)
            .filter(|before| {
                !rows
                    .iter()
                    .any(|after| after.token == before.token && after.running)
            })
            .map(|before| before.token.clone())
            .collect();
        let due = if ended.is_empty() {
            now + SETTLE_MS
        } else {
            now
        };
        self.due = Some(self.due.map_or(due, |at| at.min(due)));
        for token in ended {
            if !self.ended.contains(&token) {
                self.ended.push(token);
            }
        }
        self.ended
            .retain(|token| !rows.iter().any(|row| &row.token == token && row.running));
        self.rows = rows;
        true
    }

    /// Takes the sessions `tokens`, archived or pruned off the list: they
    /// leave the rows, and the next pass, due now, deletes their records
    /// after it wrote the rest, so no pass writes them again.
    pub fn forget(&mut self, tokens: Vec<String>, now: u64) {
        if tokens.is_empty() {
            return;
        }
        for token in &tokens {
            let held = self.rows.iter().any(|row| row.token == *token);
            self.left.retain(|left| left != token);
            if !held {
                self.left.push(token.clone());
            }
        }
        self.rows.retain(|row| !tokens.contains(&row.token));
        self.ended.retain(|token| !tokens.contains(token));
        for token in tokens {
            if !self.removed.contains(&token) {
                self.removed.push(token.clone());
                if self.removed.len() > 256 {
                    self.removed.remove(0);
                }
            }
            if !self.forget.contains(&token) {
                self.forget.push(token);
            }
        }
        self.due = Some(now);
    }

    /// Starts a pass while `sessions_on` when one is due: the rows changed
    /// and settled, or [`WORK_EVERY_MS`] passed since the last pass ended
    /// while there are rows. What is due waits while the switch is off.
    pub fn start(&mut self, now: u64, sessions_on: bool) -> Option<Pass> {
        if self.writing || !sessions_on {
            return None;
        }
        let changed = self.due.is_some_and(|at| now >= at);
        let again = !self.rows.is_empty()
            && self
                .written_at
                .is_none_or(|at| now.saturating_sub(at) >= WORK_EVERY_MS);
        if !changed && !again {
            return None;
        }
        self.writing = true;
        self.due = None;
        let forget = std::mem::take(&mut self.forget);
        let rows: Vec<SessionRow> = self
            .rows
            .iter()
            .filter(|row| !forget.contains(&row.token))
            .cloned()
            .collect();
        let ended = std::mem::take(&mut self.ended)
            .into_iter()
            .filter(|token| !rows.iter().any(|row| &row.token == token && row.running))
            .collect();
        Some(Pass {
            rows,
            ended,
            forget,
            fresh: changed,
            read: std::mem::take(&mut self.read),
        })
    }

    /// Takes back the sessions `tokens` a pass could not forget yet, but
    /// for those the window holds again.
    pub fn forget_later(&mut self, tokens: Vec<String>) {
        for token in tokens {
            let back = self.left.contains(&token) && self.rows.iter().any(|r| r.token == token);
            if !back && !self.forget.contains(&token) {
                self.forget.push(token);
            }
        }
    }

    /// Ends a pass at `now`, keeping what it read.
    pub fn finish(&mut self, now: u64, read: BTreeMap<PathBuf, Read>) {
        self.writing = false;
        self.written_at = Some(now);
        self.left.retain(|token| self.forget.contains(token));
        if !read.is_empty() {
            self.read = read;
        }
    }
}

/// Ends the pass when dropped, also when the pass panicked, so the timer
/// never stays stopped.
struct Writing {
    inner: Arc<Inner>,
    read: BTreeMap<PathBuf, Read>,
}

impl Drop for Writing {
    fn drop(&mut self) {
        let now = self.inner.time.now();
        let read = std::mem::take(&mut self.read);
        self.inner.slot().held.finish(now, read);
    }
}

impl super::AccountHere {
    /// Takes every session the window holds. They are written when due;
    /// see the module's documentation.
    pub fn sessions_here(&self, mut rows: Vec<SessionRow>) -> Result<(), String> {
        // The account mirror is shared by computers and phones. Only
        // project sessions can enter it, even with a git worktree above home.
        let chats = crate::chats::path(&self.inner.home);
        rows.retain(|row| Path::new(&row.project) != chats);
        let now = self.inner.time.now();
        let changed = {
            let mut slot = self.inner.slot();
            let ended: Vec<_> = slot
                .held
                .rows
                .iter()
                .filter(|row| row.running && !rows.iter().any(|next| next.token == row.token))
                .filter(|row| !slot.held.forget.contains(&row.token))
                .map(|row| {
                    let mut row = row.clone();
                    row.running = false;
                    row.last_turn = Some(now);
                    row
                })
                .collect();
            slot.conversation_ending.extend(ended);
            slot.held.report(rows, now)
        };
        if changed {
            self.inner.poke();
        }
        Ok(())
    }

    /// Takes the sessions `tokens` the window archived or pruned off the
    /// list: their records leave the account on the next pass.
    pub fn sessions_gone(&self, tokens: Vec<String>) -> Result<(), String> {
        let now = self.inner.time.now();
        {
            let mut slot = self.inner.slot();
            slot.conversation_ending
                .retain(|row| !tokens.contains(&row.token));
            slot.held.forget(tokens.clone(), now);
        }
        self.inner.not_moved_back(&tokens);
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

    /// The window closed: it holds no sessions, and a turn it showed
    /// running is written as ended.
    pub fn window_closed(&self) {
        let _ = self.sessions_here(Vec::new());
    }

    /// The briefing a fresh session goes on from for the session `token`
    /// of another machine: its brief, notes and open items as they reached
    /// the account.
    pub fn elsewhere_briefing(&self, token: &str) -> Result<String, String> {
        let shown = self.inner.elsewhere();
        let one = shown
            .iter()
            .find(|one| one.token == token)
            .ok_or("that session is not on another machine")?;
        let machine = one.machine.as_deref().unwrap_or("another machine");
        let notes = briefing_notes(&one.notes).ok_or("It kept no notes")?;
        let text = crate::going_on::elsewhere_briefing(machine, &notes);
        Ok(match one.conversation.as_deref() {
            Some(id) => crate::going_on::text_with_source(&text, id),
            None => text,
        })
    }
}

impl Inner {
    /// The other machines' sessions in projects that sync.
    pub(super) fn elsewhere(&self) -> Vec<ElsewhereView> {
        let engine = self.slot().engine.clone();
        let Some(engine) = engine else {
            return Vec::new();
        };
        let found = engine.elsewhere().unwrap_or_default();
        if found.is_empty() {
            return Vec::new();
        }
        let now = self.time.now();
        let (labels, machines) = {
            let mut slot = self.slot();
            let stale = slot
                .machines
                .at
                .is_none_or(|at| now.saturating_sub(at) >= MACHINES_EVERY_MS);
            if stale && !slot.machines.listing {
                slot.machines.wanted = true;
            }
            (slot.labels.clone(), slot.machines.clone())
        };
        let mut flip_at: Option<u64> = None;
        let shown = found
            .into_iter()
            .filter(|one| known(&machines, &one.home))
            .map(|one| {
                let (shown, flip) = view(one, &labels, &machines, now);
                flip_at = match (flip_at, flip) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                shown
            })
            .collect();
        self.slot().machines.flip_at = flip_at;
        shown
    }

    /// Whether a turn shown running is due to read as cut off and the
    /// machines were listed at or after that time, so the overview is built
    /// again. Before that, asks for a listing, whose end builds it.
    pub(super) fn turn_due(&self) -> bool {
        let now = self.time.now();
        let mut slot = self.slot();
        let Some(flip) = slot.machines.flip_at.filter(|at| now >= *at) else {
            return false;
        };
        slot.machines.flip_at = None;
        if slot.machines.at.is_some_and(|at| at >= flip) {
            return true;
        }
        if !slot.machines.listing {
            slot.machines.wanted = true;
        }
        false
    }

    /// Writes the sessions the window holds on a thread of their own, when
    /// they are due.
    pub(super) fn write_sessions_if_due(self: &Arc<Self>) {
        let now = self.time.now();
        let (engine, runner, pass) = {
            let mut slot = self.slot();
            let Some(engine) = slot.engine.clone() else {
                return;
            };
            let sessions_on = engine
                .switched_on(crate::account_sync::kinds::Part::Sessions)
                .unwrap_or(false);
            let Some(pass) = slot.held.start(now, sessions_on) else {
                return;
            };
            (engine, slot.runner.clone(), pass)
        };
        let inner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("account-sessions".into())
            .spawn(move || {
                let mut writing = Writing {
                    inner: Arc::clone(&inner),
                    read: pass.read,
                };
                let now = inner.time.now();
                let (sessions, notes, work) = gather(
                    &engine,
                    &inner.home,
                    &pass.rows,
                    &mut writing.read,
                    !pass.fresh,
                    now,
                );
                let mut stamped = engine
                    .sessions_here(&sessions, &notes, &work, now)
                    .unwrap_or(false);
                if !pass.ended.is_empty() {
                    stamped |= engine
                        .end_turns_here(Some(&pass.ended), now)
                        .unwrap_or(false);
                }
                if !pass.forget.is_empty() {
                    stamped |= engine
                        .forget_sessions_here(&pass.forget, now)
                        .unwrap_or(false);
                    // A session held for a move is forgotten once its move
                    // is taken back, and one whose claim here waits once
                    // that is answered. One that went elsewhere has no
                    // record of this machine's to forget.
                    let held = pass.forget.iter().filter(|token| {
                        crate::held_moves::claim_waits(&inner.home, token)
                            || match crate::held_moves::read(&inner.home, token) {
                                Ok(mark) => mark.is_some_and(|mark| mark.left.is_none()),
                                Err(_) => true,
                            }
                    });
                    let held = held.cloned().collect();
                    inner.slot().held.forget_later(held);
                }
                inner.note_sessions_for_snapshots(&engine, &pass.rows, now);
                drop(writing);
                inner.upload_conversations();
                if stamped {
                    if let Some(runner) = runner {
                        runner.wake();
                    }
                }
                inner.poke();
            });
        if spawned.is_err() {
            self.slot().held.finish(now, BTreeMap::new());
        }
    }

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

/// Whether `home` is one of the account's machines: in the listing, or
/// any machine while the machines were not listed.
fn known(machines: &Machines, home: &Id) -> bool {
    machines.clock.is_none() || machines.seen.contains_key(home)
}

/// How the session `one` is shown, and when a turn shown running is due
/// to read as cut off, by this machine's clock.
fn view(
    one: Elsewhere,
    labels: &std::collections::HashMap<Id, String>,
    machines: &Machines,
    now: u64,
) -> (ElsewhereView, Option<u64>) {
    let margin_ms = SEEN_MARGIN_SECS * 1000;
    // When the machine was last seen and the time now, both by the
    // account's clock when the listing has it, otherwise by this one's.
    let listed = machines.seen.get(&one.home).zip(machines.clock);
    let (seen, clock_now, offset) = match listed {
        Some((secs, (account, local))) => (
            Some(secs.saturating_mul(1000)),
            account.saturating_add(now.saturating_sub(local)),
            account as i128 - local as i128,
        ),
        None => (one.state_at, now, 0),
    };
    let since = seen.map(|seen| clock_now.saturating_sub(seen));
    let (turn, flip) = if !one.running {
        (TurnThere::Idle, None)
    } else if let Some(since) = since.filter(|since| *since < margin_ms) {
        (TurnThere::Running, Some(now + (margin_ms - since)))
    } else {
        (TurnThere::CutOff, None)
    };
    let here = |at: u64| (at as i128 - offset).max(0) as u64;
    let turn_at = match turn {
        TurnThere::CutOff => seen.map(here).or(one.state_at),
        _ => one.state_at,
    };
    let shown = ElsewhereView {
        machine_id: one.home.to_string(),
        machine: labels.get(&one.home).cloned(),
        token: one.token,
        project: one.project,
        title: one.title,
        harness: one.harness,
        harness_account: one.harness_account,
        conversation: one.conversation,
        started: one.started,
        last_turn: one.last_turn,
        turn,
        turn_at,
        work: one.work,
        work_at: one.work_at,
        worktree: one.worktree,
        snapshot: one.snapshot,
        snapshot_removed: one.snapshot_removed,
        work_since: one.work_since,
        notes: one.notes,
        copy: one.copy.map(|(head, at)| CopyView { head, at }),
    };
    (shown, flip)
}

/// The sessions, notes and checkouts of `rows` in projects that sync, as
/// the engine takes them. With `cached`, a checkout read within
/// [`FULL_READ_EVERY_MS`] whose git files did not move since is taken
/// from `read` instead of git; every checkout read is kept there.
pub(super) fn gather(
    engine: &Engine,
    home: &Path,
    rows: &[SessionRow],
    read: &mut BTreeMap<PathBuf, Read>,
    cached: bool,
    now: u64,
) -> (Vec<SessionHere>, Vec<(String, NotesHere)>, Vec<WorkHere>) {
    let mut projects: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut checkouts: BTreeMap<PathBuf, Option<WorkHere>> = BTreeMap::new();
    let store = Notes::existing(home).ok().flatten();
    let mut sessions = Vec::new();
    let mut notes = Vec::new();
    let chats = crate::chats::path(home);
    for row in rows {
        if Path::new(&row.project) == chats {
            continue;
        }
        let project_id = projects
            .entry(row.project.clone())
            .or_insert_with(|| {
                let identity = crate::project::identify(Path::new(&row.project)).ok()?;
                let id = engine.project_id(&identity).ok()?;
                engine.project_syncs(&id).ok()?.then_some(id)
            })
            .clone();
        let Some(project_id) = project_id else {
            continue;
        };
        let dir = PathBuf::from(row.cwd.as_deref().unwrap_or(&row.project));
        let checkout = crate::git::workdir(&dir).unwrap_or(dir);
        let checkout = dunce::canonicalize(&checkout).unwrap_or(checkout);
        let work = checkouts
            .entry(checkout.clone())
            .or_insert_with(|| {
                let state = read_work(&checkout, read, cached, now)?;
                let id = engine.work_id(&checkout.to_string_lossy()).ok()?;
                Some(WorkHere {
                    id,
                    project: project_id.clone(),
                    worktree: worktree_of(Path::new(&row.project), &checkout),
                    state,
                })
            })
            .as_ref()
            .map(|work| work.id.clone());
        sessions.push(SessionHere {
            token: row.token.clone(),
            project: project_id,
            title: row.title.clone(),
            harness: row.harness.clone(),
            conversation: row.conversation.clone(),
            harness_account: row.harness_account.clone(),
            started: row.started,
            last_turn: row.last_turn,
            running: row.running,
            work,
            starter: row.starter.clone(),
            detached: row.detached,
        });
        if let Some(listed) = store
            .as_ref()
            .and_then(|store| store.listed(&row.token).ok())
        {
            notes.push((row.token.clone(), notes_here(&listed)));
        }
    }
    let work = checkouts.into_values().flatten().collect();
    (sessions, notes, work)
}

/// How the work of `checkout` stands: from `read` when `cached` and it
/// still stands, otherwise from git, kept in `read`.
fn read_work(
    checkout: &Path,
    read: &mut BTreeMap<PathBuf, Read>,
    cached: bool,
    now: u64,
) -> Option<WorkState> {
    let fingerprint = work_state::fingerprint(checkout);
    if let Some(held) = read.get(checkout) {
        let stands = cached
            && fingerprint.is_some()
            && held.fingerprint == fingerprint
            && now.saturating_sub(held.at) < FULL_READ_EVERY_MS;
        if stands {
            return held.state.clone();
        }
    }
    let state = work_state::read(checkout);
    read.insert(
        checkout.to_path_buf(),
        Read {
            at: now,
            fingerprint,
            state: state.clone(),
        },
    );
    state
}

/// The checkout's path from the project's root, none when it is the
/// project's own folder. A checkout outside the project is named by its
/// folder's name.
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

fn notes_here(listed: &notes::Listed) -> NotesHere {
    NotesHere {
        brief: listed.brief.as_ref().map(|brief| BriefLine {
            text: brief.text.clone(),
            at: brief.at,
        }),
        notes: listed
            .notes
            .iter()
            .map(|note| NoteLine {
                id: note.id,
                title: note.title.clone(),
                summary: note.summary.clone(),
                at: note.at,
            })
            .collect(),
        items: listed
            .items
            .iter()
            .map(|item| ItemLine {
                id: item.id,
                text: item.text.clone(),
                at: item.at,
            })
            .collect(),
    }
}

/// The open items, brief and list of notes of another machine's session,
/// as the agent reads them at a restart. None when it kept none.
fn briefing_notes(held: &NotesHere) -> Option<String> {
    let listed = notes::Listed {
        items: held
            .items
            .iter()
            .map(|item| notes::Item {
                id: item.id,
                text: item.text.clone(),
                at: item.at,
                closed: None,
            })
            .collect(),
        brief: held.brief.as_ref().map(|brief| notes::Brief {
            text: brief.text.clone(),
            at: brief.at,
        }),
        notes: held
            .notes
            .iter()
            .map(|note| notes::Note {
                id: note.id,
                title: note.title.clone(),
                summary: note.summary.clone(),
                body: String::new(),
                at: note.at,
                replaces: None,
                replaced_by: None,
                reads: 0,
            })
            .collect(),
        more: 0,
    };
    notes::briefing_of(&listed)
}

#[cfg(test)]
#[path = "elsewhere_tests.rs"]
mod tests;
