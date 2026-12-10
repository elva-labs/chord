use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use super::*;
use crate::codex_carry::tests::{first, name, BASE, ID, OTHER, REVISION};
use crate::scratch::Scratch;

const DAY: &str = "sessions/2026/12/01";

/// The lines of a thread run in `/Users/a/repo`, with each kind of path
/// Codex restores and some it only shows, and text that names the folder.
fn lines(from: &str) -> String {
    let rest = [
        json!({"type": "event_msg", "payload": {"type": "thread_settings_applied", "thread_id": ID,
            "thread_settings": {"cwd": from, "runtime_workspace_roots": [from],
                "permission_profile": {"type": "managed", "file_system": {"type": "restricted", "entries": [
                    {"path": {"type": "special", "value": {"kind": "root"}}, "access": "read"},
                    {"path": {"type": "path", "path": format!("{from}/.git")}, "access": "read"}]}}}}}),
        json!({"type": "world_state", "payload": {"full": true, "state": {"environments": {"environments": {"local": {"cwd": from}}}}}}),
        json!({"type": "turn_context", "payload": {"turn_id": "t1", "cwd": from,
            "sandbox_policy": {"type": "workspace-write", "writable_roots": [format!("{from}/out")]},
            "file_system_sandbox_policy": {"kind": "restricted", "entries": [{"path": {"type": "path", "path": from}, "access": "write"}]},
            "permission_profile": {"type": "managed", "file_system": {"type": "restricted", "entries": [{"path": {"type": "path", "path": from}, "access": "write"}]}}}}),
        json!({"type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": from}]}}),
        json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "CommandExecution", "cwd": from, "aggregated_output": from}}}),
        json!({"type": "event_msg", "payload": {"type": "item_completed", "item": {"type": "ImageView", "path": format!("{from}/shot.png")}}}),
        json!({"type": "response_item", "payload": {"type": "local_shell_call", "action": {"type": "exec", "working_directory": format!("{from}/src")}}}),
    ];
    rest.iter().map(|line| format!("{line}\n")).collect()
}

fn leaf_text(from: &str) -> String {
    first(ID, from, None, "paginated") + &lines(from)
}

/// A rollout from machine a as it is once placed on machine b.
fn on_b(text: &str) -> String {
    String::from_utf8(rewrite(
        text.as_bytes(),
        &PathMap::new(&origin(), &target()),
    ))
    .unwrap()
}

/// Codex's index as the fake keeps it: a thread and the rollout it names.
fn indexed(root: &Path) -> Vec<(String, String)> {
    let Ok(db) = rusqlite::Connection::open(root.join("state_5.sqlite")) else {
        return Vec::new();
    };
    let Ok(mut rows) = db.prepare("SELECT id, rollout_path FROM threads ORDER BY id") else {
        return Vec::new();
    };
    rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Stands in for Codex's app-server: reading a thread enters its newest
/// rollout in the index, deleting it removes its rollouts and drops the
/// entry, or refuses as Codex does for a thread another forks from.
#[derive(Default)]
struct Fake {
    calls: Mutex<Vec<(String, String, Option<PathBuf>)>>,
    fail: bool,
    forked: bool,
    /// Deleting removes the thread's rollouts, then refuses.
    partly: bool,
    /// Deleting leaves a folder where the thread's first rollout was.
    blocks: bool,
    /// Codex cannot be started to delete.
    unavailable: bool,
}

impl Register for Fake {
    fn register(&self, ctx: &CarryCtx, thread: &str, folder: &Path) -> Result<(), Error> {
        self.calls
            .lock()
            .unwrap()
            .push(("read".into(), thread.into(), Some(folder.to_path_buf())));
        let found = rollouts_of(ctx.account_dir, &HashSet::from([thread])).unwrap();
        let newest = found
            .iter()
            .max_by(|a, b| {
                rollout_at(a)
                    .unwrap()
                    .order()
                    .cmp(&rollout_at(b).unwrap().order())
            })
            .unwrap();
        let db = rusqlite::Connection::open(ctx.account_dir.join("state_5.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS threads (id TEXT PRIMARY KEY, rollout_path TEXT)",
        )
        .unwrap();
        db.execute(
            "INSERT OR REPLACE INTO threads VALUES (?1, ?2)",
            [
                thread,
                &newest.join_under(ctx.account_dir).to_string_lossy(),
            ],
        )
        .unwrap();
        if self.fail {
            return Err(Error::Failed(
                "Codex did not take the conversation in".into(),
            ));
        }
        Ok(())
    }

    fn forget(&self, ctx: &CarryCtx, thread: &str) -> Result<(), Error> {
        if self.unavailable {
            return Err(Error::Unavailable("codex is not on your PATH".into()));
        }
        self.calls
            .lock()
            .unwrap()
            .push(("delete".into(), thread.into(), None));
        if self.forked {
            return Err(Error::Failed(format!(
                "Codex did not forget the conversation: cannot delete thread {thread}: forked history still references it"
            )));
        }
        let rollouts = rollouts_of(ctx.account_dir, &HashSet::from([thread])).unwrap();
        for path in &rollouts {
            std::fs::remove_file(path.join_under(ctx.account_dir)).unwrap();
        }
        if self.partly {
            return Err(Error::Failed(
                "Codex did not forget the conversation: database is locked".into(),
            ));
        }
        if self.blocks {
            std::fs::create_dir(rollouts[0].join_under(ctx.account_dir)).unwrap();
        }
        let db = rusqlite::Connection::open(ctx.account_dir.join("state_5.sqlite")).unwrap();
        db.execute("DELETE FROM threads WHERE id = ?1", [thread])
            .unwrap();
        Ok(())
    }
}

impl Fake {
    fn asked(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|(what, _, _)| what.clone())
            .collect()
    }
}

struct Machine {
    home: Scratch,
    state: Scratch,
    vars: HashMap<String, String>,
    codex: Fake,
}

impl Machine {
    fn new() -> Self {
        Self {
            home: Scratch::new("codex-place-home"),
            state: Scratch::new("codex-place-state"),
            vars: HashMap::new(),
            codex: Fake::default(),
        }
    }

    fn ctx(&self) -> CarryCtx<'_> {
        CarryCtx {
            account_dir: &self.home,
            state_dir: &self.state,
            vars: &self.vars,
        }
    }

    fn place_from(&self, carried: &Carried, from: &Origin, to: &Target) -> Result<Placed, Error> {
        let mut recorded = Vec::new();
        let placed = place(
            &self.ctx(),
            carried,
            from,
            to,
            &mut |r| {
                recorded.push(r.clone());
                Ok(())
            },
            &self.codex,
        );
        if let Ok(placed) = &placed {
            assert_eq!(recorded, std::slice::from_ref(&placed.receipt));
        }
        placed
    }

    fn place(&self, carried: &Carried) -> Result<Placed, Error> {
        self.place_from(carried, &origin(), &target())
    }

    fn unplace(&self, placed: &Placed) -> Result<(), Error> {
        unplace(&self.ctx(), &placed.receipt, &self.codex)
    }

    fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.home.join(relative)).unwrap()
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.home.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn rollouts(&self) -> Vec<RelativePath> {
        rollouts_of(&self.home, &HashSet::from([ID, BASE, OTHER])).unwrap()
    }

    fn journal(&self) -> bool {
        self.state
            .join("carry")
            .read_dir()
            .is_ok_and(|mut d| d.next().is_some())
    }

    fn stage(&self) -> PathBuf {
        self.home.join(format!(".chord-place-{ID}"))
    }
}

fn origin() -> Origin {
    Origin {
        project_root: "/Users/a/repo".into(),
        folder: "/Users/a/repo".into(),
        home: "/Users/a".into(),
        platform: Platform::Macos,
    }
}

fn target() -> Target {
    Target {
        project_root: "/work/repo".into(),
        folder: "/work/repo".into(),
        home: "/home/b".into(),
        platform: Platform::Linux,
        agreed: Vec::new(),
    }
}

fn file(path: &str, text: &str) -> CarriedFile {
    CarriedFile {
        path: RelativePath::new(path).unwrap(),
        bytes: text.into(),
    }
}

fn carried(files: Vec<CarriedFile>) -> Carried {
    Carried {
        conversation: conversation_of(ID).unwrap(),
        version: Version::new("0.174.0"),
        files,
    }
}

fn leaf_path() -> String {
    format!("{DAY}/{}", name(ID, "10-00-00", None))
}

fn one(text: &str) -> Carried {
    carried(vec![file(&leaf_path(), text)])
}

fn value(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
}

#[test]
fn a_new_thread_is_placed_with_its_paths_rewritten_registered_and_unplaced() {
    let machine = Machine::new();
    let text = leaf_text("/Users/a/repo");
    let placed = machine.place(&one(&text)).unwrap();
    assert_eq!(placed.session, ID);
    assert_eq!(placed.conversation, conversation_of(ID).unwrap());

    let here = machine.read(&leaf_path());
    // Only the paths changed: every other byte is as Codex wrote it.
    assert_eq!(here.replace("/work/repo", "/Users/a/repo"), text);
    let lines: Vec<Value> = here.lines().map(value).collect();
    assert_eq!(lines[0]["payload"]["cwd"], "/work/repo");
    assert_eq!(
        lines[0]["payload"]["runtime_workspace_roots"][0],
        "/work/repo"
    );
    assert_eq!(
        lines[0]["payload"]["base_instructions"]["text"],
        "You run in /Users/a/repo"
    );
    let settings = &lines[1]["payload"]["thread_settings"];
    assert_eq!(settings["cwd"], "/work/repo");
    assert_eq!(settings["runtime_workspace_roots"][0], "/work/repo");
    assert_eq!(
        settings["permission_profile"]["file_system"]["entries"][1]["path"]["path"],
        "/work/repo/.git"
    );
    // The world as the model last saw it stays, for Codex to compare.
    assert_eq!(
        lines[2]["payload"]["state"]["environments"]["environments"]["local"]["cwd"],
        "/Users/a/repo"
    );
    let turn = &lines[3]["payload"];
    assert_eq!(turn["cwd"], "/work/repo");
    assert_eq!(
        turn["sandbox_policy"]["writable_roots"][0],
        "/work/repo/out"
    );
    assert_eq!(
        turn["file_system_sandbox_policy"]["entries"][0]["path"]["path"],
        "/work/repo"
    );
    assert_eq!(
        turn["permission_profile"]["file_system"]["entries"][0]["path"]["path"],
        "/work/repo"
    );
    assert_eq!(lines[4]["payload"]["content"][0]["text"], "/Users/a/repo");
    assert_eq!(lines[5]["payload"]["item"]["cwd"], "/work/repo");
    assert_eq!(
        lines[5]["payload"]["item"]["aggregated_output"],
        "/Users/a/repo"
    );
    assert_eq!(lines[6]["payload"]["item"]["path"], "/work/repo/shot.png");
    assert_eq!(
        lines[7]["payload"]["action"]["working_directory"],
        "/work/repo/src"
    );

    // Codex was asked to read it in, in the folder it resumes in.
    assert_eq!(
        machine.codex.calls.lock().unwrap()[..],
        [(
            "read".to_string(),
            ID.to_string(),
            Some(PathBuf::from("/work/repo"))
        )]
    );
    assert_eq!(indexed(&machine.home).len(), 1);
    assert!(machine.journal());
    assert!(!machine.stage().exists());

    machine.unplace(&placed).unwrap();
    assert!(machine.rollouts().is_empty());
    assert!(indexed(&machine.home).is_empty());
    assert_eq!(machine.codex.asked(), ["read", "delete"]);
    assert!(!machine.journal());
    // Undoing again finds nothing to undo and asks Codex nothing.
    machine.unplace(&placed).unwrap();
    assert_eq!(machine.codex.asked(), ["read", "delete"]);
}

/// The rollout with its history starting after the first `lines` lines of
/// `base`, as Codex writes it.
fn based_on(text: &str, base: &str, lines: u64) -> String {
    let end = line_end(base.as_bytes(), lines).unwrap();
    let first = line_end(text.as_bytes(), 1).unwrap() as usize;
    let mut line = text.as_bytes()[..first].to_vec();
    for (key, number) in [("end_ordinal_exclusive", lines), ("end_byte_offset", end)] {
        line = carry_files::set_at(
            &line,
            &["payload", "history_base", key],
            &number.to_string(),
        )
        .unwrap();
    }
    String::from_utf8(line).unwrap() + &text[first..]
}

/// Where a rollout's history says it ends in its base, and after how many
/// lines.
fn base_end(text: &str) -> (u64, u64) {
    let base = &value(text.lines().next().unwrap())["payload"]["history_base"];
    (
        base["end_ordinal_exclusive"].as_u64().unwrap(),
        base["end_byte_offset"].as_u64().unwrap(),
    )
}

#[test]
fn every_rollout_is_rewritten_and_each_history_ends_where_its_base_now_does() {
    let machine = Machine::new();
    let leaf = format!("{DAY}/{}", name(ID, "11-00-00", Some(REVISION)));
    let earlier = format!("{DAY}/{}", name(ID, "10-00-00", None));
    let base = format!("archived_sessions/{}", name(BASE, "09-00-00", None));
    let base_text = first(BASE, "/Users/a/repo", None, "paginated") + &lines("/Users/a/repo");
    let earlier_text = based_on(
        &(first(ID, "/Users/a/repo", Some(BASE), "paginated") + &lines("/Users/a/repo")),
        &base_text,
        3,
    );
    let leaf_text = based_on(
        &(first(ID, "/Users/a/repo", Some(ID), "paginated") + &lines("/Users/a/repo")),
        &earlier_text,
        4,
    );
    let placed = machine
        .place(&carried(vec![
            file(&earlier, &earlier_text),
            file(&base, &base_text),
            file(&leaf, &leaf_text),
        ]))
        .unwrap();
    // An archived rollout stays archived.
    let base_here = machine.read(&base);
    assert_eq!(base_here, on_b(&base_text));
    assert!(!machine
        .home
        .join(DAY)
        .join(name(BASE, "09-00-00", None))
        .exists());
    // Each history now ends at the same line of its base, at the byte that
    // line ends at here.
    let earlier_here = machine.read(&earlier);
    let leaf_here = machine.read(&leaf);
    assert!(earlier_here.contains("\"cwd\":\"/work/repo\""));
    assert!(leaf_here.contains("\"cwd\":\"/work/repo\""));
    assert_eq!(
        base_end(&earlier_here),
        (3, line_end(base_here.as_bytes(), 3).unwrap())
    );
    assert_eq!(
        base_end(&leaf_here),
        (4, line_end(earlier_here.as_bytes(), 4).unwrap())
    );
    assert_ne!(base_end(&leaf_here), base_end(&leaf_text));
    // Only the paths and those bytes changed.
    let unsettled = |text: &str| {
        let keys = ["payload", "history_base", "end_byte_offset"];
        String::from_utf8(carry_files::set_at(text.as_bytes(), &keys, "0").unwrap()).unwrap()
    };
    assert_eq!(
        unsettled(&earlier_here).replace("/work/repo", "/Users/a/repo"),
        unsettled(&earlier_text)
    );
    // The newest rollout went in last, and is the one Codex indexed.
    assert_eq!(
        indexed(&machine.home)[0].1,
        RelativePath::new(&leaf)
            .unwrap()
            .join_under(&machine.home)
            .to_string_lossy()
    );
    let receipt = carry_files::checked::<Codex>(&placed.receipt).unwrap();
    assert_eq!(receipt.files.last().unwrap().path().as_str(), leaf);
    machine.unplace(&placed).unwrap();
    assert!(machine.rollouts().is_empty());
}

#[test]
fn an_archived_newest_rollout_goes_where_codex_resumes_threads_from() {
    let machine = Machine::new();
    let text = leaf_text("/Users/a/repo");
    let archived = format!("archived_sessions/{}", name(ID, "10-00-00", None));
    machine
        .place(&carried(vec![file(&archived, &text)]))
        .unwrap();
    assert_eq!(machine.read(&leaf_path()), on_b(&text));
    assert!(!machine.home.join(&archived).exists());
}

#[test]
fn a_history_that_does_not_line_up_with_its_base_is_refused_before_writing() {
    let machine = Machine::new();
    let earlier = format!("{DAY}/{}", name(ID, "10-00-00", None));
    let leaf = format!("{DAY}/{}", name(ID, "11-00-00", Some(REVISION)));
    let earlier_text = leaf_text("/Users/a/repo");
    let aligned = based_on(
        &(first(ID, "/Users/a/repo", Some(ID), "paginated") + &lines("/Users/a/repo")),
        &earlier_text,
        4,
    );
    let (_, end) = base_end(&aligned);
    for wrong in [end - 1, end + 1] {
        let leaf_text = String::from_utf8(
            carry_files::set_at(
                aligned.as_bytes(),
                &["payload", "history_base", "end_byte_offset"],
                &wrong.to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        let refused = machine
            .place(&carried(vec![
                file(&earlier, &earlier_text),
                file(&leaf, &leaf_text),
            ]))
            .unwrap_err();
        assert!(matches!(refused, Error::Incompatible(_)), "{refused}");
    }
    assert!(!machine.home.join("sessions").exists());
    assert!(machine.codex.asked().is_empty());
}

#[test]
fn carried_there_and_back_it_extends_the_rollout_it_came_from() {
    // Machine a placed nothing: its rollout is its own. The conversation
    // went to b, ran a turn there and came back.
    let machine = Machine::new();
    let prefix = leaf_text("/Users/a/repo");
    machine.write(&leaf_path(), &prefix);
    machine
        .codex
        .register(&machine.ctx(), ID, Path::new("/Users/a/repo"))
        .unwrap();
    let there =
        on_b(&prefix) + "{\"type\":\"turn_context\",\"payload\":{\"cwd\":\"/work/repo\"}}\n";
    let back = Origin {
        project_root: "/work/repo".into(),
        folder: "/work/repo".into(),
        home: "/home/b".into(),
        platform: Platform::Linux,
    };
    let home = Target {
        project_root: "/Users/a/repo".into(),
        folder: "/Users/a/repo".into(),
        home: "/Users/a".into(),
        platform: Platform::Macos,
        agreed: Vec::new(),
    };
    let placed = machine.place_from(&one(&there), &back, &home).unwrap();
    assert_eq!(
        machine.read(&leaf_path()),
        prefix.clone() + "{\"type\":\"turn_context\",\"payload\":{\"cwd\":\"/Users/a/repo\"}}\n"
    );
    assert!(matches!(
        carry_files::checked::<Codex>(&placed.receipt)
            .unwrap()
            .files[..],
        [Change::Appended { .. }]
    ));
    // Undone, the tail goes and the thread, which was here before, stays
    // known to Codex.
    machine.unplace(&placed).unwrap();
    assert_eq!(machine.read(&leaf_path()), prefix);
    assert_eq!(indexed(&machine.home).len(), 1);
    assert_eq!(machine.codex.asked(), ["read", "read"]);
}

#[test]
fn a_thread_forked_after_a_move_is_carried_back_over_the_rollout_it_forked_from() {
    // Thread T ran on a and was placed on b, which forked it into F; F now
    // comes back to a, where T is as a wrote it and Codex knows it.
    let machine = Machine::new();
    let t = leaf_text("/Users/a/repo");
    machine.write(&leaf_path(), &t);
    machine
        .codex
        .register(&machine.ctx(), ID, Path::new("/Users/a/repo"))
        .unwrap();
    let t_on_b = on_b(&t);
    let fork = format!("{DAY}/{}", name(OTHER, "11-00-00", None));
    let fork_on_b = based_on(
        &(first(OTHER, "/work/repo", Some(ID), "paginated") + &lines("/work/repo")),
        &t_on_b,
        4,
    );
    let back = Origin {
        project_root: "/work/repo".into(),
        folder: "/work/repo".into(),
        home: "/home/b".into(),
        platform: Platform::Linux,
    };
    let home = Target {
        project_root: "/Users/a/repo".into(),
        folder: "/Users/a/repo".into(),
        home: "/Users/a".into(),
        platform: Platform::Macos,
        agreed: Vec::new(),
    };
    let carried = Carried {
        conversation: conversation_of(OTHER).unwrap(),
        version: Version::new("0.174.0"),
        files: vec![file(&leaf_path(), &t_on_b), file(&fork, &fork_on_b)],
    };
    let placed = machine.place_from(&carried, &back, &home).unwrap();
    assert_eq!(machine.read(&leaf_path()), t);
    let fork_here = machine.read(&fork);
    assert!(fork_here.contains("\"cwd\":\"/Users/a/repo\""));
    assert_eq!(
        base_end(&fork_here),
        (4, line_end(t.as_bytes(), 4).unwrap())
    );
    assert_ne!(base_end(&fork_here), base_end(&fork_on_b));
    // Undone, F goes and T stays as it was.
    machine.unplace(&placed).unwrap();
    assert_eq!(machine.read(&leaf_path()), t);
    assert!(!machine.home.join(&fork).exists());
}

/// A revision of the thread made by a second take-back.
const SECOND: &str = "019a3333-4444-7555-8666-777788889999";

/// Thread T with a message taken back twice, as machine a wrote it: the
/// first revision starts from 4 lines of T, the second from 6 lines of the
/// first, and the second is the one Codex resumes.
fn taken_back_twice() -> [(String, String); 3] {
    let t = leaf_text("/Users/a/repo");
    let r1 = based_on(
        &(first(ID, "/Users/a/repo", Some(ID), "paginated") + &lines("/Users/a/repo")),
        &t,
        4,
    );
    let r2 = based_on(
        &(first(ID, "/Users/a/repo", Some(ID), "paginated") + &lines("/Users/a/repo")),
        &r1,
        6,
    );
    [
        (leaf_path(), t),
        (
            format!("{DAY}/{}", name(ID, "11-00-00", Some(REVISION))),
            r1,
        ),
        (format!("{DAY}/{}", name(ID, "12-00-00", Some(SECOND))), r2),
    ]
}

fn carried_all(rollouts: &[(String, String)]) -> Carried {
    carried(
        rollouts
            .iter()
            .map(|(path, text)| file(path, text))
            .collect(),
    )
}

#[test]
fn a_thread_taken_back_twice_is_placed_with_each_history_on_the_revision_it_matches() {
    let machine = Machine::new();
    let [(t, _), (r1, _), (r2, _)] = taken_back_twice();
    machine.place(&carried_all(&taken_back_twice())).unwrap();
    let (t_here, r1_here, r2_here) = (machine.read(&t), machine.read(&r1), machine.read(&r2));
    assert!(r2_here.contains("\"cwd\":\"/work/repo\""));
    assert_eq!(
        base_end(&r1_here),
        (4, line_end(t_here.as_bytes(), 4).unwrap())
    );
    assert_eq!(
        base_end(&r2_here),
        (6, line_end(r1_here.as_bytes(), 6).unwrap())
    );
    assert_eq!(
        indexed(&machine.home)[0].1,
        RelativePath::new(&r2)
            .unwrap()
            .join_under(&machine.home)
            .to_string_lossy()
    );
}

#[test]
fn a_thread_taken_back_twice_comes_back_over_the_copy_it_left() {
    // Machine a wrote T and both revisions, and Codex there resumes the
    // second. The thread went to b, ran a turn there and comes back.
    let a = Machine::new();
    let rollouts = taken_back_twice();
    for (path, text) in &rollouts {
        a.write(path, text);
    }
    a.codex
        .register(&a.ctx(), ID, Path::new("/Users/a/repo"))
        .unwrap();
    let b = Machine::new();
    b.place(&carried_all(&rollouts)).unwrap();
    let mut there: Vec<(String, String)> = rollouts
        .iter()
        .map(|(path, _)| (path.clone(), b.read(path)))
        .collect();
    there[2].1 += &turn("/work/repo");
    let back = Origin {
        project_root: "/work/repo".into(),
        folder: "/work/repo".into(),
        home: "/home/b".into(),
        platform: Platform::Linux,
    };
    let home = Target {
        project_root: "/Users/a/repo".into(),
        folder: "/Users/a/repo".into(),
        home: "/Users/a".into(),
        platform: Platform::Macos,
        agreed: Vec::new(),
    };
    let placed = a.place_from(&carried_all(&there), &back, &home).unwrap();
    // T and the first revision are as a wrote them; the second gains b's
    // turn.
    assert_eq!(a.read(&rollouts[0].0), rollouts[0].1);
    assert_eq!(a.read(&rollouts[1].0), rollouts[1].1);
    assert_eq!(
        a.read(&rollouts[2].0),
        rollouts[2].1.clone() + &turn("/Users/a/repo")
    );
    a.unplace(&placed).unwrap();
    assert_eq!(a.read(&rollouts[2].0), rollouts[2].1);
    assert_eq!(indexed(&a.home).len(), 1);
}

/// Machine a's copy of a thread that went to b, ran a turn there and had a
/// message taken back there, and the conversation as it comes back from b:
/// T with b's turn, and the revision b resumes.
struct TakenBack {
    a: Machine,
    t: String,
    revision: String,
    carried: Carried,
}

fn taken_back_on_b() -> TakenBack {
    let a = Machine::new();
    let t = leaf_text("/Users/a/repo");
    a.write(&leaf_path(), &t);
    a.codex
        .register(&a.ctx(), ID, Path::new("/Users/a/repo"))
        .unwrap();
    let t_on_b = on_b(&t) + &turn("/work/repo");
    let revision = format!("{DAY}/{}", name(ID, "11-00-00", Some(REVISION)));
    let revision_on_b = based_on(
        &(first(ID, "/work/repo", Some(ID), "paginated") + &lines("/work/repo")),
        &t_on_b,
        4,
    );
    let carried = carried(vec![
        file(&leaf_path(), &t_on_b),
        file(&revision, &revision_on_b),
    ]);
    TakenBack {
        a,
        t,
        revision,
        carried,
    }
}

fn turn(folder: &str) -> String {
    format!("{{\"type\":\"turn_context\",\"payload\":{{\"cwd\":\"{folder}\"}}}}\n")
}

fn back() -> Origin {
    Origin {
        project_root: "/work/repo".into(),
        folder: "/work/repo".into(),
        home: "/home/b".into(),
        platform: Platform::Linux,
    }
}

fn home() -> Target {
    Target {
        project_root: "/Users/a/repo".into(),
        folder: "/Users/a/repo".into(),
        home: "/Users/a".into(),
        platform: Platform::Macos,
        agreed: Vec::new(),
    }
}

/// Machine a as the place a conversation comes back to, once the user went
/// on past `cost`.
fn agreed(cost: &str) -> Target {
    Target {
        agreed: vec![cost.into()],
        ..home()
    }
}

impl Machine {
    /// The rollout Codex's index names for the thread, under the home.
    fn indexed_at(&self) -> String {
        let rows = indexed(&self.home);
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows[0].1.clone()
    }

    fn at(&self, relative: &str) -> String {
        RelativePath::new(relative)
            .unwrap()
            .join_under(&self.home)
            .to_string_lossy()
            .to_string()
    }
}

#[test]
fn a_thread_taken_back_on_the_other_machine_costs_its_copy_here() {
    let TakenBack { a, carried, .. } = taken_back_on_b();
    assert_eq!(costs(&a.ctx(), &carried), CanPlace::Warn(LET_GO.into()));
    assert!(LET_GO.contains("name, pins and logs"), "{LET_GO}");
    // Nothing is deleted or read in to say so.
    assert_eq!(a.codex.asked(), ["read"]);

    // A thread carried back with no take-back, one Codex here does not
    // know, and one new here cost nothing.
    let t = leaf_text("/Users/a/repo");
    assert_eq!(
        costs(&a.ctx(), &carried_all(&[(leaf_path(), on_b(&t))])),
        CanPlace::Yes
    );
    let fresh = Machine::new();
    assert_eq!(costs(&fresh.ctx(), &carried), CanPlace::Yes);
    fresh.write(&leaf_path(), &t);
    assert_eq!(costs(&fresh.ctx(), &carried), CanPlace::Yes);
}

#[test]
fn a_thread_taken_back_on_the_other_machine_is_let_go_of_and_taken_in_afresh() {
    let TakenBack {
        a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    let placed = a.place_from(&carried, &back(), &agreed(LET_GO)).unwrap();
    // Codex deleted the thread and read it again from the revision; T is
    // a's own with b's turn after it.
    assert_eq!(a.codex.asked(), ["read", "delete", "read"]);
    assert_eq!(a.read(&leaf_path()), t.clone() + &turn("/Users/a/repo"));
    assert!(a.read(&revision).contains("\"cwd\":\"/Users/a/repo\""));
    assert_eq!(a.indexed_at(), a.at(&revision));

    // Undone, T is as a left it and Codex resumes it from there again.
    a.unplace(&placed).unwrap();
    assert_eq!(a.read(&leaf_path()), t);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
    assert_eq!(
        a.codex.asked(),
        ["read", "delete", "read", "delete", "read"]
    );
    assert!(!a.journal());
}

#[test]
fn a_thread_codex_here_will_not_let_go_of_is_left_as_it_was() {
    let TakenBack {
        mut a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    a.codex.forked = true;
    let refused = a
        .place_from(&carried, &back(), &agreed(LET_GO))
        .unwrap_err();
    assert!(refused.to_string().contains("forks from it"), "{refused}");
    assert_eq!(a.read(&leaf_path()), t);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
    assert!(!a.journal());
}

#[test]
fn a_thread_let_go_of_that_codex_would_not_take_in_is_put_back() {
    let TakenBack {
        mut a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    a.codex.fail = true;
    let refused = a
        .place_from(&carried, &back(), &agreed(LET_GO))
        .unwrap_err();
    assert!(refused.to_string().contains("did not take"), "{refused}");
    assert_eq!(a.read(&leaf_path()), t);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
    assert!(!a.journal());
    assert!(!a.stage().exists());
}

#[test]
fn a_thread_whose_copy_here_differs_is_refused_before_it_is_let_go_of() {
    let TakenBack {
        a,
        revision,
        carried,
        ..
    } = taken_back_on_b();
    let mut grown = a.read(&leaf_path());
    grown.push_str("{}\n");
    a.write(&leaf_path(), &grown);
    let refused = a
        .place_from(&carried, &back(), &agreed(LET_GO))
        .unwrap_err();
    assert!(matches!(refused, Error::Conflict(_)), "{refused}");
    assert_eq!(a.read(&leaf_path()), grown);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.codex.asked(), ["read"]);
}

#[test]
fn a_thread_taken_back_is_not_let_go_of_without_its_cost_agreed() {
    // The card read no cost, or another one, before Codex here came to
    // index the thread in a rollout the carried conversation replaces.
    let TakenBack {
        a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    for to in [home(), agreed(STALE)] {
        let refused = a.place_from(&carried, &back(), &to).unwrap_err();
        assert!(matches!(refused, Error::Conflict(_)), "{refused}");
        assert!(refused.to_string().contains("not as the card read it"));
    }
    assert_eq!(a.codex.asked(), ["read"]);
    assert_eq!(a.read(&leaf_path()), t);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
    assert!(!a.journal());
}

#[test]
fn rollouts_codex_removed_before_refusing_to_let_go_are_written_back() {
    let TakenBack {
        mut a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    a.codex.partly = true;
    let refused = a
        .place_from(&carried, &back(), &agreed(LET_GO))
        .unwrap_err();
    assert!(
        refused.to_string().contains("database is locked"),
        "{refused}"
    );
    assert_eq!(a.read(&leaf_path()), t);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
    assert_eq!(a.codex.asked(), ["read", "delete"]);
    assert!(!a.journal());
}

#[test]
fn rollouts_that_cannot_be_written_back_after_a_let_go_are_said_so() {
    let TakenBack { mut a, carried, .. } = taken_back_on_b();
    a.codex.blocks = true;
    let refused = a
        .place_from(&carried, &back(), &agreed(LET_GO))
        .unwrap_err();
    assert!(
        refused.to_string().contains("could not write it back"),
        "{refused}"
    );
    assert_eq!(a.codex.asked(), ["read", "delete"]);
    assert!(!a.journal());
}

#[test]
fn a_placing_that_fails_after_a_let_go_before_codex_read_has_codex_read_the_copy_here() {
    let TakenBack {
        a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    let refused = place(
        &a.ctx(),
        &carried,
        &back(),
        &agreed(LET_GO),
        &mut |_| Err(Error::Io("disk full".into())),
        &a.codex,
    );
    assert!(refused.is_err());
    assert_eq!(a.codex.asked(), ["read", "delete", "read"]);
    assert_eq!(a.read(&leaf_path()), t);
    assert!(!a.home.join(&revision).exists());
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
    assert!(!a.journal());
}

#[test]
fn an_undo_whose_let_go_failed_is_settled_by_the_next_undo() {
    let TakenBack {
        mut a,
        t,
        revision,
        carried,
    } = taken_back_on_b();
    let placed = a.place_from(&carried, &back(), &agreed(LET_GO)).unwrap();
    a.codex.unavailable = true;
    assert!(matches!(a.unplace(&placed), Err(Error::Unavailable(_))));
    // The placing's files are gone and Codex's index still names the
    // revision.
    assert!(!a.journal());
    assert_eq!(a.read(&leaf_path()), t);
    assert_eq!(a.indexed_at(), a.at(&revision));

    a.codex.unavailable = false;
    a.unplace(&placed).unwrap();
    assert_eq!(a.read(&leaf_path()), t);
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
}

#[test]
fn an_index_naming_a_gone_rollout_beside_others_of_the_thread_is_read_again() {
    // An undone placing over a thread let go of, whose last read failed,
    // left Codex's index naming the revision it removed.
    let TakenBack { a, t, .. } = taken_back_on_b();
    let db = rusqlite::Connection::open(a.home.join("state_5.sqlite")).unwrap();
    db.execute(
        "UPDATE threads SET rollout_path = '/gone/rollout.jsonl' WHERE id = ?1",
        [ID],
    )
    .unwrap();
    drop(db);
    let carried = carried_all(&[(leaf_path(), on_b(&t) + &turn("/work/repo"))]);
    assert_eq!(costs(&a.ctx(), &carried), CanPlace::Warn(STALE.into()));
    assert!(!STALE.contains("taken back"), "{STALE}");
    a.place_from(&carried, &back(), &agreed(STALE)).unwrap();
    assert_eq!(a.codex.asked(), ["read", "delete", "read"]);
    assert_eq!(a.read(&leaf_path()), t + &turn("/Users/a/repo"));
    assert_eq!(a.indexed_at(), a.at(&leaf_path()));
}

#[test]
fn an_index_naming_a_gone_rollout_is_not_let_go_of_when_the_copy_here_has_more() {
    let TakenBack { a, t, .. } = taken_back_on_b();
    let db = rusqlite::Connection::open(a.home.join("state_5.sqlite")).unwrap();
    db.execute(
        "UPDATE threads SET rollout_path = '/gone/rollout.jsonl' WHERE id = ?1",
        [ID],
    )
    .unwrap();
    drop(db);
    let own = format!("{DAY}/{}", name(ID, "12-00-00", Some(REVISION)));
    a.write(&own, &first(ID, "/Users/a/repo", Some(ID), "paginated"));
    let carried = carried_all(&[(leaf_path(), on_b(&t) + &turn("/work/repo"))]);
    let refused = a.place_from(&carried, &back(), &agreed(STALE)).unwrap_err();
    assert!(refused.to_string().contains("lacks"), "{refused}");
    assert_eq!(a.codex.asked(), ["read"]);
    assert_eq!(a.read(&leaf_path()), t);
    assert!(a.home.join(&own).exists());
}

#[test]
fn an_equal_newer_or_diverged_copy_here_is_refused_untouched() {
    let machine = Machine::new();
    let text = leaf_text("/Users/a/repo");
    let here = on_b(&text);
    machine.write(&leaf_path(), &here);
    assert!(matches!(
        machine.place(&one(&text)),
        Err(Error::Conflict(_))
    ));
    machine.write(&leaf_path(), &(here.clone() + "{}\n"));
    assert!(matches!(
        machine.place(&one(&text)),
        Err(Error::Conflict(_))
    ));
    machine.write(&leaf_path(), &here.replace("input_text", "other_text"));
    assert!(matches!(
        machine.place(&one(&text)),
        Err(Error::Conflict(_))
    ));
    assert!(machine.codex.asked().is_empty());
    assert!(!machine.journal());
}

#[test]
fn a_part_here_it_lacks_an_archived_part_or_an_index_naming_another_file_is_refused() {
    let text = leaf_text("/Users/a/repo");
    // A revision of the thread made here.
    let machine = Machine::new();
    let revision = format!("{DAY}/{}", name(ID, "12-00-00", Some(REVISION)));
    machine.write(&revision, &first(ID, "/work/repo", Some(ID), "paginated"));
    let refused = machine.place(&one(&text)).unwrap_err();
    assert!(refused.to_string().contains("lacks"), "{refused}");
    assert!(!machine.home.join(leaf_path()).exists());

    // The same rollout archived here.
    let machine = Machine::new();
    machine.write(
        &format!("archived_sessions/{}", name(ID, "10-00-00", None)),
        &text,
    );
    let refused = machine.place(&one(&text)).unwrap_err();
    assert!(refused.to_string().contains("archived"), "{refused}");

    // The rollout a fork starts from, archived on the machine it comes from.
    let machine = Machine::new();
    machine.write(&leaf_path(), &text);
    let fork = format!("{DAY}/{}", name(OTHER, "11-00-00", None));
    let fork_text = based_on(
        &(first(OTHER, "/Users/a/repo", Some(ID), "paginated") + &lines("/Users/a/repo")),
        &text,
        4,
    );
    let refused = machine
        .place(&Carried {
            conversation: conversation_of(OTHER).unwrap(),
            version: Version::new("0.174.0"),
            files: vec![
                file(
                    &format!("archived_sessions/{}", name(ID, "10-00-00", None)),
                    &text,
                ),
                file(&fork, &fork_text),
            ],
        })
        .unwrap_err();
    assert!(
        refused.to_string().contains("Unarchive it in Codex there"),
        "{refused}"
    );
    assert!(!machine.home.join(&fork).exists());

    // Codex's index keeps the thread in another file that is here.
    let machine = Machine::new();
    let elsewhere = machine.home.join("kept.jsonl");
    std::fs::write(&elsewhere, &text).unwrap();
    let db = rusqlite::Connection::open(machine.home.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads (id TEXT, rollout_path TEXT)")
        .unwrap();
    db.execute(
        "INSERT INTO threads VALUES (?1, ?2)",
        [ID, &elsewhere.to_string_lossy()],
    )
    .unwrap();
    drop(db);
    let refused = machine.place(&one(&text)).unwrap_err();
    assert!(refused.to_string().contains("another file"), "{refused}");
    assert!(machine.rollouts().is_empty());
    assert!(machine.codex.asked().is_empty());
}

#[test]
fn an_index_naming_a_file_that_is_gone_is_forgotten_before_placing() {
    // A placing undone after Codex indexed it, whose forgetting failed, left
    // the row and no journal.
    let machine = Machine::new();
    let db = rusqlite::Connection::open(machine.home.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT)")
        .unwrap();
    db.execute(
        "INSERT INTO threads VALUES (?1, '/gone/rollout.jsonl')",
        [ID],
    )
    .unwrap();
    drop(db);
    machine.place(&one(&leaf_text("/Users/a/repo"))).unwrap();
    assert_eq!(machine.codex.asked(), ["delete", "read"]);
    assert_eq!(
        indexed(&machine.home)[0].1,
        RelativePath::new(leaf_path())
            .unwrap()
            .join_under(&machine.home)
            .to_string_lossy()
    );
}

#[test]
fn a_history_codex_does_not_know_or_that_did_not_all_come_is_refused_before_writing() {
    let machine = Machine::new();
    let unknown = first(ID, "/Users/a/repo", None, "segmented");
    assert!(matches!(
        machine.place(&one(&unknown)),
        Err(Error::Incompatible(_))
    ));
    let forked = first(ID, "/Users/a/repo", Some(BASE), "paginated");
    assert!(matches!(
        machine.place(&one(&forked)),
        Err(Error::Incompatible(_))
    ));
    assert!(matches!(
        machine.place(&one("not a rollout\n")),
        Err(Error::Incompatible(_))
    ));
    assert!(!machine.home.join("sessions").exists());
    assert!(!machine.journal());
}

#[test]
fn paths_and_threads_that_are_not_the_conversation_s_are_refused() {
    let machine = Machine::new();
    let text = leaf_text("/Users/a/repo");
    for files in [
        vec![file(&leaf_path(), &text), file("auth.json", "{}")],
        vec![file(&leaf_path(), &text), file("state_5.sqlite", "")],
        vec![
            file(&leaf_path(), &text),
            file(
                &format!("{DAY}/{}", name(OTHER, "10-00-00", None)),
                &first(OTHER, "/Users/a/repo", None, "legacy"),
            ),
        ],
        // A rollout under another date's folder.
        vec![file(
            &format!("sessions/2026/11/30/{}", name(ID, "10-00-00", None)),
            &text,
        )],
        // A rollout named for the thread that says it is another.
        vec![file(&leaf_path(), &first(OTHER, "/a", None, "legacy"))],
        // The same rollout archived and not.
        vec![
            file(&leaf_path(), &text),
            file(
                &format!("archived_sessions/{}", name(ID, "10-00-00", None)),
                &text,
            ),
        ],
        // No rollout of the thread.
        vec![file(
            &format!("{DAY}/{}", name(BASE, "10-00-00", None)),
            &first(BASE, "/a", None, "legacy"),
        )],
    ] {
        assert!(machine.place(&carried(files)).is_err());
    }
    assert!(!machine.home.join("sessions").exists());
    assert!(machine.codex.asked().is_empty());
    let forged = Receipt::new(
        1,
        json!({
            "conversation": {"version": 1, "data": {"id": ID}},
            "files": [{"kind": "created", "path": "auth.json", "size": 1, "sha256": "0".repeat(64)}],
        }),
    );
    assert!(unplace(&machine.ctx(), &forged, &machine.codex).is_err());
}

#[test]
fn a_thread_codex_would_not_take_in_is_undone_whole() {
    let mut machine = Machine::new();
    machine.codex.fail = true;
    let refused = machine
        .place(&one(&leaf_text("/Users/a/repo")))
        .unwrap_err();
    assert!(refused.to_string().contains("did not take"), "{refused}");
    assert!(machine.rollouts().is_empty());
    assert!(indexed(&machine.home).is_empty());
    assert_eq!(machine.codex.asked(), ["read", "delete"]);
    assert!(!machine.journal());
    assert!(!machine.stage().exists());
}

#[test]
fn a_failed_record_leaves_nothing_behind() {
    let machine = Machine::new();
    let refused = place(
        &machine.ctx(),
        &one(&leaf_text("/Users/a/repo")),
        &origin(),
        &target(),
        &mut |_| Err(Error::Io("disk full".into())),
        &machine.codex,
    );
    assert!(refused.is_err());
    assert!(machine.rollouts().is_empty());
    assert!(!machine.journal());
    assert!(!machine.stage().exists());
    assert!(machine.codex.asked().is_empty());
}

#[test]
fn a_placing_undone_on_the_next_try_has_codex_forget_the_thread_it_brought() {
    // A placing whose session never started is undone by the next one,
    // which then brings the thread in another rollout.
    let machine = Machine::new();
    machine.place(&one(&leaf_text("/Users/a/repo"))).unwrap();
    let later = format!("{DAY}/{}", name(ID, "12-00-00", None));
    machine
        .place(&carried(vec![file(&later, &leaf_text("/Users/a/repo"))]))
        .unwrap();
    assert!(!machine.home.join(leaf_path()).exists());
    assert_eq!(machine.codex.asked(), ["read", "delete", "read"]);
    assert_eq!(
        indexed(&machine.home)[0].1,
        RelativePath::new(&later)
            .unwrap()
            .join_under(&machine.home)
            .to_string_lossy()
    );
}

#[test]
fn a_resumed_thread_is_never_unplaced_or_forgotten() {
    let machine = Machine::new();
    let placed = machine.place(&one(&leaf_text("/Users/a/repo"))).unwrap();
    machine.ctx().discard_receipt(&placed).unwrap();
    machine.unplace(&placed).unwrap();
    assert_eq!(machine.rollouts().len(), 1);
    assert_eq!(indexed(&machine.home).len(), 1);
    assert_eq!(machine.codex.asked(), ["read"]);
}

#[test]
fn a_rollout_that_moved_on_since_placing_is_left_and_stays_known() {
    let machine = Machine::new();
    let placed = machine.place(&one(&leaf_text("/Users/a/repo"))).unwrap();
    let mut grown = machine.read(&leaf_path());
    grown.push_str("{}\n");
    machine.write(&leaf_path(), &grown);
    assert!(matches!(machine.unplace(&placed), Err(Error::Conflict(_))));
    assert_eq!(machine.read(&leaf_path()), grown);
    assert_eq!(indexed(&machine.home).len(), 1);
    assert_eq!(machine.codex.asked(), ["read"]);
}

#[test]
fn windows_paths_are_rewritten_with_this_machine_s_separators() {
    let machine = Machine::new();
    let from = Origin {
        project_root: r"C:\Users\a\repo".into(),
        folder: r"C:\Users\a\repo".into(),
        home: r"C:\Users\a".into(),
        platform: Platform::Windows,
    };
    let text = leaf_text(r"C:\Users\a\repo");
    machine.place_from(&one(&text), &from, &target()).unwrap();
    let lines: Vec<Value> = machine.read(&leaf_path()).lines().map(value).collect();
    assert_eq!(lines[0]["payload"]["cwd"], "/work/repo");
    assert_eq!(
        lines[1]["payload"]["thread_settings"]["permission_profile"]["file_system"]["entries"][1]
            ["path"]["path"],
        "/work/repo/.git"
    );
    assert_eq!(
        lines[7]["payload"]["action"]["working_directory"],
        "/work/repo/src"
    );

    // And the other way, onto Windows.
    let machine = Machine::new();
    let onto = Target {
        project_root: PathBuf::from(r"D:\work\repo"),
        folder: PathBuf::from(r"D:\work\repo"),
        home: PathBuf::from(r"D:\Users\b"),
        platform: Platform::Windows,
        agreed: Vec::new(),
    };
    machine
        .place_from(&one(&leaf_text("/Users/a/repo")), &origin(), &onto)
        .unwrap();
    let lines: Vec<Value> = machine.read(&leaf_path()).lines().map(value).collect();
    assert_eq!(lines[0]["payload"]["cwd"], r"D:\work\repo");
    assert_eq!(
        lines[3]["payload"]["sandbox_policy"]["writable_roots"][0],
        r"D:\work\repo\out"
    );
}

#[test]
fn a_workspace_root_with_no_place_on_another_platform_is_refused_naming_it() {
    let machine = Machine::new();
    let from = Origin {
        project_root: r"C:\Users\a\repo".into(),
        folder: r"C:\Users\a\repo".into(),
        home: r"C:\Users\a".into(),
        platform: Platform::Windows,
    };
    let text = leaf_text(r"C:\Users\a\repo");
    let first_line = text.lines().next().unwrap();
    let mut meta = value(first_line);
    meta["payload"]["runtime_workspace_roots"] = json!([r"C:\Users\a\repo", r"D:\shared\lib"]);
    let with_root = text.replacen(first_line, &meta.to_string(), 1);
    let macos = Target {
        platform: Platform::Macos,
        ..target()
    };
    let refused = machine
        .place_from(&one(&with_root), &from, &macos)
        .unwrap_err();
    assert!(matches!(refused, Error::Incompatible(_)), "{refused}");
    assert!(refused.to_string().contains(r"D:\shared\lib"), "{refused}");
    assert!(!machine.home.join("sessions").exists());

    // The same root in the settings Codex last applied is refused too.
    let mut settings = value(text.lines().nth(1).unwrap());
    settings["payload"]["thread_settings"]["runtime_workspace_roots"] =
        json!([r"C:\Users\a\repo", r"D:\shared\lib"]);
    let applied = format!("{text}{settings}\n");
    assert!(machine.place_from(&one(&applied), &from, &macos).is_err());

    // A root under the mapped folders goes, rewritten.
    let mut meta = value(first_line);
    meta["payload"]["runtime_workspace_roots"] = json!([r"C:\Users\a\repo", r"C:\Users\a\lib"]);
    let mapped = text.replacen(first_line, &meta.to_string(), 1);
    machine.place_from(&one(&mapped), &from, &macos).unwrap();
    let placed = value(machine.read(&leaf_path()).lines().next().unwrap());
    assert_eq!(
        placed["payload"]["runtime_workspace_roots"],
        json!(["/work/repo", "/home/b/lib"])
    );
}

/// Answers each request with what it is given.
struct Answers(Vec<(String, Value)>, Vec<Answer>);

impl Ask for Answers {
    fn ask(&mut self, method: &str, params: Value) -> Answer {
        self.0.push((method.into(), params));
        self.1.remove(0)
    }
}

#[test]
fn codex_is_asked_to_read_the_thread_without_its_turns_and_to_delete_it() {
    let mut server = Answers(
        Vec::new(),
        vec![
            Answer::Result(json!({"thread": {"id": ID}})),
            Answer::Result(json!({"thread": {"id": OTHER}})),
            Answer::Refused("no rollout found for thread id".into()),
            Answer::Result(json!({})),
            Answer::Gone("Codex ended before it answered".into()),
        ],
    );
    read_in(&mut server, ID).unwrap();
    assert!(read_in(&mut server, ID).is_err());
    let refused = read_in(&mut server, ID).unwrap_err();
    assert!(
        refused.to_string().contains("no rollout found"),
        "{refused}"
    );
    delete_in(&mut server, ID).unwrap();
    assert!(delete_in(&mut server, ID).is_err());
    assert_eq!(
        server.0[0],
        (
            "thread/read".to_string(),
            json!({"threadId": ID, "includeTurns": false})
        )
    );
    assert_eq!(
        server.0[3],
        ("thread/delete".to_string(), json!({"threadId": ID}))
    );
}

/// A thread with forks is kept by Codex, and the refusal says so plainly,
/// with what the user can do instead.
#[test]
fn a_thread_with_forks_is_not_deleted_and_says_why() {
    let mut server = Answers(
        Vec::new(),
        vec![Answer::Refused(format!(
            "cannot delete thread {ID}: forked history still references it"
        ))],
    );
    let refused = delete_in(&mut server, ID).unwrap_err().to_string();
    assert!(refused.contains(crate::codex_place::HAS_FORKS), "{refused}");
}
