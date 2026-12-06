//! The `project` record kind: keyed project identities, switching sync on and
//! off across machines, field-by-field merges, the Sessions machine switch,
//! and projects with no remote.

use git2::Repository;
use serde_json::json;

use super::world::{stamp, value_of, Machine, World, T0};
use crate::account_sync::kinds::Part;
use crate::account_sync::Why;
use crate::project::{identify, IdentityWhy, ProjectIdentity};
use crate::scratch::Scratch;

fn two(world: &World) -> (Machine, Machine) {
    let a = world.machine(2).started(T0);
    let b = world.machine(3).started(T0 + 1);
    (a, b)
}

fn pid(remote: &str) -> ProjectIdentity {
    ProjectIdentity::new(remote, None).unwrap()
}

#[test]
fn switching_a_project_on_and_off_syncs_across_two_machines_with_an_opaque_id() {
    let world = World::new();
    let (a, b) = two(&world);

    // Two machines open the same repo in different local folders with
    // differently spelled remote URLs (HTTPS vs SSH, mixed case) and reach the
    // same structured identity and keyed hash id.
    let dir_a = Scratch::new("project-sync-a");
    let repo_a = Repository::init(&dir_a).unwrap();
    repo_a
        .remote("origin", "https://GitHub.com/Elva-Labs/Chord.git")
        .unwrap();

    let dir_b = Scratch::new("project-sync-b");
    let repo_b = Repository::init(&dir_b).unwrap();
    repo_b
        .remote("origin", "git@github.com:elva-labs/chord/")
        .unwrap();

    let id_a = identify(&dir_a).unwrap();
    let id_b = identify(&dir_b).unwrap();
    assert_eq!(id_a, pid("github.com/elva-labs/chord"));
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
    assert_eq!(rec.identity, pid("github.com/elva-labs/chord"));
    assert_eq!(rec.display, "github.com/elva-labs/chord");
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
        json!({ "remote": "github.com/elva-labs/chord" })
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
    assert_eq!(b_projects[0].identity, pid("github.com/elva-labs/chord"));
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
fn subfolder_and_remote_with_matching_path_have_distinct_project_records() {
    let world = World::new();
    let a = world.machine(2).started(T0);

    let sub_root = Scratch::new("project-hash-sub");
    let repo_sub = Repository::init(&sub_root).unwrap();
    repo_sub.remote("origin", "git@host:team/repo.git").unwrap();
    let sub_dir = sub_root.join("apps/web");
    std::fs::create_dir_all(&sub_dir).unwrap();

    let hash_root = Scratch::new("project-hash-literal");
    let repo_hash = Repository::init(&hash_root).unwrap();
    repo_hash
        .remote("origin", "git@host:team/repo/apps/web.git")
        .unwrap();

    let id_sub = identify(&sub_dir).unwrap();
    let id_hash = identify(&hash_root).unwrap();
    assert_ne!(id_sub, id_hash);
    assert_ne!(
        a.engine.project_id(&id_sub).unwrap(),
        a.engine.project_id(&id_hash).unwrap()
    );

    a.engine
        .set_project_sync(&id_sub, "web", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    let projects = a.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, id_sub);
    assert_eq!(projects[0].display, "git@host/~/team/repo.git · apps/web");
}

#[test]
fn non_forge_git_suffix_repositories_stay_distinct_project_records() {
    let world = World::new();
    let a = world.machine(2).started(T0);

    let plain_dir = Scratch::new("project-nonforge-plain");
    let repo_plain = Repository::init(&plain_dir).unwrap();
    repo_plain.remote("origin", "alice@host:/srv/repo").unwrap();

    let git_dir = Scratch::new("project-nonforge-dotgit");
    let repo_git = Repository::init(&git_dir).unwrap();
    repo_git
        .remote("origin", "alice@host:/srv/repo.git")
        .unwrap();

    let id_plain = identify(&plain_dir).unwrap();
    let id_git = identify(&git_dir).unwrap();
    assert_ne!(id_plain, id_git);
    assert_ne!(
        a.engine.project_id(&id_plain).unwrap(),
        a.engine.project_id(&id_git).unwrap()
    );

    // Switching `/srv/repo` on does not switch `/srv/repo.git` on.
    a.engine
        .set_project_sync(&id_plain, "repo", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    let projects = a.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, id_plain);
    assert!(projects[0].sync);
}

#[test]
fn concurrent_field_updates_on_a_project_merge_field_by_field() {
    let world = World::new();
    let (a, b) = two(&world);
    let identity = pid("github.com/acme/client-portal");

    // Machine A turns sync on and Machine B pulls.
    a.engine
        .set_project_sync(&identity, "client-portal", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();
    b.engine.pull(T0 + 6_000).unwrap();

    // Without syncing between them: Machine A adds `never` patterns while
    // Machine B switches `sync` off.
    a.engine
        .set_project_never(
            &identity,
            &["*.secret".to_string(), "local.db".to_string()],
            T0 + 7_000,
        )
        .unwrap();
    b.engine
        .set_project_sync(&identity, "client-portal", false, T0 + 7_100)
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
        .set_project_sync(&identity, "client-portal", true, T0 + 14_000)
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
    let identity = pid("github.com/elva-labs/chord");

    // Both machines switch the project on before pulling, then B switches it off
    // at a newer timestamp.
    a.engine
        .set_project_sync(&identity, "chord", true, T0 + 100)
        .unwrap();
    b.engine
        .set_project_sync(&identity, "chord", true, T0 + 200)
        .unwrap();
    b.engine
        .set_project_sync(&identity, "chord", false, T0 + 300)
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
fn sessions_machine_switch_gates_project_sync_inbound_outbound_and_relists_when_re_enabled() {
    let world = World::new();
    let (a, b) = two(&world);
    let identity = pid("github.com/elva-labs/chord");

    // Machine B turns off the machine-level Sessions switch.
    b.engine.switch(Part::Sessions, false, T0 + 50).unwrap();
    assert!(!b.engine.switched_on(Part::Sessions).unwrap());

    // A pending project write on a machine with Sessions off stays unsent.
    let pending_id = pid("github.com/acme/pending-local");
    b.engine
        .set_project_sync(&pending_id, "pending-local", true, T0 + 60)
        .unwrap();
    assert_eq!(b.engine.next_write().unwrap(), None);
    assert!(b.engine.flush(T0 + 5_000, true).unwrap().is_empty());
    assert!(world.live("project").is_empty());

    a.engine
        .set_project_sync(&identity, "chord", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();

    // Machine B pulls past the feed change without applying it.
    let pulled = b.engine.pull(T0 + 6_000).unwrap();
    assert!(!pulled.applied.contains(&"project"));
    assert_eq!(
        b.engine
            .projects()
            .unwrap()
            .iter()
            .map(|p| &p.identity)
            .collect::<Vec<_>>(),
        vec![&pending_id]
    );

    // Turning Sessions back on relists `project` records and lets pending writes flush.
    let relisted = b.engine.switch(Part::Sessions, true, T0 + 7_000).unwrap();
    assert!(relisted.applied.contains(&"project"));
    assert_eq!(b.engine.flush(T0 + 12_000, false).unwrap(), vec!["project"]);
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 2);
    assert!(projects.iter().any(|p| p.identity == identity && p.sync));
    assert!(projects.iter().any(|p| p.identity == pending_id && p.sync));
    assert_eq!(world.live("project").len(), 2);
}

#[test]
fn joining_a_second_machine_takes_existing_project_records_without_a_clash() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let identity = pid("github.com/elva-labs/chord");
    a.engine
        .set_project_sync(&identity, "chord", true, T0 + 100)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();

    // Machine B joins afterwards: no clash dialog, project is already on.
    let b = world.machine(3).started(T0 + 6_000);
    let projects = b.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, identity);
    assert!(projects[0].sync);
}

#[test]
fn mismatched_project_body_is_rejected_before_clock_or_merge_on_feed_listing_and_conflict() {
    let world = World::new();
    let a = world.machine(2).started(T0);
    let id_a_val = pid("github.com/elva-labs/chord");
    let id_b_val = pid("github.com/other/forged");
    let record_id = a.engine.project_id(&id_a_val).unwrap();

    // Populate a valid mirror for A with sync = false and a custom `never` list.
    a.engine
        .set_project_sync(&id_a_val, "chord", true, T0 + 100)
        .unwrap();
    a.engine
        .set_project_never(&id_a_val, &["*.secret".to_string()], T0 + 150)
        .unwrap();
    a.engine
        .set_project_sync(&id_a_val, "chord", false, T0 + 200)
        .unwrap();
    assert_eq!(a.engine.flush(T0 + 5_000, false).unwrap(), vec!["project"]);
    let before_projects = a.engine.projects().unwrap();
    let before_mirror = a.state().mirror("project", &record_id).unwrap().clone();
    let before_clock = a.state().clock;
    assert_eq!(before_projects.len(), 1);
    assert!(!before_projects[0].sync);
    assert_eq!(before_projects[0].never, vec!["*.secret"]);

    // 1. Feed path: older mismatched identity clock + newer sync/name clocks.
    let forged_older_id = world.record(
        "project",
        &record_id,
        2,
        3,
        &[
            (
                "identity",
                json!({ "remote": id_b_val.remote() }),
                stamp(T0 + 50),
            ),
            ("name", json!("evil"), stamp(T0 + 10_000)),
            ("sync", json!(true), stamp(T0 + 10_000)),
            ("never", json!([]), stamp(T0 + 10_000)),
        ],
    );
    world.server.state().put_raw(forged_older_id);
    let pulled = a.engine.pull(T0 + 6_000).unwrap();
    assert!(!pulled.applied.contains(&"project"));
    assert_eq!(pulled.skipped.len(), 1);
    assert_eq!(pulled.skipped[0].why, Why::WrongId);
    assert_eq!(a.engine.projects().unwrap(), before_projects);
    assert_eq!(
        a.state().mirror("project", &record_id).unwrap(),
        &before_mirror
    );
    assert_eq!(a.state().clock, before_clock);

    // 2. Feed path: newer mismatched identity clock (must not hide A or advance clock).
    let forged_newer_id = world.record(
        "project",
        &record_id,
        3,
        3,
        &[
            (
                "identity",
                json!({ "remote": id_b_val.remote() }),
                stamp(T0 + 20_000),
            ),
            ("name", json!("evil"), stamp(T0 + 20_000)),
            ("sync", json!(true), stamp(T0 + 20_000)),
        ],
    );
    world.server.state().put_raw(forged_newer_id);
    let pulled = a.engine.pull(T0 + 6_500).unwrap();
    assert!(!pulled.applied.contains(&"project"));
    assert_eq!(pulled.skipped.len(), 1);
    assert_eq!(pulled.skipped[0].why, Why::WrongId);
    assert_eq!(a.engine.projects().unwrap(), before_projects);
    assert_eq!(
        a.state().mirror("project", &record_id).unwrap(),
        &before_mirror
    );
    assert_eq!(a.state().clock, before_clock);

    // 3. Listing path: relisting while server holds forged version 3 leaves A intact
    //    and does not treat the skipped record as deleted.
    a.engine.switch(Part::Sessions, false, T0 + 7_000).unwrap();
    let relisted = a.engine.switch(Part::Sessions, true, T0 + 7_100).unwrap();
    assert!(!relisted.applied.contains(&"project"));
    assert_eq!(relisted.skipped.len(), 1);
    assert_eq!(relisted.skipped[0].why, Why::WrongId);
    assert_eq!(a.engine.projects().unwrap(), before_projects);
    assert_eq!(
        a.state().mirror("project", &record_id).unwrap(),
        &before_mirror
    );
    assert_eq!(a.state().clock, before_clock);

    // 4. Conflict path (newer mismatched clock): local update hits 409 against forged v3,
    //    rejects forged fields and clocks, updates only transport version, and writes valid v4.
    a.engine
        .set_project_never(
            &id_a_val,
            &["*.secret".to_string(), "local.db".to_string()],
            T0 + 7_200,
        )
        .unwrap();
    let clock_before_flush = a.state().clock;
    assert_eq!(a.engine.flush(T0 + 10_000, false).unwrap(), vec!["project"]);
    let after_conflict = a.engine.projects().unwrap();
    assert_eq!(after_conflict.len(), 1);
    assert_eq!(after_conflict[0].identity, id_a_val);
    assert_eq!(after_conflict[0].name, "chord");
    assert!(!after_conflict[0].sync);
    assert_eq!(after_conflict[0].never, vec!["*.secret", "local.db"]);
    // Clock stayed at local time; never observed the forged record's T0 + 20_000 stamp.
    assert_eq!(a.state().clock, clock_before_flush);
    assert_eq!(a.state().mirror("project", &record_id).unwrap().version, 4);

    // 5. Conflict path (older mismatched identity clock + newer sync clock): same protection.
    let forged_conflict_older = world.record(
        "project",
        &record_id,
        5,
        3,
        &[
            (
                "identity",
                json!({ "remote": id_b_val.remote() }),
                stamp(T0 + 50),
            ),
            ("name", json!("evil-2"), stamp(T0 + 30_000)),
            ("sync", json!(true), stamp(T0 + 30_000)),
        ],
    );
    world.server.state().put_raw(forged_conflict_older);
    a.engine
        .set_project_never(&id_a_val, &["*.secret".to_string()], T0 + 11_000)
        .unwrap();
    let clock_before_flush_2 = a.state().clock;
    assert_eq!(a.engine.flush(T0 + 14_000, false).unwrap(), vec!["project"]);
    let after_conflict_2 = a.engine.projects().unwrap();
    assert_eq!(after_conflict_2.len(), 1);
    assert_eq!(after_conflict_2[0].identity, id_a_val);
    assert_eq!(after_conflict_2[0].name, "chord");
    assert!(!after_conflict_2[0].sync);
    assert_eq!(after_conflict_2[0].never, vec!["*.secret"]);
    assert_eq!(a.state().clock, clock_before_flush_2);
    assert_eq!(a.state().mirror("project", &record_id).unwrap().version, 6);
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

    // The IPC/serde boundary refuses empty, credential-bearing, raw-URL, and
    // malformed identities before they can reach the engine.
    for bad in [
        json!({ "remote": "   " }),
        json!({ "remote": "ssh://alice:secret@host/repo" }),
        json!({ "remote": "alice:secret@host/repo" }),
        json!({ "remote": "https://user:token@github.com/acme/repo.git" }),
        json!({ "remote": "git@github.com:acme/repo.git" }),
        json!({ "remote": "alice@bob@host/repo" }),
        json!({ "remote": "ssh.github.com:443/acme/repo" }),
    ] {
        assert!(
            serde_json::from_value::<ProjectIdentity>(bad.clone()).is_err(),
            "IPC deserialisation must reject {bad}"
        );
    }
}

#[test]
fn credential_bearing_incoming_project_records_never_enter_mirror_or_pending_writes() {
    let world = World::new();
    let a = world.machine(2).started(T0);

    // Compute the exact HMAC id a rogue peer with the account key would derive
    // for a credential-bearing raw URL remote, so only canonical validation can
    // stop it at the incoming-record boundary.
    let bad_remote = "ssh://alice:secret@host/repo";
    let bad_id = world.raw_project_id(bad_remote);

    let seal_bad = |id: &str, version: u64, ts: u64| {
        world.record(
            "project",
            id,
            version,
            9,
            &[
                ("identity", json!({ "remote": bad_remote }), stamp(ts)),
                ("name", json!("leaked"), stamp(ts)),
                ("sync", json!(true), stamp(ts)),
            ],
        )
    };

    // 1. Feed path: reject credential-bearing record even with matching id hash.
    world.server.state().put_raw(seal_bad(&bad_id, 1, T0 + 500));
    let pulled = a.engine.pull(T0 + 600).unwrap();
    assert!(!pulled.applied.contains(&"project"));
    assert_eq!(pulled.skipped.len(), 1);
    assert_eq!(pulled.skipped[0].why, Why::WrongId);
    assert!(a.engine.projects().unwrap().is_empty());
    assert!(a.state().mirror("project", &bad_id).is_none());

    // 2. Listing path (fresh machine joining): reject credential-bearing record.
    let b = world.machine(3).started(T0 + 700);
    assert!(b.engine.projects().unwrap().is_empty());
    assert!(b.state().mirror("project", &bad_id).is_none());

    // 3. Conflict path: a legitimate mirror hit with a credential-bearing
    // conflict keeps its own identity and never stores the credential.
    let good = pid("github.com/elva-labs/chord");
    let good_id = a.engine.project_id(&good).unwrap();
    a.engine
        .set_project_sync(&good, "chord", true, T0 + 1_000)
        .unwrap();
    a.engine.flush(T0 + 5_000, false).unwrap();

    world
        .server
        .state()
        .put_raw(seal_bad(&good_id, 2, T0 + 9_000));
    a.engine
        .set_project_sync(&good, "chord", false, T0 + 6_000)
        .unwrap();
    a.engine.flush(T0 + 10_000, false).unwrap();

    let state_json = serde_json::to_string(&a.state()).unwrap();
    assert!(
        !state_json.contains("secret"),
        "mirror/pending leaked credential: {state_json}"
    );
    assert!(
        !state_json.contains("ssh://"),
        "mirror/pending leaked raw scheme: {state_json}"
    );
    let projects = a.engine.projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].identity, good);
    assert!(!projects[0].sync);
}
