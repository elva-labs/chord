//! Integrated sessions of an ACP agent end to end, against a stand-in for
//! it.
//!
//! The stand-in is a shell script on a PATH of its own, under the name of
//! the profile's binary, that plays a scenario a step a line as the
//! stand-ins for Claude Code and Codex do: `say` writes a line to its
//! stdout, `expect` reads its stdin until a line holds the given text,
//! `reply` writes a line with `@ID@` replaced by the id of the request last
//! expected, `sleep`, `exit` and `die` do what they say, `err` writes to
//! stderr, and `drain` reads until stdin closes. It writes its arguments,
//! its environment and every line it read beside the scenario.
//!
//! Its messages are those `agy acp` 1.5.20 wrote when run by hand, cut
//! down, and those ACP's published v1 schema describes where `agy` was not
//! seen to send them.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::acp_profiles::ANTIGRAVITY_ACP;
use crate::events::testing::{Recorder, Waits};
use crate::integrated::{control, send, start, stop, Control, Launch, Sessions, INTEGRATED_EVENT};
use crate::scratch::Scratch;

const STAND_IN: &str = r#"#!/bin/sh
dir=$(dirname "$FAKE_ACP_SCENARIO")
printf '%s\n' "$@" > "$dir/args"
env > "$dir/env"
exec 3<&0
id=
while IFS= read -r step || [ -n "$step" ]; do
  case "$step" in
    "say "*) printf '%s\n' "${step#say }" ;;
    "reply "*) printf '%s\n' "${step#reply }" | sed "s/@ID@/$id/g" ;;
    "expect "*)
      want=${step#expect }
      got=
      while IFS= read -r got <&3; do
        printf '%s\n' "$got" >> "$dir/stdin"
        case "$got" in *"$want"*) break ;; esac
      done
      id=$(printf '%s' "$got" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p') ;;
    "sleep "*) sleep "${step#sleep }" ;;
    "exit "*) exit "${step#exit }" ;;
    "die") kill -9 $$ ;;
    "err "*) printf '%s\n' "${step#err }" >&2 ;;
    "drain") while IFS= read -r got <&3; do printf '%s\n' "$got" >> "$dir/stdin"; done ;;
  esac
done < "$FAKE_ACP_SCENARIO"
"#;

const SESSION: &str = "c5c76b9e-ba98-42cc-8e7d-42ac00c4e199";

/// What `agy acp` 1.5.20 advertises, less its auth methods and the
/// capabilities it repeats in snake case.
const AGY_CAPS: &str = r#"{"loadSession":true,"promptCapabilities":{"image":true,"audio":false,"embeddedContext":true},"sessionCapabilities":{"resume":{},"close":{},"load":{},"list":{},"additionalDirectories":{}},"auth":{"logout":{}},"_meta":{"antigravity":{"tier":true,"systemPrompt":{"append":true}}}}"#;

/// An agent that loads a conversation and offers nothing more.
const LOAD_ONLY_CAPS: &str = r#"{"loadSession":true,"promptCapabilities":{"image":false}}"#;

/// The ids the driver gives its requests in a scenario that sends them in
/// this order.
const PROMPT: i64 = 3;
const SECOND_PROMPT: i64 = 4;

/// An agent that stops a turn for a prompt sent into it.
static ABORTING: Profile = Profile {
    name: "aborting",
    label: "Aborting agent",
    binary: "agy",
    args: &["acp"],
    env: &[],
    busy: Busy::Aborts,
    uses: Uses {
        resume: true,
        load: true,
        close: true,
    },
    meta: Meta {
        system_prompt_append: None,
    },
};

static ABORTING_ACP: Acp = Acp::new(&ABORTING);

fn handshake(caps: &str) -> String {
    [
        r#"expect "method":"initialize""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{{"protocolVersion":1,"agentCapabilities":{caps},"agentInfo":{{"name":"Antigravity ACP Server","version":"1.5.20"}},"authMethods":[]}}}}"#
        ),
    ]
    .join("\n")
}

/// The answer to `session/new`, `session/resume` or `session/load`, as
/// `agy` gives it, its lists cut down.
fn session_result() -> String {
    format!(
        r#"{{"sessionId":"{SESSION}","modes":{{"currentModeId":"default","availableModes":[{{"id":"default","name":"Default"}},{{"id":"plan","name":"Plan"}}]}},"configOptions":[{{"id":"model","name":"Model","category":"model","type":"select","currentValue":"gemini-4-neon","options":[{{"value":"gemini-4-neon","name":"Gemini 4 Neon"}}]}},{{"id":"thought_level","name":"Thinking Level","category":"thought_level","type":"select","currentValue":"high","options":[{{"value":"high","name":"High"}}]}}]}}"#
    )
}

fn opened() -> String {
    [
        handshake(AGY_CAPS),
        r#"expect "method":"session/new""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#,
            session_result()
        ),
    ]
    .join("\n")
}

fn update(update: &str) -> String {
    format!(
        r#"say {{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{SESSION}","update":{update}}}}}"#
    )
}

fn chunk(kind: &str, text: &str) -> String {
    update(&format!(
        r#"{{"sessionUpdate":"{kind}","content":{{"type":"text","text":"{text}"}}}}"#
    ))
}

/// The answer to the prompt of the id given.
fn stopped(id: i64, reason: &str) -> String {
    format!(r#"say {{"jsonrpc":"2.0","id":{id},"result":{{"stopReason":"{reason}"}}}}"#)
}

fn prompted() -> String {
    r#"expect "method":"session/prompt""#.to_string()
}

/// The end of a scenario: the agent is told to close the conversation
/// when the session stops, and reads until its stdin closes.
fn closed() -> String {
    [
        r#"expect "method":"session/close""#,
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{}}"#,
        "drain",
    ]
    .join("\n")
}

struct Harness {
    dir: Arc<Scratch>,
    sessions: Arc<Sessions>,
    recorder: Arc<Recorder>,
    id: String,
    waits: Waits,
}

fn start_on(
    name: &str,
    protocol: &'static Acp,
    scenario: &str,
    adjust: impl FnOnce(&mut Launch),
) -> Harness {
    let dir = Arc::new(Scratch::new(&format!("acp-{name}")));
    crate::executable::write(dir.join("agy"), STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_ACP_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
    ]);
    let recorder = Arc::new(Recorder::default());
    let sessions = Arc::new(Sessions::default());
    let mut launch = Launch {
        project: &dir,
        env: &vars,
        session: None,
        token: Some("the-token"),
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
        reads_only: false,
        home: None,
        extras: &crate::adapter::NO_EXTRAS,
    };
    adjust(&mut launch);
    let started = start(
        recorder.clone(),
        Arc::clone(&sessions),
        protocol,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    Harness {
        dir,
        sessions,
        recorder,
        id: started.id,
        waits: Waits::default(),
    }
}

fn begin(name: &str, scenario: &str) -> Harness {
    start_on(name, &ANTIGRAVITY_ACP, scenario, |_| {})
}

impl Harness {
    fn events(&self) -> Vec<Value> {
        self.recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, payload)| name == INTEGRATED_EVENT && payload["id"] == self.id)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    fn until(&self, what: impl Fn(&Value) -> bool) -> Vec<Value> {
        self.waits.until(|| self.events(), what)
    }

    fn until_type(&self, kind: &str) -> Vec<Value> {
        self.until(|event| event["type"] == kind)
    }

    fn stdin(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.join("stdin"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        self.stdin()
            .into_iter()
            .filter(|line| line["method"] == method)
            .collect()
    }

    /// The lines that answered the agent's requests, by request id.
    fn answers(&self) -> HashMap<String, Value> {
        self.stdin()
            .into_iter()
            .filter(|line| line.get("method").is_none() && line.get("id").is_some())
            .map(|line| (acp_id(&line["id"]), line))
            .collect()
    }

    fn send(&self, text: &str) -> String {
        let message = uuid::Uuid::new_v4().to_string();
        send(&self.sessions, &self.id, &message, text, &[]).unwrap();
        message
    }

    fn stop(&self) -> Value {
        stop(&self.sessions, &self.id).unwrap();
        self.until_type("ended").pop().unwrap()
    }
}

fn acp_id(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_string)
}

fn kinds(events: &[Value]) -> Vec<&str> {
    events
        .iter()
        .map(|event| event["type"].as_str().unwrap_or_default())
        .filter(|kind| *kind != "state")
        .collect()
}

fn of_type<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|event| event["type"] == kind)
        .collect()
}

#[test]
fn a_whole_turn_comes_through_with_text_a_tool_call_a_plan_and_usage() {
    let file = "/w/notes.txt";
    let scenario = [
        opened(),
        prompted(),
        update(
            r#"{"sessionUpdate":"available_commands_update","availableCommands":[{"name":"compact","description":"Compact the conversation now."},{"name":"goal","description":"Run until done.","input":{"hint":"the goal"}}]}"#,
        ),
        update(r#"{"sessionUpdate":"usage_update","used":0,"size":1048576}"#),
        update(r#"{"sessionUpdate":"session_info_update","title":"Edit the notes"}"#),
        chunk("agent_thought_chunk", "Looking "),
        chunk("agent_thought_chunk", "at it."),
        chunk("agent_message_chunk", "I will "),
        chunk("agent_message_chunk", "edit it."),
        update(&format!(
            r#"{{"sessionUpdate":"tool_call","toolCallId":"call-1","title":"Edit notes.txt","kind":"edit","status":"pending","locations":[{{"path":"{file}","line":2}}],"rawInput":{{"path":"{file}"}}}}"#
        )),
        update(&format!(
            r#"{{"sessionUpdate":"tool_call_update","toolCallId":"call-1","status":"completed","content":[{{"type":"diff","path":"{file}","oldText":"one\ntwo\nthree\n","newText":"one\n2\nthree\n"}},{{"type":"content","content":{{"type":"text","text":"Edited."}}}}]}}"#
        )),
        update(
            r#"{"sessionUpdate":"plan","entries":[{"content":"Edit","priority":"high","status":"completed"},{"content":"Check","priority":"low","status":"in_progress"},{"content":"Tell","priority":"low","status":"pending"}]}"#,
        ),
        chunk("agent_message_chunk", "Done."),
        update(r#"{"sessionUpdate":"usage_update","used":9292,"size":1048576}"#),
        format!(
            r#"say {{"jsonrpc":"2.0","id":{PROMPT},"result":{{"stopReason":"end_turn","usage":{{"inputTokens":9267,"outputTokens":25,"cachedReadTokens":100,"cachedWriteTokens":0,"thoughtTokens":23,"totalTokens":9392}}}}}}"#
        ),
        closed(),
    ]
    .join("\n");
    let h = begin("turn", &scenario);
    let ready = h.until_type("ready").pop().unwrap();
    assert_eq!(ready["sessionId"], SESSION);
    assert_eq!(ready["model"], "gemini-4-neon");
    assert_eq!(ready["mode"], "default");
    assert_eq!(ready["effort"], "high");
    assert_eq!(ready["version"], "1.5.20");
    let message = h.send("Change two to 2");
    let events = h.until_type("turnEnded");
    let from = events
        .iter()
        .position(|event| event["type"] == "turnStarted")
        .unwrap();
    let turn = &events[from..];
    assert_eq!(
        kinds(turn),
        [
            "turnStarted",
            "commands",
            "context",
            "agentTitled",
            "thinking",
            "thinking",
            "thinking",
            "text",
            "text",
            "text",
            "toolStarted",
            "toolInput",
            "toolFinished",
            "plan",
            "text",
            "context",
            "text",
            "turnEnded",
        ]
    );
    assert_eq!(turn[0]["messages"], json!([message]));
    assert_eq!(turn[1]["commands"][1]["name"], "goal");
    assert_eq!(turn[1]["commands"][1]["hint"], "the goal");
    assert_eq!(turn[2]["size"], 1048576);
    assert_eq!(turn[3]["title"], "Edit the notes");
    // Pieces as they come, then the block whole.
    assert_eq!(turn[6]["text"], "Looking at it.");
    assert_eq!(turn[6]["done"], true);
    assert_eq!(turn[9]["text"], "I will edit it.");
    assert_eq!(turn[9]["block"], turn[7]["block"]);
    assert_ne!(turn[9]["block"], turn[6]["block"]);
    assert_eq!(turn[10]["name"], "Edit notes.txt");
    assert_eq!(turn[10]["kind"], "edit");
    assert_eq!(
        turn[11]["input"],
        json!({"path": file, "locations": [{"path": file, "line": 2}]})
    );
    let finished = &turn[12];
    assert_eq!(finished["output"], "Edited.");
    assert_eq!(finished["error"], false);
    assert_eq!(
        finished["changes"],
        json!([{
            "path": file,
            "kind": "update",
            "to": null,
            "hunks": [{
                "oldStart": 1, "oldLines": 3, "newStart": 1, "newLines": 3,
                "lines": [" one", "-two", "+2", " three"],
            }],
            "content": null,
            "truncated": false,
        }])
    );
    assert_eq!(
        turn[13]["steps"],
        json!([
            {"text": "Edit", "status": "done"},
            {"text": "Check", "status": "active"},
            {"text": "Tell", "status": "pending"},
        ])
    );
    assert_eq!(turn[16]["text"], "Done.");
    assert_eq!(turn[16]["done"], true);
    let ended = &turn[17];
    assert_eq!(ended["outcome"], "done");
    assert_eq!(ended["error"], Value::Null);
    assert_eq!(
        ended["usage"],
        json!({"inputTokens": 9367, "cachedTokens": 100, "outputTokens": 25, "reasoningTokens": 23})
    );

    // What the client said: no file system and no terminal offered, the
    // conversation opened in the session's folder, the message as text.
    let init = &h.sent("initialize")[0];
    assert_eq!(init["jsonrpc"], "2.0");
    assert_eq!(init["params"]["protocolVersion"], 1);
    assert_eq!(
        init["params"]["clientCapabilities"],
        json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false})
    );
    let new = &h.sent("session/new")[0];
    assert_eq!(new["params"]["cwd"], h.dir.to_string_lossy().to_string());
    assert_eq!(new["params"]["mcpServers"], json!([]));
    let prompt = &h.sent("session/prompt")[0];
    assert_eq!(prompt["id"], PROMPT);
    assert_eq!(
        prompt["params"],
        json!({"sessionId": SESSION, "prompt": [{"type": "text", "text": "Change two to 2"}]})
    );
    let args = std::fs::read_to_string(h.dir.join("args")).unwrap();
    assert_eq!(args.trim(), "acp");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    assert!(env.contains("CHORD_SESSION=the-token"), "{env}");
    assert!(env.contains("AGY_CLI_DISABLE_AUTO_UPDATE=true"), "{env}");

    // Stopping tells the agent to close the conversation first.
    let ended = h.stop();
    assert_eq!(ended["clean"], true);
    assert_eq!(
        h.sent("session/close")[0]["params"],
        json!({"sessionId": SESSION})
    );
}

#[test]
fn a_conversation_goes_on_by_resume_where_the_agent_offers_it() {
    let scenario = [
        handshake(AGY_CAPS),
        r#"expect "method":"session/resume""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#,
            session_result()
        ),
        update(r#"{"sessionUpdate":"session_info_update","title":"Earlier"}"#),
        closed(),
    ]
    .join("\n");
    let h = start_on("resume", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.resume = true;
        launch.session = Some(SESSION);
    });
    let ready = h.until_type("ready").pop().unwrap();
    assert_eq!(ready["sessionId"], SESSION);
    assert_eq!(
        h.until_type("agentTitled").pop().unwrap()["title"],
        "Earlier"
    );
    let resumed = &h.sent("session/resume")[0];
    assert_eq!(resumed["params"]["sessionId"], SESSION);
    assert_eq!(
        resumed["params"]["cwd"],
        h.dir.to_string_lossy().to_string()
    );
    assert!(h.sent("session/load").is_empty());
    h.stop();
}

#[test]
fn a_conversation_goes_on_by_load_and_its_history_sent_again_is_passed_over() {
    let scenario = [
        handshake(LOAD_ONLY_CAPS),
        r#"expect "method":"session/load""#.to_string(),
        chunk("user_message_chunk", "Earlier question"),
        chunk("agent_message_chunk", "Earlier answer"),
        update(r#"{"sessionUpdate":"tool_call","toolCallId":"old","title":"ls","kind":"execute","status":"completed"}"#),
        // `agy` answers a load with the session's id, where ACP's schema
        // has no field.
        format!(r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{{"sessionId":"{SESSION}"}}}}"#),
        update(r#"{"sessionUpdate":"usage_update","used":9292,"size":1048576}"#),
        prompted(),
        chunk("agent_message_chunk", "Now"),
        stopped(PROMPT, "end_turn"),
        // An agent that does not advertise close is not asked to.
        "drain".to_string(),
    ]
    .join("\n");
    let h = start_on("load", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.resume = true;
        launch.session = Some(SESSION);
    });
    let events = h.until_type("ready");
    assert_eq!(kinds(&events), ["ready"]);
    h.until_type("context");
    h.send("Go on");
    let events = h.until_type("turnEnded");
    assert_eq!(
        kinds(&events),
        [
            "ready",
            "context",
            "message",
            "turnStarted",
            "text",
            "text",
            "turnEnded"
        ]
    );
    assert!(!events.iter().any(|event| event["text"]
        .as_str()
        .is_some_and(|text| text.starts_with("Earlier"))));
    assert_eq!(h.sent("session/load")[0]["params"]["sessionId"], SESSION);
    assert_eq!(h.stop()["clean"], true);
    assert!(h.sent("session/close").is_empty());
}

#[test]
fn an_interrupt_cancels_the_turn_and_the_turn_ends_as_interrupted() {
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "Working"),
        r#"expect "method":"session/cancel""#.to_string(),
        update(r#"{"sessionUpdate":"tool_call_update","toolCallId":"never-started","status":"failed"}"#),
        stopped(PROMPT, "cancelled"),
        closed(),
    ]
    .join("\n");
    let h = begin("cancel", &scenario);
    h.until_type("ready");
    h.send("Do a long thing");
    h.until_type("text");
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let ended = h.until_type("turnEnded").pop().unwrap();
    assert_eq!(ended["outcome"], "interrupted");
    assert_eq!(
        h.sent("session/cancel")[0]["params"],
        json!({"sessionId": SESSION})
    );
    h.stop();
}

#[test]
fn a_message_sent_now_steers_the_running_turn_of_an_agent_that_steers() {
    // As `agy` steers: the running prompt is answered the moment the next
    // one arrives, and the turn goes on under the next, whose answer ends
    // it.
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "First"),
        prompted(),
        format!(
            r#"say {{"jsonrpc":"2.0","result":{{"stopReason":"end_turn","usage":{{"inputTokens":100,"outputTokens":10,"cachedReadTokens":0,"cachedWriteTokens":0,"thoughtTokens":4,"totalTokens":110}}}},"id":{PROMPT}}}"#
        ),
        chunk("agent_message_chunk", " and second"),
        format!(
            r#"say {{"jsonrpc":"2.0","result":{{"stopReason":"end_turn","usage":{{"inputTokens":6764,"outputTokens":3403,"cachedReadTokens":25454,"cachedWriteTokens":0,"thoughtTokens":693,"totalTokens":35621}}}},"id":{SECOND_PROMPT}}}"#
        ),
        closed(),
    ]
    .join("\n");
    let h = begin("steers", &scenario);
    h.until_type("ready");
    let first = h.send("First");
    h.until_type("text");
    let second = h.send("Second");
    h.until(|event| event["message"] == second.as_str() && event["state"] == "queued");
    let reply = control(&h.sessions, &h.id, &Control::SendNow).unwrap();
    assert_eq!(reply, json!({"sendNow": "delivering"}));
    let all = h.until_type("turnEnded");
    let taken = all
        .iter()
        .filter(|event| event["message"] == second.as_str() && event["state"] == "taken")
        .count();
    assert_eq!(taken, 1, "{all:#?}");
    assert_eq!(of_type(&all, "turnStarted").len(), 1);
    assert_eq!(of_type(&all, "turnStarted")[0]["messages"], json!([first]));
    let ended = of_type(&all, "turnEnded");
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0]["outcome"], "done");
    // Both prompts' usage, the cache among the input.
    assert_eq!(
        ended[0]["usage"],
        json!({"inputTokens": 100 + 6764 + 25454, "cachedTokens": 25454, "outputTokens": 3413, "reasoningTokens": 697})
    );
    let prompts = h.sent("session/prompt");
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[1]["params"]["prompt"][0]["text"], "Second");
    assert!(h.sent("session/cancel").is_empty());
    h.stop();
}

#[test]
fn a_message_sent_now_stops_the_turn_and_follows_it_for_an_agent_that_aborts() {
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "First"),
        r#"expect "method":"session/cancel""#.to_string(),
        stopped(PROMPT, "cancelled"),
        prompted(),
        chunk("agent_message_chunk", "Second"),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = start_on("aborts", &ABORTING_ACP, &scenario, |_| {});
    h.until_type("ready");
    let first = h.send("First");
    h.until_type("text");
    let second = h.send("Second");
    h.until(|event| event["message"] == second.as_str() && event["state"] == "queued");
    let reply = control(&h.sessions, &h.id, &Control::SendNow).unwrap();
    assert_eq!(reply, json!({"sendNow": "delivering"}));
    let events = h.until(|event| event["type"] == "turnEnded" && event["outcome"] == "done");
    let turns: Vec<_> = events
        .iter()
        .filter(|event| event["type"] == "turnStarted" || event["type"] == "turnEnded")
        .map(|event| {
            (
                event["type"].clone(),
                event["messages"].clone(),
                event["outcome"].clone(),
            )
        })
        .collect();
    assert_eq!(
        turns,
        [
            (json!("turnStarted"), json!([first]), Value::Null),
            (json!("turnEnded"), Value::Null, json!("interrupted")),
            (json!("turnStarted"), json!([second]), Value::Null),
            (json!("turnEnded"), Value::Null, json!("done")),
        ]
    );
    let prompts = h.sent("session/prompt");
    assert_eq!(prompts.len(), 2);
    assert_eq!(prompts[1]["id"], SECOND_PROMPT);
    h.stop();
}

#[test]
fn an_unknown_update_kind_and_a_line_that_is_no_message_leave_the_turn_going() {
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "Before"),
        update(r#"{"sessionUpdate":"hologram","frames":3}"#),
        r#"say {"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"#.to_string(),
        "say Loading model…".to_string(),
        "say [1,2,3]".to_string(),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"plan"}"#),
        // Another session's news is not this one's.
        r#"say {"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"other","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Elsewhere"}}}}"#.to_string(),
        r#"say {"jsonrpc":"2.0","method":"_agy/progress","params":{}}"#.to_string(),
        r#"say {"jsonrpc":"2.0","id":99,"result":{}}"#.to_string(),
        chunk("agent_message_chunk", " after"),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("unknown", &scenario);
    h.until_type("ready");
    h.send("Go");
    let events = h.until_type("turnEnded");
    let texts: Vec<_> = of_type(&events, "text")
        .into_iter()
        .map(|event| (event["text"].as_str().unwrap(), event["done"] == true))
        .collect();
    assert_eq!(
        texts,
        [("Before", false), (" after", false), ("Before after", true)]
    );
    assert_eq!(events.last().unwrap()["outcome"], "done");
    assert!(of_type(&events, "error").is_empty(), "{events:#?}");
    h.stop();
}

#[test]
fn the_agent_dying_mid_turn_fails_the_turn_and_says_so() {
    let scenario = [
        opened(),
        prompted(),
        update(r#"{"sessionUpdate":"tool_call","toolCallId":"run","title":"make","kind":"execute","status":"in_progress"}"#),
        chunk("agent_message_chunk", "half"),
        "err panic: runtime error".to_string(),
        "die".to_string(),
    ]
    .join("\n");
    let h = begin("dies", &scenario);
    h.until_type("ready");
    h.send("Go");
    let events = h.until_type("ended");
    let n = events.len();
    assert_eq!(
        kinds(&events[n - 4..]),
        ["toolFinished", "turnEnded", "error", "ended"]
    );
    assert_eq!(events[n - 4]["error"], true);
    assert_eq!(events[n - 3]["outcome"], "failed");
    assert_eq!(events[n - 2]["kind"], "process");
    let said = events[n - 2]["message"].as_str().unwrap();
    assert!(
        said.starts_with("antigravity was ended by a signal"),
        "{said}"
    );
    assert!(said.contains("panic: runtime error"), "{said}");
    assert_eq!(events[n - 1]["clean"], false);
    assert!(!h.sessions.holds(&h.id));
}

#[test]
fn a_permission_request_is_refused_and_any_other_request_is_not_handled() {
    let scenario = [
        opened(),
        prompted(),
        // As `agy` asks: its id a string, written last.
        format!(
            r#"say {{"jsonrpc":"2.0","method":"session/request_permission","params":{{"sessionId":"{SESSION}","toolCall":{{"sessionUpdate":"tool_call","toolCallId":"t1","name":"write_file","args":{{"Content":"hi","Path":"/w/p.txt"}},"status":"pending","kind":"edit","title":"File p.txt","locations":[{{"path":"/w/p.txt"}}],"content":[{{"type":"diff","path":"/w/p.txt","newText":"hi"}}]}},"options":[{{"optionId":"allow","name":"Allow","kind":"allow_once"}},{{"optionId":"deny","name":"Deny","kind":"reject_once"}}]}},"id":"1"}}"#
        ),
        r#"expect "id":"1""#.to_string(),
        format!(
            r#"say {{"jsonrpc":"2.0","id":"perm-2","method":"session/request_permission","params":{{"sessionId":"{SESSION}","toolCall":{{"toolCallId":"t3","title":"Run rm -rf build"}},"options":[{{"optionId":"yes","name":"Allow","kind":"allow_once"}},{{"optionId":"always","name":"Always","kind":"allow_always"}},{{"optionId":"never","name":"Never","kind":"reject_always"}},{{"optionId":"no","name":"Deny","kind":"reject_once"}}]}}}}"#
        ),
        r#"expect "id":"perm-2""#.to_string(),
        format!(
            r#"say {{"jsonrpc":"2.0","id":7,"method":"session/request_permission","params":{{"sessionId":"{SESSION}","toolCall":{{"toolCallId":"t2"}},"options":[{{"optionId":"yes","name":"Allow","kind":"allow_once"}}]}}}}"#
        ),
        r#"expect "id":7"#.to_string(),
        format!(
            r#"say {{"jsonrpc":"2.0","id":8,"method":"fs/read_text_file","params":{{"sessionId":"{SESSION}","path":"/etc/hosts"}}}}"#
        ),
        r#"expect "id":8"#.to_string(),
        r#"say {"jsonrpc":"2.0","id":{"odd":true},"method":"terminal/create","params":{}}"#.to_string(),
        r#"expect "id":null"#.to_string(),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("permission", &scenario);
    h.until_type("ready");
    h.send("Clean up");
    let events = h.until_type("turnEnded");
    let answers = h.answers();
    assert_eq!(
        answers["1"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
    assert_eq!(
        answers["perm-2"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "no"}})
    );
    assert_eq!(
        answers["7"]["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    assert_eq!(answers["8"]["error"]["code"], -32601);
    assert_eq!(answers["null"]["error"]["code"], -32600);
    // Said once, and the rest counted as the turn ends.
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 2);
    assert!(notices[0]["message"]
        .as_str()
        .unwrap()
        .contains("File p.txt"));
    assert!(notices[1]["message"].as_str().unwrap().contains("2 more"));
    assert!(of_type(&events, "permissionAsked").is_empty());
    h.stop();
}

/// A session whose handshake or opening the agent answers with an error
/// ends with that error said once.
fn refused_start(name: &str, scenario: &str, resume: bool) -> (Value, Vec<Value>) {
    let h = start_on(name, &ANTIGRAVITY_ACP, scenario, |launch| {
        if resume {
            launch.resume = true;
            launch.session = Some(SESSION);
        }
    });
    let events = h.until_type("ended");
    assert!(of_type(&events, "ready").is_empty(), "{events:#?}");
    let errors: Vec<Value> = of_type(&events, "error").into_iter().cloned().collect();
    assert_eq!(errors.len(), 1, "{events:#?}");
    (errors[0].clone(), h.stdin())
}

fn error_reply(code: i64, message: &str) -> String {
    format!(
        r#"reply {{"jsonrpc":"2.0","id":@ID@,"error":{{"code":{code},"message":"{message}"}}}}"#
    )
}

#[test]
fn an_error_answer_to_initialize_ends_the_session_as_not_signed_in_where_it_says_so() {
    let scenario = [
        r#"expect "method":"initialize""#.to_string(),
        error_reply(-32000, "Authentication required"),
        "drain".to_string(),
    ]
    .join("\n");
    let (error, _) = refused_start("init-auth", &scenario, false);
    assert_eq!(error["kind"], "notLoggedIn");
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("Authentication required"));

    let scenario = [
        r#"expect "method":"initialize""#.to_string(),
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"protocolVersion":2}}"#.to_string(),
        "drain".to_string(),
    ]
    .join("\n");
    let (error, stdin) = refused_start("init-version", &scenario, false);
    assert_eq!(error["kind"], "protocol");
    assert!(error["message"].as_str().unwrap().contains("version 2"));
    assert!(!stdin.iter().any(|line| line["method"] == "session/new"));
}

#[test]
fn an_error_answer_to_each_opening_ends_the_session_with_the_agent_s_words() {
    let new = [
        handshake(AGY_CAPS),
        r#"expect "method":"session/new""#.to_string(),
        error_reply(-32603, "no workspace"),
        "drain".to_string(),
    ]
    .join("\n");
    let (error, _) = refused_start("new-error", &new, false);
    assert_eq!(error["kind"], "agent");
    assert_eq!(
        error["message"],
        "Antigravity CLI could not start a conversation: no workspace"
    );

    let resume = [
        handshake(AGY_CAPS),
        r#"expect "method":"session/resume""#.to_string(),
        error_reply(-32002, "conversation not found"),
        "drain".to_string(),
    ]
    .join("\n");
    let (error, _) = refused_start("resume-error", &resume, true);
    assert_eq!(error["kind"], "agent");
    assert_eq!(
        error["message"],
        "Antigravity CLI does not have this conversation: conversation not found"
    );

    let load = [
        handshake(LOAD_ONLY_CAPS),
        r#"expect "method":"session/load""#.to_string(),
        error_reply(-32000, "Authentication required"),
        "drain".to_string(),
    ]
    .join("\n");
    let (error, _) = refused_start("load-error", &load, true);
    assert_eq!(error["kind"], "notLoggedIn");

    // An agent that can neither resume nor load is not asked to.
    let neither = [handshake(r#"{"loadSession":false}"#), "drain".to_string()].join("\n");
    let (error, stdin) = refused_start("cannot-resume", &neither, true);
    assert_eq!(error["kind"], "agent");
    assert_eq!(stdin.len(), 1, "{stdin:#?}");
}

#[test]
fn an_error_answer_to_a_prompt_drops_the_message_or_fails_the_turn() {
    let scenario = [
        opened(),
        prompted(),
        format!(
            r#"say {{"jsonrpc":"2.0","id":{PROMPT},"error":{{"code":-32603,"message":"quota exhausted"}}}}"#
        ),
        prompted(),
        chunk("agent_message_chunk", "Partly"),
        format!(
            r#"say {{"jsonrpc":"2.0","id":{SECOND_PROMPT},"error":{{"code":-32603,"message":"stream broke"}}}}"#
        ),
        r#"expect "method":"session/close""#.to_string(),
        error_reply(-32601, "Method not found"),
        "drain".to_string(),
    ]
    .join("\n");
    let h = begin("prompt-error", &scenario);
    h.until_type("ready");
    let first = h.send("One");
    let dropped = h
        .until(|event| event["message"] == first.as_str() && event["state"] == "dropped")
        .pop()
        .unwrap();
    assert_eq!(dropped["error"], "quota exhausted");
    h.send("Two");
    let events = h.until_type("turnEnded");
    let ended = events.last().unwrap();
    assert_eq!(ended["outcome"], "failed");
    assert_eq!(ended["error"], "stream broke");
    assert_eq!(of_type(&events, "turnStarted").len(), 1);
    // An error answer to close changes nothing about the end.
    assert_eq!(h.stop()["clean"], true);
    assert_eq!(h.sent("session/close").len(), 1);
}

/// One real turn of Antigravity CLI through the driver, run by hand with
/// `agy` signed in: `cargo test -p chord-core --lib real_agy -- --ignored`.
#[test]
#[ignore = "runs the real agy, signed in, and spends a model turn"]
fn real_agy_takes_a_turn_and_closes() {
    let dir = Scratch::new("acp-real-agy");
    let vars: HashMap<String, String> = std::env::vars().collect();
    let recorder = Arc::new(Recorder::default());
    let sessions = Arc::new(Sessions::default());
    let launch = Launch {
        project: &dir,
        env: &vars,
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
        reads_only: false,
        home: None,
        extras: &crate::adapter::NO_EXTRAS,
    };
    let started = start(
        recorder.clone(),
        Arc::clone(&sessions),
        &ANTIGRAVITY_ACP,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    let h = Harness {
        dir: Arc::new(dir),
        sessions,
        recorder,
        id: started.id,
        waits: Waits::default(),
    };
    let ready = h.until_type("ready").pop().unwrap();
    eprintln!("ready: {ready}");
    h.send("Reply with the single word: pong");
    let events = h.until_type("turnEnded");
    for event in &events {
        eprintln!("{event}");
    }
    let ended = events.last().unwrap();
    assert_eq!(ended["outcome"], "done", "{events:#?}");
    assert!(of_type(&events, "text")
        .iter()
        .any(|event| event["done"] == true
            && event["text"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("pong")));
    assert_eq!(h.stop()["clean"], true);
}
