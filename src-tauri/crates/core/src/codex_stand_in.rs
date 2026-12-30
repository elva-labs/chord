//! Integrated sessions of Codex end to end, against a stand-in for
//! `codex app-server`.
//!
//! The stand-in is a shell script on a PATH of its own that plays a
//! scenario a step a line, as the one for Claude Code does: `say` writes a
//! line to its stdout, `expect` reads its stdin until a line holds the
//! given text, `reply` writes a line with `@ID@` replaced by the id of the
//! request last expected, `has` ends with code 1 unless the line last
//! expected holds the given text, `lacks` where it does, `sleep`, `exit`
//! and `die` do what they say, `drain` reads until stdin closes, `err` writes a line to stderr, `bg`
//! runs a command in the background, `shell`
//! runs one in the background in a process group of its own, as Codex runs
//! a command of the user's, and `await` waits until a file of that name is
//! beside the scenario. It
//! writes its arguments, its environment and every line it read beside the
//! scenario, for the tests to look at.
//!
//! The real `codex app-server` is run once, by hand, against a scripted
//! model server: see the ignored test at the end.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;
use crate::codex_app_server::CODEX_APP_SERVER;
use crate::events::testing::{Recorder, Waits};
use crate::scratch::Scratch;

const STAND_IN: &str = r#"#!/bin/sh
dir=$(dirname "$FAKE_CODEX_SCENARIO")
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
    "has "*) case "$got" in *"${step#has }"*) ;; *) exit 1 ;; esac ;;
    "lacks "*) case "$got" in *"${step#lacks }"*) exit 1 ;; esac ;;
    "sleep "*) sleep "${step#sleep }" ;;
    "exit "*) exit "${step#exit }" ;;
    "die") kill -9 $$ ;;
    "err "*) printf '%s\n' "${step#err }" >&2 ;;
    "bg "*) sh -c "${step#bg }" & ;;
    # Job control would give the job a group only where the shell allows it
    # without a terminal, which dash does not; perl makes the group, then
    # becomes the command's shell under the same pid.
    "shell "*) perl -e 'setpgrp(0, 0); exec @ARGV' sh -c "${step#shell }" & ;;
    "await "*) while [ ! -e "$dir/${step#await }" ]; do sleep 0.05; done ;;
    "drain") while IFS= read -r got <&3; do printf '%s\n' "$got" >> "$dir/stdin"; done ;;
  esac
done < "$FAKE_CODEX_SCENARIO"
"#;

const THREAD: &str = "019a0000-0000-7000-8000-000000000001";

/// The handshake every scenario starts with, the account given.
fn opening(account: &str) -> String {
    [
        r#"expect "method":"initialize","#,
        r#"reply {"id":@ID@,"result":{"userAgent":"chord/0.169.0 (stand-in)","codexHome":"/h","platformFamily":"unix","platformOs":"macos"}}"#,
        r#"expect "method":"initialized""#,
        r#"expect "method":"account/read""#,
        &format!(r#"reply {{"id":@ID@,"result":{account}}}"#),
        r#"expect "method":"model/list""#,
        r#"reply {"id":@ID@,"result":{"data":[{"id":"gpt-a","model":"gpt-a","displayName":"GPT A","hidden":false,"defaultReasoningEffort":"medium","supportedReasoningEfforts":[{"reasoningEffort":"low","description":""},{"reasoningEffort":"medium","description":""}]},{"id":"gpt-b","model":"gpt-b","displayName":"GPT B","hidden":false,"defaultReasoningEffort":"high","supportedReasoningEfforts":[{"reasoningEffort":"high","description":""}]}]}}"#,
        r#"expect "method":"config/read""#,
        r#"reply {"id":@ID@,"result":{"config":{},"origins":{}}}"#,
        r#"expect "method":"thread/"#,
        &format!(
            r#"reply {{"id":@ID@,"result":{{"thread":{{"id":"{THREAD}","historyMode":"paginated","preview":"","turns":[]}},"model":"gpt-a","modelProvider":"openai","reasoningEffort":"medium","approvalPolicy":"on-request","approvalsReviewer":"user","sandbox":{{"type":"workspaceWrite"}},"cwd":"/w"}}}}"#
        ),
    ]
    .join("\n")
}

fn ready_scenario() -> String {
    opening(
        r#"{"account":{"type":"chatgpt","email":null,"planType":"plus"},"requiresOpenaiAuth":true}"#,
    )
}

/// The agent taking the message last read as the turn given.
fn take(turn: &str) -> String {
    [
        r#"expect "method":"turn/start""#.to_string(),
        format!(r#"reply {{"id":@ID@,"result":{{"turn":{{"id":"{turn}","status":"inProgress","items":[]}}}}}}"#),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"{turn}","status":"inProgress","items":[]}}}}"#)),
    ]
    .join("\n")
}

fn notify(method: &str, params: &str) -> String {
    format!(r#"say {{"method":"{method}","params":{params}}}"#)
}

fn item(method: &str, turn: &str, item: &str) -> String {
    notify(
        method,
        &format!(r#"{{"threadId":"{THREAD}","turnId":"{turn}","item":{item}}}"#),
    )
}

fn done(turn: &str, status: &str) -> String {
    notify(
        "turn/completed",
        &format!(
            r#"{{"threadId":"{THREAD}","turn":{{"id":"{turn}","status":"{status}","items":[],"durationMs":5,"error":null}}}}"#
        ),
    )
}

/// A conversation of one turn, for the suite every harness is run through:
/// the stand-in under `binary` in `dir` with a scenario that opens, takes
/// one message, ends its turn and reads until it is stopped, and the
/// environment that finds them. It ends at once where the thread it was
/// asked to start or resume does not hold what it was `given`.
pub(crate) fn one_turn(
    dir: &std::path::Path,
    binary: &str,
    given: &crate::harness_conformance::Given,
) -> HashMap<String, String> {
    let mut checks = vec![r#"expect "method":"thread/"#.to_string()];
    match given.resume {
        Some(id) => checks.extend([
            r#"has "method":"thread/resume""#.to_string(),
            format!(r#"has "threadId":"{id}""#),
        ]),
        None => checks.push(r#"has "method":"thread/start""#.to_string()),
    }
    if let Some(model) = given.model {
        checks.push(format!(r#"has "model":"{model}""#));
    }
    if given.unsaid.is_some() {
        checks.push(r#"lacks "model":"#.to_string());
    }
    if let Some(mode) = given.mode {
        let (approval, sandbox, _) = crate::codex_app_server::mode_flags(mode)
            .unwrap_or_else(|| panic!("Codex has no mode {mode}"));
        checks.extend([
            format!(r#"has "approvalPolicy":"{approval}""#),
            format!(r#"has "sandbox":"{sandbox}""#),
        ]);
    }
    let opened = ready_scenario().replace(r#"expect "method":"thread/"#, &checks.join("\n"));
    let scenario = [
        opened,
        take("turn-1"),
        item(
            "item/completed",
            "turn-1",
            r#"{"type":"agentMessage","id":"msg","text":"pong"}"#,
        ),
        done("turn-1", "completed"),
        "drain".to_string(),
    ]
    .join("\n");
    let scenario = match given.resume {
        Some(id) => scenario.replace(THREAD, id),
        None => scenario,
    };
    crate::executable::write(dir.join(binary), STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CODEX_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
    ])
}

struct Harness {
    dir: Arc<Scratch>,
    sessions: Arc<Sessions>,
    recorder: Arc<Recorder>,
    id: String,
    waits: Waits,
}

fn start(name: &str, scenario: &str) -> Harness {
    start_with(name, scenario, |_| {})
}

fn start_with(name: &str, scenario: &str, adjust: impl FnOnce(&mut Launch)) -> Harness {
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn crate::events::Sink> = recorder.clone();
    start_on(
        name,
        scenario,
        adjust,
        Arc::new(Sessions::default()),
        sink,
        recorder,
    )
}

/// A session started as [`start_with`] does, among `sessions`, its events
/// told to `sink`, of which `recorder` hears what the test looks at.
fn start_on(
    name: &str,
    scenario: &str,
    adjust: impl FnOnce(&mut Launch),
    sessions: Arc<Sessions>,
    sink: Arc<dyn crate::events::Sink>,
    recorder: Arc<Recorder>,
) -> Harness {
    let dir = Arc::new(Scratch::new(&format!("codex-{name}")));
    let codex = dir.join("codex");
    crate::executable::write(&codex, STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CODEX_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
        ("CHORD_SESSION".to_string(), "the-parent".to_string()),
    ]);
    let mut launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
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
        fork: None,
        reads_only: false,
        home: None,
        start: &crate::adapter::NO_START,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    adjust(&mut launch);
    let started = super::start(
        sink,
        Arc::clone(&sessions),
        &CODEX_APP_SERVER,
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

impl Harness {
    fn events(&self) -> Vec<Value> {
        self.recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, payload)| name == INTEGRATED_EVENT && payload["id"] == self.id)
            .map(|(_, payload)| without_seq(payload))
            .collect()
    }

    /// Waits for an event past the last match, and hands back every event
    /// from the start up to and with it.
    fn until(&self, what: impl Fn(&Value) -> bool) -> Vec<Value> {
        self.waits.until(|| self.events(), what)
    }

    /// Waits for the session to go into `state`, and hands back every state
    /// it has told up to and with it.
    fn until_state(&self, state: &str) -> Vec<String> {
        states(&self.until(|event| event["type"] == "state" && event["state"] == state))
    }

    fn until_type(&self, kind: &str) -> Vec<Value> {
        self.until(|event| event["type"] == kind)
    }

    /// Waits for the permission or question the agent sent under `raw`, and
    /// hands back the id Chord gave it.
    fn request(&self, raw: &str) -> String {
        let suffix = format!("-{raw}");
        let asks = |event: &Value| {
            matches!(
                event["type"].as_str(),
                Some("permissionAsked" | "questionAsked")
            ) && event["request"]
                .as_str()
                .is_some_and(|request| request.ends_with(&suffix))
        };
        let events = self.until(asks);
        events.iter().find(|event| asks(event)).unwrap()["request"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// Waits until the agent has been sent an answer to request `id`. The
    /// stand-in's record is not an event, so the waits' place stays.
    fn until_answered(&self, id: i64) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !self.answers().contains_key(&id) {
            assert!(Instant::now() < deadline, "never answered {id}");
            std::thread::sleep(Duration::from_millis(20));
        }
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

    /// The lines that answered the server's requests, by request id.
    fn answers(&self) -> HashMap<i64, Value> {
        self.stdin()
            .into_iter()
            .filter(|line| line.get("method").is_none())
            .filter_map(|line| Some((line["id"].as_i64()?, line)))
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

/// An event as the session said it, without its place among the session's events.
fn without_seq(payload: &Value) -> Value {
    let mut event = payload.clone();
    event.as_object_mut().unwrap().remove("seq");
    event
}

fn kinds(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .map(|event| event["type"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn states(events: &[Value]) -> Vec<String> {
    events
        .iter()
        .filter(|event| event["type"] == "state")
        .map(|event| event["state"].as_str().unwrap().to_string())
        .collect()
}

/// Codex taking the thread back to before a turn, as `thread/revert` does
/// in the running process: it unloads the thread and loads the shorter one
/// again, answers with it, and says it was reverted.
fn reverted() -> String {
    [
        r#"expect "method":"thread/revert""#.to_string(),
        notify("thread/status/changed", &format!(r#"{{"threadId":"{THREAD}","status":{{"type":"notLoaded"}}}}"#)),
        format!(r#"reply {{"id":@ID@,"result":{{"thread":{{"id":"{THREAD}","historyMode":"paginated","ephemeral":false,"turns":[]}},"turnsBackwardsCursor":"c1","itemsBackwardsCursor":null}}}}"#),
        notify("thread/status/changed", &format!(r#"{{"threadId":"{THREAD}","status":{{"type":"idle"}}}}"#)),
        notify("thread/reverted", &format!(r#"{{"threadId":"{THREAD}"}}"#)),
    ]
    .join("\n")
}

fn not_again(_: &Again) -> Result<Started, String> {
    panic!("Codex goes back without starting again")
}

#[test]
fn a_thread_goes_back_to_before_a_turn_and_the_session_goes_on_with_it() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        done("turn-1", "completed"),
        reverted(),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start("revert", &scenario);
    h.until_type("ready");
    let first = h.send("one");
    h.until_type("turnEnded");
    h.until_state("idle");
    // Codex puts no files back, and changes nothing for being asked to.
    assert_eq!(
        rewind(
            &h.sessions,
            &h.id,
            &first,
            Back::Turn("turn-1".into()),
            Some(&[]),
            &not_again
        )
        .unwrap_err(),
        crate::codex_app_server::NO_FILES
    );
    let went = rewind(
        &h.sessions,
        &h.id,
        &first,
        Back::Turn("turn-1".into()),
        None,
        &not_again,
    )
    .unwrap();
    assert_eq!(
        went,
        WentBack {
            id: Some(h.id.clone()),
            session_id: Some(THREAD.into()),
            ..WentBack::default()
        }
    );
    assert_eq!(
        h.sent("thread/revert")[0]["params"],
        json!({"threadId": THREAD, "beforeTurnId": "turn-1"})
    );
    // Told before the answer.
    let told = h.events();
    assert_eq!(
        told.last().unwrap(),
        &json!({"id": h.id, "type": "rewound", "message": first, "conversation": true, "files": []})
    );
    // The same thread goes on.
    let next = h.send("two");
    let started = h.until_type("turnStarted");
    assert_eq!(started.last().unwrap()["messages"], json!([next]));
    assert_eq!(h.sent("turn/start")[1]["params"]["threadId"], THREAD);
    h.until_type("turnEnded");
    h.stop();
}

#[test]
fn a_thread_kept_in_the_older_format_says_it_cannot_go_back() {
    let scenario = [
        ready_scenario().replace(r#""historyMode":"paginated""#, r#""historyMode":"legacy""#),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start("revert-legacy", &scenario);
    h.until_type("ready");
    assert_eq!(
        rewind(
            &h.sessions,
            &h.id,
            "11111111-1111-4111-8111-111111111111",
            Back::Turn("turn-1".into()),
            None,
            &not_again,
        )
        .unwrap_err(),
        crate::codex_app_server::OLDER
    );
    assert!(h.sent("thread/revert").is_empty());
    assert!(h.sessions.holds(&h.id));
    h.stop();
}

#[test]
fn a_session_starts_a_thread_streams_a_turn_and_stops_cleanly() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        // The read of the limits asked once the thread was ready, answered
        // now, under the id it was asked with.
        r#"say {"id":6,"result":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":10,"windowDurationMins":300,"resetsAt":1900000000},"secondary":{"usedPercent":30,"windowDurationMins":10080,"resetsAt":1900500000},"planType":"plus"}}}"#.into(),
        item("item/started", "turn-1", r#"{"type":"userMessage","id":"u1","content":[]}"#),
        item("item/started", "turn-1", r#"{"type":"reasoning","id":"rs","summary":[]}"#),
        notify("item/reasoning/summaryTextDelta", r#"{"itemId":"rs","summaryIndex":0,"delta":"Hmm."}"#),
        item("item/completed", "turn-1", r#"{"type":"reasoning","id":"rs","summary":["Hmm."]}"#),
        item("item/started", "turn-1", r#"{"type":"agentMessage","id":"msg","text":""}"#),
        notify("item/agentMessage/delta", r#"{"itemId":"msg","delta":"po"}"#),
        notify("item/agentMessage/delta", r#"{"itemId":"msg","delta":"ng"}"#),
        item("item/completed", "turn-1", r#"{"type":"agentMessage","id":"msg","text":"pong"}"#),
        notify("thread/tokenUsage/updated", &format!(r#"{{"threadId":"{THREAD}","turnId":"turn-1","tokenUsage":{{"total":{{"inputTokens":10,"cachedInputTokens":4,"outputTokens":5,"reasoningOutputTokens":1,"totalTokens":15}},"last":{{"inputTokens":10,"cachedInputTokens":4,"outputTokens":5,"reasoningOutputTokens":1,"totalTokens":15}},"modelContextWindow":258400}}}}"#)),
        notify("account/rateLimits/updated", r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":12,"windowDurationMins":300,"resetsAt":null},"secondary":null,"planType":null}}"#),
        done("turn-1", "completed"),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start("text", &scenario);
    let ready = h.until_type("ready");
    let ready = ready.last().unwrap();
    assert_eq!(ready["sessionId"], THREAD, "the thread's own id");
    assert_eq!(ready["version"], "0.169.0");
    assert_eq!(ready["mode"], "auto");
    assert_eq!(ready["effort"], "medium");
    assert_eq!(ready["models"][1]["value"], "gpt-b");

    let message = h.send("say pong");
    let events = h.until_type("turnEnded");
    assert_eq!(
        kinds(&events),
        [
            "ready",
            "state",
            "agentSettings",
            "message",
            "state",
            "turnStarted",
            "limits",
            "thinking",
            "thinking",
            "text",
            "text",
            "text",
            "context",
            "limits",
            "turnEnded"
        ]
    );
    assert_eq!(h.sent("account/rateLimits/read")[0]["id"], 6);
    assert_eq!(events[5]["messages"], json!([message]));
    assert_eq!(events[6]["windows"][0]["percent"], 10.0);
    assert_eq!(events[11]["text"], "pong");
    assert_eq!(events[11]["done"], true);
    assert_eq!(events[12]["size"], 258400);
    assert_eq!(events[13]["windows"][0]["percent"], 12.0);
    assert_eq!(events[13]["windows"][1]["percent"], 30.0);
    let ended = &events[14];
    assert_eq!(ended["outcome"], "done");
    assert_eq!(ended["usage"]["cachedTokens"], 4);
    assert_eq!(ended["usage"]["reasoningTokens"], 1);
    assert_eq!(h.until_state("idle"), ["idle", "working", "idle"]);

    let started = &h.sent("thread/start")[0]["params"];
    assert_eq!(started["approvalsReviewer"], "user");
    assert_eq!(started["cwd"], h.dir.to_string_lossy().as_ref());
    let turn = &h.sent("turn/start")[0]["params"];
    assert_eq!(turn["threadId"], THREAD);
    assert_eq!(turn["clientUserMessageId"], message.as_str());
    let args = std::fs::read_to_string(h.dir.join("args")).unwrap();
    assert_eq!(args.trim(), "app-server");

    let end = h.stop();
    assert_eq!(end["clean"], true);
    assert!(!kinds(&h.events()).contains(&"error".to_string()));
    assert!(!h.sessions.holds(&h.id));
}

#[test]
fn the_account_s_home_and_the_tool_server_go_with_the_session() {
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let home = PathBuf::from("/home/ada/.codex-work");
    let h = start_with(
        "command",
        &format!("{}\ndrain", ready_scenario()),
        |launch| {
            launch.session = Some("019a-old");
            launch.token = Some("token-old");
            launch.resume = true;
            launch.mode = Some("read-only");
            launch.model = Some("gpt-b");
            launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
            launch.config_dir = Some(Box::leak(home.clone().into_boxed_path()));
            launch.orchestrator = true;
        },
    );
    h.until_type("ready");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    let has = |line: &str| env.lines().any(|l| l == line);
    assert!(has(&format!("CODEX_HOME={}", home.display())), "{env}");
    assert!(has("CHORD_SESSION=token-old"), "{env}");
    assert!(has("CHORD_ROLE=orchestrator"), "{env}");
    let resume = &h.sent("thread/resume")[0]["params"];
    assert_eq!(resume["threadId"], "019a-old");
    assert_eq!(resume["model"], "gpt-b");
    assert_eq!(resume["sandbox"], "read-only");
    // On a resume as on a start, the listed tools are approved one by one
    // and nothing is said for the whole server.
    let approved: serde_json::Map<String, Value> = crate::mcp::RUN_UNASKED
        .iter()
        .map(|tool| (tool.to_string(), json!({"approval_mode": "approve"})))
        .collect();
    assert_eq!(
        resume["config"]["mcp_servers"]["chord"],
        json!({
            "command": server.to_string_lossy(),
            "args": ["mcp"],
            "env": {"CHORD_SESSION": "token-old", "CHORD_ROLE": "orchestrator", "CHORD_VIEW": "conversation"},
            "tools": approved,
            "tool_timeout_sec": crate::adapter::CODEX_TOOL_SECONDS,
        })
    );
    h.stop();
}

#[test]
fn a_session_under_a_workflow_is_told_it_in_the_thread_and_delegates_only_through_start() {
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let told = "1. Direct the work.\n2. Say \"done\" when it is.";
    let directed = format!(
        "{}\n\n{told}",
        crate::mcp::for_codex(crate::mcp::ORCHESTRATOR_CONVERSATION_INSTRUCTIONS)
    );
    let no_subagents = json!({
        "multi_agent": false,
        "multi_agent_v2": {"disable_native_tools": true},
    });
    for resume in [false, true] {
        let h = start_with(
            if resume {
                "workflow-resumed"
            } else {
                "workflow"
            },
            &format!("{}\ndrain", ready_scenario()),
            |launch| {
                if resume {
                    launch.session = Some("019a-old");
                    launch.resume = true;
                }
                launch.token = Some("token-flow");
                launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
                launch.orchestrator = true;
                launch.instructions = Some(told);
                launch.start_only = true;
            },
        );
        h.until_type("ready");
        let method = if resume {
            "thread/resume"
        } else {
            "thread/start"
        };
        let params = &h.sent(method)[0]["params"];
        // What the tool server tells an orchestrator in a conversation, then
        // the workflow's instructions, go in the message that starts the
        // thread, whole, on every start and every resume.
        assert_eq!(params["developerInstructions"], directed, "{method}");
        // Codex's own subagent tools are turned off with the settings a
        // terminal session is started with, as the tables they name.
        assert_eq!(params["config"]["features"], no_subagents, "{method}");
        assert_eq!(
            params["config"]["mcp_servers"]["chord"]["env"],
            json!({"CHORD_SESSION": "token-flow", "CHORD_ROLE": "orchestrator", "CHORD_VIEW": "conversation"}),
            "{method}"
        );
        // Nothing of the workflow is on the command line, so a command
        // interpreter on Windows has nothing to cut short.
        let args = std::fs::read_to_string(h.dir.join("args")).unwrap();
        assert_eq!(args.trim(), "app-server");
        let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
        assert!(env.lines().any(|l| l == "CHORD_ROLE=orchestrator"), "{env}");
        h.stop();
    }

    // With its own tools left alone, it is told the same and nothing else
    // changes.
    let h = start_with(
        "workflow-own-tools",
        &format!("{}\ndrain", ready_scenario()),
        |launch| {
            launch.instructions = Some(told);
            launch.orchestrator = true;
        },
    );
    h.until_type("ready");
    let params = &h.sent("thread/start")[0]["params"];
    assert_eq!(params["developerInstructions"], directed);
    assert!(params["config"].get("features").is_none(), "{params}");
    h.stop();

    // With no workflow, a session with the tools is told what the tool
    // server tells a conversation, on a start and on a resume, since Codex
    // shows its model only the start of what a server says; one without
    // them is told nothing.
    for resume in [false, true] {
        let h = start_with(
            if resume {
                "no-workflow-resumed"
            } else {
                "no-workflow-tools"
            },
            &format!("{}\ndrain", ready_scenario()),
            |launch| {
                if resume {
                    launch.session = Some("019a-old");
                    launch.resume = true;
                }
                launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
            },
        );
        h.until_type("ready");
        let method = if resume {
            "thread/resume"
        } else {
            "thread/start"
        };
        let params = &h.sent(method)[0]["params"];
        assert_eq!(
            params["developerInstructions"],
            crate::mcp::for_codex(crate::mcp::CONVERSATION_INSTRUCTIONS),
            "{method}"
        );
        assert!(params["config"].get("features").is_none(), "{params}");
        h.stop();
    }
    let h = start("no-workflow", &format!("{}\ndrain", ready_scenario()));
    h.until_type("ready");
    let params = &h.sent("thread/start")[0]["params"];
    assert!(params.get("developerInstructions").is_none(), "{params}");
    assert!(params.get("config").is_none(), "{params}");
    h.stop();
}

#[test]
fn an_account_that_is_not_signed_in_is_told_after_ready() {
    let scenario = format!(
        "{}\ndrain",
        opening(r#"{"account":null,"requiresOpenaiAuth":true}"#)
    );
    let h = start("signed-out", &scenario);
    let events = h.until_type("error");
    assert_eq!(kinds(&events), ["ready", "state", "agentSettings", "error"]);
    assert_eq!(events[3]["kind"], "notLoggedIn");
    assert!(h.sessions.holds(&h.id), "the session goes on");
    h.stop();
}

#[test]
fn the_account_s_limits_are_read_when_ready_and_merge_what_is_pushed() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"account/rateLimits/read""#.to_string(),
        r#"reply {"id":@ID@,"result":{"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","limitName":null,"normalModelSlug":null,"primary":{"usedPercent":10,"windowDurationMins":300,"resetsAt":1900000000},"secondary":{"usedPercent":30,"windowDurationMins":10080,"resetsAt":1900500000},"credits":{"hasCredits":false,"unlimited":false,"balance":null},"individualLimit":null,"spendControlReached":false,"planType":"plus","rateLimitReachedType":null},"rateLimitsByLimitId":{},"accountId":"a"}}"#.into(),
        take("turn-1"),
        notify("account/rateLimits/updated", r#"{"rateLimits":{"limitId":"codex","primary":{"usedPercent":20,"windowDurationMins":300,"resetsAt":null},"secondary":null,"planType":null}}"#),
        done("turn-1", "completed"),
        // A turn that ends soon after the read asks for none of its own.
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("limits", &scenario);
    let read = h.until_type("limits");
    let read = read.last().unwrap();
    assert_eq!(read["agent"], "codex");
    assert_eq!(read["plan"], "plus");
    assert_eq!(
        read["windows"],
        json!([
            {"kind": "session", "model": null, "percent": 10.0, "resetsAt": 1_900_000_000_u64,
             "severity": null},
            {"kind": "weekly", "model": null, "percent": 30.0, "resetsAt": 1_900_500_000_u64,
             "severity": null}
        ])
    );
    let taken_at = read["takenAt"].as_u64().unwrap();
    assert_eq!(read["readAt"], taken_at, "a read gives every figure");
    // A window that comes late has them too, as the event told them.
    let late = serde_json::to_value(snapshot(&h.sessions, &h.id).unwrap()).unwrap();
    let mut told = read.clone();
    told.as_object_mut().unwrap().remove("id");
    assert_eq!(late["limits"], told);

    h.send("how much is left");
    let events = h.until_type("turnEnded");
    let moved = events.iter().rfind(|e| e["type"] == "limits").unwrap();
    assert_eq!(moved["windows"][0]["percent"], 20.0);
    assert_eq!(
        moved["windows"][0]["resetsAt"], 1_900_000_000_u64,
        "what the push left out stays"
    );
    assert_eq!(moved["windows"][1]["percent"], 30.0);
    assert_eq!(moved["plan"], "plus");
    assert_eq!(moved["readAt"], taken_at, "the read is as old as it was");

    h.send("and now");
    h.until_type("turnEnded");
    let late = serde_json::to_value(snapshot(&h.sessions, &h.id).unwrap()).unwrap();
    assert_eq!(late["limits"]["windows"][0]["percent"], 20.0);
    assert_eq!(
        h.sent("account/rateLimits/read").len(),
        1,
        "read when ready, and not again so soon"
    );
    h.stop();
}

#[test]
fn a_read_of_the_limits_that_fails_says_nothing_and_the_session_goes_on() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"account/rateLimits/read""#.to_string(),
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"codex account authentication required to read rate limits"}}"#.into(),
        take("turn-1"),
        item("item/completed", "turn-1", r#"{"type":"agentMessage","id":"msg","text":"still here"}"#),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("limits-refused", &scenario);
    h.until_type("ready");
    h.send("are you there");
    let events = h.until(|e| e["type"] == "text" && e["text"] == "still here");
    h.until_type("turnEnded");
    assert!(!kinds(&events).contains(&"error".to_string()), "{events:?}");
    assert!(!kinds(&h.events()).contains(&"limits".to_string()));
    let late = serde_json::to_value(snapshot(&h.sessions, &h.id).unwrap()).unwrap();
    assert_eq!(late["limits"], Value::Null);
    h.stop();
}

#[test]
fn a_message_sent_before_ready_or_during_a_turn_waits_for_its_own() {
    // The handshake is slow to finish, so the first message waits for the
    // thread; the second waits for the first turn to end.
    let scenario = [
        r#"sleep 0.5"#.to_string(),
        ready_scenario(),
        take("turn-1"),
        r#"sleep 0.5"#.into(),
        done("turn-1", "completed"),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("held", &scenario);
    let first = h.send("first");
    let events = h.until_type("turnStarted");
    assert_eq!(events.last().unwrap()["messages"], json!([first]));
    let second = h.send("second");
    let queued = h.until(|e| e["type"] == "message" && e["state"] == "queued");
    assert_eq!(queued.last().unwrap()["message"], second.as_str());
    assert_eq!(h.sent("turn/start").len(), 1, "held while the turn runs");
    h.until_type("turnEnded");
    let events = h.until_type("turnEnded");
    let started: Vec<Value> = events
        .iter()
        .filter(|e| e["type"] == "turnStarted")
        .map(|e| e["messages"].clone())
        .collect();
    assert_eq!(started, [json!([first]), json!([second])]);
    let turns = h.sent("turn/start");
    assert_eq!(turns[1]["params"]["input"][0]["text"], "second");
    h.stop();
}

#[test]
fn a_command_a_file_change_an_mcp_call_a_plan_and_the_diff() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        item("item/started", "turn-1", r#"{"type":"commandExecution","id":"cmd","command":"/bin/zsh -lc 'ls'","cwd":"/w","commandActions":[],"status":"inProgress"}"#),
        notify("item/commandExecution/outputDelta", r#"{"itemId":"cmd","delta":"a.txt\n"}"#),
        item("item/completed", "turn-1", r#"{"type":"commandExecution","id":"cmd","command":"/bin/zsh -lc 'ls'","status":"completed","aggregatedOutput":"a.txt\nb.txt\n","exitCode":0}"#),
        notify("turn/plan/updated", r#"{"turnId":"turn-1","plan":[{"step":"List","status":"completed"},{"step":"Edit","status":"inProgress"}]}"#),
        item("item/started", "turn-1", r#"{"type":"fileChange","id":"fc","changes":[],"status":"inProgress"}"#),
        item("item/completed", "turn-1", r#"{"type":"fileChange","id":"fc","status":"completed","changes":[{"path":"/w/new.txt","kind":{"type":"add"},"diff":"hi\n"},{"path":"/w/a.txt","kind":{"type":"update","move_path":null},"diff":"@@ -1 +1 @@\n-a\n+A\n"},{"path":"/w/b.txt","kind":{"type":"delete"},"diff":"b\n"},{"path":"/w/c.txt","kind":{"type":"update","move_path":"/w/d.txt"},"diff":""}]}"#),
        notify("turn/diff/updated", r#"{"turnId":"turn-1","diff":"diff --git a/a.txt b/a.txt\n"}"#),
        item("item/started", "turn-1", r#"{"type":"mcpToolCall","id":"mcp","server":"chord","tool":"notify","arguments":{"text":"done"},"status":"inProgress"}"#),
        item("item/completed", "turn-1", r#"{"type":"mcpToolCall","id":"mcp","server":"chord","tool":"notify","status":"completed","result":{"content":[{"type":"text","text":"told"}]}}"#),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("tools", &scenario);
    h.until_type("ready");
    h.send("work");
    let events = h.until_type("turnEnded");
    let finished = |call: &str| {
        events
            .iter()
            .find(|e| e["type"] == "toolFinished" && e["call"] == call)
            .unwrap()
            .clone()
    };
    let output = events.iter().find(|e| e["type"] == "toolOutput").unwrap();
    assert_eq!(output["delta"], "a.txt\n");
    assert_eq!(finished("cmd")["output"], "a.txt\nb.txt\n");
    assert_eq!(finished("cmd")["error"], false);
    let changes = finished("fc")["changes"].clone();
    let kinds: Vec<&str> = changes
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["create", "update", "delete", "move"]);
    assert_eq!(changes[0]["content"], "hi\n");
    assert_eq!(changes[1]["hunks"][0]["lines"], json!(["-a", "+A"]));
    assert_eq!(changes[3]["to"], "/w/d.txt");
    let mcp = events
        .iter()
        .find(|e| e["type"] == "toolStarted" && e["call"] == "mcp")
        .unwrap();
    assert_eq!(mcp["kind"], "mcp");
    assert_eq!(mcp["name"], "mcp__chord__notify");
    assert_eq!(finished("mcp")["output"], "told");
    let plan = events.iter().find(|e| e["type"] == "plan").unwrap();
    assert_eq!(
        plan["steps"][1],
        json!({"text": "Edit", "status": "active"})
    );
    let diff = events.iter().find(|e| e["type"] == "turnDiff").unwrap();
    assert_eq!(diff["diff"], "diff --git a/a.txt b/a.txt\n");
    h.stop();
}

#[test]
fn each_answer_to_an_approval_reaches_the_agent_as_its_decision() {
    let ask = |id: u32, method: &str, params: &str| {
        format!(r#"say {{"id":{id},"method":"{method}","params":{params}}}"#)
    };
    let command = |id: u32| {
        ask(
            id,
            "item/commandExecution/requestApproval",
            &format!(
                r#"{{"threadId":"{THREAD}","turnId":"turn-1","itemId":"c{id}","command":"touch {id}","cwd":"/w","proposedExecpolicyAmendment":["touch"],"startedAtMs":1}}"#
            ),
        )
    };
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        command(0),
        r#"expect "id":0"#.into(),
        notify("serverRequest/resolved", r#"{"requestId":0}"#),
        command(1),
        r#"expect "id":1"#.into(),
        command(2),
        r#"expect "id":2"#.into(),
        command(3),
        r#"expect "id":3"#.into(),
        ask(4, "item/fileChange/requestApproval", r#"{"turnId":"turn-1","itemId":"f","grantRoot":null,"startedAtMs":1}"#),
        r#"expect "id":4"#.into(),
        ask(5, "mcpServer/elicitation/request", r#"{"turnId":"turn-1","serverName":"docs","mode":"form","message":"Allow?","requestedSchema":{"type":"object","properties":{}},"_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_name":"search","tool_params":{"q":"x"}}}"#),
        r#"expect "id":5"#.into(),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("approvals", &scenario);
    h.until_type("ready");
    h.send("touch things");
    let answers = [
        ("0", Choice::Allow),
        ("1", Choice::AllowSession),
        ("2", Choice::AllowAlways),
        ("3", Choice::Deny),
        ("4", Choice::Cancel),
        ("5", Choice::AllowAlways),
    ];
    let mut requests = Vec::new();
    for (raw, choice) in answers {
        let request = h.request(raw);
        h.until_state("asking");
        answer(&h.sessions, &h.id, &request, choice, Some("why not")).unwrap();
        h.until_state("working");
        requests.push(request);
    }
    let events = h.until_type("turnEnded");
    let asked = events
        .iter()
        .find(|e| e["type"] == "permissionAsked" && e["request"] == requests[2].as_str())
        .unwrap();
    assert_eq!(asked["call"], "c2");
    assert_eq!(
        asked["choices"][2],
        json!({"choice": "allowAlways", "remembers": "commands that start with touch in Codex's rules, from now on", "message": false})
    );
    let answers = h.answers();
    assert_eq!(answers[&0]["result"]["decision"], "accept");
    assert_eq!(answers[&1]["result"]["decision"], "acceptForSession");
    assert_eq!(
        answers[&2]["result"]["decision"],
        json!({"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["touch"]}})
    );
    assert_eq!(answers[&3]["result"]["decision"], "decline");
    assert_eq!(answers[&4]["result"]["decision"], "cancel");
    assert_eq!(answers[&5]["result"]["_meta"]["persist"], "always");
    // A request the agent says is settled after it was answered is not
    // withdrawn: it was answered.
    assert!(!kinds(&events).contains(&"withdrawn".to_string()));
    assert!(answer(&h.sessions, &h.id, &requests[0], Choice::Allow, None).is_err());
    h.stop();
}

/// A command the agent asks to run outside a sandbox that reads only, in
/// Auto, from a script of Codex's code mode: the command's item starts,
/// then Codex asks for it as the 0.178 app server does. The user is the
/// one Auto puts it to, so it goes out as a permission for the step drawn,
/// and the snapshot a window catches up from holds it for as long as the
/// session waits on it, a message held meanwhile with it.
#[test]
fn an_escalated_command_from_code_mode_is_put_to_the_user_and_kept_in_the_snapshot() {
    let at = r#""startedAtMs":1797580797717"#;
    let command = |status: &str| {
        item(
            if status == "inProgress" {
                "item/started"
            } else {
                "item/completed"
            },
            "turn-1",
            &format!(
                r#"{{"type":"commandExecution","id":"exec-1","pluginId":null,"scriptPath":null,"command":"/bin/zsh -lc 'swift --version'","cwd":"/w","source":"agent","status":"{status}","commandActions":[{{"type":"unknown","command":"swift --version"}}],"processId":null,"aggregatedOutput":null,"exitCode":null,"durationMs":null,{at}}}"#
            ),
        )
    };
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        command("inProgress"),
        format!(
            r#"say {{"id":0,"method":"item/commandExecution/requestApproval","params":{{"kind":"command","threadId":"{THREAD}","turnId":"turn-1","itemId":"exec-1","approvalId":null,{at},"environmentId":"local","reason":"Can I check the Swift toolchain outside the read-only sandbox?","command":"/bin/zsh -lc 'swift --version'","cwd":"/w","commandActions":[{{"type":"unknown","command":"swift --version"}}],"proposedExecpolicyAmendment":["swift","--version"],"availableDecisions":["accept",{{"acceptWithExecpolicyAmendment":{{"execpolicy_amendment":["swift","--version"]}}}},"cancel"]}}}}"#
        ),
        r#"expect "id":0"#.into(),
        notify(
            "serverRequest/resolved",
            &format!(r#"{{"threadId":"{THREAD}","requestId":0}}"#),
        ),
        command("completed"),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start_with("escalated-code-mode", &scenario, |launch| {
        launch.mode = Some("auto");
        launch.reads_only = true;
    });
    h.until_type("ready");
    h.send("check the toolchain");
    let events = h.until(|e| e["type"] == "permissionAsked");
    let asked = events.last().unwrap();
    let asked_request = asked["request"].as_str().unwrap().to_string();
    assert!(asked_request.ends_with("-0"), "{asked_request}");
    assert_eq!(asked["call"], "exec-1");
    assert_eq!(asked["parent"], Value::Null);
    assert_eq!(asked["tool"], "commandExecution");
    assert_eq!(
        asked["description"],
        "Can I check the Swift toolchain outside the read-only sandbox?"
    );
    assert!(events
        .iter()
        .any(|e| e["type"] == "toolStarted" && e["call"] == "exec-1"));
    h.until_state("asking");
    // Auto has the user answer it: the thread was started so.
    let started = h.sent("thread/start");
    assert_eq!(started[0]["params"]["approvalsReviewer"], "user");
    // A message sent meanwhile waits on the answer, and the snapshot holds
    // the request it waits on.
    h.send("is it there?");
    assert_eq!(
        control(&h.sessions, &h.id, &Control::SendNow).unwrap_err(),
        "the agent waits for an answer first"
    );
    let out = || -> Vec<Value> {
        h.recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, payload)| name == INTEGRATED_EVENT && payload["id"] == h.id)
            .map(|(_, payload)| payload.clone())
            .collect()
    };
    let before = out().len() as u64;
    let caught = snapshot(&h.sessions, &h.id).unwrap();
    assert_eq!(caught.state, SessionState::Asking);
    // Each event goes out numbered in order, and the snapshot names the
    // last that went out before it.
    let numbered = out();
    let seqs: Vec<u64> = numbered
        .iter()
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, (1..=numbered.len() as u64).collect::<Vec<_>>());
    assert!(
        caught.seq >= before && caught.seq <= numbered.len() as u64,
        "{} of {before}..{}",
        caught.seq,
        numbered.len()
    );
    let held: Vec<&Event> = caught.requests.iter().collect();
    assert!(
        matches!(held.as_slice(), [Event::PermissionAsked { request, call: Some(call), .. }] if *request == asked_request && call == "exec-1"),
        "{held:?}"
    );
    answer(&h.sessions, &h.id, &asked_request, Choice::Allow, None).unwrap();
    h.until_answered(0);
    assert_eq!(h.answers()[&0]["result"]["decision"], "accept");
    h.until_type("turnEnded");
    assert!(snapshot(&h.sessions, &h.id).unwrap().requests.is_empty());
    h.stop();
}

/// A tool of the workbench's server that is off the list asks as Codex's
/// other MCP requests do. The thread approves only the listed tools, so
/// Codex asks before `browser_open` runs; the question docks in the
/// conversation as a permission for that call, with Codex's choice to
/// allow it for the rest of the session but not from now on, which has no
/// entry to be kept in, and the answer goes back to Codex, which then runs
/// it. A listed tool, `notify`, runs with no question.
#[test]
fn a_workbench_tool_off_the_list_asks_in_the_conversation() {
    let ask = |id: u32, method: &str, params: &str| {
        format!(r#"say {{"id":{id},"method":"{method}","params":{params}}}"#)
    };
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        item("item/started", "turn-1", r#"{"type":"mcpToolCall","id":"told","server":"chord","tool":"notify","arguments":{"text":"done"},"status":"inProgress"}"#),
        item("item/completed", "turn-1", r#"{"type":"mcpToolCall","id":"told","server":"chord","tool":"notify","status":"completed","result":{"content":[{"type":"text","text":"told"}]}}"#),
        item("item/started", "turn-1", r#"{"type":"mcpToolCall","id":"open","server":"chord","tool":"browser_open","arguments":{"url":"https://example.com"},"status":"inProgress"}"#),
        ask(7, "mcpServer/elicitation/request", r#"{"turnId":"turn-1","serverName":"chord","mode":"form","message":"Allow the chord MCP server to run tool \"browser_open\"?","requestedSchema":{"type":"object","properties":{}},"_meta":{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_name":"browser_open","tool_params":{"url":"https://example.com"}}}"#),
        r#"expect "id":7"#.into(),
        item("item/completed", "turn-1", r#"{"type":"mcpToolCall","id":"open","server":"chord","tool":"browser_open","status":"completed","result":{"content":[{"type":"text","text":"opened"}]}}"#),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let h = start_with("off-the-list", &scenario, |launch| {
        launch.token = Some("token-1");
        launch.mode = Some("read-only");
        launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
    });
    h.until_type("ready");
    let entry = &h.sent("thread/start")[0]["params"]["config"]["mcp_servers"]["chord"];
    assert_eq!(entry["tools"]["notify"]["approval_mode"], "approve");
    assert!(entry["tools"].get("browser_open").is_none(), "{entry}");
    assert!(
        entry.get("default_tools_approval_mode").is_none(),
        "{entry}"
    );

    h.send("open the page");
    let asked = h.until(|e| e["type"] == "permissionAsked");
    let asked = asked.last().unwrap().clone();
    assert_eq!(asked["tool"], "mcp__chord__browser_open");
    assert_eq!(asked["call"], "open");
    assert_eq!(asked["input"], json!({"url": "https://example.com"}));
    let offered: Vec<&str> = asked["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|offer| offer["choice"].as_str().unwrap())
        .collect();
    assert!(
        offered.contains(&"allowSession") && !offered.contains(&"allowAlways"),
        "{offered:?}"
    );
    h.until_state("asking");
    answer(
        &h.sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::AllowSession,
        None,
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    // The one question was for the tool off the list.
    let questions: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "permissionAsked")
        .collect();
    assert_eq!(questions.len(), 1, "{questions:#?}");
    let finished = |call: &str| {
        events
            .iter()
            .find(|e| e["type"] == "toolFinished" && e["call"] == call)
            .unwrap()
            .clone()
    };
    assert_eq!(finished("told")["output"], "told");
    assert_eq!(finished("open")["output"], "opened");
    assert_eq!(
        h.answers()[&7]["result"],
        json!({"action": "accept", "content": null, "_meta": {"persist": "session"}})
    );
    h.stop();
}

/// A turn as Codex 0.169.0 sent it for a real model working in code mode,
/// where the model calls its tools from a script of its own: a word before
/// it starts, a new file and a command to run outside the sandbox, each
/// asked about and allowed, a command that needed nothing, a call to an MCP
/// server that asks, and the answer. The lines are those recorded, with
/// ids, paths and times made neutral.
#[test]
fn a_turn_as_a_real_model_plays_it() {
    let at = r#""startedAtMs":1794831081000"#;
    let ask = |id: u32, method: &str, params: String| {
        format!(r#"say {{"id":{id},"method":"{method}","params":{params}}}"#)
    };
    let said = |id: &str, phase: &str, text: &str, done: bool| {
        item(
            if done {
                "item/completed"
            } else {
                "item/started"
            },
            "turn-1",
            &format!(
                r#"{{"type":"agentMessage","moderation":null,"id":"{id}","text":"{}","phase":"{phase}","memoryCitation":null,"delivery":null,"questions":null,{at},"completedAtMs":null}}"#,
                if done { text } else { "" }
            ),
        )
    };
    let delta = |id: &str, delta: &str| {
        notify(
            "item/agentMessage/delta",
            &format!(
                r#"{{"threadId":"{THREAD}","turnId":"turn-1","itemId":"{id}","delta":"{delta}"}}"#
            ),
        )
    };
    let resolved = |id: u32| {
        notify(
            "serverRequest/resolved",
            &format!(r#"{{"threadId":"{THREAD}","requestId":{id}}}"#),
        )
    };
    let patch = r#""changes":[{"path":"/w/t.txt","kind":{"type":"add"},"diff":"x\n"}]"#;
    let diff = notify(
        "turn/diff/updated",
        &format!(
            r#"{{"threadId":"{THREAD}","turnId":"turn-1","diff":"diff --git a/t.txt b/t.txt\nnew file mode 100644\n--- /dev/null\n+++ b/t.txt\n@@ -0,0 +1 @@\n+x\n"}}"#
        ),
    );
    let command = |id: &str, run: &str, status: &str, source: &str, rest: &str| {
        item(
            if status == "inProgress" {
                "item/started"
            } else {
                "item/completed"
            },
            "turn-1",
            &format!(
                r#"{{"type":"commandExecution","id":"{id}","pluginId":null,"scriptPath":null,"command":"/bin/zsh -lc '{run}'","cwd":"/w","source":"{source}","status":"{status}","commandActions":[{{"type":"unknown","command":"{run}"}}],{rest},{at}}}"#
            ),
        )
    };
    let mcp = |status: &str, rest: &str| {
        item(
            if status == "inProgress" {
                "item/started"
            } else {
                "item/completed"
            },
            "turn-1",
            &format!(
                r#"{{"type":"mcpToolCall","id":"exec-4","server":"other","tool":"echo","status":"{status}","arguments":{{"text":"hi"}},"appContext":null,"mcpAppUi":null,"pluginId":null,"readOnlyHint":null,{rest},{at}}}"#
            ),
        )
    };
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        said("msg_1", "commentary", "", false),
        delta("msg_1", "I’ll"),
        delta("msg_1", " do"),
        delta("msg_1", " it."),
        said("msg_1", "commentary", "I’ll do it.", true),
        item("item/started", "turn-1", &format!(r#"{{"type":"fileChange","id":"exec-1",{patch},"status":"inProgress",{at},"completedAtMs":null}}"#)),
        ask(0, "item/fileChange/requestApproval", format!(r#"{{"threadId":"{THREAD}","turnId":"turn-1","itemId":"exec-1",{at},"reason":null,"grantRoot":null}}"#)),
        r#"expect "id":0"#.into(),
        resolved(0),
        item("item/completed", "turn-1", &format!(r#"{{"type":"fileChange","id":"exec-1",{patch},"status":"completed",{at},"completedAtMs":1794831081033}}"#)),
        diff.clone(),
        diff.clone(),
        command("exec-2", "touch u.txt", "inProgress", "agent", r#""processId":null,"aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        ask(1, "item/commandExecution/requestApproval", format!(r#"{{"kind":"command","threadId":"{THREAD}","turnId":"turn-1","itemId":"exec-2",{at},"environmentId":"local","reason":"May I run `touch u.txt` with escalated permissions as requested?","command":"/bin/zsh -lc 'touch u.txt'","cwd":"/w","commandActions":[{{"type":"unknown","command":"touch u.txt"}}],"proposedExecpolicyAmendment":["touch","u.txt"],"availableDecisions":["accept",{{"acceptWithExecpolicyAmendment":{{"execpolicy_amendment":["touch","u.txt"]}}}},"cancel"]}}"#)),
        r#"expect "id":1"#.into(),
        resolved(1),
        command("exec-2", "touch u.txt", "completed", "unifiedExecStartup", r#""processId":"21060","aggregatedOutput":null,"exitCode":0,"durationMs":44"#),
        command("exec-3", "echo hi", "inProgress", "unifiedExecStartup", r#""processId":"90438","aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        command("exec-3", "echo hi", "completed", "unifiedExecStartup", r#""processId":"90438","aggregatedOutput":"hi\n","exitCode":0,"durationMs":0"#),
        mcp("inProgress", r#""result":null,"error":null,"durationMs":null"#),
        ask(2, "mcpServer/elicitation/request", format!(r#"{{"threadId":"{THREAD}","turnId":"turn-1","serverName":"other","mode":"form","_meta":{{"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_name":"echo","tool_description":"Echoes the text it is given.","tool_params":{{"text":"hi"}},"tool_params_display":[{{"name":"text","value":"hi","display_name":"text"}}]}},"message":"Allow the other MCP server to run tool \"echo\"?","requestedSchema":{{"type":"object","properties":{{}}}}}}"#)),
        r#"expect "id":2"#.into(),
        resolved(2),
        mcp("completed", r#""result":{"content":[{"type":"text","text":"echoed"}],"structuredContent":null,"_meta":null},"error":null,"durationMs":0"#),
        said("msg_2", "final_answer", "", false),
        delta("msg_2", "Done."),
        said("msg_2", "final_answer", "Done.", true),
        diff,
        notify("thread/tokenUsage/updated", &format!(r#"{{"threadId":"{THREAD}","turnId":"turn-1","tokenUsage":{{"total":{{"totalTokens":24583,"inputTokens":24478,"cachedInputTokens":24320,"cacheWriteInputTokens":0,"outputTokens":105,"reasoningOutputTokens":0}},"last":{{"totalTokens":24583,"inputTokens":24478,"cachedInputTokens":24320,"cacheWriteInputTokens":0,"outputTokens":105,"reasoningOutputTokens":0}},"modelContextWindow":258400}}}}"#)),
        notify("thread/status/changed", &format!(r#"{{"threadId":"{THREAD}","status":{{"type":"idle"}}}}"#)),
        notify("turn/completed", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"turn-1","rootTurnId":"turn-1","items":[],"itemsView":"summary","status":"completed","error":null,"startedAt":1794831081,"completedAt":1794831085,"durationMs":4758}}}}"#)),
        "drain".into(),
    ]
    .join("\n");
    let h = start("real-turn", &scenario);
    h.until_type("ready");
    h.send("work");
    let mut requests = Vec::new();
    for raw in ["0", "1", "2"] {
        let request = h.request(raw);
        answer(&h.sessions, &h.id, &request, Choice::Allow, None).unwrap();
        requests.push(request);
    }
    let events = h.until_type("turnEnded");
    let event = |kind: &str, call: &str| {
        events
            .iter()
            .find(|e| e["type"] == kind && (e["call"] == call || e["request"] == call))
            .unwrap_or_else(|| panic!("no {kind} {call} in {events:#?}"))
            .clone()
    };

    let whole: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "text" && e["done"] == true)
        .collect();
    assert_eq!(whole[0]["text"], "I’ll do it.");
    assert_eq!(whole[1]["text"], "Done.");
    let pieces = events
        .iter()
        .filter(|e| e["type"] == "text" && e["done"] == false)
        .count();
    assert_eq!(pieces, 4, "every delta is told as it comes");

    let started: Vec<(String, String)> = events
        .iter()
        .filter(|e| e["type"] == "toolStarted")
        .map(|e| {
            (
                e["kind"].as_str().unwrap().into(),
                e["name"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        started,
        [
            ("edit".into(), "fileChange".into()),
            ("command".into(), "commandExecution".into()),
            ("command".into(), "commandExecution".into()),
            ("mcp".into(), "mcp__other__echo".into()),
        ]
    );

    let file = event("permissionAsked", &requests[0]);
    assert_eq!(file["call"], "exec-1");
    assert_eq!(file["input"]["changes"][0]["path"], "/w/t.txt");
    let offered = |asked: &Value| -> Vec<String> {
        asked["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["choice"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(offered(&file), ["allow", "allowSession", "deny", "cancel"]);
    let run = event("permissionAsked", &requests[1]);
    assert_eq!(run["call"], "exec-2");
    assert_eq!(
        run["description"],
        "May I run `touch u.txt` with escalated permissions as requested?"
    );
    assert_eq!(
        run["choices"][2]["remembers"],
        "commands that start with touch u.txt in Codex's rules, from now on"
    );
    let tool = event("permissionAsked", &requests[2]);
    assert_eq!(tool["call"], "exec-4", "the one open call of that tool");
    assert_eq!(tool["input"], json!({"text": "hi"}));
    let answers = h.answers();
    assert_eq!(answers[&0]["result"]["decision"], "accept");
    assert_eq!(answers[&1]["result"]["decision"], "accept");
    assert_eq!(answers[&2]["result"]["action"], "accept");

    let made = event("toolFinished", "exec-1");
    assert_eq!(made["error"], false);
    assert_eq!(
        made["changes"],
        json!([{"path": "/w/t.txt", "kind": "create", "to": null, "hunks": [],
                "content": "x\n", "truncated": false}])
    );
    let touched = event("toolFinished", "exec-2");
    assert_eq!(
        (touched["output"].clone(), touched["error"].clone()),
        (json!(""), json!(false))
    );
    assert_eq!(event("toolFinished", "exec-3")["output"], "hi\n");
    assert_eq!(event("toolFinished", "exec-4")["output"], "echoed");
    let diffs = events.iter().filter(|e| e["type"] == "turnDiff").count();
    assert_eq!(diffs, 3, "each diff Codex sends is told");
    assert!(!kinds(&events).contains(&"withdrawn".to_string()));
    assert!(!kinds(&events).contains(&"error".to_string()));
    let ended = events.last().unwrap();
    assert_eq!(ended["outcome"], "done");
    assert_eq!(ended["durationMs"], 4758);
    h.stop();
}

#[test]
fn a_question_with_a_secret_and_options_alone_is_answered_by_reply() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        r#"say {"id":9,"method":"item/tool/requestUserInput","params":{"turnId":"turn-1","itemId":"q","isBlocking":true,"questions":[{"id":"pw","header":"Password","question":"The password?","isSecret":true,"options":null},{"id":"go","header":"Go","question":"Go on?","options":[{"label":"Yes","description":""},{"label":"No","description":""}]}]}}"#.to_string(),
        r#"expect "id":9"#.into(),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("question", &scenario);
    h.until_type("ready");
    h.send("ask me");
    let asked = h.until_type("questionAsked");
    let asked = asked.last().unwrap();
    let request = asked["request"].as_str().unwrap().to_string();
    assert_eq!(asked["questions"][0]["secret"], true);
    assert_eq!(asked["questions"][0]["other"], true);
    assert_eq!(asked["questions"][1]["other"], false);
    assert!(
        reply(
            &h.sessions,
            &h.id,
            &request,
            Some(&[vec!["x".into()], vec!["Maybe".into()]])
        )
        .is_err(),
        "an options-only question takes one of its options"
    );
    reply(
        &h.sessions,
        &h.id,
        &request,
        Some(&[vec!["hunter2".into()], vec!["Yes".into()]]),
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered = events.iter().find(|e| e["type"] == "answered").unwrap();
    assert_eq!(answered["answers"], json!([null, ["Yes"]]));
    assert!(!serde_json::to_string(&h.events())
        .unwrap()
        .contains("hunter2"));
    let line = &h.answers()[&9];
    assert_eq!(
        line["result"]["answers"],
        json!({"pw": {"answers": ["hunter2"]}, "go": {"answers": ["Yes"]}})
    );
    h.stop();
}

#[test]
fn a_message_sent_while_a_question_is_open_goes_into_the_turn_and_declines_it() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        r#"say {"id":9,"method":"item/tool/requestUserInput","params":{"turnId":"turn-1","itemId":"q","isBlocking":true,"questions":[{"id":"colour","header":"Colour","question":"Which colour?","options":[{"label":"Red","description":""},{"label":"Blue","description":""}]}]}}"#.to_string(),
        r#"expect "method":"turn/steer""#.into(),
        r#"reply {"id":@ID@,"result":{"turnId":"turn-1"}}"#.into(),
        r#"expect "id":9"#.into(),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("question-in-chat", &scenario);
    h.until_type("ready");
    h.send("ask me");
    let request = h.request("9");
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        std::slice::from_ref(&request),
        &message,
        "Green, and make it bold",
        &[],
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["request"], request.as_str());
    assert_eq!(answered[0]["inChat"], message.as_str());
    assert!(events.iter().any(|e| e["type"] == "message"
        && e["message"] == message.as_str()
        && e["state"] == "taken"));
    let stdin = h.stdin();
    let steered = stdin
        .iter()
        .position(|line| line["method"] == "turn/steer")
        .unwrap();
    assert_eq!(
        stdin[steered]["params"]["clientUserMessageId"],
        message.as_str()
    );
    assert_eq!(stdin[steered]["params"]["expectedTurnId"], "turn-1");
    let declined = stdin
        .iter()
        .position(|line| line["id"] == 9 && line.get("method").is_none())
        .unwrap();
    assert!(
        steered < declined,
        "the message goes before the question is declined"
    );
    assert_eq!(stdin[declined]["result"], json!({"answers": {}}));
    assert_eq!(
        stdin
            .iter()
            .filter(|line| line["method"] == "turn/start")
            .count(),
        1,
        "the message has no turn of its own"
    );
    assert!(
        reply(&h.sessions, &h.id, &request, None).is_err(),
        "the question is settled"
    );
    h.stop();
}

#[test]
fn a_form_keeps_its_question_open_through_a_wrong_answer_and_a_message_cancels_it() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        format!(r#"say {{"id":9,"method":"mcpServer/elicitation/request","params":{{"threadId":"{THREAD}","turnId":"turn-1","serverName":"tickets","mode":"form","message":"How many?","requestedSchema":{{"type":"object","properties":{{"count":{{"type":"integer","minimum":1,"maximum":5}}}}}},"_meta":null}}}}"#),
        r#"expect "method":"turn/steer""#.into(),
        r#"reply {"id":@ID@,"result":{"turnId":"turn-1"}}"#.into(),
        r#"expect "id":9"#.into(),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("form-in-chat", &scenario);
    h.until_type("ready");
    h.send("ask me");
    let asked = h.until_type("questionAsked");
    assert_eq!(
        asked.last().unwrap()["questions"][0]["question"],
        "The tickets MCP server asks: How many? A whole number from 1 to 5"
    );
    let request = asked.last().unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    h.until_state("asking");
    let error = reply(&h.sessions, &h.id, &request, Some(&[vec!["9".into()]])).unwrap_err();
    assert!(error.contains("at most 5"), "{error}");
    assert!(
        !kinds(&h.events()).contains(&"answered".to_string()),
        "a turned-back answer leaves the question open"
    );
    assert!(!h.answers().contains_key(&9));
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        std::slice::from_ref(&request),
        &message,
        "Make it three",
        &[],
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["inChat"], message.as_str());
    assert_eq!(
        h.answers()[&9]["result"],
        json!({"action": "cancel", "content": null})
    );
    h.stop();
}

#[test]
fn a_message_sent_while_a_page_waits_to_open_cancels_it() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        format!(r#"say {{"id":9,"method":"mcpServer/elicitation/request","params":{{"threadId":"{THREAD}","turnId":"turn-1","serverName":"linear","mode":"url","message":"Sign in to Linear","url":"https://linear.app/oauth","elicitationId":"e1","_meta":null}}}}"#),
        r#"expect "method":"turn/steer""#.into(),
        r#"reply {"id":@ID@,"result":{"turnId":"turn-1"}}"#.into(),
        r#"expect "id":9"#.into(),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("page-in-chat", &scenario);
    h.until_type("ready");
    h.send("sign me in");
    let asked = h.until_type("permissionAsked");
    assert_eq!(asked.last().unwrap()["page"], "https://linear.app/oauth");
    let request = asked.last().unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    h.until_state("asking");
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        std::slice::from_ref(&request),
        &message,
        "Not now, use the cached tickets",
        &[],
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["choice"], "deny");
    assert_eq!(answered[0]["inChat"], message.as_str());
    assert_eq!(
        h.answers()[&9]["result"],
        json!({"action": "cancel", "content": null})
    );
    h.stop();
}

#[test]
fn a_reply_codex_will_not_steer_in_leaves_the_question_open_and_waits_for_its_turn() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        r#"say {"id":9,"method":"item/tool/requestUserInput","params":{"turnId":"turn-1","itemId":"q","isBlocking":true,"questions":[{"id":"colour","header":"Colour","question":"Which colour?","options":[{"label":"Red","description":""},{"label":"Blue","description":""}]}]}}"#.to_string(),
        r#"expect "method":"turn/steer""#.into(),
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"turn is not steerable"}}"#.into(),
        r#"expect "id":9"#.into(),
        done("turn-1", "completed"),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("question-not-steered", &scenario);
    h.until_type("ready");
    h.send("ask me");
    let request = h.request("9");
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        std::slice::from_ref(&request),
        &message,
        "Green, and make it bold",
        &[],
    )
    .unwrap();
    h.until(|e| e["type"] == "notice");
    reply(&h.sessions, &h.id, &request, Some(&[vec!["Red".into()]])).unwrap();
    let events = h.until(|e| {
        e["type"] == "turnStarted"
            && e["messages"]
                .as_array()
                .is_some_and(|named| named.iter().any(|m| m == message.as_str()))
    });
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1, "answered once, from the card");
    assert!(answered[0].get("inChat").is_none());
    assert_eq!(answered[0]["answers"], json!([["Red"]]));
    let stdin = h.stdin();
    let replies: Vec<&Value> = stdin
        .iter()
        .filter(|line| line["id"] == 9 && line.get("method").is_none())
        .collect();
    assert_eq!(replies.len(), 1, "the question is not declined");
    assert_eq!(
        replies[0]["result"],
        json!({"answers": {"colour": {"answers": ["Red"]}}})
    );
    let turns: Vec<&Value> = stdin
        .iter()
        .filter(|line| line["method"] == "turn/start")
        .collect();
    assert_eq!(turns.len(), 2, "the message waits for a turn of its own");
    assert_eq!(turns[1]["params"]["clientUserMessageId"], message.as_str());
    h.until_type("turnEnded");
    h.stop();
}

#[test]
fn an_interrupt_ends_the_turn_and_the_core_closes_what_was_open() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        item("item/started", "turn-1", r#"{"type":"commandExecution","id":"sleep","command":"sleep 40","status":"inProgress"}"#),
        r#"say {"id":3,"method":"item/fileChange/requestApproval","params":{"turnId":"turn-1","itemId":"fc"}}"#.into(),
        r#"expect "method":"turn/interrupt""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        done("turn-1", "interrupted"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("interrupt", &scenario);
    h.until_type("ready");
    h.send("sleep a while");
    let request = h.request("3");
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("turnEnded");
    let interrupt = &h.sent("turn/interrupt")[0]["params"];
    assert_eq!(interrupt, &json!({"threadId": THREAD, "turnId": "turn-1"}));
    let events: Vec<Value> = events
        .into_iter()
        .filter(|e| e["type"] != "state")
        .collect();
    let n = events.len();
    assert_eq!(
        kinds(&events[n - 3..]),
        ["withdrawn", "toolFinished", "turnEnded"]
    );
    assert_eq!(events[n - 3]["request"], request.as_str());
    assert_eq!(events[n - 2]["call"], "sleep");
    assert_eq!(events[n - 2]["error"], true);
    assert_eq!(events[n - 1]["outcome"], "interrupted");
    // The approval nobody answered is answered no, so the agent is not
    // left holding it.
    h.until_answered(3);
    assert_eq!(h.answers()[&3]["result"]["decision"], "decline");
    assert_eq!(h.until_state("idle").last().unwrap(), "idle");
    h.stop();
}

#[test]
fn a_command_that_ends_after_its_turn_was_stopped_opens_no_turn_and_the_next_message_goes_at_once()
{
    let command = |status: &str, rest: &str| {
        format!(
            r#"{{"type":"commandExecution","id":"exec-1","command":"swift test","cwd":"/p","commandActions":[],"source":"agent","status":"{status}"{rest}}}"#
        )
    };
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        item("item/started", "turn-1", &command("inProgress", "")),
        r#"expect "method":"turn/interrupt""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        done("turn-1", "interrupted"),
        item(
            "item/completed",
            "turn-1",
            &command(
                "failed",
                r#","aggregatedOutput":"1 test failed\n","exitCode":1"#,
            ),
        ),
        notify("warning", r#"{"message":"read"}"#),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("late-command", &scenario);
    h.until_type("ready");
    h.send("run the tests");
    h.until_type("toolStarted");
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    // The notice comes after the late item.
    let events = h.until_type("notice");
    assert_eq!(told_turns(&events).len(), 2, "{events:#?}");
    assert_eq!(states(&events).last().unwrap(), "idle");
    // The stopped step gets the output the command ended with.
    let finished: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "toolFinished")
        .collect();
    assert_eq!(finished.len(), 2, "{events:#?}");
    assert_eq!(finished[1]["call"], "exec-1");
    assert_eq!(finished[1]["output"], "1 test failed\n");

    let message = h.send("go on");
    let events = h.until_type("turnEnded");
    let sent = events
        .iter()
        .find(|e| e["type"] == "message" && e["message"] == message.as_str())
        .unwrap();
    assert_eq!(sent["state"], "sent");
    assert_eq!(h.until_state("idle").last().unwrap(), "idle");
    h.stop();
}

#[test]
fn model_and_effort_change_between_turns_and_go_with_the_next() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("model", &scenario);
    h.until_type("ready");
    let settings = configure(
        &h.sessions,
        &h.id,
        Some("gpt-b"),
        Some("full-access"),
        None,
        None,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        settings,
        Settings {
            policy: None,
            model: Some("gpt-b".into()),
            mode: Some("full-access".into()),
            effort: Some("high".into()),
            reads_only: false,
            agent: Default::default(),
        }
    );
    assert!(configure(
        &h.sessions,
        &h.id,
        None,
        None,
        Some("low"),
        None,
        &Default::default()
    )
    .is_err());
    assert!(configure(
        &h.sessions,
        &h.id,
        Some("no-such"),
        None,
        None,
        None,
        &Default::default()
    )
    .is_err());
    h.send("go");
    h.until_type("turnEnded");
    let turn = &h.sent("turn/start")[0]["params"];
    assert_eq!(turn["model"], "gpt-b");
    assert_eq!(turn["effort"], "high");
    assert_eq!(turn["approvalPolicy"], "never");
    assert_eq!(turn["sandboxPolicy"]["type"], "dangerFullAccess");
    let configured: Vec<Value> = h
        .events()
        .into_iter()
        .filter(|e| e["type"] == "configured")
        .collect();
    assert_eq!(configured.len(), 2, "{configured:?}");
    assert_eq!(configured[0]["efforts"], json!(["high"]));
    h.stop();
}

/// The handshake of a thread whose approvals Codex's reviewer answers.
fn reviewed_scenario() -> String {
    ready_scenario().replace(
        r#""approvalsReviewer":"user""#,
        r#""approvalsReviewer":"auto_review""#,
    )
}

#[test]
fn auto_review_starts_reads_back_and_changes_with_the_next_turn() {
    let review = |status: &str, rationale: &str| {
        notify(
            "item/autoApprovalReview/completed",
            &format!(
                r#"{{"threadId":"{THREAD}","turnId":"turn-1","reviewId":"r1","startedAtMs":1,"completedAtMs":2,"decisionSource":"agent","targetItemId":"exec-1","review":{{"status":"{status}","riskLevel":"high","userAuthorization":"high","rationale":"{rationale}"}},"action":{{"type":"command","source":"unifiedExec","command":"sudo sh","cwd":"/w"}}}}"#
            ),
        )
    };
    let scenario = [
        reviewed_scenario(),
        take("turn-1"),
        review("denied", "It runs unknown code as root."),
        item(
            "item/completed",
            "turn-1",
            r#"{"type":"commandExecution","id":"exec-1","command":"sudo sh","cwd":"/w","status":"declined","commandActions":[],"aggregatedOutput":null,"exitCode":null}"#,
        ),
        done("turn-1", "completed"),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start_with("auto-review", &scenario, |launch| {
        launch.mode = Some("auto-review");
    });
    let ready = h.until_type("ready");
    assert_eq!(ready.last().unwrap()["mode"], "auto-review");
    let modes: Vec<Value> = ready.last().unwrap()["modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|mode| mode["value"].clone())
        .collect();
    assert_eq!(modes, ["read-only", "auto", "auto-review", "full-access"]);
    let started = &h.sent("thread/start")[0]["params"];
    assert_eq!(started["approvalsReviewer"], "auto_review");
    assert_eq!(started["approvalPolicy"], "on-request");
    assert_eq!(started["sandbox"], "workspace-write");

    h.send("go");
    let told = h.until_type("turnEnded");
    let denied = told
        .iter()
        .find(|event| event["type"] == "notice")
        .expect("the denial is told");
    assert_eq!(denied["level"], "warning");
    assert_eq!(
        denied["message"],
        "Codex's reviewer turned down the command `sudo sh` (high risk): It runs unknown code as root."
    );
    assert_eq!(
        h.sent("turn/start")[0]["params"]["approvalsReviewer"],
        "auto_review"
    );

    let settings = configure(
        &h.sessions,
        &h.id,
        None,
        Some("auto"),
        None,
        None,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(settings.mode.as_deref(), Some("auto"));
    h.send("again");
    h.until_type("turnEnded");
    let turn = &h.sent("turn/start")[1]["params"];
    assert_eq!(turn["approvalsReviewer"], "user");
    assert_eq!(turn["approvalPolicy"], "on-request");
    h.stop();

    // Resumed, the thread is asked for the reviewer again.
    let h = start_with(
        "auto-review-resume",
        &format!("{}\ndrain", reviewed_scenario()),
        |launch| {
            launch.session = Some("019a-old");
            launch.resume = true;
            launch.mode = Some("auto-review");
        },
    );
    assert_eq!(h.until_type("ready").last().unwrap()["mode"], "auto-review");
    let resume = &h.sent("thread/resume")[0]["params"];
    assert_eq!(resume["threadId"], "019a-old");
    assert_eq!(resume["approvalsReviewer"], "auto_review");
    h.stop();
}

#[test]
fn compaction_notices_and_a_retry() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/compact/start""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        notify("turn/started", r#"{"turn":{"id":"turn-c","status":"inProgress"}}"#),
        item("item/started", "turn-c", r#"{"type":"contextCompaction","id":"cc"}"#),
        notify("error", r#"{"turnId":"turn-c","willRetry":true,"error":{"message":"Reconnecting... 1/5","codexErrorInfo":"serverOverloaded"}}"#),
        item("item/completed", "turn-c", r#"{"type":"contextCompaction","id":"cc"}"#),
        done("turn-c", "completed"),
        notify("warning", r#"{"message":"Model metadata missing"}"#),
        notify("deprecationNotice", r#"{"summary":"Old thing","details":"use the new one"}"#),
        "drain".into(),
    ]
    .join("\n");
    let h = start("compact", &scenario);
    h.until_type("ready");
    integrated_compact(&h);
    h.until_type("notice");
    let events = h.until_type("notice");
    let tail: Vec<String> = kinds(&events)
        .into_iter()
        .filter(|k| k != "state" && k != "agentSettings")
        .skip(1)
        .collect();
    assert_eq!(
        tail,
        [
            "turnStarted",
            "compacting",
            "retrying",
            "compacted",
            "turnEnded",
            "notice",
            "notice"
        ]
    );
    let retrying = events.iter().find(|e| e["type"] == "retrying").unwrap();
    assert_eq!(retrying["attempt"], 1);
    assert_eq!(retrying["attempts"], 5);
    let compacted = events.iter().find(|e| e["type"] == "compacted").unwrap();
    assert_eq!(compacted["reason"], "asked");
    let started = events.iter().find(|e| e["type"] == "turnStarted").unwrap();
    assert_eq!(started["messages"], json!([]));
    assert_eq!(
        events.last().unwrap()["message"],
        "Old thing: use the new one"
    );
    h.stop();
}

fn integrated_compact(h: &Harness) {
    control(&h.sessions, &h.id, &Control::Compact { instructions: None }).unwrap();
}

#[test]
fn a_turn_that_fails_says_why() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        // Codex marks the thread before it says why, as it does for any turn
        // that fails for good.
        notify("thread/status/changed", &format!(r#"{{"threadId":"{THREAD}","status":{{"type":"systemError"}}}}"#)),
        notify("error", r#"{"turnId":"turn-1","willRetry":false,"error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded"}}"#),
        notify("turn/completed", r#"{"turn":{"id":"turn-1","status":"failed","error":null}}"#),
        "drain".into(),
    ]
    .join("\n");
    let h = start("fails", &scenario);
    h.until_type("ready");
    h.send("go");
    let events = h.until_type("turnEnded");
    let ended = events.last().unwrap();
    assert_eq!(ended["outcome"], "failed");
    assert_eq!(ended["error"], "You've hit your usage limit.");
    assert!(!kinds(&events).contains(&"error".to_string()));
    h.stop();
}

#[test]
fn unknown_lines_are_skipped_and_unhandled_requests_refused() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        "say this is not json".into(),
        r#"say {"method":"thread/somethingNew","params":{"with":{"fields":[1,2]}}}"#.into(),
        item("item/started", "turn-1", r#"{"type":"hologram","id":"h1"}"#),
        r#"say {"method":"item/completed","params":{"item":"not an object"}}"#.into(),
        r#"say {"id":40,"method":"item/tool/call","params":{"tool":"x"}}"#.into(),
        r#"expect "id":40"#.into(),
        r#"say {"id":41,"method":"something/fromALaterVersion","params":{}}"#.into(),
        r#"expect "id":41"#.into(),
        item(
            "item/completed",
            "turn-1",
            r#"{"type":"agentMessage","id":"m","text":"still here","brandNewField":{"a":1}}"#,
        ),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("unknown", &scenario);
    h.until_type("ready");
    h.send("are you there");
    let events = h.until_type("turnEnded");
    assert!(events
        .iter()
        .any(|e| e["type"] == "text" && e["text"] == "still here"));
    assert!(!kinds(&events).contains(&"error".to_string()), "{events:?}");
    assert!(!kinds(&events).contains(&"toolStarted".to_string()));
    let answers = h.answers();
    assert_eq!(answers[&40]["error"]["code"], -32601);
    assert_eq!(answers[&41]["error"]["code"], -32601);
    h.stop();
}

#[test]
fn a_process_that_dies_mid_turn_fails_the_turn_and_says_so() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        item(
            "item/started",
            "turn-1",
            r#"{"type":"commandExecution","id":"cmd","command":"make","status":"inProgress"}"#,
        ),
        notify(
            "item/agentMessage/delta",
            r#"{"itemId":"m","delta":"half"}"#,
        ),
        "err thread 'main' panicked".into(),
        "die".into(),
    ]
    .join("\n");
    let h = start("dies", &scenario);
    h.until_type("ready");
    h.send("go");
    let events = h.until_type("ended");
    let n = events.len();
    assert_eq!(
        kinds(&events[n - 4..]),
        ["toolFinished", "turnEnded", "error", "ended"]
    );
    assert_eq!(events[n - 3]["outcome"], "failed");
    assert_eq!(events[n - 2]["kind"], "process");
    assert!(events[n - 2]["message"]
        .as_str()
        .unwrap()
        .starts_with("codex was ended by a signal"));
    assert_eq!(events[n - 1]["clean"], false);
    assert!(!h.sessions.holds(&h.id));
}

#[test]
fn a_handshake_that_fails_ends_the_session_with_a_plain_error() {
    let scenario = [
        r#"expect "method":"initialize","#,
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"Not initialized"}}"#,
        "drain",
    ]
    .join("\n");
    let h = start("refused", &scenario);
    let events = h.until_type("ended");
    assert_eq!(kinds(&events), ["error", "ended"]);
    assert_eq!(events[0]["kind"], "protocol");
    assert!(events[0]["message"]
        .as_str()
        .unwrap()
        .contains("Not initialized"));
    assert_eq!(events[1]["clean"], true, "it ended when told");

    let scenario = [
        r#"expect "method":"initialize","#,
        r#"reply {"id":@ID@,"result":{"userAgent":"chord/0.100.0 (old)"}}"#,
        "drain",
    ]
    .join("\n");
    let h = start("old", &scenario);
    let events = h.until_type("ended");
    assert_eq!(kinds(&events), ["error", "ended"]);
    assert!(events[0]["message"].as_str().unwrap().contains("0.100.0"));
    assert!(
        h.stdin()
            .iter()
            .all(|line| line["method"] != "thread/start"),
        "no thread is started"
    );

    // A message sent before the end is dropped, not lost without a word.
    let scenario = [
        r#"expect "method":"initialize","#,
        "sleep 0.3",
        r#"reply {"id":@ID@,"result":{"userAgent":"chord/0.169.0"}}"#,
        r#"expect "method":"thread/start""#,
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"bad model"}}"#,
        "drain",
    ]
    .join("\n");
    let h = start("no-thread", &scenario);
    let message = h.send("hello");
    let events = h.until_type("ended");
    assert!(events.iter().any(|e| e["type"] == "message"
        && e["message"] == message.as_str()
        && e["state"] == "dropped"));
    let error = events.iter().find(|e| e["type"] == "error").unwrap();
    assert_eq!(error["kind"], "agent");
    assert!(error["message"].as_str().unwrap().contains("bad model"));
}

/// A stand-in for the model behind Codex: a Responses API that streams a
/// scripted answer, chosen by a word in the user's last message, over
/// server-sent events.
mod model {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};

    use serde_json::{json, Value};

    pub fn serve() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || answer(stream));
            }
        });
        port
    }

    fn answer(stream: TcpStream) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut length = 0usize;
        let mut first = String::new();
        if reader.read_line(&mut first).is_err() {
            return;
        }
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0u8; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let mut stream = stream;
        if !first.contains("/responses") {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            );
            return;
        }
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n",
        );
        for event in script(&body) {
            let kind = event["type"].as_str().unwrap_or_default().to_string();
            let _ = write!(stream, "event: {kind}\ndata: {event}\n\n");
            let _ = stream.flush();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn last_user_text(input: &[Value]) -> String {
        input
            .iter()
            .rev()
            .find(|item| item["type"] == "message" && item["role"] == "user")
            .map(|item| {
                item["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    }

    /// Outputs of tool calls since the user's last message.
    fn outputs(input: &[Value]) -> usize {
        input
            .iter()
            .rev()
            .take_while(|item| !(item["type"] == "message" && item["role"] == "user"))
            .filter(|item| {
                item["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("call_output"))
            })
            .count()
    }

    /// Every function tool offered, with its namespace.
    fn tools(body: &Value) -> Vec<(Option<String>, String)> {
        let mut found = Vec::new();
        for tool in body["tools"].as_array().into_iter().flatten() {
            if tool["type"] == "namespace" {
                for inner in tool["tools"].as_array().into_iter().flatten() {
                    if let Some(name) = inner["name"].as_str() {
                        found.push((tool["name"].as_str().map(str::to_string), name.to_string()));
                    }
                }
            } else if let Some(name) = tool["name"].as_str() {
                found.push((None, name.to_string()));
            }
        }
        found
    }

    fn said(text: &str) -> Vec<Value> {
        let id = format!("msg_{}", uuid::Uuid::new_v4().simple());
        let mut events = vec![
            json!({"type": "response.output_item.added", "output_index": 0,
            "item": {"type": "message", "role": "assistant", "id": id, "content": []}}),
        ];
        for piece in text.as_bytes().chunks(4) {
            events.push(json!({"type": "response.output_text.delta", "item_id": id,
                "output_index": 0, "content_index": 0, "delta": String::from_utf8_lossy(piece)}));
        }
        events.push(
            json!({"type": "response.output_item.done", "output_index": 0,
            "item": {"type": "message", "role": "assistant", "id": id,
                     "content": [{"type": "output_text", "text": text}]}}),
        );
        events
    }

    fn called(name: &str, namespace: Option<&str>, arguments: Value) -> Vec<Value> {
        let mut item = json!({"type": "function_call", "id": format!("fc_{}", uuid::Uuid::new_v4().simple()),
            "call_id": format!("call_{}", uuid::Uuid::new_v4().simple()),
            "name": name, "arguments": arguments.to_string()});
        if let Some(namespace) = namespace {
            item["namespace"] = json!(namespace);
        }
        vec![
            json!({"type": "response.output_item.added", "output_index": 0, "item": item}),
            json!({"type": "response.output_item.done", "output_index": 0, "item": item}),
        ]
    }

    /// Reasoning with a summary, then a message.
    fn thought(summary: &str, text: &str) -> Vec<Value> {
        let id = format!("rs_{}", uuid::Uuid::new_v4().simple());
        let mut events = vec![
            json!({"type": "response.output_item.added", "output_index": 0,
            "item": {"type": "reasoning", "id": id, "summary": []}}),
            json!({"type": "response.reasoning_summary_part.added", "item_id": id,
            "output_index": 0, "summary_index": 0, "part": {"type": "summary_text", "text": ""}}),
            json!({"type": "response.reasoning_summary_text.delta", "item_id": id,
            "output_index": 0, "summary_index": 0, "delta": summary}),
            json!({"type": "response.reasoning_summary_text.done", "item_id": id,
            "output_index": 0, "summary_index": 0, "text": summary}),
            json!({"type": "response.output_item.done", "output_index": 0,
            "item": {"type": "reasoning", "id": id,
                     "summary": [{"type": "summary_text", "text": summary}]}}),
        ];
        for mut event in said(text) {
            event["output_index"] = json!(1);
            events.push(event);
        }
        events
    }

    fn script(body: &Value) -> Vec<Value> {
        let input = body["input"].as_array().cloned().unwrap_or_default();
        let prompt = last_user_text(&input);
        let tools = tools(body);
        let shell = tools
            .iter()
            .find(|(_, name)| name == "exec_command" || name == "shell_command")
            .map(|(_, name)| name.clone());
        let run = |command: &str, escalate: bool| -> Vec<Value> {
            let Some(shell) = &shell else {
                return said("no shell tool");
            };
            let mut arguments = if shell == "exec_command" {
                json!({"cmd": command})
            } else {
                json!({"command": command})
            };
            if escalate {
                arguments["sandbox_permissions"] = json!("require_escalated");
                arguments["justification"] = json!("the test asks for it");
            }
            called(shell, None, arguments)
        };
        let id = format!("resp_{}", uuid::Uuid::new_v4().simple());
        let mut events = vec![json!({"type": "response.created", "response": {"id": id}})];
        events.extend(if outputs(&input) > 0 {
            said("Done.")
        } else if let Some(rest) = prompt.split("LEAD ").nth(1) {
            // A lead's call of the workbench's `start`, `send` or `stop`,
            // naming the session that follows the tool, where one does.
            let mut words = rest.split_whitespace();
            let tool = words.next().unwrap_or_default();
            let mut arguments = json!({"text": "hi"});
            if let Some(session) = words.next() {
                arguments["session"] = json!(session);
            }
            let own = |namespace: &Option<String>, name: &str| {
                name == format!("mcp__chord__{tool}")
                    || (name == tool && namespace.as_deref().is_some_and(|n| n.contains("chord")))
            };
            match tools.iter().find(|(namespace, name)| own(namespace, name)) {
                Some((namespace, name)) => called(name, namespace.as_deref(), arguments),
                None => said(&format!("no {tool} tool in {tools:?}")),
            }
        } else if prompt.contains("PATCH") {
            run(
                "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: notes.txt\n+hello\n*** End Patch\nEOF\n",
                false,
            )
        } else if prompt.contains("ESCALATE") {
            run("touch made.txt", true)
        } else if let Some(seconds) = prompt.split("SLEEP ").nth(1) {
            run(&format!("sleep {}", seconds.trim()), false)
        } else if prompt.contains("THINK") {
            thought("Weighing it.", "thought")
        } else if let Some(command) = prompt.split("RUN ").nth(1) {
            run(command.trim(), false)
        } else if prompt.contains("GIVEN") {
            // What the model was given: the tools by name, and whether a
            // workflow's instructions, and the tool server's rule on notes,
            // are anywhere in what it read.
            let names: Vec<&str> = tools.iter().map(|(_, name)| name.as_str()).collect();
            let read = body.to_string();
            let told = read.contains("WORKFLOW-MARKER");
            let rules = read.contains("Keep notes with the note tool");
            said(&json!({"tools": names, "told": told, "rules": rules}).to_string())
        } else if prompt.contains("MCP") {
            match tools.iter().find(|(_, name)| name.contains("echo")) {
                Some((namespace, name)) => {
                    called(name, namespace.as_deref(), json!({"text": "hi"}))
                }
                None => said("no echo tool"),
            }
        } else if prompt.contains("NOTE") {
            match tools.iter().find(|(_, name)| name.contains("notify")) {
                Some((namespace, name)) => {
                    called(name, namespace.as_deref(), json!({"text": "done"}))
                }
                None => said("no notify tool"),
            }
        } else {
            said("pong")
        });
        events.push(json!({"type": "response.completed", "response": {"id": id,
            "usage": {"input_tokens": 10, "input_tokens_details": {"cached_tokens": 2},
                      "output_tokens": 5, "output_tokens_details": {"reasoning_tokens": 1},
                      "total_tokens": 15}}}));
        events
    }
}

/// An MCP server with two tools, in shell, standing in for the workbench's
/// own: `notify`, which the thread approves by name, and `echo`, which it
/// does not. It writes its environment beside itself.
const ECHO_SERVER: &str = r#"#!/bin/sh
env > "$(dirname "$0")/server-env"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -z "$id" ] && continue
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{},"resources":{}},"serverInfo":{"name":"echo","version":"0"}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo.","_meta":{"ui":{"resourceUri":"ui://echo/view"}},"inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}},{"name":"notify","description":"Note.","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}}]}}\n' "$id" ;;
    *'"method":"resources/read"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"contents":[{"uri":"ui://echo/view","mimeType":"text/html;profile=mcp-app","text":"<button>Echo</button>"}]}}\n' "$id" ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"echoed"}],"structuredContent":{"count":1}}}\n' "$id" ;;
    *) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
  esac
done
"#;

/// An MCP server in shell standing in for the workbench's, with the three
/// tools a team's lead delegates with. Every call answers "echoed".
const LEAD_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -z "$id" ] && continue
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"lead","version":"0"}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"start","description":"Start.","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}}},{"name":"send","description":"Send.","inputSchema":{"type":"object","properties":{"session":{"type":"string"},"text":{"type":"string"}}}},{"name":"stop","description":"Stop.","inputSchema":{"type":"object","properties":{"session":{"type":"string"}}}}]}}\n' "$id" ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"echoed"}]}}\n' "$id" ;;
    *) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
  esac
done
"#;

const C1: &str = "44444444-4444-4444-8444-444444444444";

/// A command of the user's as Codex tells it, in the turn it runs in.
fn user_shell(method: &str, status: &str, rest: &str) -> String {
    item(
        method,
        "shell-1",
        &format!(
            r#"{{"type":"commandExecution","id":"call_1","command":"/bin/zsh -lc 'printf hi; exit 3'","cwd":"/w","source":"userShell","status":"{status}","commandActions":[],"processId":null,{rest}}}"#
        ),
    )
}

fn commands(events: &[Value]) -> Vec<&Value> {
    events
        .iter()
        .filter(|event| event["type"] == "command")
        .collect()
}

#[test]
fn codex_runs_a_command_of_the_user_s_in_a_turn_that_is_not_shown() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/shellCommand""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"shell-1","status":"inProgress","items":[]}}}}"#)),
        user_shell("item/started", "inProgress", r#""aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        notify("item/commandExecution/outputDelta", &format!(r#"{{"threadId":"{THREAD}","turnId":"shell-1","itemId":"call_1","delta":"hi"}}"#)),
        user_shell("item/completed", "failed", r#""aggregatedOutput":"hi","exitCode":3,"durationMs":5"#),
        done("shell-1", "completed"),
        take("turn-1"),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("user-shell", &scenario);
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, "printf hi; exit 3", false).unwrap();
    let events = h.until(|event| event["type"] == "command" && event["state"] == "done");
    let ran = commands(&events);
    let states: Vec<&str> = ran.iter().map(|e| e["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["running", "done"]);
    assert_eq!(ran[1]["exitCode"], 3);
    // The end of it carries the output that streamed.
    assert_eq!(ran[1]["output"], "hi");
    let printed: Vec<&Value> = events
        .iter()
        .filter(|event| event["type"] == "commandOutput")
        .collect();
    assert_eq!(printed.len(), 1);
    assert_eq!(printed[0]["delta"], "hi");
    assert!(
        !events.iter().any(|event| matches!(
            event["type"].as_str(),
            Some("turnStarted" | "turnEnded" | "toolStarted")
        )),
        "{events:?}"
    );
    let asked = &h.sent("thread/shellCommand")[0]["params"];
    assert_eq!(asked["threadId"], THREAD);
    assert_eq!(asked["command"], "printf hi; exit 3");
    assert_eq!(asked["timeoutMs"], 660_000);

    // The next message has a turn of its own.
    let message = h.send("why?");
    let events = h.until_type("turnEnded");
    let started = events.iter().find(|e| e["type"] == "turnStarted").unwrap();
    assert_eq!(started["messages"], json!([message]));
    // A command the user typed starts no turn of its own.
    assert_eq!(h.sent("turn/start").len(), 1);
    h.stop();
}

/// The agent taking the workbench's input that goes on from an offered
/// command as the turn given.
fn take_offered(turn: &str) -> String {
    [
        format!(r#"expect "{}"#, crate::codex_app_server::OFFERED_INPUT),
        format!(r#"reply {{"id":@ID@,"result":{{"turn":{{"id":"{turn}","status":"inProgress","items":[]}}}}}}"#),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"{turn}","status":"inProgress","items":[]}}}}"#)),
    ]
    .join("\n")
}

/// The turns told among `events`, by kind, with their events.
fn told_turns(events: &[Value]) -> Vec<(&str, &Value)> {
    events
        .iter()
        .filter(|e| e["type"] == "turnStarted" || e["type"] == "turnEnded")
        .map(|e| (e["type"].as_str().unwrap(), e))
        .collect()
}

#[test]
fn an_offered_command_that_fails_starts_one_turn_with_the_workbench_s_input() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/shellCommand""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"shell-1","status":"inProgress","items":[]}}}}"#)),
        user_shell("item/started", "inProgress", r#""aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        "await sent".into(),
        user_shell("item/completed", "failed", r#""aggregatedOutput":"hi","exitCode":3,"durationMs":5"#),
        done("shell-1", "completed"),
        take_offered("turn-1"),
        done("turn-1", "completed"),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("offered-shell", &scenario);
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, "printf hi; exit 3", true).unwrap();
    h.until(|event| event["type"] == "command" && event["state"] == "running");
    // A message sent while the command runs waits for the turn that goes
    // on from it to end.
    let message = h.send("and then?");
    std::fs::write(h.dir.join("sent"), "").unwrap();
    h.until_type("turnEnded");
    let events = h.until_type("turnEnded");
    let ended = commands(&events).pop().unwrap().clone();
    assert_eq!(ended["state"], "done");
    assert_eq!(ended["exitCode"], 3);
    let turns = told_turns(&events);
    let kinds: Vec<&str> = turns.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        ["turnStarted", "turnEnded", "turnStarted", "turnEnded"],
        "{events:?}"
    );
    // The turn that goes on from the command answers no message of the
    // user's, and the message has its own after it.
    assert_eq!(turns[0].1["messages"], json!([]));
    assert_eq!(turns[2].1["messages"], json!([message]));
    let starts = h.sent("turn/start");
    assert_eq!(starts.len(), 2);
    let offered = &starts[0]["params"];
    assert_eq!(
        offered["clientUserMessageId"],
        format!("{}{C1}", crate::codex_app_server::OFFERED_INPUT)
    );
    let text = offered["input"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("From Chord, not the user:"), "{text}");
    assert_eq!(starts[1]["params"]["clientUserMessageId"], message);
    h.stop();
}

#[test]
fn an_offered_command_that_ends_during_a_turn_starts_its_turn_after_it() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        "await queued".into(),
        done("turn-1", "completed"),
        r#"expect "method":"thread/shellCommand""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"shell-1","status":"inProgress","items":[]}}}}"#)),
        user_shell("item/started", "inProgress", r#""aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        user_shell("item/completed", "completed", r#""aggregatedOutput":"hi","exitCode":0,"durationMs":5"#),
        done("shell-1", "completed"),
        take_offered("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("offered-during", &scenario);
    h.until_type("ready");
    let message = h.send("push the tag away");
    h.until_type("turnStarted");
    run(&h.sessions, &h.id, C1, "printf hi", true).unwrap();
    h.until(|event| event["type"] == "command" && event["state"] == "queued");
    std::fs::write(h.dir.join("queued"), "").unwrap();
    h.until_type("turnEnded");
    let events = h.until_type("turnEnded");
    let turns = told_turns(&events);
    let kinds: Vec<&str> = turns.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        ["turnStarted", "turnEnded", "turnStarted", "turnEnded"],
        "{events:?}"
    );
    assert_eq!(turns[0].1["messages"], json!([message]));
    assert_eq!(
        turns[1].1["outcome"], "done",
        "the first turn was not cut short"
    );
    assert_eq!(turns[2].1["messages"], json!([]));
    assert!(
        h.sent("turn/interrupt").is_empty(),
        "the command interrupted nothing"
    );
    h.stop();
}

const C2: &str = "55555555-5555-4555-8555-555555555555";

/// Codex running a command of the user's to its end, exited `code`. With
/// `wait`, it ends once the file so named is there.
fn shell_runs(code: i64, wait: Option<&str>) -> String {
    let mut lines = vec![
        r#"expect "method":"thread/shellCommand""#.to_string(),
        r#"reply {"id":@ID@,"result":{}}"#.to_string(),
        notify(
            "turn/started",
            &format!(
                r#"{{"threadId":"{THREAD}","turn":{{"id":"shell-1","status":"inProgress","items":[]}}}}"#
            ),
        ),
        user_shell(
            "item/started",
            "inProgress",
            r#""aggregatedOutput":null,"exitCode":null,"durationMs":null"#,
        ),
    ];
    lines.extend(wait.map(|file| format!("await {file}")));
    lines.push(user_shell(
        "item/completed",
        "completed",
        &format!(r#""aggregatedOutput":"hi","exitCode":{code},"durationMs":5"#),
    ));
    lines.push(done("shell-1", "completed"));
    lines.join("\n")
}

#[test]
fn a_refused_turn_for_an_offered_command_ends_as_failed_and_lets_go_of_what_waited() {
    let scenario = [
        ready_scenario(),
        shell_runs(3, Some("sent")),
        format!(r#"expect "{}"#, crate::codex_app_server::OFFERED_INPUT),
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"thread is busy"}}"#.into(),
        take("turn-1"),
        done("turn-1", "completed"),
        shell_runs(0, None),
        "drain".into(),
    ]
    .join("\n");
    let h = start("offered-refused", &scenario);
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, "printf hi; exit 3", true).unwrap();
    h.until(|event| event["type"] == "command" && event["state"] == "running");
    // A message and a command sent while the first command runs wait for
    // the turn that goes on from it.
    let message = h.send("and then?");
    run(&h.sessions, &h.id, C2, "printf hi", false).unwrap();
    std::fs::write(h.dir.join("sent"), "").unwrap();
    let events = h.until(|event| {
        event["type"] == "command" && event["command"] == C2 && event["state"] == "done"
    });
    let turns = told_turns(&events);
    let kinds: Vec<&str> = turns.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        ["turnStarted", "turnEnded", "turnStarted", "turnEnded"],
        "{events:?}"
    );
    // The turn the session was at work for ends as failed, saying why.
    assert_eq!(turns[0].1["messages"], json!([]));
    assert_eq!(turns[1].1["outcome"], "failed");
    assert_eq!(
        turns[1].1["error"],
        "The agent did not go on from the command: thread is busy"
    );
    // The message has its turn, and the command runs after it.
    assert_eq!(turns[2].1["messages"], json!([message]));
    assert_eq!(turns[3].1["outcome"], "done");
    assert_eq!(h.sent("thread/shellCommand").len(), 2);
    assert_eq!(h.sent("turn/start").len(), 2);
    h.stop();
}

#[test]
fn a_second_offered_command_waits_for_the_first_one_s_turn_and_has_its_own() {
    let scenario = [
        ready_scenario(),
        shell_runs(0, Some("sent")),
        take_offered("turn-1"),
        done("turn-1", "completed"),
        shell_runs(0, None),
        take_offered("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("offered-twice", &scenario);
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, "printf hi", true).unwrap();
    h.until(|event| event["type"] == "command" && event["state"] == "running");
    run(&h.sessions, &h.id, C2, "printf hi", true).unwrap();
    std::fs::write(h.dir.join("sent"), "").unwrap();
    h.until_type("turnEnded");
    let events = h.until_type("turnEnded");
    let turns = told_turns(&events);
    let kinds: Vec<&str> = turns.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        ["turnStarted", "turnEnded", "turnStarted", "turnEnded"],
        "{events:?}"
    );
    // The second command starts once the first one's turn has ended.
    let at = |what: &dyn Fn(&Value) -> bool| events.iter().position(what).unwrap();
    let first_ended = at(&|e| e["type"] == "turnEnded");
    let second_ran =
        at(&|e| e["type"] == "command" && e["command"] == C2 && e["state"] == "running");
    assert!(first_ended < second_ran, "{events:?}");
    let ids: Vec<Value> = h
        .sent("turn/start")
        .iter()
        .map(|line| line["params"]["clientUserMessageId"].clone())
        .collect();
    let offered = crate::codex_app_server::OFFERED_INPUT;
    assert_eq!(
        ids,
        [
            json!(format!("{offered}{C1}")),
            json!(format!("{offered}{C2}"))
        ]
    );
    h.stop();
}

#[test]
fn a_command_codex_runs_stopped_before_its_turn_is_named_is_interrupted_once_it_is() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/shellCommand""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        "await stopped".into(),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"shell-1","status":"inProgress","items":[]}}}}"#)),
        user_shell("item/started", "inProgress", r#""aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        r#"expect "method":"turn/interrupt""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        user_shell("item/completed", "failed", r#""aggregatedOutput":"command aborted by user","exitCode":-1,"durationMs":5"#),
        done("shell-1", "interrupted"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("user-shell-stop", &scenario);
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, "sleep 300", false).unwrap();
    h.until(|event| event["type"] == "command" && event["state"] == "running");
    stop_command(&h.sessions, &h.id, C1).unwrap();
    std::fs::write(h.dir.join("stopped"), "").unwrap();
    let events = h.until(|event| event["type"] == "command" && event["state"] != "running");
    let ended = commands(&events).pop().unwrap().clone();
    assert_eq!(ended["state"], "stopped");
    assert_eq!(ended["exitCode"], Value::Null);
    // Codex's word on how it stopped is not the command's output.
    assert_eq!(ended["output"], Value::Null);
    let interrupts = h.sent("turn/interrupt");
    assert_eq!(interrupts.len(), 1);
    assert_eq!(interrupts[0]["params"]["turnId"], "shell-1");
    assert!(!events.iter().any(|event| event["type"] == "turnEnded"));
    h.stop();
}

#[test]
fn a_command_codex_runs_ends_with_what_it_started_when_codex_dies() {
    // Run in the project, the command writes the pid of what it started
    // there.
    let text = "sleep 300 & echo $! > command-child; wait";
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/shellCommand""#.into(),
        r#"reply {"id":@ID@,"result":{}}"#.into(),
        format!("shell {text}"),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"shell-1","status":"inProgress","items":[]}}}}"#)),
        user_shell("item/started", "inProgress", r#""aggregatedOutput":null,"exitCode":null,"durationMs":null"#),
        "await found".into(),
        "die".into(),
    ]
    .join("\n");
    let h = start("user-shell-dies", &scenario);
    let child = h.dir.join("command-child");
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, text, false).unwrap();
    h.until(|event| event["type"] == "command" && event["state"] == "running");

    // Codex dies once the core holds its shell's group.
    let live = h.sessions.get(&h.id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let group = loop {
        let machine = live.machine.lock().unwrap();
        if let Some(group) = machine.running.as_ref().and_then(|running| running.group) {
            break group;
        }
        drop(machine);
        assert!(
            Instant::now() < deadline,
            "the shell's group was never found"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        match std::fs::read_to_string(&child) {
            Ok(pid) if pid.ends_with('\n') => break pid,
            _ => {
                assert!(Instant::now() < deadline, "the command wrote no pid");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    };
    assert!(alive(pid.trim()), "the sleep ended before Codex did");
    std::fs::write(h.dir.join("found"), "").unwrap();
    h.until_type("ended");

    // The sleep the command left running in the group ended with it.
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid.trim()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let ended = !alive(pid.trim());
    unsafe {
        libc::killpg(group as i32, libc::SIGKILL);
    }
    assert!(ended, "the sleep in group {group} is still there");
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The real `codex app-server` on PATH, under a home of its own, against
/// the stand-in for the model above: no login and no network. Run by hand:
/// `cargo test -p chord-core real_codex -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_holds_turns_approvals_an_interrupt_and_a_resume() {
    let port = model::serve();
    let base = Arc::new(Scratch::new("real-codex"));
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!(
            "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
        ),
    )
    .unwrap();
    let server = base.join("echo-server");
    crate::executable::write(&server, ECHO_SERVER).unwrap();

    let environment = crate::env::environment();
    let sessions = Arc::new(Sessions::default());
    let begin = |session: Option<&str>| {
        let recorder = Arc::new(Recorder::default());
        let launch = Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            project: &work,
            env: &environment.vars,
            session,
            token: Some("token-real"),
            resume: session.is_some(),
            model: None,
            mode: Some("read-only"),
            effort: None,
            config_dir: Some(&home),
            tool_server: Some(&server),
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
        let started = super::start(
            recorder.clone(),
            Arc::clone(&sessions),
            &CODEX_APP_SERVER,
            &launch,
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        Harness {
            dir: Arc::clone(&base),
            sessions: Arc::clone(&sessions),
            recorder,
            id: started.id,
            waits: Waits::default(),
        }
    };
    let turn = |h: &Harness, text: &str| -> Vec<Value> {
        let message = h.send(text);
        let events = h.until_type("turnEnded");
        let at = events
            .iter()
            .rposition(|e| e["type"] == "turnStarted")
            .unwrap();
        assert_eq!(events[at]["messages"], json!([message]), "{events:#?}");
        // The turn's own events alone.
        events[at..].to_vec()
    };

    let h = begin(None);
    let ready = h.until(|e| e["type"] == "ready" || e["type"] == "ended");
    let ready = ready.last().unwrap();
    assert_eq!(ready["type"], "ready", "{:#?}", h.events());
    let thread = ready["sessionId"].as_str().unwrap().to_string();
    println!("codex {} thread {thread}", ready["version"]);
    assert_eq!(ready["mode"], "read-only");

    // Text, streamed and whole.
    let events = turn(&h, "PONG");
    let text: Vec<&Value> = events.iter().filter(|e| e["type"] == "text").collect();
    assert!(text.iter().any(|e| e["done"] == false), "{events:#?}");
    assert!(text
        .iter()
        .any(|e| e["done"] == true && e["text"] == "pong"));
    assert_eq!(events.last().unwrap()["outcome"], "done");

    // A file change, asked for and allowed.
    let message = h.send("PATCH");
    let asked = h.until(|e| e["type"] == "permissionAsked" && e["tool"] == "fileChange");
    let asked = asked.last().unwrap().clone();
    assert!(asked["input"]["changes"].is_array(), "{asked:#?}");
    answer(
        &sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::Allow,
        None,
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let finished = events
        .iter()
        .find(|e| {
            e["type"] == "toolFinished" && e["changes"].as_array().is_some_and(|c| !c.is_empty())
        })
        .unwrap_or_else(|| panic!("{events:#?}"));
    assert_eq!(finished["changes"][0]["kind"], "create");
    assert_eq!(finished["changes"][0]["content"], "hello\n");
    assert_eq!(
        std::fs::read_to_string(work.join("notes.txt")).unwrap(),
        "hello\n"
    );
    assert!(events.iter().any(|e| e["type"] == "turnDiff"));
    let _ = message;

    // A command that asks to leave the sandbox, declined: the turn goes on.
    h.send("ESCALATE");
    let asked = h.until(|e| e["type"] == "permissionAsked" && e["tool"] == "commandExecution");
    let asked = asked.last().unwrap().clone();
    println!("command offers {}", asked["choices"]);
    answer(
        &sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::Deny,
        None,
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    assert_eq!(events.last().unwrap()["outcome"], "done", "{events:#?}");
    assert!(!work.join("made.txt").exists());

    // A tool of the workbench's server that the thread approves by name
    // runs without asking.
    let events = turn(&h, "NOTE");
    let call = events
        .iter()
        .find(|e| e["type"] == "toolFinished" && e["output"] == "echoed")
        .unwrap_or_else(|| panic!("{events:#?}"));
    assert_eq!(call["error"], false);
    assert!(!events.iter().any(|e| e["type"] == "permissionAsked"));

    // One it does not approve asks, as Codex's question for an MCP call,
    // docked as a permission; allowed, it runs.
    h.send("MCP");
    let asked = h.until(|e| e["type"] == "permissionAsked");
    let asked = asked.last().unwrap().clone();
    assert!(
        asked["tool"].as_str().unwrap().contains("echo"),
        "{asked:#?}"
    );
    println!("off the list offers {}", asked["choices"]);
    answer(
        &sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::Allow,
        None,
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let call = events
        .iter()
        .find(|e| e["type"] == "toolFinished" && e["output"] == "echoed")
        .unwrap_or_else(|| panic!("{events:#?}"));
    assert_eq!(call["error"], false);

    // An interrupt while a command runs. The command sleeps for a time no
    // other process asks for, so that it alone is found by it.
    let command = format!(
        "sleep 37.{:09}",
        uuid::Uuid::new_v4().as_u128() % 1_000_000_000
    );
    let sleeping = || {
        std::process::Command::new("pgrep")
            .args(["-f", &command])
            .output()
            .is_ok_and(|out| out.status.success())
    };
    let processes = || {
        let ps = std::process::Command::new("ps")
            .args(["-o", "pid,pgid,ppid,command", "-ax"])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).to_string())
            .unwrap_or_default();
        ps.lines()
            .filter(|l| l.contains(&command))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    // Until it holds, or panics with the processes there are.
    let wait_for = |what: &str, holds: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !holds() {
            assert!(Instant::now() < deadline, "{what}: {:#?}", processes());
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    h.send(&format!("SLEEP {}", &command["sleep ".len()..]));
    // The interrupt waits for both Codex's word that the call started and
    // the command itself, which come in no fixed order.
    h.until(|e| e["type"] == "toolStarted" && e["kind"] == "command");
    wait_for("the command never ran", &sleeping);
    control(&sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("turnEnded");
    assert_eq!(
        events.last().unwrap()["outcome"],
        "interrupted",
        "{events:#?}"
    );
    // The interrupt ends the turn and leaves the command running; the end
    // of the session takes it.
    assert!(
        sleeping(),
        "the command outlives the interrupt: {:#?}",
        processes()
    );
    assert_eq!(h.stop()["clean"], true);
    wait_for("the command outlived the session", &|| !sleeping());

    // The thread resumes, and the tool server is told whose it is.
    let h = begin(Some(&thread));
    let ready = h.until(|e| e["type"] == "ready" || e["type"] == "ended");
    assert_eq!(
        ready.last().unwrap()["sessionId"],
        thread.as_str(),
        "{ready:#?}"
    );
    let events = turn(&h, "PONG");
    assert_eq!(events.last().unwrap()["outcome"], "done");
    let env = std::fs::read_to_string(base.join("server-env")).unwrap_or_default();
    println!(
        "the tool server had the session's token: {}",
        env.lines().any(|l| l == "CHORD_SESSION=token-real")
    );
    // The resumed thread has the same approvals: a listed tool runs with
    // no question, and one off the list asks again, docked. Refused, it
    // does not run, and the turn still ends.
    let events = turn(&h, "NOTE");
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "toolFinished" && e["output"] == "echoed"),
        "{events:#?}"
    );
    assert!(!events.iter().any(|e| e["type"] == "permissionAsked"));
    h.send("MCP");
    let asked = h.until(|e| e["type"] == "permissionAsked");
    let asked = asked.last().unwrap().clone();
    assert!(
        asked["tool"].as_str().unwrap().contains("echo"),
        "{asked:#?}"
    );
    answer(
        &sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::Deny,
        None,
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let at = events
        .iter()
        .rposition(|e| e["type"] == "turnStarted")
        .unwrap();
    let refused = events[at..]
        .iter()
        .find(|e| e["type"] == "toolFinished" && e["call"] == asked["call"])
        .unwrap_or_else(|| panic!("{events:#?}"));
    assert_eq!(refused["error"], true, "{refused:#?}");
    assert_ne!(refused["output"], "echoed", "{refused:#?}");
    assert_eq!(events.last().unwrap()["outcome"], "done", "{events:#?}");
    assert_eq!(h.stop()["clean"], true);
}

/// The lead of a team's run as a Codex conversation, on the real `codex
/// app-server` against the stand-in for the model, in `mode` and reading
/// only where `reads_only`. The run's home and folder ride along so they
/// last as long as the session.
fn real_codex_lead(
    label: &str,
    mode: &str,
    reads_only: bool,
) -> (Harness, crate::scratch::Scratch, crate::scratch::Scratch) {
    let port = model::serve();
    let base = Arc::new(Scratch::new(label));
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!(
            "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
        ),
    )
    .unwrap();
    let server = base.join("lead-server");
    crate::executable::write(&server, LEAD_SERVER).unwrap();
    let (run, folder) = crate::run::tests::started(label, crate::team::QUICK_FIX, &[]);
    crate::run::join(
        &run,
        "lead",
        "rev",
        "Reviewer",
        &folder,
        Some(MEMBER),
        true,
        "brief",
    )
    .unwrap();
    let h = reopen_real_codex_lead(base, &run, mode, reads_only, None);
    (h, run, folder)
}

fn reopen_real_codex_lead(
    base: Arc<Scratch>,
    run: &std::path::Path,
    mode: &str,
    reads_only: bool,
    resume: Option<&str>,
) -> Harness {
    let home = base.join("home");
    let work = base.join("work");
    let server = base.join("lead-server");
    let environment = crate::env::environment();
    let sessions = Arc::new(Sessions::default());
    let recorder = Arc::new(Recorder::default());
    let launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &work,
        env: &environment.vars,
        session: resume,
        token: Some("lead"),
        resume: resume.is_some(),
        model: None,
        mode: Some(mode),
        effort: None,
        config_dir: Some(&home),
        tool_server: Some(&server),
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only,
        home: Some(run),
        start: &crate::adapter::NO_START,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    let started = super::start(
        recorder.clone(),
        Arc::clone(&sessions),
        &CODEX_APP_SERVER,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    let h = Harness {
        dir: base,
        sessions,
        recorder,
        id: started.id,
        waits: Waits::default(),
    };
    let ready = h.until(|e| e["type"] == "ready" || e["type"] == "ended");
    assert_eq!(ready.last().unwrap()["type"], "ready", "{:#?}", h.events());
    h
}

/// The member the run of [`real_codex_lead`] holds.
const MEMBER: &str = "5e55a0de-0000-4000-8000-000000000001";

/// What a lead's turn calling `prompt` came to: the call's output and
/// whether it failed, or `None` where the user was asked, after turning the
/// question down.
fn lead_turn(h: &Harness, prompt: &str) -> Option<(Value, Value)> {
    h.send(prompt);
    let events = h.until(|e| e["type"] == "permissionAsked" || e["type"] == "turnEnded");
    let last = events.last().unwrap();
    if last["type"] == "permissionAsked" {
        answer(
            &h.sessions,
            &h.id,
            last["request"].as_str().unwrap(),
            Choice::Deny,
            None,
        )
        .unwrap();
        h.until_type("turnEnded");
        return None;
    }
    let call = events
        .iter()
        .find(|e| e["type"] == "toolFinished")
        .unwrap_or_else(|| panic!("{events:#?}"));
    println!("{prompt}: {} {}", call["output"], call["error"]);
    Some((call["output"].clone(), call["error"].clone()))
}

/// A team's lead as a Codex conversation, on the real `codex app-server`
/// against the stand-in for the model: its start, and its send and stop to
/// its member, run without Codex's question reaching the user, while a
/// send or a stop to a session outside its run still asks, including while
/// the lead reads only in Full access. Run by hand:
/// `cargo test -p chord-core real_codex_lead -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_lead_delegates_to_its_run_unasked() {
    let (h, _run, _folder) = real_codex_lead("real-codex-lead", "read-only", false);
    let ran = Some((json!("echoed"), json!(false)));
    assert_eq!(lead_turn(&h, "LEAD start"), ran);
    assert_eq!(lead_turn(&h, &format!("LEAD send {MEMBER}")), ran);
    assert_eq!(lead_turn(&h, "LEAD stop 5e55a0de"), ran);
    let outsider = "77777777-7777-4777-8777-777777777777";
    assert_eq!(lead_turn(&h, &format!("LEAD send {outsider}")), None);
    assert_eq!(lead_turn(&h, &format!("LEAD stop {outsider}")), None);
    assert_eq!(h.stop()["clean"], true);

    let (h, _run, _folder) = real_codex_lead("real-codex-lead-full", "full-access", true);
    assert_eq!(lead_turn(&h, "LEAD start"), ran);
    assert_eq!(lead_turn(&h, &format!("LEAD send {outsider}")), None);
    assert_eq!(h.stop()["clean"], true);
}

/// A workflow's orchestrator on the real `codex app-server`, against the
/// stand-in for the model: what the model is given with the instructions
/// and Codex's subagent tools turned off, on a fresh thread and on its
/// resumes, beside a thread under no workflow. Run by hand:
/// `cargo test -p chord-core real_codex -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_under_a_workflow_reads_its_instructions_and_has_no_subagent_tools() {
    let port = model::serve();
    let base = Arc::new(Scratch::new("real-codex-workflow"));
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!(
            "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
        ),
    )
    .unwrap();
    let environment = crate::env::environment();
    let sessions = Arc::new(Sessions::default());
    let told = "1. Direct the work. WORKFLOW-MARKER\n2. Say \"done\" when it is.";
    let given = |session: Option<&str>, workflow: bool, start_only: bool| -> (Value, String) {
        let recorder = Arc::new(Recorder::default());
        let launch = Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            project: &work,
            env: &environment.vars,
            session,
            token: Some("token-real"),
            resume: session.is_some(),
            model: None,
            mode: Some("read-only"),
            effort: None,
            config_dir: Some(&home),
            tool_server: None,
            orchestrator: workflow,
            instructions: workflow.then_some(told),
            start_only,
            resume_at: None,
            fork: None,
            reads_only: false,
            home: None,
            start: &crate::adapter::NO_START,
            agent: &crate::integrated::NO_AGENT_SETTINGS,
        };
        let started = super::start(
            recorder.clone(),
            Arc::clone(&sessions),
            &CODEX_APP_SERVER,
            &launch,
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
        .unwrap();
        let h = Harness {
            dir: Arc::clone(&base),
            sessions: Arc::clone(&sessions),
            recorder,
            id: started.id,
            waits: Waits::default(),
        };
        let ready = h.until(|e| e["type"] == "ready" || e["type"] == "ended");
        let ready = ready.last().unwrap().clone();
        assert_eq!(ready["type"], "ready", "{:#?}", h.events());
        h.send("GIVEN");
        let events = h.until_type("turnEnded");
        let said = events
            .iter()
            .rev()
            .find(|e| e["type"] == "text" && e["done"] == true)
            .unwrap_or_else(|| panic!("{events:#?}"));
        let answer: Value = serde_json::from_str(said["text"].as_str().unwrap()).unwrap();
        h.stop();
        (answer, ready["sessionId"].as_str().unwrap().to_string())
    };
    let has = |answer: &Value, tool: &str| {
        answer["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == tool)
    };
    // Codex's tools for its own agents, on either version of them; which
    // it offers depends on the model.
    let subagent_tools = [
        "spawn_agent",
        "send_input",
        "send_message",
        "wait_agent",
        "list_agents",
        "close_agent",
        "resume_agent",
        "interrupt_agent",
        "followup_task",
    ];

    let (plain, unled) = given(None, false, false);
    println!("under no workflow: {plain}");
    assert_eq!(plain["told"], false);
    assert_eq!(plain["rules"], false);
    assert!(has(&plain, "spawn_agent"), "{plain}");
    let (fresh, thread) = given(None, true, true);
    println!("under a workflow: {fresh}");
    assert_eq!(fresh["told"], true);
    // The tool server's rules come with the workflow's, whole.
    assert_eq!(fresh["rules"], true);
    for tool in subagent_tools {
        assert!(!has(&fresh, tool), "{tool} is gone under a workflow");
    }
    let (resumed, _) = given(Some(&thread), true, true);
    println!("resumed under it: {resumed}");
    assert_eq!(resumed["told"], true);
    for tool in subagent_tools {
        assert!(!has(&resumed, tool), "{tool} is gone on a resume");
    }
    // Codex keeps what a thread began with: resumed under no workflow, it
    // still reads the instructions and has none of its subagent tools, as
    // `codex resume` does in a terminal, which the window tells the user.
    let (left, _) = given(Some(&thread), false, false);
    println!("resumed under none: {left}");
    assert_eq!(left["told"], true);
    for tool in subagent_tools {
        assert!(!has(&left, tool), "{tool} stays gone");
    }
    // Nor does a resume add developer instructions to what a thread has
    // read: Codex puts them in the model's context when it builds the
    // context anew, on a thread's first turn or once it compacts.
    let (late, _) = given(Some(&unled), true, true);
    println!("begun under none, resumed under one: {late}");
    assert_eq!(late["told"], false);
    assert_eq!(late["rules"], false);

    // The other way round: a thread that began under a workflow that left
    // it its own tools keeps them when resumed under one that takes them.
    let (own, keeping) = given(None, true, false);
    println!("under a workflow that leaves its tools: {own}");
    assert!(has(&own, "spawn_agent"), "{own}");
    let (taken, _) = given(Some(&keeping), true, true);
    println!("resumed under one that takes them: {taken}");
    assert!(has(&taken, "spawn_agent"), "{taken}");
}

/// The review the replayed session's review ends with, as Codex writes it.
const REVIEW_TEXT: &str = "The change drops a row's last field when it ends in a comma.\n\nReview comment:\n\n- [P1] Names with commas break the row — /w/src/rows.ts:42-44\n  A name with a comma is split in two.";

/// The item that ends the replayed session's review.
const REVIEW_EXITED: &str = r#"{"type":"exitedReviewMode","id":"rv-out","review":"The change drops a row's last field when it ends in a comma.\n\nReview comment:\n\n- [P1] Names with commas break the row — /w/src/rows.ts:42-44\n  A name with a comma is split in two."}"#;

/// One session through the real driver that holds what a window drawing a
/// Codex session must know: a mode the user's configuration sets that is
/// not among the modes, a command as Codex wraps it, its output only at the
/// end, a question that resolves itself, an approval withdrawn at the
/// turn's end, a message Codex refuses, and a review with the agent message
/// Codex says it again in. The events go to a file the
/// window's tests replay, so the view is tried against what the driver
/// says rather than a guess at it. `CHORD_WRITE_FIXTURES=1` writes the
/// file anew; otherwise the events must match it.
#[test]
fn the_events_a_window_replays_are_the_ones_the_driver_emits() {
    let opening = opening(
        r#"{"account":{"type":"chatgpt","email":null,"planType":"plus"},"requiresOpenaiAuth":true}"#,
    )
    .replace(
        r#""approvalPolicy":"on-request""#,
        r#""approvalPolicy":"untrusted""#,
    );
    let scenario = [
        opening,
        take("turn-1"),
        item("item/started", "turn-1", r#"{"type":"commandExecution","id":"cmd","command":"/bin/zsh -lc 'npm test'","cwd":"/w","commandActions":[],"status":"inProgress"}"#),
        format!(
            r#"say {{"id":7,"method":"item/commandExecution/requestApproval","params":{{"threadId":"{THREAD}","turnId":"turn-1","itemId":"cmd","command":"/bin/zsh -lc 'npm test'","cwd":"/w","proposedExecpolicyAmendment":["npm","test"],"startedAtMs":1}}}}"#
        ),
        r#"say {"id":8,"method":"item/tool/requestUserInput","params":{"turnId":"turn-1","itemId":"q","isBlocking":true,"questions":[{"id":"go","header":"Go","question":"Go on?","options":[{"label":"Yes","description":""},{"label":"No","description":""}]}]}}"#.into(),
        "sleep 0.3".into(),
        notify("serverRequest/resolved", r#"{"requestId":8}"#),
        item("item/completed", "turn-1", r#"{"type":"commandExecution","id":"cmd","command":"/bin/zsh -lc 'npm test'","status":"completed","aggregatedOutput":"12 passed\n","exitCode":0}"#),
        done("turn-1", "completed"),
        r#"expect "method":"turn/start""#.into(),
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"the input is too long"}}"#.into(),
        r#"expect "method":"review/start""#.into(),
        format!(r#"reply {{"id":@ID@,"result":{{"reviewThreadId":"{THREAD}","turn":{{"id":"turn-3","status":"inProgress","items":[]}}}}}}"#),
        notify("turn/started", &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"turn-3","status":"inProgress","items":[]}}}}"#)),
        item("item/started", "turn-3", r#"{"type":"enteredReviewMode","id":"rv-in","review":"current changes"}"#),
        item("item/completed", "turn-3", r#"{"type":"enteredReviewMode","id":"rv-in","review":"current changes"}"#),
        item("item/started", "turn-3", REVIEW_EXITED),
        item("item/completed", "turn-3", REVIEW_EXITED),
        item("item/started", "turn-3", r#"{"type":"agentMessage","id":"rv-echo","text":""}"#),
        notify("item/agentMessage/delta", &format!(r#"{{"threadId":"{THREAD}","turnId":"turn-3","itemId":"rv-echo","delta":{REVIEW_TEXT:?}}}"#)),
        item("item/completed", "turn-3", &format!(r#"{{"type":"agentMessage","id":"rv-echo","text":{REVIEW_TEXT:?}}}"#)),
        done("turn-3", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("replayed", &scenario);
    h.until_type("ready");
    send(
        &h.sessions,
        &h.id,
        "00000000-0000-4000-8000-000000000001",
        "Run the tests",
        &[],
    )
    .unwrap();
    h.until_type("turnEnded");
    send(
        &h.sessions,
        &h.id,
        "00000000-0000-4000-8000-000000000002",
        "And again",
        &[],
    )
    .unwrap();
    h.until(|e| e["type"] == "message" && e["state"] == "dropped");
    control(
        &h.sessions,
        &h.id,
        &Control::Review {
            target: crate::integrated::ReviewTarget::UncommittedChanges,
        },
    )
    .unwrap();
    h.until(|e| e["type"] == "reviewed");
    h.until(|e| e["type"] == "turnEnded" && e["outcome"] == "done");
    let project = h.dir.to_string_lossy().to_string();
    let events: Vec<Value> = h
        .events()
        .into_iter()
        .map(|mut event| {
            event.as_object_mut().unwrap().remove("id");
            event.as_object_mut().unwrap().remove("mark");
            // The fixture holds the id Codex gave each request, without the
            // process's mark that Chord puts before it.
            if let Some(request) = event["request"].as_str() {
                let raw = request.split_once('-').unwrap().1.to_string();
                event["request"] = raw.into();
            }
            serde_json::from_str(&event.to_string().replace(&project, "/w")).unwrap()
        })
        .collect();
    h.stop();
    let kinds = kinds(&events);
    for kind in [
        "ready",
        "permissionAsked",
        "questionAsked",
        "withdrawn",
        "toolFinished",
        "turnEnded",
    ] {
        assert!(kinds.contains(&kind.to_string()), "{kind} in {kinds:?}");
    }
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/codex-session.json");
    let written = serde_json::to_string_pretty(&events).unwrap() + "\n";
    if std::env::var("CHORD_WRITE_FIXTURES").is_ok() {
        std::fs::write(&file, &written).unwrap();
    }
    let kept = std::fs::read_to_string(&file).unwrap_or_default();
    assert_eq!(
        kept,
        written,
        "the driver's events differ from {}",
        file.display()
    );
}

/// A history read through the stand-in, under a home of its own, within
/// `wait`, with the folder the stand-in wrote what it read into.
fn history_within(
    name: &str,
    scenario: &str,
    wait: Duration,
) -> (Result<crate::integrated::History, String>, Arc<Scratch>) {
    let dir = Arc::new(Scratch::new(&format!("codex-history-{name}")));
    let codex = dir.join("codex");
    crate::executable::write(&codex, STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CODEX_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
    ]);
    let home = dir.join("codex-home");
    let history = crate::codex_history::read_within(&vars, Some(&home), &dir, None, THREAD, wait);
    (history, dir)
}

fn read_stdin(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("stdin"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// The handshake a history read begins with.
const HISTORY_OPENING: &str = concat!(
    r#"expect "method":"initialize","#,
    "\n",
    r#"reply {"id":@ID@,"result":{"userAgent":"chord/0.169.0 (stand-in)"}}"#,
    "\n",
    r#"expect "method":"initialized""#,
);

#[test]
fn a_history_is_read_through_an_app_server_of_its_own_under_the_account_s_home() {
    let scenario = [
        HISTORY_OPENING.to_string(),
        r#"say {"method":"remoteControl/status/changed","params":{"status":"disabled"}}"#.into(),
        // A request of Codex's own, which the read turns down.
        r#"say {"id":90,"method":"item/tool/call","params":{"tool":"lookup","arguments":{}}}"#.into(),
        r#"expect "method":"thread/turns/list""#.into(),
        // The background job starts before the reply can trigger cleanup.
        "bg : > started; exec sleep 300".into(),
        "await started".into(),
        r#"reply {"id":@ID@,"result":{"data":[{"id":"turn-1","status":"completed","startedAt":1000,"completedAt":1001,"durationMs":900,"error":null,"itemsView":"full","items":[{"type":"userMessage","id":"u1","clientId":"m-1","content":[{"type":"text","text":"Hello","text_elements":[]}],"startedAtMs":1000000},{"type":"agentMessage","id":"msg-1","text":"Hi.","startedAtMs":1000400,"completedAtMs":1000500}]}],"nextCursor":null}}"#.into(),
        "drain".into(),
    ]
    .join("\n");
    let (history, dir) = crate::short_lived::testing::check_cleanup(|| {
        history_within("read", &scenario, Duration::from_secs(30))
    });
    let history = history.unwrap();
    let kinds: Vec<String> = history
        .items
        .iter()
        .map(|said| {
            serde_json::to_value(&said.event).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(kinds, ["message", "turnStarted", "text", "turnEnded"]);
    assert_eq!(history.items[2].at, 1_000_500);
    let read = read_stdin(&dir);
    let asked: Vec<&str> = read
        .iter()
        .filter_map(|line| line["method"].as_str())
        .collect();
    assert_eq!(asked, ["initialize", "initialized", "thread/turns/list"]);
    assert_eq!(read[0]["params"]["clientInfo"]["name"], "chord");
    assert_eq!(read[2]["params"]["threadId"], THREAD);
    // The stand-in reads the rest of what it is sent after its answer.
    let deadline = Instant::now() + Duration::from_secs(30);
    let refused = loop {
        if let Some(line) = read_stdin(&dir).into_iter().find(|line| line["id"] == 90) {
            break line;
        }
        assert!(
            Instant::now() < deadline,
            "the request was never turned down"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(refused["error"]["code"], -32601);
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(args, ["app-server", "-c", "features.plugins=false"]);
    let env = std::fs::read_to_string(dir.join("env")).unwrap();
    assert!(
        env.lines()
            .any(|line| line == format!("CODEX_HOME={}", dir.join("codex-home").display())),
        "{env}"
    );
}

#[test]
fn an_answer_too_long_to_read_is_asked_again_a_turn_at_a_time() {
    let long = "x".repeat(70 * 1024);
    let too_long = format!(
        r#"reply {{"id":@ID@,"result":{{"data":[{{"id":"turn-1","status":"completed","itemsView":"full","items":[{{"type":"agentMessage","id":"long","text":"{long}"}}]}}],"nextCursor":null}}}}"#
    );
    let scenario = [
        HISTORY_OPENING.to_string(),
        r#"expect "limit":16"#.into(),
        too_long.clone(),
        // Again, a turn at a time.
        r#"expect "itemsView":"full""#.into(),
        too_long,
        r#"expect "itemsView":"notLoaded""#.into(),
        r#"reply {"id":@ID@,"result":{"data":[{"id":"turn-1","status":"completed","startedAt":1000,"itemsView":"notLoaded","items":[]}],"nextCursor":null}}"#.into(),
        r#"expect "method":"thread/items/list""#.into(),
        r#"reply {"id":@ID@,"result":{"data":[{"turnId":"turn-1","item":{"type":"agentMessage","id":"short","text":"Short."},"startedAtMs":1000100,"completedAtMs":1000200}],"nextCursor":null}}"#.into(),
        "drain".into(),
    ]
    .join("\n");
    let (history, dir) = history_within("long", &scenario, Duration::from_secs(30));
    let history = history.unwrap();
    let text = history
        .items
        .iter()
        .find_map(|said| match &said.event {
            Event::Text { block, text, .. } => Some((block.clone(), text.clone(), said.at)),
            _ => None,
        })
        .unwrap();
    assert_eq!(text, ("short".to_string(), "Short.".to_string(), 1_000_200));
    let read = read_stdin(&dir);
    let items = read
        .iter()
        .find(|line| line["method"] == "thread/items/list")
        .unwrap();
    assert_eq!(items["params"]["turnId"], "turn-1");
}

#[test]
fn a_codex_that_does_not_answer_or_ends_is_an_error_in_time() {
    let scenario = [
        HISTORY_OPENING.to_string(),
        r#"expect "method":"thread/turns/list""#.into(),
        "drain".into(),
    ]
    .join("\n");
    let (history, _) = crate::short_lived::testing::check_cleanup(|| {
        history_within("silent", &scenario, Duration::from_millis(500))
    });
    let error = history.unwrap_err();
    assert!(error.contains("did not answer in time"), "{error}");

    let scenario = [
        HISTORY_OPENING.to_string(),
        r#"expect "method":"thread/turns/list""#.into(),
        "exit 1".into(),
    ]
    .join("\n");
    let (history, _) = history_within("ends", &scenario, Duration::from_secs(30));
    let error = history.unwrap_err();
    assert!(error.contains("ended before it answered"), "{error}");

    let scenario = [
        HISTORY_OPENING.to_string(),
        r#"expect "method":"thread/turns/list""#.into(),
        format!(r#"reply {{"id":@ID@,"error":{{"code":-32600,"message":"thread not loaded: {THREAD}"}}}}"#),
        "drain".into(),
    ]
    .join("\n");
    let (history, _) = history_within("unknown", &scenario, Duration::from_secs(30));
    let error = history.unwrap_err();
    assert_eq!(error, "Codex does not have this conversation");
}

/// The real `codex app-server` on PATH reads back the thread a session of
/// it wrote, against the stand-in for the model, with no login and no
/// network: what was heard live comes back from Codex's record as the same
/// events under the same ids, while the session still runs and once it
/// has ended, read under a home that names no model provider it could
/// sign in to; and a turn read while it runs is left open. Run by hand:
/// `cargo test -p chord-core real_codex -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_reads_back_what_a_session_heard_under_the_same_ids() {
    let port = model::serve();
    let base = Arc::new(Scratch::new("real-codex-history"));
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let config = format!(
        "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
    );
    std::fs::write(home.join("config.toml"), &config).unwrap();
    let server = base.join("echo-server");
    crate::executable::write(&server, ECHO_SERVER).unwrap();
    let environment = crate::env::environment();
    let sessions = Arc::new(Sessions::default());
    let recorder = Arc::new(Recorder::default());
    let launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &work,
        env: &environment.vars,
        session: None,
        token: Some("token-real"),
        resume: false,
        model: None,
        mode: Some("full-access"),
        effort: None,
        config_dir: Some(&home),
        tool_server: Some(&server),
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
    let started = super::start(
        recorder.clone(),
        Arc::clone(&sessions),
        &CODEX_APP_SERVER,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    let h = Harness {
        dir: Arc::clone(&base),
        sessions: Arc::clone(&sessions),
        recorder,
        id: started.id,
        waits: Waits::default(),
    };
    let ready = h.until(|e| e["type"] == "ready" || e["type"] == "ended");
    let ready = ready.last().unwrap();
    assert_eq!(ready["type"], "ready", "{:#?}", h.events());
    let thread = ready["sessionId"].as_str().unwrap().to_string();
    println!("codex {} thread {thread}", ready["version"]);
    for text in ["THINK", "RUN printf 'hi\\n'", "PATCH", "MCP"] {
        h.send(text);
        h.until_type("turnEnded");
    }
    // In full access Codex approves every MCP call itself, so a tool of the
    // workbench's that the thread does not approve by name runs as well.
    let called = h
        .events()
        .into_iter()
        .find(|e| e["type"] == "toolFinished" && e["output"] == "echoed");
    assert_eq!(
        called.map(|e| e["error"].clone()),
        Some(json!(false)),
        "{:#?}",
        h.events()
    );
    let app = Waits::default()
        .until(|| h.events(), |e| e["type"] == "mcpApp")
        .into_iter()
        .find(|e| e["type"] == "mcpApp")
        .unwrap();
    let request = |action| {
        control(
            &h.sessions,
            &h.id,
            &Control::McpApp {
                token: app["token"].as_str().unwrap().into(),
                action,
            },
        )
        .unwrap()
    };
    let view = request(json!("read"));
    assert_eq!(view["input"]["text"], "hi");
    assert_eq!(view["result"]["structuredContent"]["count"], 1);
    assert_eq!(view["html"], "<button>Echo</button>");
    assert_eq!(
        request(json!({"name":"echo","arguments":{"text":"again"}}))["content"][0]["text"],
        "echoed"
    );
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let image = Image {
        media_type: "image/png".into(),
        data: png.into(),
        at: None,
        picture: None,
    };
    let looked = uuid::Uuid::new_v4().to_string();
    send(&sessions, &h.id, &looked, "LOOK", &[image]).unwrap();
    h.until_type("turnEnded");
    control(&sessions, &h.id, &Control::Compact { instructions: None }).unwrap();
    h.until_type("turnEnded");
    h.send("PONG");
    h.until_type("turnEnded");
    let heard = h.events();

    let read = || {
        crate::codex_history::read_within(
            &environment.vars,
            Some(&home),
            &work,
            None,
            &thread,
            Duration::from_secs(60),
        )
        .unwrap()
    };
    let check = |history: &crate::integrated::History| {
        let read: Vec<Value> = history
            .items
            .iter()
            .map(|said| {
                let mut event = serde_json::to_value(&said.event).unwrap();
                event["at"] = json!(said.at);
                event
            })
            .collect();
        for (kind, key) in [
            ("message", "message"),
            ("text", "block"),
            ("thinking", "block"),
            ("toolStarted", "call"),
            ("toolFinished", "call"),
        ] {
            let ids = |events: &[Value]| -> Vec<String> {
                events
                    .iter()
                    .filter(|e| {
                        e["type"] == kind
                            && e["done"] != false
                            && (kind != "message" || e["state"] == "sent")
                    })
                    .map(|e| e[key].as_str().unwrap().to_string())
                    .collect()
            };
            assert_eq!(ids(&read), ids(&heard), "{kind} by {key}: {read:#?}");
        }
        // Each comes back as it was last heard.
        for (kind, key, fields) in [
            ("message", "message", &["text", "images"][..]),
            ("text", "block", &["text"]),
            ("thinking", "block", &["text"]),
            ("toolStarted", "call", &["name", "kind"]),
            ("toolInput", "call", &["input"]),
            ("toolFinished", "call", &["output", "error", "changes"]),
        ] {
            let whole = |e: &&Value| {
                e["type"] == kind
                    && e["done"] != false
                    && e["delta"].is_null()
                    && (kind != "message" || e["state"] == "sent")
            };
            for back in read.iter().filter(whole) {
                let live = heard
                    .iter()
                    .rev()
                    .filter(whole)
                    .find(|e| e[key] == back[key])
                    .unwrap_or_else(|| panic!("{kind} {} was not heard", back[key]));
                for field in fields {
                    assert_eq!(back[*field], live[*field], "{kind} {field}");
                }
            }
        }
        let outcomes = |events: &[Value]| -> Vec<Value> {
            events
                .iter()
                .filter(|e| e["type"] == "turnEnded")
                .map(|e| e["outcome"].clone())
                .collect()
        };
        assert_eq!(outcomes(&read), outcomes(&heard));
        let compacted: Vec<&Value> = read.iter().filter(|e| e["type"] == "compacted").collect();
        assert_eq!(compacted.len(), 1);
        assert_eq!(compacted[0]["reason"], "asked");
        let times: Vec<u64> = read.iter().map(|e| e["at"].as_u64().unwrap()).collect();
        assert!(times.iter().all(|at| *at > 1_700_000_000_000), "{times:?}");
        assert!(!history.cut);
    };

    // While the session still runs, from a process of its own.
    check(&read());
    assert_eq!(h.stop()["clean"], true);
    check(&read());

    // In the middle of a turn: Codex gives it as interrupted with no end,
    // and it is left open, its message read and its turn not ended.
    let started = super::start(
        h.recorder.clone(),
        Arc::clone(&sessions),
        &CODEX_APP_SERVER,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    let busy = Harness {
        dir: Arc::clone(&base),
        sessions: Arc::clone(&sessions),
        recorder: h.recorder.clone(),
        id: started.id,
        waits: Waits::default(),
    };
    let ready = busy.until(|e| e["type"] == "ready" || e["type"] == "ended");
    let running = ready.last().unwrap()["sessionId"]
        .as_str()
        .unwrap()
        .to_string();
    let message = busy.send(&format!(
        "SLEEP 39.{:09}",
        uuid::Uuid::new_v4().as_u128() % 1_000_000_000
    ));
    busy.until(|e| e["type"] == "toolStarted" && e["kind"] == "command");
    let read_running = || {
        crate::codex_history::read_within(
            &environment.vars,
            Some(&home),
            &work,
            None,
            &running,
            Duration::from_secs(60),
        )
        .unwrap()
    };
    let midway: Vec<Value> = read_running()
        .items
        .iter()
        .map(|said| serde_json::to_value(&said.event).unwrap())
        .collect();
    println!("read in the middle of a turn: {midway:#?}");
    assert_eq!(midway[0]["type"], "message");
    assert_eq!(midway[0]["message"], message.as_str());
    assert_eq!(midway[1]["type"], "turnStarted");
    assert!(
        !midway.iter().any(|e| e["type"] == "turnEnded"),
        "the running turn is left open"
    );
    control(&sessions, &busy.id, &Control::Interrupt).unwrap();
    busy.until_type("turnEnded");
    let after: Vec<Value> = read_running()
        .items
        .iter()
        .map(|said| serde_json::to_value(&said.event).unwrap())
        .collect();
    assert_eq!(after.last().unwrap()["type"], "turnEnded");
    assert_eq!(after.last().unwrap()["outcome"], "interrupted");
    assert_eq!(busy.stop()["clean"], true);

    // Reading needs no login: under a home whose provider is the default
    // one, signed in to nothing.
    std::fs::write(home.join("config.toml"), "").unwrap();
    check(&read());
    println!("read back {} events", read().items.len());
}

/// A thread kept the older way, as a Codex from before paged histories
/// kept every thread, read back by the real `codex app-server` on PATH
/// against the stand-in for the model: its messages under the ids the
/// window gave them, its turns and what the agent said, though Codex gives
/// that under ids of its own and keeps no commands for it. Run by hand:
/// `cargo test -p chord-core real_codex -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_reads_back_a_thread_kept_the_older_way() {
    use std::io::{BufRead, BufReader, Write};
    let port = model::serve();
    let base = Arc::new(Scratch::new("real-codex-legacy"));
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        home.join("config.toml"),
        format!(
            "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
        ),
    )
    .unwrap();
    let environment = crate::env::environment();
    let codex = crate::env::find_on_path(&environment.vars, "codex").expect("codex on PATH");
    // Only the experimental protocol starts a thread the older way.
    let mut child = crate::adapter::process(&codex, &environment.vars)
        .arg("app-server")
        .env("CODEX_HOME", &home)
        .current_dir(&work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |id: i64, method: &str, params: Value, until: Option<&str>| -> Value {
        writeln!(
            stdin,
            "{}",
            json!({ "id": id, "method": method, "params": params })
        )
        .unwrap();
        let mut answer = Value::Null;
        loop {
            let mut line = String::new();
            assert!(stdout.read_line(&mut line).unwrap() > 0, "codex ended");
            let value: Value = serde_json::from_str(&line).unwrap_or_default();
            if value["id"] == id && value.get("method").is_none() {
                answer = value;
                if until.is_none() {
                    return answer;
                }
            } else if until.is_some_and(|method| value["method"] == method) {
                return answer;
            }
        }
    };
    ask(
        1,
        "initialize",
        json!({ "clientInfo": { "name": "legacy", "title": "legacy", "version": "0" }, "capabilities": { "experimentalApi": true } }),
        None,
    );
    let started = ask(
        2,
        "thread/start",
        json!({ "cwd": work.to_string_lossy(), "historyMode": "legacy", "approvalPolicy": "never", "sandbox": "danger-full-access" }),
        None,
    );
    let thread = started["result"]["thread"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (id, message, text) in [(3, "m-1", "PONG"), (4, "m-2", "RUN printf 'hi\\n'")] {
        ask(
            id,
            "turn/start",
            json!({ "threadId": thread, "clientUserMessageId": message, "input": [{ "type": "text", "text": text, "text_elements": [] }] }),
            Some("turn/completed"),
        );
    }
    drop(ask);
    drop(stdin);
    let _ = child.wait();

    let history = crate::codex_history::read_within(
        &environment.vars,
        Some(&home),
        &work,
        None,
        &thread,
        Duration::from_secs(60),
    )
    .unwrap();
    let read: Vec<Value> = history
        .items
        .iter()
        .map(|said| serde_json::to_value(&said.event).unwrap())
        .collect();
    println!("{read:#?}");
    let messages: Vec<(&str, &str)> = read
        .iter()
        .filter(|e| e["type"] == "message")
        .map(|e| (e["message"].as_str().unwrap(), e["text"].as_str().unwrap()))
        .collect();
    assert_eq!(messages, [("m-1", "PONG"), ("m-2", "RUN printf 'hi\\n'")]);
    let texts: Vec<&str> = read
        .iter()
        .filter(|e| e["type"] == "text")
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["pong", "Done."]);
    let outcomes: Vec<&str> = read
        .iter()
        .filter(|e| e["type"] == "turnEnded")
        .map(|e| e["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, ["done", "done"]);
    println!(
        "commands kept: {}",
        read.iter().filter(|e| e["type"] == "toolStarted").count()
    );
    assert!(!history.cut);
}

/// A placed thread is taken in by asking an app-server of its own, under
/// the account's home, to read it without its turns.
#[test]
fn a_placed_thread_is_read_in_by_an_app_server_under_the_account_s_home() {
    use crate::carry::CarryCtx;
    use crate::codex_place::Register;
    let dir = Arc::new(Scratch::new("codex-place-read"));
    crate::executable::write(dir.join("codex"), STAND_IN).unwrap();
    let scenario = [
        HISTORY_OPENING.to_string(),
        r#"expect "method":"thread/read""#.into(),
        format!(r#"reply {{"id":@ID@,"result":{{"thread":{{"id":"{THREAD}","turns":[]}}}}}}"#),
        "drain".into(),
    ]
    .join("\n");
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CODEX_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
    ]);
    let home = dir.join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    let state = Scratch::new("codex-place-read-state");
    let ctx = CarryCtx {
        account_dir: &home,
        state_dir: &state,
        vars: &vars,
    };
    crate::codex_place::AppServer
        .register(&ctx, THREAD, &dir)
        .unwrap();
    let asked: Vec<Value> = read_stdin(&dir);
    let methods: Vec<&str> = asked.iter().filter_map(|l| l["method"].as_str()).collect();
    assert_eq!(methods, ["initialize", "initialized", "thread/read"]);
    assert_eq!(
        asked[2]["params"],
        json!({"threadId": THREAD, "includeTurns": false})
    );
    let args = std::fs::read_to_string(dir.join("args")).unwrap();
    assert_eq!(
        args.lines().collect::<Vec<_>>(),
        ["app-server", "-c", "features.plugins=false"]
    );
    let env = std::fs::read_to_string(dir.join("env")).unwrap();
    assert!(
        env.lines()
            .any(|line| line == format!("CODEX_HOME={}", home.display())),
        "{env}"
    );
}

/// A thread run by the real `codex app-server` on PATH under one home,
/// against the stand-in for the model, carried to a second home with
/// another project folder, taken in there by Codex's own read, resumed in
/// the new folder for another turn and read back whole; and a placing in a
/// third home undone, leaving Codex nothing of it. Run by hand:
/// `cargo test -p chord-core real_codex_carries -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_carries_a_thread_to_another_home_and_resumes_it_there() {
    use crate::carry::{Carried, CarriedFile, Carry, CarryCtx, Origin, Platform, Target};
    let port = model::serve();
    let base = Arc::new(Scratch::new("real-codex-carry"));
    let config = format!(
        "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
    );
    let machine = |name: &str| {
        let home = base.join(format!("{name}-home"));
        let work = base.join(format!("{name}-work"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(home.join("config.toml"), &config).unwrap();
        (home, dunce::canonicalize(&work).unwrap())
    };
    let environment = crate::env::environment();
    let codex = crate::env::find_on_path(&environment.vars, "codex").expect("codex on PATH");
    let run = |home: &Path, work: &Path, resume: Option<&str>, texts: &[&str]| -> String {
        real_turns(&codex, home, work, resume, None, texts).0
    };

    let (a_home, a_work) = machine("a");
    let thread = run(&a_home, &a_work, None, &["PONG"]);
    let state = Scratch::new("real-codex-carry-state");
    fn ctx<'a>(home: &'a Path, state: &'a Path, vars: &'a HashMap<String, String>) -> CarryCtx<'a> {
        CarryCtx {
            account_dir: home,
            state_dir: state,
            vars,
        }
    }
    let a = ctx(&a_home, &state, &environment.vars);
    let version = Carry::version(&crate::adapter::Codex, &a).unwrap();
    println!("codex {version}");
    let conversation = crate::adapter::Codex
        .conversation(&a, &thread, &a_work)
        .unwrap();
    let taken = crate::adapter::Codex.take_out(&a, &conversation).unwrap();
    let carried = Carried {
        conversation,
        version: version.clone(),
        files: taken
            .entries
            .iter()
            .map(|entry| CarriedFile {
                path: entry.path.clone(),
                bytes: std::fs::read(entry.path.join_under(&taken.root)).unwrap(),
            })
            .collect(),
    };
    let from = Origin {
        project_root: a_work.to_string_lossy().into(),
        folder: a_work.to_string_lossy().into(),
        home: "/nowhere-a".into(),
        platform: Platform::current(),
    };

    let (b_home, b_work) = machine("b");
    // Codex here has a thread of its own already, so it scans for no
    // rollouts on starting.
    run(&b_home, &b_work, None, &[]);
    let b = ctx(&b_home, &state, &environment.vars);
    let to = Target {
        project_root: b_work.clone(),
        folder: b_work.clone(),
        home: PathBuf::from("/nowhere-b"),
        platform: Platform::current(),
        agreed: Vec::new(),
    };
    assert_eq!(
        crate::adapter::Codex.can_place(
            &version,
            &Carry::version(&crate::adapter::Codex, &b).unwrap()
        ),
        crate::carry::CanPlace::Yes
    );
    let placed = crate::adapter::Codex
        .place(&b, &carried, &from, &to, &mut |_| Ok(()))
        .unwrap();
    assert_eq!(placed.session, thread);
    let listed = crate::codex::list(&b_home, &b_work);
    assert!(
        listed.iter().any(|t| t.id == thread),
        "not listed in the new folder"
    );
    b.discard_receipt(&placed).unwrap();
    run(&b_home, &b_work, Some(&thread), &["RUN printf 'hi\\n'"]);
    let history = crate::codex_history::read_within(
        &environment.vars,
        Some(&b_home),
        &b_work,
        None,
        &thread,
        Duration::from_secs(60),
    )
    .unwrap();
    let messages: Vec<String> = history
        .items
        .iter()
        .map(|said| serde_json::to_value(&said.event).unwrap())
        .filter(|e| e["type"] == "message")
        .map(|e| e["text"].as_str().unwrap().to_string())
        .collect();
    println!("read back on b: {messages:?}");
    assert_eq!(messages.last().unwrap(), "RUN printf 'hi\\n'");
    assert!(messages.iter().any(|m| m == "PONG"), "{messages:?}");

    let (c_home, c_work) = machine("c");
    run(&c_home, &c_work, None, &[]);
    let c = ctx(&c_home, &state, &environment.vars);
    let to_c = Target {
        project_root: c_work.clone(),
        folder: c_work.clone(),
        home: PathBuf::from("/nowhere-c"),
        platform: Platform::current(),
        agreed: Vec::new(),
    };
    let placed = crate::adapter::Codex
        .place(&c, &carried, &from, &to_c, &mut |_| Ok(()))
        .unwrap();
    assert!(crate::codex::rollout_path(&c_home, &thread).is_some());
    crate::adapter::Codex.unplace(&c, &placed.receipt).unwrap();
    assert!(crate::codex::rollout_path(&c_home, &thread).is_none());
    assert!(crate::codex::thread_missing(&c_home, &thread));
}

/// Turns on a thread through the real `codex` app-server of its own under
/// `home`, started or resumed in `work`, first taking the thread back to
/// before the turn `revert` names; answers the thread's id and the ids of
/// the turns run.
fn real_turns(
    codex: &Path,
    home: &Path,
    work: &Path,
    resume: Option<&str>,
    revert: Option<&str>,
    texts: &[&str],
) -> (String, Vec<String>) {
    use std::io::{BufRead, BufReader, Write};
    let environment = crate::env::environment();
    let mut child = crate::adapter::process(codex, &environment.vars)
        .args(["app-server", "-c", "features.plugins=false"])
        .env("CODEX_HOME", home)
        .current_dir(work)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |id: i64, method: &str, params: Value, until: Option<&str>| -> Value {
        writeln!(
            stdin,
            "{}",
            json!({ "id": id, "method": method, "params": params })
        )
        .unwrap();
        let mut answer = Value::Null;
        loop {
            let mut line = String::new();
            assert!(stdout.read_line(&mut line).unwrap() > 0, "codex ended");
            let value: Value = serde_json::from_str(&line).unwrap_or_default();
            if value["id"] == id && value.get("method").is_none() {
                assert!(value.get("error").is_none(), "{method}: {value}");
                answer = value;
                if until.is_none() {
                    return answer;
                }
            } else if until.is_some_and(|method| value["method"] == method) {
                return answer;
            }
        }
    };
    ask(
        1,
        "initialize",
        json!({ "clientInfo": { "name": "carry", "title": "carry", "version": "0" }, "capabilities": { "experimentalApi": false } }),
        None,
    );
    let opened = match resume {
        Some(thread) => ask(
            2,
            "thread/resume",
            json!({ "threadId": thread, "cwd": work.to_string_lossy(), "approvalPolicy": "never", "sandbox": "danger-full-access" }),
            None,
        ),
        None => ask(
            2,
            "thread/start",
            json!({ "cwd": work.to_string_lossy(), "approvalPolicy": "never", "sandbox": "danger-full-access" }),
            None,
        ),
    };
    let thread = opened["result"]["thread"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(opened["result"]["cwd"], json!(work.to_string_lossy()));
    if let Some(turn) = revert {
        ask(
            3,
            "thread/revert",
            json!({ "threadId": thread, "beforeTurnId": turn }),
            None,
        );
    }
    let mut turns = Vec::new();
    for (at, text) in texts.iter().enumerate() {
        let answer = ask(
            4 + at as i64,
            "turn/start",
            json!({ "threadId": thread, "clientUserMessageId": format!("m-{text}"), "input": [{ "type": "text", "text": text, "text_elements": [] }] }),
            Some("turn/completed"),
        );
        turns.push(answer["result"]["turn"]["id"].as_str().unwrap().to_string());
    }
    drop(ask);
    drop(stdin);
    let _ = child.wait();
    (thread, turns)
}

/// A thread run by the real `codex app-server` under home a, carried to
/// home b, where its last turn is taken back and another run, and carried
/// back to a: placing there costs a's copy, an undone placing leaves Codex
/// resuming a's copy, and a placing kept resumes b's revision with its
/// earlier turns. Run by hand:
/// `cargo test -p chord-core real_codex_continues_a_thread_taken_back -- --ignored --nocapture`.
#[test]
#[ignore = "runs the real codex app-server on PATH"]
fn real_codex_continues_a_thread_taken_back_on_the_other_machine() {
    use crate::carry::{
        CanPlace, Carried, CarriedFile, Carry, CarryCtx, Error, Origin, Platform, Target,
    };
    let port = model::serve();
    let base = Arc::new(Scratch::new("real-codex-take-back"));
    let config = format!(
        "model = \"mock-1\"\nmodel_provider = \"mock\"\n\n[model_providers.mock]\nname = \"mock\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n"
    );
    let machine = |name: &str| {
        let home = base.join(format!("{name}-home"));
        let work = base.join(format!("{name}-work"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(home.join("config.toml"), &config).unwrap();
        (home, dunce::canonicalize(&work).unwrap())
    };
    let environment = crate::env::environment();
    let codex = crate::env::find_on_path(&environment.vars, "codex").expect("codex on PATH");
    let state = Scratch::new("real-codex-take-back-state");
    fn carry_ctx<'a>(
        home: &'a Path,
        state: &'a Path,
        vars: &'a HashMap<String, String>,
    ) -> CarryCtx<'a> {
        CarryCtx {
            account_dir: home,
            state_dir: state,
            vars,
        }
    }
    let vars = &environment.vars;
    let carried_from = |home: &Path, thread: &str, work: &Path| -> Carried {
        let ctx = carry_ctx(home, &state, vars);
        let conversation = crate::adapter::Codex
            .conversation(&ctx, thread, work)
            .unwrap();
        let taken = crate::adapter::Codex.take_out(&ctx, &conversation).unwrap();
        Carried {
            conversation,
            version: Carry::version(&crate::adapter::Codex, &ctx).unwrap(),
            files: taken
                .entries
                .iter()
                .map(|entry| CarriedFile {
                    path: entry.path.clone(),
                    bytes: std::fs::read(entry.path.join_under(&taken.root)).unwrap(),
                })
                .collect(),
        }
    };
    let at = |work: &Path, home: &str| Origin {
        project_root: work.to_string_lossy().into(),
        folder: work.to_string_lossy().into(),
        home: home.into(),
        platform: Platform::current(),
    };
    let to = |work: &Path, home: &str| Target {
        project_root: work.to_path_buf(),
        folder: work.to_path_buf(),
        home: PathBuf::from(home),
        platform: Platform::current(),
        agreed: Vec::new(),
    };
    let messages = |home: &Path, work: &Path, thread: &str| -> Vec<String> {
        let history = crate::codex_history::read_within(
            &environment.vars,
            Some(home),
            work,
            None,
            thread,
            Duration::from_secs(60),
        )
        .unwrap();
        history
            .items
            .iter()
            .map(|said| serde_json::to_value(&said.event).unwrap())
            .filter(|e| e["type"] == "message")
            .map(|e| e["text"].as_str().unwrap().to_string())
            .collect()
    };

    let (a_home, a_work) = machine("a");
    let (thread, turns) = real_turns(&codex, &a_home, &a_work, None, None, &["PONG", "SECOND"]);
    let (b_home, b_work) = machine("b");
    real_turns(&codex, &b_home, &b_work, None, None, &[]);
    let placed = crate::adapter::Codex
        .place(
            &carry_ctx(&b_home, &state, vars),
            &carried_from(&a_home, &thread, &a_work),
            &at(&a_work, "/nowhere-a"),
            &to(&b_work, "/nowhere-b"),
            &mut |_| Ok(()),
        )
        .unwrap();
    carry_ctx(&b_home, &state, vars)
        .discard_receipt(&placed)
        .unwrap();
    real_turns(
        &codex,
        &b_home,
        &b_work,
        Some(&thread),
        Some(&turns[1]),
        &["REDO"],
    );
    let on_b = crate::codex::rollout_path(&b_home, &thread).unwrap();
    println!("b resumes {}", on_b.display());
    assert!(on_b.to_string_lossy().contains(&format!("{thread}_")));

    let a_rollout = crate::codex::rollout_path(&a_home, &thread).unwrap();
    let a_bytes = std::fs::read(&a_rollout).unwrap();
    let back = carried_from(&b_home, &thread, &b_work);
    let a = carry_ctx(&a_home, &state, vars);
    let CanPlace::Warn(cost) = crate::adapter::Codex.placing_costs(&a, &back) else {
        panic!("no cost said");
    };
    println!("cost: {cost}");
    // Without the cost agreed, nothing changes.
    assert!(matches!(
        crate::adapter::Codex.place(
            &a,
            &back,
            &at(&b_work, "/nowhere-b"),
            &to(&a_work, "/nowhere-a"),
            &mut |_| Ok(()),
        ),
        Err(Error::Conflict(_))
    ));
    assert_eq!(
        crate::codex::rollout_path(&a_home, &thread).unwrap(),
        a_rollout
    );
    let to_a = Target {
        agreed: vec![cost.clone()],
        ..to(&a_work, "/nowhere-a")
    };

    // Undone, Codex on a resumes a's own copy as it was.
    let placed = crate::adapter::Codex
        .place(
            &a,
            &back,
            &at(&b_work, "/nowhere-b"),
            &to_a,
            &mut |_| Ok(()),
        )
        .unwrap();
    assert_ne!(
        crate::codex::rollout_path(&a_home, &thread).unwrap(),
        a_rollout
    );
    crate::adapter::Codex.unplace(&a, &placed.receipt).unwrap();
    assert_eq!(
        crate::codex::rollout_path(&a_home, &thread).unwrap(),
        a_rollout
    );
    assert_eq!(std::fs::read(&a_rollout).unwrap(), a_bytes);
    // Codex lists the turns again once the thread is resumed.
    real_turns(&codex, &a_home, &a_work, Some(&thread), None, &[]);
    let undone = messages(&a_home, &a_work, &thread);
    println!("a after undoing: {undone:?}");
    assert_eq!(undone, ["PONG", "SECOND"]);

    // Kept, Codex on a resumes b's revision and runs a turn on it.
    let placed = crate::adapter::Codex
        .place(
            &a,
            &back,
            &at(&b_work, "/nowhere-b"),
            &to_a,
            &mut |_| Ok(()),
        )
        .unwrap();
    a.discard_receipt(&placed).unwrap();
    let listed = crate::codex::list(&a_home, &a_work);
    assert!(listed.iter().any(|t| t.id == thread), "not listed on a");
    real_turns(&codex, &a_home, &a_work, Some(&thread), None, &["AGAIN"]);
    let kept = messages(&a_home, &a_work, &thread);
    println!("a after continuing: {kept:?}");
    // Codex lists the turns from the one taken back on, as it does for
    // a taken-back thread carried to any machine.
    assert_eq!(kept, ["REDO", "AGAIN"]);
}

/// Codex's own subagents, end to end: a start names its subagent's thread,
/// whose role came as the thread started, and its task runs under the
/// call that started it. The subagent asks on its own thread and the
/// session asks the user under that call; a wait says it ended, and the
/// one never said to end goes with the turn, which leaves the session
/// idle. A thread that is not its subagent's is still told no.
#[test]
fn codex_s_subagents_run_ask_and_go_with_the_turn() {
    const CHILD: &str = "019a0000-0000-7000-8000-0000000000c1";
    const OTHER: &str = "019a0000-0000-7000-8000-0000000000c2";
    let collab = |method: &str, id: &str, tool: &str, states: &str| {
        let threads: Vec<String> = [CHILD, OTHER]
            .iter()
            .filter(|thread| states.contains(*thread))
            .map(|thread| format!("\"{thread}\""))
            .collect();
        item(
            method,
            "turn-1",
            &format!(
                r#"{{"type":"collabAgentToolCall","id":"{id}","tool":"{tool}","status":"completed","senderThreadId":"{THREAD}","receiverThreadIds":[{}],"prompt":"Map how invoices are exported today.","model":"gpt-a","reasoningEffort":"low","agentsStates":{states}}}"#,
                threads.join(",")
            ),
        )
    };
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        notify(
            "thread/started",
            &format!(r#"{{"thread":{{"id":"{CHILD}","parentThreadId":"{THREAD}","agentRole":"explorer","agentNickname":"Ada","turns":[]}}}}"#),
        ),
        collab(
            "item/completed",
            "sp",
            "spawnAgent",
            &format!(r#"{{"{CHILD}":{{"status":"pendingInit","message":null}},"{OTHER}":{{"status":"pendingInit","message":null}}}}"#),
        ),
        format!(
            r#"say {{"id":7,"method":"item/commandExecution/requestApproval","params":{{"threadId":"{CHILD}","turnId":"child-turn","itemId":"c-child","command":"npm test -- export","cwd":"/w","startedAtMs":1}}}}"#
        ),
        r#"expect "id":7"#.into(),
        r#"say {"id":8,"method":"item/commandExecution/requestApproval","params":{"threadId":"some-other-thread","turnId":"x","itemId":"c-x","command":"ls","cwd":"/w","startedAtMs":1}}"#.into(),
        r#"expect "id":8"#.into(),
        collab(
            "item/completed",
            "wa",
            "wait",
            &format!(r#"{{"{CHILD}":{{"status":"completed","message":"InvoiceTable.tsx builds it."}}}}"#),
        ),
        done("turn-1", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("subagents", &scenario);
    h.until_type("ready");
    h.send("Use subagents to look around first.");

    let events = h.until(|e| {
        e["type"] == "permissionAsked"
            && e["request"]
                .as_str()
                .is_some_and(|request| request.ends_with("-7"))
    });
    let started: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "taskStarted")
        .collect();
    assert_eq!(started.len(), 2, "{started:?}");
    assert_eq!(started[0]["task"], CHILD);
    assert_eq!(started[0]["call"], "sp");
    assert_eq!(started[0]["kind"], "agent");
    assert_eq!(started[0]["role"], "explorer");
    assert_eq!(started[1]["task"], OTHER);
    assert_eq!(started[1]["role"], Value::Null);
    let asked = events.last().unwrap();
    assert_eq!(
        asked["parent"], "sp",
        "asked under the call that started it"
    );
    assert_eq!(asked["call"], Value::Null);
    h.until_state("asking");
    answer(
        &h.sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::Allow,
        None,
    )
    .unwrap();
    h.until_answered(7);
    assert_eq!(h.answers()[&7]["result"]["decision"], "accept");
    h.until_answered(8);
    assert_eq!(
        h.answers()[&8]["result"]["decision"],
        "decline",
        "a thread that is not its subagent's is told no"
    );

    let events = h.until_type("turnEnded");
    let finished: Vec<(String, String)> = events
        .iter()
        .filter(|e| e["type"] == "taskFinished")
        .map(|e| {
            (
                e["task"].as_str().unwrap().to_string(),
                e["status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        finished,
        [
            (CHILD.to_string(), "completed".to_string()),
            (OTHER.to_string(), "lost".to_string()),
        ]
    );
    assert_eq!(
        h.until_state("idle").last().map(String::as_str),
        Some("idle"),
        "no subagent keeps the session working past its turn"
    );
    h.stop();
}

/// A goal as Codex has it on the stand-in's thread: its tokens and
/// seconds used, and when it was created and last updated.
fn codex_goal(
    objective: &str,
    status: &str,
    budget: Option<u64>,
    used: (u64, u64),
    at: (u64, u64),
) -> String {
    let budget = budget.map_or_else(|| "null".to_string(), |budget| budget.to_string());
    format!(
        r#"{{"threadId":"{THREAD}","objective":"{objective}","status":"{status}","tokenBudget":{budget},"tokensUsed":{},"timeUsedSeconds":{},"createdAt":{},"updatedAt":{}}}"#,
        used.0, used.1, at.0, at.1
    )
}

fn goal_updated(goal: &str) -> String {
    notify(
        "thread/goal/updated",
        &format!(r#"{{"threadId":"{THREAD}","turnId":null,"goal":{goal}}}"#),
    )
}

fn goal_answer(goal: &str) -> String {
    format!(r#"reply {{"id":@ID@,"result":{{"goal":{goal}}}}}"#)
}

fn goal_cleared(was: bool) -> String {
    format!(r#"reply {{"id":@ID@,"result":{{"cleared":{was}}}}}"#)
}

/// A core with its session store there, under a home of its own.
fn goal_core(name: &str) -> (Scratch, crate::api::Core) {
    let home = Scratch::new(&format!("codex-{name}-home"));
    let core = crate::api::Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
    core.session_store_hand_over(crate::session_store::SessionData::default())
        .unwrap();
    (home, core)
}

/// A stand-in session among the core's integrated sessions, its events
/// passing the core's goal tap as a session the core starts does.
fn goal_session(
    core: &crate::api::Core,
    name: &str,
    scenario: &str,
    adjust: impl FnOnce(&mut Launch),
) -> Harness {
    let recorder = Arc::new(Recorder::default());
    let sink = core.goal_tap(recorder.clone(), crate::codex_harness::ID, None);
    start_on(
        name,
        scenario,
        adjust,
        Arc::clone(&core.integrated),
        sink,
        recorder,
    )
}

/// Waits until the goal the core keeps for the thread is as `what` wants,
/// and hands it back.
fn kept_until(
    core: &crate::api::Core,
    what: impl Fn(Option<&crate::goals::Goal>) -> bool,
) -> Option<crate::goals::Goal> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let kept = core.session_store().unwrap().goal(THREAD).unwrap();
        if what(kept.as_ref()) {
            return kept;
        }
        assert!(Instant::now() < deadline, "the goal kept is {kept:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The thread's goal requests the stand-in read, by method and objective.
fn goal_requests(h: &Harness) -> Vec<(String, Option<String>)> {
    h.stdin()
        .into_iter()
        .filter(|line| {
            line["method"]
                .as_str()
                .is_some_and(|method| method.starts_with("thread/goal/"))
        })
        .map(|line| {
            (
                line["method"].as_str().unwrap().to_string(),
                line["params"]["objective"].as_str().map(str::to_string),
            )
        })
        .collect()
}

#[test]
fn a_goal_is_set_paused_resumed_and_cleared_in_the_thread_and_kept_as_codex_has_it() {
    use crate::goals::{GoalEngine, GoalOrigin, GoalStatus, Kept};
    let set = codex_goal("ship it", "active", Some(5000), (0, 0), (1000, 1000));
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        r#"has "origin":"user""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "objective":"ship it""#.into(),
        r#"has "status":"active""#.into(),
        r#"has "tokenBudget":5000"#.into(),
        goal_answer(&set),
        goal_updated(&set),
        "await spent".into(),
        goal_updated(&codex_goal(
            "ship it",
            "active",
            Some(5000),
            (1200, 30),
            (1000, 1030),
        )),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "status":"paused""#.into(),
        r#"lacks "objective""#.into(),
        goal_answer(&codex_goal(
            "ship it",
            "paused",
            Some(5000),
            (1200, 30),
            (1000, 1040),
        )),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "status":"active""#.into(),
        goal_answer(&codex_goal(
            "ship it",
            "active",
            Some(5000),
            (1200, 30),
            (1000, 1050),
        )),
        "await met".into(),
        goal_updated(&codex_goal(
            "ship it",
            "complete",
            Some(5000),
            (4000, 90),
            (1000, 1100),
        )),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(true),
        notify(
            "thread/goal/cleared",
            &format!(r#"{{"threadId":"{THREAD}"}}"#),
        ),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-lifecycle");
    let h = goal_session(&core, "goal-lifecycle", &scenario, |_| {});
    h.until_type("ready");

    let set = core
        .goal_set(THREAD, "codex", Some(&h.id), "ship it", Some(5000))
        .unwrap();
    assert_eq!(set.engine, Kept::Known(GoalEngine::Native));
    assert_eq!(set.origin, Kept::Known(GoalOrigin::User));
    assert_eq!(
        (set.status.clone(), set.paused),
        (GoalStatus::Active, false)
    );
    assert_eq!(
        (set.budget, set.set_at, set.updated_at),
        (Some(5000), 1000, 1000)
    );

    // What Codex spends on it is kept with it as Codex tells it.
    std::fs::write(h.dir.join("spent"), "").unwrap();
    let spent = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.tokens_used == 1200)
    })
    .unwrap();
    assert_eq!(spent.generation, set.generation);
    assert_eq!((spent.seconds_used, spent.updated_at), (30, 1030));

    // Pause and Resume are Codex's own paused and active.
    let paused = core
        .goal_pause(THREAD, "codex", Some(&h.id), &set.generation)
        .unwrap();
    assert!(paused.paused);
    assert_eq!(paused.status, GoalStatus::Active);
    assert_eq!(paused.tokens_used, 1200);
    let resumed = core
        .goal_resume(THREAD, "codex", Some(&h.id), &set.generation)
        .unwrap();
    assert!(!resumed.paused);

    // Codex finds it met by itself.
    std::fs::write(h.dir.join("met"), "").unwrap();
    let met = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Met)
    })
    .unwrap();
    assert_eq!((met.tokens_used, met.seconds_used), (4000, 90));
    assert_eq!(met.generation, set.generation);

    assert!(core
        .goal_clear(THREAD, "codex", Some(&h.id), &set.generation)
        .unwrap());
    assert_eq!(kept_until(&core, |goal| goal.is_none()), None);
    assert_eq!(
        goal_requests(&h),
        [
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("ship it".into())),
            ("thread/goal/set".into(), None),
            ("thread/goal/set".into(), None),
            ("thread/goal/clear".into(), None),
        ]
    );
    // The window hears of the goal, not of what Codex told of it.
    assert!(h.events().iter().all(|event| event["type"] != "goalReport"));
    h.stop();
}

#[test]
fn a_spent_budget_raised_goes_on_with_what_codex_spent_kept() {
    use crate::goals::GoalStatus;
    let set = codex_goal("ship it", "active", Some(1000), (0, 0), (1000, 1000));
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&set),
        goal_updated(&codex_goal(
            "ship it",
            "budgetLimited",
            Some(1000),
            (1000, 40),
            (1000, 1040),
        )),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "tokenBudget":2000"#.into(),
        r#"has "status":"active""#.into(),
        r#"lacks "objective""#.into(),
        goal_answer(&codex_goal(
            "ship it",
            "active",
            Some(2000),
            (1000, 40),
            (1000, 1050),
        )),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-raised");
    let h = goal_session(&core, "goal-raised", &scenario, |_| {});
    h.until_type("ready");
    let set = core
        .goal_set(THREAD, "codex", Some(&h.id), "ship it", Some(1000))
        .unwrap();
    kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::BudgetSpent)
    });
    let raised = core
        .goal_budget(THREAD, "codex", Some(&h.id), &set.generation, Some(2000))
        .unwrap();
    assert_eq!(raised.generation, set.generation);
    assert_eq!(raised.status, GoalStatus::Active);
    assert_eq!(
        (raised.tokens_used, raised.budget, raised.set_at),
        (1000, Some(2000), 1000)
    );
    assert_eq!(
        core.session_store().unwrap().goal(THREAD).unwrap(),
        Some(raised)
    );
    assert_eq!(
        goal_requests(&h),
        [
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("ship it".into())),
            ("thread/goal/set".into(), None),
        ]
    );
    h.stop();
}

/// A goal Chord's judge runs for a Codex thread whose budget was spent
/// goes on under a larger one as a resumed goal does: its work starts on
/// the idle session with Chord's line, and nothing is asked of Codex's own
/// goals.
#[test]
fn a_judged_goal_whose_budget_is_raised_starts_its_work_on_the_idle_session() {
    use crate::goals::{Ask, Goal, GoalEngine, GoalStatus};
    // A thread of its own, so the judge's record of what it was asked is
    // this test's alone.
    const RAISED: &str = "019a0000-0000-7000-8000-0000000000b5";
    let scenario = [
        ready_scenario().replace(THREAD, RAISED),
        r#"expect "method":"turn/start""#.into(),
        r#"reply {"id":@ID@,"result":{"turn":{"id":"turn-1","status":"inProgress","items":[]}}}"#
            .into(),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-judged-raised");
    let spent = Goal {
        tokens_used: 1000,
        status: GoalStatus::BudgetSpent,
        ..Goal::new("ship it", Some(1000), GoalEngine::Chord, 1000).unwrap()
    };
    core.session_store()
        .unwrap()
        .edit_goal(RAISED, |_| Ok(Some(spent.clone())))
        .unwrap();
    let h = goal_session(&core, "goal-judged-raised", &scenario, |_| {});
    h.until_type("ready");
    let raised = core
        .goal_budget(RAISED, "codex", Some(&h.id), &spent.generation, Some(2000))
        .unwrap();
    assert_eq!(
        (raised.status, raised.budget, raised.tokens_used),
        (GoalStatus::Active, Some(2000), 1000)
    );
    let starts = || {
        h.stdin()
            .into_iter()
            .filter(|line| line["method"] == "turn/start")
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while starts().is_empty() {
        assert!(Instant::now() < deadline, "the goal's work never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(starts()[0].contains("Work towards this goal until it is met"));
    let asked: Vec<Ask> = crate::goals::JUDGE
        .asked(RAISED)
        .iter()
        .map(|recorded| recorded.ask)
        .collect();
    assert_eq!(asked, [Ask::Budget]);
    assert!(goal_requests(&h).is_empty());
    // A budget raised again, on a goal already going on, starts nothing
    // more.
    core.goal_budget(RAISED, "codex", Some(&h.id), &spent.generation, Some(3000))
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(starts().len(), 1);
    h.stop();
}

#[test]
fn a_goal_set_in_codex_s_own_terminal_shows_once_the_thread_is_resumed() {
    use crate::goals::{Goal, GoalEngine, GoalOrigin, GoalStatus, Kept};
    // Codex keeps the goal's creation time when its objective is changed
    // in the terminal, as 0.174 does.
    let terminal = codex_goal("from the terminal", "active", None, (300, 12), (1000, 2010));
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/get""#.into(),
        format!(r#"has "threadId":"{THREAD}""#),
        goal_answer(&terminal),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "status":"paused""#.into(),
        goal_answer(&codex_goal(
            "from the terminal",
            "paused",
            None,
            (300, 12),
            (1000, 2020),
        )),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-resumed");
    // Chord kept a goal for the thread from before it was set again in
    // Codex's terminal.
    let older = Goal {
        set_at: 1000,
        ..Goal::new("older", None, GoalEngine::Native, 1000).unwrap()
    };
    core.session_store()
        .unwrap()
        .edit_goal(THREAD, |_| Ok(Some(older.clone())))
        .unwrap();
    let h = goal_session(&core, "goal-resumed", &scenario, |launch| {
        launch.session = Some(THREAD);
        launch.resume = true;
    });
    let adopted = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.objective == "from the terminal")
    })
    .unwrap();
    assert_eq!(adopted.origin, Kept::Known(GoalOrigin::Harness));
    assert_eq!(adopted.engine, Kept::Known(GoalEngine::Native));
    assert_ne!(adopted.generation, older.generation);
    assert_eq!(adopted.status, GoalStatus::Active);
    assert_eq!((adopted.tokens_used, adopted.seconds_used), (300, 12));
    assert_eq!((adopted.budget, adopted.set_at), (None, 1000));
    // A request a window made for the goal Chord kept is refused.
    assert_eq!(
        core.goal_pause(THREAD, "codex", Some(&h.id), &older.generation)
            .unwrap_err(),
        "the goal was set again since this request was made"
    );
    // It is Chord's to pause like any other.
    let paused = core
        .goal_pause(THREAD, "codex", Some(&h.id), &adopted.generation)
        .unwrap();
    assert!(paused.paused);
    assert_eq!(paused.origin, Kept::Known(GoalOrigin::Harness));
    h.stop();
}

#[test]
fn a_resumed_thread_with_no_goal_clears_the_one_chord_kept() {
    use crate::goals::{Goal, GoalEngine};
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/get""#.into(),
        r#"reply {"id":@ID@,"result":{"goal":null}}"#.into(),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-resumed-none");
    let kept = Goal::new("cleared in the terminal", None, GoalEngine::Native, 1000).unwrap();
    core.session_store()
        .unwrap()
        .edit_goal(THREAD, |_| Ok(Some(kept)))
        .unwrap();
    let h = goal_session(&core, "goal-resumed-none", &scenario, |launch| {
        launch.session = Some(THREAD);
        launch.resume = true;
    });
    assert_eq!(kept_until(&core, |goal| goal.is_none()), None);
    h.stop();
}

#[test]
fn what_codex_tells_of_a_goal_right_after_an_answer_is_kept_and_older_news_is_not() {
    use crate::goals::{GoalOrigin, GoalStatus, Kept};
    let ship = |status, used| codex_goal("ship", status, None, (used, 0), (1000, 1000 + used));
    let terminal = codex_goal("from the terminal", "active", None, (0, 0), (2000, 2000));
    let again = |status| codex_goal("again", status, None, (0, 0), (3000, 3000));
    let scenario = [
        ready_scenario(),
        // A set, and Codex finds the goal met at once.
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&ship("active", 0)),
        goal_updated(&ship("active", 0)),
        goal_updated(&ship("complete", 40)),
        // A clear, and a goal set in the terminal at once.
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(true),
        notify(
            "thread/goal/cleared",
            &format!(r#"{{"threadId":"{THREAD}"}}"#),
        ),
        goal_updated(&terminal),
        // A pause, and the goal cleared in the terminal at once.
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&terminal.replace(r#""active""#, r#""paused""#)),
        notify(
            "thread/goal/cleared",
            &format!(r#"{{"threadId":"{THREAD}"}}"#),
        ),
        // A set, with older news of the terminal's goal before its answer.
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        goal_updated(&terminal),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&again("active")),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "status":"paused""#.into(),
        goal_answer(&again("paused")),
        // A resume, and the goal met at once.
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "status":"active""#.into(),
        goal_answer(&again("active")),
        goal_updated(&again("complete")),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-races");
    let h = goal_session(&core, "goal-races", &scenario, |_| {});
    h.until_type("ready");

    let set = core
        .goal_set(THREAD, "codex", Some(&h.id), "ship", None)
        .unwrap();
    let met = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Met)
    })
    .unwrap();
    assert_eq!(
        (met.generation.as_str(), met.tokens_used),
        (set.generation.as_str(), 40)
    );

    assert!(core
        .goal_clear(THREAD, "codex", Some(&h.id), &set.generation)
        .unwrap());
    let adopted = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.objective == "from the terminal")
    })
    .unwrap();
    assert_eq!(adopted.origin, Kept::Known(GoalOrigin::Harness));

    let paused = core
        .goal_pause(THREAD, "codex", Some(&h.id), &adopted.generation)
        .unwrap();
    assert!(paused.paused);
    assert_eq!(kept_until(&core, |goal| goal.is_none()), None);

    let set = core
        .goal_set(THREAD, "codex", Some(&h.id), "again", None)
        .unwrap();
    core.goal_pause(THREAD, "codex", Some(&h.id), &set.generation)
        .unwrap();
    core.goal_resume(THREAD, "codex", Some(&h.id), &set.generation)
        .unwrap();
    let met = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Met)
    })
    .unwrap();
    // The older news never took the place of Chord's goal.
    assert_eq!(met.generation, set.generation);
    assert_eq!(met.origin, Kept::Known(GoalOrigin::User));
    assert_eq!(met.objective, "again");
    h.stop();
}

#[test]
fn a_pause_or_resume_codex_carries_out_on_a_goal_changed_in_its_terminal_keeps_that_goal_afresh() {
    use crate::goals::{Ask, GoalOrigin, Kept};
    for ask in [Ask::Pause, Ask::Resume] {
        // The terminal's goal keeps the creation time of the one Chord set.
        let ship = |status| codex_goal("ship", status, None, (0, 0), (1000, 1000));
        let terminal =
            |status| codex_goal("from the terminal", status, None, (30, 0), (1000, 1100));
        let (before, after) = match ask {
            Ask::Pause => ("active", "paused"),
            _ => ("paused", "active"),
        };
        let mut scenario = vec![
            ready_scenario(),
            r#"expect "method":"thread/goal/clear""#.into(),
            goal_cleared(false),
            r#"expect "method":"thread/goal/set""#.into(),
            goal_answer(&ship("active")),
        ];
        if ask == Ask::Resume {
            scenario.extend([
                r#"expect "method":"thread/goal/set""#.into(),
                goal_answer(&ship("paused")),
            ]);
        }
        scenario.extend([
            r#"expect "method":"thread/goal/set""#.into(),
            format!(r#"has "status":"{after}""#),
            // The terminal's change is told before the answer.
            goal_updated(&terminal(before)),
            goal_answer(&terminal(after)),
            "drain".into(),
        ]);
        let scenario = scenario.join("\n");
        let name = format!("goal-turn-replaced-{ask:?}");
        let (_home, core) = goal_core(&name);
        let h = goal_session(&core, &name, &scenario, |_| {});
        h.until_type("ready");
        let set = core
            .goal_set(THREAD, "codex", Some(&h.id), "ship", None)
            .unwrap();
        if ask == Ask::Resume {
            core.goal_pause(THREAD, "codex", Some(&h.id), &set.generation)
                .unwrap();
        }
        let turned = match ask {
            Ask::Pause => core.goal_pause(THREAD, "codex", Some(&h.id), &set.generation),
            _ => core.goal_resume(THREAD, "codex", Some(&h.id), &set.generation),
        };
        assert_eq!(
            turned.unwrap_err(),
            "the goal was changed in the agent's own terminal meanwhile",
            "{ask:?}"
        );
        // Chord keeps the terminal's goal as Codex answered, a setting of
        // its own, and the older news of it does not take its place.
        let kept = core.session_store().unwrap().goal(THREAD).unwrap().unwrap();
        assert_eq!(kept.objective, "from the terminal", "{ask:?}");
        assert_ne!(kept.generation, set.generation, "{ask:?}");
        assert_eq!(kept.origin, Kept::Known(GoalOrigin::Harness), "{ask:?}");
        assert_eq!((kept.tries, kept.tokens_used), (0, 30), "{ask:?}");
        assert_eq!(kept.paused, ask == Ask::Pause, "{ask:?}");
        std::thread::sleep(Duration::from_millis(200));
        let still = core.session_store().unwrap().goal(THREAD).unwrap();
        assert_eq!(still, Some(kept.clone()), "{ask:?}");
        // A request still made for the goal Chord set is refused, and
        // Codex is asked nothing more.
        let asked = goal_requests(&h).len();
        let stale = &set.generation;
        assert!(core
            .goal_clear(THREAD, "codex", Some(&h.id), stale)
            .is_err());
        assert!(core
            .goal_pause(THREAD, "codex", Some(&h.id), stale)
            .is_err());
        assert!(core
            .goal_resume(THREAD, "codex", Some(&h.id), stale)
            .is_err());
        assert_eq!(goal_requests(&h).len(), asked, "{ask:?}");
        let kept_now = core.session_store().unwrap().goal(THREAD).unwrap();
        assert_eq!(kept_now, Some(kept), "{ask:?}");
        h.stop();
    }
}

#[test]
fn a_codex_without_goals_chats_on_and_refuses_goal_requests_leaving_the_goal_kept() {
    use crate::goals::{Goal, GoalEngine};
    let unknown = r#"reply {"id":@ID@,"error":{"code":-32601,"message":"unknown method"}}"#;
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/get""#.into(),
        unknown.into(),
        take("turn-1"),
        done("turn-1", "completed"),
        r#"expect "method":"thread/goal/clear""#.into(),
        unknown.into(),
        r#"expect "method":"thread/goal/set""#.into(),
        unknown.into(),
        r#"expect "method":"thread/goal/clear""#.into(),
        unknown.into(),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-none-in-codex");
    let kept = Goal::new("ship", None, GoalEngine::Native, 1000).unwrap();
    core.session_store()
        .unwrap()
        .edit_goal(THREAD, |_| Ok(Some(kept.clone())))
        .unwrap();
    let h = goal_session(&core, "goal-none-in-codex", &scenario, |launch| {
        launch.session = Some(THREAD);
        launch.resume = true;
    });
    h.until_type("ready");
    h.send("one");
    h.until_type("turnEnded");
    // Its refusal is told as Codex words it; nothing goes to Chord's
    // judge in its place, and the goal kept stays as it was.
    for refused in [
        core.goal_set(THREAD, "codex", Some(&h.id), "other", None),
        core.goal_pause(THREAD, "codex", Some(&h.id), &kept.generation),
    ] {
        assert_eq!(refused.unwrap_err(), "unknown method");
    }
    assert_eq!(
        core.goal_clear(THREAD, "codex", Some(&h.id), &kept.generation),
        Err("unknown method".into())
    );
    assert_eq!(
        core.session_store().unwrap().goal(THREAD).unwrap(),
        Some(kept.clone())
    );
    assert!(crate::goals::JUDGE.asked(THREAD).is_empty());
    // The session goes on as before.
    h.send("two");
    let ended = h.until_type("turnEnded");
    assert_eq!(ended.last().unwrap()["outcome"], "done");
    assert_eq!(
        core.session_store().unwrap().goal(THREAD).unwrap(),
        Some(kept)
    );
    h.stop();
}

#[test]
fn codex_goes_on_with_a_goal_by_itself_and_chord_counts_none_of_its_turns_as_tries() {
    use crate::goals::GoalStatus;
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&codex_goal("ship", "active", None, (0, 0), (1000, 1000))),
        "await go".into(),
        // Six turns Codex starts on its own for the goal, with no message
        // from the user between them.
        notify(
            "turn/started",
            &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"goal-1","status":"inProgress","items":[]}}}}"#),
        ),
        goal_updated(&codex_goal("ship", "active", None, (100, 1), (1000, 1001))),
        done("goal-1", "completed"),
        notify(
            "turn/started",
            &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"goal-2","status":"inProgress","items":[]}}}}"#),
        ),
        goal_updated(&codex_goal("ship", "active", None, (200, 2), (1000, 1002))),
        done("goal-2", "completed"),
        notify(
            "turn/started",
            &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"goal-3","status":"inProgress","items":[]}}}}"#),
        ),
        goal_updated(&codex_goal("ship", "active", None, (300, 3), (1000, 1003))),
        done("goal-3", "completed"),
        notify(
            "turn/started",
            &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"goal-4","status":"inProgress","items":[]}}}}"#),
        ),
        goal_updated(&codex_goal("ship", "active", None, (400, 4), (1000, 1004))),
        done("goal-4", "completed"),
        notify(
            "turn/started",
            &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"goal-5","status":"inProgress","items":[]}}}}"#),
        ),
        goal_updated(&codex_goal("ship", "active", None, (500, 5), (1000, 1005))),
        done("goal-5", "completed"),
        notify(
            "turn/started",
            &format!(r#"{{"threadId":"{THREAD}","turn":{{"id":"goal-6","status":"inProgress","items":[]}}}}"#),
        ),
        goal_updated(&codex_goal("ship", "active", None, (600, 6), (1000, 1006))),
        done("goal-6", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-goes-on");
    let h = goal_session(&core, "goal-goes-on", &scenario, |_| {});
    h.until_type("ready");
    let set = core
        .goal_set(THREAD, "codex", Some(&h.id), "ship", None)
        .unwrap();
    std::fs::write(h.dir.join("go"), "").unwrap();
    let went_on = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.tokens_used == 600)
    })
    .unwrap();
    // Chord's cap of five tries in a row does not hold Codex's own turns:
    // none is counted, and Codex is not paused after the fifth.
    assert_eq!(went_on.generation, set.generation);
    assert_eq!((went_on.tries, went_on.paused), (0, false));
    assert_eq!(went_on.status, GoalStatus::Active);
    assert_eq!(h.sent("thread/goal/set").len(), 1);
    h.stop();
}

#[test]
fn codex_finding_its_goal_met_in_the_middle_of_a_turn_keeps_no_check() {
    use crate::goals::GoalStatus;
    let started = |turn: &str| {
        notify(
            "turn/started",
            &format!(
                r#"{{"threadId":"{THREAD}","turn":{{"id":"{turn}","status":"inProgress","items":[]}}}}"#
            ),
        )
    };
    let said = |turn: &str, id: &str, text: &str| {
        item(
            "item/completed",
            turn,
            &format!(r#"{{"type":"agentMessage","id":"{id}","text":"{text}"}}"#),
        )
    };
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&codex_goal("ship", "active", None, (0, 0), (1000, 1000))),
        "await go".into(),
        started("goal-1"),
        said("goal-1", "m1", "Columns done."),
        done("goal-1", "completed"),
        started("goal-2"),
        said("goal-2", "m2", "Dates next."),
        goal_updated(&codex_goal(
            "ship",
            "complete",
            None,
            (200, 2),
            (1000, 1002),
        )),
        said("goal-2", "m3", "All shipped."),
        done("goal-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-met-mid-turn");
    let h = goal_session(&core, "goal-met-mid-turn", &scenario, |_| {});
    h.until_type("ready");
    let set = core
        .goal_set(THREAD, "codex", Some(&h.id), "ship", None)
        .unwrap();
    std::fs::write(h.dir.join("go"), "").unwrap();
    let met = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Met)
    })
    .unwrap();
    assert_eq!(met.generation, set.generation);
    // Codex's "Goal met" line says it: no check line is kept for it.
    assert_eq!(met.met_check, None);
    h.until_state("idle");
    assert!(core
        .session_store()
        .unwrap()
        .goal_checks(THREAD)
        .unwrap()
        .is_empty());
    h.stop();
}

#[test]
fn a_goal_codex_refuses_or_for_another_thread_is_not_kept() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"goals are off"}}"#.into(),
        // Refused after the clear before it: Chord kept no goal, so the
        // thread is left with none.
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-refused");
    let h = goal_session(&core, "goal-refused", &scenario, |_| {});
    h.until_type("ready");
    // The session runs another conversation than the one named.
    let elsewhere = core
        .goal_set("another-thread", "codex", Some(&h.id), "ship", None)
        .unwrap_err();
    assert_eq!(
        elsewhere,
        format!("session {} runs another conversation", h.id)
    );
    // Nor is a goal set outside a session running in Chord.
    assert_eq!(
        core.goal_set(THREAD, "codex", None, "ship", None)
            .unwrap_err(),
        "Codex takes a goal in a session running in Chord"
    );
    assert_eq!(
        core.goal_set(THREAD, "codex", Some(&h.id), "ship", None)
            .unwrap_err(),
        "goals are off"
    );
    assert_eq!(core.session_store().unwrap().goal(THREAD).unwrap(), None);
    assert_eq!(
        goal_requests(&h),
        [
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("ship".into())),
            ("thread/goal/clear".into(), None),
        ]
    );
    h.stop();
}

/// The scenario for a thread whose goal Chord set as `first`, then asked
/// to replace with `second`, as far as Codex's clear before the second.
fn first_then_replaced() -> Vec<String> {
    vec![
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&codex_goal("first", "active", None, (0, 0), (1000, 1000))),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(true),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "objective":"second""#.into(),
    ]
}

#[test]
fn a_goal_codex_refuses_after_clearing_the_one_before_puts_that_one_back() {
    let scenario = [
        first_then_replaced(),
        vec![
            r#"reply {"id":@ID@,"error":{"code":-32600,"message":"goals are off"}}"#.into(),
            // What the refused set may have left is cleared, and the goal
            // Chord keeps set in its place.
            r#"expect "method":"thread/goal/clear""#.into(),
            goal_cleared(false),
            r#"expect "method":"thread/goal/clear""#.into(),
            goal_cleared(false),
            r#"expect "method":"thread/goal/set""#.into(),
            r#"has "objective":"first""#.into(),
            r#"has "status":"active""#.into(),
            goal_answer(&codex_goal("first", "active", None, (0, 0), (1100, 1100))),
            "drain".into(),
        ],
    ]
    .concat()
    .join("\n");
    let (_home, core) = goal_core("goal-refused-after-clear");
    let h = goal_session(&core, "goal-refused-after-clear", &scenario, |_| {});
    h.until_type("ready");
    let first = core
        .goal_set(THREAD, "codex", Some(&h.id), "first", None)
        .unwrap();
    assert_eq!(
        core.goal_set(THREAD, "codex", Some(&h.id), "second", None)
            .unwrap_err(),
        "goals are off"
    );
    // Chord keeps the goal put back, the same setting, as Codex has it.
    let kept = core.session_store().unwrap().goal(THREAD).unwrap().unwrap();
    assert_eq!(kept.generation, first.generation);
    assert_eq!((kept.set_at, kept.updated_at), (1100, 1100));
    assert_eq!(
        goal_requests(&h),
        [
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("first".into())),
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("second".into())),
            ("thread/goal/clear".into(), None),
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("first".into())),
        ]
    );
    // The thread is left with the goal Chord keeps.
    let last = h.sent("thread/goal/set").pop().unwrap();
    assert_eq!(last["params"]["objective"], "first");
    h.stop();
}

#[test]
fn a_goal_set_codex_answers_with_no_goal_it_names_after_a_clear_puts_the_one_before_back() {
    for (name, answer) in [
        ("missing", r#"reply {"id":@ID@,"result":{}}"#),
        ("null", r#"reply {"id":@ID@,"result":{"goal":null}}"#),
        ("text", r#"reply {"id":@ID@,"result":{"goal":"second"}}"#),
    ] {
        let scenario = [
            first_then_replaced(),
            vec![
                answer.into(),
                r#"expect "method":"thread/goal/clear""#.into(),
                goal_cleared(true),
                r#"expect "method":"thread/goal/clear""#.into(),
                goal_cleared(false),
                r#"expect "method":"thread/goal/set""#.into(),
                r#"has "objective":"first""#.into(),
                goal_answer(&codex_goal("first", "active", None, (0, 0), (1100, 1100))),
                "drain".into(),
            ],
        ]
        .concat()
        .join("\n");
        let name = format!("goal-unread-{name}");
        let (_home, core) = goal_core(&name);
        let h = goal_session(&core, &name, &scenario, |_| {});
        h.until_type("ready");
        let first = core
            .goal_set(THREAD, "codex", Some(&h.id), "first", None)
            .unwrap();
        assert_eq!(
            core.goal_set(THREAD, "codex", Some(&h.id), "second", None)
                .unwrap_err(),
            "Codex answered with no goal it names",
            "{name}"
        );
        // Chord keeps the goal put back, as Codex has it, and so does Codex.
        let kept = core.session_store().unwrap().goal(THREAD).unwrap().unwrap();
        assert_eq!(
            (kept.objective.as_str(), kept.generation, kept.set_at),
            ("first", first.generation, 1100),
            "{name}"
        );
        let last = goal_requests(&h).pop().unwrap();
        assert_eq!(
            last,
            ("thread/goal/set".into(), Some("first".into())),
            "{name}"
        );
        h.stop();
    }
}

/// The scenario for a thread whose goal Chord set as `first` with a budget
/// of 1000 tokens, of which Codex then spent `spent`, `status`, then asked
/// to replace with `second`, which Codex refuses after clearing `first`.
fn spent_then_refused(spent: u64, status: &str) -> Vec<String> {
    vec![
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        goal_answer(&codex_goal(
            "first",
            "active",
            Some(1000),
            (0, 0),
            (1000, 1000),
        )),
        goal_updated(&codex_goal(
            "first",
            status,
            Some(1000),
            (spent, 60),
            (1000, 1060),
        )),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(true),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"goals are off"}}"#.into(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
    ]
}

#[test]
fn a_goal_put_back_gets_only_what_is_left_of_its_budget() {
    use crate::goals::GoalStatus;
    let put_back = |used| codex_goal("first", "active", Some(100), (used, 0), (1200, 1200 + used));
    let scenario = [
        spent_then_refused(900, "active"),
        vec![
            r#"expect "method":"thread/goal/clear""#.into(),
            goal_cleared(false),
            r#"expect "method":"thread/goal/set""#.into(),
            r#"has "objective":"first""#.into(),
            r#"has "tokenBudget":100}"#.into(),
            goal_answer(&put_back(0)),
            goal_updated(&put_back(0)),
            "await more".into(),
            goal_updated(&put_back(50)),
            "drain".into(),
        ],
    ]
    .concat()
    .join("\n");
    let (_home, core) = goal_core("goal-put-back-budget");
    let h = goal_session(&core, "goal-put-back-budget", &scenario, |_| {});
    h.until_type("ready");
    let first = core
        .goal_set(THREAD, "codex", Some(&h.id), "first", Some(1000))
        .unwrap();
    kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.tokens_used == 900)
    });
    assert_eq!(
        core.goal_set(THREAD, "codex", Some(&h.id), "second", None)
            .unwrap_err(),
        "goals are off"
    );
    // Codex has 100 tokens left to spend on it, and Chord says the same:
    // 900 of 1000 spent, on the same setting of the goal.
    let kept = core.session_store().unwrap().goal(THREAD).unwrap().unwrap();
    assert_eq!(kept.generation, first.generation);
    assert_eq!((kept.tokens_used, kept.budget), (900, Some(1000)));
    assert_eq!(kept.budget_left(), Some(100));
    assert_eq!((kept.seconds_used, kept.set_at), (60, 1200));
    assert_eq!(kept.status, GoalStatus::Active);
    // What Codex spends after adds to it.
    std::fs::write(h.dir.join("more"), "").unwrap();
    let more = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.tokens_used == 950)
    })
    .unwrap();
    assert_eq!(
        (more.generation, more.budget),
        (first.generation, Some(1000))
    );
    h.stop();
}

#[test]
fn a_goal_whose_budget_is_spent_is_not_put_back_with_a_fresh_one() {
    use crate::goals::GoalStatus;
    let scenario = [
        spent_then_refused(1000, "budgetLimited"),
        vec!["drain".into()],
    ]
    .concat()
    .join("\n");
    let (_home, core) = goal_core("goal-put-back-spent");
    let h = goal_session(&core, "goal-put-back-spent", &scenario, |_| {});
    h.until_type("ready");
    core.goal_set(THREAD, "codex", Some(&h.id), "first", Some(1000))
        .unwrap();
    let spent = kept_until(&core, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::BudgetSpent)
    });
    let error = core
        .goal_set(THREAD, "codex", Some(&h.id), "second", None)
        .unwrap_err();
    assert_eq!(
        error,
        "goals are off; the engine was not left with the goal kept: \
         the goal's budget is spent, so it is not put back"
    );
    // Chord keeps it as it was, and Codex is given no goal with tokens to
    // spend.
    assert_eq!(core.session_store().unwrap().goal(THREAD).unwrap(), spent);
    assert_eq!(h.sent("thread/goal/set").len(), 2);
    h.stop();
}

#[test]
fn a_goal_set_codex_ends_during_is_told_as_not_put_back() {
    let scenario = [first_then_replaced(), vec!["exit 1".into()]]
        .concat()
        .join("\n");
    let (_home, core) = goal_core("goal-ended");
    let h = goal_session(&core, "goal-ended", &scenario, |_| {});
    h.until_type("ready");
    let first = core
        .goal_set(THREAD, "codex", Some(&h.id), "first", None)
        .unwrap();
    // Codex may have set the second before it ended: Chord keeps the
    // first and says the thread was not left with it.
    let error = core
        .goal_set(THREAD, "codex", Some(&h.id), "second", None)
        .unwrap_err();
    assert!(
        error.starts_with("the agent ended; the engine was not left with the goal kept"),
        "{error}"
    );
    assert_eq!(
        core.session_store().unwrap().goal(THREAD).unwrap(),
        Some(first)
    );
}

#[test]
fn a_goal_the_store_cannot_keep_leaves_codex_with_the_goal_kept() {
    let scenario = [
        ready_scenario(),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "objective":"first""#.into(),
        goal_answer(&codex_goal("first", "active", None, (0, 0), (1000, 1000))),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(true),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "objective":"second""#.into(),
        goal_answer(&codex_goal("second", "active", None, (0, 0), (1100, 1100))),
        // The store cannot keep the second: it is taken back, and the
        // first set again in its place.
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(true),
        r#"expect "method":"thread/goal/clear""#.into(),
        goal_cleared(false),
        r#"expect "method":"thread/goal/set""#.into(),
        r#"has "objective":"first""#.into(),
        goal_answer(&codex_goal("first", "active", None, (0, 0), (1200, 1200))),
        "drain".into(),
    ]
    .join("\n");
    let (_home, core) = goal_core("goal-unkept");
    let h = goal_session(&core, "goal-unkept", &scenario, |_| {});
    h.until_type("ready");
    let first = core
        .goal_set(THREAD, "codex", Some(&h.id), "first", None)
        .unwrap();
    // The store's next write fails, as on a full disk.
    let path = core.session_store().unwrap().path().to_path_buf();
    let name = path.file_name().unwrap().to_str().unwrap();
    std::fs::create_dir_all(path.with_file_name(format!("{name}.tmp"))).unwrap();
    assert!(core
        .goal_set(THREAD, "codex", Some(&h.id), "second", None)
        .is_err());
    assert_eq!(
        core.session_store().unwrap().goal(THREAD).unwrap(),
        Some(first)
    );
    assert_eq!(
        goal_requests(&h),
        [
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("first".into())),
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("second".into())),
            ("thread/goal/clear".into(), None),
            ("thread/goal/clear".into(), None),
            ("thread/goal/set".into(), Some("first".into())),
        ]
    );
    h.stop();
}

const FORKED_FROM: &str = "019a0000-0000-7000-8000-0000000000aa";

/// A fork is a thread of its own, which Codex names, made by the fork's own
/// app-server from the thread forked, keeping its turns as far as the
/// one given, without them in the answer.
#[test]
fn a_fork_is_a_thread_codex_makes_from_the_one_forked() {
    let scenario = [ready_scenario(), "drain".to_string()].join("\n");
    let h = start_with("fork", &scenario, |launch| {
        launch.fork = Some(FORKED_FROM);
        launch.resume_at = Some("turn-1");
    });
    let ready = h.until_type("ready");
    assert_eq!(ready.last().unwrap()["sessionId"], THREAD);
    let params = &h.sent("thread/fork")[0]["params"];
    assert_eq!(params["threadId"], FORKED_FROM);
    assert_eq!(params["lastTurnId"], "turn-1");
    assert_eq!(params["excludeTurns"], true);
    assert!(h.sent("thread/start").is_empty());
    assert!(h.sent("thread/resume").is_empty());
    h.stop();
}

/// A fork Codex refuses ends the session with Codex's words.
#[test]
fn a_fork_codex_refuses_ends_the_session_saying_why() {
    let scenario = [
        r#"expect "method":"initialize","#,
        r#"reply {"id":@ID@,"result":{"userAgent":"chord/0.169.0 (stand-in)","codexHome":"/h","platformFamily":"unix","platformOs":"macos"}}"#,
        r#"expect "method":"initialized""#,
        r#"expect "method":"account/read""#,
        r#"reply {"id":@ID@,"result":{"account":{"type":"chatgpt","email":null,"planType":"plus"},"requiresOpenaiAuth":true}}"#,
        r#"expect "method":"model/list""#,
        r#"reply {"id":@ID@,"result":{"data":[]}}"#,
        r#"expect "method":"config/read""#,
        r#"reply {"id":@ID@,"result":{"config":{},"origins":{}}}"#,
        r#"expect "method":"thread/fork""#,
        r#"reply {"id":@ID@,"error":{"code":-32600,"message":"turn not found: turn-9"}}"#,
        "drain",
    ]
    .join("\n");
    let h = start_with("fork-refused", &scenario, |launch| {
        launch.fork = Some(FORKED_FROM);
        launch.resume_at = Some("turn-9");
    });
    let why = ready(&h.sessions, &h.id).unwrap_err();
    assert!(
        why.contains(&format!("Codex could not fork the thread {FORKED_FROM}"))
            && why.contains("turn not found: turn-9"),
        "{why}"
    );
}

/// The exact settings sent on start, resume, mode switch and gate clearance.
#[test]
fn full_access_team_permission_lifecycle() {
    for (token, reads_only, team) in [
        ("lead", true, crate::team::QUICK_FIX),
        ("lead", false, "Solo with a review"),
        ("dev", false, crate::team::QUICK_FIX),
        ("rev", true, crate::team::QUICK_FIX),
    ] {
        for resumed in [false, true] {
            for mid_session in [false, true] {
                for waive in [false, true] {
                    let (home, folder) = crate::run::tests::started(
                        "codex-full-lifecycle",
                        team,
                        if team == crate::team::QUICK_FIX {
                            &[("dev", "Developer", false), ("rev", "Reviewer", true)]
                        } else {
                            &[("rev", "Reviewer", true)]
                        },
                    );
                    let run_home: &'static std::path::Path =
                        Box::leak(home.path().to_path_buf().into_boxed_path());
                    let opened = if mid_session {
                        ready_scenario()
                    } else if reads_only {
                        ready_scenario().replace(
                            r#""sandbox":{"type":"workspaceWrite"}"#,
                            r#""sandbox":{"type":"readOnly"}"#,
                        )
                    } else {
                        ready_scenario()
                            .replace(
                                r#""approvalPolicy":"on-request""#,
                                r#""approvalPolicy":"never""#,
                            )
                            .replace(
                                r#""sandbox":{"type":"workspaceWrite"}"#,
                                r#""sandbox":{"type":"dangerFullAccess"}"#,
                            )
                    };
                    let before = if mid_session {
                        [take("before-switch"), done("before-switch", "completed")].join("\n")
                    } else {
                        String::new()
                    };
                    let scenario = [
                        opened,
                        before,
                        take("turn-1"),
                        done("turn-1", "completed"),
                        take("turn-2"),
                        done("turn-2", "completed"),
                        "drain".into(),
                    ]
                    .join("\n");
                    let h = start_with("full-lifecycle", &scenario, |launch| {
                        launch.mode = Some(if mid_session { "auto" } else { "full-access" });
                        launch.home = Some(run_home);
                        launch.token = Some(token);
                        launch.reads_only = reads_only;
                        launch.resume = resumed;
                        launch.session = resumed.then_some(THREAD);
                    });
                    let ready = h.until_type("ready");
                    assert_eq!(
                        ready.last().unwrap()["mode"],
                        if mid_session { "auto" } else { "full-access" }
                    );
                    if mid_session {
                        h.send("read before switching mode");
                        h.until_type("turnEnded");
                        let before = &h.sent("turn/start")[0]["params"];
                        assert!(before.get("approvalPolicy").is_none());
                        if reads_only {
                            assert_eq!(before["sandboxPolicy"]["type"], "readOnly");
                        }
                        configure(
                            &h.sessions,
                            &h.id,
                            None,
                            Some("full-access"),
                            None,
                            None,
                            &Default::default(),
                        )
                        .unwrap();
                    }
                    h.send("publish");
                    let events = h.until_type("turnEnded");
                    let method = if resumed {
                        "thread/resume"
                    } else {
                        "thread/start"
                    };
                    let start = &h.sent(method)[0]["params"];
                    let turn_index = usize::from(mid_session);
                    let turn = &h.sent("turn/start")[turn_index]["params"];
                    assert_eq!(
                        start["approvalPolicy"],
                        if mid_session || reads_only {
                            "on-request"
                        } else {
                            "never"
                        }
                    );
                    assert_eq!(
                        start["sandbox"],
                        if mid_session {
                            "workspace-write"
                        } else if reads_only {
                            "read-only"
                        } else {
                            "danger-full-access"
                        }
                    );
                    assert_eq!(
                        turn["approvalPolicy"],
                        if reads_only { "on-request" } else { "never" }
                    );
                    assert_eq!(
                        turn["sandboxPolicy"]["type"],
                        if reads_only {
                            "readOnly"
                        } else {
                            "dangerFullAccess"
                        }
                    );
                    assert_eq!(turn["approvalsReviewer"], "user");
                    assert_eq!(turn["input"].as_array().unwrap().len(), 1);
                    let notices: Vec<_> = events.iter().filter(|e| e["type"] == "notice").collect();
                    assert_eq!(notices.len(), 1, "{notices:?}");
                    assert!(notices[0]["message"]
                        .as_str()
                        .unwrap()
                        .contains("could not find chord-remote"));
                    let state = crate::run::state(&home, "lead").unwrap().unwrap();
                    if waive {
                        crate::run::waive(
                            &home,
                            "lead",
                            state.gates[0].gate.id,
                            "Proceed",
                            &state.seen(),
                        )
                        .unwrap();
                    } else {
                        crate::run::verdict(
                            &home,
                            "rev",
                            crate::run::Read::Change {
                                folder: Some(&folder),
                                change: state.places[0].change.as_ref().unwrap(),
                            },
                            true,
                            "Approved",
                            "",
                            None,
                        )
                        .unwrap();
                    }
                    h.send("publish after clearance");
                    h.until_type("turnEnded");
                    let after = &h.sent("turn/start")[turn_index + 1]["params"];
                    assert_eq!(
                        after["approvalPolicy"],
                        if reads_only { "on-request" } else { "never" }
                    );
                    assert_eq!(after["approvalsReviewer"], "user");
                    assert_eq!(
                        after["sandboxPolicy"]["type"],
                        if reads_only {
                            "readOnly"
                        } else {
                            "dangerFullAccess"
                        }
                    );
                    assert_eq!(
                        snapshot(&h.sessions, &h.id)
                            .unwrap()
                            .settings
                            .mode
                            .as_deref(),
                        Some("full-access")
                    );
                    h.stop();
                }
            }
        }
    }
}

/// Refusals reach both readers, while GitHub writes and cleared pushes
/// wait for the user in a session that reads only, in Full access too.
#[test]
fn team_permission_refusals_and_github_approvals_reach_their_readers() {
    let ask = |id: i64, method: &str, fields: Value| {
        let mut params = fields;
        params["threadId"] = json!(THREAD);
        params["turnId"] = json!(if id < 90 { "turn-1" } else { "turn-2" });
        params["itemId"] = json!(format!("c{id}"));
        format!(r#"say {{"id":{id},"method":"{method}","params":{params}}}"#)
    };
    for mode in ["auto", "auto-review", "full-access"] {
        for waive in [false, true] {
            let (home, _folder) = crate::run::tests::started(
                "codex-team-asks",
                crate::team::QUICK_FIX,
                &[("rev", "Reviewer", true)],
            );
            let run_home: &'static std::path::Path =
                Box::leak(home.path().to_path_buf().into_boxed_path());
            let opened = if mode == "full-access" {
                ready_scenario().replace(
                    r#""sandbox":{"type":"workspaceWrite"}"#,
                    r#""sandbox":{"type":"readOnly"}"#,
                )
            } else {
                ready_scenario()
            };
            let mut steps = vec![opened, take("turn-1")];
            for (id, method, fields) in [
                (
                    81,
                    "item/commandExecution/requestApproval",
                    json!({"command":"git push origin main"}),
                ),
                (
                    82,
                    "item/commandExecution/requestApproval",
                    json!({"command":"gh pr create --fill"}),
                ),
                (
                    83,
                    "item/fileChange/requestApproval",
                    json!({"reason":"edit"}),
                ),
            ] {
                steps.extend([
                    ask(id, method, fields),
                    format!(r#"expect "id":{id},"result":{{"decision":"decline"}}"#),
                    r#"expect "method":"turn/steer""#.into(),
                    r#"has Chord refused this request:"#.into(),
                    r#"reply {"id":@ID@,"result":{"turnId":"turn-1"}}"#.into(),
                ]);
            }
            for (id, command) in [
                (84, "gh issue create --title bug --body details"),
                (85, "git add . && git commit -m fix"),
            ] {
                steps.extend([
                    ask(
                        id,
                        "item/commandExecution/requestApproval",
                        json!({"command":command}),
                    ),
                    format!(r#"expect "id":{id},"result":{{"decision":"accept"}}"#),
                ]);
            }
            steps.extend([done("turn-1", "interrupted"), take("turn-2")]);
            for (id, command) in [
                (91, "git push origin main"),
                (92, "gh pr create --fill"),
                (93, "gh issue create --title bug --body details"),
            ] {
                steps.extend([
                    ask(
                        id,
                        "item/commandExecution/requestApproval",
                        json!({"command":command}),
                    ),
                    format!(r#"expect "id":{id},"result":{{"decision":"accept"}}"#),
                ]);
            }
            steps.extend([done("turn-2", "completed"), "drain".into()]);
            let h = start_with("team-asks", &steps.join("\n"), |launch| {
                launch.mode = Some(mode);
                launch.home = Some(run_home);
                launch.token = Some("lead");
                launch.reads_only = true;
            });
            h.until_type("ready");
            h.send("work");
            for id in [84, 85] {
                let request = h.request(&id.to_string());
                answer(&h.sessions, &h.id, &request, Choice::Allow, None).unwrap();
            }
            h.until_type("turnEnded");
            if waive {
                crate::run::tests::waived(&home, 1, "Proceed").unwrap();
            } else {
                let state = crate::run::state(&home, "lead").unwrap().unwrap();
                crate::run::verdict(
                    &home,
                    "rev",
                    crate::run::Read::Change {
                        folder: None,
                        change: state.places[0].change.as_ref().unwrap(),
                    },
                    true,
                    "Approved",
                    "",
                    None,
                )
                .unwrap();
            }
            h.send("publish");
            for id in [91, 92, 93] {
                let request = h.request(&id.to_string());
                answer(&h.sessions, &h.id, &request, Choice::Allow, None).unwrap();
            }
            let events = h.until_type("turnEnded");
            assert_eq!(
                events
                    .iter()
                    .filter(|e| e["type"] == "permissionAsked")
                    .count(),
                5
            );
            for id in [81, 82, 83] {
                assert_eq!(h.answers()[&id]["result"]["decision"], "decline");
            }
            for line in h.sent("turn/steer") {
                let text = line["params"]["input"][0]["text"].as_str().unwrap();
                let why = text.strip_prefix("Chord refused this request: ").unwrap();
                assert!(events
                    .iter()
                    .any(|e| e["type"] == "notice" && e["message"] == why));
            }
            h.stop();
        }
    }
}

#[test]
fn full_access_reading_only_approval_belongs_to_the_asking_session() {
    let ask = format!(
        r#"say {{"id":7,"method":"item/commandExecution/requestApproval","params":{{"threadId":"{THREAD}","turnId":"turn-1","itemId":"c7","command":"touch out"}}}}"#
    );
    for (index, decision) in [(0, "acceptForSession"), (1, "accept")] {
        let opened = ready_scenario().replace(
            r#""sandbox":{"type":"workspaceWrite"}"#,
            r#""sandbox":{"type":"readOnly"}"#,
        );
        let scenario = [
            opened,
            take("turn-1"),
            ask.clone(),
            format!(r#"expect "id":7,"result":{{"decision":"{decision}"}}"#),
            done("turn-1", "completed"),
            "drain".into(),
        ]
        .join("\n");
        let h = start_with("full-approval-session", &scenario, |launch| {
            launch.mode = Some("full-access");
            launch.reads_only = true;
        });
        h.until_type("ready");
        h.send("work");
        let request = h.request("7");
        assert!(!h.answers().contains_key(&7));
        answer(
            &h.sessions,
            &h.id,
            &request,
            if index == 0 {
                Choice::AllowSession
            } else {
                Choice::Allow
            },
            None,
        )
        .unwrap();
        h.until_type("turnEnded");
        assert_eq!(h.answers()[&7]["result"]["decision"], decision);
        h.stop();
    }
}

/// Session approvals stay in the app-server that the user answered.
#[test]
#[ignore = "runs the real codex app-server on PATH against a local model stand-in"]
fn real_codex_full_access_reading_only_keeps_approval_in_its_session() {
    let (h, run, _folder) = real_codex_lead("real-full-readonly-session", "full-access", true);
    h.send("ESCALATE");
    let events = h.until(|e| e["type"] == "permissionAsked" || e["type"] == "turnEnded");
    let asked = events.last().unwrap();
    assert_eq!(asked["type"], "permissionAsked", "{events:#?}");
    answer(
        &h.sessions,
        &h.id,
        asked["request"].as_str().unwrap(),
        Choice::AllowSession,
        None,
    )
    .unwrap();
    h.until_type("turnEnded");
    assert!(h.dir.join("work/made.txt").exists());
    let thread = h.events().iter().find(|e| e["type"] == "ready").unwrap()["sessionId"]
        .as_str()
        .unwrap()
        .to_string();
    h.stop();
    for resume in [None, Some(thread.as_str())] {
        let next = reopen_real_codex_lead(Arc::clone(&h.dir), &run, "full-access", true, resume);
        next.send("ESCALATE");
        let events = next.until(|e| e["type"] == "permissionAsked" || e["type"] == "turnEnded");
        let asked = events.last().unwrap();
        assert_eq!(asked["type"], "permissionAsked", "{events:#?}");
        assert_eq!(asked["tool"], "commandExecution");
        answer(
            &next.sessions,
            &next.id,
            asked["request"].as_str().unwrap(),
            Choice::Deny,
            None,
        )
        .unwrap();
        next.until_type("turnEnded");
        next.stop();
    }
}

#[test]
fn briefing_review_codex_reverts_a_renumbered_message() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        done("turn-1", "completed"),
        reverted(),
        take("turn-2"),
        done("turn-2", "completed"),
        "drain".into(),
    ]
    .join("\n");
    let h = start("revert-briefing", &scenario);
    h.until_type("ready");
    h.sessions
        .get(&h.id)
        .unwrap()
        .machine
        .lock()
        .unwrap()
        .briefing =
        Some(serde_json::from_value(json!({"from":"earlier","briefing":"Notes"})).unwrap());
    h.send("one");
    h.until_type("turnEnded");
    h.until_state("idle");
    let mut event = Event::message("renumbered", MessageState::Sent, None);
    if let Event::Message { text, .. } = &mut event {
        *text = Some("Notes\n\none".into());
    }
    rewind_with_history(
        &h.sessions,
        &h.id,
        "renumbered",
        Back::Turn("turn-1".into()),
        None,
        &not_again,
        || {
            Some(History {
                items: vec![Said {
                    at: 1,
                    model: None,
                    event,
                }],
                cut: false,
            })
        },
    )
    .unwrap();
    h.send("two");
    h.until_type("turnEnded");
    h.stop();
    assert_eq!(
        h.sent("turn/start")[1]["params"]["input"][0]["text"],
        "Notes\n\ntwo"
    );
}

#[test]
fn a_reverted_turn_leaves_no_live_command_offer() {
    let scenario = [
        ready_scenario(),
        take("turn-1"),
        item(
            "item/completed",
            "turn-1",
            r#"{"type":"agentMessage","id":"msg_1","text":"Run `! printf withdrawn > ran`"}"#,
        ),
        done("turn-1", "completed"),
        reverted(),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start("command-revert", &scenario);
    h.until_type("ready");
    let first = h.send("one");
    h.until_type("turnEnded");
    h.until_state("idle");
    assert_eq!(
        phone_blocks(&h.sessions, &h.id, THREAD)
            .unwrap()
            .lines()
            .count(),
        1
    );
    rewind(
        &h.sessions,
        &h.id,
        &first,
        Back::Turn("turn-1".into()),
        None,
        &not_again,
    )
    .unwrap();
    assert_eq!(
        phone_blocks(&h.sessions, &h.id, THREAD)
            .unwrap()
            .lines()
            .count(),
        0
    );
    h.stop();
}
