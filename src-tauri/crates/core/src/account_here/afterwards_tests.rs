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
use crate::account_here::snapshots::{run_one_job, At, JobDone, SnapJob};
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
    let store = AccountStore::new(MemoryKeychain::default(), &crate::home::dir(home));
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
    /// A third machine, for a session that goes on again from `b`.
    c: Engine,
    repo: PathBuf,
    project: String,
    /// The conversation the session's rows and record name.
    conversation: Option<String>,
    // Last, so that the folders go once nothing writes to them.
    _home: HomeAfter,
    _b_home: Scratch,
    _c_home: Scratch,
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
        let c_home = Scratch::new(&format!("moved-{name}-third"));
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
        let c_settings = Arc::new(settings::Store::new(&c_home, Arc::new(Recorder::default())));
        let c = Engine::new(
            &c_home,
            id(1),
            store_for(&c_home, &key, &keys, 4),
            Arc::new(api_as(&fake, 4)),
            c_settings,
        );
        c.start(T0 + 1).unwrap();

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
            _c_home: c_home,
            _server: server,
            clock,
            here,
            b,
            c,
            repo,
            project,
            conversation: None,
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
            conversation: self.conversation.clone(),
            harness_account: None,
            started: Some(T0),
            last_turn: Some(last_turn),
            running,
            cwd: None,
            starter: None,
            detached: None,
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
        let (key, snap) = self.publish_here();
        self.claim_there(&key, &snap);
        key
    }

    /// This machine writes the session as its own, with a work snapshot
    /// of its checkout. Answers the snapshot's key and the snapshot.
    fn publish_here(&self) -> (SnapshotKey, crate::work_snapshot::WorkSnapshot) {
        self.publish_sessions(&[TOKEN])
    }

    /// [`Self::publish_here`] for the sessions `tokens`, all in the checkout.
    /// Each is written as the window holds it from [`Self::row`], so a
    /// later pass of the window finds nothing of its own to write, and no
    /// write of it is left to meet `b`'s claim in a conflict.
    fn publish_sessions(
        &self,
        tokens: &[&str],
    ) -> (SnapshotKey, crate::work_snapshot::WorkSnapshot) {
        let engine = self.engine();
        let work_id = engine.work_id(&self.repo.to_string_lossy()).unwrap();
        let sessions: Vec<SessionHere> = tokens
            .iter()
            .map(|token| SessionHere {
                token: (*token).into(),
                project: self.project.clone(),
                title: Some("Storage meter".into()),
                harness: "test-carrier".into(),
                conversation: self.conversation.clone(),
                harness_account: None,
                started: Some(T0),
                last_turn: Some(T0 + 10),
                running: false,
                work: Some(work_id.clone()),
                starter: None,
                detached: None,
            })
            .collect();
        engine
            .sessions_here(
                &sessions,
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
        };
        let JobDone::Uploaded { key, .. } =
            run_one_job(&engine, &job, SnapshotLimits::default(), &At(T0 + 300))
        else {
            panic!("the snapshot did not upload");
        };
        engine.flush(T0 + 400, true).unwrap();
        let (snap, _) = engine.work_snapshot_state(&work_id).unwrap();
        (key, snap.unwrap())
    }

    /// `b` continues the session, taking the snapshot `snap` of `key`.
    fn claim_there(&self, key: &SnapshotKey, snap: &crate::work_snapshot::WorkSnapshot) {
        self.claim_session(TOKEN, key, snap);
    }

    /// [`Self::claim_there`] for the session `token`.
    fn claim_session(
        &self,
        token: &str,
        key: &SnapshotKey,
        snap: &crate::work_snapshot::WorkSnapshot,
    ) {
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
                .claim_home_with(token, id(2), Some(&took), T0 + 1_000)
                .unwrap(),
            crate::account_sync::moving::Claim::Claimed
        );
    }

    /// `b`, the session's new home, changes a file in a clone of the
    /// checkout and publishes its work snapshot after the move.
    fn publish_there(&self, scratch: &Path) {
        let there = scratch.join("chord-there");
        git(
            scratch,
            &["clone", "-q", &self.repo.to_string_lossy(), "chord-there"],
        );
        git(&there, &["checkout", "-q", "feature"]);
        git(&there, &["remote", "set-url", "origin", URL]);
        fs::write(there.join("notes.txt"), "not committed\n").unwrap();
        fs::write(there.join("src/there.rs"), "pub fn three() {}\n").unwrap();
        let there = dunce::canonicalize(&there).unwrap();
        let work_id = self.b.work_id(&there.to_string_lossy()).unwrap();
        self.b
            .sessions_here(
                &[SessionHere {
                    token: TOKEN.into(),
                    project: self.project.clone(),
                    title: Some("Storage meter".into()),
                    harness: "test-carrier".into(),
                    conversation: Some("c0ffee".into()),
                    harness_account: None,
                    started: Some(T0),
                    last_turn: Some(T0 + 1_100),
                    running: false,
                    work: Some(work_id.clone()),
                    starter: None,
                    detached: None,
                }],
                &[],
                &[WorkHere {
                    id: work_id.clone(),
                    project: self.project.clone(),
                    worktree: None,
                    state: crate::work_state::read(&there).unwrap(),
                }],
                T0 + 1_200,
            )
            .unwrap();
        let job = SnapJob {
            checkout: there.clone(),
            project_id: self.project.clone(),
            work_id,
            worktree: None,
            last_key: None,
        };
        let JobDone::Uploaded { .. } =
            run_one_job(&self.b, &job, SnapshotLimits::default(), &At(T0 + 1_300))
        else {
            panic!("the snapshot there did not upload");
        };
        self.b.flush(T0 + 1_400, true).unwrap();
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
        self.done_where(|_| true)
    }

    /// Ticks until a move `wanted` accepts is acted on. Laying runs git
    /// many times over, which on a loaded machine takes minutes.
    /// The worker saves the move done before it lets the moves go, so it
    /// also waits for no worker to hold them, read after the view.
    fn done_where(&self, wanted: impl Fn(&MovedAwayView) -> bool) -> MovedAwayView {
        let deadline = std::time::Instant::now() + Duration::from_secs(180);
        while std::time::Instant::now() < deadline {
            if let Some(view) = self
                .view()
                .filter(|view| view.stage == Stage::Done && wanted(view))
            {
                if !self.here.inner().slot().moves.working {
                    return view;
                }
            }
            self.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the move was never acted on: {}", self.stalled());
    }

    /// What holds a move back, for a test that waited for it in vain: the
    /// move's view, what the account lists as moved away, the moves' and
    /// the snapshots' reservations, and whether the engine, the runner and
    /// the watch are there.
    fn stalled(&self) -> String {
        let view = self.view();
        let away = self.engine().moved_away().map(|away| {
            away.into_iter()
                .map(|one| (one.token, one.at, one.there.is_some()))
                .collect::<Vec<_>>()
        });
        let now = self.clock.now();
        let slot = self.here.inner().slot();
        let uploading: Vec<_> = slot
            .snapshots
            .checkouts
            .iter()
            .filter(|(_, snap)| snap.uploading)
            .map(|(checkout, _)| checkout.clone())
            .collect();
        format!(
            "view {view:?}; moved away {away:?}; moves working {}, acting {:?}, \
             checked at {:?}, entries {:?}; snapshots working {}, deleting {}, \
             uploading {uploading:?}; engine {}, runner {}, watching {}, poked {}; \
             clock {now}",
            slot.moves.working,
            slot.moves.acting,
            slot.moves.checked_at,
            slot.moves.entries,
            slot.snapshots.working,
            slot.snapshots.deleting,
            slot.engine.is_some(),
            slot.runner.is_some(),
            slot.watching,
            slot.poked,
        )
    }

    fn branch_at(&self, name: &str) -> String {
        git(&self.repo, &["rev-parse", &format!("refs/heads/{name}")])
    }

    /// Saves the move as Chord left it when it stopped at `stage`, and has
    /// it read again as after a restart. The watch thread reads the file
    /// under the slot lock, so it is written under that lock too, and no
    /// read sees it half written.
    fn stopped_at(&self, stage: &str) {
        let inner = self.here.inner();
        let path = inner.moved_path();
        let mut slot = inner.slot();
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("\"done\"", &format!("\"{stage}\""));
        fs::write(&path, text).unwrap();
        slot.moves.read = false;
    }

    fn kept_in_record(&self) -> Vec<String> {
        let engine = self.engine();
        let work_id = engine.work_id(&self.repo.to_string_lossy()).unwrap();
        engine.work_kept(&work_id)
    }
}

/// Waits until `holds`, as long as [`Moved::done`] waits, since what it
/// waits for may wait on laying.
fn until(what: &str, holds: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    while std::time::Instant::now() < deadline {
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
    assert!(view.laid && !view.laid_there && !view.offer, "{view:?}");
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
fn what_the_conversation_waited_on_here_is_let_go_at_once_it_went_on_there() {
    let mut moved = Moved::new("asks");
    moved.conversation = Some("c0ffee".into());
    let told = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    moved.here.on_went_elsewhere({
        let told = told.clone();
        move |conversation| told.lock().unwrap().push(conversation.to_string())
    });
    let file = crate::kept_asks::path(moved._home._home.path());
    let asked = |request: &str| crate::integrated::Event::QuestionAsked {
        request: request.into(),
        call: Some("toolu_1".into()),
        parent: None,
        questions: vec![crate::integrated::Question {
            header: None,
            question: "Which database?".into(),
            options: vec![],
            multiple: false,
            secret: false,
            other: true,
            optional: false,
        }],
        before_restart: false,
        mark: None,
    };
    crate::kept_asks::keep(&file, "c0ffee", &asked("q1")).unwrap();
    crate::kept_asks::keep(&file, "another", &asked("q2")).unwrap();
    // A turn still runs here, waiting on the question: the move is put
    // off, what the conversation waited on is not.
    moved.hold(vec![moved.row(TOKEN, true, T0 + 10)]);
    moved.continue_there();
    moved.see();
    until("the turn seen", || {
        moved.tick();
        moved.view().is_some_and(|view| view.stage == Stage::Turn)
            && !told.lock().unwrap().is_empty()
    });
    assert!(
        !crate::kept_asks::holds(&file, "c0ffee"),
        "answered on the machine it went on on alone"
    );
    assert!(crate::kept_asks::went(&file, "c0ffee"));
    assert!(crate::kept_asks::holds(&file, "another"));
    assert_eq!(*told.lock().unwrap(), ["c0ffee"]);

    // Once a move: a question the turn asks here after it is its own.
    crate::kept_asks::keep(&file, "c0ffee", &asked("q3")).unwrap();
    moved.hold(vec![moved.row(TOKEN, false, T0 + 20)]);
    moved.done();
    assert!(crate::kept_asks::holds(&file, "c0ffee"));
    assert_eq!(*told.lock().unwrap(), ["c0ffee"]);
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
fn a_file_changed_between_keeping_and_laying_is_kept_on_a_branch() {
    let moved = Moved::new("between");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    // Commits alone are kept before laying; a file written after that,
    // just before the lay, is kept by the lay under the index lock.
    git(&moved.repo, &["add", "-A"]);
    git(&moved.repo, &["commit", "-qm", "later here"]);
    let repo = moved.repo.clone();
    super::BEFORE_LAY.lock().unwrap().insert(
        moved.repo.clone(),
        Arc::new(move || fs::write(repo.join("saved.txt"), "saved meanwhile\n").unwrap()),
    );
    moved.see();

    let view = moved.done();
    super::BEFORE_LAY.lock().unwrap().remove(&moved.repo);
    assert!(view.laid, "{view:?}");
    let branches = git(
        &moved.repo,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/chord/kept/",
        ],
    );
    let holding: Vec<&str> = branches
        .lines()
        .filter(|name| {
            std::process::Command::new("git")
                .args(["show", &format!("{name}:saved.txt")])
                .current_dir(&moved.repo)
                .output()
                .is_ok_and(|out| out.status.success() && out.stdout == b"saved meanwhile\n")
        })
        .collect();
    assert_eq!(holding.len(), 1, "branches: {branches}");
    assert!(moved.kept_in_record().contains(&holding[0].to_string()));
    // The tip names the branch keeping the commits and the one keeping
    // the file.
    let kept = view.kept.clone().expect("kept");
    assert_eq!(branches.lines().count(), 2, "branches: {branches}");
    for name in branches.lines() {
        assert!(kept.split(" and ").any(|one| one == name), "{kept}");
    }
    assert!(!moved.repo.join("saved.txt").exists());
}

/// Ticks until the move to `machine` at `at` is acted on, and answers how.
fn done_at(moved: &Moved, machine: u8, at: u64) -> MovedAwayView {
    moved.done_where(|view| view.machine_id == id(machine).to_string() && view.at == at)
}

#[test]
fn a_session_that_goes_on_again_from_the_second_machine_stays_marked_here() {
    let moved = Moved::new("onward");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.see();
    let first = moved.done();
    assert_eq!(first.machine_id, id(3).to_string());
    // Written here after the first move: the third machine never had it.
    fs::write(moved.repo.join("notes.txt"), "written here later\n").unwrap();

    // `b` hands it on to `c`: the claim says it came from `b`, not here.
    moved.c.pull(T0 + 2_500).unwrap();
    assert_eq!(
        moved
            .c
            .claim_home_with(TOKEN, id(3), None, T0 + 3_000)
            .unwrap(),
        crate::account_sync::moving::Claim::Claimed
    );
    moved.engine().pull(T0 + 4_000).unwrap();
    let away = moved.engine().moved_away().unwrap();
    let one = away.iter().find(|one| one.token == TOKEN).expect("listed");
    assert!(!one.ours && one.took.is_none(), "{one:?}");

    let view = done_at(&moved, 4, T0 + 3_000);
    // What is here is kept, and nothing is laid by itself, since nothing
    // the third machine has was taken from here.
    assert!(!view.laid, "{view:?}");
    let kept = view.kept.clone().expect("kept");
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:notes.txt")]),
        "written here later"
    );
    // It is listed as the third machine's, to be brought back from there.
    let there = moved.engine().elsewhere().unwrap();
    assert!(there.iter().any(|one| one.token == TOKEN));
}

#[test]
fn a_session_that_came_back_and_went_again_is_acted_on_afresh() {
    let moved = Moved::new("again");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.see();
    let first = moved.done();
    assert_eq!(first.at, T0 + 1_000);

    // Continued back here: it is this machine's again.
    assert_eq!(
        moved
            .engine()
            .claim_home_with(TOKEN, id(3), None, T0 + 3_000)
            .unwrap(),
        crate::account_sync::moving::Claim::Claimed
    );
    until("the move is forgotten", || {
        moved.tick();
        moved.view().is_none()
    });

    // And on to `b` once more: a new move, acted on as one.
    moved.engine().flush(T0 + 3_500, true).unwrap();
    moved.b.pull(T0 + 4_000).unwrap();
    assert_eq!(
        moved
            .b
            .claim_home_with(TOKEN, id(2), None, T0 + 5_000)
            .unwrap(),
        crate::account_sync::moving::Claim::Claimed
    );
    moved.engine().pull(T0 + 6_000).unwrap();
    let view = done_at(&moved, 3, T0 + 5_000);
    assert_eq!(view.stage, Stage::Done);
}

#[test]
fn switching_the_project_s_sync_off_and_on_forgets_no_move() {
    let moved = Moved::new("switch");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "written here later\n").unwrap();
    moved.see();
    let first = moved.done();
    let kept = first.kept.clone().expect("kept");

    let engine = moved.engine();
    engine
        .set_project_sync(&identity(), "chord", false, T0 + 3_000)
        .unwrap();
    assert!(engine.moved_away().unwrap().is_empty());
    for _ in 0..5 {
        moved.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(moved.view().as_ref(), Some(&first));

    engine
        .set_project_sync(&identity(), "chord", true, T0 + 4_000)
        .unwrap();
    for _ in 0..5 {
        moved.tick();
        std::thread::sleep(Duration::from_millis(10));
    }
    // Acted on once: no second branch, nothing laid again.
    assert_eq!(moved.view().as_ref(), Some(&first));
    assert_eq!(
        git(
            &moved.repo,
            &[
                "branch",
                "--list",
                "chord/kept/*",
                "--format=%(refname:short)"
            ]
        ),
        kept
    );
}

#[test]
fn the_work_the_new_home_published_is_laid_here() {
    let scratch = Scratch::new("moved-published-b");
    let moved = Moved::new("published");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.publish_there(&scratch);
    moved.see();

    let view = moved.done();
    assert!(
        view.laid && view.laid_there && view.kept.is_none(),
        "the move was not laid as published from the other machine: {view:?}"
    );
    assert_eq!(
        fs::read_to_string(moved.repo.join("src/there.rs")).unwrap(),
        "pub fn three() {}\n"
    );
}

#[test]
fn an_index_lock_held_a_moment_does_not_stop_the_work_being_laid() {
    let scratch = Scratch::new("moved-published-locked-b");
    let moved = Moved::new("published-locked");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.publish_there(&scratch);
    // A git or an editor in the checkout holds the index's lock for longer
    // than a second while the move is acted on.
    let lock = moved.repo.join(".git/index.lock");
    fs::write(&lock, "").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2_500));
        fs::remove_file(lock).unwrap();
    });
    moved.see();

    let view = moved.done();
    release.join().unwrap();
    assert!(view.laid && view.laid_there, "{view:?}");
    assert_eq!(
        fs::read_to_string(moved.repo.join("src/there.rs")).unwrap(),
        "pub fn three() {}\n"
    );
}

#[test]
fn the_work_the_new_home_published_is_laid_over_newer_work_kept_here() {
    let scratch = Scratch::new("moved-published-newer-b");
    let moved = Moved::new("published-newer");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "written here later\n").unwrap();
    moved.publish_there(&scratch);
    moved.see();

    let view = moved.done();
    assert!(view.laid, "{view:?}");
    let kept = view.kept.clone().expect("kept");
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:notes.txt")]),
        "written here later"
    );
    assert_eq!(
        fs::read_to_string(moved.repo.join("src/there.rs")).unwrap(),
        "pub fn three() {}\n"
    );
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "not committed\n"
    );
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

    // Not while the other session is in a turn in the checkout.
    moved.hold(vec![
        moved.row(TOKEN, false, T0 + 10),
        moved.row(OTHER, true, T0 + 900),
    ]);
    let refused = moved.here.take_newer_work(TOKEN).unwrap_err();
    assert!(refused.contains("working in this checkout"), "{refused}");
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "the other session's\n"
    );
    moved.hold(vec![
        moved.row(TOKEN, false, T0 + 10),
        moved.row(OTHER, false, T0 + 900),
    ]);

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
    assert!(view.laid, "{view:?}");
    let kept = view.kept.expect("kept");
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:turn.txt")]),
        "what the turn did"
    );
    assert!(!moved.repo.join("turn.txt").exists());
}

#[test]
fn a_snapshot_of_the_checkout_waits_until_the_move_is_acted_on() {
    let moved = Moved::new("snapshot-waits");
    moved.hold(vec![moved.row(TOKEN, true, T0 + 10)]);
    moved.continue_there();
    let engine = moved.engine();
    let work_id = engine.work_id(&moved.repo.to_string_lossy()).unwrap();
    let stream = || {
        engine
            .work_snapshot_state(&work_id)
            .unwrap()
            .0
            .and_then(|snap| snap.stream)
    };
    let took = stream().expect("a snapshot stream");
    moved.see();
    until("the turn seen", || {
        moved.tick();
        moved.view().is_some_and(|view| view.stage == Stage::Turn)
    });

    // Laying holds until the test lets it go.
    let (reached, laying) = std::sync::mpsc::channel::<()>();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (reached, held) = (std::sync::Mutex::new(reached), std::sync::Mutex::new(held));
    super::BEFORE_LAY.lock().unwrap().insert(
        moved.repo.clone(),
        Arc::new(move || {
            let _ = reached.lock().unwrap().send(());
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(60));
        }),
    );

    // The turn ends, so a snapshot of the checkout falls due, which would
    // replace the stream the move took.
    fs::write(moved.repo.join("turn.txt"), "what the turn did\n").unwrap();
    moved.hold(vec![moved.row(TOKEN, false, T0 + 3_000)]);
    until("laying held", || {
        moved.tick();
        laying.try_recv().is_ok()
    });
    for _ in 0..30 {
        moved.tick();
        std::thread::sleep(Duration::from_millis(20));
        assert!(!moved.here.snapshot_uploading(&moved.repo));
        assert_eq!(stream().as_deref(), Some(took.as_str()));
    }

    release.send(()).unwrap();
    let view = moved.done();
    super::BEFORE_LAY.lock().unwrap().remove(&moved.repo);
    assert!(view.laid, "{view:?}");
    until("the snapshot taken", || {
        moved.tick();
        stream().is_some_and(|now| now != took)
    });
}

/// A turn here ends and its snapshot, published at `T0 + 1_500`, replaces
/// the stream this checkout's work record names. Answers the new stream.
fn replace_here(moved: &Moved, key: &SnapshotKey) -> crate::account_crypto::wire::Id {
    let engine = moved.engine();
    let work_id = engine.work_id(&moved.repo.to_string_lossy()).unwrap();
    fs::write(moved.repo.join("turn.txt"), "what the turn did\n").unwrap();
    let job = SnapJob {
        checkout: moved.repo.clone(),
        project_id: moved.project.clone(),
        work_id,
        worktree: None,
        last_key: Some(key.clone()),
    };
    let JobDone::Uploaded { stream, .. } =
        run_one_job(&engine, &job, SnapshotLimits::default(), &At(T0 + 1_500))
    else {
        panic!("the snapshot did not upload");
    };
    stream
}

/// This machine writes the session with a snapshot that `b` takes, then a
/// turn here ends and its snapshot replaces the stream `b` took before this
/// machine sees the move. Answers the key `b` took and that stream.
fn snapshot_before_the_move(moved: &Moved) -> (SnapshotKey, String) {
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    let (key, snap) = moved.publish_here();
    moved.claim_there(&key, &snap);
    let took = snap.stream.expect("a snapshot stream");
    let stream = replace_here(moved, &key);
    assert_ne!(stream.to_string(), took);
    (key, took)
}

#[test]
fn a_snapshot_taken_before_the_move_is_seen_lays_back_the_work_taken() {
    let moved = Moved::new("snapshot-first");
    fs::write(moved.repo.join("README.md"), "hello, staged\n").unwrap();
    git(&moved.repo, &["add", "README.md"]);
    let (key, took) = snapshot_before_the_move(&moved);

    // The snapshot worker runs some minutes on, inside the grace, before
    // this machine sees the move: the stream `b` took stays.
    moved.clock.0.fetch_add(5 * 60_000, Ordering::SeqCst);
    let engine = moved.engine();
    let took_id: crate::account_crypto::wire::Id = took.parse().unwrap();
    let now = moved.clock.now();
    assert!(!engine
        .stream_tasks(now, Some(now))
        .unwrap()
        .pending_deletes
        .contains(&took_id));
    moved.here.run_snapshots_now();

    moved.see();
    let view = moved.done();
    assert!(view.laid && !view.offer, "{view:?}");
    let kept = view.kept.expect("kept");
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:turn.txt")]),
        "what the turn did"
    );
    assert_eq!(
        git(&moved.repo, &["rev-parse", "HEAD"]),
        key.head.clone().unwrap()
    );
    assert!(!moved.repo.join("turn.txt").exists());
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "not committed\n"
    );
    assert_eq!(
        git(&moved.repo, &["diff", "--cached", "--name-only"]),
        "README.md"
    );
    assert_eq!(
        fs::read_to_string(moved.repo.join("README.md")).unwrap(),
        "hello, staged\n"
    );
}

#[test]
fn a_move_whose_taken_stream_is_gone_lays_the_tip_taken() {
    let moved = Moved::new("stream-gone");
    let (key, took) = snapshot_before_the_move(&moved);
    // The grace ran out and the stream was deleted before the move was seen.
    super::super::snapshots::delete_stream_checked(moved.engine().api(), &took.parse().unwrap())
        .unwrap();

    moved.see();
    let view = moved.done();
    assert!(view.laid && !view.offer, "{view:?}");
    let kept = view.kept.expect("kept");
    assert_eq!(
        git(&moved.repo, &["show", &format!("{kept}:turn.txt")]),
        "what the turn did"
    );
    assert_eq!(
        git(&moved.repo, &["rev-parse", "HEAD"]),
        key.head.clone().unwrap()
    );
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
    moved.stopped_at("laying");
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
    let view = moved.view().unwrap();
    assert_eq!(view.kept, None);
    assert!(
        view.why
            .unwrap()
            .contains("found no branch of this checkout's work"),
        "{:?}",
        moved.view()
    );
}

#[test]
fn a_restart_mid_laying_finds_the_branch_laying_kept() {
    let moved = Moved::new("restart-laying-kept");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    moved.see();
    assert_eq!(moved.done().kept, None);

    // Laying kept the checkout's work under the lock, and Chord stopped
    // before the branch's name was saved.
    let inner = moved.here.inner();
    let name =
        crate::continue_work::kept_name(Some("main"), &inner.machine_name(), inner.time.now());
    git(&moved.repo, &["branch", &name]);
    moved.stopped_at("laying");
    until("the kept branch found", || {
        moved.tick();
        moved.view().is_some_and(|view| view.kept.is_some())
    });
    let view = moved.view().unwrap();
    assert_eq!(view.kept.as_deref(), Some(name.as_str()));
    assert!(view.offer && view.stage == Stage::Done, "{view:?}");
    assert!(view.why.unwrap().contains("own work is kept"));
}

#[test]
fn a_restart_after_keeping_makes_no_second_branch() {
    let moved = Moved::new("restart-keeping");
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    moved.continue_there();
    fs::write(moved.repo.join("notes.txt"), "written here later\n").unwrap();
    moved.see();
    let first = moved.done();
    let kept = first.kept.clone().expect("kept");

    // Chord stopped after the branch was made and saved, still keeping.
    moved.stopped_at("keeping");
    until("acted on again", || {
        moved.tick();
        moved.view().is_some_and(|view| view.stage == Stage::Done)
    });
    until("no worker", || !moved.here.inner().slot().moves.working);
    assert_eq!(moved.view().unwrap().kept.as_deref(), Some(kept.as_str()));
    assert_eq!(
        git(
            &moved.repo,
            &[
                "branch",
                "--list",
                "chord/kept/*",
                "--format=%(refname:short)"
            ]
        ),
        kept
    );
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
                starter: None,
                detached: None,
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

/// When the stream a snapshot published at `T0 + 1_500` replaced may go.
const REPLACED_DUE: u64 = T0 + 1_500 + crate::account_sync::sessions::SUPERSEDED_KEPT_MS;

fn live(moved: &Moved, stream: &str) -> bool {
    let id: crate::account_crypto::wire::Id = stream.parse().unwrap();
    moved
        ._server
        .state()
        .transcripts
        .get(&id)
        .is_some_and(|t| t.removed_at.is_none())
}

/// Has this machine's runner read the feed and its moves look take that
/// read in, once a read begun at or after `since` is in.
fn feed_taken_in(moved: &Moved, since: u64) {
    let runner = moved.here.inner().slot().runner.clone().expect("a runner");
    runner.focused(moved.clock.now());
    until("the feed read", || {
        runner.last_synced().is_some_and(|at| at >= since)
    });
    moved.tick();
    until("the moves took the feed in", || {
        super::moves_taken_in(&moved.here.inner().slot()).is_some_and(|at| at >= since)
    });
}

/// Waits until a pass of the window has written the sessions it holds to
/// this machine's state.
fn sessions_written(moved: &Moved) {
    until("the window's sessions written", || {
        let slot = moved.here.inner().slot();
        slot.held.written_at.is_some() && !slot.held.writing
    });
}

/// Runs the snapshot scheduler once and waits for its worker to end.
fn cleanup(moved: &Moved) {
    let idle = || !moved.here.inner().slot().snapshots.working;
    until("snapshot worker idle", idle);
    moved.here.run_snapshots_now();
    until("snapshot worker idle", idle);
}

#[test]
fn a_wake_past_the_grace_keeps_the_stream_taken_until_the_move_is_seen() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let moved = Moved::new("wake-past-grace");
    fs::write(moved.repo.join("README.md"), "hello, staged\n").unwrap();
    git(&moved.repo, &["add", "README.md"]);
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    // The window's write of the session is in before the snapshot's flush
    // sends it, so no write of it is left over to meet `b`'s claim in a
    // conflict, which would bring the move in without the feed.
    sessions_written(&moved);
    let (key, snap) = moved.publish_here();
    // This machine's feed reads from here on wait at the gate, so none
    // brings the move before the test lets it.
    let here = tokens(2).access().to_string();
    let gate = Gate::on(&moved._server, move |request| {
        request.method == Method::Get
            && request.path().starts_with("/v1/changes")
            && request
                .header("authorization")
                .is_some_and(|auth| auth.contains(here.as_str()))
    });
    moved.claim_there(&key, &snap);
    let took = snap.stream.clone().expect("a snapshot stream");
    replace_here(&moved, &key);

    // This machine sleeps past the grace. On waking it reads the feed,
    // which does not answer before cleanup runs.
    moved.clock.0.store(REPLACED_DUE + 60_000, Ordering::SeqCst);
    let runner = moved.here.inner().slot().runner.clone().unwrap();
    runner.focused(moved.clock.now());
    gate.reached();
    cleanup(&moved);
    assert!(live(&moved, &took), "deleted before the move was seen");
    assert!(moved.view().is_none());

    gate.release();
    moved
        .clock
        .0
        .fetch_add(crate::account_sync::run::FOCUS_EVERY_MS, Ordering::SeqCst);
    runner.focused(moved.clock.now());
    let view = moved.done();
    assert!(view.laid && !view.offer, "{view:?}");
    assert_eq!(
        git(&moved.repo, &["rev-parse", "HEAD"]),
        key.head.clone().unwrap()
    );
    assert_eq!(
        fs::read_to_string(moved.repo.join("notes.txt")).unwrap(),
        "not committed\n"
    );
    assert_eq!(
        git(&moved.repo, &["diff", "--cached", "--name-only"]),
        "README.md"
    );
    assert!(!moved.repo.join("turn.txt").exists());

    // Once the move is done, the stream it laid from goes.
    until("the taken stream deleted", || {
        moved.tick();
        !live(&moved, &took)
    });
}

/// Keeps the periodic snapshot worker from starting a pass until
/// [`let_snapshots_go`], once any pass already running has ended.
fn hold_snapshots(moved: &Moved) {
    until("snapshot worker idle", || {
        let mut slot = moved.here.inner().slot();
        !std::mem::replace(&mut slot.snapshots.working, true)
    });
}

fn let_snapshots_go(moved: &Moved) {
    moved.here.inner().slot().snapshots.working = false;
    moved.here.inner().poke();
}

fn taken_in(moved: &Moved) -> Option<u64> {
    super::moves_taken_in(&moved.here.inner().slot())
}

/// This machine's runner reads the feed at the clock's time.
fn read_feed(moved: &Moved) {
    let at = moved.clock.now();
    let runner = moved.here.inner().slot().runner.clone().expect("a runner");
    runner.focused(at);
    until("the feed read", || {
        runner.last_synced().is_some_and(|read| read >= at)
    });
}

/// The session's stream `S` is replaced here, `b` continues from it, and
/// the clock is past its time with a feed read that brings the move, while
/// the snapshot worker is held. Answers `S`.
fn moved_past_the_grace(moved: &Moved, tokens: &[&str]) -> String {
    hold_snapshots(moved);
    moved.hold(
        tokens
            .iter()
            .map(|token| moved.row(token, false, T0 + 10))
            .collect(),
    );
    let (key, snap) = moved.publish_sessions(tokens);
    for token in tokens {
        moved.claim_session(token, &key, &snap);
    }
    replace_here(moved, &key);
    moved.clock.0.store(REPLACED_DUE + 60_000, Ordering::SeqCst);
    read_feed(moved);
    snap.stream.expect("a snapshot stream")
}

/// Once the move is acted on, the stream it took goes.
fn deleted_after_the_move(moved: &Moved, took: &str) {
    let view = moved.done();
    assert!(view.laid, "{view:?}");
    until("the taken stream deleted", || {
        moved.tick();
        !live(moved, took)
    });
}

#[test]
fn a_move_seen_while_cleanup_deletes_waits_for_the_delete() {
    use crate::account_api::fake::server::Gate;
    use crate::account_signin::http::Method;

    let moved = Moved::new("cleanup-first");
    hold_snapshots(&moved);
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    let (key, snap) = moved.publish_here();
    let took = snap.stream.clone().expect("a snapshot stream");
    replace_here(&moved, &key);
    let path = format!("/v1/transcripts/{took}");
    let gate = Gate::on(&moved._server, move |request| {
        request.method == Method::Delete && request.path() == path
    });
    moved.clock.0.store(REPLACED_DUE + 60_000, Ordering::SeqCst);
    feed_taken_in(&moved, REPLACED_DUE);

    // Cleanup takes up the stream and its delete is under way.
    let_snapshots_go(&moved);
    moved.here.run_snapshots_now();
    gate.reached();

    // `b` continues the session from that stream, and this machine sees
    // the move while the delete runs: a look for moves now acts on nothing.
    moved.claim_there(&key, &snap);
    moved.engine().pull(moved.clock.now()).unwrap();
    moved
        .clock
        .0
        .fetch_add(MOVES_EVERY_MS + 1, Ordering::SeqCst);
    moved.here.inner().act_on_moves_if_due();
    assert!(moved.view().is_none(), "{:?}", moved.view());
    assert!(!moved.here.inner().slot().moves.working);

    gate.release();
    until("the stream deleted", || !live(&moved, &took));
    let view = moved.done();
    assert!(view.laid, "{view:?}");
    assert_eq!(
        git(&moved.repo, &["rev-parse", "HEAD"]),
        key.head.clone().unwrap()
    );
}

#[test]
fn cleanup_waits_for_a_move_reserved_before_its_stage_is_saved() {
    let moved = Moved::new("reserved-move");
    hold_snapshots(&moved);
    moved.hold(vec![moved.row(TOKEN, false, T0 + 10)]);
    let (key, snap) = moved.publish_here();
    let took = snap.stream.clone().expect("a snapshot stream");
    replace_here(&moved, &key);
    moved.clock.0.store(REPLACED_DUE + 60_000, Ordering::SeqCst);
    // A feed read past the grace, before `b` continues, is taken in.
    feed_taken_in(&moved, REPLACED_DUE);

    // The move is reserved and its worker holds before saving a stage.
    let (reached, acting) = std::sync::mpsc::channel::<()>();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (reached, held) = (std::sync::Mutex::new(reached), std::sync::Mutex::new(held));
    super::BEFORE_ACT.lock().unwrap().insert(
        moved.repo.clone(),
        Arc::new(move || {
            let _ = reached.lock().unwrap().send(());
            let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(60));
        }),
    );
    moved.claim_there(&key, &snap);
    moved.see();
    acting.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(moved.view().is_none());

    let_snapshots_go(&moved);
    cleanup(&moved);
    assert!(live(&moved, &took), "deleted while a move was reserved");

    release.send(()).unwrap();
    super::BEFORE_ACT.lock().unwrap().remove(&moved.repo);
    deleted_after_the_move(&moved, &took);
}

#[test]
fn a_move_worker_that_fails_to_start_takes_in_no_feed() {
    let moved = Moved::new("refused-spawn");
    super::REFUSE_SPAWN
        .lock()
        .unwrap()
        .insert(moved.repo.clone());
    let took = moved_past_the_grace(&moved, &[TOKEN]);
    moved
        .clock
        .0
        .fetch_add(MOVES_EVERY_MS + 1, Ordering::SeqCst);
    moved.here.inner().act_on_moves_if_due();
    assert!(taken_in(&moved).is_none_or(|at| at < REPLACED_DUE));
    until("the moves free", || {
        !moved.here.inner().slot().moves.working
    });

    let_snapshots_go(&moved);
    cleanup(&moved);
    assert!(live(&moved, &took), "deleted before the move was acted on");

    super::REFUSE_SPAWN.lock().unwrap().remove(&moved.repo);
    deleted_after_the_move(&moved, &took);
}

#[test]
fn a_move_worker_that_panics_before_its_first_stage_takes_in_no_feed() {
    let moved = Moved::new("panic-before-stage");
    let panicked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let died = panicked.clone();
    // Every worker dies, so that a later look, which the watch may make
    // before or after the tick, leaves the move unhandled too.
    super::BEFORE_ACT.lock().unwrap().insert(
        moved.repo.clone(),
        Arc::new(move || {
            died.store(true, Ordering::SeqCst);
            panic!("the move worker dies before its first stage");
        }),
    );
    let took = moved_past_the_grace(&moved, &[TOKEN]);
    moved.tick();
    until("the worker died", || {
        panicked.load(Ordering::SeqCst) && !moved.here.inner().slot().moves.working
    });
    assert!(taken_in(&moved).is_none_or(|at| at < REPLACED_DUE));

    let_snapshots_go(&moved);
    cleanup(&moved);
    assert!(live(&moved, &took), "deleted before the move was acted on");

    super::BEFORE_ACT.lock().unwrap().remove(&moved.repo);
    deleted_after_the_move(&moved, &took);
}

#[test]
fn a_batch_that_leaves_a_later_move_unhandled_takes_in_no_feed() {
    let moved = Moved::new("later-move");
    let calls = Arc::new(AtomicU64::new(0));
    let counted = calls.clone();
    // Every move after the first dies, so that a later look, which the
    // watch may make before or after the tick, leaves the second move
    // unhandled too.
    super::BEFORE_ACT.lock().unwrap().insert(
        moved.repo.clone(),
        Arc::new(move || {
            if counted.fetch_add(1, Ordering::SeqCst) >= 1 {
                panic!("the move worker dies on the second move");
            }
        }),
    );
    let took = moved_past_the_grace(&moved, &[TOKEN, OTHER]);
    moved.tick();
    until("the worker died on the second move", || {
        calls.load(Ordering::SeqCst) >= 2 && !moved.here.inner().slot().moves.working
    });
    assert!(taken_in(&moved).is_none_or(|at| at < REPLACED_DUE));
    let done = moved
        .here
        .overview()
        .moved_away
        .into_iter()
        .filter(|view| view.stage == Stage::Done)
        .count();
    assert_eq!(done, 1, "the first move is handled, the second is not");

    let_snapshots_go(&moved);
    cleanup(&moved);
    assert!(
        live(&moved, &took),
        "deleted before the later move was acted on"
    );

    super::BEFORE_ACT.lock().unwrap().remove(&moved.repo);
    until("the later move acted on", || {
        moved.tick();
        moved
            .here
            .overview()
            .moved_away
            .iter()
            .filter(|view| view.stage == Stage::Done)
            .count()
            == 2
    });
    until("the taken stream deleted", || {
        moved.tick();
        !live(&moved, &took)
    });
}

#[test]
fn moves_a_newer_version_wrote_keep_what_is_not_known_here() {
    let home = crate::scratch::Scratch::new("moved-away-newer");
    let path = home.join(MOVED_FILE);
    let of = |at: u64| Move {
        to: "barn".into(),
        at,
        stage: Stage::Done,
        kept: None,
        laid: true,
        offer: false,
        why: None,
        seen: Some(at),
        laid_there: false,
    };
    let mut held = serde_json::to_value(of(1)).unwrap();
    held["route"] = serde_json::json!(["a", "b"]);
    let odd = serde_json::json!({ "to": "mill", "at": 3, "stage": "resting" });
    std::fs::write(
        &path,
        serde_json::json!({ "t-1": held, "t-2": of(2), "t-3": odd }).to_string(),
    )
    .unwrap();
    // A move at a stage not known here costs no other.
    let mut moves = read_moves(&path);
    assert_eq!(
        moves,
        BTreeMap::from([("t-1".into(), of(1)), ("t-2".into(), of(2))])
    );

    moves.remove("t-2");
    moves.get_mut("t-1").unwrap().at = 9;
    write_moves(&path, &moves);
    held["at"] = serde_json::json!(9);
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(kept, serde_json::json!({ "t-1": held, "t-3": odd }));
}
