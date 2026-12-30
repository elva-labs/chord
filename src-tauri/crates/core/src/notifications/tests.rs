use super::outbox::{Answer, Operation, Sender};
use super::*;
use crate::integrated::{Event, Question};
use crate::scratch::Scratch;
use chord_link::account_inbox::Why;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

const NOW: u64 = 1_764_316_800_000;
fn configured(home: &Path, clock: &Arc<AtomicU64>) -> Arc<Host> {
    let mut host = Host::new(home, false).unwrap();
    let time = clock.clone();
    Arc::get_mut(&mut host).unwrap().clock = Box::new(move || time.load(Ordering::SeqCst));
    configure(&host);
    host
}
pub(super) fn share(host: &Host, account: Id, open: bool) {
    let mut book = crate::desktop_host::Accounts::load(&host.hosting, None).unwrap();
    book.set(
        &host.hosting,
        &account.to_string(),
        crate::desktop_host::HostingSettings {
            open,
            ..Default::default()
        },
    )
    .unwrap();
}
#[test]
fn only_a_headless_host_shares_without_desktop_settings() {
    let home = Scratch::new("sharing-default");
    let desktop = Host::new(home.path(), false).unwrap();
    let daemon = Host::new(home.path(), true).unwrap();
    let account = Id::from([1; 16]);
    assert!(!desktop.sharing(account));
    assert!(daemon.sharing(account));
    share(&desktop, account, false);
    assert!(!daemon.sharing(account));
    share(&desktop, account, true);
    assert!(daemon.sharing(account));
}

pub(super) fn configure(host: &Host) {
    share(host, Id::from([1; 16]), true);
    *host.account.lock().unwrap() = Some(Arc::new(Account {
        account: Id::from([1; 16]),
        host: Id::from([2; 16]),
        keys: EpochKeys::first(),
        phones: vec![Choices {
            on: true,
            ..Default::default()
        }],
        projects: Box::new(|path| {
            (path == "/project").then(|| {
                vec![
                    "project-id".into(),
                    "folder:11111111111111111111111111111111".into(),
                ]
            })
        }),
    }));
}
fn setup() -> (Scratch, Arc<Host>, Arc<AtomicU64>) {
    let home = Scratch::new("notification");
    let clock = Arc::new(AtomicU64::new(NOW));
    let host = configured(home.path(), &clock);
    (home, host, clock)
}
pub(super) fn ask(id: &str) -> Wait {
    Wait {
        session: Session {
            token: "token".into(),
            project: "/project".into(),
            harness: "codex".into(),
            title: "A\nname".into(),
            starter: None,
        },
        kind: NotificationKind::Question,
        request: id.into(),
        presentation: None,
        text: Some("what?\nprivate".into()),
    }
}
fn finished() -> Wait {
    Wait {
        kind: NotificationKind::Finished,
        ..ask("")
    }
}
pub(super) fn count(host: &Host) -> i64 {
    host.db
        .lock()
        .unwrap()
        .query_row("SELECT count(*) FROM outbox", [], |row| row.get(0))
        .unwrap()
}
impl<F: Fn(Operation) -> Answer> Sender for F {
    fn send(&self, op: Operation) -> Answer {
        self(op)
    }
}
fn drain(host: &Host, f: impl Fn(Operation) -> Answer) {
    host.drain(Id::from([1; 16]), Id::from([2; 16]), &f)
        .unwrap();
}
fn create(op: Operation) -> CreateNotification {
    let Operation::Create(event) = op else {
        panic!("expected a create")
    };
    event
}
fn open(host: &Host, event: &CreateNotification) -> NotificationContent {
    let guard = host.account.lock().unwrap();
    let a = guard.as_ref().unwrap();
    assert_eq!(event.sealed.as_slice().len(), NOTIFICATION_ENVELOPE_BYTES);
    crate::account_crypto::envelope::open_notification(
        &a.keys,
        &a.account,
        &event.id,
        &a.host,
        event.sealed.as_slice(),
    )
    .unwrap()
}

#[test]
fn gone_chat_cannot_notify_even_before_restart_inventory() {
    let (home, host, clock) = setup();
    let row = serde_json::from_value(json!({
        "token":"chat","project":crate::chats::path(&home),"harness":"test"
    }))
    .unwrap();
    host.reconcile(&[row]).unwrap();
    host.reconcile(&[]).unwrap();
    phones(&host, json!([{"on":true}]));
    host.not_sent(
        &Id::from(PHONE),
        &Id::from([5; 16]),
        "chat",
        Why::SessionGone,
    );
    assert_eq!(count(&host), 0);
    drop(host);
    clock.fetch_add(3599000, Ordering::SeqCst);
    let host = configured(home.path(), &clock);
    phones(&host, json!([{"on":true}]));
    host.not_sent(
        &Id::from(PHONE),
        &Id::from([4; 16]),
        "chat",
        Why::SessionGone,
    );
    assert_eq!(count(&host), 0);
}

#[test]
fn even_a_shared_chat_folder_sends_no_phone_events() {
    let (home, host, _) = setup();
    let mut account = host.account.lock().unwrap();
    Arc::get_mut(account.as_mut().unwrap()).unwrap().projects =
        Box::new(|_| Some(vec!["shared".into()]));
    drop(account);
    let path = crate::chats::path(&home);
    for mut wait in [ask("one"), finished()] {
        wait.session.project = path.to_string_lossy().into_owned();
        host.wait(wait).unwrap();
    }
    assert_eq!(count(&host), 0);
    host.start(
        "agent",
        "chat",
        path.to_str().unwrap(),
        None,
        None,
        None,
        false,
        "codex",
    );
    phones(&host, json!([{"on":true}]));
    host.not_sent(
        &Id::from(PHONE),
        &Id::from([4; 16]),
        "chat",
        Why::SessionGone,
    );
    assert_eq!(count(&host), 0);
    let mut child = ask("project");
    child.session.starter = Some("chat".into());
    host.wait(child).unwrap();
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let body = open(&host, &create(op));
        assert_eq!(body.conversation, None);
        Answer::Ok
    });
}

#[test]
fn restart_retries_identical_bytes_and_seen_overtakes_an_uncertain_create() {
    let (home, host, clock) = setup();
    host.wait(ask("one")).unwrap();
    let sent = Mutex::new(None);
    drain(&host, |op| {
        *sent.lock().unwrap() = Some(create(op));
        Answer::Retry
    });
    let first = sent.into_inner().unwrap().unwrap();
    let body = open(&host, &first);
    let named = {
        let account = host.account.lock().unwrap();
        let account = account.as_ref().unwrap();
        crate::account_crypto::envelope::open_named(
            &account.keys,
            &account.account,
            &first.id,
            &account.host,
            first.sealed.as_slice(),
        )
        .unwrap()
    };
    assert_eq!(named.project_name.as_deref(), Some("project"));
    assert_eq!(named.harness.as_deref(), Some("codex"));
    assert_eq!(body.title, "Aname");
    assert_eq!(body.text.as_deref(), Some("what?"));
    assert_eq!(body.expires - body.created, NOTIFICATION_SECONDS);
    assert_eq!(body.project, "project-id");
    drop(host);
    let host = configured(home.path(), &clock);
    host.wait(ask("one")).unwrap();
    drain(&host, |_| panic!("backoff"));
    clock.fetch_add(1000, Ordering::SeqCst);
    let calls = Mutex::new(Vec::new());
    drain(&host, |op| {
        match op {
            Operation::Create(again) => {
                assert_eq!(again, first);
                host.seen("token", None, &["one".into()]).unwrap();
                calls.lock().unwrap().push("create");
            }
            Operation::Resolve(id) => {
                assert_eq!(id, first.id);
                calls.lock().unwrap().push("resolve");
            }
            _ => panic!(),
        }
        Answer::Ok
    });
    assert_eq!(calls.into_inner().unwrap(), ["create", "resolve"]);
    assert_eq!(count(&host), 0);
}

#[test]
fn only_interested_phones_choose_text_and_muted_projects_stay_silent() {
    let (_home, host, _) = setup();
    let host_id = Id::from([2; 16]).to_string();
    let phones = json!([{"on":true,"text":false},{"on":true,"machines":[host_id]},
        {"on":true,"projects":{(host_id):["folder:11111111111111111111111111111111"]}},{"on":true,"question":false},{}]);
    Arc::get_mut(host.account.lock().unwrap().as_mut().unwrap())
        .unwrap()
        .phones = serde_json::from_value(phones).unwrap();
    let mut request = ask("one");
    request.session.title = "界".repeat(120);
    host.wait(request).unwrap();
    let mut excluded = ask("two");
    excluded.session.project = "/off".into();
    host.wait(excluded).unwrap();
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let body = open(&host, &create(op));
        assert_eq!(body.title.len(), 255);
        assert!(body.text.is_none());
        Answer::Ok
    });
    assert_eq!(clean(&"💡".repeat(161), 640).len(), 640);
}

#[test]
fn quiet_decision_is_once_and_open_reports_expire_or_close_independently() {
    let (_home, host, clock) = setup();
    host.quiet.lock().unwrap().idle = Some(Arc::new(|| 179_999));
    host.wait(ask("quiet")).unwrap();
    host.flush().unwrap();
    host.quiet.lock().unwrap().idle = None;
    host.wait(ask("quiet")).unwrap();
    for client in ["a", "b"] {
        host.report_open("token", client.into(), true).unwrap();
    }
    host.wait(ask("seen")).unwrap();
    host.seen("token", None, &["seen".into()]).unwrap();
    host.wait(ask("gone")).unwrap();
    host.resolve("token", Some("gone")).unwrap();
    host.wait(ask("open")).unwrap();
    host.report_open("token", "a".into(), false).unwrap();
    assert_eq!(count(&host), 0);
    clock.fetch_add(5000, Ordering::SeqCst);
    host.flush().unwrap();
    assert_eq!(count(&host), 1);
    host.wait(ask("close")).unwrap();
    host.report_open("token", "b".into(), false).unwrap();
    assert_eq!(count(&host), 2);
    host.report_open("token", "a".into(), true).unwrap();
    clock.fetch_add(29_999, Ordering::SeqCst);
    host.wait(ask("expires")).unwrap();
    assert_eq!(count(&host), 2);
    clock.fetch_add(1, Ordering::SeqCst);
    host.flush().unwrap();
    assert_eq!(count(&host), 3);
}

#[test]
fn a_child_request_can_be_seen_in_its_own_page_or_the_starters_dock() {
    let (_home, host, clock) = setup();
    let mut permission = ask("grant");
    permission.kind = NotificationKind::Permission;
    permission.session.starter = Some("lead".into());
    let mut rows = ["token", "lead"].map(|token| {
        serde_json::from_value(json!({"token":token,"project":"/project","harness":"test"}))
            .unwrap()
    });
    for token in ["token", "lead"] {
        host.report_open(token, "viewer".into(), true).unwrap();
        host.wait(permission.clone()).unwrap();
        assert_eq!(count(&host), 0);
        host.annotate(&mut rows).unwrap();
        for row in &rows {
            assert_eq!(row.requests, ["grant"]);
            assert_eq!(
                host.unseen(&row.token).unwrap()["requests"],
                json!([["token", "grant"]])
            );
        }
        host.seen(token, None, &["grant".into()]).unwrap();
        clock.fetch_add(5000, Ordering::SeqCst);
        host.flush().unwrap();
        assert_eq!(count(&host), 0);
        host.annotate(&mut rows).unwrap();
        for row in &rows {
            assert_eq!(row.seen_requests, ["grant"]);
            assert_eq!(host.unseen(&row.token).unwrap()["requests"], json!([]));
        }
        host.report_open(token, "viewer".into(), false).unwrap();
        host.resolve("token", Some("grant")).unwrap();
    }
}

#[test]
fn closing_the_dock_leaves_the_child_time_to_show_the_request() {
    let (_home, host, clock) = setup();
    let mut permission = ask("grant");
    permission.kind = NotificationKind::Permission;
    permission.session.starter = Some("lead".into());
    host.report_open("lead", "desktop".into(), true).unwrap();
    host.report_open("token", "phone".into(), true).unwrap();
    host.wait(permission).unwrap();
    host.disconnect("desktop");
    host.seen("token", None, &["different".into()]).unwrap();
    assert_eq!(count(&host), 0);
    clock.fetch_add(5000, Ordering::SeqCst);
    host.flush().unwrap();
    assert_eq!(count(&host), 1);
}

#[test]
fn an_ambiguous_seen_report_leaves_both_requests_waiting() {
    let (_home, host, _) = setup();
    host.report_open("token", "phone".into(), true).unwrap();
    host.wait(ask("one")).unwrap();
    let mut child = ask("one");
    child.kind = NotificationKind::Permission;
    child.session.token = "child".into();
    child.session.starter = Some("token".into());
    host.wait(child).unwrap();
    host.seen("token", None, &["one".into()]).unwrap();
    host.report_open("token", "phone".into(), false).unwrap();
    assert_eq!(count(&host), 2);
    host.seen("child", None, &["one".into()]).unwrap();
    assert_eq!(
        host.unseen("token").unwrap()["requests"],
        json!([["token", "one"]])
    );
}

#[test]
fn no_create_after_answer_or_retry_deadline_and_no_updates_after_expiry() {
    let (_home, host, clock) = setup();
    host.wait(ask("gone")).unwrap();
    host.resolve("token", Some("gone")).unwrap();
    assert_eq!(count(&host), 0);
    host.wait(ask("lost")).unwrap();
    drain(&host, |op| {
        create(op);
        Answer::Retry
    });
    clock.fetch_add(3_600_000, Ordering::SeqCst);
    drain(&host, |op| {
        assert!(matches!(op, Operation::Resolve(_)));
        Answer::Retry
    });
    assert_eq!(count(&host), 1);
    clock.store(NOW + NOTIFICATION_SECONDS * 1000, Ordering::SeqCst);
    drain(&host, |_| panic!());
    assert_eq!(count(&host), 0);
}

#[test]
fn failed_enqueue_rolls_back_the_turn_and_its_request_resolution() {
    let (_home, host, _) = setup();
    host.wait(ask("open")).unwrap();
    host.db
        .lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER broken BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT,'full'); END;",
        )
        .unwrap();
    assert!(host.wait(finished()).is_err());
    assert_eq!(count(&host), 1);
    host.resolve("token", Some("open")).unwrap();
    assert_eq!(count(&host), 0);
}

#[test]
fn open_reports_belong_to_connections_even_with_identical_client_names() {
    let home = Scratch::new("notification-open");
    let hub = crate::hub::Hub::new(Default::default());
    let core = crate::Core::in_home(hub.clone(), home.to_path_buf());
    core.sessions_held_here(vec![serde_json::from_value(
        json!({"token":"token","project":"/project","harness":"test"}),
    )
    .unwrap()]);
    let host = core.integrated.notifications.as_ref().unwrap();
    let join = || hub.connect(Box::new(std::io::sink()), None, None).0;
    let (a, b) = (join(), join());
    let report = |client, token, open| {
        hub.serve(
            &core,
            client,
            crate::protocol::Request {
                id: 1,
                method: "sessions_held_open".into(),
                params: json!({"token":token, "open":open, "client":"other"}),
            },
        );
    };
    report(a, "token", true);
    report(b, "token", true);
    report(a, "hidden", true);
    assert_eq!(host.quiet.lock().unwrap().open.len(), 2);
    report(b, "token", false);
    assert_eq!(host.quiet.lock().unwrap().open.len(), 1);
    report(b, "token", true);
    configure(host);
    host.wait(ask("one")).unwrap();
    hub.leave(a);
    assert_eq!(host.quiet.lock().unwrap().open.len(), 1);
    assert_eq!(count(host), 0);
    // A request already handed to a worker can arrive after the leave.
    report(a, "token", true);
    hub.leave(b);
    assert!(host.quiet.lock().unwrap().open.is_empty());
    assert_eq!(count(host), 1);
}

#[test]
fn cutting_a_connection_with_a_full_queue_clears_its_open_reports() {
    let home = Scratch::new("notification-cut");
    let hub = crate::hub::Hub::new(crate::hub::Limits {
        queue_bytes: 0,
        answer_patience: std::time::Duration::ZERO,
        ..Default::default()
    });
    let core = crate::Core::in_home(hub.clone(), home.to_path_buf());
    core.sessions_held_here(vec![serde_json::from_value(
        json!({"token":"token","project":"/project","harness":"test"}),
    )
    .unwrap()]);
    let (client, _) = hub.connect(Box::new(std::io::sink()), None, None);
    hub.serve(
        &core,
        client,
        crate::protocol::Request {
            id: 1,
            method: "sessions_held_open".into(),
            params: json!({"token":"token", "open":true}),
        },
    );
    let host = core.integrated.notifications.as_ref().unwrap();
    assert!(host.quiet.lock().unwrap().open.is_empty());
}

#[test]
fn shared_seen_uses_host_turns_and_exact_requests_legacy_reads_end_nothing() {
    let home = Scratch::new("notification-seen");
    let core = crate::Core::in_home(
        Arc::new(crate::events::testing::Recorder::default()),
        home.to_path_buf(),
    );
    let host = core.integrated.notifications.as_ref().unwrap();
    configure(host);
    core.sessions_held_here(vec![serde_json::from_value(
        json!({"token":"token","project":"/project","harness":"test","lastTurn":42,"unread":true}),
    )
    .unwrap()]);
    let dispatch = |method, params| {
        crate::protocol::dispatch(&core, method, params, |_| Box::new(|_| true)).unwrap()
    };
    let hello = dispatch("hello", json!({"protocol":[1,1]}));
    assert!(crate::protocol::can(
        &hello,
        chord_link::protocol::NOTIFICATIONS
    ));
    host.wait(finished()).unwrap();
    let turn = core.sessions_held()[0].event_turn.unwrap();
    assert_eq!(core.sessions_held()[0].last_turn, Some(42));
    dispatch("sessions_held_read", json!({"token":"token","turn":41}));
    assert!(core.sessions_held()[0].unread);
    dispatch("sessions_held_seen", json!({"token":"token","turn":turn-1}));
    assert_eq!(count(host), 1);
    drain(host, |op| {
        assert!(open(host, &create(op)).text.is_none());
        Answer::Ok
    });
    dispatch(
        "sessions_held_seen",
        json!({"token":"token","turn":turn+99999}),
    );
    assert!(!core.sessions_held()[0].unread);
    drain(host, |op| {
        assert!(matches!(op, Operation::Seen(_)));
        Answer::Ok
    });
    host.resolve("token", Some("")).unwrap();
    drain(host, |op| {
        assert!(matches!(op, Operation::Resolve(_)));
        Answer::Ok
    });
    host.wait(ask("one")).unwrap();
    host.wait(ask("two")).unwrap();
    let report = |client: &str, open: bool, snapshot: bool| {
        crate::protocol::dispatch_by(
            &core,
            "sessions_held_open",
            json!({"token":"token","open":open,"snapshot":snapshot}),
            Some(crate::caller::By {
                client: client.into(),
                ..Default::default()
            }),
            |_| Box::new(|_| true),
        )
        .unwrap()
    };
    assert!(report("a", true, false).is_null());
    assert_eq!(
        report("b", true, true),
        json!({"turn":null,"requests":[["token","one"],["token","two"]]})
    );
    report("a", false, false);
    assert_eq!(host.quiet.lock().unwrap().open.len(), 1);
    report("b", false, false);
    dispatch(
        "sessions_held_seen",
        json!({"token":"token","turn":turn-1,"requests":["two"]}),
    );
    let row = &core.sessions_held()[0];
    assert_eq!(row.seen_event_turn, Some(turn));
    assert_eq!(row.seen_turn, Some(42));
    assert_eq!(row.seen_requests, ["two"]);
    assert_eq!(
        core.sessions_held_unseen("token").unwrap(),
        json!({"turn":null,"requests":[["token","one"]]})
    );
    assert_eq!(count(host), 1);
    host.wait(finished()).unwrap();
    dispatch("sessions_held_seen", json!({"token":"token","turn":turn}));
    assert_eq!(count(host), 1);
    assert!(core.sessions_held()[0].event_turn.unwrap() > turn);
}

fn permission(before_restart: bool) -> Event {
    Event::PermissionAsked {
        review: None,
        request: "p".into(),
        call: None,
        parent: None,
        tool: "Read".into(),
        requested: None,
        input: json!({}),
        truncated: false,
        description: None,
        path: None,
        reads_only: false,
        choices: vec![],
        page: None,
        before_restart,
        mark: None,
    }
}

#[test]
fn an_outside_start_notifies_the_phone_in_its_own_conversation() {
    use crate::integrated::{MessageState, Outcome};
    for event in [
        Event::QuestionAsked {
            request: "q".into(),
            call: None,
            parent: None,
            questions: vec![],
            before_restart: false,
            mark: None,
        },
        permission(false),
        Event::TurnEnded {
            outcome: Outcome::Done,
            error: None,
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        },
    ] {
        let (_home, host, _) = setup();
        host.start(
            "agent", "work", "/project", None, None, None, false, "codex",
        );
        host.names(&[serde_json::from_value(json!({
            "token":"work", "project":"/project", "harness":"test", "starter":""
        }))
        .unwrap()]);
        let emit = |event| host.integrated("agent", &event).unwrap();
        emit(Event::message("user", MessageState::Sent, None));
        emit(Event::TurnStarted {
            messages: vec!["user".into()],
        });
        emit(event);
        assert_eq!(count(&host), 1);
        drain(&host, |op| {
            let body = open(&host, &create(op));
            assert_eq!(body.session, "work");
            assert_eq!(body.conversation, None);
            Answer::Ok
        });
    }
}

#[test]
fn delegated_questions_and_completions_are_silent_permissions_go_to_parent_once() {
    let (_home, host, _) = setup();
    host.start(
        "parent",
        "lead",
        "/project",
        None,
        None,
        Some("agent-id"),
        false,
        "codex",
    );
    host.start(
        "child",
        "work",
        "/project",
        Some("Work"),
        Some("agent-id"),
        None,
        false,
        "codex",
    );
    let emit = |event| host.integrated("child", &event).unwrap();
    emit(Event::QuestionAsked {
        request: "q".into(),
        call: None,
        parent: None,
        questions: Vec::<Question>::new(),
        before_restart: false,
        mark: None,
    });
    assert_eq!(count(&host), 0);
    for before_restart in [false, false, true] {
        emit(permission(before_restart));
    }
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let body = open(&host, &create(op));
        assert_eq!(body.session, "work");
        assert_eq!(body.conversation.as_deref(), Some("lead"));
        Answer::Ok
    });
    emit(Event::Withdrawn {
        request: "p".into(),
    });
    drain(&host, |op| {
        assert!(matches!(op, Operation::Resolve(_)));
        Answer::Ok
    });
    assert_eq!(count(&host), 0);
}

#[test]
fn terminal_hooks_only_create_for_owned_sessions_and_distinct_turns() {
    let (_home, host, _) = setup();
    let hook = |kind| {
        host.terminal(
            crate::activity::SESSION_EVENT,
            &json!({"kind":kind,"sessionId":"chat"}),
        )
        .unwrap()
    };
    hook("prompt");
    hook("stop");
    assert_eq!(count(&host), 0);
    host.start(
        "pty",
        "local",
        "/project",
        Some("Run"),
        None,
        Some("chat"),
        true,
        "codex",
    );
    hook("prompt");
    hook("permission");
    hook("permission");
    assert_eq!(count(&host), 1);
    hook("stop");
    hook("idle");
    let turns = Mutex::new(Vec::new());
    let take = |op| {
        let body = open(&host, &create(op));
        turns.lock().unwrap().push(body.turn.unwrap());
        Answer::Ok
    };
    drain(&host, take);
    hook("prompt");
    drain(&host, |op| {
        assert!(matches!(op, Operation::Resolve(_)));
        Answer::Ok
    });
    hook("failed");
    drain(&host, take);
    assert_eq!(turns.into_inner().unwrap(), [NOW, NOW + 1]);
}

#[test]
fn a_different_host_preserves_prior_work_and_each_pass_is_bounded() {
    let (_home, host, _) = setup();
    for index in 0..20 {
        host.wait(ask(&index.to_string())).unwrap();
    }
    let sent = AtomicU64::new(0);
    drain(&host, |_| {
        sent.fetch_add(1, Ordering::SeqCst);
        Answer::Ok
    });
    assert_eq!(sent.into_inner(), 16);
    host.drain(Id::from([1; 16]), Id::from([9; 16]), &|_| panic!())
        .unwrap();
    assert_eq!(count(&host), 20);
    host.reconcile(&[]).unwrap();
    assert_eq!(count(&host), 16);
}

#[cfg(unix)]
#[test]
fn headless_run_records_the_request_before_any_client_receives_it() {
    use crate::events::testing::{Recorder, Waits};
    use crate::integrated::{
        self,
        tests::{bare, ready, says, Minting},
    };
    let home = Scratch::new("notification-run");
    let recorder = Arc::new(Recorder::default());
    let core = crate::Core::in_home(recorder.clone(), home.to_path_buf());
    let host = core.integrated.notifications.as_ref().unwrap().clone();
    configure(&host);
    let source = host.clone();
    let started = integrated::start(
        recorder.clone(),
        core.integrated.clone(),
        &Minting,
        &bare(&HashMap::new()),
        Box::new(move |run| {
            source.start(
                &run.id, "token", "/project", None, None, None, false, "codex",
            )
        }),
        Box::new(|_| {}),
    )
    .unwrap();
    ready(&core.integrated, &started.id, "chat");
    says(&core.integrated, &started.id, "question q-1");
    let events = || {
        recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>()
    };
    let waits = Waits::default();
    waits.until(events, |e| e["type"] == "questionAsked");
    assert_eq!(count(&host), 1);
    integrated::stop(&core.integrated, &started.id).unwrap();
    waits.until(events, |e| e["type"] == "ended");
    assert_eq!(count(&host), 0);
}

#[test]
fn message_ownership_is_decided_when_taken_and_ends_with_the_turn() {
    use crate::integrated::{MessageSender, MessageState, Outcome};
    let (_home, host, _) = setup();
    host.start(
        "agent", "local", "/project", None, None, None, false, "codex",
    );
    let emit = |event| host.integrated("agent", &event).unwrap();
    let mut delegated = Event::message("agent", MessageState::Queued, None);
    if let Event::Message { sender, .. } = &mut delegated {
        *sender = Some(Some(MessageSender::Session {
            token: "parent".into(),
            name: "parent".into(),
        }));
    }
    emit(delegated);
    let end = || {
        emit(Event::TurnEnded {
            outcome: Outcome::Done,
            error: None,
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        })
    };
    let start = |id: &str| {
        emit(Event::TurnStarted {
            messages: vec![id.into()],
        })
    };
    emit(Event::message("user", MessageState::Sent, None));
    start("user");
    end();
    assert_eq!(count(&host), 1);
    start("agent");
    assert_eq!(count(&host), 0);
    emit(Event::QuestionAsked {
        request: "private".into(),
        call: None,
        parent: None,
        questions: vec![],
        before_restart: false,
        mark: None,
    });
    assert_eq!(count(&host), 0);
    end();
    assert_eq!(count(&host), 0);
    emit(Event::message("next", MessageState::Sent, None));
    start("next");
    end();
    assert_eq!(count(&host), 1);
}

#[test]
fn retry_after_is_a_deadline_for_resolves() {
    let (_home, host, time) = setup();
    host.wait(ask("one")).unwrap();
    drain(&host, |_| Answer::Ok);
    host.resolve("token", None).unwrap();
    drain(&host, |_| Answer::After(std::time::Duration::from_secs(99)));
    assert_eq!(host.next_due(Id::from([2; 16])).unwrap(), Some(NOW + 99000));
    time.fetch_add(98999, Ordering::SeqCst);
    drain(&host, |_| panic!("too early"));
    time.fetch_add(1, Ordering::SeqCst);
    drain(&host, |_| Answer::Ok);
    assert_eq!(count(&host), 0);
}

#[test]
fn input_fallback_is_read_outside_the_lock_and_a_failed_flush_keeps_the_queue() {
    let (_home, host, time) = setup();
    let weak = Arc::downgrade(&host);
    host.quiet.lock().unwrap().idle = Some(Arc::new(move || {
        assert!(weak.upgrade().unwrap().quiet.try_lock().is_ok());
        u64::MAX
    }));
    host.input.store(NOW, Ordering::Relaxed);
    host.wait(ask("active")).unwrap();
    host.flush().unwrap();
    time.fetch_add(180000, Ordering::SeqCst);
    host.wait(ask("one")).unwrap();
    host.wait(ask("two")).unwrap();
    host.db
        .lock()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER broken BEFORE INSERT ON outbox BEGIN SELECT RAISE(ABORT,'full'); END;",
        )
        .unwrap();
    assert!(host.flush().is_err());
    host.db
        .lock()
        .unwrap()
        .execute_batch("DROP TRIGGER broken")
        .unwrap();
    host.flush().unwrap();
    assert_eq!(count(&host), 2);
}

#[cfg(unix)]
#[test]
fn sign_out_forgets_choices_and_cancels_the_grace_period() {
    let (_home, host, _) = setup();
    host.relay_sync(Some((Id::from([1; 16]), Id::from([2; 16]))), None);
    configure(&host);
    host.report_open("token", "client".into(), true).unwrap();
    host.wait(ask("one")).unwrap();
    host.relay_sync(None, None);
    assert!(host.account.lock().unwrap().is_none());
    assert!(host.quiet.lock().unwrap().pending.is_empty());
}

#[cfg(unix)]
#[test]
fn disconnected_daemon_reconciles_only_when_a_phone_is_enabled() {
    use crate::{hub::Hub, served::Served, sessions_held::Recheck};
    let home = Scratch::new("notification-inventory");
    let hub = Hub::new(Default::default());
    let core = Arc::new(crate::Core::with_store(
        hub.clone(),
        Some(home.to_path_buf()),
        Default::default(),
        true,
    ));
    let served = Served::new(core.clone(), hub, std::time::Duration::from_secs(60), None);
    let host = core.integrated.notifications.as_ref().unwrap();
    let mut clients = Recheck::default();
    let mut alone = Recheck::default();
    host.wait(ask("orphan")).unwrap();
    served.check_sessions_held(&mut clients, &mut alone);
    assert!(host.inventory.get().is_none());
    configure(host);
    let set = |on| {
        let mut account = host.account.lock().unwrap();
        Arc::get_mut(account.as_mut().unwrap()).unwrap().phones[0].on = on;
    };
    set(false);
    served.check_sessions_held(&mut clients, &mut alone);
    assert!(host.inventory.get().is_none());
    set(true);
    served.check_sessions_held(&mut clients, &mut alone);
    assert!(host.inventory.get().is_some());
    assert_eq!(host.unseen("token").unwrap()["requests"], json!([]));
    assert_ne!(alone, Recheck::default());
    assert_eq!(clients, Recheck::default());
    set(false);
    served.check_sessions_held(&mut clients, &mut alone);
    assert_eq!(alone, Recheck::default());
}

#[test]
fn first_inventory_cancels_a_chat_alert_queued_before_restart() {
    let (home, host, clock) = setup();
    host.wait(ask("one")).unwrap();
    assert_eq!(count(&host), 1);
    drop(host);
    let host = configured(home.path(), &clock);
    let row = serde_json::from_value(json!({
        "token":"token","project":crate::chats::path(&home),"harness":"test","run":"id"
    }))
    .unwrap();
    host.reconcile(&[row]).unwrap();
    assert_eq!(count(&host), 0);
    assert_eq!(
        host.unseen("token").unwrap()["requests"],
        json!([["token", "one"]])
    );
}

#[test]
fn first_inventory_resolves_orphans_before_delivery_and_reclaims_absent_turns() {
    let (home, host, clock) = setup();
    host.wait(finished()).unwrap();
    drain(&host, |_| Answer::Retry);
    drop(host);
    let host = configured(home.path(), &clock);
    assert!(host.inventory.get().is_none());
    let mut row: crate::sessions_held::HeldRow =
        serde_json::from_value(json!({"token":"token","project":"/project","harness":"test"}))
            .unwrap();
    host.reconcile(std::slice::from_ref(&row)).unwrap();
    assert!(host.inventory.get().is_some());
    drain(&host, |op| {
        assert!(matches!(op, Operation::Resolve(_)));
        Answer::Ok
    });
    assert_eq!(count(&host), 0);
    host.annotate(std::slice::from_mut(&mut row)).unwrap();
    assert_eq!(row.event_turn, Some(NOW));
    host.reconcile(&[]).unwrap();
    host.annotate(std::slice::from_mut(&mut row)).unwrap();
    assert_eq!(row.event_turn, None);
}

const PHONE: [u8; 16] = [7; 16];

fn phones(host: &Host, phones: serde_json::Value) {
    let mut phones: Vec<Choices> = serde_json::from_value(phones).unwrap();
    phones[0].phone = Some(Id::from(PHONE));
    let mut account = host.account.lock().unwrap();
    Arc::get_mut(account.as_mut().unwrap()).unwrap().phones = phones;
}

fn unsent(host: &Host, message: u8) {
    let message = Id::from([message; 16]);
    host.not_sent(&Id::from(PHONE), &message, "token", Why::SessionGone);
}

#[test]
fn a_message_not_sent_is_told_by_its_id_and_nothing_of_the_session() {
    let (_home, host, _) = setup();
    phones(&host, json!([{"on":true}]));
    unsent(&host, 9);
    let sent = Mutex::new(None);
    drain(&host, |op| {
        *sent.lock().unwrap() = Some(create(op));
        Answer::Ok
    });
    let body = open(&host, &sent.into_inner().unwrap().unwrap());
    let read = chord_link::account_inbox::NotSent::read(&body).unwrap();
    assert_eq!(read.message, Id::from([9; 16]));
    assert_eq!(
        (read.session.as_str(), read.why),
        ("token", Why::SessionGone)
    );
    assert_eq!((body.project.as_str(), body.title.as_str()), ("", ""));
    // It is no wait, so the session's end takes nothing back.
    host.resolve("token", None).unwrap();
    drain(&host, |_| panic!("nothing more is said of it"));
}

#[test]
fn a_message_not_sent_follows_the_choices_of_the_phone_that_sent_it() {
    let (_home, host, _) = setup();
    let machine = Id::from([2; 16]).to_string();
    host.start("run", "token", "/project", None, None, None, false, "codex");
    for (choices, told) in [
        // Another phone's choices say nothing of it.
        (json!([{"on":false},{"on":true}]), 0),
        (json!([{"on":true,"machines":[machine]}]), 0),
        (
            json!([{"on":true,"projects":{(machine.clone()):["folder:11111111111111111111111111111111"]}}]),
            0,
        ),
        (
            json!([{"on":true,"projects":{(machine.clone()):["folder:22222222222222222222222222222222"]}}]),
            1,
        ),
        (json!([{"on":true,"question":false}]), 2),
    ] {
        phones(&host, choices);
        unsent(&host, 9);
        assert_eq!(count(&host), told);
    }
}

#[test]
fn a_message_not_sent_is_told_also_while_the_user_is_at_the_machine() {
    let (_home, host, clock) = setup();
    phones(&host, json!([{"on":true}]));
    host.quiet.lock().unwrap().idle = Some(Arc::new(|| 0));
    unsent(&host, 8);
    assert_eq!(count(&host), 1);
    // One the account was not there for in time is let go.
    let account = host.account.lock().unwrap().take();
    host.quiet.lock().unwrap().discovering = true;
    unsent(&host, 10);
    clock.fetch_add(3_600_000, Ordering::SeqCst);
    *host.account.lock().unwrap() = account;
    host.flush().unwrap();
    assert_eq!(count(&host), 1);
}

#[test]
fn conduct_waits_are_permissions_in_the_callers_conversation_until_closed() {
    let (home, host, clock) = setup();
    host.start(
        "agent",
        "work",
        "/project",
        None,
        Some("lead"),
        None,
        false,
        "codex",
    );
    let line = "Claude wants to start a session in chord under Work";
    let put = |id| host.conduct("agent", "work", id, line).unwrap();
    put("conduct-old");
    assert_eq!(count(&host), 0);
    phones(&host, json!([{"on":true,"conductQuestions":true}]));
    host.report_open("work", "screen".into(), true).unwrap();
    put("conduct-seen");
    host.seen("work", None, &["conduct-seen".into()]).unwrap();
    put("conduct-gone");
    host.resolve("work", Some("conduct-gone")).unwrap();
    put("conduct-open");
    put("conduct-open");
    host.integrated(
        "agent",
        &Event::TurnEnded {
            outcome: crate::integrated::Outcome::Done,
            error: None,
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        },
    )
    .unwrap();
    clock.fetch_add(5000, Ordering::SeqCst);
    host.flush().unwrap();
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let body = open(&host, &create(op));
        assert_eq!(body.kind, NotificationKind::Permission);
        assert_eq!(body.text.as_deref(), Some(line));
        assert_eq!(body.session, "work");
        assert_eq!(body.conversation, None);
        assert_eq!(body.request.as_deref(), Some("conduct-open"));
        Answer::Ok
    });
    drop(host);
    let host = configured(home.path(), &clock);
    assert_eq!(host.unseen("work").unwrap()["requests"], json!([]));
}

#[test]
fn presentation_is_bound_at_the_wait_and_user_input_breaks_the_link() {
    use crate::integrated::{MessageState, Outcome};
    for mode in [
        "ask", "message", "finish", "answered", "wide", "next", "conduct",
    ] {
        let (home, host, _) = setup();
        host.start(
            "agent", "token", "/project", None, None, None, false, "codex",
        );
        let emit = |event| host.integrated("agent", &event).unwrap();
        emit(Event::message("user", MessageState::Sent, None));
        emit(Event::TurnStarted {
            messages: vec!["user".into()],
        });
        if mode == "answered" {
            emit(Event::QuestionAsked {
                request: "r".into(),
                parent: None,
                call: None,
                questions: vec![],
                before_restart: false,
                mark: Some("m".into()),
            });
            emit(Event::Answered {
                request: "r".into(),
                choice: crate::integrated::Choice::Allow,
                answers: None,
                message: None,
                in_chat: None,
                by: None,
            });
            drain(&host, |_| Answer::Ok);
        }
        crate::presentations::present(
            &home,
            &crate::show::PresentRequest {
                session: Some("token".into()),
                cwd: "/project".into(),
                caption: None,
                files: vec!["/private/a.html".into(), "/private/b.html".into()],
            },
        )
        .unwrap();
        if mode == "message" {
            emit(Event::message("more", MessageState::Queued, None));
        }
        if mode == "next" {
            emit(Event::TurnStarted { messages: vec![] });
        }
        if matches!(mode, "finish" | "answered" | "wide") {
            emit(Event::Text {
                complete_reply: false,
                may_offer_command: false,
                parent: None,
                block: "b".into(),
                text: if mode == "wide" {
                    format!("{}Which?", "時".repeat(3000))
                } else {
                    "What do you think?".into()
                },
                done: true,
            });
            emit(Event::TurnEnded {
                outcome: Outcome::Done,
                error: None,
                total_cost_usd: None,
                duration_ms: None,
                usage: None,
                activity: None,
            });
        } else if mode == "conduct" {
            host.conduct("agent", "token", "r", "Start?").unwrap();
        } else {
            emit(Event::QuestionAsked {
                request: "r".into(),
                parent: None,
                call: None,
                questions: vec![],
                before_restart: false,
                mark: Some("m".into()),
            });
        }
        assert_eq!(count(&host), 1);
        drain(&host, |op| {
            let event = create(op);
            let guard = host.account.lock().unwrap();
            let a = guard.as_ref().unwrap();
            let notice = crate::account_crypto::envelope::open_named(
                &a.keys,
                &a.account,
                &event.id,
                &a.host,
                event.sealed.as_slice(),
            )
            .unwrap();
            assert_eq!(
                notice.presentation.is_some(),
                matches!(mode, "ask" | "finish" | "answered" | "wide"),
                "{mode}"
            );
            if let Some(p) = notice.presentation {
                assert_eq!(p["about"], "2 mockups");
                assert_eq!(p["row"]["files"][0]["name"], "a.html");
                assert_eq!(p["row"]["id"], p["id"]);
                if matches!(mode, "finish" | "answered" | "wide") {
                    if mode == "wide" {
                        let words = p["closing"].as_str().unwrap();
                        assert!(words.starts_with('…') && words.ends_with("Which?"));
                    } else {
                        assert_eq!(p["closing"], "What do you think?");
                    }
                } else {
                    assert_eq!(p["asked"]["mark"], "m");
                }
            }
            Answer::Ok
        });
    }
}

#[test]
fn a_large_question_keeps_the_file_and_waits_for_the_full_choices() {
    let (_home, host, _) = setup();
    let mut wait = ask("question");
    wait.presentation = Some(json!({
        "id":"two",
        "row":{"id":"two"},
        "asked":{"questions":[{"question":"x".repeat(NOTIFICATION_PADDED_BYTES)}]}
    }));
    host.wait(wait).unwrap();
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let event = create(op);
        let guard = host.account.lock().unwrap();
        let a = guard.as_ref().unwrap();
        let notice = crate::account_crypto::envelope::open_named(
            &a.keys,
            &a.account,
            &event.id,
            &a.host,
            event.sealed.as_slice(),
        )
        .unwrap();
        assert_eq!(notice.project_name.as_deref(), Some("project"));
        assert_eq!(notice.harness.as_deref(), Some("codex"));
        assert_eq!(
            notice.presentation,
            Some(json!({"id":"two","row":{"id":"two"}}))
        );
        Answer::Ok
    });
}

#[test]
fn closing_one_account_blocks_new_and_queued_alerts() {
    let (_home, host, _clock) = setup();
    let account = Id::from([1; 16]);
    share(&host, Id::from([3; 16]), true);
    let presented = |id| {
        let mut wait = ask(id);
        wait.presentation = Some(json!({"id":"drawing","about":"an image"}));
        wait
    };
    host.wait(presented("before")).unwrap();
    share(&host, account, false);
    drain(&host, |_| panic!("closed host sent an alert"));
    phones(&host, json!([{"on":true}]));
    unsent(&host, 9);
    host.wait(presented("closed")).unwrap();
    assert_eq!(count(&host), 0);
    share(&host, account, true);
    drain(&host, |_| panic!("reopened host leaked an alert"));
}

#[test]
fn team_approval_replaces_finished_and_only_notifies_once() {
    let (home, _dir) = crate::run::tests::started(
        "notify-approval",
        crate::team::QUICK_FIX,
        &[("rev", crate::team::REVIEWER, true)],
    );
    crate::run::tests::spend_rounds(&home, "rev");
    let host = configured(&home, &Arc::new(AtomicU64::new(NOW)));
    host.start(
        "agent", "lead", "/project", None, None, None, false, "codex",
    );
    for _ in 0..2 {
        host.integrated(
            "agent",
            &Event::Answered {
                request: "r".into(),
                choice: crate::integrated::Choice::Allow,
                answers: None,
                message: None,
                in_chat: None,
                by: None,
            },
        )
        .unwrap();
        crate::needs_user::say(&home, "lead", "Which region?").unwrap();
        host.integrated(
            "agent",
            &Event::TurnEnded {
                outcome: crate::integrated::Outcome::Done,
                error: None,
                total_cost_usd: None,
                duration_ms: None,
                usage: None,
                activity: None,
            },
        )
        .unwrap();
    }
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let body = open(&host, &create(op));
        assert_eq!(body.kind, NotificationKind::Permission);
        assert_eq!(body.text.as_deref(), Some("Reviewer waits for you"));
        assert_eq!(body.session, "lead");
        Answer::Ok
    });
    let row = serde_json::from_value(
        json!({"token":"lead","project":"/project","harness":"codex","run":"agent"}),
    )
    .unwrap();
    host.team_approvals(&[row]).unwrap();
    let pending: i64 = host
        .db
        .lock()
        .unwrap()
        .query_row("SELECT count(*) FROM waits", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pending, 0);
}

impl Host {
    /// Count new alerts for a held lead across successive list snapshots.
    pub(crate) fn watch_test_approvals(&self) -> impl Fn() -> usize + '_ {
        configure(self);
        self.start(
            "agent", "lead", "/project", None, None, None, false, "codex",
        );
        let sent = std::cell::Cell::new(0);
        move || {
            drain(self, |op| {
                if let Operation::Create(event) = op {
                    let body = open(self, &event);
                    assert_eq!(body.kind, NotificationKind::Permission);
                    assert_eq!(body.session, "lead");
                    sent.set(sent.get() + 1);
                }
                Answer::Ok
            });
            sent.get()
        }
    }
}

fn end_turn(outcome: crate::integrated::Outcome) -> Event {
    Event::TurnEnded {
        outcome,
        error: None,
        total_cost_usd: None,
        duration_ms: None,
        usage: None,
        activity: None,
    }
}

#[test]
fn the_last_statement_is_a_single_turn_question_seen_without_an_answer() {
    use crate::integrated::{MessageState, Outcome};
    let (home, host, clock) = setup();
    phones(&host, json!([{"on":true,"finished":false}]));
    host.start(
        "agent", "token", "/project", None, None, None, false, "codex",
    );
    let emit = |event| host.integrated("agent", &event).unwrap();
    emit(Event::message("user", MessageState::Sent, None));
    emit(Event::TurnStarted {
        messages: vec!["user".into()],
    });
    crate::needs_user::say(&home, "token", "First?").unwrap();
    crate::needs_user::say(&home, "token", "Which\n  region?").unwrap();
    assert_eq!(count(&host), 0);
    assert_eq!(
        emit(end_turn(Outcome::Done)).unwrap().as_str(),
        "Which region?"
    );
    assert_eq!(count(&host), 1);
    drain(&host, |op| {
        let body = open(&host, &create(op));
        assert_eq!(body.kind, NotificationKind::Question);
        assert_eq!(body.text.as_deref(), Some("Which region?"));
        assert_eq!(body.turn, Some(NOW));
        assert!(body.request.is_none());
        Answer::Ok
    });
    let mut row: crate::sessions_held::HeldRow =
        serde_json::from_value(json!({"token":"token","project":"/project","harness":"test"}))
            .unwrap();
    host.seen("token", Some(NOW), &[]).unwrap();
    assert_eq!(
        host.unseen("token").unwrap(),
        json!({"turn":null,"requests":[]})
    );
    drop(host);
    let host = configured(&home, &clock);
    host.reconcile(std::slice::from_ref(&row)).unwrap();
    host.annotate(std::slice::from_mut(&mut row)).unwrap();
    assert_eq!(row.waits, Some(crate::sessions_held::Waits::Question));
    assert_eq!(row.waits_for.unwrap().as_str(), "Which region?");
    assert!(row.requests.is_empty());
    host.start(
        "resumed", "token", "/project", None, None, None, false, "codex",
    );
    host.integrated("resumed", &Event::TurnStarted { messages: vec![] })
        .unwrap();
    host.integrated("resumed", &end_turn(Outcome::Done))
        .unwrap();
    assert!(host.turn_question("resumed").is_some());
    host.integrated(
        "resumed",
        &Event::message("more", MessageState::Queued, None),
    )
    .unwrap();
    assert!(host.turn_question("resumed").is_none());
}

#[test]
fn a_statement_dies_with_a_cut_failed_or_delegated_turn() {
    use crate::integrated::{MessageState, Outcome};
    for outcome in [Outcome::Interrupted, Outcome::Failed, Outcome::Done] {
        let (home, host, _) = setup();
        let starter = (outcome == Outcome::Done).then_some("lead");
        host.start(
            "agent", "token", "/project", None, starter, None, false, "claude",
        );
        let emit = |event| host.integrated("agent", &event).unwrap();
        emit(Event::message("user", MessageState::Sent, None));
        emit(Event::TurnStarted {
            messages: vec!["user".into()],
        });
        crate::needs_user::say(&home, "token", "Which region?").unwrap();
        let line = emit(end_turn(outcome));
        assert_eq!(line.is_some(), starter.is_some());
        assert_eq!(count(&host), i64::from(outcome == Outcome::Failed));
        drain(&host, |op| {
            let body = open(&host, &create(op));
            assert_eq!(body.kind, NotificationKind::Finished);
            assert!(body.text.is_none());
            Answer::Ok
        });
        assert!(host.turn_question("agent").is_none());
        assert!(crate::needs_user::take(&home, "token").is_none());
    }
}

#[test]
fn terminal_statements_follow_the_turn_and_the_phones_choices() {
    for (questions, finished, text, expected) in [
        (true, true, true, Some(NotificationKind::Question)),
        (false, true, true, Some(NotificationKind::Finished)),
        (true, false, false, Some(NotificationKind::Question)),
        (false, false, true, None),
    ] {
        let (home, host, _) = setup();
        phones(
            &host,
            json!([{"on":true,"question":questions,"finished":finished,"text":text}]),
        );
        host.start(
            "pty",
            "token",
            "/project",
            None,
            None,
            Some("chat"),
            true,
            "codex",
        );
        let hook = |kind, cut| {
            host.terminal(
                crate::activity::SESSION_EVENT,
                &json!({"kind":kind,"sessionId":"chat","cut":cut}),
            )
            .unwrap()
        };
        for (kind, cut) in [("stop", true), ("failed", false)] {
            hook("prompt", false);
            crate::needs_user::say(&home, "token", "Ignore").unwrap();
            assert!(hook(kind, cut).is_none());
            assert_eq!(count(&host), i64::from(!cut && finished));
        }
        hook("prompt", false);
        crate::needs_user::say(&home, "token", "Choose a region").unwrap();
        assert_eq!(hook("stop", false).unwrap().as_str(), "Choose a region");
        hook("idle", false);
        assert_eq!(count(&host), i64::from(expected.is_some()));
        drain(&host, |op| {
            let body = open(&host, &create(op));
            assert_eq!(Some(body.kind), expected);
            assert_eq!(
                body.text.as_deref(),
                (questions && text).then_some("Choose a region")
            );
            Answer::Ok
        });
        assert!(host.turn_question("pty").is_some());
        host.terminal_input("pty", crate::activity::Author::User, || Ok(()))
            .unwrap();
        assert!(host.turn_question("pty").is_none());
    }
}

#[test]
fn a_turn_question_obeys_quiet_time_and_a_requested_stop_settles_it() {
    use crate::integrated::Outcome;
    for (idle, expected) in [(179_999, 0), (180_000, 1)] {
        let (home, host, _) = setup();
        host.quiet.lock().unwrap().idle = Some(Arc::new(move || idle));
        host.start(
            "agent", "token", "/project", None, None, None, false, "codex",
        );
        crate::needs_user::say(&home, "token", "East or west?").unwrap();
        host.integrated("agent", &end_turn(Outcome::Done)).unwrap();
        host.flush().unwrap();
        assert_eq!(count(&host), expected);
        assert!(host.turn_question("agent").is_some());
        host.stopped("agent", false, true);
        host.start(
            "next", "token", "/project", None, None, None, false, "codex",
        );
        assert!(host.turn_question("next").is_none());
        assert_eq!(count(&host), 0);
    }
}

#[test]
fn a_background_terminal_turn_can_ask_once_without_a_prompt() {
    let (home, host, _) = setup();
    host.start(
        "pty",
        "token",
        "/project",
        None,
        None,
        Some("chat"),
        true,
        "codex",
    );
    let stop = || {
        host.terminal(
            crate::activity::SESSION_EVENT,
            &json!({"kind":"stop","sessionId":"chat"}),
        )
        .unwrap()
    };
    crate::needs_user::say(&home, "token", "East or west?").unwrap();
    assert!(stop().is_some());
    assert!(stop().is_none());
    assert_eq!(count(&host), 1);
    host.terminal(crate::pty::SESSION_ENDED, &json!({"id":"pty"}))
        .unwrap();
    assert_eq!(count(&host), 0);
}

#[test]
fn repeated_statements_replace_only_the_line_until_the_user_writes() {
    use crate::integrated::{MessageState, Outcome};
    let (home, host, _) = setup();
    host.start(
        "agent", "token", "/project", None, None, None, false, "codex",
    );
    let emit = |event| host.integrated("agent", &event).unwrap();
    let ask = |text| {
        emit(Event::TurnStarted { messages: vec![] });
        crate::needs_user::say(&home, "token", text).unwrap();
        assert_eq!(emit(end_turn(Outcome::Done)).unwrap().as_str(), text);
        assert_eq!(host.turn_question("agent").unwrap().as_str(), text);
    };
    ask("East?");
    drain(&host, |op| {
        assert_eq!(open(&host, &create(op)).text.as_deref(), Some("East?"));
        Answer::Ok
    });
    ask("East?");
    ask("West?");
    assert_eq!(host.unseen("token").unwrap()["turn"], NOW);
    host.seen("token", Some(NOW), &[]).unwrap();
    ask("North?");
    assert!(host.unseen("token").unwrap()["turn"].is_null());
    drain(&host, |op| {
        assert!(matches!(op, Operation::Seen(_)));
        Answer::Ok
    });
    emit(Event::message("reply", MessageState::Sent, None));
    ask("South?");
    assert_eq!(host.unseen("token").unwrap()["turn"], NOW + 1);
}

#[test]
fn an_answer_or_taken_message_settles_only_an_earlier_statement() {
    use crate::integrated::{MessageState, Outcome};
    for card in [false, true] {
        for after in [false, true] {
            let (home, host, _) = setup();
            host.start(
                "agent", "token", "/project", None, None, None, false, "codex",
            );
            let emit = |event| host.integrated("agent", &event).unwrap();
            emit(Event::TurnStarted { messages: vec![] });
            emit(Event::message("queued", MessageState::Queued, None));
            crate::needs_user::say(&home, "token", "East?").unwrap();
            if card {
                emit(Event::Answered {
                    request: "r".into(),
                    choice: crate::integrated::Choice::Allow,
                    answers: None,
                    message: None,
                    in_chat: None,
                    by: None,
                });
            } else {
                emit(Event::message("queued", MessageState::Taken, None));
            }
            if after {
                crate::needs_user::say(&home, "token", "West?").unwrap();
            }
            let line = emit(end_turn(Outcome::Done));
            assert_eq!(line.as_ref().map(|l| l.as_str()), after.then_some("West?"));
            assert_eq!(host.turn_question("agent"), line);
            drain(&host, |op| {
                let body = open(&host, &create(op));
                assert_eq!(
                    body.kind,
                    if after {
                        NotificationKind::Question
                    } else {
                        NotificationKind::Finished
                    }
                );
                Answer::Ok
            });
        }
    }
}

#[test]
fn a_task_completion_in_a_terminal_leaves_an_unanswered_question() {
    let (home, host, _) = setup();
    host.start(
        "pty",
        "token",
        "/project",
        None,
        None,
        Some("chat"),
        true,
        "claude-code",
    );
    let hook = |event| {
        host.terminal(crate::activity::SESSION_EVENT, &event)
            .unwrap()
    };
    let stop = || hook(json!({"sessionId":"chat","kind":"stop"}));
    crate::needs_user::say(&home, "token", "East?").unwrap();
    stop();
    let event = crate::activity::test_classify(r#"{"session_id":"chat","hook_event_name":"UserPromptSubmit","prompt":"<task-notification>completed</task-notification>"}"#).unwrap();
    hook(json!(event));
    stop();
    assert_eq!(host.turn_question("pty").unwrap().as_str(), "East?");
    assert_eq!(host.unseen("token").unwrap()["turn"], NOW + 1);
    hook(json!({"sessionId":"chat","kind":"prompt"}));
    assert!(host.turn_question("pty").is_none());
}

#[test]
fn a_main_session_answering_another_session_stays_silent_everywhere() {
    use crate::integrated::{MessageSender, MessageState, Outcome};
    let (home, host, _) = setup();
    host.start(
        "agent", "token", "/project", None, None, None, false, "codex",
    );
    let mut message = Event::message("other", MessageState::Sent, None);
    if let Event::Message { sender, .. } = &mut message {
        *sender = Some(Some(MessageSender::Session {
            token: "other".into(),
            name: "other".into(),
        }));
    }
    host.integrated("agent", &message).unwrap();
    host.integrated(
        "agent",
        &Event::TurnStarted {
            messages: vec!["other".into()],
        },
    )
    .unwrap();
    crate::needs_user::say(&home, "token", "East?").unwrap();
    assert!(host
        .integrated("agent", &end_turn(Outcome::Done))
        .unwrap()
        .is_none());
    assert!(host.turn_question("agent").is_none());
    assert_eq!(count(&host), 0);
}

fn terminal_turns() -> (Scratch, Arc<Host>) {
    let (home, host, _) = setup();
    host.start(
        "pty",
        "token",
        "/project",
        None,
        None,
        Some("chat"),
        true,
        "claude-code",
    );
    (home, host)
}

#[test]
fn a_chord_prompt_keeps_the_standing_question() {
    let (home, host) = terminal_turns();
    let hook = |body| {
        host.terminal(crate::activity::SESSION_EVENT, &body)
            .unwrap()
    };
    let stop = || hook(json!({"sessionId":"chat","kind":"stop"}));
    crate::needs_user::say(&home, "token", "East?").unwrap();
    stop();
    for author in ["chord", "session"] {
        let mut prompt = json!({"sessionId":"chat","kind":"prompt"});
        host.terminal_input(
            "pty",
            serde_json::from_value(json!(author)).unwrap(),
            || Ok(()),
        )
        .unwrap();
        host.terminal_event(crate::activity::SESSION_EVENT, &mut prompt)
            .unwrap();
        assert_eq!(prompt["author"], author);
        assert_eq!(host.turn_question("pty").unwrap().as_str(), "East?");
        crate::needs_user::say(&home, "token", "East?").unwrap();
        stop();
        assert_eq!(host.turn_question("pty").unwrap().as_str(), "East?");
        if author == "chord" {
            assert_eq!(host.unseen("token").unwrap()["turn"], NOW);
        }
    }
}

#[test]
fn a_mixed_turn_can_ask_in_either_order() {
    use crate::integrated::{MessageSender, MessageState, Outcome};
    for first in ["user", "other"] {
        let (home, host, _) = setup();
        host.start(
            "agent", "token", "/project", None, None, None, false, "codex",
        );
        let emit = |event| host.integrated("agent", &event).unwrap();
        let second = if first == "user" { "other" } else { "user" };
        for id in [first, second] {
            let mut message = Event::message(id, MessageState::Sent, None);
            if id == "other" {
                if let Event::Message { sender, .. } = &mut message {
                    *sender = Some(Some(MessageSender::Session {
                        token: "other".into(),
                        name: "other".into(),
                    }));
                }
            }
            emit(message);
            if id == first {
                emit(Event::TurnStarted {
                    messages: vec![id.into()],
                });
            } else {
                emit(Event::message(id, MessageState::Taken, None));
            }
        }
        crate::needs_user::say(&home, "token", "East?").unwrap();
        assert!(emit(end_turn(Outcome::Done)).is_some());
        assert!(host.turn_question("agent").is_some());
        assert_eq!(count(&host), 1);
    }
}

#[test]
fn quiet_time_leaves_one_alert_for_a_later_ask() {
    use crate::integrated::Outcome;
    let (home, host, _) = setup();
    host.start(
        "agent", "token", "/project", None, None, None, false, "codex",
    );
    for (idle, text, expected) in [
        (0, "East?", 0),
        (180_001, "West?", 1),
        (200_000, "North?", 1),
    ] {
        host.quiet.lock().unwrap().idle = Some(Arc::new(move || idle));
        crate::needs_user::say(&home, "token", text).unwrap();
        host.integrated("agent", &end_turn(Outcome::Done)).unwrap();
        host.flush().unwrap();
        assert_eq!(count(&host), expected);
    }
    drain(&host, |op| {
        assert_eq!(open(&host, &create(op)).text.as_deref(), Some("West?"));
        Answer::Ok
    });
}

#[test]
fn a_task_prompt_still_reports_a_finished_terminal_turn() {
    let (_home, host) = terminal_turns();
    let hook = |body| {
        host.terminal(crate::activity::SESSION_EVENT, &body)
            .unwrap()
    };
    for automatic in [false, true] {
        hook(json!({"sessionId":"chat","kind":"prompt","automatic":automatic}));
        hook(json!({"sessionId":"chat","kind":"stop"}));
        assert_eq!(count(&host), 1);
    }
    assert_eq!(host.unseen("token").unwrap()["turn"], NOW + 1);
}

#[test]
fn a_task_prompt_discards_a_statement_from_an_interrupted_turn() {
    let (home, host) = terminal_turns();
    let hook = |body| {
        host.terminal(crate::activity::SESSION_EVENT, &body)
            .unwrap()
    };
    hook(json!({"sessionId":"chat","kind":"prompt"}));
    crate::needs_user::say(&home, "token", "East?").unwrap();
    hook(json!({"sessionId":"chat","kind":"prompt","automatic":true}));
    assert!(hook(json!({"sessionId":"chat","kind":"stop"})).is_none());
    assert!(host.turn_question("pty").is_none());
}

#[test]
fn answering_a_card_preserves_a_question_from_an_earlier_turn() {
    use crate::integrated::{Choice, Outcome};
    let (home, host, _) = setup();
    host.start(
        "agent", "token", "/project", None, None, None, false, "codex",
    );
    let emit = |event| host.integrated("agent", &event).unwrap();
    crate::needs_user::say(&home, "token", "East?").unwrap();
    emit(end_turn(Outcome::Done));
    emit(Event::TurnStarted { messages: vec![] });
    crate::needs_user::say(&home, "token", "Push?").unwrap();
    emit(Event::Answered {
        request: "r".into(),
        choice: Choice::Allow,
        answers: None,
        message: None,
        in_chat: None,
        by: None,
    });
    assert!(emit(end_turn(Outcome::Done)).is_none());
    assert_eq!(host.turn_question("agent").unwrap().as_str(), "East?");
}

#[test]
fn the_host_reports_only_still_unanswered_questions_after_idle_shutdown() {
    let (home, host, _) = setup();
    for token in ["left", "answered"] {
        host.start(token, token, "/project", None, None, None, false, "codex");
        crate::needs_user::say(&home, token, "East?").unwrap();
        host.integrated(token, &end_turn(crate::integrated::Outcome::Done))
            .unwrap();
        if token == "answered" {
            let mut settles = None;
            host.integrated_event(
                token,
                &Event::message("reply", crate::integrated::MessageState::Sent, None),
                &mut settles,
            )
            .unwrap();
            assert_eq!(settles, Some(true));
        }
        host.stopped(token, true, false);
    }
    assert_eq!(
        host.questions().unwrap(),
        BTreeMap::from([("left".into(), "East?".into())])
    );
}

#[test]
fn the_launch_prompt_and_a_task_report_keep_their_own_authors() {
    let (_home, host) = terminal_turns();
    host.initial_prompt("pty", crate::activity::Author::Session);
    for (automatic, author) in [(true, "harness"), (false, "session"), (false, "user")] {
        let mut prompt = json!({"sessionId":"chat","kind":"prompt","automatic":automatic});
        host.terminal_event(crate::activity::SESSION_EVENT, &mut prompt)
            .unwrap();
        assert_eq!(prompt["author"], author);
        assert_eq!(prompt["settlesQuestion"], author == "user");
    }
}

#[test]
fn reconnect_does_not_share_a_quick_chat_question() {
    let (home, host, _) = setup();
    host.start(
        "agent",
        "chat",
        crate::chats::path(&home).to_str().unwrap(),
        None,
        None,
        None,
        false,
        "codex",
    );
    crate::needs_user::say(&home, "chat", "East?").unwrap();
    host.integrated("agent", &end_turn(crate::integrated::Outcome::Done))
        .unwrap();
    assert!(host.turn_question("agent").is_some());
    assert!(host.questions().unwrap().is_empty());
}

#[test]
fn the_user_can_join_a_terminal_turn_before_the_agent_asks() {
    use crate::activity::Author;
    let (home, host) = terminal_turns();
    host.terminal_input("pty", Author::Session, || Ok(()))
        .unwrap();
    let hook = |kind| {
        host.terminal(
            crate::activity::SESSION_EVENT,
            &json!({"sessionId":"chat","kind":kind}),
        )
        .unwrap()
    };
    hook("prompt");
    host.terminal_input("pty", Author::User, || Ok(())).unwrap();
    crate::needs_user::say(&home, "token", "East?").unwrap();
    assert!(hook("stop").is_some());
    assert_eq!(count(&host), 1);
}
