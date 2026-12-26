use serde_json::json;

use super::world::{stamp, value_of, World, T0};
use crate::account_api::fake::machine::id;
use crate::account_crypto::envelope::epoch_of;

/// The epoch each live record on the server is sealed under.
fn epochs(world: &World) -> Vec<u32> {
    world
        .server
        .state()
        .records
        .values()
        .filter(|record| !record.deleted)
        .map(|record| epoch_of(record.body.as_ref().unwrap().as_slice()).unwrap())
        .collect()
}

fn mark(machine: &super::world::Machine, epoch: Option<u32>) {
    machine
        .store
        .update(&id(1), |record| {
            record.set_rewrite(epoch);
            Ok(())
        })
        .unwrap();
}

fn marked(machine: &super::world::Machine) -> Option<u32> {
    machine.store.account(&id(1)).unwrap().unwrap().rewrite()
}

#[test]
fn records_are_written_again_under_the_new_epoch_once_marked() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber"}));
    let a = a.started(T0);
    let versions = world.version("look");
    assert!(epochs(&world).iter().all(|epoch| *epoch == 1));
    world.rotate();
    world.learn(&a);

    assert!(a.engine.rewrite().unwrap(), "nothing to do unmarked");
    assert!(epochs(&world).iter().all(|epoch| *epoch == 1));

    mark(&a, Some(2));
    assert!(a.engine.rewrite().unwrap());
    assert!(epochs(&world).iter().all(|epoch| *epoch == 2));
    assert_eq!(world.version("look"), versions + 1);
    assert_eq!(value_of(&world.held("look"), "palette"), json!("amber"));
    assert_eq!(marked(&a), None);

    // The next write names the version the rewrite gave.
    let puts = world.puts();
    a.change(json!({"palette": "rose"}), T0 + 10_000);
    assert_eq!(a.engine.flush(T0 + 20_000, false).unwrap(), vec!["look"]);
    assert_eq!(world.puts(), puts + 1, "no conflict on the way");
    assert_eq!(world.version("look"), versions + 2);
}

#[test]
fn a_rewrite_cut_short_goes_on_after_a_restart() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    world.rotate();
    world.learn(&a);
    mark(&a, Some(2));

    // The first write is applied and its answer lost, as when Chord
    // stops partway.
    let server = world.server.clone();
    let once = std::sync::atomic::AtomicBool::new(false);
    world.server.hook(move |sent| {
        if sent.method == crate::account_signin::http::Method::Put
            && !once.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            let path = sent.path().trim_start_matches("/v1/").to_string();
            server.state().lose.insert(path);
        }
    });
    assert!(a.engine.rewrite().is_err());
    assert_eq!(marked(&a), Some(2));
    let cut = epochs(&world);
    assert_eq!(
        cut.iter().filter(|epoch| **epoch == 2).count(),
        1,
        "{cut:?}"
    );

    let again = world.engine_over(&a.home, &a.store, a.local.clone(), a.device);
    assert!(again.rewrite().unwrap());
    assert!(epochs(&world).iter().all(|epoch| *epoch == 2));
    assert_eq!(marked(&a), None);
}

#[test]
fn a_record_written_meanwhile_elsewhere_is_looked_at_again() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    world.rotate();
    world.learn(&a);
    mark(&a, Some(2));
    // Another machine writes the look while the listing is read.
    let replacement = world.record(
        "look",
        "main",
        world.version("look") + 1,
        3,
        &[("palette", json!("rose"), stamp(T0 + 50))],
    );
    let server = world.server.clone();
    let once = std::sync::atomic::AtomicBool::new(false);
    world.server.hook(move |sent| {
        if sent.method == crate::account_signin::http::Method::Put
            && sent.path().contains("/records/look/")
            && !once.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            server.state().put_raw(replacement.clone());
        }
    });
    assert!(!a.engine.rewrite().unwrap());
    assert_eq!(marked(&a), Some(2));
    assert!(a.engine.rewrite().unwrap());
    assert!(epochs(&world).iter().all(|epoch| *epoch == 2));
    assert_eq!(marked(&a), None);
}

#[test]
fn a_local_edit_waiting_to_be_written_goes_out_after_the_rewrite() {
    let world = World::new();
    let a = world.machine(2);
    a.set(json!({"palette": "amber"}));
    let a = a.started(T0);
    let versions = world.version("look");
    world.rotate();
    world.learn(&a);
    // The edit is stamped and waits for its debounce while the records
    // are written again.
    a.change(json!({"palette": "rose"}), T0 + 10_000);
    mark(&a, Some(2));
    assert!(a.engine.rewrite().unwrap());
    assert_eq!(value_of(&world.held("look"), "palette"), json!("amber"));

    let puts = world.puts();
    assert_eq!(a.engine.flush(T0 + 20_000, false).unwrap(), vec!["look"]);
    assert_eq!(world.puts(), puts + 1, "no conflict on the way");
    assert_eq!(world.version("look"), versions + 2);
    assert_eq!(value_of(&world.held("look"), "palette"), json!("rose"));
    assert!(epochs(&world).iter().all(|epoch| *epoch == 2));
}

#[test]
fn a_record_of_a_kind_this_build_does_not_know_is_written_again_as_it_is() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let unknown = world.record(
        "from-a-later-build",
        "main",
        4,
        3,
        &[("shape", json!("round"), stamp(T0 + 50))],
    );
    world.server.state().put_raw(unknown);
    world.rotate();
    world.learn(&a);
    mark(&a, Some(2));

    assert!(a.engine.rewrite().unwrap());
    assert_eq!(world.version("from-a-later-build"), 5);
    assert_eq!(
        value_of(&world.held("from-a-later-build"), "shape"),
        json!("round")
    );
    assert!(epochs(&world).iter().all(|epoch| *epoch == 2));
    assert_eq!(marked(&a), None);
}

#[test]
fn records_waiting_for_retirement_follow_a_key_change() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    for kind in ["project", "work", "note"] {
        let r = world.record(kind, "old", 1, 2, &[("name", json!("old"), stamp(T0))]);
        world.server.state().put_raw(r);
    }
    world.rotate();
    world.learn(&a);
    mark(&a, Some(2));
    assert!(a.engine.rewrite().unwrap());
    assert!(epochs(&world).iter().all(|epoch| *epoch == 2));
}
