//! The driver's reading of lines it is handed one at a time, for what the
//! stand-in cannot easily make: lines too long to read.

use super::*;
use crate::acp_profiles::ANTIGRAVITY;
use crate::adapter::NO_EXTRAS;

fn launch(env: &HashMap<String, String>) -> Launch<'_> {
    Launch {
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
        reads_only: false,
        home: None,
        extras: &NO_EXTRAS,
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

/// A driver with a conversation open and a turn running, its prompt the
/// third request.
fn in_turn() -> AcpDriver {
    let mut driver = driver();
    open(&mut driver);
    driver.message("m1", "hello", &[]).unwrap();
    driver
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

fn update(driver: &mut AcpDriver, update: &str) -> Reading {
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
    ..crate::acp_profiles::ANTIGRAVITY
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
    let mut notices = vec![];
    for id in 1..=3 {
        let out = driver.read(&format!(
            r#"{{"jsonrpc":"2.0","method":"session/request_permission","params":{{"sessionId":"s","toolCall":{{"toolCallId":"t{id}","title":"{long_title}"}},"options":[]}},"id":"{id}"}}"#
        ));
        assert_eq!(out.writes.len(), 1);
        notices.extend(out.events);
    }
    assert_eq!(notices.len(), 1);
    let Event::Notice { message, .. } = &notices[0] else {
        panic!("a notice");
    };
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
    },
    ..crate::acp_profiles::ANTIGRAVITY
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

fn run_held(label: &str) -> crate::scratch::Scratch {
    let (home, _folder) =
        crate::run::tests::started(label, crate::team::QUICK_FIX, &[("rev", "Reviewer", true)]);
    home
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
        matches!(&out.events[..], [Event::Notice { message, .. }] if message.starts_with("Handing over is held: ")),
        "{:?}",
        out.events
    );
    let out = ask(&mut driver, 2, "git status");
    assert!(out.writes.is_empty());
    assert!(matches!(&out.events[..], [Event::PermissionAsked { .. }]));
}

#[test]
fn a_mode_that_runs_commands_unasked_while_the_run_holds_a_push_is_warned_of_once() {
    let home = run_held("acp-unheld");
    let mut driver = driver();
    open(&mut driver);
    driver.config.options(&json!([
        {"id": "mode", "category": "mode", "type": "select", "currentValue": "auto",
         "options": [{"value": "default"}, {"value": "auto"}]}
    ]));
    driver.run = Some((home.to_path_buf(), "lead".into()));
    let warned = |driver: &mut AcpDriver| {
        let out = said(driver);
        out.events
            .iter()
            .filter(|event| matches!(event, Event::Notice { message, .. } if message.contains("cannot hold a push back")))
            .count()
    };
    driver.message("m1", "hello", &[]).unwrap();
    assert_eq!(warned(&mut driver), 1);
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":3}"#);
    // The run went on to hold its stop in the turn; the next is not warned.
    driver.read(r#"{"jsonrpc":"2.0","result":{"stopReason":"end_turn"},"id":4}"#);
    driver.message("m2", "again", &[]).unwrap();
    assert_eq!(warned(&mut driver), 0);
}

/// Antigravity CLI's description says what its driver and records do: a
/// compact asked of a conversation is refused exactly where
/// `compacts_when_asked` is false; going back is refused, and the records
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
        &crate::antigravity::ANTIGRAVITY_HARNESS,
        home.path(),
        None,
        &vars,
        &held,
    );
    let points = crate::records::ANTIGRAVITY_RECORDS
        .points(&ctx, Path::new("/w"), None, "s")
        .unwrap();
    assert_eq!(points.points.is_empty(), !caps.goes_back);
}
