//! Taking, bounding, scheduling and uploading work snapshots for checkouts
//! of projects that sync, and reading and managing the account's Sessions
//! storage.
//!
//! Snapshots are driven by four triggers:
//! - [`TURN_END_DELAY_MS`] (20 s) after a turn ends in a checkout, cancelled
//!   when a follow-up turn starts in that checkout before it fires;
//! - [`FILES_QUIET_MS`] (2 min) after the filesystem watcher last saw changes
//!   in a checkout;
//! - before the system sleeps, bypassing [`MIN_INTERVAL_MS`] and bounded by
//!   the sleep wait, with unfinished snapshots retried on wake;
//! - when Chord quits, bounded by the quit wait.
//!
//! Each snapshot uploads as a base on a fresh random stream id so a failed or
//! interrupted multi-segment upload never corrupts or deletes the previous
//! good snapshot. Once the `work` record points at the new stream, or at
//! none, the stream it named before is journaled in the persisted
//! pending-delete list with a not-before time
//! [`SUPERSEDED_KEPT_MS`](crate::account_sync::sessions::SUPERSEDED_KEPT_MS) ahead,
//! counted from when the new record is published, since another machine
//! that continued a session may still fetch it. The pending-delete pass
//! deletes such a stream once its time has come and a feed read begun after
//! it has had its moves acted on, never while a move or taking the newer
//! work is reserved (the two exclude each other through the fetch and the
//! delete), and never one a `work` record names. Aborted streams wait for
//! none of this.
//! Failed deletes (of superseded or aborted streams) stay in the list,
//! retried with the same exponential backoff ladder (`1, 2, 4, 8, 15`
//! minutes with jitter). Permanent skips (not a git checkout, project
//! stopped syncing) are not retried until something changes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::streams::{
    jittered_ms, random_id, rate_limit_wait_ms, upload_base, UploadBaseError, BACKOFF_MS,
};
use super::{AccountHere, Inner};
use crate::account_api::{self, Api};
use crate::account_crypto::wire::{AccountSettings, EvictTranscripts, Id};
use crate::account_sync::{Engine, Time};
use crate::work_snapshot::{
    self, BuildError, BuiltSnapshot, SnapshotKey, SnapshotLimits, SnapshotOutcome, WorkSnapshot,
};

/// Delay after a turn ends before snapshotting, in milliseconds.
pub const TURN_END_DELAY_MS: u64 = 20_000;

/// Quiet time after file changes stop before snapshotting, in milliseconds.
pub const FILES_QUIET_MS: u64 = 2 * 60_000;

/// Minimum interval between snapshots of one checkout (except before sleep),
/// in milliseconds.
pub const MIN_INTERVAL_MS: u64 = 60_000;

/// Minimum interval between background storage summary refreshes, in ms.
const STORAGE_REFRESH_MIN_MS: u64 = 60_000;

/// Maximum pages of `/v1/transcripts` read when loading the full stream list.
const MAX_TRANSCRIPT_PAGES: usize = 200;

/// One cloud copy (conversation or work snapshot) counted toward storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredStreamView {
    pub id: String,
    pub bytes: u64,
    /// Seconds since the Unix epoch when it was last uploaded.
    pub last_upload: u64,
    /// Seconds since the Unix epoch when it was removed, if evicted.
    pub removed_at: Option<u64>,
}

/// The account's Sessions storage: conversations and work snapshots together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageView {
    /// Bytes of committed ciphertext currently stored.
    pub used_bytes: u64,
    /// The account's storage limit in bytes.
    pub limit_bytes: u64,
    /// Retention setting in days, or none for "Until space runs out".
    pub retention_days: Option<u32>,
    /// Live and recently removed streams, populated when the full list was
    /// fetched (for "Free space now" or full-storage recent evictions).
    pub streams: Vec<StoredStreamView>,
}

/// Per-checkout snapshot scheduling and upload state.
#[derive(Debug, Clone, Default)]
pub(super) struct CheckoutSnap {
    pub project_path: PathBuf,
    pub project_id: String,
    pub work_id: String,
    pub worktree: Option<String>,
    /// Whether any session in this checkout has run since the last snapshot.
    pub ran_since_snapshot: bool,
    /// Number of sessions currently mid-turn in this checkout.
    pub running_count: usize,
    /// Trigger 1 deadline (turn end + 20 s).
    pub turn_end_due: Option<u64>,
    /// Trigger 2 deadline (last file change + 2 min).
    pub quiet_due: Option<u64>,
    /// When a snapshot was last attempted or uploaded for this checkout.
    pub last_taken_at: Option<u64>,
    /// Do not upload before this time after a transient failure or `429`.
    pub retry_after: Option<u64>,
    /// Consecutive transient failures, used to index [`BACKOFF_MS`].
    pub consecutive_failures: u32,
    /// Checkout is permanently skipped (not a repo or project stopped syncing)
    /// until filesystem or session state changes.
    pub permanent_skip: bool,
    /// A worker thread is currently building or uploading this checkout.
    pub uploading: bool,
    /// Whether this checkout has a live snapshot in the account.
    pub has_snapshot: bool,
    /// Whether `since` has been stamped after the current snapshot.
    pub since_written: bool,
    /// Pending `since` timestamp to stamp onto the `work` record.
    pub pending_since: Option<u64>,
    /// Key of the last uploaded, too-large, or held-back snapshot, for dedup.
    pub last_key: Option<SnapshotKey>,
    /// Transcript stream id currently referenced by this checkout's `work` record.
    pub stream: Option<Id>,
    /// Snapshot did not finish before sleep; take immediately on wake.
    pub pending_on_wake: bool,
}

impl CheckoutSnap {
    /// Earliest time a scheduled snapshot may run for this checkout, honouring
    /// the 1-minute throttle, backoff and active upload lock. None when nothing
    /// is due.
    pub(super) fn next_due(&self) -> Option<u64> {
        if !self.ran_since_snapshot || self.permanent_skip || self.uploading {
            return None;
        }
        let trigger = match (self.turn_end_due, self.quiet_due) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
        .or(self.retry_after)?;
        let throttled = self
            .last_taken_at
            .map(|at| at.saturating_add(MIN_INTERVAL_MS))
            .map_or(trigger, |at| trigger.max(at));
        Some(
            self.retry_after
                .map_or(throttled, |after| throttled.max(after)),
        )
    }
}

/// Snapshot scheduling state held in [`super::Slot`].
#[derive(Debug, Clone, Default)]
pub(super) struct Snapshots {
    pub checkouts: BTreeMap<PathBuf, CheckoutSnap>,
    /// Previous `running` and `last_turn` per session token to detect turns.
    pub seen_sessions: BTreeMap<String, (bool, Option<u64>)>,
    /// A periodic snapshot worker thread is currently running.
    pub working: bool,
    /// Configurable snapshot bounds (overridable in tests).
    pub limits: SnapshotLimits,
    /// Last `engine.storage_changes()` observed by the watcher.
    pub storage_seen: u64,
    /// Last time storage was refreshed (ms), for 1-minute debouncing.
    pub storage_refreshed_at: Option<u64>,
    /// A background storage refresh is currently running.
    pub refreshing_storage: bool,
    /// Do not retry persisted pending stream deletes before this time (ms).
    pub delete_retry_after: Option<u64>,
    /// Consecutive failures while draining persisted pending stream deletes.
    pub delete_failures: u32,
    /// A worker is deleting pending streams. Reserved under the slot lock
    /// and exclusive with acting on moves and taking the newer work, so no
    /// stream is deleted while one of them may fetch it.
    pub deleting: bool,
}

/// One resolved checkout handed to the snapshot uploader.
#[derive(Debug, Clone)]
pub(super) struct SnapJob {
    pub(super) checkout: PathBuf,
    pub(super) project_id: String,
    pub(super) work_id: String,
    pub(super) worktree: Option<String>,
    pub(super) last_key: Option<SnapshotKey>,
}

/// Outcome of running one `SnapJob`, applied back to [`Snapshots`].
pub(super) enum JobDone {
    Unchanged {
        at: u64,
    },
    Cleared {
        at: u64,
        stamped: bool,
    },
    Uploaded {
        at: u64,
        key: SnapshotKey,
        stream: Id,
        stamped: bool,
    },
    TooLarge {
        at: u64,
        key: SnapshotKey,
        stamped: bool,
    },
    HeldBack {
        at: u64,
        key: SnapshotKey,
        stamped: bool,
    },
    RateLimited {
        at: u64,
        until: u64,
        pending_delete: Option<Id>,
    },
    Transient {
        at: u64,
        pending_delete: Option<Id>,
    },
    Permanent {
        at: u64,
    },
}

/// Ends a periodic snapshot worker's hold on the scheduler when it ends, a
/// panic included, while the slot is of the generation the worker began in,
/// so a worker of an account since left does not free a newer one's.
struct WorkerGuard<'a> {
    inner: &'a Inner,
    generation: u64,
}

impl Drop for WorkerGuard<'_> {
    fn drop(&mut self) {
        {
            let mut slot = self.inner.slot();
            if slot.generation == self.generation {
                slot.snapshots.working = false;
            }
        }
        self.inner.poke();
    }
}

/// Ends a snapshot pass's hold on the scheduler when the pass returns
/// before it hands the hold to a worker, while the slot is of the
/// generation the pass began in.
struct PlanningGuard<'a> {
    inner: &'a Inner,
    generation: u64,
    handed_on: bool,
}

impl Drop for PlanningGuard<'_> {
    fn drop(&mut self) {
        if self.handed_on {
            return;
        }
        let mut slot = self.inner.slot();
        if slot.generation == self.generation {
            slot.snapshots.working = false;
        }
    }
}

/// The checkouts a worker was handed and has not begun uploading. A panic
/// frees their upload flags, while the slot is of the generation the worker
/// began in; each one begun is freed by its own [`UploadLockGuard`].
struct QueuedGuard<'a> {
    inner: &'a Inner,
    generation: u64,
    checkouts: Vec<PathBuf>,
}

impl Drop for QueuedGuard<'_> {
    fn drop(&mut self) {
        if !std::thread::panicking() || self.checkouts.is_empty() {
            return;
        }
        let mut slot = self.inner.slot();
        if slot.generation != self.generation {
            return;
        }
        for checkout in &self.checkouts {
            if let Some(entry) = slot.snapshots.checkouts.get_mut(checkout) {
                entry.uploading = false;
            }
        }
    }
}

/// Ends the reservation for deleting pending streams when the deletes end,
/// a panic included, and wakes the moves waiting for it, while the slot is
/// of the generation the worker began in.
struct DeletingGuard<'a>(&'a Inner, u64);

impl Drop for DeletingGuard<'_> {
    fn drop(&mut self) {
        let held = {
            let mut slot = self.0.slot();
            slot.generation == self.1 && std::mem::take(&mut slot.snapshots.deleting)
        };
        if held {
            self.0.poke();
        }
    }
}

/// Clears `uploading` on a checkout and wakes waiters if a worker panics,
/// while the slot is of the generation the upload was reserved in.
struct UploadLockGuard<'a> {
    inner: &'a Inner,
    generation: u64,
    checkout: PathBuf,
    armed: bool,
}

impl<'a> UploadLockGuard<'a> {
    fn new(inner: &'a Inner, generation: u64, checkout: PathBuf) -> Self {
        Self {
            inner,
            generation,
            checkout,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for UploadLockGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            {
                let mut slot = self.inner.slot();
                if slot.generation != self.generation {
                    return;
                }
                if let Some(entry) = slot.snapshots.checkouts.get_mut(&self.checkout) {
                    entry.uploading = false;
                }
            }
            self.inner.poke();
        }
    }
}

impl AccountHere {
    /// The filesystem watcher saw changes in `root`. Starts or resets the
    /// 2-minute quiet timer for that checkout and stamps `since` once if a
    /// snapshot has already been taken.
    pub fn tree_moved(&self, root: &Path) {
        let now = self.inner.time.now();
        let canonical = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut poked = false;
        {
            let mut slot = self.inner.slot();
            if let Some(entry) = slot.snapshots.checkouts.get_mut(&canonical) {
                entry.quiet_due = Some(now.saturating_add(FILES_QUIET_MS));
                entry.permanent_skip = false;
                if entry.has_snapshot && !entry.since_written && entry.pending_since.is_none() {
                    entry.pending_since = Some(now);
                }
                poked = true;
            }
        }
        if poked {
            self.inner.poke();
        }
    }

    /// Reads the account's Sessions storage usage, limits, retention setting
    /// and full stream list, caches it for the overview, and returns it.
    pub fn storage(&self) -> Result<StorageView, String> {
        self.storage_view(true)
    }

    /// Reads the account's Sessions storage. When `include_streams` is false,
    /// only `GET /v1/account` is called unless storage is full (in which case
    /// recent evictions are fetched too); when true (for "Free space now"),
    /// the full stream list is fetched.
    pub fn storage_view(&self, include_streams: bool) -> Result<StorageView, String> {
        if include_streams {
            self.inner.refresh_storage_full()
        } else {
            let summary = self.inner.refresh_storage_summary()?;
            if summary.limit_bytes > 0 && summary.used_bytes >= summary.limit_bytes {
                self.inner.refresh_storage_full()
            } else {
                Ok(summary)
            }
        }
    }

    /// Updates how long cloud copies (conversations and work snapshots) stay
    /// in the account: `None` keeps them until space runs out.
    pub fn set_storage_retention(&self, days: Option<u32>) -> Result<StorageView, String> {
        let api = self.inner.wiring()?.api()?;
        api.put_account_settings(&AccountSettings {
            transcript_retention_days: days,
        })
        .map_err(|error| error.to_string())?;
        self.inner.refresh_storage_summary()
    }

    /// Removes cloud copies last uploaded before `older_than` (seconds since
    /// the Unix epoch) and returns the updated storage view.
    pub fn evict_storage(&self, older_than: u64) -> Result<StorageView, String> {
        let api = self.inner.wiring()?.api()?;
        let evicted = api
            .evict_transcripts(&EvictTranscripts { older_than })
            .map_err(|error| error.to_string())?;
        if let Some(engine) = self.inner.slot().engine.clone() {
            let _ = engine.set_removed_streams(&evicted.evicted, &[]);
        }
        self.inner.refresh_storage_full()
    }

    /// Updates the per-project `never` patterns for `identity`.
    pub fn set_project_never(
        &self,
        identity: &crate::project::ProjectIdentity,
        never: &[String],
    ) -> Result<super::Overview, String> {
        self.inner
            .with_engine(|engine, now| engine.set_project_never(identity, never, now).map(|_| ()))
    }

    #[cfg(test)]
    pub(crate) fn set_snapshot_limits(&self, limits: SnapshotLimits) {
        self.inner.slot().snapshots.limits = limits;
    }

    #[cfg(test)]
    pub(crate) fn run_snapshots_now(&self) {
        self.inner.run_snapshots_if_due();
    }

    #[cfg(test)]
    pub(crate) fn snapshot_uploading(&self, checkout: &Path) -> bool {
        let canonical = dunce::canonicalize(checkout).unwrap_or_else(|_| checkout.to_path_buf());
        self.inner
            .slot()
            .snapshots
            .checkouts
            .get(&canonical)
            .is_some_and(|e| e.uploading)
    }

    /// No snapshot worker is running and no checkout is being uploaded, so the
    /// next `run_snapshots_now` is not skipped as already working.
    #[cfg(test)]
    pub(crate) fn snapshots_idle(&self) -> bool {
        let slot = self.inner.slot();
        !slot.snapshots.working && slot.snapshots.checkouts.values().all(|e| !e.uploading)
    }
}

impl Inner {
    /// Updates per-checkout snapshot triggers from the latest session rows
    /// gathered for synced projects. Called from `elsewhere` after resolving
    /// each session's project and checkout.
    pub(super) fn note_sessions_for_snapshots(
        &self,
        engine: &Engine,
        rows: &[super::SessionRow],
        now: u64,
    ) {
        struct SeenCheckout {
            project_path: PathBuf,
            project_id: String,
            work_id: String,
            worktree: Option<String>,
            running_count: usize,
            ran: bool,
            turn_ended: bool,
        }

        let mut projects: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut by_checkout: BTreeMap<PathBuf, SeenCheckout> = BTreeMap::new();

        let prev_seen = self.slot().snapshots.seen_sessions.clone();
        let mut next_seen = BTreeMap::new();

        for row in rows {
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
            let Ok(work_id) = engine.work_id(&checkout.to_string_lossy()) else {
                continue;
            };
            let worktree = super::elsewhere::worktree_of(Path::new(&row.project), &checkout);
            let (was_running, prev_turn) = prev_seen
                .get(&row.token)
                .copied()
                .unwrap_or((false, row.last_turn));
            next_seen.insert(row.token.clone(), (row.running, row.last_turn));

            let turn_advanced = match (prev_turn, row.last_turn) {
                (Some(before), Some(after)) => after > before,
                (None, Some(_)) => true,
                _ => false,
            };
            let turn_ended = (was_running && !row.running) || (!row.running && turn_advanced);
            let ran = row.running || turn_ended;

            let entry = by_checkout.entry(checkout).or_insert_with(|| SeenCheckout {
                project_path: PathBuf::from(&row.project),
                project_id,
                work_id,
                worktree,
                running_count: 0,
                ran: false,
                turn_ended: false,
            });
            if row.running {
                entry.running_count += 1;
            }
            entry.ran |= ran;
            entry.turn_ended |= turn_ended;
        }

        let mut slot = self.slot();
        slot.snapshots.seen_sessions = next_seen;

        for (checkout, seen) in by_checkout {
            let SeenCheckout {
                project_path,
                project_id,
                work_id,
                worktree,
                running_count,
                ran,
                turn_ended,
            } = seen;
            let hydrated = !slot.snapshots.checkouts.contains_key(&checkout);
            let entry = slot.snapshots.checkouts.entry(checkout).or_default();
            let project_changed = entry.project_id != project_id;
            entry.project_path = project_path;
            entry.project_id = project_id;
            entry.work_id = work_id.clone();
            entry.worktree = worktree;
            entry.running_count = running_count;

            if hydrated {
                if let Ok((Some(snap), since)) = engine.work_snapshot_state(&work_id) {
                    entry.has_snapshot = !snap.too_large && snap.stream.is_some();
                    entry.since_written = since.is_some();
                    entry.stream = snap.stream.as_deref().and_then(|s| s.parse::<Id>().ok());
                }
            }

            if project_changed || turn_ended {
                entry.permanent_skip = false;
            }
            if ran {
                entry.ran_since_snapshot = true;
            }
            if running_count > 0 {
                // A follow-up turn started: cancel the 20 s turn-end timer so
                // it shares one snapshot with the follow-up turn.
                entry.turn_end_due = None;
            } else if turn_ended {
                entry.turn_end_due = Some(now.saturating_add(TURN_END_DELAY_MS));
            }
        }
    }

    pub(super) fn delete_before_sign_out(&self) {
        let Some(engine) = self.slot().engine.clone() else {
            return;
        };
        let now = self.time.now();
        let (done, wait) = std::sync::mpsc::channel();
        let limit = std::time::Duration::from_secs(2);
        let deadline = std::time::Instant::now() + limit;
        // Leave the journal intact for another sign-in if the server is slow.
        // No feed watermark means streams in their grace period stay protected.
        let _ = std::thread::Builder::new()
            .name("account-cleanup".into())
            .spawn(move || {
                for id in engine.pending_delete_streams().unwrap_or_default() {
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                    let Ok(Some(_lease)) = engine.claim_delete_on_sign_out(id, now) else {
                        continue;
                    };
                    if delete_stream_checked(engine.api(), &id).is_ok() {
                        let _ = engine.remove_pending_delete_streams(&[id]);
                    }
                }
                let _ = done.send(());
            });
        let _ = wait.recv_timeout(limit);
    }

    /// Runs any due snapshot work (stamping `since`, deleting forgotten and
    /// pending-delete snapshot streams, and taking due snapshots) on a
    /// background thread.
    ///
    /// The pass holds the scheduler from its first look at the slot, so
    /// the stripes it probes while planning are probed by no other pass,
    /// and whoever holds the scheduler holds every probe off.
    pub(super) fn run_snapshots_if_due(self: &Arc<Self>) {
        let now = self.time.now();
        let (engine, fed, mut planning) = {
            let mut slot = self.slot();
            if slot.snapshots.working {
                return;
            }
            let Some(engine) = slot.engine.clone() else {
                return;
            };
            slot.snapshots.working = true;
            let planning = PlanningGuard {
                inner: self,
                generation: slot.generation,
                handed_on: false,
            };
            (engine, super::afterwards::moves_taken_in(&slot), planning)
        };
        let Ok(mut tasks) = engine.stream_tasks(now, fed) else {
            return;
        };
        if !tasks.sessions_on && tasks.pending_deletes.is_empty() {
            return;
        }
        let moving = self.checkouts_moving();
        let (generation, runner, limits, since_jobs, snap_jobs) = {
            let mut slot = self.slot();
            if slot.generation != planning.generation
                || !slot
                    .engine
                    .as_ref()
                    .is_some_and(|e| Arc::ptr_eq(e, &engine))
            {
                return;
            }
            if super::afterwards::deleting_waits(&slot) {
                tasks.pending_deletes.clear();
            }
            slot.snapshots.delete_retry_after = tasks.delete_retry.0;
            slot.snapshots.delete_failures = tasks.delete_retry.1;
            let mut since_jobs: Vec<(PathBuf, String, u64)> = Vec::new();
            let mut snap_jobs: Vec<SnapJob> = Vec::new();
            let waiting: Vec<PathBuf> = slot
                .snapshots
                .checkouts
                .keys()
                .filter(|checkout| super::afterwards::snapshot_waits(&slot, &moving, checkout))
                .cloned()
                .collect();
            for (checkout, entry) in slot
                .snapshots
                .checkouts
                .iter_mut()
                .filter(|_| tasks.sessions_on)
            {
                if let Some(since_at) = entry.pending_since.take() {
                    since_jobs.push((checkout.clone(), entry.work_id.clone(), since_at));
                }
                if entry.next_due().is_some_and(|at| now >= at) && !waiting.contains(checkout) {
                    entry.uploading = true;
                    snap_jobs.push(SnapJob {
                        checkout: checkout.clone(),
                        project_id: entry.project_id.clone(),
                        work_id: entry.work_id.clone(),
                        worktree: entry.worktree.clone(),
                        last_key: entry.last_key.clone(),
                    });
                }
            }
            if since_jobs.is_empty() && tasks.pending_deletes.is_empty() && snap_jobs.is_empty() {
                return;
            }
            slot.snapshots.deleting = !tasks.pending_deletes.is_empty();
            (
                slot.generation,
                slot.runner.clone(),
                slot.snapshots.limits,
                since_jobs,
                snap_jobs,
            )
        };
        // The worker's own guard, or the failed spawn below, ends the hold.
        planning.handed_on = true;

        let reserved: Vec<PathBuf> = snap_jobs.iter().map(|job| job.checkout.clone()).collect();
        let inner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("account-snapshots".into())
            .spawn(move || {
                let run = || {
                    let _worker = WorkerGuard {
                        inner: &inner,
                        generation,
                    };
                    inner.execute_snapshot_jobs(
                        (&engine, generation),
                        runner.as_ref(),
                        limits,
                        since_jobs,
                        (tasks.pending_deletes, fed),
                        snap_jobs,
                    )
                };
                #[cfg(test)]
                around_execute(&engine, run);
                #[cfg(not(test))]
                run();
            });
        if spawned.is_err() {
            let mut slot = self.slot();
            if slot.generation == generation {
                slot.snapshots.working = false;
                slot.snapshots.deleting = false;
                for checkout in &reserved {
                    if let Some(entry) = slot.snapshots.checkouts.get_mut(checkout) {
                        entry.uploading = false;
                    }
                }
            }
        }
    }

    /// Runs pending snapshots synchronously within `budget` (used by sleep and
    /// quit triggers). `bypass_throttle` is true before sleep and false on
    /// quit. Checkouts already being uploaded by the periodic worker are not
    /// duplicated; instead this call waits on them within `budget`.
    pub(super) fn flush_snapshots_within(
        self: &Arc<Self>,
        budget: Duration,
        bypass_throttle: bool,
        mark_on_wake: bool,
    ) -> bool {
        let deadline = Instant::now() + budget;
        let now = self.time.now();
        // Catch up any recently reported session rows that had not settled yet.
        let (engine_opt, held_rows) = {
            let slot = self.slot();
            (slot.engine.clone(), slot.held.rows.clone())
        };
        if let Some(engine) = engine_opt {
            if !held_rows.is_empty() {
                self.note_sessions_for_snapshots(&engine, &held_rows, now);
            }
        }
        let moving = self.checkouts_moving();
        let (engine, generation, limits, jobs, wait_checkouts) = {
            let mut slot = self.slot();
            let Some(engine) = slot.engine.clone() else {
                return true;
            };
            let sessions_on = engine
                .switched_on(crate::account_sync::kinds::Part::Sessions)
                .unwrap_or(false);
            if !sessions_on {
                return true;
            }
            let mut jobs = Vec::new();
            let mut wait_checkouts = Vec::new();
            let waiting: Vec<PathBuf> = slot
                .snapshots
                .checkouts
                .keys()
                .filter(|checkout| super::afterwards::snapshot_waits(&slot, &moving, checkout))
                .cloned()
                .collect();
            for (checkout, entry) in slot.snapshots.checkouts.iter_mut() {
                if entry.uploading {
                    if mark_on_wake {
                        entry.pending_on_wake = true;
                    }
                    wait_checkouts.push(checkout.clone());
                    continue;
                }
                if waiting.contains(checkout) {
                    if mark_on_wake && entry.ran_since_snapshot {
                        entry.pending_on_wake = true;
                    }
                    continue;
                }
                if !entry.ran_since_snapshot || entry.permanent_skip {
                    continue;
                }
                if entry.retry_after.is_some_and(|after| now < after) {
                    continue;
                }
                if !bypass_throttle
                    && entry
                        .last_taken_at
                        .is_some_and(|at| now.saturating_sub(at) < MIN_INTERVAL_MS)
                {
                    continue;
                }
                entry.uploading = true;
                if mark_on_wake {
                    entry.pending_on_wake = true;
                }
                wait_checkouts.push(checkout.clone());
                jobs.push(SnapJob {
                    checkout: checkout.clone(),
                    project_id: entry.project_id.clone(),
                    work_id: entry.work_id.clone(),
                    worktree: entry.worktree.clone(),
                    last_key: entry.last_key.clone(),
                });
            }
            if wait_checkouts.is_empty() {
                return true;
            }
            (
                engine,
                slot.generation,
                slot.snapshots.limits,
                jobs,
                wait_checkouts,
            )
        };

        let flush_done = Arc::new(AtomicBool::new(jobs.is_empty()));
        if !jobs.is_empty() {
            // The uploads this flush reserved; the others it waits on belong
            // to the worker already uploading them.
            let reserved: Vec<PathBuf> = jobs.iter().map(|job| job.checkout.clone()).collect();
            let inner = Arc::clone(self);
            let done_flag = Arc::clone(&flush_done);
            #[cfg(test)]
            let refused = REFUSE_FLUSH_SPAWN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&(Arc::as_ptr(&engine) as usize));
            #[cfg(not(test))]
            let refused = false;
            let builder = std::thread::Builder::new().name("account-snapshots-flush".into());
            let spawned = if refused {
                Err(std::io::Error::other("refused for the test"))
            } else {
                builder
                    .spawn(move || {
                        let mut any_stamped = false;
                        for job in jobs {
                            let mut guard =
                                UploadLockGuard::new(&inner, generation, job.checkout.clone());
                            let outcome = run_one_job(&engine, &job, limits, &*inner.time);
                            if matches!(
                                outcome,
                                JobDone::Cleared { stamped: true, .. }
                                    | JobDone::Uploaded { stamped: true, .. }
                                    | JobDone::TooLarge { stamped: true, .. }
                                    | JobDone::HeldBack { stamped: true, .. }
                            ) {
                                any_stamped = true;
                            }
                            inner.apply_job_done(generation, &job.checkout, outcome);
                            guard.disarm();
                            inner.poke();
                        }
                        if any_stamped {
                            let _ = engine.flush(inner.time.now(), true);
                        }
                        done_flag.store(true, Ordering::Release);
                        inner.poke();
                    })
                    .map(|_| ())
            };
            if spawned.is_err() {
                let mut slot = self.slot();
                if slot.generation != generation {
                    return false;
                }
                for path in &reserved {
                    if let Some(entry) = slot.snapshots.checkouts.get_mut(path) {
                        entry.uploading = false;
                    }
                }
                return false;
            }
        }

        let mut slot = self.slot();
        loop {
            let all_clear = flush_done.load(Ordering::Acquire)
                && wait_checkouts.iter().all(|path| {
                    slot.snapshots
                        .checkouts
                        .get(path)
                        .is_none_or(|e| !e.uploading)
                });
            if all_clear {
                return true;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            if remaining.is_zero() {
                return false;
            }
            let (next_slot, _) = self
                .poked
                .wait_timeout(slot, remaining)
                .unwrap_or_else(|e| e.into_inner());
            slot = next_slot;
        }
    }

    /// Re-schedules any snapshot that could not finish before sleep.
    pub(super) fn resume_snapshots_on_wake(&self) {
        let now = self.time.now();
        let mut any = false;
        {
            let mut slot = self.slot();
            for entry in slot.snapshots.checkouts.values_mut() {
                if entry.pending_on_wake {
                    entry.pending_on_wake = false;
                    if entry.ran_since_snapshot && !entry.permanent_skip {
                        entry.turn_end_due = Some(now);
                        any = true;
                    }
                }
            }
        }
        if any {
            self.poke();
        }
    }

    /// Refreshes cached storage usage in the background when the feed saw a
    /// `transcript` or `account` change and storage was already loaded,
    /// debounced to at most once per [`STORAGE_REFRESH_MIN_MS`]. Uses
    /// `GET /v1/account` only, without walking `/v1/transcripts` pages.
    pub(super) fn refresh_storage_if_moved(self: &Arc<Self>) {
        let now = self.time.now();
        let should = {
            let mut slot = self.slot();
            let Some(engine) = slot.engine.as_ref() else {
                return;
            };
            let changes = engine.storage_changes();
            if slot.storage.is_none()
                || slot.snapshots.refreshing_storage
                || changes == slot.snapshots.storage_seen
            {
                return;
            }
            if slot
                .snapshots
                .storage_refreshed_at
                .is_some_and(|at| now.saturating_sub(at) < STORAGE_REFRESH_MIN_MS)
            {
                return;
            }
            slot.snapshots.storage_seen = changes;
            slot.snapshots.refreshing_storage = true;
            true
        };
        if !should {
            return;
        }
        let inner = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("account-storage".into())
            .spawn(move || {
                let _ = inner.refresh_storage_summary();
                inner.slot().snapshots.refreshing_storage = false;
            });
        if spawned.is_err() {
            self.slot().snapshots.refreshing_storage = false;
        }
    }

    /// Lightweight storage refresh using only `GET /v1/account`. Preserves any
    /// previously loaded stream list while updating usage, limits and retention.
    pub(super) fn refresh_storage_summary(&self) -> Result<StorageView, String> {
        let api = self.wiring()?.api()?;
        let account = api.account().map_err(|error| error.to_string())?;
        let now = self.time.now();
        let view = {
            let mut slot = self.slot();
            let prior_streams = slot
                .storage
                .as_ref()
                .map(|s| s.streams.clone())
                .unwrap_or_default();
            let view = StorageView {
                used_bytes: account.usage.storage_bytes,
                limit_bytes: account.limits.storage_bytes,
                retention_days: account.settings.transcript_retention_days,
                streams: prior_streams,
            };
            if let Some(engine) = slot.engine.as_ref() {
                slot.snapshots.storage_seen = engine.storage_changes();
            }
            slot.snapshots.storage_refreshed_at = Some(now);
            slot.storage = Some(view.clone());
            view
        };
        self.poke();
        Ok(view)
    }

    /// Full storage refresh calling `GET /v1/account` and walking
    /// `/v1/transcripts` pages (used when "Free space now" opens, on eviction,
    /// or when storage is full).
    pub(super) fn refresh_storage_full(&self) -> Result<StorageView, String> {
        let api = self.wiring()?.api()?;
        let account = api.account().map_err(|error| error.to_string())?;
        let mut streams = Vec::new();
        let mut removed = Vec::new();
        let mut live = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..MAX_TRANSCRIPT_PAGES {
            let page = api
                .transcripts(after.as_deref())
                .map_err(|error| error.to_string())?;
            for transcript in page.transcripts {
                if transcript.removed_at.is_some() {
                    removed.push(transcript.session_id);
                } else {
                    live.push(transcript.session_id);
                }
                streams.push(StoredStreamView {
                    id: transcript.session_id.to_string(),
                    bytes: transcript.bytes,
                    last_upload: transcript.last_upload,
                    removed_at: transcript.removed_at,
                });
            }
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        if let Some(engine) = self.slot().engine.clone() {
            let _ = engine.set_removed_streams(&removed, &live);
        }
        let now = self.time.now();
        let view = StorageView {
            used_bytes: account.usage.storage_bytes,
            limit_bytes: account.limits.storage_bytes,
            retention_days: account.settings.transcript_retention_days,
            streams,
        };
        {
            let mut slot = self.slot();
            if let Some(engine) = slot.engine.as_ref() {
                slot.snapshots.storage_seen = engine.storage_changes();
            }
            slot.snapshots.storage_refreshed_at = Some(now);
            slot.storage = Some(view.clone());
        }
        self.poke();
        Ok(view)
    }

    fn execute_snapshot_jobs(
        &self,
        (engine, generation): (&Engine, u64),
        runner: Option<&Arc<crate::account_sync::Runner>>,
        limits: SnapshotLimits,
        since_jobs: Vec<(PathBuf, String, u64)>,
        (pending_deletes, fed): (Vec<Id>, Option<u64>),
        snap_jobs: Vec<SnapJob>,
    ) {
        let deleting = DeletingGuard(self, generation);
        let mut queued = QueuedGuard {
            inner: self,
            generation,
            checkouts: snap_jobs.iter().map(|job| job.checkout.clone()).collect(),
        };
        let mut stamped = false;
        let mut uploaded_any = false;

        // 1. Stamp `since` once for checkouts whose files moved after a snapshot.
        for (checkout, work_id, since_at) in since_jobs {
            let now = self.time.now();
            if engine
                .set_work_since(&work_id, since_at, now)
                .unwrap_or(false)
            {
                stamped = true;
                if let Some(entry) = self.slot().snapshots.checkouts.get_mut(&checkout) {
                    entry.since_written = true;
                }
            }
        }

        // 3. Retry persisted pending deletes of superseded or aborted streams,
        // each only while its upload stripe is held and it is still journaled.
        if !pending_deletes.is_empty() {
            let now = self.time.now();
            let before = engine.stream_delete_retry().unwrap_or((None, 0));
            let mut attempted = false;
            let mut first_err: Option<account_api::Error> = None;
            for id in pending_deletes {
                let Ok(Some(_lease)) = engine.claim_pending_stream_delete(id, now, fed) else {
                    continue;
                };
                attempted = true;
                match delete_stream_checked(engine.api(), &id) {
                    Ok(()) => {
                        let _ = engine.remove_pending_delete_streams(&[id]);
                        uploaded_any = true;
                    }
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                }
            }
            if attempted {
                let failed_retry = first_err.map(|err| {
                    let mut scheduling = Snapshots {
                        delete_failures: before.1,
                        ..Snapshots::default()
                    };
                    schedule_delete_backoff(&mut scheduling, Some(err), now);
                    (scheduling.delete_retry_after, scheduling.delete_failures)
                });
                if let Ok(retry) = engine.finish_stream_deletes(before, failed_retry) {
                    let mut slot = self.slot();
                    slot.snapshots.delete_retry_after = retry.0;
                    slot.snapshots.delete_failures = retry.1;
                }
            }
        }

        drop(deleting);

        // 4. Build and upload each due checkout snapshot.
        for job in snap_jobs {
            queued
                .checkouts
                .retain(|checkout| *checkout != job.checkout);
            let mut guard = UploadLockGuard::new(self, generation, job.checkout.clone());
            let outcome = run_one_job(engine, &job, limits, &*self.time);
            match &outcome {
                JobDone::Cleared { stamped: s, .. } => {
                    stamped |= *s;
                    uploaded_any = true;
                }
                JobDone::Uploaded { stamped: s, .. } => {
                    stamped |= *s;
                    uploaded_any = true;
                }
                JobDone::TooLarge { stamped: s, .. } | JobDone::HeldBack { stamped: s, .. } => {
                    stamped |= *s;
                }
                _ => {}
            }
            self.apply_job_done(generation, &job.checkout, outcome);
            guard.disarm();
            self.poke();
        }

        if stamped {
            if let Some(runner) = runner {
                runner.wake();
            }
        }
        if uploaded_any {
            let now = self.time.now();
            let should_refresh = {
                let slot = self.slot();
                slot.storage.is_some()
                    && slot
                        .snapshots
                        .storage_refreshed_at
                        .is_none_or(|at| now.saturating_sub(at) >= STORAGE_REFRESH_MIN_MS)
            };
            if should_refresh {
                let _ = self.refresh_storage_summary();
            }
        }
    }

    /// Records how a snapshot reserved in `generation` ended, unless the
    /// account changed since: the checkout's entry then belongs to a newer
    /// generation, which may be uploading it itself.
    fn apply_job_done(&self, generation: u64, checkout: &Path, outcome: JobDone) {
        let mut slot = self.slot();
        if slot.generation != generation {
            return;
        }
        let mut queued_delete_at: Option<u64> = None;
        if let Some(entry) = slot.snapshots.checkouts.get_mut(checkout) {
            entry.uploading = false;
            match outcome {
                JobDone::Unchanged { at } => {
                    entry.last_taken_at = Some(at);
                    entry.turn_end_due = None;
                    entry.quiet_due = None;
                    entry.pending_on_wake = false;
                    entry.retry_after = None;
                    entry.consecutive_failures = 0;
                    entry.permanent_skip = false;
                    if entry.running_count == 0 {
                        entry.ran_since_snapshot = false;
                    }
                }
                JobDone::Cleared { at, .. } => {
                    entry.last_taken_at = Some(at);
                    entry.turn_end_due = None;
                    entry.quiet_due = None;
                    entry.pending_on_wake = false;
                    entry.retry_after = None;
                    entry.consecutive_failures = 0;
                    entry.permanent_skip = false;
                    entry.has_snapshot = false;
                    entry.since_written = false;
                    entry.pending_since = None;
                    entry.last_key = None;
                    entry.stream = None;
                    if entry.running_count == 0 {
                        entry.ran_since_snapshot = false;
                    }
                }
                JobDone::Uploaded {
                    at, key, stream, ..
                } => {
                    entry.last_taken_at = Some(at);
                    entry.turn_end_due = None;
                    entry.quiet_due = None;
                    entry.pending_on_wake = false;
                    entry.retry_after = None;
                    entry.consecutive_failures = 0;
                    entry.permanent_skip = false;
                    entry.has_snapshot = true;
                    entry.since_written = false;
                    entry.pending_since = None;
                    entry.last_key = Some(key);
                    entry.stream = Some(stream);
                    if entry.running_count == 0 {
                        entry.ran_since_snapshot = false;
                    }
                }
                JobDone::TooLarge { at, key, .. } | JobDone::HeldBack { at, key, .. } => {
                    entry.last_taken_at = Some(at);
                    entry.turn_end_due = None;
                    entry.quiet_due = None;
                    entry.pending_on_wake = false;
                    entry.retry_after = None;
                    entry.consecutive_failures = 0;
                    entry.permanent_skip = false;
                    entry.has_snapshot = false;
                    entry.since_written = false;
                    entry.pending_since = None;
                    entry.last_key = Some(key);
                    entry.stream = None;
                    if entry.running_count == 0 {
                        entry.ran_since_snapshot = false;
                    }
                }
                JobDone::RateLimited {
                    at,
                    until,
                    pending_delete,
                } => {
                    entry.last_taken_at = Some(at);
                    entry.retry_after = Some(until);
                    if entry.turn_end_due.is_none() && entry.quiet_due.is_none() {
                        entry.turn_end_due = Some(at);
                    }
                    if pending_delete.is_some() {
                        queued_delete_at = Some(at);
                    }
                }
                JobDone::Transient { at, pending_delete } => {
                    let idx = (entry.consecutive_failures as usize).min(BACKOFF_MS.len() - 1);
                    let delay = jittered_ms(BACKOFF_MS[idx]);
                    entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
                    entry.last_taken_at = Some(at);
                    entry.retry_after = Some(at.saturating_add(delay));
                    if entry.turn_end_due.is_none() && entry.quiet_due.is_none() {
                        entry.turn_end_due = Some(at);
                    }
                    if pending_delete.is_some() {
                        queued_delete_at = Some(at);
                    }
                }
                JobDone::Permanent { at } => {
                    entry.last_taken_at = Some(at);
                    entry.permanent_skip = true;
                    entry.turn_end_due = None;
                    entry.quiet_due = None;
                    entry.retry_after = None;
                    entry.pending_on_wake = false;
                    entry.consecutive_failures = 0;
                }
            }
        }
        let persist = queued_delete_at.and_then(|at| {
            if slot.snapshots.delete_retry_after.is_none() {
                schedule_delete_backoff(&mut slot.snapshots, None, at);
                slot.engine.clone().map(|engine| {
                    (
                        engine,
                        (
                            slot.snapshots.delete_retry_after,
                            slot.snapshots.delete_failures,
                        ),
                    )
                })
            } else {
                None
            }
        });
        drop(slot);
        if let Some((engine, retry)) = persist {
            if let Ok(persisted) = engine.start_stream_delete_backoff(retry) {
                let mut slot = self.slot();
                slot.snapshots.delete_retry_after = persisted.0;
                slot.snapshots.delete_failures = persisted.1;
            }
        }
    }
}

fn schedule_delete_backoff(snapshots: &mut Snapshots, err: Option<account_api::Error>, now: u64) {
    let delay = match err {
        Some(account_api::Error::RateLimited { retry_after }) => rate_limit_wait_ms(retry_after),
        _ => {
            let idx = (snapshots.delete_failures as usize).min(BACKOFF_MS.len() - 1);
            snapshots.delete_failures = snapshots.delete_failures.saturating_add(1);
            jittered_ms(BACKOFF_MS[idx])
        }
    };
    snapshots.delete_retry_after = Some(now.saturating_add(delay));
}

/// Builds and uploads (or clears / marks too-large / held-back) one checkout's
/// snapshot. The snapshot is dated when it is taken, and the `work` record
/// stamped when it is published, which starts the grace of the stream it
/// replaces.
/// A move never publishes to the checkout's shared work record.
pub(super) fn for_move(
    engine: &Engine,
    checkout: &Path,
    project: &str,
    limits: SnapshotLimits,
    now: u64,
    stream: Id,
    active: &dyn Fn() -> bool,
) -> Result<Option<WorkSnapshot>, String> {
    let never = engine.project_never(project).map_err(|e| e.to_string())?;
    let built = work_snapshot::build(checkout, &never, limits, None)
        .map_err(|_| "Could not collect the latest work.")?;
    let (size, too_large, left_out, left_out_more) = match built {
        SnapshotOutcome::NothingToCarry => return Ok(None),
        SnapshotOutcome::Unchanged => return Err("Missing work snapshot.".into()),
        SnapshotOutcome::HeldBack {
            left_out,
            left_out_more,
            ..
        } => (0, false, left_out, left_out_more),
        SnapshotOutcome::TooLarge {
            compressed_size,
            left_out,
            left_out_more,
            ..
        } => (compressed_size, true, left_out, left_out_more),
        SnapshotOutcome::Ready(ready) => {
            let keys = engine.epoch_keys().map_err(|e| e.to_string())?;
            let _lease = engine.lease_stream(stream).map_err(|e| e.to_string())?;
            if !active() {
                return Err("The move was taken back.".into());
            }
            let uploaded = upload_base(
                engine.api(),
                &keys,
                &engine.account_id(),
                &stream,
                1,
                &ready.segments,
            )
            .map_err(|_| "Could not upload the latest work.")?;
            engine
                .set_removed_streams(&uploaded.evicted, &[])
                .map_err(|e| e.to_string())?;
            return Ok(Some(WorkSnapshot {
                stream: Some(stream.to_string()),
                head: Some(uploaded.head_hex),
                at: now,
                size: uploaded.ciphertext_bytes,
                too_large: false,
                left_out: ready.left_out,
                left_out_more: ready.left_out_more,
            }));
        }
    };
    Ok(Some(WorkSnapshot {
        stream: None,
        head: None,
        at: now,
        size,
        too_large,
        left_out,
        left_out_more,
    }))
}

pub(super) fn run_one_job(
    engine: &Engine,
    job: &SnapJob,
    limits: SnapshotLimits,
    time: &dyn Time,
) -> JobDone {
    let now = time.now();
    if !engine.project_syncs(&job.project_id).unwrap_or(false) {
        return JobDone::Permanent { at: now };
    }
    let never = engine.project_never(&job.project_id).unwrap_or_default();
    let built = match work_snapshot::build(&job.checkout, &never, limits, job.last_key.as_ref()) {
        Ok(outcome) => outcome,
        Err(BuildError::NotARepo(_)) => return JobDone::Permanent { at: now },
        Err(BuildError::Transient(_)) => {
            return JobDone::Transient {
                at: now,
                pending_delete: None,
            }
        }
    };
    match built {
        SnapshotOutcome::Unchanged => JobDone::Unchanged { at: now },
        SnapshotOutcome::NothingToCarry => {
            match engine.set_work_snapshot(
                &job.work_id,
                &job.project_id,
                job.worktree.as_deref(),
                None,
                true,
                time.now(),
            ) {
                Ok(stamped) => JobDone::Cleared { at: now, stamped },
                Err(_) => JobDone::Transient {
                    at: now,
                    pending_delete: None,
                },
            }
        }
        SnapshotOutcome::HeldBack {
            key,
            left_out,
            left_out_more,
        } => {
            let snap = WorkSnapshot {
                stream: None,
                head: None,
                at: now,
                size: 0,
                too_large: false,
                left_out,
                left_out_more,
            };
            match engine.set_work_snapshot(
                &job.work_id,
                &job.project_id,
                job.worktree.as_deref(),
                Some(&snap),
                true,
                time.now(),
            ) {
                Ok(stamped) => JobDone::HeldBack {
                    at: now,
                    key,
                    stamped,
                },
                Err(_) => JobDone::Transient {
                    at: now,
                    pending_delete: None,
                },
            }
        }
        SnapshotOutcome::TooLarge {
            compressed_size,
            key,
            left_out,
            left_out_more,
        } => {
            let snap = WorkSnapshot {
                stream: None,
                head: None,
                at: now,
                size: compressed_size,
                too_large: true,
                left_out,
                left_out_more,
            };
            match engine.set_work_snapshot(
                &job.work_id,
                &job.project_id,
                job.worktree.as_deref(),
                Some(&snap),
                true,
                time.now(),
            ) {
                Ok(stamped) => JobDone::TooLarge {
                    at: now,
                    key,
                    stamped,
                },
                Err(_) => JobDone::Transient {
                    at: now,
                    pending_delete: None,
                },
            }
        }
        SnapshotOutcome::Ready(ready) => upload_ready(engine, job, ready, now, time),
    }
}

pub(super) fn delete_stream_checked(api: &Api, stream: &Id) -> Result<(), account_api::Error> {
    match api.delete_transcript(stream) {
        Ok(()) | Err(account_api::Error::NotFound) => Ok(()),
        Err(other) => Err(other),
    }
}

fn error_to_job_done(err: account_api::Error, now: u64, pending_delete: Option<Id>) -> JobDone {
    match err {
        account_api::Error::RateLimited { retry_after } => {
            let wait = rate_limit_wait_ms(retry_after);
            JobDone::RateLimited {
                at: now,
                until: now.saturating_add(wait),
                pending_delete,
            }
        }
        _ => JobDone::Transient {
            at: now,
            pending_delete,
        },
    }
}

fn upload_ready(
    engine: &Engine,
    job: &SnapJob,
    ready: BuiltSnapshot,
    now: u64,
    time: &dyn Time,
) -> JobDone {
    let Ok(epoch_keys) = engine.epoch_keys() else {
        return JobDone::Transient {
            at: now,
            pending_delete: None,
        };
    };
    // Always upload onto a fresh random stream id so any mid-upload failure or
    // crash leaves the previous good snapshot untouched and never appends to a
    // partial base on restart.
    let stream = random_id();
    let Ok(_lease) = engine.lease_stream(stream) else {
        return JobDone::Transient {
            at: now,
            pending_delete: None,
        };
    };
    if engine.add_pending_delete_stream(stream).is_err() {
        return JobDone::Transient {
            at: now,
            pending_delete: None,
        };
    }
    let api = engine.api();
    let account = engine.account_id();

    match upload_base(api, &epoch_keys, &account, &stream, 1, &ready.segments) {
        Ok(uploaded) => {
            if !uploaded.evicted.is_empty() {
                let _ = engine.set_removed_streams(&uploaded.evicted, &[]);
            }
            let _ = engine.set_removed_streams(&[], &[stream]);
            let snap = WorkSnapshot {
                stream: Some(stream.to_string()),
                head: Some(uploaded.head_hex),
                at: now,
                size: uploaded.ciphertext_bytes,
                too_large: false,
                left_out: ready.left_out,
                left_out_more: ready.left_out_more,
            };
            let stamped = match engine.set_work_snapshot(
                &job.work_id,
                &job.project_id,
                job.worktree.as_deref(),
                Some(&snap),
                true,
                time.now(),
            ) {
                Ok(true) => true,
                Ok(false) => return JobDone::Permanent { at: now },
                Err(_) => {
                    let pending_delete = delete_stream_checked(api, &stream).err().map(|_| stream);
                    if let Some(id) = pending_delete {
                        let _ = engine.add_pending_delete_stream(id);
                    }
                    return JobDone::Transient {
                        at: now,
                        pending_delete,
                    };
                }
            };
            JobDone::Uploaded {
                at: now,
                key: ready.key,
                stream,
                stamped,
            }
        }
        Err(UploadBaseError {
            error,
            touched_server,
        }) => {
            // If any segment was begun or committed on the fresh stream, try to
            // delete it immediately; on failure persist it for retry across restarts.
            let pending_delete = if touched_server {
                delete_stream_checked(api, &stream).err().map(|_| stream)
            } else {
                None
            };
            if let Some(id) = pending_delete {
                let _ = engine.add_pending_delete_stream(id);
            }
            if pending_delete.is_none() {
                let _ = engine.remove_pending_delete_streams(&[stream]);
            }
            error_to_job_done(error, now, pending_delete)
        }
    }
}

/// Computes the snapshot budget out of a sleep or quit deadline `within`,
/// leaving a small slice for `wiring.store.sleeping`.
pub(super) fn sleep_budget(within: Duration) -> (Duration, Duration) {
    let reserve = Duration::from_secs(2).min(within / 4);
    let snap = within.saturating_sub(reserve);
    (snap, reserve)
}

/// Helper used by `AccountHere::sleeping` and `AccountHere::ending` to
/// flush snapshots within `within` and then hand the remaining time to the
/// store's sleep wait.
pub(super) fn finish_with_snapshots(
    inner: &Arc<Inner>,
    within: Duration,
    bypass_throttle: bool,
    mark_on_wake: bool,
) -> bool {
    let started = Instant::now();
    let (snap_budget, _) = sleep_budget(within);
    let snaps_ok = if snap_budget > Duration::ZERO {
        inner.flush_snapshots_within(snap_budget, bypass_throttle, mark_on_wake)
    } else {
        true
    };
    let remaining = within.saturating_sub(started.elapsed());
    let store_ok = match inner.wiring.get() {
        Some(wiring) => wiring.store.sleeping(remaining),
        None => true,
    };
    snaps_ok && store_ok
}

/// A clock that always reads one time, for running a job at a set time.
#[cfg(test)]
pub(super) struct At(pub(super) u64);

#[cfg(test)]
impl Time for At {
    fn now(&self) -> u64 {
        self.0
    }
}

/// What a test does around a periodic snapshot worker's run, from after it
/// was admitted to when the run ends and its hold on the scheduler is let
/// go, by the engine it runs for. The hook is handed the run and calls it.
#[cfg(test)]
pub(super) type AroundExecute = Arc<dyn Fn(&mut dyn FnMut()) + Send + Sync>;

#[cfg(test)]
pub(super) static AROUND_EXECUTE: std::sync::Mutex<BTreeMap<usize, AroundExecute>> =
    std::sync::Mutex::new(BTreeMap::new());

/// Engines whose snapshot flush workers fail to start, as when the system
/// refuses a thread.
#[cfg(test)]
pub(super) static REFUSE_FLUSH_SPAWN: std::sync::Mutex<std::collections::BTreeSet<usize>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

#[cfg(test)]
fn around_execute(engine: &Arc<Engine>, run: impl FnOnce()) {
    // Taken with the hooks unlocked, since a hook may block or panic.
    let found = AROUND_EXECUTE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(Arc::as_ptr(engine) as usize))
        .cloned();
    let mut run = Some(run);
    let mut once = || {
        if let Some(run) = run.take() {
            run();
        }
    };
    match found {
        Some(hook) => hook(&mut once),
        None => once(),
    }
}

#[cfg(test)]
#[path = "snapshots_tests.rs"]
mod tests;
