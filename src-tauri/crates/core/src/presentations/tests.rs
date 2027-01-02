use super::*;
use crate::{
    account_crypto::wire::Platform, caller::RelayDevice, protocol::dispatch_by, scratch::Scratch,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::sync::Arc;

struct Desk {
    home: Scratch,
    core: Core,
    folder: PathBuf,
}

impl Desk {
    fn new() -> Self {
        crate::scratch::isolate();
        let home = Scratch::new("presentations");
        let folder = home.join("project");
        fs::create_dir_all(folder.join("sub")).unwrap();
        let core = Core::in_home(
            Arc::new(crate::events::testing::Recorder::default()),
            home.path().to_owned(),
        );
        let desk = Self {
            home,
            core,
            folder: dunce::canonicalize(folder).unwrap(),
        };
        desk.hold();
        desk
    }

    fn hold(&self) {
        self.core.sessions_held_here(
            vec!["t", "other"]
                .into_iter()
                .map(|token| {
                    serde_json::from_value(json!({
            "token":token,"project":self.folder,"harness":"claude-code","conversation":token
        })).unwrap()
                })
                .collect(),
        );
    }

    fn put(&self, name: &str, data: impl AsRef<[u8]>) {
        fs::write(self.folder.join(name), data).unwrap();
    }

    fn present(&self, names: &[&str], caption: &str) -> Value {
        present(
            self.home.path(),
            &show::PresentRequest {
                session: Some("t".into()),
                cwd: self.folder.display().to_string(),
                caption: Some(caption.into()),
                files: names
                    .iter()
                    .map(|name| self.folder.join(name).display().to_string())
                    .collect(),
            },
        )
        .unwrap();
        let rows = self
            .ask("phone_presentations", json!({"token":"t"}), "one")
            .unwrap();
        json!({"token":"t","id":rows[0]["id"],"index":0,"offset":0})
    }

    fn ask(&self, method: &str, params: Value, client: &str) -> Result<Value, String> {
        caller::from_device(
            Some(RelayDevice {
                id: [7; 16].into(),
                platform: Some(Platform::Android),
            }),
            || {
                dispatch_by(
                    &self.core,
                    method,
                    params,
                    Some(caller::By {
                        client: client.into(),
                        ..Default::default()
                    }),
                    |_| Box::new(|_| true),
                )
            },
        )
    }

    fn read(&self, params: &Value) -> Result<Value, String> {
        self.ask("phone_presented_file", params.clone(), "one")
    }
}

#[test]
fn media_collapses_sets_but_history_keeps_each_call_and_stable_indices() {
    let desk = Desk::new();
    let names = ["one.png", "two.md", "three.mmd", "four.html", "five.pdf"];
    for name in names {
        desk.put(name, "abc");
    }
    let first = desk.present(&names, "first");
    desk.put("middle.md", "123");
    desk.present(&["middle.md"], "middle");
    let mut reversed = names;
    reversed.reverse();
    let last = desk.present(&reversed, "last");
    let list = || {
        desk.ask("phone_presentations", json!({"token":"t"}), "two")
            .unwrap()
    };
    let rows = list();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["caption"], "last");
    assert_eq!(rows[1]["caption"], "middle");
    assert_eq!(rows[0]["id"], last["id"]);
    assert!(!rows.to_string().contains("project"));
    let history = desk
        .ask(
            "phone_presentations",
            json!({"token":"t","history":true}),
            "one",
        )
        .unwrap();
    assert_eq!(history[0]["id"], first["id"]);
    assert_eq!(history[2]["id"], last["id"]);
    assert!(history[0]["at"].is_u64());
    for (i, kind) in ["image", "document", "diagram", "page", "unsupported"]
        .iter()
        .enumerate()
    {
        assert_eq!(
            history[0]["files"][i],
            json!({"index":i,"kind":kind,"name":names[i],"size":3})
        );
    }
    assert_eq!(desk.read(&last).unwrap_err(), INVALID);
    fs::remove_file(desk.folder.join("five.pdf")).unwrap();
    assert_eq!(list()[0]["files"][0]["index"], 1);
    fs::remove_file(desk.folder.join("middle.md")).unwrap();
    assert_eq!(list().as_array().unwrap().len(), 1);
}

#[test]
fn parts_are_sequential_and_bound_to_the_connection_and_held_session() {
    let desk = Desk::new();
    let data = vec![43; PART * 2 + 1];
    desk.put("one.png", &data);
    desk.put("two.md", "doc");
    let mut p = desk.present(&["one.png", "two.md"], "parts");
    let mut bad = p.clone();
    for (field, v) in [
        ("token", json!("other")),
        ("index", json!(2)),
        ("id", json!("other")),
        ("offset", json!(1)),
        ("offset", json!(PART)),
        ("project", json!("/tmp")),
    ] {
        bad.clone_from(&p);
        bad[field] = v;
        assert!(desk.read(&bad).is_err());
    }
    let first = desk.read(&p).unwrap();
    assert_eq!(first["total"], data.len());
    assert_eq!(first["data"].as_str().unwrap().len(), 32768);

    p["offset"] = json!(PART);
    assert_eq!(
        desk.ask("phone_presented_file", p.clone(), "two")
            .unwrap_err(),
        EXPIRED
    );
    desk.core.sessions_held_here(vec![]);
    assert_eq!(desk.read(&p).unwrap_err(), UNAVAILABLE);
    desk.hold();
    let second = desk.read(&p).unwrap();
    assert_eq!(desk.read(&p).unwrap_err(), EXPIRED);
    p["offset"] = json!(2 * PART);
    let last = desk.read(&p).unwrap();
    let joined = [first, second, last]
        .iter()
        .map(|v| v["data"].as_str().unwrap())
        .collect::<String>();
    assert_eq!(STANDARD.decode(joined).unwrap(), data);
    assert_eq!(desk.read(&p).unwrap_err(), EXPIRED);
}

#[test]
fn pages_and_documents_allow_only_plain_relative_paths_and_their_own_types() {
    let desk = Desk::new();
    for name in [
        "index.html",
        "photo.jpg",
        "sub/x.css",
        "sub/x.png",
        "font.woff2",
        "x.js",
        "x.mp4",
        "x.mp3",
        ".secret.png",
        "x.json",
        "x.md",
        "%2e.png",
    ] {
        desk.put(name, "abc");
    }
    let mut p = desk.present(&["index.html", "x.md", ".secret.png", "photo.jpg"], "page");
    for name in ["sub/x.css", "sub/x.png", "font.woff2", "x.mp4", "x.mp3"] {
        p["path"] = json!(name);
        assert_eq!(desk.read(&p).unwrap()["data"], "YWJj");
    }
    for name in [
        "",
        "..",
        "../x.png",
        "sub/../font.woff2",
        "sub//x.png",
        "sub/./x.png",
        "/sub/x.png",
        "C:/sub/x.png",
        "sub\\x.png",
        ".secret.png",
        ".git/x.png",
        "%2e.png",
        "%252e%252e/x.png",
        "sub%2fx.png",
        "x.js",
        "../x.mp4",
        ".private.mp3",
        "x.json",
        "x.md",
        "sub",
        "x\0.png",
    ] {
        p["path"] = json!(name);
        for index in [0, 1] {
            p["index"] = json!(index);
            assert!(desk.read(&p).is_err(), "{index}: {name}");
        }
    }
    p["index"] = json!(1);
    for name in ["photo.jpg", "sub/x.png"] {
        p["path"] = json!(name);
        assert_eq!(desk.read(&p).unwrap()["data"], "YWJj");
    }
    for name in ["sub/x.css", "font.woff2", "x.mp4", "x.mp3"] {
        p["path"] = json!(name);
        assert_eq!(desk.read(&p).unwrap_err(), INVALID);
    }
    p["path"] = json!("sub/x.png");
    p["index"] = json!(3);
    assert!(desk.read(&p).is_err());
    p["index"] = json!(2);
    p["path"] = Value::Null;
    assert!(desk.read(&p).is_err());
}

#[test]
fn missing_and_oversized_files_are_refused_even_on_a_cache_check() {
    let desk = Desk::new();
    desk.put("doc.md", "old");
    let mut p = desk.present(&["doc.md"], "words");
    p["knownDigest"] = json!(digest(b"old"));
    File::create(desk.folder.join("doc.md"))
        .unwrap()
        .set_len(show::MEDIA_CAP + 1)
        .unwrap();
    assert_eq!(desk.read(&p).unwrap_err(), LARGE);
    fs::remove_file(desk.folder.join("doc.md")).unwrap();
    assert_eq!(desk.read(&p).unwrap_err(), show::GONE);
    File::create(desk.folder.join("large.png"))
        .unwrap()
        .set_len(show::MEDIA_CAP + 1)
        .unwrap();
    let large = desk.present(&["large.png"], "large");
    assert_eq!(desk.read(&large).unwrap_err(), LARGE);
    desk.put("large.png", "new");
    let small = desk.read(&large).unwrap();
    assert_eq!(small["data"], "bmV3");
    assert_eq!(small["changed"], true);
}

#[cfg(unix)]
#[test]
fn links_special_files_and_replacements_cannot_redirect_a_read() {
    use std::os::unix::fs::symlink;
    let desk = Desk::new();
    desk.put("page.html", "page");
    desk.put("sub/x.png", "inside");
    desk.put(".hidden.png", "hidden");
    desk.put("../outside.png", "outside");
    symlink("sub/x.png", desk.folder.join("inside.png")).unwrap();
    symlink("sub", desk.folder.join("alias")).unwrap();
    symlink("../outside.png", desk.folder.join("link.png")).unwrap();
    symlink(".hidden.png", desk.folder.join("hidden.png")).unwrap();
    assert!(std::process::Command::new("mkfifo")
        .arg(desk.folder.join("pipe.png"))
        .status()
        .unwrap()
        .success());
    desk.put("notes.md", "doc");
    let mut p = desk.present(&["page.html", "notes.md"], "page");
    for name in [
        "link.png",
        "inside.png",
        "alias/x.png",
        "hidden.png",
        "pipe.png",
    ] {
        p["path"] = json!(name);
        for index in [0, 1] {
            p["index"] = json!(index);
            assert!(desk.read(&p).is_err(), "{index}: {name}");
        }
    }
    p["index"] = json!(0);
    let path = resource(&desk.folder.join("page.html"), "sub/x.png").unwrap();
    let pinned = open(&path).unwrap();
    fs::rename(&path, desk.folder.join("old.png")).unwrap();
    desk.put("sub/x.png", "secret");
    assert!(check(&pinned, &path).is_err());
    fs::rename(desk.folder.join("sub"), desk.folder.join("was")).unwrap();
    symlink("was", desk.folder.join("sub")).unwrap();
    assert!(open(&path).is_err());
    p["path"] = json!("sub/x.png");
    assert!(desk.read(&p).is_err());
    fs::rename(
        desk.folder.join("page.html"),
        desk.folder.join("original.html"),
    )
    .unwrap();
    symlink("original.html", desk.folder.join("page.html")).unwrap();
    p["path"] = Value::Null;
    p["knownDigest"] = json!(digest(b"page"));
    assert!(desk.read(&p).is_err());
}

#[test]
fn held_history_names_each_call_without_exposing_its_location() {
    let desk = Desk::new();
    let work = desk.home.join("work");
    let folder = crate::claude_records::directory_for(&work, &desk.folder);
    fs::create_dir_all(&folder).unwrap();
    let entry = json!({"type":"user","uuid":"u-1","parentUuid":null,"message":{"role":"user","content":"<task-notification>done</task-notification>"}});
    let tools = json!({"type":"assistant","uuid":"a-1","parentUuid":"u-1","message":{"role":"assistant","id":"a","content":[
        {"type":"tool_use","id":"a","name":"mcp__chord__present","input":{"files":["/private/file.png"]}},
        {"type":"tool_use","id":"b","name":"present","input":{"note":"other tool"}}
    ]}});
    fs::write(folder.join("t.jsonl"), format!("{entry}\n{tools}\n")).unwrap();
    desk.core
        .settings_set(&json!({"accounts":{"list":{"Work":{"directories":{"claude-code":work}}}}}))
        .unwrap();
    desk.core.sessions_held_here(vec![serde_json::from_value(json!({
        "token":"t","project":desk.folder,"harness":"claude-code","conversation":"t","harnessAccount":"Work"
    })).unwrap()]);
    desk.put("page.html", "test");
    let first = desk.present(&["page.html"], "first");
    let last = desk.present(&["page.html"], "last");
    let files = ["one.png", "two.png", "three.png"].map(|name| {
        desk.put(name, "image");
        desk.folder.join(name).display().to_string()
    });
    present_from(
        desk.home.path(),
        &show::PresentRequest {
            session: Some("t".into()),
            cwd: desk.folder.display().to_string(),
            caption: None,
            files: files.into(),
        },
        Some("a"),
    )
    .unwrap();
    for params in [json!({"heldToken":"t"}), json!({"heldToken":"t","part":{}})] {
        let legacy = desk
            .ask("integrated_history", params.clone(), "one")
            .unwrap();
        assert!(legacy.get("presentations").is_none());
        let mut params = params;
        params["can"] = json!(["phonePresentations"]);
        let reply = desk.ask("integrated_history", params, "one").unwrap();
        assert!(reply["items"].to_string().contains("/private/file.png"));
        assert!(reply["items"].to_string().contains("other tool"));
        assert_eq!(reply["presentations"][0]["id"], first["id"]);
        assert_eq!(reply["presentations"][1]["id"], last["id"]);
        assert_eq!(reply["presentations"][0]["call"], Value::Null);
        let row = &reply["presentations"][2];
        assert_eq!(row["call"], "a");
        assert!(row["caption"].is_null());
        assert_eq!(row["files"].as_array().unwrap().len(), 3);
        assert!(!reply["presentations"].to_string().contains("project/"));
    }
    let path = journal(desk.home.path(), "t");
    fs::write(&path, "[").unwrap();
    let reply = desk
        .ask(
            "integrated_history",
            json!({"heldToken":"t","can":["phonePresentations"]}),
            "one",
        )
        .unwrap();
    assert!(!reply["items"].as_array().unwrap().is_empty());
    assert!(desk.present(&["page.html"], "again")["id"].is_string());
    assert_eq!(load(&path).unwrap().len(), 1);
}

#[test]
fn page_and_document_budgets_recount_live_files_across_connections_and_cache_hits() {
    for name in ["page.html", "notes.markdown"] {
        check_resource_budget(name);
    }
}

fn check_resource_budget(document: &str) {
    let desk = Desk::new();
    desk.put(document, "test");
    desk.put("first.png", "123");
    desk.put("second.png", "1234");
    desk.put("third.png", "x");
    let mut p = desk.present(&[document], "resources");
    for name in ["first.png", "second.png", "third.png"] {
        p["path"] = json!(name);
        desk.read(&p).unwrap();
    }
    for name in ["first.png", "second.png"] {
        File::create(desk.folder.join(name))
            .unwrap()
            .set_len(show::MEDIA_CAP)
            .unwrap();
    }
    p["knownDigest"] = json!(digest(b"x"));
    let other = || desk.ask("phone_presented_file", p.clone(), "two");
    assert!(other().unwrap_err().contains("page is too large"));
    desk.put("first.png", "shrunk");
    assert_eq!(other().unwrap()["unchanged"], true);
    let path = journal(desk.home.path(), "t");
    let mut calls = load(&path).unwrap();
    let names = &mut calls[0].files[0].resources;
    assert_eq!(names.len(), 3);
    for n in names.len()..media_copies::PAGE_FILES {
        let name = format!("{n}.png");
        desk.put(&name, "x");
        names.push(name);
    }
    save(&path, &calls).unwrap();
    desk.put("extra.png", "x");
    p["path"] = json!("extra.png");
    assert!(desk.read(&p).unwrap_err().contains("page is too large"));
    fs::remove_file(desk.folder.join("first.png")).unwrap();
    assert_eq!(desk.read(&p).unwrap()["unchanged"], true);
    assert_eq!(
        load(&path).unwrap()[0].files[0].resources.len(),
        media_copies::PAGE_FILES
    );
    p["path"] = Value::Null;
    p["knownDigest"] = json!(digest(b"test"));
    assert_eq!(desk.read(&p).unwrap()["unchanged"], true);
    assert!(load(&path).unwrap()[0].files[0].resources.is_empty());
}

#[test]
fn the_desktops_kept_copy_survives_removal_but_cannot_replace_an_edit() {
    let desk = Desk::new();
    let outside = dunce::canonicalize(desk.home.path())
        .unwrap()
        .join("outside.md");
    fs::write(&outside, "abc").unwrap();
    let name = outside.to_str().unwrap();
    let p = desk.present(&[name], "copy");
    let copies = desk
        .core
        .keep_media(&[name.to_owned()], &desk.folder)
        .unwrap();
    fs::write(&outside, "xyz").unwrap();
    let current = desk.read(&p).unwrap();
    assert_eq!(current["changed"], true);
    assert_eq!(current["data"], "eHl6");
    fs::remove_file(outside).unwrap();
    let rows = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    assert_eq!(rows[0]["id"], p["id"]);
    let copy = desk.read(&p).unwrap();
    assert_eq!(copy["data"], "YWJj");
    assert_eq!(copy["changed"], false);
    assert_eq!(copy["digest"], digest(b"abc"));
    fs::remove_file(copies[0].as_ref().unwrap()).unwrap();
    assert_eq!(desk.read(&p).unwrap_err(), show::GONE);
}

#[test]
fn an_abandoned_transfer_expires_and_another_connection_has_its_own_budget() {
    let desk = Desk::new();
    desk.put("large.png", vec![0; PART + 1]);
    let mut p = desk.present(&["large.png"], "picture");
    for client in ["a", "b", "c", "d"] {
        desk.ask("phone_presented_file", p.clone(), client).unwrap();
    }
    caller::from_device(
        Some(RelayDevice {
            id: [8; 16].into(),
            platform: Some(Platform::Ios),
        }),
        || {
            dispatch_by(
                &desk.core,
                "phone_presented_file",
                p.clone(),
                Some(caller::By::default()),
                |_| Box::new(|_| true),
            )
        },
    )
    .unwrap();
    assert_eq!(desk.core.presentations.0.lock().unwrap().slots.len(), 5);
    desk.read(&p).unwrap();
    p["offset"] = json!(PART);
    assert_eq!(
        desk.ask("phone_presented_file", p.clone(), "a")
            .unwrap_err(),
        EXPIRED
    );
    fs::remove_file(desk.folder.join("large.png")).unwrap();
    assert_eq!(desk.read(&p).unwrap_err(), show::GONE);
}

#[test]
fn revising_one_file_keeps_other_media_and_bounds_history_parts() {
    let desk = Desk::new();
    desk.put("old.md", "older");
    desk.put("new.md", "newer");
    let old = desk.present(&["old.md"], "old");
    let store = journal(desk.home.path(), "t");
    let mut calls = load(&store).unwrap();
    for i in 0..KEEP {
        calls.insert(
            0,
            Call {
                browser: None,
                id: i.to_string(),
                call: None,
                at: SystemTime::now(),
                caption: Some("x".repeat(512)),
                files: vec![Presented {
                    path: desk.folder.join("new.md"),
                    size: 5,
                    digest: Some(digest(b"newer")),
                    assets: [],
                    resources: vec![],
                    copy: None,
                }],
            },
        );
    }
    save(&store, &calls).unwrap();
    let last = desk.present(&["new.md"], "last");
    let rows = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    assert_eq!(rows[1]["id"], old["id"]);
    let history = desk
        .ask(
            "phone_presentations",
            json!({"token":"t","history":true}),
            "one",
        )
        .unwrap();
    assert_eq!(history.as_array().unwrap().len(), KEEP);
    let part = crate::history_part::with_presentations(
        Default::default(),
        Default::default(),
        Some(history),
    )
    .unwrap();
    assert_eq!(part["earlierPresentations"], true);
    assert_eq!(
        part["presentations"].as_array().unwrap().last().unwrap()["id"],
        last["id"]
    );
    assert!(serde_json::to_vec(&part).unwrap().len() < crate::history_part::COMPRESSED_BYTES);
}

#[test]
fn a_failed_desktop_request_grants_no_file_access() {
    let desk = Desk::new();
    let log = show::requests_path(desk.home.path());
    fs::create_dir_all(&log).unwrap();
    desk.put("x.png", "image");
    assert!(present(
        desk.home.path(),
        &show::PresentRequest {
            session: Some("t".into()),
            cwd: desk.folder.display().to_string(),
            caption: None,
            files: vec![desk.folder.join("x.png").display().to_string()]
        }
    )
    .is_err());
    assert_eq!(
        desk.ask("phone_presentations", json!({"token":"t"}), "one")
            .unwrap(),
        json!([])
    );
}

#[test]
fn an_edit_and_a_cache_hit_answer_different_questions() {
    let desk = Desk::new();
    desk.put("doc.md", "old");
    let mut p = desk.present(&["doc.md"], "words");
    let original = desk.read(&p).unwrap();
    assert_eq!(original["changed"], false);
    assert_eq!(original["digest"], digest(b"old"));
    p["knownDigest"] = original["digest"].clone();
    for text in ["new", "longer version", ""] {
        desk.put("doc.md", text);
        let fresh = desk.read(&p).unwrap();
        assert_eq!(fresh["changed"], true);
        assert_eq!(fresh["digest"], digest(text.as_bytes()));
        assert_eq!(fresh["total"], text.len());
        assert_eq!(fresh["data"], STANDARD.encode(text));
        p["knownDigest"] = fresh["digest"].clone();
        let same = desk.read(&p).unwrap();
        assert_eq!(same["unchanged"], true);
        assert_eq!(same["changed"], true);
        assert_eq!(same["digest"], fresh["digest"]);
        assert!(same.get("data").is_none());
    }
    desk.put("doc.md", "old");
    assert_eq!(desk.read(&p).unwrap()["changed"], false);
    desk.core.sessions_held_here(vec![]);
    p["knownDigest"] = original["digest"].clone();
    assert_eq!(desk.read(&p).unwrap_err(), UNAVAILABLE);
}

#[test]
fn edited_pages_and_rebuilt_resources_are_read_live() {
    let desk = Desk::new();
    desk.put("page.html", "first");
    let names = ["sub/x.png", "style.css", "font.woff2"];
    for name in names {
        desk.put(name, "abc");
    }
    let mut p = desk.present(&["page.html"], "mockup");
    desk.put("page.html", "second");
    let page = desk.read(&p).unwrap();
    assert_eq!(page["changed"], true);
    assert_eq!(page["data"], STANDARD.encode("second"));
    let at = load(&journal(desk.home.path(), "t")).unwrap()[0].at;
    for name in names {
        p["path"] = json!(name);
        p["knownDigest"] = json!(digest(b"abc"));
        let hit = desk.read(&p).unwrap();
        assert_eq!(hit["unchanged"], true);
        assert_eq!(hit["changed"], false);
        desk.put(name, "rebuilt");
        File::options()
            .write(true)
            .open(desk.folder.join(name))
            .unwrap()
            .set_modified(at + Duration::from_secs(5))
            .unwrap();
        let new = desk.read(&p).unwrap();
        assert_eq!(new["data"], STANDARD.encode("rebuilt"));
        assert_eq!(new["changed"], true);
        assert_eq!(new["digest"], digest(b"rebuilt"));
        p["knownDigest"] = new["digest"].clone();
        let hit = desk.read(&p).unwrap();
        assert_eq!(hit["unchanged"], true);
        assert!(hit.get("data").is_none());
        assert_eq!(hit["changed"], true);
    }
}

#[test]
fn a_transfer_finishes_with_its_first_version_and_a_cache_hit_holds_no_slot() {
    let desk = Desk::new();
    let data = vec![42; PART + 7];
    desk.put("one.png", &data);
    desk.put("two.md", "two");
    let mut p = desk.present(&["one.png", "two.md"], "parts");
    p["knownDigest"] = json!(digest(&data));
    assert_eq!(desk.read(&p).unwrap()["unchanged"], true);
    p["index"] = json!(1);
    desk.read(&p).unwrap();
    p["index"] = json!(0);
    p["knownDigest"] = Value::Null;
    let first = desk.read(&p).unwrap();
    desk.put("one.png", "later");
    p["offset"] = json!(PART);
    let last = desk.read(&p).unwrap();
    assert!(last.get("digest").is_none());
    assert_eq!(last["total"], data.len());
    assert_eq!(last["changed"], false);
    assert_eq!(last["data"], STANDARD.encode(&data[PART..]));
    assert_eq!(first["digest"], digest(&data));
    p["offset"] = json!(0);
    let current = desk.read(&p).unwrap();
    assert_eq!(current["digest"], digest(b"later"));
    assert_eq!(current["changed"], true);
}

#[test]
fn old_resource_hashes_are_ignored_and_older_readers_still_get_an_array() {
    let desk = Desk::new();
    desk.put("page.html", "page");
    desk.put("x.css", "new");
    let mut p = desk.present(&["page.html"], "page");
    let store = journal(desk.home.path(), "t");
    let mut old: Value = serde_json::from_slice(&fs::read(&store).unwrap()).unwrap();
    old[0]["files"][0]["assets"] = json!([{
        "name_hash":digest(b"x.css"), "size":3, "digest":digest(b"old")
    }]);
    fs::write(&store, old.to_string()).unwrap();
    p["path"] = json!("x.css");
    let reply = desk.read(&p).unwrap();
    assert_eq!(reply["digest"], digest(b"new"));
    let saved: Value = serde_json::from_slice(&fs::read(&store).unwrap()).unwrap();
    assert_eq!(saved[0]["files"][0]["assets"], json!([]));
    assert_eq!(saved[0]["files"][0]["resources"], json!(["x.css"]));
}

#[test]
fn new_sessions_keep_the_empty_conversation_error() {
    let desk = Desk::new();
    desk.core.sessions_held_here(vec![serde_json::from_value(
        json!({"token":"t","project":desk.folder,"harness":"claude-code"}),
    )
    .unwrap()]);
    for mut params in [json!({}), json!({"part":{}})] {
        params["heldToken"] = json!("t");
        params["can"] = json!(["phonePresentations"]);
        assert_eq!(
            desk.ask("integrated_history", params, "one").unwrap_err(),
            "The session has no conversation to read."
        );
    }
}

#[test]
fn desktop_presentation_survives_unwritable_journal() {
    let desk = Desk::new();
    let path = journal(desk.home.path(), "t");
    fs::create_dir_all(&path).unwrap();
    let request = show::PresentRequest {
        session: Some("t".into()),
        cwd: desk.folder.display().to_string(),
        caption: None,
        files: vec![desk.folder.join("a.png").display().to_string()],
    };
    present(desk.home.path(), &request).unwrap();
    fs::remove_dir(&path).unwrap();
    fs::remove_file(path.with_extension("lock")).unwrap();
    for extension in ["lock", "tmp"] {
        let blocked = path.with_extension(extension);
        fs::create_dir(&blocked).unwrap();
        present(desk.home.path(), &request).unwrap();
        fs::remove_dir(blocked).unwrap();
    }
    assert_eq!(
        fs::read_to_string(show::requests_path(desk.home.path()))
            .unwrap()
            .lines()
            .count(),
        3
    );
}

#[cfg(unix)]
#[test]
fn native_presentations_keep_unix_names() {
    let desk = Desk::new();
    fs::create_dir(desk.folder.join("Notes: v1")).unwrap();
    for name in ["a:b.png", "what?.png", "con.png", "Notes: v1/file.md"] {
        desk.put(name, "abc");
        let p = desk.present(&[name], "native");
        assert_eq!(desk.read(&p).unwrap()["data"], "YWJj");
    }
}

#[test]
fn page_names_obey_the_volumes_case_and_unicode_rules() {
    let desk = Desk::new();
    desk.put("page.html", "test");
    let mut p = desk.present(&["page.html"], "page");
    for (name, alias) in [("Logo.png", "logo.png"), ("é.png", "é.png")] {
        desk.put(name, "abc");
        p["path"] = json!(alias);
        let answer = desk.read(&p);
        if desk.folder.join(alias).is_file() {
            assert_eq!(answer.unwrap()["data"], "YWJj");
        } else {
            assert!(answer.is_err());
        }
    }
}

#[test]
fn earlier_cards_share_the_latest_copy_by_path() {
    let desk = Desk::new();
    let outside = dunce::canonicalize(desk.home.path())
        .unwrap()
        .join("outside.md");
    let name = outside.to_str().unwrap();
    desk.put("other.md", "abc");
    desk.put(name, "old");
    let first = desk.present(&[name, "other.md"], "first");
    let keep = || {
        desk.core
            .keep_media(&[name.to_owned()], &desk.folder)
            .unwrap()[0]
            .clone()
            .unwrap()
    };
    let old = keep();
    desk.put(name, "new");
    desk.present(&[name], "again");
    keep();
    fs::remove_file(old).unwrap();
    fs::remove_file(&outside).unwrap();
    let answer = desk.read(&first).unwrap();
    assert_eq!(answer["data"], "bmV3");
    assert_eq!(answer["changed"], true);
}

#[test]
fn starting_a_different_file_replaces_the_pending_one() {
    let desk = Desk::new();
    desk.put("a.png", vec![0; PART + 1]);
    desk.put("b.md", "second");
    let mut p = desk.present(&["a.png", "b.md"], "both");
    desk.read(&p).unwrap();
    p["index"] = json!(1);
    assert_eq!(desk.read(&p).unwrap()["data"], STANDARD.encode("second"));
    p["index"] = json!(0);
    p["offset"] = json!(PART);
    assert_eq!(desk.read(&p).unwrap_err(), EXPIRED);
}

#[test]
fn parked_bytes_leave_with_the_connection_or_expire_without_a_request() {
    use crate::hub::{Hub, Limits};
    let desk = Desk::new();
    desk.put("a.png", vec![0; PART + 1]);
    let p = desk.present(&["a.png"], "large");
    let hub = Hub::new(Limits::default());
    let (client, _) = hub.connect(Box::new(std::io::sink()), None, None);
    caller::from_device(
        Some(RelayDevice {
            id: [7; 16].into(),
            platform: Some(Platform::Ios),
        }),
        || {
            hub.serve(
                &desk.core,
                client,
                crate::protocol::Request {
                    id: 1,
                    method: "phone_presented_file".into(),
                    params: p.clone(),
                },
            )
        },
    );
    let state = &desk.core.presentations.0;
    assert_eq!(state.lock().unwrap().slots.len(), 1);
    hub.leave(client);
    assert!(state.lock().unwrap().slots.is_empty());
    desk.read(&p).unwrap();
    state.lock().unwrap().slots[0].parked.as_mut().unwrap().used -= IDLE;
    let start = Instant::now();
    while !state.lock().unwrap().slots.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::park_timeout(Duration::from_millis(20));
    }
}

#[test]
fn opening_the_page_again_resets_even_a_cached_pages_allowance() {
    let desk = Desk::new();
    desk.put("a.html", "page");
    desk.put("x.css", "styles");
    let mut p = desk.present(&["a.html"], "page");
    p["path"] = json!("x.css");
    desk.read(&p).unwrap();
    let names = || {
        load(&journal(desk.home.path(), "t")).unwrap()[0].files[0]
            .resources
            .clone()
    };
    assert_eq!(names(), ["x.css"]);
    p["path"] = Value::Null;
    p["knownDigest"] = json!(digest(b"page"));
    assert_eq!(desk.read(&p).unwrap()["unchanged"], true);
    assert!(names().is_empty());
}

thread_local! {
    pub(super) static AT_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

#[test]
fn media_io_holds_neither_transfer_nor_journal_lock() {
    let desk = Desk::new();
    desk.put("a.png", "photo");
    let request = desk.present(&["a.png"], "");
    let active = desk.core.presentations.0.clone();
    let path = journal(desk.home.path(), "t");
    AT_READ.with(|hook| {
        hook.replace(Some(Box::new(move || {
            assert!(active.try_lock().is_ok());
            let lock = File::options()
                .write(true)
                .open(path.with_extension("lock"))
                .unwrap();
            take_journal(&lock, || {});
        })))
    });
    desk.read(&request).unwrap();
    AT_READ.with(|hook| assert!(hook.take().is_none()));
}

#[test]
fn journals_follow_permanent_removal_and_orphans_age_out() {
    let desk = Desk::new();
    desk.put("a.png", "photo");
    desk.present(&["a.png"], "");
    let home = desk.home.path();
    let held = journal(home, "t");
    let stale = journal(home, "stale");
    let recent = journal(home, "recent");
    fs::write(&recent, "[]").unwrap();
    for path in [&held, &stale] {
        for file in [path.clone(), path.with_extension("lock")] {
            File::create(file)
                .unwrap()
                .set_modified(SystemTime::now() - crate::usage::KEPT - Duration::from_secs(60))
                .unwrap();
        }
    }
    desk.core.sessions_window_closed();
    desk.hold();
    assert!(!stale.exists() && !stale.with_extension("lock").exists());
    assert!(recent.exists());
    desk.core.sessions_held_here(Vec::new());
    assert!(held.exists() && held.with_extension("lock").exists());
    desk.core.notes_forget(&["t".to_owned()]).unwrap();
    assert!(!held.exists() && !held.with_extension("lock").exists());
}

#[test]
fn overlapping_resource_reads_share_the_allowance_without_losing_names() {
    let desk = Desk::new();
    desk.put("page.html", "page");
    desk.put("first.css", "a");
    desk.put("second.css", "b");
    let mut request = desk.present(&["page.html"], "");
    request["path"] = json!("first.css");
    let path = journal(desk.home.path(), "t");
    let concurrent = path.clone();
    AT_READ.with(|hook| {
        hook.replace(Some(Box::new(move || {
            let lock = File::options()
                .write(true)
                .open(concurrent.with_extension("lock"))
                .unwrap();
            take_journal(&lock, || {});
            let mut calls = load(&concurrent).unwrap();
            calls[0].files[0].resources.push("second.css".into());
            save(&concurrent, &calls).unwrap();
        })))
    });
    desk.read(&request).unwrap();
    assert_eq!(
        load(&path).unwrap()[0].files[0].resources,
        ["second.css", "first.css"]
    );
}

#[test]
fn the_latest_presentation_remains_available_throughout_its_turn() {
    let desk = Desk::new();
    for (name, about) in [("a.png", "an image"), ("a.md", "a document")] {
        desk.put(name, "hello");
        desk.present(&[name], "example");
        let at = load(&journal(&desk.home, "t")).unwrap()[0].at;
        let lookup = |since, age| recent(&desk.home, "t", since, at + Duration::from_secs(age));
        assert_eq!(lookup(at, 600).unwrap().1["about"], about);
        assert!(lookup(at, 3600).is_some());
        assert!(lookup(at + Duration::from_secs(1), 2).is_none());
    }
}

#[test]
fn previews_fit_one_part_and_exclude_markdown_and_resources() {
    let desk = Desk::new();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(700, 400)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    desk.put("map.png", png.into_inner());
    desk.put("a.md", "hi");
    let mut p = desk.present(&["map.png", "a.md"], "map");
    p["preview"] = json!(true);
    let response = desk.read(&p).unwrap();
    assert_eq!(response["mime"], "image/jpeg");
    let bytes = STANDARD.decode(response["data"].as_str().unwrap()).unwrap();
    assert!(bytes.len() <= PART);
    assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 320);
    p["index"] = json!(1);
    assert!(desk.read(&p).is_err());
    p["path"] = json!("map.png");
    assert!(desk.read(&p).is_err());

    let picture = image::RgbImage::from_fn(700, 400, |x, y| {
        image::Rgb([x as u8, y as u8, (x * y) as u8])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let page = format!(
        r#"<style>@font-face{{src:url(data:font/woff2;base64,{0})}}</style><video src="data:video/mp4;base64,{0}" poster="data:image/png;base64,{1}"></video><audio src="data:audio/wav;base64,{0}"></audio><p>End</p>"#,
        "A".repeat(400_000),
        STANDARD.encode(png.into_inner())
    );
    desk.put("film.html", &page);
    let mut p = desk.present(&["film.html"], "film");
    p["preview"] = json!(true);
    let response = desk.read(&p).unwrap();
    assert_eq!(response["mime"], "text/html");
    let bytes = STANDARD.decode(response["data"].as_str().unwrap()).unwrap();
    assert!(bytes.len() <= PART);
    assert_eq!(response["total"], bytes.len());
    assert_eq!(response["digest"], digest(&bytes));
    let reduced = String::from_utf8(bytes).unwrap();
    assert!(reduced.contains("poster=\"data:image/svg+xml,"));
    assert!(reduced.contains("width=%22700%22%20height=%22400%22"));
    assert!(
        !reduced.contains("data:audio")
            && !reduced.contains("data:video")
            && !reduced.contains("data:font")
    );
    assert!(reduced.ends_with("<p>End</p>"));
    p["preview"] = json!(false);
    assert_eq!(desk.read(&p).unwrap()["total"], page.len());
}

fn take_journal(file: &File, mut blocked: impl FnMut()) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        match file.try_lock() {
            Ok(()) => return,
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                blocked();
                std::thread::park_timeout(Duration::from_millis(1));
            }
            Err(error) => panic!("journal lock unavailable: {error}"),
        }
    }
}
#[test]
fn journal_retry_waits_for_an_inherited_lock() {
    let home = Scratch::new("journal-contention");
    let path = home.join("journal");
    let first = File::create(&path).unwrap();
    first.lock().unwrap();
    let next = File::options().write(true).open(path).unwrap();
    take_journal(&next, || first.unlock().unwrap());
}

#[test]
fn large_parts_are_opt_in_and_recheck_the_live_file() {
    let desk = Desk::new();
    let data = vec![42; LARGE_PART + 7];
    desk.put("one.png", &data);
    let mut p = desk.present(&["one.png"], "parts");
    let legacy = desk.read(&p).unwrap();
    assert!(legacy.get("large").is_none());
    assert_eq!(legacy["data"], STANDARD.encode(&data[..PART]));

    p["large"] = json!(true);
    let first = desk.read(&p).unwrap();
    assert_eq!(first["large"], true);
    assert_eq!(first["digest"], legacy["digest"]);
    assert_eq!(first["data"], STANDARD.encode(&data[..LARGE_PART]));
    p["offset"] = json!(LARGE_PART);
    let last = desk.read(&p).unwrap();
    assert_eq!(last["large"], true);
    assert_eq!(last["data"], STANDARD.encode(&data[LARGE_PART..]));

    p["offset"] = json!(0);
    desk.read(&p).unwrap();
    fs::remove_file(desk.folder.join("one.png")).unwrap();
    p["offset"] = json!(LARGE_PART);
    assert!(desk.read(&p).is_err());
}

#[test]
fn resource_resume_reopens_and_checks_the_digest_before_skipping_bytes() {
    let desk = Desk::new();
    desk.put("page.html", "page");
    let data = vec![42; 2 * PART + 7];
    desk.put("one.png", &data);
    let page = desk.present(&["page.html"], "resume");
    let mut p = page.clone();
    p["path"] = json!("one.png");
    let first = desk.read(&p).unwrap();
    desk.read(&page).unwrap();
    p["offset"] = json!(PART);
    p["knownDigest"] = first["digest"].clone();
    let resumed = desk.read(&p).unwrap();
    assert_eq!(resumed["start"], PART);
    assert_eq!(resumed["digest"], first["digest"]);
    assert_eq!(resumed["data"], STANDARD.encode(&data[PART..2 * PART]));
    let mut last = p.clone();
    last["offset"] = json!(2 * PART);
    last["knownDigest"] = Value::Null;
    assert_eq!(desk.read(&last).unwrap()["data"], STANDARD.encode([42; 7]));

    desk.put("one.png", "new");
    let fresh = desk.read(&p).unwrap();
    assert_eq!(fresh["start"], 0);
    assert_eq!(fresh["data"], STANDARD.encode("new"));
    assert_ne!(fresh["digest"], first["digest"]);
    fs::remove_file(desk.folder.join("one.png")).unwrap();
    assert!(desk.read(&p).is_err());
}

#[test]
fn every_kind_of_file_resumes_where_it_stopped() {
    let desk = Desk::new();
    for (name, seed) in [("one.png", 1), ("notes.md", 2), ("flow.mmd", 3)] {
        let data = vec![b'a' + seed; 2 * PART + 7];
        desk.put(name, &data);
        let mut p = desk.present(&[name], name);
        let first = desk.read(&p).unwrap();
        p["offset"] = json!(PART);
        p["knownDigest"] = first["digest"].clone();
        let resumed = desk.read(&p).unwrap();
        assert_eq!(resumed["start"], PART, "{name}");
        assert_eq!(resumed["data"], STANDARD.encode(&data[PART..2 * PART]));
        desk.put(name, "new");
        assert_eq!(desk.read(&p).unwrap()["start"], 0, "{name}");
    }
}

#[test]
fn snapshot_ranges_are_bound_to_one_open_and_resume_checks_current_bytes() {
    let desk = Desk::new();
    let data = vec![42; 3 * LARGE_PART + 7];
    desk.put("page.html", &data);
    let mut p = desk.present(&["page.html"], "version");
    p["large"] = json!(true);
    let first = desk.read(&p).unwrap();
    let mut range = p.clone();
    range["snapshot"] = first["snapshot"].clone();
    range["offset"] = json!(3 * LARGE_PART);
    assert_eq!(
        desk.ask("phone_presented_file", range.clone(), "other")
            .unwrap_err(),
        EXPIRED
    );
    assert_eq!(desk.read(&range).unwrap()["data"], STANDARD.encode([42; 7]));
    range["offset"] = json!(LARGE_PART);
    assert_eq!(desk.read(&range).unwrap()["data"], first["data"]);
    p["knownDigest"] = first["digest"].clone();
    p["offset"] = json!(LARGE_PART);
    let resumed = desk.read(&p).unwrap();
    assert_eq!(resumed["start"], LARGE_PART);
    assert_eq!(desk.read(&range).unwrap_err(), EXPIRED);
    range["snapshot"] = resumed["snapshot"].clone();
    desk.put("page.html", "edited");
    assert_eq!(desk.read(&range).unwrap()["total"], data.len());
    let fresh = desk.read(&p).unwrap();
    assert_eq!(fresh["start"], 0);
    assert_eq!(fresh["data"], STANDARD.encode("edited"));
    desk.put("page.html", &data);
    range["snapshot"] = desk.read(&p).unwrap()["snapshot"].clone();
    fs::remove_file(desk.folder.join("page.html")).unwrap();
    assert!(desk.read(&range).is_err());
}

#[test]
fn utf8_parts_are_opt_in_and_keep_byte_offsets_across_split_characters() {
    let desk = Desk::new();
    let mut bytes = vec![b'a'; LARGE_PART - 1];
    bytes.extend_from_slice("🦀".as_bytes());
    bytes.resize(3 * LARGE_PART, b'b');
    desk.put("page.html", &bytes);
    let mut p = desk.present(&["page.html"], "range");
    p["large"] = json!(true);
    p["utf8"] = json!(true);
    let first = desk.read(&p).unwrap();
    assert_eq!(first["data"], STANDARD.encode(&bytes[..LARGE_PART]));
    p["snapshot"] = first["snapshot"].clone();
    p["offset"] = json!(LARGE_PART);
    let second = desk.read(&p).unwrap();
    assert_eq!(
        second["data"],
        STANDARD.encode(&bytes[LARGE_PART..2 * LARGE_PART])
    );

    p["offset"] = json!(2 * LARGE_PART);
    let last = desk.read(&p).unwrap();
    assert_eq!(last["utf8"], "b".repeat(LARGE_PART));
    assert!(last.get("data").is_none());
    assert!(last.to_string().len() < crate::account_crypto::wire::MAX_FRAME_BYTES - 1024);
    p.as_object_mut().unwrap().remove("utf8");
    let old = desk.read(&p).unwrap();
    assert_eq!(old["data"], STANDARD.encode(&bytes[2 * LARGE_PART..]));
    assert!(old.get("utf8").is_none());
}

#[test]
fn text_ranges_keep_json_escapes_bounded_and_binary_files_base64_encoded() {
    let desk = Desk::new();
    desk.put("page.html", "船\n".repeat(300));
    desk.put("image.png", "plain");
    let mut p = desk.present(&["page.html", "image.png"], "files");
    p["large"] = json!(true);
    p["utf8"] = json!(true);
    assert_eq!(
        desk.read(&p).unwrap()["data"],
        STANDARD.encode("船\n".repeat(300))
    );
    desk.put("page.html", "船".repeat(300));
    assert_eq!(desk.read(&p).unwrap()["utf8"], "船".repeat(300));
    p["index"] = json!(1);
    assert_eq!(desk.read(&p).unwrap()["data"], STANDARD.encode("plain"));
}

#[test]
fn page_players_have_a_separate_live_allowance() {
    let desk = Desk::new();
    desk.put("page.html", "test");
    desk.put("sound.wav", "x");
    let mut p = desk.present(&["page.html"], "players");
    for name in [
        "film.webm",
        "a.mp4",
        "b.mp4",
        "c.mp4",
        "poster.png",
        "map.png",
    ] {
        File::create(desk.folder.join(name))
            .unwrap()
            .set_len(show::MEDIA_CAP)
            .unwrap();
        p["path"] = json!(name);
        desk.read(&p).unwrap();
    }
    p["path"] = json!("sound.wav");
    assert!(desk.read(&p).unwrap_err().contains("too large"));
    desk.put("film.webm", "short");
    assert_eq!(desk.read(&p).unwrap()["mime"], "audio/wav");
    File::create(desk.folder.join("film.webm"))
        .unwrap()
        .set_len(show::MEDIA_CAP + 1)
        .unwrap();
    p["path"] = json!("film.webm");
    assert_eq!(desk.read(&p).unwrap_err(), LARGE);
}

#[test]
fn remote_card_is_written_by_the_session_core() {
    let desk = Desk::new();
    crate::protocol::dispatch(&desk.core,"browser_card",json!({"token":"t","address":"localhost","title":"Page","source":"tab","picture":STANDARD.encode("png")}), |_| unreachable!()).unwrap();
    let (_, row) = recent(&desk.home, "t", SystemTime::UNIX_EPOCH, SystemTime::now()).unwrap();
    assert_eq!(row["about"], "a page");
    assert_eq!(row["row"]["browser"], "localhost");
    desk.core
        .browser_source(|_, _, _| Err(crate::browser_stream::End::Closed));
    let answer = caller::connected(7, || {
        desk.ask(
            "phone_browser",
            json!({"token":"t","id":row["row"]["id"],"visit":1,"width":390,"height":700}),
            "one",
        )
    })
    .unwrap();
    assert_eq!(answer["state"], "elsewhere");
}

#[test]
fn shown_browser_picture_is_session_media_and_survives_a_closed_tab() {
    let desk = Desk::new();
    desk.core
        .present_browser("t", "Basket", "localhost:5173", b"picture", "source")
        .unwrap();
    let rows = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    desk.core
        .present_browser("t", "Updated", "localhost", b"new", "source")
        .unwrap();
    let latest = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    assert_eq!(latest.as_array().unwrap().len(), 1);
    assert_eq!(latest[0]["browser"], "localhost");
    assert_eq!(rows[0]["browser"], "localhost:5173");
    assert_eq!(rows[0]["files"][0]["kind"], "image");
    let mut read = json!({"token":"t","id":rows[0]["id"],"index":0,"offset":0});
    assert_eq!(
        desk.read(&read).unwrap()["data"],
        STANDARD.encode("picture")
    );
    read["token"] = json!("other");
    assert!(desk.read(&read).is_err());
    forget(desk.home.path(), &["t".to_owned()]);
    assert!(!journal(desk.home.path(), "t")
        .with_extension("pages")
        .exists());
}

#[test]
fn browser_requires_a_paired_reader_and_a_page_in_that_conversation() {
    let desk = Desk::new();
    desk.put("pic.jpg", "ordinary");
    let file = desk.present(&["pic.jpg"], "pic");
    desk.core
        .present_browser("t", "Page", "localhost", b"picture", "source")
        .unwrap();
    let rows = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    let mut params = json!({"token":"t","id":rows[0]["id"],"visit":1,"width":390,"height":700});
    let ask = |p: Value| caller::connected(7, || desk.ask("phone_browser", p, "one"));
    assert!(caller::connected(7, || dispatch_by(
        &desk.core,
        "phone_browser",
        params.clone(),
        None,
        |_| Box::new(|_| true)
    ))
    .is_err());
    assert_eq!(
        ask(params.clone()).unwrap_err(),
        "Live browser viewing is unavailable on this computer."
    );
    desk.core
        .browser_source(|_, _, _| Err(crate::browser_stream::End::Closed));
    let start = Instant::now();
    loop {
        let reply = ask(params.clone()).unwrap();
        if reply["state"] != "waiting" {
            assert_eq!(reply["state"], "closed");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    params["token"] = json!("other");
    assert!(ask(params.clone()).is_err());
    params["token"] = json!("t");
    params["id"] = file["id"].clone();
    assert!(ask(params).is_err());
}

#[test]
fn browser_pulls_share_one_view_until_the_connection_leaves() {
    use crate::browser_stream::Picture;
    let desk = Desk::new();
    desk.core
        .present_browser("t", "Page", "localhost", b"card", "source")
        .unwrap();
    let rows = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    let (end, ended) = std::sync::mpsc::channel();
    struct Signal(std::sync::mpsc::Sender<()>);
    impl Drop for Signal {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    desk.core.browser_source(move |source, _, _| {
        assert_eq!(source, "source");
        let life = Signal(end.clone());
        let mut top: i32 = 0;
        Ok(Box::new(move |dy| {
            let _keep = &life;
            top += dy.dy;
            Ok(Picture {
                details: Value::Null,
                jpeg: top.to_le_bytes().to_vec(),
                top,
                tall: false,
                address: "localhost".into(),
                bottom: false,
            })
        }))
    });
    let pull = |dy| {
        caller::connected(7, || {
            desk.ask("phone_browser",json!({
        "token":"t","id":rows[0]["id"],"visit":1,"width":390,"height":700,"dy":dy,"direct":true
    }),"one")
        })
        .unwrap()
    };
    let next = |mut answer: Value| {
        let start = Instant::now();
        while answer["state"] == "waiting" {
            assert!(start.elapsed() < Duration::from_secs(10));
            answer = pull(0);
        }
        answer
    };
    assert_eq!(next(pull(0))["top"], 0);
    assert_eq!(next(pull(75))["top"], 75);
    assert_eq!(next(pull(-25))["top"], 50);
    desk.core.streams.disconnect(7);
    ended.recv_timeout(Duration::from_secs(10)).unwrap();
}
