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
    bad = p.clone();
    bad["index"] = json!(1);
    assert_eq!(desk.read(&bad).unwrap_err(), BUSY);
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
fn page_requests_are_plain_relative_and_limited_to_phone_types() {
    let desk = Desk::new();
    for name in [
        "index.html",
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
    let mut p = desk.present(&["index.html", "x.md", ".secret.png"], "page");
    for name in ["sub/x.css", "sub/x.png", "font.woff2"] {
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
        "x.mp4",
        "x.mp3",
        "x.json",
        "x.md",
        "sub",
        "x\0.png",
    ] {
        p["path"] = json!(name);
        assert!(desk.read(&p).is_err(), "{name}");
    }
    p["path"] = json!("sub/x.png");
    p["index"] = json!(1);
    assert!(desk.read(&p).is_err());
    p["index"] = json!(2);
    p["path"] = Value::Null;
    assert!(desk.read(&p).is_err());
}

#[test]
fn a_missing_edited_or_oversized_file_has_a_distinct_error() {
    let desk = Desk::new();
    desk.put("doc.md", "old");
    let p = desk.present(&["doc.md"], "words");
    desk.put("doc.md", "new");
    assert_eq!(desk.read(&p).unwrap_err(), CHANGED);
    fs::remove_file(desk.folder.join("doc.md")).unwrap();
    assert_eq!(desk.read(&p).unwrap_err(), show::GONE);
    File::create(desk.folder.join("large.png"))
        .unwrap()
        .set_len(show::MEDIA_CAP + 1)
        .unwrap();
    let large = desk.present(&["large.png"], "large");
    assert_eq!(desk.read(&large).unwrap_err(), LARGE);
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
    symlink("../outside.png", desk.folder.join("link.png")).unwrap();
    symlink(".hidden.png", desk.folder.join("hidden.png")).unwrap();
    assert!(std::process::Command::new("mkfifo")
        .arg(desk.folder.join("pipe.png"))
        .status()
        .unwrap()
        .success());
    let mut p = desk.present(&["page.html"], "page");
    for name in ["link.png", "hidden.png", "pipe.png"] {
        p["path"] = json!(name);
        assert!(desk.read(&p).is_err());
    }
    let path = resource(&desk.folder.join("page.html"), "sub/x.png").unwrap();
    let pinned = open(&path).unwrap();
    fs::rename(&path, desk.folder.join("old.png")).unwrap();
    desk.put("sub/x.png", "secret");
    assert!(check(&pinned, &path, SystemTime::now()).is_err());
    fs::rename(desk.folder.join("sub"), desk.folder.join("was")).unwrap();
    symlink("was", desk.folder.join("sub")).unwrap();
    assert!(open(&path).is_err());
}

#[test]
fn held_history_names_each_call_without_exposing_its_location() {
    let desk = Desk::new();
    let work = desk.home.join("work");
    let folder = crate::claude_records::directory_for(&work, &desk.folder);
    fs::create_dir_all(&folder).unwrap();
    let entry = json!({"type":"user","uuid":"u-1","parentUuid":null,"message":{"role":"user","content":"read"}});
    fs::write(folder.join("t.jsonl"), format!("{entry}\n")).unwrap();
    desk.core
        .settings_set(&json!({"accounts":{"list":{"Work":{"directories":{"claude-code":work}}}}}))
        .unwrap();
    desk.core.sessions_held_here(vec![serde_json::from_value(json!({
        "token":"t","project":desk.folder,"harness":"claude-code","conversation":"t","harnessAccount":"Work"
    })).unwrap()]);
    desk.put("page.html", "test");
    let first = desk.present(&["page.html"], "first");
    let last = desk.present(&["page.html"], "last");
    for params in [json!({"heldToken":"t"}), json!({"heldToken":"t","part":{}})] {
        let reply = desk.ask("integrated_history", params, "one").unwrap();
        assert_eq!(reply["presentations"][0]["id"], first["id"]);
        assert_eq!(reply["presentations"][1]["id"], last["id"]);
        assert!(!reply.to_string().contains("project/"));
    }
}

#[test]
fn resource_reservations_survive_connections_and_never_charge_a_retry_twice() {
    let desk = Desk::new();
    desk.put("page.html", "test");
    desk.put("first.png", "123");
    desk.put("second.png", "1234");
    let mut p = desk.present(&["page.html"], "resources");
    let path = journal(desk.home.path(), "t");
    let mut calls = load(&path).unwrap();
    calls[0].files[0].assets.push(Asset {
        name_hash: digest(b"other.png"),
        size: media_copies::PAGE_BYTES - 3,
        digest: "existing".into(),
    });
    save(&path, &calls).unwrap();
    p["path"] = json!("first.png");
    desk.read(&p).unwrap();
    desk.ask("phone_presented_file", p.clone(), "two").unwrap();
    p["path"] = json!("second.png");
    assert!(desk
        .ask("phone_presented_file", p.clone(), "two")
        .unwrap_err()
        .contains("page is too large"));
    let assets = &mut calls[0].files[0].assets;
    assets.clear();
    for n in 0..media_copies::PAGE_FILES {
        assets.push(Asset {
            name_hash: digest(format!("{n}.png").as_bytes()),
            size: 1,
            digest: "existing".into(),
        });
    }
    save(&path, &calls).unwrap();
    assert!(desk.read(&p).unwrap_err().contains("page is too large"));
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
    assert_eq!(desk.read(&p).unwrap_err(), CHANGED);
    fs::remove_file(outside).unwrap();
    let rows = desk
        .ask("phone_presentations", json!({"token":"t"}), "one")
        .unwrap();
    assert_eq!(rows[0]["id"], p["id"]);
    assert_eq!(desk.read(&p).unwrap()["data"], "YWJj");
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
    assert_eq!(desk.read(&p).unwrap_err(), BUSY);
    desk.core.presentations.0.lock().unwrap()[0].used -= Duration::from_secs(31);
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
                id: i.to_string(),
                at: SystemTime::now(),
                caption: Some("x".repeat(512)),
                files: vec![Presented {
                    path: desk.folder.join("new.md"),
                    size: 5,
                    digest: Some(digest(b"newer")),
                    assets: vec![],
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
fn a_present_tools_streamed_and_complete_arguments_are_private() {
    use crate::integrated::{Event, History, Said, ToolKind};
    let mut history = History {
        cut: false,
        items: vec![
            Event::ToolStarted {
                call: "c".into(),
                parent: None,
                name: "mcp__chord__present".into(),
                kind: ToolKind::Mcp,
            },
            Event::ToolInput {
                call: "c".into(),
                parent: None,
                input: Some(json!({"files":["/private/file.png"]})),
                delta: Some("/private".into()),
                truncated: false,
            },
            Event::ToolFinished {
                call: "c".into(),
                parent: None,
                output: "/private/file.png".into(),
                error: true,
                truncated: false,
                changes: vec![],
            },
        ]
        .into_iter()
        .map(|event| Said {
            at: 0,
            model: None,
            event,
        })
        .collect(),
    };
    redact(&mut history);
    assert!(!json!(history).to_string().contains("/private"));
}
