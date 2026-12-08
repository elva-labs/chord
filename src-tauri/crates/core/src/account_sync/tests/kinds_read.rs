//! Taking in the kinds a build passed over because it did not know them:
//! the kinds read up to the feed position kept, and listing again on
//! catching up those the feed was not read for.

use crate::account_signin::http::Method;
use crate::account_sync::kinds::KINDS;
use crate::account_sync::state::KindsRead;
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
            feed: state.feed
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
            feed: state.feed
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

    // A build that does not know `kindsRead` keeps it among the fields it
    // does not know and writes it back as it came, with its own position.
    passed_over(&world, &a, &b, |_| None);
    {
        let mut locked = b.engine.folder().lock().unwrap();
        let mut older = serde_json::to_value(&locked.state).unwrap();
        older["kindsRead"] = serde_json::to_value(&kept).unwrap();
        locked.state = serde_json::from_value(older).unwrap();
        locked.save().unwrap();
    }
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
