//! The `project` record kind: keyed project identities, switching sync on and
//! off across machines, field-by-field merges, the Sessions machine switch,
//! and projects with no remote.

use git2::Repository;
use serde_json::json;

use super::world::{stamp, value_of, Machine, World, T0};
use crate::account_sync::kinds::Part;
use crate::project::{identify, IdentityWhy};
use crate::scratch::Scratch;

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

#[test]
fn switching_a_project_on_and_off_syncs_across_two_machines_with_an_opaque_id() {
    let world = World::new();
    let (a, b) = two(&world);

    // Two machines open the same repo in different local folders with
    // differently spelled remote URLs (HTTPS vs SSH) and reach the same id.
    let dir_a = Scratch::new("project-sync-a");
    let repo_a = Repository::init(&dir_a).unwrap();
    repo_a
        .remote("origin", "https://GitHub.com/elva-labs/chord.git")
        .unwrap();

    let dir_b = Scratch::new("project-sync-b");
    let repo_b = Repository::init(&dir_b).unwrap();
    repo_b
        .remote("origin", "git@github.com:elva-labs/chord/")
        .unwrap();

    let id_a = identify(&dir_a).unwrap();
    let id_b = identify(&dir_b).unwrap();
    assert_eq!(id_a, "github.com/elva-labs/chord");
    assert_eq!(id_a, id_b);

    let record_id_a = a.engine.project_id(&id_a).unwrap();
    let record_id_b = b.engine.project_id(&id_b).unwrap();
    assert_eq!(record_id_a, record_id_b);
    assert_eq!(record_id_a.len(), 32);
    assert!(!record_id_a.contains("chord"));

    // Turning off a project that has never been switched on creates no record.
    assert_eq!(
        a.engine
            .set_project_sync(&id_a, "chord", false, T0 + 50)
            .unwrap(),
        None
    );
    assert!(a.engine.flush(T0 + 5_000, false).unwrap().is_empty());
    assert!(world.live("project").is_empty());

    // Machine A switches the project on.
    let rec = a
        .engine
        .set_project_sync(&id_a, "chord", true, T0 + 100)
        .unwrap()
        .unwrap();
    assert_eq!(rec.id, record_id_a);
    assert_eq!(rec.identity, "github.com/elva-labs/chord");
    assert_eq!(rec.name, "chord");
    assert!(rec.sync);
    assert!(rec.never.is_empty());

    assert_eq!(a.engine.flush(T0 + 5_000, false).unwrap(), vec!["project"]);
    // The server only sees the opaque keyed hash id and sealed bytes.
    assert_eq!(world.live("project"), vec![record_id_a.clone()]);
    let raw_record = world.named("project", &record_id_a).unwrap();
    assert!(!raw_record.id.contains("chord"));
    let opened = world.held_named("project", &record_id_a).unwrap();
    assert_eq!(
        value_of(&opened, "identity"),
        json!("github.com/elva-labs/chord")
    );
    assert_eq!(value_of(&opened, "name"), json!("chord"));
    assert_eq!(value_of(&opened, "sync"), json!(true));
    assert_eq!(value_of(&opened, "never"), json!([]));

    // Machine B pulls and sees the project switched on.
    let pulled = b.engine.pull(T0 + 6_000).unwrap();
    assert!(pulled.applied.contains(&"project"));
    let b_projects = b.engine.projects().unwrap();
    assert_eq!(b_projects.len(), 1);
    assert_eq!(b_projects[0].id, record_id_b);
    assert_eq!(b_projects[0].identity, "github.com/elva-labs/chord");
    assert_eq!(b_projects[0].name, "chord");
    assert!(b_projects[0].sync);
    assert!(b.engine.waiting().unwrap().is_empty());
    assert!(b.engine.met().unwrap().is_empty());

    // Machine B switches the project off; the record stays with sync = false.
    let off = b
        .engine
        .set_project_sync(&id_b, "chord", false, T0 + 7_000)
        .unwrap()
        .unwrap();
    assert!(!off.sync);
    assert_eq!(b.engine.flush(T0 + 12_000, false).unwrap(), vec!["project"]);
    assert_eq!(world.live("project"), vec![record_id_a.clone()]);
    assert_eq!(
        value_of(&world.held_named("project", &record_id_a).unwrap(), "sync"),
        json!(false)
    );

    // Machine A pulls and sees sync off.
    let pulled_a = a.engine.pull(T0 + 13_000).unwrap();
    assert!(pulled_a.applied.contains(&"project"));
    let a_projects = a.engine.projects().unwrap();
    assert_eq!(a_projects.len(), 1);
    assert!(!a_projects[0].sync);
}

#[test]
fn concurrent_field_updates_on_a_project_merge_field_by_field() {
    let world = World::new();
    let (a, b) = two(&world);
    let identity = "github.com/acme/client-portal";

    // Machine A turns sync on and Machine B pulls.
    a.engine
        .set_project_sync(identity, "client-portal", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();

    // Without syncing between them: Machine A adds `never` patterns while
    // Machine B switches `sync` off.
    a.engine
        .set_project_never(
            identity,
            &["*.secret".to_string(), "local.db".to_string()],
            T0 + 7_000,
        )
        .unwrap();
    b.engine
        .set_project_sync(identity, "client-portal", false, T0 + 7_100)
        .unwrap();

    a.engine.flush(T0 + 12_000, false).unwrap();
    // Machine B hits a 409 conflict, merges A's `never` with B's `sync: false`,
    // and writes the merged body.
    b.engine.flush(T0 + 12_100, false).unwrap();
    a.engine.pull(T0 + 13_000).unwrap();

    let a_proj = &a.engine.projects().unwrap()[0];
    let b_proj = &b.engine.projects().unwrap()[0];
    assert_eq!(a_proj, b_proj);
    assert!(!a_proj.sync);
    assert_eq!(a_proj.never, vec!["*.secret", "local.db"]);

    // Turning sync back on preserves existing `never` patterns.
    a.engine
        .set_project_sync(identity, "client-portal", true, T0 + 14_000)
        .unwrap();
    a.engine.flush(T0 + 19_000, false).unwrap();
    b.engine.pull(T0 + 20_000).unwrap();
    let b_proj = &b.engine.projects().unwrap()[0];
    assert!(b_proj.sync);
    assert_eq!(b_proj.never, vec!["*.secret", "local.db"]);
}

#[test]
fn concurrent_switches_converge_by_clock_without_triggering_met() {
    let world = World::new();
    let (a, b) = two(&world);
    let identity = "github.com/elva-labs/chord";

    // Both machines switch the project on before pulling, then B switches it off
    // at a newer timestamp.
    a.engine
        .set_project_sync(identity, "chord", true, T0 + 100)
        .unwrap();
    b.engine
        .set_project_sync(identity, "chord", true, T0 + 200)
        .unwrap();
    b.engine
        .set_project_sync(identity, "chord", false, T0 + 300)
        .unwrap();

    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.flush(T0 + 5_100, false).unwrap();
    a.engine.pull(T0 + 6_000).unwrap();

    assert_eq!(a.engine.projects().unwrap(), b.engine.projects().unwrap());
    assert!(!a.engine.projects().unwrap()[0].sync);
    assert!(a.engine.met().unwrap().is_empty());
    assert!(b.engine.met().unwrap().is_empty());
}

#[test]
fn sessions_machine_switch_gates_project_sync_and_relists_when_re_enabled() {
    let world = World::new();
    let (a, b) = two(&world);
    let identity = "github.com/elva-labs/chord";

    // Machine B turns off the machine-level Sessions switch.
    b.engine.switch(Part::Sessions, false, T0 + 50).unwrap();
    assert!(!b.engine.switched_on(Part::Sessions).unwrap());

    a.engine
        .set_project_sync(identity, "chord", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();

    // Machine B pulls past the feed change without applying it.
    let pulled = b.engine.pull(T0 + 6_000).unwrap();
    assert!(!pulled.applied.contains(&"project"));
    assert!(b.engine.projects().unwrap().is_empty());

    // Turning Sessions back on relists `project` records and merges them in.
    let relisted = b.engine.switch(Part::Sessions, true, T0 + 7_000).unwrap();
    assert!(relisted.applied.contains(&"project"));
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, identity);
    assert!(projects[0].sync);
}

#[test]
fn joining_a_second_machine_takes_existing_project_records_without_a_clash() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    a.engine
        .set_project_sync("github.com/elva-labs/chord", "chord", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();

    // Machine B joins afterwards: no clash dialog, project is already on.
    let b = world.machine(3).started(T0 + 6_000);
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, "github.com/elva-labs/chord");
    assert!(projects[0].sync);
}

#[test]
fn project_record_whose_identity_does_not_match_its_keyed_hash_is_ignored() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let wrong_id = a.engine.project_id("github.com/elva-labs/chord").unwrap();
    let forged = world.record(
        "project",
        &wrong_id,
        1,
        3,
        &[
            ("identity", json!("github.com/other/repo"), stamp(T0 + 100)),
            ("name", json!("repo"), stamp(T0 + 100)),
            ("sync", json!(true), stamp(T0 + 100)),
        ],
    );
    world.server.state().put_raw(forged);

    let pulled = a.engine.pull(T0 + 200).unwrap();
    assert!(!pulled.applied.contains(&"project"));
    assert!(a.engine.projects().unwrap().is_empty());
}

#[test]
fn projects_without_a_valid_remote_cannot_identify_or_sync() {
    let scratch = Scratch::new("project-no-remote");
    let plain = scratch.join("scratch");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(identify(&plain), Err(IdentityWhy::NoRemote));

    let no_remote = scratch.join("git-no-remote");
    Repository::init(&no_remote).unwrap();
    assert_eq!(identify(&no_remote), Err(IdentityWhy::NoRemote));

    let multi = scratch.join("git-multi");
    let repo = Repository::init(&multi).unwrap();
    repo.remote("upstream", "https://github.com/acme/a.git")
        .unwrap();
    repo.remote("fork", "https://github.com/acme/b.git")
        .unwrap();
    assert_eq!(identify(&multi), Err(IdentityWhy::MultipleRemotes));

    // The engine also refuses an empty identity directly.
    let world = World::new();
    let a = world.machine(2).started(T0);
    assert!(a
        .engine
        .set_project_sync("   ", "scratch", true, T0 + 100)
        .is_err());
    assert!(a.engine.projects().unwrap().is_empty());
}
