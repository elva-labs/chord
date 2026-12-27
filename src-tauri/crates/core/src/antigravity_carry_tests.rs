use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::OsString;

use super::*;
use crate::scratch::Scratch as Dir;

const ID: &str = "4d299e02-9fd9-49f6-9679-78b5961194d6";
const OTHER: &str = "0b7c2f4e-1a5d-4c3b-9e8f-7a6b5c4d3e2f";
const TRANSCRIPT: &str = ".system_generated/logs/transcript.jsonl";

/// Stands in for the processes of the machine: Antigravity CLI runs under
/// the home given, or under none.
struct Runs(Option<PathBuf>);

impl Running for Runs {
    fn under(&self, home: &Path) -> bool {
        self.0.as_deref() == Some(home)
    }
}

const STOPPED: Runs = Runs(None);

/// A machine: a home with Antigravity CLI's folder in it, the core's state
/// folder, and a project folder.
struct Machine {
    home: Dir,
    state: Dir,
    project: PathBuf,
    vars: HashMap<String, String>,
}

impl Machine {
    fn new(label: &str) -> Self {
        let home = Dir::new(&format!("agy-carry-{label}"));
        let project = home.join("project");
        std::fs::create_dir_all(&project).unwrap();
        Self {
            state: Dir::new(&format!("agy-carry-{label}-state")),
            home,
            project,
            vars: HashMap::new(),
        }
    }

    fn account(&self) -> PathBuf {
        self.home.join(".gemini")
    }

    fn ctx(&self) -> (PathBuf, &Path, &HashMap<String, String>) {
        (self.account(), self.state.path(), &self.vars)
    }

    fn cli(&self) -> PathBuf {
        self.account().join(CLI_DIR)
    }

    fn database(&self, id: &str) -> PathBuf {
        self.cli().join("conversations").join(format!("{id}.db"))
    }

    fn brain(&self, id: &str) -> PathBuf {
        self.cli().join("brain").join(id)
    }

    /// The conversation `id` with `steps` steps, closed, its transcript
    /// holding `lines` lines and a scratch file beside it.
    fn conversation(&self, id: &str, steps: i64, lines: usize) {
        write_database(&self.database(id), id, steps, CONVERSATION_LAYOUT);
        let transcript = self.brain(id).join(TRANSCRIPT);
        std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        std::fs::write(&transcript, transcript_text(lines)).unwrap();
        std::fs::create_dir_all(self.brain(id).join("scratch")).unwrap();
        std::fs::write(self.brain(id).join("scratch/plan.md"), "the plan\n").unwrap();
    }

    /// An index whose row for `id` names `folder` first, or no folder.
    fn index(&self, id: &str, folder: Option<&Path>) {
        std::fs::create_dir_all(self.cli()).unwrap();
        let db = Connection::open(self.cli().join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversation_summaries (
                conversation_id text PRIMARY KEY, step_count integer NOT NULL DEFAULT 0,
                last_modified_time datetime NOT NULL, workspace_uris text NOT NULL)",
        )
        .unwrap();
        let uris = match folder {
            Some(folder) => json!([url::Url::from_file_path(folder).unwrap().to_string()]),
            None => json!([]),
        };
        db.execute(
            "INSERT INTO conversation_summaries VALUES (?1, 2, '2026-12-09 10:00:00+00:00', ?2)",
            [id, &uris.to_string()],
        )
        .unwrap();
    }
}

fn transcript_text(lines: usize) -> String {
    (0..lines)
        .map(|n| format!("{}\n", json!({ "step": n })))
        .collect()
}

/// A conversation database of the layout given, with `steps` steps, closed
/// in WAL mode as Antigravity CLI leaves one.
pub(crate) fn write_database(path: &Path, id: &str, steps: i64, layout: i64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(path);
    let db = Connection::open(path).unwrap();
    db.execute_batch(&format!(
        "PRAGMA journal_mode=WAL;
         PRAGMA user_version={layout};
         CREATE TABLE trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text,
             trajectory_type integer, source integer);
         CREATE TABLE steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0,
             step_payload blob);
         CREATE TABLE trajectory_metadata_blob (id text DEFAULT 'main' PRIMARY KEY, data blob);"
    ))
    .unwrap();
    db.execute(
        "INSERT INTO trajectory_meta VALUES ('t-1', ?1, 4, 17)",
        [id],
    )
    .unwrap();
    for step in 0..steps {
        db.execute(
            "INSERT INTO steps (idx, step_payload) VALUES (?1, ?2)",
            rusqlite::params![step, format!("step {step}").into_bytes()],
        )
        .unwrap();
    }
    db.close().unwrap();
}

fn steps_in(bytes: &[u8], scratch: &Path) -> i64 {
    let copy = scratch.join(format!("read-{}.db", uuid::Uuid::new_v4()));
    std::fs::write(&copy, bytes).unwrap();
    let db = Connection::open(&copy).unwrap();
    db.query_row("SELECT count(*) FROM steps", [], |row| row.get(0))
        .unwrap()
}

/// What the shared flow carries of a conversation taken out on `machine`.
fn carried(machine: &Machine, folder: &Path) -> Carried {
    let (account, state, vars) = machine.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    let conversation = Antigravity.conversation(&ctx, ID, folder).unwrap();
    let taken = Antigravity.take_out(&ctx, &conversation).unwrap();
    Carried {
        conversation,
        version: Version::new("1.5.24"),
        files: taken
            .entries
            .iter()
            .map(|entry| CarriedFile {
                path: entry.path.clone(),
                bytes: match &entry.content {
                    Content::File => read_regular_under(&taken.root, &entry.path).unwrap(),
                    Content::Bytes(bytes) => bytes.clone(),
                },
            })
            .collect(),
    }
}

fn origin(folder: &Path) -> Origin {
    Origin {
        project_root: folder.to_string_lossy().into_owned(),
        folder: folder.to_string_lossy().into_owned(),
        home: "/Users/sam".into(),
        platform: Platform::current(),
    }
}

fn target(folder: &Path) -> Target {
    Target {
        project_root: folder.to_path_buf(),
        folder: folder.to_path_buf(),
        home: folder.parent().unwrap().to_path_buf(),
        platform: Platform::current(),
        agreed: Vec::new(),
    }
}

/// Places `carried` on `machine` to go on in `folder`, with Antigravity CLI
/// stopped or not as `running` says, answering whether a file of the
/// conversation was already there when the receipt was recorded.
fn place_on(
    machine: &Machine,
    carried: &Carried,
    folder: &Path,
    running: &dyn Running,
) -> (Result<Placed, Error>, bool) {
    let (account, state, vars) = machine.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    let database = machine.database(ID);
    let present_at_receipt = Cell::new(false);
    let placed = place(
        &ctx,
        carried,
        &origin(folder),
        &target(folder),
        &mut |_| {
            present_at_receipt.set(database.exists());
            Ok(())
        },
        running,
    );
    (placed, present_at_receipt.get())
}

fn unplace_on(machine: &Machine, receipt: &Receipt) -> Result<(), Error> {
    let (account, state, vars) = machine.ctx();
    Antigravity.unplace(
        &CarryCtx {
            account_dir: &account,
            state_dir: state,
            vars,
        },
        receipt,
    )
}

/// Every file under the folder, by its path under it, with its bytes.
fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut next = vec![root.to_path_buf()];
    while let Some(folder) = next.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.map(Result::unwrap) {
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                next.push(path);
            } else if kind.is_file() {
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.push((relative, std::fs::read(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_conversation_is_bound_to_the_folder_its_row_names_or_else_the_one_it_ran_in() {
    let a = Machine::new("bound");
    let (account, state, vars) = a.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    let elsewhere = a.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    assert!(matches!(
        Antigravity.conversation(&ctx, ID, &a.project),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        Antigravity.conversation(&ctx, "../escape", &a.project),
        Err(Error::InvalidPath { .. })
    ));

    a.conversation(ID, 2, 2);
    let folder = |conversation: &Conversation| handle(conversation).unwrap().1.map(PathBuf::from);
    let unindexed = Antigravity.conversation(&ctx, ID, &elsewhere).unwrap();
    assert_eq!(folder(&unindexed), Some(elsewhere.clone()));

    a.index(ID, Some(&a.project));
    let indexed = Antigravity.conversation(&ctx, ID, &elsewhere).unwrap();
    assert_eq!(folder(&indexed), Some(a.project.clone()));
    assert_eq!(
        indexed,
        Antigravity.conversation(&ctx, ID, &a.project).unwrap()
    );

    a.conversation(OTHER, 2, 2);
    a.index(OTHER, None);
    let unbound = Antigravity.conversation(&ctx, OTHER, &a.project).unwrap();
    assert_eq!(folder(&unbound), None);
    let refused = Antigravity.goes_on_in(&unbound, &a.project).unwrap_err();
    assert!(refused.contains("it is bound to no folder"), "{refused}");
}

#[test]
fn it_goes_on_only_in_the_folder_it_is_bound_to_and_says_so_as_a_harness_that_cannot_carry() {
    let a = Machine::new("goes-on");
    let other = a.home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let conversation = conversation_of(ID, Some(&a.project)).unwrap();
    assert_eq!(Antigravity.goes_on_in(&conversation, &a.project), Ok(()));
    let refused = Antigravity.goes_on_in(&conversation, &other).unwrap_err();
    assert!(
        refused.starts_with("Antigravity cannot carry this conversation to another machine"),
        "{refused}"
    );
    assert!(
        refused.ends_with("Go on from its notes instead."),
        "{refused}"
    );
    assert!(refused.contains(&other.display().to_string()), "{refused}");

    // The folder is kept as it was recorded, and one folder reached
    // through a link here is the same folder.
    #[cfg(unix)]
    {
        let link = a.home.join("link");
        std::os::unix::fs::symlink(&a.project, &link).unwrap();
        let through_link = conversation_of(ID, Some(&link)).unwrap();
        assert_eq!(
            handle(&through_link).unwrap().1,
            Some(&*link.to_string_lossy())
        );
        assert_ne!(through_link, conversation);
        assert!(Antigravity.same_conversation(&through_link, &conversation));
        assert!(Antigravity.same_conversation(&conversation, &through_link));
        assert_eq!(Antigravity.goes_on_in(&through_link, &a.project), Ok(()));
        let elsewhere = conversation_of(ID, Some(&other)).unwrap();
        assert!(!Antigravity.same_conversation(&elsewhere, &conversation));
        let another = conversation_of(OTHER, Some(&a.project)).unwrap();
        assert!(!Antigravity.same_conversation(&another, &conversation));
    }
}

#[test]
fn taking_out_carries_a_closed_snapshot_of_the_database_and_the_brain_folder() {
    let a = Machine::new("take-out");
    a.conversation(ID, 3, 2);
    // A link, and a name another system cannot hold, stay behind.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc", a.brain(ID).join("scratch/outside")).unwrap();
        std::fs::write(a.brain(ID).join("scratch/a:b"), "kept here").unwrap();
    }
    let before = tree(&a.cli());

    let carried = carried(&a, &a.project);
    assert_eq!(tree(&a.cli()), before, "taking out wrote nothing");
    let (account, state, vars) = a.ctx();
    let taken = Antigravity
        .take_out(
            &CarryCtx {
                account_dir: &account,
                state_dir: state,
                vars,
            },
            &carried.conversation,
        )
        .unwrap();
    let kinds: Vec<(&str, Growth, bool)> = taken
        .entries
        .iter()
        .map(|entry| {
            (
                entry.path.as_str(),
                entry.growth,
                matches!(entry.content, Content::Bytes(_)),
            )
        })
        .collect();
    let brain = format!("{CLI_DIR}/brain/{ID}");
    assert_eq!(
        kinds,
        vec![
            (
                &*format!("{CLI_DIR}/conversations/{ID}.db"),
                Growth::Replace,
                true
            ),
            (&*format!("{brain}/{TRANSCRIPT}"), Growth::Append, false),
            (&*format!("{brain}/scratch/plan.md"), Growth::Replace, false),
        ]
    );
    let snapshot = &carried.files[0].bytes;
    assert_eq!(steps_in(snapshot, state), 3);
    // Closed in WAL mode, as Antigravity CLI keeps its databases.
    assert_eq!(&snapshot[18..20], &[2, 2]);
    assert!(
        std::fs::read_dir(state.join("carry"))
            .map(|entries| entries.count() == 0)
            .unwrap_or(true),
        "the scratch copy is gone"
    );
}

#[test]
fn placing_publishes_the_database_last_and_undoing_takes_every_file_back_out() {
    let a = Machine::new("place-a");
    a.conversation(ID, 2, 2);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);
    let b = Machine::new("place-b");
    std::fs::create_dir_all(b.cli()).unwrap();
    let before = tree(&b.cli());

    let (placed, present_at_receipt) = place_on(&b, &carried, &a.project, &STOPPED);
    let placed = placed.unwrap();
    assert!(
        !present_at_receipt,
        "the receipt is recorded before the database is placed"
    );
    assert_eq!(placed.session, ID);
    assert_eq!(placed.conversation, carried.conversation);
    assert_eq!(
        std::fs::read(b.database(ID)).unwrap(),
        carried.files[0].bytes
    );
    assert_eq!(
        std::fs::read_to_string(b.brain(ID).join(TRANSCRIPT)).unwrap(),
        transcript_text(2)
    );
    assert!(!b.cli().join(format!(".chord-place-{ID}")).exists());
    assert!(
        !b.cli().join("conversation_summaries.db").exists(),
        "Chord writes no index"
    );

    unplace_on(&b, &placed.receipt).unwrap();
    let left: Vec<_> = tree(&b.cli()).into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        left,
        before.into_iter().map(|(path, _)| path).collect::<Vec<_>>()
    );
}

#[test]
fn placing_refuses_another_folder_a_running_agy_and_a_foreign_file_before_writing() {
    let a = Machine::new("refuse-a");
    a.conversation(ID, 2, 2);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);
    let b = Machine::new("refuse-b");
    let other = b.home.join("other");
    std::fs::create_dir_all(&other).unwrap();

    let (placed, _) = place_on(&b, &carried, &other, &STOPPED);
    match placed {
        Err(Error::NotHere(why)) => {
            assert!(why.ends_with("Go on from its notes instead."), "{why}")
        }
        other => panic!("{other:?}"),
    }
    let (placed, _) = place_on(&b, &carried, &a.project, &Runs(Some(b.home.to_path_buf())));
    match placed {
        Err(Error::Failed(why)) => {
            assert!(why.starts_with("Quit Antigravity CLI"), "{why}");
            assert!(why.contains("its sessions in Chord included"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    let mut foreign = carried.clone();
    foreign.files.push(CarriedFile {
        path: RelativePath::new(format!("{CLI_DIR}/settings.json")).unwrap(),
        bytes: b"{}".to_vec(),
    });
    assert!(matches!(
        place_on(&b, &foreign, &a.project, &STOPPED).0,
        Err(Error::InvalidPath { .. })
    ));
    let mut headless = carried.clone();
    headless.files.remove(0);
    assert!(matches!(
        place_on(&b, &headless, &a.project, &STOPPED).0,
        Err(Error::Malformed(_))
    ));
    assert!(!b.cli().exists(), "nothing was written");
}

#[test]
fn placing_refuses_a_database_of_another_layout_or_conversation() {
    let a = Machine::new("layout-a");
    a.conversation(ID, 2, 2);
    a.index(ID, Some(&a.project));
    let good = carried(&a, &a.project);
    let b = Machine::new("layout-b");
    let scratch = Dir::new("agy-carry-layout-db");

    for (holds, layout) in [(ID, 2), (OTHER, CONVERSATION_LAYOUT)] {
        let path = scratch.join(format!("{holds}-{layout}.db"));
        write_database(&path, holds, 2, layout);
        let mut changed = good.clone();
        changed.files[0].bytes = std::fs::read(&path).unwrap();
        let (placed, _) = place_on(&b, &changed, &a.project, &STOPPED);
        assert!(
            matches!(
                (&placed, layout),
                (Err(Error::Incompatible(_)), 2) | (Err(Error::Malformed(_)), 1)
            ),
            "{placed:?}"
        );
    }
    assert!(!b.cli().exists(), "nothing was written");
}

#[test]
fn a_conversation_here_that_is_newer_equal_or_left_open_is_refused_untouched() {
    let a = Machine::new("newer-a");
    a.conversation(ID, 2, 2);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);

    let b = Machine::new("newer-b");
    for steps in [2, 3] {
        b.conversation(ID, steps, 2);
        let before = tree(&b.cli());
        match place_on(&b, &carried, &a.project, &STOPPED).0 {
            Err(Error::Conflict(why)) => {
                assert!(why.contains("as new as the one carried"), "{why}")
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(tree(&b.cli()), before);
    }

    b.conversation(ID, 1, 1);
    let mut wal = b.database(ID).into_os_string();
    wal.push("-wal");
    std::fs::write(&wal, b"").unwrap();
    let before = tree(&b.cli());
    match place_on(&b, &carried, &a.project, &STOPPED).0 {
        Err(Error::Conflict(why)) => assert!(why.contains("did not close"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(tree(&b.cli()), before);
}

#[test]
fn bringing_a_conversation_back_replaces_the_older_copy_and_undoing_puts_it_back() {
    let a = Machine::new("back-a");
    a.conversation(ID, 4, 3);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);

    // The older copy here: fewer steps, a transcript the carried one
    // extends, and a plan since rewritten.
    let b = Machine::new("back-b");
    b.conversation(ID, 2, 1);
    std::fs::write(b.brain(ID).join("scratch/plan.md"), "an older plan\n").unwrap();
    let before = tree(&b.cli());

    let placed = place_on(&b, &carried, &a.project, &STOPPED).0.unwrap();
    assert_eq!(
        std::fs::read(b.database(ID)).unwrap(),
        carried.files[0].bytes
    );
    assert_eq!(
        std::fs::read_to_string(b.brain(ID).join(TRANSCRIPT)).unwrap(),
        transcript_text(3)
    );
    assert_eq!(
        std::fs::read_to_string(b.brain(ID).join("scratch/plan.md")).unwrap(),
        "the plan\n"
    );

    unplace_on(&b, &placed.receipt).unwrap();
    assert_eq!(tree(&b.cli()), before, "every older file is back as it was");
}

#[test]
fn undoing_leaves_a_conversation_that_moved_on_since_it_was_placed() {
    let a = Machine::new("moved-a");
    a.conversation(ID, 3, 2);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);
    let b = Machine::new("moved-b");
    b.conversation(ID, 1, 1);

    let placed = place_on(&b, &carried, &a.project, &STOPPED).0.unwrap();
    write_database(&b.database(ID), ID, 5, CONVERSATION_LAYOUT);
    let moved_on = tree(&b.cli());
    assert!(matches!(
        unplace_on(&b, &placed.receipt),
        Err(Error::Conflict(_))
    ));
    let left: Vec<_> = tree(&b.cli())
        .into_iter()
        .filter(|(path, _)| !path.starts_with(".chord-place-"))
        .collect();
    let expected: Vec<_> = moved_on
        .into_iter()
        .filter(|(path, _)| !path.starts_with(".chord-place-"))
        .collect();
    assert_eq!(left, expected);
}

#[test]
fn versions_below_the_oldest_or_unreadable_are_refused_and_any_other_difference_warns() {
    let can =
        |from: &str, here: &str| Antigravity.can_place(&Version::new(from), &Version::new(here));
    assert_eq!(can("1.5.24", "1.5.24"), CanPlace::Yes);
    assert!(matches!(can("1.5.24", "1.5.19"), CanPlace::No(_)));
    assert!(matches!(can("1.5.24", "1.5.20"), CanPlace::Warn(_)));
    assert!(matches!(can("1.5.20", "1.5.24"), CanPlace::Warn(_)));
    assert!(matches!(can("dev", "1.5.24"), CanPlace::No(_)));
    assert_eq!(can("dev", "dev"), CanPlace::Yes);
}

#[test]
fn agy_runs_under_a_home_unless_its_environment_names_another() {
    let home = Dir::new("agy-carry-home");
    let elsewhere = Dir::new("agy-carry-elsewhere");
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let env = |home: &Path| vec![OsString::from(format!("{key}={}", home.display()))];
    assert!(runs_under("antigravity", &env(&home), &home));
    assert!(runs_under("agy", &[], &home), "an environment not read");
    assert!(!runs_under("antigravity", &env(&elsewhere), &home));
    assert!(!runs_under("Electron", &env(&home), &home));
    assert!(!runs_under("antigravity-helper", &env(&home), &home));
}

/// Asks `machine` whether it is ready for the conversation, with
/// Antigravity CLI running or not as `running` says.
fn ready_on(
    machine: &Machine,
    conversation: &Conversation,
    carried: Option<&Carried>,
    running: &dyn Running,
) -> Result<(), String> {
    let (account, state, vars) = machine.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    ready_here(&ctx, conversation, carried, running)
}

#[test]
fn the_card_hears_before_anything_moves_what_here_stops_placing() {
    let a = Machine::new("ready-a");
    a.conversation(ID, 3, 2);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);
    let conversation = &carried.conversation;
    let b = Machine::new("ready-b");
    let before = tree(&b.home);

    assert_eq!(ready_on(&b, conversation, None, &STOPPED), Ok(()));
    assert_eq!(ready_on(&b, conversation, Some(&carried), &STOPPED), Ok(()));
    let running = Runs(Some(b.home.to_path_buf()));
    let refused = ready_on(&b, conversation, None, &running).unwrap_err();
    assert!(refused.starts_with("Quit Antigravity CLI"), "{refused}");
    assert!(
        refused.contains("its sessions in Chord included"),
        "{refused}"
    );
    assert_eq!(tree(&b.home), before, "asking wrote nothing");

    // An older copy here is fine; one as new or newer is refused once the
    // carried one is known.
    b.conversation(ID, 2, 1);
    assert_eq!(ready_on(&b, conversation, None, &STOPPED), Ok(()));
    assert_eq!(ready_on(&b, conversation, Some(&carried), &STOPPED), Ok(()));
    for steps in [3, 4] {
        b.conversation(ID, steps, 1);
        assert_eq!(ready_on(&b, conversation, None, &STOPPED), Ok(()));
        let refused = ready_on(&b, conversation, Some(&carried), &STOPPED).unwrap_err();
        assert!(refused.contains("as new as the one carried"), "{refused}");
    }

    // A copy left open, or one that is not this conversation, is refused
    // on the card.
    let mut wal = b.database(ID).into_os_string();
    wal.push("-wal");
    std::fs::write(&wal, b"").unwrap();
    let refused = ready_on(&b, conversation, None, &STOPPED).unwrap_err();
    assert!(refused.contains("did not close"), "{refused}");
    std::fs::remove_file(&wal).unwrap();
    write_database(&b.database(ID), OTHER, 1, CONVERSATION_LAYOUT);
    let refused = ready_on(&b, conversation, None, &STOPPED).unwrap_err();
    assert!(refused.contains("gone its own way"), "{refused}");
}

#[test]
fn a_placing_waiting_to_be_undone_is_not_weighed_against_the_carried_copy() {
    let a = Machine::new("held-a");
    a.conversation(ID, 3, 2);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);
    let b = Machine::new("held-b");
    b.conversation(ID, 1, 1);
    let placed = place_on(&b, &carried, &a.project, &STOPPED).0.unwrap();
    let (account, state, vars) = b.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    assert!(ctx.receipt_path(&placed.conversation).unwrap().is_file());

    // The copy here is the one placed, as new as the carried one; placing
    // undoes it first, so it is not refused.
    assert_eq!(
        ready_on(&b, &carried.conversation, Some(&carried), &STOPPED),
        Ok(())
    );
    assert!(place_on(&b, &carried, &a.project, &STOPPED).0.is_ok());
}

#[test]
fn keeping_a_placing_removes_the_earlier_copies_it_kept_for_an_undo() {
    let a = Machine::new("keep-a");
    a.conversation(ID, 4, 3);
    a.index(ID, Some(&a.project));
    let carried = carried(&a, &a.project);
    let b = Machine::new("keep-b");
    b.conversation(ID, 2, 1);
    let (account, state, vars) = b.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    let receipt = |conversation: &Conversation| ctx.receipt_path(conversation).unwrap();
    let mut recorded = None;
    let placed = place(
        &ctx,
        &carried,
        &origin(&a.project),
        &target(&a.project),
        &mut |receipt| {
            recorded = Some(receipt.clone());
            Ok(())
        },
        &STOPPED,
    )
    .unwrap();
    assert_eq!(recorded.as_ref(), Some(&placed.receipt));
    let stage = b.cli().join(format!(".chord-place-{ID}"));
    assert!(stage.is_dir(), "the older copies are kept for an undo");
    assert!(receipt(&placed.conversation).is_file());

    Antigravity.keep(&ctx, &placed).unwrap();
    assert!(!stage.exists());
    assert!(!receipt(&placed.conversation).exists());
    assert_eq!(
        std::fs::read(b.database(ID)).unwrap(),
        carried.files[0].bytes
    );
    Antigravity.keep(&ctx, &placed).unwrap();
}

#[test]
fn a_database_without_a_readable_log_leaves_the_previous_conversation_for_a_move() {
    let a = Machine::new("logless");
    a.conversation(ID, 2, 2);
    write_database(&a.database(OTHER), OTHER, 0, CONVERSATION_LAYOUT);
    let (account, state, vars) = a.ctx();
    let ctx = CarryCtx {
        account_dir: &account,
        state_dir: state,
        vars,
    };
    assert!(matches!(
        Antigravity.conversation(&ctx, OTHER, &a.project),
        Err(Error::NotFound(_))
    ));
    assert!(Antigravity.conversation(&ctx, ID, &a.project).is_ok());
}
