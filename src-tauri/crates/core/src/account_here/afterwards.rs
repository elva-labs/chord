//! A session of this machine that went on on another machine: what this
//! machine does once it sees the move, once per move.
//!
//! The move is seen when a session the window holds has a record that
//! names another machine as its home and whose `moved` says it came from
//! here, however the record arrived: the change feed, the next sync or
//! waking. At once, the requests the conversation waited on the user for
//! are let go here and withdrawn from its sessions, since they went with
//! it (see the integrated module); one a running turn waits on is declined
//! to the agent, and the turn goes on. While a turn of it still runs here
//! nothing else is done; the turn finishes untouched, and what it did is
//! kept below once it ends.
//!
//! Then, once:
//!
//! 1. *Keep.* When the session's checkout holds work newer than what the
//!    other machine took (another branch tip, working tree or staged state
//!    than `moved` names, read as a work snapshot reads them), the checkout
//!    is kept on a local branch, `chord/kept/<branch>-<machine>-<time>`,
//!    without touching a file or moving a branch, and the branch's name is
//!    added to the checkout's `work` record's `kept`. The branch is never
//!    pushed and never removed.
//! 2. *Take.* When no other session of this machine ran in that checkout
//!    since the work was taken, the newer work is laid into it as
//!    continuing lays it: the work snapshot the new home published after
//!    the move, or else, when this checkout had newer work of its own, the
//!    work the other machine took, so that the two agree again. When
//!    another session did, or laying is refused (a rebase or a merge under
//!    way, another git holding the index), the tree stays as it is and
//!    taking the newer work is offered.
//!
//! Each move is written to the state folder as it is acted on, so a
//! restart part way neither acts twice nor forgets. A move whose laying was
//! under way when Chord stopped is not laid again by itself; taking the
//! newer work is offered for it instead, since its own work is kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::streams::{fetch_stream, FetchError};
use super::{Inner, SessionRow, Slot};
use crate::account_crypto::wire::Id;
use crate::account_sync::moving::{MovedAway, Took};
use crate::account_sync::Engine;
use crate::continue_work::{self, Destination, KeptName, Work, WorkError};
use crate::newer_keys::{self, EACH};
use crate::work_snapshot::{self, SnapshotLimits, SnapshotOutcome, DEFAULT_MAX_SNAPSHOT_BYTES};

/// The file in the state folder the moves acted on are written to.
const MOVED_FILE: &str = "moved-away.json";

/// What is said of a session the machine it went on on deleted.
const DELETED_THERE: &str = "That machine deleted the session from the account since, so nothing newer can be taken from there.";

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
    Keeping,
    /// The newer work is being laid in.
    Laying,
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
    /// The branch this checkout's work was kept on, or the two when its
    /// commits were kept apart and laying kept a file changed after.
    #[serde(default)]
    kept: Option<String>,
    /// The newer work was laid into this checkout.
    #[serde(default)]
    laid: bool,
    /// Taking the newer work is offered.
    #[serde(default)]
    offer: bool,
    /// Why it is offered rather than taken, in plain words.
    #[serde(default)]
    why: Option<String>,
    /// When this machine first saw the move, by its own clock.
    #[serde(default)]
    seen: Option<u64>,
    /// What was laid is work the new home published after the move,
    /// rather than what it took from here.
    #[serde(default)]
    laid_there: bool,
}

/// The moves acted on, and the looking for them.
#[derive(Debug, Default)]
pub(super) struct Moves {
    /// Read from the state folder.
    read: bool,
    entries: BTreeMap<String, Move>,
    /// When the sessions that moved away were last looked for.
    checked_at: Option<u64>,
    /// A worker acts on moves, or the newer work is being taken.
    working: bool,
    /// The checkouts that worker acts on, or the newer work is taken
    /// into. Set and cleared with `working`.
    acting: BTreeSet<PathBuf>,
    /// When the latest feed read whose moves were all acted on or set
    /// aside began, by the runner's clock. None until one has been, since
    /// the engine last changed.
    taken_in: Option<u64>,
}

impl Moves {
    /// Forgets what was taken in from the feed of an engine no longer used.
    pub(super) fn engine_changed(&mut self) {
        self.taken_in = None;
    }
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
                slot.moves.acting.clear();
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
    /// The newer work was laid into this checkout.
    pub laid: bool,
    /// What was laid is work the new home published after the move; else
    /// it is what that machine took from here.
    pub laid_there: bool,
    /// Taking the newer work is offered, and why.
    pub offer: bool,
    pub why: Option<String>,
    /// That machine deleted the session's record, so it can only be started
    /// here again on the user's word.
    pub deleted: bool,
}

/// The work to lay in.
enum Source {
    /// A work snapshot in the account, by stream and head, and whether the
    /// new home published it after the move.
    Snapshot {
        stream: Id,
        head: String,
        from_there: bool,
    },
    /// A branch tip, which this repository has.
    Tip(String),
}

impl super::AccountHere {
    /// Takes the newer work of this machine's session `token`, which went
    /// on on another machine, into its checkout, keeping what the checkout
    /// holds first. Offered when it was not taken by itself.
    pub fn take_newer_work(&self, token: &str) -> Result<MovedAwayView, String> {
        self.inner.take_newer_work(token)
    }

    /// Has the moves read from the state folder again.
    #[cfg(test)]
    pub(crate) fn reads_moves_again(&self) {
        self.inner.slot().moves.read = false;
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

    /// The checkouts of the sessions the window holds whose move is not
    /// done yet, by token. Found outside the lock, since finding a checkout
    /// runs git.
    pub(super) fn checkouts_moving(&self) -> BTreeMap<String, PathBuf> {
        let rows: Vec<SessionRow> = {
            let slot = self.moves();
            slot.held
                .rows
                .iter()
                .filter(|row| under_way(&slot, &row.token))
                .cloned()
                .collect()
        };
        rows.iter()
            .map(|row| (row.token.clone(), checkout_of(row)))
            .collect()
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
                    laid: entry.laid,
                    laid_there: entry.laid_there,
                    offer: entry.offer,
                    why: entry.why.clone(),
                    deleted: marks.iter().any(|m| m.deleted && &m.token == token),
                }
            })
            .collect()
    }

    /// Looks for sessions the window holds that went on on another machine,
    /// at most every [`MOVES_EVERY_MS`], and acts on each new move on a
    /// thread of its own.
    pub(super) fn act_on_moves_if_due(self: &Arc<Self>) {
        let now = self.time.now();
        let (engine, feed) = {
            let mut slot = self.moves();
            if slot.moves.working
                || slot.snapshots.deleting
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
            // Read before the mirror, so the moves read below hold every
            // record that feed read brought.
            let feed = slot.runner.as_ref().and_then(|runner| runner.last_synced());
            (engine, feed)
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
        let (todo, rows, stopped) = {
            let mut slot = self.moves();
            // Deleting superseded streams and acting on moves exclude each
            // other; this look is made again once deleting ends.
            if slot.snapshots.deleting {
                slot.moves.checked_at = None;
                return;
            }
            let rows = slot.held.rows.clone();
            let before = slot.moves.entries.clone();
            let entries = &mut slot.moves.entries;
            // A session continued here again, or closed here, is no longer
            // one that went on elsewhere. One the account stops listing
            // because its syncing was switched off stays as it was, and so
            // does one its mark says was deleted there.
            entries.retain(|token, _| {
                away.iter().any(|one| &one.token == token)
                    || (!home.contains(token)
                        && marks.iter().any(|m| m.deleted && &m.token == token))
                    || (!home.contains(token) && rows.iter().any(|row| &row.token == token))
            });
            // One moved back takes the requests its record carries again.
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
                        Ok(RequestSource::Record) => engine
                            .carried_asks(token)
                            .map_err(|e| e.to_string())
                            .and_then(|asks| crate::kept_asks::take_in(&path, conversation, &asks)),
                        Err(error) => Err(error.to_string()),
                    };
                    if restored.is_err() {
                        entries.insert(token.clone(), before[token].clone());
                    }
                }
            }
            let mut todo = Vec::new();
            let mut stopped = Vec::new();
            for one in &away {
                let Some(row) = rows.iter().find(|row| row.token == one.token) else {
                    continue;
                };
                let to = one.to.to_string();
                let held = entries
                    .get(&one.token)
                    .filter(|entry| entry.to == to && entry.at == one.at)
                    .cloned();
                match held.as_ref().map(|entry| entry.stage) {
                    Some(Stage::Done) => continue,
                    Some(Stage::Laying) => {
                        let mut entry = held.expect("held");
                        entry.stage = Stage::Done;
                        entry.offer = true;
                        // Laying keeps the checkout's work under the index
                        // lock and saves the branch's name only after it:
                        // a stop in between leaves the branch to be found.
                        entry.why = Some(if entry.kept.is_some() {
                            STOPPED_KEPT.into()
                        } else {
                            STOPPED_UNKEPT.into()
                        });
                        stopped.push((
                            one.token.clone(),
                            checkout_of(row),
                            one.project.clone(),
                            entry.seen.unwrap_or(entry.at),
                        ));
                        entries.insert(one.token.clone(), entry);
                        continue;
                    }
                    _ => {}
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
            if *entries != before {
                let entries = entries.clone();
                self.write_moves(&entries);
            }
            if !todo.is_empty() || !stopped.is_empty() {
                slot.moves.working = true;
            }
            if todo.is_empty() {
                took_in(&mut slot, &engine, feed);
            }
            (todo, rows, stopped)
        };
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
        if todo.is_empty() && stopped.is_empty() {
            return;
        }
        let mut guard = WorkingGuard::new(self);
        if !stopped.is_empty() {
            let here = self.machine_name();
            for (token, checkout, project, since) in stopped {
                let Some(name) = kept_since(&checkout, &here, since) else {
                    continue;
                };
                let Some(mut entry) = self.moves().moves.entries.get(&token).cloned() else {
                    continue;
                };
                if entry
                    .kept
                    .as_deref()
                    .is_some_and(|kept| kept.contains(&name))
                {
                    continue;
                }
                entry.kept = Some(also_kept(entry.kept.as_deref(), &name));
                entry.why = Some(STOPPED_KEPT.into());
                self.save_move(&token, entry);
                self.record_kept(&engine, &checkout, &project, &name);
            }
        }
        if todo.is_empty() {
            return;
        }
        // A snapshot of the checkout under way reads its files and replaces
        // the stream the move may lay from, so the move waits for it and is
        // acted on at a later look. The checkouts acted on are set aside in
        // the same lock, so no snapshot of them starts after this.
        let checkouts: Vec<(MovedAway, PathBuf)> = todo
            .into_iter()
            .filter_map(|one| {
                let row = rows.iter().find(|row| row.token == one.token)?;
                let checkout = checkout_of(row);
                Some((one, checkout))
            })
            .collect();
        let (todo, whole) = {
            let mut slot = self.slot();
            let found = checkouts.len();
            let todo: Vec<(MovedAway, PathBuf)> = checkouts
                .into_iter()
                .filter(|(_, checkout)| {
                    !slot
                        .snapshots
                        .checkouts
                        .get(checkout)
                        .is_some_and(|snap| snap.uploading)
                })
                .collect();
            slot.moves
                .acting
                .extend(todo.iter().map(|(_, checkout)| checkout.clone()));
            let whole = todo.len() == found;
            (todo, whole)
        };
        if todo.is_empty() {
            return;
        }
        #[cfg(test)]
        let refused = todo
            .iter()
            .any(|(_, checkout)| REFUSE_SPAWN.lock().unwrap().contains(checkout));
        #[cfg(not(test))]
        let refused = false;
        let todo: Vec<MovedAway> = todo.into_iter().map(|(one, _)| one).collect();
        let inner = Arc::clone(self);
        let spawned = if refused {
            Err(std::io::Error::other("refused for the test"))
        } else {
            std::thread::Builder::new()
                .name("account-moved-away".into())
                .spawn(move || {
                    let _working = WorkingGuard::new(&inner);
                    for one in todo {
                        inner.act_on_move(&engine, &one, &rows);
                    }
                    // Every move the feed read showed is handled, so the read
                    // is taken in while the moves are still reserved. A batch
                    // that left a move to a later look, or ended in a panic,
                    // takes in nothing.
                    if whole {
                        took_in(&mut inner.slot(), &engine, feed);
                    }
                })
                .map(|_| ())
        };
        if spawned.is_ok() {
            guard.disarm();
        }
    }

    /// Keeps the work of the checkout of the session `one` that is newer
    /// than what the other machine took, and takes the newer work when no
    /// other session here used that checkout since.
    fn act_on_move(&self, engine: &Engine, one: &MovedAway, rows: &[SessionRow]) {
        let Some(row) = rows.iter().find(|row| row.token == one.token) else {
            return;
        };
        #[cfg(test)]
        before_act(&checkout_of(row));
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
        let seen = *entry.seen.get_or_insert(now);
        self.save_move(&one.token, entry.clone());

        let checkout = checkout_of(row);
        let never = engine.project_never(&one.project).unwrap_or_default();
        let newer = newer_here(&checkout, one.took.as_ref(), &never);
        let here = self.machine_name();
        let kept_name = |branch: Option<&str>| continue_work::kept_name(branch, &here, now);

        let since = one.took.as_ref().and_then(|took| took.at).unwrap_or(seen);
        let others = rows.iter().any(|other| {
            other.token != one.token
                && checkout_of(other) == checkout
                && (other.running || other.last_turn.is_some_and(|at| at > since))
        });
        let to_lay = source(one, newer);
        // Laying keeps what the checkout holds under the index lock, so
        // nothing changed in the meantime is laid over unkept. A move that
        // did not go from here took nothing from this checkout to compare
        // with: its newer work is offered, never laid by itself.
        let lays = to_lay.is_some() && !others && one.ours;
        // Kept apart from laying only where laying keeps nothing of it: it
        // is not laid, or it is commits alone, which laying leaves on their
        // branch. A file changed after this is kept again by the lay, and
        // both branches are named.
        let commits_alone = lays && !continue_work::has_changes(&checkout).unwrap_or(true);
        if newer && (!lays || commits_alone) && entry.kept.is_none() {
            self.keep_apart(engine, &checkout, one, &mut entry, &kept_name);
        }

        match to_lay {
            None => {}
            Some(_) if others => {
                entry.offer = true;
                entry.why = Some(
                    "Another session here used this checkout since, so its files stay as they are."
                        .into(),
                );
            }
            Some(_) if !lays => entry.offer = true,
            Some(source) => {
                let there_now = matches!(
                    source,
                    Source::Snapshot {
                        from_there: true,
                        ..
                    }
                );
                entry.stage = Stage::Laying;
                self.save_move(&one.token, entry.clone());
                match self.lay_newer(engine, &checkout, one, source, &kept_name, newer) {
                    Ok(kept) => {
                        if let Some(name) = kept {
                            entry.kept = Some(also_kept(entry.kept.as_deref(), &name));
                            self.save_move(&one.token, entry.clone());
                            self.record_kept(engine, &checkout, &one.project, &name);
                        }
                        entry.laid = true;
                        entry.laid_there = there_now;
                    }
                    Err(why) => {
                        // Nothing was laid, so the checkout is as it was:
                        // its newer work is kept as when nothing is laid.
                        if newer && entry.kept.is_none() {
                            self.keep_apart(engine, &checkout, one, &mut entry, &kept_name);
                        }
                        entry.offer = true;
                        entry.why = Some(why);
                    }
                }
            }
        }
        entry.stage = Stage::Done;
        self.save_move(&one.token, entry);
    }

    /// Keeps what the checkout holds on a branch of its own, saving the
    /// name the moment it is made, so a restart does not make another.
    fn keep_apart(
        &self,
        engine: &Engine,
        checkout: &Path,
        one: &MovedAway,
        entry: &mut Move,
        kept_name: &KeptName<'_>,
    ) {
        match continue_work::keep(checkout, kept_name) {
            Ok(name) => {
                entry.kept = Some(name.clone());
                self.save_move(&one.token, entry.clone());
                self.record_kept(engine, checkout, &one.project, &name);
            }
            Err(error) => {
                entry.why = Some(format!("This checkout's work could not be kept: {error}."));
                self.save_move(&one.token, entry.clone());
            }
        }
    }

    /// Takes the newer work of the session `token` into its checkout, as
    /// its row offers: what the checkout holds now is kept first.
    pub(super) fn take_newer_work(&self, token: &str) -> Result<MovedAwayView, String> {
        let engine = self
            .slot()
            .engine
            .clone()
            .ok_or("This machine is not syncing with the account")?;
        let one = engine
            .moved_away()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|one| one.token == token)
            .ok_or("That session no longer goes on on another machine")?;
        let (row, mut entry) = {
            let mut slot = self.moves();
            if slot.moves.working {
                return Err("Chord is acting on it already. Try again shortly.".into());
            }
            let row = slot
                .held
                .rows
                .iter()
                .find(|row| row.token == token)
                .cloned()
                .ok_or("That session is not open here")?;
            let checkout = checkout_of(&row);
            if slot
                .held
                .rows
                .iter()
                .any(|other| other.running && checkout_of(other) == checkout)
            {
                return Err(
                    "A session here is working in this checkout. Take it once it stops.".into(),
                );
            }
            // A snapshot of the checkout under way replaces the stream the
            // newer work may be taken from.
            if slot
                .snapshots
                .checkouts
                .get(&checkout)
                .is_some_and(|snap| snap.uploading)
            {
                return Err(
                    "A snapshot of this checkout is being taken. Try again shortly.".into(),
                );
            }
            if slot.snapshots.deleting {
                return Err(
                    "Chord is clearing old copies from the account. Try again shortly.".into(),
                );
            }
            let entry = slot
                .moves
                .entries
                .get(token)
                .filter(|entry| entry.stage == Stage::Done && entry.offer)
                .cloned()
                .ok_or("Taking the newer work is not offered for it")?;
            slot.moves.working = true;
            slot.moves.acting.insert(checkout);
            (row, entry)
        };
        let working = WorkingGuard::new(self);
        let done = (|| {
            let checkout = checkout_of(&row);
            let source = source(&one, true).ok_or("There is no newer work to take")?;
            let there_now = matches!(
                source,
                Source::Snapshot {
                    from_there: true,
                    ..
                }
            );
            let now = self.time.now();
            let here = self.machine_name();
            let kept_name = |branch: Option<&str>| continue_work::kept_name(branch, &here, now);
            entry.stage = Stage::Laying;
            self.save_move(token, entry.clone());
            let laid = self.lay_newer(&engine, &checkout, &one, source, &kept_name, true);
            entry.stage = Stage::Done;
            match laid {
                Ok(kept) => {
                    if let Some(name) = kept {
                        self.record_kept(&engine, &checkout, &one.project, &name);
                        entry.kept = Some(name);
                    }
                    entry.laid = true;
                    entry.laid_there = there_now;
                    entry.offer = false;
                    entry.why = None;
                    Ok(())
                }
                Err(why) => {
                    entry.why = Some(why.clone());
                    Err(why)
                }
            }
        })();
        if entry.stage == Stage::Laying {
            entry.stage = Stage::Done;
        }
        self.save_move(token, entry);
        drop(working);
        done?;
        self.moved_away_views()
            .into_iter()
            .find(|view| view.token == token)
            .ok_or_else(|| "That session no longer goes on on another machine".into())
    }

    /// Adds the backup branch `name` to the checkout's `work` record.
    fn record_kept(&self, engine: &Engine, checkout: &Path, project: &str, name: &str) {
        let Ok(work_id) = engine.work_id(&checkout.to_string_lossy()) else {
            return;
        };
        let stamped = engine
            .add_work_kept(&work_id, project, name, self.time.now())
            .unwrap_or(false);
        if stamped {
            if let Some(runner) = self.slot().runner.clone() {
                runner.wake();
            }
        }
    }

    /// Lays the work of `source` into `checkout` as continuing lays it,
    /// keeping what the checkout holds first on the branch `kept` names when
    /// one is given. Answers the branch it was kept on, or why nothing was
    /// laid.
    fn lay_newer(
        &self,
        engine: &Engine,
        checkout: &Path,
        one: &MovedAway,
        source: Source,
        kept: &KeptName<'_>,
        newer: bool,
    ) -> Result<Option<String>, String> {
        let repo = crate::git::workdir(checkout)?;
        let tip = |head: &str| {
            continue_work::work_at(&repo, head).map_err(|e| match e {
                WorkError::Lacks => {
                    "This checkout lacks the commit the newer work is at. Fetch from the remote, then take it."
                        .to_string()
                }
                other => other.to_string(),
            })
        };
        let (work, branch) = match source {
            Source::Snapshot {
                stream,
                head,
                from_there,
            } => {
                let keys = engine.epoch_keys().map_err(|e| e.to_string())?;
                let fetched = fetch_stream(
                    engine.api(),
                    &keys,
                    &engine.account_id(),
                    &stream,
                    &head,
                    DEFAULT_MAX_SNAPSHOT_BYTES,
                    &|_, _| false,
                );
                let archives = match fetched {
                    Ok(archives) => archives,
                    Err(error) => {
                        // A snapshot of this checkout taken before the move
                        // was seen replaces the stream the other machine
                        // took. Its branch tip is still here, and what the
                        // checkout holds is kept before anything is laid, so
                        // the tip is laid in its place.
                        let took_head = one
                            .took
                            .as_ref()
                            .and_then(|took| took.head.as_deref())
                            .filter(|_| !from_there && matches!(error, FetchError::Gone))
                            .filter(|head| continue_work::has_commit(&repo, head));
                        let Some(head) = took_head else {
                            return Err(
                                "The newer work could not be fetched from the account.".into()
                            );
                        };
                        return self.lay_work(
                            checkout,
                            one,
                            tip(head)?,
                            branch_now(checkout),
                            kept,
                            newer,
                        );
                    }
                };
                let folder = std::env::temp_dir()
                    .join(format!("chord-moved-{}", uuid::Uuid::new_v4().simple()));
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                let bundle = folder.join("work.bundle");
                let taken = std::fs::write(&bundle, archives.concat())
                    .map_err(|e| e.to_string())
                    .and_then(|()| take_bundle(&repo, &bundle));
                let _ = std::fs::remove_dir_all(&folder);
                let work = taken?;
                let branch = one
                    .branch
                    .clone()
                    .filter(|_| one.there.is_some())
                    .or_else(|| branch_now(checkout));
                (work, branch)
            }
            Source::Tip(head) => (tip(&head)?, branch_now(checkout)),
        };
        self.lay_work(checkout, one, work, branch, kept, newer)
    }

    /// Lays `work` into `checkout` on `branch`, keeping what the checkout
    /// holds first. Answers the branch it was kept on, or why nothing was
    /// laid.
    fn lay_work(
        &self,
        checkout: &Path,
        one: &MovedAway,
        work: Work,
        branch: Option<String>,
        kept: &KeptName<'_>,
        newer: bool,
    ) -> Result<Option<String>, String> {
        let machine = self
            .slot()
            .labels
            .get(&one.to)
            .cloned()
            .unwrap_or_else(|| "elsewhere".into());
        let plan = continue_work::plan(
            checkout,
            Destination::Checkout,
            branch.as_deref(),
            work.head.as_deref(),
            &machine,
        )
        .map_err(|e| e.to_string())?;
        if let Some(what) = &plan.under_way {
            return Err(format!("This checkout is in the middle of {what}."));
        }
        #[cfg(test)]
        before_lay(checkout);
        // What the other machine took needs no keeping here, unless this
        // checkout's own newer work is on top of it.
        let taken = one
            .took
            .as_ref()
            .filter(|_| !newer)
            .map(|took| (took.tree.as_str(), took.staged.as_str()));
        let laid = continue_work::lay_unless_taken(checkout, &plan, &work, kept, taken)
            .map_err(|e| format!("{e}."))?;
        Ok(laid.kept)
    }
}

/// What a test does as a move of a session in a checkout begins, before
/// any stage of it is saved, by checkout.
#[cfg(test)]
pub(super) static BEFORE_ACT: std::sync::Mutex<
    BTreeMap<std::path::PathBuf, Arc<dyn Fn() + Send + Sync>>,
> = std::sync::Mutex::new(BTreeMap::new());

/// Checkouts whose move workers fail to start, as when the system refuses
/// a thread.
#[cfg(test)]
pub(super) static REFUSE_SPAWN: std::sync::Mutex<BTreeSet<std::path::PathBuf>> =
    std::sync::Mutex::new(BTreeSet::new());

#[cfg(test)]
fn before_act(checkout: &Path) {
    // Called with the hooks unlocked, since a hook may block or panic.
    let found = BEFORE_ACT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(dir, _)| dunce::canonicalize(dir).ok() == dunce::canonicalize(checkout).ok())
        .map(|(_, hook)| Arc::clone(hook));
    if let Some(hook) = found {
        hook();
    }
}

/// What a test does to a checkout just before the work is laid into it,
/// by checkout.
#[cfg(test)]
pub(super) static BEFORE_LAY: std::sync::Mutex<
    BTreeMap<std::path::PathBuf, Arc<dyn Fn() + Send + Sync>>,
> = std::sync::Mutex::new(BTreeMap::new());

#[cfg(test)]
fn before_lay(checkout: &Path) {
    // Called with the hooks unlocked, since a hook may block.
    let found = BEFORE_LAY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(dir, _)| dunce::canonicalize(dir).ok() == dunce::canonicalize(checkout).ok())
        .map(|(_, hook)| Arc::clone(hook));
    if let Some(hook) = found {
        hook();
    }
}

/// Whether the move of the session `token` is not done yet.
fn under_way(slot: &Slot, token: &str) -> bool {
    slot.moves
        .entries
        .get(token)
        .is_some_and(|entry| entry.stage != Stage::Done)
}

/// Whether a snapshot of `checkout` waits for a move: a snapshot replaces
/// the stream the checkout's work record names, which may be the work the
/// other machine took and the move lays back. It waits while a move of that
/// checkout is acted on or its newer work taken, and while the move of a
/// session the window holds in that checkout, by `moving`, is not done; a
/// session not in `moving` was held after it was found, so every checkout
/// waits for it. A move not done includes one whose turn still runs here,
/// so the whole of that turn holds back the checkout's snapshots, for the
/// other sessions in it too.
pub(super) fn snapshot_waits(
    slot: &Slot,
    moving: &BTreeMap<String, PathBuf>,
    checkout: &Path,
) -> bool {
    slot.moves.acting.contains(checkout)
        || slot
            .held
            .rows
            .iter()
            .filter(|row| under_way(slot, &row.token))
            .any(|row| moving.get(&row.token).is_none_or(|at| at == checkout))
}

/// Notes that every move the feed read begun at `feed` showed was acted
/// on or set aside, unless the engine changed meanwhile.
fn took_in(slot: &mut Slot, engine: &Arc<Engine>, feed: Option<u64>) {
    let same = slot
        .engine
        .as_ref()
        .is_some_and(|held| Arc::ptr_eq(held, engine));
    if let Some(feed) = feed.filter(|_| same) {
        slot.moves.taken_in = Some(slot.moves.taken_in.map_or(feed, |at| at.max(feed)));
    }
}

/// When the latest feed read began whose moves were all acted on or set
/// aside. A superseded work snapshot stream is deleted only after one that
/// began at or after its not-before time, so that a move of a session that
/// took it is seen before it goes.
pub(super) fn moves_taken_in(slot: &Slot) -> Option<u64> {
    slot.moves.taken_in
}

/// Whether deleting superseded streams waits for moves: while a move or
/// taking the newer work is reserved, and while the move of a session the
/// window holds is not done, its turn here included. Any of them may lay
/// back the stream the other machine took.
pub(super) fn deleting_waits(slot: &Slot) -> bool {
    slot.moves.working || slot.held.rows.iter().any(|row| under_way(slot, &row.token))
}

fn fresh(to: &str, at: u64) -> Move {
    Move {
        to: to.to_string(),
        at,
        stage: Stage::Keeping,
        kept: None,
        laid: false,
        offer: false,
        why: None,
        seen: None,
        laid_there: false,
    }
}

/// The checkout the session of `row` runs in.
fn checkout_of(row: &SessionRow) -> PathBuf {
    let dir = PathBuf::from(row.cwd.as_deref().unwrap_or(&row.project));
    let checkout = crate::git::workdir(&dir).unwrap_or(dir);
    dunce::canonicalize(&checkout).unwrap_or(checkout)
}

/// Why taking the newer work is offered after Chord stopped while it laid
/// it in, with a branch keeping this checkout's work and with none.
const STOPPED_KEPT: &str =
    "Chord stopped while it laid the newer work in. This checkout's own work is kept.";
const STOPPED_UNKEPT: &str =
    "Chord stopped while it laid the newer work in; it found no branch of this checkout's work.";

/// The branches kept, `name` after any kept before it.
fn also_kept(before: Option<&str>, name: &str) -> String {
    match before {
        Some(before) if before != name => format!("{before} and {name}"),
        _ => name.to_string(),
    }
}

/// The newest branch this machine made keeping the work of the checkout at
/// `dir` at `since` or later, by the time in its name.
fn kept_since(dir: &Path, machine: &str, since: u64) -> Option<String> {
    let prefix = continue_work::kept_prefix(Some(""), machine);
    let mark = prefix.strip_prefix("chord/kept/").unwrap_or(&prefix);
    let from = continue_work::kept_name(Some(""), machine, since);
    let from = from.strip_prefix(&prefix)?;
    let out = crate::git::command(dir)
        .args([
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/chord/kept/",
        ])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|name| {
            let at = name.rfind(mark)? + mark.len();
            let stamp = name.get(at..at + from.len())?;
            (stamp >= from).then(|| (stamp.to_string(), name.to_string()))
        })
        .max()
        .map(|(_, name)| name)
}

/// The branch the checkout at `dir` is on.
fn branch_now(dir: &Path) -> Option<String> {
    crate::work_state::read(dir).and_then(|state| state.branch)
}

/// The work of a bundle of a work snapshot, taken into the repository of
/// `repo`, which must hold the commits it is built on.
fn take_bundle(repo: &Path, bundle: &Path) -> Result<Work, String> {
    let heads = continue_work::bundle_heads(repo, bundle).map_err(|e| e.to_string())?;
    if !continue_work::bundle_fits(repo, bundle).map_err(|e| e.to_string())? {
        return Err(
            "This checkout lacks commits the newer work is built on. Fetch from the remote, then take it."
                .into(),
        );
    }
    continue_work::take_in(repo, bundle, &heads).map_err(|e| e.to_string())
}

/// The newer work to lay in for the session `one`: the work snapshot its
/// new home published after the move, or, when this checkout had newer
/// work of its own, the work the other machine took.
fn source(one: &MovedAway, newer_here: bool) -> Option<Source> {
    let published = one
        .there
        .as_ref()
        .filter(|snap| snap.at >= one.at)
        .and_then(|snap| {
            Some(Source::Snapshot {
                stream: snap.stream.as_deref()?.parse().ok()?,
                head: snap.head.clone()?,
                from_there: true,
            })
        });
    if published.is_some() || !newer_here || one.temporary {
        return published;
    }
    let took = one.took.as_ref()?;
    match (&took.stream, &took.stream_head) {
        (Some(stream), Some(head)) => Some(Source::Snapshot {
            stream: stream.parse().ok()?,
            head: head.clone(),
            from_there: false,
        }),
        _ => took.head.clone().map(Source::Tip),
    }
}

/// Whether the checkout at `dir` holds work newer than what the other
/// machine `took`: another branch tip, or another working tree or staged
/// state as a work snapshot reads them, with what a snapshot leaves out
/// left out. With nothing said of what was taken, any change or commit
/// not pushed reads as newer. A checkout that cannot be read reads as
/// newer, so that its work is kept.
fn newer_here(dir: &Path, took: Option<&Took>, never: &[String]) -> bool {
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
    match work_snapshot::build(dir, never, SnapshotLimits::default(), None) {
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

#[cfg(test)]
#[path = "afterwards_tests.rs"]
mod tests;
