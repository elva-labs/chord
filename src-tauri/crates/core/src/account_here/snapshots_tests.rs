use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{Fake, BASE};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::envelope::{open_segment, SegmentPlace};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::AccountKeys;
use crate::account_here::{AccountHere, SessionRow};
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::{AccountStore, Profile};
use crate::account_sync::Time;
use crate::events::testing::Recorder;
use crate::scratch::Scratch;
use crate::settings;
use crate::work_snapshot::LeftOutReason;

const T0: u64 = 1_764_316_800_000;

/// How long sleep and quit are given to finish in these tests. They assert
/// that the work completes, not how fast; git and the fake server on a loaded
/// Windows runner can take several seconds.
const SETTLE: Duration = Duration::from_secs(60);

struct Clock(AtomicU64);

impl Clock {
    fn new(at: u64) -> Self {
        Self(AtomicU64::new(at))
    }

    fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Time for Clock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..2_000 {
        if holds() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never {what}");
}

/// Keeps the periodic snapshot worker from starting a pass, once any pass
/// already running has ended, so a test can drive stream cleanup itself.
struct HeldWorker<'a>(&'a AccountHere);

fn hold_worker(here: &AccountHere) -> HeldWorker<'_> {
    until("snapshot worker idle", || {
        let mut slot = here.inner().slot();
        !std::mem::replace(&mut slot.snapshots.working, true)
    });
    HeldWorker(here)
}

impl Drop for HeldWorker<'_> {
    fn drop(&mut self) {
        self.0.inner().slot().snapshots.working = false;
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = crate::git::command(dir)
        .args(args)
        .output()
        .expect("git installed");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

struct SnapWorld {
    _home: Scratch,
    keychain: MemoryKeychain,
    fake: Arc<Fake>,
    server: Server,
    keys: EpochKeys,
    clock: Arc<Clock>,
    here: AccountHere,
    repo: PathBuf,
    identity: crate::project::ProjectIdentity,
}

impl SnapWorld {
    fn new(name: &str) -> Self {
        Self::with_registry(name, crate::adapter::Registry::default())
    }

    fn with_registry(name: &str, registry: crate::adapter::Registry) -> Self {
        let home = Scratch::new(&format!("snap-world-{name}"));
        let keychain = MemoryKeychain::default();
        let store = AccountStore::new(keychain.clone(), &home);
        let account = id(1);
        let device = id(2);
        store.enter(&account).unwrap();
        let account_key = AccountKey::generate();
        let secrets = account_key.derive(&account);
        let aspk = secrets.aspk();
        let keys = EpochKeys::first();
        let held = keys.clone();
        store
            .update(&account, |record| {
                record.set_key(account_key);
                record.set_chain(
                    ChainEnd {
                        epoch: 1,
                        aspk: aspk.clone(),
                    },
                    held,
                )?;
                record.set_device(device, DeviceKeys::generate());
                record.set_tokens(tokens(2));
                record.set_profile(Profile {
                    login: Some("ada".into()),
                    picture: None,
                    name: Some("Ada Lovelace".into()),
                });
                Ok(())
            })
            .unwrap();

        let fake = Arc::new(Fake::default());
        let server = Server::default();
        server.serve(&fake);
        server.state().now = T0 / 1000;
        server.state().keys = Some(AccountKeys {
            aspk,
            keyring: keyring::seal(&secrets.kek, &account, &keys),
            rotations: Vec::new(),
        });

        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::with_registry(
            &home,
            sink.clone(),
            registry,
        ));
        let clock = Arc::new(Clock::new(T0));
        let here = AccountHere::with_time(&home, settings, None, sink, clock.clone());
        here.connect(store, fake.clone(), BASE).unwrap();
        here.launch();
        until("sync running", || {
            matches!(here.overview().sync, crate::account_here::SyncView::Running)
        });

        // Create a git repository with a remote and an initial pushed commit.
        let remote = home.join("remote.git");
        let repo = home.join("repo");
        fs::create_dir_all(&remote).unwrap();
        fs::create_dir_all(&repo).unwrap();
        git(&remote, &["init", "--bare", "-q", "-b", "main"]);
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "test@example.com"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(
            &repo,
            &["remote", "add", "origin", &remote.to_string_lossy()],
        );
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "init"]);
        git(&repo, &["push", "-q", "-u", "origin", "main"]);
        // Switch origin URL to a syncable GitHub URL while keeping refs/remotes/origin/main.
        git(
            &repo,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/elva-labs/chord.git",
            ],
        );

        let identity = crate::project::identify(&repo).unwrap();
        here.set_project_sync(&identity, "chord", true).unwrap();

        Self {
            _home: home,
            keychain,
            fake,
            server,
            keys,
            clock,
            here,
            repo,
            identity,
        }
    }

    /// Launches a fresh `AccountHere` on the same persisted `sync.json` folder
    /// and fake server, simulating a full process restart.
    fn restart(&self) -> AccountHere {
        let here = self.restart_unsettled();
        until("restarted sync running", || {
            matches!(here.overview().sync, crate::account_here::SyncView::Running)
        });
        here
    }

    /// Launches the fresh `AccountHere` of [`Self::restart`] without waiting
    /// for its first sync pass.
    fn restart_unsettled(&self) -> AccountHere {
        let store = AccountStore::new(self.keychain.clone(), &self._home);
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::new(&self._home, sink.clone()));
        let here = AccountHere::with_time(&self._home, settings, None, sink, self.clock.clone());
        here.connect(store, self.fake.clone(), BASE).unwrap();
        here.launch();
        here
    }

    fn row(&self, running: bool, last_turn: Option<u64>) -> SessionRow {
        SessionRow {
            token: "tok-1".into(),
            project: self.repo.to_string_lossy().into_owned(),
            title: Some("Work snapshot test".into()),
            harness: "claude".into(),
            conversation: Some("c1".into()),
            harness_account: None,
            started: Some(T0),
            last_turn,
            running,
            cwd: None,
        }
    }

    fn work_id(&self) -> String {
        let canonical = dunce::canonicalize(&self.repo).unwrap_or_else(|_| self.repo.clone());
        let engine = self.here.inner().slot().engine.clone().unwrap();
        engine.work_id(&canonical.to_string_lossy()).unwrap()
    }

    fn work_snapshot(&self) -> (Option<WorkSnapshot>, Option<u64>) {
        let engine = self.here.inner().slot().engine.clone().unwrap();
        engine.work_snapshot_state(&self.work_id()).unwrap()
    }

    /// Waits for a snapshot to be published and for the worker to have
    /// laid its outcome on the slot. The record is published before the
    /// slot is told, so the slot is looked at only once the worker is idle
    /// after the record is seen.
    fn published(&self, what: &str) {
        until(what, || {
            self.work_snapshot().0.is_some() && self.here.snapshots_idle()
        });
    }
}

#[test]
fn turn_end_uploads_encrypted_snapshot_and_replaces_earlier_base_and_counts_storage() {
    let w = SnapWorld::new("turn-end");
    fs::write(w.repo.join("draft.rs"), "pub fn v1() {}\n").unwrap();
    fs::write(w.repo.join(".env"), "TOP_SECRET_KEY=12345\n").unwrap();
    fs::write(w.repo.join(".gitignore"), "ignored.log\n").unwrap();
    fs::write(w.repo.join("ignored.log"), "IGNORED_LOG_BODY\n").unwrap();

    // Start a turn, then end it.
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("running row processed", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .seen_sessions
            .get("tok-1")
            .is_some_and(|(running, _)| *running)
    });

    w.here
        .sessions_here(vec![w.row(false, Some(T0 + 3_000))])
        .unwrap();
    until("turn end recorded", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.turn_end_due.is_some())
    });

    // Advance 10 s (less than 20 s): no snapshot yet.
    w.clock.advance(10_000);
    w.here.inner().poke();
    std::thread::sleep(Duration::from_millis(50));
    assert!(w.server.state().transcripts.is_empty());

    // A quick follow-up turn starts before 20 s: cancels the pending timer.
    w.here
        .sessions_here(vec![w.row(true, Some(T0 + 13_000))])
        .unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("follow-up turn cancelled timer", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .all(|c| c.turn_end_due.is_none() && c.running_count == 1)
    });

    // End the follow-up turn and advance past 20 s.
    w.here
        .sessions_here(vec![w.row(false, Some(T0 + 16_000))])
        .unwrap();
    until("follow-up turn end scheduled", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.turn_end_due.is_some())
    });
    w.clock.advance(TURN_END_DELAY_MS + 1_000);
    w.here.inner().poke();

    w.published("first snapshot uploaded");

    let (snap1, since1) = w.work_snapshot();
    let snap1 = snap1.unwrap();
    assert!(!snap1.too_large);
    assert!(since1.is_none());
    assert!(snap1.size > 0);
    assert_eq!(snap1.left_out.len(), 1);
    assert_eq!(snap1.left_out[0].path, ".env");
    assert_eq!(snap1.left_out[0].reason, LeftOutReason::NeverCarry);

    // Storage bar counts the uploaded snapshot.
    let storage1 = w.here.storage().unwrap();
    assert_eq!(storage1.used_bytes, snap1.size);
    assert_eq!(storage1.streams.len(), 1);

    // Decrypt the uploaded ciphertext from the fake server and verify zero secrets.
    let stream_id: Id = snap1.stream.as_ref().unwrap().parse().unwrap();
    let cipher = w
        .server
        .state()
        .objects
        .get(&(stream_id, 0, 1))
        .expect("segment 1 stored")
        .clone();
    let bundle = open_segment(
        &w.keys,
        &SegmentPlace {
            account: &id(1),
            session: &stream_id,
            seq: 1,
            base: true,
        },
        &cipher,
    )
    .expect("snapshot segment decrypts");
    assert!(!bundle
        .windows(b"TOP_SECRET_KEY".len())
        .any(|w| w == b"TOP_SECRET_KEY"));
    assert!(!bundle
        .windows(b"IGNORED_LOG_BODY".len())
        .any(|w| w == b"IGNORED_LOG_BODY"));

    // Modify a file, notify watcher -> stamps `since` once, then after 2m uploads
    // a new base on the SAME stream id replacing segment 1!
    fs::write(w.repo.join("draft.rs"), "pub fn v2() {}\n").unwrap();
    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    w.here.tree_moved(&w.repo);
    until("since stamped", || w.work_snapshot().1.is_some());
    let first_since = w.work_snapshot().1.unwrap();

    // A second file edit does not overwrite `since`.
    w.clock.advance(5_000);
    w.here.tree_moved(&w.repo);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(w.work_snapshot().1, Some(first_since));

    // A session runs again, and 2 minutes of quiet pass -> uploads seq 2 base.
    w.here
        .sessions_here(vec![w.row(true, Some(w.clock.now()))])
        .unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("second run noticed", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.ran_since_snapshot)
    });
    w.clock.advance(FILES_QUIET_MS + 1_000);
    w.here.inner().poke();

    until("second snapshot replaces first on a fresh stream", || {
        w.work_snapshot()
            .0
            .is_some_and(|s| s.stream != snap1.stream)
    });

    // The previous stream is deleted once its grace after the new stream
    // committed has passed, so only the latest snapshot is live on the
    // server, and `since` is cleared.
    assert!(w.server.state().transcripts[&stream_id]
        .removed_at
        .is_none());
    w.clock
        .advance(crate::account_sync::sessions::SUPERSEDED_KEPT_MS);
    feed_taken_in(&w.here, &w.clock, w.clock.now());
    w.here.inner().poke();
    until("previous stream deleted", || {
        w.server.state().transcripts[&stream_id]
            .removed_at
            .is_some()
    });
    let (snap2, since2) = w.work_snapshot();
    assert!(since2.is_none());
    let snap2 = snap2.unwrap();
    let stream2: Id = snap2.stream.as_ref().unwrap().parse().unwrap();
    assert_ne!(stream2, stream_id);
    assert_ne!(snap2.head, snap1.head);
    assert!(w.server.state().transcripts[&stream_id]
        .removed_at
        .is_some());
    assert!(!w.server.state().objects.contains_key(&(stream_id, 0, 1)));
    assert!(w.server.state().objects.contains_key(&(stream2, 0, 1)));
}

#[test]
fn sleep_bypasses_one_minute_throttle_and_quit_flushes_pending_snapshot() {
    let w = SnapWorld::new("sleep-quit");
    fs::write(w.repo.join("one.rs"), "pub fn one() {}\n").unwrap();

    // Run a turn and snapshot via sleep immediately (no need to wait 20s).
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    let (snap1, _) = w.work_snapshot();
    let snap1 = snap1.expect("sleep should take pending snapshot");

    // Wake up, make another edit only 5s later (inside the 1-minute throttle),
    // and sleep again: sleep bypasses the 1-minute throttle!
    w.here.woke();
    w.clock.advance(5_000);
    fs::write(w.repo.join("two.rs"), "pub fn two() {}\n").unwrap();
    w.here
        .sessions_here(vec![w.row(false, Some(T0 + 5_000))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));
    let (snap2, _) = w.work_snapshot();
    assert_ne!(snap2.unwrap().head, snap1.head);

    // Wake up, advance past 1-minute throttle, edit, close window, then quit -> ending() uploads!
    w.here.woke();
    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    fs::write(w.repo.join("three.rs"), "pub fn three() {}\n").unwrap();
    w.here
        .sessions_here(vec![w.row(true, Some(w.clock.now()))])
        .unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("third run noticed", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.ran_since_snapshot)
    });
    // Simulate window closing before RunEvent::Exit calls ending().
    w.here.window_closed();
    assert!(w.here.ending(SETTLE));
    let snap3 = w.work_snapshot().0.unwrap();
    let stream1: Id = snap1.stream.unwrap().parse().unwrap();
    let stream3: Id = snap3.stream.unwrap().parse().unwrap();
    assert_ne!(stream3, stream1);
    // The streams the later snapshots replaced wait out their grace.
    let s = w.server.state();
    assert!(s.transcripts[&stream1].removed_at.is_none());
    assert!(s.transcripts[&stream3].removed_at.is_none());
    assert_eq!(
        s.transcripts
            .values()
            .filter(|t| t.removed_at.is_none())
            .count(),
        3
    );
}

#[test]
fn storage_retention_and_eviction_update_server_and_overview() {
    let w = SnapWorld::new("storage");
    fs::write(w.repo.join("work.txt"), "hello storage\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    let view = w.here.storage().unwrap();
    assert!(view.used_bytes > 0);
    assert_eq!(view.retention_days, None);
    assert_eq!(view.streams.len(), 1);
    assert!(view.streams[0].removed_at.is_none());

    let updated = w.here.set_storage_retention(Some(30)).unwrap();
    assert_eq!(updated.retention_days, Some(30));

    // Evict everything uploaded before now + 10s.
    let after = w.here.evict_storage(T0 / 1000 + 10).unwrap();
    assert_eq!(after.used_bytes, 0);
    assert_eq!(after.streams.len(), 1);
    assert!(after.streams[0].removed_at.is_some());
    assert_eq!(w.here.overview().storage, Some(after));
}

#[test]
fn too_large_work_records_state_without_uploading_stream() {
    let w = SnapWorld::new("too-large");
    // Set a tiny snapshot cap so an unpushed commit alone exceeds it.
    w.here.set_snapshot_limits(SnapshotLimits {
        max_file_bytes: 1024 * 1024,
        max_snapshot_bytes: 500,
        ..SnapshotLimits::default()
    });
    fs::write(
        w.repo.join("big.bin"),
        (0..4000u32)
            .flat_map(|i| i.to_le_bytes())
            .collect::<Vec<u8>>(),
    )
    .unwrap();
    git(&w.repo, &["add", "big.bin"]);
    git(&w.repo, &["commit", "-qm", "large unpushed commit"]);

    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));

    let (snap, _) = w.work_snapshot();
    let snap = snap.expect("too_large snapshot state written");
    assert!(snap.too_large);
    assert!(snap.stream.is_none());
    assert!(snap.size > 500);
    assert!(w.server.state().transcripts.is_empty());
}

#[test]
fn project_never_patterns_and_rate_limit_backoff_work_end_to_end() {
    let w = SnapWorld::new("never-and-429");
    w.here
        .set_project_never(&w.identity, &["*.secret".into(), "private/".into()])
        .unwrap();
    fs::create_dir_all(w.repo.join("private")).unwrap();
    fs::write(w.repo.join("private/keys.txt"), "PROJECT_NEVER_SECRET").unwrap();
    fs::write(w.repo.join("api.secret"), "PROJECT_EXT_SECRET").unwrap();
    fs::write(w.repo.join("code.rs"), "pub fn ok() {}\n").unwrap();

    // Script a 429 with retry_after = 30 s on the first begin_segment.
    w.server.state().rate_limit_segment = Some(30);
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("session seen", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .seen_sessions
            .contains_key("tok-1")
    });
    w.here
        .sessions_here(vec![w.row(false, Some(T0 + 3_000))])
        .unwrap();
    until("turn end due", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.turn_end_due.is_some())
    });

    // Trigger hits 429 and sets retry_after 30 s later.
    w.clock.advance(TURN_END_DELAY_MS + 1_000);
    w.here.inner().poke();
    until("rate limit backoff set", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.retry_after.is_some())
    });
    assert!(w.server.state().transcripts.is_empty());

    // Advance past retry_after and MIN_INTERVAL_MS -> upload succeeds and project never patterns are named.
    w.clock.advance(MIN_INTERVAL_MS + 15_000);
    w.here.inner().poke();
    until("snapshot uploaded after 429", || {
        w.work_snapshot().0.is_some()
    });
    let snap = w.work_snapshot().0.unwrap();
    assert_eq!(snap.left_out.len(), 2);
    assert!(snap
        .left_out
        .iter()
        .all(|f| f.reason == LeftOutReason::ProjectNever));
}

#[test]
fn failing_server_backs_off_exponentially_over_simulated_hour() {
    let w = SnapWorld::new("backoff-hour");
    fs::write(w.repo.join("edit.rs"), "pub fn fail() {}\n").unwrap();
    w.server.state().fail_all_uploads = true;

    // Trigger a turn end.
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("session seen", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .seen_sessions
            .contains_key("tok-1")
    });
    w.here
        .sessions_here(vec![w.row(false, Some(T0 + 3_000))])
        .unwrap();
    until("turn end due", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.turn_end_due.is_some())
    });

    // Advance one minute at a time over a full simulated hour.
    let count_attempts = || {
        w.server
            .state()
            .calls
            .iter()
            .filter(|(m, p)| {
                *m == crate::account_signin::http::Method::Post && p.ends_with("/segments")
            })
            .count()
    };
    for _ in 0..60 {
        w.clock.advance(60_000);
        w.here.run_snapshots_now();
        until("worker idle", || w.here.snapshots_idle());
    }
    let attempts = count_attempts();
    // 1, 2, 4, 8, 15, 15, 15 min with ±20% jitter yields 5..=9 attempts in 60 min (never spinning).
    assert!(
        (5..=10).contains(&attempts),
        "expected exponential backoff attempts in 1 hour, got {attempts}"
    );

    // Once the server recovers, the next due retry succeeds and resets failures to 0.
    w.server.state().fail_all_uploads = false;
    w.clock.advance(20 * 60_000);
    w.here.run_snapshots_now();
    w.published("snapshot succeeds after recovery");
    let canonical = dunce::canonicalize(&w.repo).unwrap_or_else(|_| w.repo.clone());
    assert_eq!(
        w.here.inner().slot().snapshots.checkouts[&canonical].consecutive_failures,
        0
    );
}

#[test]
fn failed_third_segment_deletes_stream_and_retries_cleanly_on_fresh_id() {
    use crate::account_crypto::envelope::{open_segment, SegmentPlace};

    let w = SnapWorld::new("partial-multi-seg");
    // 14 KiB of incompressible data with a 4 KiB segment cap produces 3+ segments.
    let mut state: u64 = 123456789;
    let payload: Vec<u8> = (0..14 * 1024)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 56) as u8
        })
        .collect();
    fs::write(w.repo.join("blob.bin"), &payload).unwrap();
    w.here.set_snapshot_limits(SnapshotLimits {
        max_file_bytes: 1024 * 1024,
        max_snapshot_bytes: 1024 * 1024,
        segment_bytes: 4096,
        ..SnapshotLimits::default()
    });
    // Fail segment 3 of the first upload after segments 1 and 2 (`more=true`) commit.
    w.server.state().fail_segment_seq = Some(3);

    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    // First attempt failed mid-base: the aborted stream must be deleted (removed_at set).
    assert!(w.work_snapshot().0.is_none());
    let aborted_id = {
        let s = w.server.state();
        assert_eq!(s.transcripts.len(), 1);
        let (id, t) = s.transcripts.iter().next().unwrap();
        assert!(t.removed_at.is_some(), "partial stream must be deleted");
        *id
    };

    // Advance past backoff and retry: succeeds on a fresh stream id and decrypts cleanly.
    w.clock.advance(5 * 60_000);
    w.here.run_snapshots_now();
    until("retry uploaded on fresh stream", || {
        w.work_snapshot().0.is_some()
    });
    let snap = w.work_snapshot().0.unwrap();
    let fresh_id: Id = snap.stream.unwrap().parse().unwrap();
    assert_ne!(fresh_id, aborted_id, "retry must use a fresh stream id");

    let engine = w.here.inner().slot().engine.clone().unwrap();
    let keys = engine.epoch_keys().unwrap();
    let account_id = engine.account_id();
    let reassembled = {
        let s = w.server.state();
        let t = s.transcripts.get(&fresh_id).unwrap();
        assert!(t.removed_at.is_none());
        assert!(t.segments.len() >= 3);
        let mut out = Vec::new();
        for &seq in t.segments.keys() {
            let sealed = s.objects.get(&(fresh_id, t.life, seq)).unwrap();
            let place = SegmentPlace {
                account: &account_id,
                session: &fresh_id,
                seq,
                base: true,
            };
            let plain = open_segment(&keys, &place, sealed).unwrap();
            out.extend_from_slice(&plain);
        }
        out
    };
    let bundle_file = w._home.join("retry.bundle");
    fs::write(&bundle_file, &reassembled).unwrap();
    let out = crate::git::command(&w.repo)
        .args(["bundle", "verify", &bundle_file.to_string_lossy()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "reassembled bundle must verify: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn sleep_during_active_upload_waits_without_duplicating_upload() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("sleep-during-upload");
    fs::write(w.repo.join("work.rs"), "pub fn race() {}\n").unwrap();

    // Pause the first PUT /storage/... request mid-flight.
    let gate = Gate::on(&w.server, |sent| {
        sent.method == Method::Put && sent.path().starts_with("/storage/")
    });

    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    w.clock.advance(3_000);
    w.here.inner().poke();
    until("session seen", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .seen_sessions
            .contains_key("tok-1")
    });
    w.here
        .sessions_here(vec![w.row(false, Some(T0 + 3_000))])
        .unwrap();
    until("turn end due", || {
        w.here
            .inner()
            .slot()
            .snapshots
            .checkouts
            .values()
            .any(|c| c.turn_end_due.is_some())
    });

    w.clock.advance(TURN_END_DELAY_MS + 1_000);
    w.here.inner().poke();
    gate.reached();
    assert!(w.here.snapshot_uploading(&w.repo));

    // Call sleeping() on another thread while the periodic upload is mid-flight.
    let sleeper = w.here.clone();
    let handle = std::thread::spawn(move || sleeper.sleeping(SETTLE));
    std::thread::sleep(Duration::from_millis(50));
    gate.release();
    assert!(handle.join().unwrap());

    // Exactly one begin_segment call happened (no duplicate concurrent upload).
    let begin_calls = w
        .server
        .state()
        .calls
        .iter()
        .filter(|(m, p)| *m == Method::Post && p.ends_with("/segments"))
        .count();
    assert_eq!(begin_calls, 1);
    assert!(w.work_snapshot().0.is_some());
}

#[test]
fn a_cleared_snapshot_keeps_its_stream_through_the_grace_and_retries_a_failed_delete() {
    let w = SnapWorld::new("failed-delete");
    fs::write(w.repo.join("wip.rs"), "pub fn wip() {}\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    let first_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();

    // Remove the untracked edit so the checkout becomes clean and pushed, then make DELETE fail.
    fs::remove_file(w.repo.join("wip.rs")).unwrap();
    w.server.state().fail_delete_transcript = true;

    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    w.here
        .sessions_here(vec![w.row(false, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    // The record clears at once; the stream it named waits out its grace.
    assert!(w.work_snapshot().0.is_none());
    assert!(w.server.state().transcripts[&first_stream]
        .removed_at
        .is_none());

    // Past the grace the delete fails and backs off, keeping it journaled.
    let engine = w.here.inner().slot().engine.clone().unwrap();
    w.clock
        .advance(crate::account_sync::sessions::SUPERSEDED_KEPT_MS);
    feed_taken_in(&w.here, &w.clock, w.clock.now());
    w.here.run_snapshots_now();
    until("failed delete backs off", || {
        engine.stream_delete_retry().unwrap().0.is_some()
    });
    assert!(w.server.state().transcripts[&first_stream]
        .removed_at
        .is_none());
    assert!(engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .contains(&first_stream));

    // Allow DELETE to succeed, advance past backoff -> the stream goes.
    w.server.state().fail_delete_transcript = false;
    w.clock.advance(15 * 60_000);
    w.here.run_snapshots_now();
    until("stream deleted after delete retry", || {
        w.server.state().transcripts[&first_stream]
            .removed_at
            .is_some()
    });

    // Subsequent edit uploads onto a brand-new stream id.
    fs::write(w.repo.join("after.rs"), "pub fn after() {}\n").unwrap();
    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    w.here
        .sessions_here(vec![w.row(true, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));
    let second_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(second_stream, first_stream);
}

#[test]
fn storage_summary_avoids_transcript_list_until_streams_requested() {
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("storage-lazy");
    fs::write(w.repo.join("work.txt"), "hello lazy storage\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    w.server.state().calls.clear();
    let summary = w.here.storage_view(false).unwrap();
    assert!(summary.used_bytes > 0);
    assert!(summary.streams.is_empty());
    let list_calls_before = w
        .server
        .state()
        .calls
        .iter()
        .filter(|(m, p)| *m == Method::Get && p == "transcripts")
        .count();
    assert_eq!(list_calls_before, 0, "summary should not list transcripts");

    let full = w.here.storage_view(true).unwrap();
    assert_eq!(full.streams.len(), 1);
    let list_calls_after = w
        .server
        .state()
        .calls
        .iter()
        .filter(|(m, p)| *m == Method::Get && p == "transcripts")
        .count();
    assert_eq!(list_calls_after, 1);
}

#[test]
fn failed_delete_during_partial_failure_keeps_good_snapshot_and_retries_delete() {
    use crate::account_crypto::envelope::{open_segment, SegmentPlace};

    let w = SnapWorld::new("failed-delete-partial");
    fs::write(w.repo.join("good.rs"), "pub fn good() {}\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    let good_snap = w.work_snapshot().0.expect("first snapshot should succeed");
    let good_stream: Id = good_snap.stream.as_ref().unwrap().parse().unwrap();

    // Prepare a 3+ segment snapshot and fail both segment 3 and DELETE (offline).
    let mut state: u64 = 987654321;
    let payload: Vec<u8> = (0..14 * 1024)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 56) as u8
        })
        .collect();
    fs::write(w.repo.join("blob.bin"), &payload).unwrap();
    w.here.set_snapshot_limits(SnapshotLimits {
        max_file_bytes: 1024 * 1024,
        max_snapshot_bytes: 1024 * 1024,
        segment_bytes: 4096,
        ..SnapshotLimits::default()
    });
    w.server.state().fail_segment_seq = Some(3);
    w.server.state().fail_delete_transcript = true;

    w.clock.advance(5_000);
    w.here
        .sessions_here(vec![w.row(false, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    // The previous good snapshot and work record MUST remain completely intact!
    assert_eq!(w.work_snapshot().0.unwrap().stream, good_snap.stream);
    let aborted_id = {
        let s = w.server.state();
        assert!(
            s.transcripts[&good_stream].removed_at.is_none(),
            "previous good snapshot must stay live"
        );
        let aborted = s
            .transcripts
            .keys()
            .copied()
            .find(|id| *id != good_stream)
            .expect("aborted partial stream exists on server");
        assert!(
            s.transcripts[&aborted].removed_at.is_none(),
            "delete failed while offline so aborted stream is still pending delete"
        );
        aborted
    };
    let engine = w.here.inner().slot().engine.clone().unwrap();
    // The list leaves out a stream whose lock a cleanup pass holds, if only to
    // find that its backoff has yet to run out.
    until("aborted stream listed for deletion", || {
        engine
            .pending_delete_streams()
            .unwrap()
            .contains(&aborted_id)
    });

    // Network recovers: advance past backoff so both pending delete and retry run.
    w.server.state().fail_delete_transcript = false;
    w.clock.advance(5 * 60_000);
    w.here.run_snapshots_now();
    until("retry uploads fresh stream and deletes aborted", || {
        let s = w.server.state();
        let current_stream = w
            .work_snapshot()
            .0
            .and_then(|snap| snap.stream)
            .and_then(|id| id.parse::<Id>().ok());
        current_stream.is_some_and(|id| id != good_stream && id != aborted_id)
            && s.transcripts[&aborted_id].removed_at.is_some()
    });
    // The good snapshot it replaced goes once its grace has passed.
    assert!(w.server.state().transcripts[&good_stream]
        .removed_at
        .is_none());
    w.clock
        .advance(crate::account_sync::sessions::SUPERSEDED_KEPT_MS);
    feed_taken_in(&w.here, &w.clock, w.clock.now());
    w.here.run_snapshots_now();
    until("replaced snapshot deleted", || {
        w.server.state().transcripts[&good_stream]
            .removed_at
            .is_some()
            && engine.pending_delete_streams().unwrap().is_empty()
    });

    // Verify the final fresh stream decrypts to a valid git bundle.
    let fresh_id: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let keys = engine.epoch_keys().unwrap();
    let account_id = engine.account_id();
    let reassembled = {
        let s = w.server.state();
        let t = &s.transcripts[&fresh_id];
        let mut out = Vec::new();
        for &seq in t.segments.keys() {
            let sealed = s.objects.get(&(fresh_id, t.life, seq)).unwrap();
            let place = SegmentPlace {
                account: &account_id,
                session: &fresh_id,
                seq,
                base: true,
            };
            out.extend_from_slice(&open_segment(&keys, &place, sealed).unwrap());
        }
        out
    };
    let bundle_file = w._home.join("retry-after-failed-delete.bundle");
    fs::write(&bundle_file, &reassembled).unwrap();
    let out = crate::git::command(&w.repo)
        .args(["bundle", "verify", &bundle_file.to_string_lossy()])
        .output()
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn restart_with_partial_base_on_recorded_stream_uploads_cleanly_on_fresh_stream() {
    use crate::account_crypto::envelope::{open_segment, SegmentPlace};
    use crate::account_crypto::wire::{Bytes, Segment};

    let w = SnapWorld::new("restart-partial-base");
    fs::write(w.repo.join("v1.rs"), "pub fn v1() {}\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    let old_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();

    // Inject an abandoned partial `more=true` segment on `old_stream` (simulating
    // an interrupted multi-segment upload before a process crash).
    {
        let mut s = w.server.state();
        let committed = s.now;
        let t = s.transcripts.get_mut(&old_stream).unwrap();
        let life = t.life;
        t.last = 2;
        t.open_base = Some(2);
        t.base_bytes = 64;
        t.bytes += 64;
        t.segments.insert(
            2,
            Segment {
                seq: 2,
                size: 64,
                sha256: Bytes(vec![0u8; 32]),
                epoch: 1,
                base: true,
                more: true,
                committed,
            },
        );
        s.objects.insert((old_stream, life, 2), vec![0xAA; 64]);
    }

    // Simulate a restart: clear in-memory checkout state so hydration reloads
    // `stream = Some(old_stream)` from the persisted `work` record.
    w.here.inner().slot().snapshots.checkouts.clear();
    w.here.inner().slot().snapshots.seen_sessions.clear();

    fs::write(w.repo.join("v2.rs"), "pub fn v2() {}\n").unwrap();
    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    w.here
        .sessions_here(vec![w.row(true, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));

    let new_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(
        new_stream, old_stream,
        "post-restart upload must use a fresh stream id instead of appending to partial base"
    );
    let engine = w.here.inner().slot().engine.clone().unwrap();
    assert!(engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .contains(&old_stream));

    // Verify the new stream decrypts cleanly to a valid git bundle.
    let keys = engine.epoch_keys().unwrap();
    let account_id = engine.account_id();
    let reassembled = {
        let s = w.server.state();
        let t = &s.transcripts[&new_stream];
        assert!(t.removed_at.is_none());
        let mut out = Vec::new();
        for &seq in t.segments.keys() {
            let sealed = s.objects.get(&(new_stream, t.life, seq)).unwrap();
            let place = SegmentPlace {
                account: &account_id,
                session: &new_stream,
                seq,
                base: true,
            };
            out.extend_from_slice(&open_segment(&keys, &place, sealed).unwrap());
        }
        out
    };
    let bundle_file = w._home.join("restart-fresh.bundle");
    fs::write(&bundle_file, &reassembled).unwrap();
    let out = crate::git::command(&w.repo)
        .args(["bundle", "verify", &bundle_file.to_string_lossy()])
        .output()
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn restart_retries_persisted_pending_delete_stream() {
    let w = SnapWorld::new("restart-pending-delete");
    fs::write(w.repo.join("v1.rs"), "pub fn v1() {}\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();

    let first_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();

    // Upload a second snapshot, so `first_stream` is persisted to
    // `sync.json`'s `pending_delete_streams`, and fail its delete once its
    // grace has passed.
    fs::write(w.repo.join("v2.rs"), "pub fn v2() {}\n").unwrap();
    w.server.state().fail_delete_transcript = true;
    w.clock.advance(5_000);
    w.here
        .sessions_here(vec![w.row(false, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));

    let second_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(second_stream, first_stream);
    assert!(w.server.state().transcripts[&first_stream]
        .removed_at
        .is_none());
    let old_engine = w.here.inner().slot().engine.clone().unwrap();
    w.here.woke();
    w.clock
        .advance(crate::account_sync::sessions::SUPERSEDED_KEPT_MS);
    feed_taken_in(&w.here, &w.clock, w.clock.now());
    w.here.run_snapshots_now();
    until("failed delete backs off", || {
        old_engine.stream_delete_retry().unwrap().0.is_some()
    });
    assert!(w.server.state().transcripts[&first_stream]
        .removed_at
        .is_none());
    // The journal itself, not `pending_delete_streams`, which leaves out a
    // stream while another pass holds its stripe to probe or claim it.
    assert!(old_engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .contains(&first_stream));

    // Simulate a full process restart (brand-new AccountHere, no open sessions
    // reported yet) after the network recovers: the saved backoff still applies.
    w.server.state().fail_delete_transcript = false;
    let restarted = w.restart();
    let (retry_at, _) = old_engine.stream_delete_retry().unwrap();
    if let Some(retry_at) = retry_at {
        w.clock
            .advance(retry_at.saturating_sub(w.clock.now()).saturating_add(1));
    }
    feed_taken_in(&restarted, &w.clock, w.clock.now());
    restarted.run_snapshots_now();
    until(
        "restarted instance deletes persisted pending stream",
        || {
            w.server.state().transcripts[&first_stream]
                .removed_at
                .is_some()
        },
    );
    let new_engine = restarted.inner().slot().engine.clone().unwrap();
    until("pending delete journal cleared", || {
        new_engine
            .folder()
            .peek()
            .unwrap()
            .pending_delete_streams
            .is_empty()
    });
    assert!(w.server.state().transcripts[&second_stream]
        .removed_at
        .is_none());
}

fn conversation_world(name: &str) -> (SnapWorld, Arc<Engine>, String) {
    let world = SnapWorld::new(name);
    let engine = world.here.inner().slot().engine.clone().unwrap();
    let project = engine.project_id(&world.identity).unwrap();
    let session = crate::account_sync::sessions::SessionHere {
        token: "conversation-token".into(),
        project: project.clone(),
        title: None,
        harness: "claude-code".into(),
        conversation: None,
        harness_account: None,
        started: Some(T0),
        last_turn: Some(T0),
        running: false,
        work: None,
    };
    engine.sessions_here(&[session], &[], &[], T0).unwrap();
    (world, engine, project)
}

fn taken_file(root: &Path) -> crate::carry::TakenOut {
    crate::carry::TakenOut {
        root: root.into(),
        entries: vec![crate::carry::Entry {
            path: crate::carry::RelativePath::new("session.jsonl").unwrap(),
            growth: crate::carry::Growth::Append,
            content: crate::carry::Content::File,
        }],
    }
}

fn publish_conversation_test(
    engine: &Engine,
    project: &str,
    checkpoint: &crate::account_sync::conversations::Checkpoint,
) -> bool {
    let mut checkpoint = checkpoint.clone();
    checkpoint.interrupted = false;
    engine
        .publish_conversation(
            "conversation-token",
            project,
            &checkpoint,
            &crate::carry::Conversation::new(1, serde_json::json!({"id":"conversation"})),
            &crate::carry::Version::new("2.1.0"),
            &crate::carry::Origin {
                project_root: "/repo".into(),
                folder: "/repo".into(),
                home: "/home/user".into(),
                platform: crate::carry::Platform::current(),
            },
            &[],
            T0,
        )
        .unwrap()
        .is_some()
}

/// Whether the pending delete journal holds `stream`. `pending_delete_streams`
/// leaves out a stream whose lock stripe is held, and a child process forked
/// by another test while a lease was open holds that stripe until it execs.
fn journaled(engine: &Engine, stream: Option<crate::account_crypto::wire::Id>) -> bool {
    engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .contains(&stream.unwrap())
}

fn conversation_archive(
    w: &SnapWorld,
    checkpoint: &crate::account_sync::conversations::Checkpoint,
    seq: u32,
) -> Vec<(serde_json::Value, Vec<u8>)> {
    let stream = checkpoint.stream.unwrap();
    let state = w.server.state();
    let seg = &state.transcripts[&stream].segments[&seq];
    let cipher = &state.objects[&(stream, 0, seq)];
    let bytes = open_segment(
        &w.keys,
        &SegmentPlace {
            account: &id(1),
            session: &stream,
            seq,
            base: seg.base,
        },
        cipher,
    )
    .unwrap();
    let mut input = bytes.as_slice();
    let mut result = Vec::new();
    while !input.is_empty() {
        let count = u32::from_be_bytes(input[..4].try_into().unwrap()) as usize;
        let header: serde_json::Value = serde_json::from_slice(&input[4..4 + count]).unwrap();
        input = &input[4 + count..];
        let count = header["length"].as_u64().unwrap() as usize;
        result.push((header, input[..count].to_vec()));
        input = &input[count..];
    }
    result
}

#[test]
fn conversation_upload_appends_complete_lines_rebases_rewrites_and_deletes_on_archive() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("conversation-appends");
    // The test checks the cleanup queue, so only its own pass may drain it.
    let held = hold_worker(&w.here);
    fs::write(w._home.join("session.jsonl"), b"first\npartial").unwrap();
    fs::write(w._home.join("credentials.json"), b"never upload").unwrap();
    let taken = taken_file(&w._home);
    let (first, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut Checkpoint::default(),
    )
    .unwrap();
    assert!(
        engine.pending_delete_streams().unwrap().is_empty(),
        "active upload is protected from cleanup"
    );
    assert!(publish_conversation_test(&engine, &project, &first));
    drop(lease);
    let (_, mut previous) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    assert_eq!(previous.files["session.jsonl"].length, 6);
    let archive = conversation_archive(&w, &first, 1);
    assert_eq!(archive.len(), 1);
    assert_eq!(archive[0].1, b"first\n");
    assert_eq!(w.here.storage().unwrap().used_bytes, first.bytes);

    fs::write(w._home.join("session.jsonl"), b"first\npartial done\nnext").unwrap();
    let (second, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut previous,
    )
    .unwrap();
    assert_eq!(second.stream, first.stream);
    assert_eq!(second.parts.len(), 2);
    assert!(publish_conversation_test(&engine, &project, &second));
    drop(lease);
    let archive = conversation_archive(&w, &second, 2);
    assert_eq!(archive[0].0["offset"], 6);
    assert_eq!(archive[0].1, b"partial done\n");
    assert!(!w.server.state().transcripts[&second.stream.unwrap()].segments[&2].base);

    let (_, mut previous) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    fs::write(w._home.join("session.jsonl"), b"changed\n").unwrap();
    let (third, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut previous,
    )
    .unwrap();
    assert_ne!(third.stream, second.stream);
    assert!(publish_conversation_test(&engine, &project, &third));
    drop(lease);
    assert!(journaled(&engine, second.stream));
    let orphan = id(99);
    {
        let mut locked = engine.folder().lock().unwrap();
        locked
            .state
            .conversations
            .values_mut()
            .next()
            .unwrap()
            .stream = Some(orphan);
        locked.save().unwrap();
    }
    engine
        .forget_sessions_here(&["conversation-token".into()], T0 + 1)
        .unwrap();
    assert!(
        journaled(&engine, Some(orphan)),
        "checkpoint-only stream is queued too"
    );
    assert!(journaled(&engine, third.stream));
    assert!(engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .is_none());
    assert!(!publish_conversation_test(&engine, &project, &third));
    drop(held);
    w.here.run_snapshots_now();
    until("archived conversation removed", || {
        w.server.state().transcripts[&third.stream.unwrap()]
            .removed_at
            .is_some()
    });
}

#[test]
fn conversation_upload_interrupted_append_keeps_published_prefix_and_recovers_after_restart() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("conversation-restart");
    let path = w._home.join("session.jsonl");
    fs::write(&path, b"first\n").unwrap();
    let taken = taken_file(&w._home);
    let (first, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut Checkpoint::default(),
    )
    .unwrap();
    assert!(publish_conversation_test(&engine, &project, &first));
    drop(lease);
    let (_, mut previous) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    // Two frames ensure the failure happens after an append committed.
    let mut body = vec![b'x'; 9 * 1024 * 1024];
    body[..6].copy_from_slice(b"first\n");
    body.push(b'\n');
    fs::write(&path, body).unwrap();
    w.server.state().fail_segment_seq = Some(3);
    assert!(transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut previous
    )
    .is_err());
    let (_, persisted) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    assert!(persisted.interrupted);
    assert_eq!(persisted.parts, first.parts);
    assert_eq!(conversation_archive(&w, &first, 1)[0].1, b"first\n");
    engine.flush(T0 + 50_000, true).unwrap();
    let record = w
        .server
        .state()
        .records
        .iter()
        .find(|((kind, _), _)| kind == "session")
        .unwrap()
        .1
        .clone();
    let body = crate::account_crypto::envelope::open_record(
        &w.keys,
        &crate::account_crypto::envelope::RecordPlace {
            account: &id(1),
            kind: &record.kind,
            id: &record.id,
            version: record.version,
            schema: record.schema,
        },
        &record.body.as_ref().unwrap().0,
    )
    .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let published = &body["fields"]["stream"]["v"];
    assert_eq!(published["id"], first.stream.unwrap().to_string());
    assert_eq!(published["seq"], 1);
    let transcript = engine.api().transcript(&first.stream.unwrap()).unwrap();
    assert_eq!(
        transcript.segments.len(),
        2,
        "one append committed beyond the published bound"
    );
    let parts: Vec<_> = transcript
        .segments
        .iter()
        .map(|segment| (segment.seq, segment.sha256.0.as_slice().try_into().unwrap()))
        .collect();
    let bound = published["seq"].as_u64().unwrap() as u32;
    let head = crate::account_crypto::envelope::transcript_head(
        &first.stream.unwrap(),
        parts.iter().copied().filter(|(seq, _)| *seq <= bound),
    );
    let hex = |head: [u8; 32]| -> String { head.iter().map(|b| format!("{b:02x}")).collect() };
    assert_eq!(published["head"], hex(head));
    assert_ne!(
        published["head"],
        hex(crate::account_crypto::envelope::transcript_head(
            &first.stream.unwrap(),
            parts
        ))
    );

    let restarted = w.restart();
    let next_engine = restarted.inner().slot().engine.clone().unwrap();
    let (_, mut persisted) = next_engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    let (next, lease) = transfer(
        &next_engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut persisted,
    )
    .unwrap();
    assert_ne!(first.stream, next.stream);
    assert!(publish_conversation_test(&next_engine, &project, &next));
    drop(lease);
    assert_eq!(next.files["session.jsonl"].length, 9 * 1024 * 1024 + 1);
}

#[test]
fn conversation_upload_replace_files_and_removed_entries_require_a_fresh_base() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    use crate::carry::{Content, Entry, Growth, RelativePath};
    let (w, engine, project) = conversation_world("conversation-replace");
    // The test checks the cleanup queue, so only its own pass may drain it.
    let _held = hold_worker(&w.here);
    fs::write(w._home.join("session.jsonl"), b"first\n").unwrap();
    let mut taken = taken_file(&w._home);
    taken.entries.push(Entry {
        path: RelativePath::new("tool-result.txt").unwrap(),
        growth: Growth::Replace,
        content: Content::Bytes(b"result one".to_vec()),
    });
    let (first, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut Checkpoint::default(),
    )
    .unwrap();
    assert!(publish_conversation_test(&engine, &project, &first));
    drop(lease);
    let (_, mut previous) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    taken.entries[1].content = Content::Bytes(b"result two".to_vec());
    let (second, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut previous,
    )
    .unwrap();
    assert_ne!(first.stream, second.stream);
    assert!(publish_conversation_test(&engine, &project, &second));
    drop(lease);
    let (_, mut previous) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    taken.entries.pop();
    let (third, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut previous,
    )
    .unwrap();
    assert_ne!(second.stream, third.stream);
    assert_eq!(third.files.len(), 1);
    drop(lease);
    assert!(
        journaled(&engine, third.stream),
        "unpublished base is recoverable garbage"
    );
    engine
        .set_stream_delete_retry((Some(T0 + 60_000), 3))
        .unwrap();
    let restarted = w.restart();
    assert_eq!(
        restarted
            .inner()
            .slot()
            .engine
            .as_ref()
            .unwrap()
            .stream_delete_retry()
            .unwrap(),
        (Some(T0 + 60_000), 3)
    );
}

mod conversation_worker_fixture {
    use super::*;
    use crate::adapter::{Description, Harness, LaunchCtx, Surface};
    use crate::carry::*;
    use std::collections::HashMap;
    struct TestCarrier(Description, PathBuf, Arc<AtomicU64>);
    impl Harness for TestCarrier {
        fn describe(&self) -> &Description {
            &self.0
        }
        fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
            None
        }
        fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
            Err("no process".into())
        }
        fn resume(&self, ctx: &LaunchCtx, id: &str) -> Result<Surface, String> {
            self.launch(ctx, id)
        }
        fn carry(&self) -> Option<&dyn Carry> {
            Some(self)
        }
    }
    impl Carry for TestCarrier {
        fn conversation(&self, _: &CarryCtx, id: &str, _: &Path) -> Result<Conversation, Error> {
            self.2.fetch_add(1, Ordering::SeqCst);
            Ok(Conversation::new(1, serde_json::json!({"id":id})))
        }
        fn version(&self, _: &CarryCtx) -> Result<Version, Error> {
            Ok(Version::new("1.0.0"))
        }
        fn can_place(&self, _: &Version, _: &Version) -> CanPlace {
            CanPlace::No("no placement".into())
        }
        fn take_out(&self, _: &CarryCtx, _: &Conversation) -> Result<TakenOut, Error> {
            Ok(taken_file(&self.1))
        }
        fn place(
            &self,
            _: &CarryCtx,
            _: &Carried,
            _: &Origin,
            _: &Target,
            _: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
        ) -> Result<Placed, Error> {
            Err(Error::Unavailable("no placement".into()))
        }
        fn unplace(&self, _: &CarryCtx, _: &Receipt) -> Result<(), Error> {
            Ok(())
        }
    }
    pub(super) fn registry(files: &Path, exports: Arc<AtomicU64>) -> crate::adapter::Registry {
        let mut description = crate::claude_harness::CLAUDE_CODE_HARNESS.clone();
        description.id = "test-carrier".into();
        let mut registry = crate::adapter::Registry::default();
        registry
            .register(Arc::new(TestCarrier(
                description,
                files.to_path_buf(),
                exports,
            )))
            .unwrap();
        registry
    }
    pub(super) fn prepare(w: &SnapWorld, running: bool) -> (Arc<Engine>, SessionRow) {
        let engine = w.here.inner().slot().engine.clone().unwrap();
        let mut row = w.row(running, Some(T0));
        row.harness = "test-carrier".into();
        // Hold rows without scheduling git work; the worker's input remains the
        // same input the ordinary session record pass supplies.
        {
            let mut slot = w.here.inner().slot();
            slot.held.rows = vec![row.clone()];
            slot.held.writing = true;
        }
        let project = engine.project_id(&w.identity).unwrap();
        engine
            .sessions_here(
                &[crate::account_sync::sessions::SessionHere {
                    token: row.token.clone(),
                    project: project.clone(),
                    title: None,
                    harness: row.harness.clone(),
                    conversation: row.conversation.clone(),
                    harness_account: None,
                    started: Some(T0),
                    last_turn: Some(T0),
                    running,
                    work: None,
                }],
                &[],
                &[],
                T0,
            )
            .unwrap();
        (engine, row)
    }
}

#[test]
fn conversation_upload_worker_obeys_turns_throttle_switches_and_durable_backoff() {
    let files = Scratch::new("conversation-worker-files");
    let path = files.join("session.jsonl");
    fs::write(&path, b"one\n").unwrap();
    let exports = Arc::new(AtomicU64::new(0));
    let registry = conversation_worker_fixture::registry(&files, exports.clone());
    let w = SnapWorld::with_registry("conversation-worker", registry);
    let (engine, mut row) = conversation_worker_fixture::prepare(&w, true);
    let run = |row: &SessionRow| {
        w.here.inner().slot().held.rows = vec![row.clone()];
        w.here.inner().upload_conversations();
        until("conversation worker ended", || {
            !w.here.inner().slot().conversations_working
        });
    };
    let mut missing = row.clone();
    missing.harness_account = Some("missing-account".into());
    run(&missing);
    assert_eq!(
        exports.load(Ordering::SeqCst),
        0,
        "missing named account never falls back to the default export"
    );
    assert!(engine
        .conversation_checkpoint(&row.token)
        .unwrap()
        .unwrap()
        .1
        .stream
        .is_none());
    run(&row);
    let checkpoint = || {
        engine
            .conversation_checkpoint(&row.token)
            .unwrap()
            .unwrap()
            .1
    };
    assert_eq!(checkpoint().parts.len(), 1);
    fs::write(&path, b"one\ntwo\n").unwrap();
    run(&row);
    assert_eq!(checkpoint().parts.len(), 1);
    w.clock.advance(3 * 60_000);
    run(&row);
    assert_eq!(checkpoint().parts.len(), 2);
    fs::write(&path, b"one\ntwo\nthree\n").unwrap();
    row.running = false;
    run(&row);
    assert_eq!(checkpoint().parts.len(), 3);
    fs::write(&path, b"one\ntwo\nthree\nfour\n").unwrap();
    row.last_turn = Some(w.clock.now());
    w.server.state().rate_limit_segment = Some(30);
    run(&row);
    let failed = checkpoint();
    assert!(!failed.interrupted);
    assert!(failed.retry_at >= w.clock.now() + 30_000);
    assert_eq!(failed.parts.len(), 3);
    run(&row);
    assert_eq!(checkpoint(), failed);
    w.clock.advance(
        failed
            .retry_at
            .saturating_sub(w.clock.now())
            .saturating_add(1),
    );
    w.server.state().rate_limit_segment = None;
    run(&row);
    assert_eq!(checkpoint().stream, failed.stream);
    fs::write(&path, b"one\ntwo\nthree\nfour\npartial").unwrap();
    row.last_turn = Some(w.clock.now());
    run(&row);
    let partial = checkpoint();
    assert!(partial.files["session.jsonl"].observed_length > partial.files["session.jsonl"].length);
    let requests = || {
        w.fake
            .sent()
            .iter()
            .filter(|r| r.path().starts_with("/v1/transcripts/") || r.path() == "/v1/account")
            .count()
    };
    let before = requests();
    w.clock.advance(3 * 60_000);
    run(&row);
    assert_eq!(
        checkpoint(),
        partial,
        "idle partial line keeps its checkpoint untouched"
    );
    assert_eq!(
        requests(),
        before,
        "idle partial line makes no account request"
    );
    // Closing a running row retains a final export without retaining the window.
    row.running = true;
    w.here.inner().slot().held.rows = vec![row.clone()];
    fs::write(&path, b"one\ntwo\nthree\nfour\npartial done\n").unwrap();
    w.here.window_closed();
    w.here.inner().upload_conversations();
    until("closed row exported", || {
        !w.here.inner().slot().conversations_working
    });
    assert_eq!(
        checkpoint().files["session.jsonl"].length,
        fs::metadata(&path).unwrap().len()
    );
    engine
        .switch(
            crate::account_sync::kinds::Part::Sessions,
            false,
            w.clock.now(),
        )
        .unwrap();
    assert!(engine
        .conversation_checkpoint(&row.token)
        .unwrap()
        .is_none());
    let before = w.server.state().objects.len();
    run(&row);
    assert_eq!(w.server.state().objects.len(), before);
}

#[test]
fn conversation_upload_respects_account_quota_and_project_opt_in() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("conversation-quota");
    fs::write(w._home.join("session.jsonl"), b"conversation\n").unwrap();
    w.server.state().storage_limit = 1;
    assert!(transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken_file(&w._home),
        &mut Checkpoint::default()
    )
    .is_err());
    assert!(w.server.state().objects.is_empty());
    assert!(engine.folder().peek().unwrap().conversations.is_empty());
    assert!(engine.pending_delete_streams().unwrap().is_empty());
    assert!(engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap()
        .1
        .stream
        .is_none());
    engine
        .set_project_sync(&w.identity, "chord", false, T0 + 1)
        .unwrap();
    assert!(engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .is_none());
    assert!(!publish_conversation_test(
        &engine,
        &project,
        &Checkpoint::default()
    ));
}

#[test]
fn first_snapshot_segment_refusal_leaves_no_phantom_delete_or_backoff() {
    let w = SnapWorld::new("snapshot-first-refusal");
    fs::write(w.repo.join("change.txt"), b"work\n").unwrap();
    w.server.state().rate_limit_segment = Some(30);
    w.server.state().fail_delete_transcript = true;
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(SETTLE));
    let engine = w.here.inner().slot().engine.clone().unwrap();
    assert!(w.server.state().transcripts.is_empty());
    assert!(engine.pending_delete_streams().unwrap().is_empty());
    assert_eq!(engine.stream_delete_retry().unwrap(), (None, 0));
    assert!(!w.fake.sent().iter().any(|request| request.method
        == crate::account_signin::http::Method::Delete
        && request.path().starts_with("/v1/transcripts/")));
}

#[test]
fn a_new_replace_file_is_appended_without_reuploading_the_conversation() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    use crate::carry::{Content, Entry, Growth, RelativePath};
    let (w, engine, project) = conversation_world("conversation-new-tool-result");
    fs::write(w._home.join("session.jsonl"), b"one\n").unwrap();
    let mut taken = taken_file(&w._home);
    let (first, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut Checkpoint::default(),
    )
    .unwrap();
    assert!(publish_conversation_test(&engine, &project, &first));
    drop(lease);
    let (_, mut checkpoint) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    taken.entries.push(Entry {
        path: RelativePath::new("tool-results/one.txt").unwrap(),
        growth: Growth::Replace,
        content: Content::Bytes(b"new result".to_vec()),
    });
    let (next, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut checkpoint,
    )
    .unwrap();
    assert_eq!(next.stream, first.stream);
    let frame = conversation_archive(&w, &next, 2);
    assert_eq!(frame.len(), 1);
    assert_eq!(frame[0].0["path"], "tool-results/one.txt");
    assert_eq!(frame[0].0["offset"], 0);
    assert_eq!(frame[0].1, b"new result");
    assert!(!w.server.state().transcripts[&first.stream.unwrap()].segments[&2].base);
    drop(lease);
}

#[test]
fn an_evicted_or_missing_conversation_stream_starts_a_fresh_base() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("conversation-evicted");
    fs::write(w._home.join("session.jsonl"), b"one\n").unwrap();
    let taken = taken_file(&w._home);
    let (first, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut Checkpoint::default(),
    )
    .unwrap();
    assert!(publish_conversation_test(&engine, &project, &first));
    drop(lease);
    for missing in [false, true] {
        let (_, mut checkpoint) = engine
            .conversation_checkpoint("conversation-token")
            .unwrap()
            .unwrap();
        let old = checkpoint.stream.unwrap();
        engine.api().delete_transcript(&old).unwrap();
        if missing {
            w.server.state().transcripts.remove(&old);
        }
        let (next, lease) = transfer(
            &engine,
            "conversation-token",
            &project,
            "source",
            &taken,
            &mut checkpoint,
        )
        .unwrap();
        assert_ne!(next.stream, Some(old));
        assert_eq!(next.parts.len(), 1);
        assert_eq!(conversation_archive(&w, &next, 1)[0].1, b"one\n");
        assert!(publish_conversation_test(&engine, &project, &next));
        drop(lease);
    }
}

#[test]
fn rewriting_a_transcript_after_planning_keeps_the_published_head_unchanged() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("conversation-live-rewrite");
    let path = w._home.join("session.jsonl");
    fs::write(&path, b"one\n").unwrap();
    let taken = taken_file(&w._home);
    let (first, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut Checkpoint::default(),
    )
    .unwrap();
    assert!(publish_conversation_test(&engine, &project, &first));
    drop(lease);
    let (_, mut checkpoint) = engine
        .conversation_checkpoint("conversation-token")
        .unwrap()
        .unwrap();
    let before = checkpoint.clone();
    fs::write(&path, b"one\ntwo\n").unwrap();
    w.fake.before(move |request| {
        if request.path() == "/v1/account" {
            fs::write(&path, b"bad\nbad\n").unwrap();
        }
    });
    assert!(transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken,
        &mut checkpoint
    )
    .is_err());
    assert_eq!(
        engine
            .conversation_checkpoint("conversation-token")
            .unwrap()
            .unwrap()
            .1,
        before
    );
    assert_eq!(w.server.state().transcripts[&first.stream.unwrap()].last, 1);
}

#[test]
fn a_stale_conversation_worker_cannot_clear_a_new_accounts_queue_or_busy_flag() {
    use super::super::conversations::WorkerGuard;
    let w = SnapWorld::new("conversation-worker-generation");
    let old = w.here.inner().slot().engine.clone().unwrap();
    let restarted = w.restart();
    let next = restarted.inner().slot().engine.clone().unwrap();
    let generation = w.here.inner().slot().generation;
    for (replacement, next_generation) in [(old.clone(), generation + 1), (next, generation)] {
        let guard = WorkerGuard::new(w.here.inner().clone(), old.clone(), generation);
        let queued = w.row(false, Some(T0));
        {
            let mut slot = w.here.inner().slot();
            slot.engine = Some(replacement);
            slot.generation = next_generation;
            slot.conversations_working = true;
            slot.conversation_rows = Some(vec![queued.clone()]);
        }
        drop(guard);
        let slot = w.here.inner().slot();
        assert!(slot.conversations_working);
        assert_eq!(slot.conversation_rows, Some(vec![queued]));
    }
}

#[test]
fn starting_again_allows_uploads_while_the_old_worker_is_active() {
    use crate::account_api::fake::server::Gate;
    let files = Scratch::new("conversation-engine-replacement");
    fs::write(files.join("session.jsonl"), b"one\n").unwrap();
    let exports = Arc::new(AtomicU64::new(0));
    let w = SnapWorld::with_registry(
        "conversation-engine-replacement",
        conversation_worker_fixture::registry(&files, exports.clone()),
    );
    let (old, row) = conversation_worker_fixture::prepare(&w, true);
    let gate = Gate::on(&w.server, |request| request.path() == "/v1/account");
    w.here.inner().upload_conversations();
    gate.reached();
    assert!(w.here.inner().slot().conversations_working);
    w.here.inner().start().unwrap();
    let next = w.here.inner().slot().engine.clone().unwrap();
    assert!(!Arc::ptr_eq(&old, &next));
    assert!(!w.here.inner().slot().conversations_working);
    w.here.inner().upload_conversations();
    until("replacement worker publishes", || {
        !w.here.inner().slot().conversations_working
            && next
                .conversation_checkpoint(&row.token)
                .unwrap()
                .is_some_and(|(_, checkpoint)| checkpoint.stream.is_some())
    });
    assert!(exports.load(Ordering::SeqCst) >= 2);
    let old_lifetime = Arc::downgrade(&old);
    drop(old);
    gate.release();
    until("old worker and runner exit", || {
        old_lifetime.upgrade().is_none()
    });
    assert!(!w.here.inner().slot().conversations_working);
}

#[test]
fn an_idle_interrupted_upload_recovers_even_when_its_files_are_unchanged() {
    use super::super::conversations::transfer;
    let files = Scratch::new("conversation-idle-recovery");
    let mut bytes = vec![b'x'; 9 * 1024 * 1024];
    bytes.push(b'\n');
    fs::write(files.join("session.jsonl"), &bytes).unwrap();
    let w = SnapWorld::with_registry(
        "conversation-idle-recovery",
        conversation_worker_fixture::registry(&files, Arc::new(AtomicU64::new(0))),
    );
    let (engine, row) = conversation_worker_fixture::prepare(&w, false);
    w.here.inner().upload_conversations();
    until("idle conversation uploaded", || {
        !w.here.inner().slot().conversations_working
    });
    let (project, mut checkpoint) = engine.conversation_checkpoint(&row.token).unwrap().unwrap();
    assert!(!checkpoint.was_running);
    assert!(checkpoint.checked_at.is_some());
    let old = checkpoint.stream.unwrap();
    engine.api().delete_transcript(&old).unwrap();
    w.server.state().fail_segment_seq = Some(2);
    let source = checkpoint.source.clone();
    assert!(transfer(
        &engine,
        &row.token,
        &project,
        &source,
        &taken_file(&files),
        &mut checkpoint
    )
    .is_err());
    let (_, failed) = engine.conversation_checkpoint(&row.token).unwrap().unwrap();
    assert!(failed.interrupted);
    assert_eq!(failed.files, checkpoint.files);
    assert_eq!(failed.last_turn, row.last_turn);
    w.here.inner().upload_conversations();
    until("unchanged idle conversation recovered", || {
        !w.here.inner().slot().conversations_working
            && engine
                .conversation_checkpoint(&row.token)
                .unwrap()
                .is_some_and(|(_, next)| !next.interrupted && next.stream != Some(old))
    });
    let (_, recovered) = engine.conversation_checkpoint(&row.token).unwrap().unwrap();
    assert_eq!(recovered.files, failed.files);
    assert_eq!(recovered.parts.len(), 2);
}

#[test]
fn cleanup_does_not_delete_a_stream_adopted_after_candidate_selection() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("cleanup-adopted-stream");
    let held = hold_worker(&w.here);
    fs::write(w._home.join("session.jsonl"), b"one\n").unwrap();
    let (uploaded, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken_file(&w._home),
        &mut Checkpoint::default(),
    )
    .unwrap();
    // A scheduler can read the journal before the uploader adopts the stream,
    // then acquire its stripe only after publication and release of the lease.
    let candidates: Vec<_> = engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .iter()
        .copied()
        .collect();
    assert!(candidates.contains(&uploaded.stream.unwrap()));
    assert!(publish_conversation_test(&engine, &project, &uploaded));
    drop(lease);
    let generation = w.here.inner().slot().generation;
    w.here.inner().execute_snapshot_jobs(
        (&engine, generation),
        None,
        SnapshotLimits::default(),
        Vec::new(),
        (candidates, None),
        Vec::new(),
    );
    assert!(w.server.state().transcripts[&uploaded.stream.unwrap()]
        .removed_at
        .is_none());
    assert_eq!(w.here.storage().unwrap().used_bytes, uploaded.bytes);
    assert!(!w.fake.sent().iter().any(|request| request.method
        == crate::account_signin::http::Method::Delete
        && request.path() == format!("/v1/transcripts/{}", uploaded.stream.unwrap())));
    drop(held);
}

#[test]
fn cleanup_completion_preserves_a_newer_persisted_delete_backoff() {
    use super::super::conversations::transfer;
    use crate::account_api::fake::server::Gate;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("cleanup-newer-backoff");
    let held = hold_worker(&w.here);
    fs::write(w._home.join("session.jsonl"), b"one\n").unwrap();
    let (uploaded, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken_file(&w._home),
        &mut Checkpoint::default(),
    )
    .unwrap();
    drop(lease);
    let stream = uploaded.stream.unwrap();
    let gate = Gate::on(&w.server, move |request| {
        request.method == crate::account_signin::http::Method::Delete
            && request.path() == format!("/v1/transcripts/{stream}")
    });
    let inner = w.here.inner().clone();
    let worker_engine = engine.clone();
    // A child process forked on another thread can briefly hold a copy of
    // the stream's stripe lock, and a pass that finds the stripe locked
    // leaves the stream for the next, so passes run until one deletes it.
    let worker = std::thread::spawn(move || {
        let generation = inner.slot().generation;
        for _ in 0..2_000 {
            inner.execute_snapshot_jobs(
                (&worker_engine, generation),
                None,
                SnapshotLimits::default(),
                Vec::new(),
                (vec![stream], None),
                Vec::new(),
            );
            if !journaled(&worker_engine, Some(stream)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    gate.reached();
    let newer = (Some(T0 + 60_000), 3);
    engine.set_stream_delete_retry(newer).unwrap();
    gate.release();
    worker.join().unwrap();
    assert_eq!(engine.stream_delete_retry().unwrap(), newer);
    assert!(w.server.state().transcripts[&stream].removed_at.is_some());
    drop(held);
}

#[test]
fn cleanup_does_not_clear_backoff_while_a_locked_stream_is_still_pending() {
    use super::super::conversations::transfer;
    use crate::account_sync::conversations::Checkpoint;
    let (w, engine, project) = conversation_world("cleanup-locked-pending");
    let held = hold_worker(&w.here);
    fs::write(w._home.join("session.jsonl"), b"one\n").unwrap();
    let (uploaded, lease) = transfer(
        &engine,
        "conversation-token",
        &project,
        "source",
        &taken_file(&w._home),
        &mut Checkpoint::default(),
    )
    .unwrap();
    // A different stripe lets one orphan finish while an upload stays leased.
    let orphan = Id::from([uploaded.stream.unwrap().as_bytes()[0].wrapping_add(1); 16]);
    engine.add_pending_delete_stream(orphan).unwrap();
    let retry = (Some(T0), 3);
    engine.set_stream_delete_retry(retry).unwrap();
    let generation = w.here.inner().slot().generation;
    w.here.inner().execute_snapshot_jobs(
        (&engine, generation),
        None,
        SnapshotLimits::default(),
        Vec::new(),
        (vec![orphan], None),
        Vec::new(),
    );
    assert!(
        engine.pending_delete_streams().unwrap().is_empty(),
        "the remaining entry is locked"
    );
    assert!(engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .contains(&uploaded.stream.unwrap()));
    assert_eq!(engine.stream_delete_retry().unwrap(), retry);
    drop(lease);
    drop(held);
}

#[test]
fn a_queued_delete_does_not_replace_a_running_persisted_backoff() {
    let (w, engine, _) = conversation_world("queued-delete-backoff");
    let running = (Some(T0 + 60_000), 3);
    engine.set_stream_delete_retry(running).unwrap();
    assert_eq!(
        engine
            .start_stream_delete_backoff((Some(T0 + 1_000), 1))
            .unwrap(),
        running
    );
    assert_eq!(engine.stream_delete_retry().unwrap(), running);
    engine.set_stream_delete_retry((None, 0)).unwrap();
    assert_eq!(
        engine
            .start_stream_delete_backoff((Some(T0 + 1_000), 1))
            .unwrap(),
        (Some(T0 + 1_000), 1)
    );
    drop(w);
}

/// Takes a snapshot of the checkout after writing `file` into it, before a
/// sleep, and answers it once the sessions pass the new row sets off has
/// ended.
fn snapshot_with(w: &SnapWorld, file: &str, running: bool) -> WorkSnapshot {
    fs::write(w.repo.join(file), format!("// {file}\n")).unwrap();
    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    w.here
        .sessions_here(vec![w.row(running, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(SETTLE));
    w.here.woke();
    sessions_written(w);
    w.work_snapshot().0.expect("a snapshot")
}

/// Waits for a sessions pass to end at the clock's present time. Each pass
/// notes its rows for snapshots, and a running row clears the checkout's
/// turn-end trigger, so a pass still to come would undo a trigger a test
/// sets after it. The clock moved on since the last pass, so one is due.
fn sessions_written(w: &SnapWorld) {
    let now = w.clock.now();
    until("the sessions pass ended", || {
        let slot = w.here.inner().slot();
        !slot.held.writing && slot.held.written_at == Some(now)
    });
}

fn stream_of(snap: &WorkSnapshot) -> Id {
    snap.stream.as_deref().unwrap().parse().unwrap()
}

/// When the journal lets the superseded `stream` be deleted, if it holds it.
fn not_before(engine: &Engine, stream: &Id) -> Option<u64> {
    let state = engine.folder().peek().unwrap();
    state
        .pending_delete_streams
        .contains(stream)
        .then(|| state.stream_delete_not_before.get(stream).copied())
        .flatten()
}

fn fetchable(engine: &Engine, snap: &WorkSnapshot) -> bool {
    super::super::streams::fetch_stream(
        engine.api(),
        &engine.epoch_keys().unwrap(),
        &engine.account_id(),
        &stream_of(snap),
        snap.head.as_deref().unwrap(),
        u64::MAX,
        &|| false,
    )
    .is_ok()
}

/// Runs the pending-delete pass once, as the snapshot worker runs it, with
/// the clock at `now` and the moves having taken in a feed read begun at
/// `fed`.
fn sweep(here: &AccountHere, now: u64, fed: Option<u64>) {
    let engine = here.inner().slot().engine.clone().unwrap();
    let tasks = engine.stream_tasks(now, fed).unwrap();
    let generation = here.inner().slot().generation;
    here.inner().execute_snapshot_jobs(
        (&engine, generation),
        None,
        SnapshotLimits::default(),
        Vec::new(),
        (tasks.pending_deletes, fed),
        Vec::new(),
    );
}

/// Has `here`'s runner read the feed and its moves look take that read in,
/// as the watcher does, once a read begun at or after `since` is in.
fn feed_taken_in(here: &AccountHere, clock: &Clock, since: u64) {
    let runner = here.inner().slot().runner.clone().expect("a runner");
    runner.focused(clock.now());
    until("the feed read", || {
        runner.last_synced().is_some_and(|at| at >= since)
    });
    clock.advance(super::super::afterwards::MOVES_EVERY_MS + 1);
    here.inner().poke();
    until("the moves took the feed in", || {
        super::super::afterwards::moves_taken_in(&here.inner().slot()).is_some_and(|at| at >= since)
    });
}

/// Runs the snapshot scheduler once and waits for its worker to end.
fn cleanup(here: &AccountHere) {
    until("snapshot worker idle", || {
        !here.inner().slot().snapshots.working
    });
    here.run_snapshots_now();
    until("snapshot worker idle", || {
        !here.inner().slot().snapshots.working
    });
}

/// A job for the world's checkout, as the scheduler makes one.
fn job_for(w: &SnapWorld) -> SnapJob {
    let slot = w.here.inner().slot();
    let (checkout, entry) = slot
        .snapshots
        .checkouts
        .iter()
        .next()
        .expect("the checkout is known");
    SnapJob {
        checkout: checkout.clone(),
        project_id: entry.project_id.clone(),
        work_id: entry.work_id.clone(),
        worktree: entry.worktree.clone(),
        last_key: None,
    }
}

const GRACE: u64 = crate::account_sync::sessions::SUPERSEDED_KEPT_MS;

#[test]
fn a_superseded_stream_is_fetchable_through_its_grace_and_deleted_after() {
    let w = SnapWorld::new("superseded-grace");
    let first = snapshot_with(&w, "v1.rs", true);
    let second = snapshot_with(&w, "v2.rs", false);
    let replaced_at = w.clock.now();
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    assert_ne!(stream_of(&first), stream_of(&second));
    let due = replaced_at + GRACE;
    assert_eq!(not_before(&engine, &stream_of(&first)), Some(due));

    w.clock.advance(due - 1 - w.clock.now());
    sweep(&w.here, due - 1, Some(due - 1));
    assert!(fetchable(&engine, &first), "deleted inside its grace");
    // Its time has come, but no feed read since has had its moves acted on.
    w.clock.advance(1);
    sweep(&w.here, due, Some(due - 1));
    assert!(
        fetchable(&engine, &first),
        "deleted before the feed was read"
    );

    sweep(&w.here, due, Some(due));
    assert!(!fetchable(&engine, &first), "kept past its grace");
    let state = engine.folder().peek().unwrap();
    assert!(state.pending_delete_streams.is_empty());
    assert!(state.stream_delete_not_before.is_empty());
    assert!(fetchable(&engine, &second));
    drop(held);
}

#[test]
fn the_scheduler_deletes_a_superseded_stream_once_a_later_feed_read_is_taken_in() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("superseded-scheduled");
    let first = snapshot_with(&w, "v1.rs", true);
    let second = snapshot_with(&w, "v2.rs", false);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let due = not_before(&engine, &stream_of(&first)).expect("journaled");

    // Past its time, with no feed read answering, the scheduler keeps it.
    let gate = Gate::on(&w.server, |request| {
        request.method == Method::Get && request.path().starts_with("/v1/changes")
    });
    w.clock.advance(due - w.clock.now() + 60_000);
    cleanup(&w.here);
    assert!(fetchable(&engine, &first));

    gate.release();
    feed_taken_in(&w.here, &w.clock, due);
    cleanup(&w.here);
    until("the superseded stream deleted", || {
        w.server.state().transcripts[&stream_of(&first)]
            .removed_at
            .is_some()
    });
    assert!(fetchable(&engine, &second));
}

#[test]
fn the_delete_retry_waits_for_not_before_and_spares_the_stream_work_names() {
    let w = SnapWorld::new("retry-not-before");
    let first = snapshot_with(&w, "v1.rs", true);
    let second = snapshot_with(&w, "v2.rs", false);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let (first_id, second_id) = (stream_of(&first), stream_of(&second));
    let due = not_before(&engine, &first_id).expect("journaled with a time");
    // An aborted stream journaled without a time, and the stream the `work`
    // record names, journaled as a stale entry would be. A retry is due.
    let orphan = Id::from([first_id.as_bytes()[0].wrapping_add(1); 16]);
    engine.add_pending_delete_stream(orphan).unwrap();
    engine.add_pending_delete_stream(second_id).unwrap();
    engine
        .set_stream_delete_retry((Some(w.clock.now()), 2))
        .unwrap();
    let now = w.clock.now();

    let listed = engine.stream_tasks(now, Some(now)).unwrap().pending_deletes;
    assert!(!listed.contains(&first_id), "{listed:?}");
    // The pass checks the time again for a stream handed to it anyway.
    let generation = w.here.inner().slot().generation;
    w.here.inner().execute_snapshot_jobs(
        (&engine, generation),
        None,
        SnapshotLimits::default(),
        Vec::new(),
        (vec![first_id, orphan, second_id], Some(now)),
        Vec::new(),
    );
    let state = engine.folder().peek().unwrap();
    let journal = &state.pending_delete_streams;
    assert!(fetchable(&engine, &first));
    assert!(journal.contains(&first_id));
    assert!(!journal.contains(&orphan), "an orphan waits for nothing");
    assert!(fetchable(&engine, &second));
    assert!(
        !journal.contains(&second_id),
        "the named stream stays journaled"
    );

    w.clock.advance(due - w.clock.now());
    sweep(&w.here, due, Some(due));
    assert!(!fetchable(&engine, &first));
    assert!(fetchable(&engine, &second));
    drop(held);
}

#[test]
fn cleanup_after_a_restart_waits_for_the_first_feed_read() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("restart-before-feed");
    let first = snapshot_with(&w, "v1.rs", true);
    let second = snapshot_with(&w, "v2.rs", false);
    let old = hold_worker(&w.here);
    let runner = w.here.inner().slot().runner.take();
    if let Some(runner) = runner {
        let _ = super::super::stop_apart(runner).join();
    }
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let due = not_before(&engine, &stream_of(&first)).expect("journaled");
    let orphan = Id::from([stream_of(&first).as_bytes()[0].wrapping_add(1); 16]);
    engine.add_pending_delete_stream(orphan).unwrap();

    // Chord starts again past the stream's time, and its first feed read
    // does not answer before cleanup runs.
    w.clock.advance(due - w.clock.now() + 60_000);
    let gate = Gate::on(&w.server, |request| {
        request.method == Method::Get && request.path().starts_with("/v1/changes")
    });
    let restarted = w.restart_unsettled();
    gate.reached();
    let again = restarted.inner().slot().engine.clone().unwrap();
    assert_eq!(not_before(&again, &stream_of(&first)), Some(due));
    cleanup(&restarted);
    assert!(fetchable(&again, &first));
    assert!(
        !again
            .folder()
            .peek()
            .unwrap()
            .pending_delete_streams
            .contains(&orphan),
        "an aborted stream waits for no feed"
    );

    gate.release();
    feed_taken_in(&restarted, &w.clock, due);
    cleanup(&restarted);
    until("the superseded stream deleted", || {
        w.server.state().transcripts[&stream_of(&first)]
            .removed_at
            .is_some()
    });
    assert!(fetchable(&again, &second));
    drop(old);
}

#[test]
fn a_stream_superseded_again_inside_its_grace_is_still_deleted_at_its_own_time() {
    let w = SnapWorld::new("superseded-twice");
    let first = snapshot_with(&w, "v1.rs", true);
    let second = snapshot_with(&w, "v2.rs", false);
    let third = snapshot_with(&w, "v3.rs", false);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let first_due = not_before(&engine, &stream_of(&first)).expect("journaled");
    let second_due = not_before(&engine, &stream_of(&second)).expect("journaled");
    assert!(first_due < second_due);

    w.clock.advance(first_due - w.clock.now());
    sweep(&w.here, first_due, Some(first_due));
    assert!(!fetchable(&engine, &first));
    assert!(fetchable(&engine, &second));

    w.clock.advance(second_due - w.clock.now());
    sweep(&w.here, second_due, Some(second_due));
    assert!(!fetchable(&engine, &second));
    assert!(fetchable(&engine, &third));
    drop(held);
}

#[test]
fn the_grace_of_a_replaced_stream_starts_when_its_replacement_is_published() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("grace-from-publication");
    let first = snapshot_with(&w, "v1.rs", true);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    fs::write(w.repo.join("v2.rs"), "// v2.rs\n").unwrap();
    let job = job_for(&w);
    let taken_at = w.clock.now();
    let gate = Gate::on(&w.server, |request| {
        request.method == Method::Post && request.path().ends_with("/segments")
    });
    let upload = {
        let (engine, clock) = (engine.clone(), w.clock.clone());
        std::thread::spawn(move || run_one_job(&engine, &job, SnapshotLimits::default(), &*clock))
    };

    // The upload takes as long as the grace.
    gate.reached();
    w.clock.advance(GRACE);
    let published_at = w.clock.now();
    gate.release();
    let JobDone::Uploaded { .. } = upload.join().unwrap() else {
        panic!("the snapshot did not upload");
    };
    assert_eq!(w.work_snapshot().0.unwrap().at, taken_at);
    assert_eq!(
        not_before(&engine, &stream_of(&first)),
        Some(published_at + GRACE)
    );
    sweep(&w.here, published_at, Some(published_at));
    assert!(fetchable(&engine, &first));
    drop(held);
}

#[test]
fn overlapping_publications_each_journal_the_stream_the_record_named() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("overlapping-publications");
    let first = snapshot_with(&w, "v1.rs", true);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    fs::write(w.repo.join("v2.rs"), "// v2.rs\n").unwrap();
    let job = job_for(&w);
    let gate = Gate::on(&w.server, |request| {
        request.method == Method::Post && request.path().ends_with("/segments")
    });
    let upload = {
        let (engine, clock) = (engine.clone(), w.clock.clone());
        std::thread::spawn(move || run_one_job(&engine, &job, SnapshotLimits::default(), &*clock))
    };
    gate.reached();

    // Another publication replaces the first stream while this upload runs.
    w.clock.advance(1_000);
    let between_at = w.clock.now();
    let between = Id::from([0x5a; 16]);
    let snap = WorkSnapshot {
        stream: Some(between.to_string()),
        head: Some("00".repeat(32)),
        at: between_at,
        size: 1,
        too_large: false,
        left_out: Vec::new(),
        left_out_more: 0,
    };
    let job = job_for(&w);
    assert!(engine
        .set_work_snapshot(
            &job.work_id,
            &job.project_id,
            None,
            Some(&snap),
            true,
            between_at
        )
        .unwrap());

    w.clock.advance(1_000);
    let published_at = w.clock.now();
    gate.release();
    let JobDone::Uploaded { stream, .. } = upload.join().unwrap() else {
        panic!("the snapshot did not upload");
    };
    assert_eq!(
        w.work_snapshot().0.and_then(|s| s.stream),
        Some(stream.to_string())
    );
    assert_eq!(
        not_before(&engine, &stream_of(&first)),
        Some(between_at + GRACE)
    );
    assert_eq!(
        not_before(&engine, &between),
        Some(published_at + GRACE),
        "the record's own predecessor, not the one the job began with"
    );
    assert!(!engine
        .folder()
        .peek()
        .unwrap()
        .pending_delete_streams
        .contains(&stream));
    drop(held);
}

#[test]
fn a_snapshot_worker_that_panics_while_deleting_leaves_the_scheduler_free() {
    use crate::account_signin::http::Method;

    let w = SnapWorld::new("panic-while-deleting");
    let first = snapshot_with(&w, "v1.rs", true);
    snapshot_with(&w, "v2.rs", false);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let due = not_before(&engine, &stream_of(&first)).expect("journaled");
    let path = format!("/v1/transcripts/{}", stream_of(&first));
    let panicked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let once = panicked.clone();
    w.server.hook(move |request| {
        if request.method == Method::Delete
            && request.path() == path
            && !once.swap(true, Ordering::SeqCst)
        {
            panic!("the snapshot worker dies while deleting");
        }
    });
    w.clock.advance(due - w.clock.now() + 60_000);
    feed_taken_in(&w.here, &w.clock, due);

    // A snapshot of the checkout is due in the same pass as the delete.
    let before = w.work_snapshot().0.and_then(|snap| snap.stream);
    snapshot_due(&w, "v3.rs");
    drop(held);
    w.here.run_snapshots_now();
    until("the worker died", || panicked.load(Ordering::SeqCst));

    // A later pass, from the watcher or this one, can only delete the
    // stream and take the snapshot if the dead worker freed the scheduler,
    // the delete reservation and the checkout's upload flag.
    cleanup(&w.here);
    until("the next pass ran", || {
        w.server.state().transcripts[&stream_of(&first)]
            .removed_at
            .is_some()
            && w.work_snapshot().0.and_then(|snap| snap.stream) != before
    });
}

/// Sends once when dropped, a panic included.
struct SendOnDrop(std::sync::mpsc::Sender<()>);

impl Drop for SendOnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// Holds the next periodic worker for `engine` once it is admitted, until
/// `release` sends; `ended` hears when its run is over and its hold on the
/// scheduler let go, a panic included.
struct HeldRun {
    reached: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
    ended: std::sync::mpsc::Receiver<()>,
    key: usize,
}

impl HeldRun {
    fn on(engine: &Arc<Engine>) -> HeldRun {
        let (reach, reached) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let (end, ended) = std::sync::mpsc::channel();
        let gates = std::sync::Mutex::new(Some((reach, released, end)));
        let key = Arc::as_ptr(engine) as usize;
        super::AROUND_EXECUTE.lock().unwrap().insert(
            key,
            Arc::new(move |run: &mut dyn FnMut()| {
                let taken = gates.lock().unwrap().take();
                let Some((reach, released, end)) = taken else {
                    return run();
                };
                let _end = SendOnDrop(end);
                let _ = reach.send(());
                let _ = released.recv_timeout(Duration::from_secs(60));
                run();
            }),
        );
        HeldRun {
            reached,
            release,
            ended,
            key,
        }
    }
}

impl Drop for HeldRun {
    fn drop(&mut self) {
        super::AROUND_EXECUTE.lock().unwrap().remove(&self.key);
    }
}

/// Makes a snapshot of the world's one checkout due now.
fn snapshot_due(w: &SnapWorld, file: &str) {
    fs::write(w.repo.join(file), format!("// {file}\n")).unwrap();
    let now = w.clock.now();
    let mut slot = w.here.inner().slot();
    let entry = slot.snapshots.checkouts.values_mut().next().unwrap();
    entry.ran_since_snapshot = true;
    entry.turn_end_due = Some(now);
    entry.last_taken_at = None;
}

/// The account's generation moves on, and its worker holds the scheduler,
/// the delete reservation and the checkout's upload, as a replacement
/// account's worker would. Gives the stream the entry names.
fn a_newer_generation_holds_everything(w: &SnapWorld) -> Option<Id> {
    let mut slot = w.here.inner().slot();
    slot.generation += 1;
    slot.snapshots.working = true;
    slot.snapshots.deleting = true;
    let entry = slot.snapshots.checkouts.values_mut().next().unwrap();
    entry.uploading = true;
    entry.stream
}

fn assert_the_newer_holds_survive(w: &SnapWorld, stream: Option<Id>) {
    let slot = w.here.inner().slot();
    assert!(slot.snapshots.working, "the scheduler hold was freed");
    assert!(slot.snapshots.deleting, "the delete reservation was freed");
    let entry = slot.snapshots.checkouts.values().next().unwrap();
    assert!(entry.uploading, "the upload reservation was freed");
    assert_eq!(entry.stream, stream, "a stale completion updated the entry");
}

/// A periodic worker admitted with cleanup and an upload is held before its
/// run while the account's generation moves on and the newer generation
/// takes every hold. The old worker then runs, or dies deleting.
fn an_old_worker_held_before_its_run(name: &str, panics: bool) {
    use crate::account_signin::http::Method;

    let w = SnapWorld::new(name);
    let first = snapshot_with(&w, "v1.rs", true);
    snapshot_with(&w, "v2.rs", false);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let due = not_before(&engine, &stream_of(&first)).expect("journaled");
    if panics {
        let path = format!("/v1/transcripts/{}", stream_of(&first));
        w.server.hook(move |request| {
            if request.method == Method::Delete && request.path() == path {
                panic!("the old worker dies while deleting");
            }
        });
    }
    w.clock.advance(due - w.clock.now() + 60_000);
    feed_taken_in(&w.here, &w.clock, due);
    snapshot_due(&w, "v3.rs");

    let run = HeldRun::on(&engine);
    drop(held);
    w.here.run_snapshots_now();
    run.reached.recv_timeout(Duration::from_secs(60)).unwrap();
    {
        let slot = w.here.inner().slot();
        assert!(slot.snapshots.deleting, "the cleanup was not admitted");
        assert!(slot.snapshots.checkouts.values().all(|e| e.uploading));
    }

    let stream = a_newer_generation_holds_everything(&w);
    run.release.send(()).unwrap();
    run.ended.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_the_newer_holds_survive(&w, stream);
}

#[test]
fn an_old_worker_held_before_its_run_frees_none_of_a_newer_generations_holds() {
    an_old_worker_held_before_its_run("old-worker-runs", false);
}

#[test]
fn an_old_worker_that_panics_after_a_generation_change_frees_none_of_its_holds() {
    an_old_worker_held_before_its_run("old-worker-panics", true);
}

/// A periodic worker is uploading when the account's generation moves on
/// and the newer generation reserves the same checkout. The old upload
/// then ends, or dies.
fn a_generation_change_during_an_upload(name: &str, panics: bool) {
    use crate::account_signin::http::Method;

    let w = SnapWorld::new(name);
    snapshot_with(&w, "v1.rs", true);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let (reach, reached) = std::sync::mpsc::channel::<()>();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let gates = std::sync::Mutex::new(Some((reach, released)));
    w.server.hook(move |request| {
        if request.method == Method::Post && request.path().ends_with("/segments") {
            let taken = gates.lock().unwrap().take();
            if let Some((reach, released)) = taken {
                let _ = reach.send(());
                let _ = released.recv_timeout(Duration::from_secs(60));
                if panics {
                    panic!("the old upload dies");
                }
            }
        }
    });
    snapshot_due(&w, "v2.rs");

    let run = HeldRun::on(&engine);
    drop(held);
    w.here.run_snapshots_now();
    run.reached.recv_timeout(Duration::from_secs(60)).unwrap();
    run.release.send(()).unwrap();
    reached.recv_timeout(Duration::from_secs(60)).unwrap();

    let stream = a_newer_generation_holds_everything(&w);
    release.send(()).unwrap();
    run.ended.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_the_newer_holds_survive(&w, stream);
}

#[test]
fn an_upload_that_ends_after_a_generation_change_leaves_the_newer_reservation() {
    a_generation_change_during_an_upload("upload-ends-across-generations", false);
}

#[test]
fn an_upload_that_panics_after_a_generation_change_leaves_the_newer_reservation() {
    a_generation_change_during_an_upload("upload-panics-across-generations", true);
}

#[test]
fn a_flush_that_fails_to_start_frees_only_the_uploads_it_reserved() {
    let w = SnapWorld::new("flush-refused");
    snapshot_with(&w, "v1.rs", true);
    let held = hold_worker(&w.here);
    let engine = w.here.inner().slot().engine.clone().unwrap();
    let (busy, fresh) = {
        let mut slot = w.here.inner().slot();
        let (busy, entry) = slot.snapshots.checkouts.iter_mut().next().unwrap();
        // Another worker is uploading this checkout.
        entry.uploading = true;
        let mut other = entry.clone();
        let busy = busy.clone();
        // A second checkout the flush takes on itself.
        other.uploading = false;
        other.ran_since_snapshot = true;
        other.permanent_skip = false;
        other.retry_after = None;
        let fresh = w.repo.join("other-checkout");
        slot.snapshots.checkouts.insert(fresh.clone(), other);
        (busy, fresh)
    };
    super::REFUSE_FLUSH_SPAWN
        .lock()
        .unwrap()
        .insert(Arc::as_ptr(&engine) as usize);

    let flushed = w
        .here
        .inner()
        .flush_snapshots_within(Duration::from_secs(1), true, false);
    super::REFUSE_FLUSH_SPAWN
        .lock()
        .unwrap()
        .remove(&(Arc::as_ptr(&engine) as usize));
    assert!(!flushed);
    let slot = w.here.inner().slot();
    assert!(
        slot.snapshots.checkouts[&busy].uploading,
        "the other worker's upload was freed"
    );
    assert!(
        !slot.snapshots.checkouts[&fresh].uploading,
        "the flush kept its own reservation"
    );
    drop(slot);
    drop(held);
}
