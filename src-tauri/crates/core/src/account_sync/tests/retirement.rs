use super::world::{stamp, World, T0};
use crate::account_api::fake::machine::id;
use serde_json::json;

#[test]
fn retired_copies_resume_after_a_lost_delete_without_touching_a_move() {
    let w = World::new();
    let a = w.machine(2).started(T0);
    let file = a.engine.folder().path().join("sync.json");
    // Written by the pre-removal engine with its session, note and work
    // fixtures, a published conversation and snapshot, and a local cursor.
    std::fs::write(&file, include_bytes!("retired-sync.json")).unwrap();
    let a = a.restarted(&w);
    let put = |kind: &str, key: &str, device, fields: serde_json::Value| {
        let fields: Vec<_> = fields
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone(), stamp(T0)))
            .collect();
        w.server
            .state()
            .put_raw(w.record(kind, key, 1, device, &fields));
    };
    put(
        "work",
        "work",
        2,
        json!({"device":id(2),"snapshot":{"stream":id(9)}}),
    );
    put(
        "session",
        "copy",
        2,
        json!({"home":id(2),"stream":{"id":id(10)}}),
    );
    put("project", "project", 2, json!({"name":"one"}));
    put("note", "note", 2, json!({"notes":[]}));
    put(
        "work",
        "other",
        3,
        json!({"device":id(3),"snapshot":{"stream":id(14)}}),
    );
    put(
        "session",
        "move",
        2,
        json!({"home":id(2),"transfer":{"stream":{"id":id(17)},"snapshot":{"stream":id(16)}}}),
    );
    put(
        "session",
        "home",
        2,
        json!({"home":id(2),"movedSession":true,"title":"private","stream":{"id":id(19)}}),
    );
    put("unrelated", "keep", 2, json!({"name":"two"}));
    w.server.state().offline = true;
    assert!(a.engine.retire_copies(T0).is_err());
    assert!(!a.state().retired_copies);
    w.server.state().offline = false;
    w.server.state().lose.insert("records/session/copy".into());
    assert!(a.engine.retire_copies(T0).is_err());
    assert!(w.named("session", "copy").unwrap().deleted);
    let a = a.restarted(&w);
    a.engine.retire_copies(T0).unwrap();
    for (kind, key) in [
        ("work", "work"),
        ("session", "copy"),
        ("note", "note"),
        ("project", "project"),
    ] {
        assert!(w.named(kind, key).unwrap().deleted);
    }
    for (kind, key) in [
        ("session", "move"),
        ("session", "home"),
        ("work", "other"),
        ("unrelated", "keep"),
    ] {
        assert!(!w.named(kind, key).unwrap().deleted);
    }
    let home = w.held_named("session", "home").unwrap();
    assert!(!home.fields.contains_key("stream"));
    assert!(!home.fields.contains_key("title"));
    assert!(home.fields.contains_key("home"));
    assert_eq!(
        a.state().pending_delete_streams,
        [id(9), id(10), id(11), id(12), id(18), id(19)].into()
    );
    assert!(a
        .engine
        .claim_pending_stream_delete(id(12), T0)
        .unwrap()
        .is_none());
    assert!(a
        .engine
        .claim_pending_stream_delete(id(12), T0 + 500)
        .unwrap()
        .is_some());
    let a = a.restarted(&w);
    w.server.state().offline = true;
    a.engine.retire_copies(T0).unwrap();
    assert!(a.state().retired_copies);
}

#[test]
fn a_partially_readable_owner_record_cannot_authorize_deletion() {
    let w = World::new();
    let a = w.machine(2).started(T0);
    let work = w.record(
        "work",
        "partial",
        1,
        2,
        &[
            ("device", json!(id(2)), stamp(T0)),
            ("snapshot", json!({"stream":id(9)}), stamp(T0)),
        ],
    );
    w.server.state().put_raw(work);
    let mirror = w.held_named("work", "partial").unwrap();
    let mut fields: serde_json::Value = serde_json::from_slice(&mirror.to_json()).unwrap();
    w.server.state().put_raw(w.record(
        "session",
        "copy",
        1,
        2,
        &[
            ("home", json!(id(2)), stamp(T0)),
            ("snapshot", json!({"stream":id(9)}), stamp(T0)),
        ],
    ));
    fields["fields"]["snapshot"] = json!({"value":{"stream":id(9)}});
    w.server.state().put_raw(w.sealed(
        "work",
        "partial",
        2,
        2,
        &serde_json::to_vec(&fields).unwrap(),
    ));
    {
        let mut locked = a.engine.folder().lock().unwrap();
        locked.state.mirror_mut("work", "partial").body = mirror;
        locked.state.retiring_streams.insert(id(9));
        locked.save().unwrap();
    }
    a.engine.retire_copies(T0).unwrap();
    assert!(a.state().retirement_skipped.contains("work/partial"));
    assert!(a.state().retired_copies);
    assert!(!w.named("work", "partial").unwrap().deleted);
    assert!(w.named("session", "copy").unwrap().deleted);
    assert!(!a.state().pending_delete_streams.contains(&id(9)));
}

const TOKEN: &str = "0a1b2c3d-0000-4000-8000-00000000abcd";

fn moved_home(
    w: &World,
    a: &super::world::Machine,
    version: u64,
    home: u8,
    offered: bool,
) -> String {
    let key = a
        .engine
        .ids()
        .unwrap()
        .id(&crate::account_sync::kinds::SESSION, TOKEN);
    let mut fields = vec![
        ("token", json!(TOKEN), stamp(T0)),
        ("project", json!(key), stamp(T0)),
        ("home", json!(id(home)), stamp(T0)),
        ("movedSession", json!(true), stamp(T0)),
        ("title", json!("private"), stamp(T0)),
    ];
    if offered {
        fields.push(("transfer", json!({"from":id(home)}), stamp(T0)));
    }
    w.server
        .state()
        .put_raw(w.record("session", &key, version, 3, &fields));
    key
}

#[test]
fn archive_after_compaction_checks_the_current_home_and_offer() {
    for (home, offered) in [(2, false), (3, false), (2, true)] {
        let w = World::new();
        let a = w.machine(2).started(T0);
        let key = moved_home(&w, &a, 1, 2, false);
        a.engine.pull(T0).unwrap();
        a.engine.retire_copies(T0).unwrap();
        assert_eq!(a.state().mirror("session", &key).unwrap().version, 2);
        a.engine.archive_homes(&[TOKEN.into()]).unwrap();
        assert_eq!(a.state().archived_homes[&key], 2);
        moved_home(&w, &a, 3, home, offered);
        a.engine.retire_copies(T0 + 1).unwrap();
        assert_eq!(
            w.named("session", &key).unwrap().deleted,
            home == 2 && !offered
        );
    }
}

#[test]
fn resume_cancels_a_queued_archive_before_cleanup() {
    let w = World::new();
    let a = w.machine(2).started(T0);
    let key = moved_home(&w, &a, 1, 2, false);
    a.engine.pull(T0).unwrap();
    a.engine.archive_homes(&[TOKEN.into()]).unwrap();
    assert!(a.state().archived_homes.contains_key(&key));
    a.engine.resume_homes([TOKEN].into_iter(), T0 + 1).unwrap();
    assert!(a.state().archived_homes.is_empty());
    a.engine.retire_copies(T0 + 2).unwrap();
    assert!(!w.named("session", &key).unwrap().deleted);
}
