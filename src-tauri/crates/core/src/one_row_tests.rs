//! Which conversation a session is started on, over harnesses whose
//! records are plain files, and what a machine with no window offers.
use crate::adapter::{self, Caps, Description, LaunchCtx, Surface};
use crate::api::tests::{Launching, FIXED_HARNESS};
use crate::going_on::GoingOn;
use crate::one_row::Turns;
use crate::records::{Records, RecordsCtx, TakeUp};
use crate::session_store::{Change, SessionData};
use crate::transcripts::Transcript;
use crate::{events::testing::Recorder, scratch::Scratch, Core};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const fn harness(id: &'static str, dir: &'static str) -> Description {
    Description {
        id: Cow::Borrowed(id),
        product: Cow::Borrowed(id),
        default_dir: Cow::Borrowed(dir),
        caps: Caps {
            integrated: true,
            ..Caps::NONE
        },
        ..FIXED_HARNESS
    }
}

static ONE: Description = harness("one", ".one");
static TWO: Description = harness("two", ".two");
/// Says when its conversations had their turns only in its list.
static LISTS: Description = harness("lists", ".lists");

/// Keeps a file for each conversation, which holds when it had its last
/// turn. With one named `broken` beside them nothing can be read.
struct Files(&'static Description);

impl Files {
    fn last(&self, dir: &Path, id: &str) -> Option<u64> {
        if dir.join("broken").exists() {
            return None;
        }
        fs::read_to_string(dir.join(id)).ok()?.parse().ok()
    }
}

impl Records for Files {
    fn list_many(&self, ctx: &RecordsCtx, projects: &[PathBuf]) -> Vec<Vec<Transcript>> {
        let all = || {
            let files = fs::read_dir(&ctx.dir).into_iter().flatten().flatten();
            files
                .filter_map(|file| {
                    let id = file.file_name().into_string().ok()?;
                    Some(Transcript {
                        modified: self.last(&ctx.dir, &id)?,
                        id,
                        began: None,
                        active: None,
                        size: 1,
                        title: None,
                        cwd: None,
                    })
                })
                .collect()
        };
        projects.iter().map(|_| all()).collect()
    }
    fn title(&self, _: &RecordsCtx, _: &str) -> Option<String> {
        None
    }
    fn history(
        &self,
        _: &RecordsCtx,
        _: &Path,
        _: Option<&Path>,
        _: &str,
    ) -> Result<crate::integrated::History, String> {
        Err("not read here".into())
    }
    fn answers_alone(&self) -> bool {
        self.0.id != "lists"
    }
    fn turns(&self, ctx: &RecordsCtx, _: &Path, _: Option<&Path>, id: &str) -> Option<Turns> {
        let last = self.last(&ctx.dir, id).filter(|_| self.answers_alone())?;
        Some(Turns {
            last: Some(last),
            began: None,
        })
    }
    fn going_on(
        &self,
        ctx: &RecordsCtx,
        _: &Path,
        _: Option<&Path>,
        id: &str,
        take: &TakeUp,
    ) -> GoingOn {
        if ctx.dir.join("broken").exists() || ctx.dir.join(id).exists() || !self.answers_alone() {
            crate::going_on::whole()
        } else {
            crate::going_on::missing(take.notes)
        }
    }
}

impl adapter::Harness for Files {
    fn describe(&self) -> &Description {
        self.0
    }
    fn detect(&self, _: &HashMap<String, String>) -> Option<PathBuf> {
        None
    }
    fn launch(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
        unreachable!()
    }
    fn resume(&self, _: &LaunchCtx, _: &str) -> Result<Surface, String> {
        unreachable!()
    }
    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        Some(&Launching)
    }
    fn records(&self) -> Option<&dyn Records> {
        Some(self)
    }
}

/// A core whose store keeps `ids` under one token, with `more` beside them.
fn core_with(name: &str, ids: &[&str], more: Value) -> (Core, Scratch, PathBuf) {
    let home = Scratch::new(name);
    let project = home.join("project");
    for dir in [&project, &home.join(".one"), &home.join(".two")] {
        fs::create_dir_all(dir).unwrap();
    }
    let registry = adapter::Registry::for_test(vec![
        Arc::new(Files(&ONE)),
        Arc::new(Files(&TWO)),
        Arc::new(Files(&LISTS)),
    ]);
    let core = Core::at_home_with_registry(
        Arc::new(Recorder::default()),
        Some(home.to_path_buf()),
        registry,
    );
    let mut data = json!({"mine": {}, "tokens": {}});
    data["mine"][project.to_str().unwrap()] = json!(ids);
    for id in ids {
        data["tokens"][id] = json!({"token": "row", "project": project});
    }
    for (key, value) in more.as_object().unwrap() {
        data[key] = value.clone();
    }
    let data: SessionData = serde_json::from_value(data).unwrap();
    core.session_store().unwrap().hand_over(data).unwrap();
    (core, home, project)
}

fn login(home: &Path, harness: &str, dir: &str) -> Value {
    json!({"existed": true, "harness": harness, "directory": null,
        "folder": home.join(dir), "defaultFolder": home.join(dir), "account": null})
}

/// Has the store name the harness of `id`, by the login it ran under.
fn named(core: &Core, id: &str, login: &Value) {
    core.session_store()
        .unwrap()
        .keep_login(
            &format!("{}:{id}", login["harness"].as_str().unwrap()),
            &serde_json::from_value(login.clone()).unwrap(),
        )
        .unwrap();
}

fn held(project: &Path, conversation: &str) -> crate::sessions_held::HeldRow {
    serde_json::from_value(json!({
        "token": "row", "project": project, "title": "Fix the relay", "harness": "one",
        "conversation": conversation, "harnessAccount": null, "started": null,
        "lastTurn": null, "running": false, "cwd": null, "run": null
    }))
    .unwrap()
}

/// The conversation and the harness a resume from another device starts.
fn resumed(core: &Core) -> Result<(String, String), String> {
    let started = core.sessions_held_resume("row")?;
    let about = core.started_entry(&started.id).unwrap().about;
    crate::integrated::stop(&core.integrated, &started.id).unwrap();
    let said = |key: &str| about[key].as_str().unwrap().to_owned();
    Ok((said("id"), said("agent")))
}

#[test]
fn a_conversation_is_asked_of_the_harness_the_store_names_for_it() {
    let (core, home, project) = core_with("row-harness", &["a", "b"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    fs::write(home.join(".two/b"), "2").unwrap();
    named(&core, "b", &login(&home, "two", ".two"));
    let settle = || core.settle_row("one", &project, "a", false);
    let settled = settle().unwrap();
    assert_eq!(settled.current, "b");
    assert_eq!(settled.conversations["b"].agent, "two");
    // Its harness cannot look: the older one is not the answer.
    fs::write(home.join(".two/broken"), "").unwrap();
    assert!(settle().is_err());
    // Its harness looked and has nothing of it.
    fs::remove_file(home.join(".two/broken")).unwrap();
    fs::remove_file(home.join(".two/b")).unwrap();
    assert_eq!(settle().unwrap().current, "a");
    // The folder it ran in is not there.
    fs::rename(home.join(".two"), home.join("unmounted")).unwrap();
    assert!(settle().is_err());
}

#[test]
fn a_conversation_of_a_harness_that_is_not_here_is_unread() {
    let models = |agent: &str| json!({"desktop": {"models": [["b", agent, null, null]]}});
    for (name, more, reads) in [
        ("row-gone", models("two"), true),
        ("row-unknown", models("elsewhere"), false),
        ("row-unnamed", json!({}), true),
    ] {
        let (core, home, project) = core_with(name, &["a", "b"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        let settled = core.settle_row("one", &project, "a", false);
        assert_eq!(settled.is_ok(), reads, "{name}");
        // The machine offers it on the same answer.
        assert_eq!(core.sessions_held().len(), usize::from(reads), "{name}");
    }
    let (core, home, project) = core_with("row-login", &["a", "b"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    named(&core, "b", &login(&home, "elsewhere", ".one"));
    assert!(core.settle_row("one", &project, "a", false).is_err());
}

#[test]
fn a_conversation_no_harness_is_named_for_is_unread_while_one_cannot_look() {
    let (core, home, project) = core_with("row-any", &["a", "b"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    fs::write(home.join(".two/broken"), "").unwrap();
    assert!(core.settle_row("one", &project, "a", false).is_err());
    fs::remove_file(home.join(".two/broken")).unwrap();
    // The session has had a harness that cannot say what is gone.
    named(&core, "a", &login(&home, "one", ".one"));
    assert_eq!(
        core.settle_row("one", &project, "a", false)
            .unwrap()
            .current,
        "a"
    );
    named(&core, "a", &login(&home, "lists", ".one"));
    assert!(core.settle_row("one", &project, "a", false).is_err());
}

#[test]
fn a_conversation_is_read_in_the_folder_it_ran_in_though_its_account_has_left() {
    let (core, home, project) = core_with("row-account", &["a", "b"], json!({}));
    fs::create_dir_all(home.join("left")).unwrap();
    fs::write(home.join(".one/a"), "1").unwrap();
    fs::write(home.join("left/b"), "2").unwrap();
    let mut left = login(&home, "one", "left");
    left["directory"] = json!(home.join("left"));
    named(&core, "b", &left);
    let settle = || core.settle_row("one", &project, "a", false);
    assert_eq!(settle().unwrap().current, "b");
    // With that folder away, as on a disk that is not mounted, no other
    // folder says that the conversation is gone.
    fs::rename(home.join("left"), home.join("away")).unwrap();
    assert!(settle().is_err());
}

#[test]
fn a_harness_that_only_lists_its_conversations_is_read_by_its_list() {
    let (core, home, _) = core_with("row-lists", &["a", "b"], json!({}));
    fs::create_dir_all(home.join(".lists")).unwrap();
    for (id, last) in [("a", "1"), ("b", "2")] {
        fs::write(home.join(".lists").join(id), last).unwrap();
        named(&core, id, &login(&home, "lists", ".lists"));
    }
    let rows = core.sessions_held();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].conversation.as_deref(), Some("b"));
    assert_eq!(resumed(&core).unwrap(), ("b".into(), "lists".into()));
    // Not in the list, it may still be the latest.
    fs::remove_file(home.join(".lists/b")).unwrap();
    assert!(resumed(&core).is_err());
}

#[test]
fn a_session_whose_later_conversation_was_archived_starts_on_the_one_offered() {
    for links in [json!({}), json!({"b": {"from": "a", "took": "a"}})] {
        let more = json!({ "continuations": links });
        let (core, home, project) = core_with("row-archived", &["a", "b"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        fs::write(home.join(".one/b"), "2").unwrap();
        let archive = Change::Disown {
            project: project.to_string_lossy().into_owned(),
            id: "b".into(),
        };
        core.session_store_update(&archive, None).unwrap();
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].conversation.as_deref(), Some("a"));
        assert_eq!(resumed(&core).unwrap().0, "a");
    }
}

#[test]
fn a_session_whose_latest_cannot_be_read_is_not_offered_until_it_can() {
    for links in [json!({}), json!({"b": {"from": "a", "took": "a"}})] {
        let more = json!({ "continuations": links });
        let (core, home, _) = core_with("row-offered", &["a", "b"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        fs::write(home.join(".two/b"), "2").unwrap();
        fs::write(home.join(".two/broken"), "").unwrap();
        named(&core, "b", &login(&home, "two", ".two"));
        assert!(core.sessions_held().is_empty());
        fs::remove_file(home.join(".two/broken")).unwrap();
        // The store is written, so it is read again at once.
        let adopt = Change::Adopt {
            project: "/elsewhere".into(),
            id: "z".into(),
        };
        core.session_store_update(&adopt, None).unwrap();
        assert_eq!(
            core.sessions_held()[0].conversation.as_deref(),
            Some("b"),
            "{links}"
        );
        assert_eq!(resumed(&core).unwrap(), ("b".into(), "two".into()));
    }
}

#[test]
fn another_device_starts_the_conversation_a_session_has_now() {
    // A missing link, a wrong one, and links that are right.
    for links in [
        json!({"b": {"from": "a", "took": "a"}}),
        json!({"b": {"from": "a", "took": "a"}, "c": {"from": "a", "took": "a"}}),
        json!({"b": {"from": "a", "took": "a"}, "c": {"from": "b", "took": "b"}}),
    ] {
        let more = json!({ "continuations": links });
        let (core, home, project) = core_with("row-resume", &["a", "b", "c"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        fs::write(home.join(".one/b"), "2").unwrap();
        fs::write(home.join(".two/c"), "3").unwrap();
        core.sessions_held_here(vec![held(&project, "b")]);
        assert_eq!(resumed(&core).unwrap(), ("c".into(), "two".into()));
        let mut by_hand = held(&project, "b");
        by_hand.detached = Some(true);
        core.sessions_held_here(vec![by_hand]);
        assert_eq!(resumed(&core).unwrap().0, "b", "{links}");
    }
}

#[test]
fn of_two_rows_of_a_session_other_devices_are_told_the_one_that_went_on() {
    let more = json!({"continuations": {"b": {"from": "a", "took": "a"}}});
    let (core, _home, project) = core_with("row-told", &["a", "b"], more);
    let mut earlier = held(&project, "a");
    earlier.last_turn = Some(9);
    core.sessions_held_here(vec![earlier, held(&project, "b")]);
    let rows = core.sessions_held();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].conversation.as_deref(), Some("b"));
}
