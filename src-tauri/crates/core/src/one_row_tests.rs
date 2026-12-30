//! Which conversation a session is started on, over harnesses whose
//! records are plain files, and what a machine with no window offers.
use crate::adapter::{self, said_mode, Caps, Description, LaunchCtx, PermissionMode, Surface};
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

const ONES: &[PermissionMode] = &[
    said_mode("free", "Free", 4, true, true, ""),
    said_mode("edits", "Edits", 2, true, true, ""),
    said_mode("asks", "Asks", 1, true, true, ""),
    said_mode("plan", "Plan", 0, true, false, ""),
];
/// Has none that cannot edit.
const TWOS: &[PermissionMode] = &[
    said_mode("wide", "Wide", 5, true, true, ""),
    said_mode("careful", "Careful", 1, true, true, ""),
];

const fn harness(
    id: &'static str,
    dir: &'static str,
    modes: &'static [PermissionMode],
) -> Description {
    Description {
        modes: Cow::Borrowed(modes),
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

static JUDGED: Description = {
    let mut judged = harness("judged", ".judged", &[]);
    judged.conversation_policies = Some(crate::conversation_policy::MODES);
    judged
};
static ONE: Description = harness("one", ".one", ONES);
static TWO: Description = harness("two", ".two", TWOS);
/// Says when its conversations had their turns only in its list.
static LISTS: Description = harness("lists", ".lists", ONES);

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

/// Keeps the mode each start is given in the project's `mode`, and has a
/// conversation's own on record in the project's file named after it.
struct InMode;

impl crate::integrated::Protocol for InMode {
    fn name(&self) -> &'static str {
        "in-mode"
    }
    fn command(
        &self,
        launch: &crate::integrated::Launch,
    ) -> Result<crate::integrated::Prepared, String> {
        fs::write(launch.project.join("mode"), launch.mode.unwrap_or("")).unwrap();
        fs::write(
            launch.project.join("policy"),
            serde_json::to_string(&launch.policy).unwrap(),
        )
        .unwrap();
        Launching.command(launch)
    }
    fn driver(&self, launch: &crate::integrated::Launch) -> Box<dyn crate::integrated::Driver> {
        Launching.driver(launch)
    }
    fn resumed_mode(
        &self,
        _: &Path,
        _: Option<&Path>,
        _: &HashMap<String, String>,
        folder: &Path,
        session: &str,
    ) -> Option<String> {
        fs::read_to_string(folder.join(format!("{session}.mode"))).ok()
    }
    fn trusted(&self, _: &Path, _: Option<&Path>, _: &HashMap<String, String>, _: &Path) -> bool {
        true
    }
    fn trust(
        &self,
        _: &Path,
        _: Option<&Path>,
        _: &HashMap<String, String>,
        _: &Path,
    ) -> Result<(), String> {
        Ok(())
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
    /// The live conversation stays up until stopped. The others end at once.
    fn resume(&self, ctx: &LaunchCtx, id: &str) -> Result<Surface, String> {
        fs::write(ctx.project.join("mode"), ctx.mode.unwrap_or("")).unwrap();
        if id == "live" {
            return Ok(Surface::Pty(portable_pty::CommandBuilder::new("cat")));
        }
        let mut command = portable_pty::CommandBuilder::new(std::env::current_exe().unwrap());
        command.arg("--help");
        Ok(Surface::Pty(command))
    }
    fn integrated(&self) -> Option<&dyn crate::integrated::Protocol> {
        Some(&InMode)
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
        Arc::new(Files(&JUDGED)),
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
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1, "{name}");
        assert_eq!(rows[0].waits_for.is_none(), reads, "{name}");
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
fn a_session_whose_latest_cannot_be_read_says_so_until_it_can() {
    for links in [json!({}), json!({"b": {"from": "a", "took": "a"}})] {
        let more = json!({ "continuations": links });
        let (core, home, _) = core_with("row-offered", &["a", "b"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        fs::write(home.join(".two/b"), "2").unwrap();
        fs::write(home.join(".two/broken"), "").unwrap();
        named(&core, "b", &login(&home, "two", ".two"));
        let rows = core.sessions_held();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].waits_for.is_some());
        assert!(resumed(&core).is_err());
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

/// Has a row on `a` started from another device, where the session went on
/// to `b` of `harness`, which recorded the mode `ended`, and answers whether
/// it reads only, and the mode it starts in.
fn started_on(
    name: &str,
    harness: &str,
    row: Value,
    more: Value,
    ended: Option<&str>,
) -> (Option<String>, bool, Option<String>) {
    let mut all = json!({"continuations": {"b": {"from": "a", "took": "a"}}});
    for (key, value) in more.as_object().unwrap() {
        all[key] = value.clone();
    }
    let (core, home, project) = core_with(name, &["a", "b"], all);
    fs::write(home.join(".one/a"), "1").unwrap();
    fs::write(home.join(format!(".{harness}/b")), "2").unwrap();
    if let Some(ended) = ended {
        fs::write(project.join("b.mode"), ended).unwrap();
    }
    let mut held = serde_json::to_value(held(&project, "a")).unwrap();
    for (key, value) in row.as_object().unwrap() {
        held[key] = value.clone();
    }
    core.sessions_held_here(vec![serde_json::from_value(held).unwrap()]);
    let started = core.sessions_held_resume("row").unwrap();
    let on = core.started_entry(&started.id).unwrap().about["id"].clone();
    let run = core.runs_here().remove(0);
    crate::integrated::stop(&core.integrated, &started.id).unwrap();
    (
        on.as_str().map(str::to_owned),
        run.reads_only.unwrap(),
        fs::read_to_string(project.join("mode"))
            .ok()
            .filter(|mode| !mode.is_empty()),
    )
}

#[test]
fn a_session_starts_reading_only_where_its_row_or_the_conversation_it_went_on_to_does() {
    let window = |limits: Value| json!({"desktop": {"limits": limits}});
    for (name, row, more, reads) in [
        (
            "limit-core",
            json!(false),
            json!({"readsOnly": {"b": true}}),
            true,
        ),
        (
            "limit-window",
            json!(false),
            window(json!({"b": {"readsOnly": true}})),
            true,
        ),
        (
            "limit-row",
            json!(true),
            json!({"readsOnly": {"b": false}}),
            true,
        ),
        (
            "limit-first",
            json!(null),
            window(json!({"a": {"readsOnly": true}})),
            true,
        ),
        (
            "limit-off",
            json!(false),
            json!({"readsOnly": {"a": true, "b": false}}),
            false,
        ),
        ("limit-none", json!(false), json!({}), false),
        ("limit-unsaid", json!(null), json!({}), false),
    ] {
        let (session, reading, _) = started_on(name, "one", json!({"readsOnly": row}), more, None);
        assert_eq!(session.as_deref(), Some("b"), "{name}");
        assert_eq!(reading, reads, "{name}");
    }
}

#[test]
fn a_session_reads_only_where_only_one_between_is_known_to_have() {
    let links = json!({"b": {"from": "a", "took": "a"}, "c": {"from": "b", "took": "b"}});
    for (name, on, reads) in [("limit-between", "a", true), ("limit-since", "b", false)] {
        let known = if on == "a" { "b" } else { "a" };
        let more = json!({"continuations": links, "readsOnly": {known: true}});
        let (core, home, project) = core_with(name, &["a", "b", "c"], more);
        for (id, last) in [("a", "1"), ("b", "2"), ("c", "3")] {
            fs::write(home.join(".one").join(id), last).unwrap();
        }
        let mut row = held(&project, on);
        row.reads_only = Some(false);
        core.sessions_held_here(vec![row]);
        let started = core.sessions_held_resume("row").unwrap();
        let on = core.started_entry(&started.id).unwrap().about["id"].clone();
        let runs = crate::integrated::settings(&core.integrated, &started.id).unwrap();
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
        assert_eq!((on.as_str(), runs.reads_only), (Some("c"), reads), "{name}");
    }
}

#[test]
fn a_session_starts_in_the_narrower_mode_of_its_row_and_the_conversation_it_went_on_to() {
    for (name, onto, row, own, mode, reads) in [
        (
            "mode-own",
            "one",
            "edits",
            Some("plan"),
            Some("plan"),
            false,
        ),
        (
            "mode-row",
            "one",
            "plan",
            Some("edits"),
            Some("plan"),
            false,
        ),
        ("mode-asks", "one", "asks", None, Some("asks"), false),
        ("mode-unknown", "one", "free", None, Some("free"), false),
        (
            "mode-over",
            "two",
            "asks",
            Some("wide"),
            Some("careful"),
            false,
        ),
        ("mode-plan", "two", "plan", None, Some("careful"), true),
        (
            "mode-other",
            "two",
            "edits",
            Some("careful"),
            Some("careful"),
            false,
        ),
    ] {
        let more = json!({"desktop": {"limits": {"b": {"mode": own}}}});
        let said = json!({"mode": row, "readsOnly": false});
        let (session, reading, started) = started_on(name, onto, said, more, None);
        assert_eq!(session.as_deref(), Some("b"), "{name}");
        assert_eq!((started.as_deref(), reading), (mode, reads), "{name}");
    }
}

#[test]
fn a_session_goes_no_further_than_its_row_where_only_the_transcript_names_a_mode() {
    let kept = |most: &str| json!({"desktop": {"limits": {"b": {"most": most}}}});
    for (name, onto, row, more, ended, mode) in [
        (
            "most-row",
            "one",
            json!("edits"),
            json!({}),
            Some("free"),
            "edits",
        ),
        (
            "most-own",
            "one",
            json!("edits"),
            json!({}),
            Some("plan"),
            "plan",
        ),
        ("most-none", "one", json!("edits"), json!({}), None, "edits"),
        (
            "most-over",
            "two",
            json!("edits"),
            json!({}),
            Some("wide"),
            "careful",
        ),
        (
            "most-kept",
            "one",
            json!("free"),
            kept("edits"),
            Some("free"),
            "edits",
        ),
        (
            "most-only",
            "one",
            json!(null),
            kept("edits"),
            Some("free"),
            "edits",
        ),
        (
            "most-unsaid",
            "one",
            json!(null),
            json!({}),
            Some("free"),
            "free",
        ),
    ] {
        let said = json!({"mode": row, "readsOnly": false});
        let (session, _, started) = started_on(name, onto, said, more, ended);
        assert_eq!(session.as_deref(), Some("b"), "{name}");
        assert_eq!(started.as_deref(), Some(mode), "{name}");
    }
}

#[test]
fn a_terminal_goes_no_further_than_it_is_held_to() {
    let (core, _home, project) = core_with("most-terminal", &["a"], json!({}));
    // What the start names and is held to, the mode the conversation ended
    // in, and the mode it starts in with what it says it was held to.
    for (named, most, ended, mode, held) in [
        (None, Some("edits"), Some("free"), "edits", Some("edits")),
        (None, Some("edits"), Some("plan"), "plan", Some("edits")),
        (None, Some("edits"), None, "edits", Some("edits")),
        (Some("free"), Some("edits"), Some("plan"), "free", None),
        // Held to nothing, or to no mode it knows, its agent decides.
        (None, None, Some("free"), "", None),
        (None, Some("unheard"), Some("free"), "", None),
    ] {
        let case = format!("{named:?} {most:?} {ended:?}");
        let record = project.join("a.mode");
        match ended {
            Some(ended) => fs::write(&record, ended).unwrap(),
            None => fs::remove_file(&record).unwrap(),
        }
        let params = json!({
            "agent": "one", "project": project, "session": "a",
            "mode": named, "mostMode": most, "cols": 80, "rows": 24,
        });
        let output = |_: &str| -> crate::events::Output { Box::new(|_: &[u8]| true) };
        let spawned = crate::protocol::dispatch(&core, "pty_spawn", params, output).unwrap();
        let started = fs::read_to_string(project.join("mode")).unwrap();
        assert_eq!(started, mode, "{case}");
        assert_eq!(spawned["mostMode"].as_str(), held, "{case}");
    }
}

#[test]
fn a_row_already_moved_goes_no_further_than_it_is_kept_to() {
    let more = json!({"desktop": {"limits": {"a": {"most": "edits"}}}});
    let (core, home, project) = core_with("most-stays", &["a"], more);
    fs::write(home.join(".one/a"), "1").unwrap();
    fs::write(project.join("a.mode"), "free").unwrap();
    core.sessions_held_here(vec![held(&project, "a")]);
    assert_eq!(resumed(&core).unwrap().0, "a");
    assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), "edits");
}

#[test]
fn a_session_that_reads_only_as_a_precaution_is_not_kept_so() {
    let links = json!({"b": {"from": "a", "took": "a"}});
    for (name, limits, cautious) in [
        ("cautious", json!({}), true),
        ("cautious-chosen", json!({"a": {"readsOnly": true}}), false),
    ] {
        let more = json!({"continuations": links, "desktop": {"limits": limits}});
        let (core, home, project) = core_with(name, &["a", "b"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        fs::write(home.join(".one/b"), "2").unwrap();
        // As a machine with no window lists a conversation it knows nothing of.
        let mut row = held(&project, "a");
        (row.reads_only, row.precaution) = (Some(true), true);
        core.sessions_held_here(vec![row]);
        let started = core.sessions_held_resume("row").unwrap();
        let run = core.runs_here().remove(0);
        let snapshot = core.integrated_snapshot(&started.id).unwrap();
        crate::integrated::stop(&core.integrated, &started.id).unwrap();
        assert_eq!(run.reads_only, Some(true), "{name}");
        assert_eq!(
            (run.precaution, snapshot.precaution),
            (cautious, cautious),
            "{name}"
        );
        let mut run = run;
        run.conversation = Some("b".into());
        let kept = crate::sessions_held::reads_only_unkept(&[run], &SessionData::default());
        assert_eq!(kept.is_empty(), cautious, "{name}");
    }
}

#[test]
fn a_session_goes_on_under_a_policy_where_chord_judges_for_the_harness() {
    use crate::conversation_policy::{Policy, MODES};
    use crate::row_limits::{moved, From};
    let judged = Description {
        conversation_policies: Some(MODES),
        ..harness("judged", ".judged", &[])
    };
    let on = |mode, own: Value| {
        let data = json!({"desktop": {"limits": {"b": {"mode": own}}}});
        let data: SessionData = serde_json::from_value(data).unwrap();
        let from = From {
            id: "a",
            harness: Some(&ONE),
            mode: Some(mode),
            reads_only: None,
        };
        let limits = moved(&data, &from, "b", Some(&judged));
        assert_eq!(limits.mode, None);
        limits.policy.and_then(|policy| policy.selected)
    };
    assert_eq!(on("asks", json!(null)), Some(Policy::AskFirst));
    assert_eq!(on("asks", json!("auto")), Some(Policy::AskFirst));
    assert_eq!(on("free", json!("acceptEdits")), Some(Policy::AcceptEdits));
    assert_eq!(on("free", json!(null)), Some(Policy::Auto));
}

#[test]
fn phone_resume_keeps_the_mode_on_the_same_conversation() {
    let more = json!({"desktop": {"limits": {"a": {"mode": "plan"}}}});
    let (core, home, project) = core_with("phone-mode", &["a"], more);
    fs::write(home.join(".one/a"), "1").unwrap();
    core.sessions_held_here(vec![held(&project, "a")]);
    resumed(&core).unwrap();
    assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), "plan");
}

#[test]
fn phone_resume_keeps_the_policy_on_the_same_or_a_later_conversation() {
    for (name, ids) in [
        ("phone-stays", &["a"][..]),
        ("phone-moves", &["a", "b"][..]),
    ] {
        let more = json!({"desktop": {"limits": {"a": {"mode": "plan"}, "b": {"mode": "auto"}}}});
        let (core, home, project) = core_with(name, ids, more);
        fs::create_dir(home.join(".judged")).unwrap();
        for (index, id) in ids.iter().enumerate() {
            fs::write(home.join(".judged").join(id), (index + 1).to_string()).unwrap();
            named(&core, id, &login(&home, "judged", ".judged"));
        }
        let mut row = held(&project, "a");
        row.harness = "judged".into();
        core.sessions_held_here(vec![row]);
        assert_eq!(resumed(&core).unwrap().0, *ids.last().unwrap());
        let policy: Value =
            serde_json::from_slice(&fs::read(project.join("policy")).unwrap()).unwrap();
        assert_eq!(policy["selected"], "plan", "{name}");
        assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), "");
    }
}

#[test]
fn an_unreadable_latest_conversation_leaves_one_row_with_a_reason_and_cannot_start() {
    let (core, home, _) = core_with("row-unreadable", &["a", "b"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    named(&core, "b", &login(&home, "gone", ".gone"));
    let rows = core.sessions_held();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].conversation.as_deref(), Some("a"));
    assert!(rows[0].waits.is_none());
    assert!(rows[0]
        .waits_for
        .as_ref()
        .unwrap()
        .as_str()
        .contains("could not be read"));
    assert!(resumed(&core).is_err());
}

#[test]
fn the_row_remains_when_the_login_folder_of_both_conversations_is_away() {
    let (core, home, _) = core_with("row-folder-away", &["a", "b"], json!({}));
    for id in ["a", "b"] {
        named(&core, id, &login(&home, "two", ".two"));
    }
    fs::rename(home.join(".two"), home.join("away")).unwrap();
    let rows = core.sessions_held();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].waits_for.is_some());
    assert!(resumed(&core).is_err());
}

#[cfg(all(
    any(target_os = "macos", target_os = "linux"),
    not(target_env = "musl")
))]
#[test]
fn an_unsettled_session_cannot_be_offered_for_a_move() {
    let (core, home, project) = core_with("hold-unreadable", &["a", "b"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    named(&core, "b", &login(&home, "gone", ".gone"));
    let request =
        serde_json::from_value(json!({"token":"row","claim":"move","target":"away"})).unwrap();
    for window in [false, true] {
        if window {
            core.sessions_held_here(vec![held(&project, "a")]);
        }
        assert_eq!(
            core.session_hold(&request).unwrap_err(),
            crate::sessions_held::UNREADABLE
        );
    }
}

#[test]
fn the_agent_recorded_a_later_mode_than_the_window() {
    for (old, last) in [
        ("free", "plan"),
        ("free", "asks"),
        ("plan", "edits"),
        ("asks", "free"),
    ] {
        let more = json!({"readsOnly": {"a": false}, "desktop": {"limits": {"a": {"mode": old}}}});
        let (core, home, project) = core_with("later-mode", &["a"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        fs::write(project.join("a.mode"), last).unwrap();
        resumed(&core).unwrap();
        assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), last);
    }
}

#[test]
fn a_phone_choice_outlasts_the_run_even_without_a_transcript_mode() {
    use crate::integrated::{self, Event};
    for (old, chosen) in [("free", "plan"), ("plan", "free")] {
        let more = json!({"readsOnly": {"a": false}, "desktop": {"limits": {"a": {"mode": old}}}});
        let (core, home, project) = core_with("phone-choice", &["a"], more);
        fs::write(home.join(".one/a"), "1").unwrap();
        let run = core.sessions_held_resume("row").unwrap();
        integrated::tell(
            &core.integrated,
            &run.id,
            Event::Configured {
                model: None,
                mode: Some(chosen.into()),
                effort: None,
                efforts: vec![],
            },
        );
        integrated::stop_for_takeover(&core.integrated, &run.id).unwrap();
        resumed(&core).unwrap();
        assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), chosen);
    }
}

#[test]
fn a_server_keeps_the_selected_policy_without_a_desktop_record() {
    use crate::conversation_policy::{Policy, Selection};
    use crate::integrated::{self, Event};
    let (core, home, project) = core_with("remote-policy", &["a"], json!({"readsOnly":{"a":true}}));
    fs::create_dir(home.join(".judged")).unwrap();
    fs::write(home.join(".judged/a"), "1").unwrap();
    named(&core, "a", &login(&home, "judged", ".judged"));
    let run = core.sessions_held_resume("row").unwrap();
    let policy = Selection {
        selected: Some(Policy::Auto),
        parent_standing: None,
    }
    .resolve(None, true);
    integrated::tell(
        &core.integrated,
        &run.id,
        Event::ConversationPolicy { policy },
    );
    integrated::stop_for_takeover(&core.integrated, &run.id).unwrap();
    resumed(&core).unwrap();
    let policy: Value = serde_json::from_slice(&fs::read(project.join("policy")).unwrap()).unwrap();
    assert_eq!(policy["selected"], "auto");
}

#[test]
fn a_child_resumed_without_its_parent_goes_no_further_than_it_allowed() {
    use crate::conversation_policy::{Policy, Selection};
    use crate::integrated::{self, Event};
    for reads_only in [false, true] {
        let more = json!({"readsOnly": {"a": reads_only}});
        let (core, home, project) = core_with("child-policy", &["a"], more);
        fs::create_dir(home.join(".judged")).unwrap();
        fs::write(home.join(".judged/a"), "1").unwrap();
        named(&core, "a", &login(&home, "judged", ".judged"));
        let run = core.sessions_held_resume("row").unwrap();
        let policy = Selection {
            selected: Some(Policy::Auto),
            parent_standing: Some(1),
        }
        .resolve(None, reads_only);
        integrated::tell(
            &core.integrated,
            &run.id,
            Event::ConversationPolicy { policy },
        );
        integrated::stop_for_takeover(&core.integrated, &run.id).unwrap();
        resumed(&core).unwrap();
        let policy: Value =
            serde_json::from_slice(&fs::read(project.join("policy")).unwrap()).unwrap();
        assert_eq!(policy["selected"], "askFirst");
    }
}

#[test]
fn the_policy_a_desktop_starts_on_a_server_is_kept_on_ready() {
    use crate::integrated::{self, Event};
    let (core, home, project) = core_with("desktop-policy", &["a"], json!({}));
    fs::create_dir(home.join(".judged")).unwrap();
    fs::write(home.join(".judged/a"), "1").unwrap();
    named(&core, "a", &login(&home, "judged", ".judged"));
    let params = json!({"agent":"judged", "project":project, "session":"a", "token":"row", "policy":{"selected":"plan"}});
    let output = |_: &str| -> crate::events::Output { Box::new(|_: &[u8]| true) };
    let run = crate::protocol::dispatch(&core, "integrated_start", params, output).unwrap();
    let id = run["id"].as_str().unwrap();
    integrated::tell(
        &core.integrated,
        id,
        Event::Ready {
            session_id: "a".into(),
            model: None,
            mode: None,
            effort: None,
            version: None,
            models: vec![],
            modes: vec![],
            efforts: vec![],
            commands: vec![],
            default_model: None,
        },
    );
    integrated::stop_for_takeover(&core.integrated, id).unwrap();
    resumed(&core).unwrap();
    let policy: Value = serde_json::from_slice(&fs::read(project.join("policy")).unwrap()).unwrap();
    assert_eq!(policy["selected"], "plan");
}

#[test]
fn a_window_change_of_unknown_age_cannot_widen_a_run_choice() {
    use crate::integrated::{self, Event};
    let (core, home, project) = core_with("unsure-mode", &["a"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    let run = core.sessions_held_resume("row").unwrap();
    integrated::tell(
        &core.integrated,
        &run.id,
        Event::Configured {
            model: None,
            mode: Some("plan".into()),
            effort: None,
            efforts: vec![],
        },
    );
    integrated::stop_for_takeover(&core.integrated, &run.id).unwrap();
    core.session_store_update(
        &Change::Desktop {
            snapshot: json!({"limits":{"a":{"mode":"free"}}}),
        },
        None,
    )
    .unwrap();
    resumed(&core).unwrap();
    assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), "plan");
}

#[test]
fn a_terminal_can_leave_a_later_mode_than_the_core_run() {
    let (core, home, project) = core_with("terminal-later", &["a"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    core.session_store_update(
        &Change::RunMode {
            id: "a".into(),
            harness: "one".into(),
            mode: Some("free".into()),
        },
        None,
    )
    .unwrap();
    let params = json!({"agent":"one", "project":project, "session":"a", "mode":"free", "cols":80, "rows":24});
    let output = |_: &str| -> crate::events::Output { Box::new(|_: &[u8]| true) };
    let spawned = crate::protocol::dispatch(&core, "pty_spawn", params, output).unwrap();
    core.sessions
        .wait_until_gone(spawned["ptyId"].as_str().unwrap());
    fs::write(project.join("a.mode"), "plan").unwrap();
    resumed(&core).unwrap();
    assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), "plan");
}

#[test]
fn a_later_ceiling_of_unknown_age_still_limits_the_run() {
    let (core, home, project) = core_with("later-ceiling", &["a"], json!({}));
    fs::write(home.join(".one/a"), "1").unwrap();
    core.session_store_update(
        &Change::RunMode {
            id: "a".into(),
            harness: "one".into(),
            mode: Some("free".into()),
        },
        None,
    )
    .unwrap();
    core.session_store_update(
        &Change::Desktop {
            snapshot: json!({"limits":{"a":{"most":"asks"}}}),
        },
        None,
    )
    .unwrap();
    resumed(&core).unwrap();
    assert_eq!(fs::read_to_string(project.join("mode")).unwrap(), "asks");
}

#[test]
fn the_core_mode_limits_the_transcript_without_overriding_a_narrower_one() {
    for (run, transcript, expected) in [
        ("free", "plan", "plan"),
        ("free", "asks", "asks"),
        ("plan", "edits", "plan"),
    ] {
        for window in [false, true] {
            let more = json!({"runModes": {"a": {"harness": "one", "mode": run}}, "readsOnly": {"a": false}});
            let (core, home, project) = core_with("mode-limit", &["a"], more);
            fs::write(home.join(".one/a"), "1").unwrap();
            fs::write(project.join("a.mode"), transcript).unwrap();
            if window {
                core.sessions_held_here(vec![held(&project, "a")]);
            }
            resumed(&core).unwrap();
            assert_eq!(
                fs::read_to_string(project.join("mode")).unwrap(),
                expected,
                "run {run}, transcript {transcript}, window {window}"
            );
        }
    }
}

#[test]
fn the_core_mode_also_limits_a_resume_on_a_later_conversation() {
    for (id, mode) in [("a", "asks"), ("b", "free")] {
        let more = json!({"runModes": {id: {"harness": "one", "mode": mode}}});
        let (session, _, started) = started_on(
            "later-mode-limit",
            "one",
            json!({"readsOnly": false}),
            more,
            Some("plan"),
        );
        assert_eq!(session.as_deref(), Some("b"));
        assert_eq!(started.as_deref(), Some("plan"), "record on {id}");
    }
}

#[test]
fn a_live_terminal_releases_the_native_mode_and_leaves_a_selected_policy() {
    for (agent, mode, kept) in [("one", "free", false), ("judged", "plan", true)] {
        let more = json!({"runModes": {"live": {"harness": agent, "mode": mode}}});
        let (core, _home, project) = core_with("live-terminal", &["live"], more);
        let params =
            json!({"agent":agent, "project":project, "session":"live", "cols":80, "rows":24});
        let output = |_: &str| -> crate::events::Output { Box::new(|_: &[u8]| true) };
        let spawned = crate::protocol::dispatch(&core, "pty_spawn", params, output).unwrap();
        let id = spawned["ptyId"].as_str().unwrap();
        let during = core.session_store().unwrap().get();
        core.pty_kill(id).unwrap();
        core.sessions.wait_until_gone(id);
        assert_eq!(
            during.unwrap().data.run_modes.contains_key("live"),
            kept,
            "{agent}"
        );
    }
}

#[test]
fn choosing_plan_again_before_confirmation_limits_the_next_phone_start() {
    for field in ["mode", "most"] {
        let (core, home, project) = core_with("choose-again", &["a"], json!({}));
        fs::write(home.join(".one/a"), "1").unwrap();
        let save = |limits| {
            core.session_store_update(
                &Change::Desktop {
                    snapshot: json!({"limits": {"a": limits}}),
                },
                None,
            )
            .unwrap();
        };
        save(json!({field: "plan"}));
        core.session_store_update(
            &Change::RunMode {
                id: "a".into(),
                harness: "one".into(),
                mode: Some("free".into()),
            },
            None,
        )
        .unwrap();
        save(json!({"mode": "free"}));
        save(json!({field: "plan"}));
        resumed(&core).unwrap();
        assert_eq!(
            fs::read_to_string(project.join("mode")).unwrap(),
            "plan",
            "{field}"
        );
    }
}
