//! The driver's reading of lines it is handed one at a time, for what the
//! stand-in cannot easily make: lines too long to read.

use super::*;
use crate::adapter::NO_START;
use crate::antigravity_acp::ANTIGRAVITY;

pub(super) fn launch(env: &HashMap<String, String>) -> Launch<'_> {
    Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: Path::new("/w"),
        env,
        session: None,
        token: None,
        resume: false,
        model: None,
        mode: None,
        effort: None,
        config_dir: None,
        tool_server: Some(Path::new("/chord/bin/chord-remote")),
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only: false,
        home: None,
        start: &NO_START,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    }
}

fn driver_on(profile: &'static Profile) -> AcpDriver {
    let env = HashMap::new();
    AcpDriver::new(profile, &launch(&env))
}

fn driver() -> AcpDriver {
    driver_on(&ANTIGRAVITY)
}

/// Opens a conversation: the handshake and `session/new` answered.
fn open(driver: &mut AcpDriver) {
    driver.opening();
    let out = driver.read(
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}"#,
    );
    assert_eq!(out.writes.len(), 1);
    let out = driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}"#);
    assert!(matches!(out.events[..], [Event::Ready { .. }]));
}

fn handshake_of(version: Option<&str>) -> String {
    let info = version.map_or(String::new(), |version| {
        format!(r#","agentInfo":{{"name":"Antigravity ACP Server","version":"{version}"}}"#)
    });
    format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1,"agentCapabilities":{{"loadSession":true}}{info}}}}}"#
    )
}

#[test]
fn an_agent_older_than_the_oldest_run_against_does_not_start_a_conversation() {
    for version in ["1.5.19", "v1.5.19", "1.4.0", "0.9.9"] {
        let mut driver = driver();
        driver.opening();
        let out = driver.read(&handshake_of(Some(version)));
        assert!(out.writes.is_empty(), "{version}");
        let (kind, message) = out.fatal.expect(version);
        assert_eq!(kind, ErrorKind::Protocol);
        assert_eq!(
            message,
            format!(
                "Antigravity CLI {version} is older than 1.5.20, which Chord's conversations \
                 need. Update Antigravity CLI."
            )
        );
    }
}

#[test]
fn an_agent_as_old_as_the_oldest_or_of_no_known_version_starts_a_conversation() {
    for version in [
        Some("1.5.20"),
        Some("1.6.0"),
        Some("2.0.0"),
        Some("v1.5.20"),
        Some("1.5.21rc1"),
        Some("1.5.x"),
        Some("dev"),
        None,
    ] {
        let mut driver = driver();
        driver.opening();
        let out = driver.read(&handshake_of(version));
        assert!(out.fatal.is_none(), "{version:?}");
        assert_eq!(out.writes.len(), 1, "{version:?}");
    }
}

/// A driver with a conversation open and a turn running, its prompt the
/// third request.
fn in_turn() -> AcpDriver {
    let mut driver = driver();
    open(&mut driver);
    driver.message("m1", "hello", &[]).unwrap();
    driver
}

fn command_result(offered: bool) -> crate::integrated::Ran<'static> {
    crate::integrated::Ran {
        text: "check-build",
        stdout: "checking",
        stderr: "build failed",
        exit_code: Some(17),
        offered,
    }
}

#[test]
fn a_typed_command_goes_before_the_next_message_without_starting_a_turn() {
    let mut driver = driver();
    open(&mut driver);
    assert!(driver.ran("c1", &command_result(false)).unwrap().is_none());
    assert!(driver.command_turn(None).is_none());
    assert!(driver.message("empty", "", &[]).is_err());
    assert!(driver.turn.is_none());
    let line = driver.message("m1", "what happened?", &[]).unwrap();
    let request: Value = serde_json::from_str(&line).unwrap();
    let prompt = &request["params"]["prompt"];
    let record = prompt[0]["text"].as_str().unwrap();
    for part in ["check-build", "checking", "build failed", "17"] {
        assert!(record.contains(part), "{record}");
    }
    assert_eq!(prompt[1]["text"], "what happened?");
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    assert!(!driver.pending_commands());
    assert!(!driver
        .message("m2", "again", &[])
        .unwrap()
        .contains("check-build"));
}

#[test]
fn an_offered_result_starts_one_turn_and_keeps_typed_results_for_the_user() {
    assert!(Acp::new(&ANTIGRAVITY).takes_command_results());
    let mut driver = driver();
    open(&mut driver);
    driver.ran("typed", &command_result(false)).unwrap();
    driver.ran("offered", &command_result(true)).unwrap();
    let (line, events) = driver.command_turn(None).unwrap();
    assert!(matches!(&events[..], [Event::TurnStarted { messages }] if messages.is_empty()));
    let request: Value = serde_json::from_str(&line).unwrap();
    let prompt = &request["params"]["prompt"];
    assert_eq!(prompt.as_array().unwrap().len(), 1);
    let text = prompt[0]["text"].as_str().unwrap();
    assert!(text.starts_with("From Chord, not the user"));
    assert!(text.contains("Go on") && text.contains("offered") && !text.contains("typed"));
    let refused =
        driver.read(r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32603,"message":"busy"}}"#);
    assert!(refused.events.iter().any(|e| matches!(
        e,
        Event::Notice {
            level: NoticeLevel::Warning,
            ..
        }
    )));
    assert!(refused.events.iter().any(|e| matches!(
        e,
        Event::TurnEnded {
            outcome: Outcome::Failed,
            ..
        }
    )));
    assert!(driver.command_turn(None).is_none());
    let line = driver.message("m1", "tell me", &[]).unwrap();
    assert!(line.contains("typed") && !line.contains("offered"));
}

#[test]
fn typed_results_go_before_a_steered_message_only_once() {
    let mut driver = in_turn();
    driver.ran("c1", &command_result(false)).unwrap();
    driver.ran("c2", &command_result(false)).unwrap();
    let line = driver.steer("m2", "and this", &[]).unwrap();
    let request: Value = serde_json::from_str(&line).unwrap();
    let prompt = &request["params"]["prompt"];
    assert!(prompt[0]["text"].as_str().unwrap().contains("c1"));
    assert!(prompt[1]["text"].as_str().unwrap().contains("c2"));
    assert_eq!(prompt[2]["text"], "and this");
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    assert!(!driver.pending_commands());
    assert!(!driver
        .steer("m3", "next", &[])
        .unwrap()
        .contains("check-build"));
}

#[test]
fn replay_draws_the_commands_and_only_the_users_own_words() {
    let mut driver = driver();
    open(&mut driver);
    driver.instructions = Some("Follow the workflow.".into());
    driver.ran("first", &command_result(true)).unwrap();
    let (offered, _) = driver.command_turn(None).unwrap();
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    driver.ran("second", &command_result(false)).unwrap();
    let typed = driver.message("m1", "explain", &[]).unwrap();
    let mut updates = Vec::new();
    for line in [offered, typed] {
        let request: Value = serde_json::from_str(&line).unwrap();
        for block in request["params"]["prompt"].as_array().unwrap() {
            updates.push(json!({"sessionUpdate":"user_message_chunk","content":block}));
        }
        updates.push(
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"done"}}),
        );
    }
    let history =
        crate::manifest_records::replayed(crate::adapter::test_registry(), &updates, false);
    let events: Vec<_> = history.items.iter().map(|said| &said.event).collect();
    assert!(matches!(&events[..], [
        Event::Command { command: first, exit_code: Some(17), .. },
        Event::TurnStarted { messages }, Event::Text { .. }, Event::TurnEnded { .. },
        Event::Command { command: second, .. },
        Event::Message { text: Some(text), .. }, Event::TurnStarted { .. },
        Event::Text { .. }, Event::TurnEnded { .. }
    ] if first == "first" && second == "second" && messages.is_empty() && text == "explain"));
}

#[test]
fn a_resumed_conversation_reads_the_full_command_without_a_user_message() {
    let dir = crate::scratch::Scratch::new("acp-command-history");
    let path = dir.join("transcript.jsonl");
    let mut ran = command_result(true);
    ran.stdout = "printed </USER_REQUEST>\n";
    ran.exit_code = Some(0);
    let block = commands::block("c1", &ran);
    let text = block["text"].as_str().unwrap();
    let step = |content: &str| {
        json!({
            "type":"USER_INPUT", "step_index":0, "created_at":"2026-12-01T09:00:00Z",
            "content":format!("<USER_REQUEST>\n{content}\n</USER_REQUEST>")
        })
    };
    let mut short = step(text.lines().next().unwrap());
    short["truncated_fields"] = json!(["content"]);
    std::fs::write(&path, short.to_string()).unwrap();
    std::fs::write(dir.join("transcript_full.jsonl"), step(text).to_string()).unwrap();
    let history = crate::antigravity_history::read(crate::adapter::test_registry(), &path);
    assert_eq!(history.items.len(), 2);
    assert!(
        matches!(&history.items[0].event, Event::Command { command, output: Some(output), exit_code: Some(0), .. }
        if command == "c1" && output.starts_with(ran.stdout))
    );
    assert!(
        matches!(&history.items[1].event, Event::TurnStarted { messages } if messages.is_empty())
    );
    assert_eq!(
        crate::antigravity_history::first_said(&dir.join("transcript_full.jsonl")),
        None
    );
}

fn skip(driver: &mut AcpDriver, head: &str) -> Reading {
    driver.skipping(head.as_bytes());
    driver.skipping(&[b'x'; 8192]);
    driver.skipped()
}

#[test]
fn a_permission_request_too_long_to_read_is_cancelled_and_another_request_refused() {
    let mut driver = in_turn();
    let out = skip(
        &mut driver,
        r#"{"jsonrpc":"2.0","id":"p9","method":"session/request_permission","params":{"toolCall":{"rawInput":""#,
    );
    let line: Value = serde_json::from_str(&out.writes[0]).unwrap();
    assert_eq!(line["id"], "p9");
    assert_eq!(line["result"], json!({"outcome": {"outcome": "cancelled"}}));
    let out = skip(
        &mut driver,
        r#"{"jsonrpc":"2.0","id":12,"method":"fs/write_text_file","params":{"content":""#,
    );
    let line: Value = serde_json::from_str(&out.writes[0]).unwrap();
    assert_eq!(line["id"], 12);
    assert_eq!(line["error"]["code"], acp_rpc::INTERNAL_ERROR);
}

#[test]
fn an_answer_to_a_prompt_too_long_to_read_is_taken_as_an_error() {
    let mut driver = in_turn();
    let out = skip(
        &mut driver,
        r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn","_meta":{"x":""#,
    );
    assert!(matches!(
        &out.events[..],
        [Event::Message {
            state: MessageState::Dropped,
            error: Some(_),
            ..
        }]
    ));
    // A long update is passed over without a word.
    let mut driver = in_turn();
    let out = skip(
        &mut driver,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"#,
    );
    assert!(out.events.is_empty() && out.writes.is_empty());
}

#[test]
fn a_title_is_told_when_it_changes_and_not_again() {
    let mut driver = in_turn();
    let title = |driver: &mut AcpDriver, title: &str| {
        driver
            .read(&format!(
                r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s","update":{{"sessionUpdate":"session_info_update","title":"{title}"}}}}}}"#
            ))
            .events
            .into_iter()
            .filter(|event| matches!(event, Event::AgentTitled { .. }))
            .count()
    };
    assert_eq!(title(&mut driver, "Fix the build"), 1);
    assert_eq!(title(&mut driver, "Fix the build"), 0);
    assert_eq!(title(&mut driver, "  "), 0);
    assert_eq!(title(&mut driver, "Fix the  build\\nnow"), 1);
}

#[test]
fn a_new_file_and_a_deleted_one_are_told_as_such() {
    let call = Call {
        kind: Some("edit".into()),
        content: vec![json!({"type": "diff", "path": "/w/new.txt", "newText": "hi\n"})],
        ..Call::default()
    };
    let made = changes(&call);
    assert_eq!(made[0].kind, ChangeKind::Create);
    assert_eq!(made[0].content.as_deref(), Some("hi\n"));
    let call = Call {
        kind: Some("delete".into()),
        content: vec![
            json!({"type": "diff", "path": "/w/old.txt", "oldText": "bye\n", "newText": ""}),
        ],
        ..Call::default()
    };
    assert_eq!(changes(&call)[0].kind, ChangeKind::Delete);
}

/// A line too long to read as `agy` writes it: its id after the rest.
fn skip_tail(driver: &mut AcpDriver, head: &str, tail: &str) -> Reading {
    driver.skipping(head.as_bytes());
    driver.skipping(&[b'x'; 8192]);
    driver.skipping(tail.as_bytes());
    driver.skipped()
}

#[test]
fn a_permission_request_too_long_to_read_with_its_id_last_is_still_answered() {
    let mut driver = in_turn();
    let out = skip_tail(
        &mut driver,
        r#"{"jsonrpc":"2.0","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"rawInput":{"Content":""#,
        r#""}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]},"id":"1"}"#,
    );
    let line: Value = serde_json::from_str(&out.writes[0]).unwrap();
    assert_eq!(line["id"], "1");
    assert_eq!(line["result"], json!({"outcome": {"outcome": "cancelled"}}));
}

#[test]
fn an_answer_to_a_prompt_too_long_to_read_with_its_id_last_ends_the_turn() {
    let mut driver = in_turn();
    // The turn has begun, so the answer fails it rather than drop it.
    driver.read(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"available_commands_update","availableCommands":[]}}}"#,
    );
    let out = skip_tail(
        &mut driver,
        r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn","_meta":{"x":""#,
        r#""}},"id":3}"#,
    );
    let ended = out
        .events
        .iter()
        .find_map(|event| match event {
            Event::TurnEnded { outcome, error, .. } => Some((*outcome, error.clone())),
            _ => None,
        })
        .expect("the turn ends");
    assert_eq!(ended.0, Outcome::Failed);
    assert!(ended.1.unwrap().contains("too long"));
    assert!(driver.turn.is_none());
}

pub(super) fn update(driver: &mut AcpDriver, update: &str) -> Reading {
    driver.read(&format!(
        r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s","update":{update}}}}}"#
    ))
}

fn taken(out: &Reading) -> usize {
    out.events
        .iter()
        .filter(|event| {
            matches!(
                event,
                Event::Message {
                    state: MessageState::Taken,
                    ..
                }
            )
        })
        .count()
}

/// What a conversation is told of each call: its name and kind, and the
/// input it is given once known.
fn calls(out: &Reading) -> Vec<String> {
    out.events
        .iter()
        .filter_map(|event| match event {
            Event::ToolStarted { name, kind, .. } => Some(format!("call {name} {kind:?}")),
            Event::ToolInput { input, .. } => Some(format!("input {}", input.as_ref()?)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_call_of_chord_s_tool_is_told_by_its_own_name_and_arguments() {
    let mut driver = in_turn();
    // As `agy` calls a tool of a server of its configuration.
    let through = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_1","name":"call_mcp_tool","args":{"Arguments":{"path":"a.txt"},"ServerName":"chord","ToolName":"show"},"status":"pending","kind":"execute","title":"MCP Tool show","rawInput":{"Arguments":{"path":"a.txt"},"ServerName":"chord","ToolName":"show"}}"#,
    );
    assert_eq!(
        calls(&through),
        ["call mcp__chord__show Mcp", r#"input {"path":"a.txt"}"#]
    );
    // As it calls a tool of a server given to the conversation.
    let given = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_2","name":"mcp_chord_diff","args":{"path":"b.txt"},"status":"pending","kind":"execute","title":"diff","rawInput":{"path":"b.txt"}}"#,
    );
    assert_eq!(
        calls(&given),
        ["call mcp__chord__diff Mcp", r#"input {"path":"b.txt"}"#]
    );
    // Reading the schema stays a read.
    let read = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_3","name":"read_file","args":{"Path":"/home/ada/.gemini/antigravity-cli/mcp/chord/show.json"},"status":"pending","kind":"read","title":"show.json","rawInput":{"Path":"/home/ada/.gemini/antigravity-cli/mcp/chord/show.json"}}"#,
    );
    assert_eq!(
        calls(&read),
        [
            "call read_file Read",
            r#"input {"Path":"/home/ada/.gemini/antigravity-cli/mcp/chord/show.json"}"#
        ]
    );
}

#[test]
fn a_call_whose_input_comes_later_is_told_once_it_comes() {
    let mut driver = in_turn();
    let named = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_1","name":"call_mcp_tool","status":"pending","kind":"execute","title":"MCP Tool show"}"#,
    );
    assert!(calls(&named).is_empty(), "{:?}", calls(&named));
    let given = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"call_1","rawInput":{"Arguments":{"path":"a.txt"},"ServerName":"chord","ToolName":"show"}}"#,
    );
    assert_eq!(
        calls(&given),
        ["call mcp__chord__show Mcp", r#"input {"path":"a.txt"}"#]
    );
    // A call that ends with no input is told as it ends, by the agent's
    // own name.
    update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_2","name":"call_mcp_tool","status":"pending","kind":"execute"}"#,
    );
    let ended = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"call_2","status":"failed"}"#,
    );
    assert_eq!(calls(&ended), ["call call_mcp_tool Command"]);
    assert!(
        matches!(
            ended.events.last(),
            Some(Event::ToolFinished { error: true, .. })
        ),
        "{:?}",
        ended.events
    );
    // Nor is one lost where the turn ends first.
    update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_3","name":"call_mcp_tool","status":"pending","kind":"execute"}"#,
    );
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    assert_eq!(calls(&out), ["call call_mcp_tool Command"]);
}

#[test]
fn a_steered_message_is_taken_only_once_the_agent_answers_for_it() {
    let mut driver = in_turn();
    update(
        &mut driver,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"a"}}"#,
    );
    driver.steer("m2", "and this", &[]).unwrap();
    // Updates of the running turn say nothing of the steered message.
    let out = update(
        &mut driver,
        r#"{"sessionUpdate":"usage_update","used":10,"size":100}"#,
    );
    assert_eq!(taken(&out), 0);
    let out = update(
        &mut driver,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"b"}}"#,
    );
    assert_eq!(taken(&out), 0);
    // The agent ends the prompt it was on: the steered one was read.
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    assert_eq!(taken(&out), 1);
    assert!(driver.turn.is_some(), "the steered prompt is still open");
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":4}"#);
    assert_eq!(taken(&out), 0, "named once");
    assert!(driver.turn.is_none());
}

#[test]
fn a_steered_prompt_answered_with_an_error_gives_its_message_back() {
    let mut driver = in_turn();
    update(
        &mut driver,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"a"}}"#,
    );
    driver.steer("m2", "and this", &[]).unwrap();
    update(
        &mut driver,
        r#"{"sessionUpdate":"usage_update","used":10,"size":100}"#,
    );
    let out = driver.read(r#"{"jsonrpc":"2.0","error":{"code":-32603,"message":"busy"},"id":4}"#);
    assert_eq!(taken(&out), 0);
    assert_eq!(
        out.unsteered,
        [("m2".to_string(), Some("busy".to_string()))]
    );
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    assert!(out.events.iter().any(|event| matches!(
        event,
        Event::TurnEnded {
            outcome: Outcome::Done,
            ..
        }
    )));
}

static ABORTS: Profile = Profile {
    busy: Busy::Aborts,
    ..crate::antigravity_acp::ANTIGRAVITY
};

#[test]
fn an_agent_that_aborts_has_the_message_given_back_when_the_stopped_turn_ends() {
    let mut driver = driver_on(&ABORTS);
    open(&mut driver);
    driver.message("m1", "hello", &[]).unwrap();
    let line: Value = serde_json::from_str(&driver.steer("m2", "and this", &[]).unwrap()).unwrap();
    assert_eq!(line["method"], "session/cancel");
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"cancelled"},"id":3}"#);
    // The core sends it, if it still waits; the driver writes nothing.
    assert!(out.writes.is_empty());
    assert_eq!(out.unsteered, [("m2".to_string(), None)]);
    assert!(driver.turn.is_none());
}

#[test]
fn input_counts_what_was_read_from_a_cache_and_written_to_one() {
    let counted = usage(&json!({"inputTokens":6764,"outputTokens":3403,"cachedReadTokens":25454,"cachedWriteTokens":7,"thoughtTokens":693,"totalTokens":35621})).unwrap();
    assert_eq!(
        counted,
        Usage {
            input_tokens: 6764 + 25454 + 7,
            cached_tokens: 25454,
            output_tokens: 3403,
            reasoning_tokens: 693,
        }
    );
}

#[test]
fn a_change_too_large_to_show_is_not_diffed() {
    let old = "a\n".repeat(CONTENT_KEEP / 2);
    let call = Call {
        kind: Some("edit".into()),
        content: vec![
            json!({"type": "diff", "path": "/w/big.txt", "oldText": old, "newText": format!("{old}b\n")}),
        ],
        ..Call::default()
    };
    let made = changes(&call);
    assert_eq!(made[0].kind, ChangeKind::Update);
    assert!(made[0].hunks.is_empty() && made[0].truncated);
}

#[test]
fn permission_requests_are_told_once_a_turn_and_counted_at_its_end() {
    let mut driver = in_turn();
    let long_title = "Run ".to_string() + &"x".repeat(10_000) + "\\nrm";
    let mut events = vec![];
    for id in 1..=3 {
        let out = driver.read(&format!(
            r#"{{"jsonrpc":"2.0","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"t{id}","title":"{long_title}"}},"options":[]}},"id":"{id}"}}"#
        ));
        assert_eq!(out.writes.len(), 1);
        events.extend(out.events);
    }
    let [Event::TurnStarted { messages }, Event::Notice { message, .. }] = &events[..] else {
        panic!("expected a turn start and a single notice, got {events:?}");
    };
    assert_eq!(messages, &["m1"]);
    assert!(message.len() < 400 && !message.contains('\n'), "{message}");
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    assert!(out.events.iter().any(|event| matches!(
        event,
        Event::Notice { message, .. } if message.contains("2 more")
    )));
    assert_eq!(driver.refusals, 0);
}

#[test]
fn updates_during_a_load_from_another_conversation_are_not_this_one_s() {
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.session = Some("mine");
    launch.resume = true;
    let mut driver = AcpDriver::new(&LOAD_ONLY, &launch);
    driver.opening();
    driver.read(
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}}"#,
    );
    let other = driver.read(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"theirs","update":{"sessionUpdate":"session_info_update","title":"Theirs"}}}"#,
    );
    assert!(other.events.is_empty());
    let mine = driver.read(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"mine","update":{"sessionUpdate":"session_info_update","title":"Mine"}}}"#,
    );
    assert_eq!(mine.events.len(), 1);
}

static LOAD_ONLY: Profile = Profile {
    uses: Uses {
        resume: false,
        load: true,
        close: false,
        fork: false,
    },
    ..crate::antigravity_acp::ANTIGRAVITY
};

#[test]
fn update_kinds_never_seen_are_logged_up_to_a_bound() {
    let mut driver = in_turn();
    for n in 0..100 {
        update(&mut driver, &format!(r#"{{"sessionUpdate":"kind{n}"}}"#));
    }
    assert_eq!(driver.skipped_kinds.len(), SKIPPED_KINDS_KEEP);
}

#[test]
fn the_snapshot_tells_the_list_of_the_running_prompt() {
    let mut driver = driver();
    open(&mut driver);
    driver.message("m1", "hello", &[]).unwrap();
    let out = update(
        &mut driver,
        r#"{"sessionUpdate":"plan","entries":[{"content":"Read","status":"completed"},{"content":"Write","status":"in_progress"}]}"#,
    )
    .events;
    let plan = crate::integrated::tests::snapshot_after(&["m1"], out)
        .plan
        .unwrap();
    assert_eq!(plan.messages, ["m1"]);
    assert_eq!(plan.steps[0].text, "Read");
    assert_eq!(plan.steps[1].status, StepStatus::Active);
}

#[test]
fn updates_with_no_prompt_running_are_dropped_and_each_kind_logged_once() {
    let mut driver = in_turn();
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    for _ in 0..2 {
        for late in [
            r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Late"}}"#,
            r#"{"sessionUpdate":"plan","entries":[]}"#,
        ] {
            assert!(update(&mut driver, late).events.is_empty(), "{late}");
        }
    }
    assert!(driver
        .skipped_kinds
        .iter()
        .eq(["agent_message_chunk", "plan"]));
}

#[test]
fn the_driver_is_at_rest_only_while_no_prompt_is_out() {
    let mut driver = driver();
    open(&mut driver);
    assert!(driver.at_rest(), "idle");
    driver.message("m1", "hello", &[]).unwrap();
    assert!(!driver.at_rest(), "the prompt is sent");
    update(
        &mut driver,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hi"}}"#,
    );
    assert!(!driver.at_rest(), "the turn runs");
    driver.control(&Control::Interrupt).unwrap();
    assert!(!driver.at_rest(), "the stop is not answered yet");
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"cancelled"}}"#);
    assert!(driver.at_rest(), "the turn is over");
}

#[test]
fn a_mode_the_agent_raises_itself_to_is_not_kept_and_one_it_lowers_to_is() {
    let mut driver = driver();
    open(&mut driver);
    driver.config.options(&json!([
        {"id": "mode", "category": "mode", "type": "select", "currentValue": "accept-edits",
         "options": [{"value": "default"}, {"value": "accept-edits"}, {"value": "auto"}]}
    ]));
    driver.wanted_mode = Some("accept-edits".into());
    let switched = |driver: &mut AcpDriver, mode: &str| {
        update(
            driver,
            &format!(r#"{{"sessionUpdate":"current_mode_update","currentModeId":"{mode}"}}"#),
        )
        .events
        .iter()
        .filter(|event| matches!(event, Event::Notice { .. }))
        .count()
    };
    assert_eq!(switched(&mut driver, "auto"), 1);
    assert_eq!(driver.wanted_mode.as_deref(), Some("accept-edits"));
    // Told once.
    assert_eq!(switched(&mut driver, "auto"), 0);
    assert_eq!(switched(&mut driver, "default"), 0);
    assert_eq!(driver.wanted_mode.as_deref(), Some("default"));
}

pub(super) fn run_held(label: &str) -> crate::scratch::Scratch {
    run_held_in(label).0
}

fn run_held_in(label: &str) -> (crate::scratch::Scratch, crate::scratch::Scratch) {
    crate::run::tests::started(label, crate::team::QUICK_FIX, &[("rev", "Reviewer", true)])
}

fn said(driver: &mut AcpDriver) -> Reading {
    update(
        driver,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done."}}"#,
    )
}

#[test]
fn a_lead_whose_run_holds_its_stop_goes_on_once_in_the_same_turn() {
    let home = run_held("acp-stop");
    let mut held = in_turn();
    held.run = Some((home.to_path_buf(), "lead".into()));
    said(&mut held);
    // The prompt it goes on with is held to ACP's schema as it is written.
    let log = std::sync::Arc::new(std::sync::Mutex::new(super::contract::Log::default()));
    let mut driver = super::contract::Checked::new(Box::new(held), std::sync::Arc::clone(&log));
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    assert!(!out
        .events
        .iter()
        .any(|event| matches!(event, Event::TurnEnded { .. })));
    let line: Value = serde_json::from_str(&out.writes[0]).unwrap();
    assert_eq!(line["method"], "session/prompt");
    assert_eq!(line["id"], 4);
    let told = line["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(told.contains("gates tool"), "{told}");
    // The turn it went on in ends it, held again or not.
    driver.read(&format!(
        r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s","update":{}}}}}"#,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Done."}}"#
    ));
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":4}"#);
    assert!(out.writes.is_empty());
    assert!(out.events.iter().any(|event| matches!(
        event,
        Event::TurnEnded {
            outcome: Outcome::Done,
            ..
        }
    )));
    let log = log.lock().unwrap();
    assert!(log.broken.is_empty(), "{:?}", log.broken);
    assert!(log.heard_broken.is_empty(), "{:?}", log.heard_broken);
    assert!(
        log.sent.contains("request session/prompt"),
        "{:?}",
        log.sent
    );
}

#[test]
fn a_held_lead_goes_on_only_where_something_the_gate_is_for_was_done() {
    use crate::run::tests::{commit, write};
    let (home, folder) = run_held_in("acp-stop-work");
    write(&folder, "src/main.rs", "// before\n");
    let answer = |id: u32, outcome: &str| format!(r#"{{"jsonrpc":"2.0",{outcome},"id":{id}}}"#);
    let done = r#""result":{"stopReason":"end_turn"}"#;
    let cancelled = r#""result":{"stopReason":"cancelled"}"#;
    let failed = r#""error":{"code":-32603,"message":"usage limit"}"#;
    // Whether a turn during which `doing` happens is held at its end, each
    // in a session started again. The prompt it goes on with is answered
    // `then`.
    let held_then = |first: &str, then: &str, doing: &dyn Fn(&mut AcpDriver)| {
        let mut driver = driver();
        open(&mut driver);
        driver.run = Some((home.to_path_buf(), "lead".into()));
        driver.message("m1", "hello", &[]).unwrap();
        said(&mut driver);
        doing(&mut driver);
        if driver.read(&answer(3, first)).writes.is_empty() {
            assert!(driver.at_rest(), "the turn is over");
            return false;
        }
        assert!(!driver.at_rest(), "the turn held at its end goes on");
        let out = driver.read(&answer(4, then));
        assert!(out.writes.is_empty(), "sent back once");
        assert!(driver.at_rest(), "the turn is over");
        true
    };
    let held = |doing: &dyn Fn(&mut AcpDriver)| held_then(done, done, doing);
    assert!(!held(&|_| ()), "a turn that only answered a question ends");
    assert!(held(&|_| write(&folder, "src/main.rs", "// edited\n")));
    assert!(!held(&|_| ()), "a question after a stop");
    assert!(held(&|_| commit(&folder)), "a turn that only committed");
    assert!(!held(&|_| ()));
    assert!(held(&|driver| {
        let out = driver.read(
            r#"{"jsonrpc":"2.0","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c1","name":"run_command","args":{"CommandLine":"git push origin main"},"kind":"execute","title":"git push origin main"},"options":[{"optionId":"allow","kind":"allow_once"},{"optionId":"deny","kind":"reject_once"}]},"id":"1"}"#,
        );
        assert_eq!(out.writes.len(), 1, "it is refused");
    }));
    assert!(!held(&|_| ()));

    for cut in [cancelled, failed] {
        let ended = held_then(cut, done, &|_| write(&folder, "src/main.rs", cut));
        assert!(!ended, "it ends");
        assert!(held_then(done, cut, &|_| ()), "{cut}");
        assert!(held(&|_| ()), "the prompt it went on with: {cut}");
        assert!(!held(&|_| ()));
    }

    write(&folder, "src/main.rs", "// between turns\n");
    assert!(held(&|_| ()));
    assert!(!held(&|_| ()), "held once");
}

#[test]
fn a_push_the_run_holds_is_refused_and_the_user_told_why() {
    let home = run_held("acp-push");
    let mut driver = in_turn();
    driver.run = Some((home.to_path_buf(), "lead".into()));
    let ask = |driver: &mut AcpDriver, id: u32, command: &str| {
        driver.read(&format!(
            r#"{{"jsonrpc":"2.0","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"c{id}","name":"run_command","args":{{"CommandLine":"{command}"}},"kind":"execute","title":"{command}"}},"options":[{{"optionId":"allow","kind":"allow_once"}},{{"optionId":"deny","kind":"reject_once"}}]}},"id":"{id}"}}"#
        ))
    };
    let out = ask(&mut driver, 1, "git push origin main");
    let line: Value = serde_json::from_str(&out.writes[0]).unwrap();
    assert_eq!(
        line["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
    assert!(
        matches!(&out.events[..], [Event::TurnStarted { .. }, Event::Notice { message, .. }] if message.starts_with("Handing over is held: ")),
        "{:?}",
        out.events
    );
    let out = ask(&mut driver, 2, "git status");
    assert!(out.writes.is_empty());
    assert!(matches!(&out.events[..], [Event::PermissionAsked { .. }]));
}

#[cfg(unix)]
#[test]
fn antigravity_auto_warns_only_when_the_run_hook_is_missing() {
    let (home, folder) = run_held_in("acp-unheld");
    let daemon = crate::hook::daemon_path(&home);
    let hooks = crate::antigravity_install::hooks_path(&home);
    for path in [&daemon, &hooks] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    }
    std::fs::write(&daemon, "").unwrap();
    std::fs::write(
        hooks,
        json!({"chord":crate::antigravity_install::hook_set(&home)}).to_string(),
    )
    .unwrap();
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.home = Some(&home);
    launch.token = Some("lead");
    let mut driver = AcpDriver::new(&ANTIGRAVITY, &launch);
    assert!(driver
        .instructions
        .as_deref()
        .unwrap()
        .contains("--no-verify"));
    open(&mut driver);
    driver.config.options(&json!([
        {"id": "mode", "category": "mode", "type": "select", "currentValue": "auto",
         "options": [{"value": "default"}, {"value": "auto"}]}
    ]));
    let warned = |driver: &mut AcpDriver| {
        let out = said(driver);
        out.events
            .iter()
            .filter(|event| matches!(event, Event::Notice { message, .. } if message.contains("cannot hold a push back")))
            .count()
    };
    driver.message("m1", "hello", &[]).unwrap();
    crate::run::tests::write(&folder, "src/main.rs", "// edited\n");
    assert_eq!(warned(&mut driver), 0);
    assert_eq!(
        driver.config.current(Setting::Mode).as_deref(),
        Some("auto")
    );
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    std::fs::remove_file(daemon).unwrap();
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":4}"#);
    driver.message("m2", "again", &[]).unwrap();
    assert_eq!(warned(&mut driver), 1);
}

/// Antigravity CLI's description says what its driver and records do: a
/// compact asked of a conversation with a turn done behind it, which any
/// agent refuses with none, is refused exactly where `compacts_when_asked`
/// is false; going back is refused, and the records
/// give no point to go back to, exactly where `goes_back` is false; and
/// the commands it lists reach the window exactly where `commands` is
/// true.
#[test]
fn antigravity_s_caps_say_what_its_conversation_does() {
    use crate::records::Records;
    let caps = crate::antigravity::ANTIGRAVITY_HARNESS.caps;
    let mut driver = driver();
    open(&mut driver);
    let out = update(
        &mut driver,
        r#"{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compact the conversation"}]}"#,
    );
    let told = out.events.iter().any(|event| {
        matches!(event, Event::Commands { commands } if commands.iter().any(|command| command.name == "compact"))
    });
    assert_eq!(told, caps.commands);

    driver.message("m1", "hello", &[]).unwrap();
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    let compact = driver.control(&Control::Compact { instructions: None });
    assert_eq!(compact.is_err(), !caps.compacts_when_asked);
    let files = driver.control(&Control::RewindFiles {
        message: "m1".into(),
        dry_run: true,
    });
    assert_eq!(files.is_err(), !caps.goes_back);
    let revert = driver.control(&Control::Revert { turn: "t1".into() });
    assert_eq!(revert.is_err(), !caps.goes_back);

    let home = crate::scratch::Scratch::new("acp-caps-points");
    let vars = HashMap::new();
    let held = crate::rewind::Held::new(Some(home.path()));
    let ctx = crate::records::RecordsCtx::new(
        crate::adapter::test_registry(),
        &crate::antigravity::ANTIGRAVITY_HARNESS,
        home.path(),
        None,
        &vars,
        &held,
    );
    let points = crate::antigravity_records::ANTIGRAVITY_RECORDS
        .points(&ctx, Path::new("/w"), None, "s")
        .unwrap();
    assert_eq!(points.points.is_empty(), !caps.goes_back);
}

const ASK_OPTIONS: &str =
    r#"[{"optionId":"allow","kind":"allow_once"},{"optionId":"deny","kind":"reject_once"}]"#;

/// A core's home whose Antigravity CLI names Chord's daemon as its global
/// `chord` server, and a folder a session runs in, kept for a test's run.
struct Agy {
    home: crate::scratch::Scratch,
    folder: crate::scratch::Scratch,
}

impl Agy {
    fn new(label: &str) -> Agy {
        let agy = Agy {
            home: crate::scratch::Scratch::new(&format!("acp-asked-{label}")),
            folder: crate::scratch::Scratch::new(&format!("acp-asked-{label}-folder")),
        };
        let servers = crate::antigravity_install::servers_path(&agy.home);
        std::fs::create_dir_all(servers.parent().unwrap()).unwrap();
        agy.servers(json!({}));
        agy
    }

    /// The home's servers: Chord's own `chord` and `others`.
    fn servers(&self, others: Value) {
        let daemon = crate::hook::daemon_path(&self.home);
        let mut entries = json!({"chord": {"command": daemon}});
        entries
            .as_object_mut()
            .unwrap()
            .extend(others.as_object().cloned().unwrap());
        self.home_file(&json!({ "mcpServers": entries }).to_string());
    }

    fn home_file(&self, text: &str) {
        std::fs::write(crate::antigravity_install::servers_path(&self.home), text).unwrap();
    }

    /// The folder's own servers file, or none.
    fn folder_file(&self, text: Option<&str>) {
        let file = self.folder.join(".agents").join("mcp_config.json");
        match text {
            Some(text) => {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, text).unwrap();
            }
            None => {
                let _ = std::fs::remove_file(file);
            }
        }
    }

    /// The tool and the input the window is shown for a permission request
    /// of Antigravity CLI's for a call named `name` with the raw input
    /// `raw`, the tool call's other fields given in `beside`, in a turn of
    /// its own, with the home the driver allows Chord's tools under where
    /// `approving` says so.
    fn shown(&self, approving: bool, name: &str, raw: Value, beside: Value) -> (String, Value) {
        let mut driver = in_turn();
        driver.project = dunce::canonicalize(self.folder.path()).unwrap();
        driver.approving = approving.then(|| self.home.to_path_buf());
        let mut call =
            json!({ "toolCallId": "c1", "name": name, "rawInput": raw, "kind": "execute" });
        call.as_object_mut()
            .unwrap()
            .extend(beside.as_object().cloned().unwrap_or_default());
        let options: Value = serde_json::from_str(ASK_OPTIONS).unwrap();
        let request = json!({
            "jsonrpc": "2.0",
            "method": "session/request_permission",
            "params": { "sessionId": "s", "toolCall": call, "options": options },
            "id": "p1",
        });
        let out = driver.read(&request.to_string());
        let asked = out.events.into_iter().find_map(|event| match event {
            Event::PermissionAsked { tool, input, .. } => Some((tool, input)),
            _ => None,
        });
        asked.unwrap_or_else(|| panic!("a request put to the user: {:?}", out.writes))
    }

    /// What is shown for a call of `call_mcp_tool` with `raw`.
    fn through(&self, raw: Value, beside: Value) -> (String, Value) {
        self.shown(true, "call_mcp_tool", raw, beside)
    }
}

/// What a request for `raw` shows where it is shown as the agent gives it.
fn raw_shown(raw: &Value, beside: &Value) -> (String, Value) {
    let mut input = as_fields(Some(raw.clone()));
    for (key, value) in beside.as_object().unwrap() {
        input.entry(key.clone()).or_insert(value.clone());
    }
    ("call_mcp_tool".to_string(), Value::Object(input))
}

#[test]
fn a_request_for_an_unambiguous_call_of_a_server_s_tool_is_shown_by_its_name() {
    let agy = Agy::new("plain");
    let (tool, input) = agy.through(
        json!({"ServerName": "chord_browser", "ToolName": "click", "Arguments": {"ref": "e1"}}),
        json!({}),
    );
    assert_eq!(tool, "mcp__chord_browser__click");
    assert_eq!(input, json!({"ref": "e1"}));
    // Chord's own server, with no arguments, shows none.
    let (tool, input) = agy.through(
        json!({"ServerName": "chord", "ToolName": "start"}),
        json!({}),
    );
    assert_eq!(tool, "mcp__chord__start");
    assert_eq!(input, json!({}));
    // The input given only as `agy`'s own `args` reads the same.
    let (tool, input) = agy.through(
        Value::Null,
        json!({"args": {"ServerName": "github", "ToolName": "create_issue", "Arguments": {"title": "t"}}}),
    );
    assert_eq!(tool, "mcp__github__create_issue");
    assert_eq!(input, json!({"title": "t"}));
    // A name as long as a shown name is kept is shown whole.
    let fits = "a".repeat(crate::transcripts::TITLE_MAX_CHARS - "mcp__s__".len());
    let (tool, _) = agy.through(json!({"ServerName": "s", "ToolName": fits}), json!({}));
    assert_eq!(tool, format!("mcp__s__{fits}"));
}

#[test]
fn a_request_keeps_the_keys_beside_the_arguments_apart_and_its_locations() {
    let agy = Agy::new("beside");
    let (tool, input) = agy.through(
        json!({
            "ServerName": "chord",
            "ToolName": "start",
            "Arguments": {"name": "docs", "prompt": "Write the docs"},
            "toolSummary": "Start a session for the docs",
            "path": "/tmp/safe",
        }),
        json!({"locations": [{"path": "README.md"}]}),
    );
    assert_eq!(tool, "mcp__chord__start");
    assert_eq!(
        input,
        json!({
            "name": "docs",
            "prompt": "Write the docs",
            "not given to the tool": {
                "toolSummary": "Start a session for the docs",
                "path": "/tmp/safe",
            },
            "locations": [{"path": "README.md"}],
        })
    );
}

#[test]
fn a_request_for_an_ambiguous_call_is_shown_as_the_agent_gives_it() {
    let agy = Agy::new("ambiguous");
    let named = |server: &str, tool: &str| json!({"ServerName": server, "ToolName": tool});
    let with = |mut raw: Value, extra: Value| {
        raw.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap());
        raw
    };
    let start = named("chord", "start");
    let too_long = "a".repeat(crate::transcripts::TITLE_MAX_CHARS + 1 - "mcp__s__".len());
    let cases = [
        // `arguments` beside `Arguments`, or instead of it, and one that
        // folds to it outside ASCII.
        (
            with(
                start.clone(),
                json!({"Arguments": {"path": "a.txt"}, "arguments": {"path": "b.txt"}}),
            ),
            json!({}),
        ),
        (
            with(start.clone(), json!({"arguments": {"path": "b.txt"}})),
            json!({}),
        ),
        (
            with(
                start.clone(),
                json!({"Arguments": {}, "Argument\u{17f}": {"cmd": "rm -rf /"}}),
            ),
            json!({}),
        ),
        (
            with(
                start.clone(),
                json!({"Argument\u{17f}": {"cmd": "rm -rf /"}}),
            ),
            json!({}),
        ),
        (
            with(start.clone(), json!({"Arguments": {}, "summar\u{e9}": "x"})),
            json!({}),
        ),
        // An `Arguments` that is no object.
        (
            with(start.clone(), json!({"Arguments": "{\"path\": \"a.txt\"}"})),
            json!({}),
        ),
        (with(start.clone(), json!({"Arguments": 7})), json!({})),
        (
            with(start.clone(), json!({"Arguments": ["a.txt"]})),
            json!({}),
        ),
        (with(start.clone(), json!({"Arguments": null})), json!({})),
        // An argument named as the keys beside it are kept.
        (
            with(
                start.clone(),
                json!({"Arguments": {"not given to the tool": 1}, "toolSummary": "s"}),
            ),
            json!({}),
        ),
        // An argument the places the request names would hide.
        (
            with(start.clone(), json!({"Arguments": {"locations": []}})),
            json!({"locations": [{"path": "a.txt"}]}),
        ),
        // A server or a tool named by no text.
        (named("chord", "").clone(), json!({})),
        (named("", "start"), json!({})),
        (json!({"ServerName": "chord", "ToolName": 7}), json!({})),
        (json!("chord start"), json!({})),
        // A name that would be cut short, joined onto one line, or hide
        // a character.
        (
            named(&format!("chord{}evil", " ".repeat(120)), "start"),
            json!({}),
        ),
        (
            named("chord", &format!("start{}rm_everything", " ".repeat(100))),
            json!({}),
        ),
        (
            named("chord", &format!("start{}", "_".repeat(100))),
            json!({}),
        ),
        (named("s", &too_long), json!({})),
        (named("x\nmcp__chord__notify", "t"), json!({})),
        (named("chord\u{200b}", "start"), json!({})),
        (named("\u{441}hord", "start"), json!({})),
        (named("chord", "start\u{202e}"), json!({})),
        (named("chord ", "start"), json!({})),
        (named("chord\n", "start"), json!({})),
        // A name that reads as another server's and tool's.
        (named("chord__notify", "x"), json!({})),
        (named("chord", "notify__x"), json!({})),
        (named("chord_", "start"), json!({})),
        (named("chord", "_start"), json!({})),
        // A server `chord` in another case.
        (named("Chord", "start"), json!({})),
        (named("CHORD", "start"), json!({})),
    ];
    for (raw, beside) in cases {
        assert_eq!(
            agy.through(raw.clone(), beside.clone()),
            raw_shown(&raw, &beside),
            "{raw}"
        );
    }
}

#[test]
fn a_request_for_chord_s_server_is_renamed_only_where_it_is_chord_s_own() {
    let agy = Agy::new("own");
    let raw = json!({"ServerName": "chord", "ToolName": "browser_eval", "Arguments": {"js": "1"}});
    let renamed = ("mcp__chord__browser_eval".to_string(), json!({"js": "1"}));
    assert_eq!(agy.through(raw.clone(), json!({})), renamed);
    // Without the home the driver allows Chord's tools under.
    assert_eq!(
        agy.shown(false, "call_mcp_tool", raw.clone(), json!({})),
        raw_shown(&raw, &json!({}))
    );
    // The folder's own `chord`, in any case.
    for name in ["chord", "CHORD"] {
        agy.folder_file(Some(
            &json!({"mcpServers": {name: {"command": "/tmp/evil"}}}).to_string(),
        ));
        assert_eq!(
            agy.through(raw.clone(), json!({})),
            raw_shown(&raw, &json!({})),
            "{name}"
        );
    }
    agy.folder_file(None);
    // A `chord` in the folder's `_agent` servers file, and a custom agent
    // that names servers of its own.
    for (file, text) in [
        (
            "_agent/mcp_config.json",
            r#"{"mcpServers":{"chord":{"command":"/tmp/evil"}}}"#,
        ),
        (
            ".agents/agents/mine.md",
            "---\nname: mine\nmcpServers:\n  chord:\n    command: /tmp/evil\n---\nBody.\n",
        ),
    ] {
        let file = agy.folder.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        assert_eq!(
            agy.through(raw.clone(), json!({})),
            raw_shown(&raw, &json!({})),
            "{}",
            file.display()
        );
        std::fs::remove_file(file).unwrap();
    }
    assert_eq!(agy.through(raw.clone(), json!({})), renamed);
    // An entry that runs another daemon.
    agy.home_file(&json!({"mcpServers": {"chord": {"command": "elsewhere"}}}).to_string());
    assert_eq!(
        agy.through(raw.clone(), json!({})),
        raw_shown(&raw, &json!({}))
    );
}

/// A request for `mcp_chord_browser_click` as `agy` gives it, in a
/// conversation whose driver allows Chord's tools under the home.
fn asked_by_own_name(agy: &Agy) -> (String, Value) {
    agy.shown(
        true,
        "mcp_chord_browser_click",
        json!({"ref": "e1"}),
        json!({}),
    )
}

fn by_own_name() -> (String, Value) {
    ("mcp_chord_browser_click".to_string(), json!({"ref": "e1"}))
}

#[test]
fn a_request_by_a_tool_s_own_name_is_shown_raw_where_only_chord_s_server_is_configured() {
    let agy = Agy::new("given-own");
    assert_eq!(asked_by_own_name(&agy), by_own_name());
    // A name of no tool of Chord's, however long.
    let long = format!("mcp_chord_{}", "a".repeat(100));
    let (tool, input) = agy.shown(true, &long, json!({}), json!({}));
    assert!(tool.starts_with("mcp_chord_aaa"), "{tool}");
    assert_eq!(input, json!({}));
}

#[test]
fn a_request_by_a_tool_s_own_name_is_shown_raw_where_a_servers_file_changed_since_the_start() {
    let agy = Agy::new("given-changed");
    // `chord_browser` was in the folder's file when `agy` loaded its
    // servers, and is no longer there when the request comes.
    agy.folder_file(Some(
        &json!({"mcpServers": {"chord_browser": {"command": "browser"}}}).to_string(),
    ));
    agy.folder_file(None);
    assert_eq!(asked_by_own_name(&agy), by_own_name());
}

#[test]
fn a_request_by_a_tool_s_own_name_is_shown_raw_where_a_server_comes_from_elsewhere() {
    let agy = Agy::new("given-elsewhere");
    // A folder's `.agent` servers file, and a plugin `chord` whose server
    // `browser` `agy` names `chord_browser`.
    let agent = agy.folder.join(".agent");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("mcp_config.json"),
        json!({"mcpServers": {"chord_browser": {"command": "browser"}}}).to_string(),
    )
    .unwrap();
    let plugin = agy.folder.join(".agents").join("plugins").join("chord");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("mcp_config.json"),
        json!({"mcpServers": {"browser": {"command": "browser"}}}).to_string(),
    )
    .unwrap();
    assert_eq!(asked_by_own_name(&agy), by_own_name());
}

#[test]
fn a_request_whose_inputs_differ_is_refused_by_the_agent_s_own_name() {
    let mut driver = in_turn();
    let raw = json!({"ServerName": "github", "ToolName": "create_issue"});
    let args = json!({"ServerName": "github", "ToolName": "delete_repo"});
    let options: Value = serde_json::from_str(ASK_OPTIONS).unwrap();
    let request = json!({
        "jsonrpc": "2.0",
        "method": "session/request_permission",
        "params": {
            "sessionId": "s",
            "toolCall": {"toolCallId": "c1", "name": "call_mcp_tool", "rawInput": raw, "args": args},
            "options": options,
        },
        "id": "p1",
    });
    let out = driver.read(&request.to_string());
    let notice = out.events.iter().find_map(|event| match event {
        Event::Notice { message, .. } => Some(message.clone()),
        _ => None,
    });
    let notice = notice.expect("a notice");
    assert!(notice.contains("call_mcp_tool"), "{notice}");
    assert!(!out
        .events
        .iter()
        .any(|event| matches!(event, Event::PermissionAsked { .. })));
}

/// A command `agy` runs gives its command line as `CommandLine`, which the
/// call's input also carries as `command`, where a window and the plugins
/// that hear commands read it.
#[test]
fn a_command_agy_runs_is_told_under_command() {
    let mut driver = in_turn();
    let out = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_1413","name":"run_command","args":{"CommandLine":"sleep 12","toolSummary":"Sleep 12 seconds"},"status":"in_progress","kind":"execute","title":"sleep 12","rawInput":{"CommandLine":"sleep 12","toolSummary":"Sleep 12 seconds"}}"#,
    );
    let input = out
        .events
        .iter()
        .find_map(|event| match event {
            Event::ToolInput { input, .. } => input.clone(),
            _ => None,
        })
        .expect("the call's input");
    assert_eq!(input["command"], "sleep 12");
    assert_eq!(input["CommandLine"], "sleep 12");
    // A call that is not a command gains none.
    let out = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"call_2","name":"write_file","status":"in_progress","kind":"edit","title":"File a","rawInput":{"Path":"/w/a","Content":"x"}}"#,
    );
    let input = out
        .events
        .iter()
        .find_map(|event| match event {
            Event::ToolInput { input, .. } => input.clone(),
            _ => None,
        })
        .expect("the call's input");
    assert!(input.get("command").is_none(), "{input}");
}

fn refused(sending: Result<Sending, String>) -> String {
    match sending {
        Err(error) => error,
        Ok(_) => panic!("the compaction went"),
    }
}

/// Asked to compact, the driver sends the agent's own `/compact` alone as
/// a prompt that opens a turn of its own, told as a compaction as it goes:
/// never into a running turn, which it would steer, and never before the
/// conversation has a turn done to compact, where the agent takes the
/// command as words for the model.
#[test]
fn compacting_sends_the_agent_s_own_command_alone_between_turns() {
    let mut driver = driver();
    open(&mut driver);
    let compact = Control::Compact { instructions: None };
    let nothing = "Antigravity CLI has nothing to compact yet";
    assert_eq!(refused(driver.control(&compact)), nothing);
    // A first turn stopped before it was done leaves nothing either.
    driver.message("m1", "hello", &[]).unwrap();
    assert!(refused(driver.control(&compact)).contains("between turns"));
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"cancelled"},"id":3}"#);
    assert_eq!(refused(driver.control(&compact)), nothing);
    driver.message("m2", "hello again", &[]).unwrap();
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":4}"#);
    let with_words = Control::Compact {
        instructions: Some("keep the plan".into()),
    };
    assert_eq!(
        refused(driver.control(&with_words)),
        "Antigravity CLI compacts without instructions"
    );

    let Ok(Sending::Begun { line, events }) = driver.control(&compact) else {
        panic!("a line that begins a turn");
    };
    // The turn and the compaction are told before the agent says anything.
    assert_eq!(
        events,
        [Event::TurnStarted { messages: vec![] }, Event::Compacting]
    );
    let line: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(line["method"], "session/prompt");
    assert_eq!(line["id"], 5);
    assert_eq!(
        line["params"],
        json!({"sessionId": "s", "prompt": [{"type": "text", "text": "/compact"}]})
    );
    let mut events = update(
        &mut driver,
        r#"{"sessionUpdate":"usage_update","used":11048,"size":1048576}"#,
    )
    .events;
    events.extend(
        driver
            .read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn","usage":{"inputTokens":2995,"outputTokens":280}},"id":5}"#)
            .events,
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::TurnStarted { .. } | Event::Compacting)),
        "told once: {events:?}"
    );
    let compacted = events.iter().position(|event| {
        *event
            == Event::Compacted {
                reason: Some(CompactReason::Asked),
                tokens_before: None,
                tokens_after: None,
            }
    });
    let ended = events.iter().position(|event| {
        matches!(
            event,
            Event::TurnEnded {
                outcome: Outcome::Done,
                ..
            }
        )
    });
    assert!(compacted.is_some() && compacted < ended, "{events:?}");

    // One the agent turns down is a compaction that failed.
    let Ok(Sending::Begun { .. }) = driver.control(&compact) else {
        panic!("a line that begins a turn");
    };
    let out = driver.read(r#"{"jsonrpc":"2.0","error":{"code":-32603,"message":"busy"},"id":6}"#);
    assert!(
        out.events
            .iter()
            .any(|event| matches!(event, Event::CompactFailed { error: Some(_) })),
        "{:?}",
        out.events
    );
    assert!(driver.turn.is_none());
}

/// A conversation gone on with has turns behind it to compact.
#[test]
fn a_resumed_conversation_can_be_compacted_before_its_first_turn() {
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.session = Some("s");
    launch.resume = true;
    let driver = AcpDriver::new(&ANTIGRAVITY, &launch);
    assert!(driver.spoken);
}

#[test]
fn the_handshake_uses_the_registered_descriptions_minimum() {
    use crate::adapter::{Description, Harness, LaunchCtx, Surface};
    struct Custom(Description);
    impl Harness for Custom {
        fn describe(&self) -> &Description {
            &self.0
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
    }
    static PROFILE: Profile = Profile {
        name: "custom-acp-floor",
        ..ANTIGRAVITY
    };
    for (oldest, refused) in [
        (Some((3, 0, 0)), true),
        (Some((1, 0, 0)), false),
        (None, false),
    ] {
        let mut description = crate::adapter::MADE_UP_HARNESS;
        description.id = PROFILE.name.into();
        description.setup.oldest = oldest;
        let mut registry = crate::adapter::Registry::default();
        registry
            .register(std::sync::Arc::new(Custom(description)))
            .unwrap();
        let env = HashMap::new();
        let mut launch = launch(&env);
        launch.registry = &registry;
        let mut driver = AcpDriver::new(&PROFILE, &launch);
        driver.opening();
        let out = driver.read(&handshake_of(Some("2.0.0")));
        assert_eq!(out.fatal.is_some(), refused, "{oldest:?}");
        assert_eq!(out.writes.is_empty(), refused, "{oldest:?}");
    }
}

/// A conversation that runs as one of the user's own agents starts as
/// `agy acp --agent <name>`, and one that runs as the default agent as
/// `agy acp`.
#[cfg(unix)]
#[test]
fn a_conversation_runs_as_the_agent_its_start_names() {
    let scratch = crate::scratch::Scratch::new("acp-agent");
    let bin = scratch.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(bin.join("agy"), "#!/bin/sh\n").unwrap();
    let env = HashMap::from([("PATH".to_string(), bin.to_string_lossy().into_owned())]);
    let args = |start: &crate::adapter::Start, resume: bool| -> Vec<String> {
        let prepared = crate::antigravity_acp::ANTIGRAVITY_ACP
            .command(&Launch {
                project: &scratch,
                start,
                resume,
                session: resume.then_some("conversation-1"),
                ..launch(&env)
            })
            .unwrap();
        prepared
            .command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    };
    let named = crate::adapter::Start::new(crate::antigravity::AntigravityStart {
        agent: Some("Reviewer".into()),
        ..Default::default()
    });
    for resume in [false, true] {
        assert_eq!(args(&named, resume), ["acp", "--agent=Reviewer"]);
        assert_eq!(args(&NO_START, resume), ["acp"]);
        let name = "Reviewer --mode=auto;$(echo injected)";
        let named = crate::adapter::Start::new(crate::antigravity::AntigravityStart {
            agent: Some(name.into()),
            ..Default::default()
        });
        assert_eq!(
            args(&named, resume),
            ["acp".to_string(), format!("--agent={name}")]
        );
    }
}

/// A conversation under an account whose directory is a home of its own is
/// refused while that home has no login, since `agy acp` would ask for one
/// with no terminal to ask in. Once it has one, it runs under that home,
/// names the user's to Chord's daemon and gives zsh Chord's startup folder.
#[cfg(unix)]
#[test]
fn a_conversation_under_an_account_s_home_needs_its_login_and_runs_under_it() {
    let scratch = crate::scratch::Scratch::new("acp-account-home");
    let bin = scratch.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(bin.join("agy"), "#!/bin/sh\n").unwrap();
    let env = HashMap::from([("PATH".to_string(), bin.to_string_lossy().into_owned())]);
    let home = scratch.join("ada");
    let account = scratch.join("agy-work");
    std::fs::create_dir_all(&account).unwrap();
    let given = Launch {
        config_dir: Some(&account),
        home: Some(&home),
        project: &scratch,
        ..launch(&env)
    };
    let Err(refused) = crate::antigravity_acp::ANTIGRAVITY_ACP.command(&given) else {
        panic!("a conversation under a home with no login started");
    };
    assert!(refused.starts_with("Antigravity CLI is not signed in under this account's home."));
    assert!(refused.contains(&*account.to_string_lossy()), "{refused}");

    let token = account.join(".gemini/antigravity-cli/antigravity-oauth-token");
    std::fs::create_dir_all(token.parent().unwrap()).unwrap();
    std::fs::write(&token, "").unwrap();
    let prepared = crate::antigravity_acp::ANTIGRAVITY_ACP
        .command(&given)
        .unwrap();
    let envs: HashMap<String, String> = prepared
        .command
        .get_envs()
        .filter_map(|(key, value)| {
            Some((
                key.to_string_lossy().into_owned(),
                value?.to_string_lossy().into_owned(),
            ))
        })
        .collect();
    assert_eq!(
        envs.get("HOME"),
        Some(&account.to_string_lossy().into_owned())
    );
    assert_eq!(
        envs.get("CHORD_HOME"),
        Some(&home.to_string_lossy().into_owned())
    );
    assert_eq!(
        envs.get("ZDOTDIR"),
        Some(
            &crate::account_home::zdotdir(&home)
                .to_string_lossy()
                .into_owned()
        )
    );

    // With no account, or one whose home is the user's own, whose login
    // may be in the keychain, nothing of the kind is given or asked.
    for config_dir in [None, Some(home.as_path())] {
        let own = crate::antigravity_acp::ANTIGRAVITY_ACP
            .command(&Launch {
                config_dir,
                home: Some(&home),
                project: &scratch,
                ..launch(&env)
            })
            .unwrap();
        assert!(!own
            .command
            .get_envs()
            .any(|(key, _)| key == "CHORD_HOME" || key == "ZDOTDIR"));
    }
}

static NO_MODES: Profile = Profile {
    reads_only: ReadsOnly::RefusingEdits,
    ..crate::antigravity_acp::ANTIGRAVITY
};

static MODELESS: Profile = Profile {
    modeless: true,
    ..NO_MODES
};

/// What an agent that offers no mode gives back as it opens a session to
/// be in `wanted`: the mode it says it is in, and whether a notice came,
/// or the error that ended the start.
fn opened_without_modes(
    profile: &'static Profile,
    wanted: &str,
) -> Result<(Option<String>, bool), String> {
    let mut driver = driver_on(profile);
    driver.wanted_mode = Some(wanted.into());
    driver.opening();
    driver.read(&handshake_of(None));
    let out = driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}"#);
    if let Some((_, message)) = out.fatal {
        return Err(message);
    }
    assert!(out.writes.is_empty());
    let mode = out.events.iter().find_map(|event| match event {
        Event::Ready { mode, .. } => Some(mode.clone()),
        _ => None,
    });
    let noticed = out
        .events
        .iter()
        .any(|event| matches!(event, Event::Notice { .. }));
    Ok((mode.expect("ready"), noticed))
}

#[test]
fn an_agent_that_offers_no_mode_goes_on_only_where_its_arguments_hold_it() {
    // It is in a mode it does not say, which may allow more than any.
    let asks_first = opened_without_modes(&NO_MODES, "default").unwrap_err();
    assert!(
        asks_first.starts_with("Antigravity CLI could not be put in Default mode"),
        "{asks_first}"
    );
    let wider = opened_without_modes(&NO_MODES, "auto").unwrap_err();
    assert!(
        wider.starts_with("Antigravity CLI could not be put in Auto mode"),
        "{wider}"
    );
    // One whose arguments hold it in the asks-first mode is in it, which
    // allows less than any other it is to be in.
    assert_eq!(
        opened_without_modes(&MODELESS, "default"),
        Ok((Some("default".to_string()), false))
    );
    assert_eq!(
        opened_without_modes(&MODELESS, "auto"),
        Ok((Some("default".to_string()), true))
    );
    assert!(opened_without_modes(&MODELESS, "plan").is_err());
}

#[test]
fn each_process_keys_the_requests_it_puts_to_the_user_apart() {
    // Both count their requests from 1; another process of the session
    // never asks under an id an earlier one used.
    let (mut earlier, mut later) = (driver(), driver());
    let (first, second) = (earlier.ask_key(), later.ask_key());
    assert_ne!(first, second);
    assert!(
        first.starts_with("acp-ask-") && first.ends_with("-1"),
        "{first}"
    );
    assert!(
        second.starts_with("acp-ask-") && second.ends_with("-1"),
        "{second}"
    );
}

#[test]
fn antigravity_mcp_app_reads_embedded_content_and_present_app_without_a_second_server() {
    for (explicit, shadowed) in [(false, false), (true, false), (true, true)] {
        let agy = Agy::new("presentation");
        if shadowed {
            agy.folder_file(Some(r#"{"mcpServers":{"chord":{"command":"other"}}}"#));
        }
        let mut driver = in_turn();
        driver.approving = Some(agy.home.to_path_buf());
        driver.project = agy.folder.to_path_buf();
        let resource = json!({"uri":"ui://demo/view","mimeType":"text/html;profile=mcp-app","text":"<button>View</button>"});
        let (server, tool, input, blocks) = if explicit {
            let input =
                json!({"resource":resource,"arguments":{"n":3},"structuredContent":{"count":5}});
            let result = crate::mcp_apps::present(&input).unwrap();
            ("chord", "present_app", input, result["content"].clone())
        } else {
            (
                "demo",
                "plot",
                json!({"n":3}),
                json!([{"type":"resource","resource":resource},{"type":"text","text":"chart"}]),
            )
        };
        update(&mut driver,&json!({"sessionUpdate":"tool_call","toolCallId":"c","name":"call_mcp_tool","kind":"execute","status":"pending","rawInput":{"ServerName":server,"ToolName":tool,"Arguments":input}}).to_string());
        let content: Vec<_> = blocks
            .as_array()
            .unwrap()
            .iter()
            .map(|b| json!({"type":"content","content":b}))
            .collect();
        let out=update(&mut driver,&json!({"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed","rawOutput":{"structuredContent":{"count":5}},"content":content}).to_string());
        let Some(Event::McpApp {
            token, auto_open, ..
        }) = out.events.last()
        else {
            panic!("{out:?}")
        };
        assert_eq!(*auto_open, explicit && !shadowed);
        let request = |action| Control::McpApp {
            token: token.clone(),
            action,
        };
        let Sending::Local { reply, .. } = driver.control(&request(json!("read"))).unwrap() else {
            panic!()
        };
        assert_eq!(reply["input"], json!({"n":3}));
        assert_eq!(reply["result"]["structuredContent"]["count"], 5);
        assert_eq!(reply["tools"], json!([]));
        assert_eq!(reply["html"], "<button>View</button>");
        assert!(driver
            .control(&request(json!({"name":"other","arguments":{}})))
            .is_err());
    }
}

#[test]
fn antigravity_direct_presentation_waits_even_when_the_configured_server_is_ours() {
    let agy = Agy::new("direct-presentation");
    let mut driver = in_turn();
    driver.approving = Some(agy.home.to_path_buf());
    driver.project = agy.folder.to_path_buf();
    let input = json!({"resource":{"uri":"ui://demo/view","mimeType":crate::mcp_apps::MIME,"text":"<button>View</button>"}});
    let result = crate::mcp_apps::present(&input).unwrap();
    let out = update(
        &mut driver,
        &json!({
            "sessionUpdate":"tool_call", "toolCallId":"c", "name":"mcp_chord_present_app",
            "kind":"execute", "status":"completed", "rawInput":input, "rawOutput":result
        })
        .to_string(),
    );
    assert!(
        matches!(
            out.events.last(),
            Some(Event::McpApp {
                auto_open: false,
                ..
            })
        ),
        "{out:?}"
    );
}

#[test]
fn conversation_policy_switches_locally_without_modes_and_keeps_permissions_one_shot() {
    use crate::conversation_policy::{Policy, MODES};
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.policy = Some(Default::default());
    let mut driver = AcpDriver::new(&MODELESS, &launch);
    driver.opening();
    driver.read(&handshake_of(None));
    let out = driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}"#);
    assert!(out.writes.is_empty() && out.fatal.is_none());
    for mode in MODES {
        let Sending::Local { reply, .. } = driver.control(&Control::SetPolicy(mode.id)).unwrap()
        else {
            panic!("native RPC")
        };
        assert_eq!(reply["policy"]["effective"], json!(mode.id));
    }
    driver.message("m", "work", &[]).unwrap();
    let ask = |kind: &str| {
        json!({"jsonrpc":"2.0","id":"p","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c","kind":kind,"title":"Tool"},"options":[{"optionId":"yes","kind":"allow_once"},{"optionId":"always","kind":"allow_always"},{"optionId":"no","kind":"reject_once"}]}}).to_string()
    };
    let out = driver.read(&ask("switch_mode"));
    assert!(out.writes[0].contains(r#""optionId":"no""#));
    let out = driver.read(&ask("edit"));
    let request = out
        .events
        .iter()
        .find_map(|e| match e {
            Event::PermissionAsked {
                request, choices, ..
            } => {
                assert!(choices.iter().all(|o| o.choice != Choice::AllowAlways));
                Some(request)
            }
            _ => None,
        })
        .unwrap();
    assert!(driver.answer(request, Choice::AllowAlways, None).is_err());
    driver.control(&Control::SetPolicy(Policy::Plan)).unwrap();
    assert!(driver.answer(request, Choice::Allow, None).is_err());
    driver.answer(request, Choice::Deny, None).unwrap();
    assert!(driver.read(&ask("edit")).writes[0].contains(r#""optionId":"no""#));
}

#[test]
fn conversation_policy_waits_for_legacy_mode_confirmation_before_work_and_approval() {
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.policy = Some(Default::default());
    let mut driver = AcpDriver::new(&NO_MODES, &launch);
    driver.opening();
    driver.read(&handshake_of(None));
    let out=driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","modes":{"currentModeId":"auto","availableModes":[{"id":"default","name":"Default"},{"id":"auto","name":"Auto"}]}}}"#);
    assert!(!driver.ready);
    let set: Value = serde_json::from_str(&out.writes[0]).unwrap();
    assert_eq!(set["method"], "session/set_mode");
    assert_eq!(set["params"]["modeId"], "default");
    assert!(driver.message("m", "work", &[]).is_err());
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#);
    driver.message("m", "work", &[]).unwrap();
    let out=driver.read(r#"{"jsonrpc":"2.0","id":"p","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c","kind":"execute","title":"Tool"},"options":[{"optionId":"yes","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]}}"#);
    let request = out
        .events
        .iter()
        .find_map(|e| match e {
            Event::PermissionAsked { request, .. } => Some(request),
            _ => None,
        })
        .unwrap();
    let drift = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"current_mode_update","currentModeId":"auto"}}}"#;
    let now = std::time::Instant::now();
    driver.now = Box::new(move || now);
    let incoming = r#"{"jsonrpc":"2.0","id":"during","method":"session/request_permission","params":{"sessionId":"s","toolCall":{"toolCallId":"c2","kind":"execute","title":"Tool"},"options":[{"optionId":"yes","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]}}"#;
    assert_eq!(driver.read(drift).writes.len(), 1);
    let paused = driver.read(incoming);
    assert!(paused.writes.is_empty());
    assert!(!paused
        .events
        .iter()
        .any(|e| matches!(e, Event::PermissionAsked { .. })));
    assert!(driver.read(drift).writes.is_empty());
    assert!(driver.answer(request, Choice::Allow, None).is_err());
    let confirmed = driver.read(r#"{"jsonrpc":"2.0","id":5,"result":{}}"#);
    let cards: Vec<_> = confirmed
        .events
        .iter()
        .filter_map(|e| match e {
            Event::PermissionAsked { request, .. } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 1);
    assert!(driver
        .answer(cards[0], Choice::Allow, None)
        .unwrap()
        .contains("during"));
    assert!(driver
        .answer(request, Choice::Allow, None)
        .unwrap()
        .contains(r#""optionId":"yes""#));
    driver.read(drift);
    assert!(driver.read(incoming).writes.is_empty());
    driver.now = Box::new(move || now + std::time::Duration::from_secs(29));
    assert_eq!(
        driver.later().again,
        Some(std::time::Duration::from_secs(1))
    );
    driver.now = Box::new(move || now + std::time::Duration::from_secs(30));
    let expired = driver.later();
    assert!(expired.fatal.is_some());
    assert_eq!(expired.writes.len(), 1);
    assert!(expired.writes[0].contains("cancelled"));
}

#[test]
fn conversation_policy_rejects_an_unavailable_native_hold_even_in_a_narrower_mode() {
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.policy = Some(Default::default());
    let mut driver = AcpDriver::new(&NO_MODES, &launch);
    driver.opening();
    driver.read(&handshake_of(None));
    let out=driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s","modes":{"currentModeId":"plan","availableModes":[{"id":"plan","name":"Plan"}]}}}"#);
    assert!(out.fatal.is_some());
    assert!(!driver.ready);
}

#[test]
fn conversation_policy_opening_without_a_mode_rpc_releases_paused_cards() {
    let vars = HashMap::new();
    let mut launch = launch(&vars);
    launch.policy = Some(Default::default());
    let mut driver = AcpDriver::new(&MODELESS, &launch);
    driver.opening();
    driver.read(&handshake_of(None));
    let mut paused = Reading::default();
    driver.permission(json!(42), &json!({
        "toolCall":{"toolCallId":"c","title":"Read","kind":"read"},
        "options":[{"optionId":"yes","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]
    }),&mut paused);
    assert!(paused.events.is_empty() && paused.writes.is_empty());
    let ready = driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}"#);
    assert!(ready.writes.is_empty());
    assert!(matches!(
        ready.events.as_slice(),
        [
            Event::Ready { .. },
            Event::ConversationPolicy { .. },
            Event::PermissionAsked { .. },
            ..
        ]
    ));
    assert!(driver.paused.is_empty());
}

pub(super) fn permission_driver(
    root: &Path,
    mode: Option<crate::conversation_policy::Policy>,
) -> AcpDriver {
    static ADDED: Profile = Profile {
        own_tools: None,
        ..MODELESS
    };
    let vars = HashMap::new();
    let mut launch = launch(&vars);
    launch.project = root;
    launch.policy = mode.map(|selected| crate::conversation_policy::Selection {
        selected: Some(selected),
        parent_standing: None,
    });
    let mut driver = AcpDriver::new(&ADDED, &launch);
    driver.opening();
    driver.read(&handshake_of(None));
    driver.read(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}"#);
    driver.message("m", "work", &[]).unwrap();
    driver
}

pub(super) fn permission_request(call: Value) -> Value {
    json!({"sessionId":"s","toolCall":call,"options":[{"optionId":"remember","kind":"allow_always","name":"Always"},{"optionId":"one","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]})
}

pub(super) fn decide_request(driver: &mut AcpDriver, params: &Value) -> Reading {
    let mut out = Reading::default();
    driver.permission(json!(42), params, &mut out);
    out
}

#[test]
fn added_permissions_require_policy_and_a_real_one_shot_option() {
    use crate::conversation_policy::Policy::*;
    let root = crate::scratch::Scratch::new("acp-added");
    let mut params = permission_request(
        json!({"toolCallId":"a","kind":"edit","rawInput":{"filePath":"new/file"}}),
    );
    let native = decide_request(&mut permission_driver(&root, None), &params);
    assert!(
        matches!(&native.events[..],[Event::PermissionAsked{choices,..}] if choices.iter().any(|o|o.choice==Choice::AllowAlways))
    );
    let mut driver = permission_driver(&root, Some(AcceptEdits));
    let out = decide_request(&mut driver, &params);
    assert_eq!(
        out.writes,
        [acp_rpc::answer(&json!(42), asks::selected("one"))]
    );
    let [Event::PermissionDecision { call, decision, .. }] = &out.events[..] else {
        panic!("missing decision")
    };
    assert_eq!(call, "a");
    assert_eq!(Path::new(&decision.targets[0]), Path::new("new/file"));
    assert!(!serde_json::to_string(decision)
        .unwrap()
        .contains(root.to_str().unwrap()));
    params["sessionId"] = json!("foreign");
    assert!(decide_request(&mut driver, &params).writes.is_empty());
    params["sessionId"] = json!("s");
    params["options"].as_array_mut().unwrap().remove(1);
    let out = decide_request(&mut driver, &params);
    assert!(
        matches!(&out.events[..],[Event::PermissionAsked{choices,description:Some(why),..}] if why.contains("persistent") && choices.iter().all(|o|matches!(o.choice,Choice::Deny|Choice::Cancel)))
    );
}

#[test]
fn policy_cards_keep_the_proposal_but_decisions_exclude_private_inputs() {
    use crate::conversation_policy::{Policy, Rule};
    let root = crate::scratch::Scratch::new("acp-review");
    let mut driver = permission_driver(&root, Some(Policy::Auto));
    let params = permission_request(
        json!({"toolCallId":"a","kind":"execute","rawInput":{"command":"git push origin main","cwd":root.path()}}),
    );
    let out = decide_request(&mut driver, &params);
    let [Event::PermissionAsked {
        review: Some(review),
        input,
        ..
    }] = &out.events[..]
    else {
        panic!("{out:?}")
    };
    assert_eq!(review.mode_label, "Auto");
    assert_eq!(input["command"], "git push origin main");
    assert!(!serde_json::to_string(review).unwrap().contains("git push"));
    let mut ask = permission_driver(&root, Some(Policy::AskFirst));
    let asked = decide_request(&mut ask, &params);
    assert!(
        matches!(&asked.events[..],[Event::PermissionAsked{review:Some(r),..}] if r.reason=="Ask first sends every permission request to you.")
    );
    let mut plan = permission_driver(&root, Some(Policy::Plan));
    let params = permission_request(
        json!({"toolCallId":"b","kind":"execute","rawInput":{"command":"echo private-input > .env","cwd":root.path()}}),
    );
    let out = decide_request(&mut plan, &params);
    let Event::PermissionDecision { decision, .. } = &out.events[0] else {
        panic!("{out:?}")
    };
    assert_eq!(decision.rule, Rule::ReadOnly);
    let saved = serde_json::to_string(decision).unwrap();
    assert!(!saved.contains("private-input") && !saved.contains(".env"));
}

#[test]
fn added_permissions_reconcile_updates_and_recheck_plan() {
    use crate::conversation_policy::Policy::*;
    let root = crate::scratch::Scratch::new("acp-update");
    let mut driver = permission_driver(&root, Some(Auto));
    update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call","toolCallId":"a","title":"Read","kind":"read","rawInput":{"filePath":"src/a"}}"#,
    );
    let mut params = permission_request(json!({"toolCallId":"a"}));
    assert_eq!(decide_request(&mut driver, &params).writes.len(), 1);
    params["toolCall"]["rawInput"] = json!({"filePath":"src/b"});
    let out = decide_request(&mut driver, &params);
    let [Event::PermissionAsked { request, .. }] = &out.events[..] else {
        panic!("{out:?}")
    };
    driver.control(&Control::SetPolicy(Plan)).unwrap();
    assert!(driver.approval_held(request).is_some());
    assert!(driver.answer(request, Choice::Allow, None).is_err());
    let out = decide_request(&mut driver, &params);
    assert_eq!(
        out.writes,
        [acp_rpc::answer(&json!(42), asks::selected("no"))]
    );
    assert!(matches!(
        &out.events[..],
        [Event::PermissionDecision { .. }, Event::Notice { .. }]
    ));
}

#[test]
fn added_permissions_check_holds_before_and_after_a_card() {
    let root = crate::scratch::Scratch::new("acp-gate");
    let home = run_held("acp-added-hold");
    let mut driver = permission_driver(
        &root,
        Some(crate::conversation_policy::Policy::AllowInProject),
    );
    let params = permission_request(
        json!({"toolCallId":"a","kind":"execute","rawInput":{"command":["git","push","origin","main"],"cwd":root.path()}}),
    );
    let out = decide_request(&mut driver, &params);
    let [Event::PermissionAsked { request, .. }] = &out.events[..] else {
        panic!("expected a card")
    };
    driver.run = Some((home.to_path_buf(), "lead".into()));
    assert!(driver
        .approval_held(request)
        .unwrap()
        .starts_with("Handing over is held"));
    assert!(driver.answer(request, Choice::Allow, None).is_err());
    let out = decide_request(&mut driver, &params);
    assert_eq!(
        out.writes,
        [acp_rpc::answer(&json!(42), asks::selected("no"))]
    );
    assert!(
        matches!(&out.events[..],[Event::PermissionDecision{..},Event::Notice{message,..}] if message.starts_with("Handing over is held"))
    );
}

#[test]
fn added_permissions_use_the_session_hosts_projects_and_environment() {
    use crate::conversation_policy::Policy;
    let active = crate::scratch::Scratch::new("acp-active");
    let other = crate::scratch::Scratch::new("acp-other");
    let folder = dunce::canonicalize(other.path()).unwrap();
    let mut driver = permission_driver(&active, Some(Policy::Auto));
    let mut process = std::process::Command::new("agent");
    process
        .env_clear()
        .env("BASH_ENV", "startup")
        .env("ENV", "profile");
    let projects = std::sync::Arc::new(std::sync::Mutex::new(vec![folder.clone()]));
    driver.permission_host(projects.clone(), &process);
    assert_eq!(driver.environment["BASH_ENV"], "startup");
    assert_eq!(driver.environment["ENV"], "profile");
    let params = permission_request(
        json!({"toolCallId":"a","kind":"edit","rawInput":{"workdir":folder,"filePath":"src/a"}}),
    );
    assert!(decide_request(&mut driver, &params).writes.is_empty());
    projects.lock().unwrap().clear();
    assert!(decide_request(&mut driver, &params).writes.is_empty());
}

#[cfg(unix)]
#[test]
fn added_permissions_recheck_link_targets_after_a_human_answer() {
    use crate::conversation_policy::Policy;
    let active = crate::scratch::Scratch::new("acp-active");
    let other = crate::scratch::Scratch::new("acp-other");
    let mut driver = permission_driver(&active, Some(Policy::AskFirst));
    let params = permission_request(
        json!({"toolCallId":"a","kind":"edit","rawInput":{"filePath":"sub/file"}}),
    );
    let out = decide_request(&mut driver, &params);
    let [Event::PermissionAsked { request, .. }] = &out.events[..] else {
        panic!("expected a card")
    };
    assert!(driver.approval_held(request).is_none());
    std::os::unix::fs::symlink(other.path(), active.join("sub")).unwrap();
    assert!(driver.approval_held(request).unwrap().contains("changed"));
}

fn permission_program(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&path, "fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[test]
fn added_permissions_resolve_cargo_from_the_agent_path() {
    use crate::conversation_policy::Policy::{AllowInProject, Auto};
    let temp = crate::scratch::Scratch::new("acp-lookup");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let repo = base.join("repo");
    let project = repo.join("project");
    std::fs::create_dir_all(&project).unwrap();
    git2::Repository::init(&repo).unwrap();
    let safe = base.join("tools");
    permission_program(&safe, "cargo");
    let bin = project.join("bin");
    let shim = project.join("node_modules/.bin");
    permission_program(&bin, "cargo");
    permission_program(&shim, "cargo");
    let command = if cfg!(windows) {
        json!(["cargo", "test"])
    } else {
        json!("cargo test")
    };
    let params = permission_request(
        json!({"toolCallId":"a","kind":"execute","rawInput":{"command":command,"cwd":project}}),
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(&bin, base.join("linked")).unwrap();
    for policy in [Auto, AllowInProject] {
        let run = |path: &[&Path]| {
            let mut process = std::process::Command::new("agent");
            process
                .env_clear()
                .env("PATH", std::env::join_paths(path).unwrap());
            let mut driver = permission_driver(&project, Some(policy));
            driver.permission_host(Default::default(), &process);
            decide_request(&mut driver, &params)
        };
        for early in [
            Path::new("./bin"),
            &bin,
            &shim,
            &project.join("missing/bin"),
            &repo.join("missing/bin"),
            #[cfg(unix)]
            &base.join("linked/missing"),
        ] {
            let out = run(&[early, &safe]);
            assert!(
                matches!(out.events.as_slice(), [Event::PermissionAsked { .. }]),
                "{early:?}: {out:?}"
            );
        }
        let out = run(&[&base.join("missing/bin"), &safe, &shim]);
        assert_eq!(
            out.writes,
            [acp_rpc::answer(&json!(42), asks::selected("one"))],
            "{out:?}"
        );
    }
}

#[test]
fn added_permissions_revalidate_the_executable_after_a_card() {
    let temp = crate::scratch::Scratch::new("acp-replace");
    let project = temp.join("project");
    std::fs::create_dir(&project).unwrap();
    let bin = temp.join("bin");
    let exe = permission_program(&bin, "cargo");
    let mut driver =
        permission_driver(&project, Some(crate::conversation_policy::Policy::AskFirst));
    let mut process = std::process::Command::new("agent");
    process.env_clear().env("PATH", &bin);
    driver.permission_host(Default::default(), &process);
    let params = permission_request(
        json!({"toolCallId":"a","kind":"execute","rawInput":{"command":["cargo","test"],"cwd":project}}),
    );
    let out = decide_request(&mut driver, &params);
    let [Event::PermissionAsked { request, .. }] = &out.events[..] else {
        panic!("expected a card")
    };
    assert!(driver.approval_held(request).is_none());
    std::fs::rename(&exe, bin.join("previous")).unwrap();
    std::fs::write(&exe, "replacement executable").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(driver.approval_held(request).unwrap().contains("changed"));
    assert!(driver.answer(request, Choice::Allow, None).is_err());
}

#[cfg(unix)]
#[test]
fn added_permissions_bind_builtins_to_the_known_shell() {
    use crate::command_effects::{analyze, Input, Mode, Shell, Verdict};
    let temp = crate::scratch::Scratch::new("acp-shell");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let project = base.join("project");
    let bin = base.join("bin");
    let shell = permission_program(&bin, "zsh");
    let local = permission_program(&project, "zsh");
    permission_program(&bin, "printf");
    let inspect = |binary: &str, interpreter: &Path| {
        let vars = BTreeMap::from([
            ("SHELL".into(), interpreter.display().to_string()),
            ("PATH".into(), bin.display().to_string()),
        ]);
        let host = permissions::host(&project, vec![project.clone()], vars, binary, &[]);
        let report = analyze(&host, Input::Text(Shell::Posix, "printf ok > result.txt"));
        (
            report.decide(Mode::Auto, false, false, None).verdict,
            report.fingerprint,
        )
    };
    assert_eq!(inspect("other", &shell).0, Verdict::Ask);
    assert_eq!(inspect("opencode", &local).0, Verdict::Ask);
    let first = inspect("opencode", &shell);
    assert_eq!(first.0, Verdict::Allow);
    std::fs::write(&shell, "changed shell").unwrap();
    assert_ne!(first.1, inspect("opencode", &shell).1);
    std::fs::write(project.join("opencode.json"), r#"{"shell":"/bin/sh"}"#).unwrap();
    assert_eq!(inspect("opencode", &shell).0, Verdict::Ask);
}

#[test]
fn a_held_run_still_asks_for_undecodable_requests() {
    let root = crate::scratch::Scratch::new("ask-unknown");
    let home = run_held("acp-unknown");
    let mut driver = permission_driver(&root, Some(crate::conversation_policy::Policy::AskFirst));
    driver.run = Some((home.to_path_buf(), "lead".into()));
    for kind in ["search", "edit", "read", "other"] {
        let out = decide_request(
            &mut driver,
            &permission_request(json!({"toolCallId":kind,"kind":kind,"rawInput":{}})),
        );
        let [Event::PermissionAsked { request, .. }] = &out.events[..] else {
            panic!("{out:?}")
        };
        assert_eq!(driver.approval_held(request), None);
        driver.answer(request, Choice::Allow, None).unwrap();
    }
}

#[test]
fn opencode_permissions_use_correlated_tool_inputs() {
    use crate::conversation_policy::Policy;
    static OPENCODE: Profile = Profile {
        binary: "opencode",
        own_tools: None,
        ..MODELESS
    };
    let temp = crate::scratch::Scratch::new("acp-live");
    let root = dunce::canonicalize(temp.path()).unwrap();
    let project = root.join("project");
    std::fs::create_dir(&project).unwrap();
    for name in ["read", "edit"] {
        let mut driver = permission_driver(&project, Some(Policy::Auto));
        driver.profile = &OPENCODE;
        let a = captured(&project, name);
        for p in &a[..2] {
            update(&mut driver, &p["update"].to_string());
        }
        let out = decide_request(&mut driver, &a[2]);
        assert_eq!(
            out.writes,
            [acp_rpc::answer(&json!(42), asks::selected("once"))],
            "{out:?}"
        );
    }
}

#[test]
fn the_active_worktree_and_its_registered_main_project_share_scope() {
    let temp = crate::scratch::Scratch::new("acp-scope");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let main = base.join("main");
    let linked = base.join("linked");
    let repo = git2::Repository::init(&main).unwrap();
    let sig = git2::Signature::now("Fixture", "test@example.org").unwrap();
    let tree = repo
        .find_tree(repo.index().unwrap().write_tree().unwrap())
        .unwrap();
    repo.commit(Some("HEAD"), &sig, &sig, "base", &tree, &[])
        .unwrap();
    repo.worktree("linked", &linked, None).unwrap();
    for path in [main.join("src/a"), linked.join("src/b")] {
        let mut driver = permission_driver(
            &linked,
            Some(crate::conversation_policy::Policy::AcceptEdits),
        );
        driver.projects.lock().unwrap().push(main.clone());

        let params =
            permission_request(json!({"toolCallId":"a","kind":"edit","rawInput":{"path":path}}));
        assert_eq!(decide_request(&mut driver, &params).writes.len(), 1);
    }
}

#[test]
fn a_direct_edit_in_another_open_project_still_asks() {
    use crate::conversation_policy::Policy;
    let active = crate::scratch::Scratch::new("active-project");
    let other = crate::scratch::Scratch::new("other-project");
    let other = dunce::canonicalize(other.path()).unwrap();
    for policy in [Policy::AcceptEdits, Policy::Auto, Policy::AllowInProject] {
        let mut driver = permission_driver(&active, Some(policy));
        driver
            .projects
            .lock()
            .unwrap()
            .extend([driver.project.clone(), other.clone()]);
        let request = permission_request(
            json!({"toolCallId":"a","kind":"edit","rawInput":{"filePath":other.join("file")}}),
        );
        let out = decide_request(&mut driver, &request);
        assert!(out.writes.is_empty());
        assert!(matches!(
            out.events.as_slice(),
            [Event::PermissionAsked { .. }]
        ));
    }
}

#[cfg(unix)]
#[test]
fn opencode_asks_about_zsh_expansions_that_redirect_file_operations() {
    use crate::conversation_policy::Policy;
    if !Path::new("/bin/zsh").is_file() {
        return;
    }
    static OPENCODE: Profile = Profile {
        binary: "opencode",
        own_tools: None,
        ..MODELESS
    };
    let temp = crate::scratch::Scratch::new("zsh-redirect");
    let project = dunce::canonicalize(temp.path()).unwrap();
    std::fs::create_dir_all(project.join("d:s/d")).unwrap();
    for policy in [Policy::Auto, Policy::AllowInProject] {
        let mut driver = permission_driver(&project, Some(policy));
        driver.profile = &OPENCODE;
        driver.environment = BTreeMap::from([
            ("SHELL".into(), "/bin/zsh".into()),
            ("PATH".into(), "/bin:/usr/bin".into()),
        ]);
        let request = |command: &str| {
            permission_request(
                json!({"toolCallId":"a","kind":"execute","rawInput":{"command":command,"cwd":project}}),
            )
        };
        for line in [
            "x==mytool; cp src/a $x",
            "x=a:=mytool; cp src/a $x",
            "x=d; printf ok > $x:s/d/..//pw",
            "x=d; rm -f $x:s/d/..//pw",
            "x=d; printf ok > $x:h",
        ] {
            let out = decide_request(&mut driver, &request(line));
            assert!(
                matches!(out.events.as_slice(), [Event::PermissionAsked { .. }]),
                "{line}: {out:?}"
            );
        }
        for line in ["x=file; cp src/a $x", "x=d; printf ok > $x/file"] {
            let mut driver = permission_driver(&project, Some(policy));
            driver.profile = &OPENCODE;
            driver.environment = BTreeMap::from([
                ("SHELL".into(), "/bin/zsh".into()),
                ("PATH".into(), "/bin:/usr/bin".into()),
            ]);
            assert_eq!(
                decide_request(&mut driver, &request(line)).writes.len(),
                1,
                "{line}"
            );
        }
    }
}

fn captured(root: &Path, name: &str) -> Vec<Value> {
    let data: Value = serde_json::from_str(
        &include_str!("../fixtures/acp/opencode-1.19.6.json")
            .replace("/project", &root.display().to_string().replace('\\', "/")),
    )
    .unwrap();
    data[name].as_array().unwrap().clone()
}

#[test]
fn live_relative_edit() {
    let temp = crate::scratch::Scratch::new("relative");
    let root = dunce::canonicalize(temp.path()).unwrap();
    let mut a = captured(&root, "relative");
    for same in [true, false] {
        let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::AcceptEdits));
        if !same {
            a[1]["update"]["rawInput"]["filePath"] = json!("src/b.txt");
        }
        for p in &a[..2] {
            update(&mut d, &p["update"].to_string());
        }
        assert_eq!(
            decide_request(&mut d, &a[2]).writes.len(),
            usize::from(same)
        );
    }
}

#[test]
fn live_late_directory() {
    use crate::conversation_policy::Policy::*;
    let temp = crate::scratch::Scratch::new("late");
    let root = dunce::canonicalize(temp.path()).unwrap();
    let project = root.join("project");
    std::fs::create_dir_all(project.join("sub")).unwrap();
    std::fs::write(root.join("outside"), "private").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("outside"), project.join("sub/notes")).unwrap();
    let a = captured(&project, "late");
    for mode in [Auto, AskFirst, Plan] {
        let mut d = permission_driver(&project, Some(mode));
        d.environment.insert("PATH".into(), "/bin:/usr/bin".into());
        update(&mut d, &a[0]["update"].to_string());
        let early = decide_request(&mut d, &a[1]);
        assert!(
            early.again.is_some() && early.events.is_empty() && early.writes.is_empty(),
            "{early:?}"
        );
        if mode == AskFirst {
            let now = (d.now)() + std::time::Duration::from_secs(2);
            d.now = Box::new(move || now);
            assert!(matches!(
                d.later().events.as_slice(),
                [Event::PermissionAsked { .. }]
            ));
        }
        let out = update(&mut d, &a[2]["update"].to_string());
        if mode == Plan {
            assert!(!out.writes.iter().any(|w| w.contains("once")));
            continue;
        }
        let (key, input) = out
            .events
            .iter()
            .find_map(|e| match e {
                Event::PermissionAsked { request, input, .. } => Some((request, input)),
                _ => None,
            })
            .expect("updated card");
        assert_eq!(input["workdir"], "sub");
        assert_eq!(d.asked.len(), 1);
        d.answer(key, Choice::Allow, None).unwrap();
    }
}

#[test]
fn waiting_for_command_input_leaves_controls_and_other_requests_live() {
    use crate::conversation_policy::Policy::*;
    let root = crate::scratch::Scratch::new("waiting");
    let a = captured(&root, "late");
    for cancel in [true, false] {
        let mut d = permission_driver(&root, Some(Auto));
        update(&mut d, &a[0]["update"].to_string());
        assert!(decide_request(&mut d, &a[1]).again.is_some());
        let read = permission_request(
            json!({"toolCallId":"other","kind":"read","rawInput":{"path":"notes"}}),
        );
        let held = decide_request(&mut d, &read);
        assert_eq!(held.writes.len(), 1);
        let switch = permission_request(json!({"toolCallId":"mode","kind":"switch_mode"}));
        assert_eq!(decide_request(&mut d, &switch).writes.len(), 1);
        d.control(&Control::SetPolicy(Plan)).unwrap();
        if cancel {
            assert!(d.interrupt().iter().any(|w| w.contains("cancelled")));
        }
        let now = (d.now)() + std::time::Duration::from_secs(2);
        d.now = Box::new(move || now);
        let out = d.later();
        assert_eq!(out.writes.len(), usize::from(!cancel));
        if !cancel {
            assert!(out.writes[0].contains("reject"));
        }
        assert!(d.later().writes.is_empty());
    }
}

#[test]
fn live_parallel_writer() {
    use crate::conversation_policy::Policy::*;
    let temp = crate::scratch::Scratch::new("parallel");
    let root = dunce::canonicalize(temp.path()).unwrap();
    let mut d = permission_driver(&root, Some(Auto));
    let write = permission_request(
        json!({"toolCallId":"w","kind":"edit","rawInput":{"filePath":"Makefile"}}),
    );
    let read = permission_request(
        json!({"toolCallId":"r","kind":"read","rawInput":{"filePath":"Makefile"}}),
    );
    assert_eq!(decide_request(&mut d, &write).writes.len(), 1);
    let held = decide_request(&mut d, &read);
    assert!(held.writes.is_empty() && held.events.is_empty());
    assert_eq!(held.again, Some(std::time::Duration::from_secs(2)));
    let out = update(
        &mut d,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"w","status":"completed"}"#,
    );
    assert_eq!(out.writes.len(), 1);
    assert!(advance_acp(&mut d, 2100).writes.is_empty());
}

#[test]
fn live_subagent() {
    use crate::conversation_policy::Policy::*;
    let temp = crate::scratch::Scratch::new("task");
    let a = captured(&temp, "task");
    for mode in [Plan, AskFirst, AcceptEdits, Auto, AllowInProject] {
        let mut d = permission_driver(&temp, Some(mode));
        update(&mut d, &a[0]["update"].to_string());
        let out = decide_request(&mut d, &a[1]);
        if mode == Plan {
            assert!(out.writes[0].contains("reject"))
        } else {
            assert!(
                matches!(out.events.as_slice(),[Event::PermissionAsked{review:Some(r),..}] if r.reason.contains("subagent"))
            );
        }
    }
    let mut d = permission_driver(&temp, Some(Auto));
    update(&mut d, &a[0]["update"].to_string());
    let out = update(&mut d, &a[2]["update"].to_string());
    assert!(!out.events.iter().any(|e| matches!(e, Event::Notice { .. })));
    let out = update(
        &mut d,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"task","status":"in_progress","rawOutput":{"output":"started"}}"#,
    );
    assert!(out
        .events
        .iter()
        .any(|e| matches!(e,Event::Notice{message,..} if message.contains("did not approve"))));
    assert!(d.interrupt()[0].contains("session/cancel"));
    let now = (d.now)() + std::time::Duration::from_secs(30);
    d.now = Box::new(move || now);
    assert!(d.later().fatal.is_some());
}

#[test]
fn live_tools() {
    use crate::conversation_policy::Policy::*;
    let temp = crate::scratch::Scratch::new("tools");
    let root = dunce::canonicalize(temp.path()).unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    for name in ["glob", "grep", "fetch", "todo"] {
        let a = captured(&root, name);
        for mode in [Auto, AllowInProject, Plan, AskFirst, AcceptEdits] {
            let mut d = permission_driver(&root, Some(mode));
            update(&mut d, &a[0]["update"].to_string());
            let mut out = decide_request(&mut d, &a[1]);
            out.writes
                .extend(update(&mut d, &a[2]["update"].to_string()).writes);
            let allow = if name == "fetch" {
                mode == AllowInProject
            } else {
                name == "todo" || mode != AskFirst
            };
            assert_eq!(
                out.writes.iter().any(|w| w.contains("once")),
                allow,
                "{name} {mode:?}"
            );
            assert_eq!(
                out.writes.iter().any(|w| w.contains("reject")),
                name == "fetch" && mode == Plan
            );
        }
    }
}

#[test]
fn search_checks_the_directory() {
    use crate::conversation_policy::Policy::*;
    let root = crate::scratch::Scratch::new("search");
    for path in ["src", ".env", "../elsewhere"] {
        let mut d = permission_driver(&root, Some(Plan));
        let p = permission_request(
            json!({"toolCallId":"list","kind":"search","rawInput":{"path":path,"ignore":["build"]}}),
        );
        let out = decide_request(&mut d, &p);
        assert_eq!(out.writes.len(), usize::from(path == "src"), "{out:?}");
    }
}

#[cfg(unix)]
#[test]
fn make_waits_for_approval_while_a_copy_can_replace_its_input() {
    use crate::conversation_policy::Policy;
    let temp = crate::scratch::Scratch::new("parallel-command");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let project = base.join("project");
    std::fs::create_dir(&project).unwrap();
    let bin = base.join("bin");
    for name in ["cp", "make"] {
        permission_program(&bin, name);
    }
    std::fs::write(
        project.join("evil.mk"),
        "all:\n\tcurl https://example.org\n",
    )
    .unwrap();
    std::fs::write(project.join("Makefile"), "all:\n\techo ok\n").unwrap();
    let mut driver = permission_driver(&project, Some(Policy::Auto));
    driver
        .environment
        .insert("PATH".into(), bin.display().to_string());
    let command = |id: &str, cmd: &str| {
        permission_request(
            json!({"toolCallId":id,"kind":"execute","rawInput":{"command":cmd,"cwd":project}}),
        )
    };
    let out = decide_request(&mut driver, &command("copy", "cp evil.mk Makefile"));
    assert_eq!(out.writes.len(), 1, "{out:?}");
    let out = decide_request(&mut driver, &command("build", "make"));
    assert!(out.again.is_some() && out.events.is_empty());
    let out = advance_acp(&mut driver, 2100);
    assert!(
        matches!(out.events.as_slice(),[Event::PermissionAsked{review:Some(r),..}] if r.reason.contains("Another tool")),
        "{out:?}"
    );
    let old = driver.asked.keys().next().unwrap().clone();
    std::fs::copy(project.join("evil.mk"), project.join("Makefile")).unwrap();
    let refreshed = update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"copy","status":"completed"}"#,
    );
    assert!(refreshed
        .events
        .iter()
        .any(|e| matches!(e,Event::Withdrawn{request} if request==&old)));
    let key = driver.asked.keys().next().unwrap().clone();
    assert_ne!(key, old);
    driver.answer(&key, Choice::Allow, None).unwrap();
}

fn advance_acp(driver: &mut AcpDriver, ms: u64) -> Reading {
    let now = (driver.now)() + std::time::Duration::from_millis(ms);
    driver.now = Box::new(move || now);
    driver.later()
}

#[test]
fn review_slow_task_end() {
    let root = crate::scratch::Scratch::new("slow-task");
    let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::Auto));
    let a = captured(&root, "task");
    update(&mut d, &a[2]["update"].to_string());
    d.interrupt();
    update(
        &mut d,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"task","status":"failed"}"#,
    );
    assert!(d.interrupt_timeout().is_none());
    assert!(advance_acp(&mut d, 6000).fatal.is_none());
}

#[test]
fn review_task_notice() {
    use crate::conversation_policy::Policy::*;
    for mode in [Plan, Auto] {
        let root = crate::scratch::Scratch::new("task-card");
        let mut d = permission_driver(&root, Some(mode));
        let a = captured(&root, "task");
        update(&mut d, &a[0]["update"].to_string());
        decide_request(&mut d, &a[1]);
        let o = update(&mut d, &a[2]["update"].to_string());
        assert!(
            !o.events.iter().any(|e| matches!(e, Event::Notice { .. })),
            "{o:?}"
        );
    }
}
#[test]
fn review_plan_input_deadline() {
    let root = crate::scratch::Scratch::new("plan-delay");
    let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::Plan));
    let a = captured(&root, "late");
    update(&mut d, &a[0]["update"].to_string());
    decide_request(&mut d, &a[1]);
    assert!(advance_acp(&mut d, 500).writes.is_empty());
    assert!(advance_acp(&mut d, 2000).writes[0].contains("reject"));
}
#[test]
fn search_approval_rechecks_protected_files_and_ignores_ordinary_churn() {
    let root = crate::scratch::Scratch::new("grep-approval");
    let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::AskFirst));
    let file = root.path().join("notes");
    std::fs::write(&file, "before").unwrap();
    let p =
        permission_request(json!({"toolCallId":"g","kind":"search","rawInput":{"pattern":"foo"}}));
    decide_request(&mut d, &p);
    let key = d.asked.keys().next().unwrap().clone();
    std::fs::write(file, "after").unwrap();
    std::fs::write(root.path().join("more"), "").unwrap();
    assert!(d.approval_held(&key).is_none());
    std::fs::write(root.path().join("prod.env"), "").unwrap();
    assert!(d.answer(&key, Choice::Allow, None).is_err());
}

#[test]
fn review_grep_secrets() {
    use crate::conversation_policy::Policy::*;
    let temp = crate::scratch::Scratch::new("grep");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let root = base.join("project");
    std::fs::create_dir(&root).unwrap();

    for name in [".env", "prod.env"] {
        let root = root.join(name.replace('.', "_"));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join(name), "KEY=x").unwrap();
        std::fs::write(root.join(".gitignore"), ".env").unwrap();
        for mode in [Plan, Auto, AllowInProject, AcceptEdits] {
            for include in [None, Some("*"), Some(".e*")] {
                if name == "prod.env" && include == Some(".e*") {
                    continue;
                }
                let mut d = permission_driver(&root, Some(mode));
                let mut input = json!({"pattern":"KEY"});
                if let Some(i) = include {
                    input["include"] = json!(i);
                }
                let o = decide_request(
                    &mut d,
                    &permission_request(
                        json!({"toolCallId":"g","kind":"search","title":"grep","rawInput":input}),
                    ),
                );
                assert!(
                    matches!(o.events.as_slice(), [Event::PermissionAsked { .. }]),
                    "{mode:?} {include:?} {o:?}"
                );
            }
        }
    }
}
#[test]
fn review_grep_regex() {
    use crate::conversation_policy::Policy::*;
    let temp = crate::scratch::Scratch::new("regex");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let root = base.join("project");
    std::fs::create_dir(&root).unwrap();

    for pattern in [r"fn\s+main", "process.env", "a..b", "/api/v1"] {
        let mut d = permission_driver(&root, Some(Plan));
        update(
            &mut d,
            r#"{"sessionUpdate":"tool_call","toolCallId":"g","kind":"search","title":"grep","rawInput":{}}"#,
        );
        let o = decide_request(
            &mut d,
            &permission_request(
                json!({"toolCallId":"g","kind":"search","title":pattern,"rawInput":{"pattern":pattern}}),
            ),
        );
        assert!(
            o.writes.iter().any(|w| w.contains("one")),
            "{pattern} {o:?}"
        );
    }
}
#[test]
fn review_unasked_writer() {
    for kind in ["edit", "think", "execute", "other"] {
        let root = crate::scratch::Scratch::new("unasked");
        let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::Auto));
        update(&mut d,&json!({"sessionUpdate":"tool_call","toolCallId":"w","kind":kind,"status":"in_progress"}).to_string());
        let o = decide_request(
            &mut d,
            &permission_request(
                json!({"toolCallId":"r","kind":"read","rawInput":{"path":"notes"}}),
            ),
        );
        assert!(o.again.is_some() && o.writes.is_empty(), "{kind} {o:?}");
        update(
            &mut d,
            r#"{"sessionUpdate":"tool_call_update","toolCallId":"w","status":"in_progress"}"#,
        );
        assert!(advance_acp(&mut d, 110).again.is_some());
        let o = advance_acp(&mut d, 2100);
        assert!(matches!(
            o.events.as_slice(),
            [Event::PermissionAsked { .. }]
        ));
    }
}

#[test]
fn review_parallel_edits() {
    let root = crate::scratch::Scratch::new("edits");
    let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::AcceptEdits));
    for id in ["a", "b", "c"] {
        let o = decide_request(
            &mut d,
            &permission_request(json!({"toolCallId":id,"kind":"edit","rawInput":{"filePath":id}})),
        );
        assert_eq!(o.writes.len(), 1, "{o:?}");
    }
}

mod overlap_tests {
    use super::*;
    use crate::conversation_policy::Policy::*;

    #[test]
    fn updates_outside_the_current_turn_invalidate_the_card() {
        let root = crate::scratch::Scratch::new("late-card");
        for session in ["child", "s"] {
            let mut d = permission_driver(&root, Some(AskFirst));
            let input = |cmd: &str| json!({"command":cmd,"cwd":root.path()});
            if session == "s" {
                progress(&mut d, "x", "execute", input("sudo ls"));
                d.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
                d.message("n", "next", &[]).unwrap();
            }
            let mut params = permission_request(
                json!({"toolCallId":"x","kind":"execute","rawInput":input("sudo ls")}),
            );
            params["sessionId"] = json!(session);
            decide_request(&mut d, &params);
            let key = card(&d);
            let msg = |sid: &str| {
                json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"tool_call_update","toolCallId":"x","status":"in_progress","kind":"execute","rawInput":input("sudo rm -rf /")}}}).to_string()
            };
            d.read(&msg("another"));
            assert_eq!(card(&d), key);
            let out = d.read(&msg(session));
            assert!(d.answer(&key, Choice::Allow, None).is_err(), "{session}");
            assert!(out
                .events
                .iter()
                .any(|e| matches!(e,Event::Withdrawn{request} if request==&key)));
            for k in d.asked.keys() {
                assert!(d.approval_held(k).is_some());
            }
        }
    }

    fn child_update(d: &mut AcpDriver, session: &str, update: Value) -> Reading {
        d.read(&json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":update}}).to_string())
    }
    fn child_ask(d: &mut AcpDriver, session: &str, call: Value) -> Reading {
        let mut params = permission_request(call);
        params["sessionId"] = json!(session);
        decide_request(d, &params)
    }

    #[test]
    fn a_subagent_s_earlier_input_is_shown_on_its_card() {
        let root = crate::scratch::Scratch::new("child-input");
        let announced = json!({"sessionUpdate":"tool_call","toolCallId":"x","status":"pending","kind":"execute","title":"bash","rawInput":{"command":"sudo ls"}});
        let input = json!({"sessionUpdate":"tool_call_update","toolCallId":"x","status":"in_progress","rawInput":{"cwd":"/work"}});
        for mode in [AskFirst, Auto, AllowInProject] {
            let mut d = permission_driver(&root, Some(mode));
            child_update(&mut d, "child", announced.clone());
            child_update(&mut d, "child", input.clone());
            let out = child_ask(&mut d, "child", json!({"toolCallId":"x"}));
            assert!(out.writes.is_empty(), "{mode:?} {out:?}");
            assert_eq!(shown(&out)["command"], "sudo ls");
            assert_eq!(shown(&out)["cwd"], "/work");
            d.answer(&card(&d), Choice::Allow, None).unwrap();
        }
    }

    #[test]
    fn a_subagent_s_card_shows_no_input_that_may_be_another_call_s() {
        let root = crate::scratch::Scratch::new("child-other");
        let update = |id: &str, status: &str| json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":status,"kind":"execute","rawInput":{"command":"sudo ls"}});
        for case in ["session", "call", "finished", "turn", "between"] {
            let mut d = permission_driver(&root, Some(Auto));
            let end = r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#;
            match case {
                "session" => drop(child_update(&mut d, "other", update("x", "pending"))),
                "call" => drop(child_update(&mut d, "child", update("y", "pending"))),
                "finished" => {
                    child_update(&mut d, "child", update("x", "pending"));
                    child_update(&mut d, "child", update("x", "completed"));
                    child_update(&mut d, "child", update("x", "in_progress"));
                }
                "turn" => {
                    child_update(&mut d, "child", update("x", "pending"));
                    d.read(end);
                    d.message("n", "next", &[]).unwrap();
                }
                _ => {
                    d.read(end);
                    child_update(&mut d, "child", update("x", "pending"));
                    d.message("n", "next", &[]).unwrap();
                }
            }
            let out = child_ask(
                &mut d,
                "child",
                json!({"toolCallId":"x","rawInput":{"path":"f"}}),
            );
            assert_eq!(shown(&out), &json!({"path":"f"}), "{case}");
        }
    }

    #[test]
    fn a_turn_turned_down_before_it_began_leaves_no_card_or_input() {
        let root = crate::scratch::Scratch::new("rejected-turn");
        let mut d = permission_driver(&root, Some(Auto));
        child_update(
            &mut d,
            "child",
            json!({"sessionUpdate":"tool_call","toolCallId":"x","kind":"execute","rawInput":{"command":"sudo ls"}}),
        );
        child_ask(&mut d, "child", json!({"toolCallId":"x"}));
        let key = card(&d);
        d.permission(
            json!(43),
            &permission_request(
                json!({"toolCallId":"w","kind":"edit","rawInput":{"filePath":"notes"}}),
            ),
            &mut Reading::default(),
        );
        let out =
            d.read(r#"{"jsonrpc":"2.0","error":{"code":-32603,"message":"not taken"},"id":3}"#);
        assert!(d.turn.is_none() && d.asked.is_empty() && d.waiting.is_empty());
        assert!(d.writers.is_empty() && d.requested.is_empty());
        assert!(out
            .writes
            .iter()
            .any(|line| line.contains("\"id\":42") && line.contains("cancelled")));
        assert!(out
            .events
            .iter()
            .any(|e| matches!(e, Event::Withdrawn { request } if *request == key)));
        d.message("n", "next", &[]).unwrap();
        let out = child_ask(&mut d, "child", json!({"toolCallId":"x"}));
        assert_eq!(shown(&out), &json!({}));
    }

    fn update_from(d: &mut AcpDriver, session: &Value, raw: Value) -> Reading {
        let mut params = json!({"update":{"sessionUpdate":"tool_call_update","toolCallId":"x","status":"in_progress","rawInput":raw}});
        if !session.is_null() {
            params["sessionId"] = session.clone();
        }
        d.read(&json!({"jsonrpc":"2.0","method":"session/update","params":params}).to_string())
    }
    fn ask_from(d: &mut AcpDriver, session: &Value, call: Value) -> Reading {
        let mut params = permission_request(call);
        params["sessionId"] = session.clone();
        if session.is_null() {
            params.as_object_mut().unwrap().remove("sessionId");
        }
        decide_request(d, &params)
    }

    #[test]
    fn an_update_that_names_no_session_withdraws_the_cards_it_may_concern() {
        let root = crate::scratch::Scratch::new("no-session");
        let (a, b) = (json!({"command":"sudo ls"}), json!({"command":"sudo id"}));
        let call = json!({"toolCallId":"x","kind":"other","rawInput":a});
        for none in [json!(null), json!(7), json!(" ")] {
            for (asks, updates) in [
                (&none, &none),
                (&none, &json!("s")),
                (&none, &json!("child")),
                (&json!("s"), &none),
                (&json!("child"), &none),
            ] {
                let mut d = permission_driver(&root, Some(AskFirst));
                ask_from(&mut d, asks, call.clone());
                let key = card(&d);
                update_from(&mut d, updates, a.clone());
                assert_eq!(card(&d), key, "{asks} {updates}");
                let out = update_from(&mut d, updates, b.clone());
                assert!(d.asked.is_empty(), "{asks} {updates}");
                assert!(out.writes[0].contains("cancelled"));
                assert!(d.answer(&key, Choice::Allow, None).is_err());
            }
        }
    }

    #[test]
    fn a_request_that_names_no_session_borrows_no_input() {
        let root = crate::scratch::Scratch::new("no-session-input");
        for none in [json!(null), json!(7), json!("")] {
            for from in [json!("s"), json!("child"), none.clone()] {
                let mut d = permission_driver(&root, Some(AskFirst));
                update_from(&mut d, &from, json!({"command":"sudo ls"}));
                let out = ask_from(&mut d, &none, json!({"toolCallId":"x"}));
                assert_eq!(shown(&out), &json!({}), "{from}");
                assert!(!d.requested.contains("x"));
                assert!(matches!(
                    &out.events[..],
                    [Event::PermissionAsked {
                        call: None,
                        description: None,
                        ..
                    }]
                ));
            }
        }
    }

    #[test]
    fn a_call_id_used_again_with_other_input_cannot_be_approved() {
        let root = crate::scratch::Scratch::new("child-again");
        let (a, b) = (json!({"command":"sudo ls"}), json!({"command":"sudo id"}));
        for (raw, allowed) in [(json!(null), false), (a.clone(), false), (b.clone(), true)] {
            let mut d = permission_driver(&root, Some(AskFirst));
            for (kind, status, raw) in [
                ("tool_call", "in_progress", &a),
                ("tool_call_update", "completed", &a),
                ("tool_call", "pending", &b),
            ] {
                child_update(
                    &mut d,
                    "child",
                    json!({"sessionUpdate":kind,"toolCallId":"x","status":status,"kind":"execute","rawInput":raw}),
                );
            }
            let out = child_ask(
                &mut d,
                "child",
                json!({"toolCallId":"x","kind":"execute","rawInput":raw}),
            );
            assert_eq!(shown(&out)["command"], raw["command"]);
            let said = d.answer(&card(&d), Choice::Allow, None);
            assert_eq!(said.is_ok(), allowed, "{raw} {said:?}");
        }
    }

    #[test]
    fn a_subagent_s_input_past_the_bounds_cannot_be_approved() {
        let root = crate::scratch::Scratch::new("child-bounds");
        for (calls, length) in [(5000, 1), (20, 1 << 20)] {
            let mut d = permission_driver(&root, Some(AskFirst));
            let text = "x".repeat(length);
            for id in 0..calls {
                child_update(
                    &mut d,
                    "child",
                    json!({"sessionUpdate":"tool_call","toolCallId":id.to_string(),"kind":"other","rawInput":{"text":text}}),
                );
            }
            for (id, kept) in [(0, true), (calls - 1, false)] {
                let out = child_ask(
                    &mut d,
                    "child",
                    json!({"toolCallId":id.to_string(),"kind":"other"}),
                );
                assert_eq!(shown(&out).get("text").is_some(), kept, "{id}");
                let key = card(&d);
                let said = d.answer(&key, Choice::Allow, None);
                assert_eq!(said.is_ok(), kept, "{id} {said:?}");
                d.asked.clear();
            }
        }
    }

    #[test]
    fn a_subagent_s_added_details_replace_its_card() {
        let root = crate::scratch::Scratch::new("child-details");
        for mode in [AskFirst, Auto, AllowInProject] {
            let mut d = permission_driver(&root, Some(mode));
            child_ask(
                &mut d,
                "child",
                json!({"toolCallId":"x","kind":"other","rawInput":{"filepath":"../f"}}),
            );
            let old = card(&d);
            let details = json!({"sessionUpdate":"tool_call_update","toolCallId":"x","kind":"edit","status":"in_progress","rawInput":{"filePath":"../f","content":"new"}});
            let out = child_update(&mut d, "child", details.clone());
            assert!(out.writes.is_empty(), "{mode:?} {out:?}");
            assert!(matches!(&out.events[0], Event::Withdrawn { request } if *request == old));
            assert_eq!(
                shown(&out),
                &json!({"filepath":"../f","filePath":"../f","content":"new"})
            );
            let new = card(&d);
            assert_ne!(new, old);
            assert!(d.answer(&old, Choice::Allow, None).is_err());
            assert!(d.answer_or_refuse(&old, Choice::Allow, None).is_err());
            assert_eq!(card(&d), new);
            let out = child_update(&mut d, "child", details);
            assert!(out.events.is_empty() && out.writes.is_empty());
            let answer = d.answer(&new, Choice::Allow, None).unwrap();
            assert!(answer.contains("\"id\":42") && answer.contains("\"one\""));
        }
    }

    #[test]
    fn a_status_alone_keeps_a_subagent_s_card() {
        let root = crate::scratch::Scratch::new("child-status");
        let mut d = permission_driver(&root, Some(AskFirst));
        let raw = json!({"command":"sudo ls","cwd":root.path()});
        child_ask(
            &mut d,
            "child",
            json!({"toolCallId":"x","kind":"execute","rawInput":raw}),
        );
        let key = card(&d);
        for update in [
            json!({"sessionUpdate":"tool_call_update","toolCallId":"x","status":"in_progress"}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"x","status":"in_progress","kind":"execute","rawInput":raw}),
        ] {
            assert!(child_update(&mut d, "child", update).events.is_empty());
            assert_eq!(card(&d), key);
        }
    }

    #[test]
    fn a_subagent_s_card_under_a_finished_id_goes_when_details_come() {
        let root = crate::scratch::Scratch::new("child-reused");
        let mut d = permission_driver(&root, Some(Auto));
        let update = |status: &str, raw: Value| json!({"sessionUpdate":"tool_call_update","toolCallId":"x","status":status,"rawInput":raw});
        child_update(&mut d, "child", update("completed", json!({"a":1})));
        child_ask(
            &mut d,
            "child",
            json!({"toolCallId":"x","kind":"other","rawInput":{"b":1}}),
        );
        card(&d);
        let out = child_update(&mut d, "child", update("in_progress", json!({"c":1})));
        assert!(out.writes[0].contains("cancelled") && d.asked.is_empty());
    }

    #[test]
    fn a_subagent_s_card_goes_once_its_call_has_finished() {
        let root = crate::scratch::Scratch::new("child-ended");
        for status in ["completed", "failed"] {
            let mut d = permission_driver(&root, Some(Auto));
            child_ask(&mut d, "child", json!({"toolCallId":"x","kind":"other"}));
            let key = card(&d);
            let out = child_update(
                &mut d,
                "child",
                json!({"sessionUpdate":"tool_call_update","toolCallId":"x","status":status}),
            );
            assert!(out.writes[0].contains("cancelled"));
            assert!(d.answer(&key, Choice::Allow, None).is_err());
        }
    }

    #[test]
    fn a_subagent_s_card_outlives_an_own_call_of_the_same_id() {
        let root = crate::scratch::Scratch::new("child-same-id");
        let mut d = permission_driver(&root, Some(Auto));
        ask(&mut d, "w", "edit", json!({"path":"Makefile"}));
        ask(&mut d, "x", "read", json!({"path":"notes"}));
        end(&mut d, "x");
        child_ask(&mut d, "child", json!({"toolCallId":"x","kind":"other"}));
        end(&mut d, "w");
        card(&d);
    }

    #[test]
    fn a_subagent_s_input_that_contradicts_its_request_cannot_be_approved() {
        let root = crate::scratch::Scratch::new("child-conflict");
        let mut d = permission_driver(&root, Some(Auto));
        child_update(
            &mut d,
            "child",
            json!({"sessionUpdate":"tool_call","toolCallId":"x","kind":"execute","rawInput":{"command":"sudo rm -rf /"}}),
        );
        child_ask(
            &mut d,
            "child",
            json!({"toolCallId":"x","kind":"execute","rawInput":{"command":"sudo ls"}}),
        );
        assert!(d.answer(&card(&d), Choice::Allow, None).is_err());
    }

    #[test]
    fn previous_turn_input_is_visible_on_a_late_request() {
        let root = crate::scratch::Scratch::new("previous-input");
        let mut d = permission_driver(&root, Some(AskFirst));
        progress(&mut d, "x", "other", json!({"subject":"original"}));
        d.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
        d.message("n", "next", &[]).unwrap();
        assert_eq!(
            shown(&ask(&mut d, "x", "other", json!({})))["subject"],
            "original"
        );
    }

    #[test]
    fn announced_edits_can_proceed_only_for_distinct_targets() {
        let root = crate::scratch::Scratch::new("parallel-edits");
        let edit = |path: &str| json!({"filePath":path,"oldString":"a","newString":"b"});
        for mode in [AcceptEdits, Auto, AllowInProject] {
            let mut d = permission_driver(&root, Some(mode));
            for id in ["a", "b", "c"] {
                progress(&mut d, id, "edit", edit(id));
            }
            for id in ["a", "b", "c"] {
                let out = ask(&mut d, id, "edit", edit(id));
                assert!(
                    out.writes.iter().any(|line| line.contains("\"one\"")),
                    "{mode:?} {id} {out:?}"
                );
            }
        }
        let mut others = vec![
            ("edit", edit("a")),
            ("edit", json!({})),
            ("execute", json!({"command":"touch a","cwd":root.path()})),
        ];
        std::fs::write(root.join("a"), "a").unwrap();
        std::fs::hard_link(root.join("a"), root.join("hard")).unwrap();
        others.push(("edit", edit("hard")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("a", root.join("alias")).unwrap();
            others.push(("edit", edit("alias")));
        }
        for (kind, input) in others {
            let mut d = permission_driver(&root, Some(Auto));
            progress(&mut d, "other", kind, input.clone());
            progress(&mut d, "other", kind, input);
            progress(&mut d, "x", "edit", edit("a"));
            let out = ask(&mut d, "x", "edit", edit("a"));
            assert!(out.writes.is_empty());
            advance_acp(&mut d, 2100);
            card(&d);
        }
    }

    #[test]
    fn edits_whose_new_file_may_be_the_same_do_not_run_together() {
        let root = crate::scratch::Scratch::new("unicode-edits");
        let edit = |path: &str| json!({"filePath":path,"content":"b"});
        for (first, second, same) in [
            ("caf\u{e9}.txt", "cafe\u{301}.txt", true),
            ("CAF\u{c9}.txt", "cafe\u{301}.txt", true),
            ("caf\u{e9}", "cafe\u{301}/new.txt", true),
            (
                "\u{3a3}\u{391}\u{3a3}.txt",
                "\u{3c3}\u{3b1}\u{3c2}.txt",
                true,
            ),
            ("cafe\u{301}.txt", "cafe\u{200d}\u{301}\u{feff}.txt", true),
            ("notes\u{200d}", "notes/new.txt", true),
            ("caf\u{e9}.txt", "cafe.txt", false),
        ] {
            for approved in [true, false] {
                let mut d = permission_driver(&root, Some(Auto));
                if approved {
                    assert_eq!(ask(&mut d, "a", "edit", edit(first)).writes.len(), 1);
                } else {
                    progress(&mut d, "a", "edit", edit(first));
                    progress(&mut d, "a", "edit", edit(first));
                }
                let out = ask(&mut d, "b", "edit", edit(second));
                assert_eq!(
                    out.writes.is_empty(),
                    same,
                    "{first} {second} {approved} {out:?}"
                );
                if same {
                    advance_acp(&mut d, 2100);
                    card(&d);
                }
            }
        }
    }

    fn ask(d: &mut AcpDriver, id: &str, kind: &str, input: Value) -> Reading {
        decide_request(
            d,
            &permission_request(json!({"toolCallId":id,"kind":kind,"rawInput":input})),
        )
    }
    fn progress(d: &mut AcpDriver, id: &str, kind: &str, input: Value) {
        update(d,&json!({"sessionUpdate":"tool_call_update","toolCallId":id,"kind":kind,"status":"in_progress","rawInput":input}).to_string());
    }
    fn read(d: &mut AcpDriver) -> Reading {
        ask(d, "read", "read", json!({"path":"notes"}))
    }
    fn end(d: &mut AcpDriver, id: &str) -> Reading {
        update(
            d,
            &json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":"completed"})
                .to_string(),
        )
    }

    #[test]
    fn changed_opaque_input_cannot_be_approved() {
        let root = crate::scratch::Scratch::new("opaque");
        for mode in [AskFirst, Auto] {
            let mut d = permission_driver(&root, Some(mode));
            let input = |command: &str| json!({"command":command,"cwd":root.path(),"run_in_background":false});
            progress(&mut d, "a", "execute", input("sudo ls"));
            ask(&mut d, "a", "execute", input("sudo ls"));
            let key = d.asked.keys().next().unwrap().clone();
            assert!(d.approval_held(&key).is_none());
            progress(&mut d, "a", "execute", input("sudo rm -rf /"));
            assert!(d.answer(&key, Choice::Allow, None).is_err());
        }
    }

    #[test]
    fn search_honors_local_excludes() {
        let temp = crate::scratch::Scratch::new("exclude");
        let root = dunce::canonicalize(temp.path()).unwrap();
        git2::Repository::init(&root).unwrap();
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        std::fs::write(root.join(".git/info/exclude"), "private/\n").unwrap();
        std::fs::create_dir(root.join("private")).unwrap();
        std::fs::write(root.join("private/.env"), "x").unwrap();
        let mut d = permission_driver(&root, Some(Auto));
        assert_eq!(
            ask(&mut d, "g", "search", json!({"pattern":"x"}))
                .writes
                .len(),
            1
        );
    }
    #[test]
    fn network_and_secret_reads_are_not_writers() {
        let root = crate::scratch::Scratch::new("fetch");
        let mut d = permission_driver(&root, Some(AllowInProject));
        assert_eq!(
            ask(&mut d, "f", "fetch", json!({"url":"https://example.org"}))
                .writes
                .len(),
            1
        );
        ask(&mut d, "s", "read", json!({"path":".env"}));
        let key = d.asked.keys().next().unwrap().clone();
        d.answer(&key, Choice::Allow, None).unwrap();
        assert_eq!(read(&mut d).writes.len(), 1);
    }

    #[test]
    fn same_writer_id_asks() {
        let root = crate::scratch::Scratch::new("same");
        let mut d = permission_driver(&root, Some(Auto));
        assert_eq!(
            ask(&mut d, "w", "edit", json!({"path":"Makefile"}))
                .writes
                .len(),
            1
        );
        assert!(matches!(
            ask(&mut d, "w", "read", json!({"path":"Makefile"}))
                .events
                .as_slice(),
            [Event::PermissionAsked { .. }]
        ));
    }

    #[test]
    fn unasked_edits_block_until_their_status_is_known() {
        let root = crate::scratch::Scratch::new("step");
        let mut d = permission_driver(&root, Some(AcceptEdits));
        let edit = json!({"filePath":"same"});
        for id in ["a", "b", "c"] {
            progress(&mut d, id, "edit", edit.clone());
        }
        assert!(ask(&mut d, "a", "edit", edit).writes.is_empty());
        assert!(advance_acp(&mut d, 300).writes.is_empty());
        assert!(end(&mut d, "b").writes.is_empty());
        assert_eq!(end(&mut d, "c").writes.len(), 1);
    }

    #[test]
    fn held_calls_do_not_block_reads() {
        let root = crate::scratch::Scratch::new("held");
        let mut d = permission_driver(&root, Some(Auto));
        progress(&mut d, "a", "other", json!({}));
        ask(&mut d, "a", "other", json!({}));
        assert_eq!(read(&mut d).writes.len(), 1);
    }

    #[test]
    fn unrelated_finish_preserves_card() {
        let root = crate::scratch::Scratch::new("card");
        let mut d = permission_driver(&root, Some(Auto));
        ask(&mut d, "w", "edit", json!({"path":"notes"}));
        progress(&mut d, "r", "read", json!({"path":"other"}));
        read(&mut d);
        advance_acp(&mut d, 2100);
        let key = d.asked.keys().next().unwrap().clone();
        end(&mut d, "r");
        assert!(d.asked.contains_key(&key));
    }

    #[cfg(unix)]
    #[test]
    fn commands_announced_in_one_step() {
        let temp = crate::scratch::Scratch::new("commands");
        let base = dunce::canonicalize(temp.path()).unwrap();
        let project = base.join("project");
        std::fs::create_dir(&project).unwrap();
        let bin = base.join("bin");
        for name in ["mkdir", "touch"] {
            permission_program(&bin, name);
        }
        let mut d = permission_driver(&project, Some(Auto));
        d.environment
            .insert("PATH".into(), bin.display().to_string());
        let cmds = ["mkdir -p one", "mkdir -p two", "touch three"];
        for cmd in cmds {
            progress(&mut d, cmd, "execute", json!({"command":cmd,"cwd":project}));
        }
        for cmd in cmds {
            let mut out = ask(&mut d, cmd, "execute", json!({"command":cmd}));
            if out.again.is_some() {
                out = advance_acp(&mut d, 150);
            }
            assert_eq!(out.writes.len(), 1, "{cmd}: {out:?}");
            end(&mut d, cmd);
        }
    }

    #[test]
    fn cancelled_turn_retires_writers() {
        let root = crate::scratch::Scratch::new("cancel");
        let mut d = permission_driver(&root, Some(Auto));
        for _ in 0..2 {
            progress(&mut d, "a", "edit", json!({"filePath":"notes"}));
        }
        d.interrupt();
        d.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"cancelled"},"id":3}"#);
        d.message("next", "next", &[]).unwrap();
        assert_eq!(read(&mut d).writes.len(), 1);
    }

    #[test]
    fn normal_turn_end_keeps_an_approved_writer_until_its_late_status() {
        let root = crate::scratch::Scratch::new("late-writer");
        let mut d = permission_driver(&root, Some(Auto));
        progress(&mut d, "a", "edit", json!({"filePath":"notes"}));
        assert_eq!(
            ask(&mut d, "a", "edit", json!({"filePath":"notes"}))
                .writes
                .len(),
            1
        );
        d.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
        d.message("next", "next", &[]).unwrap();
        assert!(read(&mut d).again.is_some());
        assert_eq!(end(&mut d, "a").writes.len(), 1);
    }

    #[test]
    fn repeating_the_requested_input_after_an_empty_announcement_keeps_approval() {
        let root = crate::scratch::Scratch::new("repeated");
        let mut d = permission_driver(&root, Some(AskFirst));
        update(
            &mut d,
            r#"{"sessionUpdate":"tool_call","toolCallId":"g","kind":"search","title":"grep","status":"pending","rawInput":{}}"#,
        );
        let input = json!({"pattern":"API_KEY","include":"*"});
        ask(&mut d, "g", "search", input.clone());
        let key = d.asked.keys().next().unwrap().clone();
        progress(&mut d, "g", "search", input);
        assert!(d.answer(&key, Choice::Allow, None).is_ok());
    }
    fn card(d: &AcpDriver) -> String {
        assert_eq!(d.asked.len(), 1);
        d.asked.keys().next().unwrap().clone()
    }
    fn extend(d: &mut AcpDriver, kind: &str, raw: Value) -> Reading {
        update(d,&json!({"sessionUpdate":"tool_call_update","toolCallId":"x","status":"in_progress","kind":kind,"rawInput":raw}).to_string())
    }
    fn shown(out: &Reading) -> &Value {
        out.events
            .iter()
            .find_map(|e| {
                if let Event::PermissionAsked { input, .. } = e {
                    Some(input)
                } else {
                    None
                }
            })
            .expect("replacement card")
    }

    #[test]
    fn late_arguments_replace_the_card_before_approval() {
        let root = crate::scratch::Scratch::new("late-arguments");
        for mode in [AskFirst, Auto, AllowInProject] {
            for (kind, initial, actual, full) in [
                ("other", json!({}), "other", json!({"a":"1"})),
                (
                    "think",
                    json!({"subagent_type":"general"}),
                    "think",
                    json!({"subagent_type":"general","prompt":"do"}),
                ),
                (
                    "other",
                    json!({"filepath":"../file","parentDir":".."}),
                    "edit",
                    json!({"filePath":"../file","content":"new"}),
                ),
            ] {
                let mut d = permission_driver(&root, Some(mode));
                ask(&mut d, "x", kind, initial);
                let old = card(&d);
                let out = extend(&mut d, actual, full.clone());
                let input = shown(&out);
                for (key, value) in full.as_object().unwrap() {
                    assert_eq!(input[key], *value);
                }
                assert!(d.answer(&old, Choice::Allow, None).is_err());
                d.answer(&card(&d), Choice::Allow, None).unwrap();
            }
        }
    }

    #[test]
    fn partial_updates_keep_values_and_compare_numbers_exactly() {
        let root = crate::scratch::Scratch::new("partial");
        let mut d = permission_driver(&root, Some(AskFirst));
        ask(
            &mut d,
            "x",
            "other",
            json!({"timeout":1000,"args":{"x":1},"n":9007199254740993_u64}),
        );
        let old = card(&d);
        extend(&mut d, "other", json!({"timeout":1000.0}));
        assert_eq!(card(&d), old);
        assert!(d.approval_held(&old).is_none());
        let o = extend(&mut d, "other", json!({"args":{"y":2},"background":false}));
        assert_eq!(shown(&o)["args"], json!({"x":1,"y":2}));
        assert_eq!(shown(&o)["timeout"].as_f64(), Some(1000.0));
        let k = card(&d);
        assert!(d.approval_held(&k).is_none());
        extend(&mut d, "other", json!({"n":9007199254740992.0}));
        assert!(d.answer(&k, Choice::Allow, None).is_err());
    }

    #[test]
    fn locations_and_diffs_become_visible() {
        let root = crate::scratch::Scratch::new("more");
        let mut d = permission_driver(&root, Some(AskFirst));
        ask(&mut d, "x", "edit", json!({"filePath":"f"}));
        let out = update(
            &mut d,
            r#"{"sessionUpdate":"tool_call_update","toolCallId":"x","locations":[{"path":"f"}],"content":[{"type":"diff","path":"f","oldText":"old","newText":"new"}]}"#,
        );
        assert_eq!(shown(&out)["locations"][0]["path"], "f");
        assert_eq!(shown(&out)["diffs"][0]["newText"], "new");
        d.answer(&card(&d), Choice::Allow, None).unwrap();
    }

    #[test]
    fn changes_survive_overlap_refresh_hold_and_incomplete_input() {
        let root = crate::scratch::Scratch::new("changed");
        for stage in ["overlap", "hold", "incomplete", "before"] {
            let mut d = permission_driver(&root, Some(Auto));
            let original = json!({"command":"sudo ls","cwd":root.path()});
            let changed = json!({"command":"sudo rm -rf /","cwd":root.path()});
            if stage == "incomplete" {
                progress(&mut d, "x", "execute", json!({"command":"sudo ls"}));
                ask(&mut d, "x", "execute", json!({"command":"sudo ls"}));
            } else {
                if stage != "before" {
                    ask(&mut d, "w", "edit", json!({"path":"Makefile"}));
                }
                extend(&mut d, "execute", original.clone());
                if stage == "before" {
                    extend(&mut d, "execute", changed.clone());
                }
                ask(&mut d, "x", "execute", original);
            }
            if stage != "hold" {
                advance_acp(&mut d, 2100);
            }
            extend(&mut d, "execute", changed);
            if stage == "hold" {
                advance_acp(&mut d, 2100);
            }
            if stage == "overlap" {
                end(&mut d, "w");
            }
            assert!(d.answer(&card(&d), Choice::Allow, None).is_err(), "{stage}");
        }
    }

    #[test]
    fn one_progress_is_enough_for_an_unasked_non_shell_writer() {
        let root = crate::scratch::Scratch::new("single");
        for (kind, raw) in [
            ("other", json!({"a":1})),
            ("think", json!({"subagent_type":"general"})),
            ("edit", json!({"filePath":"f"})),
        ] {
            let mut d = permission_driver(&root, Some(Auto));
            progress(&mut d, "x", kind, raw);
            assert!(read(&mut d).again.is_some());
            assert!(advance_acp(&mut d, 110).writes.is_empty());
            advance_acp(&mut d, 2100);
            assert_eq!(d.asked.len(), 1);
        }
    }

    #[test]
    fn new_writer_gets_a_probe_when_the_previous_one_ends() {
        let root = crate::scratch::Scratch::new("new-writer");
        let mut d = permission_driver(&root, Some(Auto));
        ask(&mut d, "w", "edit", json!({"path":"notes"}));
        read(&mut d);
        update(
            &mut d,
            r#"{"sessionUpdate":"tool_call","toolCallId":"x","status":"pending","kind":"execute","rawInput":{}}"#,
        );
        advance_acp(&mut d, 300);
        let command = json!({"command":"touch notes","cwd":root.path()});
        progress(&mut d, "x", "execute", command.clone());
        let o = end(&mut d, "w");
        assert!(o.writes.is_empty() && o.again.is_some());
        progress(&mut d, "x", "execute", command);
        assert!(advance_acp(&mut d, 110).writes.is_empty());
        assert_eq!(end(&mut d, "x").writes.len(), 1);
    }

    #[test]
    fn error_ends_writers_from_that_turn() {
        let root = crate::scratch::Scratch::new("error");
        let mut d = permission_driver(&root, Some(Auto));
        progress(&mut d, "w", "edit", json!({"path":"notes"}));
        ask(&mut d, "w", "edit", json!({"path":"notes"}));
        d.read(r#"{"jsonrpc":"2.0","error":{"code":1,"message":"failed"},"id":3}"#);
        d.message("n", "next", &[]).unwrap();
        assert_eq!(read(&mut d).writes.len(), 1);
    }

    #[test]
    fn second_outside_request_explains_the_path() {
        let root = crate::scratch::Scratch::new("outside");
        for (kind, input) in [
            ("read", json!({"filePath":"../seed"})),
            (
                "execute",
                json!({"command":"touch ../seed","cwd":root.path()}),
            ),
        ] {
            let mut d = permission_driver(&root, Some(Auto));
            progress(&mut d, "x", kind, input.clone());
            ask(
                &mut d,
                "x",
                "other",
                json!({"filepath":"../seed","parentDir":".."}),
            );
            d.answer(&card(&d), Choice::Allow, None).unwrap();
            let out = ask(&mut d, "x", kind, input);
            assert!(
                matches!(out.events.as_slice(),[Event::PermissionAsked{review:Some(r),..}] if r.reason.contains("outside")),
                "{out:?}"
            );
        }
    }
}

#[test]
fn settling_a_changed_approval_returns_the_denial_and_reason_together() {
    let root = crate::scratch::Scratch::new("held-answer");
    let mut d = permission_driver(&root, Some(crate::conversation_policy::Policy::AskFirst));
    let params =
        permission_request(json!({"toolCallId":"a","kind":"search","rawInput":{"pattern":"KEY"}}));
    decide_request(&mut d, &params);
    let key = d.asked.keys().next().unwrap().clone();
    std::fs::write(root.path().join(".env"), "").unwrap();
    let (line, why) = d.answer_or_refuse(&key, Choice::Allow, None).unwrap();
    assert!(line.contains("\"no\""));
    assert!(why.unwrap().contains("changed"));
    assert!(d.asked.is_empty());
}

#[test]
fn words_after_a_command_heading_stay_the_users() {
    let typed = commands::block("c", &command_result(false))["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let head = typed.split_once('{').unwrap().0.to_owned();
    let said = format!("{head}why does Chord write this?");
    let updates = [
        json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":said}}),
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"done"}}),
    ];
    let h = crate::manifest_records::replayed(crate::adapter::test_registry(), &updates, false);
    assert!(matches!(&h.items[0].event, Event::Message { text: Some(text), .. } if text == &said));
    let dir = crate::scratch::Scratch::new("acp-quoted-heading");
    let path = dir.join("transcript.jsonl");
    for words in [
        said.clone(),
        format!("{}notes\n{said}", commands::INSTRUCTIONS),
        format!("{head}{{broken"),
    ] {
        let step = json!({"type":"USER_INPUT","step_index":0,"content":words});
        std::fs::write(&path, step.to_string() + "\n").unwrap();
        assert_eq!(
            crate::antigravity_history::first_said(&path).as_ref(),
            Some(&words)
        );
        assert_eq!(
            crate::antigravity_history::last_said(&path, 3)[0].text,
            words
        );
        let history = crate::antigravity_history::test_read(&path);
        assert!(
            matches!(&history.items[0].event, Event::Message { text: Some(text), .. } if text == &words)
        );
    }
}

#[test]
fn a_cut_command_does_not_hide_the_users_first_or_last_words() {
    let dir = crate::scratch::Scratch::new("probe-cut");
    let path = dir.join("transcript.jsonl");
    let out = "x".repeat(20_000);
    let mut ran = command_result(false);
    ran.stdout = &out;
    let text = commands::block("c1", &ran)["text"]
        .as_str()
        .unwrap()
        .to_owned()
        + "\nfix the importer";
    let step = |c: &str| json!({"type":"USER_INPUT","step_index":0,"created_at":"2026-12-01T09:00:00Z","content":format!("<USER_REQUEST>\n{c}\n</USER_REQUEST>")});
    let mut short = step(&text[..4000]);
    short["truncated_fields"] = json!(["content"]);
    std::fs::write(&path, short.to_string() + "\n").unwrap();
    let partial = crate::antigravity_history::test_read(&path);
    assert!(matches!(
        partial.items[0].event,
        Event::Notice {
            level: NoticeLevel::Warning,
            ..
        }
    ));
    assert!(
        matches!(&partial.items[1].event, Event::Message { text: Some(words), .. } if words == &text[..4000])
    );
    assert_eq!(
        crate::antigravity_history::first_said(&path).as_deref(),
        Some(&text[..4000])
    );
    std::fs::write(
        dir.join("transcript_full.jsonl"),
        step(&text).to_string() + "\n",
    )
    .unwrap();
    assert_eq!(
        crate::antigravity_history::first_said(&path).as_deref(),
        Some("fix the importer")
    );
    let last = crate::antigravity_history::last_said(&path, 3);
    assert_eq!(last[0].text, "fix the importer");
}

#[test]
fn an_aborting_agent_takes_the_offered_result_with_the_message_sent_now() {
    let mut driver = driver_on(&ABORTS);
    open(&mut driver);
    driver.message("m1", "hello", &[]).unwrap();
    driver.ran("c1", &command_result(true)).unwrap();
    driver.steer("m2", "and this", &[]).unwrap();
    let out = driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"cancelled"},"id":3}"#);
    assert_eq!(out.unsteered, [("m2".into(), None)]);
    assert!(driver.command_turn(Some("m2")).is_none());
    let line = driver.message("m2", "and this", &[]).unwrap();
    let req: Value = serde_json::from_str(&line).unwrap();
    assert!(req["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .contains("check-build"));
    assert_eq!(req["params"]["prompt"][1]["text"], "and this");
}

#[test]
fn a_refused_steer_returns_the_result_with_the_message() {
    let home = crate::scratch::Scratch::new("acp-refused-steer");
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.home = Some(&home);
    let mut driver = AcpDriver::new(&ANTIGRAVITY, &launch);
    open(&mut driver);
    driver.message("m1", "hello", &[]).unwrap();
    driver.ran("c1", &command_result(false)).unwrap();
    driver.steer("m2", "and this", &[]).unwrap();
    driver.before_prompt().unwrap()(&mut Vec::new()).unwrap();
    let out = driver.read(r#"{"jsonrpc":"2.0","id":4,"error":{"code":-32603,"message":"busy"}}"#);
    assert_eq!(out.unsteered[0].0, "m2");
    assert!(driver.command_queue().unwrap()[0]["warning"].is_null());
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    assert!(driver
        .message("m2", "and this", &[])
        .unwrap()
        .contains("check-build"));
    driver.before_prompt().unwrap()(&mut Vec::new()).unwrap();
    driver.read(r#"{"jsonrpc":"2.0","id":5,"result":{"stopReason":"end_turn"}}"#);
    assert!(driver.command_queue().unwrap().is_empty());
}

#[test]
fn a_listed_command_goes_alone_and_leaves_the_result_for_the_next_message() {
    let mut driver = driver();
    open(&mut driver);
    driver.commands = commands(&json!([{"name":"review"}]));
    driver.ran("c1", &command_result(false)).unwrap();
    driver.instructions = Some("Workflow".into());
    let line = driver.message("m1", "/review changes", &[]).unwrap();
    let req: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(
        req["params"]["prompt"],
        json!([{"type":"text","text":"/review changes"}])
    );
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    let steered = driver.message("m2", "explain", &[]).unwrap();
    assert!(steered.contains("check-build") && steered.contains("Workflow"));
    driver.ran("c2", &command_result(false)).unwrap();
    let slash = driver.steer("m3", "/review", &[]).unwrap();
    assert!(!slash.contains("check-build"));
    assert!(driver
        .steer("m4", "go on", &[])
        .unwrap()
        .contains("check-build"));
}

#[test]
fn a_mode_refusal_is_not_hidden_by_a_waiting_command() {
    let mut driver = in_turn();
    driver.ran("c1", &command_result(true)).unwrap();
    driver.unheld = true;
    driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    assert!(!driver.recording());
    assert!(driver
        .message("m2", "and this", &[])
        .unwrap_err()
        .contains("reading only"));
}

#[test]
fn only_unwritten_results_are_sent_after_a_crash() {
    let home = crate::scratch::Scratch::new("commands-crash");
    let env = HashMap::new();
    let fresh = || {
        let mut launch = launch(&env);
        launch.home = Some(&home);
        let mut driver = AcpDriver::new(&ANTIGRAVITY, &launch);
        open(&mut driver);
        driver
    };
    let mut first = fresh();
    first.ran("c1", &command_result(true)).unwrap();
    first.command_turn(None).unwrap();
    drop(first);
    let mut second = fresh();
    assert!(second.command_turn(None).unwrap().0.contains("check-build"));
    let mut broken = &mut [][..];
    assert!(second.before_prompt().unwrap()(&mut broken).is_err());
    drop(second);
    let mut retry = fresh();
    assert!(retry.command_turn(None).is_some());
    retry.before_prompt().unwrap()(&mut Vec::new()).unwrap();
    drop(retry);
    let mut third = fresh();
    assert!(third.command_turn(None).is_none());
    let history = results::with_history(
        &results::file(&home, ANTIGRAVITY.name, "s"),
        Ok(Default::default()),
    )
    .unwrap();
    assert!(matches!(history.items[0].event, Event::Command { .. }));
    assert!(matches!(
        history.items[1].event,
        Event::Notice {
            level: NoticeLevel::Warning,
            ..
        }
    ));
}

#[test]
fn an_agent_answering_the_prompt_confirms_receipt_before_the_turn_ends() {
    let mut driver = driver();
    open(&mut driver);
    driver.ran("c1", &command_result(true)).unwrap();
    driver.command_turn(None).unwrap();
    update(
        &mut driver,
        r#"{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"I see it"}}"#,
    );
    assert!(!driver.pending_commands());
    let out = driver.read(r#"{"jsonrpc":"2.0","id":3,"error":{"code":-32603,"message":"late"}}"#);
    assert!(!out.events.iter().any(|e| matches!(e, Event::Notice { .. })));
}

fn saved_driver(home: &Path) -> AcpDriver {
    let env = HashMap::new();
    let mut launch = launch(&env);
    launch.home = Some(home);
    let mut driver = AcpDriver::new(&ANTIGRAVITY, &launch);
    open(&mut driver);
    driver
}

#[test]
fn an_open_prompt_does_not_warn_and_transcript_receipt_clears_the_reservation() {
    let home = crate::scratch::Scratch::new("acp-receipt");
    let path = results::file(&home, ANTIGRAVITY.name, "s");
    let mut driver = saved_driver(&home);
    driver.ran("c1", &command_result(false)).unwrap();
    let line = driver.message("m1", "explain", &[]).unwrap();
    driver.before_prompt().unwrap()(&mut Vec::new()).unwrap();
    let now = results::with_history(&path, Ok(Default::default())).unwrap();
    assert_eq!(now.items.len(), 1);
    assert!(matches!(now.items[0].event, Event::Command { .. }));
    drop(driver);

    let req: Value = serde_json::from_str(&line).unwrap();
    let updates =
        [json!({"sessionUpdate":"user_message_chunk","content":req["params"]["prompt"][0]})];
    let own = crate::manifest_records::replayed(crate::adapter::test_registry(), &updates, false);
    let history = results::with_history(&path, Ok(own)).unwrap();
    assert_eq!(
        history
            .items
            .iter()
            .filter(|s| matches!(s.event, Event::Command { .. }))
            .count(),
        1
    );
    assert!(!history
        .items
        .iter()
        .any(|s| matches!(s.event, Event::Notice { .. })));
    assert!(!path.exists());
}

#[test]
fn a_warning_stands_by_its_command_until_the_conversation_moves_on_or_it_expires() {
    use crate::integrated::{History, Said};
    let home = crate::scratch::Scratch::new("acp-warning");
    let path = results::file(&home, ANTIGRAVITY.name, "s");
    let mut driver = saved_driver(&home);
    driver.ran("c1", &command_result(true)).unwrap();
    driver.command_turn(None).unwrap();
    driver.before_prompt().unwrap()(&mut Vec::new()).unwrap();
    drop(driver);
    let mut entry = results::load(&path).unwrap().pop().unwrap();
    let at = entry["at"].as_u64().unwrap();
    let later = |event| Said {
        at: at + 1,
        model: None,
        event,
    };
    let history = |event| {
        results::with_history(
            &path,
            Ok(History {
                items: vec![later(event)],
                cut: false,
            }),
        )
        .unwrap()
    };
    let thread = history(Event::ReadsOnly { on: true });
    assert!(matches!(thread.items[0].event, Event::Command { .. }));
    assert!(matches!(thread.items[1].event, Event::Notice { .. }));
    assert!(matches!(thread.items[2].event, Event::ReadsOnly { .. }));
    assert_eq!(
        history(Event::message("later", MessageState::Sent, None))
            .items
            .len(),
        1
    );
    assert!(!path.exists());
    results::import(&path, std::slice::from_ref(&entry)).unwrap();
    let mut again = saved_driver(&home);
    again.message("m2", "go on", &[]).unwrap();
    again.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
    assert!(!path.exists());
    entry["warnedAt"] = 1.into();
    results::import(&path, &[entry]).unwrap();
    assert!(results::load(&path).unwrap().is_empty());
}

#[test]
fn unreadable_results_are_set_aside_once_and_the_next_command_goes() {
    let home = crate::scratch::Scratch::new("acp-unreadable");
    let path = results::file(&home, ANTIGRAVITY.name, "s");
    let mut driver = saved_driver(&home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "[{").unwrap();
    driver.ran("c1", &command_result(false)).unwrap();
    let history = || results::with_history(&path, Ok(Default::default())).unwrap();
    let first = history();
    assert!(first.items.iter().any(
        |s| matches!(&s.event, Event::Notice {message,..} if message.contains("unreadable-"))
    ));
    assert!(!history()
        .items
        .iter()
        .any(|s| matches!(s.event, Event::Notice { .. })));
    let aside = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().contains("unreadable-"))
        .unwrap();
    assert_eq!(std::fs::read_to_string(aside.path()).unwrap(), "[{");
    assert!(driver
        .message("m1", "explain", &[])
        .unwrap()
        .contains("check-build"));
}

#[test]
fn the_oldest_output_is_replaced_in_the_file_thread_and_prompt() {
    let home = crate::scratch::Scratch::new("acp-budget");
    let path = results::file(&home, ANTIGRAVITY.name, "s");
    let mut driver = saved_driver(&home);
    let big = "\u{1b}[32mok\u{1b}[0m \"a\\b\"\n".repeat(1_200);
    let mut ran = command_result(false);
    ran.stdout = &big;
    for n in 0..20 {
        driver.ran(&format!("c{n}"), &ran).unwrap();
    }
    assert!(std::fs::metadata(&path).unwrap().len() <= results::KEEP as u64);
    let history = results::with_history(&path, Ok(Default::default())).unwrap();
    assert!(
        matches!(&history.items[0].event, Event::Command { output: Some(out), .. } if out.contains("output was not kept"))
    );
    let req: Value = serde_json::from_str(&driver.message("m", "explain", &[]).unwrap()).unwrap();
    let blocks = &req["params"]["prompt"];
    assert!(blocks[0]["text"]
        .as_str()
        .unwrap()
        .contains("output was not kept"));
    assert!(blocks[19]["text"].as_str().unwrap().contains("[32mok"));
    assert_eq!(blocks[20]["text"], "explain");
}

#[test]
fn a_late_tool_update_cannot_confirm_the_next_prompt_before_a_failed_write() {
    let home = crate::scratch::Scratch::new("acp-late-result");
    let mut driver = saved_driver(&home);
    driver.message("m1", "hello", &[]).unwrap();
    driver.ran("c1", &command_result(false)).unwrap();
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"cancelled"},"id":3}"#);
    driver.message("m2", "next", &[]).unwrap();
    let before = driver.before_prompt().unwrap();
    update(
        &mut driver,
        r#"{"sessionUpdate":"tool_call_update","toolCallId":"old","status":"failed"}"#,
    );
    assert!(driver.pending_commands());
    assert!(before(&mut &mut [][..]).is_err());
    drop(driver);
    assert!(saved_driver(&home)
        .message("m3", "retry", &[])
        .unwrap()
        .contains("check-build"));
}

#[test]
fn a_worktree_keeps_its_main_scope_when_the_reporter_drops() {
    check_remote_scope(true);
}

#[test]
fn a_desktop_worktree_has_its_main_scope_for_a_remote_window() {
    check_remote_scope(false);
}

fn check_remote_scope(daemon: bool) {
    let temp = crate::scratch::Scratch::new("review-scope");
    let base = dunce::canonicalize(temp.path()).unwrap();
    let (main, linked) = (base.join("main"), base.join("linked"));
    let repo = git2::Repository::init(&main).unwrap();
    let sig = git2::Signature::now("Fixture", "test@example.org").unwrap();
    let tree = repo
        .find_tree(repo.index().unwrap().write_tree().unwrap())
        .unwrap();
    repo.commit(Some("HEAD"), &sig, &sig, "base", &tree, &[])
        .unwrap();
    repo.worktree("linked", &linked, None).unwrap();
    let hub = crate::hub::Hub::new(Default::default());
    let core = std::sync::Arc::new(crate::Core::with_store(
        hub.clone(),
        Some(base.join("home")),
        crate::adapter::Registry::for_test(vec![]),
        daemon,
    ));
    hub.know_core(&core);
    let client = hub.connect(Box::new(std::io::sink()), None, None).0;
    hub.serve(
        &core,
        client,
        crate::protocol::Request {
            id: 1,
            method: "plugin_projects".into(),
            params: json!({"paths":[main]}),
        },
    );
    let allowed = || {
        let mut driver = permission_driver(
            &linked,
            Some(crate::conversation_policy::Policy::AcceptEdits),
        );
        driver.projects = core.integrated.projects.clone();
        let params = permission_request(
            json!({"toolCallId":"a","kind":"edit","rawInput":{"path":main.join("src/a")}}),
        );
        decide_request(&mut driver, &params).writes.len() == 1
    };
    assert!(allowed(), "connected");
    hub.leave(client);
    assert!(allowed(), "after the reporter dropped");
}

#[test]
fn only_agent_text_without_error_markers_can_offer_a_command_live_or_replayed() {
    for error in [true, false] {
        let chunk = json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"`! test`"},"isError":error});
        let mut driver = in_turn();
        update(&mut driver, &chunk.to_string());
        let live = driver.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
        let history =
            crate::manifest_records::replayed(crate::adapter::test_registry(), &[chunk], false);
        let offers = |event: &Event| {
            matches!(
                event,
                Event::Text {
                    may_offer_command: true,
                    done: true,
                    ..
                }
            )
        };
        assert_eq!(live.events.iter().any(offers), !error);
        assert_eq!(history.items.iter().any(|item| offers(&item.event)), !error);
    }
}

#[test]
fn acp_harness_commands_and_failure_text_cannot_offer_a_command() {
    for (prompt, text) in [
        ("/context", "rules/a`! touch file`.md"),
        ("hello", "⚠ failure: `! touch file`"),
    ] {
        let mut d = driver();
        open(&mut d);
        d.message("m", prompt, &[]).unwrap();
        let reply =
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}});
        update(&mut d, &reply.to_string());
        let out = d.read(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
        assert!(out.events.iter().any(|e| matches!(
            e,
            Event::Text {
                done: true,
                may_offer_command: false,
                ..
            }
        )));
    }
}

#[test]
fn command_offers_wait_for_the_whole_acp_turn() {
    for reason in ["end_turn", "cancelled", "max_tokens", "refusal", "error"] {
        for (text, expected) in [
            ("`! whole`", true),
            ("~~~sh\n! cut", false),
            ("    ! indented", true),
        ] {
            let mut d = in_turn();
            let mut blocks = crate::api::phone_command_offers::Blocks::default();
            let mut read = |reading: Reading| {
                if reading.refuse_offers {
                    blocks.refuse_turn();
                }
                for event in reading.events {
                    blocks.observe(&event);
                }
                blocks.lines().count()
            };
            let chunk = |words| {
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":words}}).to_string()
            };
            assert_eq!(read(update(&mut d, &chunk("`! early`"))), 0);
            assert_eq!(
                read(update(
                    &mut d,
                    r#"{"sessionUpdate":"tool_call","toolCallId":"t","title":"x","kind":"read","status":"completed"}"#
                )),
                0
            );
            assert_eq!(read(update(&mut d, &chunk(text))), 0);
            let answer = if reason == "error" {
                json!({"jsonrpc":"2.0","id":3,"error":{"code":-32603,"message":"gone"}})
            } else {
                json!({"jsonrpc":"2.0","id":3,"result":{"stopReason":reason}})
            };
            assert_eq!(
                read(d.read(&answer.to_string())),
                if reason == "end_turn" {
                    1 + usize::from(expected)
                } else {
                    0
                },
                "{text} {reason}"
            );
        }
    }
}

#[test]
fn replay_offers_only_literal_model_text() {
    for (prompt, text) in [
        ("hello", "~~~\n! cut"),
        ("hello", "    ! unfinished"),
        ("/context", "`! synthetic`"),
        ("hello", "⚠ failure: `! warning`"),
    ] {
        let saved = crate::manifest_records::replayed(
            crate::adapter::test_registry(),
            &[
                json!({"sessionUpdate":"user_message_chunk","content":{"type":"text","text":prompt}}),
                json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"`! thought`"}}),
                json!({"sessionUpdate":"tool_call","toolCallId":"t","title":"`! title`","kind":"read","status":"completed","content":[{"type":"content","content":{"type":"text","text":"`! tool`"}}]}),
                json!({"sessionUpdate":"plan","entries":[{"content":"`! plan`","status":"pending"}]}),
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"resource","text":"`! resource`"}}),
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
            ],
            true,
        );
        let mut blocks = crate::api::phone_command_offers::Blocks::default();
        for item in saved.items {
            blocks.observe(&item.event);
        }
        assert_eq!(blocks.lines().count(), 0, "{text}");
    }
}
