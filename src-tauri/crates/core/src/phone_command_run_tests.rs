use super::*;
use crate::{
    account_crypto::wire::Platform,
    api::tests::{held_by_a_window, held_row},
    caller::{from_device, RelayDevice},
    events::testing::Waits,
    integrated::tests::{offer, ready, reply_block},
};
use std::sync::Arc;

fn phone(n: u8) -> RelayDevice {
    RelayDevice {
        id: [n; 16].into(),
        platform: Some(Platform::Ios),
    }
}

fn call(core: &Core, n: u8, method: &str, params: Value) -> Result<Value, String> {
    from_device(Some(phone(n)), || {
        crate::protocol::dispatch(core, method, params, |_| Box::new(|_| true))
    })
}

fn request(core: &Core, n: u8) -> Value {
    let list = call(core, n, "phone_command_offers", json!({"token":"t-held"})).unwrap();
    assert_eq!(list["offers"][0]["block"], "b", "{list}");
    json!({"token":"t-held", "id":Uuid::new_v4().to_string(), "folder":list["folder"], "offer":list["offers"][0]["offer"]})
}

fn start(core: &Arc<Core>, project: &Path) -> String {
    core.serve_phone_projects();
    let id = core.sessions_held_resume("t-held").unwrap().id;
    let mut row = held_row(project, Some(&id));
    row.reads_only = Some(true);
    core.sessions_held_here(vec![row]);
    ready(&core.integrated, &id, "c-1");
    id
}

#[test]
fn one_offer_two_phones_and_a_lost_reply_run_once() {
    let (core, recorder, home, project) = held_by_a_window("phone-command-run-once");
    let core = Arc::new(core);
    let id = start(&core, &project);
    let text = "printf '%s' 'a & b' >> ran";
    offer(&core.integrated, &id, &format!("Here: `! {text}`"));
    let first = request(&core, 1);
    let second = request(&core, 2);
    assert_eq!(first["offer"], second["offer"]);
    let snapshot = call(&core, 1, "integrated_snapshot", json!({"id":id})).unwrap();
    assert_eq!(snapshot["phoneFolder"], json!(project));
    assert_eq!(snapshot["phoneCommands"], true);
    let replies = std::thread::scope(|s| {
        let a = s.spawn(|| call(&core, 1, "phone_command_run", first.clone()).unwrap());
        let b = call(&core, 2, "phone_command_run", second.clone()).unwrap();
        [a.join().unwrap(), b]
    });
    let accepted = |r: &Value| matches!(r["state"].as_str(), Some("running" | "ended"));
    assert_eq!(
        replies.iter().filter(|r| accepted(r)).count(),
        1,
        "{replies:?}"
    );
    let (device, sent) = if accepted(&replies[0]) {
        (1, first)
    } else {
        (2, second)
    };
    assert!(replies
        .iter()
        .any(|r| r["state"] == "notRun" && r["reason"] == "spent"));
    let query = json!({"id":sent["id"]});
    Waits::default().until(
        || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .map(|(_, e)| e.clone())
                .collect()
        },
        |e| e["command"] == sent["id"] && e["state"] == "done" && e["text"] == text,
    );
    assert_eq!(
        call(&core, device, "phone_command_state", query.clone()).unwrap()["state"],
        "ended"
    );
    assert!(call(&core, 3 - device, "phone_command_state", query.clone()).is_err());
    assert!(call(&core, 3 - device, "phone_command_run", sent.clone()).is_err());
    let mut changed = sent.clone();
    changed["token"] = json!("elsewhere");
    assert!(call(&core, device, "phone_command_run", changed).is_err());
    assert_eq!(
        call(&core, device, "phone_command_run", sent.clone()).unwrap()["state"],
        "ended"
    );
    assert_ne!(request(&core, device)["offer"], sent["offer"]);
    assert_eq!(
        std::fs::read_to_string(project.join("ran")).unwrap(),
        "a & b"
    );
    core.integrated_stop(&id).unwrap();
    let restarted = Core::in_home(
        Arc::new(crate::events::testing::Recorder::default()),
        home.to_path_buf(),
    );
    assert_eq!(
        call(&restarted, device, "phone_command_run", sent).unwrap()["state"],
        "ended"
    );
    let file = crate::session_store::store_path(&home).with_file_name("phone-runs.json");
    let records: Vec<Value> = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(records.iter().any(|r| r["user_command"] == text
        && r["device"] == phone(device).id.to_string()
        && r["conversation"] == "c-1"
        && r["state"] == "ended"));
}

#[test]
fn no_text_flag_cross_session_or_stale_sheet_can_run() {
    let (core, _, _home, project) = held_by_a_window("phone-command-run-stale");
    let core = Arc::new(core);
    let id = start(&core, &project);
    offer(&core.integrated, &id, "`! echo first`");
    let original = request(&core, 1);
    assert!(!caller::may_call(Some(phone(1)), "integrated_run"));
    assert!(
        crate::protocol::dispatch(&core, "phone_command_run", original.clone(), |_| Box::new(
            |_| true
        ))
        .is_err()
    );
    for platform in [Some(Platform::Macos), None] {
        let device = Some(RelayDevice {
            id: [9; 16].into(),
            platform,
        });
        for (method, params) in [
            ("phone_command_run", original.clone()),
            ("phone_command_offers", json!({"token":"t-held"})),
            ("phone_command_state", json!({"id":original["id"]})),
        ] {
            assert!(from_device(device, || crate::protocol::dispatch(
                &core,
                method,
                params,
                |_| Box::new(|_| true)
            ))
            .is_err());
        }
    }
    assert!(call(
        &core,
        1,
        "integrated_run",
        json!({"id":id,"command":Uuid::new_v4().to_string(),"text":"touch unwanted","offered":true})
    )
    .is_err());
    for key in ["text", "command", "offered", "device"] {
        let mut bad = original.clone();
        bad[key] = json!("another");
        assert!(call(&core, 1, "phone_command_run", bad).is_err());
    }
    let refused = |req: Value| {
        let answer = call(&core, 1, "phone_command_run", req).unwrap();
        assert_eq!(answer["state"], "notRun", "{answer}");
        answer["reason"].clone()
    };
    let mut wrong = request(&core, 1);
    wrong["token"] = json!("another");
    refused(wrong);
    offer(&core.integrated, &id, "Edited `! echo second`");
    assert_eq!(refused(original), "offer");
    let mut wrong = request(&core, 1);
    wrong["folder"] = json!("/elsewhere");
    assert_eq!(refused(wrong), "folder");
    let late = request(&core, 1);
    assert_eq!(
        call(&core, 1, "phone_command_state", json!({"id":late["id"]})).unwrap()["state"],
        "notRun"
    );
    refused(late);
    let withdrawn = request(&core, 1);
    offer(&core.integrated, &id, "Withdrawn.");
    refused(withdrawn);
    offer(&core.integrated, &id, "`! echo ok`");
    let stopped = request(&core, 1);
    core.integrated_stop(&id).unwrap();
    core.sessions_held_here(vec![held_row(&project, None)]);
    refused(stopped);
}

#[test]
fn removing_a_phone_while_its_command_waits_prevents_launch() {
    let (core, recorder, _home, project) = held_by_a_window("phone-command-run-revoke");
    let core = Arc::new(core);
    let id = start(&core, &project);
    let first = Uuid::new_v4().to_string();
    let pipe = project.join("gate");
    assert!(std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .unwrap()
        .success());
    core.integrated_run(&id, &first, "read line < gate", false)
        .unwrap();
    offer(&core.integrated, &id, "`! touch unwanted`");
    let next = request(&core, 1);
    assert_eq!(
        call(&core, 1, "phone_command_run", next.clone()).unwrap()["state"],
        "queued"
    );
    core.phone_removed(&phone(1).id.to_string());
    assert!(call(&core, 1, "phone_command_run", next.clone()).is_err());
    call(
        &core,
        2,
        "integrated_stop_command",
        json!({"id":id,"command":first}),
    )
    .unwrap();
    Waits::default().until(
        || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .map(|(_, e)| e.clone())
                .collect()
        },
        |e| e["command"] == next["id"] && e["state"] == "dropped",
    );
    core.integrated_stop(&id).unwrap();
    assert!(!project.join("unwanted").exists());
}

#[test]
fn saved_offer_is_checked_after_resume_and_a_query_can_close_it_during_startup() {
    for case in [
        "edited",
        "queried",
        "removed",
        "unchanged",
        "other",
        "login",
    ] {
        let (core, recorder, _home, project) = held_by_a_window("phone-command-run-resume");
        let core = Arc::new(core);
        core.serve_phone_projects();
        if case == "login" {
            core.session_login(
                "reforking",
                Some("c-1"),
                Some("t-held"),
                Some("~/old"),
                None,
                false,
            )
            .unwrap();
            assert_eq!(
                core.phone_scope("t-held").unwrap().config.as_deref(),
                Some("~/old")
            );
        }
        let reply = project.join("reply");
        std::fs::write(&reply, "`! printf ok > ran`").unwrap();
        let list = call(&core, 1, "phone_command_offers", json!({"token":"t-held"})).unwrap();
        assert_eq!(list["offers"][0]["block"], "c-1");
        assert!(list["run"].is_null());
        let request = json!({"token":"t-held","folder":list["folder"],"id":Uuid::new_v4().to_string(),
                             "offer":list["offers"][0]["offer"]});
        let query = json!({"id":request["id"]});
        let events = || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .map(|(_, e)| e.clone())
                .collect()
        };
        let (run, answer) = std::thread::scope(|s| {
            let sending = s.spawn(|| call(&core, 1, "phone_command_run", request.clone()).unwrap());
            Waits::default().until(events, |e| e["about"]["token"] == "t-held");
            let run = core.live_run("t-held").unwrap();
            match case {
                "queried" => assert_eq!(
                    call(&core, 1, "phone_command_state", query.clone()).unwrap()["state"],
                    "notRun"
                ),
                "edited" => std::fs::write(&reply, "`! printf no > ran`").unwrap(),
                "removed" => core.phone_removed(&phone(1).id.to_string()),
                _ => {}
            }
            ready(
                &core.integrated,
                &run,
                if case == "other" { "c-2" } else { "c-1" },
            );
            (run, sending.join().unwrap())
        });
        if matches!(case, "unchanged" | "login") {
            assert_ne!(answer["state"], "notRun", "{answer}");
            Waits::default().until(events, |e| {
                e["command"] == request["id"] && e["state"] == "done"
            });
            assert_eq!(std::fs::read_to_string(project.join("ran")).unwrap(), "ok");
        } else {
            assert_eq!(answer["state"], "notRun", "{case}");
            assert_eq!(
                answer["reason"],
                match case {
                    "queried" => "cancelled",
                    "other" => "session",
                    "removed" => "removed",
                    _ => "offer",
                }
            );
            assert!(!project.join("ran").exists());
        }
        core.integrated_stop(&run).unwrap();
    }
}

#[test]
fn a_new_host_cannot_replay_an_interrupted_run_or_trust_broken_receipts() {
    let (core, _, home, project) = held_by_a_window("phone-command-run-restart");
    let core = Arc::new(core);
    let id = start(&core, &project);
    offer(&core.integrated, &id, "`! touch unwanted`");
    let request = request(&core, 1);
    let req: Request = serde_json::from_value(request.clone()).unwrap();
    let ticket = core.phone_starts.offers.take(&req).unwrap();
    receipts::edit(&home, &phone(1).id.to_string(), &req.id, "old", |r, new| {
        r.begin(new, &req, "old")?;
        r.reserve(&ticket)
    })
    .unwrap();
    assert_eq!(
        call(&core, 1, "phone_command_run", request.clone()).unwrap()["state"],
        "unknown"
    );
    let file = crate::session_store::store_path(&home).with_file_name("phone-runs.json");
    std::fs::write(file, "{").unwrap();
    assert!(call(&core, 1, "phone_command_run", request).is_err());
    core.integrated_stop(&id).unwrap();
    assert!(!project.join("unwanted").exists());
}

fn rewind(core: &Core, run: &str) {
    integrated::tell(
        &core.integrated,
        run,
        integrated::Event::Rewound {
            briefing_returned: None,
            message: Uuid::new_v4().to_string(),
            conversation: true,
            files: vec![],
            by: None,
        },
    );
}

fn recorded(r: &crate::events::testing::Recorder) -> Vec<Value> {
    r.events
        .lock()
        .unwrap()
        .iter()
        .map(|(_, e)| e.clone())
        .collect()
}

#[test]
fn rewind_invalidates_a_sheet_and_unshadows_the_surviving_history() {
    let (core, _, _home, project) = held_by_a_window("offer-rewind");
    let core = Arc::new(core);
    let id = start(&core, &project);
    std::fs::write(project.join("reply"), "`! printf survived`").unwrap();
    let live = || reply_block(&core.integrated, &id, "c-1", "`! touch unwanted`", true);
    let list = || {
        call(&core, 1, "phone_command_offers", json!({"token":"t-held"})).unwrap()["offers"].clone()
    };
    live();
    let before = list();
    assert_eq!(before.as_array().unwrap().len(), 1);
    let sheet = json!({"id":Uuid::new_v4().to_string(),"offer":before[0]["offer"],"folder":project,"token":"t-held"});
    rewind(&core, &id);
    assert_eq!(
        call(&core, 1, "phone_command_run", sheet).unwrap()["reason"],
        "offer"
    );
    let after = list();
    assert_eq!(after.as_array().unwrap().len(), 1);
    assert_eq!(after[0]["command"], "printf survived");
    live();
    assert_ne!(before[0]["offer"], list()[0]["offer"]);
    core.integrated_stop(&id).unwrap();
    assert!(!project.join("unwanted").exists());
}

#[test]
fn a_waiting_command_needs_a_current_account_answer_folder_and_offer() {
    for (case, reason) in [
        ("edited", "offer"),
        ("saved edit", "offer"),
        ("rewound", "offer"),
        ("swapped", "folder"),
        ("symlink", "folder"),
        ("withdrawn", "withdrawn"),
        ("offline", "account"),
        ("withheld", "account"),
        ("no account", "account"),
        ("timeout", "account"),
        ("local removal", "removed"),
        ("remote removal", "removed"),
        ("closed", "removed"),
        ("unchanged", ""),
    ] {
        let (core, recorder, home, project) = held_by_a_window("command-wait");
        let core = Arc::new(core);
        let account = (case != "no account").then(|| core.command_account());
        let id = start(&core, &project);
        let first = Uuid::new_v4().to_string();
        assert!(std::process::Command::new("mkfifo")
            .arg(project.join("gate"))
            .status()
            .unwrap()
            .success());
        core.integrated_run(&id, &first, "read line < gate", false)
            .unwrap();
        let req = if case == "saved edit" {
            std::fs::write(project.join("reply"), "`! touch ran`").unwrap();
            let list = call(&core, 1, "phone_command_offers", json!({"token":"t-held"})).unwrap();
            assert_eq!(list["offers"][0]["block"], "c-1");
            json!({"token":"t-held","folder":project,"offer":list["offers"][0]["offer"],"id":Uuid::new_v4().to_string()})
        } else {
            offer(&core.integrated, &id, "`! touch ran`");
            request(&core, 1)
        };
        assert_eq!(
            call(&core, 1, "phone_command_run", req.clone()).unwrap()["state"],
            "queued"
        );
        core.integrated_stop_command(&id, &first).unwrap();
        let answer = account.as_ref().map(|account| account.asked());
        match case {
            "edited" => offer(&core.integrated, &id, "gone"),
            "saved edit" => std::fs::write(project.join("reply"), "gone").unwrap(),
            "rewound" => rewind(&core, &id),
            "swapped" | "symlink" => {
                std::fs::rename(&project, home.join("aside")).unwrap();
                if case == "symlink" {
                    std::fs::create_dir(home.join("other")).unwrap();
                    std::os::unix::fs::symlink(home.join("other"), &project).unwrap();
                } else {
                    std::fs::create_dir(&project).unwrap();
                }
            }
            "withdrawn" => {
                call(
                    &core,
                    1,
                    "integrated_withdraw",
                    json!({"id":id,"message":req["id"]}),
                )
                .unwrap();
            }
            "offline" => account.as_ref().unwrap().offline(),
            "withheld" => account.as_ref().unwrap().withhold(),
            "remote removal" => account.as_ref().unwrap().remove(phone(1).id),
            "local removal" => core.phone_removed(&phone(1).id.to_string()),
            "closed" => core.phone_host_closed(),
            _ => {}
        }
        if let Some(answer) = answer.as_ref().filter(|_| case != "timeout") {
            answer.send(()).unwrap();
        }
        let events = Waits::default().until(
            || recorded(&recorder),
            |e| {
                e["command"] == req["id"]
                    && matches!(
                        e["state"].as_str(),
                        Some("dropped" | "done" | "withdrawn" | "failed")
                    )
            },
        );
        if case == "timeout" {
            answer.unwrap().send(()).unwrap();
        }
        let last = events.last().unwrap();
        let state = core
            .phone_starts
            .offers
            .updates
            .access(
                &home,
                &phone(1).id.to_string(),
                req["id"].as_str().unwrap(),
                &core.phone_starts.offers.host,
                |r, _| Ok(r.report(&core.phone_starts.offers.host, None)),
            )
            .unwrap();
        if case == "unchanged" {
            assert_eq!(last["state"], "done");
            assert_eq!(state["state"], "ended");
        } else {
            assert_eq!(state, json!({"state":"notRun","reason":reason}), "{case}");
            if case != "withdrawn" {
                assert_eq!(last["state"], "dropped");
                assert!(last["error"].is_string());
            }
        }
        core.integrated_stop(&id).unwrap();
        assert_eq!(project.join("ran").exists(), case == "unchanged", "{case}");
        assert!(!home.join("aside/ran").exists());
    }
}

#[test]
fn eight_identical_sends_run_once_and_a_spent_id_needs_a_new_sheet() {
    let (core, r, _home, project) = held_by_a_window("command-concurrent");
    let core = Arc::new(core);
    let id = start(&core, &project);
    offer(&core.integrated, &id, "`! printf x >> ran`");
    let mut req = request(&core, 1);
    std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| s.spawn(|| call(&core, 1, "phone_command_run", req.clone()).unwrap()))
            .collect();
        for t in all {
            assert_ne!(t.join().unwrap()["state"], "notRun");
        }
    });
    Waits::default().until(
        || recorded(&r),
        |e| e["command"] == req["id"] && e["state"] == "done",
    );
    req["id"] = json!(Uuid::new_v4().to_string());
    assert_eq!(
        call(&core, 1, "phone_command_run", req).unwrap()["reason"],
        "spent"
    );
    core.integrated_stop(&id).unwrap();
    assert_eq!(std::fs::read_to_string(project.join("ran")).unwrap(), "x");
}

#[test]
fn a_sheet_over_a_restart_and_a_replaced_folder_are_distinct() {
    let (core, _, home, project) = held_by_a_window("command-sheet");
    let core = Arc::new(core);
    let id = start(&core, &project);
    offer(&core.integrated, &id, "`! touch unwanted`");
    let mut req = request(&core, 1);
    std::fs::rename(&project, home.join("aside")).unwrap();
    std::fs::create_dir(&project).unwrap();
    assert_eq!(
        call(&core, 1, "phone_command_run", req.clone()).unwrap()["reason"],
        "folder"
    );
    core.integrated_stop(&id).unwrap();
    let again = Core::in_home(
        Arc::new(crate::events::testing::Recorder::default()),
        home.to_path_buf(),
    );
    req["id"] = json!(Uuid::new_v4().to_string());
    assert_eq!(
        call(&again, 1, "phone_command_run", req).unwrap()["reason"],
        "restart"
    );
    assert!(!project.join("unwanted").exists());
}

#[test]
fn lookups_have_a_private_quota_and_removal_preserves_run_records() {
    use std::os::unix::fs::PermissionsExt;
    let (core, r, home, project) = held_by_a_window("command-quota");
    let core = Arc::new(core);
    let id = start(&core, &project);
    let path = crate::session_store::store_path(&home).with_file_name("phone-runs.json");
    let lookup = |n| {
        call(
            &core,
            n,
            "phone_command_state",
            json!({"id":Uuid::new_v4().to_string()}),
        )
    };
    assert_eq!(lookup(2).unwrap(), json!({"state":"notRun","reason":null}));
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let read = || serde_json::from_slice::<Vec<Value>>(&std::fs::read(&path).unwrap()).unwrap();
    let template = read().pop().unwrap();
    let many: Vec<_> = (0..4096)
        .map(|_| {
            let mut e = template.clone();
            e["id"] = json!(Uuid::new_v4().to_string());
            e
        })
        .collect();
    std::fs::write(&path, serde_json::to_vec(&many).unwrap()).unwrap();
    assert!(lookup(2).is_err());
    offer(&core.integrated, &id, "`! printf ok`");
    let req = request(&core, 1);
    call(&core, 1, "phone_command_run", req.clone()).unwrap();
    Waits::default().until(
        || recorded(&r),
        |e| e["command"] == req["id"] && e["state"] == "done",
    );
    core.phone_removed(&phone(2).id.to_string());
    core.phone_removed(&phone(1).id.to_string());
    let left = read();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["user_command"], "printf ok");
    core.integrated_stop(&id).unwrap();
}

#[test]
fn the_offer_limits_keep_the_newest_blocks_and_lines() {
    let (core, _, _home, project) = held_by_a_window("command-bounds");
    let core = Arc::new(core);
    let id = start(&core, &project);
    let scope = core.phone_scope("t-held").unwrap();
    let mut blocks = Blocks::default();
    for i in 0..1025 {
        blocks.observe(&integrated::Event::Text {
            block: format!("{i:04}"),
            text: format!("`! run {i}`"),
            done: true,
            complete_reply: false,
            may_offer_command: true,
            parent: None,
        });
    }
    let list = core
        .phone_starts
        .offers
        .issue(scope.clone(), blocks.clone(), &Blocks::default());
    assert_eq!(list.len(), 1024);
    assert_eq!(list[0]["command"], "run 1");
    assert_eq!(list.last().unwrap()["command"], "run 1024");
    // Each block fits in history, but together they exceed the list budget.
    for block in ["zz", "aa"] {
        blocks.observe(&integrated::Event::Text {
            block: block.into(),
            text: format!(
                "```\n{}! newest {block}\n```",
                format!("! {}\n", "x".repeat(8192)).repeat(17)
            ),
            done: true,
            complete_reply: false,
            may_offer_command: true,
            parent: None,
        });
    }
    let list = core
        .phone_starts
        .offers
        .issue(scope, blocks, &Blocks::default());
    assert_eq!(list.len(), 33);
    assert_eq!(list[0]["index"], 3);
    assert_eq!(list.last().unwrap()["command"], "newest aa");
    core.integrated_stop(&id).unwrap();
}

#[test]
fn a_failed_final_update_is_retried_before_reporting_a_receipt() {
    let (core, _, home, project) = held_by_a_window("command-retry");
    let core = Arc::new(core);
    let id = start(&core, &project);
    offer(&core.integrated, &id, "`! true`");
    let req: Request = serde_json::from_value(request(&core, 1)).unwrap();
    let offers = &core.phone_starts.offers;
    let ticket = offers.take(&req).unwrap();
    let device = phone(1).id.to_string();
    receipts::edit(&home, &device, &req.id, &offers.host, |r, new| {
        r.begin(new, &req, &offers.host)?;
        r.reserve(&ticket)
    })
    .unwrap();
    let path = crate::session_store::store_path(&home).with_file_name("phone-runs.json");
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, "{").unwrap();
    offers
        .updates
        .record(&home, &device, &req.id, &offers.host, State::Ended, None);
    std::fs::write(&path, bytes).unwrap();
    let reply = call(&core, 1, "phone_command_state", json!({"id":req.id})).unwrap();
    assert_eq!(reply["state"], "ended");
    let records: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(records[0]["state"], "ended");
    core.integrated_stop(&id).unwrap();
}

#[test]
fn a_live_reply_shadows_other_record_ids_even_when_refused() {
    let (core, recorder, _home, project) = held_by_a_window("phone-command-two-ids");
    let core = Arc::new(core);
    let id = start(&core, &project);
    let words = "`! printf x >> ran`";
    std::fs::write(project.join("reply"), words).unwrap();
    let tell =
        |may_offer_command| reply_block(&core.integrated, &id, "acp-1", words, may_offer_command);
    let offers = |n| {
        call(&core, n, "phone_command_offers", json!({"token":"t-held"})).unwrap()["offers"].clone()
    };
    let saved = offers(1);
    assert_eq!(saved[0]["block"], "c-1");
    let send = |n, list: &Value| {
        let request = json!({"token":"t-held","folder":project,"offer":list[0]["offer"],"id":Uuid::new_v4().to_string()});
        call(&core, n, "phone_command_run", request).unwrap()
    };
    tell(true);
    assert_eq!(send(2, &saved)["reason"], "offer");
    let live = offers(1);
    assert_eq!(live.as_array().unwrap().len(), 1);
    assert_eq!(live[0]["block"], "acp-1");
    assert_eq!(live, offers(2));
    assert_ne!(send(1, &live)["state"], "notRun");
    assert_eq!(send(2, &live)["reason"], "spent");
    Waits::default().until(|| recorded(&recorder), |e| e["state"] == "done");
    assert_eq!(std::fs::read_to_string(project.join("ran")).unwrap(), "x");
    tell(false);
    assert_eq!(offers(1), json!([]));
    core.integrated_stop(&id).unwrap();
}

#[test]
fn idle_replay_retries_a_failed_load_but_keeps_an_empty_history() {
    let offers = Offers::default();
    let key = ReplayKey {
        harness: "added".into(),
        manifest: "profile".into(),
        account: "account".into(),
        folder: "project".into(),
        session: "s".into(),
    };
    assert!(offers
        .idle_replay(key.clone(), || Err("offline".into()))
        .is_none());
    let first = offers
        .idle_replay(key.clone(), || Ok(integrated::History::default()))
        .unwrap();
    assert!(first.lines().next().is_none());
    let again = offers.idle_replay(key, || panic!("loaded twice")).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
}

#[test]
fn losing_a_session_drops_only_its_cached_records_and_sheets() {
    let (core, _, _home, project) = held_by_a_window("phone-command-forget");
    let core = Arc::new(core);
    core.serve_phone_projects();
    let first = held_row(&project, None);
    let mut second = first.clone();
    second.token = "second".into();
    second.conversation = Some("c-2".into());
    core.sessions_held_here(vec![first.clone(), second.clone()]);
    std::fs::write(project.join("reply"), "`! echo saved`").unwrap();
    let offers = &core.phone_starts.offers;
    for row in [&first, &second] {
        let list = call(&core, 1, "phone_command_offers", json!({"token":row.token})).unwrap();
        assert_eq!(list["offers"][0]["command"], "echo saved");
        let key = ReplayKey {
            harness: row.harness.clone(),
            manifest: "profile".into(),
            account: "account".into(),
            folder: project.clone(),
            session: row.conversation.clone().unwrap(),
        };
        offers
            .idle_replay(key, || Ok(integrated::History::default()))
            .unwrap();
    }
    assert_eq!(offers.idle.lock().unwrap().len(), 2);
    assert_eq!(offers.histories.lock().unwrap().len(), 2);
    core.sessions_held_here(vec![second]);
    let histories = offers.histories.lock().unwrap();
    assert_eq!(histories.len(), 1);
    assert!(histories.contains_key("second"));
    let idle = offers.idle.lock().unwrap();
    assert_eq!(idle.len(), 1);
    assert_eq!(idle.keys().next().unwrap().session, "c-2");
    let tickets = offers.tickets.lock().unwrap();
    assert_eq!(tickets.issued.len(), 1);
    assert!(tickets.issued.contains_key("second"));
}

#[test]
fn unchanged_history_is_shared_and_a_slow_read_does_not_hold_the_run() {
    let (core, _, _home, project) = held_by_a_window("phone-command-cache");
    let core = Arc::new(core);
    core.serve_phone_projects();
    let file = project.join("reply");
    std::fs::write(&file, "`! once`").unwrap();
    let idle = core.phone_scope("t-held").unwrap();
    let initial = idle.history(&core, &Blocks::default()).unwrap().blocks;
    let id = start(&core, &project);
    let scope = core.phone_scope("t-held").unwrap();
    let live = scope.live(&core).unwrap();
    let read = || scope.history(&core, &live).unwrap().blocks;
    assert!(Arc::ptr_eq(&initial, &read()));
    let slot = core.phone_starts.offers.histories.lock().unwrap()["t-held"].clone();
    std::fs::write(&file, "`! changed`").unwrap();
    let guard = slot.lock().unwrap();
    std::thread::scope(|s| {
        let refresh =
            s.spawn(|| call(&core, 1, "phone_command_offers", json!({"token":"t-held"})).unwrap());
        // The map and this test each hold a reference. A third means the
        // refresh has acquired its history slot and cannot proceed.
        Waits::default().until(|| vec![json!(Arc::strong_count(&slot))], |count| count == 3);
        let (sent, received) = std::sync::mpsc::channel();
        let snapshot = || core.integrated_snapshot(&id).is_ok();
        s.spawn(move || {
            sent.send(snapshot()).unwrap();
        });
        let snapshot = received.recv_timeout(std::time::Duration::from_secs(30));
        drop(guard);
        assert!(snapshot.unwrap());
        assert_eq!(refresh.join().unwrap()["offers"][0]["command"], "changed");
    });
    assert!(!Arc::ptr_eq(&initial, &read()));
    assert!(Arc::ptr_eq(&read(), &read()));
    core.integrated_stop(&id).unwrap();
}

#[test]
fn two_waiting_phones_need_independent_answers() {
    let (core, recorder, _home, project) = held_by_a_window("two-command-checks");
    let core = Arc::new(core);
    let account = core.command_account();
    let id = start(&core, &project);
    let first = Uuid::new_v4().to_string();
    assert!(std::process::Command::new("mkfifo")
        .arg(project.join("gate"))
        .status()
        .unwrap()
        .success());
    core.integrated_run(&id, &first, "read line < gate", false)
        .unwrap();
    offer(&core.integrated, &id, "`! touch one` and `! touch two`");
    let list = call(&core, 1, "phone_command_offers", json!({"token":"t-held"})).unwrap();
    let ask = |n, at: usize| {
        let req = json!({"token":"t-held","id":Uuid::new_v4().to_string(),"folder":project,"offer":list["offers"][at]["offer"]});
        assert_eq!(
            call(&core, n, "phone_command_run", req.clone()).unwrap()["state"],
            "queued"
        );
        req
    };
    let a = ask(1, 0);
    let b = ask(2, 1);
    core.integrated_stop_command(&id, &first).unwrap();
    account.asked().send(()).unwrap();
    let answer = account.asked();
    account.remove(phone(2).id);
    answer.send(()).unwrap();
    Waits::default().until(
        || recorded(&recorder),
        |e| e["command"] == b["id"] && e["state"] == "dropped",
    );
    assert_eq!(
        call(&core, 1, "phone_command_state", json!({"id":a["id"]})).unwrap()["state"],
        "ended"
    );
    assert_eq!(
        call(&core, 2, "phone_command_state", json!({"id":b["id"]})).unwrap()["reason"],
        "removed"
    );
    assert!(project.join("one").exists());
    assert!(!project.join("two").exists());
    core.integrated_stop(&id).unwrap();
}
