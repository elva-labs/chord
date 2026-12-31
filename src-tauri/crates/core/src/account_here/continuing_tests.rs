use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::account_api::fake::machine::{id, tokens};
use crate::account_api::fake::server::Server;
use crate::account_api::fake::{api_as, Fake, BASE};
use crate::account_crypto::device::DeviceKeys;
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::{self, EpochKeys};
use crate::account_crypto::rotation::ChainEnd;
use crate::account_crypto::wire::AccountKeys;
use crate::account_here::AccountHere;
use crate::account_store::keychain::MemoryKeychain;
use crate::account_store::AccountStore;
use crate::account_sync::Time;
use crate::adapter::{Description, Harness, LaunchCtx, Surface};
use crate::carry::{
    Carried, Carry, Content, Conversation, Entry, Error as CarryError, Growth, Receipt,
    RelativePath, TakenOut, Version,
};
use crate::events::testing::Recorder;
use crate::project::ProjectIdentity;
use crate::scratch::Scratch;
use crate::settings;
use crate::taken::{Body, Found, Incoming, State, Taken};
use crate::work_snapshot::SnapshotLimits;

const T0: u64 = 1_764_316_800_000;
const TOKEN: &str = "6f1c2a9e-1b7d-4f0e-9a51-0c3d2e4f5a6b";
const HARNESS: &str = "test-carrier";
const URL: &str = "https://github.com/elva-labs/chord.git";
const CODEX: &str = "test-codex";
const CODEX_THREAD: &str = crate::codex_carry::tests::ID;

/// The name of the Codex thread's rollout.
fn codex_rollout_name() -> String {
    crate::codex_carry::tests::name(CODEX_THREAD, "10-00-00", None)
}

/// The Codex thread's rollout, run in `cwd`, with a turn after its start.
fn codex_rollout(cwd: &str) -> String {
    let turn = json!({
        "timestamp": "2026-12-01T10:00:01.000Z",
        "type": "turn_context",
        "payload": {"cwd": cwd},
    });
    format!(
        "{}{turn}\n",
        crate::codex_carry::tests::first(CODEX_THREAD, cwd, None, "paginated")
    )
}

struct Clock(AtomicU64);

impl Time for Clock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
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

/// A harness that places a carried conversation's files into a folder of
/// its own, never a harness folder of the machine running the tests.
struct Carrier {
    description: Description,
    placed: PathBuf,
    fail: AtomicBool,
    fail_unplace: AtomicBool,
    unplaced: AtomicU64,
    target: Mutex<Option<Target>>,
    /// The folders it was asked whether a conversation goes on in.
    asked_in: Mutex<Vec<PathBuf>>,
    /// What it says stops a placing here, asked before anything moves.
    not_ready: Mutex<Option<String>>,
    /// What it says stops a placing here once the carried conversation is
    /// known.
    not_ready_carried: Mutex<Option<String>>,
    /// How many placings it kept for good.
    kept: AtomicU64,
}

impl Harness for Carrier {
    fn describe(&self) -> &Description {
        &self.description
    }
    fn detect(&self, _: &std::collections::HashMap<String, String>) -> Option<PathBuf> {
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

impl Carry for Carrier {
    fn conversation(
        &self,
        _: &CarryCtx,
        id: &str,
        folder: &Path,
    ) -> Result<Conversation, CarryError> {
        if id.starts_with("unwritten") {
            return Err(CarryError::NotFound(id.into()));
        }
        // A conversation unplaced since is no longer here.
        if self.unplaced.load(Ordering::SeqCst) > 0 && !self.placed.exists() {
            return Err(CarryError::NotFound(id.into()));
        }
        // Like a harness that keeps conversations by folder, one placed is
        // found only in the folder it was placed for.
        let placed_in = self
            .target
            .lock()
            .unwrap()
            .as_ref()
            .map(|t| t.folder.clone());
        if placed_in.is_some_and(|placed_in| placed_in != folder) {
            return Err(CarryError::NotFound(id.into()));
        }
        Ok(Conversation::new(
            1,
            json!({ "id": id, "folder": folder.to_string_lossy() }),
        ))
    }
    fn version(&self, _: &CarryCtx) -> Result<Version, CarryError> {
        Ok(Version::new("1.0.0"))
    }
    fn can_place(&self, _: &Version, _: &Version) -> CanPlace {
        CanPlace::Yes
    }
    /// Like a harness that keeps a conversation to one folder, one whose
    /// handle names `only` goes on in that folder alone.
    fn goes_on_in(&self, conversation: &Conversation, folder: &Path) -> Result<(), String> {
        self.asked_in.lock().unwrap().push(folder.to_path_buf());
        match conversation.data()["only"].as_str() {
            Some(only) if Path::new(only) != folder => Err(format!(
                "It keeps working in {only}. Go on from its notes instead."
            )),
            _ => Ok(()),
        }
    }
    fn ready_here(
        &self,
        _: &CarryCtx,
        _: &Conversation,
        carried: Option<&Carried>,
    ) -> Result<(), String> {
        let refusal = match carried {
            None => self.not_ready.lock().unwrap().clone(),
            Some(_) => self.not_ready_carried.lock().unwrap().clone(),
        };
        refusal.map_or(Ok(()), Err)
    }
    fn take_out(&self, ctx: &CarryCtx, _: &Conversation) -> Result<TakenOut, CarryError> {
        let root = ctx.state_dir.parent().unwrap().join("conversation");
        if !root.join("session.jsonl").exists() {
            return Err(CarryError::NotFound("nothing here".into()));
        }
        Ok(TakenOut {
            root,
            entries: vec![Entry {
                path: RelativePath::new("session.jsonl").unwrap(),
                growth: Growth::Append,
                content: Content::File,
            }],
        })
    }
    fn place(
        &self,
        _: &CarryCtx,
        carried: &Carried,
        _: &Origin,
        to: &Target,
        _: &mut dyn FnMut(&Receipt) -> Result<(), CarryError>,
    ) -> Result<Placed, CarryError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(CarryError::Failed("no room".into()));
        }
        fs::create_dir_all(&self.placed).unwrap();
        for file in &carried.files {
            fs::write(file.path.join_under(&self.placed), &file.bytes).unwrap();
        }
        *self.target.lock().unwrap() = Some(to.clone());
        Ok(Placed {
            conversation: Conversation::new(
                1,
                json!({ "id": "resumed", "folder": to.folder.to_string_lossy() }),
            ),
            session: "resumed".into(),
            receipt: Receipt::new(1, json!({})),
        })
    }
    fn unplace(&self, _: &CarryCtx, _: &Receipt) -> Result<(), CarryError> {
        if self.fail_unplace.load(Ordering::SeqCst) {
            return Err(CarryError::Failed("busy".into()));
        }
        self.unplaced.fetch_add(1, Ordering::SeqCst);
        let _ = fs::remove_dir_all(&self.placed);
        Ok(())
    }
    fn keep(&self, ctx: &CarryCtx, placed: &Placed) -> Result<(), CarryError> {
        self.kept.fetch_add(1, Ordering::SeqCst);
        ctx.discard_receipt(placed)
    }
}

/// Codex's own carrier under an id of its own, placing in a Codex home of
/// the test's whatever home the machine's environment names, with Codex's
/// app-server stood in for by a record of what it was asked.
struct CodexCarrier {
    description: Description,
    home: PathBuf,
    asked: Mutex<Vec<(String, String, Option<PathBuf>)>>,
}

impl CodexCarrier {
    fn ctx<'a>(&'a self, ctx: &CarryCtx<'a>) -> CarryCtx<'a> {
        CarryCtx {
            account_dir: &self.home,
            state_dir: ctx.state_dir,
            vars: ctx.vars,
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(what, _, _)| what.clone())
            .collect()
    }
}

impl crate::codex_place::Register for CodexCarrier {
    fn register(&self, _: &CarryCtx, thread: &str, folder: &Path) -> Result<(), CarryError> {
        self.asked
            .lock()
            .unwrap()
            .push(("read".into(), thread.into(), Some(folder.to_path_buf())));
        Ok(())
    }
    fn forget(&self, _: &CarryCtx, thread: &str) -> Result<(), CarryError> {
        self.asked
            .lock()
            .unwrap()
            .push(("delete".into(), thread.into(), None));
        Ok(())
    }
}

impl Harness for CodexCarrier {
    fn describe(&self) -> &Description {
        &self.description
    }
    fn detect(&self, _: &std::collections::HashMap<String, String>) -> Option<PathBuf> {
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

impl Carry for CodexCarrier {
    fn conversation(
        &self,
        ctx: &CarryCtx,
        id: &str,
        folder: &Path,
    ) -> Result<Conversation, CarryError> {
        crate::adapter::Codex.conversation(&self.ctx(ctx), id, folder)
    }
    fn version(&self, _: &CarryCtx) -> Result<Version, CarryError> {
        Ok(codex_version())
    }
    fn can_place(&self, from: &Version, here: &Version) -> CanPlace {
        crate::adapter::Codex.can_place(from, here)
    }
    fn take_out(
        &self,
        ctx: &CarryCtx,
        conversation: &Conversation,
    ) -> Result<TakenOut, CarryError> {
        crate::adapter::Codex.take_out(&self.ctx(ctx), conversation)
    }
    fn placing_costs(&self, ctx: &CarryCtx, carried: &Carried) -> CanPlace {
        crate::adapter::Codex.placing_costs(&self.ctx(ctx), carried)
    }
    fn place(
        &self,
        ctx: &CarryCtx,
        carried: &Carried,
        from: &Origin,
        to: &Target,
        record: &mut dyn FnMut(&Receipt) -> Result<(), CarryError>,
    ) -> Result<Placed, CarryError> {
        crate::codex_place::place(&self.ctx(ctx), carried, from, to, record, self)
    }
    fn unplace(&self, ctx: &CarryCtx, receipt: &Receipt) -> Result<(), CarryError> {
        crate::codex_place::unplace(&self.ctx(ctx), receipt, self)
    }
}

fn codex_version() -> Version {
    Version {
        release: "0.174.0".into(),
        format: Some(crate::codex_carry::KNOWN_STATE.into()),
    }
}

/// Machine `a` (device 3) ran the session in its checkout, on a branch
/// with a commit not pushed and a file not committed; this machine,
/// device 2, has the project open on `main`.
struct Two {
    server: Server,
    fake: Arc<Fake>,
    key: [u8; 16],
    keys: EpochKeys,
    here: AccountHere,
    carrier: Arc<Carrier>,
    codex: Arc<CodexCarrier>,
    a: Arc<Engine>,
    a_repo: PathBuf,
    repo: PathBuf,
    remote: PathBuf,
    project: String,
    /// What machine a publishes as waiting on the user with the
    /// conversation.
    asks: std::sync::Mutex<Vec<serde_json::Value>>,
    // Last, so that the folders go once nothing writes to them.
    _home: HomeAfter,
    _a_home: Scratch,
}

/// The home of `here`, removed only once every thread of its account has
/// let go of it: the watcher may be in the middle of a pass when `here`
/// is dropped.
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

impl Drop for Two {
    fn drop(&mut self) {
        // The runner writes to the home on a thread of its own; it is
        // stopped before the home is removed.
        let runner = self.here.inner().slot().runner.take();
        if let Some(runner) = runner {
            let _ = super::super::stop_apart(runner).join();
        }
    }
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

impl Two {
    fn new(name: &str) -> Self {
        let home = Scratch::new(&format!("continue-{name}"));
        let a_home = Scratch::new(&format!("continue-{name}-there"));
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

        let carrier = Arc::new(Carrier {
            description: {
                let mut description = crate::claude_harness::CLAUDE_CODE_HARNESS.clone();
                description.id = HARNESS.into();
                description.caps.resumes_across_accounts = false;
                description
            },
            placed: home.join("placed"),
            fail: AtomicBool::new(false),
            fail_unplace: AtomicBool::new(false),
            unplaced: AtomicU64::new(0),
            target: Mutex::new(None),
            asked_in: Mutex::new(Vec::new()),
            not_ready: Mutex::new(None),
            not_ready_carried: Mutex::new(None),
            kept: AtomicU64::new(0),
        });
        let codex = Arc::new(CodexCarrier {
            description: {
                let mut description = crate::codex_harness::CODEX_HARNESS.clone();
                description.id = CODEX.into();
                description
            },
            home: home.join("codex"),
            asked: Mutex::new(Vec::new()),
        });
        let mut registry = crate::adapter::Registry::default();
        registry.register(carrier.clone()).unwrap();
        registry.register(codex.clone()).unwrap();
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::with_registry(
            &home,
            sink.clone(),
            registry,
        ));
        let clock = Arc::new(Clock(AtomicU64::new(T0)));
        let here = AccountHere::with_time(&home, settings, None, sink, clock);
        here.connect(store_for(&home, &key, &keys, 2), fake.clone(), BASE)
            .unwrap();
        here.launch();
        until("sync running", || {
            matches!(here.overview().sync, crate::account_here::SyncView::Running)
        });

        let a_settings = Arc::new(settings::Store::new(&a_home, Arc::new(Recorder::default())));
        let a = Engine::new(
            &a_home,
            id(1),
            store_for(&a_home, &key, &keys, 3),
            Arc::new(api_as(&fake, 3)),
            a_settings,
        );
        a.start(T0 + 1).unwrap();
        let project = a.project_id(&identity()).unwrap();

        let remote = home.join("remote.git");
        fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "-q", "-b", "main"]);
        let seed = home.join("seed");
        fs::create_dir_all(seed.join("src")).unwrap();
        git(&seed, &["init", "-q", "-b", "main"]);
        fs::write(seed.join("README.md"), "hello\n").unwrap();
        fs::write(seed.join("src/lib.rs"), "pub fn one() {}\n").unwrap();
        git(&seed, &["add", "-A"]);
        git(
            &seed,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-qm",
                "init",
            ],
        );
        git(&seed, &["push", "-q", &remote.to_string_lossy(), "main"]);

        let clone = |at: &Path| {
            git(
                at.parent().unwrap(),
                &[
                    "clone",
                    "-q",
                    &remote.to_string_lossy(),
                    &at.to_string_lossy(),
                ],
            );
            git(at, &["config", "user.email", "t@example.com"]);
            git(at, &["config", "user.name", "T"]);
        };
        let a_repo = a_home.join("chord");
        clone(&a_repo);
        git(&a_repo, &["checkout", "-qb", "feature"]);
        fs::write(a_repo.join("src/feature.rs"), "pub fn two() {}\n").unwrap();
        git(&a_repo, &["add", "-A"]);
        git(&a_repo, &["commit", "-qm", "feature"]);
        fs::write(a_repo.join("notes.txt"), "not committed\n").unwrap();
        git(&a_repo, &["remote", "set-url", "origin", URL]);

        let repo = home.join("chord");
        clone(&repo);
        git(&repo, &["remote", "set-url", "origin", URL]);

        Two {
            _home: HomeAfter {
                inner: Arc::downgrade(here.inner()),
                _home: home,
            },
            _a_home: a_home,
            server,
            fake,
            key,
            keys,
            here,
            carrier,
            codex,
            a: Arc::new(a),
            a_repo,
            repo,
            remote,
            project,
            asks: Default::default(),
        }
    }

    fn engine(&self) -> Arc<Engine> {
        self.here.inner().slot().engine.clone().unwrap()
    }

    /// Machine `a` publishes the session, its conversation and, when
    /// `snapshot`, its work; this machine reads them.
    fn publish(&self, snapshot: bool) {
        self.publish_bound(snapshot, None, None);
    }

    /// Publishes the session as [`Self::publish`] does, its conversation
    /// going on only in `only` when given.
    fn publish_bound(&self, snapshot: bool, only: Option<&Path>, account: Option<String>) {
        let files = self._a_home.join("conversation");
        fs::create_dir_all(&files).unwrap();
        fs::write(files.join("session.jsonl"), b"{\"turn\":1}\n{\"turn\":2}\n").unwrap();
        let taken = TakenOut {
            root: files,
            entries: vec![Entry {
                path: RelativePath::new("session.jsonl").unwrap(),
                growth: Growth::Append,
                content: Content::File,
            }],
        };
        self.publish_as(
            snapshot,
            HARNESS,
            account,
            &taken,
            &Conversation::new(
                1,
                match only {
                    Some(only) => json!({ "id": "c0ffee", "only": only.to_string_lossy() }),
                    None => json!({ "id": "c0ffee" }),
                },
            ),
            &Version::new("1.0.0"),
        );
    }

    /// Publishes the session as one of Codex's, its thread run in `src` of
    /// machine a's checkout and taken out by Codex's own carrier.
    fn publish_codex(&self, snapshot: bool) {
        let a_repo = dunce::canonicalize(&self.a_repo).unwrap();
        self.publish_codex_rollouts(
            snapshot,
            &[(
                codex_rollout_name(),
                codex_rollout(&a_repo.join("src").to_string_lossy()),
            )],
        );
    }

    /// Publishes the session as one of Codex's, its thread's rollouts, by
    /// name, written on machine a and taken out by Codex's own carrier.
    fn publish_codex_rollouts(&self, snapshot: bool, rollouts: &[(String, String)]) {
        let a_repo = dunce::canonicalize(&self.a_repo).unwrap();
        let home = self._a_home.join("codex");
        for (name, text) in rollouts {
            let rollout = home.join(format!("sessions/2026/12/01/{name}"));
            fs::create_dir_all(rollout.parent().unwrap()).unwrap();
            fs::write(&rollout, text).unwrap();
        }
        let vars = std::collections::HashMap::new();
        let ctx = CarryCtx {
            account_dir: &home,
            state_dir: &self._a_home,
            vars: &vars,
        };
        let conversation = crate::adapter::Codex
            .conversation(&ctx, CODEX_THREAD, &a_repo)
            .unwrap();
        let taken = crate::adapter::Codex.take_out(&ctx, &conversation).unwrap();
        self.publish_as(
            snapshot,
            CODEX,
            None,
            &taken,
            &conversation,
            &codex_version(),
        );
    }

    fn publish_as(
        &self,
        snapshot: bool,
        harness: &str,
        account: Option<String>,
        taken: &TakenOut,
        conversation: &Conversation,
        version: &Version,
    ) {
        let a_repo = dunce::canonicalize(&self.a_repo).unwrap();

        let stream = super::super::streams::random_id();
        let (parts, _) =
            super::super::conversations::transfer(&self.a, taken, &|| true, stream, 0).unwrap();
        let head = crate::account_crypto::envelope::transcript_head(&stream, parts.clone());
        let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
        let snapshot = snapshot
            .then(|| {
                super::super::snapshots::for_move(
                    &self.a,
                    super::super::snapshots::collect(&a_repo).unwrap(),
                    T0 + 300,
                    super::super::streams::random_id(),
                    &|| true,
                )
                .unwrap()
            })
            .flatten();
        let device = self.a.this_device().unwrap();
        let offer = Transfer {
            id: "fixture".into(),
            from: device.to_string(),
            target: self.engine().this_device().unwrap().to_string(),
            stream: json!({"id":stream,"head":hex,"seq":parts.len()}),
            snapshot,
            work: crate::work_state::read(&a_repo),
            queue: vec![],
            asks: self.asks.lock().unwrap().clone(),
            details: Some(crate::account_sync::moving::Details {
                notes: None,
                earlier: None,
                identity: identity(),
                worktree: None,
                harness: harness.into(),
                account,
                conversation: conversation.clone(),
                version: version.clone(),
                origin: Origin {
                    project_root: a_repo.to_string_lossy().into(),
                    folder: a_repo.join("src").to_string_lossy().into(),
                    home: self._a_home.to_string_lossy().into(),
                    platform: Platform::current(),
                },
                title: Some("Storage meter".into()),
            }),
        };
        self.a
            .prepare_move(TOKEN, Some(&self.project), T0 + 100)
            .unwrap();
        self.a
            .change_home(TOKEN, device, Change::Offer(&offer), T0 + 200)
            .unwrap();
        self.engine().pull(T0 + 6000).unwrap();
    }

    fn folders(&self) -> Vec<String> {
        vec![self.repo.to_string_lossy().to_string()]
    }

    fn choice(&self) -> ContinueChoice {
        ContinueChoice {
            claim: Some("fixture".into()),
            token: TOKEN.into(),
            folders: self.folders(),
            into: None,
            account: None,
            warnings: self.shown_warnings(),
        }
    }

    /// The ids of the warnings the card shows now.
    fn shown_warnings(&self) -> Vec<String> {
        self.here
            .continue_checks(TOKEN, &self.folders(), None, None)
            .map(|checks| {
                checks
                    .lines
                    .into_iter()
                    .filter(|l| l.level == Level::Warn)
                    .map(|l| l.id)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn checks(&self, into: Option<Destination>) -> ContinueChecks {
        self.here
            .continue_checks(TOKEN, &self.folders(), into, None)
            .unwrap()
    }

    /// Continues, answering the outcome and every step told.
    fn go(&self, cancel_after: Option<Step>) -> (ContinueOutcome, Vec<(Step, StepState)>) {
        let told = Mutex::new(Vec::new());
        let cancel = Cancel::new();
        let outcome = self
            .here
            .continue_here(
                &self.choice(),
                |progress| {
                    assert_eq!(progress.token, TOKEN);
                    if Some(progress.step) == cancel_after && progress.state == StepState::Done {
                        cancel.cancel();
                    }
                    told.lock().unwrap().push((progress.step, progress.state));
                },
                &cancel,
            )
            .unwrap();
        (outcome, told.into_inner().unwrap())
    }

    /// The home the account's record names, as `a` reads it.
    fn home_there(&self) -> Option<Id> {
        self.a.pull(T0 + 50_000).unwrap();
        self.engine().pull(T0 + 50_000).unwrap();
        self.engine().homed_elsewhere(TOKEN).unwrap()
    }
}

fn kinds(checks: &ContinueChecks) -> Vec<(&'static str, Level)> {
    checks
        .lines
        .iter()
        .map(|line| {
            let kind = match line.check {
                Check::NoProject => "no-project",
                Check::NoHarness { .. } => "no-harness",
                Check::CannotCarry { .. } => "cannot-carry",
                Check::NotReadyHere { .. } => "not-ready",
                Check::NoAccount { .. } => "no-account",
                Check::NoConversation => "no-conversation",
                Check::Version { .. } => "version",
                Check::AcrossSystems { .. } => "across",
                Check::Placing { .. } => "placing",
                Check::WorkGoes { .. } => "work-goes",
                Check::KeepsChanges { .. } => "keeps-changes",
                Check::CheckoutBusy => "busy",
                Check::LeftOut { .. } => "left-out",
                Check::WorkNotCarried { .. } => "not-carried",
                Check::NoCommit => "no-commit",
                Check::RecordUnreadable { .. } => "unreadable",
            };
            (kind, line.level)
        })
        .collect()
}

#[test]
fn a_clean_idle_checkout_takes_the_work_and_nothing_refuses() {
    let two = Two::new("checks-clean");
    two.publish(true);
    let checks = two.checks(None);
    assert!(checks.can_continue, "{:?}", checks.lines);
    assert!(!checks.warned);
    assert_eq!(checks.into, Some(Destination::Checkout));
    assert_eq!(checks.harness.as_deref(), Some(HARNESS));
    assert_eq!(kinds(&checks), vec![("work-goes", Level::Info)]);
    assert_eq!(checks.places.len(), 2);
    let worktree = checks
        .places
        .iter()
        .find(|place| place.into == Destination::Worktree)
        .unwrap();
    assert_eq!(worktree.branch.as_deref(), Some("feature"));
}

#[test]
fn checks_refuse_without_the_project_and_send_a_changed_checkout_to_a_worktree() {
    let two = Two::new("checks-refuse");
    two.publish(true);
    let none = two.here.continue_checks(TOKEN, &[], None, None).unwrap();
    assert!(!none.can_continue);
    assert!(kinds(&none).contains(&("no-project", Level::Refuse)));

    fs::write(two.repo.join("README.md"), "changed here\n").unwrap();
    let changed = two.checks(None);
    assert!(changed.can_continue);
    assert_eq!(changed.into, Some(Destination::Worktree));
    let asked = two.checks(Some(Destination::Checkout));
    assert_eq!(asked.into, Some(Destination::Checkout));
    assert!(kinds(&asked).contains(&("keeps-changes", Level::Info)));
    let keeps = asked
        .lines
        .iter()
        .find(|l| matches!(l.check, Check::KeepsChanges { .. }))
        .unwrap();
    let Check::KeepsChanges { name } = &keeps.check else {
        unreachable!()
    };
    assert!(name.starts_with("chord/kept/main-"), "{name}");
    assert!(keeps.text.contains(name.as_str()), "{}", keeps.text);
    assert!(
        keeps.text.contains("untracked files included"),
        "{}",
        keeps.text
    );

    let unknown = two
        .here
        .continue_checks(TOKEN, &two.folders(), None, Some("nobody"))
        .unwrap();
    assert!(kinds(&unknown).contains(&("no-account", Level::Refuse)));
}

#[test]
fn a_conversation_kept_to_another_folder_is_refused_as_one_its_harness_cannot_carry() {
    let two = Two::new("checks-bound");
    two.publish_bound(true, Some(Path::new("/nowhere/project")), None);
    let checks = two.checks(None);
    assert!(!checks.can_continue);
    assert!(kinds(&checks).contains(&("cannot-carry", Level::Refuse)));
    let line = checks
        .lines
        .iter()
        .find(|l| matches!(l.check, Check::CannotCarry { .. }))
        .unwrap();
    assert_eq!(
        line.check,
        Check::CannotCarry {
            harness: HARNESS.into()
        }
    );
    assert_eq!(
        line.text,
        "It keeps working in /nowhere/project. Go on from its notes instead."
    );

    // Asked about the folder it would go on in here, in this checkout.
    let asked = two
        .carrier
        .asked_in
        .lock()
        .unwrap()
        .last()
        .cloned()
        .unwrap();
    let repo = dunce::canonicalize(&two.repo).unwrap();
    assert!(
        dunce::canonicalize(&asked).unwrap().starts_with(&repo),
        "{asked:?}"
    );

    // Bound to that folder, nothing refuses.
    two.publish_bound(true, Some(&asked), None);
    let checks = two.checks(None);
    assert!(checks.can_continue, "{:?}", checks.lines);
    assert!(!kinds(&checks)
        .iter()
        .any(|(kind, _)| *kind == "cannot-carry"));
}

#[test]
fn what_here_stops_a_placing_is_refused_on_the_card_and_again_before_the_work_moves() {
    let two = Two::new("checks-not-ready");
    two.publish(true);
    *two.carrier.not_ready.lock().unwrap() = Some("Quit it here first.".into());
    let checks = two.checks(None);
    assert!(!checks.can_continue);
    let line = checks
        .lines
        .iter()
        .find(|l| matches!(l.check, Check::NotReadyHere { .. }))
        .unwrap();
    assert_eq!(
        (&line.check, line.level, line.text.as_str()),
        (
            &Check::NotReadyHere {
                harness: HARNESS.into()
            },
            Level::Refuse,
            "Quit it here first."
        )
    );

    // What only the carried conversation shows stops the run once it is
    // fetched, before the work is taken in.
    *two.carrier.not_ready.lock().unwrap() = None;
    *two.carrier.not_ready_carried.lock().unwrap() = Some("A newer copy is here.".into());
    let (outcome, told) = two.go(None);
    let ContinueOutcome::Failed { step, reason, .. } = outcome else {
        panic!("not failed: {outcome:?}");
    };
    assert_eq!(step, Step::Conversation);
    assert_eq!(reason, "A newer copy is here.");
    assert!(
        !told.iter().any(|(step, _)| *step == Step::Commits),
        "{told:?}"
    );
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.repo.join("notes.txt").exists());
    assert!(!two.carrier.placed.exists());
    assert_eq!(two.home_there(), Some(id(3)));
}

#[test]
fn a_folder_the_work_brings_is_the_one_asked_about_before_it_is_laid() {
    let here = Scratch::new("continue-folder-planned");
    let origin = Origin {
        project_root: "/u/sam/chord".into(),
        folder: "/u/sam/chord/new/sub".into(),
        home: "/home/sam".into(),
        platform: Platform::Linux,
    };
    let root = dunce::canonicalize(here.path()).unwrap();
    let (_, planned) = folder_here(&origin, None, &here, &here, &here, false);
    assert_eq!(planned, root.join("new/sub"));
    let (_, laid) = folder_here(&origin, None, &here, &here, &here, true);
    assert_eq!(laid, root, "not there once laid, so the project");
    let worktree = here.join("worktrees/feature");
    let (_, planned) = folder_here(&origin, None, &worktree, &worktree, &worktree, false);
    assert_eq!(planned, root.join("worktrees/feature/new/sub"));
}

#[test]
fn a_checkout_in_the_middle_of_a_rebase_sends_the_work_to_a_worktree() {
    let two = Two::new("checks-rebase");
    two.publish(true);
    let rebasing = two.repo.join(".git/rebase-merge");
    fs::create_dir_all(&rebasing).unwrap();
    let checks = two.checks(None);
    assert!(checks.can_continue, "{:?}", checks.lines);
    assert_eq!(checks.into, Some(Destination::Worktree));
    let checkout = checks
        .places
        .iter()
        .find(|place| place.into == Destination::Checkout)
        .unwrap();
    assert!(checkout.busy);
    let asked = two.checks(Some(Destination::Checkout));
    assert!(!asked.can_continue);
    assert!(kinds(&asked).contains(&("busy", Level::Refuse)));
    fs::remove_dir(&rebasing).unwrap();
}

#[test]
fn continuing_lays_the_work_places_the_conversation_and_claims_the_home() {
    let two = Two::new("continue");
    two.publish(true);
    let (outcome, told) = two.go(None);
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };
    let steps = [
        Step::Conversation,
        Step::Commits,
        Step::Files,
        Step::Placing,
        Step::Home,
    ];
    let expected: Vec<(Step, StepState)> = steps
        .iter()
        .flat_map(|step| [(*step, StepState::Started), (*step, StepState::Done)])
        .collect();
    assert_eq!(told, expected);
    assert_eq!(two.carrier.kept.load(Ordering::SeqCst), 0, "can be undone");
    two.here.stay_here(TOKEN).unwrap();
    assert_eq!(two.carrier.kept.load(Ordering::SeqCst), 1, "kept for good");

    // The work: its branch checked out with the commit and the file.
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");
    assert_eq!(
        fs::read_to_string(two.repo.join("src/feature.rs")).unwrap(),
        "pub fn two() {}\n"
    );
    assert_eq!(
        fs::read_to_string(two.repo.join("notes.txt")).unwrap(),
        "not committed\n"
    );
    assert!(!continued.worktree);
    assert_eq!(continued.branch.as_deref(), Some("feature"));
    assert_eq!(continued.unpushed, 1);
    assert_eq!(continued.work_not_carried, None);

    // The conversation: placed with its files, in the folder it ran in.
    assert_eq!(
        fs::read(two.carrier.placed.join("session.jsonl")).unwrap(),
        b"{\"turn\":1}\n{\"turn\":2}\n"
    );
    let target = two.carrier.target.lock().unwrap().clone().unwrap();
    let repo = dunce::canonicalize(&two.repo).unwrap();
    assert_eq!(target.project_root, repo);
    assert_eq!(target.folder, repo.join("src"));
    assert_eq!(continued.placed.session, "resumed");
    assert_eq!(continued.harness, HARNESS);

    // The home: this machine's, and the session is no longer elsewhere.
    assert_eq!(two.home_there(), None);
    assert!(two.a.homed_elsewhere(TOKEN).unwrap().is_some());

    // Nothing is kept to undo it by.
    assert!(two.here.inner().slot().waits.runs.is_empty());
    assert!(two.here.continue_undo(TOKEN).is_err());
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);

    // The machine it came from reads what was taken as its own snapshot
    // reads its checkout, so it can tell its later work apart.
    let away = two.a.moved_away().unwrap();
    assert_eq!(away.len(), 1);
    let took = away[0].took.clone().expect("took");
    let crate::work_snapshot::SnapshotOutcome::Ready(built) = crate::work_snapshot::build(
        &dunce::canonicalize(&two.a_repo).unwrap(),
        &[],
        SnapshotLimits::default(),
        None,
    )
    .unwrap() else {
        panic!("no snapshot there");
    };
    assert_eq!(took.head, built.key.head);
    assert_eq!(took.tree, built.key.work_tree);
    assert_eq!(took.staged, built.key.staged_tree);
    assert!(took.at.is_some());
}

impl Two {
    /// The account accepted a legacy claim before the reply was lost.
    fn legacy_claim_arrived(&self) {
        self.engine()
            .write_test_home(TOKEN, &self.project, T0 + 65_000);
    }

    /// Continues with every answer of the account lost from the claim on.
    fn go_with_the_claim_lost(&self) -> ContinueOutcome {
        let server = self.server.clone();
        let outcome = self
            .here
            .continue_here(
                &self.choice(),
                move |progress| {
                    if progress.step == Step::Placing && progress.state == StepState::Done {
                        server.state().offline = true;
                    }
                },
                &Cancel::new(),
            )
            .unwrap();
        // A pre-offer client left its placement waiting on a reply.
        let mut unsure = self.here.inner().take_unsure(TOKEN).unwrap();
        unsure.continued.transfer = None;
        self.here.inner().settle_unsure(TOKEN, Some(unsure));
        outcome
    }
}

#[test]
fn a_claim_whose_outcome_cannot_be_read_keeps_the_work_until_claimed_again() {
    let two = Two::new("continue-unsure");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    let ContinueOutcome::Unsure { checkout, kept, .. } = outcome else {
        panic!("not unsure: {outcome:?}");
    };
    assert_eq!(
        dunce::canonicalize(&checkout).unwrap(),
        dunce::canonicalize(&two.repo).unwrap()
    );
    assert_eq!(kept, None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);
    assert!(two.carrier.placed.exists());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");

    // Still unreadable: it stays unsure, and kept.
    let again = two.here.continue_claim(TOKEN).unwrap();
    assert!(matches!(again, ContinueOutcome::Unsure { .. }), "{again:?}");

    // Continuing again lays and places nothing over it, even with the
    // account reachable and the session still elsewhere.
    two.server.state().offline = false;
    let head = git(&two.repo, &["rev-parse", "HEAD"]);
    let (second, told) = two.go(None);
    assert!(
        matches!(second, ContinueOutcome::Unsure { .. }),
        "{second:?}"
    );
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(git(&two.repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);
    assert_eq!(two.here.inner().slot().waits.runs.len(), 1);
    two.server.state().offline = true;
    let again = two.here.continue_claim(TOKEN).unwrap();
    assert!(matches!(again, ContinueOutcome::Unsure { .. }), "{again:?}");

    two.server.state().offline = false;
    two.legacy_claim_arrived();
    let claimed = two.here.continue_claim(TOKEN).unwrap();
    let ContinueOutcome::Continued(continued) = claimed else {
        panic!("not continued: {claimed:?}");
    };
    assert_eq!(continued.branch.as_deref(), Some("feature"));
    assert_eq!(two.home_there(), None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);
    assert!(two.here.continue_claim(TOKEN).is_err());
}

#[test]
fn a_run_that_resumes_in_a_folder_of_its_checkout_is_claimed_after_a_restart() {
    let two = Two::new("continue-unsure-folder");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.reread();
    two.server.state().offline = false;
    two.legacy_claim_arrived();
    let claimed = two.here.continue_claim(TOKEN).unwrap();
    let ContinueOutcome::Continued(continued) = claimed else {
        panic!("not continued: {claimed:?}");
    };
    // The session ran in src, a folder of the checkout, and resumes there.
    assert_eq!(
        dunce::canonicalize(&continued.folder).unwrap(),
        dunce::canonicalize(two.repo.join("src")).unwrap()
    );
    assert_eq!(
        dunce::canonicalize(&continued.checkout).unwrap(),
        dunce::canonicalize(&two.repo).unwrap()
    );
    assert_eq!(two.home_there(), None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);
    assert!(listed(&two.here).is_empty());
}

#[test]
fn a_claim_whose_outcome_cannot_be_read_is_undone_on_the_users_word() {
    let two = Two::new("continue-unsure-undo");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;
    assert_eq!(two.here.continue_undo(TOKEN).unwrap().left, None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.repo.join("src/feature.rs").exists());
    assert!(two.here.continue_undo(TOKEN).is_err());
}

#[test]
fn an_undo_that_stops_keeps_the_run_waiting_until_undo_finishes() {
    let two = Two::new("continue-unsure-undo-stops");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;
    let laid = std::fs::read(two.repo.join("src/feature.rs")).unwrap();
    std::fs::write(two.repo.join("src/feature.rs"), "edited since\n").unwrap();

    let left = two
        .here
        .continue_undo(TOKEN)
        .unwrap()
        .left
        .expect("undo stops");
    assert!(left.contains("left laid"), "{left}");
    assert!(left.contains("was on the branch main"), "{left}");
    assert!(left.contains("tried again"), "{left}");
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");

    // The run still waits: continuing again is refused, and so is
    // claiming a home whose conversation is already out.
    let head = git(&two.repo, &["rev-parse", "HEAD"]);
    let (second, told) = two.go(None);
    let ContinueOutcome::Unsure { reason, .. } = second else {
        panic!("not refused: {second:?}");
    };
    assert!(reason.contains("undo it again"), "{reason}");
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(git(&two.repo, &["rev-parse", "HEAD"]), head);
    assert!(two.here.continue_claim(TOKEN).is_err());
    assert_eq!(two.here.inner().slot().waits.runs.len(), 1);

    // With the file put back, undo finishes without unplacing twice.
    std::fs::write(two.repo.join("src/feature.rs"), laid).unwrap();
    assert_eq!(two.here.continue_undo(TOKEN).unwrap().left, None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.repo.join("src/feature.rs").exists());
    assert!(two.here.inner().slot().waits.runs.is_empty());
}

#[test]
fn a_run_kept_as_it_is_after_its_undo_stopped_lets_continue_run_again() {
    let two = Two::new("continue-unsure-forget");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { whole: true, .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;
    std::fs::write(two.repo.join("src/feature.rs"), "edited since\n").unwrap();
    assert!(two.here.continue_undo(TOKEN).unwrap().left.is_some());
    let waiting = two.checks(None).unsure.expect("still waits");
    assert!(!waiting.whole);
    assert!(
        waiting.reason.contains("keep it as it is"),
        "{}",
        waiting.reason
    );

    // The user keeps the laid work: every undo now stops on it.
    git(&two.repo, &["commit", "-qam", "keep it"]);
    let kept = git(&two.repo, &["rev-parse", "HEAD"]);
    assert!(two.here.continue_undo(TOKEN).unwrap().left.is_some());

    two.here.continue_forget(TOKEN).unwrap();
    assert!(two.here.inner().slot().waits.runs.is_empty());
    assert!(two.checks(None).unsure.is_none());
    assert_eq!(git(&two.repo, &["rev-parse", "HEAD"]), kept);
    assert!(two.here.continue_forget(TOKEN).is_err());

    let (again, told) = two.go(None);
    assert!(matches!(again, ContinueOutcome::Continued(_)), "{again:?}");
    assert!(!told.is_empty());
}

impl Two {
    /// This machine after a restart: a fresh account on the same home,
    /// not connected, so the account is not there to ask.
    fn restarted(&self) -> AccountHere {
        let home = self._home._home.path();
        let mut registry = crate::adapter::Registry::default();
        registry.register(self.carrier.clone()).unwrap();
        registry.register(self.codex.clone()).unwrap();
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::with_registry(home, sink.clone(), registry));
        AccountHere::with_time(
            home,
            settings,
            None,
            sink,
            Arc::new(Clock(AtomicU64::new(T0))),
        )
    }

    /// The file runs left waiting are written to.
    fn waiting_file(&self) -> PathBuf {
        self.here.inner().waiting_path()
    }

    /// Reads the waiting runs from the state folder again, as a restart
    /// would.
    fn reread(&self) {
        self.here.inner().slot().waits = Waits::default();
    }
}

fn listed(here: &AccountHere) -> Vec<String> {
    here.continue_waiting()
        .into_iter()
        .map(|run| run.token)
        .collect()
}

#[test]
fn a_run_left_unsure_outlives_a_restart_without_the_account_and_with_its_home_here() {
    let two = Two::new("continue-unsure-restart");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { whole: true, .. }),
        "{outcome:?}"
    );
    // The claim was applied and only its answer lost: once sync reads
    // the home is this machine, the session is no longer elsewhere, and
    // its checks cannot be read; the run is still listed.
    two.server.state().offline = false;
    two.legacy_claim_arrived();
    assert_eq!(two.home_there(), None);
    assert!(two
        .here
        .continue_checks(TOKEN, &two.folders(), None, None)
        .is_err());
    let runs = two.here.continue_waiting();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].token, TOKEN);
    assert_eq!(runs[0].harness.as_deref(), Some(HARNESS));
    assert_eq!(runs[0].waiting.back_on.as_deref(), Some("main"));
    assert!(runs[0].waiting.whole);

    // After a restart with no account to ask, it is read back whole.
    let after = two.restarted();
    let runs = after.continue_waiting();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].waiting.whole, "{:?}", runs[0].waiting);
    assert_eq!(
        dunce::canonicalize(&runs[0].waiting.checkout).unwrap(),
        dunce::canonicalize(&two.repo).unwrap()
    );
    assert_eq!(
        runs[0]
            .project
            .as_deref()
            .map(|p| dunce::canonicalize(p).unwrap()),
        Some(dunce::canonicalize(&two.repo).unwrap())
    );
    // Claiming needs the account; the run waits on.
    let claim = after.continue_claim(TOKEN).unwrap();
    assert!(matches!(claim, ContinueOutcome::Unsure { .. }), "{claim:?}");

    // Undo needs none.
    let undone = after.continue_undo(TOKEN).unwrap();
    assert_eq!(undone.left, None);
    assert_eq!(undone.back_on.as_deref(), Some("main"));
    assert!(!undone.worktree);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.repo.join("src/feature.rs").exists());
    assert!(listed(&after).is_empty());
    assert!(!two.waiting_file().exists());
    assert!(listed(&two.restarted()).is_empty());
}

#[test]
fn a_waiting_file_that_cannot_be_read_holds_continuing_back_and_is_left_as_it_is() {
    let two = Two::new("continue-waiting-unreadable");
    two.publish(true);
    fs::create_dir_all(two.waiting_file().parent().unwrap()).unwrap();
    fs::write(two.waiting_file(), "{ not json").unwrap();
    two.reread();

    let checks = two.checks(None);
    assert!(!checks.can_continue);
    assert!(kinds(&checks).contains(&("unreadable", Level::Refuse)));
    let (outcome, told) = two.go(None);
    assert!(
        matches!(outcome, ContinueOutcome::Refused { .. }),
        "{outcome:?}"
    );
    assert!(told.is_empty());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(listed(&two.here).is_empty());
    assert_eq!(
        fs::read_to_string(two.waiting_file()).unwrap(),
        "{ not json"
    );
}

#[cfg(unix)]
#[test]
fn a_waiting_file_that_cannot_be_opened_holds_continuing_back() {
    use std::os::unix::fs::PermissionsExt;
    let two = Two::new("continue-waiting-denied");
    two.publish(true);
    fs::create_dir_all(two.waiting_file().parent().unwrap()).unwrap();
    fs::write(two.waiting_file(), "{}").unwrap();
    fs::set_permissions(two.waiting_file(), fs::Permissions::from_mode(0o000)).unwrap();
    two.reread();
    // A root user reads it anyway; then there is nothing to show.
    if fs::read(two.waiting_file()).is_err() {
        assert!(!two.checks(None).can_continue);
        let (outcome, _) = two.go(None);
        assert!(
            matches!(outcome, ContinueOutcome::Refused { .. }),
            "{outcome:?}"
        );
    }
    fs::set_permissions(two.waiting_file(), fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn an_entry_that_cannot_be_read_is_kept_and_only_let_go() {
    let two = Two::new("continue-waiting-broken");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;

    // One other entry, of a session elsewhere, cannot be read.
    let text = fs::read_to_string(two.waiting_file()).unwrap();
    let mut all: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text).unwrap();
    let odd = json!({ "continued": { "checkout": "/somewhere/else", "machine": "Mac mini" }, "title": "Other" });
    all.insert("other".into(), odd.clone());
    fs::write(two.waiting_file(), serde_json::to_string(&all).unwrap()).unwrap();
    two.reread();

    let runs = two.here.continue_waiting();
    assert_eq!(runs.len(), 2);
    let other = runs.iter().find(|run| run.token == "other").unwrap();
    assert!(other.waiting.only_forget);
    assert!(!other.waiting.whole);
    assert_eq!(other.title.as_deref(), Some("Other"));
    assert!(
        other.waiting.reason.contains("/somewhere/else"),
        "{}",
        other.waiting.reason
    );
    assert!(two.here.continue_undo("other").is_err());
    assert!(two.here.continue_claim("other").is_err());
    let mine = runs.iter().find(|run| run.token == TOKEN).unwrap();
    assert!(mine.waiting.whole);

    // Undoing this one keeps the other as it was written.
    assert_eq!(two.here.continue_undo(TOKEN).unwrap().left, None);
    let kept: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&fs::read(two.waiting_file()).unwrap()).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept["other"], odd);

    two.here.continue_forget("other").unwrap();
    assert!(listed(&two.here).is_empty());
    assert!(!two.waiting_file().exists());
}

#[test]
fn a_session_whose_own_entry_cannot_be_read_does_not_continue_again() {
    let two = Two::new("continue-waiting-own-broken");
    two.publish(true);
    fs::create_dir_all(two.waiting_file().parent().unwrap()).unwrap();
    fs::write(
        two.waiting_file(),
        json!({ TOKEN: { "continued": { "checkout": "/laid/here" } } }).to_string(),
    )
    .unwrap();
    two.reread();

    let waiting = two.checks(None).unsure.expect("waits");
    assert!(waiting.only_forget);
    let (outcome, told) = two.go(None);
    let ContinueOutcome::Unsure { only_forget, .. } = outcome else {
        panic!("continued over it: {outcome:?}");
    };
    assert!(only_forget);
    assert!(told.is_empty());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");

    two.here.continue_forget(TOKEN).unwrap();
    let (again, _) = two.go(None);
    assert!(matches!(again, ContinueOutcome::Continued(_)), "{again:?}");
}

#[test]
fn a_move_that_cannot_save_its_receipt_rolls_back_before_claiming() {
    let two = Two::new("continue-waiting-unsaved");
    two.publish(true);
    // Read while there is no file; then a folder where it goes, so
    // nothing can be written there.
    assert!(listed(&two.here).is_empty());
    fs::create_dir_all(two.waiting_file().join("held")).unwrap();
    let (outcome, _) = two.go(None);
    assert!(
        matches!(
            outcome,
            ContinueOutcome::Failed {
                step: Step::Home,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
    assert!(!two.carrier.placed.exists());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(listed(&two.here).is_empty());
}

#[test]
fn a_run_whose_end_cannot_be_written_comes_back_only_to_be_let_go() {
    for end in ["claim", "undo", "keep"] {
        let two = Two::new(&format!("continue-unremoved-{end}"));
        two.publish(true);
        let outcome = two.go_with_the_claim_lost();
        assert!(
            matches!(outcome, ContinueOutcome::Unsure { .. }),
            "{outcome:?}"
        );
        two.server.state().offline = false;

        super::REMOVAL_FAILS.with(|fails| fails.set(true));
        match end {
            "claim" => {
                two.legacy_claim_arrived();
                let claimed = two.here.continue_claim(TOKEN).unwrap();
                assert!(
                    matches!(claimed, ContinueOutcome::Continued(_)),
                    "{claimed:?}"
                );
            }
            "undo" => {
                let left = two.here.continue_undo(TOKEN).unwrap().left;
                assert!(left.unwrap().contains("could not be removed"));
            }
            _ => assert!(two.here.continue_forget(TOKEN).is_err()),
        }
        super::REMOVAL_FAILS.with(|fails| fails.set(false));
        let branch = git(&two.repo, &["branch", "--show-current"]);
        let unplaced = two.carrier.unplaced.load(Ordering::SeqCst);
        let runs = two.here.continue_waiting();
        assert!(runs[0].waiting.only_forget, "{end}: {:?}", runs[0].waiting);
        assert!(
            runs[0].waiting.reason.contains("come back after a restart"),
            "{}",
            runs[0].waiting.reason
        );

        // After a restart, with the record as it was left, it is known
        // only to have been ending: claim and undo are off.
        let after = two.restarted();
        let runs = after.continue_waiting();
        assert_eq!(runs.len(), 1, "{end}");
        assert!(runs[0].waiting.only_forget, "{end}: {:?}", runs[0].waiting);
        assert!(!runs[0].waiting.whole);
        assert!(
            runs[0].waiting.reason.contains("Chord stopped"),
            "{}",
            runs[0].waiting.reason
        );
        assert!(after.continue_claim(TOKEN).is_err(), "{end}");
        assert!(after.continue_undo(TOKEN).is_err(), "{end}");
        let (again, told) = {
            let told = Mutex::new(Vec::new());
            let again = after
                .continue_here(
                    &two.choice(),
                    |p| told.lock().unwrap().push(p.step),
                    &Cancel::new(),
                )
                .unwrap();
            (again, told.into_inner().unwrap())
        };
        assert!(
            matches!(
                again,
                ContinueOutcome::Unsure {
                    only_forget: true,
                    ..
                }
            ),
            "{again:?}"
        );
        assert!(told.is_empty());
        assert_eq!(git(&two.repo, &["branch", "--show-current"]), branch);
        assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), unplaced);

        after.continue_forget(TOKEN).unwrap();
        assert!(listed(&after).is_empty());
        assert!(!two.waiting_file().exists());
    }
}

#[test]
fn a_stale_receipt_leaves_work_done_since_in_the_checkout() {
    let two = Two::new("continue-stale-checkout");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;
    let saved = fs::read(two.waiting_file()).unwrap();

    // Staged on the session's branch since: the index is the user's. Undo
    // leaves it, and only keeping it as it is stays offered.
    fs::write(two.repo.join("staged.txt"), "mine\n").unwrap();
    git(&two.repo, &["add", "staged.txt"]);
    let left = two
        .here
        .continue_undo(TOKEN)
        .unwrap()
        .left
        .expect("refuses");
    assert!(left.contains("index"), "{left}");
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");
    assert!(git(&two.repo, &["diff", "--cached", "--name-only"]).contains("staged.txt"));
    let waiting = two.here.continue_waiting().remove(0).waiting;
    assert!(waiting.only_forget && !waiting.whole, "{waiting:?}");
    assert!(two.here.continue_undo(TOKEN).is_err());
    assert!(two.here.continue_claim(TOKEN).is_err());
    // It stays so after a restart.
    let after = two.restarted();
    assert!(after.continue_waiting()[0].waiting.only_forget);
    after.continue_forget(TOKEN).unwrap();
    assert!(listed(&after).is_empty());
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");
    git(&two.repo, &["rm", "-q", "--cached", "staged.txt"]);
    fs::remove_file(two.repo.join("staged.txt")).unwrap();

    // The undo ran whole, but stopped before its end was written: the
    // record read back after a restart still says all of it is laid.
    fs::write(two.waiting_file(), &saved).unwrap();
    let after = two.restarted();
    assert_eq!(after.continue_undo(TOKEN).unwrap().left, None);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    fs::write(two.waiting_file(), &saved).unwrap();

    // Claimed again from it, it finds the checkout back on the user's
    // branch and the conversation gone: it claims nothing and only
    // letting it go is offered.
    let after = two.restarted();
    let head = git(&two.repo, &["rev-parse", "HEAD"]);
    let claimed = after.continue_claim(TOKEN).unwrap();
    let ContinueOutcome::Unsure {
        only_forget, whole, ..
    } = claimed
    else {
        panic!("claimed over an undo: {claimed:?}");
    };
    assert!(only_forget && !whole);
    assert!(after.continue_undo(TOKEN).is_err());
    assert_eq!(git(&two.repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");

    // With the user's later work in the checkout, undo leaves it.
    fs::write(two.waiting_file(), &saved).unwrap();
    git(&two.repo, &["switch", "-qc", "later"]);
    fs::write(two.repo.join("later.txt"), "mine\n").unwrap();
    git(&two.repo, &["add", "later.txt"]);
    let index = fs::read(two.repo.join(".git/index")).unwrap();
    let after = two.restarted();
    let left = after.continue_undo(TOKEN).unwrap().left.expect("refuses");
    assert!(left.contains("HEAD"), "{left}");
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "later");
    assert_eq!(fs::read(two.repo.join(".git/index")).unwrap(), index);
    assert_eq!(listed(&after), vec![TOKEN.to_string()]);
    assert!(two.repo.join("later.txt").exists());
}

impl Two {
    /// Continues into a new worktree with the claim lost, answering the
    /// worktree.
    fn worktree_with_the_claim_lost(&self) -> PathBuf {
        self.publish(true);
        fs::write(self.repo.join("mine.txt"), "this checkout's own\n").unwrap();
        let outcome = self.go_with_the_claim_lost();
        let ContinueOutcome::Unsure {
            checkout,
            worktree,
            back_on,
            ..
        } = outcome
        else {
            panic!("not unsure: {outcome:?}");
        };
        assert!(worktree);
        assert_eq!(back_on, None);
        self.server.state().offline = false;
        PathBuf::from(&checkout)
    }
}

#[test]
fn a_stale_receipt_leaves_a_worktree_with_new_work_in_it() {
    let two = Two::new("continue-stale-worktree");
    let dir = two.worktree_with_the_claim_lost();
    fs::write(dir.join("new.txt"), "made in the worktree since\n").unwrap();

    let after = two.restarted();
    let undone = after.continue_undo(TOKEN).unwrap();
    let left = undone.left.expect("refuses");
    assert!(left.contains("worktree"), "{left}");
    assert!(undone.worktree);
    assert!(dir.join("new.txt").exists());
    assert_eq!(listed(&after), vec![TOKEN.to_string()]);
    assert!(after.continue_waiting()[0].waiting.only_forget);
    after.continue_forget(TOKEN).unwrap();
    assert!(dir.join("new.txt").exists());
}

#[test]
fn undo_leaves_a_worktree_holding_ignored_files_made_since() {
    for made in ["file", "folder", "other repository"] {
        let two = Two::new(&format!("continue-ignored-{}", made.replace(' ', "-")));
        let dir = two.worktree_with_the_claim_lost();
        let exclude = two.repo.join(".git/info/exclude");
        fs::create_dir_all(exclude.parent().unwrap()).unwrap();
        fs::write(&exclude, ".env\nlocal/\n").unwrap();
        let kept = match made {
            "file" => {
                fs::write(dir.join(".env"), "KEY=mine\n").unwrap();
                dir.join(".env")
            }
            "folder" => {
                fs::create_dir_all(dir.join("local")).unwrap();
                fs::write(dir.join("local/data.db"), "mine\n").unwrap();
                dir.join("local/data.db")
            }
            _ => {
                fs::remove_dir_all(&dir).unwrap();
                fs::create_dir_all(&dir).unwrap();
                git(&dir, &["init", "-q"]);
                fs::write(dir.join("mine.txt"), "mine\n").unwrap();
                dir.join("mine.txt")
            }
        };
        let after = two.restarted();
        let left = after.continue_undo(TOKEN).unwrap().left.expect("refuses");
        assert!(left.contains("undo leaves it"), "{made}: {left}");
        assert!(kept.exists(), "{made}");
        assert!(after.continue_waiting()[0].waiting.only_forget, "{made}");
        assert!(after.continue_undo(TOKEN).is_err());
        assert!(kept.exists(), "{made}");
    }
}

#[test]
fn a_claim_answered_moved_leaves_a_worktree_with_files_made_while_it_waited() {
    let two = Two::new("continue-claim-late-files");
    let dir = two.worktree_with_the_claim_lost();
    let exclude = two.repo.join(".git/info/exclude");
    fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    fs::write(&exclude, ".env\n").unwrap();
    two.server.state().offline = false;

    // Another machine takes the session over before this one claims it.
    let c_home = Scratch::new("continue-claim-late-third");
    let c = Engine::new(
        &c_home,
        id(1),
        store_for(&c_home, &two.key, &two.keys, 4),
        Arc::new(api_as(&two.fake, 4)),
        Arc::new(settings::Store::new(&c_home, Arc::new(Recorder::default()))),
    );
    c.start(T0 + 3).unwrap();
    c.pull(T0 + 7_000).unwrap();
    c.write_test_home(TOKEN, &two.project, T0 + 7_000);

    // The claim reads the worktree as laid, then waits on the account's
    // session record; meanwhile the user saves a file and an ignored one
    // there. The hook looks for that read alone, since the watch thread
    // reaches the account on its own too.
    let made = Arc::new(AtomicBool::new(false));
    {
        let (made, dir) = (made.clone(), dir.clone());
        two.server.hook(move |sent| {
            if sent.method == crate::account_signin::http::Method::Get
                && sent.path().starts_with("/v1/records/session/")
                && !made.swap(true, Ordering::SeqCst)
            {
                fs::write(dir.join("notes.txt"), "mine\n").unwrap();
                fs::write(dir.join(".env"), "KEY=mine\n").unwrap();
            }
        });
    }
    let claimed = two.here.continue_claim(TOKEN).unwrap();
    assert!(made.load(Ordering::SeqCst));
    let ContinueOutcome::Moved { left, .. } = claimed else {
        panic!("not moved: {claimed:?}");
    };
    let left = left.expect("undo leaves the worktree");
    assert!(left.contains("undo leaves it"), "{left}");
    assert!(dir.join("notes.txt").exists());
    assert!(dir.join(".env").exists());
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);
    assert!(two.carrier.placed.exists());

    // The run stays listed, after a restart too, to be let go.
    let after = two.restarted();
    let runs = after.continue_waiting();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].waiting.only_forget);
    assert!(after.continue_claim(TOKEN).is_err());
    assert!(after.continue_undo(TOKEN).is_err());
    after.continue_forget(TOKEN).unwrap();
    assert!(dir.join("notes.txt").exists());
    assert!(dir.join(".env").exists());
    assert!(listed(&after).is_empty());
}

#[test]
fn a_claim_after_its_worktree_is_gone_claims_nothing() {
    let two = Two::new("continue-claim-worktree-gone");
    let dir = two.worktree_with_the_claim_lost();
    git(
        &two.repo,
        &["worktree", "remove", "--force", &dir.to_string_lossy()],
    );
    let after = two.restarted();
    let claimed = after.continue_claim(TOKEN).unwrap();
    let ContinueOutcome::Unsure {
        only_forget,
        reason,
        ..
    } = claimed
    else {
        panic!("claimed a worktree that is gone: {claimed:?}");
    };
    assert!(only_forget);
    assert!(reason.contains("is gone"), "{reason}");
    assert!(after.continue_claim(TOKEN).is_err());
    assert!(!dir.exists());
}

#[test]
fn a_run_cancelled_before_it_begins_does_nothing() {
    let two = Two::new("continue-cancel-ahead");
    two.publish(true);
    let cancel = Cancel::new();
    cancel.cancel();
    let told = Mutex::new(Vec::new());
    let outcome = two
        .here
        .continue_here(
            &two.choice(),
            |p| told.lock().unwrap().push(p.step),
            &cancel,
        )
        .unwrap();
    assert!(
        matches!(
            outcome,
            ContinueOutcome::Cancelled {
                step: Step::Conversation,
                left: None
            }
        ),
        "{outcome:?}"
    );
    assert!(told.into_inner().unwrap().is_empty());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.carrier.placed.exists());
}

#[test]
fn an_unplace_that_fails_keeps_the_run_waiting_with_only_the_conversation() {
    let two = Two::new("continue-unsure-unplace-fails");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;
    two.carrier.fail_unplace.store(true, Ordering::SeqCst);
    let left = two
        .here
        .continue_undo(TOKEN)
        .unwrap()
        .left
        .expect("undo stops");
    assert!(left.contains("the conversation"), "{left}");
    assert!(left.contains("tried again"), "{left}");
    // The work is back; only the conversation waits.
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.repo.join("src/feature.rs").exists());
    let (second, told) = two.go(None);
    assert!(
        matches!(second, ContinueOutcome::Unsure { .. }),
        "{second:?}"
    );
    assert!(told.is_empty(), "{told:?}");
    assert!(two.here.continue_claim(TOKEN).is_err());

    two.carrier.fail_unplace.store(false, Ordering::SeqCst);
    assert_eq!(two.here.continue_undo(TOKEN).unwrap().left, None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert!(two.here.inner().slot().waits.runs.is_empty());
}

#[test]
fn a_run_being_claimed_or_undone_refuses_another_claim_undo_or_continue() {
    let two = Two::new("continue-unsure-busy");
    two.publish(true);
    let outcome = two.go_with_the_claim_lost();
    assert!(
        matches!(outcome, ContinueOutcome::Unsure { .. }),
        "{outcome:?}"
    );
    two.server.state().offline = false;
    let held = two.here.inner().take_unsure(TOKEN).unwrap();
    assert!(two.here.continue_claim(TOKEN).is_err());
    assert!(two.here.continue_undo(TOKEN).is_err());
    let (second, told) = two.go(None);
    assert!(
        matches!(second, ContinueOutcome::Unsure { .. }),
        "{second:?}"
    );
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 0);

    two.here.inner().settle_unsure(TOKEN, Some(held));
    assert_eq!(two.here.continue_undo(TOKEN).unwrap().left, None);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
}

#[test]
fn a_placing_that_fails_takes_the_work_back_out_and_leaves_the_home() {
    let two = Two::new("continue-fails");
    two.publish(true);
    two.carrier.fail.store(true, Ordering::SeqCst);
    let (outcome, told) = two.go(None);
    let ContinueOutcome::Failed { step, reason, left } = outcome else {
        panic!("not failed: {outcome:?}");
    };
    assert_eq!(step, Step::Placing);
    assert!(reason.contains("no room"), "{reason}");
    assert_eq!(left, None);
    assert_eq!(
        &told[told.len() - 3..],
        &[
            (Step::Placing, StepState::Failed),
            (Step::Placing, StepState::Undoing),
            (Step::Placing, StepState::Undone),
        ]
    );
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert!(!two.repo.join("notes.txt").exists());
    assert!(!two.repo.join("src/feature.rs").exists());
    assert_eq!(two.home_there(), Some(id(3)));
}

#[test]
fn cancelling_between_steps_undoes_what_was_done() {
    let two = Two::new("continue-cancel");
    two.publish(true);
    let (outcome, _) = two.go(Some(Step::Placing));
    let ContinueOutcome::Cancelled { step, left } = outcome else {
        panic!("not cancelled: {outcome:?}");
    };
    assert_eq!(step, Step::Home);
    assert_eq!(left, None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert!(!two.carrier.placed.exists());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert_eq!(two.home_there(), Some(id(3)));
}

/// The rollouts under the Codex home of this machine, by path under it.
fn codex_rollouts(home: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut dirs = vec![home.join("sessions")];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let relative = path.strip_prefix(home).unwrap();
                found.push((
                    relative.to_string_lossy().replace('\\', "/"),
                    fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }
    found
}

#[test]
fn a_codex_session_continues_with_its_rollout_rewritten_for_this_checkout() {
    let two = Two::new("continue-codex");
    two.publish_codex(true);
    let checks = two.checks(None);
    assert_eq!(checks.harness.as_deref(), Some(CODEX));
    assert!(
        checks.lines.iter().all(|line| line.level != Level::Refuse),
        "{:?}",
        checks.lines
    );
    let (outcome, _) = two.go(None);
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };
    assert_eq!(continued.harness, CODEX);
    assert_eq!(continued.placed.session, CODEX_THREAD);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");

    // The rollout: filed where Codex looks, its paths those of this
    // checkout, and Codex asked to read it in from the folder it resumes in.
    let repo = dunce::canonicalize(&two.repo).unwrap();
    let a_repo = dunce::canonicalize(&two.a_repo).unwrap();
    let here = repo.join("src").to_string_lossy().to_string();
    let there = a_repo.join("src").to_string_lossy().to_string();
    let rollouts = codex_rollouts(&two.codex.home);
    assert_eq!(rollouts.len(), 1, "{rollouts:?}");
    let (path, text) = &rollouts[0];
    assert_eq!(
        path,
        &format!("sessions/2026/12/01/{}", codex_rollout_name())
    );
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[0]["payload"]["cwd"], json!(here));
    assert_eq!(
        lines[0]["payload"]["runtime_workspace_roots"],
        json!([here])
    );
    assert_eq!(lines[1]["payload"]["cwd"], json!(here));
    // Text that only names the folder is kept as it was said.
    assert_eq!(
        lines[0]["payload"]["base_instructions"]["text"],
        json!(format!("You run in {there}"))
    );
    let asked = two.codex.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [(
            "read".to_string(),
            CODEX_THREAD.to_string(),
            Some(repo.join("src"))
        )]
    );

    assert_eq!(two.home_there(), None);
    assert!(two.here.inner().slot().waits.runs.is_empty());
}

#[test]
fn cancelling_a_codex_session_after_placing_takes_its_rollout_and_thread_away() {
    let two = Two::new("continue-codex-cancel");
    two.publish_codex(true);
    let (outcome, _) = two.go(Some(Step::Placing));
    let ContinueOutcome::Cancelled { step, left } = outcome else {
        panic!("not cancelled: {outcome:?}");
    };
    assert_eq!(step, Step::Home);
    assert_eq!(left, None);
    assert_eq!(codex_rollouts(&two.codex.home), []);
    // The stand-in enters nothing in Codex's index, so there is nothing for
    // Codex to forget; codex_place's own tests cover the forgetting.
    assert_eq!(two.codex.asked(), ["read"]);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    assert_eq!(two.home_there(), Some(id(3)));
}

#[test]
fn a_codex_thread_taken_back_elsewhere_says_what_it_costs_before_it_goes_on() {
    // The thread ran here first, in this checkout, and Codex here keeps it
    // in T. On machine a it ran another turn, and a message was taken back
    // there, which wrote the revision Codex there resumes.
    let two = Two::new("continue-codex-taken-back");
    let here_src = dunce::canonicalize(&two.repo)
        .unwrap()
        .join("src")
        .to_string_lossy()
        .to_string();
    let a_src = dunce::canonicalize(&two.a_repo)
        .unwrap()
        .join("src")
        .to_string_lossy()
        .to_string();
    let turn = |cwd: &str| {
        format!(
            "{}\n",
            json!({"type": "turn_context", "payload": {"cwd": cwd}})
        )
    };
    let t_there = codex_rollout(&a_src) + &turn(&a_src);
    // Matched as JSON strings, so a Windows path's backslashes are escaped.
    let (a_json, here_json) = (json!(a_src).to_string(), json!(here_src).to_string());
    let t_here = codex_rollout(&a_src)
        .replace(
            &format!("\"cwd\":{a_json}"),
            &format!("\"cwd\":{here_json}"),
        )
        .replace(
            &format!("\"runtime_workspace_roots\":[{a_json}]"),
            &format!("\"runtime_workspace_roots\":[{here_json}]"),
        );
    assert!(!t_here.contains(&a_json), "{t_here}");
    let mut meta: serde_json::Value = serde_json::from_str(
        crate::codex_carry::tests::first(CODEX_THREAD, &a_src, Some(CODEX_THREAD), "paginated")
            .trim_end(),
    )
    .unwrap();
    let two_lines = t_there
        .split_inclusive('\n')
        .take(2)
        .map(str::len)
        .sum::<usize>();
    meta["payload"]["history_base"]["end_byte_offset"] = json!(two_lines);
    let revision_name = crate::codex_carry::tests::name(
        CODEX_THREAD,
        "11-00-00",
        Some(crate::codex_carry::tests::REVISION),
    );
    let t_path = two
        .codex
        .home
        .join(format!("sessions/2026/12/01/{}", codex_rollout_name()));
    fs::create_dir_all(t_path.parent().unwrap()).unwrap();
    fs::write(&t_path, &t_here).unwrap();
    let db = rusqlite::Connection::open(two.codex.home.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT)")
        .unwrap();
    db.execute(
        "INSERT INTO threads VALUES (?1, ?2)",
        [CODEX_THREAD, &t_path.to_string_lossy()],
    )
    .unwrap();
    drop(db);
    two.publish_codex_rollouts(
        true,
        &[
            (codex_rollout_name(), t_there),
            (revision_name.clone(), format!("{meta}\n") + &turn(&a_src)),
        ],
    );
    assert!(!kinds(&two.checks(None)).contains(&("placing", Level::Warn)));

    // The first run stops once the conversation came, having done nothing,
    // and the card then says what continuing costs.
    let (outcome, told) = two.go(None);
    let ContinueOutcome::Refused { lines } = outcome else {
        panic!("not refused: {outcome:?}");
    };
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].level, Level::Warn);
    assert_eq!(lines[0].text, crate::codex_place::LET_GO);
    assert_eq!(
        told,
        [
            (Step::Conversation, StepState::Started),
            (Step::Conversation, StepState::Failed)
        ]
    );
    assert_eq!(fs::read_to_string(&t_path).unwrap(), t_here);
    assert_eq!(codex_rollouts(&two.codex.home).len(), 1);
    assert!(two.codex.asked().is_empty());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    let checks = two.checks(None);
    assert!(checks.can_continue && checks.warned, "{:?}", checks.lines);
    assert!(kinds(&checks).contains(&("placing", Level::Warn)));
    assert!(checks.lines.iter().any(|line| line.id == lines[0].id));
    // Read for another account's Codex home, the cost is not this one's.
    let kept = two.here.inner().slot().costs[TOKEN].clone();
    let other = (kept.0.clone(), two.repo.join("other"), kept.2.clone());
    two.here.inner().slot().costs.insert(TOKEN.into(), other);
    assert!(!kinds(&two.checks(None)).contains(&("placing", Level::Warn)));
    two.here.inner().slot().costs.insert(TOKEN.into(), kept);

    // Gone on past it, Codex here lets go of the thread and takes it in
    // afresh: T gains a's turn, and the revision comes beside it.
    let (outcome, _) = two.go(None);
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };
    assert_eq!(continued.placed.session, CODEX_THREAD);
    assert_eq!(two.codex.asked(), ["delete", "read"]);
    assert_eq!(
        fs::read_to_string(&t_path).unwrap(),
        t_here + &turn(&here_src)
    );
    let revision = fs::read_to_string(
        two.codex
            .home
            .join(format!("sessions/2026/12/01/{revision_name}")),
    )
    .unwrap();
    assert!(
        revision.contains(&format!("\"cwd\":{here_json}")),
        "{revision}"
    );
    assert!(two.here.inner().slot().costs.is_empty());
}

#[test]
fn a_session_another_machine_claimed_first_is_undone_and_names_that_machine() {
    let two = Two::new("continue-moved");
    two.publish(true);
    let c_home = Scratch::new("continue-moved-third");
    let c = Engine::new(
        &c_home,
        id(1),
        store_for(&c_home, &two.key, &two.keys, 4),
        Arc::new(api_as(&two.fake, 4)),
        Arc::new(settings::Store::new(&c_home, Arc::new(Recorder::default()))),
    );
    c.start(T0 + 3).unwrap();
    c.pull(T0 + 7_000).unwrap();
    let outcome = two
        .here
        .continue_here(
            &two.choice(),
            |progress| {
                if progress.step == Step::Placing && progress.state == StepState::Done {
                    c.write_test_home(TOKEN, &two.project, T0 + 7_000);
                }
            },
            &Cancel::new(),
        )
        .unwrap();
    let ContinueOutcome::Moved {
        machine_id, left, ..
    } = outcome
    else {
        panic!("not moved: {outcome:?}");
    };
    assert_eq!(machine_id, id(4).to_string());
    assert_eq!(left, None);
    assert_eq!(two.carrier.unplaced.load(Ordering::SeqCst), 1);
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
}

#[test]
fn work_not_in_the_account_goes_on_from_the_branch_the_remote_has() {
    let two = Two::new("continue-from-remote");
    git(
        &two.a_repo,
        &["push", "-q", &two.remote.to_string_lossy(), "feature"],
    );
    two.publish(false);
    let checks = two.checks(None);
    assert!(checks.can_continue, "{:?}", checks.lines);
    assert!(kinds(&checks).contains(&("not-carried", Level::Warn)));
    // The remote this checkout pushes to is the folder the branch is in.
    git(
        &two.repo,
        &["remote", "add", "pushed", &two.remote.to_string_lossy()],
    );
    git(&two.repo, &["config", "remote.pushDefault", "pushed"]);
    // A warning the card did not show refuses, naming it, though another
    // warning was gone on past.
    for warnings in [vec![], vec!["a warning shown before".to_string()]] {
        let unseen = two
            .here
            .continue_here(
                &ContinueChoice {
                    warnings,
                    ..two.choice()
                },
                |_| {},
                &Cancel::new(),
            )
            .unwrap();
        let ContinueOutcome::Refused { lines } = unseen else {
            panic!("went on unwarned: {unseen:?}");
        };
        assert!(
            lines.iter().all(|line| line.level == Level::Warn),
            "{lines:?}"
        );
        assert!(lines
            .iter()
            .any(|line| matches!(line.check, Check::WorkNotCarried { .. })));
    }
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "main");
    let (outcome, told) = two.go(None);
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };
    assert!(told.contains(&(Step::Commits, StepState::Fetching)));
    assert_eq!(continued.work_not_carried, Some(NotCarried::None));
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), "feature");
    assert!(two.repo.join("src/feature.rs").exists());
    assert!(!two.repo.join("notes.txt").exists());
}

#[test]
fn a_stream_is_fetched_over_the_head_its_record_published_and_no_other() {
    let two = Two::new("fetch-stream");
    two.publish(false);
    let engine = two.engine();
    let stream = engine.carrying(TOKEN).unwrap().unwrap().stream.unwrap();
    let keys = engine.epoch_keys().unwrap();
    let account = engine.account_id();
    let fetch = |head: &str, stop: &dyn Fn(u64, u64) -> bool| {
        fetch_stream(
            engine.api(),
            &keys,
            &account,
            &stream.id,
            head,
            u64::MAX,
            stop,
        )
    };
    let archives = fetch(&stream.head, &|_, _| false).unwrap();
    let opened: u64 = archives.iter().map(|a| a.len() as u64).sum();
    assert!(matches!(
        fetch_stream(
            engine.api(),
            &keys,
            &account,
            &stream.id,
            &stream.head,
            opened - 1,
            &|_, _| false
        ),
        Err(FetchError::Broken("too large"))
    ));
    fetch_stream(
        engine.api(),
        &keys,
        &account,
        &stream.id,
        &stream.head,
        opened,
        &|_, _| false,
    )
    .unwrap();
    let files = crate::account_here::conversations::unpack(&archives).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].bytes, b"{\"turn\":1}\n{\"turn\":2}\n");

    assert!(matches!(
        fetch(&"0".repeat(64), &|_, _| false),
        Err(FetchError::Stale)
    ));
    assert!(matches!(
        fetch(&stream.head, &|_, _| true),
        Err(FetchError::Cancelled)
    ));
    two.server
        .state()
        .transcripts
        .get_mut(&stream.id)
        .unwrap()
        .removed_at = Some(1);
    assert!(matches!(
        fetch(&stream.head, &|_, _| false),
        Err(FetchError::Gone)
    ));
}

#[test]
fn a_folder_inside_the_checkout_there_is_the_same_folder_here() {
    let here = Scratch::new("continue-folder-here");
    fs::create_dir_all(here.join("app/src")).unwrap();
    let origin = |root: &str, folder: &str, platform| Origin {
        project_root: root.into(),
        folder: folder.into(),
        home: "/home/sam".into(),
        platform,
    };
    let clean = |path: PathBuf| dunce::canonicalize(path).unwrap();
    let (project, folder) = folder_here(
        &origin("/u/sam/chord", "/u/sam/chord/app/src", Platform::Linux),
        None,
        &here,
        &here,
        &here,
        true,
    );
    assert_eq!(project, clean(here.to_path_buf()));
    assert_eq!(folder, clean(here.join("app/src")));

    let (_, folder) = folder_here(
        &origin(
            r"C:\Users\Sam\chord",
            r"c:\users\sam\CHORD\app",
            Platform::Windows,
        ),
        None,
        &here,
        &here,
        &here,
        true,
    );
    assert_eq!(folder, clean(here.join("app")));

    // A folder outside the checkout, or one missing here, is the project.
    // So is one whose parts are not plain names here.
    for there in [
        "/u/sam/other",
        "/u/sam/chord/gone",
        "/u/sam/chord/../other",
        r"/u/sam/chord/..\..\other",
        "/u/sam/chord/C:",
    ] {
        let (_, folder) = folder_here(
            &origin("/u/sam/chord", there, Platform::Linux),
            None,
            &here,
            &here,
            &here,
            true,
        );
        assert_eq!(folder, clean(here.to_path_buf()), "{there}");
    }

    // A project in a folder of its repository: the checkout there is its
    // root, found by taking the project's place in it off.
    let (project, folder) = folder_here(
        &origin("/u/sam/mono/app", "/u/sam/mono/app/src", Platform::Linux),
        None,
        &here.join("app"),
        &here,
        &here,
        true,
    );
    assert_eq!(project, clean(here.join("app")));
    assert_eq!(folder, clean(here.join("app/src")));
}

#[cfg(unix)]
#[test]
fn a_folder_linked_out_of_the_checkout_is_the_project() {
    let here = Scratch::new("continue-folder-link");
    let elsewhere = Scratch::new("continue-folder-elsewhere");
    std::os::unix::fs::symlink(&elsewhere, here.join("sub")).unwrap();
    let origin = |root: &str, folder: &str| Origin {
        project_root: root.into(),
        folder: folder.into(),
        home: "/home/sam".into(),
        platform: Platform::Linux,
    };
    let clean = |path: PathBuf| dunce::canonicalize(path).unwrap();
    let (project, folder) = folder_here(
        &origin("/u/sam/chord", "/u/sam/chord/sub"),
        None,
        &here,
        &here,
        &here,
        true,
    );
    assert_eq!(project, clean(here.to_path_buf()));
    assert_eq!(folder, clean(here.to_path_buf()));

    // The project's own folder in the repository is checked the same way.
    let (project, folder) = folder_here(
        &origin("/u/sam/chord/sub", "/u/sam/chord/sub"),
        None,
        &here.join("sub"),
        &here,
        &here,
        true,
    );
    assert_eq!(project, clean(here.to_path_buf()));
    assert_eq!(folder, clean(here.to_path_buf()));
}

#[test]
fn checks_and_outcomes_reach_the_window_in_its_own_names() {
    let cost = super::line(
        Check::Placing {
            harness: "codex".into(),
        },
        Level::Warn,
        "costs",
    );
    assert_eq!(
        serde_json::to_value(&cost).unwrap(),
        json!({ "kind": "placing", "harness": "codex", "level": "warn", "text": "costs", "id": cost.id })
    );
    let moved = ContinueOutcome::Moved {
        machine_id: "m".into(),
        machine: None,
        left: None,
    };
    assert_eq!(
        serde_json::to_value(&moved).unwrap(),
        json!({ "outcome": "moved", "machineId": "m", "machine": null, "left": null })
    );
    let unsure = ContinueOutcome::Unsure {
        reason: "offline".into(),
        checkout: "/c".into(),
        kept: None,
        whole: true,
        only_forget: false,
        worktree: false,
        back_on: Some("main".into()),
    };
    assert_eq!(
        serde_json::to_value(&unsure).unwrap(),
        json!({ "outcome": "unsure", "reason": "offline", "checkout": "/c", "kept": null, "whole": true, "onlyForget": false, "worktree": false, "backOn": "main" })
    );
    let undone = Undone {
        left: None,
        worktree: true,
        back_on: None,
    };
    assert_eq!(
        serde_json::to_value(&undone).unwrap(),
        json!({ "left": null, "worktree": true, "backOn": null })
    );
    let choice: ContinueChoice = serde_json::from_value(
        json!({ "token": TOKEN, "folders": [], "into": "worktree", "account": null }),
    )
    .unwrap();
    assert_eq!(choice.into, Some(Destination::Worktree));
    assert!(choice.warnings.is_empty());
    let keeps = CheckLine {
        check: Check::KeepsChanges {
            name: "chord/kept/main-here-20251128-0800".into(),
        },
        level: Level::Info,
        text: "kept".into(),
        id: String::new(),
    };
    assert_eq!(
        serde_json::to_value(&keeps).unwrap()["name"],
        json!("chord/kept/main-here-20251128-0800")
    );
}

#[test]
fn a_warning_that_says_something_new_has_a_new_id() {
    let version = |from: &str| {
        line(
            Check::Version {
                from: from.into(),
                here: "1.0".into(),
            },
            Level::Warn,
            format!("It ran under version {from}"),
        )
        .id
    };
    assert_ne!(version("1.1"), version("1.2"));
}

#[test]
fn a_record_file_repaired_counts_without_a_restart() {
    let two = Two::new("continue-waiting-repaired");
    two.publish(true);
    fs::create_dir_all(two.waiting_file().parent().unwrap()).unwrap();
    fs::write(two.waiting_file(), "not json").unwrap();
    two.reread();
    let checks = two.checks(None);
    assert!(!checks.can_continue);
    assert!(kinds(&checks).contains(&("unreadable", Level::Refuse)));

    // Moved away, as the check says: continuing goes on at once.
    fs::remove_file(two.waiting_file()).unwrap();
    let checks = two.checks(None);
    assert!(checks.can_continue, "{:?}", checks.lines);
    let (outcome, _) = two.go(None);
    assert!(
        matches!(outcome, ContinueOutcome::Continued(_)),
        "{outcome:?}"
    );
}

fn waiting_question(request: &str, call: &str) -> crate::integrated::Event {
    crate::integrated::Event::QuestionAsked {
        request: request.into(),
        call: Some(call.into()),
        parent: None,
        questions: vec![crate::integrated::Question {
            header: Some("Store".into()),
            question: "Which database?".into(),
            options: vec![],
            multiple: false,
            secret: false,
            other: true,
            optional: false,
        }],
        before_restart: false,
        mark: None,
    }
}

fn asked_by_all(events: &[crate::integrated::Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            crate::integrated::Event::QuestionAsked { request, .. }
            | crate::integrated::Event::PermissionAsked { request, .. } => Some(request.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn what_the_conversation_waited_on_there_comes_with_it_and_is_put_back_on_resume() {
    let two = Two::new("asks-carried");
    let there = crate::kept_asks::path(two._a_home.path());
    crate::kept_asks::keep(&there, "c0ffee", &waiting_question("q1", "toolu_1")).unwrap();
    crate::kept_asks::restore(&there, "c0ffee");
    crate::kept_asks::keep(&there, "c0ffee", &waiting_question("q2", "toolu_2")).unwrap();
    *two.asks.lock().unwrap() = crate::kept_asks::carried(&there, "c0ffee");
    two.publish(true);
    let (outcome, _) = two.go(None);
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };

    // Kept here for the conversation as placed, as asked there.
    let here = crate::kept_asks::path(two._home._home.path());
    let kept = crate::kept_asks::kept(&here, &continued.placed.session);
    assert_eq!(asked_by_all(&kept), ["restored:q1", "q2"]);
    // Put back on resume as one kept here is: each under a restored id.
    let back = crate::kept_asks::restore(&here, &continued.placed.session);
    assert_eq!(asked_by_all(&back), ["restored:q1", "restored:q2"]);
    assert!(back.iter().all(|asked| matches!(
        asked,
        crate::integrated::Event::QuestionAsked {
            before_restart: true,
            ..
        }
    )));
}

#[test]
fn a_record_that_carries_no_requests_leaves_none_waiting_here() {
    // An older machine publishes no requests with the conversation; one
    // kept here from an earlier stay of it is not put back.
    let two = Two::new("asks-older");
    let here = crate::kept_asks::path(two._home._home.path());
    crate::kept_asks::keep(&here, "resumed", &waiting_question("q0", "toolu_0")).unwrap();
    two.publish(true);
    let (outcome, _) = two.go(None);
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };
    assert_eq!(continued.placed.session, "resumed");
    assert!(!crate::kept_asks::holds(&here, "resumed"));
    // The record has no field for them at all, as an older version writes it.
}

/// An offer made for the machine that takes it.
fn made(offer: &Transfer) -> Taking<'_> {
    Taking {
        offer,
        found: false,
    }
}

use crate::account_here::holding::{Request, Status};

/// Polls the hold `req` as its mover does, until the copy is uploaded.
fn offered(
    source: &AccountHere,
    req: &Request,
    row: &crate::sessions_held::HeldRow,
) -> Result<Status, String> {
    let by = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let answer = source.hold(req, row, |_| panic!("stopped twice"))?;
        if !matches!(answer, Status::Uploading { .. }) {
            return Ok(answer);
        }
        assert!(std::time::Instant::now() < by, "the upload did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Two {
    fn source(&self) -> AccountHere {
        let home = self._a_home.path();
        let mut registry = crate::adapter::Registry::default();
        registry.register(self.carrier.clone()).unwrap();
        let sink = Arc::new(Recorder::default());
        let settings = Arc::new(settings::Store::with_registry(home, sink.clone(), registry));
        let source = AccountHere::with_time(
            home,
            settings,
            None,
            sink,
            Arc::new(Clock(AtomicU64::new(T0 + 50_000))),
        );
        source.inner().slot().engine = Some(self.a.clone());
        source
    }
}

#[test]
fn moving_recovers_on_the_source_after_a_crash_at_each_boundary() {
    use crate::held_moves;
    for phase in ["mark", "upload", "claim", "lost reply"] {
        let two = Two::new(phase);
        two.local_conversation();
        let source = two.source();
        let row = serde_json::from_value(json!({
            "token":TOKEN,"harness":HARNESS,"project":two.a_repo,
            "cwd":two.a_repo.join("src"),"conversation":"c0ffee","running":false
        }))
        .unwrap();
        let req = Request {
            token: TOKEN.into(),
            claim: uuid::Uuid::new_v4().to_string(),
            target: two.engine().this_device().unwrap().to_string(),
            now: false,
            cancel: false,
            renew: false,
            check: false,
            reports_failure: true,
            takes_notes: Some(true),
            takes_messages: true,
            takes_command_results: true,
        };
        let answer = source.hold(&req, &row, |save| {
            save(
                vec![json!({"message":"q","text":"next","images":[]})],
                &[waiting_question("q1", "toolu_1")],
            )?;
            if phase == "mark" {
                return Err("crash".into());
            }
            Ok(true)
        });
        let answer = answer.and_then(|_| offered(&source, &req, &row));
        let home = two._a_home.path();
        assert!(held_moves::check(home, TOKEN).is_err());
        assert!(two.a.pending_delete_streams().unwrap().is_empty());
        let transfer = if phase == "mark" {
            assert_eq!(answer.unwrap_err(), "crash");
            None
        } else {
            assert!(matches!(answer.unwrap(), Status::Held));
            two.engine().pull(T0 + 55_000).unwrap();
            let transfer = two
                .engine()
                .carrying(TOKEN)
                .unwrap()
                .unwrap()
                .offer
                .unwrap();
            assert_eq!(transfer.queue[0]["text"], "next");
            assert_eq!(transfer.asks[0]["asked"]["request"], "q1");
            Some(transfer)
        };
        let claimed = matches!(phase, "claim" | "lost reply");
        if claimed {
            two.engine().pull(T0 + 60_000).unwrap();
            let choice = ContinueChoice {
                claim: Some(req.claim.clone()),
                ..two.choice()
            };
            let outcome = two
                .here
                .continue_here(
                    &choice,
                    |progress| {
                        if phase == "lost reply" && progress.step == Step::Home {
                            two.server.state().offline = true;
                        }
                    },
                    &Cancel::new(),
                )
                .unwrap();
            let outcome = if phase == "lost reply" {
                assert!(
                    matches!(outcome, ContinueOutcome::Unsure { .. }),
                    "{outcome:?}"
                );
                two.server.state().offline = false;
                let from = two.a.this_device().unwrap();
                assert_eq!(
                    two.engine()
                        .change_home(
                            TOKEN,
                            from,
                            Change::Take(transfer.as_ref().map(made), None),
                            T0 + 61_000
                        )
                        .unwrap(),
                    Claim::Claimed
                );
                two.reread();
                assert!(held_moves::check_claimed(two._home._home.path(), TOKEN).is_err());
                assert!(two.here.continue_undo(TOKEN).is_err());
                let recovered = two.here.continue_claim(TOKEN).unwrap();
                assert!(held_moves::check_claimed(two._home._home.path(), TOKEN).is_ok());
                recovered
            } else {
                outcome
            };
            assert!(
                matches!(outcome, ContinueOutcome::Continued(_)),
                "{outcome:?}"
            );
        }
        drop(source);
        two.server.state().offline = true;
        two.source().inner().recover_moves();
        assert!(held_moves::check(home, TOKEN).is_err());
        two.server.state().offline = false;
        let restarted = two.source();
        assert!(held_moves::check(home, TOKEN).is_err());
        restarted.inner().recover_moves();
        assert_eq!(two.a.pending_delete_streams().unwrap().len(), 2);
        let here = two
            .engine()
            .homed_here()
            .unwrap()
            .contains(&TOKEN.to_owned());
        let there = two.a.homed_here().unwrap().contains(&TOKEN.to_owned());
        assert_ne!(here, there);
        assert_eq!(here, claimed);
        assert_eq!(held_moves::check(home, TOKEN).is_ok(), there);
        let owner = if here { two._home._home.path() } else { home };
        let session = if here { "resumed" } else { "c0ffee" };
        let asks = crate::kept_asks::kept(&crate::kept_asks::path(owner), session);
        assert_eq!(asked_by_all(&asks), ["q1"]);
        assert_eq!(held_moves::queued(owner, TOKEN).unwrap()[0]["text"], "next");
        if there {
            let renewal = Request { renew: true, ..req };
            assert!(restarted
                .hold(&renewal, &row, |_| panic!("late renewal"))
                .is_err());
        }
        if let Some(ticket) = transfer {
            let retry = two
                .engine()
                .change_home(
                    TOKEN,
                    two.a.this_device().unwrap(),
                    Change::Take(Some(made(&ticket)), None),
                    T0 + 70_000,
                )
                .unwrap();
            assert_eq!(retry == Claim::Claimed, here);
        }
    }
}

impl Two {
    fn local_conversation(&self) {
        let files = self._a_home.join("conversation");
        fs::create_dir_all(&files).unwrap();
        fs::write(files.join("session.jsonl"), b"{\"turn\":1}\n{\"turn\":2}\n").unwrap();
    }

    fn moving_row(&self) -> crate::sessions_held::HeldRow {
        serde_json::from_value(json!({
            "token":TOKEN,"harness":HARNESS,"project":self.a_repo,
            "cwd":self.a_repo.join("src"),"conversation":"c0ffee","running":false
        }))
        .unwrap()
    }

    /// A move of the session to the machine `target`.
    fn request(&self, target: Id) -> Request {
        Request {
            token: TOKEN.into(),
            claim: uuid::Uuid::new_v4().to_string(),
            target: target.to_string(),
            now: false,
            cancel: false,
            renew: false,
            check: false,
            reports_failure: true,
            takes_notes: Some(true),
            takes_messages: true,
            takes_command_results: true,
        }
    }

    /// Holds the session on `source` with `queue` waiting, for `req`.
    fn held(&self, source: &AccountHere, req: &Request, queue: Vec<serde_json::Value>) {
        let row = self.moving_row();
        let answer = source
            .hold(req, &row, |save| {
                save(queue.clone(), &[])?;
                Ok(true)
            })
            .unwrap();
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            json!({"state":"uploading","reportsFailure":req.reports_failure})
        );
        assert!(matches!(offered(source, req, &row).unwrap(), Status::Held));
    }

    /// Moves the session here, under `claim` when its machine offered one.
    fn take_here(&self, claim: Option<&str>) -> ContinueOutcome {
        self.engine().pull(T0 + 60_000).unwrap();
        let choice = ContinueChoice {
            claim: Some(claim.unwrap_or("fixture").to_string()),
            ..self.choice()
        };
        self.here
            .continue_here(&choice, |_| {}, &Cancel::new())
            .unwrap()
    }
}

fn message(id: &str) -> serde_json::Value {
    json!({"message": id, "text": id, "images": []})
}

fn queued_in(home: &Path) -> Vec<String> {
    crate::held_moves::queued(home, TOKEN)
        .unwrap()
        .iter()
        .map(|one| one["text"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_file_that_stays_behind_is_asked_about_before_the_session_moves() {
    let two = Two::new("left-behind");
    fs::write(two.a_repo.join("tides.sqlite"), vec![7; 11 * 1024 * 1024]).unwrap();
    two.publish(true);
    let checks = two.checks(None);
    assert!(checks.can_continue && checks.warned, "{checks:?}");
    assert!(
        kinds(&checks).contains(&("left-out", Level::Warn)),
        "{checks:?}"
    );
    let choice = ContinueChoice {
        warnings: Vec::new(),
        ..two.choice()
    };
    let outcome = two
        .here
        .continue_here(&choice, |_| {}, &Cancel::new())
        .unwrap();
    let ContinueOutcome::Refused { lines } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(
        matches!(&lines[0].check, Check::LeftOut { files, .. } if files[0].path == "tides.sqlite"),
        "{lines:?}"
    );
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
}

#[test]
fn a_third_machine_cannot_take_a_copy_or_another_machines_offer() {
    let two = Two::new("left-offer");
    two.local_conversation();
    let source = two.source();
    let req = two.request(id(9));
    two.held(&source, &req, vec![message("next")]);
    two.engine().pull(T0 + 60_000).unwrap();
    let mut choice = two.choice();
    choice.claim = None;
    assert!(two
        .here
        .continue_here(&choice, |_| {}, &Cancel::new())
        .unwrap_err()
        .contains("awake"));
    choice.claim = Some(req.claim);
    assert!(two
        .here
        .continue_here(&choice, |_| {}, &Cancel::new())
        .is_err());
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert_eq!(queued_in(two._a_home.path()), ["next"]);
}

#[test]
fn a_queue_taken_back_goes_along_with_the_next_move() {
    let two = Two::new("queue-again");
    two.local_conversation();
    let source = two.source();
    let there = two._a_home.path();
    two.held(&source, &two.request(id(9)), vec![message("first")]);
    source.take_back(TOKEN).unwrap();
    assert_eq!(queued_in(there), ["first"]);
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![message("second")]);
    assert!(matches!(
        two.take_here(Some(&req.claim)),
        ContinueOutcome::Continued(_)
    ));
    assert_eq!(queued_in(two._home._home.path()), ["first", "second"]);
    source.inner().last_recovery.lock().unwrap().take();
    source.inner().recover_moves();
    assert!(queued_in(there).is_empty());
}

#[test]
fn a_mark_left_behind_does_not_bring_its_queue_back() {
    let two = Two::new("old-mark");
    two.local_conversation();
    let source = two.source();
    let there = two._a_home.path();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![message("sent")]);
    assert!(matches!(
        two.take_here(Some(&req.claim)),
        ContinueOutcome::Continued(_)
    ));
    // The session comes back before the source looked at its mark, and
    // brings a message of its own.
    let from = two.a.this_device().unwrap();
    crate::held_moves::take_in(there, TOKEN, "return", &[message("new")]).unwrap();
    assert_eq!(
        two.engine()
            .change_home(TOKEN, from, Change::GiveBack(&|| Ok(())), T0 + 70_000)
            .unwrap(),
        Claim::Claimed
    );
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert_eq!(queued_in(there), ["new"]);
}

#[test]
fn a_mark_whose_session_went_blocks_its_start_with_its_queue_settled() {
    let two = Two::new("left-mark");
    two.local_conversation();
    let source = two.source();
    let there = two._a_home.path();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![message("sent")]);
    assert!(matches!(
        two.take_here(Some(&req.claim)),
        ContinueOutcome::Continued(_)
    ));
    // Its row is closed on the source, so the move is never listed there.
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    let mark = crate::held_moves::read(there, TOKEN).unwrap().unwrap();
    assert!(mark.left.is_some() && mark.queue.is_empty());
    assert!(queued_in(there).is_empty());
}

#[test]
fn a_claim_whose_record_stayed_is_not_taken_in_twice() {
    let two = Two::new("record-stayed");
    two.local_conversation();
    let source = two.source();
    let here = two._home._home.path();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![message("sent")]);
    two.engine().pull(T0 + 60_000).unwrap();
    let choice = ContinueChoice {
        claim: Some(req.claim.clone()),
        ..two.choice()
    };
    let ContinueOutcome::Continued(continued) = two
        .here
        .continue_here(&choice, |_| {}, &Cancel::new())
        .unwrap()
    else {
        panic!("not continued")
    };
    // The run's record as it stood before the claim, as a restart finds it
    // when it could not be removed.
    let unsure = Unsure {
        went_on: false,
        account_dir: two._home._home.join("account"),
        login_directory: None,
        home: two.a.this_device().unwrap(),
        laid: None,
        placed: None,
        continued: continued.clone(),
        title: None,
        back_on: None,
        ending: false,
        doubt: None,
        busy: false,
        unsaved: None,
        settled: None,
    };
    let all = json!({ TOKEN: serde_json::to_value(&unsure).unwrap() });
    fs::write(two.waiting_file(), all.to_string()).unwrap();
    two.reread();
    crate::held_moves::save_queue(here, TOKEN, &[]).unwrap();
    assert!(crate::held_moves::check_claimed(here, TOKEN).is_ok());
    assert!(two.here.continue_undo(TOKEN).is_err());
    assert!(matches!(
        two.here.continue_claim(TOKEN).unwrap(),
        ContinueOutcome::Continued(_)
    ));
    assert!(queued_in(here).is_empty());
    assert!(!two.waiting_file().exists());
}

#[test]
fn a_session_gone_from_the_account_is_released_with_its_queue() {
    let two = Two::new("record-gone");
    two.local_conversation();
    let source = two.source();
    let there = two._a_home.path();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![message("kept")]);
    two.server.state().offline = true;
    assert!(source.take_back(TOKEN).is_err());
    assert!(crate::held_moves::check(there, TOKEN).is_err());
    two.server.state().offline = false;
    // The record of a held session is not deleted here, so it is with the
    // mark set aside.
    let mark = crate::held_moves::read(there, TOKEN).unwrap().unwrap();
    crate::held_moves::remove(there, TOKEN).unwrap();
    two.a.delete_as_older_beta(T0 + 60_000);
    two.a.flush(T0 + 60_000, true).unwrap();
    crate::held_moves::save(there, &mark).unwrap();
    assert_eq!(
        two.a
            .change_home(TOKEN, id(2), Change::Inspect, T0 + 60_000)
            .unwrap(),
        Claim::Gone
    );
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert!(crate::held_moves::check(there, TOKEN).is_ok());
    assert_eq!(queued_in(there), ["kept"]);
}

#[test]
fn a_session_claimed_and_deleted_there_stays_held_as_moved_there() {
    let two = Two::new("deleted-there");
    two.local_conversation();
    let source = two.source();
    let there = two._a_home.path();
    let row = two.moving_row();
    source.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
    let to = two.engine().this_device().unwrap();
    let req = two.request(to);
    two.held(&source, &req, vec![message("sent")]);
    assert!(matches!(
        two.take_here(Some(&req.claim)),
        ContinueOutcome::Continued(_)
    ));
    two.engine().delete_as_older_beta(T0 + 70_000);
    two.engine().flush(T0 + 70_000, true).unwrap();

    // The feed brings the deletion and a pass over the sessions runs before
    // the source looks at its mark.
    two.a.pull(T0 + 71_000).unwrap();
    let write = || {
        two.a.flush(T0 + 72_000, true).unwrap();
        assert!(two.a.homed_here().unwrap().is_empty(), "written anew");
    };
    write();

    let moved_there = |source: &AccountHere| {
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
        assert!(crate::held_moves::check(there, TOKEN).is_err());
        assert!(queued_in(there).is_empty(), "the queue is not sent here");
        let view = source.moved_away(TOKEN).expect("listed as moved");
        assert_eq!(view.machine_id, to.to_string());
        assert_eq!(view.stage, crate::account_here::afterwards::Stage::Done);
    };
    moved_there(&source);
    write();
    moved_there(&source);

    // After a restart it is listed before the window says what it holds.
    drop(source);
    let source = two.source();
    source.inner().act_on_moves_if_due();
    assert!(source.moved_away(TOKEN).is_some());
    source.inner().recover_moves();
    moved_there(&source);
}

#[test]
fn a_session_deleted_under_an_earlier_device_id_is_released() {
    let two = Two::new("deleted-here-before");
    two.local_conversation();
    two.a.know_this_device().unwrap();
    let source = two.source();
    let there = two._a_home.path();
    two.held(&source, &two.request(id(9)), vec![message("kept")]);
    // The record of a held session is not deleted here, so it is with the
    // mark set aside.
    let mark = crate::held_moves::read(there, TOKEN).unwrap().unwrap();
    crate::held_moves::remove(there, TOKEN).unwrap();
    two.a.delete_as_older_beta(T0 + 60_000);
    two.a.flush(T0 + 60_000, true).unwrap();
    crate::held_moves::save(there, &mark).unwrap();
    let (source, _engine) = two.source_again(5);
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert_eq!(queued_in(there), ["kept"]);
}

impl Two {
    /// The source signed out and in again, under the device id `device`.
    fn source_again(&self, device: u8) -> (AccountHere, Arc<Engine>) {
        let home = self._a_home.path();
        let engine = Arc::new(Engine::new(
            home,
            id(1),
            store_for(home, &self.key, &self.keys, device),
            Arc::new(api_as(&self.fake, device)),
            Arc::new(settings::Store::new(home, Arc::new(Recorder::default()))),
        ));
        engine.know_this_device().unwrap();
        let source = self.source();
        source.inner().slot().engine = Some(engine.clone());
        let row = self.moving_row();
        source.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
        (source, engine)
    }
}

#[test]
fn a_hold_is_taken_back_under_the_device_id_of_a_later_sign_in() {
    let two = Two::new("signed-in-again");
    two.local_conversation();
    two.a.know_this_device().unwrap();
    let source = two.source();
    let there = two._a_home.path();
    two.held(&source, &two.request(id(9)), vec![message("next")]);
    drop(source);
    let (source, engine) = two.source_again(5);
    source.inner().act_on_moves_if_due();
    assert!(source.moved_away(TOKEN).is_none());
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert!(crate::held_moves::check(there, TOKEN).is_ok());
    assert_eq!(queued_in(there), ["next"]);
    assert!(engine.homed_here().unwrap().contains(&TOKEN.to_string()));
}

#[test]
fn sessions_under_an_earlier_device_id_are_this_machines_own() {
    let two = Two::new("own-sessions");
    two.a
        .prepare_move(TOKEN, Some(&two.project), T0 + 100)
        .unwrap();
    two.a.know_this_device().unwrap();
    let there = two._a_home.path();
    let asks = crate::kept_asks::path(there);
    crate::kept_asks::keep(&asks, "c0ffee", &waiting_question("q1", "toolu_1")).unwrap();
    let (source, engine) = two.source_again(5);
    source.inner().act_on_moves_if_due();
    assert!(source.moved_away(TOKEN).is_none(), "it went nowhere");
    assert_eq!(
        asked_by_all(&crate::kept_asks::kept(&asks, "c0ffee")),
        ["q1"]
    );
    until("the home written under the new device id", || {
        engine.homed_here().unwrap().contains(&TOKEN.to_string())
    });
}

#[test]
fn a_session_claimed_while_its_machine_was_signed_out_stays_claimed() {
    let two = Two::new("claimed-signed-out");
    two.publish(true);
    two.a.know_this_device().unwrap();
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    // The mirror of the source still names its earlier id.
    let (source, engine) = two.source_again(5);
    source.inner().act_on_moves_if_due();
    until("the look at the homes over", || {
        !source
            .inner()
            .taking_up
            .load(std::sync::atomic::Ordering::SeqCst)
    });
    assert!(engine.homed_here().unwrap().is_empty());
    assert_eq!(
        engine.moved_away().unwrap()[0].to,
        two.engine().this_device().unwrap()
    );
}

impl Two {
    /// Moves the session here with the answer to the claim lost, as in the
    /// lost reply phase above, and answers the source that held it.
    fn claimed_unheard(&self) -> AccountHere {
        self.claimed_under(None)
    }

    fn claimed_under(&self, account: Option<String>) -> AccountHere {
        self.local_conversation();
        let source = self.source();
        let row = self.moving_row();
        source.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
        let req = self.request(self.engine().this_device().unwrap());
        self.held(&source, &req, vec![message("next")]);
        self.engine().pull(T0 + 60_000).unwrap();
        let offer = self.engine().carrying(TOKEN).unwrap().unwrap().offer;
        let choice = ContinueChoice {
            account,
            claim: Some(req.claim.clone()),
            ..self.choice()
        };
        let outcome = self
            .here
            .continue_here(
                &choice,
                |progress| {
                    if progress.step == Step::Home {
                        self.server.state().offline = true;
                    }
                },
                &Cancel::new(),
            )
            .unwrap();
        assert!(
            matches!(outcome, ContinueOutcome::Unsure { .. }),
            "{outcome:?}"
        );
        self.server.state().offline = false;
        assert_eq!(
            self.engine()
                .change_home(
                    TOKEN,
                    self.a.this_device().unwrap(),
                    Change::Take(offer.as_ref().map(made), None),
                    T0 + 61_000
                )
                .unwrap(),
            Claim::Claimed
        );
        self.reread();
        source
    }

    /// The session is here with what it brought, and nowhere else.
    fn only_here(&self, source: &AccountHere) {
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
        let there = self._a_home.path();
        assert!(queued_in(there).is_empty());
        assert!(
            source.moved_away(TOKEN).is_some() || crate::held_moves::check(there, TOKEN).is_err()
        );
        let here = self._home._home.path();
        assert!(self.carrier.placed.exists());
        assert!(crate::held_moves::check_claimed(here, TOKEN).is_ok());
        assert_eq!(queued_in(here), ["next"]);
        assert!(!self.waiting_file().exists());
    }
}

#[test]
fn a_legacy_claim_that_never_arrived_cannot_take_a_sleeping_session() {
    let two = Two::new("claim-legacy");
    two.publish(true);
    assert!(matches!(
        two.go_with_the_claim_lost(),
        ContinueOutcome::Unsure { .. }
    ));
    two.server.state().offline = false;
    assert!(matches!(
        two.here.continue_claim(TOKEN).unwrap(),
        ContinueOutcome::Moved { .. }
    ));
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
    assert!(!two.carrier.placed.exists());
}

#[test]
fn a_claim_made_before_a_sign_out_is_this_machines_own() {
    let two = Two::new("claim-signed-in-again");
    let source = two.claimed_unheard();
    let home = two._home._home.path();
    two.engine().know_this_device().unwrap();
    let engine = Arc::new(Engine::new(
        home,
        id(1),
        store_for(home, &two.key, &two.keys, 6),
        Arc::new(api_as(&two.fake, 6)),
        Arc::new(settings::Store::new(home, Arc::new(Recorder::default()))),
    ));
    engine.know_this_device().unwrap();
    // Without the thread that writes the homes anew.
    let here = two.restarted();
    here.inner().slot().engine = Some(engine.clone());
    assert!(engine.homed_here().unwrap().is_empty());
    let outcome = here.continue_claim(TOKEN).unwrap();
    assert!(
        matches!(outcome, ContinueOutcome::Continued(_)),
        "{outcome:?}"
    );
    two.only_here(&source);
}

impl Two {
    fn deleted_late(&self) {
        let engine = self.engine();
        engine.pull(T0 + 60_000).unwrap();
        let device = engine.this_device().unwrap();
        let mut locked = engine.folder().lock().unwrap();
        let mirrors = locked.state.records.get_mut("session").unwrap();
        let mirror = mirrors.values_mut().next().unwrap();
        mirror.body.fields.get_mut("home").unwrap().value = json!(device.to_string());
        mirror.deleting = true;
        locked.save().unwrap();
        drop(locked);
        engine.delete_as_older_beta(T0 + 60000);
    }

    /// The source writes the session's record again, as the home.
    fn written_anew(&self) {
        self.a.write_test_home(TOKEN, &self.project, T0 + 72000);
    }

    /// The session held here for a move, its record deleted by the other
    /// machine and then back, naming this one, with an offer standing.
    fn back_with_an_offer(&self) -> AccountHere {
        self.local_conversation();
        let source = self.source();
        let req = self.request(id(9));
        self.held(&source, &req, vec![message("next")]);
        self.engine().pull(T0 + 59_000).unwrap();
        let offer = self.engine().carrying(TOKEN).unwrap().unwrap().offer;
        self.deleted_late();
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
        // Another writer brought the record back, which this machine does
        // not do itself while the session is held.
        let mark = crate::held_moves::file(self._a_home.path(), TOKEN);
        let aside = mark.with_extension("aside");
        fs::rename(&mark, &aside).unwrap();
        self.written_anew();
        fs::rename(&aside, &mark).unwrap();
        self.a
            .change_home(
                TOKEN,
                self.a.this_device().unwrap(),
                Change::Offer(&offer.unwrap()),
                T0 + 73000,
            )
            .unwrap();
        assert!(self.offered_there());
        source
    }

    fn offered_there(&self) -> bool {
        self.engine().pull(T0 + 80_000).unwrap();
        self.engine().carrying(TOKEN).unwrap().is_some()
    }
}

#[test]
fn a_session_another_machine_deleted_late_starts_here_on_the_users_word() {
    let two = Two::new("start-anyway");
    two.local_conversation();
    let source = two.source();
    let there = two._a_home.path();
    let row = two.moving_row();
    source.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
    use crate::acp::results;
    let file = results::file(there, HARNESS, "c0ffee");
    let result = saved_result("c", "built");
    results::import(&file, std::slice::from_ref(&result)).unwrap();
    assert!(source.start_here_anyway(TOKEN).is_err(), "nothing held");
    crate::held_moves::save_queue(there, TOKEN, &[message("first")]).unwrap();
    two.held(&source, &two.request(id(9)), vec![message("second")]);
    assert!(source.start_here_anyway(TOKEN).is_err(), "nothing deleted");
    two.deleted_late();
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    assert!(!crate::held_moves::file(there, TOKEN)
        .with_extension("queue")
        .exists());
    assert!(source.moved_away(TOKEN).unwrap().deleted);
    two.server.state().offline = true;
    assert!(source.start_here_anyway(TOKEN).is_err());
    assert!(crate::held_moves::check(there, TOKEN).is_err());
    two.server.state().offline = false;

    assert!(matches!(
        source.start_here_anyway(TOKEN).unwrap(),
        Status::Released
    ));
    assert!(crate::held_moves::check(there, TOKEN).is_ok());
    assert!(source.moved_away(TOKEN).is_none());
    assert!(!crate::kept_asks::went(
        &crate::kept_asks::path(there),
        "c0ffee"
    ));
    assert_eq!(queued_in(there), ["first", "second"]);
    assert_eq!(results::load(&file).unwrap(), [result]);
    two.a
        .prepare_move(TOKEN, Some(&two.project), T0 + 72_000)
        .unwrap();
    two.engine().pull(T0 + 73_000).unwrap();
    assert_eq!(
        two.engine().homed_elsewhere(TOKEN).unwrap().unwrap(),
        two.a.this_device().unwrap()
    );
}

#[test]
fn starting_here_anyway_withdraws_an_offer_that_stands() {
    let two = Two::new("anyway-offer");
    let source = two.back_with_an_offer();
    assert!(matches!(
        source.start_here_anyway(TOKEN).unwrap(),
        Status::Released
    ));
    assert!(!two.offered_there());
    assert_eq!(queued_in(two._a_home.path()), ["next"]);
}

#[test]
fn a_deleted_session_that_is_back_keeps_its_queue_and_offers_nothing() {
    let two = Two::new("back-by-itself");
    let source = two.back_with_an_offer();
    let there = two._a_home.path();
    two.server.state().offline = true;
    assert!(source.take_back(TOKEN).is_err());
    assert!(crate::held_moves::check(there, TOKEN).is_err());
    two.server.state().offline = false;
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert!(crate::held_moves::check(there, TOKEN).is_ok());
    assert!(source.moved_away(TOKEN).is_none());
    assert_eq!(queued_in(there), ["next"]);
    assert!(!two.offered_there());
}

impl Two {
    fn home_now(&self) -> Id {
        self.a.pull(T0 + 90_000).unwrap();
        let here = self.engine().this_device().unwrap();
        let there = self.a.this_device().unwrap();
        if self.a.homed_here().unwrap().contains(&TOKEN.to_string()) {
            there
        } else {
            here
        }
    }
}

const GONE_BACK: MovedBack = MovedBack::Back {
    machine: None,
    left: None,
    conversation: false,
    files: false,
};

impl Two {
    /// Moves the session back, with a window told how it ended.
    fn undo(&self) -> Result<MovedBack, String> {
        let back = self.here.move_back(TOKEN, || Ok(()))?;
        if !matches!(back, MovedBack::Unsure { .. }) {
            self.here.moved_back_told(TOKEN).unwrap();
        }
        Ok(back)
    }

    /// Loses what the account answers from the write that gives the
    /// session back on, or the write itself where it is not `heard`.
    fn losing_the_way_back(&self, heard: bool) {
        let server = self.server.clone();
        let done = AtomicBool::new(false);
        self.server.hook(move |sent| {
            let record = sent.path().contains("records/session/");
            if record
                && sent.method == crate::account_signin::http::Method::Put
                && !done.swap(true, Ordering::SeqCst)
            {
                let mut state = server.state();
                state.offline = true;
                if !heard {
                    state
                        .unreachable
                        .insert(sent.path().trim_start_matches("/v1/").to_string());
                }
            }
        });
    }

    /// The other machine archives the session, as its home.
    fn archived_there(&self) {
        self.a.pull(T0 + 64_000).unwrap();
        self.a.delete_as_older_beta(T0 + 64_000);
        self.a.flush(T0 + 64_000, true).unwrap();
        self.engine().pull(T0 + 65_000).unwrap();
    }

    /// The sessions the account has, as this machine writes the rows of
    /// its window.
    fn after_a_pass(&self) -> usize {
        self.engine().flush(T0 + 70_000, true).unwrap();
        self.a.pull(T0 + 71_000).unwrap();
        let there = self.a.homed_here().unwrap().len();
        there + usize::from(self.a.homed_elsewhere(TOKEN).unwrap().is_some())
    }

    /// Moves the session here and back, with the account's answer to the
    /// way back lost: it has the session there where `heard`.
    fn back_unanswered(&self, heard: bool) {
        self.publish(true);
        assert!(matches!(
            self.take_here(None),
            ContinueOutcome::Continued(_)
        ));
        self.losing_the_way_back(heard);
        let undone = self.undo().unwrap();
        assert!(
            matches!(undone, MovedBack::Unsure { anyway: None, .. }),
            "{undone:?}"
        );
        let mut state = self.server.state();
        state.offline = false;
        state.unreachable.clear();
        drop(state);
        self.engine().pull(T0 + 62_000).unwrap();
        assert_eq!(self.engine().homed_here().unwrap().is_empty(), heard);
    }
}

#[test]
fn a_way_back_the_account_did_not_answer_is_held_and_asked_again() {
    for heard in [true, false] {
        let two = Two::new("back-unanswered");
        two.back_unanswered(heard);
        // It stays listed after a sync that has it there, and nothing of it
        // goes on here, also in another process.
        let listed = two.here.moved_here();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].returning);
        let home = &*two.here.inner().home;
        for check in [
            crate::held_moves::check_returning(home, Some(TOKEN), None),
            crate::held_moves::check_returning(home, None, Some("resumed")),
            two.here.stay_here(TOKEN),
        ] {
            assert!(check.unwrap_err().contains("going back to"));
        }
        assert!(crate::held_moves::claim_waits(home, TOKEN));
        assert!(two.carrier.placed.exists());

        assert_eq!(two.undo().unwrap(), GONE_BACK);
        assert!(two.here.moved_here().is_empty());
        assert!(!two.carrier.placed.exists());
        assert!(crate::held_moves::check_returning(home, Some(TOKEN), None).is_ok());
        assert_eq!(two.home_now(), two.a.this_device().unwrap());
    }
}

#[test]
fn a_way_back_that_was_never_sent_leaves_the_session_here() {
    let two = Two::new("back-not-sent");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.server.state().offline = true;
    assert!(two.undo().is_err());
    let home = &*two.here.inner().home;
    assert!(crate::held_moves::check_returning(home, Some(TOKEN), None).is_ok());
    assert!(!two.here.moved_here()[0].returning);
    assert!(two.carrier.placed.exists());
    two.server.state().offline = false;
    assert_eq!(two.undo().unwrap(), GONE_BACK);
}

#[test]
fn a_session_archived_where_it_went_back_to_does_not_come_back_here() {
    let two = Two::new("back-archived");
    two.back_unanswered(true);
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    two.here.inner().slot().held.rows = vec![row];
    two.archived_there();
    // Its row is still here until the account is asked.
    assert_eq!(two.after_a_pass(), 0);
    assert_eq!(
        two.here.move_back(TOKEN, || Ok(())).unwrap(),
        MovedBack::Gone
    );
    assert!(two.carrier.placed.exists(), "the copy here stays");
    let home = &*two.here.inner().home;
    assert!(crate::held_moves::check_returning(home, Some(TOKEN), None).is_err());
    assert_eq!(two.after_a_pass(), 0);

    two.here.moved_back_told(TOKEN).unwrap();
    assert!(two.here.moved_here().is_empty());
    assert_eq!(two.after_a_pass(), 0);
}

#[test]
fn a_second_ask_answers_how_the_way_back_ended() {
    let two = Two::new("back-asked-twice");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    for _ in 0..2 {
        assert_eq!(two.here.move_back(TOKEN, || Ok(())).unwrap(), GONE_BACK);
        // A window that did not hear of it finds it, and starts nothing.
        assert!(two.here.moved_here()[0].returning);
        assert!(two.here.stay_here(TOKEN).is_err());
    }
    two.here.moved_back_told(TOKEN).unwrap();
    assert!(two.here.moved_here().is_empty());
    // With nothing kept of it, its home says where it is.
    let there = two.here.move_back(TOKEN, || Ok(())).unwrap();
    assert!(
        matches!(
            &there,
            MovedBack::Back {
                machine: Some(_),
                left: None,
                ..
            }
        ),
        "{there:?}"
    );
}

#[test]
fn signing_out_finishes_a_way_back_the_account_can_still_be_asked_about() {
    for heard in [true, false] {
        let two = Two::new("back-sign-out");
        two.back_unanswered(heard);
        two.here.sign_out().unwrap();
        assert_eq!(two.here.move_back(TOKEN, || Ok(())).unwrap(), GONE_BACK);
        two.here.moved_back_told(TOKEN).unwrap();
        assert!(two.here.moved_here().is_empty());
        two.a.pull(T0 + 90_000).unwrap();
        assert!(two.a.homed_here().unwrap().contains(&TOKEN.to_string()));
    }
}

#[test]
fn a_session_going_back_while_signed_out_starts_here_only_on_the_users_word() {
    let two = Two::new("back-signed-out");
    two.back_unanswered(true);
    assert!(
        two.here.start_here_anyway(TOKEN).is_err(),
        "it can be asked"
    );
    let here = two.restarted();
    let home = &*here.inner().home;
    let cannot = |why: CannotAsk| {
        let unsure = here.move_back(TOKEN, || Ok(())).unwrap();
        assert!(
            matches!(&unsure, MovedBack::Unsure { anyway: Some(is), .. } if *is == why),
            "{unsure:?}"
        );
        assert!(crate::held_moves::check_returning(home, Some(TOKEN), None).is_err());
    };
    cannot(CannotAsk::SignedOut);
    cannot(CannotAsk::SignedOut);
    // Deleting the account does not say where it is either.
    here.inner().release_moves_of(&id(1));
    assert!(here.moved_here()[0].returning);
    cannot(CannotAsk::Deleted);

    assert!(matches!(
        here.start_here_anyway(TOKEN).unwrap(),
        Status::Released
    ));
    assert!(crate::held_moves::check_returning(home, Some(TOKEN), None).is_ok());
    assert!(!crate::home::dir(home)
        .join(crate::held_moves::MOVED_HERE)
        .exists());
    assert!(two.carrier.placed.exists());
}

#[test]
fn another_account_is_not_asked_about_a_way_back() {
    let two = Two::new("back-other-account");
    two.back_unanswered(true);
    let file = crate::home::dir(&two.here.inner().home).join(crate::held_moves::MOVED_HERE);
    let mut kept: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(kept[TOKEN]["account"], id(1).to_string());
    kept[TOKEN]["account"] = id(7).to_string().into();
    fs::write(&file, kept.to_string()).unwrap();
    assert!(matches!(
        two.undo().unwrap(),
        MovedBack::Unsure {
            anyway: Some(CannotAsk::OtherAccount),
            ..
        }
    ));
}

#[test]
fn a_deleted_account_leaves_no_move_to_undo() {
    let two = Two::new("back-deleted-account");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    let file = crate::home::dir(&two.here.inner().home).join(crate::held_moves::MOVED_HERE);
    two.here.inner().release_moves_of(&id(7));
    assert!(file.exists());
    two.here.inner().release_moves_of(&id(1));
    assert!(!file.exists());
}

#[test]
fn a_move_is_undone_after_this_machine_signed_in_again() {
    for written_anew in [false, true] {
        let two = Two::new("undo-signed-in-again");
        two.publish(true);
        assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
        let home = two._home._home.path();
        two.engine().know_this_device().unwrap();
        let engine = Arc::new(Engine::new(
            home,
            id(1),
            store_for(home, &two.key, &two.keys, 6),
            Arc::new(api_as(&two.fake, 6)),
            Arc::new(settings::Store::new(home, Arc::new(Recorder::default()))),
        ));
        engine.know_this_device().unwrap();
        let here = two.restarted();
        here.inner().slot().engine = Some(engine.clone());
        // The account names the device id this machine had before, until
        // the home is written under the new one.
        assert!(engine.homed_here().unwrap().is_empty());
        if written_anew {
            let row = two.moving_row();
            here.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
            here.inner().act_on_moves_if_due();
            until("the home written under the new device id", || {
                engine.homed_here().unwrap().contains(&TOKEN.to_string())
            });
            assert_eq!(here.moved_here().len(), 1);
        }
        assert_eq!(here.move_back(TOKEN, || Ok(())).unwrap(), GONE_BACK);
        here.moved_back_told(TOKEN).unwrap();
        assert!(here.moved_here().is_empty());
        assert!(!two.carrier.placed.exists());
        two.a.pull(T0 + 90_000).unwrap();
        assert!(two.a.homed_here().unwrap().contains(&TOKEN.to_string()));
    }
}

#[test]
fn a_session_that_moved_here_again_with_messages_is_not_undone_by_its_earlier_move() {
    let two = Two::new("earlier-move-left");
    let source = two.claimed_unheard();
    let file = crate::home::dir(&two.here.inner().home).join(crate::held_moves::MOVED_HERE);
    fs::write(&file, json!({ TOKEN: { "movedAt": 1 } }).to_string()).unwrap();
    assert!(matches!(
        two.here.continue_claim(TOKEN).unwrap(),
        ContinueOutcome::Continued(_)
    ));
    let listed = two.here.moved_here();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].undo && listed[0].at > 1);
    assert!(two.undo().is_err());
    two.only_here(&source);
}

#[test]
fn archive_releases_only_after_the_previous_machine_claims_the_deleted_home() {
    let two = Two::new("archive-home");
    two.publish(true);
    let source = two.source();
    source.inner().slot().held.rows =
        vec![crate::account_here::SessionRow::from(&two.moving_row())];
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.a.pull(T0 + 62000).unwrap();
    source.inner().act_on_moves_if_due();
    until("departure settled", || {
        source
            .moved_away(TOKEN)
            .is_some_and(|view| view.stage == crate::account_here::afterwards::Stage::Done)
    });
    two.here.sessions_gone(vec![TOKEN.into()]).unwrap();
    until("home deleted by the account runner", || {
        two.engine()
            .folder()
            .peek()
            .unwrap()
            .archived_homes
            .is_empty()
    });
    two.a.pull(T0 + 65000).unwrap();
    assert!(source.moved_away(TOKEN).unwrap().deleted);
    assert!(matches!(
        source.start_here_anyway(TOKEN).unwrap(),
        Status::Released
    ));
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
    assert!(two.engine().reclaim_home(TOKEN, T0 + 67000).is_err());
    // The test agent is shared by the two machines. Forget the archived placement.
    *two.carrier.target.lock().unwrap() = None;
    let target = two.engine().this_device().unwrap();
    let req = two.request(target);
    two.held(&source, &req, vec![]);
    let outcome = two.take_here(Some(&req.claim));
    assert!(
        matches!(outcome, ContinueOutcome::Continued(_)),
        "{outcome:?}"
    );
    assert_eq!(two.home_now(), target);
    assert!(two.a.reclaim_home(TOKEN, T0 + 68000).is_err());
}

#[test]
fn a_session_archived_here_is_not_offered_to_go_back() {
    let two = Two::new("archived-after-move");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.here.sessions_gone(vec![TOKEN.to_string()]).unwrap();
    assert!(two.here.moved_here().is_empty());
}

#[test]
fn a_move_is_undone_until_the_session_goes_on_here() {
    let two = Two::new("move-back");
    two.publish(true);
    let before = git(&two.repo, &["branch", "--show-current"]);
    let source = two.source();
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    source.inner().slot().held.rows = vec![row];
    let asks = crate::kept_asks::path(two._a_home.path());
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.a.pull(T0 + 62_000).unwrap();
    source.inner().act_on_moves_if_due();
    until("the move seen there", || source.moved_away(TOKEN).is_some());
    assert!(crate::kept_asks::went(&asks, "c0ffee"));

    // It outlives a restart.
    two.reread();
    let listed = two.here.moved_here();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].token, TOKEN);
    assert_eq!(listed[0].branch.as_deref(), Some("feature"));

    // One whose run here does not stop stays.
    assert!(two
        .here
        .move_back(TOKEN, || Err("It runs on.".into()))
        .is_err());
    assert!(!two.here.moved_here()[0].returning);
    assert!(two.carrier.placed.exists());

    assert_eq!(two.undo().unwrap(), GONE_BACK);
    assert!(!two.carrier.placed.exists());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), before);
    assert!(two.here.moved_here().is_empty());
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
    assert!(!two.engine().moved_away().unwrap()[0].ours);
    assert!(two.engine().carrying(TOKEN).unwrap().is_none());

    // The machine it came from goes on with it.
    let source = two.source();
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    source.inner().slot().held.rows = vec![row];
    source.inner().act_on_moves_if_due();
    until("it is back there", || source.moved_away(TOKEN).is_none());
    assert!(!crate::kept_asks::went(&asks, "c0ffee"));
}

/// A mailbox that is never reached, for whether it is told to look.
struct NoPost;

impl crate::mailbox::Post for NoPost {
    fn open(&self) -> Result<Box<dyn crate::mailbox::Opened>, String> {
        Err("offline".into())
    }
}

#[test]
fn the_mailbox_is_read_as_soon_as_a_session_is_seen_on_another_machine() {
    for running in [false, true] {
        let two = Two::new(&format!("mail-goes-on-{running}"));
        two.publish(true);
        let source = two.source();
        let taken = Arc::new(crate::taken::Taken::new(Some(two._a_home.to_path_buf())));
        let mailbox = Arc::new(crate::mailbox::Mailbox::new(
            Arc::new(NoPost),
            Box::new(|| true),
        ));
        taken.asks_by(&mailbox);
        source.moves_messages_of(&taken);
        let mut row = crate::account_here::SessionRow::from(&two.moving_row());
        row.running = running;
        source.inner().slot().held.rows = vec![row];
        mailbox.was_told();
        source.inner().act_on_moves_if_due();
        assert!(!mailbox.was_told());

        assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
        two.a.pull(T0 + 62_000).unwrap();
        source.inner().slot().moves = Default::default();
        source.inner().act_on_moves_if_due();
        until("the move seen there", || source.moved_away(TOKEN).is_some());
        until("the mailbox told", || mailbox.was_told());
    }
}

#[test]
fn moving_back_leaves_what_changed_here_since() {
    let two = Two::new("move-back-changed");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    fs::write(two.repo.join("notes.txt"), "changed here\n").unwrap();
    let undone = two.undo().unwrap();
    assert!(
        matches!(
            &undone,
            MovedBack::Back {
                machine: None,
                left: Some(_),
                files: true,
                ..
            }
        ),
        "{undone:?}"
    );
    assert_eq!(
        fs::read_to_string(two.repo.join("notes.txt")).unwrap(),
        "changed here\n"
    );
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
    assert!(two.here.moved_here().is_empty());
}

#[test]
fn a_session_that_went_on_here_is_not_moved_back() {
    let two = Two::new("stays-here");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.here.stay_here(TOKEN).unwrap();
    assert!(two.here.moved_here().is_empty());
    assert!(two.undo().is_err());
    assert_eq!(two.home_now(), two.engine().this_device().unwrap());
}

#[test]
fn a_move_that_brought_messages_is_not_undone() {
    let two = Two::new("move-back-queue");
    let source = two.claimed_unheard();
    assert!(matches!(
        two.here.continue_claim(TOKEN).unwrap(),
        ContinueOutcome::Continued(_)
    ));
    let listed = two.here.moved_here();
    assert_eq!((listed.len(), listed[0].undo), (1, false));
    assert!(two.undo().is_err());
    two.only_here(&source);
}

/// Holds every request to `path` until the gate opens.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<(bool, bool)>, std::sync::Condvar)>);

impl Gate {
    fn on(two: &Two, path: &'static str) -> Self {
        let gate = Gate::default();
        let held = gate.clone();
        two.server.hook(move |sent| {
            if sent.path().contains(path) {
                let (state, moved) = &*held.0;
                let mut state = state.lock().unwrap();
                state.0 = true;
                moved.notify_all();
                drop(moved.wait_while(state, |state| !state.1).unwrap());
            }
        });
        gate
    }

    fn reached(&self) {
        let (state, moved) = &*self.0;
        let state = state.lock().unwrap();
        let (state, _) = moved
            .wait_timeout_while(state, Duration::from_secs(60), |state| !state.0)
            .unwrap();
        assert!(state.0, "nothing asked for it");
    }

    fn open(&self) {
        self.0 .0.lock().unwrap().1 = true;
        self.0 .1.notify_all();
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // The hook holds a copy, so only a test's own end counts.
        if std::thread::panicking() {
            self.open();
        }
    }
}

#[test]
fn an_upload_under_way_holds_up_no_other_session_and_can_be_taken_back() {
    let two = Two::new("slow-upload");
    two.local_conversation();
    let source = Arc::new(two.source());
    let there = two._a_home.path();
    // The copy differs from the one published, so there is one to upload.
    fs::write(
        there.join("conversation/session.jsonl"),
        b"{\"turn\":1}\n{\"turn\":2}\n{\"turn\":3}\n",
    )
    .unwrap();
    let gate = Gate::on(&two, "transcripts");
    let req = two.request(id(9));
    let row = two.moving_row();
    let hold = |req: &Request| {
        source.hold(req, &row, |save| {
            save(vec![message("next")], &[])?;
            Ok(true)
        })
    };
    assert!(matches!(hold(&req).unwrap(), Status::Uploading { .. }));
    gate.reached();
    assert!(matches!(hold(&req).unwrap(), Status::Uploading { .. }));
    // Another session is acted on meanwhile.
    let (told, heard) = std::sync::mpsc::channel();
    let other = source.clone();
    std::thread::spawn(move || told.send(other.take_back("another").is_ok()));
    assert!(heard.recv_timeout(Duration::from_secs(30)).unwrap());
    // Taking it back does not wait for the upload, and the upload that
    // ends after it offers nothing.
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert!(matches!(
        hold(&two.request(id(9))).unwrap(),
        Status::Waiting
    ));
    gate.open();
    until("the upload over", || {
        super::super::holding::held(&source.inner().moves.uploads).is_empty()
    });
    two.engine().pull(T0 + 60_000).unwrap();
    assert!(two.engine().carrying(TOKEN).unwrap().is_none());
    assert_eq!(queued_in(there), ["next"]);
}

#[test]
fn a_move_checks_both_streams_before_upload_and_reports_the_account_error() {
    let two = Two::new("move-budget");
    two.local_conversation();
    fs::write(two.a_repo.join("notes.txt"), "work ".repeat(20)).unwrap();
    let crate::work_snapshot::SnapshotOutcome::Ready(work) =
        super::super::snapshots::collect(&two.a_repo).unwrap()
    else {
        panic!("expected work")
    };
    let source = two.source();
    let row = two.moving_row();
    for (limit, refuse, reason) in [
        (work.sealed_size() + 32, false, "together exceed"),
        (1 << 30, true, "the account is full"),
    ] {
        two.server.state().storage_limit = limit;
        two.server.state().fail_all_uploads = refuse;
        let req = two.request(id(9));
        source
            .hold(&req, &row, |save| {
                save(vec![], &[])?;
                Ok(true)
            })
            .unwrap();
        let Status::Failed { reason: error } = offered(&source, &req, &row).unwrap() else {
            panic!("expected failed upload")
        };
        assert!(error.contains(reason), "{error}");
        assert!(two.server.state().transcripts.is_empty());
        assert!(crate::held_moves::check(two._a_home.path(), TOKEN).is_ok());
    }
}

#[test]
fn a_move_places_the_stored_conversation_before_unwritten_runs() {
    let two = Two::new("unwritten");
    two.local_conversation();
    let source = two.source();
    let inner = source.inner();
    inner
        .settings
        .set(&json!({"accounts":{"list":{"Work":{"directories":{(HARNESS):"~/work"}}}}}))
        .unwrap();
    let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
    store.hand_over(Default::default()).unwrap();
    for (id, from) in [("unwritten1", "c0ffee"), ("unwritten2", "unwritten1")] {
        store
            .update(
                &crate::session_store::Change::Continuation {
                    id: id.into(),
                    from: Some(from.into()),
                    back: None,
                    took: None,
                    legacy: false,
                    also: Default::default(),
                },
                None,
            )
            .unwrap();
    }
    let notes = crate::notes::Notes::open(&inner.home).unwrap();
    notes.set_brief(TOKEN, "The project brief", 1).unwrap();
    notes
        .change_items(TOKEN, &["Check the map"], &[], 2)
        .unwrap();
    notes
        .add(
            TOKEN,
            &crate::notes::NewNote {
                title: "Map",
                summary: "Check labels",
                ..Default::default()
            },
            3,
        )
        .unwrap();
    let mut row = two.moving_row();
    row.conversation = Some("unwritten2".into());
    row.harness_account = Some("Work".into());
    let req = two.request(two.engine().this_device().unwrap());
    source
        .hold(&req, &row, |save| {
            save(vec![], &[])?;
            Ok(true)
        })
        .unwrap();
    assert!(matches!(
        offered(&source, &req, &row).unwrap(),
        Status::Held
    ));
    two.engine().pull(T0 + 60_000).unwrap();
    let carrying = two.engine().carrying(TOKEN).unwrap().unwrap();
    assert_eq!(carrying.conversation.unwrap().data()["id"], "c0ffee");
    let choice = ContinueChoice {
        account: Some("Default".into()),
        claim: Some(req.claim),
        ..two.choice()
    };
    let outcome = two
        .here
        .continue_here(&choice, |_| {}, &Cancel::default())
        .unwrap();
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(continued.harness_account, None);
    assert_eq!(continued.switch_from_notes, Some(true));
    assert!(two.carrier.placed.join("session.jsonl").exists());
    let here = crate::notes::Notes::open(&two.here.inner().home).unwrap();
    let list = notes.listed(TOKEN).unwrap();
    assert_eq!(here.listed(TOKEN).unwrap(), list);
    here.take_in(TOKEN, &notes.snapshot(TOKEN).unwrap())
        .unwrap();
    assert_eq!(here.listed(TOKEN).unwrap(), list);
    assert_eq!(two.undo().unwrap(), GONE_BACK);
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
}

#[test]
fn a_command_with_a_pending_briefing_moves_its_parent_and_reports_the_command() {
    for window in [true, false] {
        let two = Two::new("waiting-command");
        two.local_conversation();
        let source = two.source();
        let mut row = two.moving_row();
        row.conversation = Some("command".into());
        if window {
            row.briefing_from = Some("c0ffee".into());
        } else {
            crate::briefings::keep(
                &source.inner().home,
                TOKEN,
                "command",
                &crate::briefings::Briefing {
                    from: "c0ffee".into(),
                    context: Some(120000),
                    briefing: "Held".into(),
                    spoken: true,
                    lost: false,
                    alone: false,
                    message: None,
                },
            );
        }
        let req = two.request(two.engine().this_device().unwrap());
        source
            .hold(&req, &row, |save| {
                save(vec![], &[])?;
                Ok(true)
            })
            .unwrap();
        assert!(matches!(
            offered(&source, &req, &row).unwrap(),
            Status::Held
        ));
        let ContinueOutcome::Continued(got) = two.take_here(Some(&req.claim)) else {
            panic!("not placed")
        };
        let details = got.transfer.unwrap().details.unwrap();
        assert_eq!(details.conversation.data()["id"], "c0ffee");
        assert_eq!(
            got.earlier,
            Some(crate::account_sync::moving::Earlier::Command)
        );
        assert_eq!(got.switch_from_notes, Some(true));
    }
}

#[test]
fn a_stored_command_moves_when_its_briefing_has_no_stored_parent() {
    for (from, lost) in [("unwritten", true), ("unwritten", false), ("c0ffee", false)] {
        let two = Two::new("lost-parent");
        two.local_conversation();
        let source = two.source();
        crate::briefings::keep(
            &source.inner().home,
            TOKEN,
            "c0ffee",
            &crate::briefings::Briefing {
                from: from.into(),
                context: None,
                briefing: "Held".into(),
                spoken: false,
                lost,
                alone: lost,
                message: None,
            },
        );
        let req = two.request(two.engine().this_device().unwrap());
        two.held(&source, &req, vec![]);
        let ContinueOutcome::Continued(got) = two.take_here(Some(&req.claim)) else {
            panic!("not placed")
        };
        assert_eq!(
            got.transfer.unwrap().details.unwrap().conversation.data()["id"],
            "c0ffee"
        );
        assert_eq!(got.earlier, None);
    }
}

#[test]
fn quarantine_does_not_hide_the_current_conversation() {
    let two = Two::new("own-id");
    let source = two.source();
    let inner = source.inner();
    let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
    store.hand_over(Default::default()).unwrap();
    store
        .update(
            &crate::session_store::Change::Quarantine {
                id: "c0ffee".into(),
            },
            None,
        )
        .unwrap();
    super::super::conversations::check(inner, &(&two.moving_row()).into()).unwrap();
}

#[test]
fn only_a_move_needing_history_requires_a_readable_session_store() {
    let two = Two::new("bad-store");
    let source = two.source();
    let inner = source.inner();
    let path = crate::session_store::store_path(&inner.home);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "{").unwrap();
    let mut row = crate::account_here::SessionRow::from(&two.moving_row());
    super::super::conversations::check(inner, &row).unwrap();
    row.conversation = Some("unwritten".into());
    assert!(super::super::conversations::check(inner, &row)
        .unwrap_err()
        .contains("history"));
}

#[test]
fn switching_notes_off_before_retry_clears_the_warning() {
    let two = Two::new("notes-retry");
    crate::notes::Notes::open(two._a_home.path())
        .unwrap()
        .set_brief(TOKEN, "Here", 1)
        .unwrap();
    let _source = two.claimed_unheard();
    two.here
        .inner()
        .settings
        .set(&json!({"notesOn":false}))
        .unwrap();
    let ContinueOutcome::Continued(got) = two.here.continue_claim(TOKEN).unwrap() else {
        panic!("not claimed")
    };
    assert!(!got.notes_missing);
    assert!(crate::notes::Notes::existing(&two.here.inner().home)
        .unwrap()
        .is_none());
}

#[test]
fn a_quarantined_parent_cannot_supply_a_move() {
    let two = Two::new("quarantine");
    let source = two.source();
    let inner = source.inner();
    let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
    store.hand_over(Default::default()).unwrap();
    store
        .update(
            &crate::session_store::Change::Quarantine {
                id: "parent".into(),
            },
            None,
        )
        .unwrap();
    let mut row = two.moving_row();
    row.conversation = Some("unwritten".into());
    row.briefing_from = Some("parent".into());
    assert!(matches!(
        source
            .hold(&two.request(id(9)), &row, |_| panic!("stopped"))
            .unwrap(),
        Status::Failed { .. }
    ));
}

fn offer_with_notes() -> Transfer {
    let two = Two::new("full-queue");
    two.local_conversation();
    let source = two.source();
    crate::notes::Notes::open(&source.inner().home)
        .unwrap()
        .set_brief(TOKEN, "A brief", 1)
        .unwrap();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![]);
    let ContinueOutcome::Continued(got) = two.take_here(Some(&req.claim)) else {
        panic!()
    };
    got.transfer.unwrap()
}

#[test]
fn the_size_warning_keeps_full_field_names_for_other_account_readers() {
    let mut ticket = offer_with_notes();
    crate::account_here::holding::offer_session(&mut ticket, |offer| {
        let record = json!({"transfer": offer});
        let details = &record["transfer"]["details"];
        if details["notes"].is_object() {
            return Err(crate::account_sync::Error::TooLarge("session"));
        }
        assert_eq!(details["notes"], "TooLarge");
        for name in ["identity", "conversation", "harness"] {
            assert!(details.get(name).is_some(), "missing {name}");
        }
        Ok(Claim::Claimed)
    })
    .unwrap();
}

#[test]
fn the_move_goes_through_when_even_the_size_warning_does_not_fit() {
    let mut ticket = offer_with_notes();
    let mut bare = ticket.clone();
    bare.details.as_mut().unwrap().notes = None;
    let limit = serde_json::to_vec(&bare).unwrap().len();
    crate::account_here::holding::offer_session(&mut ticket, |offer| {
        let bytes = serde_json::to_vec(offer).unwrap();
        if bytes.len() > limit {
            return Err(crate::account_sync::Error::TooLarge("session"));
        }
        assert_eq!(&serde_json::from_slice::<Transfer>(&bytes).unwrap(), offer);
        Ok(Claim::Claimed)
    })
    .unwrap();
    assert_eq!(ticket, bare);
}

#[test]
fn ordinary_moves_carry_all_notes_outside_the_offer_and_tolerate_notes_failures() {
    for case in [
        "large",
        "older",
        "off",
        "source-off",
        "read",
        "write",
        "send",
    ] {
        let two = Two::new(case);
        two.local_conversation();
        let source = two.source();
        let home = &source.inner().home;
        let here = &two.here.inner().home;
        let mut req = two.request(two.engine().this_device().unwrap());
        let body = if case == "send" {
            (0..160)
                .map(|_| uuid::Uuid::new_v4().to_string())
                .collect::<String>()
        } else {
            "界".repeat(6000)
        };
        if case == "read" {
            fs::create_dir_all(crate::notes::folder(home).join(crate::notes::FILE)).unwrap();
        } else {
            let notes = crate::notes::Notes::open(home).unwrap();
            for at in 0..35 {
                notes
                    .add(
                        TOKEN,
                        &crate::notes::NewNote {
                            title: "Map",
                            summary: "Labels",
                            body: &body,
                            replaces: None,
                        },
                        at,
                    )
                    .unwrap();
            }
        }
        match case {
            "older" => req.takes_notes = None,
            "off" => req.takes_notes = Some(false),
            "source-off" => {
                source
                    .inner()
                    .settings
                    .set(&json!({"notesOn":false}))
                    .unwrap();
            }
            "write" => {
                fs::create_dir_all(crate::notes::folder(here).join(crate::notes::FILE)).unwrap()
            }
            "send" => {
                two.server.state().storage_limit = 2048;
            }
            _ => {}
        }
        two.held(&source, &req, vec![]);
        let ContinueOutcome::Continued(got) = two.take_here(Some(&req.claim)) else {
            panic!("{case}")
        };
        assert_eq!(got.notes_too_large, case == "send", "{case}");
        let details = got.transfer.unwrap().details.unwrap();
        assert!(serde_json::to_vec(&details).unwrap().len() < 4096);
        assert_eq!(
            got.notes_missing,
            matches!(case, "read" | "write" | "send"),
            "{case}"
        );
        if case == "large" {
            let all = crate::notes::Notes::open(here).unwrap().all(TOKEN).unwrap();
            assert_eq!(all.len(), 35);
            assert_eq!(all[34].body, body);
        } else if matches!(case, "older" | "off" | "source-off") {
            assert!(details.notes.is_none());
            assert!(crate::notes::Notes::existing(here).unwrap().is_none());
        }
    }
}

#[test]
fn a_missing_conversation_refuses_the_check_and_hold_before_stopping() {
    let two = Two::new("gone");
    let source = two.source();
    let mut row = two.moving_row();
    row.conversation = Some("unwritten".into());
    let mut req = two.request(id(9));
    for check in [true, false] {
        req.check = check;
        req.renew = check;
        let Status::Failed { reason } = source.hold(&req, &row, |_| panic!("stopped")).unwrap()
        else {
            panic!("expected refusal")
        };
        assert!(reason.contains("No stored conversation"));
    }
    assert!(two.a.pending_delete_streams().unwrap().is_empty());
}

#[test]
fn an_upload_that_fails_says_so_and_releases_the_session() {
    let two = Two::new("failed-upload");
    two.local_conversation();
    let source = two.source();
    let req = two.request(id(9));
    let row = two.moving_row();
    let there = two._a_home.path();
    fs::remove_dir_all(there.join("conversation")).unwrap();
    source
        .hold(&req, &row, |save| {
            save(vec![message("next")], &[])?;
            Ok(true)
        })
        .unwrap();
    until("upload failed", || {
        super::super::holding::held(&source.inner().moves.uploads).is_empty()
    });
    source.inner().recover_moves();
    for _ in 0..3 {
        let Status::Failed { reason } = source.hold(&req, &row, |_| panic!("held twice")).unwrap()
        else {
            panic!("expected failure")
        };
        assert_eq!(reason, "nothing here");
        assert_eq!(two.a.pending_delete_streams().unwrap().len(), 2);
    }
    assert!(crate::held_moves::check(there, TOKEN).is_ok());
    let legacy = Request {
        reports_failure: false,
        ..req
    };
    assert_eq!(
        source
            .hold(&legacy, &row, |_| panic!("held twice"))
            .unwrap_err(),
        "nothing here"
    );
    assert_eq!(queued_in(there), ["next"]);
}

#[test]
fn a_switch_of_login_counts_a_warm_conversation_as_cold_at_the_size_limit() {
    let home = Scratch::new("switched-login");
    let registry = crate::adapter::test_registry();
    let claude = registry.adapter_for("claude-code").unwrap();
    let codex = registry.adapter_for("codex").unwrap();
    assert!(codex.caps().resumes_across_accounts);
    let account = home.join("login");
    let project = home.join("repo");
    let target = Target {
        project_root: project.clone(),
        folder: project.clone(),
        home: home.path().to_owned(),
        platform: Platform::current(),
        agreed: Default::default(),
    };
    let folder = account
        .join("projects")
        .join(crate::claude_records::writing_name(&project));
    fs::create_dir_all(&folder).unwrap();
    let switched = |on| switch_from_notes(on, registry, claude, &account, &target, TOKEN);
    for size in [crate::going_on::LARGE - 1, crate::going_on::LARGE] {
        let turn = json!({"type":"assistant", "timestamp":"2026-11-19T08:00:00.000Z",
            "message":{"role":"assistant", "content":[], "usage":{"input_tokens":size, "output_tokens":0,
            "cache_creation_input_tokens":0, "cache_read_input_tokens":0}}});
        fs::write(folder.join(format!("{TOKEN}.jsonl")), format!("{turn}\n")).unwrap();
        assert_eq!(switched(true), size >= crate::going_on::LARGE);
        assert!(!switched(false));
    }
}

#[test]
fn arrival_uses_the_placement_directory_when_work_changes_before_confirmation() {
    for accounts in [
        json!({}),
        json!({"Work":{"directories":{(HARNESS):"~/after"}}}),
    ] {
        let two = Two::new("arrival-directory");
        let inner = two.here.inner();
        inner
            .settings
            .set(&json!({"accounts":{"list":{"Work":{"directories":{(HARNESS):"~/before"}}}}}))
            .unwrap();
        let _source = two.claimed_under(Some("Work".into()));
        inner
            .settings
            .set(&json!({"accounts":{"list":accounts}}))
            .unwrap();
        two.reread();
        assert!(matches!(
            two.here.continue_claim(TOKEN).unwrap(),
            ContinueOutcome::Continued(_)
        ));
        let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
        let saved = store.get().unwrap().data;
        for key in [format!("{HARNESS}:resumed"), format!("token:{TOKEN}")] {
            assert_eq!(saved.extra["sessionLogins"][key]["directory"], "~/before");
        }
    }
}

#[test]
fn arrival_retries_the_login_write_after_the_transfer_is_taken_in() {
    for forget in [false, true] {
        let two = Two::new("arrival-write");
        let source = two.claimed_unheard();
        let inner = two.here.inner();
        let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
        let keys = [format!("{HARNESS}:resumed"), format!("token:{TOKEN}")];
        let old = crate::account_logins::resolve_at(
            &inner.settings.registry(),
            &inner.home,
            HARNESS,
            Some("~/old"),
            Some("Work"),
        )
        .unwrap();
        store
            .keep_logins(&keys.clone().map(|key| (key, old.clone())))
            .unwrap();
        // Block the staging write but leave the previous logins readable.
        let blocked = store.path().with_extension("json.tmp");
        fs::create_dir(&blocked).unwrap();
        let outcome = two.here.continue_claim(TOKEN).unwrap();
        assert!(
            matches!(outcome, ContinueOutcome::Unsure { .. }),
            "{outcome:?}"
        );
        assert!(two.here.continue_waiting()[0].taken_in);
        fs::remove_dir(&blocked).unwrap();
        two.reread();
        if forget {
            two.here.continue_forget(TOKEN).unwrap();
        } else {
            assert!(matches!(
                two.here.continue_claim(TOKEN).unwrap(),
                ContinueOutcome::Continued(_)
            ));
        }
        let saved = store.get().unwrap().data;
        for key in keys {
            let login = &saved.extra["sessionLogins"][&key];
            assert_eq!(login["folder"], old.default_folder);
            assert_eq!(login["directory"], json!(null));
        }
        two.only_here(&source);
    }
}

#[test]
fn arrival_keeps_the_agents_own_login_when_the_account_names_no_directory_for_it() {
    let two = Two::new("arrival-own");
    let inner = two.here.inner();
    inner
        .settings
        .set(&json!({"accounts":{"list":{"Work":{"codex":"~/.other"}}}}))
        .unwrap();
    two.local_conversation();
    two.publish_bound(true, None, Some("Work".into()));
    let (outcome, _) = two.go(None);
    assert!(
        matches!(outcome, ContinueOutcome::Continued(_)),
        "{outcome:?}"
    );
    let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
    let saved = store.get().unwrap().data;
    let login = &saved.extra["sessionLogins"][format!("token:{TOKEN}")];
    assert_eq!(login["account"], "Work");
    assert_eq!(login["directory"], json!(null));
}

#[test]
fn a_session_whose_account_is_missing_here_moves_under_the_one_chosen() {
    let two = Two::new("chosen-account");
    let inner = two.here.inner();
    let store = crate::session_store::SessionStore::new(&inner.home, inner.sink.clone());
    let old = inner.home.join("old-login");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("session.jsonl"), b"{\"turn\":1}\n").unwrap();
    let keys = [format!("{HARNESS}:resumed"), format!("token:{TOKEN}")];
    let login = crate::account_logins::Login {
        harness: HARNESS.into(),
        folder: old.to_string_lossy().into_owned(),
        directory: Some(old.to_string_lossy().into_owned()),
        account: Some("Work".into()),
        default_folder: String::new(),
        existed: true,
    };
    store
        .keep_logins(&keys.clone().map(|key| (key, login.clone())))
        .unwrap();
    two.local_conversation();
    two.publish_bound(true, None, Some("Side projects".into()));
    assert!(kinds(&two.checks(None)).contains(&("no-account", Level::Refuse)));
    let (outcome, _) = two.go(None);
    assert!(matches!(outcome, ContinueOutcome::Refused { .. }));

    // The agent's own login goes by a name no account can have.
    let checks = two
        .here
        .continue_checks_now(TOKEN, &two.folders(), Some("Default"))
        .unwrap();
    assert!(checks.can_continue, "{:?}", checks.lines);
    assert_eq!(checks.harness_account, None);
    let choice = ContinueChoice {
        account: Some("Default".into()),
        ..two.choice()
    };
    let outcome = two
        .here
        .continue_here(&choice, |_| {}, &Cancel::default())
        .unwrap();
    let ContinueOutcome::Continued(continued) = outcome else {
        panic!("not continued: {outcome:?}");
    };
    assert_eq!(continued.harness_account, None);
    let saved = store.get().unwrap().data;
    for key in keys {
        let login = &saved.extra["sessionLogins"][&key];
        assert_eq!(login["account"], json!(null));
        assert_eq!(login["directory"], json!(null));
        assert!(login["folder"].is_string());
        assert_eq!(login["folder"], login["defaultFolder"]);
        assert_ne!(login["folder"], json!(old));
    }
    assert!(fs::read_to_string(two.carrier.placed.join("session.jsonl"))
        .unwrap()
        .contains("\"turn\":2"));
    // This carrier does not support a whole resume across logins.
    assert_eq!(continued.switch_from_notes, Some(true));
    let mut legacy = serde_json::to_value(&continued).unwrap();
    assert_eq!(
        legacy.as_object_mut().unwrap().remove("switchFromNotes"),
        Some(json!(true))
    );
    assert_eq!(
        serde_json::from_value::<Continued>(legacy)
            .unwrap()
            .switch_from_notes,
        None
    );
}

use crate::account_here::taking::{TakeIn, TakenIn};

#[test]
fn an_unlisted_session_checks_the_agent_version_and_account_before_a_hold() {
    let two = Two::new("before-hold");
    let mut request = TakeIn {
        token: TOKEN.into(),
        harness: Some(CODEX.into()),
        harness_account: Some("Work".into()),
        version: Some(Version::new("99.0.0")),
        ..Default::default()
    };
    let check = |request: &TakeIn| {
        let TakenIn::Checks {
            checks: None,
            prerequisites: Some(lines),
            ..
        } = two.asks(request)
        else {
            panic!("expected only agent checks");
        };
        lines
    };
    let lines = check(&request);
    assert!(lines
        .iter()
        .any(|line| matches!(&line.check, Check::NoAccount { account } if account == "Work")));
    assert!(lines
        .iter()
        .any(|line| matches!(line.check, Check::Version { .. })));
    request.account = Some("Default".into());
    request.version = Some(codex_version());
    assert!(check(&request).is_empty());
    let preview = serde_json::to_value(two.asks(&request)).unwrap();
    assert!(preview["checks"].is_null());
    assert_eq!(preview["trustConfig"], "");
    request.harness = Some("unknown".into());
    assert!(matches!(check(&request)[0].check, Check::NoHarness { .. }));
}

impl Two {
    /// Holds the session on its machine for this one, as sending it does.
    fn sent(&self, queue: Vec<serde_json::Value>) -> (AccountHere, TakeIn, Request) {
        self.local_conversation();
        let source = self.source();
        let row = self.moving_row();
        source.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
        let asked = TakeIn {
            token: TOKEN.into(),
            ..Default::default()
        };
        let TakenIn::Checks { device, checks, .. } = self.asks(&asked) else {
            panic!("no checks");
        };
        assert!(checks.is_none());
        let req = self.request(device.parse().unwrap());
        self.held(&source, &req, queue);
        let asked = TakeIn {
            claim: Some(req.claim.clone()),
            warnings: self.shown_warnings(),
            ..asked
        };
        (source, asked, req)
    }

    fn asks(&self, asked: &TakeIn) -> TakenIn {
        self.here.take_in(asked, &self.folders()).unwrap()
    }

    /// Asks again until the run ended, as the machine that sends does.
    fn taken(&self, asked: &TakeIn) -> TakenIn {
        let by = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let answer = self.asks(asked);
            if !matches!(answer, TakenIn::Working { .. }) {
                return answer;
            }
            assert!(std::time::Instant::now() < by, "the run did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Whether each machine may run the session: the one it was sent from,
    /// and this one.
    fn runs_on(&self) -> (bool, bool) {
        let there = self.a.homed_here().unwrap().contains(&TOKEN.to_string())
            && crate::held_moves::check(self._a_home.path(), TOKEN).is_ok();
        let engine = self.engine();
        engine.pull(T0 + 80_000).unwrap();
        let here = engine.homed_here().unwrap().contains(&TOKEN.to_string())
            && crate::held_moves::check_claimed(self._home._home.path(), TOKEN).is_ok();
        (there, here)
    }
}

fn continued(answer: &TakenIn) -> bool {
    matches!(answer, TakenIn::Ended { outcome } if matches!(**outcome, ContinueOutcome::Continued(_)))
}

#[test]
fn a_move_uses_the_open_checkout_after_another_computer_reports_its_projects() {
    let two = Two::new("move-open");
    two.publish(true);
    let home = Scratch::new("move-host");
    let hub = crate::hub::Hub::new(Default::default());
    let mut core = crate::Core::at_home_with_registry(
        hub.clone(),
        Some(home.to_path_buf()),
        crate::adapter::Registry::for_test(vec![]),
    );
    core.set_test_account(two.here.clone());
    core.plugin_projects(two.folders()).unwrap();
    let (client, _) = hub.connect(Box::new(std::io::sink()), None, None);
    hub.serve(
        &core,
        client,
        crate::protocol::Request {
            id: 1,
            method: "plugin_projects".into(),
            params: json!({"paths":[home.path()]}),
        },
    );
    let answer = core
        .session_take_in(&TakeIn {
            token: TOKEN.into(),
            ..Default::default()
        })
        .unwrap();
    let TakenIn::Checks {
        checks: Some(checks),
        ..
    } = answer
    else {
        panic!("missing move checks");
    };
    assert_eq!(checks.project.as_deref(), two.repo.to_str());
    assert!(!kinds(&checks).iter().any(|(kind, _)| *kind == "noProject"));
    hub.leave(client);
}

#[test]
fn a_session_sent_here_gets_a_row_and_its_messages_once() {
    let two = Two::new("sent-queue");
    let (source, asked, req) = two.sent(vec![message("next")]);
    assert!(matches!(two.asks(&asked), TakenIn::Working { .. }));
    assert!(continued(&two.taken(&asked)));
    // Asked again, as after a lost answer, nothing runs again.
    assert!(continued(&two.asks(&asked)));
    let cancel = Request {
        cancel: true,
        ..req
    };
    let row = two.moving_row();
    assert!(matches!(
        source.hold(&cancel, &row, |_| panic!("stopped")).unwrap(),
        Status::Moved
    ));
    assert_eq!(two.runs_on(), (false, true));
    two.only_here(&source);

    // A window that did not make the move lists it, also after a restart,
    // until the messages go.
    two.reread();
    let listed = two.here.moved_here();
    assert_eq!((listed.len(), listed[0].undo), (1, false));
    two.here.stay_here(TOKEN).unwrap();
    assert!(two.here.moved_here().is_empty());
}

#[test]
fn a_move_settled_before_it_is_cancelled_says_that_the_session_went() {
    let two = Two::new("sent-settled");
    let (source, asked, req) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    let there = two._a_home.path();
    until("the move is settled there", || {
        source.inner().last_recovery.lock().unwrap().take();
        source.inner().recover_moves();
        source.inner().act_on_moves_if_due();
        crate::held_moves::read(there, TOKEN).unwrap().is_none()
    });
    let cancel = Request {
        cancel: true,
        ..req
    };
    let row = two.moving_row();
    let answer = source.hold(&cancel, &row, |_| panic!("stopped")).unwrap();
    assert!(matches!(answer, Status::Moved), "{answer:?}");
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
}

#[test]
fn a_session_sent_here_goes_back_until_it_goes_on() {
    let two = Two::new("sent-undo");
    let (source, asked, _) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    assert!(two.here.moved_here()[0].undo);
    assert_eq!(two.undo().unwrap(), GONE_BACK);
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
    source.inner().act_on_moves_if_due();
    until("it is back there", || {
        source.inner().last_recovery.lock().unwrap().take();
        source.inner().recover_moves();
        source.moved_away(TOKEN).is_none() && two.runs_on() == (true, false)
    });
}

#[test]
fn a_session_taken_in_before_a_restart_is_not_taken_in_again() {
    let two = Two::new("sent-restart");
    let (source, asked, _) = two.sent(vec![message("next")]);
    assert!(continued(&two.taken(&asked)));
    let here = two.restarted();
    here.inner().slot().engine = Some(two.engine());
    let by = std::time::Instant::now() + Duration::from_secs(60);
    let answer = loop {
        let answer = here.take_in(&asked, &two.folders()).unwrap();
        if !matches!(answer, TakenIn::Working { .. }) {
            break answer;
        }
        assert!(std::time::Instant::now() < by, "the run did not end");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(matches!(answer, TakenIn::Failed { .. }), "{answer:?}");
    // The account says that it went all the same.
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    assert_eq!(two.runs_on(), (false, true));
    two.only_here(&source);
}

#[test]
fn a_session_taken_back_before_it_was_taken_in_stays_where_it_was() {
    let two = Two::new("sent-late");
    let (source, asked, _) = two.sent(vec![message("next")]);
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    let answer = two.taken(&asked);
    assert!(matches!(answer, TakenIn::Failed { .. }), "{answer:?}");
    assert_eq!(two.runs_on(), (true, false));
    assert!(!two.carrier.placed.exists());
    assert_eq!(queued_in(two._a_home.path()), ["next"]);
    assert!(queued_in(two._home._home.path()).is_empty());
}

#[test]
fn a_session_sent_here_can_be_cancelled_on_its_way() {
    let two = Two::new("sent-cancel");
    let (source, asked, _) = two.sent(vec![message("next")]);
    let before = git(&two.repo, &["branch", "--show-current"]);
    let gate = Gate::on(&two, "transcripts");
    assert!(matches!(two.asks(&asked), TakenIn::Working { .. }));
    gate.reached();
    let cancel = TakeIn {
        cancel: true,
        ..asked.clone()
    };
    assert!(matches!(two.asks(&cancel), TakenIn::Working { .. }));
    gate.open();
    let answer = two.taken(&asked);
    assert!(
        matches!(&answer, TakenIn::Ended { outcome } if matches!(**outcome, ContinueOutcome::Cancelled { left: None, .. })),
        "{answer:?}"
    );
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert_eq!(two.runs_on(), (true, false));
    assert!(!two.carrier.placed.exists());
    assert_eq!(git(&two.repo, &["branch", "--show-current"]), before);
    assert_eq!(queued_in(two._a_home.path()), ["next"]);
}

#[test]
fn a_session_whose_claim_was_not_answered_ends_on_one_machine() {
    for arrived in [true, false] {
        let two = Two::new("sent-unsure");
        let (source, asked, _) = two.sent(vec![message("next")]);
        two.losing_the_way_back(arrived);
        let answer = two.taken(&asked);
        assert!(
            matches!(&answer, TakenIn::Ended { outcome } if matches!(**outcome, ContinueOutcome::Unsure { .. })),
            "{answer:?}"
        );
        // While the account does not answer it runs on neither.
        assert!(source.take_back(TOKEN).is_err());
        assert!(crate::held_moves::check(two._a_home.path(), TOKEN).is_err());
        assert!(crate::held_moves::check_claimed(two._home._home.path(), TOKEN).is_err());
        {
            let mut state = two.server.state();
            state.offline = false;
            state.unreachable.clear();
        }
        let back = source.take_back(TOKEN).unwrap();
        assert_eq!(matches!(back, Status::Moved), arrived, "{back:?}");
        let outcome = two.here.continue_claim(TOKEN).unwrap();
        assert_eq!(
            matches!(outcome, ContinueOutcome::Continued(_)),
            arrived,
            "{outcome:?}"
        );
        assert_eq!(two.runs_on(), (!arrived, arrived));
        let (there, here) = (two._a_home.path(), two._home._home.path());
        let (with, without) = if arrived {
            (here, there)
        } else {
            (there, here)
        };
        assert_eq!(queued_in(with), ["next"]);
        assert!(queued_in(without).is_empty());
    }
}

#[test]
fn a_session_is_taken_in_by_one_run_at_a_time() {
    let two = Two::new("sent-twice");
    let (_source, asked, _) = two.sent(Vec::new());
    let gate = Gate::on(&two, "transcripts");
    assert!(matches!(two.asks(&asked), TakenIn::Working { .. }));
    gate.reached();
    let second = two
        .here
        .continue_here(&two.choice(), |_| {}, &Cancel::new());
    assert!(second.is_err(), "{second:?}");
    gate.open();
    assert!(continued(&two.taken(&asked)));
}

/// The file `name` in the state folder of this machine.
fn kept_in(two: &Two, name: &str) -> PathBuf {
    crate::home::dir(two._home._home.path()).join(name)
}

/// The window's retry of a run that waits, as after its answer was lost.
fn retried(two: &Two) -> ContinueOutcome {
    two.here.continue_claim(TOKEN).unwrap()
}

#[test]
fn a_session_sent_here_is_not_lost_when_its_arrival_cannot_be_written() {
    for queue in [vec![message("next")], vec![]] {
        let two = Two::new("arrival-unwritten");
        let undo = queue.is_empty();
        let (source, asked, _) = two.sent(queue);
        // A folder of its name lets nothing be written there.
        let file = kept_in(
            &two,
            if undo {
                crate::held_moves::MOVED_HERE
            } else {
                crate::held_moves::STAYS_HERE
            },
        );
        fs::create_dir_all(file.join("in the way")).unwrap();
        let answer = two.taken(&asked);
        assert!(
            matches!(&answer, TakenIn::Ended { outcome } if matches!(**outcome, ContinueOutcome::Unsure { whole: true, .. })),
            "{answer:?}"
        );
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));

        // It waits, also after a restart, for as long as nothing is written.
        two.reread();
        let waiting = two.here.continue_waiting();
        assert_eq!((waiting.len(), waiting[0].taken_in), (1, true));
        assert!(matches!(retried(&two), ContinueOutcome::Unsure { .. }));
        assert!(two.here.continue_undo(TOKEN).is_err());
        assert!(two.here.continue_forget(TOKEN).is_err());
        let told = TakeIn {
            arrival: true,
            ..asked.clone()
        };
        assert!(two.here.take_in(&told, &two.folders()).is_err());

        fs::remove_dir_all(&file).unwrap();
        assert!(matches!(retried(&two), ContinueOutcome::Continued(_)));
        assert!(two.here.continue_waiting().is_empty());
        let listed = two.here.moved_here();
        assert_eq!((listed.len(), listed[0].undo), (1, undo));
        if !undo {
            two.only_here(&source);
        }
    }
}

#[test]
fn a_session_that_went_on_before_its_arrival_was_written_is_not_undone() {
    let two = Two::new("arrival-went-on");
    let (_source, asked, _) = two.sent(Vec::new());
    let file = kept_in(&two, crate::held_moves::MOVED_HERE);
    fs::create_dir_all(file.join("in the way")).unwrap();
    two.taken(&asked);
    two.here.stay_here(TOKEN).unwrap();
    two.reread();
    fs::remove_dir_all(&file).unwrap();
    assert!(matches!(retried(&two), ContinueOutcome::Continued(_)));
    assert!(two.here.moved_here().is_empty());
    assert!(two.undo().is_err());
}

#[test]
fn a_damaged_record_of_the_moves_here_does_not_hide_a_new_one() {
    let two = Two::new("arrival-damaged");
    let file = kept_in(&two, crate::held_moves::MOVED_HERE);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "{").unwrap();
    let (_source, asked, _) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    assert_eq!(two.here.moved_here().len(), 1);
    let aside = fs::read_to_string(file.with_extension("damaged")).unwrap();
    assert_eq!(aside, "{");
}

#[test]
fn a_session_that_goes_on_here_is_not_undone_whatever_the_list_beside_it_holds() {
    let two = Two::new("stay-beside-damaged");
    let (_source, asked, _) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    let beside = kept_in(&two, crate::held_moves::STAYS_HERE);
    fs::write(&beside, "{").unwrap();
    two.here.stay_here(TOKEN).unwrap();
    assert_eq!(fs::read_to_string(&beside).unwrap(), "{");
    fs::remove_file(&beside).unwrap();
    assert!(two.undo().is_err());
    assert_eq!(two.home_now(), two.engine().this_device().unwrap());
}

#[test]
fn a_session_does_not_go_on_here_while_its_undo_cannot_be_ended() {
    let two = Two::new("stay-unsure");
    let (_source, asked, _) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    let file = kept_in(&two, crate::held_moves::MOVED_HERE);
    let record = fs::read(&file).unwrap();
    // A folder of its name cannot be read, and says nothing of the moves.
    fs::remove_file(&file).unwrap();
    fs::create_dir_all(file.join("in the way")).unwrap();
    assert!(two.here.stay_here(TOKEN).is_err());
    fs::remove_dir_all(&file).unwrap();
    fs::write(&file, record).unwrap();
    assert!(two.here.moved_here()[0].undo);
    two.here.stay_here(TOKEN).unwrap();
    assert!(two.undo().is_err());

    // One that is damaged is set aside, so nothing in it is undone.
    fs::write(&file, "{").unwrap();
    two.here.stay_here(TOKEN).unwrap();
    assert!(!file.exists());
}

#[test]
fn a_machine_that_lost_the_answer_to_undo_asks_the_account_where_the_session_is() {
    let two = Two::new("undo-answer-lost");
    let (source, asked, req) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    until("the hold is over", || {
        source.inner().last_recovery.lock().unwrap().take();
        source.inner().recover_moves();
        source.inner().act_on_moves_if_due();
        crate::held_moves::read(two._a_home.path(), TOKEN)
            .unwrap()
            .is_none()
    });
    let cancel = Request {
        cancel: true,
        ..req
    };
    let row = two.moving_row();
    let ask = || source.hold(&cancel, &row, |_| panic!("nothing is held anew"));
    assert!(matches!(ask().unwrap(), Status::Moved));
    assert_eq!(two.undo().unwrap(), GONE_BACK);

    // What this machine last read says that it is still there.
    two.server.state().offline = true;
    assert!(ask().is_err());
    two.server.state().offline = false;
    assert!(matches!(ask().unwrap(), Status::Released));
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
}

#[test]
fn a_move_is_listed_as_kept_until_it_is_not_whatever_the_account_says() {
    let two = Two::new("kept-listed");
    let (_source, asked, _) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    let kept = || {
        let all = two.here.moves_kept().unwrap();
        all.iter().map(|one| one.here).collect::<Vec<_>>()
    };
    assert_eq!(kept(), [true]);
    // The engine is away, as while this machine is signed out.
    let engine = two.here.inner().slot().engine.take();
    assert_eq!(kept(), [false]);
    assert!(two.here.moved_here().is_empty());
    two.here.inner().slot().engine = engine;
    let beside = kept_in(&two, crate::held_moves::STAYS_HERE);
    fs::write(&beside, "{").unwrap();
    assert!(two.here.moves_kept().is_err());
    fs::remove_file(&beside).unwrap();
    two.here.stay_here(TOKEN).unwrap();
    assert!(kept().is_empty());
}

#[test]
fn an_undo_that_comes_late_leaves_a_newer_move_alone() {
    let two = Two::new("undo-late");
    let (_source, asked, _) = two.sent(Vec::new());
    assert!(continued(&two.taken(&asked)));
    let claim = asked.claim.as_deref().unwrap();
    let stopped = std::cell::Cell::new(false);
    let back = |claim: &str| {
        two.here.move_back_of(TOKEN, claim, || {
            stopped.set(true);
            Ok(())
        })
    };
    assert!(back("an earlier one").is_err());
    assert!(!stopped.get(), "its run here goes on");
    assert!(two.here.moved_here()[0].undo);
    assert_eq!(two.home_now(), two.engine().this_device().unwrap());
    assert_eq!(back(claim).unwrap(), GONE_BACK);
    assert!(stopped.get());
}

#[test]
fn an_earlier_version_is_offered_no_undo_of_a_session_that_brought_messages() {
    let two = Two::new("undo-downgrade");
    let (_source, asked, _) = two.sent(vec![message("next")]);
    // An earlier move of it could be undone.
    let file = kept_in(&two, crate::held_moves::MOVED_HERE);
    fs::write(
        &file,
        json!({ TOKEN: { "movedAt": 1 }, "other": { "movedAt": 1 } }).to_string(),
    )
    .unwrap();
    assert!(continued(&two.taken(&asked)));
    // What an earlier version reads, each entry of which it can undo.
    let read: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(read, json!({ "other": { "movedAt": 1 } }));
    let listed = two.here.moved_here();
    assert_eq!((listed.len(), listed[0].undo), (1, false));
    two.here.stay_here(TOKEN).unwrap();
    assert!(!kept_in(&two, crate::held_moves::STAYS_HERE).exists());
}

#[test]
fn the_machine_that_sent_a_session_hears_how_its_move_is_kept() {
    for queue in [vec![message("next")], vec![]] {
        let two = Two::new("arrival-asked");
        let undo = queue.is_empty();
        let (_source, asked, _) = two.sent(queue);
        assert!(continued(&two.taken(&asked)));
        // Also once the run is forgotten, and only under its own claim.
        two.here.inner().moves.taking.lock().unwrap().clear();
        let kept = |claim: Option<&str>| {
            let told = TakeIn {
                arrival: true,
                claim: Some(claim.unwrap_or("fixture").to_string()),
                ..asked.clone()
            };
            match two.asks(&told) {
                TakenIn::Arrival { moved } => moved.map(|one| one.undo),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(kept(asked.claim.as_deref()), Some(undo));
        assert_eq!(kept(Some("another")), None);
        two.here.stay_here(TOKEN).unwrap();
        assert_eq!(kept(asked.claim.as_deref()), None);
    }
}

const PHONE: &str = "0707070707070707070707070707070707070707070707070707070707070707";
const ONE: &str = "00000000-0000-4000-8000-000000000001";
const TWO: &str = "00000000-0000-4000-8000-000000000002";
const THREE: &str = "00000000-0000-4000-8000-000000000003";

/// The messages of other devices as a machine with the state folder `home`
/// reads them when it starts.
fn messages_of(home: &Path) -> Arc<Taken> {
    Arc::new(Taken::new(Some(home.to_path_buf())))
}

/// The time messages are written relative to, one for the whole test, so
/// that their order does not hang on how long each takes to be kept.
fn start() -> u64 {
    static START: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *START.get_or_init(crate::integrated::now_millis)
}

/// Keeps `message` of a phone, written `ago` milliseconds before the
/// start, for the next run.
fn waits_in(taken: &Taken, message: &str, ago: u64) {
    taken.take(&incoming(message, ago)).unwrap();
    taken.leave(message);
}

fn incoming(message: &str, ago: u64) -> Incoming<'_> {
    Incoming {
        message,
        session: TOKEN,
        harness: HARNESS,
        written: Some(start() - ago),
        again: false,
        signed: None,
        device: Some(PHONE),
        after: None,
        body: Body {
            user_request: None,
            text: message.into(),
            images: vec![],
            answering: vec![],
            by: Default::default(),
        },
    }
}

fn state_in(taken: &Taken, message: &str) -> Option<State> {
    taken.row(message).unwrap().map(|row| row.state)
}

impl Two {
    /// The source, whose phones' messages go along.
    fn source_with(&self) -> (AccountHere, Arc<Taken>) {
        let source = self.source();
        let taken = messages_of(self._a_home.path());
        source.moves_messages_of(&taken);
        (source, taken)
    }

    /// Moves the session from `source` to the other machine.
    fn moves(&self, source: &AccountHere, queue: Vec<serde_json::Value>) {
        let req = self.request(self.engine().this_device().unwrap());
        self.held(source, &req, queue);
        assert!(matches!(
            self.take_here(Some(&req.claim)),
            ContinueOutcome::Continued(_)
        ));
    }
}

#[test]
fn messages_no_agent_has_go_along_in_the_order_written() {
    let two = Two::new("phone-along");
    two.local_conversation();
    let (source, taken) = two.source_with();
    waits_in(&taken, TWO, 1_000);
    waits_in(&taken, ONE, 3_000);
    let mut typed = message("typed");
    typed["written"] = json!(start() - 2_000);
    two.moves(&source, vec![typed]);
    let here = two._home._home.path();
    assert_eq!(queued_in(here), [ONE, "typed", TWO]);
    // The source has them until it reads that they were carried.
    assert_eq!(state_in(&taken, ONE), Some(State::Held));

    let entry = crate::held_moves::queued(here, TOKEN).unwrap().remove(0);
    assert_eq!(entry["message"], ONE);
    assert_eq!(entry["images"], json!([]));
    assert!(entry["sender"].is_null());
    assert_eq!(entry["device"], PHONE);

    // It ended before it looked, and once more between its two writes.
    drop((source, taken));
    let (source, taken) = two.source_with();
    let there = two.engine().this_device().unwrap().to_string();
    taken.moved(TOKEN, &[entry], &there).unwrap();
    drop((source, taken));
    let (source, taken) = two.source_with();
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    for message in [ONE, TWO] {
        let row = taken.row(message).unwrap().unwrap();
        assert_eq!(row.state, State::Moved);
        assert!(row.body.is_none());
        assert_eq!(row.went.as_deref(), Some(there.as_str()));
        // A phone that knows no such state is told that nothing here tells.
        assert_eq!(json!(row.state), "unknown");
        let again = taken.take(&incoming(message, 0)).unwrap();
        assert_eq!(again, Found::Known(State::Moved));
    }
    assert!(queued_in(two._a_home.path()).is_empty());
    assert!(taken.left(TOKEN).unwrap().is_empty());
}

#[test]
fn a_message_that_comes_back_with_its_session_is_taken_in_again() {
    let two = Two::new("phone-back");
    let taken = messages_of(two._a_home.path());
    waits_in(&taken, ONE, 1_000);
    let queue = taken.joins(TOKEN, vec![]).unwrap().unwrap();
    taken.moved(TOKEN, &queue, &id(9).to_string()).unwrap();
    // It goes on to a third machine as it came where no run had it.
    let there = messages_of(two._home._home.path());
    assert_eq!(there.joins(TOKEN, queue.clone()).unwrap().unwrap(), queue);
    let row = there.arrived(TOKEN, HARNESS, &queue[0]).unwrap().unwrap();
    assert_eq!(row.state, State::Held);
    assert_eq!(row.written, queue[0]["written"].as_u64());
    let row = taken.arrived(TOKEN, HARNESS, &queue[0]).unwrap().unwrap();
    assert_eq!(
        (row.state, row.body.unwrap().text),
        (State::Held, ONE.into())
    );
    taken.settle(ONE, State::Given);
    let row = taken.arrived(TOKEN, HARNESS, &queue[0]).unwrap().unwrap();
    assert_eq!(row.state, State::Given);
}

#[test]
fn a_message_goes_along_behind_the_one_its_phone_wrote_before_it() {
    let two = Two::new("phone-after");
    two.local_conversation();
    let (source, taken) = two.source_with();
    // The phone's clock was set back between the first two. The one before
    // the third does not go along.
    waits_in(&taken, ONE, 1_000);
    for (message, ago, after) in [(TWO, 3_000, ONE), (THREE, 4_000, "gone")] {
        let new = Incoming {
            after: Some(after),
            ..incoming(message, ago)
        };
        taken.take(&new).unwrap();
        taken.leave(message);
    }
    two.moves(&source, vec![]);
    let here = two._home._home.path();
    assert_eq!(queued_in(here), [THREE, ONE, TWO]);

    let there = messages_of(here);
    for entry in crate::held_moves::queued(here, TOKEN).unwrap() {
        there.arrived(TOKEN, HARNESS, &entry).unwrap();
    }
    let after = |message: &str| there.row(message).unwrap().unwrap().after;
    assert_eq!(after(TWO).as_deref(), Some(ONE));
    assert_eq!(after(THREE), None);
}

#[test]
fn messages_that_name_each_other_all_go_along() {
    let mut queue = vec![
        json!({"message": ONE, "after": TWO}),
        json!({"message": TWO, "after": ONE}),
        json!({"message": THREE, "after": TWO}),
    ];
    crate::taken::moving::keep_order(&mut queue);
    let mut ids: Vec<_> = queue
        .iter()
        .map(|e| e["message"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, [ONE, TWO, THREE]);
}

#[test]
fn a_machine_a_message_only_passed_through_says_where_it_went() {
    let two = Two::new("phone-through");
    two.local_conversation();
    // It came here with an earlier move, and no run was started since.
    let first = messages_of(two._home._home.path());
    waits_in(&first, ONE, 2_000);
    waits_in(&first, TWO, 1_000);
    let queue = first.joins(TOKEN, vec![]).unwrap().unwrap();
    crate::held_moves::save_queue(two._a_home.path(), TOKEN, &queue).unwrap();
    let (source, taken) = two.source_with();
    // The second had been here and gone before that.
    taken.moved(TOKEN, &queue[1..], &id(8).to_string()).unwrap();
    two.moves(&source, vec![]);
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    let there = two.engine().this_device().unwrap().to_string();
    for message in [ONE, TWO] {
        let row = taken.row(message).unwrap().unwrap();
        assert_eq!((row.state, row.session.as_str()), (State::Moved, TOKEN));
        assert_eq!(row.went.as_deref(), Some(there.as_str()));
    }

    // Back here it is taken in, and after a last move to a machine that lost
    // it, it names none.
    let row = taken.arrived(TOKEN, HARNESS, &queue[0]).unwrap().unwrap();
    assert_eq!((row.state, row.harness.as_str()), (State::Held, HARNESS));
    taken.lost(TOKEN, &queue);
    for message in [ONE, TWO] {
        let row = taken.row(message).unwrap().unwrap();
        assert_eq!((row.state, row.went), (State::Unknown, None));
    }
}

#[test]
fn an_undone_move_leaves_the_messages_where_they_were() {
    let two = Two::new("phone-undone");
    two.local_conversation();
    let (source, taken) = two.source_with();
    waits_in(&taken, ONE, 2_000);
    waits_in(&taken, TWO, 1_000);
    two.held(&source, &two.request(id(9)), vec![]);
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    assert_eq!(taken.left(TOKEN).unwrap().len(), 2);

    // One its phone takes back now does not go along with the next move.
    assert!(taken.claim(ONE));
    taken.settle(ONE, State::Passed);
    two.moves(&source, vec![]);
    assert_eq!(queued_in(two._home._home.path()), [TWO]);
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    assert_eq!(state_in(&taken, ONE), Some(State::Passed));
    assert_eq!(state_in(&taken, TWO), Some(State::Moved));
}

#[test]
fn a_move_waits_for_a_message_that_is_just_being_handed_over() {
    let two = Two::new("phone-busy");
    two.local_conversation();
    let (source, taken) = two.source_with();
    waits_in(&taken, ONE, 1_000);
    assert!(taken.claim(ONE));
    let req = two.request(id(9));
    let answer = source.hold(&req, &two.moving_row(), |save| {
        save(vec![], &[])?;
        Ok(true)
    });
    assert!(matches!(answer.unwrap(), Status::Waiting));
    assert!(crate::held_moves::check(two._a_home.path(), TOKEN).is_ok());
    taken.leave(ONE);
    two.held(&source, &req, vec![]);
}

#[test]
fn a_message_that_missed_the_move_is_refused_once_the_session_is_gone() {
    let two = Two::new("phone-missed");
    two.local_conversation();
    let (source, taken) = two.source_with();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![]);
    waits_in(&taken, ONE, 1_000);
    assert!(matches!(
        two.take_here(Some(&req.claim)),
        ContinueOutcome::Continued(_)
    ));
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    assert_eq!(state_in(&taken, ONE), Some(State::Refused));
}

#[test]
fn a_message_left_by_a_session_continued_without_its_machine_is_refused() {
    let two = Two::new("phone-no-hold");
    two.publish(true);
    let (source, taken) = two.source_with();
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    source.inner().slot().held.rows = vec![row];
    waits_in(&taken, ONE, 1_000);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.a.pull(T0 + 62_000).unwrap();
    source.inner().act_on_moves_if_due();
    until("the message refused", || {
        state_in(&taken, ONE) == Some(State::Refused)
    });
}

#[test]
fn messages_that_went_to_a_machine_that_deleted_the_session_are_unknown() {
    let two = Two::new("phone-deleted");
    two.local_conversation();
    let (source, taken) = two.source_with();
    let row = two.moving_row();
    source.inner().slot().held.rows = vec![crate::account_here::SessionRow::from(&row)];
    waits_in(&taken, ONE, 1_000);
    two.held(&source, &two.request(id(9)), vec![message("next")]);
    two.deleted_late();
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    assert_eq!(state_in(&taken, ONE), Some(State::Unknown));
}

#[test]
fn a_machine_that_does_not_know_phone_messages_is_sent_none_and_the_phone_is_told() {
    let two = Two::new("phone-older");
    two.local_conversation();
    let (source, taken) = two.source_with();
    // One waits for the next run, one is in the run's queue, and one came
    // along with an earlier move and has no row here yet.
    waits_in(&taken, ONE, 2_000);
    waits_in(&taken, TWO, 1_000);
    let there = messages_of(two._home._home.path());
    waits_in(&there, THREE, 3_000);
    let earlier = there.joins(TOKEN, vec![]).unwrap().unwrap();
    crate::held_moves::save_queue(two._a_home.path(), TOKEN, &earlier).unwrap();
    let asked = json!({"token": TOKEN, "claim": uuid::Uuid::new_v4().to_string(), "target": id(9).to_string()});
    let older: Request = serde_json::from_value(asked).unwrap();
    let queue = vec![message(TWO), message("typed")];
    two.held(&source, &older, queue.clone());
    let mark = crate::held_moves::read(two._a_home.path(), TOKEN)
        .unwrap()
        .unwrap();
    assert_eq!(mark.queue.len(), 1);
    assert_eq!(mark.queue[0]["message"], "typed");

    // Undone, all of them wait here.
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
    let left: Vec<_> = taken.left(TOKEN).unwrap();
    assert_eq!(left.len(), 3);

    let older = Request {
        takes_messages: false,
        ..two.request(two.engine().this_device().unwrap())
    };
    two.held(&source, &older, queue);
    assert!(matches!(
        two.take_here(Some(&older.claim)),
        ContinueOutcome::Continued(_)
    ));
    assert_eq!(queued_in(two._home._home.path()), ["typed"]);
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    for message in [ONE, TWO, THREE] {
        assert_eq!(state_in(&taken, message), Some(State::Refused));
    }
}

#[test]
fn both_directions_retire_the_only_copies_before_undo() {
    for send in [false, true] {
        let two = Two::new("awake");
        for engine in [&two.a, &two.engine()] {
            let mut state = engine.folder().lock().unwrap();
            state
                .state
                .switches
                .rest
                .insert("sessions".into(), json!(false));
            state.save().unwrap();
        }
        two.local_conversation();
        let source = two.source();
        let req = two.request(two.engine().this_device().unwrap());
        assert!(two.server.state().transcripts.is_empty());
        two.held(&source, &req, vec![]);
        assert_eq!(two.server.state().transcripts.len(), 2);
        assert!(two.a.pending_delete_streams().unwrap().is_empty());
        let checks = two.here.continue_checks_now(TOKEN, &[], None).unwrap();
        assert_eq!(checks.remote.as_deref(), Some(identity().remote()));
        assert!(checks
            .lines
            .iter()
            .any(|l| l.text.contains(identity().remote())));
        if send {
            let asked = TakeIn {
                token: TOKEN.into(),
                folder: Some(two.folders()[0].clone()),
                claim: Some(req.claim.clone()),
                warnings: two.shown_warnings(),
                ..Default::default()
            };
            assert!(continued(&two.taken(&asked)));
        } else {
            let choice = ContinueChoice {
                claim: Some(req.claim.clone()),
                ..two.choice()
            };
            let outcome = two
                .here
                .continue_here(&choice, |_| {}, &Cancel::new())
                .unwrap();
            assert!(
                matches!(outcome, ContinueOutcome::Continued(_)),
                "{outcome:?}"
            );
        }
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
        assert_eq!(two.a.pending_delete_streams().unwrap().len(), 2);
        drop(source);
        let restarted = two.source();
        restarted.inner().clean_transfers();
        until("temporary copies deleted", || {
            two.server
                .state()
                .transcripts
                .values()
                .all(|t| t.removed_at.is_some())
        });
        assert!(two.a.carrying(TOKEN).unwrap().is_none());
        assert_eq!(
            fs::read_to_string(two.repo.join("notes.txt")).unwrap(),
            "not committed\n"
        );
        two.undo().unwrap();
        assert_eq!(two.home_now(), two.a.this_device().unwrap());
    }
}

#[test]
fn no_shared_remote_refuses_before_stopping() {
    let two = Two::new("missing-remote");
    git(&two.a_repo, &["remote", "remove", "origin"]);
    let error = two
        .source()
        .hold(&two.request(id(9)), &two.moving_row(), |_| {
            panic!("stopped")
        })
        .unwrap_err();
    assert!(error.contains("shared git remote"));
    assert!(two.server.state().transcripts.is_empty());
}

#[test]
fn cancellation_retries_deletion_after_a_crash_between_streams() {
    let two = Two::new("cancel-cleanup");
    two.local_conversation();
    let source = two.source();
    let mut req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![message("waiting")]);
    req.cancel = true;
    assert!(matches!(
        source
            .hold(&req, &two.moving_row(), |_| panic!("stopped again"))
            .unwrap(),
        Status::Released
    ));
    let pending = two.a.pending_delete_streams().unwrap();
    assert_eq!(pending.len(), 2);
    // The server received the first delete but the source lost the reply.
    super::super::snapshots::delete_stream_checked(two.a.api(), &pending[0]).unwrap();
    drop(source);
    let restarted = two.source();
    restarted.inner().clean_transfers();
    until("both delete receipts saved", || {
        two.a.pending_delete_streams().unwrap().is_empty() && !restarted.inner().slot().cleaning
    });
    assert!(two
        .server
        .state()
        .transcripts
        .values()
        .all(|t| t.removed_at.is_some()));
    assert_eq!(queued_in(two._a_home.path()), ["waiting"]);
    assert_eq!(two.home_now(), two.a.this_device().unwrap());
}

fn live(two: &Two) -> usize {
    two.server
        .state()
        .transcripts
        .values()
        .filter(|t| t.removed_at.is_none())
        .count()
}

#[test]
fn taking_back_a_move_deletes_both_streams() {
    let two = Two::new("take-back-streams");
    two.local_conversation();
    let source = two.source();
    two.held(&source, &two.request(id(9)), vec![]);
    assert_eq!(live(&two), 2);
    source.take_back(TOKEN).unwrap();
    until("move streams deleted", || {
        source.inner().clean_transfers();
        live(&two) == 0
    });
    assert_eq!(live(&two), 0);
}

#[test]
fn sign_out_sees_streams_even_while_another_worker_holds_the_lock() {
    let two = Two::new("sign-out-locked");
    let stream = id(7);
    two.a.add_pending_delete_stream(stream).unwrap();
    let lease = two.a.lease_stream(stream).unwrap();
    assert_eq!(two.a.pending_delete_streams().unwrap(), vec![stream]);
    assert!(two
        .a
        .claim_pending_stream_delete(stream, T0)
        .unwrap()
        .is_none());
    two.a.remove_pending_delete_streams(&[stream]).unwrap();
    drop(lease);
    assert!(two
        .a
        .claim_delete_on_sign_out(stream, T0)
        .unwrap()
        .is_none());
}

#[test]
fn sign_out_deletes_the_streams() {
    let two = Two::new("sign-out-streams");
    fs::write(two.repo.join("mine.txt"), "x\n").unwrap();
    let files = two._home._home.join("conversation");
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join("session.jsonl"), b"{\"turn\":1}\n").unwrap();
    let row: crate::sessions_held::HeldRow = serde_json::from_value(json!({
        "token":TOKEN,"harness":HARNESS,"project":two.repo,
        "cwd":two.repo.join("src"),"conversation":"c0ffee","running":false
    }))
    .unwrap();
    let req = two.request(two.a.this_device().unwrap());
    two.here
        .hold(&req, &row, |save| {
            save(vec![], &[])?;
            Ok(true)
        })
        .unwrap();
    assert!(matches!(
        offered(&two.here, &req, &row).unwrap(),
        Status::Held
    ));
    assert!(live(&two) >= 1);
    two.here.sign_out().unwrap();
    assert_eq!(live(&two), 0, "streams left after signing out");
}

#[test]
fn a_failed_delete_at_sign_out_waits_for_the_same_account() {
    let two = Two::new("sign-out-retry");
    two.local_conversation();
    let source = two.source();
    two.held(&source, &two.request(id(9)), vec![]);
    source.take_back(TOKEN).unwrap();
    two.server.state().offline = true;
    source.inner().delete_before_sign_out();
    drop(source);
    two.server.state().offline = false;
    let (again, engine) = two.source_again(6);
    assert_eq!(engine.pending_delete_streams().unwrap().len(), 2);
    until("signed-in cleanup", || {
        again.inner().clean_transfers();
        live(&two) == 0 && engine.pending_delete_streams().unwrap().is_empty()
    });
}

#[test]
fn a_return_keeps_one_question_and_one_message_across_each_write() {
    for stop in 0..=4 {
        let two = Two::new("return-writes");
        two.local_conversation();
        let source = two.source();
        let a_row = crate::account_here::SessionRow::from(&two.moving_row());
        source.inner().slot().held.rows = vec![a_row.clone()];
        let req = two.request(two.engine().this_device().unwrap());
        two.held(&source, &req, vec![]);
        let ContinueOutcome::Continued(mut continued) = two.take_here(Some(&req.claim)) else {
            panic!("not continued")
        };
        two.a.pull(T0 + 62_000).unwrap();
        source.inner().act_on_moves_if_due();
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
        until("seen away", || source.moved_away(TOKEN).is_some());

        let files = two._home._home.join("conversation");
        fs::create_dir_all(&files).unwrap();
        fs::write(files.join("session.jsonl"), b"{\"turn\":1}\n").unwrap();
        // Back from B to A, with a question open.
        let b_row: crate::sessions_held::HeldRow = serde_json::from_value(json!({
            "token":TOKEN,"harness":HARNESS,"project":two.repo,
            "cwd":continued.folder,"conversation":"resumed","running":false
        }))
        .unwrap();
        let back = two.request(two.a.this_device().unwrap());
        two.here
            .hold(&back, &b_row, |save| {
                save(vec![message("next")], &[waiting_question("q1", "toolu_1")])?;
                Ok(true)
            })
            .unwrap();
        assert!(matches!(
            offered(&two.here, &back, &b_row).unwrap(),
            Status::Held
        ));
        two.a.pull(T0 + 70_000).unwrap();
        let offer = two.a.carrying(TOKEN).unwrap().unwrap().offer.unwrap();
        assert_eq!(offer.asks.len(), 1);
        let from = two.engine().this_device().unwrap();
        assert_eq!(
            two.a
                .change_home(
                    TOKEN,
                    from,
                    Change::Take(Some(made(&offer)), None),
                    T0 + 71_000
                )
                .unwrap(),
            Claim::Claimed
        );
        // The claim is answered: what steps() does next.
        continued.transfer = Some(offer);
        continued.placed.session = "c0ffee".into();
        let home = two._a_home.path();
        let asks = crate::kept_asks::path(home);
        let ticket = continued.transfer.as_ref().unwrap();
        if stop >= 1 {
            source.inner().came_back(TOKEN).unwrap();
        }
        if stop >= 2 {
            crate::kept_asks::take_in(&asks, "c0ffee", &ticket.asks).unwrap();
        }
        if stop >= 3 {
            source.inner().keep_transfer(&continued).unwrap();
        }
        if stop >= 4 {
            source.inner().brought_back(TOKEN);
        }
        drop(source);
        let source = two.source();
        source.inner().slot().held.rows = vec![a_row];
        source.inner().act_on_moves_if_due();
        until("home here seen", || source.moved_away(TOKEN).is_none());
        if !source.inner().took_in(&continued) {
            source.inner().keep_transfer(&continued).unwrap();
        }
        assert_eq!(
            crate::kept_asks::carried(&asks, "c0ffee"),
            ticket.asks,
            "stop {stop}"
        );
        assert_eq!(queued_in(home), ["next"], "stop {stop}");
    }
}

#[test]
fn an_accepted_legacy_claim_survives_a_new_device_id() {
    for signed_out in [false, true] {
        let two = Two::new("legacy-sign-in");
        two.publish(true);
        assert!(matches!(
            two.go_with_the_claim_lost(),
            ContinueOutcome::Unsure { .. }
        ));
        two.server.state().offline = false;
        two.legacy_claim_arrived();
        two.engine().know_this_device().unwrap();
        two.reread();
        let home = two._home._home.path();
        let here = two.restarted();
        let engine = if signed_out {
            let engine = Arc::new(Engine::new(
                home,
                id(1),
                store_for(home, &two.key, &two.keys, 6),
                Arc::new(api_as(&two.fake, 6)),
                Arc::new(settings::Store::new(home, Arc::new(Recorder::default()))),
            ));
            engine.know_this_device().unwrap();
            engine
        } else {
            two.engine()
        };
        here.inner().slot().engine = Some(engine);
        let outcome = here.continue_claim(TOKEN).unwrap();
        assert!(
            matches!(outcome, ContinueOutcome::Continued(_)),
            "signed_out={signed_out} placed={} {outcome:?}",
            two.carrier.placed.exists()
        );
    }
}

#[test]
fn a_move_keeps_no_branch_of_work_that_went_along() {
    let two = Two::new("carried-work");
    two.local_conversation();
    let source = two.source();
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    source.inner().slot().held.rows = vec![row];
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![]);
    assert!(matches!(
        two.take_here(Some(&req.claim)),
        ContinueOutcome::Continued(_)
    ));
    two.a.pull(T0 + 62_000).unwrap();
    assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
    source.inner().act_on_moves_if_due();
    until("source finished comparing work", || {
        source
            .moved_away(TOKEN)
            .is_some_and(|view| view.stage == crate::account_here::afterwards::Stage::Done)
    });
    let receipt = two.a.moved_away().unwrap().remove(0).took.unwrap();
    let receipt = serde_json::to_value(receipt).unwrap();
    assert!(receipt.get("stream").is_none() && receipt.get("streamHead").is_none());
    assert!(!git(&two.a_repo, &["branch", "-a"]).contains("chord/kept/"));
}

#[test]
fn waiting_for_a_turn_checks_once_and_creates_no_record() {
    let two = Two::new("waiting-polls");
    two.local_conversation();
    let source = two.source();
    let req = two.request(two.engine().this_device().unwrap());
    let row = two.moving_row();
    let gets = Arc::new(AtomicU64::new(0));
    {
        let gets = gets.clone();
        two.server.hook(move |sent| {
            if sent.path().contains("records/session/") {
                gets.fetch_add(1, Ordering::SeqCst);
            }
        });
    }
    assert!(matches!(
        source.hold(&req, &row, |_| Ok(false)).unwrap(),
        Status::Waiting
    ));
    let first = gets.load(Ordering::SeqCst);
    for _ in 0..10 {
        assert!(matches!(
            source.hold(&req, &row, |_| Ok(false)).unwrap(),
            Status::Waiting
        ));
    }
    assert_eq!(first, 1);
    assert_eq!(gets.load(Ordering::SeqCst), first);
    two.server.state().offline = true;
    assert!(matches!(
        source.hold(&req, &row, |_| Ok(false)),
        Ok(Status::Waiting)
    ));
    two.server.state().offline = false;
    let mut cancel = req;
    cancel.cancel = true;
    source
        .hold(&cancel, &row, |_| panic!("cancel stopped the session"))
        .unwrap();
    assert!(two.a.homed_here().unwrap().is_empty());
    let next = two.request(id(9));
    let before = gets.load(Ordering::SeqCst);
    source.hold(&next, &row, |_| Ok(false)).unwrap();
    assert_eq!(gets.load(Ordering::SeqCst), before + 1);
    two.held(&source, &next, vec![]);
    assert!(gets.load(Ordering::SeqCst) > before + 1);
}

mod departures {
    use super::*;
    use crate::account_here::afterwards::Stage;

    #[test]
    fn an_offer_without_details_needs_an_update() {
        let two = Two::new("sp-older");
        two.publish(true);
        let engine = two.engine();
        let kind = "session";
        let mut offer = engine.carrying(TOKEN).unwrap().unwrap().offer.unwrap();
        offer.details = None;
        // As beta.39 writes it: the whole record, without details.
        let from = two.a.this_device().unwrap();
        {
            let mut locked = engine.folder().lock().unwrap();
            let m = locked
                .state
                .records
                .get_mut(kind)
                .unwrap()
                .values_mut()
                .next()
                .unwrap();
            let mut value = json!(offer);
            value.as_object_mut().unwrap().remove("details");
            m.body.fields.get_mut("transfer").unwrap().value = value;
            locked.save().unwrap();
        }

        let error = two
            .here
            .continue_checks(TOKEN, &two.folders(), None, None)
            .err()
            .unwrap();
        assert!(error.contains("needs an update"), "{error}");
        assert_eq!(two.home_now(), from);
    }

    #[test]
    fn homes_skipped_with_sessions_off_are_listed_once() {
        let two = Two::new("sp-off");
        let engine = two.engine();
        two.a
            .prepare_move(TOKEN, Some(&two.project), T0 + 100)
            .unwrap();
        {
            let mut locked = engine.folder().lock().unwrap();
            locked.state.records.remove("session");
            locked.state.homes_listed = false;
            locked.state.feed = two.server.state().feed.len() as u64;
            locked
                .state
                .switches
                .rest
                .insert("sessions".into(), json!(false));
            let feed = locked.state.feed;
            locked.state.kinds_read = Some(crate::account_sync::state::KindsRead {
                kinds: crate::account_sync::kinds::KINDS
                    .iter()
                    .map(|k| k.kind.to_string())
                    .chain(["project".into(), "note".into(), "work".into()])
                    .collect(),
                feed,
            });
            locked.save().unwrap();
        }
        engine.start(T0 + 7_000).unwrap();
        engine.catch_up(T0 + 7500).unwrap();
        engine.pull(T0 + 8_000).unwrap();

        assert_eq!(
            engine.homed_elsewhere(TOKEN).unwrap(),
            Some(two.a.this_device().unwrap())
        );
        assert!(engine.folder().peek().unwrap().kinds_unread().is_empty());
    }
    fn gone(name: &str) -> (Two, AccountHere) {
        let two = Two::new(name);
        two.local_conversation();
        let source = two.source();
        source.inner().slot().held.rows =
            vec![crate::account_here::SessionRow::from(&two.moving_row())];
        let req = two.request(two.engine().this_device().unwrap());
        two.held(&source, &req, vec![]);
        let outcome = two.take_here(Some(&req.claim));
        assert!(
            matches!(outcome, ContinueOutcome::Continued(_)),
            "{outcome:?}"
        );
        two.a.pull(T0 + 61_000).unwrap();
        (two, source)
    }
    fn pass(source: &AccountHere) {
        source.settle_departures();
        until("departure settled", || !source.settling());
    }

    fn branches(two: &Two) -> String {
        git(
            &two.a_repo,
            &[
                "branch",
                "--list",
                "chord/kept/*",
                "--format=%(refname:short)",
            ],
        )
    }

    #[test]
    fn a_deleted_home_stays_away_on_restart_before_the_window_reports_rows() {
        let two = Two::new("deleted-before-rows");
        two.publish(true);
        let source = two.source();
        source.inner().slot().held.rows =
            vec![crate::account_here::SessionRow::from(&two.moving_row())];
        assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
        two.a.pull(T0 + 62_000).unwrap();
        pass(&source);
        two.here.sessions_gone(vec![TOKEN.into()]).unwrap();
        until("home deleted", || {
            two.engine()
                .folder()
                .peek()
                .unwrap()
                .archived_homes
                .is_empty()
        });
        two.a.pull(T0 + 65_000).unwrap();
        assert!(source.moved_away(TOKEN).unwrap().deleted);

        let restarted = two.source();
        assert!(restarted.inner().slot().held.rows.is_empty());
        pass(&restarted);
        assert!(restarted.moved_away(TOKEN).is_some_and(|view| view.deleted));
    }

    #[test]
    fn a_return_wakes_the_account_watch_without_another_departure() {
        let (two, source) = gone("return-wakes-watch");
        pass(&source);
        // A fresh watch has no departure worker left to wake it.
        let source = two.source();
        assert!(source.moved_away(TOKEN).is_some());
        two.a.write_test_home(TOKEN, &two.project, T0 + 70_000);
        source.inner().slot().poked = false;
        source.settle_departures();
        assert!(source.moved_away(TOKEN).is_none());
        assert!(source.inner().slot().poked);

        source.inner().slot().poked = false;
        source.settle_departures();
        assert!(!source.inner().slot().poked);
    }

    #[test]
    fn laying_recovers_the_kept_branch_and_is_removed_on_return() {
        let (two, source) = gone("old-laying");
        let away = two.a.moved_away().unwrap();
        let there = two._a_home.path();
        crate::held_moves::remove(there, TOKEN).unwrap();
        let path = crate::home::dir(there).join("moved-away.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            json!({TOKEN: {
                "to": away[0].to.to_string(), "at": away[0].at, "stage": "laying",
                "kept": "kept/before", "laid": false, "offer": false
            }})
            .to_string(),
        )
        .unwrap();
        source.reads_moves_again();

        assert_eq!(
            source.moved_away(TOKEN).unwrap().kept.as_deref(),
            Some("kept/before")
        );
        pass(&source);
        assert_eq!(
            source.moved_away(TOKEN).unwrap().kept.as_deref(),
            Some("kept/before")
        );
        two.a.write_test_home(TOKEN, &two.project, T0 + 70_000);
        pass(&source);
        assert!(source.moved_away(TOKEN).is_none());
        assert!(!fs::read_to_string(path).unwrap_or_default().contains(TOKEN));
    }

    #[test]
    fn commits_the_other_machine_did_not_get_are_kept_on_a_branch() {
        let (two, source) = gone("late-commit");
        fs::write(two.a_repo.join("late.rs"), "x\n").unwrap();
        git(&two.a_repo, &["add", "late.rs"]);
        git(&two.a_repo, &["commit", "-qm", "late"]);

        pass(&source);
        let branch = source.moved_away(TOKEN).unwrap().kept.unwrap();
        assert_eq!(branches(&two), branch);
        assert_eq!(
            git(&two.a_repo, &["show", &format!("{branch}:late.rs")]),
            "x"
        );
    }

    #[test]
    fn a_turn_still_running_here_finishes_before_anything_is_kept() {
        let (two, source) = gone("late-turn");
        source.inner().slot().held.rows[0].running = true;
        fs::write(two.a_repo.join("late.rs"), "x").unwrap();
        pass(&source);
        assert_eq!(source.moved_away(TOKEN).unwrap().stage, Stage::Turn);
        assert!(branches(&two).is_empty());
        source.inner().slot().held.rows[0].running = false;
        pass(&source);
        assert!(!branches(&two).is_empty());
    }

    #[test]
    fn a_restart_after_keeping_makes_no_second_branch() {
        let (two, source) = gone("late-restart");
        fs::write(two.a_repo.join("late.rs"), "x").unwrap();
        pass(&source);
        let branch = source.moved_away(TOKEN).unwrap().kept.unwrap();
        // A stop between the branch and the last write.
        let path = crate::home::dir(two._a_home.path()).join("moved-away.json");
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("\"done\"", "\"keeping\"");
        fs::write(&path, text).unwrap();
        source.reads_moves_again();
        pass(&source);

        assert_eq!(branches(&two), branch);
        assert_eq!(source.moved_away(TOKEN).unwrap().kept.unwrap(), branch);
    }

    #[test]
    fn a_checkout_mid_rebase_is_left_alone_with_a_reason() {
        let (two, source) = gone("sp-rebase");
        fs::write(two.a_repo.join("src/lib.rs"), "one\n").unwrap();
        git(&two.a_repo, &["commit", "-qam", "one"]);
        git(&two.a_repo, &["checkout", "-qb", "side", "HEAD~1"]);
        fs::write(two.a_repo.join("src/lib.rs"), "two\n").unwrap();
        git(&two.a_repo, &["commit", "-qam", "two"]);
        let _ = crate::git::command(&two.a_repo)
            .args(["rebase", "feature"])
            .output();
        assert!(two.a_repo.join(".git/rebase-merge").exists());

        let before = fs::read(two.a_repo.join("src/lib.rs")).unwrap();
        pass(&source);
        assert!(two.a_repo.join(".git/rebase-merge").exists());
        assert_eq!(before, fs::read(two.a_repo.join("src/lib.rs")).unwrap());
        assert!(branches(&two).is_empty());
        let view = source.moved_away(TOKEN).unwrap();
        assert!(view.kept.is_none());
        assert!(view.why.is_some());
    }
}

#[test]
fn resuming_an_archived_session_reclaims_the_deleted_home() {
    let two = Two::new("resume-archived");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.here.sessions_gone(vec![TOKEN.into()]).unwrap();
    until("archived", || {
        two.engine()
            .folder()
            .peek()
            .unwrap()
            .archived_homes
            .is_empty()
    });
    two.a.pull(T0 + 62000).unwrap();
    assert!(two.a.home_deleted(TOKEN));
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    two.here.sessions_here(vec![row]).unwrap();
    assert!(two
        .engine()
        .homed_here()
        .unwrap()
        .contains(&TOKEN.to_string()));
    assert!(two.a.reclaim_home(TOKEN, T0 + 65000).is_err());
}

#[test]
fn an_archived_session_that_cannot_be_reclaimed_does_not_stop_the_list() {
    let two = Two::new("resume-archived-refused");
    two.publish(true);
    assert!(matches!(two.take_here(None), ContinueOutcome::Continued(_)));
    two.here.sessions_gone(vec![TOKEN.into()]).unwrap();
    until("archived", || {
        two.engine()
            .folder()
            .peek()
            .unwrap()
            .archived_homes
            .is_empty()
    });
    two.server.state().offline = true;
    let row = crate::account_here::SessionRow::from(&two.moving_row());
    two.here.sessions_here(vec![row.clone()]).unwrap();
    assert_eq!(two.here.inner.slot().held.rows, vec![row]);
    assert!(!two
        .engine()
        .folder()
        .peek()
        .unwrap()
        .archived_here
        .is_empty());
}

#[test]
fn command_results_move_only_to_a_machine_that_takes_them() {
    use crate::acp::results;
    for takes in [true, false] {
        let two = Two::new("move-command-results");
        two.local_conversation();
        let source = two.source();
        let mut req = two.request(two.engine().this_device().unwrap());
        req.takes_command_results = takes;
        let here = results::file(two._a_home.path(), HARNESS, "c0ffee");
        let entry =
            json!({"message":"command:c", "commandResult":{"text":"result"}, "offered":true});
        results::import(&here, std::slice::from_ref(&entry)).unwrap();
        two.held(&source, &two.request(id(9)), vec![]);
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Released));
        assert_eq!(results::load(&here).unwrap(), std::slice::from_ref(&entry));
        assert!(queued_in(two._a_home.path()).is_empty());
        two.held(&source, &req, vec![message("typed")]);
        let ContinueOutcome::Continued(continued) = two.take_here(Some(&req.claim)) else {
            panic!("the session was not carried");
        };
        let there = two._home._home.path();
        assert_eq!(queued_in(there), ["typed"]);
        let received =
            results::load(&results::file(there, HARNESS, &continued.placed.session)).unwrap();
        assert!(matches!(source.take_back(TOKEN).unwrap(), Status::Moved));
        let left = results::load(&here).unwrap();
        if takes {
            assert_eq!(received, [entry]);
            assert!(left.is_empty());
        } else {
            assert!(received.is_empty());
            assert_eq!(left[0]["warning"], results::LEFT);
        }
    }
}

fn saved_result(id: &str, stdout: &str) -> serde_json::Value {
    let ran = crate::integrated::Ran {
        text: "make",
        stdout,
        stderr: "",
        exit_code: Some(0),
        offered: false,
    };
    json!({"message": format!("command:{id}"), "offered":false, "at":T0, "commandResult":crate::acp::commands::block(id, &ran)})
}

#[test]
fn a_large_command_queue_moves_with_the_newest_output_and_a_notice() {
    use crate::acp::results;
    let two = Two::new("move-large-commands");
    two.local_conversation();
    let source = two.source();
    let file = results::file(two._a_home.path(), HARNESS, "c0ffee");
    let colour = "\u{1b}[32mok\u{1b}[0m \"a\"\n".repeat(1_500);
    let all: Vec<_> = (0..8)
        .map(|i| saved_result(&format!("c{i}"), &colour))
        .collect();
    results::import(&file, &all).unwrap();
    let req = two.request(two.engine().this_device().unwrap());
    let here = two._a_home.path();
    crate::held_moves::save_queue(here, TOKEN, &[message("typed")]).unwrap();
    two.held(&source, &req, vec![]);
    #[cfg(unix)]
    fn private(file: &Path) {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(file).unwrap().permissions().mode() & 0o777,
            0o600,
            "{}",
            file.display()
        );
    }
    #[cfg(unix)]
    {
        let mark = crate::held_moves::file(here, TOKEN);
        private(&mark);
        private(&mark.with_extension("queue"));
        private(&file);
        private(&crate::home::account_folder(here, &two.a.account_id()).join("sync.json"));
    }
    let ContinueOutcome::Continued(got) = two.take_here(Some(&req.claim)) else {
        panic!("move failed")
    };
    let there = two._home._home.path();
    assert_eq!(queued_in(there), ["typed"]);
    let received = results::load(&results::file(there, HARNESS, &got.placed.session)).unwrap();
    assert!(received[0].to_string().contains("output was not kept"));
    assert_eq!(received.last(), all.last());
    #[cfg(unix)]
    {
        private(&kept_in(&two, crate::held_moves::STAYS_HERE));
        private(&crate::held_moves::file(there, TOKEN).with_extension("queue"));
        private(&results::file(there, HARNESS, &got.placed.session));
        private(&crate::home::account_folder(there, &two.a.account_id()).join("sync.json"));
    }
}

#[test]
fn a_full_session_record_carries_the_omission_instead_of_the_output() {
    let mut ticket = offer_with_notes();
    ticket.queue = vec![message("typed"), saved_result("c", &"word".repeat(5000))];
    crate::account_here::holding::offer_session(&mut ticket, |offer| {
        if offer.queue[1].to_string().len() > 512 {
            return Err(crate::account_sync::Error::TooLarge("session"));
        }
        assert_eq!(offer.queue[0], message("typed"));
        assert!(offer.queue[1].to_string().contains("output was not kept"));
        Ok(Claim::Claimed)
    })
    .unwrap();
}

#[test]
fn a_move_with_unreadable_results_carries_one_notice() {
    use crate::acp::results;
    let two = Two::new("move-unreadable");
    two.local_conversation();
    let source = two.source();
    let file = results::file(two._a_home.path(), HARNESS, "c0ffee");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "[{").unwrap();
    let req = two.request(two.engine().this_device().unwrap());
    two.held(&source, &req, vec![]);
    let ContinueOutcome::Continued(got) = two.take_here(Some(&req.claim)) else {
        panic!("move failed")
    };
    let saved = results::file(two._home._home.path(), HARNESS, &got.placed.session);
    let history = || results::with_history(&saved, Ok(Default::default())).unwrap();
    assert!(
        matches!(&history().items[0].event, crate::integrated::Event::Notice {message,..} if message.contains("unreadable-"))
    );
    assert!(history().items.is_empty());
}
