//! Integrated sessions end to end, against a stand-in for `claude`.
//!
//! The stand-in is a shell script on a PATH of its own that plays a
//! scenario a step a line: `say` writes a line to its stdout, `expect`
//! reads its stdin until a line holds the given text, `reply` writes a line
//! with `@ID@` replaced by the request id of the line last expected and
//! `@UUID@` by its uuid, `sleep`, `exit` and `die` do what they say,
//! `drain` reads until stdin closes, `err` writes a line to stderr, `big`
//! writes a line of that many bytes, `arg` ends with code 1 unless it was
//! given that argument, `noarg` ends with code 1 where it was, `bigresult`
//! the result of a tool call
//! with that much content, `spawn` leaves a command running
//! in the background with its pid in a file beside the scenario, `deaf`
//! does the same with a command that ignores the signal asking it to end,
//! and
//! `linger` ignores the end of its stdin and, asked to end, writes a file
//! beside the scenario and ends cleanly, and `await` waits until a file of
//! that name is beside the scenario. It writes
//! its arguments, its environment and every line it read beside the
//! scenario, for the tests to look at.
//!
//! Started again in the same folder, as a session that goes back is, the
//! stand-in plays the scenario numbered for that start where there is one,
//! `scenario.2` for the second, and keeps that start's arguments numbered
//! the same way. As the real one does, it checks the entry a conversation
//! is resumed at, `--resume-session-at`, before anything else: one that is
//! not in the `transcript` beside the scenario is said not to be found, on
//! stderr and as a result, and the stand-in ends with code 1.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;
use crate::adapter::{ClaudeCodeStart, Start};
use crate::claude_stream::CLAUDE_STREAM;
use crate::events::testing::{Recorder, Waits};
use crate::scratch::Scratch;

const STAND_IN: &str = r#"#!/bin/sh
dir=$(dirname "$FAKE_CLAUDE_SCENARIO")
run=$(( $(cat "$dir/runs" 2>/dev/null || echo 0) + 1 ))
printf '%s\n' "$run" > "$dir/runs"
scenario=$FAKE_CLAUDE_SCENARIO
[ -f "$scenario.$run" ] && scenario=$scenario.$run
printf '%s\n' "$@" > "$dir/args"
printf '%s\n' "$@" > "$dir/args.$run"
env > "$dir/env"
at=
prev=
for arg in "$@"; do
  [ "$prev" = "--resume-session-at" ] && at=$arg
  prev=$arg
done
if [ -n "$at" ] && ! grep -q "\"uuid\":\"$at\"" "$dir/transcript" 2>/dev/null; then
  printf 'No message found with message.uuid of: %s\n' "$at" >&2
  printf '{"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,"session_id":"s","errors":["No message found with message.uuid of: %s"]}\n' "$at"
  exit 1
fi
exec 3<&0
id=
while IFS= read -r step || [ -n "$step" ]; do
  case "$step" in
    "say "*) printf '%s\n' "${step#say }" ;;
    "reply "*) printf '%s\n' "${step#reply }" | sed "s/@ID@/$id/g; s/@UUID@/$uuid/g" ;;
    "expect "*)
      want=${step#expect }
      got=
      while IFS= read -r got <&3; do
        printf '%s\n' "$got" >> "$dir/stdin"
        case "$got" in *"$want"*) break ;; esac
      done
      id=$(printf '%s' "$got" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
      uuid=$(printf '%s' "$got" | sed -n 's/.*"uuid":"\([^"]*\)".*/\1/p') ;;
    "arg "*) grep -qxF -- "${step#arg }" "$dir/args.$run" || exit 1 ;;
    "noarg "*) ! grep -qxF -- "${step#noarg }" "$dir/args.$run" || exit 1 ;;
    "sleep "*) sleep "${step#sleep }" ;;
    "exit "*) exit "${step#exit }" ;;
    "die") kill -9 $$ ;;
    "err "*) printf '%s\n' "${step#err }" >&2 ;;
    "big "*) head -c "${step#big }" /dev/zero | tr '\0' x; printf '\n' ;;
    "bigresult "*)
      set -- ${step#bigresult }
      printf '%s' '{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"'
      head -c "$2" /dev/zero | tr '\0' x
      printf '","tool_use_id":"%s"}]},"parent_tool_use_id":null}\n' "$1" ;;
    "spawn") sleep 300 & echo $! > "$dir/child" ;;
    "deaf") (trap '' TERM; exec sleep 300) & echo $! > "$dir/child" ;;
    "record "*) printf '%s\n' "${step#record }" >> "$FAKE_CLAUDE_TRANSCRIPT" ;;
    "await "*) while [ ! -e "$dir/${step#await }" ]; do sleep 0.05; done ;;
    "drain") while IFS= read -r got <&3; do printf '%s\n' "$got" >> "$dir/stdin"; done ;;
    "arm")
      trap 'echo yes > "$dir/termed"; exit 0' TERM
      echo armed > "$dir/armed" ;;
    "linger") while :; do sleep 1 & wait $!; done ;;
  esac
done < "$scenario"
"#;

/// The opening every scenario starts with: the initialize request
/// answered with what the agent says about itself, and the settings it
/// runs on.
const READY: &str = r#"expect "subtype":"initialize"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"account":{"apiProvider":"firstParty","subscriptionType":"pro"},"current_permission_mode":"default","claude_code_version":"9.9.9","models":[{"value":"haiku","displayName":"Haiku"},{"value":"sonnet","resolvedModel":"claude-sonnet","supportedEffortLevels":["low","high"]}],"commands":[]}}}
expect "subtype":"get_settings"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"applied":{"effort":"high"}}}}"#;

/// The agent saying it took the message last read.
const TAKE: &str =
    r#"reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"started"}"#;

const INIT: &str = r#"say {"type":"system","subtype":"init","model":"claude-haiku","permissionMode":"default","session_id":"s"}"#;

const DONE: &str = r#"say {"type":"result","subtype":"success","is_error":false,"result":"ok","total_cost_usd":0.01,"duration_ms":5,"usage":{"input_tokens":3,"output_tokens":4}}"#;

/// A conversation of one turn, for the suite every harness is run through:
/// the stand-in under `binary` in `dir` with a scenario that opens, takes
/// one message, ends its turn and reads until it is stopped, and the
/// environment that finds them. It ends at once where it was not told on
/// its command line what it was `given`.
pub(crate) fn one_turn(
    dir: &std::path::Path,
    binary: &str,
    given: &crate::harness_conformance::Given,
) -> HashMap<String, String> {
    let mut checks = Vec::new();
    if let Some(id) = given.resume {
        checks.push(format!("arg --resume\narg {id}"));
    }
    if let Some(model) = given.model {
        checks.push(format!("arg --model\narg {model}"));
    }
    if let Some(model) = given.unsaid {
        checks.push(format!("noarg --model\nnoarg {model}"));
    }
    if let Some(mode) = given.mode {
        checks.push(format!("arg --permission-mode\narg {mode}"));
    }
    let checks = checks.join("\n");
    let scenario = [
        checks.as_str(),
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"hello"}]},"parent_tool_use_id":null}"#,
        DONE,
        "drain",
    ]
    .join("\n");
    crate::executable::write(dir.join(binary), STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CLAUDE_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
    ])
}

struct Harness {
    dir: Scratch,
    sessions: Arc<Sessions>,
    recorder: Arc<Recorder>,
    id: String,
    session: String,
    waits: Waits,
    vars: HashMap<String, String>,
}

fn start(name: &str, scenario: &str) -> Harness {
    start_with(name, scenario, |_| {})
}

/// A session that keeps `deadlines`, for a test of one of them.
fn start_keeping(name: &str, scenario: &str, deadlines: Deadlines) -> Harness {
    start_in(
        name,
        scenario,
        Arc::new(Sessions::with_deadlines(deadlines)),
        |_| {},
    )
}

/// The graces after a stop, short, for a test that ends an agent that will
/// not end by itself.
fn short_graces() -> Deadlines {
    Deadlines {
        stop_grace: Duration::from_secs(1),
        term_grace: Duration::from_secs(1),
        group_grace: Duration::from_millis(500),
        ..Deadlines::default()
    }
}

fn start_with(name: &str, scenario: &str, adjust: impl FnOnce(&mut Launch)) -> Harness {
    start_in(name, scenario, Arc::new(Sessions::default()), adjust)
}

fn start_in(
    name: &str,
    scenario: &str,
    sessions: Arc<Sessions>,
    adjust: impl FnOnce(&mut Launch),
) -> Harness {
    start_tapped(name, scenario, sessions, false, |sink| sink, adjust)
}

/// [`start_in`], with what the session says going to the sink `tap` makes
/// of the recorder's. With `records`, the agent's configuration folder is
/// one of the scenario's, whose transcript its `record` steps write.
fn start_tapped(
    name: &str,
    scenario: &str,
    sessions: Arc<Sessions>,
    records: bool,
    tap: impl FnOnce(Arc<dyn crate::events::Sink>) -> Arc<dyn crate::events::Sink>,
    adjust: impl FnOnce(&mut Launch),
) -> Harness {
    let dir = Scratch::new(&format!("integrated-{name}"));
    let claude = dir.join("claude");
    crate::executable::write(&claude, STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();

    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CLAUDE_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
        ("CLAUDECODE".to_string(), "1".to_string()),
        ("CHORD_SESSION".to_string(), "the-parent".to_string()),
        ("KEEP_ME".to_string(), "yes".to_string()),
    ]);
    let config = dir.join("config");
    let mut vars = vars;
    if records {
        let folder = config
            .join("projects")
            .join(crate::claude_records::mangle(&dir));
        std::fs::create_dir_all(&folder).unwrap();
        vars.insert(
            "FAKE_CLAUDE_TRANSCRIPT".to_string(),
            folder
                .join(format!("session-{name}.jsonl"))
                .to_string_lossy()
                .to_string(),
        );
    }
    let recorder = Arc::new(Recorder::default());
    let session = format!("session-{name}");
    let mut launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &dir,
        env: &vars,
        session: Some(&session),
        token: None,
        resume: false,
        model: Some("haiku"),
        mode: Some("default"),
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
    if records {
        launch.config_dir = Some(&config);
    }
    adjust(&mut launch);
    let started = super::start(
        tap(recorder.clone()),
        Arc::clone(&sessions),
        &CLAUDE_STREAM,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    assert_eq!(started.session_id.as_deref(), Some(session.as_str()));
    Harness {
        dir,
        sessions,
        recorder,
        id: started.id,
        session,
        waits: Waits::default(),
        vars,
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

    fn stdin(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir.join("stdin"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Sends a message under a fresh id, and hands back the id.
    fn send(&self, text: &str) -> String {
        let message = uuid::Uuid::new_v4().to_string();
        send(&self.sessions, &self.id, &message, text, &[]).unwrap();
        message
    }

    fn stop(&self) -> Value {
        stop(&self.sessions, &self.id).unwrap();
        self.until_type("ended").pop().unwrap()
    }

    /// Everything the session `id` said, in order.
    fn events_of(&self, id: &str) -> Vec<Value> {
        self.recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, payload)| name == INTEGRATED_EVENT && payload["id"] == id)
            .map(|(_, payload)| without_seq(payload))
            .collect()
    }

    /// The arguments the stand-in was started with the `run`th time.
    fn args(&self, run: usize) -> Vec<String> {
        std::fs::read_to_string(self.dir.join(format!("args.{run}")))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Starts the stand-in again in the session's folder as `again` says,
    /// the way the core starts a session again: on the conversation named,
    /// or a new one, from the entry named, on the settings given.
    fn again(&self, again: &Again) -> Result<Started, String> {
        let fresh = format!("{}-anew", self.session);
        let session = again.session.clone().unwrap_or(fresh);
        let launch = Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            project: &self.dir,
            env: &self.vars,
            session: Some(&session),
            token: Some("token-kept"),
            resume: again.session.is_some(),
            model: again.settings.model.as_deref(),
            mode: again.settings.mode.as_deref(),
            effort: again.settings.effort.as_deref(),
            config_dir: None,
            tool_server: None,
            orchestrator: false,
            instructions: None,
            start_only: false,
            resume_at: again.at.as_deref(),
            fork: None,
            reads_only: again.settings.reads_only,
            home: None,
            start: &crate::adapter::NO_START,
            agent: &crate::integrated::NO_AGENT_SETTINGS,
        };
        super::start(
            self.recorder.clone(),
            Arc::clone(&self.sessions),
            &CLAUDE_STREAM,
            &launch,
            Box::new(|_| {}),
            Box::new(|_| {}),
        )
    }

    /// Writes the transcript the stand-in finds an entry to resume at in.
    fn transcript(&self, entries: &[&str]) {
        let lines: Vec<String> = entries
            .iter()
            .map(|uuid| json!({ "type": "assistant", "uuid": uuid }).to_string())
            .collect();
        std::fs::write(self.dir.join("transcript"), lines.join("\n")).unwrap();
    }

    /// Writes the scenario the stand-in plays the `run`th time it starts.
    fn then(&self, run: usize, scenario: &str) {
        std::fs::write(self.dir.join(format!("scenario.{run}")), scenario).unwrap();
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

#[test]
fn a_text_turn_streams_and_ends_and_the_session_stops_cleanly() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hel"}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_stop","index":0},"parent_tool_use_id":null}"#,
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"hello"}]},"parent_tool_use_id":null}"#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("text", &scenario);
    let ready = h.until_type("ready");
    assert_eq!(ready[0]["sessionId"], h.session);
    assert_eq!(ready[0]["version"], "9.9.9");
    assert_eq!(ready[0]["mode"], "default");
    assert_eq!(ready[0]["effort"], "high");
    // A conversation it began has no run before this one.
    assert_eq!(snapshot(&h.sessions, &h.id).unwrap().resumed_at, None);

    let message = h.send("say hello");
    let events = h.until_type("turnEnded");
    // The session says what its transcript holds of the goal as it is
    // ready: none, for a conversation it began.
    assert_eq!(
        kinds(&events),
        [
            "ready",
            "state",
            "goal",
            "message",
            "state",
            "turnStarted",
            "configured",
            "text",
            "text",
            "text",
            "turnEnded"
        ]
    );
    assert_eq!(states(&events), ["idle", "working"]);
    // The message as it was sent, for any window to draw.
    assert_eq!(
        events[3],
        json!({"id": h.id, "type": "message", "message": message, "state": "sent",
               "error": null, "text": "say hello", "images": [], "sender": null, "author": "user"})
    );
    assert_eq!(events[5]["messages"], json!([message]));
    assert_eq!(events[6]["model"], "claude-haiku");
    assert_eq!(events[9]["text"], "hello");
    assert_eq!(events[9]["done"], true);
    assert_eq!(events[7]["block"], events[9]["block"]);
    let ended = &events[10];
    assert_eq!(ended["outcome"], "done");
    assert_eq!(ended["totalCostUsd"], 0.01);
    assert_eq!(ended["usage"]["outputTokens"], 4);
    assert_eq!(h.until_state("idle"), ["idle", "working", "idle"]);

    let sent: Vec<Value> = h
        .stdin()
        .into_iter()
        .filter(|line| line["type"] == "user")
        .collect();
    assert_eq!(sent[0]["message"]["content"], "say hello");
    assert_eq!(sent[0]["uuid"], message.as_str());

    let end = h.stop();
    assert_eq!(end["clean"], true);
    assert!(!kinds(&h.events()).contains(&"error".to_string()));
    assert!(!h.sessions.holds(&h.id));
}

#[test]
fn the_command_line_and_environment_are_the_stream_session_s() {
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let config = PathBuf::from("/home/ada/.claude-work");
    let before = now_millis();
    let h = start_with("command", &format!("{READY}\ndrain"), |launch| {
        launch.resume = true;
        launch.token = Some("token-command");
        launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
        launch.config_dir = Some(Box::leak(config.clone().into_boxed_path()));
        launch.orchestrator = true;
    });
    h.until_type("ready");
    // A resumed conversation says when this run of it began.
    let began = snapshot(&h.sessions, &h.id).unwrap().resumed_at.unwrap();
    assert!((before..=now_millis()).contains(&began), "{began}");
    let args: Vec<String> = std::fs::read_to_string(h.dir.join("args"))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    for flag in [
        "-p",
        "--verbose",
        "--include-partial-messages",
        "--forward-subagent-text",
        "--replay-user-messages",
        "--permission-prompt-tool",
    ] {
        assert!(args.contains(&flag.to_string()), "{flag} in {args:?}");
    }
    assert!(!args.contains(&"--bare".to_string()));
    let after = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].clone()
    };
    assert_eq!(after("--resume"), h.session);
    assert_eq!(after("--model"), "haiku");
    assert_eq!(after("--permission-mode"), "default");
    // The tool server's configuration is a file of the session's own, with
    // a name that cannot be guessed, that its owner alone can read.
    let file = PathBuf::from(after("--mcp-config"));
    assert!(!file.to_string_lossy().contains(&h.session), "{file:?}");
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let mcp: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        mcp["mcpServers"]["chord"],
        json!({"type": "stdio", "command": server.to_string_lossy(), "args": ["mcp"]})
    );

    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    let has = |line: &str| env.lines().any(|l| l == line);
    assert!(!env.lines().any(|l| l.starts_with("CLAUDECODE=")), "{env}");
    // The tools are told the session by the workbench's token for it,
    // never by the agent's own id, and never by the parent's.
    assert!(has("CHORD_SESSION=token-command"), "{env}");
    assert!(!has(&format!("CHORD_SESSION={}", h.session)), "{env}");
    assert!(has("CHORD_ROLE=orchestrator"), "{env}");
    // And that it is drawn as a conversation, which says how its turns end.
    assert!(has("CHORD_VIEW=conversation"), "{env}");
    assert!(
        has(&format!("CLAUDE_CONFIG_DIR={}", config.display())),
        "{env}"
    );
    assert!(has("KEEP_ME=yes"), "{env}");
    assert!(has("CLAUDE_CODE_ENABLE_TODO_TOOLS=1"));
    assert!(has("CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS=1"), "{env}");
    // The files are kept as they were before each message, as the
    // terminal keeps them, so that they can go back.
    assert!(
        has("CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING=true"),
        "{env}"
    );
    // A conversation resumed from its newest entry names no other.
    assert!(!args.contains(&"--resume-session-at".to_string()));
    assert!(!env.lines().any(|l| l.starts_with("ANTHROPIC_API_KEY=")));
    h.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while file.exists() {
        assert!(Instant::now() < deadline, "{file:?} outlived the session");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The arguments the stand-in was started with, one a line.
fn arguments(h: &Harness) -> Vec<String> {
    std::fs::read_to_string(h.dir.join("args"))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn a_session_under_a_workflow_is_told_it_and_delegates_only_through_start() {
    let server = PathBuf::from("/opt/workbench/chord-remote");
    let told = "1. Direct the work.\n2. Say \"done\" when it is.";
    let h = start_with("workflow", &format!("{READY}\ndrain"), |launch| {
        launch.resume = true;
        launch.token = Some("token-flow");
        launch.tool_server = Some(Box::leak(server.clone().into_boxed_path()));
        launch.orchestrator = true;
        launch.instructions = Some(told);
        launch.start_only = true;
        launch.start = claude_start(ClaudeCodeStart {
            afresh: true,
            ..Default::default()
        });
    });
    h.until_type("ready");
    let args = arguments(&h);
    let at = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .unwrap_or_else(|| panic!("{flag} in {args:?}"))
    };
    // Its own ways to hand work out are taken away, as in a terminal, and
    // a flag of its own ends the list.
    let listed = at("--disallowedTools");
    assert_eq!(
        args[listed + 1..listed + 6],
        [
            "Agent",
            "Workflow",
            "SendMessage",
            "ListAgents",
            "RemoteTrigger"
        ]
    );
    assert!(args[listed + 6].starts_with("--"), "{args:?}");
    // The instructions are read from a file of the session's own, which
    // only its owner can read, so nothing on the command line has a line
    // break or a quote for a command interpreter to cut at.
    let file = PathBuf::from(&args[at("--append-system-prompt-file") + 1]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), told);
    assert!(!file.to_string_lossy().contains(&h.session), "{file:?}");
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(
        args.iter().all(|arg| !arg.contains(['\n', '"'])),
        "{args:?}"
    );
    // Resumed with other instructions than it was first given, it reads
    // these rather than the record it keeps.
    assert_eq!(args[at("--system-prompt-snapshot") + 1], "off");
    // The tool server is last, since its flag takes what follows it.
    assert_eq!(args[args.len() - 2], "--mcp-config");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    let has = |line: &str| env.lines().any(|l| l == line);
    assert!(has("CHORD_SESSION=token-flow"), "{env}");
    assert!(has("CHORD_ROLE=orchestrator"), "{env}");
    h.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while file.exists() {
        assert!(Instant::now() < deadline, "{file:?} outlived the session");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Claude Code's own part of a launch, held for the rest of the test run.
fn claude_start(own: ClaudeCodeStart) -> &'static Start {
    Box::leak(Box::new(Start::new(own)))
}

#[test]
fn starts_and_resumes_without_agent_settings_use_the_saved_list_preference() {
    for resume in [false, true] {
        let h = start_with("saved-list-tools", &format!("{READY}\ndrain"), |launch| {
            launch.home = Some(launch.project);
            launch.resume = resume;
            let file = crate::settings::settings_path(launch.project);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, r#"{"stepTools":false}"#).unwrap();
        });
        h.until_type("ready");
        let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
        assert!(!env.contains("CLAUDE_CODE_ENABLE_TODO_TOOLS="));
        h.stop();
    }
}

#[test]
fn the_list_tools_can_be_left_to_the_harness() {
    let h = start_with("list-tools", &format!("{READY}\ndrain"), |launch| {
        launch.agent = Box::leak(Box::new(AgentValues::from([(
            "stepTools".into(),
            "off".into(),
        )])));
    });
    h.until_type("ready");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    assert!(!env
        .lines()
        .any(|line| line.starts_with("CLAUDE_CODE_ENABLE_TODO_TOOLS=")));
    h.stop();
}

#[test]
fn a_session_given_a_context_to_compact_at_passes_it_to_the_agent() {
    let h = start_with("compact-at", &format!("{READY}\ndrain"), |launch| {
        launch.start = claude_start(ClaudeCodeStart {
            compact_at: Some(150_000),
            ..Default::default()
        });
        launch.tool_server = Some(Box::leak(
            PathBuf::from("/opt/workbench/chord-remote").into_boxed_path(),
        ));
    });
    h.until_type("ready");
    let args = arguments(&h);
    let at = args
        .iter()
        .position(|arg| arg == "--autocompact")
        .unwrap_or_else(|| panic!("--autocompact in {args:?}"));
    assert_eq!(args[at + 1], "150000");
    assert_eq!(args[args.len() - 2], "--mcp-config");
    h.stop();

    let h = start_with("no-compact-at", &format!("{READY}\ndrain"), |_| {});
    h.until_type("ready");
    let args = arguments(&h);
    assert!(!args.contains(&"--autocompact".to_string()), "{args:?}");
    h.stop();
}

#[test]
fn a_session_is_given_the_variables_that_spend_fewer_tokens() {
    let h = start_with("spending", &format!("{READY}\ndrain"), |launch| {
        launch.start = claude_start(ClaudeCodeStart {
            spending: vec![("ENABLE_TOOL_SEARCH".to_string(), "true".to_string())],
            ..Default::default()
        });
    });
    h.until_type("ready");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    assert!(env.lines().any(|l| l == "ENABLE_TOOL_SEARCH=true"), "{env}");
    h.stop();

    let h = start_with("no-spending", &format!("{READY}\ndrain"), |_| {});
    h.until_type("ready");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    assert!(!env.contains("ENABLE_TOOL_SEARCH="), "{env}");
    h.stop();
}

#[test]
fn a_session_under_no_workflow_keeps_its_own_tools_and_is_told_nothing() {
    // A fresh session has no record to let go of, whatever it is told.
    let h = start_with("no-workflow", &format!("{READY}\ndrain"), |launch| {
        launch.start = claude_start(ClaudeCodeStart {
            afresh: true,
            ..Default::default()
        });
    });
    h.until_type("ready");
    let args = arguments(&h);
    for flag in [
        "--disallowedTools",
        "--append-system-prompt-file",
        "--system-prompt-snapshot",
    ] {
        assert!(!args.contains(&flag.to_string()), "{flag} in {args:?}");
    }
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    assert!(!env.lines().any(|l| l.starts_with("CHORD_ROLE=")), "{env}");
    h.stop();

    // Resumed without the workflow it was given, it lets go of the record
    // and is given nothing in its place.
    let h = start_with("left-workflow", &format!("{READY}\ndrain"), |launch| {
        launch.resume = true;
        launch.start = claude_start(ClaudeCodeStart {
            afresh: true,
            ..Default::default()
        });
    });
    h.until_type("ready");
    let args = arguments(&h);
    let at = args
        .iter()
        .position(|arg| arg == "--system-prompt-snapshot")
        .unwrap();
    assert_eq!(args[at + 1], "off");
    assert!(!args.contains(&"--append-system-prompt-file".to_string()));
    assert!(!args.contains(&"--disallowedTools".to_string()));
    h.stop();
}

#[test]
fn a_tool_call_finishes_with_its_file_change() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"/p/notes.txt","content":"one\n"}}]},"parent_tool_use_id":null}"#,
        r#"say {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"File created"}]},"parent_tool_use_id":null,"tool_use_result":{"type":"create","filePath":"/p/notes.txt","content":"one\n","structuredPatch":[],"originalFile":null}}"#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("tool", &scenario);
    h.until_type("ready");
    h.send("write notes");
    let events = h.until_type("turnEnded");
    let started = events.iter().find(|e| e["type"] == "toolStarted").unwrap();
    assert_eq!(started["name"], "Write");
    assert_eq!(started["kind"], "edit");
    let input = events.iter().find(|e| e["type"] == "toolInput").unwrap();
    assert_eq!(input["input"]["file_path"], "/p/notes.txt");
    let finished = events.iter().find(|e| e["type"] == "toolFinished").unwrap();
    assert_eq!(finished["call"], "t1");
    assert_eq!(finished["output"], "File created");
    assert_eq!(finished["changes"][0]["kind"], "create");
    assert_eq!(finished["changes"][0]["path"], "/p/notes.txt");
    assert_eq!(finished["changes"][0]["content"], "one\n");
    h.stop();
}

#[test]
fn each_answer_to_a_permission_reaches_the_agent() {
    let ask = |id: &str| {
        format!(
            r#"say {{"type":"control_request","request_id":"{id}","request":{{"subtype":"can_use_tool","tool_name":"Bash","input":{{"command":"head -c 15000 /dev/urandom | base64 | fold -w 100"}},"tool_use_id":"call-{id}","permission_suggestions":[{{"type":"addRules","rules":[{{"toolName":"Bash","ruleContent":"head -c 15000 /dev/urandom | base64 | fold -w 100"}}],"behavior":"allow","destination":"localSettings"}},{{"type":"addRules","rules":[{{"toolName":"Read","ruleContent":"//dev/**"}}],"behavior":"allow","destination":"session"}}]}}}}"#
        )
    };
    let mut scenario = vec![
        READY.to_string(),
        r#"expect "type":"user""#.into(),
        TAKE.into(),
        INIT.into(),
    ];
    for id in ["p1", "p2", "p3", "p4"] {
        scenario.push(ask(id));
        scenario.push(format!(r#"expect "request_id":"{id}""#));
    }
    scenario.push(DONE.into());
    scenario.push("drain".into());
    let h = start("permission", &scenario.join("\n"));
    h.until_type("ready");
    h.send("run the command four times");
    let answers = [
        ("p1", Choice::Allow, None),
        ("p2", Choice::AllowSession, None),
        ("p3", Choice::AllowAlways, None),
        ("p4", Choice::Deny, Some("not that one")),
    ];
    for (request, choice, message) in answers {
        let asked = h.until(|e| e["type"] == "permissionAsked" && e["request"] == request);
        let asked = asked.last().unwrap();
        assert_eq!(asked["tool"], "Bash");
        assert_eq!(asked["call"], format!("call-{request}"));
        assert_eq!(
            asked["choices"][1],
            json!({
                "choice": "allowSession",
                "remembers": "Bash(head -c 15000 /dev/urandom | base64 | fold -w 100), Read(//dev/**) for the rest of this session",
                "message": false,
            })
        );
        assert_eq!(asked["choices"][2]["remembers"], "Bash(head -c 15000 /dev/urandom | base64 | fold -w 100) in this project's uncommitted local settings; Read(//dev/**) for the rest of this session");
        h.until_state("asking");
        answer(&h.sessions, &h.id, request, choice, message).unwrap();
        h.until_state("working");
    }
    let events = h.until_type("turnEnded");
    assert_eq!(
        states(&events),
        [
            "idle", "working", "asking", "working", "asking", "working", "asking", "working",
            "asking", "working"
        ]
    );

    let answered: HashMap<String, Value> = h
        .stdin()
        .into_iter()
        .filter(|line| line["type"] == "control_response")
        .map(|line| {
            let id = line["response"]["request_id"].as_str().unwrap().to_string();
            (id, line["response"]["response"].clone())
        })
        .collect();
    assert_eq!(answered["p1"]["behavior"], "allow");
    assert_eq!(
        answered["p1"]["updatedInput"]["command"],
        "head -c 15000 /dev/urandom | base64 | fold -w 100"
    );
    assert!(answered["p1"].get("updatedPermissions").is_none());
    assert_eq!(
        answered["p2"]["updatedPermissions"][0]["destination"],
        "session"
    );
    assert_eq!(
        answered["p3"]["updatedPermissions"][0]["destination"],
        "localSettings"
    );
    for id in ["p2", "p3"] {
        assert_eq!(
            answered[id]["updatedPermissions"],
            json!([
                {"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"head -c 15000 /dev/urandom | base64 | fold -w 100"}],"behavior":"allow","destination": if id == "p2" { "session" } else { "localSettings" }},
                {"type":"addRules","rules":[{"toolName":"Read","ruleContent":"//dev/**"}],"behavior":"allow","destination":"session"}
            ])
        );
    }
    assert_eq!(answered["p4"]["behavior"], "deny");
    assert_eq!(answered["p4"]["message"], "not that one");

    // Every window hears what each request was answered with.
    let told: Vec<Value> = events
        .iter()
        .filter(|e| e["type"] == "answered")
        .map(|e| json!([e["request"], e["choice"], e["message"]]))
        .collect();
    assert_eq!(
        told,
        [
            json!(["p1", "allow", null]),
            json!(["p2", "allowSession", null]),
            json!(["p3", "allowAlways", null]),
            json!(["p4", "deny", "not that one"]),
        ]
    );

    assert!(
        answer(&h.sessions, &h.id, "p1", Choice::Allow, None).is_err(),
        "a request is answered once"
    );
    h.stop();
}

#[test]
fn a_question_is_answered_with_a_reply_of_its_own() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]}}}"#,
        r#"expect "request_id":"q1""#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("question", &scenario);
    h.until_type("ready");
    h.send("ask me");
    let asked = h.until_type("questionAsked");
    let asked = asked.last().unwrap();
    assert_eq!(asked["questions"][0]["options"][1]["label"], "Blue");
    assert_eq!(h.until_state("asking"), ["idle", "working", "asking"]);
    assert!(answer(&h.sessions, &h.id, "q1", Choice::Allow, None).is_err());
    reply(&h.sessions, &h.id, "q1", Some(&[vec!["Green".into()]])).unwrap();
    let events = h.until_type("turnEnded");
    let answered = events.iter().find(|e| e["type"] == "answered").unwrap();
    assert_eq!(answered["request"], "q1");
    assert_eq!(answered["choice"], "allow");
    assert_eq!(answered["answers"], json!([["Green"]]));
    let replied = h
        .stdin()
        .into_iter()
        .find(|line| line["response"]["request_id"] == "q1")
        .unwrap();
    assert_eq!(
        replied["response"]["response"]["updatedInput"]["answers"]["Which colour?"],
        "Green"
    );
    assert_eq!(
        h.until_state("idle"),
        ["idle", "working", "asking", "working", "idle"]
    );
    h.stop();
}

#[test]
fn a_message_sent_while_a_question_is_open_is_its_reply() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        r#"say {"type":"system","subtype":"init","model":"claude-haiku","permissionMode":"default","session_id":"s","capabilities":["ask_user_question_unanswered_v1"]}"#,
        r#"say {"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]}}}"#,
        r#"expect "type":"user""#,
        TAKE,
        r#"expect "request_id":"q1""#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("question-in-chat", &scenario);
    h.until_type("ready");
    h.send("ask me");
    h.until_type("questionAsked");
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        &["q1".to_string()],
        &message,
        "Green, and make it bold",
        &[],
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["request"], "q1");
    assert_eq!(answered[0]["choice"], "allow");
    assert_eq!(answered[0]["answers"], Value::Null);
    assert_eq!(answered[0]["inChat"], message.as_str());
    let stdin = h.stdin();
    let said: Vec<usize> = stdin
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            line["message"]["content"]
                .to_string()
                .contains("make it bold")
        })
        .map(|(at, _)| at)
        .collect();
    assert_eq!(said.len(), 1, "the message goes once");
    let settled = stdin
        .iter()
        .position(|line| line["response"]["request_id"] == "q1")
        .unwrap();
    assert!(
        said[0] < settled,
        "the message goes before the question is settled"
    );
    let updated = &stdin[settled]["response"]["response"]["updatedInput"];
    assert_eq!(updated["answers"], json!({}));
    assert_eq!(
        updated["annotations"]["Which colour?"]["unanswered"],
        "replied_in_chat"
    );
    assert!(
        reply(&h.sessions, &h.id, "q1", None).is_err(),
        "the question is settled"
    );
    h.stop();
}

#[test]
fn a_message_sent_while_two_questions_are_open_settles_both() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]}}}"#,
        r#"say {"type":"control_request","request_id":"q2","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t2","input":{"questions":[{"question":"Which size?","header":"Size","options":[{"label":"S"},{"label":"M"}],"multiSelect":false}]}}}"#,
        r#"expect "type":"user""#,
        TAKE,
        r#"expect "request_id":"q1""#,
        r#"expect "request_id":"q2""#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("questions-in-chat", &scenario);
    h.until_type("ready");
    h.send("ask me");
    h.until(|event| event["type"] == "questionAsked" && event["request"] == "q2");
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        &["q1".to_string(), "q2".to_string()],
        &message,
        "Green, size M",
        &[],
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(
        answered
            .iter()
            .map(|e| (
                e["request"].as_str().unwrap(),
                e["inChat"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        vec![("q1", message.as_str()), ("q2", message.as_str())]
    );
    let stdin = h.stdin();
    let said: Vec<usize> = stdin
        .iter()
        .enumerate()
        .filter(|(_, line)| line["message"]["content"].to_string().contains("size M"))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(said.len(), 1, "the message goes once");
    let settled = |request: &str| {
        stdin
            .iter()
            .position(|line| line["response"]["request_id"] == request)
            .unwrap()
    };
    assert!(said[0] < settled("q1") && settled("q1") < settled("q2"));
    h.stop();
}

#[test]
fn a_message_sent_once_a_question_is_settled_goes_as_any_other() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]}}}"#,
        r#"expect "request_id":"q1""#,
        r#"expect "type":"user""#,
        TAKE,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("question-settled", &scenario);
    h.until_type("ready");
    h.send("ask me");
    h.until_type("questionAsked");
    reply(&h.sessions, &h.id, "q1", Some(&[vec!["Red".into()]])).unwrap();
    let message = uuid::Uuid::new_v4().to_string();
    reply_in_chat(
        &h.sessions,
        &h.id,
        &["q1".to_string()],
        &message,
        "and bold",
        &[],
    )
    .unwrap();
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1);
    assert!(answered[0].get("inChat").is_none());
    let settled = h
        .stdin()
        .into_iter()
        .filter(|line| line["response"]["request_id"] == "q1")
        .count();
    assert_eq!(settled, 1);
    h.stop();
}

#[test]
fn an_interrupt_withdraws_what_was_asked_and_ends_the_turn() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"sleep 100"}}}"#,
        r#"expect "subtype":"interrupt""#,
        r#"say {"type":"control_cancel_request","request_id":"p1"}"#,
        r#"reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"still_queued":[]}}}"#,
        r#"say {"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]},"parent_tool_use_id":null}"#,
        r#"say {"type":"result","subtype":"error_during_execution","is_error":true,"result":""}"#,
        "drain",
    ]
    .join("\n");
    let h = start("interrupt", &scenario);
    h.until_type("ready");
    h.send("run something slow");
    h.until_type("permissionAsked");
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("turnEnded");
    let withdrawn = events.iter().find(|e| e["type"] == "withdrawn").unwrap();
    assert_eq!(withdrawn["request"], "p1");
    assert_eq!(events.last().unwrap()["outcome"], "interrupted");
    assert_eq!(events.last().unwrap()["error"], Value::Null);
    assert_eq!(
        h.until_state("idle"),
        ["idle", "working", "asking", "working", "idle"]
    );
    h.stop();
}

#[test]
fn the_model_the_mode_and_the_effort_change_on_request() {
    let scenario = [
        READY,
        r#"expect "subtype":"set_model""#,
        r#"reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"model":"claude-sonnet"}}}"#,
        r#"expect "subtype":"set_model""#,
        r#"reply {"type":"control_response","response":{"subtype":"error","request_id":"@ID@","error":"Model 'no-such' not found"}}"#,
        r#"expect "subtype":"set_permission_mode""#,
        r#"reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"mode":"acceptEdits"}}}"#,
        r#"expect "effortLevel":"low""#,
        r#"reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@"}}"#,
        "drain",
    ]
    .join("\n");
    let h = start("model", &scenario);
    h.until_type("ready");
    let settings = configure(
        &h.sessions,
        &h.id,
        Some("sonnet"),
        None,
        None,
        None,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(settings.model.as_deref(), Some("claude-sonnet"));
    assert_eq!(
        configure(
            &h.sessions,
            &h.id,
            Some("no-such"),
            None,
            None,
            None,
            &Default::default()
        )
        .unwrap_err(),
        "Model 'no-such' not found"
    );
    let settings = configure(
        &h.sessions,
        &h.id,
        None,
        Some("acceptEdits"),
        Some("low"),
        None,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        settings,
        Settings {
            policy: None,
            model: Some("claude-sonnet".into()),
            mode: Some("acceptEdits".into()),
            effort: Some("low".into()),
            reads_only: false,
            agent: Default::default(),
        }
    );
    let configured: Vec<Value> = h
        .events()
        .into_iter()
        .filter(|e| e["type"] == "configured")
        .collect();
    assert_eq!(configured.len(), 3, "{configured:?}");
    assert_eq!(configured[0]["model"], "claude-sonnet");
    assert_eq!(configured[0]["efforts"], json!(["low", "high"]));
    assert_eq!(configured[1]["mode"], "acceptEdits");
    assert_eq!(configured[2]["effort"], "low");

    // Reading only is the core's own: settled here, told once.
    let settings = configure(
        &h.sessions,
        &h.id,
        None,
        None,
        None,
        Some(true),
        &Default::default(),
    )
    .unwrap();
    assert!(settings.reads_only);
    let told: Vec<Value> = h
        .events()
        .into_iter()
        .filter(|e| e["type"] == "readsOnly")
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["on"], true);
    h.stop();
}

#[test]
fn a_subagent_s_messages_and_the_turn_the_agent_starts_after_it() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"agent-call","name":"Agent","input":{"prompt":"find it"}}]},"parent_tool_use_id":null}"#,
        r#"say {"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"agent-call","description":"find it","task_type":"local_agent","is_backgrounded":true,"prompt":"find it"}"#,
        r#"say {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"agent-call","content":"launched"}]},"parent_tool_use_id":null,"tool_use_result":{"isAsync":true,"status":"async_launched","agentId":"a1"}}"#,
        DONE,
        r#"say {"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"grep-call","name":"Grep","input":{"pattern":"x"}}]},"parent_tool_use_id":"agent-call"}"#,
        r#"say {"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"grep-call","content":"a.rs"}]},"parent_tool_use_id":"agent-call"}"#,
        r#"say {"type":"assistant","message":{"id":"m3","content":[{"type":"text","text":"found it in a.rs"}]},"parent_tool_use_id":"agent-call"}"#,
        r#"say {"type":"system","subtype":"task_progress","task_id":"a1","last_tool_name":"Grep"}"#,
        r#"say {"type":"system","subtype":"task_notification","task_id":"a1","status":"completed","summary":"found it"}"#,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m4","content":[{"type":"text","text":"The subagent found it."}]},"parent_tool_use_id":null}"#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("subagent", &scenario);
    h.until_type("ready");
    let message = h.send("find it with a helper");
    let events = h.until(|e| e["type"] == "text" && e["text"] == "The subagent found it.");

    let turns: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "turnStarted")
        .collect();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0]["messages"], json!([message]));
    assert_eq!(
        turns[1]["messages"],
        json!([]),
        "the agent began the second"
    );

    let of_subagent: Vec<&Value> = events
        .iter()
        .filter(|e| e["parent"] == "agent-call")
        .collect();
    assert_eq!(
        of_subagent
            .iter()
            .map(|e| e["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["toolStarted", "toolInput", "toolFinished", "text"]
    );
    let progress = events.iter().find(|e| e["type"] == "taskProgress").unwrap();
    assert_eq!(progress["call"], "agent-call");
    let finished = events.iter().find(|e| e["type"] == "taskFinished").unwrap();
    assert_eq!(finished["summary"], "found it");

    // Working from the message to the end of the agent's own turn, with no
    // idle while the subagent ran after the first turn ended.
    assert_eq!(h.until_state("idle"), ["idle", "working", "idle"]);
    h.stop();
}

#[test]
fn a_message_sent_during_a_turn_is_queued_and_gets_its_own_turn() {
    let scenario = [
        READY,
        r#"expect "first""#,
        TAKE,
        INIT,
        r#"expect "second""#,
        DONE,
        TAKE,
        INIT,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("queued", &scenario);
    h.until_type("ready");
    let first = h.send("first");
    h.until_type("turnStarted");
    let second = h.send("second");
    let queued = h.until(|e| e["type"] == "message" && e["state"] == "queued");
    assert_eq!(queued.last().unwrap()["message"], second.as_str());
    assert_eq!(queued.last().unwrap()["text"], "second");
    h.until_type("turnEnded");
    h.until_type("turnEnded");
    let started: Vec<Value> = h
        .events()
        .into_iter()
        .filter(|e| e["type"] == "turnStarted")
        .map(|e| e["messages"].clone())
        .collect();
    assert_eq!(started, [json!([first]), json!([second])]);
    h.stop();
}

#[test]
fn unknown_lines_are_skipped_and_unhandled_requests_refused() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        "say this is not json",
        r#"say {"type":"from_a_later_version","with":{"fields":[1,2]}}"#,
        r#"say {"type":"system","subtype":"something_new","x":1}"#,
        r#"say {"type":"assistant","message":"not an object"}"#,
        r#"say {"type":"control_request","request_id":"h1","request":{"subtype":"hook_callback","callback_id":"x"}}"#,
        r#"expect "request_id":"h1""#,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"still here","citations":[]}],"some_new_field":true},"parent_tool_use_id":null,"another":1}"#,
        DONE,
        "drain",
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
    let refused = h
        .stdin()
        .into_iter()
        .find(|line| line["response"]["request_id"] == "h1")
        .unwrap();
    assert_eq!(refused["response"]["subtype"], "error");
    h.stop();
}

#[test]
fn the_account_s_limits_are_read_when_ready_and_move_with_its_responses() {
    let scenario = [
        READY,
        r#"expect "subtype":"get_usage""#,
        r#"reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"subscription_type":"max","rate_limits_available":true,"rate_limits":{"seven_day_opus":null,"limits":[{"kind":"session","group":"session","percent":20,"severity":"normal","resets_at":"2030-01-01T05:00:00+00:00","scope":null,"is_active":false},{"kind":"weekly_all","group":"weekly","percent":40,"severity":"normal","resets_at":"2030-01-05T00:00:00+00:00","scope":null,"is_active":true}]}}}}"#,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","rateLimitType":"five_hour","utilization":0.5,"resetsAt":1893474000},"uuid":"r1","session_id":"s"}"#,
        DONE,
        // A turn that ends soon after the read asks for none of its own.
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("limits", &scenario);
    let read = h.until_type("limits");
    let read = read.last().unwrap();
    assert_eq!(read["agent"], "claude-code");
    assert_eq!(read["plan"], "max");
    assert_eq!(
        read["windows"],
        json!([
            {"kind": "session", "model": null, "percent": 20.0, "resetsAt": 1_893_474_000_u64,
             "severity": "normal"},
            {"kind": "weekly", "model": null, "percent": 40.0, "resetsAt": 1_893_801_600_u64,
             "severity": "normal"}
        ])
    );
    let taken_at = read["takenAt"].as_u64().unwrap();
    assert!(taken_at.abs_diff(now_seconds()) < 60);
    assert_eq!(read["readAt"], taken_at, "a read gives every figure");
    // A window that comes late has them too, as the event told them.
    let late = serde_json::to_value(snapshot(&h.sessions, &h.id).unwrap()).unwrap();
    let mut told = read.clone();
    told.as_object_mut().unwrap().remove("id");
    assert_eq!(late["limits"], told);

    h.send("how much is left");
    let events = h.until_type("turnEnded");
    let moved = events.iter().rfind(|e| e["type"] == "limits").unwrap();
    assert_eq!(moved["windows"][0]["percent"], 50.0);
    assert_eq!(moved["windows"][0]["severity"], "warning");
    assert_eq!(moved["windows"][1]["percent"], 40.0, "the week as read");
    assert_eq!(moved["plan"], "max");
    assert_eq!(moved["readAt"], taken_at, "the read is as old as it was");

    h.send("and now");
    h.until_type("turnEnded");
    let late = serde_json::to_value(snapshot(&h.sessions, &h.id).unwrap()).unwrap();
    assert_eq!(late["limits"]["windows"][0]["percent"], 50.0);
    let reads = h
        .stdin()
        .into_iter()
        .filter(|line| line["request"]["subtype"] == "get_usage")
        .inspect(|line| assert_eq!(line["request"]["skip_behaviors"], true))
        .count();
    assert_eq!(reads, 1, "read when ready, and not again so soon");
    h.stop();
}

#[test]
fn a_read_of_the_limits_that_fails_says_nothing_and_the_session_goes_on() {
    let scenario = [
        READY,
        r#"expect "subtype":"get_usage""#,
        r#"reply {"type":"control_response","response":{"subtype":"error","request_id":"@ID@","error":"get_usage is not supported in this context"}}"#,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m2","content":[{"type":"text","text":"still here"}]},"parent_tool_use_id":null}"#,
        DONE,
        "drain",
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
fn a_process_that_dies_mid_turn_fails_the_turn_and_says_so() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"half"}},"parent_tool_use_id":null}"#,
        "die",
    ]
    .join("\n");
    let h = start("dies", &scenario);
    h.until_type("ready");
    h.send("go");
    let events = h.until_type("ended");
    let tail = &kinds(&events)[kinds(&events).len() - 3..];
    assert_eq!(tail, ["turnEnded", "error", "ended"]);
    let n = events.len();
    assert_eq!(events[n - 3]["outcome"], "failed");
    assert_eq!(events[n - 2]["kind"], "process");
    assert_eq!(events[n - 1]["clean"], false);
    assert!(!h.sessions.holds(&h.id));
    assert!(send(
        &h.sessions,
        &h.id,
        &uuid::Uuid::new_v4().to_string(),
        "anyone?",
        &[]
    )
    .is_err());
}

#[test]
fn a_session_that_will_not_end_is_killed_without_an_error() {
    let h = start_keeping("stubborn", &format!("{READY}\nsleep 60"), short_graces());
    h.until_type("ready");
    let started = Instant::now();
    let end = h.stop();
    assert!(started.elapsed() < Duration::from_secs(50));
    assert_eq!(end["clean"], false);
    assert!(!kinds(&h.events()).contains(&"error".to_string()));
}

#[test]
fn stopping_twice_or_before_ready_ends_the_session_once() {
    let h = start("early-stop", "sleep 60");
    stop(&h.sessions, &h.id).unwrap();
    stop(&h.sessions, &h.id).unwrap();
    let events = h.until_type("ended");
    assert_eq!(kinds(&events), ["ended"], "no ready and no error");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        kinds(&h.events())
            .iter()
            .filter(|kind| *kind == "ended")
            .count(),
        1
    );
    assert!(stop(&h.sessions, &h.id).is_err(), "gone");
}

#[test]
fn stopping_with_a_permission_asked_withdraws_it_and_a_late_answer_fails() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}"#,
        "drain",
    ]
    .join("\n");
    let h = start("stop-asking", &scenario);
    h.until_type("ready");
    h.send("go");
    h.until_type("permissionAsked");
    stop(&h.sessions, &h.id).unwrap();
    stop(&h.sessions, &h.id).unwrap();
    let late = answer(&h.sessions, &h.id, "p1", Choice::Allow, None);
    let events = h.until_type("ended");
    let tail: Vec<String> = kinds(&events).into_iter().rev().take(3).rev().collect();
    assert_eq!(tail, ["turnEnded", "withdrawn", "ended"]);
    assert_eq!(events.last().unwrap()["clean"], true);
    let answered = events.iter().filter(|e| e["type"] == "answered").count();
    assert_eq!(
        (late.is_err(), answered),
        (true, 0),
        "an answer after the stop does not reach the agent: {late:?}"
    );
}

#[test]
fn an_agent_that_never_says_it_is_ready_is_ended_with_one_error() {
    let h = start_keeping(
        "never-ready",
        "sleep 60",
        Deadlines {
            ready: Duration::from_secs(1),
            ..Deadlines::default()
        },
    );
    let events = h.until_type("ended");
    assert_eq!(kinds(&events), ["error", "ended"]);
    assert_eq!(events[0]["kind"], "protocol");
    assert!(events[0]["message"]
        .as_str()
        .unwrap()
        .contains("ready in time"));
}

#[test]
fn an_agent_that_stops_reading_is_ended_and_nothing_is_written_late() {
    let h = start_keeping(
        "deaf",
        &format!("{READY}\nsleep 60"),
        Deadlines {
            write: Duration::from_secs(1),
            ..short_graces()
        },
    );
    h.until_type("ready");
    // More than any pipe holds, so the line waits on an agent that does
    // not read.
    let text = "x".repeat(4 * 1024 * 1024);
    let message = uuid::Uuid::new_v4().to_string();
    let error = send(&h.sessions, &h.id, &message, &text, &[]).unwrap_err();
    assert!(error.contains("stopped reading"), "{error}");
    let events = h.until_type("ended");
    let errors: Vec<&Value> = events.iter().filter(|e| e["type"] == "error").collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0]["kind"], "process");
    assert!(events.iter().any(|e| e["type"] == "message"
        && e["message"] == message.as_str()
        && e["state"] == "dropped"));
}

#[test]
fn a_line_too_long_is_skipped_and_the_session_goes_on() {
    let scenario = [
        READY.to_string(),
        r#"expect "type":"user""#.into(),
        TAKE.into(),
        format!("big {}", LINE_KEEP + 10),
        INIT.into(),
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"toolu_1","name":"Read","input":{}}]},"parent_tool_use_id":null}"#.into(),
        format!("bigresult toolu_1 {}", LINE_KEEP + 10),
        r#"say {"type":"system","subtype":"status","status":"requesting"}"#.into(),
        DONE.into(),
        "drain".into(),
    ]
    .join("\n");
    let h = start("long-line", &scenario);
    h.until_type("ready");
    h.send("go");
    let events = h.until_type("turnEnded");
    let error = events.iter().find(|e| e["type"] == "error").unwrap();
    assert_eq!(error["kind"], "protocol");
    assert_eq!(events.last().unwrap()["outcome"], "done");
    // The call whose result was too long finishes as cut short when its
    // result goes by, not when the turn ends.
    let finished: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "toolFinished")
        .collect();
    assert_eq!(finished.len(), 1, "{events:#?}");
    assert_eq!(finished[0]["call"], "toolu_1");
    assert_eq!(finished[0]["truncated"], true);
    assert_eq!(finished[0]["error"], true);
    h.stop();
}

#[test]
fn dying_with_a_permission_asked_withdraws_it_and_says_what_stderr_said() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}"#,
        "err something broke inside",
        "exit 3",
    ]
    .join("\n");
    let h = start("dies-asking", &scenario);
    h.until_type("ready");
    h.send("go");
    let events = h.until_type("ended");
    let tail: Vec<String> = kinds(&events).into_iter().rev().take(4).rev().collect();
    assert_eq!(tail, ["turnEnded", "withdrawn", "error", "ended"]);
    let n = events.len();
    assert!(events[n - 2]["message"]
        .as_str()
        .unwrap()
        .contains("code 3: something broke inside"));
    assert_eq!(events[n - 1]["code"], 3);
}

#[test]
fn a_turn_the_agent_starts_by_itself_names_no_message() {
    // As after a background shell finishes while the session is idle.
    let scenario = [READY, INIT, DONE, "drain"].join("\n");
    let h = start("own-turn", &scenario);
    let events = h.until_type("turnEnded");
    let started = events.iter().find(|e| e["type"] == "turnStarted").unwrap();
    assert_eq!(started["messages"], json!([]));
    assert_eq!(h.until_state("idle"), ["idle", "working", "idle"]);
    h.stop();
}

/// The pid of what the stand-in left running, once it has.
fn spawned(h: &Harness) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(pid) = std::fs::read_to_string(h.dir.join("child")) {
            if !pid.trim().is_empty() {
                return pid.trim().to_string();
            }
        }
        assert!(Instant::now() < deadline, "the stand-in never spawned");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .status()
        .is_ok_and(|status| status.success())
}

#[test]
fn what_the_agent_left_running_goes_with_it() {
    for (name, step) in [("group", "spawn"), ("group-deaf", "deaf")] {
        let h = start_keeping(name, &format!("{READY}\n{step}\ndrain"), short_graces());
        h.until_type("ready");
        let child = spawned(&h);
        assert!(alive(&child));
        assert_eq!(h.stop()["clean"], true);
        // One that ignores being asked to end is killed a little later.
        let deadline = Instant::now() + Duration::from_secs(60);
        while alive(&child) {
            assert!(
                Instant::now() < deadline,
                "{step}: {child} outlived the session"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn an_agent_that_has_ended_names_no_session_before_it_is_reaped() {
    // What it left running keeps the session in the table a little after
    // the agent ends: the group's grace and the drain.
    let h = start_keeping(
        "reaped",
        &format!("{READY}\ndeaf\nsleep 0.3\nexit 0"),
        short_graces(),
    );
    h.until_type("ready");
    let agent = h.sessions.agent_pid(&h.id).unwrap();
    // Once the agent is reaped its pid could be given to another process:
    // by then the session no longer names it.
    let until = Instant::now() + Duration::from_secs(10);
    while crate::secret_channel::ended(agent, false).is_ok() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        crate::secret_channel::ended(agent, false).is_err(),
        "reaped"
    );
    assert!(h.sessions.holds(&h.id), "still in the table");
    assert_eq!(h.sessions.agent_pid(&h.id), None);
    h.until_type("ended");
}

#[test]
fn a_session_that_lingers_is_asked_to_end_before_it_is_killed() {
    // The agent ends what it left running in the background when it is
    // asked to end; killed outright, it cannot.
    let h = start_keeping("linger", &format!("arm\n{READY}\nlinger"), short_graces());
    h.until_type("ready");
    assert!(h.dir.join("armed").exists());
    let end = h.stop();
    assert!(h.dir.join("termed").exists(), "asked to end first");
    assert_eq!(end["clean"], true);
    assert!(!kinds(&h.events()).contains(&"error".to_string()));
}

#[test]
fn checked_stop_counts_local_runs_and_names_the_requesting_computer() {
    crate::scratch::isolate();
    let home = Scratch::new("checked-stop");
    let recorder = Arc::new(Recorder::default());
    let core = crate::Core::at_home_with_registry(
        recorder.clone(),
        Some(home.to_path_buf()),
        crate::adapter::test_registry().clone(),
    );
    let checked = |params| {
        crate::protocol::dispatch_by(
            &core,
            "sessions_stop_checked",
            params,
            Some(computer("studio")),
            |_| Box::new(|_| true),
        )
        .unwrap()
    };
    let empty = checked(Value::Null);
    let agent = start_in(
        "checked",
        &format!("{READY}\ndrain"),
        core.integrated_sessions(),
        |_| {},
    );
    agent.until_type("ready");
    let first = checked(empty);
    assert_eq!(first["integrated"], serde_json::json!([agent.id]));
    let shell = core.shell(&home, 80, 24, |_| Box::new(|_| true)).unwrap();
    let both = checked(first);
    assert_eq!(both["terminals"], serde_json::json!([shell]));
    assert_eq!(both["integrated"], serde_json::json!([agent.id]));
    let mut replaced = both.clone();
    replaced["terminals"][0] = Value::from("earlier");
    assert_eq!(checked(replaced), both);
    let mut restarted = both.clone();
    restarted["run"] = Value::from("another process");
    assert_eq!(checked(restarted), both);
    assert_eq!(checked(both), Value::Null);
    assert_eq!(
        agent.until_type("ended").pop().unwrap()["by"]["label"],
        "studio"
    );
    let events = Waits::default().until(
        || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == crate::pty::SESSION_ENDED)
                .map(|(_, payload)| payload.clone())
                .collect()
        },
        |event| event["id"] == shell,
    );
    assert_eq!(events.last().unwrap()["by"]["label"], "studio");
    assert_eq!(events.last().unwrap()["stopped"], true);
    assert!(core.sessions.ids().is_empty());
}

#[test]
fn checked_quit_only_stops_selected_runs_started_by_this_client() {
    crate::scratch::isolate();
    let home = Scratch::new("checked-quit");
    let core = crate::Core::at_home_with_registry(
        Arc::new(Recorder::default()),
        Some(home.to_path_buf()),
        crate::adapter::test_registry().clone(),
    );
    let checked = |selection: Value| {
        crate::protocol::dispatch_by(
            &core,
            "sessions_stop_checked",
            serde_json::json!({"leaving": selection}),
            Some(computer("studio")),
            |_| Box::new(|_| true),
        )
        .unwrap()
    };
    let agent = start_in(
        "quit",
        &asks_to_test_first(),
        core.integrated_sessions(),
        |_| {},
    );
    agent.until_type("ready");
    crate::caller::acting(Some(computer("studio")), || {
        core.started("integrated", &agent.id, Value::Null)
    });
    assert_eq!(checked(Value::Null)["integrated"], serde_json::json!([]));
    agent.send("go");
    agent.until_type("permissionAsked");
    let shell = |by| {
        let id = core.shell(&home, 80, 24, |_| Box::new(|_| true)).unwrap();
        crate::caller::acting(by, || core.started("pty", &id, Value::Null));
        id
    };
    let local = shell(None);
    let other = shell(Some(computer("laptop")));
    let ours = shell(Some(computer("studio")));
    let mut preview = checked(Value::Null);
    assert_eq!(preview["integrated"], serde_json::json!([agent.id]));
    assert_eq!(preview["terminals"], serde_json::json!([ours]));
    let later = shell(Some(computer("studio")));
    let mut stale = preview.clone();
    stale["run"] = "previous host".into();
    assert!(checked(stale).is_null());
    assert!(core.sessions.ids().contains(&ours));
    assert!(core.integrated.holds(&agent.id));
    preview["terminals"] = serde_json::json!([ours, local, other]);
    assert!(checked(preview).is_null());
    let events = agent.until_type("ended");
    assert_eq!(events.last().unwrap()["stopped"], true);
    // A forced hangup returns before the terminal's reaper removes it.
    core.sessions.wait_until_gone(&ours);
    let remaining = core.sessions.ids();
    core.pty_end_all(Duration::from_secs(2));
    assert!(!remaining.contains(&ours));
    for id in [local, other, later] {
        assert!(remaining.contains(&id));
    }
}

#[test]
fn stop_all_ends_every_session() {
    let sessions = Arc::new(Sessions::with_deadlines(short_graces()));
    let a = start_in(
        "all-a",
        &format!("{READY}\ndrain"),
        Arc::clone(&sessions),
        |_| {},
    );
    let b = start_in(
        "all-b",
        &format!("{READY}\nsleep 60"),
        Arc::clone(&sessions),
        |_| {},
    );
    a.until_type("ready");
    b.until_type("ready");
    let started = Instant::now();
    stop_all(&sessions);
    assert!(started.elapsed() < Duration::from_secs(50));
    assert!(sessions.ids().is_empty(), "both gone when it returns");
    a.until_type("ended");
    b.until_type("ended");
}

const BACK_TO: &str = "11111111-1111-4111-8111-111111111111";

/// The dry run of putting the files back, and putting them back.
const FILES_BACK: &str = r#"expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"filesChanged":["/w/a.txt","/w/b.txt"],"insertions":1,"deletions":4}}}
expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"skippedLinks":0}}}"#;

/// The files a preview showed, which going back puts back.
fn shown() -> Vec<String> {
    vec!["/w/a.txt".to_string(), "/w/b.txt".to_string()]
}

fn value_after(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.get(at + 1).cloned()
}

fn rewound(events: &[Value]) -> Vec<Value> {
    events
        .iter()
        .filter(|event| event["type"] == "rewound")
        .cloned()
        .collect()
}

#[test]
fn going_back_starts_the_conversation_again_from_the_entry_before_the_message() {
    let h = start("rewind", &format!("{READY}\ndrain"));
    h.transcript(&["entry-before"]);
    h.then(2, &format!("{READY}\ndrain"));
    h.until_type("ready");
    let went = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(Some("entry-before".into())),
        None,
        &|again| h.again(again),
    )
    .unwrap();
    let next = went.id.clone().unwrap();
    assert_ne!(next, h.id);
    assert_eq!(went.session_id.as_deref(), Some(h.session.as_str()));
    assert_eq!((went.fallback, went.error), (None, None));
    assert!(went.files.is_empty());
    // The session it went back from ended cleanly before the answer came.
    let ended = h.events();
    assert_eq!(ended.last().unwrap()["type"], "ended");
    assert_eq!(ended.last().unwrap()["clean"], true);
    assert!(!h.sessions.holds(&h.id));
    // Started again on the same conversation, from the entry, on the
    // settings it ran on.
    let args = h.args(2);
    assert_eq!(value_after(&args, "--resume"), Some(h.session.clone()));
    assert_eq!(
        value_after(&args, "--resume-session-at").as_deref(),
        Some("entry-before")
    );
    assert_eq!(value_after(&args, "--model").as_deref(), Some("haiku"));
    assert_eq!(value_after(&args, "--effort").as_deref(), Some("high"));
    assert_eq!(
        value_after(&args, "--permission-mode").as_deref(),
        Some("default")
    );
    // It says so once it is ready, before the answer, and goes on.
    let events = h.events_of(&next);
    assert_eq!(events[0]["type"], "ready");
    assert_eq!(
        rewound(&events),
        [
            json!({"id": next, "type": "rewound", "message": BACK_TO, "conversation": true, "files": []})
        ]
    );
    rest(&h.sessions, &next).unwrap();
    stop(&h.sessions, &next).unwrap();
}

#[test]
fn the_files_go_back_first_while_the_message_is_still_in_the_conversation() {
    let h = start("rewind-files", &format!("{READY}\n{FILES_BACK}\ndrain"));
    h.transcript(&["entry-before"]);
    h.then(2, &format!("{READY}\ndrain"));
    h.until_type("ready");
    let went = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(Some("entry-before".into())),
        Some(&shown()),
        &|again| h.again(again),
    )
    .unwrap();
    assert_eq!(went.files, ["/w/a.txt", "/w/b.txt"]);
    // Asked of the session being left, a dry run for the list and then the
    // real one, both before it was stopped.
    let asked: Vec<Value> = h
        .stdin()
        .into_iter()
        .filter(|line| line["request"]["subtype"] == "rewind_files")
        .map(|line| line["request"].clone())
        .collect();
    assert_eq!(
        asked,
        [
            json!({"subtype": "rewind_files", "user_message_id": BACK_TO, "dry_run": true}),
            json!({"subtype": "rewind_files", "user_message_id": BACK_TO, "dry_run": false}),
        ]
    );
    let next = went.id.unwrap();
    assert_eq!(
        rewound(&h.events_of(&next))[0]["files"],
        json!(["/w/a.txt", "/w/b.txt"])
    );
    stop(&h.sessions, &next).unwrap();
}

#[test]
fn only_the_files_go_back_in_the_same_session() {
    let h = start(
        "rewind-only-files",
        &format!("{READY}\n{FILES_BACK}\ndrain"),
    );
    h.until_type("ready");
    let refused = rewind(&h.sessions, &h.id, BACK_TO, Back::Files, None, &|again| {
        h.again(again)
    });
    assert!(refused.is_err());
    let went = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Files,
        Some(&shown()),
        &|again| h.again(again),
    )
    .unwrap();
    assert_eq!(went.id.as_deref(), Some(h.id.as_str()));
    assert_eq!(went.session_id.as_deref(), Some(h.session.as_str()));
    assert_eq!(went.files, ["/w/a.txt", "/w/b.txt"]);
    // Told before the answer.
    let told = rewound(&h.events());
    assert_eq!(told[0]["conversation"], false);
    assert!(h.sessions.holds(&h.id));
    assert!(!h.dir.join("args.2").exists(), "nothing started again");
    h.stop();
}

#[test]
fn files_the_agent_cannot_put_back_change_nothing_and_say_why() {
    let h = start(
        "rewind-no-files",
        &format!(
            "{READY}\n{}\ndrain",
            r#"expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":false,"error":"No file checkpoint found for this message."}}}"#
        ),
    );
    h.until_type("ready");
    let error = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(Some("entry-before".into())),
        Some(&shown()),
        &|again| h.again(again),
    )
    .unwrap_err();
    assert_eq!(error, "No file checkpoint found for this message.");
    // Nothing was put back, and the conversation goes on as it was.
    assert_eq!(
        h.stdin()
            .iter()
            .filter(|line| line["request"]["subtype"] == "rewind_files")
            .count(),
        1
    );
    assert!(h.sessions.holds(&h.id));
    assert!(rewound(&h.events()).is_empty());
    h.stop();
}

#[test]
fn a_preview_says_what_putting_the_files_back_would_change() {
    let h = start(
        "rewind-preview",
        &format!(
            "{READY}\n{}\ndrain",
            r#"expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"filesChanged":["/w/a.txt"],"insertions":3,"deletions":1}}}
expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"error","request_id":"@ID@","error":"File rewinding is not enabled."}}"#
        ),
    );
    h.until_type("ready");
    assert_eq!(
        preview(&h.sessions, &h.id, BACK_TO).unwrap(),
        Preview {
            files: vec!["/w/a.txt".into()],
            insertions: 3,
            deletions: 1
        }
    );
    assert_eq!(
        preview(&h.sessions, &h.id, BACK_TO).unwrap_err(),
        "File rewinding is not enabled."
    );
    h.stop();
}

#[test]
fn an_entry_the_agent_cannot_find_starts_the_conversation_again_whole() {
    let h = start("rewind-fallback", &format!("{READY}\ndrain"));
    h.transcript(&["entry-kept"]);
    // The second start refuses the entry and ends; the third is a plain
    // resume.
    h.then(3, &format!("{READY}\ndrain"));
    h.until_type("ready");
    let went = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(Some("entry-gone".into())),
        None,
        &|again| h.again(again),
    )
    .unwrap();
    let fallback = went.fallback.clone().unwrap();
    assert!(
        fallback.contains("No message found with message.uuid of: entry-gone"),
        "{fallback}"
    );
    assert_eq!(went.error, None);
    let next = went.id.unwrap();
    assert_eq!(went.session_id.as_deref(), Some(h.session.as_str()));
    assert_eq!(
        value_after(&h.args(2), "--resume-session-at").as_deref(),
        Some("entry-gone")
    );
    let whole = h.args(3);
    assert_eq!(value_after(&whole, "--resume"), Some(h.session.clone()));
    assert!(!whole.contains(&"--resume-session-at".to_string()));
    // The conversation did not go back, so nothing says it did.
    assert!(rewound(&h.events_of(&next)).is_empty());
    stop(&h.sessions, &next).unwrap();
}

#[test]
fn going_back_before_the_first_message_starts_a_new_conversation() {
    let h = start("rewind-first", &format!("{READY}\ndrain"));
    h.then(2, &format!("{READY}\ndrain"));
    h.until_type("ready");
    let went = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(None),
        None,
        &|again| h.again(again),
    )
    .unwrap();
    let fresh = format!("{}-anew", h.session);
    assert_eq!(went.session_id.as_deref(), Some(fresh.as_str()));
    let args = h.args(2);
    assert_eq!(value_after(&args, "--session-id"), Some(fresh));
    assert!(!args.contains(&"--resume".to_string()));
    stop(&h.sessions, &went.id.unwrap()).unwrap();
}

#[test]
fn a_session_at_work_does_not_go_back_and_is_left_as_it_was() {
    let h = start(
        "rewind-busy",
        &format!("{READY}\nexpect \"type\":\"user\"\n{TAKE}\n{INIT}\ndrain"),
    );
    h.until_type("ready");
    h.send("work on");
    h.until_type("turnStarted");
    for back in [Back::Files, Back::Entry(None)] {
        let error = rewind(
            &h.sessions,
            &h.id,
            BACK_TO,
            back,
            Some(&shown()),
            &|again| h.again(again),
        )
        .unwrap_err();
        assert_eq!(error, "a turn runs");
    }
    assert_eq!(rest(&h.sessions, &h.id).unwrap_err(), "a turn runs");
    assert!(h.sessions.holds(&h.id));
    assert!(!h
        .stdin()
        .iter()
        .any(|line| line["request"]["subtype"] == "rewind_files"));
    h.stop();
}

/// Between the preview and the choice a file can change, the user's own
/// save among them: putting back what the user was not shown is refused,
/// before anything is put back.
#[test]
fn files_that_were_not_shown_are_not_put_back() {
    let h = start(
        "rewind-unshown",
        &format!(
            "{READY}\n{}\ndrain",
            r#"expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"filesChanged":["/w/a.txt"],"insertions":0,"deletions":2}}}
expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"filesChanged":["/w/a.txt","/w/notes.md"],"insertions":0,"deletions":9}}}"#
        ),
    );
    h.transcript(&["entry-before"]);
    h.until_type("ready");
    let shown = preview(&h.sessions, &h.id, BACK_TO).unwrap().files;
    assert_eq!(shown, ["/w/a.txt"]);
    let error = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(Some("entry-before".into())),
        Some(&shown),
        &|again| h.again(again),
    )
    .unwrap_err();
    assert_eq!(error, UNSHOWN);
    // Only the two dry runs went; nothing was put back, nothing restarted.
    let asked: Vec<bool> = h
        .stdin()
        .iter()
        .filter(|line| line["request"]["subtype"] == "rewind_files")
        .map(|line| line["request"]["dry_run"] == true)
        .collect();
    assert_eq!(asked, [true, true]);
    assert!(h.sessions.holds(&h.id));
    assert!(!h.dir.join("args.2").exists());
    rest(&h.sessions, &h.id).unwrap();
    h.stop();
}

/// A message sent while the session goes back, by the window or by the
/// workbench for a session this one started, would go to the process the
/// restart ends: it is refused until the going back is over.
#[test]
fn nothing_is_sent_while_the_session_goes_back() {
    let h = start(
        "rewind-sending",
        &format!(
            "{READY}\n{}\ndrain",
            r#"expect "subtype":"rewind_files"
await go
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"filesChanged":["/w/a.txt"],"insertions":0,"deletions":2}}}
expect "subtype":"rewind_files"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"canRewind":true,"skippedLinks":0}}}"#
        ),
    );
    h.until_type("ready");
    std::thread::scope(|scope| {
        let going = scope.spawn(|| {
            rewind(
                &h.sessions,
                &h.id,
                BACK_TO,
                Back::Files,
                Some(&["/w/a.txt".to_string()]),
                &|_: &Again| -> Result<Started, String> { unreachable!("only the files go back") },
            )
        });
        let deadline = Instant::now() + Duration::from_secs(60);
        while !h
            .stdin()
            .iter()
            .any(|line| line["request"]["subtype"] == "rewind_files")
        {
            assert!(Instant::now() < deadline, "the dry run never went");
            std::thread::sleep(Duration::from_millis(20));
        }
        let message = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            send(&h.sessions, &h.id, &message, "meanwhile", &[]).unwrap_err(),
            GOING_BACK
        );
        assert_eq!(
            control(&h.sessions, &h.id, &Control::Compact { instructions: None }).unwrap_err(),
            GOING_BACK
        );
        std::fs::write(h.dir.join("go"), "").unwrap();
        going.join().unwrap().unwrap();
    });
    // Over once it answered: the session takes messages again.
    assert!(!h.events().iter().any(|event| event["type"] == "message"));
    let message = uuid::Uuid::new_v4().to_string();
    send(&h.sessions, &h.id, &message, "now", &[]).unwrap();
    h.stop();
}

/// A start that fails before its process runs is started again whole, as
/// one that ends before it is ready is.
#[test]
fn a_start_that_fails_goes_on_with_the_conversation_whole() {
    let h = start("rewind-failed", &format!("{READY}\ndrain"));
    h.then(2, &format!("{READY}\ndrain"));
    h.until_type("ready");
    let went = rewind(
        &h.sessions,
        &h.id,
        BACK_TO,
        Back::Entry(Some("entry-before".into())),
        None,
        &|again| match again.at {
            Some(_) => Err("the transcript is not there".into()),
            None => h.again(again),
        },
    )
    .unwrap();
    assert_eq!(
        went.fallback.as_deref(),
        Some("the transcript is not there")
    );
    assert_eq!(went.error, None);
    assert_eq!(went.session_id.as_deref(), Some(h.session.as_str()));
    let whole = h.args(2);
    assert_eq!(value_after(&whole, "--resume"), Some(h.session.clone()));
    assert!(!whole.contains(&"--resume-session-at".to_string()));
    stop(&h.sessions, &went.id.unwrap()).unwrap();
}

#[test]
fn going_back_is_undone_until_the_conversation_goes_on() {
    let h = start("rewind-undo", &format!("{READY}\ndrain"));
    h.transcript(&["entry-before"]);
    h.then(2, &format!("{READY}\ndrain"));
    h.then(3, &format!("{READY}\ndrain"));
    h.then(
        4,
        &format!("{READY}\nexpect \"type\":\"user\"\n{TAKE}\n{INIT}\n{DONE}\ndrain"),
    );
    h.until_type("ready");
    let back = |id: &str| {
        rewind(
            &h.sessions,
            id,
            BACK_TO,
            Back::Entry(Some("entry-before".into())),
            None,
            &|again| h.again(again),
        )
        .unwrap()
        .id
        .unwrap()
    };
    let went = back(&h.id);
    // Undone: the conversation as it was, from its newest entry.
    let undone = undo(&h.sessions, &went, &h.session, &|again| h.again(again)).unwrap();
    assert_eq!(undone.session_id.as_deref(), Some(h.session.as_str()));
    let args = h.args(3);
    assert_eq!(value_after(&args, "--resume"), Some(h.session.clone()));
    assert!(!args.contains(&"--resume-session-at".to_string()));
    // Gone back again and gone on: it cannot be undone any more.
    let again = back(&undone.id.unwrap());
    let message = uuid::Uuid::new_v4().to_string();
    send(&h.sessions, &again, &message, "go on", &[]).unwrap();
    let waits = Waits::default();
    waits.until(|| h.events_of(&again), |event| event["type"] == "turnEnded");
    waits.until(
        || h.events_of(&again),
        |event| event["type"] == "state" && event["state"] == "idle",
    );
    assert_eq!(
        undo(&h.sessions, &again, &h.session, &|again| h.again(again)).unwrap_err(),
        "the conversation has gone on since it went back"
    );
    assert!(h.sessions.holds(&again));
    assert!(!h.dir.join("args.5").exists(), "nothing started again");
    stop(&h.sessions, &again).unwrap();
}

#[test]
fn a_missing_agent_explains_itself() {
    let vars = HashMap::from([("PATH".to_string(), "/nowhere".to_string())]);
    let launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: std::path::Path::new("/tmp"),
        env: &vars,
        session: Some("s"),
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
    let error = super::start(
        Arc::new(Recorder::default()),
        Arc::new(Sessions::default()),
        &CLAUDE_STREAM,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap_err();
    assert!(error.contains("PATH"), "{error}");
}

/// One short turn against the real `claude` on PATH, on a cheap model, in
/// a scratch directory. Run by hand:
/// `cargo test -p chord-core real_claude -- --ignored`.
#[test]
#[ignore = "runs the real claude, signed in, and spends a little of its usage"]
fn real_claude_holds_a_short_turn() {
    let dir = Scratch::new("integrated-real");
    let environment = crate::env::environment();
    let recorder = Arc::new(Recorder::default());
    let sessions = Arc::new(Sessions::default());
    let session = uuid::Uuid::new_v4().to_string();
    let launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &dir,
        env: &environment.vars,
        session: Some(&session),
        token: None,
        resume: false,
        model: Some("haiku"),
        mode: Some("default"),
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
    let started = super::start(
        recorder.clone(),
        Arc::clone(&sessions),
        &CLAUDE_STREAM,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap();
    let h = Harness {
        dir,
        sessions,
        recorder,
        id: started.id,
        session,
        waits: Waits::default(),
        vars: environment.vars.clone(),
    };
    let ready = h.until_type("ready");
    assert!(ready.last().unwrap()["version"].is_string());
    assert!(ready.last().unwrap()["models"]
        .as_array()
        .is_some_and(|m| !m.is_empty()));
    let message = h.send("Reply with exactly the word: pelican");
    let events = h.until(|e| e["type"] == "turnEnded" || e["type"] == "ended");
    let end = events.last().unwrap();
    assert_eq!(end["outcome"], "done", "{events:#?}");
    let started = events.iter().find(|e| e["type"] == "turnStarted").unwrap();
    assert_eq!(started["messages"], json!([message]), "matched by its id");
    let said: String = events
        .iter()
        .filter(|e| e["type"] == "text" && e["done"] == true)
        .map(|e| e["text"].as_str().unwrap().to_lowercase())
        .collect();
    assert!(said.contains("pelican"), "{said}");
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "text" && e["done"] == false),
        "it streamed"
    );
    assert_eq!(h.stop()["clean"], true);
}

/// The agent taking the record of a command the user ran while no turn
/// runs: a turn that asks no model.
const RECORDED: &str = r#"expect "shouldQuery":false
reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"started"}
say {"type":"system","subtype":"init","model":"claude-haiku","permissionMode":"default","session_id":"s"}
say {"type":"result","subtype":"success","is_error":false,"num_turns":0,"total_cost_usd":0,"session_id":"s"}
reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"completed"}"#;

const C1: &str = "44444444-4444-4444-8444-444444444444";

fn commands(events: &[Value]) -> Vec<&Value> {
    events
        .iter()
        .filter(|event| event["type"] == "command")
        .collect()
}

#[test]
fn a_command_the_user_runs_streams_to_the_window_and_goes_to_the_agent_before_the_next_message() {
    let scenario = [
        READY,
        RECORDED,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("run", &scenario);
    h.until_type("ready");
    run(
        &h.sessions,
        &h.id,
        C1,
        "printf 'out <1>\\n'; printf 'err\\n' >&2; exit 3",
        false,
    )
    .unwrap();
    // Sent while the command runs, the message waits for its record.
    let message = h.send("why did it fail?");
    let events = h.until_type("turnEnded");

    let ran = commands(&events);
    let states: Vec<&str> = ran.iter().map(|e| e["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["running", "done"]);
    assert_eq!(ran[1]["exitCode"], 3);
    assert_eq!(
        ran[1]["text"],
        "printf 'out <1>\\n'; printf 'err\\n' >&2; exit 3"
    );
    let printed: String = events
        .iter()
        .filter(|event| event["type"] == "commandOutput")
        .map(|event| event["delta"].as_str().unwrap())
        .collect();
    assert!(
        printed.contains("out <1>\n") && printed.contains("err\n"),
        "{printed:?}"
    );
    // The record opened no turn: the one turn is the message's.
    let turns: Vec<&Value> = events
        .iter()
        .filter(|event| event["type"] == "turnStarted")
        .collect();
    assert_eq!(turns.len(), 1, "{events:?}");
    assert_eq!(turns[0]["messages"], json!([message]));

    let sent: Vec<Value> = h
        .stdin()
        .into_iter()
        .filter(|line| line["type"] == "user")
        .collect();
    assert_eq!(sent[0]["uuid"], C1);
    assert_eq!(sent[0]["shouldQuery"], false);
    assert_eq!(
        sent[0]["message"]["content"],
        format!(
            "{}\n<bash-input>printf 'out &lt;1&gt;\\n'; printf 'err\\n' &gt;&amp;2; exit 3</bash-input>\n<bash-stdout>out &lt;1&gt;\n</bash-stdout><bash-stderr>err\n</bash-stderr>\n<bash-exit-code>3</bash-exit-code>",
            crate::claude_stream::RAN_CAVEAT
        )
    );
    assert_eq!(sent[1]["uuid"], message.as_str());
    assert_eq!(h.stop()["clean"], true);
}

/// The agent taking the record of a command it offered, while no turn
/// runs: a turn of its own that asks the model.
const OFFERED: &str = r#"expect "priority":"later"
reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"started"}
say {"type":"system","subtype":"init","model":"claude-haiku","permissionMode":"default","session_id":"s"}
say {"type":"assistant","message":{"id":"a1","role":"assistant","content":[{"type":"text","text":"It is gone."}]},"parent_tool_use_id":null}
say {"type":"result","subtype":"success","is_error":false,"result":"ok","num_turns":1,"total_cost_usd":0.01,"duration_ms":5,"usage":{"input_tokens":3,"output_tokens":4}}
reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"completed"}"#;

/// Runs a command the agent offered and reads what the agent was given and
/// the turns it took, once the turn its record started is over.
fn offered_run(name: &str, command: &str) -> (Value, Vec<Value>) {
    let scenario = [READY, OFFERED, "drain"].join("\n");
    let h = start(name, &scenario);
    h.until_type("ready");
    run(&h.sessions, &h.id, C1, command, true).unwrap();
    let events = h.until_type("turnEnded");
    let record = h
        .stdin()
        .into_iter()
        .find(|line| line["uuid"] == C1)
        .expect("the agent was given the command");
    assert_eq!(h.stop()["clean"], true);
    (record, events)
}

#[test]
fn an_offered_command_that_ends_starts_one_turn_with_its_record() {
    let (record, events) = offered_run("offered", "printf 'gone\\n'");
    assert_eq!(record["shouldQuery"], Value::Null, "{record}");
    assert_eq!(record["priority"], "later");
    assert_eq!(
        record["message"]["content"],
        format!(
            "{}\n<bash-input>printf 'gone\\n'</bash-input>\n<bash-stdout>gone\n</bash-stdout><bash-stderr></bash-stderr>",
            crate::claude_stream::OFFERED_CAVEAT
        )
    );
    let turns: Vec<&Value> = events
        .iter()
        .filter(|event| event["type"] == "turnStarted")
        .collect();
    assert_eq!(turns.len(), 1, "{events:?}");
    let ended = events.iter().rfind(|e| e["type"] == "turnEnded").unwrap();
    assert_eq!(ended["outcome"], "done", "{ended}");
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "text" && e["text"] == "It is gone."),
        "{events:?}"
    );
}

#[test]
fn an_offered_command_that_fails_still_starts_a_turn_with_its_exit_code() {
    let (record, events) = offered_run("offered-fails", "echo no >&2; exit 4");
    assert_eq!(record["shouldQuery"], Value::Null, "{record}");
    let content = record["message"]["content"].as_str().unwrap();
    assert!(
        content.starts_with(crate::claude_stream::OFFERED_CAVEAT),
        "{content}"
    );
    assert!(
        content.ends_with("<bash-stderr>no\n</bash-stderr>\n<bash-exit-code>4</bash-exit-code>"),
        "{content}"
    );
    let turns = events
        .iter()
        .filter(|event| event["type"] == "turnStarted")
        .count();
    assert_eq!(turns, 1, "{events:?}");
}

#[test]
fn an_offered_command_that_ends_during_a_turn_starts_its_turn_after_it() {
    // The record comes while the message's turn runs; the agent ends that
    // turn and only then takes the record.
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"expect "priority":"later""#,
        r#"say {"type":"result","subtype":"success","is_error":false,"result":"ok","num_turns":1,"total_cost_usd":0.01,"duration_ms":5,"usage":{"input_tokens":3,"output_tokens":4}}"#,
        TAKE,
        INIT,
        r#"say {"type":"result","subtype":"success","is_error":false,"result":"ok","num_turns":1,"total_cost_usd":0.02,"duration_ms":5,"usage":{"input_tokens":3,"output_tokens":4}}"#,
        r#"reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"completed"}"#,
        "drain",
    ]
    .join("\n");
    let h = start("offered-during", &scenario);
    h.until_type("ready");
    let message = h.send("push the tag away");
    h.until_type("turnStarted");
    run(&h.sessions, &h.id, C1, "echo pushed", true).unwrap();
    h.until_type("turnEnded");
    let events = h.until_type("turnEnded");
    let turns: Vec<(&str, &Value)> = events
        .iter()
        .filter(|e| e["type"] == "turnStarted" || e["type"] == "turnEnded")
        .map(|e| (e["type"].as_str().unwrap(), e))
        .collect();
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
    assert!(
        !h.stdin()
            .iter()
            .any(|line| line["request"]["subtype"] == "interrupt"),
        "the record interrupted nothing"
    );
    assert_eq!(h.stop()["clean"], true);
}

#[test]
fn a_command_the_user_stops_ends_with_everything_it_started_and_says_so_to_the_agent() {
    let scenario = [READY, RECORDED, "drain"].join("\n");
    let h = start("run-stop", &scenario);
    h.until_type("ready");
    let child = h.dir.join("command-child");
    // The output comes after the pid is written, so a stop sent on seeing
    // it finds the file there.
    run(
        &h.sessions,
        &h.id,
        C1,
        &format!(
            "sleep 300 & echo $! > '{}'; echo before; wait",
            child.display()
        ),
        false,
    )
    .unwrap();
    h.until(|event| event["type"] == "commandOutput");
    stop_command(&h.sessions, &h.id, C1).unwrap();
    let events = h.until(|event| event["type"] == "command" && event["state"] != "running");
    let ended = commands(&events).pop().unwrap().clone();
    assert_eq!(ended["state"], "stopped");
    assert_eq!(
        stop_command(&h.sessions, &h.id, C1).unwrap_err(),
        "the command does not run"
    );

    // The sleep it left running in the background ended with it.
    let pid = std::fs::read_to_string(&child).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid.trim()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(pid.trim()), "the sleep is still there");

    let deadline = Instant::now() + Duration::from_secs(5);
    let record = loop {
        if let Some(line) = h.stdin().into_iter().find(|line| line["uuid"] == C1) {
            break line;
        }
        assert!(
            Instant::now() < deadline,
            "the agent was never given the command"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let content = record["message"]["content"].as_str().unwrap();
    assert!(
        content.contains("<bash-stdout>before\n</bash-stdout>"),
        "{content}"
    );
    assert!(
        content.contains("The user stopped the command."),
        "{content}"
    );
    assert_eq!(h.stop()["clean"], true);
}

/// The opening of an agent that offers the goal command.
const READY_WITH_GOALS: &str = r#"expect "subtype":"initialize"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"account":{"apiProvider":"firstParty","subscriptionType":"pro"},"current_permission_mode":"default","claude_code_version":"2.1.336","models":[{"value":"haiku","displayName":"Haiku"}],"commands":[{"name":"compact","description":"Compact","argumentHint":""},{"name":"goal","description":"Set a goal","argumentHint":"[condition]"}]}}}
expect "subtype":"get_settings"
reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"applied":{"effort":"high"}}}}"#;

/// The agent's own answer to a goal command, as 2.1.336 gives it.
fn goal_answer(said: &str) -> String {
    format!(
        r#"say {{"type":"assistant","message":{{"id":"{}","model":"<synthetic>","role":"assistant","type":"message","content":[{{"type":"text","text":"{said}"}}]}},"parent_tool_use_id":null}}"#,
        uuid::Uuid::new_v4()
    )
}

/// A record of the goal in the transcript, as 2.1.336 writes one.
fn goal_record(status: &str) -> String {
    format!(
        r#"record {{"type":"attachment","uuid":"{}","timestamp":"2099-01-01T00:00:00.000Z","attachment":{{"type":"goal_status",{status}}}}}"#,
        uuid::Uuid::new_v4()
    )
}

/// A check of the goal `ship` found not met, as the Stop hook feeds it
/// back, and the agent going on.
const NOT_MET: &str = r#"say {"type":"user","message":{"role":"user","content":[{"type":"text","text":"Stop hook feedback:\n[ship]: not yet"}]},"parent_tool_use_id":null,"isSynthetic":true}"#;
const GOES_ON: &str = r#"say {"type":"assistant","message":{"id":"w1","content":[{"type":"text","text":"working on it"}]},"parent_tool_use_id":null}"#;

/// A core keeping goals in a store of its own, and a session of the
/// stand-in started on it under the core's goal taps, as the core's own
/// start puts them: the watch of its goal and Chord's goal loop.
fn goal_session(name: &str, scenario: &str) -> (Scratch, Arc<crate::api::Core>, Harness) {
    let home = Scratch::new(&format!("goal-core-{name}"));
    let core = Arc::new(crate::api::Core::at_home_with_registry(
        Arc::new(Recorder::default()),
        Some(home.to_path_buf()),
        crate::adapter::test_registry().clone(),
    ));
    core.session_store_hand_over(crate::session_store::SessionData::default())
        .unwrap();
    let conversation = format!("session-{name}");
    let h = start_tapped(
        name,
        scenario,
        core.integrated_sessions(),
        true,
        |sink| core.goals_tap(sink, crate::claude_harness::ID, Some(conversation)),
        |_| {},
    );
    (home, core, h)
}

/// Waits until the conversation's goal is as `what` wants it, and hands
/// it back.
fn goal_until(
    core: &crate::api::Core,
    conversation: &str,
    what: impl Fn(Option<&crate::goals::Goal>) -> bool,
) -> Option<crate::goals::Goal> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let goal = core.session_store().unwrap().goal(conversation).unwrap();
        if what(goal.as_ref()) {
            return goal;
        }
        assert!(
            Instant::now() < deadline,
            "the goal never came to be: {goal:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Lines a test sent the agent that hold `text`.
fn sent_holding(h: &Harness, text: &str) -> usize {
    h.stdin()
        .iter()
        .filter(|line| line.to_string().contains(text))
        .count()
}

#[test]
fn a_goal_runs_through_claude_code_s_own_command_to_its_cap_and_on_to_met() {
    use crate::goals::{GoalStatus, MOST_TRIES};
    let mut steps = vec![
        READY_WITH_GOALS.to_string(),
        // The goal set from the window, which starts its turn.
        r#"expect "/goal ship""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer("Goal set: ship"),
        goal_record(r#""met":false,"sentinel":true,"condition":"ship""#),
    ];
    // Five tries in a row, then a sixth check: the cap stops the turn and
    // clears the goal in the session.
    for _ in 0..MOST_TRIES {
        steps.push(NOT_MET.to_string());
        steps.push(GOES_ON.to_string());
    }
    steps.extend([
        NOT_MET.to_string(),
        r#"expect "subtype":"interrupt""#.to_string(),
        r#"reply {"type":"control_response","response":{"subtype":"success","request_id":"@ID@","response":{"still_queued":[]}}}"#.to_string(),
        r#"say {"type":"result","subtype":"error_during_execution","is_error":true,"result":""}"#.to_string(),
        r#"expect "/goal clear""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer("Goal cleared: ship"),
        goal_record(r#""met":true,"sentinel":true,"condition":"ship""#),
        DONE.to_string(),
        // Resumed: set again, and met in its turn.
        r#"expect "/goal ship""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer("Goal set: ship"),
        goal_record(r#""met":false,"sentinel":true,"condition":"ship""#),
        GOES_ON.to_string(),
        goal_record(
            r#""met":true,"condition":"ship","reason":"shipped","iterations":1,"durationMs":6846,"tokens":496"#,
        ),
        r#"say {"type":"result","subtype":"success","is_error":false,"result":"ok","duration_ms":7000,"usage":{"input_tokens":3,"output_tokens":496}}"#.to_string(),
        "drain".to_string(),
    ]);
    let (_home, core, h) = goal_session("goal-cap", &steps.join("\n"));
    h.until_type("ready");
    // The session's start found no goal in its transcript.
    h.until(|event| event["type"] == "goal" && event["said"]["kind"] == "holds");
    let set = core
        .goal_set(
            &h.session,
            crate::claude_harness::ID,
            Some(&h.id),
            "ship",
            None,
        )
        .unwrap();
    let stopped = goal_until(&core, &h.session, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Stopped)
    })
    .unwrap();
    assert_eq!(
        (stopped.tries, stopped.generation.as_str()),
        (MOST_TRIES, set.generation.as_str())
    );
    h.until(|event| event["type"] == "goal" && event["said"]["kind"] == "cleared");
    assert_eq!(sent_holding(&h, "/goal clear"), 1);

    let resumed = core
        .goal_resume(
            &h.session,
            crate::claude_harness::ID,
            Some(&h.id),
            &set.generation,
        )
        .unwrap();
    assert_eq!((resumed.status, resumed.tries), (GoalStatus::Active, 0));
    let met = goal_until(&core, &h.session, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Met)
    })
    .unwrap();
    assert_eq!(met.generation, set.generation);
    assert!(met.tokens_used >= 496, "{met:?}");
    assert_eq!(sent_holding(&h, "/goal ship"), 2);
    h.stop();
}

#[test]
fn a_goal_claude_code_refuses_goes_to_chord_s_judge_from_the_window_or_the_composer() {
    use crate::goals::{GoalEngine, GoalOrigin};
    let refusal = "/goal can't run while hooks are restricted (disableAllHooks or allowManagedHooksOnly is set in settings or by policy).";
    let scenario = [
        READY_WITH_GOALS.to_string(),
        r#"expect "/goal ship""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer(refusal),
        r#"say {"type":"result","subtype":"success","is_error":false,"result":"","num_turns":0}"#
            .to_string(),
        r#"expect "/goal typed""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer(refusal),
        r#"say {"type":"result","subtype":"success","is_error":false,"result":"","num_turns":0}"#
            .to_string(),
        "drain".to_string(),
    ]
    .join("\n");
    let (_home, core, h) = goal_session("goal-refused", &scenario);
    h.until_type("ready");
    let set = core
        .goal_set(
            &h.session,
            crate::claude_harness::ID,
            Some(&h.id),
            "ship",
            None,
        )
        .unwrap();
    let judged = goal_until(&core, &h.session, |goal| {
        goal.is_some_and(|goal| goal.engine.known() == Some(GoalEngine::Chord))
    })
    .unwrap();
    assert_eq!(judged.generation, set.generation);
    // Typed in the composer: kept, and judged.
    h.send("/goal typed");
    let typed = goal_until(&core, &h.session, |goal| {
        goal.is_some_and(|goal| goal.objective == "typed")
    })
    .unwrap();
    assert_eq!(
        (typed.engine.known(), typed.origin.known()),
        (Some(GoalEngine::Chord), Some(GoalOrigin::Harness))
    );
    h.stop();
}

/// A turn of the stand-in that ends done, having spent 3 fresh input
/// tokens, 4 output tokens and two seconds.
const SPENT: &str = r#"say {"type":"result","subtype":"success","is_error":false,"result":"ok","duration_ms":2000,"usage":{"input_tokens":3,"output_tokens":4}}"#;

/// A goal Claude Code refused goes to Chord's judge, and from then on the
/// goal loop alone counts its tries and what its turns spent: the watch
/// of Claude Code's goal takes the judge's lines for no message of the
/// user's and counts none of the turns, so the goal stops after its
/// tries, each turn counted once.
#[test]
fn a_goal_handed_to_the_judge_stops_after_its_tries_and_counts_each_turn_once() {
    use crate::goals::{GoalEngine, GoalStatus, MOST_TRIES};
    use crate::judge::{Answer, Verdict};
    let refusal = "/goal can't run while hooks are restricted (disableAllHooks or allowManagedHooksOnly is set in settings or by policy).";
    let turn = [r#"expect "type":"user""#, TAKE, INIT, GOES_ON, SPENT].join("\n");
    let mut steps = vec![
        READY_WITH_GOALS.to_string(),
        r#"expect "/goal ship""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer(refusal),
        // Not done, so the loop judges nothing before the user writes.
        r#"say {"type":"result","subtype":"error_during_execution","is_error":true,"result":""}"#
            .to_string(),
    ];
    // The user's turn, then one turn for each try.
    for _ in 0..=MOST_TRIES {
        steps.push(turn.clone());
    }
    steps.push("drain".to_string());
    let (_home, core, h) = goal_session("goal-judged-cap", &steps.join("\n"));
    let judged = Arc::new(std::sync::atomic::AtomicU32::new(0));
    {
        let judged = Arc::clone(&judged);
        core.judge_with(move |_| {
            judged.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Answer {
                verdict: Verdict::NotMet,
                reason: "not yet".into(),
                judge: None,
            })
        });
    }
    h.until_type("ready");
    let set = core
        .goal_set(
            &h.session,
            crate::claude_harness::ID,
            Some(&h.id),
            "ship",
            None,
        )
        .unwrap();
    goal_until(&core, &h.session, |goal| {
        goal.is_some_and(|goal| goal.engine.known() == Some(GoalEngine::Chord))
    });
    h.send("go on with it");
    let stopped = goal_until(&core, &h.session, |goal| {
        goal.is_some_and(|goal| goal.status == GoalStatus::Stopped)
    })
    .unwrap();
    // Anything the watch would add has had time to.
    std::thread::sleep(Duration::from_millis(300));
    let kept = core
        .session_store()
        .unwrap()
        .goal(&h.session)
        .unwrap()
        .unwrap();
    assert_eq!(kept, stopped);
    let turns = u64::from(MOST_TRIES) + 1;
    assert_eq!(
        (
            kept.generation.as_str(),
            kept.tries,
            kept.tokens_used,
            kept.seconds_used
        ),
        (set.generation.as_str(), MOST_TRIES, turns * 7, turns * 2)
    );
    assert_eq!(
        sent_holding(&h, "Keep working towards the goal"),
        MOST_TRIES as usize
    );
    assert_eq!(
        judged.load(std::sync::atomic::Ordering::SeqCst),
        MOST_TRIES + 1
    );
    h.stop();
}

/// A clear whose goal another Chord set again meanwhile is reconciled by
/// setting the goal the store keeps again in Claude Code, while the store
/// is held. The `/goal` line that sends goes out through the session's
/// goal taps, and the reconcile ends with the session going on with the
/// goal kept.
#[test]
fn a_clear_reconciled_while_the_store_is_held_sets_the_goal_kept_and_ends() {
    use crate::goals::{Ask, Goal, GoalEngine};
    let scenario = [
        READY_WITH_GOALS.to_string(),
        r#"expect "/goal ship""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer("Goal set: ship"),
        goal_record(r#""met":false,"sentinel":true,"condition":"ship""#),
        DONE.to_string(),
        r#"expect "/goal other""#.to_string(),
        TAKE.to_string(),
        INIT.to_string(),
        goal_answer("Goal set: other"),
        goal_record(r#""met":false,"sentinel":true,"condition":"other""#),
        DONE.to_string(),
        "drain".to_string(),
    ]
    .join("\n");
    let (home, core, h) = goal_session("goal-reconciled-claude", &scenario);
    let harness = crate::claude_harness::ID;
    h.until_type("ready");
    let ship = core
        .goal_set(&h.session, harness, Some(&h.id), "ship", None)
        .unwrap();
    h.until(|event| event["type"] == "goal" && event["said"]["kind"] == "set");
    h.until_type("turnEnded");
    // Another Chord on the store sets the goal again, as the clear's
    // write then finds.
    let other = crate::session_store::SessionStore::new(&home, Arc::new(Recorder::default()));
    let again = Goal::new("other", None, GoalEngine::Native, 1).unwrap();
    other
        .edit_goal(&h.session, |_| Ok(Some(again.clone())))
        .unwrap();

    let (answered, answer) = std::sync::mpsc::channel();
    {
        let (core, session, id) = (Arc::clone(&core), h.session.clone(), h.id.clone());
        std::thread::spawn(move || {
            let _ = answered.send(core.goal_reconcile(
                &session,
                harness,
                Some(&id),
                Ask::Clear,
                &ship,
                "the goal was set again while it was being cleared",
            ));
        });
    }
    let reconciled = answer
        .recv_timeout(Duration::from_secs(10))
        .expect("the reconcile never ended")
        .unwrap();
    assert!(!reconciled.contains("not left"), "{reconciled}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while sent_holding(&h, "/goal other") == 0 {
        assert!(
            Instant::now() < deadline,
            "the goal kept was never set again"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The session went on: its answer reached the store's watch.
    let kept = goal_until(&core, &h.session, |goal| {
        goal.and_then(|goal| goal.native.as_ref())
            .is_some_and(|native| native.setting == Some(2))
    })
    .unwrap();
    assert_eq!(kept.objective, "other");
    // And the store is free: a read answers at once.
    assert!(core.session_store().unwrap().goal(&h.session).is_ok());
    h.stop();
}

#[test]
fn a_clear_claude_code_dropped_is_not_sent_again_over_the_goal_set_since() {
    let set = |objective: &str| {
        [
            format!(r#"expect "/goal {objective}""#),
            TAKE.to_string(),
            INIT.to_string(),
            goal_answer(&format!("Goal set: {objective}")),
            goal_record(&format!(
                r#""met":false,"sentinel":true,"condition":"{objective}""#
            )),
            DONE.to_string(),
        ]
    };
    // A pause's clear, held until the next request is in, then dropped.
    let dropped_clear = |release: &str| {
        [
            r#"expect "/goal clear""#.to_string(),
            format!("await {release}"),
            r#"reply {"type":"command_lifecycle","command_uuid":"@UUID@","state":"cancelled"}"#
                .to_string(),
        ]
    };
    let mut steps = vec![READY_WITH_GOALS.to_string()];
    steps.extend(set("A"));
    steps.extend(dropped_clear("release-1"));
    steps.extend(set("B"));
    steps.extend(dropped_clear("release-2"));
    steps.extend(set("B"));
    steps.push("drain".to_string());
    let (_home, core, h) = goal_session("goal-obsolete-clear", &steps.join("\n"));
    let harness = crate::claude_harness::ID;
    h.until_type("ready");
    let a = core
        .goal_set(&h.session, harness, Some(&h.id), "A", None)
        .unwrap();
    h.until(|event| event["type"] == "goal" && event["said"]["kind"] == "set");
    h.until_type("turnEnded");
    // Paused, then replaced before the pause's clear is dropped.
    core.goal_pause(&h.session, harness, Some(&h.id), &a.generation)
        .unwrap();
    let b = core
        .goal_set(&h.session, harness, Some(&h.id), "B", None)
        .unwrap();
    std::fs::write(h.dir.join("release-1"), "go").unwrap();
    h.until(|event| event["type"] == "goal" && event["said"]["objective"] == "B");
    // Paused and resumed before the pause's clear is dropped.
    core.goal_pause(&h.session, harness, Some(&h.id), &b.generation)
        .unwrap();
    core.goal_resume(&h.session, harness, Some(&h.id), &b.generation)
        .unwrap();
    std::fs::write(h.dir.join("release-2"), "go").unwrap();
    let kept = goal_until(&core, &h.session, |goal| {
        goal.and_then(|goal| goal.native.as_ref())
            .is_some_and(|native| native.setting == Some(3))
    })
    .unwrap();
    assert!(
        kept.generation == b.generation && kept.goes_on(),
        "{kept:?}"
    );
    // Claude Code's own goal is B: the dropped clears went once each,
    // and the script's end holds no clear after B's last set.
    assert_eq!(sent_holding(&h, "/goal clear"), 2);
    assert_eq!(sent_holding(&h, "/goal B"), 2);
    h.stop();
}

#[test]
fn a_claude_code_without_the_goal_command_has_chord_s_judge_run_the_goal() {
    let ready = READY_WITH_GOALS.replace(
        r#",{"name":"goal","description":"Set a goal","argumentHint":"[condition]"}"#,
        "",
    );
    let scenario = [
        ready.as_str(),
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"hello"}]},"parent_tool_use_id":null}"#,
        DONE,
        "drain",
    ]
    .join("\n");
    let (_home, core, h) = goal_session("goal-unoffered", &scenario);
    h.until_type("ready");
    let target = crate::goals::Target {
        conversation: &h.session,
        harness: crate::claude_harness::ID,
        session: Some(&h.id),
        sessions: &h.sessions,
        lanes: &crate::goals::Lanes::default(),
    };
    use crate::goals::Engine;
    assert_eq!(
        crate::claude_goals::GOALS.admit(&target).unwrap(),
        crate::goals::GoalEngine::Chord
    );
    let set = core
        .goal_set(
            &h.session,
            crate::claude_harness::ID,
            Some(&h.id),
            "ship",
            None,
        )
        .unwrap();
    assert_eq!(set.engine.known(), Some(crate::goals::GoalEngine::Chord));
    // Nothing reaches the agent but the user's chat, which goes on.
    h.send("say hello");
    h.until_type("turnEnded");
    assert_eq!(sent_holding(&h, "/goal"), 0);
    h.stop();
}

/// What a session says goes to the recorder and to a hub, in that order
/// of being told, so the recorder hears nothing the hub has not let go of.
struct Both(Arc<crate::hub::Hub>, Arc<dyn crate::events::Sink>);

impl crate::events::Sink for Both {
    fn emit(&self, event: &str, payload: Value) {
        self.0.emit(event, payload.clone());
        self.1.emit(event, payload);
    }
}

#[test]
fn a_hub_client_that_never_reads_is_cut_off_and_the_turn_finishes() {
    use crate::hub::{testing::Stuck, Hub, Limits};
    let limit = 4096;
    // More pieces than the outbox lets wait before it stops reading the
    // agent, so a hub that waited on its client would hold the turn up.
    // How many of them reach the hub depends on how far the sink lags, so
    // the whole message after them is what is sure to fill the client's
    // queue: whole events are never left out.
    let whole = "word ".repeat(limit);
    let pieces: Vec<String> = (0..OUTBOX_FULL * 3)
        .map(|n| format!(r#"say {{"type":"stream_event","event":{{"type":"content_block_delta","index":0,"delta":{{"type":"text_delta","text":"piece {n} "}}}},"parent_tool_use_id":null}}"#))
        .collect();
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}},"parent_tool_use_id":null}"#,
        r#"say {"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"parent_tool_use_id":null}"#,
        &pieces.join("\n"),
        r#"say {"type":"stream_event","event":{"type":"content_block_stop","index":0},"parent_tool_use_id":null}"#,
        &format!(r#"say {{"type":"assistant","message":{{"id":"m1","content":[{{"type":"text","text":"{whole}"}}]}},"parent_tool_use_id":null}}"#),
        DONE,
        "drain",
    ]
    .join("\n");
    let hub = Hub::new(Limits {
        queue_bytes: limit,
        ..Limits::default()
    });
    let stuck = Stuck::default();
    let (never_reads, _) = hub.connect(Box::new(stuck.clone()), stuck.closer(), None);
    let h = start_tapped(
        "hub-stuck",
        &scenario,
        Arc::new(Sessions::default()),
        false,
        |sink| Arc::new(Both(Arc::clone(&hub), sink)),
        |_| {},
    );
    h.until_type("ready");
    h.send("go");
    let ended = h.until_type("turnEnded");
    assert_eq!(ended.last().unwrap()["outcome"], "done");
    assert!(
        stuck.let_gone(),
        "the client that never reads was never cut off"
    );
    assert_eq!(hub.attached(), 0);
    assert!(!hub.flush(never_reads, Duration::ZERO));
    h.stop();
}

fn computer(label: &str) -> crate::caller::By {
    crate::caller::By {
        client: format!("client-{label}"),
        label: label.to_string(),
    }
}

#[test]
fn of_two_clients_answering_one_question_the_first_wins_and_is_named() {
    let scenario = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]}}}"#,
        r#"expect "request_id":"q1""#,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("two-answers", &scenario);
    h.until_type("ready");
    h.send("ask me");
    let events = h.until_type("questionAsked");
    let mark = events
        .iter()
        .find(|e| e["type"] == "questionAsked")
        .unwrap()["mark"]
        .as_str()
        .unwrap()
        .to_owned();
    let answering: Vec<_> = ["studio", "laptop"]
        .into_iter()
        .map(|label| {
            let (sessions, id) = (Arc::clone(&h.sessions), h.id.clone());
            let mark = mark.clone();
            std::thread::spawn(move || {
                crate::caller::acting(Some(computer(label)), || -> Result<(), String> {
                    Ok(give(
                        &sessions,
                        &id,
                        "q1",
                        Given::Answers(Some(&[vec!["Red".into()]])),
                        Some(&Put {
                            mark: &mark,
                            mailed: false,
                            opens: true,
                        }),
                        || Ok(()),
                    )?)
                })
                .map(|()| label)
            })
        })
        .collect();
    let outcomes: Vec<Result<&str, String>> =
        answering.into_iter().map(|t| t.join().unwrap()).collect();
    let won: Vec<&str> = outcomes.iter().filter_map(|o| o.clone().ok()).collect();
    assert_eq!(won.len(), 1, "{outcomes:?}");
    let refused = outcomes.iter().find_map(|o| o.clone().err()).unwrap();
    assert!(refused.contains("not waiting"), "{refused}");
    let events = h.until_type("turnEnded");
    let answered: Vec<&Value> = events.iter().filter(|e| e["type"] == "answered").collect();
    assert_eq!(answered.len(), 1);
    assert_eq!(answered[0]["by"]["label"], won[0]);
    assert_eq!(answered[0]["by"]["client"], format!("client-{}", won[0]));
    h.stop();
}

#[test]
fn messages_from_two_clients_go_in_the_order_taken_each_naming_its_sender() {
    let scenario = [
        READY,
        r#"expect "first""#,
        TAKE,
        INIT,
        r#"expect "second""#,
        DONE,
        TAKE,
        INIT,
        DONE,
        "drain",
    ]
    .join("\n");
    let h = start("two-senders", &scenario);
    h.until_type("ready");
    let first = crate::caller::acting(Some(computer("studio")), || h.send("first"));
    h.until_type("turnStarted");
    let second = crate::caller::acting(Some(computer("laptop")), || h.send("second"));
    h.until(|e| e["type"] == "message" && e["state"] == "queued");
    let told: Vec<(Value, Value, Value)> = h
        .events()
        .into_iter()
        .filter(|e| e["type"] == "message" && e.get("text").is_some_and(|t| !t.is_null()))
        .map(|e| {
            (
                e["message"].clone(),
                e["state"].clone(),
                e["by"]["label"].clone(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (json!(first), json!("sent"), json!("studio")),
            (json!(second), json!("queued"), json!("laptop")),
        ]
    );
    h.until_type("turnEnded");
    h.until_type("turnEnded");
    let started: Vec<Value> = h
        .events()
        .into_iter()
        .filter(|e| e["type"] == "turnStarted")
        .map(|e| e["messages"].clone())
        .collect();
    assert_eq!(started, [json!([first]), json!([second])]);
    h.stop();
}

#[test]
fn a_stop_names_the_client_and_nothing_is_named_with_no_caller() {
    let scenario = [READY, r#"expect "first""#, TAKE, INIT, "drain"].join("\n");
    let h = start("stop-by", &scenario);
    h.until_type("ready");
    let mine = h.send("first");
    h.until_type("turnStarted");
    let first = h
        .events()
        .into_iter()
        .find(|e| e["type"] == "message" && e["message"] == mine.as_str())
        .unwrap();
    assert!(first.get("by").is_none(), "{first}");
    crate::caller::acting(Some(computer("studio")), || {
        stop(&h.sessions, &h.id).unwrap()
    });
    let ended = h.until_type("ended").pop().unwrap();
    assert_eq!(ended["by"]["label"], "studio");
}

/// A fork is a new conversation under the id Chord chose, copied from the
/// one forked as far as the entry given, which is left as it was.
#[test]
fn a_fork_starts_a_new_conversation_from_the_one_forked_as_far_as_the_entry() {
    let h = start_with("fork", &format!("{READY}\ndrain"), |launch| {
        launch.fork = Some("the-original");
        launch.resume_at = Some("entry-before");
        // The record the stand-in checks the entry in, there before it
        // starts.
        let entry = json!({ "type": "assistant", "uuid": "entry-before" });
        std::fs::write(launch.project.join("transcript"), entry.to_string()).unwrap();
    });
    h.until_type("ready");
    let args = h.args(1);
    assert_eq!(
        value_after(&args, "--resume").as_deref(),
        Some("the-original")
    );
    assert!(args.contains(&"--fork-session".to_string()));
    assert_eq!(value_after(&args, "--session-id"), Some(h.session.clone()));
    assert_eq!(
        value_after(&args, "--resume-session-at").as_deref(),
        Some("entry-before")
    );
    assert_eq!(h.stop()["clean"], true);
}

/// From the end of the conversation forked, the fork names no entry.
#[test]
fn a_fork_from_the_end_names_no_entry() {
    let h = start_with("fork-end", &format!("{READY}\ndrain"), |launch| {
        launch.fork = Some("the-original");
    });
    h.until_type("ready");
    let args = h.args(1);
    assert_eq!(
        value_after(&args, "--resume").as_deref(),
        Some("the-original")
    );
    assert_eq!(value_after(&args, "--session-id"), Some(h.session.clone()));
    assert!(!args.contains(&"--resume-session-at".to_string()));
    assert_eq!(h.stop()["clean"], true);
}

/// A fork from an entry the agent does not have ends before it is ready,
/// in the agent's own words, and the core's wait for it says them.
#[test]
fn a_fork_from_an_entry_the_agent_lacks_ends_saying_why() {
    let h = start_with("fork-lost", &format!("{READY}\ndrain"), |launch| {
        launch.fork = Some("the-original");
        launch.resume_at = Some(BACK_TO);
    });
    let why = ready(&h.sessions, &h.id).unwrap_err();
    assert!(
        why.contains("No message found with message.uuid of"),
        "{why}"
    );
}

/// One run of a conversation in `dir`, under the core's home `home`, on
/// sessions of its own as a core's are: `conversation` started afresh, or
/// resumed where `resume` says.
fn run_at_home(
    dir: &Scratch,
    home: &Scratch,
    conversation: &str,
    resume: bool,
    sessions: &Arc<Sessions>,
    recorder: &Arc<Recorder>,
) -> String {
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        (
            "FAKE_CLAUDE_SCENARIO".to_string(),
            dir.join("scenario").to_string_lossy().to_string(),
        ),
    ]);
    let launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: dir,
        env: &vars,
        session: Some(conversation),
        token: None,
        resume,
        model: Some("haiku"),
        mode: Some("default"),
        effort: None,
        config_dir: None,
        tool_server: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only: false,
        home: Some(home),
        start: &crate::adapter::NO_START,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    super::start(
        recorder.clone(),
        Arc::clone(sessions),
        &CLAUDE_STREAM,
        &launch,
        Box::new(|_| {}),
        Box::new(|_| {}),
    )
    .unwrap()
    .id
}

/// The stand-in in `dir`, playing `first` on its first start and
/// `second` on the next.
fn two_runs(label: &str, first: &str, second: &str) -> Scratch {
    let dir = Scratch::new(&format!("integrated-{label}"));
    crate::executable::write(dir.join("claude"), STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), first).unwrap();
    std::fs::write(dir.join("scenario.2"), second).unwrap();
    dir
}

/// What the session `id` said, waiting until `what` matches one past the
/// last match.
fn heard(
    recorder: &Recorder,
    waits: &Waits,
    id: &str,
    what: impl Fn(&Value) -> bool,
) -> Vec<Value> {
    waits.until(
        || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, payload)| name == INTEGRATED_EVENT && payload["id"] == id)
                .map(|(_, payload)| without_seq(payload))
                .collect()
        },
        what,
    )
}

/// The text of every user message the stand-in read, in order.
fn said_to(dir: &Scratch) -> Vec<String> {
    std::fs::read_to_string(dir.join("stdin"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["type"] == "user")
        .map(|line| {
            let content = &line["message"]["content"];
            match content.as_str() {
                Some(text) => text.to_string(),
                None => content[0]["text"].as_str().unwrap_or_default().to_string(),
            }
        })
        .collect()
}

const ASKS_COLOUR: &str = r#"say {"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false},{"question":"How bright?","header":"Bright","options":[{"label":"Dim"},{"label":"Loud"}],"multiSelect":true}]}}}"#;

#[test]
fn a_question_cut_off_by_the_cores_end_comes_back_and_its_answer_goes_as_a_message() {
    let first = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_COLOUR,
        "drain",
    ]
    .join("\n");
    let second = [READY, r#"expect "type":"user""#, TAKE, INIT, DONE, "drain"].join("\n");
    let dir = two_runs("kept-question", &first, &second);
    let home = Scratch::new("kept-question-home");
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());

    // The first core: the question is asked, and the core ends.
    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, "conv-kept", false, &before, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &before,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "ask me",
        &[],
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked"
    });
    stop_all(&before);
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
    let file = crate::kept_asks::path(home.path());
    assert_eq!(crate::kept_asks::kept(&file, "conv-kept").len(), 1);

    // The next core resumes the conversation: the question is back, said
    // to be from before the restart, in what a late window reads too.
    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-kept", true, &after, &recorder);
    let events = heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked"
    });
    let back = events.last().unwrap();
    assert_eq!(back["request"], "restored:q1");
    assert_eq!(back["beforeRestart"], true);
    assert_eq!(back["questions"][1]["options"][1]["label"], "Loud");
    let at = events
        .iter()
        .position(|event| event["type"] == "ready")
        .unwrap();
    assert!(at < events.len() - 1, "it comes after ready");
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "state" && event["state"] == "asking"
    });
    let late = serde_json::to_value(snapshot(&after, &id).unwrap()).unwrap();
    assert_eq!(late["requests"][0]["request"], "restored:q1");
    assert_eq!(late["requests"][0]["beforeRestart"], true);

    // An answer the question cannot take is refused, as it would be live.
    assert!(reply(&after, &id, "restored:q1", Some(&[vec!["Blue".into()]])).is_err());
    assert!(answer(&after, &id, "restored:q1", Choice::Allow, None).is_err());

    // The answer goes as the user's message, naming each question.
    reply(
        &after,
        &id,
        "restored:q1",
        Some(&[vec!["Blue".into()], vec!["Dim".into(), "Loud".into()]]),
    )
    .unwrap();
    let events = heard(&recorder, &waits, &id, |event| event["type"] == "turnEnded");
    let answered = events
        .iter()
        .find(|event| event["type"] == "answered")
        .unwrap();
    assert_eq!(answered["request"], "restored:q1");
    assert_eq!(answered["choice"], "allow");
    assert_eq!(answered["answers"], json!([["Blue"], ["Dim", "Loud"]]));
    let said = said_to(&dir);
    let last = said.last().unwrap();
    assert!(
        last.starts_with("Chord restarted while your question waited for my answer"),
        "{last}"
    );
    assert!(last.contains("Which colour?\nBlue"), "{last}");
    assert!(last.contains("How bright?\nDim, Loud"), "{last}");
    assert!(crate::kept_asks::kept(&file, "conv-kept").is_empty());
    // A second answer to it is refused and sends nothing more.
    assert!(reply(
        &after,
        &id,
        "restored:q1",
        Some(&[vec!["Red".into()], vec!["Dim".into()]]),
    )
    .is_err());
    assert_eq!(said_to(&dir).len(), said.len());
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
}

#[test]
fn a_question_put_back_takes_no_answer_once_its_conversation_went_on_elsewhere() {
    let first = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_COLOUR,
        "drain",
    ]
    .join("\n");
    let second = [READY, "drain"].join("\n");
    let dir = two_runs("kept-moved", &first, &second);
    let home = Scratch::new("kept-moved-home");
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());
    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, "conv-moved", false, &before, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &before,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "ask me",
        &[],
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked"
    });
    stop_all(&before);
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-moved", true, &after, &recorder);
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked" && event["request"] == "restored:q1"
    });
    // The conversation went on on another machine, which let go of it here.
    let file = crate::kept_asks::path(home.path());
    crate::kept_asks::went_elsewhere(&file, "conv-moved").unwrap();
    let said = said_to(&dir).len();
    assert!(reply(
        &after,
        &id,
        "restored:q1",
        Some(&[vec!["Blue".into()], vec!["Dim".into()]]),
    )
    .is_err());
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "withdrawn" && event["request"] == "restored:q1"
    });
    assert_eq!(said_to(&dir).len(), said, "nothing is sent");
    let late = serde_json::to_value(snapshot(&after, &id).unwrap()).unwrap();
    assert_eq!(late["requests"], json!([]));
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
}

#[test]
fn a_question_put_back_and_no_longer_in_the_file_is_still_answered_while_no_move_is_recorded() {
    let first = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_COLOUR,
        "drain",
    ]
    .join("\n");
    let second = [READY, r#"expect "type":"user""#, "drain"].join("\n");
    let dir = two_runs("kept-lost", &first, &second);
    let home = Scratch::new("kept-lost-home");
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());
    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, "conv-lost", false, &before, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &before,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "ask me",
        &[],
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked"
    });
    stop_all(&before);
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-lost", true, &after, &recorder);
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked" && event["request"] == "restored:q1"
    });
    // The file no longer holds it, as when it did not read or a write of
    // it failed, but no move was seen: the card shown here is answered.
    let file = crate::kept_asks::path(home.path());
    crate::kept_asks::forget_all(&file, "conv-lost").unwrap();
    reply(
        &after,
        &id,
        "restored:q1",
        Some(&[vec!["Blue".into()], vec!["Dim".into()]]),
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "answered" && event["request"] == "restored:q1"
    });
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
}

#[test]
fn a_permission_waited_on_live_is_declined_and_withdrawn_once_its_conversation_went_on_elsewhere() {
    let script = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_TO_TEST,
        r#"expect "request_id":"p1""#,
        "drain",
    ]
    .join("\n");
    let dir = two_runs("live-moved", &script, READY);
    let home = Scratch::new("live-moved-home");
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());
    let sessions = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, "conv-live", false, &sessions, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &sessions,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "run the tests",
        &[],
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked" && event["request"] == "p1"
    });
    let file = crate::kept_asks::path(home.path());
    assert!(crate::kept_asks::holds(&file, "conv-live"));

    // Another session's conversation is left alone.
    went_elsewhere(&sessions, "another");
    let open = serde_json::to_value(snapshot(&sessions, &id).unwrap()).unwrap();
    assert_eq!(open["requests"].as_array().map(Vec::len), Some(1));

    crate::kept_asks::went_elsewhere(&file, "conv-live").unwrap();
    went_elsewhere(&sessions, "conv-live");
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "withdrawn" && event["request"] == "p1"
    });
    let late = serde_json::to_value(snapshot(&sessions, &id).unwrap()).unwrap();
    assert_eq!(late["requests"], json!([]));
    // The harness is told no, with why, and stops waiting. The writer
    // thread sends the deny and the stand-in logs it after the withdrawal
    // is heard, so the log is read until it holds the deny.
    let deadline = Instant::now() + Duration::from_secs(5);
    let declined = loop {
        let answered = std::fs::read_to_string(dir.join("stdin"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|line| line["response"]["request_id"] == "p1");
        if let Some(line) = answered {
            break line;
        }
        assert!(Instant::now() < deadline, "the harness is answered");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(declined["response"]["response"]["behavior"], "deny");
    assert!(declined.to_string().contains("another machine"));
    stop(&sessions, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
}

const ASKS_TO_TEST: &str = r#"say {"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"npm test"},"tool_use_id":"call-1"}}"#;

#[test]
fn a_permission_cut_off_is_never_taken_as_allowed_and_an_allow_lets_the_same_call_through_once() {
    let first = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_TO_TEST,
        "drain",
    ]
    .join("\n");
    let second = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        r#"say {"type":"control_request","request_id":"p2","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"npm test"},"tool_use_id":"call-2"}}"#,
        r#"expect "request_id":"p2""#,
        r#"say {"type":"control_request","request_id":"p3","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"npm test"},"tool_use_id":"call-3"}}"#,
        "drain",
    ]
    .join("\n");
    let dir = two_runs("kept-permission", &first, &second);
    let home = Scratch::new("kept-permission-home");
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());

    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, "conv-allow", false, &before, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &before,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "test it",
        &[],
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    stop_all(&before);
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
    // Nothing of the first run's answers it.
    let answered_first = said_to(&dir).len();
    assert_eq!(answered_first, 1);

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-allow", true, &after, &recorder);
    let events = heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    let back = events.last().unwrap();
    assert_eq!(back["beforeRestart"], true);
    assert_eq!(back["input"], json!({ "command": "npm test" }));
    let offered: Vec<&str> = back["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|offer| offer["choice"].as_str().unwrap())
        .collect();
    assert_eq!(offered, ["allow", "deny"]);
    assert!(answer(&after, &id, "restored:p1", Choice::Cancel, None).is_err());

    answer(&after, &id, "restored:p1", Choice::Allow, None).unwrap();
    // The same call asked again goes through without asking; the one after
    // it is asked of the user.
    let events = heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked" && event["request"] == "p3"
    });
    let answers: Vec<(&str, &str, bool)> = events
        .iter()
        .filter(|event| event["type"] == "answered")
        .map(|event| {
            (
                event["request"].as_str().unwrap(),
                event["choice"].as_str().unwrap(),
                event.get("by").is_some(),
            )
        })
        .collect();
    assert_eq!(
        answers,
        [("restored:p1", "allow", false), ("p2", "allow", false)]
    );
    let said = said_to(&dir);
    let last = said.last().unwrap();
    assert!(
        last.contains("request to use Bash waited for my answer"),
        "{last}"
    );
    assert!(last.contains("npm test"), "{last}");
    assert!(
        last.ends_with("I allow it. Make the same call again."),
        "{last}"
    );
    let allowed = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(allowed.contains(r#""request_id":"p2""#) && allowed.contains(r#""behavior":"allow""#));
    let file = crate::kept_asks::path(home.path());
    let kept: Vec<String> = crate::kept_asks::kept(&file, "conv-allow")
        .iter()
        .filter_map(|event| asked_by(event).map(str::to_string))
        .collect();
    assert_eq!(
        kept,
        ["p3"],
        "the request asked of the user is kept, not the ones answered"
    );
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
    assert!(
        crate::kept_asks::kept(&file, "conv-allow").is_empty(),
        "a stop lets go"
    );
}

/// A request of `npm test` under the id `id` that suggests to remember
/// `rule`, or nothing.
fn asks_to_test_with(id: &str, rule: Option<&str>) -> String {
    let suggestions: Vec<Value> = rule
        .iter()
        .map(|rule| {
            json!({
                "type": "addRules",
                "rules": [{ "toolName": "Bash", "ruleContent": rule }],
                "behavior": "allow",
                "destination": "localSettings",
            })
        })
        .collect();
    format!(
        "say {}",
        json!({ "type": "control_request", "request_id": id, "request": {
            "subtype": "can_use_tool",
            "tool_name": "Bash",
            "input": { "command": "npm test" },
            "tool_use_id": format!("call-{id}"),
            "permission_suggestions": suggestions,
        }})
    )
}

/// What the core answered by itself, as the choice and the rules sent to
/// the agent, once the user allowed `choice` for a restored request that
/// remembers `npm test` and the same call is asked again with `again`.
/// None where the user is asked.
fn allowed_again(label: &str, choice: Choice, again: Option<&str>) -> Option<(String, Value)> {
    let first = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        &asks_to_test_with("p1", Some("npm test")),
        "drain",
    ]
    .join("\n");
    let second = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        &asks_to_test_with("p2", again),
        // A call of its own, so the end of what p2 leads to is seen.
        r#"say {"type":"control_request","request_id":"p3","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"},"tool_use_id":"call-3"}}"#,
        "drain",
    ]
    .join("\n");
    let dir = two_runs(label, &first, &second);
    let home = Scratch::new(&format!("{label}-home"));
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());
    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, label, false, &before, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    let message = uuid::Uuid::new_v4().to_string();
    send(&before, &id, &message, "test it", &[]).unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    stop_all(&before);
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, label, true, &after, &recorder);
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    answer(&after, &id, "restored:p1", choice, None).unwrap();
    let events = heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked" && event["request"] == "p3"
    });
    let answered = events
        .iter()
        .find(|event| event["type"] == "answered" && event["request"] == "p2")
        .map(|event| event["choice"].as_str().unwrap().to_string());
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
    let told = std::fs::read_to_string(dir.join("stdin"))
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| {
            line["response"]["request_id"] == "p2"
                && line["response"]["response"]["behavior"] == "allow"
        });
    assert_eq!(answered.is_some(), told.is_some());
    answered.map(|choice| {
        let rules = &told.unwrap()["response"]["response"]["updatedPermissions"];
        (choice, rules.clone())
    })
}

#[test]
fn a_choice_kept_over_a_restart_remembers_only_what_the_user_saw() {
    for (label, choice, name) in [
        ("kept-session", Choice::AllowSession, "allowSession"),
        ("kept-always", Choice::AllowAlways, "allowAlways"),
    ] {
        let (same, rules) = allowed_again(&format!("{label}-same"), choice, Some("npm test"))
            .expect("the same offer takes the same choice");
        assert_eq!(same, name);
        assert_eq!(rules[0]["rules"][0]["ruleContent"], "npm test");

        let (broader, rules) = allowed_again(&format!("{label}-broader"), choice, Some("npm:*"))
            .expect("the call itself was allowed");
        assert_eq!(broader, "allow", "a broader rule is not given");
        assert!(!rules.to_string().contains("npm:*"), "{rules}");

        let (alone, _) = allowed_again(&format!("{label}-alone"), choice, None)
            .expect("the call itself was allowed");
        assert_eq!(alone, "allow");
    }
}

#[test]
fn a_message_moves_on_from_a_permission_cut_off_and_a_stop_keeps_a_question() {
    let first = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_TO_TEST,
        "drain",
    ]
    .join("\n");
    let second = [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        DONE,
        ASKS_COLOUR,
        "drain",
    ]
    .join("\n");
    let dir = two_runs("kept-moved-on", &first, &second);
    let home = Scratch::new("kept-moved-on-home");
    let (recorder, waits) = (Arc::new(Recorder::default()), Waits::default());
    let file = crate::kept_asks::path(home.path());

    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(&dir, &home, "conv-on", false, &before, &recorder);
    heard(&recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &before,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "test it",
        &[],
    )
    .unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    stop_all(&before);
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-on", true, &after, &recorder);
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    send(
        &after,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "never mind that, ask me instead",
        &[],
    )
    .unwrap();
    let events = heard(&recorder, &waits, &id, |event| event["type"] == "withdrawn");
    assert_eq!(events.last().unwrap()["request"], "restored:p1");
    assert!(!events.iter().any(|event| event["type"] == "answered"));
    let events = heard(&recorder, &waits, &id, |event| {
        event["type"] == "questionAsked"
    });
    assert!(events.last().unwrap().get("beforeRestart").is_none());
    assert_eq!(crate::kept_asks::kept(&file, "conv-on").len(), 1);
    // A requested stop keeps the question for the next run.
    stop_requested(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
    assert_eq!(crate::kept_asks::kept(&file, "conv-on").len(), 1);
}

/// The first run's scenario: a turn that asks to run `npm test` as `p1`,
/// and waits.
fn asks_to_test_first() -> String {
    [
        READY,
        r#"expect "type":"user""#,
        TAKE,
        INIT,
        ASKS_TO_TEST,
        "drain",
    ]
    .join("\n")
}

/// Runs a first core until its session waits on `p1`, then ends it.
fn cut_off_asking(dir: &Scratch, home: &Scratch, conversation: &str, recorder: &Arc<Recorder>) {
    let waits = Waits::default();
    let before = Arc::new(Sessions::with_deadlines(short_graces()));
    let id = run_at_home(dir, home, conversation, false, &before, recorder);
    heard(recorder, &waits, &id, |event| event["type"] == "ready");
    send(
        &before,
        &id,
        &uuid::Uuid::new_v4().to_string(),
        "test it",
        &[],
    )
    .unwrap();
    heard(recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked"
    });
    stop_all(&before);
    heard(recorder, &waits, &id, |event| event["type"] == "ended");
}

#[test]
fn a_new_request_under_a_restored_requests_old_id_is_another_request() {
    // The next process numbers its requests afresh, so it asks under the
    // old request's id for another call.
    let second = [
        READY,
        r#"say {"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"rm -rf build"},"tool_use_id":"call-9"}}"#,
        "drain",
    ]
    .join("\n");
    let dir = two_runs("kept-same-id", &asks_to_test_first(), &second);
    let home = Scratch::new("kept-same-id-home");
    let recorder = Arc::new(Recorder::default());
    cut_off_asking(&dir, &home, "conv-same", &recorder);
    let file = crate::kept_asks::path(home.path());

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-same", true, &after, &recorder);
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked" && event["request"] == "p1"
    });
    let open: Vec<(String, String)> = snapshot(&after, &id)
        .unwrap()
        .requests
        .iter()
        .map(|asked| {
            let asked = serde_json::to_value(asked).unwrap();
            (
                asked["request"].as_str().unwrap().to_string(),
                asked["input"]["command"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        open,
        [
            ("restored:p1".to_string(), "npm test".to_string()),
            ("p1".to_string(), "rm -rf build".to_string()),
        ]
    );
    let kept: Vec<String> = crate::kept_asks::kept(&file, "conv-same")
        .iter()
        .filter_map(|event| asked_by(event).map(str::to_string))
        .collect();
    assert_eq!(kept, ["restored:p1", "p1"], "both are kept");

    // Allowing the restored one tells the agent in a message and leaves
    // the live request with the same old id unanswered.
    answer(&after, &id, "restored:p1", Choice::Allow, None).unwrap();
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "answered" && event["request"] == "restored:p1"
    });
    let said = said_once(&dir, 2);
    assert!(said.last().unwrap().contains("npm test"), "{said:?}");
    let written = std::fs::read_to_string(dir.join("stdin")).unwrap();
    assert!(
        !written.contains(r#""request_id":"p1""#),
        "nothing answers the live p1: {written}"
    );
    let open: Vec<String> = snapshot(&after, &id)
        .unwrap()
        .requests
        .iter()
        .filter_map(|asked| asked_by(asked).map(str::to_string))
        .collect();
    assert_eq!(open, ["p1"]);
    let kept: Vec<String> = crate::kept_asks::kept(&file, "conv-same")
        .iter()
        .filter_map(|event| asked_by(event).map(str::to_string))
        .collect();
    assert_eq!(kept, ["p1"]);
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
}

#[test]
fn a_restored_request_answered_from_two_windows_at_once_is_answered_once() {
    let second = [READY, "drain"].join("\n");
    let dir = two_runs("kept-twice", &asks_to_test_first(), &second);
    let home = Scratch::new("kept-twice-home");
    let recorder = Arc::new(Recorder::default());
    cut_off_asking(&dir, &home, "conv-twice", &recorder);

    let after = Arc::new(Sessions::with_deadlines(short_graces()));
    let waits = Waits::default();
    let id = run_at_home(&dir, &home, "conv-twice", true, &after, &recorder);
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "permissionAsked" && event["request"] == "restored:p1"
    });
    const WINDOWS: usize = 8;
    let start = Arc::new(std::sync::Barrier::new(WINDOWS));
    let answers: Vec<_> = (0..WINDOWS)
        .map(|_| {
            let (after, id, start) = (Arc::clone(&after), id.clone(), Arc::clone(&start));
            std::thread::spawn(move || {
                start.wait();
                answer(&after, &id, "restored:p1", Choice::Deny, None)
            })
        })
        .collect();
    let took = answers
        .into_iter()
        .map(|window| window.join().unwrap())
        .filter(Result::is_ok)
        .count();
    assert_eq!(took, 1, "one answer is taken");
    heard(&recorder, &waits, &id, |event| {
        event["type"] == "answered" && event["request"] == "restored:p1"
    });
    let told: Vec<Value> = recorder
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, payload)| {
            name == INTEGRATED_EVENT && payload["id"] == id.as_str() && payload["type"] == "message"
        })
        .map(|(_, payload)| payload["message"].clone())
        .collect();
    assert_eq!(told.len(), 1, "one message tells the agent: {told:?}");
    stop(&after, &id).unwrap();
    heard(&recorder, &waits, &id, |event| event["type"] == "ended");
}

/// What the stand-in in `dir` read of the user, once it has read `count`
/// messages.
fn said_once(dir: &Scratch, count: usize) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        let said = said_to(dir);
        if said.len() >= count {
            return said;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the stand-in read only {said:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn claude_session_opens_a_present_app_call_with_a_text_result() {
    let args = json!({"resource":{"uri":"ui://demo/app","mimeType":"text/html;profile=mcp-app","text":"<button>View</button>"},"arguments":{"n":3}});
    let answer = crate::mcp_apps::present(&args).unwrap();
    let scenario=[
        READY, r#"expect "type":"user""#, TAKE, INIT,
        &format!("say {}",json!({"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"c","name":"mcp__chord__present_app","input":args}]},"parent_tool_use_id":null})),
        &format!("say {}",json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c","content":answer["content"][0]["text"]}]},"parent_tool_use_id":null})),
        DONE, "drain",
    ].join("\n");
    let h = start("present-app", &scenario);
    h.until_type("ready");
    h.send("show");
    let events = h.until_type("turnEnded");
    let app = events.iter().find(|e| e["type"] == "mcpApp").unwrap();
    let view = control(
        &h.sessions,
        &h.id,
        &Control::McpApp {
            token: app["token"].as_str().unwrap().into(),
            action: json!("read"),
        },
    )
    .unwrap();
    assert_eq!(view["input"]["n"], 3);
    assert_eq!(view["tools"], json!([]));
    h.stop();
}
