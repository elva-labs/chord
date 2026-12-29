use super::*;
use crate::{
    account_crypto::wire::Platform,
    api::tests::{held_by_a_window, held_row},
    caller::{from_device, RelayDevice},
    events::testing::Waits,
    integrated::tests::{offer, ready},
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
    for case in ["edited", "queried", "removed", "unchanged"] {
        let (core, recorder, _home, project) = held_by_a_window("phone-command-run-resume");
        let core = Arc::new(core);
        core.serve_phone_projects();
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
            ready(&core.integrated, &run, "c-1");
            (run, sending.join().unwrap())
        });
        if case == "unchanged" {
            assert_ne!(answer["state"], "notRun", "{answer}");
            Waits::default().until(events, |e| {
                e["command"] == request["id"] && e["state"] == "done"
            });
            assert_eq!(std::fs::read_to_string(project.join("ran")).unwrap(), "ok");
        } else {
            assert_eq!(answer["state"], "notRun", "{case}");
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
