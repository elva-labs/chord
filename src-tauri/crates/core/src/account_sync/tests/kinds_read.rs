//! Taking in the kinds a build passed over because it did not know them:
//! the kinds read up to the feed position kept, and listing again on
//! catching up those the feed was not read for.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::account_signin::http::Method;
use crate::account_sync::kinds::{Part, KINDS};
use crate::account_sync::state::{KindsRead, State};
use crate::project::ProjectIdentity;

use super::world::{Machine, World, T0};

fn chord() -> ProjectIdentity {
    ProjectIdentity::new("github.com/elva-labs/chord", None).unwrap()
}

/// How many pages of records the server has listed.
fn listings(world: &World) -> usize {
    world
        .server
        .state()
        .calls
        .iter()
        .filter(|(method, path)| *method == Method::Get && path == "records")
        .count()
}

fn every_kind() -> Vec<String> {
    KINDS.iter().map(|kind| kind.kind.to_string()).collect()
}

/// The kinds of the pages of records listed since `from`.
fn listed_since(world: &World, from: usize) -> Vec<Option<String>> {
    world.server.state().listed[from..].to_vec()
}

/// `sync.json` as a build that does not know `kindsRead` reads it: the
/// fields it knows, and the rest kept as they came.
#[derive(Serialize, Deserialize)]
struct Older {
    feed: u64,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

/// Moves the feed to `feed` as a build that does not know `kindsRead`.
fn moved_by_an_older_build(state: &State, feed: u64) -> State {
    let text = serde_json::to_string(state).unwrap();
    let mut older: Older = serde_json::from_str(&text).unwrap();
    older.feed = feed;
    serde_json::from_str(&serde_json::to_string(&older).unwrap()).unwrap()
}

/// Machine `a` switches sync on for a project and writes its record, and
/// `b` has the feed moved past it by a build that did not know `project`,
/// leaving `kinds_read` as `left`.
fn passed_over(
    world: &World,
    a: &Machine,
    b: &Machine,
    left: impl FnOnce(u64) -> Option<KindsRead>,
) {
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 100)
        .unwrap()
        .unwrap();
    assert_eq!(a.engine.flush(T0 + 5_000, false).unwrap(), vec!["project"]);
    let mut locked = b.engine.folder().lock().unwrap();
    let feed = world.server.state().feed.len() as u64;
    locked.state.feed = feed;
    locked.state.kinds_read = left(feed);
    locked.save().unwrap();
}

#[test]
fn a_feed_read_past_a_project_with_no_kinds_noted_lists_it_on_catching_up() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    passed_over(&world, &a, &b, |_| None);
    b.engine.pull(T0 + 6_000).unwrap();
    assert!(
        b.engine.projects().unwrap().is_empty(),
        "the feed does not hold it again"
    );

    let pulled = b.engine.catch_up(T0 + 7_000).unwrap();
    assert!(pulled.applied.contains(&"project"));
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, chord());
    assert!(projects[0].sync);
    let state = b.state();
    assert_eq!(
        state.kinds_read,
        Some(KindsRead {
            kinds: every_kind(),
            feed: state.feed,
            any_project_id: true,
        })
    );
}

#[test]
fn a_kind_missing_from_the_kinds_read_is_listed_on_catching_up() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    let older = [
        "theme",
        "style",
        "look",
        "key-chords",
        "prefs",
        "plugins",
        "hooks",
    ];
    passed_over(&world, &a, &b, |feed| {
        Some(KindsRead {
            kinds: older.iter().map(|kind| kind.to_string()).collect(),
            feed,
            any_project_id: false,
        })
    });
    let before = listings(&world);

    let pulled = b.engine.catch_up(T0 + 7_000).unwrap();
    assert!(pulled.applied.contains(&"project"));
    assert_eq!(b.engine.projects().unwrap().len(), 1);
    let unread = KINDS.len() - older.len();
    assert_eq!(
        listings(&world) - before,
        unread,
        "one page for each kind the feed was not read for"
    );
    assert_eq!(b.state().kinds_read.unwrap().kinds, every_kind());
}

#[test]
fn nothing_is_listed_again_when_every_kind_was_read() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 100)
        .unwrap()
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();
    assert_eq!(b.engine.projects().unwrap().len(), 1);
    let state = b.state();
    assert_eq!(
        state.kinds_read,
        Some(KindsRead {
            kinds: every_kind(),
            feed: state.feed,
            any_project_id: true,
        }),
        "reading the feed keeps what was read up to it"
    );

    let before = listings(&world);
    let b = b.restarted(&world);
    b.engine.catch_up(T0 + 7_000).unwrap();
    assert_eq!(listings(&world), before);
}

#[test]
fn a_feed_moved_by_a_build_that_does_not_note_kinds_lists_every_kind() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    b.engine.catch_up(T0 + 2).unwrap();
    let kept = b
        .state()
        .kinds_read
        .expect("setting up notes the kinds read");

    a.engine
        .set_project_sync(&chord(), "chord", true, T0 + 100)
        .unwrap()
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    {
        let mut locked = b.engine.folder().lock().unwrap();
        let feed = world.server.state().feed.len() as u64;
        locked.state = moved_by_an_older_build(&locked.state, feed).into();
        locked.save().unwrap();
    }
    assert_eq!(
        b.state().kinds_read.as_ref(),
        Some(&kept),
        "kept as it came"
    );
    let state = b.state();
    assert_ne!(state.kinds_read.as_ref().unwrap().feed, state.feed);
    let before = listings(&world);

    b.engine.catch_up(T0 + 7_000).unwrap();
    assert_eq!(b.engine.projects().unwrap().len(), 1);
    assert_eq!(listings(&world) - before, KINDS.len());
    let state = b.state();
    assert_eq!(state.kinds_read.unwrap().feed, state.feed);
}

#[test]
fn reading_the_feed_after_a_build_that_does_not_note_kinds_leaves_them_unknown() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    passed_over(&world, &a, &b, |_| None);
    a.engine
        .set_project_sync(&chord(), "chord", false, T0 + 6_000)
        .unwrap();
    a.engine.flush(T0 + 11_000, false).unwrap();

    // The feed moves on before catching up, which still lists every kind.
    b.engine.pull(T0 + 12_000).unwrap();
    let state = b.state();
    assert_eq!(
        state.kinds_read.as_ref().unwrap().kinds,
        Vec::<String>::new()
    );
    b.engine.catch_up(T0 + 13_000).unwrap();
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert!(!projects[0].sync);
    assert_eq!(b.state().kinds_read.unwrap().kinds, every_kind());
}

#[test]
fn a_build_that_does_not_know_the_kinds_read_writes_them_back_as_they_came() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let mut state = a.state();
    state.kinds_read = Some(KindsRead {
        kinds: vec!["look".to_string(), "a-kind-from-later".to_string()],
        feed: state.feed,
        any_project_id: false,
    });
    let moved = moved_by_an_older_build(&state, state.feed + 5);
    assert_eq!(moved.feed, state.feed + 5);
    assert_eq!(moved.kinds_read, state.kinds_read);
    assert_eq!(moved.kinds_unread().len(), KINDS.len());
    let text: Value = serde_json::to_value(&moved).unwrap();
    assert_eq!(
        text["kindsRead"],
        serde_json::json!({"kinds": ["look", "a-kind-from-later"], "feed": state.feed})
    );
}

#[test]
fn a_part_switched_off_is_not_listed_on_catching_up_and_is_on_switching_on() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    b.engine.switch(Part::Sessions, false, T0 + 2).unwrap();
    passed_over(&world, &a, &b, |_| None);
    let from = world.server.state().listed.len();

    b.engine.catch_up(T0 + 7_000).unwrap();
    let listed = listed_since(&world, from);
    let on: Vec<Option<String>> = KINDS
        .iter()
        .filter(|kind| kind.part != Part::Sessions)
        .map(|kind| Some(kind.kind.to_string()))
        .collect();
    assert_eq!(listed, on, "one page for each kind of a part switched on");
    assert!(b.engine.projects().unwrap().is_empty());
    let state = b.state();
    assert_eq!(
        state.kinds_read,
        Some(KindsRead {
            kinds: every_kind(),
            feed: state.feed,
            any_project_id: true,
        }),
        "a part switched off is listed on switching on"
    );

    b.engine.switch(Part::Sessions, true, T0 + 8_000).unwrap();
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, chord());
}

#[test]
fn a_kind_not_listed_to_the_end_is_listed_again_on_catching_up() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    passed_over(&world, &a, &b, |_| None);
    world.server.state().unending.insert("note".to_string());

    b.engine.catch_up(T0 + 7_000).unwrap();
    assert_eq!(b.engine.projects().unwrap().len(), 1);
    let read = b.state().kinds_read.unwrap().kinds;
    let without_note: Vec<String> = every_kind()
        .into_iter()
        .filter(|kind| kind != "note")
        .collect();
    assert_eq!(read, without_note);

    world.server.state().unending.clear();
    let from = world.server.state().listed.len();
    b.engine.catch_up(T0 + 8_000).unwrap();
    assert_eq!(listed_since(&world, from), vec![Some("note".to_string())]);
    assert_eq!(b.state().kinds_read.unwrap().kinds, every_kind());
}

#[test]
fn a_listing_that_fails_keeps_the_kinds_passed_over_for_their_schema() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.engine.catch_up(T0 + 1).unwrap();
    {
        let mut locked = a.engine.folder().lock().unwrap();
        locked.state.mirror_mut("prefs", "main").passed_schema = 1;
        locked.save().unwrap();
    }
    world.server.state().offline = true;
    assert!(a.engine.catch_up(T0 + 100).is_err());
    assert_eq!(a.state().records["prefs"]["main"].passed_schema, 1);

    world.server.state().offline = false;
    let from = world.server.state().listed.len();
    a.engine.catch_up(T0 + 200).unwrap();
    assert_eq!(listed_since(&world, from), vec![Some("prefs".to_string())]);
    assert_eq!(a.state().records["prefs"]["main"].passed_schema, 0);
}

#[test]
fn projects_read_under_one_id_only_are_listed_on_catching_up() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    passed_over(&world, &a, &b, |feed| {
        Some(KindsRead {
            kinds: every_kind(),
            feed,
            any_project_id: false,
        })
    });
    let from = world.server.state().listed.len();

    b.engine.catch_up(T0 + 7_000).unwrap();
    assert_eq!(
        listed_since(&world, from),
        vec![Some("project".to_string())]
    );
    assert_eq!(b.engine.projects().unwrap().len(), 1);
    assert!(b.state().kinds_read.unwrap().any_project_id);

    let from = world.server.state().listed.len();
    b.engine.catch_up(T0 + 8_000).unwrap();
    assert!(listed_since(&world, from).is_empty());
}
