use std::collections::HashMap;
use std::path::PathBuf;

use super::*;
use crate::scratch::Scratch;

pub(crate) const ID: &str = "019a1111-2222-7333-8444-555566667777";
pub(crate) const BASE: &str = "019a0000-aaaa-7bbb-8ccc-dddddddddddd";
pub(crate) const OTHER: &str = "019a9999-2222-7333-8444-555566667777";
pub(crate) const REVISION: &str = "019a2222-3333-7444-8555-666677778888";

/// A rollout's name for the thread, started on the 1st of December 2026 at
/// `time`, with a revision when given.
pub(crate) fn name(id: &str, time: &str, revision: Option<&str>) -> String {
    match revision {
        Some(revision) => format!("rollout-2026-12-01T{time}-{id}_{revision}.jsonl"),
        None => format!("rollout-2026-12-01T{time}-{id}.jsonl"),
    }
}

/// A rollout's first line, for the thread run in `cwd`, starting from the
/// history of `base` when given.
pub(crate) fn first(id: &str, cwd: &str, base: Option<&str>, mode: &str) -> String {
    let mut payload = json!({
        "id": id,
        "session_id": id,
        "timestamp": "2026-12-01T10:00:00.000Z",
        "cwd": cwd,
        "runtime_workspace_roots": [cwd],
        "cli_version": "0.174.0",
        "history_mode": mode,
        "base_instructions": {"text": format!("You run in {cwd}")},
    });
    if let Some(base) = base {
        payload["history_base"] =
            json!({"thread_id": base, "end_ordinal_exclusive": 2, "end_byte_offset": 10});
    }
    format!(
        "{}\n",
        json!({"timestamp": "2026-12-01T10:00:00.000Z", "type": "session_meta", "payload": payload})
    )
}

fn home() -> Scratch {
    Scratch::new("codex-carry")
}

fn ctx<'a>(root: &'a Path, state: &'a Path, vars: &'a HashMap<String, String>) -> CarryCtx<'a> {
    CarryCtx {
        account_dir: root,
        state_dir: state,
        vars,
    }
}

fn write(root: &Path, relative: &str, text: &str) -> PathBuf {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn paths(taken: &TakenOut) -> Vec<&str> {
    taken.entries.iter().map(|e| e.path.as_str()).collect()
}

#[test]
fn a_conversation_is_its_newest_rollout_and_the_rollouts_its_history_reaches() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    let day = "sessions/2026/12/01";
    // The thread was taken back once: its first rollout and its revision,
    // whose history starts in a thread it was forked from, archived since.
    write(
        &root,
        &format!("{day}/{}", name(ID, "10-00-00", None)),
        &first(ID, "/a/repo", Some(BASE), "paginated"),
    );
    let leaf = format!("{day}/{}", name(ID, "11-00-00", Some(REVISION)));
    write(&root, &leaf, &first(ID, "/a/repo", Some(ID), "paginated"));
    let base = format!("archived_sessions/{}", name(BASE, "09-00-00", None));
    write(&root, &base, &first(BASE, "/a/repo", None, "paginated"));
    // Another thread, and Codex's own files, stay.
    write(
        &root,
        &format!("{day}/{}", name(OTHER, "10-00-00", None)),
        &first(OTHER, "/a/repo", None, "paginated"),
    );
    write(&root, "auth.json", "{}");
    write(&root, "history.jsonl", "{}\n");

    let conversation = Codex.conversation(&ctx, ID, Path::new("/a/repo")).unwrap();
    assert_eq!(conversation, conversation_of(ID).unwrap());
    let taken = Codex.take_out(&ctx, &conversation).unwrap();
    assert_eq!(taken.root, root.to_path_buf());
    assert_eq!(paths(&taken)[0], leaf);
    let mut rest = paths(&taken)[1..].to_vec();
    rest.sort();
    assert_eq!(
        rest,
        [
            base.as_str(),
            &format!("{day}/{}", name(ID, "10-00-00", None))
        ]
    );
    assert!(taken
        .entries
        .iter()
        .all(|e| e.growth == Growth::Append && e.content == Content::File));
}

#[test]
fn a_history_that_reaches_a_thread_not_here_is_not_found() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    write(
        &root,
        &format!("sessions/2026/12/01/{}", name(ID, "10-00-00", None)),
        &first(ID, "/a/repo", Some(BASE), "paginated"),
    );
    let conversation = conversation_of(ID).unwrap();
    assert!(matches!(
        Codex.take_out(&ctx, &conversation),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn ids_names_and_missing_threads_are_checked() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    for id in [
        "",
        "../auth",
        "--resume",
        ID.to_uppercase().as_str(),
        "019a1111",
    ] {
        assert!(matches!(
            Codex.conversation(&ctx, id, Path::new("/a")),
            Err(Error::InvalidPath { .. })
        ));
    }
    assert!(matches!(
        Codex.conversation(&ctx, ID, Path::new("/a")),
        Err(Error::NotFound(_))
    ));
    assert!(Codex
        .take_out(&ctx, &Conversation::new(2, json!({"id": ID})))
        .is_err());

    assert!(Rollout::parse(&name(ID, "10-00-00", None)).is_some());
    assert!(Rollout::parse(&name(ID, "10-00-00", Some(REVISION))).is_some());
    for bad in [
        format!("rollout-2026-12-01T10-00-00-{ID}.json"),
        format!("rollout-2026-12-01 10-00-00-{ID}.jsonl"),
        format!("rollout-2026-12-01T10-00-00-{ID}_x.jsonl"),
        format!("rollout-2026-12-01T10-00-00-../{ID}.jsonl"),
    ] {
        assert_eq!(Rollout::parse(&bad), None, "{bad}");
    }
    // A rollout under a folder of another date is not where Codex keeps it.
    let wrong = RelativePath::new(format!(
        "sessions/2026/11/30/{}",
        name(ID, "10-00-00", None)
    ))
    .unwrap();
    assert_eq!(rollout_at(&wrong), None);
}

#[test]
fn a_compressed_part_is_refused_with_what_to_do() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    write(
        &root,
        &format!("sessions/2026/12/01/{}", name(ID, "11-00-00", None)),
        &first(ID, "/a/repo", Some(BASE), "paginated"),
    );
    write(
        &root,
        &format!("sessions/2026/11/01/{}.zst", name(BASE, "09-00-00", None)),
        "compressed",
    );
    let error = Codex
        .take_out(&ctx, &conversation_of(ID).unwrap())
        .unwrap_err();
    assert!(error.to_string().contains("compressed"), "{error}");
}

#[cfg(unix)]
#[test]
fn linked_rollouts_and_folders_are_not_followed() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    let outside = Scratch::new("codex-carry-outside");
    let target = write(&outside, "secret.jsonl", &first(ID, "/a", None, "legacy"));
    std::fs::create_dir_all(root.join("sessions/2026/12/01")).unwrap();
    std::os::unix::fs::symlink(
        &target,
        root.join(format!(
            "sessions/2026/12/01/{}",
            name(ID, "10-00-00", None)
        )),
    )
    .unwrap();
    assert!(matches!(
        Codex.conversation(&ctx, ID, Path::new("/a")),
        Err(Error::NotFound(_))
    ));
    std::fs::create_dir_all(outside.join("01")).unwrap();
    std::fs::rename(&target, outside.join("01").join(name(ID, "10-00-00", None))).unwrap();
    std::fs::remove_dir_all(root.join("sessions/2026/12")).unwrap();
    std::fs::create_dir_all(root.join("sessions/2026/12")).unwrap();
    std::os::unix::fs::symlink(outside.join("01"), root.join("sessions/2026/12/01")).unwrap();
    assert!(matches!(
        Codex.conversation(&ctx, ID, Path::new("/a")),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn the_index_names_the_newest_rollout_when_it_is_under_this_home() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    let day = "sessions/2026/12/01";
    let older = format!("{day}/{}", name(ID, "10-00-00", None));
    write(&root, &older, &first(ID, "/a/repo", None, "legacy"));
    write(
        &root,
        &format!("{day}/{}", name(ID, "11-00-00", Some(REVISION))),
        &first(ID, "/a/repo", Some(ID), "paginated"),
    );
    // Codex's index names the first rollout: it is the thread's.
    let db = rusqlite::Connection::open(root.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads (id TEXT, rollout_path TEXT)")
        .unwrap();
    db.execute(
        "INSERT INTO threads VALUES (?1, ?2)",
        [ID, &root.join(&older).to_string_lossy()],
    )
    .unwrap();
    drop(db);
    let taken = Codex.take_out(&ctx, &conversation_of(ID).unwrap()).unwrap();
    assert_eq!(paths(&taken), [older.as_str()]);
}

#[test]
fn a_thread_codex_resumes_from_a_rollout_older_than_one_carried_is_refused() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    let day = "sessions/2026/12/01";
    let later_revision = "019a3333-4444-7555-8666-777788889999";
    write(
        &root,
        &format!("{day}/{}", name(ID, "10-00-00", None)),
        &first(ID, "/a/repo", None, "paginated"),
    );
    let indexed = format!("{day}/{}", name(ID, "11-00-00", Some(REVISION)));
    write(
        &root,
        &indexed,
        &first(ID, "/a/repo", Some(ID), "paginated"),
    );
    write(
        &root,
        &format!("{day}/{}", name(ID, "12-00-00", Some(later_revision))),
        &first(ID, "/a/repo", Some(ID), "paginated"),
    );
    let db = rusqlite::Connection::open(root.join("state_5.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads (id TEXT, rollout_path TEXT)")
        .unwrap();
    db.execute(
        "INSERT INTO threads VALUES (?1, ?2)",
        [ID, &root.join(&indexed).to_string_lossy()],
    )
    .unwrap();
    drop(db);
    let refused = Codex
        .take_out(&ctx, &conversation_of(ID).unwrap())
        .unwrap_err();
    assert!(matches!(refused, Error::Failed(_)), "{refused}");
    assert!(
        refused.to_string().contains("Fork it in Codex"),
        "{refused}"
    );
}

#[test]
fn placing_is_refused_across_versions_and_formats_chord_cannot_vouch_for() {
    let place = |from: (&str, Option<&str>), here: (&str, Option<&str>)| {
        let version = |(release, format): (&str, Option<&str>)| Version {
            release: release.into(),
            format: format.map(str::to_string),
        };
        Codex.can_place(&version(from), &version(here))
    };
    let state = Some(KNOWN_STATE);
    assert_eq!(place(("0.174.0", state), ("0.174.0", state)), CanPlace::Yes);
    assert_eq!(place(("0.170.0", state), ("0.174.0", None)), CanPlace::Yes);
    assert_eq!(place(("0.120.0", None), ("0.174.0", state)), CanPlace::Yes);
    assert!(matches!(
        place(("0.175.0", state), ("0.174.0", state)),
        CanPlace::Warn(_)
    ));
    assert!(matches!(
        place(("0.174.0", state), ("0.167.9", state)),
        CanPlace::No(_)
    ));
    assert!(matches!(
        place(("0.180.0", Some("state_6")), ("0.180.0", state)),
        CanPlace::No(_)
    ));
    assert!(matches!(
        place(("0.174.0", state), ("0.180.0", Some("state_6"))),
        CanPlace::No(_)
    ));
    assert!(matches!(
        place(("0.174.x", state), ("0.174.0", state)),
        CanPlace::No(_)
    ));
    assert_eq!(place(("dev", state), ("dev", state)), CanPlace::Yes);
}

#[cfg(unix)]
#[test]
fn the_version_names_codex_s_release_and_the_generation_of_its_state() {
    let root = home();
    let state = Scratch::new("codex-carry-state");
    let bin = Scratch::new("codex-carry-bin");
    crate::executable::write(
        bin.join("codex"),
        "#!/bin/sh\nprintf 'codex-cli 0.174.0\\n'\n",
    )
    .unwrap();
    let vars = HashMap::from([("PATH".into(), bin.to_string_lossy().to_string())]);
    let ctx = ctx(&root, &state, &vars);
    assert_eq!(
        Carry::version(&Codex, &ctx).unwrap(),
        Version::new("0.174.0")
    );
    std::fs::write(root.join("state_5.sqlite"), b"").unwrap();
    assert_eq!(
        Carry::version(&Codex, &ctx).unwrap(),
        Version {
            release: "0.174.0".into(),
            format: Some(KNOWN_STATE.into()),
        }
    );
    let none = HashMap::from([("PATH".into(), state.to_string_lossy().to_string())]);
    assert!(matches!(
        Carry::version(&Codex, &CarryCtx { vars: &none, ..ctx }),
        Err(Error::Unavailable(_))
    ));
}

#[test]
fn codex_says_it_carries_and_gives_its_carrier() {
    assert!(Codex.describe().caps.carries);
    assert!(Codex.carry().is_some());
}

#[test]
fn a_fresh_thread_without_a_rollout_leaves_the_previous_one_for_a_move() {
    let root = home();
    let state = Scratch::new("move-codex");
    let vars = HashMap::new();
    let ctx = ctx(&root, &state, &vars);
    write(
        &root,
        &format!("sessions/2026/12/01/{}", name(ID, "10-00-00", None)),
        &first(ID, "/a", None, "paginated"),
    );
    assert!(matches!(
        Codex.conversation(&ctx, OTHER, Path::new("/a")),
        Err(Error::NotFound(_))
    ));
    assert!(Codex.conversation(&ctx, ID, Path::new("/a")).is_ok());
}
