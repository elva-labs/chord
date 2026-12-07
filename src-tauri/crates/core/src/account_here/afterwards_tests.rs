use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{api_as, Fake, BASE};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::AccountKeys;
use crate::account_here::snapshots::{run_one_job, JobDone, SnapJob};
use crate::account_here::AccountHere;
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::AccountStore;
use crate::account_sync::sessions::{SessionHere, WorkHere};
use crate::account_sync::Time;
use crate::events::testing::Recorder;
use crate::project::ProjectIdentity;
use crate::scratch::Scratch;
use crate::settings;
use crate::work_snapshot::SnapshotKey;

const T0: u64 = 1_764_316_800_000;
const TOKEN: &str = "6f1c2a9e-1b7d-4f0e-9a51-0c3d2e4f5a6b";
const OTHER: &str = "0b1c2d3e-4f50-4617-8293-a4b5c6d7e8f9";
const URL: &str = "https://github.com/elva-labs/chord.git";

struct Clock(AtomicU64);

impl Time for Clock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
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

fn store_for(home: &Path, key: &[u8; 16], keys: &EpochKeys, device: u8) -> AccountStore {
    let store = AccountStore::new(MemoryKeychain::default(), home);
    store.enter(&id(1)).unwrap();
    let mut bytes = *key;
    let key = AccountKey::from_bytes(&mut bytes);
    let aspk = key.derive(&id(1)).aspk();
    let keys = keys.clone();
    store
        .update(&id(1), |record| {
            record.set_key(key);
            record.set_chain(ChainEnd { epoch: 1, aspk }, keys)?;
            record.set_device(id(device), DeviceKeys::generate());
            record.set_tokens(tokens(device));
            Ok(())
        })
        .unwrap();
    store
}

fn identity() -> ProjectIdentity {
    ProjectIdentity::new("github.com/elva-labs/chord", None).unwrap()
}

/// This machine, device 2, was the home of a session in its checkout of
/// the project; machine `b`, device 3, continues it.
struct Moved {
    _server: Server,
    clock: Arc<Clock>,
    here: AccountHere,
    b: Engine,
    repo: PathBuf,
    project: String,
    // Last, so that the folders go once nothing writes to them.
    _home: HomeAfter,
    _b_home: Scratch,
}

struct HomeAfter {
    inner: std::sync::Weak<super::super::Inner>,
    _home: Scratch,
}

impl Drop for HomeAfter {
    fn drop(&mut self) {
        for _ in 0..1_000 {
            if self.inner.upgrade().is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Moved {
    fn drop(&mut self) {
        let runner = self.here.inner().slot().runner.take();
        if let Some(runner) = runner {
            let _ = super::super::stop_apart(runner).join();
        }
    }
}

impl Moved {
    fn new(name: &str) -> Self {
        let home = Scratch::new(&format!("moved-{name}"));
        let b_home = Scratch::new(&format!("moved-{name}-there"));
        let key = *AccountKey::generate().as_bytes();
        let keys = EpochKeys::first();
        let fake = Arc::new(Fake::default());
        let server = Server::default();
        server.serve(&fake);
        server.state().now = T0 / 1000;
        {
            let mut bytes = key;
            let secrets = AccountKey::from_bytes(&mut bytes).derive(&id(1));
            server.state().keys = Some(AccountKeys {
                aspk: secrets.aspk(),
                keyring: keyring::seal(&secrets.kek, &id(1), &keys),
                rotations: Vec::new(),
            });
        }
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::new(&home, sink.clone()));
        let clock = Arc::new(Clock(AtomicU64::new(T0)));
        let here = AccountHere::with_time(&home, settings, None, sink, clock.clone());
        here.connect(store_for(&home, &key, &keys, 2), fake.clone(), BASE)
            .unwrap();
        here.launch();
        until("sync running", || {
            matches!(here.overview().sync, crate::account_here::SyncView::Running)
        });

        let b_settings = Arc::new(settings::Store::new(&b_home, Arc::new(Recorder::default())));
        let b = Engine::new(
            &b_home,
            id(1),
            store_for(&b_home, &key, &keys, 3),
            Arc::new(api_as(&fake, 3)),
            b_settings,
        );
        b.start(T0 + 1).unwrap();
        b.set_project_sync(&identity(), "chord", true, T0 + 2)
            .unwrap();
        b.flush(T0 + 3, true).unwrap();
        let project = b.project_id(&identity()).unwrap();

        let remote = home.join("remote.git");
        fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "-q", "-b", "main"]);
        let repo = home.join("chord");
        fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "t@example.com"]);
        git(&repo, &["config", "user.name", "T"]);
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        fs::write(repo.join("src/lib.rs"), "pub fn one() {}\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "init"]);
        git(
            &repo,
            &["remote", "add", "origin", &remote.to_string_lossy()],
        );
        git(&repo, &["push", "-q", "origin", "main"]);
        git(&repo, &["remote", "set-url", "origin", URL]);
        git(&repo, &["checkout", "-qb", "feature"]);
        fs::write(repo.join("src/feature.rs"), "pub fn two() {}\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "feature"]);
        fs::write(repo.join("notes.txt"), "not committed\n").unwrap();
        let repo = dunce::canonicalize(&repo).unwrap();

        let moved = Moved {
            _home: HomeAfter {
                inner: Arc::downgrade(here.inner()),
                _home: home,
            },
            _b_home: b_home,
            _server: server,
            clock,
            here,
            b,
            repo,
            project,
        };
        moved.engine().pull(T0 + 4).unwrap();
        assert!(moved.engine().project_syncs(&moved.project).unwrap());
        moved
    }

    fn engine(&self) -> Arc<Engine> {
        self.here.inner().slot().engine.clone().unwrap()
    }

    fn row(&self, token: &str, running: bool, last_turn: u64) -> SessionRow {
        SessionRow {
            token: token.into(),
            project: self.repo.to_string_lossy().to_string(),
            title: Some("Storage meter".into()),
            harness: "test-carrier".into(),
            conversation: None,
            harness_account: None,
            started: Some(T0),
            last_turn: Some(last_turn),
            running,
            cwd: None,
        }
    }

    /// The window holds `rows`.
    fn hold(&self, rows: Vec<SessionRow>) {
        self.here.sessions_here(rows).unwrap();
    }

    /// This machine writes the session as its own, with a work snapshot
    /// of its checkout, and `b` continues it, taking that snapshot.
    /// Answers the snapshot's key.
    fn continue_there(&self) -> SnapshotKey {
        let engine = self.engine();
        let work_id = engine.work_id(&self.repo.to_string_lossy()).unwrap();
        engine
            .sessions_here(
                &[SessionHere {
                    token: TOKEN.into(),
                    project: self.project.clone(),
                    title: Some("Storage meter".into()),
                    harness: "test-carrier".into(),
                    conversation: Some("c0ffee".into()),
                    harness_account: None,
                    started: Some(T0),
                    last_turn: Some(T0 + 10),
                    running: false,
                    work: Some(work_id.clone()),
                }],
                &[],
                &[WorkHere {
                    id: work_id.clone(),
                    project: self.project.clone(),
                    worktree: None,
                    state: crate::work_state::read(&self.repo).unwrap(),
                }],
                T0 + 100,
            )
            .unwrap();
        let job = SnapJob {
            checkout: self.repo.clone(),
            project_id: self.project.clone(),
            work_id: work_id.clone(),
            worktree: None,
            last_key: None,
            stream: None,
        };
        let JobDone::Uploaded { key, .. } =
            run_one_job(&engine, &job, SnapshotLimits::default(), T0 + 300)
        else {
            panic!("the snapshot did not upload");
        };
        engine.flush(T0 + 400, true).unwrap();
        let (snap, _) = engine.work_snapshot_state(&work_id).unwrap();
        let snap = snap.unwrap();

        self.b.pull(T0 + 500).unwrap();
        let took = Took {
            head: key.head.clone(),
            tree: key.work_tree.clone(),
            staged: key.staged_tree.clone(),
            stream: snap.stream.clone(),
            stream_head: snap.head.clone(),
            at: Some(snap.at),
        };
        assert_eq!(
            self.b
                .claim_home_with(TOKEN, id(2), Some(&took), T0 + 1_000)
                .unwrap(),
            crate::account_sync::moving::Claim::Claimed
        );
        key
    }

    /// This machine reads the account again and looks for moves.
    fn see(&self) {
        self.engine().pull(T0 + 2_000).unwrap();
        self.tick();
    }

    fn tick(&self) {
        self.clock.0.fetch_add(MOVES_EVERY_MS + 1, Ordering::SeqCst);
        self.here.inner().poke();
    }

    fn view(&self) -> Option<MovedAwayView> {
        self.here
            .overview()
            .moved_away
            .into_iter()
            .find(|view| view.token == TOKEN)
    }

    /// Ticks until the move is acted on, and answers how.
    fn done(&self) -> MovedAwayView {
        for _ in 0..2_000 {
            if let Some(view) = self.view().filter(|view| view.stage == Stage::Done) {
                return view;
            }
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the move was never acted on: {:?}", self.view());
    }

    fn branch_at(&self, name: &str) -> String {
        git(&self.repo, &["rev-parse", &format!("refs/heads/{name}")])
    }

    fn kept_in_record(&self) -> Vec<String> {
        let engine = self.engine();
        let work_id = engine.work_id(&self.repo.to_string_lossy()).unwrap();
        engine.work_kept(&work_id)
    }
}

fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..4_000 {
        if holds() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never {what}");
}

#[test]
fn changes_made_here_after_the_snapshot_are_kept_and_the_work_taken_laid_back() {
    let moved = Moved::new("changes");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "written here later\n").unwrap();
    moved.see();

    let view = moved.done();
    let kept = view.kept.clone().expect("kept");
    assert!(kept.starts_with("chord/kept/feature-"), "{kept}");
    assert!(view.laid && !view.offer, "{view:?}");
    assert_eq!(view.machine_id, id(3).to_string());
    assert_eq!(view.at, T0 + 1_000);
    // The branch holds the later change; the tree is back to what `b` took.
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:notes.txt")]),
        "written here later"
    );
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "not committed\n"
    );
    assert_eq!(git(&moved.repo, &["branch", "--show-current"]), "feature");
    assert_eq!(moved.kept_in_record(), vec![kept]);
}

#[test]
fn commits_the_other_machine_did_not_get_are_kept_on_a_branch() {
    let moved = Moved::new("commits");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    let key = moved.continue_there();
    git(&moved.repo, &["add", "-A"]);
    git(&moved.repo, &["commit", "-qm", "later here"]);
    let later = git(&moved.repo, &["rev-parse", "HEAD"]);
    moved.see();

    let view = moved.done();
    let kept = view.kept.clone().expect("kept");
    assert_eq!(moved.branch_at(&kept), later);
    assert!(view.laid, "{view:?}");
    // The branch here has a commit the work lacks, so the work lands on a
    // branch beside it, and `feature` keeps its commit.
    assert_eq!(moved.branch_at("feature"), later);
    assert_eq!(
        git(&moved.repo, &["rev-parse", "HEAD"]),
        key.head.clone().unwrap()
    );
    assert_ne!(git(&moved.repo, &["branch", "--show-current"]), "feature");
}

#[test]
fn nothing_newer_here_keeps_nothing_and_lays_nothing() {
    let moved = Moved::new("nothing");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    let head = git(&moved.repo, &["rev-parse", "HEAD"]);
    moved.see();

    let view = moved.done();
    assert_eq!(view.kept, None);
    assert!(!view.laid && !view.offer, "{view:?}");
    assert_eq!(git(&moved.repo, &["rev-parse", "HEAD"]), head);
    assert!(git(&moved.repo, &["branch", "--list", "chord/kept/*"]).is_empty());
    assert!(moved.kept_in_record().is_empty());
}

#[test]
fn another_session_in_the_checkout_leaves_the_tree_and_offers_taking() {
    let moved = Moved::new("another");
    moved.hold(vec![
        moved.row(TOKEN, false, T0 + 10),
        moved.row(OTHER, false, T0 + 900),
    ]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "the other session's\n").unwrap();
    moved.see();

    let view = moved.done();
    let kept = view.kept.clone().expect("kept");
    assert!(!view.laid && view.offer, "{view:?}");
    assert!(view.why.as_deref().unwrap().contains("Another session"));
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "the other session's\n"
    );

    let taken = moved.here.take_newer_work(TOKEN).unwrap();
    assert!(taken.laid && !taken.offer, "{taken:?}");
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "not committed\n"
    );
    // What the tree held when it was taken is on a branch of its own too.
    let again = taken.kept.unwrap();
    assert_ne!(again, kept);
    assert_eq!(
        git(&moved.repo, &["show", &format!("{again}:notes.txt")]),
        "the other session's"
    );
    assert_eq!(moved.kept_in_record(), vec![kept, again]);
}

#[test]
fn a_turn_still_running_here_finishes_before_anything_is_kept() {
    let moved = Moved::new("running");
    moved.hold(vec![moved.row(TOKEN, true, T0 + 10)]);
    moved.continue_there();
    moved.see();
    until("the turn seen", || {
        moved.tick();
        moved.view().is_some_and(|view| view.stage == Stage::Turn)
    });
    assert!(git(&moved.repo, &["branch", "--list", "chord/kept/*"]).is_empty());

    // The turn writes a file and ends.
    fs::write(moved.repo.join("turn.txt"), "what the turn did\n").unwrap();
    moved.hold(vec![moved.row(TOKEN, false, T0 + 3_000)]);
    let view = moved.done();
    let kept = view.kept.expect("kept");
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:turn.txt")]),
        "what the turn did"
    );
    assert!(view.laid);
    assert!(!moved.repo.join("turn.txt").exists());
}

#[test]
fn a_move_is_acted_on_once_and_a_restart_mid_laying_offers_taking() {
    let moved = Moved::new("restart");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.see();
    let first = moved.done();
    assert_eq!(first.kept, None);

    // Read again from the state folder, as after a restart: a move done is
    // not acted on again, whatever the checkout holds now.
    moved.here.inner().slot().moves.read = false;
    fs::write(moved.repo.join("notes.txt"), "after it was done\n").unwrap();
    for _ in 0..5 {
        moved.tick();
        std::thread::sleep(Duration::from_millis(20));
    }
    until("no worker", || !moved.here.inner().slot().moves.working);
    assert!(git(&moved.repo, &["branch", "--list", "chord/kept/*"]).is_empty());

    // Chord stopped while laying: it is not laid again by itself.
    let path = moved.here.inner().moved_path();
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("\"done\"", "\"laying\"");
    fs::write(&path, text).unwrap();
    moved.here.inner().slot().moves.read = false;
    until("the stop read", || {
        moved.tick();
        moved
            .view()
            .is_some_and(|view| view.stage == Stage::Done && view.offer)
    });
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "after it was done\n"
    );
    assert!(moved.view().unwrap().why.unwrap().contains("Chord stopped"));
}

#[test]
fn a_checkout_mid_rebase_keeps_its_work_and_offers_taking() {
    let moved = Moved::new("rebase");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "mid rebase\n").unwrap();
    fs::create_dir_all(moved.repo.join(".git/rebase-merge")).unwrap();
    moved.see();

    let view = moved.done();
    assert!(view.kept.is_some());
    assert!(!view.laid && view.offer, "{view:?}");
    assert!(view.why.unwrap().contains("rebase"));
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "mid rebase\n"
    );
}

#[test]
fn a_held_index_lock_stops_laying_and_is_left_in_place() {
    let moved = Moved::new("lock");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "locked\n").unwrap();
    let lock = moved.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    moved.see();

    let view = moved.done();
    assert!(view.kept.is_some());
    assert!(!view.laid && view.offer, "{view:?}");
    assert!(lock.exists());
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "locked\n"
    );
}

#[test]
fn this_machine_no_longer_writes_a_session_that_went_on_elsewhere() {
    let moved = Moved::new("quiet");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.see();
    moved.done();

    let engine = moved.engine();
    let stamped = engine
        .sessions_here(
            &[SessionHere {
                token: TOKEN.into(),
                project: moved.project.clone(),
                title: Some("Renamed here".into()),
                harness: "test-carrier".into(),
                conversation: None,
                harness_account: None,
                started: Some(T0),
                last_turn: Some(T0 + 5_000),
                running: true,
                work: None,
            }],
            &[],
            &[],
            T0 + 5_000,
        )
        .unwrap();
    assert!(!stamped);
    engine.flush(T0 + 6_000, true).unwrap();
    moved.b.pull(T0 + 7_000).unwrap();
    assert!(moved.b.moved_away().unwrap().is_empty());
    let carried = engine.carrying(TOKEN).unwrap().unwrap();
    assert_eq!(carried.home, id(3));
}
