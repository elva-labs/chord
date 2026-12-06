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
        let settings = Arc::new(settings::Store::new(&home, sink.clone()));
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
        let store = AccountStore::new(self.keychain.clone(), &self._home);
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::new(&self._home, sink.clone()));
        let here = AccountHere::with_time(&self._home, settings, None, sink, self.clock.clone());
        here.connect(store, self.fake.clone(), BASE).unwrap();
        here.launch();
        until("restarted sync running", || {
            matches!(here.overview().sync, crate::account_here::SyncView::Running)
        });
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

    until("first snapshot uploaded", || w.work_snapshot().0.is_some());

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

    // The previous stream is deleted after the new stream committed, so only
    // the latest snapshot is live on the server, and `since` is cleared.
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.ending(Duration::from_secs(5)));
    let snap3 = w.work_snapshot().0.unwrap();
    let stream1: Id = snap1.stream.unwrap().parse().unwrap();
    let stream3: Id = snap3.stream.unwrap().parse().unwrap();
    assert_ne!(stream3, stream1);
    let s = w.server.state();
    assert!(s.transcripts[&stream1].removed_at.is_some());
    assert!(s.transcripts[&stream3].removed_at.is_none());
    assert_eq!(
        s.transcripts
            .values()
            .filter(|t| t.removed_at.is_none())
            .count(),
        1
    );
}

#[test]
fn storage_retention_and_eviction_update_server_and_overview() {
    let w = SnapWorld::new("storage");
    fs::write(w.repo.join("work.txt"), "hello storage\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));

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
    until("snapshot succeeds after recovery", || {
        w.work_snapshot().0.is_some()
    });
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    let handle = std::thread::spawn(move || sleeper.sleeping(Duration::from_secs(5)));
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
fn failed_clean_delete_keeps_record_until_retry_and_uses_fresh_stream_after() {
    let w = SnapWorld::new("failed-delete");
    fs::write(w.repo.join("wip.rs"), "pub fn wip() {}\n").unwrap();
    w.here.sessions_here(vec![w.row(true, Some(T0))]).unwrap();
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
    w.here.woke();

    // Because DELETE failed, the work record MUST still reference the stream.
    assert_eq!(
        w.work_snapshot().0.and_then(|s| s.stream).as_deref(),
        Some(first_stream.to_string().as_str())
    );

    // Allow DELETE to succeed, advance past backoff -> stream and record clear.
    w.server.state().fail_delete_transcript = false;
    w.clock.advance(5 * 60_000);
    w.here.run_snapshots_now();
    until("snapshot cleared after delete retry", || {
        w.work_snapshot().0.is_none()
    });
    assert!(w.server.state().transcripts[&first_stream]
        .removed_at
        .is_some());

    // Subsequent edit uploads onto a brand-new stream id.
    fs::write(w.repo.join("after.rs"), "pub fn after() {}\n").unwrap();
    w.clock.advance(MIN_INTERVAL_MS + 5_000);
    w.here
        .sessions_here(vec![w.row(true, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(engine
        .pending_delete_streams()
        .unwrap()
        .contains(&aborted_id));

    // Network recovers: advance past backoff so both pending delete and retry run.
    w.server.state().fail_delete_transcript = false;
    w.clock.advance(5 * 60_000);
    w.here.run_snapshots_now();
    until(
        "retry uploads fresh stream and deletes old & aborted",
        || {
            let s = w.server.state();
            let current_stream = w
                .work_snapshot()
                .0
                .and_then(|snap| snap.stream)
                .and_then(|id| id.parse::<Id>().ok());
            current_stream.is_some_and(|id| id != good_stream && id != aborted_id)
                && s.transcripts[&aborted_id].removed_at.is_some()
                && s.transcripts[&good_stream].removed_at.is_some()
        },
    );
    assert!(engine.pending_delete_streams().unwrap().is_empty());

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
    assert!(w.here.sleeping(Duration::from_secs(5)));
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
    assert!(w.here.sleeping(Duration::from_secs(5)));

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
    assert!(w.server.state().transcripts[&old_stream]
        .removed_at
        .is_some());

    // Verify the new stream decrypts cleanly to a valid git bundle.
    let engine = w.here.inner().slot().engine.clone().unwrap();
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
    assert!(w.here.sleeping(Duration::from_secs(5)));
    w.here.woke();

    let first_stream: Id = w
        .work_snapshot()
        .0
        .unwrap()
        .stream
        .unwrap()
        .parse()
        .unwrap();

    // Upload a second snapshot while DELETE fails so `first_stream` is
    // persisted to `sync.json`'s `pending_delete_streams`.
    fs::write(w.repo.join("v2.rs"), "pub fn v2() {}\n").unwrap();
    w.server.state().fail_delete_transcript = true;
    w.clock.advance(5_000);
    w.here
        .sessions_here(vec![w.row(false, Some(w.clock.now()))])
        .unwrap();
    assert!(w.here.sleeping(Duration::from_secs(5)));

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
    assert!(old_engine
        .pending_delete_streams()
        .unwrap()
        .contains(&first_stream));

    // Simulate a full process restart (brand-new AccountHere, no open sessions
    // reported yet) after the network recovers: persisted pending delete drains!
    w.server.state().fail_delete_transcript = false;
    let restarted = w.restart();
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
    assert!(new_engine.pending_delete_streams().unwrap().is_empty());
    assert!(w.server.state().transcripts[&second_stream]
        .removed_at
        .is_none());
}
