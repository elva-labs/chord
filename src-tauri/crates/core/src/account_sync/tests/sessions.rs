//! The `session`, `note` and `work` record kinds: written only for projects
//! that sync, read back on another machine with their work and notes, and
//! never read back on the machine they live on.

use serde_json::json;

use super::world::{stamp, value_of, Machine, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_sync::kinds::{self, Part};
use crate::account_sync::sessions::{
    BriefLine, ItemLine, NoteLine, NotesHere, SessionHere, WorkHere,
};
use crate::project::ProjectIdentity;
use crate::work_state::{Changed, ChangedPath, Mark, WorkState};

const TOKEN: &str = "6f1c2a9e-1b7d-4f0e-9a51-0c3d2e4f5a6b";

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

fn chord() -> ProjectIdentity {
    ProjectIdentity::new("github.com/elva-labs/chord", None).unwrap()
}

fn session(project: &str, work: &str, running: bool) -> SessionHere {
    SessionHere {
        token: TOKEN.into(),
        project: project.into(),
        title: Some("Storage meter in Settings".into()),
        harness: "claude".into(),
        conversation: Some("c0ffee".into()),
        harness_account: Some("personal".into()),
        started: Some(T0),
        last_turn: Some(T0 + 10),
        running,
        work: Some(work.into()),
        starter: None,
        detached: None,
    }
}

fn work(id: &str, project: &str) -> WorkHere {
    WorkHere {
        id: id.into(),
        project: project.into(),
        worktree: None,
        state: WorkState {
            branch: Some("storage-meter".into()),
            head: Some("4c1e9a2".into()),
            upstream: None,
            remote: true,
            fetched: true,
            unavailable: false,
            unpushed: 2,
            changed: Changed {
                count: 3,
                files: vec![ChangedPath {
                    path: "StorageGroup.svelte".into(),
                    mark: Mark::Changed,
                }],
            },
        },
    }
}

fn notes() -> NotesHere {
    NotesHere {
        brief: Some(BriefLine {
            text: "The storage meter".into(),
            at: 1,
        }),
        notes: vec![NoteLine {
            id: 1,
            title: "Meter drawn and tested".into(),
            summary: "The meter reads the size from the sync status.".into(),
            at: 2,
        }],
        items: vec![ItemLine {
            id: 1,
            text: "Full state and text".into(),
            at: 3,
        }],
    }
}

#[test]
fn nothing_of_a_project_that_does_not_sync_leaves_the_machine() {
    let world = World::new();
    let (a, _) = two(&world);
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/Users/sam/code/chord").unwrap();
    let stamped = a
        .engine
        .sessions_here(
            &[session(&project, &work_id, false)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 100,
        )
        .unwrap();
    assert!(!stamped);
    assert!(a.engine.flush(T0 + 5_000, false).unwrap().is_empty());
    assert!(world.live("session").is_empty());
    assert!(world.live("work").is_empty());
}

#[test]
fn a_session_its_notes_and_its_work_reach_the_other_machine_and_not_its_own() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/Users/sam/code/chord").unwrap();
    assert_eq!(work_id.len(), 32);
    assert!(!work_id.contains("chord"));
    assert!(a
        .engine
        .sessions_here(
            &[session(&project, &work_id, true)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 100,
        )
        .unwrap());
    let mut written = a.engine.flush(T0 + 5_000, false).unwrap();
    written.sort();
    assert_eq!(written, vec!["note", "project", "session", "work"]);
    let session_id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    assert_eq!(world.live("session"), vec![session_id.clone()]);
    assert!(!world.live("note").contains(&TOKEN.to_string()));
    let held = world.held_named("session", &session_id).unwrap();
    assert_eq!(value_of(&held, "token"), json!(TOKEN));
    assert_eq!(value_of(&held, "title"), json!("Storage meter in Settings"));
    assert_eq!(value_of(&held, "state")["state"], json!("running"));

    // The machine it lives on does not list it as elsewhere.
    assert!(a.engine.elsewhere().unwrap().is_empty());

    b.engine.pull(T0 + 6_000).unwrap();
    let found = b.engine.elsewhere().unwrap();
    assert_eq!(found.len(), 1);
    let one = &found[0];
    assert_eq!(one.token, TOKEN);
    assert_eq!(one.project, project);
    assert_eq!(one.title.as_deref(), Some("Storage meter in Settings"));
    assert_eq!(one.harness.as_deref(), Some("claude"));
    assert_eq!(one.conversation.as_deref(), Some("c0ffee"));
    assert_eq!(one.harness_account.as_deref(), Some("personal"));
    assert!(one.running);
    assert_eq!(one.state_at, Some(T0 + 100));
    assert_eq!(one.work, Some(work(&work_id, &project).state));
    assert_eq!(one.notes, notes());
    assert_eq!(
        one.home.to_string(),
        a.engine.this_device().unwrap().to_string()
    );
}

#[test]
fn an_outside_start_is_listed_elsewhere_only_while_running() {
    let world = World::new();
    let (a, b, project, work) = written(&world);
    for (running, now) in [(true, T0 + 7000), (false, T0 + 14000)] {
        let mut row = session(&project, &work, running);
        row.starter = Some(String::new());
        a.engine.sessions_here(&[row], &[], &[], now).unwrap();
        a.engine.flush(now + 4000, false).unwrap();
        let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
        let held = world.held_named("session", &id).unwrap();
        assert_eq!(value_of(&held, "starter"), json!(""));
        b.engine.pull(now + 5000).unwrap();
        if running {
            assert_eq!(listed(&b), [TOKEN]);
        } else {
            assert!(listed(&b).is_empty());
        }
    }
}

#[test]
fn a_session_another_started_is_listed_through_its_starter() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let started = SessionHere {
        token: STARTED.into(),
        title: Some("Review the storage meter".into()),
        starter: Some(TOKEN.into()),
        ..session(&project, "", false)
    };
    a.engine
        .sessions_here(
            &[session(&project, "", false), started.clone()],
            &[],
            &[],
            T0 + 100,
        )
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    let started_id = a.engine.ids().unwrap().id(&kinds::SESSION, STARTED);
    let held = world.held_named("session", &started_id).unwrap();
    assert_eq!(value_of(&held, "starter"), json!(TOKEN));

    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(listed(&b), [TOKEN]);

    // The starter can disappear or return with a different token.
    a.engine
        .forget_sessions_here(&[TOKEN.to_string()], T0 + 7_000)
        .unwrap();
    a.engine.flush(T0 + 12_000, false).unwrap();
    b.engine.pull(T0 + 13_000).unwrap();
    assert!(listed(&b).is_empty());
    let resumed = SessionHere {
        token: "resumed".into(),
        conversation: Some("fresh".into()),
        ..session(&project, "", false)
    };
    a.engine
        .sessions_here(&[resumed], &[], &[], T0 + 14_000)
        .unwrap();
    a.engine.flush(T0 + 18_000, false).unwrap();
    b.engine.pull(T0 + 19_000).unwrap();
    assert_eq!(listed(&b), ["resumed"]);
}

const STARTED: &str = "9a7b3c1d-2e4f-4a5b-8c6d-7e8f9a0b1c2d";

/// Machine `a` holds a session and one it started, in the projects
/// `lead_in` and `started_in`; `b` and `c` have read them.
fn a_starter_and_its_session(
    world: &World,
    lead_in: &ProjectIdentity,
    started_in: &ProjectIdentity,
) -> (Machine, Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    let c = world.machine(4).started(T0 + 2);
    for identity in [lead_in, started_in] {
        a.engine
            .set_project_sync(identity, "chord", true, T0 + 50)
            .unwrap();
    }
    let lead = a.engine.project_id(lead_in).unwrap();
    let started = SessionHere {
        token: STARTED.into(),
        starter: Some(TOKEN.into()),
        ..session(&a.engine.project_id(started_in).unwrap(), "", false)
    };
    a.engine
        .sessions_here(&[session(&lead, "", false), started], &[], &[], T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    c.engine.pull(T0 + 6_000).unwrap();
    (a, b, c)
}

fn listed(machine: &Machine) -> Vec<String> {
    let mut tokens: Vec<String> = machine
        .engine
        .elsewhere()
        .unwrap()
        .into_iter()
        .map(|one| one.token)
        .collect();
    tokens.sort();
    tokens
}

#[test]
fn a_session_whose_starter_was_continued_here_stays_out_of_the_list() {
    let world = World::new();
    let (a, b, c) = a_starter_and_its_session(&world, &chord(), &chord());
    let from = a.engine.this_device().unwrap();
    b.engine.claim_home(TOKEN, from, T0 + 10_000).unwrap();
    assert!(listed(&b).is_empty());
    c.engine.pull(T0 + 11_000).unwrap();
    assert_eq!(listed(&c), [TOKEN]);
}

#[test]
fn a_session_whose_starter_moved_to_a_third_machine_stays_out_of_the_list() {
    let world = World::new();
    let (a, b, c) = a_starter_and_its_session(&world, &chord(), &chord());
    let from = a.engine.this_device().unwrap();
    c.engine.claim_home(TOKEN, from, T0 + 10_000).unwrap();
    b.engine.pull(T0 + 11_000).unwrap();
    assert_eq!(listed(&b), [TOKEN]);
}

#[test]
fn a_session_whose_starter_is_in_another_project_stays_out_of_the_list() {
    let world = World::new();
    let other = ProjectIdentity::new("github.com/elva-labs/chord-site", None).unwrap();
    let (_, b, _) = a_starter_and_its_session(&world, &chord(), &other);
    assert_eq!(listed(&b), [TOKEN]);
}

#[test]
fn a_pass_over_sessions_that_did_not_change_writes_nothing() {
    let world = World::new();
    let (a, _) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/w").unwrap();
    let pass = |at: u64| {
        a.engine
            .sessions_here(
                &[session(&project, &work_id, false)],
                &[(TOKEN.into(), notes())],
                &[work(&work_id, &project)],
                at,
            )
            .unwrap()
    };
    assert!(pass(T0 + 100));
    a.engine.flush(T0 + 5_000, false).unwrap();
    let puts = world.puts();
    assert!(!pass(T0 + 6_000));
    assert!(a.engine.flush(T0 + 12_000, false).unwrap().is_empty());
    assert_eq!(world.puts(), puts);
}

#[test]
fn reading_the_feed_parses_the_state_no_more_for_more_records() {
    let world = World::new();
    let (a, _) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let sessions: Vec<SessionHere> = (0..40)
        .map(|n| SessionHere {
            token: format!("token-{n}"),
            ..session(&project, "", false)
        })
        .collect();
    a.engine
        .sessions_here(&sessions, &[], &[], T0 + 100)
        .unwrap();
    while !a.engine.flush(T0 + 5_000, true).unwrap().is_empty() {}
    assert_eq!(world.live("session").len(), sessions.len());

    let folder = a.engine.folder();
    super::state::known(folder);
    let (feed, before) = (a.state().feed, super::state::parsed(folder));
    a.engine.pull(T0 + 6_000).unwrap();
    assert!(a.state().feed >= feed + 40, "the records were in the feed");
    let parsed = super::state::parsed(folder) - before;
    assert!(parsed < 10, "parsed {parsed} times for 40 records");
}

#[test]
fn a_project_switched_off_hides_its_sessions_and_on_again_shows_them() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/w").unwrap();
    a.engine
        .sessions_here(&[session(&project, &work_id, false)], &[], &[], T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(b.engine.elsewhere().unwrap().len(), 1);

    b.engine
        .set_project_sync(&chord(), "chord", false, T0 + 7_000)
        .unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());
    b.engine
        .set_project_sync(&chord(), "chord", true, T0 + 8_000)
        .unwrap();
    assert_eq!(b.engine.elsewhere().unwrap().len(), 1);
}

#[test]
fn the_sessions_switch_off_sends_nothing_and_lists_nothing() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/w").unwrap();
    a.engine
        .sessions_here(&[session(&project, &work_id, false)], &[], &[], T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    b.engine.switch(Part::Sessions, false, T0 + 7_000).unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());

    a.engine.switch(Part::Sessions, false, T0 + 7_000).unwrap();
    assert!(!a
        .engine
        .sessions_here(&[session(&project, &work_id, true)], &[], &[], T0 + 8_000)
        .unwrap());
}

/// Puts a `session` record of machine 2 in project `project` on the
/// server as it would write it, with `fields` laid over.
fn forged(world: &World, b: &Machine, project: &str, fields: &[(&str, serde_json::Value)]) {
    let ids = b.engine.ids().unwrap();
    let home = id(2).to_string();
    let mut all = vec![
        ("token", json!(TOKEN)),
        ("project", json!(project)),
        ("title", json!("Forged")),
        ("home", json!(home)),
        (
            "state",
            json!({ "state": "running", "device": home, "at": T0 }),
        ),
    ];
    for (field, value) in fields {
        all.retain(|(held, _)| held != field);
        all.push((field, value.clone()));
    }
    let stamped: Vec<_> = all
        .into_iter()
        .map(|(field, value)| (field, value, stamp(T0 + 10)))
        .collect();
    let record = world.record("session", &ids.id(&kinds::SESSION, TOKEN), 1, 2, &stamped);
    world.server.state().put_raw(record);
}

fn synced_b(world: &World) -> (Machine, String) {
    let (_, b) = two(world);
    b.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = b.engine.project_id(&chord()).unwrap();
    (b, project)
}

#[test]
fn a_well_formed_forged_session_is_read_so_the_checks_below_are_what_skip() {
    let world = World::new();
    let (b, project) = synced_b(&world);
    forged(&world, &b, &project, &[]);
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(b.engine.elsewhere().unwrap().len(), 1);
}

#[test]
fn a_session_record_naming_no_project_is_skipped() {
    let world = World::new();
    let (b, project) = synced_b(&world);
    forged(&world, &b, &project, &[("project", json!(null))]);
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());
}

#[test]
fn a_session_whose_id_is_not_drawn_from_its_token_is_skipped() {
    let world = World::new();
    let (b, project) = synced_b(&world);
    forged(
        &world,
        &b,
        &project,
        &[("token", json!("7a1c2a9e-1b7d-4f0e-9a51-0c3d2e4f5a6b"))],
    );
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());
}

#[test]
fn a_session_whose_state_names_another_machine_is_skipped() {
    let world = World::new();
    let (b, project) = synced_b(&world);
    let other = id(4).to_string();
    forged(
        &world,
        &b,
        &project,
        &[(
            "state",
            json!({ "state": "running", "device": other, "at": T0 }),
        )],
    );
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());
}

#[test]
fn a_session_with_a_field_of_the_wrong_shape_is_skipped() {
    let world = World::new();
    let (b, project) = synced_b(&world);
    forged(&world, &b, &project, &[("title", json!(["not", "text"]))]);
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());
}

#[test]
fn work_of_another_project_or_machine_and_notes_of_the_wrong_shape_are_left_off() {
    let world = World::new();
    let (b, project) = synced_b(&world);
    let ids = b.engine.ids().unwrap();
    let work_id = ids.id(&kinds::WORK, "elsewhere");
    forged(&world, &b, &project, &[("work", json!(work_id))]);
    let work = world.record(
        "work",
        &work_id,
        1,
        2,
        &[
            ("device", json!(id(4).to_string()), stamp(T0 + 10)),
            ("project", json!(project), stamp(T0 + 10)),
            ("branch", json!("main"), stamp(T0 + 10)),
        ],
    );
    world.server.state().put_raw(work);
    let note = world.record(
        "note",
        &ids.id(&kinds::NOTE, TOKEN),
        1,
        2,
        &[
            ("project", json!(project), stamp(T0 + 10)),
            ("notes", json!("not a list"), stamp(T0 + 10)),
        ],
    );
    world.server.state().put_raw(note);
    b.engine.pull(T0 + 6_000).unwrap();
    let found = b.engine.elsewhere().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].work, None);
    assert!(found[0].notes.is_empty());
}

#[test]
fn long_titles_and_lists_are_held_to_their_caps() {
    use crate::account_sync::sessions::{ITEMS_MOST, NOTES_MOST, TITLE_MOST};
    let world = World::new();
    let (b, project) = synced_b(&world);
    forged(
        &world,
        &b,
        &project,
        &[("title", json!("x".repeat(TITLE_MOST + 50)))],
    );
    let many_notes: Vec<_> = (0..NOTES_MOST as i64 + 20)
        .map(|n| json!({ "id": n, "title": "t", "summary": "s", "at": n }))
        .collect();
    let many_items: Vec<_> = (0..ITEMS_MOST as i64 + 20)
        .map(|n| json!({ "id": n, "text": "t", "at": n }))
        .collect();
    let note = world.record(
        "note",
        &b.engine.ids().unwrap().id(&kinds::NOTE, TOKEN),
        1,
        2,
        &[
            ("project", json!(project), stamp(T0 + 10)),
            ("notes", json!(many_notes), stamp(T0 + 10)),
            ("items", json!(many_items), stamp(T0 + 10)),
        ],
    );
    world.server.state().put_raw(note);
    b.engine.pull(T0 + 6_000).unwrap();
    let one = &b.engine.elsewhere().unwrap()[0];
    assert_eq!(one.title.as_ref().unwrap().chars().count(), TITLE_MOST);
    assert_eq!(one.notes.notes.len(), NOTES_MOST);
    assert_eq!(one.notes.notes[0].id, 20);
    assert_eq!(one.notes.items.len(), ITEMS_MOST);
}

#[test]
fn switching_a_project_off_deletes_this_machines_records_of_it() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/w").unwrap();
    a.engine
        .sessions_here(
            &[session(&project, &work_id, true)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 100,
        )
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    assert_eq!(world.live("session").len(), 1);

    a.engine
        .set_project_sync(&chord(), "chord", false, T0 + 6_000)
        .unwrap();
    a.engine.flush(T0 + 11_000, false).unwrap();
    assert!(world.live("session").is_empty());
    assert!(world.live("note").is_empty());
    assert!(world.live("work").is_empty());

    // The running session is not listed as running anywhere once the
    // project is switched on again.
    b.engine
        .set_project_sync(&chord(), "chord", true, T0 + 12_000)
        .unwrap();
    b.engine.pull(T0 + 13_000).unwrap();
    assert!(b.engine.elsewhere().unwrap().is_empty());
}

#[test]
fn no_field_written_holds_an_absolute_path() {
    let world = World::new();
    let (a, _) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/Users/sam/code/chord").unwrap();
    a.engine
        .sessions_here(
            &[session(&project, &work_id, false)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 100,
        )
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    for kind in ["session", "note", "work"] {
        for record in world.live(kind) {
            let body = world.held_named(kind, &record).unwrap();
            let text = serde_json::to_string(&body).unwrap();
            assert!(!text.contains("\"/Users"), "{kind} holds a path: {text}");
            assert!(!text.contains("/Users/sam"), "{kind} holds a path: {text}");
        }
    }
}

/// Machine a with a running session, its notes and work in the project,
/// written to the account.
fn written(world: &World) -> (Machine, Machine, String, String) {
    let (a, b) = two(world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/w").unwrap();
    a.engine
        .sessions_here(
            &[session(&project, &work_id, true)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 100,
        )
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    (a, b, project, work_id)
}

#[test]
fn a_project_switched_off_on_another_machine_deletes_this_machines_records_of_it() {
    let world = World::new();
    let (a, b, _, _) = written(&world);
    assert_eq!(world.live("session").len(), 1);

    // b switches the project off; a sees it on its next pull.
    b.engine
        .set_project_sync(&chord(), "chord", false, T0 + 7_000)
        .unwrap();
    b.engine.flush(T0 + 12_000, false).unwrap();
    a.engine.pull(T0 + 13_000).unwrap();
    a.engine.flush(T0 + 19_000, false).unwrap();
    assert!(world.live("session").is_empty());
    assert!(world.live("note").is_empty());
    assert!(world.live("work").is_empty());
}

#[test]
fn a_session_that_left_mid_turn_is_written_as_ended() {
    let world = World::new();
    let (a, b, _, _) = written(&world);
    assert!(b.engine.elsewhere().unwrap()[0].running);
    assert!(a
        .engine
        .end_turns_here(Some(&[TOKEN.to_string()]), T0 + 7_000)
        .unwrap());
    // Ending again writes nothing.
    assert!(!a
        .engine
        .end_turns_here(Some(&[TOKEN.to_string()]), T0 + 7_500)
        .unwrap());
    a.engine.flush(T0 + 12_000, false).unwrap();
    b.engine.pull(T0 + 13_000).unwrap();
    assert!(!b.engine.elsewhere().unwrap()[0].running);
}

#[test]
fn switching_sessions_off_mid_turn_writes_the_turn_as_ended_first() {
    let world = World::new();
    let (a, b, _, _) = written(&world);
    a.engine.switch(Part::Sessions, false, T0 + 7_000).unwrap();
    b.engine.pull(T0 + 8_000).unwrap();
    let found = b.engine.elsewhere().unwrap();
    assert_eq!(found.len(), 1);
    assert!(!found[0].running);
}

#[test]
fn switching_back_on_before_the_deletion_is_written_keeps_the_records() {
    let world = World::new();
    let (a, _, project, work_id) = written(&world);
    a.engine
        .set_project_sync(&chord(), "chord", false, T0 + 6_000)
        .unwrap();
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 6_500)
        .unwrap();
    assert!(a
        .engine
        .sessions_here(
            &[session(&project, &work_id, true)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 7_000,
        )
        .unwrap());
    a.engine.flush(T0 + 12_000, false).unwrap();
    assert_eq!(world.live("session").len(), 1);
    assert_eq!(world.live("note").len(), 1);
    assert_eq!(world.live("work").len(), 1);
}

#[test]
fn switching_back_on_after_the_deletion_was_written_writes_them_again() {
    let world = World::new();
    let (a, _, project, work_id) = written(&world);
    a.engine
        .set_project_sync(&chord(), "chord", false, T0 + 6_000)
        .unwrap();
    a.engine.flush(T0 + 11_000, false).unwrap();
    assert!(world.live("session").is_empty());
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 12_000)
        .unwrap();
    assert!(a
        .engine
        .sessions_here(
            &[session(&project, &work_id, true)],
            &[(TOKEN.into(), notes())],
            &[work(&work_id, &project)],
            T0 + 13_000,
        )
        .unwrap());
    a.engine.flush(T0 + 18_000, false).unwrap();
    assert_eq!(world.live("session").len(), 1);
    assert_eq!(world.live("note").len(), 1);
    assert_eq!(world.live("work").len(), 1);
}

#[test]
fn a_session_archived_or_pruned_off_the_list_takes_its_records_and_the_work_only_it_named() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let shared = a.engine.work_id("/w").unwrap();
    let own = a.engine.work_id("/x").unwrap();
    let second = "0b9d4e7a-2c1f-4a3b-8d5e-6f7a8b9c0d1e";
    let third = "1c2d3e4f-5a6b-4c7d-8e9f-0a1b2c3d4e5f";
    let with_token = |token: &str, work: &str| SessionHere {
        token: token.into(),
        ..session(&project, work, false)
    };
    a.engine
        .sessions_here(
            &[
                with_token(TOKEN, &shared),
                with_token(second, &shared),
                with_token(third, &own),
            ],
            &[
                (TOKEN.into(), notes()),
                (second.into(), notes()),
                (third.into(), notes()),
            ],
            &[work(&shared, &project), work(&own, &project)],
            T0 + 100,
        )
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    assert_eq!(world.live("session").len(), 3);
    assert_eq!(world.live("work").len(), 2);

    assert!(a
        .engine
        .forget_sessions_here(&[TOKEN.to_string(), third.to_string()], T0 + 6_000)
        .unwrap());
    // Forgetting again marks nothing.
    assert!(!a
        .engine
        .forget_sessions_here(&[TOKEN.to_string()], T0 + 6_500)
        .unwrap());
    a.engine.flush(T0 + 12_000, false).unwrap();
    assert_eq!(world.live("session").len(), 1);
    assert_eq!(world.live("note").len(), 1);
    // The checkout the remaining session still names stays.
    assert_eq!(world.live("work"), vec![shared.clone()]);
    b.engine.pull(T0 + 13_000).unwrap();
    let found = b.engine.elsewhere().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].token, second);
}

#[test]
fn a_dropped_lease_frees_its_stripe_while_a_forked_child_still_has_the_file_open() {
    let world = World::new();
    let machine = world.machine(2).started(T0);
    let stream = id(9);
    machine.engine.add_pending_delete_stream(stream).unwrap();
    let lease = machine.engine.lease_stream(stream).unwrap();
    assert!(machine.engine.pending_delete_streams().unwrap().is_empty());

    // What a child forked on another thread holds until it execs.
    let forked = lease.copied();
    drop(lease);
    assert_eq!(machine.engine.pending_delete_streams().unwrap(), [stream]);
    let claimed = machine
        .engine
        .claim_pending_stream_delete(stream, T0, None)
        .unwrap();
    assert!(claimed.is_some());
    drop(forked);
}

/// Puts a `project` record of `chord` made under another account key on the
/// server, with a new epoch every machine of `machines` holds.
fn second_record(world: &World, machines: &[&Machine], other: &str) {
    world.rotate();
    for machine in machines {
        world.learn(machine);
    }
    let at = stamp(T0 + 6_000);
    world.server.state().put_raw(world.record(
        "project",
        other,
        1,
        2,
        &[
            ("identity", json!({ "remote": chord().remote() }), at),
            ("name", json!("chord"), at),
            ("sync", json!(true), at),
        ],
    ));
}

#[test]
fn sessions_naming_a_project_by_either_of_its_ids_are_shown_under_one() {
    let world = World::new();
    let (a, b) = two(&world);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 50)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let other = "0123456789abcdef0123456789abcdef";
    let work_id = a.engine.work_id("/w").unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    second_record(&world, &[&a, &b], other);
    a.engine.pull(T0 + 7_000).unwrap();

    // The session and its notes name the one id, its work the other.
    a.engine
        .sessions_here(
            &[session(other, &work_id, false)],
            &[(TOKEN.to_string(), notes())],
            &[work(&work_id, &project)],
            T0 + 7_100,
        )
        .unwrap();
    a.engine.flush(T0 + 12_200, false).unwrap();
    b.engine.pull(T0 + 13_000).unwrap();

    let shown = b.engine.elsewhere().unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].project, project);
    assert_eq!(shown[0].project, b.engine.projects().unwrap()[0].id);
    assert!(shown[0].work.is_some());
    assert_eq!(shown[0].notes, notes());
    let carrying = b.engine.carrying(TOKEN).unwrap().unwrap();
    assert_eq!(carrying.project, project);
}

#[test]
fn a_project_with_a_live_record_is_not_off_when_another_record_of_it_is_gone() {
    let world = World::new();
    let (a, b, project, _) = written(&world);
    let other = "0123456789abcdef0123456789abcdef";
    second_record(&world, &[&a, &b], other);
    a.engine.pull(T0 + 7_000).unwrap();

    // The record the sessions name goes, first with its copy kept and then
    // without one.
    for keeps_copy in [true, false] {
        {
            let mut locked = a.engine.folder().lock().unwrap();
            let mirror = locked.state.mirror_mut("project", &project);
            mirror.gone = true;
            mirror.kept = keeps_copy;
            if !keeps_copy {
                mirror.body = Default::default();
            }
            locked.save().unwrap();
        }
        assert!(!a.engine.forget_switched_off(T0 + 8_000).unwrap());
        assert!(a.engine.project_syncs(&project).unwrap());
    }

    // With the other gone too, the project is off.
    a.engine
        .folder()
        .lock()
        .map(|mut locked| {
            locked.state.mirror_mut("project", other).gone = true;
            locked.save().unwrap();
        })
        .unwrap();
    assert!(a.engine.forget_switched_off(T0 + 9_000).unwrap());
}

#[test]
fn an_idle_stream_look_reads_no_keychain_items() {
    use crate::account_store::keychain::MemoryKeychain;

    let world = World::new();
    let keychain = MemoryKeychain::default();
    let a = world.machine_with_keychain(2, keychain.clone()).started(T0);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 1)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let work_id = a.engine.work_id("/w").unwrap();
    a.engine
        .sessions_here(&[], &[], &[work(&work_id, &project)], T0 + 2)
        .unwrap();

    let before = keychain.reads();
    let tasks = a.engine.stream_tasks(T0 + 3, None).unwrap();
    assert!(tasks.sessions_on);
    assert!(tasks.pending_deletes.is_empty());
    assert_eq!(keychain.reads() - before, 0);
}

/// Leaves several snapshot streams marked for deletion in the mirror.
fn deleting_snapshots(a: &Machine) -> Vec<crate::account_crypto::wire::Id> {
    use crate::work_snapshot::WorkSnapshot;

    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 1)
        .unwrap();
    let project = a.engine.project_id(&chord()).unwrap();
    let streams: Vec<_> = (10..14).map(id).collect();
    let mut works = Vec::new();
    for (i, stream) in streams.iter().enumerate() {
        let work_id = a.engine.work_id(&format!("/w/{i}")).unwrap();
        let snapshot = WorkSnapshot {
            stream: Some(stream.to_string()),
            head: Some("00".repeat(32)),
            at: T0 + 2,
            size: 1,
            too_large: false,
            left_out: Vec::new(),
            left_out_more: 0,
        };
        assert!(a
            .engine
            .set_work_snapshot(&work_id, &project, None, Some(&snapshot), true, T0 + 2)
            .unwrap());
        works.push(work_id);
    }
    let mut locked = a.engine.folder().lock().unwrap();
    for work_id in works {
        locked
            .state
            .records
            .get_mut(kinds::WORK.kind)
            .unwrap()
            .get_mut(&work_id)
            .unwrap()
            .deleting = true;
    }
    locked.save().unwrap();
    streams
}

#[test]
fn a_stream_look_reads_credentials_once_for_several_streams() {
    use crate::account_store::keychain::MemoryKeychain;

    let world = World::new();
    let keychain = MemoryKeychain::default();
    let a = world.machine_with_keychain(2, keychain.clone()).started(T0);
    let streams = deleting_snapshots(&a);
    let before = keychain.reads();
    let tasks = a.engine.stream_tasks(T0 + 3, None).unwrap();
    assert_eq!(tasks.pending_deletes, streams);
    // One account read: the index item and the account item.
    assert_eq!(keychain.reads() - before, 2);
}

#[test]
fn each_stream_look_notices_changed_refused_and_removed_credentials() {
    use crate::account_crypto::device::DeviceKeys;
    use crate::account_store::keychain::{KeychainError, MemoryKeychain};

    let world = World::new();
    let keychain = MemoryKeychain::default();
    let a = world.machine_with_keychain(2, keychain.clone()).started(T0);
    let streams = deleting_snapshots(&a);
    let found = || {
        let mut streams = a.engine.deleting_work_streams().unwrap();
        streams.sort();
        streams
    };
    assert_eq!(found(), streams);
    a.store
        .update(&id(1), |record| {
            record.set_device(id(3), DeviceKeys::generate());
            Ok(())
        })
        .unwrap();
    assert!(a.engine.deleting_work_streams().unwrap().is_empty());
    a.store
        .update(&id(1), |record| {
            record.set_device(id(2), DeviceKeys::generate());
            Ok(())
        })
        .unwrap();
    assert_eq!(found(), streams);
    keychain.refuse(Some(KeychainError::Refused("test refusal".into())));
    assert!(a.engine.stream_tasks(T0 + 3, None).is_err());
    keychain.refuse(None);
    assert_eq!(found(), streams);
    a.store.wipe().unwrap();
    assert!(matches!(
        a.engine.stream_tasks(T0 + 4, None),
        Err(crate::account_sync::engine::Error::KeysNotHeld)
    ));
}

fn logged(machine: &Machine, token: &str) {
    crate::usage::append(
        &machine.home,
        token,
        json!({"kind":"start", "starter": STARTED, "id":null})
            .as_object()
            .unwrap()
            .clone(),
        T0,
    )
    .unwrap();
}

#[test]
fn only_the_home_repairs_a_put_away_start_and_only_the_missing_field() {
    let world = World::new();
    let (a, b, project, work) = written(&world);
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let before = world.held_named("session", &id).unwrap();
    assert!(!before.fields.contains_key("starter"));
    logged(&b, TOKEN);
    b.engine.repair_starters(T0 + 7000).unwrap();
    assert!(b.engine.flush(T0 + 10000, false).unwrap().is_empty());
    assert_eq!(listed(&b), [TOKEN]);

    logged(&a, TOKEN);
    let path = crate::usage::folder(&a.home).join(format!("{TOKEN}.jsonl"));
    std::fs::rename(&path, path.with_extension("1.jsonl")).unwrap();
    std::fs::write(path, b"partial\n").unwrap();
    a.engine.repair_starters(T0 + 11000).unwrap();
    assert_eq!(a.engine.flush(T0 + 14000, false).unwrap(), ["session"]);
    let mut after = world.held_named("session", &id).unwrap();
    assert_eq!(
        after.fields.remove("starter").unwrap().value,
        json!(STARTED)
    );
    assert_eq!(before.fields, after.fields);
    b.engine.pull(T0 + 15000).unwrap();
    assert!(listed(&b).is_empty());
    let a = a.restarted(&world);
    a.engine.repair_starters(T0 + 16000).unwrap();
    assert!(!a
        .engine
        .sessions_here(&[session(&project, &work, true)], &[], &[], T0 + 17000)
        .unwrap());
    assert!(a.engine.flush(T0 + 20000, false).unwrap().is_empty());
}

#[test]
fn a_bound_desktop_start_survives_expired_logs_and_a_changed_conversation_id() {
    let world = World::new();
    let (a, b, _, _) = written(&world);
    let path = crate::session_store::store_path(&a.home);
    std::fs::write(&path, r#"{"desktop":{"rows":{"open":[]}}}"#).unwrap();
    a.engine.repair_starters(T0 + 6100).unwrap();
    assert!(a.engine.flush(T0 + 6200, true).unwrap().is_empty());
    std::fs::write(
        path,
        json!({
            "tokens": {"fresh":{"token":TOKEN,"project":"/work"}},
            "desktop": {"starters":{"fresh":STARTED,"unknown":42}}
        })
        .to_string(),
    )
    .unwrap();
    a.engine.repair_starters(T0 + 7000).unwrap();
    assert_eq!(a.engine.flush(T0 + 10000, false).unwrap(), ["session"]);
    b.engine.pull(T0 + 11000).unwrap();
    assert!(listed(&b).is_empty());
}

#[test]
fn checking_unknown_starts_is_bounded_and_survives_a_restart_without_writes_to_the_account() {
    let world = World::new();
    let (a, _, project, _) = written(&world);
    let rows = (0..40)
        .map(|i| SessionHere {
            token: format!("extra-{i}"),
            ..session(&project, "", false)
        })
        .collect::<Vec<_>>();
    a.engine.sessions_here(&rows, &[], &[], T0 + 7000).unwrap();
    a.engine.flush(T0 + 10000, false).unwrap();
    let puts = world.puts();
    assert!(a.engine.repair_starters(T0 + 11000).unwrap());
    assert!(!a.engine.repair_starters(T0 + 12000).unwrap());
    let a = a.restarted(&world);
    logged(&a, TOKEN);
    assert!(!a.engine.repair_starters(T0 + 13000).unwrap());
    assert!(a.engine.flush(T0 + 16000, false).unwrap().is_empty());
    assert_eq!(world.puts(), puts);
}

#[test]
fn a_repair_never_revives_a_deleted_record_even_if_the_deletion_arrives_late() {
    use crate::account_sync::engine::{At, Incoming};
    let world = World::new();
    let (a, _, _, _) = written(&world);
    logged(&a, TOKEN);
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    a.engine.repair_starters(T0 + 7000).unwrap();
    assert!(a
        .state()
        .mirror("session", &id)
        .unwrap()
        .pending
        .contains("starter"));
    a.engine
        .apply(
            &kinds::SESSION,
            &id,
            At::Read(2),
            Incoming::Gone,
            false,
            T0 + 8000,
        )
        .unwrap();
    a.engine.repair_starters(T0 + 9000).unwrap();
    assert!(a.engine.flush(T0 + 12000, false).unwrap().is_empty());
    assert!(a.state().mirror("session", &id).unwrap().gone);
}

#[test]
fn a_claim_beats_a_pending_repair_and_local_evidence_at_the_new_home() {
    let world = World::new();
    let (a, b, project, work) = written(&world);
    logged(&a, TOKEN);
    logged(&b, TOKEN);
    a.engine.repair_starters(T0 + 7000).unwrap();
    b.engine
        .claim_home(TOKEN, a.engine.this_device().unwrap(), T0 + 8000)
        .unwrap();
    a.engine.pull(T0 + 9000).unwrap();
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    assert!(!a
        .state()
        .mirror("session", &id)
        .unwrap()
        .rest
        .contains_key("starterChecked"));
    b.engine.repair_starters(T0 + 10000).unwrap();
    assert!(a.engine.flush(T0 + 14000, false).unwrap().is_empty());
    assert!(b.engine.flush(T0 + 14000, false).unwrap().is_empty());
    assert_eq!(listed(&a), [TOKEN]);
    let stale = SessionHere {
        starter: Some(STARTED.into()),
        ..session(&project, &work, false)
    };
    b.engine
        .sessions_here(&[stale], &[], &[], T0 + 15000)
        .unwrap();
    b.engine.flush(T0 + 18000, false).unwrap();
    a.engine.pull(T0 + 19000).unwrap();
    assert_eq!(listed(&a), [TOKEN]);
}

#[test]
fn a_window_that_cleared_a_link_without_a_move_can_recover_it_from_the_start() {
    use crate::account_sync::sessions::stamp;
    let world = World::new();
    let (a, b, _, _) = written(&world);
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    let device = a.engine.this_device().unwrap();
    {
        let mut locked = a.engine.folder().lock().unwrap();
        for (now, value) in [(T0 + 6100, json!(STARTED)), (T0 + 6200, json!(null))] {
            let fields = [("starter".to_string(), value)].into_iter().collect();
            assert!(stamp(
                &mut locked.state,
                &kinds::SESSION,
                &id,
                fields,
                device,
                now
            ));
        }
        locked.save().unwrap();
    }
    a.engine.flush(T0 + 9000, false).unwrap();
    logged(&a, TOKEN);
    a.engine.repair_starters(T0 + 10000).unwrap();
    a.engine.flush(T0 + 13000, false).unwrap();
    b.engine.pull(T0 + 14000).unwrap();
    assert!(listed(&b).is_empty());
}

#[test]
fn a_remote_tombstone_outweighs_a_later_unpublished_starter_repair() {
    let world = World::new();
    let (a, b, _, _) = written(&world);
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    b.engine
        .claim_home(TOKEN, a.engine.this_device().unwrap(), T0 + 7_000)
        .unwrap();
    b.engine
        .forget_sessions_here(&[TOKEN.to_owned()], T0 + 8_000)
        .unwrap();
    b.engine.flush(T0 + 11_000, false).unwrap();
    assert!(world.named("session", &id).unwrap().deleted);

    logged(&a, TOKEN);
    a.engine.repair_starters(T0 + 15_000).unwrap();
    let pulled = a.engine.pull(T0 + 16_000).unwrap();
    assert!(pulled.skipped.is_empty(), "{:?}", pulled.skipped);
    let state = a.state();
    let mirror = state.mirror("session", &id).unwrap();
    assert!(mirror.gone && !mirror.kept);
    assert!(mirror.pending.is_empty());
    assert!(!mirror.rest.contains_key("starterChecked"));
    assert!(a.engine.flush(T0 + 19_000, false).unwrap().is_empty());
    assert!(world.named("session", &id).unwrap().deleted);
}

#[test]
fn missing_and_headless_stores_leave_the_desktop_check_open() {
    let world = World::new();
    let (a, b, _, _) = written(&world);
    let path = crate::session_store::store_path(&a.home);
    assert!(!path.exists());
    for store in [None, Some("{}")] {
        if let Some(data) = store {
            std::fs::write(&path, data).unwrap();
        }
        assert!(crate::session_store::desktop_starters(&a.home).is_none());
        assert!(!a.engine.repair_starters(T0 + 6100).unwrap());
    }
    std::fs::write(
        path,
        json!({
            "tokens": {"child":{"token":TOKEN,"project":"/work"}},
            "desktop": {"starters":{"child":STARTED}}
        })
        .to_string(),
    )
    .unwrap();
    a.engine.repair_starters(T0 + 7000).unwrap();
    assert_eq!(a.engine.flush(T0 + 10000, false).unwrap(), ["session"]);
    b.engine.pull(T0 + 11000).unwrap();
    assert!(listed(&b).is_empty());
}

#[test]
fn a_repaired_start_cleared_by_an_older_window_is_retried_once_per_run() {
    use crate::account_sync::sessions::stamp;
    let world = World::new();
    let (a, _, _, _) = written(&world);
    let id = a.engine.ids().unwrap().id(&kinds::SESSION, TOKEN);
    logged(&a, TOKEN);
    a.engine.repair_starters(T0 + 7000).unwrap();
    let clear = |now| {
        let mut locked = a.engine.folder().lock().unwrap();
        assert!(stamp(
            &mut locked.state,
            &kinds::SESSION,
            &id,
            [("starter".to_string(), json!(null))].into_iter().collect(),
            a.engine.this_device().unwrap(),
            now
        ));
        locked.save().unwrap();
    };
    clear(T0 + 8000);
    a.engine.repair_starters(T0 + 9000).unwrap();
    assert_eq!(
        a.state().mirror("session", &id).unwrap().body.fields["starter"].value,
        json!(STARTED)
    );
    clear(T0 + 10000);
    a.engine.repair_starters(T0 + 11000).unwrap();
    assert!(
        a.state().mirror("session", &id).unwrap().body.fields["starter"]
            .value
            .is_null()
    );
    let a = a.restarted(&world);
    a.engine.repair_starters(T0 + 12000).unwrap();
    assert_eq!(
        a.state().mirror("session", &id).unwrap().body.fields["starter"].value,
        json!(STARTED)
    );
}

#[test]
fn an_unreadable_batch_does_not_starve_later_records() {
    let world = World::new();
    let (a, _, project, _) = written(&world);
    let rows = (0..32)
        .map(|i| SessionHere {
            token: format!("extra-{i}"),
            ..session(&project, "", false)
        })
        .collect::<Vec<_>>();
    a.engine.sessions_here(&rows, &[], &[], T0 + 7000).unwrap();
    let folder = crate::usage::folder(&a.home);
    std::fs::write(&folder, "").unwrap();
    assert!(a.engine.repair_starters(T0 + 8000).unwrap());
    std::fs::remove_file(folder).unwrap();
    for row in &rows {
        logged(&a, &row.token);
    }
    logged(&a, TOKEN);
    assert!(!a.engine.repair_starters(T0 + 9000).unwrap());
    let state = a.state();
    let records = &state.records["session"];
    assert_eq!(
        records
            .values()
            .filter(|m| m.body.fields.contains_key("starter"))
            .count(),
        1
    );
}

#[test]
fn manually_reopening_an_earlier_conversation_clears_and_blocks_the_starter() {
    let world = World::new();
    let (a, b, project, _) = written(&world);
    let mut row = session(&project, "", false);
    row.starter = Some(STARTED.into());
    a.engine
        .sessions_here(&[row.clone()], &[], &[], T0 + 7000)
        .unwrap();
    a.engine.flush(T0 + 10000, false).unwrap();
    b.engine.pull(T0 + 11000).unwrap();
    assert!(listed(&b).is_empty());
    logged(&a, TOKEN);
    let mut earlier = serde_json::to_value(&row).unwrap();
    earlier["conversation"] = json!("earlier");
    earlier["starter"] = json!(null);
    earlier["detached"] = json!(true);
    a.engine
        .sessions_here(
            &[serde_json::from_value(earlier).unwrap()],
            &[],
            &[],
            T0 + 12000,
        )
        .unwrap();
    let a = a.restarted(&world);
    a.engine.repair_starters(T0 + 13000).unwrap();
    a.engine
        .sessions_here(std::slice::from_ref(&row), &[], &[], T0 + 14000)
        .unwrap();
    a.engine.flush(T0 + 17000, false).unwrap();
    b.engine.pull(T0 + 18000).unwrap();
    assert_eq!(listed(&b), [TOKEN]);

    let mut resumed = serde_json::to_value(&row).unwrap();
    resumed["conversation"] = json!("earlier");
    resumed["detached"] = json!(false);
    a.engine
        .sessions_here(
            &[serde_json::from_value(resumed).unwrap()],
            &[],
            &[],
            T0 + 19000,
        )
        .unwrap();
    a.engine.flush(T0 + 22000, false).unwrap();
    b.engine.pull(T0 + 23000).unwrap();
    assert!(listed(&b).is_empty());
}
