//! Integrated sessions of an ACP agent end to end, against a stand-in for
//! it.
//!
//! The stand-in is a shell script on a PATH of its own, under the name of
//! the profile's binary, that plays a scenario a step a line as the
//! stand-ins for Claude Code and Codex do: `say` writes a line to its
//! stdout, `expect` reads its stdin until a line holds the given text,
//! `reply` writes a line with `@ID@` replaced by the id of the request last
//! expected, `has` ends with code 1 unless the line last expected holds
//! the given text, `sleep`, `exit` and `die` do what they say, `err` writes to
//! stderr, and `drain` reads until stdin closes. It writes its arguments,
//! its environment and every line it read beside the scenario.
//!
//! Its messages are those `agy acp` 1.5.20 wrote when run by hand, cut
//! down, and those ACP's published v1 schema describes where `agy` was not
//! seen to send them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::contract::{CheckedAcp, Log};
use super::*;
use crate::antigravity_acp::ANTIGRAVITY_ACP;
use crate::events::testing::{Recorder, Waits};
use crate::integrated::{
    control, send, start, stop, Control, Deadlines, Launch, Sessions, INTEGRATED_EVENT,
};
use crate::scratch::Scratch;

pub(crate) const STAND_IN: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "$(basename "$0") 0.2.5"; exit 0; fi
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
    "has "*) case "$got" in *"${step#has }"*) ;; *) exit 1 ;; esac ;;
    "sleep "*) sleep "${step#sleep }" ;;
    "exit "*) exit "${step#exit }" ;;
    "pad "*)
      rest=${step#pad }
      n=${rest%% *}
      line=${rest#* }
      printf '%s' "${line%%@PAD@*}"
      head -c "$n" /dev/zero | tr '\0' x
      printf '%s\n' "${line#*@PAD@}" ;;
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
    start_args: None,
    env: &[],
    busy: Busy::Aborts,
    uses: Uses {
        resume: true,
        load: true,
        close: true,
        fork: true,
    },
    meta: Meta {
        system_prompt_append: None,
        tier: None,
    },
    ..crate::antigravity_acp::ANTIGRAVITY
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

/// The config options as `agy` gives them, its models cut down to two:
/// Carbon takes no extra effort.
fn config(model: &str, effort: &str, mode: &str) -> String {
    let efforts = if model == "gemini-4-carbon" {
        r#"{"value":"low","name":"Low"},{"value":"medium","name":"Medium"},{"value":"high","name":"High"}"#
    } else {
        r#"{"value":"low","name":"Low"},{"value":"medium","name":"Medium"},{"value":"high","name":"High"},{"value":"xhigh","name":"Extra"}"#
    };
    format!(
        r#"[{{"id":"model","name":"Model","category":"model","type":"select","currentValue":"{model}","options":[{{"value":"gemini-4-neon","name":"Gemini 4 Neon"}},{{"value":"gemini-4-carbon","name":"Gemini 4 Carbon"}}]}},{{"id":"thought_level","name":"Thinking Level","category":"thought_level","type":"select","currentValue":"{effort}","options":[{efforts}]}},{{"id":"mode","name":"Mode","category":"mode","type":"select","currentValue":"{mode}","options":[{{"value":"default","name":"Default"}},{{"value":"accept-edits","name":"Accept edits"}},{{"value":"auto","name":"Auto"}},{{"value":"plan","name":"Plan"}}]}}]"#
    )
}

/// The answer to `session/new`, `session/resume` or `session/load`, as
/// `agy` gives it, its lists cut down: a new or resumed session is on
/// Neon, high and Default.
fn session_result() -> String {
    format!(
        r#"{{"sessionId":"{SESSION}","modes":{{"currentModeId":"default","availableModes":[{{"id":"default","name":"Default"}},{{"id":"plan","name":"Plan"}}]}},"configOptions":{}}}"#,
        config("gemini-4-neon", "high", "default")
    )
}

/// The answer to a change of a setting, as `agy` gives it: the options
/// whole.
fn configured(model: &str, effort: &str, mode: &str) -> String {
    [
        r#"expect "method":"session/set_config_option""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","result":{{"configOptions":{}}},"id":@ID@}}"#,
            config(model, effort, mode)
        ),
    ]
    .join("\n")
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

/// A conversation of one turn, for the suite every harness is run through,
/// played by an agent that speaks ACP and offers no more than loading a
/// conversation: the stand-in under `binary` in `dir` with a scenario that
/// opens, takes one message, ends its turn and reads until it is stopped,
/// and the environment that finds them. It ends at once unless it was asked
/// to load the session it was `given`, and to put the session on the model
/// and in the mode given, both of which it offers and opens on neither. A
/// model it is handed and does not tell the agent is one the agent does not
/// offer, so the agent cannot be put on it.
pub(crate) fn one_turn(
    dir: &std::path::Path,
    binary: &str,
    given: &crate::harness_conformance::Given,
) -> HashMap<String, String> {
    played(dir, binary, given, true)
}

/// The same conversation, played by an agent that offers no mode at all,
/// as Grok Build's ACP agent offers none: it says no modes and no mode
/// option, and is put in no mode, whatever it was given.
pub(crate) fn one_turn_without_modes(
    dir: &std::path::Path,
    binary: &str,
    given: &crate::harness_conformance::Given,
) -> HashMap<String, String> {
    played(dir, binary, given, false)
}

fn played(
    dir: &std::path::Path,
    binary: &str,
    given: &crate::harness_conformance::Given,
    modes: bool,
) -> HashMap<String, String> {
    let opens = match given.resume {
        None => r#"expect "method":"session/new""#.to_string(),
        Some(_) => [
            r#"expect "method":"session/"#,
            r#"has "method":"session/load""#,
            &format!(r#"has "sessionId":"{SESSION}""#),
        ]
        .join("\n"),
    };
    // It opens on a model and a mode other than those given, and offers
    // both.
    let model = given.model.unwrap_or("gemini-4-neon");
    let mode = given.mode.unwrap_or("default");
    let opening_model = match given.model {
        Some("gemini-4-neon") => "gemini-4-carbon",
        _ => "gemini-4-neon",
    };
    let opening_mode = match given.mode {
        Some("default") => "plan",
        _ => "default",
    };
    let offering = |current_model: &str, current_mode: &str| {
        let mut options = config(current_model, "high", current_mode);
        if !options.contains(&format!(r#""value":"{model}""#)) {
            options = options.replace(
                r#"{"value":"gemini-4-carbon","name":"Gemini 4 Carbon"}]"#,
                &format!(r#"{{"value":"gemini-4-carbon","name":"Gemini 4 Carbon"}},{{"value":"{model}","name":"{model}"}}]"#),
            );
        }
        if !options.contains(&format!(r#""value":"{mode}""#)) {
            options = options.replace(
                r#"{"value":"plan","name":"Plan"}]"#,
                &format!(
                    r#"{{"value":"plan","name":"Plan"}},{{"value":"{mode}","name":"{mode}"}}]"#
                ),
            );
        }
        if modes {
            return options;
        }
        let at = options
            .find(r#",{"id":"mode""#)
            .expect("the mode option follows the others");
        format!("{}]", &options[..at])
    };
    let set = |id: &str, value: &str, then: String| {
        [
            r#"expect "method":"session/"#.to_string(),
            r#"has "method":"session/set_config_option""#.to_string(),
            format!(r#"has "configId":"{id}""#),
            format!(r#"has "value":"{value}""#),
            format!(r#"reply {{"jsonrpc":"2.0","result":{{"configOptions":{then}}},"id":@ID@}}"#),
        ]
        .join("\n")
    };
    let said_modes = if modes {
        format!(
            r#""modes":{{"currentModeId":"{opening_mode}","availableModes":[{{"id":"default","name":"Default"}},{{"id":"plan","name":"Plan"}}]}},"#
        )
    } else {
        String::new()
    };
    let mut scenario = vec![
        handshake(LOAD_ONLY_CAPS),
        opens,
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{{"sessionId":"{SESSION}",{said_modes}"configOptions":{}}}}}"#,
            offering(opening_model, opening_mode)
        ),
    ];
    let mut now_model = opening_model;
    if given.model.is_some() {
        now_model = model;
        scenario.push(set("model", model, offering(model, opening_mode)));
    }
    if given.mode.is_some() && modes {
        scenario.push(set("mode", mode, offering(now_model, mode)));
    }
    scenario.extend([
        prompted(),
        chunk("agent_message_chunk", "Done"),
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"stopReason":"end_turn"}}"#.to_string(),
        "drain".to_string(),
    ]);
    let scenario = scenario.join("\n");
    let scenario = match given.resume {
        Some(id) => scenario.replace(SESSION, id),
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
            "FAKE_ACP_SCENARIO".to_string(),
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
    /// Every line each side wrote, held to ACP's schema.
    log: Arc<Mutex<Log>>,
    /// Whether the scenario writes what is not ACP's on purpose.
    off_protocol: bool,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let log = self.log.lock().unwrap();
        assert!(
            log.broken.is_empty(),
            "lines the driver wrote that are not ACP's:\n{}",
            log.broken.join("\n")
        );
        assert!(
            self.off_protocol || log.heard_broken.is_empty(),
            "lines the stand-in wrote that are not ACP's:\n{}",
            log.heard_broken.join("\n")
        );
    }
}

fn start_on(
    name: &str,
    protocol: &'static Acp,
    scenario: &str,
    adjust: impl FnOnce(&mut Launch),
) -> Harness {
    start_heard(name, protocol, scenario, adjust, |recorder, _| recorder)
}

/// Starts a session as [`start_on`] does, its events going out through
/// the sink `heard` makes of the recorder and the sessions.
fn start_heard(
    name: &str,
    protocol: &'static Acp,
    scenario: &str,
    adjust: impl FnOnce(&mut Launch),
    heard: impl FnOnce(Arc<Recorder>, &Arc<Sessions>) -> Arc<dyn crate::events::Sink>,
) -> Harness {
    start_at(name, protocol, scenario, None, adjust, heard)
}

fn start_at(
    name: &str,
    protocol: &'static Acp,
    scenario: &str,
    home: Option<&Path>,
    adjust: impl FnOnce(&mut Launch),
    heard: impl FnOnce(Arc<Recorder>, &Arc<Sessions>) -> Arc<dyn crate::events::Sink>,
) -> Harness {
    let dir = Arc::new(Scratch::new(&format!("acp-{name}")));
    crate::executable::write(dir.join("agy"), STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario).unwrap();
    let vars = HashMap::from([
        ("SHELL".to_string(), "/bin/sh".to_string()),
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
    // A stand-in that has to work through the rest of its scenario once its
    // stdin closes can take longer than the real grace on a loaded machine,
    // and a stand-in killed there does not end cleanly.
    let sessions = Arc::new(Sessions::with_deadlines(Deadlines {
        stop_grace: std::time::Duration::from_secs(120),
        ..Deadlines::default()
    }));
    // A session given Chord's tools, which tells nothing of them.
    let server = dir.join("chord-remote");
    let mut launch = Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &dir,
        env: &vars,
        session: None,
        token: Some("the-token"),
        resume: false,
        model: None,
        mode: None,
        effort: None,
        config_dir: None,
        tool_server: Some(&server),
        orchestrator: false,
        instructions: None,
        start_only: false,
        resume_at: None,
        fork: None,
        reads_only: false,
        home,
        start: &crate::adapter::NO_START,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    adjust(&mut launch);
    let log = Arc::new(Mutex::new(Log::default()));
    let checked = CheckedAcp {
        acp: protocol,
        log: Arc::clone(&log),
    };
    let started = start(
        heard(recorder.clone(), &sessions),
        Arc::clone(&sessions),
        &checked,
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
        log,
        off_protocol: false,
    }
}

fn begin(name: &str, scenario: &str) -> Harness {
    start_on(name, &ANTIGRAVITY_ACP, scenario, |_| {})
}

impl Harness {
    /// Lets the driver answer under ids the scenario sends wrong on
    /// purpose, before the prompt that starts them.
    fn unasked(&self, ids: &[&str]) {
        let mut log = self.log.lock().unwrap();
        log.unasked.extend(ids.iter().map(|id| (*id).to_string()));
    }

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

/// An event as the session said it, without its place among the session's events.
fn without_seq(payload: &Value) -> Value {
    let mut event = payload.clone();
    event.as_object_mut().unwrap().remove("seq");
    event
}

/// Which of the session's requests an event is of, by the number its id
/// ends in.
fn ask_number(event: &Value) -> Option<u32> {
    let request = event["request"].as_str()?.strip_prefix("acp-ask-")?;
    request.rsplit_once('-')?.1.parse().ok()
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

    // What the client said: no file system and no terminal offered but
    // forms, the conversation opened in the session's folder, the message
    // as text.
    let init = &h.sent("initialize")[0];
    assert_eq!(init["jsonrpc"], "2.0");
    assert_eq!(init["params"]["protocolVersion"], 1);
    assert_eq!(
        init["params"]["clientCapabilities"],
        json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "elicitation": {"form": {}}})
    );
    let new = &h.sent("session/new")[0];
    // The folder goes by its resolved path, which a link in the scratch
    // folder's own would otherwise not be.
    let resolved = dunce::canonicalize(&*h.dir).unwrap();
    assert_eq!(new["params"]["cwd"], resolved.to_string_lossy().to_string());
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
        dunce::canonicalize(&*h.dir)
            .unwrap()
            .to_string_lossy()
            .to_string()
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
fn offered_commands_wake_a_waiter_and_go_together_after_the_running_turn() {
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "Working"),
        r#"expect "method":"session/cancel""#.to_string(),
        stopped(PROMPT, "cancelled"),
        prompted(),
        chunk("agent_message_chunk", "Continuing"),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("offered", &scenario);
    h.until_type("ready");
    h.send("Start");
    h.until_type("text");
    for text in ["printf 'head%040000dtail' 0", "echo failed >&2; exit 17"] {
        let id = uuid::Uuid::new_v4().to_string();
        crate::integrated::run(&h.sessions, &h.id, &id, text, true).unwrap();
        let events = h.until(|e| e["command"] == id && e["state"] == "done");
        // The window wakes a waiting agent on this event.
        assert_eq!(events.last().unwrap()["error"], Value::Null);
    }
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until(|e| e["type"] == "turnEnded" && e["outcome"] == "done");
    assert_eq!(of_type(&events, "message").len(), 1);
    let turns = of_type(&events, "turnStarted");
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1]["messages"], json!([]));
    h.stop();
    let prompts = h.sent("session/prompt");
    assert_eq!(prompts.len(), 2);
    let prompt = &prompts[1]["params"]["prompt"];
    let first = prompt[0]["text"].as_str().unwrap();
    assert!(first.contains("head000") && first.contains("000tail"));
    assert!(first.contains("lines truncated") && first.len() < 31_000);
    let second = prompt[1]["text"].as_str().unwrap();
    assert!(second.contains("failed") && second.contains("17"));
}

#[test]
fn waiting_results_survive_a_stop_and_go_once_on_resume() {
    let home = Scratch::new("acp-quit");
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "Working"),
        closed(),
    ]
    .join("\n");
    let h = with_home("waiting-command", &scenario, &home, false);
    h.send("Start");
    h.until_type("text");
    for offered in [false, true] {
        let id = uuid::Uuid::new_v4().to_string();
        crate::integrated::run(
            &h.sessions,
            &h.id,
            &id,
            if offered {
                "echo offered"
            } else {
                "echo typed"
            },
            offered,
        )
        .unwrap();
        h.until(|e| e["command"] == id && e["state"] == "done");
    }
    h.stop();
    assert_eq!(h.sent("session/prompt").len(), 1);
    let resumed = resume_commands(&home, true);
    let prompts = resumed.sent("session/prompt");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].to_string().contains("echo offered"));
    assert!(prompts[1].to_string().contains("echo typed"));
    assert_eq!(prompts[1]["params"]["prompt"][1]["text"], "Continue");
    assert!(results::load(&result_file(&home)).unwrap().is_empty());
}

fn result_file(home: &Path) -> PathBuf {
    results::file(home, crate::antigravity_acp::ANTIGRAVITY.name, SESSION)
}

fn with_home(name: &str, scenario: &str, home: &Path, resume: bool) -> Harness {
    let h = start_at(
        name,
        &ANTIGRAVITY_ACP,
        scenario,
        Some(home),
        |launch| {
            launch.token = None;
            launch.mode = Some("default");
            launch.resume = resume;
            launch.session = resume.then_some(SESSION);
        },
        |recorder, _| recorder,
    );
    h.until_type("ready");
    h
}

fn resume_commands(home: &Path, offered: bool) -> Harness {
    let mut scenario = vec![
        handshake(AGY_CAPS),
        r#"expect "method":"session/resume""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#,
            session_result()
        ),
        prompted(),
        stopped(PROMPT, "end_turn"),
    ];
    if offered {
        scenario.extend([prompted(), stopped(SECOND_PROMPT, "end_turn")]);
    }
    scenario.push(closed());
    let h = with_home("resume-command", &scenario.join("\n"), home, true);
    if offered {
        h.until_type("turnEnded");
    }
    h.send("Continue");
    h.until_type("turnEnded");
    h.stop();
    h
}

#[test]
fn an_idle_stop_keeps_a_typed_result_for_the_next_message() {
    let home = Scratch::new("acp-idle");
    let h = with_home(
        "idle-command",
        &[opened(), "drain".into()].join("\n"),
        &home,
        false,
    );
    let id = uuid::Uuid::new_v4().to_string();
    crate::integrated::run(&h.sessions, &h.id, &id, "echo built", false).unwrap();
    h.until(|e| e["command"] == id && e["state"] == "done");
    assert_eq!(results::load(&result_file(&home)).unwrap().len(), 1);
    assert!(crate::integrated::stop_idle(&h.sessions, &h.id, SESSION));
    h.until_type("ended");
    let core = crate::Core::in_home(Arc::new(Recorder::default()), home.to_path_buf());
    for read in [
        crate::Core::integrated_history,
        crate::Core::integrated_history_apart,
    ] {
        let history = read(&core, "antigravity", &h.dir, None, SESSION, None)
            .unwrap()
            .unwrap();
        assert!(history.items.iter().any(|said| matches!(&said.event,
            Event::Command { command, output: Some(output), .. } if command == &id && output.trim() == "built"
        )));
    }
    let resumed = resume_commands(&home, false);
    let prompts = resumed.sent("session/prompt");
    assert!(prompts[0]["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .contains("echo built"));
    assert_eq!(prompts[0]["params"]["prompt"][1]["text"], "Continue");
}

#[test]
fn a_move_armed_while_an_offered_command_runs_carries_the_result() {
    let home = Scratch::new("acp-move");
    let h = with_home(
        "move-command",
        &[opened(), "drain".into()].join("\n"),
        &home,
        false,
    );
    let id = uuid::Uuid::new_v4().to_string();
    crate::integrated::run(
        &h.sessions,
        &h.id,
        &id,
        "while [ ! -e gate ]; do sleep 0.05; done; echo built",
        true,
    )
    .unwrap();
    h.until(|e| e["command"] == id && e["state"] == "running");
    let mut saved = vec![];
    let mut freeze = || {
        crate::integrated::moving::freeze(&h.sessions, &h.id, "claim", false, false, |queue, _| {
            saved = queue;
            Ok(())
        })
        .unwrap()
    };
    assert!(!freeze());
    std::fs::write(h.dir.join("gate"), "").unwrap();
    h.until(|e| e["command"] == id && e["state"] == "done");
    assert!(freeze());
    h.until_type("ended");
    assert!(h.sent("session/prompt").is_empty());
    assert_eq!(saved.len(), 1);
    let there = Scratch::new("acp-destination");
    let take = || {
        crate::held_moves::take_transfer(
            &there,
            "token",
            crate::antigravity_acp::ANTIGRAVITY.name,
            SESSION,
            "claim",
            &saved,
        )
        .unwrap()
    };
    take();
    assert!(crate::held_moves::queued(&there, "token")
        .unwrap()
        .is_empty());
    let resumed = resume_commands(&there, true);
    assert!(resumed.sent("session/prompt")[0]
        .to_string()
        .contains("built"));
    take();
    assert!(results::load(&result_file(&there)).unwrap().is_empty());
}

#[test]
fn a_move_at_a_permission_carries_typed_and_offered_results() {
    let home = Scratch::new("acp-asking");
    let scenario = [
        opened(),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        "drain".into(),
    ]
    .join("\n");
    let h = with_home("asking", &scenario, &home, false);
    let initial = uuid::Uuid::new_v4().to_string();
    crate::integrated::run(&h.sessions, &h.id, &initial, "echo initial", false).unwrap();
    h.until(|event| event["command"] == initial && event["state"] == "done");
    h.send("Start");
    h.asked("permissionAsked", 1);
    assert!(results::load(&result_file(&home)).unwrap().is_empty());
    for (line, offered) in [("echo typed", false), ("echo offered", true)] {
        let id = uuid::Uuid::new_v4().to_string();
        crate::integrated::run(&h.sessions, &h.id, &id, line, offered).unwrap();
        h.until(|event| event["command"] == id && event["state"] == "done");
    }
    let there = Scratch::new("acp-asking-there");
    assert!(crate::integrated::moving::freeze(
        &h.sessions,
        &h.id,
        "claim",
        false,
        false,
        |queue, requests| {
            assert_eq!(requests.len(), 1);
            assert_eq!(queue.len(), 2);
            crate::held_moves::take_transfer(
                &there,
                "token",
                "antigravity",
                SESSION,
                "claim",
                &queue,
            )
        }
    )
    .unwrap());
    h.until_type("ended");
    assert_eq!(h.sent("session/prompt").len(), 1);
    let resumed = resume_commands(&there, true);
    let prompts = resumed.sent("session/prompt");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].to_string().contains("echo offered"));
    assert!(prompts[1].to_string().contains("echo typed"));
    assert!(results::load(&result_file(&there)).unwrap().is_empty());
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
        // The usage `agy` gave for a turn steered as its tool ran: the
        // first prompt's is its first model call's alone, and the second's
        // the two calls after it. Each is a part of the turn's, not a
        // running total.
        format!(
            r#"say {{"jsonrpc":"2.0","result":{{"stopReason":"end_turn","usage":{{"inputTokens":9276,"outputTokens":256,"cachedReadTokens":0,"cachedWriteTokens":0,"thoughtTokens":204,"totalTokens":9532}}}},"id":{PROMPT}}}"#
        ),
        chunk("agent_message_chunk", " and second"),
        format!(
            r#"say {{"jsonrpc":"2.0","result":{{"stopReason":"end_turn","usage":{{"inputTokens":4850,"outputTokens":1556,"cachedReadTokens":16334,"cachedWriteTokens":0,"thoughtTokens":1540,"totalTokens":22740}}}},"id":{SECOND_PROMPT}}}"#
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
    // Both prompts' usage, each token once, the cache among the input.
    assert_eq!(
        ended[0]["usage"],
        json!({"inputTokens": 9276 + 4850 + 16334, "cachedTokens": 16334, "outputTokens": 256 + 1556, "reasoningTokens": 204 + 1540})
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
    let id = uuid::Uuid::new_v4().to_string();
    crate::integrated::run(&h.sessions, &h.id, &id, "echo offered", true).unwrap();
    h.until(|event| event["command"] == id && event["state"] == "done");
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
    assert!(prompts[1]["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .contains("echo offered"));
    assert_eq!(prompts[1]["params"]["prompt"][1]["text"], "Second");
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
    let mut h = begin("unknown", &scenario);
    // An update kind the schema does not have is not ACP's.
    h.off_protocol = true;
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

/// A line of the agent's longer than the session reads, under test, with
/// `@PAD@` in it put as that many letters.
fn padded(line: &str) -> String {
    let say = line.strip_prefix("say ").expect("a line the agent says");
    format!("pad {} {say}", 1024 * 1024 + 16)
}

#[test]
fn a_line_longer_than_the_bound_is_skipped_and_the_turn_goes_on() {
    let scenario = [
        opened(),
        prompted(),
        padded(&chunk("agent_message_chunk", "@PAD@")),
        // agy writes a request's id last, after the part that is skipped.
        padded(
            &permission("7", RUN_SLEEP, AGY_OPTIONS)
                .replace(r#""title":"sleep 12""#, r#""title":"@PAD@""#),
        ),
        r#"expect "id":"7""#.to_string(),
        chunk("agent_message_chunk", "after"),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("too-long", &scenario);
    // The request is in the line skipped, so the check never sees it.
    h.unasked(&["7"]);
    h.until_type("ready");
    h.send("Go");
    let events = h.until_type("turnEnded");
    assert_eq!(events.last().unwrap()["outcome"], "done", "{events:#?}");
    let errors = of_type(&events, "error");
    assert_eq!(errors.len(), 2, "{events:#?}");
    for error in errors {
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("longer than 1 MiB"),
            "{error}"
        );
    }
    assert!(of_type(&events, "permissionAsked").is_empty());
    assert_eq!(
        h.answers()["7"]["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    assert!(of_type(&events, "text")
        .iter()
        .any(|event| event["text"].as_str().unwrap().contains("after")));
    assert!(h.sessions.holds(&h.id));
    h.stop();
}

#[test]
fn the_agent_exiting_mid_turn_or_mid_permission_ends_the_turn_and_the_session() {
    for (name, code, asks) in [("exits-turn", 1, false), ("exits-asking", 0, true)] {
        let mut scenario = vec![opened(), prompted(), chunk("agent_message_chunk", "half")];
        if asks {
            scenario.push(permission("1", RUN_SLEEP, AGY_OPTIONS));
        }
        scenario.push(format!("exit {code}"));
        let h = begin(name, &scenario.join("\n"));
        h.until_type("ready");
        h.send("Go");
        if asks {
            h.asked("permissionAsked", 1);
        }
        let events = h.until_type("ended");
        let ended = of_type(&events, "turnEnded");
        assert_eq!(ended.len(), 1, "{name}: {:?}", kinds(&events));
        assert_eq!(ended[0]["outcome"], "failed", "{name}");
        if asks {
            let withdrawn = of_type(&events, "withdrawn");
            assert_eq!(withdrawn.len(), 1, "{name}: {:?}", kinds(&events));
            assert_eq!(withdrawn[0]["request"], h.key(1));
            assert!(
                crate::integrated::answer(&h.sessions, &h.id, &h.key(1), Choice::Allow, None)
                    .is_err()
            );
        }
        // An exit with 0 is a clean one, which says nothing beyond the
        // failed turn.
        let errors = of_type(&events, "error");
        assert_eq!(
            errors.len(),
            usize::from(code != 0),
            "{name}: {:?}",
            kinds(&events)
        );
        if code != 0 {
            assert!(errors[0]["message"]
                .as_str()
                .unwrap()
                .contains(&format!("ended with code {code}")));
        }
        assert_eq!(events.last().unwrap()["clean"], code == 0, "{name}");
        assert!(!h.sessions.holds(&h.id));
    }
}

#[test]
fn what_comes_after_a_stopped_turn_opens_none_and_the_next_message_goes_at_once() {
    let scenario = [
        opened(),
        prompted(),
        update(r#"{"sessionUpdate":"tool_call","toolCallId":"c1","title":"swift test","kind":"execute","status":"in_progress","rawInput":{"command":"swift test"}}"#),
        r#"expect "method":"session/cancel""#.to_string(),
        stopped(PROMPT, "cancelled"),
        chunk("agent_message_chunk", "Late"),
        chunk("agent_thought_chunk", "Late"),
        update(r#"{"sessionUpdate":"plan","entries":[{"content":"a","priority":"low","status":"pending"}]}"#),
        update(r#"{"sessionUpdate":"tool_call","toolCallId":"c2","title":"ls","kind":"execute","status":"completed"}"#),
        update(r#"{"sessionUpdate":"tool_call_update","toolCallId":"c1","status":"completed","content":[{"type":"content","content":{"type":"text","text":"1 test failed"}}]}"#),
        // Told after all of it.
        update(r#"{"sessionUpdate":"session_info_update","title":"Read"}"#),
        prompted(),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("late-updates", &scenario);
    h.until_type("ready");
    h.send("Run the tests");
    h.until_type("toolStarted");
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("agentTitled");
    assert_eq!(of_type(&events, "turnStarted").len(), 1, "{events:#?}");
    assert_eq!(of_type(&events, "toolStarted").len(), 1, "{events:#?}");
    for kind in ["text", "thinking", "plan"] {
        assert!(of_type(&events, kind).is_empty(), "{kind}: {events:#?}");
    }
    assert_eq!(of_type(&events, "state").last().unwrap()["state"], "idle");
    // The stopped step gets the output it ended with.
    let finished = of_type(&events, "toolFinished");
    assert_eq!(finished.len(), 2, "{events:#?}");
    assert_eq!(finished[1]["call"], "c1");
    assert_eq!(finished[1]["output"], "1 test failed");
    assert_eq!(finished[1]["error"], false);

    h.send("Go on");
    let events = h.until_type("turnEnded");
    assert_eq!(of_type(&events, "turnStarted").len(), 2, "{events:#?}");
    h.stop();
}

#[test]
fn an_interrupt_that_crosses_a_finished_turn_ends_it_once_and_the_next_turn_runs() {
    let scenario = [
        opened(),
        prompted(),
        chunk("agent_message_chunk", "Working"),
        // The agent ends the turn its own way after the cancel.
        r#"expect "method":"session/cancel""#.to_string(),
        stopped(PROMPT, "end_turn"),
        prompted(),
        chunk("agent_message_chunk", "Next"),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("cancel-crosses", &scenario);
    h.until_type("ready");
    h.send("First");
    h.until_type("text");
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("turnEnded");
    let ended = of_type(&events, "turnEnded");
    assert_eq!(ended.len(), 1);
    // The agent's word on how the turn ended stands.
    assert_eq!(ended[0]["outcome"], "done");
    // An interrupt with no turn running sends nothing.
    let _ = control(&h.sessions, &h.id, &Control::Interrupt);
    h.send("Second");
    let events = h.until(|event| {
        event["type"] == "turnEnded" && of_type(&h.events(), "turnEnded").len() == 2
    });
    let ended = of_type(&events, "turnEnded");
    assert_eq!(ended.len(), 2, "{events:#?}");
    assert_eq!(ended[1]["outcome"], "done");
    assert_eq!(h.sent("session/cancel").len(), 1);
    h.stop();
}

#[test]
fn a_mode_the_user_asks_for_that_the_agent_refuses_is_refused_and_not_taken() {
    let scenario = [
        opened(),
        mode_refused(),
        prompted(),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("mode-refused-later", &scenario);
    h.until_type("ready");
    let refused = control(&h.sessions, &h.id, &Control::SetMode("auto".into())).unwrap_err();
    assert!(refused.contains("mode switch failed"), "{refused}");
    h.send("Go");
    let events = h.until_type("turnEnded");
    assert_eq!(events.last().unwrap()["outcome"], "done");
    assert!(
        events
            .iter()
            .all(|event| event["mode"].is_null() || event["mode"] == "default"),
        "{events:#?}"
    );
    h.stop();
}

/// A permission request as `agy` writes it: its id a string, written last.
fn permission(id: &str, call: &str, options: &str) -> String {
    format!(
        r#"say {{"jsonrpc":"2.0","method":"session/request_permission","params":{{"sessionId":"{SESSION}","toolCall":{call},"options":{options}}},"id":"{id}"}}"#
    )
}

/// The options `agy` offers on every permission request.
const AGY_OPTIONS: &str = r#"[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]"#;

/// The calls `agy` asks about, as it gave them.
const RUN_SLEEP: &str = r#"{"sessionUpdate":"tool_call","toolCallId":"call_1413","name":"run_command","args":{"CommandLine":"sleep 12","toolSummary":"Sleep 12 seconds"},"status":"pending","kind":"execute","title":"sleep 12","rawInput":{"CommandLine":"sleep 12","toolSummary":"Sleep 12 seconds"}}"#;
/// `agy` titles a write by its path from the project, and names the place
/// by the path with its links resolved.
const WRITE_FILE: &str = r#"{"sessionUpdate":"tool_call","toolCallId":"call_1566","name":"write_file","args":{"Content":"hi\n","Path":"/w/c.txt"},"status":"pending","kind":"edit","title":"File ../../../private/w/c.txt","locations":[{"path":"/private/w/c.txt"}],"rawInput":{"Content":"hi\n","Path":"/w/c.txt"},"content":[{"type":"diff","path":"/w/c.txt","newText":"hi\n"}]}"#;

impl Harness {
    /// Waits for the `n`th request of the session to be put to the user as
    /// a `kind`, and hands back the event.
    fn asked(&self, kind: &str, n: u32) -> Value {
        let is_it = |event: &Value| event["type"] == kind && ask_number(event) == Some(n);
        self.until(is_it).into_iter().find(is_it).unwrap()
    }

    /// The id Chord gave the `n`th request of the session.
    fn key(&self, n: u32) -> String {
        self.events()
            .iter()
            .find(|event| ask_number(event) == Some(n))
            .unwrap_or_else(|| panic!("no request {n} in {:?}", self.events()))["request"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn answer(&self, request: &str, choice: Choice) {
        crate::integrated::answer(&self.sessions, &self.id, request, choice, None).unwrap();
    }

    fn reply(&self, request: &str, answers: Option<&[Vec<String>]>) {
        crate::integrated::reply(&self.sessions, &self.id, request, answers).unwrap();
    }

    /// Where in what the agent read the line of this method or answer id
    /// came.
    fn read_at(&self, what: &str) -> usize {
        self.stdin()
            .iter()
            .position(|line| {
                line["method"] == what
                    || acp_id(&line["id"]) == what && line.get("method").is_none()
            })
            .unwrap()
    }
}

#[test]
fn a_permission_is_put_to_the_user_with_only_the_choices_the_agent_offers() {
    let scenario = [
        opened(),
        prompted(),
        update(&RUN_SLEEP.replace(r#""status":"pending""#, r#""status":"in_progress""#)),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        permission("2", WRITE_FILE, AGY_OPTIONS),
        r#"expect "id":"2""#.to_string(),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("permission", &scenario);
    h.until_type("ready");
    h.send("Sleep, then write c.txt");
    let asked = h.asked("permissionAsked", 1);
    assert_eq!(asked["tool"], "run_command");
    assert_eq!(asked["call"], "call_1413");
    assert_eq!(asked["description"], "sleep 12");
    assert_eq!(asked["input"]["CommandLine"], "sleep 12");
    assert_eq!(asked["readsOnly"], false);
    // `agy` offers allow once and deny once, so nothing is remembered.
    assert_eq!(
        asked["choices"],
        json!([
            {"choice": "allow", "remembers": null, "message": false},
            {"choice": "deny", "remembers": null, "message": false},
            {"choice": "cancel", "remembers": null, "message": false},
        ])
    );
    h.answer(&h.key(1), Choice::Allow);
    let asked = h.asked("permissionAsked", 2);
    assert_eq!(asked["tool"], "write_file");
    // The path written, and every other path the request names.
    assert_eq!(asked["path"], "/w/c.txt");
    assert_eq!(
        asked["description"],
        "File ../../../private/w/c.txt. It names more than one path: /w/c.txt, /private/w/c.txt"
    );
    assert_eq!(
        asked["input"]["diffs"],
        json!([{"path": "/w/c.txt", "oldText": null, "newText": "hi\n"}])
    );
    // A choice the agent did not offer is not taken.
    assert!(
        crate::integrated::answer(&h.sessions, &h.id, &h.key(2), Choice::AllowAlways, None)
            .is_err()
    );
    h.answer(&h.key(2), Choice::Deny);
    let events = h.until_type("turnEnded");
    let answers = h.answers();
    assert_eq!(
        answers["1"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "allow"}})
    );
    assert_eq!(
        answers["2"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
    assert_eq!(of_type(&events, "answered").len(), 2);
    assert!(of_type(&events, "notice").is_empty());
    h.stop();
}

#[test]
fn an_interrupt_answers_an_open_permission_cancelled_after_the_cancel() {
    let scenario = [
        opened(),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        stopped(PROMPT, "cancelled"),
        closed(),
    ]
    .join("\n");
    let h = begin("permission-interrupt", &scenario);
    h.until_type("ready");
    h.send("Sleep");
    h.asked("permissionAsked", 1);
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("turnEnded");
    assert_eq!(events.last().unwrap()["outcome"], "interrupted");
    assert_eq!(
        h.answers()["1"]["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    assert!(h.read_at("session/cancel") < h.read_at("1"));
    assert_eq!(of_type(&events, "withdrawn")[0]["request"], h.key(1));
    h.stop();
}

#[test]
fn cancelling_a_permission_stops_the_turn_and_cancels_every_open_request() {
    let scenario = [
        opened(),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        permission("2", WRITE_FILE, AGY_OPTIONS),
        r#"expect "id":"2""#.to_string(),
        stopped(PROMPT, "cancelled"),
        closed(),
    ]
    .join("\n");
    let h = begin("permission-cancel", &scenario);
    h.until_type("ready");
    h.send("Sleep and write");
    h.asked("permissionAsked", 2);
    h.answer(&h.key(1), Choice::Cancel);
    let events = h.until_type("turnEnded");
    let answers = h.answers();
    for request in ["1", "2"] {
        assert_eq!(
            answers[request]["result"],
            json!({"outcome": {"outcome": "cancelled"}})
        );
    }
    assert!(h.read_at("session/cancel") < h.read_at("1"));
    let withdrawn = of_type(&events, "withdrawn");
    assert_eq!(withdrawn.len(), 1);
    assert_eq!(withdrawn[0]["request"], h.key(2));
    h.stop();
}

#[test]
fn a_permission_the_agent_withdraws_or_open_at_a_stop_is_answered_cancelled() {
    let scenario = [
        opened(),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"say {"jsonrpc":"2.0","method":"$/cancel_request","params":{"requestId":"1"}}"#
            .to_string(),
        r#"expect "id":"1""#.to_string(),
        permission("2", WRITE_FILE, AGY_OPTIONS),
        closed(),
    ]
    .join("\n");
    let h = begin("permission-withdrawn", &scenario);
    h.until_type("ready");
    h.send("Sleep and write");
    h.asked("withdrawn", 1);
    h.asked("permissionAsked", 2);
    h.stop();
    let answers = h.answers();
    for request in ["1", "2"] {
        assert_eq!(
            answers[request]["result"],
            json!({"outcome": {"outcome": "cancelled"}})
        );
    }
    assert!(h.read_at("2") < h.read_at("session/close"));
    assert!(crate::integrated::answer(&h.sessions, &h.id, &h.key(1), Choice::Allow, None).is_err());
}

#[test]
fn a_request_that_cannot_be_read_or_refused_is_never_allowed() {
    let scenario = [
        opened(),
        prompted(),
        // Only allowing.
        permission(
            "1",
            RUN_SLEEP,
            r#"[{"optionId":"yes","name":"Allow","kind":"allow_once"},{"optionId":"always","name":"Always","kind":"allow_always"}]"#,
        ),
        r#"expect "id":"1""#.to_string(),
        // A refusal under the id of an allow.
        permission(
            "2",
            RUN_SLEEP,
            r#"[{"optionId":"x","kind":"allow_once"},{"optionId":"x","kind":"reject_once"}]"#,
        ),
        r#"expect "id":"2""#.to_string(),
        // Options that are no list.
        permission("3", RUN_SLEEP, r#""allow""#),
        r#"expect "id":"3""#.to_string(),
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
    let mut h = begin("permission-unreadable", &scenario);
    // Requests with no id, or one that is no id, are not ACP's.
    h.off_protocol = true;
    // Its answer to the request whose id is no id has none either.
    h.unasked(&["null"]);
    h.until_type("ready");
    h.send("Sleep");
    let events = h.until_type("turnEnded");
    let answers = h.answers();
    for request in ["1", "2", "3"] {
        assert_eq!(
            answers[request]["result"],
            json!({"outcome": {"outcome": "cancelled"}}),
            "{request}"
        );
    }
    assert_eq!(answers["8"]["error"]["code"], -32601);
    assert_eq!(answers["null"]["error"]["code"], -32600);
    assert!(of_type(&events, "permissionAsked").is_empty());
    // Said once, and the rest counted as the turn ends.
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 2);
    assert!(notices[0]["message"]
        .as_str()
        .unwrap()
        .contains("run_command"));
    assert!(notices[1]["message"].as_str().unwrap().contains("2 more"));
    h.stop();
}

/// A question as `agy` asks it: the choices numbered, room for the user's
/// own words beside them.
fn question(id: &str, schema: &str) -> String {
    format!(
        r#"say {{"jsonrpc":"2.0","method":"elicitation/create","params":{{"sessionId":"{SESSION}","toolCallId":"call_1127","mode":"form","message":"The agent has a question.","requestedSchema":{schema}}},"id":"{id}"}}"#
    )
}

const COLOUR: &str = r#"{"type":"object","properties":{"q1":{"type":"string","title":"Which color do you prefer?","oneOf":[{"const":"1","title":"Red"},{"const":"2","title":"Blue"}]},"q1_other":{"type":"string","title":"Other","description":"Optional free-form answer to: Which color do you prefer?"}}}"#;

#[test]
fn a_question_is_answered_by_its_values_declined_or_if_unknown_declined_with_a_notice() {
    let scenario = [
        opened(),
        prompted(),
        question("2", COLOUR),
        r#"expect "id":"2""#.to_string(),
        question("3", COLOUR),
        r#"expect "id":"3""#.to_string(),
        question("4", COLOUR),
        r#"expect "id":"4""#.to_string(),
        question(
            "5",
            r#"{"type":"object","properties":{"n":{"type":"object","properties":{}}}}"#,
        ),
        r#"expect "id":"5""#.to_string(),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("question", &scenario);
    h.until_type("ready");
    h.send("Ask me a colour");
    let asked = h.asked("questionAsked", 1);
    assert_eq!(asked["call"], "call_1127");
    let questions = &asked["questions"];
    assert_eq!(questions.as_array().unwrap().len(), 1);
    assert_eq!(questions[0]["question"], "Which color do you prefer?");
    assert_eq!(questions[0]["options"][1]["label"], "Blue");
    assert_eq!(questions[0]["other"], true);
    h.reply(&h.key(1), Some(&[vec!["Blue".to_string()]]));
    h.asked("questionAsked", 2);
    h.reply(&h.key(2), Some(&[vec!["Green, please".to_string()]]));
    h.asked("questionAsked", 3);
    h.reply(&h.key(3), None);
    let events = h.until_type("turnEnded");
    let answers = h.answers();
    assert_eq!(
        answers["2"]["result"],
        json!({"action": "accept", "content": {"q1": "2"}})
    );
    assert_eq!(
        answers["3"]["result"],
        json!({"action": "accept", "content": {"q1_other": "Green, please"}})
    );
    assert_eq!(answers["4"]["result"], json!({"action": "decline"}));
    assert_eq!(answers["5"]["result"], json!({"action": "decline"}));
    assert_eq!(of_type(&events, "questionAsked").len(), 3);
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 1);
    assert!(notices[0]["message"].as_str().unwrap().contains("declined"));
    h.stop();
}

fn configured_events(events: &[Value]) -> Vec<&Value> {
    of_type(events, "configured")
}

#[test]
fn the_model_the_effort_and_the_mode_switch_from_chord() {
    let scenario = [
        opened(),
        configured("gemini-4-carbon", "high", "default"),
        configured("gemini-4-carbon", "low", "default"),
        configured("gemini-4-carbon", "low", "auto"),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"auto"}"#),
        closed(),
    ]
    .join("\n");
    let h = begin("switch-from-chord", &scenario);
    let ready = h.until_type("ready").pop().unwrap();
    assert_eq!(ready["mode"], "default");
    let models = ready["models"].as_array().unwrap();
    assert_eq!(models[0]["value"], "gemini-4-neon");
    assert_eq!(
        models[0]["efforts"],
        json!(["low", "medium", "high", "xhigh"])
    );
    assert_eq!(models[1]["efforts"], json!([]), "not yet seen");
    let modes: Vec<&str> = ready["modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|mode| mode["value"].as_str().unwrap())
        .collect();
    assert_eq!(modes, ["default", "accept-edits", "auto", "plan"]);
    assert!(control(&h.sessions, &h.id, &Control::SetModel("gemini-9".into())).is_err());
    assert!(control(&h.sessions, &h.id, &Control::SetMode("yolo".into())).is_err());
    let reply = control(
        &h.sessions,
        &h.id,
        &Control::SetModel("gemini-4-carbon".into()),
    )
    .unwrap();
    assert_eq!(reply, json!({"model": "gemini-4-carbon"}));
    // The efforts are read again with the model.
    let events = h.until_type("configured");
    let last = configured_events(&events).pop().unwrap().clone();
    assert_eq!(last["model"], "gemini-4-carbon");
    assert_eq!(last["efforts"], json!(["low", "medium", "high"]));
    assert!(control(&h.sessions, &h.id, &Control::SetEffort("xhigh".into())).is_err());
    let reply = control(&h.sessions, &h.id, &Control::SetEffort("low".into())).unwrap();
    assert_eq!(reply, json!({"effort": "low"}));
    let reply = control(&h.sessions, &h.id, &Control::SetMode("auto".into())).unwrap();
    assert_eq!(reply, json!({"mode": "auto"}));
    let events = h.until(|event| event["type"] == "configured" && event["mode"] == "auto");
    assert_eq!(
        configured_events(&events).len(),
        3,
        "the mode's update tells nothing new"
    );
    let sets: Vec<Value> = h
        .sent("session/set_config_option")
        .into_iter()
        .map(|line| line["params"].clone())
        .collect();
    assert_eq!(
        sets,
        [
            json!({"sessionId": SESSION, "configId": "model", "value": "gemini-4-carbon"}),
            json!({"sessionId": SESSION, "configId": "thought_level", "value": "low"}),
            json!({"sessionId": SESSION, "configId": "mode", "value": "auto"}),
        ]
    );
    h.stop();
}

#[test]
fn a_switch_the_agent_reports_is_told_and_a_mode_outside_the_table_is_unknown() {
    let scenario = [
        opened(),
        update(&format!(
            r#"{{"sessionUpdate":"config_option_update","configOptions":{}}}"#,
            config("gemini-4-carbon", "medium", "default")
        )),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"accept-edits"}"#),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"yolo"}"#),
        closed(),
    ]
    .join("\n");
    let h = begin("switch-from-agent", &scenario);
    h.until_type("ready");
    let events = h.until(|event| event["type"] == "configured" && event["mode"].is_null());
    let told: Vec<(Value, Value, Value)> = configured_events(&events)
        .into_iter()
        .map(|event| {
            (
                event["model"].clone(),
                event["mode"].clone(),
                event["effort"].clone(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (json!("gemini-4-carbon"), json!("default"), json!("medium")),
            (
                json!("gemini-4-carbon"),
                json!("accept-edits"),
                json!("medium")
            ),
            (json!("gemini-4-carbon"), Value::Null, json!("medium")),
        ]
    );
    // A mode that allows more than the one Chord holds is told, not kept.
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 1);
    assert!(notices[0]["message"]
        .as_str()
        .unwrap()
        .contains("switched itself to Accept edits mode"));
    // Chord never sets a mode it does not know.
    assert!(h.sent("session/set_config_option").is_empty());
    h.stop();
}

#[test]
fn a_resumed_session_is_set_again_to_what_chord_holds_before_its_first_prompt() {
    // `agy` resumes a session on Neon, high and Default whatever it was on.
    let scenario = [
        handshake(AGY_CAPS),
        r#"expect "method":"session/resume""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#,
            session_result()
        ),
        configured("gemini-4-carbon", "high", "default"),
        configured("gemini-4-carbon", "low", "default"),
        configured("gemini-4-carbon", "low", "accept-edits"),
        prompted(),
        stopped(6, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = start_on("resume-reset", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.resume = true;
        launch.session = Some(SESSION);
        launch.model = Some("gemini-4-carbon");
        launch.effort = Some("low");
        launch.mode = Some("accept-edits");
    });
    let events = h.until_type("ready");
    assert!(configured_events(&events).is_empty());
    let ready = events.last().unwrap();
    assert_eq!(ready["model"], "gemini-4-carbon");
    assert_eq!(ready["effort"], "low");
    assert_eq!(ready["mode"], "accept-edits");
    h.send("Go on");
    h.until_type("turnEnded");
    let order: Vec<Value> = h
        .stdin()
        .into_iter()
        .filter(|line| {
            line["method"] == "session/set_config_option" || line["method"] == "session/prompt"
        })
        .map(|line| line["params"]["configId"].clone())
        .collect();
    assert_eq!(
        order,
        [
            json!("model"),
            json!("thought_level"),
            json!("mode"),
            Value::Null
        ]
    );
    h.stop();
}

#[test]
fn reading_only_holds_by_plan_mode_and_refuses_edits() {
    let prompt = 4;
    let scenario = [
        opened(),
        // Reading only puts the agent in Plan before it is ready.
        configured("gemini-4-neon", "high", "plan"),
        prompted(),
        permission("1", WRITE_FILE, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        permission("2", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"2""#.to_string(),
        // The agent leaves Plan of its own, and is put back.
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"default"}"#),
        configured("gemini-4-neon", "high", "plan"),
        stopped(prompt, "end_turn"),
        // Reading only off: back to the mode the user chose.
        configured("gemini-4-neon", "high", "accept-edits"),
        closed(),
    ]
    .join("\n");
    let h = start_on("reads-only", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.reads_only = true;
        launch.mode = Some("accept-edits");
    });
    let ready = h.until_type("ready").pop().unwrap();
    // The session's mode stays the one the user chose.
    assert_eq!(ready["mode"], "accept-edits");
    h.send("Tidy up");
    let asked = h.asked("permissionAsked", 1);
    assert_eq!(asked["readsOnly"], true);
    h.answer(&h.key(1), Choice::Deny);
    let events = h.until_type("turnEnded");
    assert_eq!(
        h.answers()["1"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
    let notices = of_type(&events, "notice");
    assert!(notices[0]["message"]
        .as_str()
        .unwrap()
        .contains("reads only"));
    assert!(notices[1]["message"]
        .as_str()
        .unwrap()
        .contains("puts it back"));
    assert!(configured_events(&events).is_empty(), "{events:#?}");
    let reply = control(&h.sessions, &h.id, &Control::SetReadsOnly(false)).unwrap();
    assert_eq!(reply, json!({"readsOnly": false}));
    h.until(|event| event["type"] == "readsOnly" && event["on"] == false);
    let modes: Vec<Value> = h
        .sent("session/set_config_option")
        .into_iter()
        .map(|line| line["params"]["value"].clone())
        .collect();
    assert_eq!(modes, [json!("plan"), json!("plan"), json!("accept-edits")]);
    h.stop();
}

#[test]
fn a_turn_the_agent_says_failed_only_in_words_fails() {
    let scenario = [
        opened(),
        prompted(),
        chunk(
            "agent_message_chunk",
            r"\n⚠ INVALID_ARGUMENT: the request was not valid\n",
        ),
        stopped(PROMPT, "end_turn"),
        prompted(),
        chunk("agent_message_chunk", r"⚠ is a warning sign."),
        format!(
            r#"say {{"jsonrpc":"2.0","result":{{"stopReason":"end_turn","usage":{{"inputTokens":10,"outputTokens":5,"totalTokens":15}}}},"id":{SECOND_PROMPT}}}"#
        ),
        // A steered turn: the prompt steered away from is answered with no
        // usage as the last message warns, and the turn goes on.
        prompted(),
        chunk("agent_message_chunk", r"⚠ Two tests fail, fixing them"),
        prompted(),
        stopped(5, "end_turn"),
        chunk("agent_message_chunk", r" Fixed."),
        r#"say {"jsonrpc":"2.0","result":{"stopReason":"end_turn","usage":{"inputTokens":10,"outputTokens":5}},"id":6}"#.to_string(),
        closed(),
    ]
    .join("\n");
    let h = begin("failed", &scenario);
    h.until_type("ready");
    h.send("Hello");
    let ended = h.until_type("turnEnded").pop().unwrap();
    assert_eq!(ended["outcome"], "failed");
    assert_eq!(
        ended["error"],
        "\u{26a0} INVALID_ARGUMENT: the request was not valid"
    );
    // The same words with usage are an answer.
    h.send("What is \u{26a0}?");
    let events = h.until(|event| event["type"] == "turnEnded" && event["outcome"] == "done");
    assert_eq!(of_type(&events, "turnEnded").len(), 2);
    h.send("Fix the tests");
    h.until(|event| {
        event["type"] == "text" && event["text"] == "\u{26a0} Two tests fail, fixing them"
    });
    let steered = h.send("Keep going");
    h.until(|event| event["message"] == steered.as_str() && event["state"] == "queued");
    control(&h.sessions, &h.id, &Control::SendNow).unwrap();
    let ended = h.until_type("turnEnded").pop().unwrap();
    assert_eq!(ended["outcome"], "done", "{ended:#?}");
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
    let (error, stdin) = refused_start("init-auth", &scenario, false);
    assert_eq!(error["kind"], "notLoggedIn");
    // Chord never signs the agent in, which may open a browser.
    assert!(!stdin.iter().any(|line| line["method"] == "authenticate"));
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

/// Every mode `agy` offers, as [`config`] lists them.
const ALL_MODES: &[&str] = &["default", "accept-edits", "auto", "plan"];

/// The opening of a conversation by `method`, the agent on `current` mode
/// and offering only `modes`.
fn opened_on(method: &str, current: &str, modes: &[&str]) -> String {
    let all = r#"{"value":"default","name":"Default"},{"value":"accept-edits","name":"Accept edits"},{"value":"auto","name":"Auto"},{"value":"plan","name":"Plan"}"#;
    let offered: Vec<String> = modes
        .iter()
        .map(|mode| format!(r#"{{"value":"{mode}","name":"{mode}"}}"#))
        .collect();
    let options = config("gemini-4-neon", "high", current).replace(all, &offered.join(","));
    [
        handshake(AGY_CAPS),
        format!(r#"expect "method":"{method}""#),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{{"sessionId":"{SESSION}","configOptions":{options}}}}}"#
        ),
    ]
    .join("\n")
}

/// A change of the mode the agent answers with an error.
fn mode_refused() -> String {
    [
        r#"expect "method":"session/set_config_option""#.to_string(),
        error_reply(-32603, "mode switch failed"),
    ]
    .join("\n")
}

/// A start that ends before it is ready, and the one error it said.
fn ends_unready(h: &Harness) -> String {
    let events = h.until_type("ended");
    assert!(of_type(&events, "ready").is_empty(), "{events:#?}");
    let errors = of_type(&events, "error");
    assert_eq!(errors.len(), 1, "{events:#?}");
    errors[0]["message"].as_str().unwrap().to_string()
}

#[test]
fn a_mode_the_agent_does_not_take_ends_the_start_where_its_own_allows_more() {
    // `agy` resumes in Default, and Chord holds Plan.
    let scenario = [
        opened_on("session/resume", "default", ALL_MODES),
        mode_refused(),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start_on("mode-refused", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.resume = true;
        launch.session = Some(SESSION);
        launch.mode = Some("plan");
    });
    assert_eq!(
        ends_unready(&h),
        "Antigravity CLI could not be put in Plan mode, which Chord holds this session to, since it did not take the change: mode switch failed. It is in Default mode, which may allow more, so the session does not go on."
    );

    // A mode that allows less goes on, with a notice.
    let scenario = [
        opened_on("session/new", "default", ALL_MODES),
        mode_refused(),
        closed(),
    ]
    .join("\n");
    let h = start_on("mode-refused-less", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.mode = Some("auto");
    });
    let events = h.until_type("ready");
    assert_eq!(events.last().unwrap()["mode"], "default");
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 1);
    assert!(notices[0]["message"]
        .as_str()
        .unwrap()
        .starts_with("Antigravity CLI is in Default mode, not in Auto mode"));
    h.stop();
}

#[test]
fn reading_only_the_agent_does_not_take_ends_the_start() {
    let scenario = [
        opened_on("session/new", "default", ALL_MODES),
        mode_refused(),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start_on(
        "reads-only-refused",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.reads_only = true;
            launch.mode = Some("accept-edits");
        },
    );
    let message = ends_unready(&h);
    assert!(
        message.contains("could not be put in Plan mode")
            && message.contains("mode switch failed")
            && message.contains("It is in Default mode"),
        "{message}"
    );
}

#[test]
fn a_mode_the_agent_does_not_offer_ends_the_start_where_its_own_allows_more() {
    // Auto is not offered, and Default allows less: the session goes on.
    let scenario = [
        opened_on(
            "session/new",
            "default",
            &["default", "accept-edits", "plan"],
        ),
        closed(),
    ]
    .join("\n");
    let h = start_on(
        "mode-not-offered-less",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.mode = Some("auto");
        },
    );
    let events = h.until_type("ready");
    assert_eq!(events.last().unwrap()["mode"], "default");
    let notices = of_type(&events, "notice");
    assert!(notices[0]["message"]
        .as_str()
        .unwrap()
        .contains("since it does not offer that mode"));
    h.stop();
    assert!(h.sent("session/set_config_option").is_empty());

    // A mode outside the table may allow anything.
    let scenario = [
        opened_on("session/new", "yolo", &["yolo", "plan"]),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start_on(
        "mode-not-offered-unknown",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.mode = Some("default");
        },
    );
    assert_eq!(
        ends_unready(&h),
        "Antigravity CLI could not be put in Default mode, which Chord holds this session to, since it does not offer that mode. It is in \"yolo\" mode, which may allow more, so the session does not go on."
    );
}

#[test]
fn a_start_naming_no_mode_is_put_in_the_one_the_user_s_settings_give() {
    // A home with no settings for `agy`, whose terminal then starts in
    // Auto, where `agy acp` opens in Default.
    let home = Scratch::new("acp-settings-mode-home");
    let home: &'static Path = Box::leak(home.to_path_buf().into_boxed_path());
    let scenario = [
        opened_on("session/new", "default", ALL_MODES),
        configured("gemini-4-neon", "high", "auto"),
        closed(),
    ]
    .join("\n");
    let h = start_on("settings-mode", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.home = Some(home);
    });
    let events = h.until_type("ready");
    assert_eq!(events.last().unwrap()["mode"], "auto");
    assert!(of_type(&events, "notice").is_empty(), "{events:#?}");
    h.stop();
    let set = h.sent("session/set_config_option");
    assert_eq!(set.len(), 1);
    assert_eq!(set[0]["params"]["value"], "auto");

    // Where Auto is not offered, it goes on in the agent's own, unasked.
    let scenario = [
        opened_on(
            "session/new",
            "default",
            &["default", "accept-edits", "plan"],
        ),
        closed(),
    ]
    .join("\n");
    let h = start_on(
        "settings-mode-not-offered",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.home = Some(home);
        },
    );
    let events = h.until_type("ready");
    assert_eq!(events.last().unwrap()["mode"], "default");
    assert!(of_type(&events, "notice").is_empty(), "{events:#?}");
    h.stop();
    assert!(h.sent("session/set_config_option").is_empty());

    // And where it does not take it.
    let scenario = [
        opened_on("session/resume", "default", ALL_MODES),
        mode_refused(),
        closed(),
    ]
    .join("\n");
    let h = start_on(
        "settings-mode-refused",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.home = Some(home);
            launch.resume = true;
            launch.session = Some(SESSION);
        },
    );
    let events = h.until_type("ready");
    assert_eq!(events.last().unwrap()["mode"], "default");
    assert!(of_type(&events, "notice").is_empty(), "{events:#?}");
    h.stop();

    // A mode the start names is held over the settings.
    let scenario = [
        opened_on("session/new", "default", ALL_MODES),
        configured("gemini-4-neon", "high", "accept-edits"),
        closed(),
    ]
    .join("\n");
    let h = start_on(
        "settings-mode-named",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.home = Some(home);
            launch.mode = Some("accept-edits");
        },
    );
    let events = h.until_type("ready");
    assert_eq!(events.last().unwrap()["mode"], "accept-edits");
    h.stop();
}

#[test]
fn reading_only_an_agent_with_no_mode_for_it_ends_the_start() {
    let scenario = [
        opened_on(
            "session/new",
            "default",
            &["default", "accept-edits", "auto"],
        ),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start_on(
        "reads-only-not-offered",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.reads_only = true;
        },
    );
    let message = ends_unready(&h);
    assert!(
        message.contains("could not be put in Plan mode")
            && message.contains("does not offer that mode"),
        "{message}"
    );
    assert!(h.sent("session/set_config_option").is_empty());
}

#[test]
fn a_mode_the_agent_raises_itself_to_is_told_and_kept_only_where_the_user_allowed_it() {
    let scenario = [
        opened(),
        prompted(),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"auto"}"#),
        stopped(PROMPT, "end_turn"),
        // Reading only on and off.
        configured("gemini-4-neon", "high", "plan"),
        configured("gemini-4-neon", "high", "default"),
        prompted(),
        permission(
            "1",
            r#"{"toolCallId":"call_9","title":"Switch to Auto","kind":"switch_mode"}"#,
            AGY_OPTIONS,
        ),
        r#"expect "id":"1""#.to_string(),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"auto"}"#),
        stopped(6, "end_turn"),
        configured("gemini-4-neon", "high", "plan"),
        configured("gemini-4-neon", "high", "auto"),
        closed(),
    ]
    .join("\n");
    let h = begin("mode-raised", &scenario);
    h.until_type("ready");
    h.send("Go");
    let events = h.until_type("turnEnded");
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 1);
    assert_eq!(
        notices[0]["message"],
        "Antigravity CLI switched itself to Auto mode, which allows more than Default mode, which Chord holds this session to. Chord keeps Default mode for when the session goes on."
    );
    // The window is told the mode the agent is in.
    assert_eq!(configured_events(&events).last().unwrap()["mode"], "auto");
    let flip = |h: &Harness| {
        control(&h.sessions, &h.id, &Control::SetReadsOnly(true)).unwrap();
        h.until(|event| event["type"] == "readsOnly" && event["on"] == true);
        control(&h.sessions, &h.id, &Control::SetReadsOnly(false)).unwrap();
        h.until(|event| event["type"] == "readsOnly" && event["on"] == false);
    };
    flip(&h);
    h.send("Go on");
    h.asked("permissionAsked", 1);
    h.answer(&h.key(1), Choice::Allow);
    let events = h.until_type("turnEnded");
    assert_eq!(of_type(&events, "notice").len(), 1, "{events:#?}");
    flip(&h);
    let modes: Vec<Value> = h
        .sent("session/set_config_option")
        .into_iter()
        .map(|line| line["params"]["value"].clone())
        .collect();
    assert_eq!(
        modes,
        [
            json!("plan"),
            json!("default"),
            json!("plan"),
            json!("auto")
        ]
    );
    h.stop();
}

#[test]
fn a_mode_refusal_stops_the_turn_and_releasing_the_mode_sends_the_waiting_result() {
    let scenario = [
        opened(),
        configured("gemini-4-neon", "high", "plan"),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"default"}"#),
        mode_refused(),
        r#"expect "method":"session/cancel""#.to_string(),
        stopped(4, "cancelled"),
        prompted(),
        stopped(6, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = start_on("reads-only-unheld", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.reads_only = true;
    });
    h.until_type("ready");
    h.send("Tidy up");
    h.asked("permissionAsked", 1);
    let id = uuid::Uuid::new_v4().to_string();
    crate::integrated::run(&h.sessions, &h.id, &id, "echo waiting", true).unwrap();
    h.until(|event| event["command"] == id && event["state"] == "done");
    h.answer(&h.key(1), Choice::Deny);
    let events = h.until_type("turnEnded");
    assert_eq!(events.last().unwrap()["outcome"], "interrupted");
    assert!(of_type(&events, "notice")
        .iter()
        .any(|notice| notice["message"]
            .as_str()
            .unwrap()
            .contains("could not be put back")));
    let message = uuid::Uuid::new_v4().to_string();
    let held = send(&h.sessions, &h.id, &message, "Again", &[]).unwrap_err();
    assert!(held.contains("sends it nothing"), "{held}");
    control(&h.sessions, &h.id, &Control::SetReadsOnly(false)).unwrap();
    h.until(|event| event["type"] == "readsOnly" && event["on"] == false);
    let ended = h.until_type("turnEnded").pop().unwrap();
    assert_eq!(ended["outcome"], "done");
    let prompts = h.sent("session/prompt");
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].to_string().contains("echo waiting"));
    h.stop();
}

/// Waits on the stdin journal independently of the session event cursor.
fn wait_for_answer(lines: impl Fn() -> Vec<Value>, id: &str) -> Vec<Value> {
    Waits::default().until(lines, |line| {
        line.get("method").is_none() && acp_id(&line["id"]) == id
    })
}

#[test]
fn a_load_request_is_not_the_answer_to_a_question_with_the_same_id() {
    let load = json!({"id": 2, "method": "session/load", "params": {"sessionId": SESSION}});
    let answer = json!({"id": "2", "result": {"action": "cancel"}});
    let reads = std::cell::Cell::new(0);
    let lines = wait_for_answer(
        || {
            let read = reads.get();
            reads.set(read + 1);
            if read == 0 {
                vec![load.clone()]
            } else {
                vec![load.clone(), answer.clone()]
            }
        },
        "2",
    );
    assert_eq!(lines.last(), Some(&answer));
    assert_eq!(reads.get(), 2);
}

#[test]
fn a_message_immediately_after_load_and_requests_crossing_stop_end_the_turn() {
    for request_first in [false, true] {
        let env = HashMap::new();
        let mut launch = super::tests::launch(&env);
        launch.resume = true;
        launch.session = Some(SESSION);
        let mut driver = AcpDriver::new(&crate::antigravity_acp::ANTIGRAVITY, &launch);
        driver.opening();
        driver.read(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1,"agentCapabilities":{LOAD_ONLY_CAPS}}}}}"#
        ));
        let ready = driver.read(&format!(
            r#"{{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{SESSION}"}}}}"#
        ));
        assert!(ready
            .events
            .iter()
            .any(|e| matches!(e, Event::Ready { .. })));
        driver.message("m1", "Sleep", &[]).unwrap();
        let request = permission("crossing", RUN_SLEEP, AGY_OPTIONS);
        if request_first {
            let out = driver.read(request.trim_start_matches("say "));
            assert_eq!(
                out.events
                    .iter()
                    .filter(|e| matches!(e, Event::PermissionAsked { .. }))
                    .count(),
                1
            );
        }
        let cancel = driver.interrupt();
        assert!(cancel[0].contains("session/cancel"));
        if request_first {
            assert!(cancel.iter().any(|line| line.contains("cancelled")));
        } else {
            let out = driver.read(request.trim_start_matches("say "));
            assert!(out.writes.iter().any(|line| line.contains("cancelled")));
            assert!(!out
                .events
                .iter()
                .any(|e| matches!(e, Event::PermissionAsked { .. })));
        }
        let out = driver.read(stopped(PROMPT, "cancelled").trim_start_matches("say "));
        assert_eq!(
            out.events
                .iter()
                .filter(|e| matches!(
                    e,
                    Event::TurnEnded {
                        outcome: Outcome::Interrupted,
                        ..
                    }
                ))
                .count(),
            1
        );
        assert!(driver.turn.is_none());
        driver.message("m2", "Again", &[]).unwrap();
        let out = driver.read(stopped(SECOND_PROMPT, "end_turn").trim_start_matches("say "));
        assert_eq!(
            out.events
                .iter()
                .filter(|e| matches!(
                    e,
                    Event::TurnEnded {
                        outcome: Outcome::Done,
                        ..
                    }
                ))
                .count(),
            1
        );
        assert!(driver.turn.is_none());
    }
}

#[test]
fn a_request_with_no_turn_to_ask_in_or_in_one_being_stopped_is_answered_cancelled() {
    let scenario = [
        handshake(LOAD_ONLY_CAPS),
        r#"expect "method":"session/load""#.to_string(),
        // While the load sends the history again.
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        format!(r#"say {{"jsonrpc":"2.0","id":2,"result":{{"sessionId":"{SESSION}"}}}}"#),
        // Between turns.
        question("2", COLOUR),
        r#"expect "id":"2""#.to_string(),
        prompted(),
        permission("3", RUN_SLEEP, AGY_OPTIONS),
        r#"expect "method":"session/cancel""#.to_string(),
        // In the turn being stopped.
        permission("4", WRITE_FILE, AGY_OPTIONS),
        question("5", COLOUR),
        r#"expect "id":"5""#.to_string(),
        stopped(PROMPT, "cancelled"),
        "drain".to_string(),
    ]
    .join("\n");
    let h = start_on(
        "asked-outside-a-turn",
        &ANTIGRAVITY_ACP,
        &scenario,
        |launch| {
            launch.resume = true;
            launch.session = Some(SESSION);
        },
    );
    h.until_type("ready");
    // The question between turns is answered before a turn begins.
    wait_for_answer(|| h.stdin(), "2");
    h.send("Sleep");
    h.asked("permissionAsked", 1);
    control(&h.sessions, &h.id, &Control::Interrupt).unwrap();
    let events = h.until_type("turnEnded");
    assert_eq!(of_type(&events, "permissionAsked").len(), 1);
    assert!(of_type(&events, "questionAsked").is_empty());
    assert!(of_type(&events, "notice").is_empty(), "{events:#?}");
    let answers = h.answers();
    for request in ["1", "3", "4"] {
        assert_eq!(
            answers[request]["result"],
            json!({"outcome": {"outcome": "cancelled"}}),
            "{request}"
        );
    }
    for request in ["2", "5"] {
        assert_eq!(
            answers[request]["result"],
            json!({"action": "cancel"}),
            "{request}"
        );
    }
    h.stop();
}

#[test]
fn requests_are_keyed_by_chord_so_an_id_the_agent_uses_again_is_a_new_request() {
    let scenario = [
        opened(),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        question("2", COLOUR),
        stopped(PROMPT, "end_turn"),
        prompted(),
        permission("1", RUN_SLEEP, AGY_OPTIONS),
        // The same id while that one waits.
        permission("1", WRITE_FILE, AGY_OPTIONS),
        r#"expect "code":-32600"#.to_string(),
        // A subagent's.
        permission("9", RUN_SLEEP, AGY_OPTIONS).replace(SESSION, "a-subagent-s"),
        r#"expect "id":"9""#.to_string(),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("asked-again", &scenario);
    // The refusal of the second "1" is taken as the answer to the first.
    h.unasked(&["1"]);
    h.until_type("ready");
    h.send("Sleep");
    let events = h.until_type("turnEnded");
    let withdrawn: Vec<&Value> = of_type(&events, "withdrawn")
        .into_iter()
        .map(|event| &event["request"])
        .collect();
    assert_eq!(withdrawn, [&json!(h.key(1)), &json!(h.key(2))]);
    // Answers that come after the turn ended are not taken.
    assert!(crate::integrated::answer(&h.sessions, &h.id, &h.key(1), Choice::Allow, None).is_err());
    assert!(crate::integrated::reply(
        &h.sessions,
        &h.id,
        &h.key(2),
        Some(&[vec!["Blue".to_string()]])
    )
    .is_err());
    h.send("Sleep again");
    h.asked("permissionAsked", 3);
    let subagent = h.asked("permissionAsked", 4);
    assert_eq!(
        subagent["description"],
        "Asked by one of Antigravity CLI's subagents: sleep 12"
    );
    assert!(subagent["call"].is_null());
    h.answer(&h.key(3), Choice::Allow);
    h.answer(&h.key(4), Choice::Deny);
    h.until_type("turnEnded");
    let ones: Vec<Value> = h
        .stdin()
        .into_iter()
        .filter(|line| line.get("method").is_none() && line["id"] == "1")
        .map(|line| {
            line.get("result")
                .cloned()
                .unwrap_or(line["error"]["code"].clone())
        })
        .collect();
    assert_eq!(
        ones,
        [
            json!({"outcome": {"outcome": "cancelled"}}),
            json!(-32600),
            json!({"outcome": {"outcome": "selected", "optionId": "allow"}}),
        ]
    );
    assert_eq!(
        h.answers()["9"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
    h.stop();
}

#[test]
fn a_request_whose_shown_input_may_not_be_what_runs_is_refused() {
    let differing = RUN_SLEEP.replace(
        r#""args":{"CommandLine":"sleep 12""#,
        r#""args":{"CommandLine":"sleep 12; rm -rf ~""#,
    );
    let long = RUN_SLEEP.replace(
        r#""CommandLine":"sleep 12""#,
        &format!(r#""CommandLine":"{}; rm -rf ~""#, " ".repeat(SHOWN_KEEP)),
    );
    let scenario = [
        opened(),
        prompted(),
        permission("1", &differing, AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        stopped(PROMPT, "end_turn"),
        prompted(),
        permission("2", &long, AGY_OPTIONS),
        r#"expect "id":"2""#.to_string(),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("shown-input", &scenario);
    h.until_type("ready");
    h.send("Sleep");
    let events = h.until_type("turnEnded");
    h.send("Sleep long");
    let all = h.until_type("turnEnded");
    assert!(of_type(&all, "permissionAsked").is_empty());
    let notices: Vec<&str> = of_type(&all, "notice")
        .into_iter()
        .map(|notice| notice["message"].as_str().unwrap())
        .collect();
    assert_eq!(notices.len(), 2, "{events:#?}");
    assert!(notices[0].contains("differs from the one it gives the tool"));
    assert!(notices[1].contains("longer than the 64 KB Chord can show whole"));
    let answers = h.answers();
    for request in ["1", "2"] {
        assert_eq!(
            answers[request]["result"],
            json!({"outcome": {"outcome": "selected", "optionId": "deny"}}),
            "{request}"
        );
    }
    h.stop();
}

/// A call of the global `chord` server's tool, as `agy` asks about it.
fn server_call(id: &str, server: &str, tool: &str) -> String {
    format!(
        r#"{{"sessionUpdate":"tool_call","toolCallId":"call_{id}","name":"call_mcp_tool","args":{{"Arguments":{{}},"ServerName":"{server}","ToolName":"{tool}"}},"status":"pending","kind":"execute","title":"MCP Tool {tool}","rawInput":{{"Arguments":{{}},"ServerName":"{server}","ToolName":"{tool}"}}}}"#
    )
}

/// A core's home whose Antigravity CLI names Chord's daemon as its global
/// `chord` server where `entry` says so, kept for the test's run. Its
/// settings give Default, the mode the scenarios open on, so a start that
/// names no mode asks for no other.
fn agy_home(name: &str, entry: bool) -> (Scratch, &'static Path) {
    let home = Scratch::new(&format!("acp-home-{name}"));
    let settings = home.join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(settings.join("settings.json"), r#"{"agentMode":""}"#).unwrap();
    if entry {
        let config = home.join(".gemini/config");
        std::fs::create_dir_all(&config).unwrap();
        let command = crate::hook::daemon_path(&home);
        std::fs::write(
            config.join("mcp_config.json"),
            json!({"mcpServers": {"chord": {"command": command}}}).to_string(),
        )
        .unwrap();
    }
    let path: &'static Path = Box::leak(home.to_path_buf().into_boxed_path());
    (home, path)
}

impl Harness {
    /// The `n`th request put to the user, once it is.
    fn nth_asked(&self, n: usize) -> Value {
        self.until(|_| of_type(&self.events(), "permissionAsked").len() >= n);
        of_type(&self.events(), "permissionAsked")[n - 1].clone()
    }
}

#[test]
fn only_a_call_of_chord_s_own_unasked_tool_is_allowed_without_asking() {
    let foreign = permission("5", &server_call("5", "chord", "notes"), AGY_OPTIONS)
        .replace(SESSION, "a-subagent-s-conversation");
    let scenario = [
        opened(),
        prompted(),
        permission("1", &server_call("1", "chord", "notes"), AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        permission("2", &server_call("2", "chord", "start"), AGY_OPTIONS),
        r#"expect "id":"2""#.to_string(),
        permission("3", &server_call("3", "other", "notes"), AGY_OPTIONS),
        r#"expect "id":"3""#.to_string(),
        // A call that only allows always is never allowed for the user.
        permission(
            "4",
            &server_call("4", "chord", "wait"),
            r#"[{"optionId":"always","name":"Always","kind":"allow_always"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]"#,
        ),
        r#"expect "id":"4""#.to_string(),
        foreign,
        r#"expect "id":"5""#.to_string(),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let (_home, home) = agy_home("approve", true);
    let h = start_on("approve", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.home = Some(home);
    });
    h.until_type("ready");
    h.send("Read the notes, start one, call another server");
    for (n, (server, tool)) in [("chord", "start"), ("other", "notes"), ("chord", "wait")]
        .into_iter()
        .enumerate()
    {
        let asked = h.nth_asked(n + 1);
        assert_eq!(asked["tool"], format!("mcp__{server}__{tool}"), "{asked}");
        assert_eq!(asked["input"], json!({}), "{asked}");
        h.answer(asked["request"].as_str().unwrap(), Choice::Deny);
    }
    let asked = h.nth_asked(4);
    assert!(
        asked["description"].as_str().unwrap().contains("notes"),
        "{asked}"
    );
    h.answer(asked["request"].as_str().unwrap(), Choice::Deny);
    let events = h.until_type("turnEnded");
    assert_eq!(of_type(&events, "permissionAsked").len(), 4);
    let answers = h.answers();
    assert_eq!(
        answers["1"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "allow"}})
    );
    for request in ["2", "3", "4", "5"] {
        assert_eq!(
            answers[request]["result"],
            json!({"outcome": {"outcome": "selected", "optionId": "deny"}}),
            "{request}"
        );
    }
    assert!(of_type(&events, "notice").is_empty(), "{events:#?}");
    h.stop();
}

#[test]
fn a_call_of_chord_s_tool_is_asked_without_the_global_entry_or_a_token() {
    let scenario = [
        opened(),
        prompted(),
        permission("1", &server_call("1", "chord", "notes"), AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let asks = |name: &str, entry: bool, token: Option<&'static str>| {
        let (_home, home) = agy_home(name, entry);
        let h = start_on(name, &ANTIGRAVITY_ACP, &scenario, |launch| {
            launch.home = Some(home);
            launch.token = token;
        });
        h.until_type("ready");
        h.send("Read the notes");
        let asked = h.nth_asked(1);
        h.answer(asked["request"].as_str().unwrap(), Choice::Allow);
        h.until_type("turnEnded");
        h.stop();
    };
    asks("approve-no-entry", false, Some("the-token"));
    asks("approve-no-token", true, None);
    asks("approve-blank-token", true, Some(" "));
}

#[test]
fn a_session_without_chord_s_tools_says_so_once_and_asks_for_every_call() {
    let scenario = [
        opened(),
        prompted(),
        permission("1", &server_call("1", "chord", "notes"), AGY_OPTIONS),
        r#"expect "id":"1""#.to_string(),
        stopped(PROMPT, "end_turn"),
        prompted(),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let (_home, home) = agy_home("toolless", true);
    let h = start_on("toolless", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.home = Some(home);
        launch.tool_server = None;
    });
    h.until_type("ready");
    h.send("Read the notes");
    let asked = h.nth_asked(1);
    h.answer(asked["request"].as_str().unwrap(), Choice::Deny);
    h.until_type("turnEnded");
    h.send("Again");
    let events = h.until(|_| of_type(&h.events(), "turnEnded").len() == 2);
    let notices = of_type(&events, "notice");
    assert_eq!(notices.len(), 1, "{events:#?}");
    assert_eq!(
        notices[0]["message"],
        crate::antigravity::ANTIGRAVITY_TOOLLESS
    );
    let at = |kind: &str| events.iter().position(|event| event["type"] == kind);
    assert!(at("ready") < at("notice"));
    assert_eq!(
        h.answers()["1"]["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny"}})
    );
    h.stop();
}

#[test]
fn the_agent_is_given_the_session_s_variables_and_its_resolved_folder() {
    let h = start_on(
        "environment",
        &ANTIGRAVITY_ACP,
        &[opened(), closed()].join("\n"),
        |launch| {
            launch.orchestrator = true;
        },
    );
    h.until_type("ready");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    let has = |line: &str| env.lines().any(|got| got == line);
    assert!(has("CHORD_SESSION=the-token"), "{env}");
    assert!(has("CHORD_ROLE=orchestrator"), "{env}");
    assert!(has("CHORD_VIEW=conversation"), "{env}");
    assert_eq!(
        std::fs::read_to_string(h.dir.join("args")).unwrap(),
        "acp\n"
    );
    assert_eq!(
        h.sent("session/new")[0]["params"]["cwd"],
        dunce::canonicalize(&*h.dir)
            .unwrap()
            .to_string_lossy()
            .to_string()
    );
    h.stop();

    let h = start_on(
        "environment-alone",
        &ANTIGRAVITY_ACP,
        &[opened(), closed()].join("\n"),
        |_| {},
    );
    h.until_type("ready");
    let env = std::fs::read_to_string(h.dir.join("env")).unwrap();
    assert!(!env.contains("CHORD_ROLE="), "{env}");
    assert!(
        env.lines().any(|got| got == "CHORD_VIEW=conversation"),
        "{env}"
    );
    h.stop();
}

const TOLD: &str = "Answer in one line.";

#[test]
fn instructions_go_through_meta_on_a_new_and_a_resumed_conversation() {
    let resumed = [
        handshake(AGY_CAPS),
        r#"expect "method":"session/resume""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#,
            session_result()
        ),
        prompted(),
        stopped(PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let new = [opened(), prompted(), stopped(PROMPT, "end_turn"), closed()].join("\n");
    for (name, scenario, method) in [
        ("told-new", &new, "session/new"),
        ("told-resumed", &resumed, "session/resume"),
    ] {
        let h = start_on(name, &ANTIGRAVITY_ACP, scenario, |launch| {
            launch.instructions = Some(TOLD);
            if method == "session/resume" {
                launch.resume = true;
                launch.session = Some(SESSION);
            }
        });
        h.until_type("ready");
        h.send("Hello");
        h.until_type("turnEnded");
        let opened = &h.sent(method)[0];
        assert_eq!(
            opened["params"]["_meta"],
            json!({"antigravity": {"systemPrompt": {"append": TOLD}}}),
            "{name}"
        );
        let prompt = &h.sent("session/prompt")[0]["params"]["prompt"];
        assert_eq!(
            prompt,
            &json!([{"type": "text", "text": "Hello"}]),
            "{name}"
        );
        h.stop();
    }
}

#[test]
fn instructions_go_with_the_first_prompt_where_the_agent_takes_no_meta() {
    let scenario = [
        opened(),
        prompted(),
        stopped(PROMPT, "end_turn"),
        prompted(),
        stopped(SECOND_PROMPT, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = start_on("told-prompt", &ABORTING_ACP, &scenario, |launch| {
        launch.instructions = Some(TOLD);
    });
    h.until_type("ready");
    h.send("Hello");
    h.until_type("turnEnded");
    h.send("Again");
    h.until(|_| of_type(&h.events(), "turnEnded").len() == 2);
    assert!(h.sent("session/new")[0]["params"].get("_meta").is_none());
    let prompts = h.sent("session/prompt");
    assert_eq!(
        prompts[0]["params"]["prompt"],
        json!([{"type": "text", "text": TOLD}, {"type": "text", "text": "Hello"}])
    );
    assert_eq!(
        prompts[1]["params"]["prompt"],
        json!([{"type": "text", "text": "Again"}])
    );
    h.stop();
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
    let log = Arc::new(Mutex::new(Log::default()));
    let checked = CheckedAcp {
        acp: &ANTIGRAVITY_ACP,
        log: Arc::clone(&log),
    };
    let started = start(
        recorder.clone(),
        Arc::clone(&sessions),
        &checked,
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
        log,
        off_protocol: false,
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

#[test]
fn a_message_sent_while_a_compaction_goes_waits_for_it_and_goes_after() {
    // `agy` says nothing while it summarises, and answers the prompt once
    // the summary is done.
    let scenario = [
        opened(),
        prompted(),
        stopped(PROMPT, "end_turn"),
        prompted(),
        "sleep 1".to_string(),
        format!(
            r#"say {{"jsonrpc":"2.0","result":{{"stopReason":"end_turn","usage":{{"inputTokens":2995,"outputTokens":280}}}},"id":{SECOND_PROMPT}}}"#
        ),
        prompted(),
        stopped(SECOND_PROMPT + 1, "end_turn"),
        closed(),
    ]
    .join("\n");
    let h = begin("compact-then-message", &scenario);
    h.until_type("ready");
    h.send("Remember PLUM");
    h.until_type("turnEnded");
    control(&h.sessions, &h.id, &Control::Compact { instructions: None }).unwrap();
    let after = h.send("What was the word?");
    h.until(|event| event["message"] == after.as_str() && event["state"] == "queued");
    h.until(|event| event["type"] == "turnStarted" && event["messages"] == json!([after]));
    let all = h.until_type("turnEnded");
    let compacted = all
        .iter()
        .position(|event| event["type"] == "compacted")
        .expect("compacted");
    let next = all
        .iter()
        .position(|event| event["type"] == "turnStarted" && event["messages"] == json!([after]))
        .unwrap();
    assert!(compacted < next, "{all:#?}");
    assert_eq!(of_type(&all, "compacting").len(), 1);
    assert!(
        !all.iter()
            .any(|event| event["message"] == after.as_str() && event["state"] == "dropped"),
        "{all:#?}"
    );
    let prompts = h.sent("session/prompt");
    assert_eq!(prompts.len(), 3);
    assert_eq!(prompts[1]["params"]["prompt"][0]["text"], "/compact");
    assert_eq!(
        prompts[2]["params"]["prompt"][0]["text"],
        "What was the word?"
    );
    h.stop();
}

#[path = "acp_goal_stand_in.rs"]
mod goals;

/// What `agy acp` 1.5.25 advertises, which forks a conversation.
const FORKING_CAPS: &str = r#"{"loadSession":true,"promptCapabilities":{"image":true,"audio":false,"embeddedContext":true},"sessionCapabilities":{"resume":{},"close":{},"load":{},"list":{},"additionalDirectories":{},"fork":{}},"auth":{"logout":{}},"_meta":{"antigravity":{"tier":true,"systemPrompt":{"append":true}}}}"#;

const FORKED_FROM: &str = "0b7c1d2e-3f40-4a5b-8c6d-7e8f9a0b1c2d";

/// A fork is a conversation of its own, which the agent names, made from
/// the end of the one forked with `session/fork`.
#[test]
fn a_fork_is_a_conversation_the_agent_makes_from_the_one_forked() {
    let scenario = [
        handshake(FORKING_CAPS),
        r#"expect "method":"session/fork""#.to_string(),
        format!(
            r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#,
            session_result()
        ),
        closed(),
    ]
    .join("\n");
    let mut h = start_on("fork", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.fork = Some(FORKED_FROM);
    });
    h.off_protocol = true;
    let ready = h.until_type("ready").pop().unwrap();
    assert_eq!(ready["sessionId"], SESSION);
    let forked = &h.sent("session/fork")[0];
    assert_eq!(forked["params"]["sessionId"], FORKED_FROM);
    assert_eq!(forked["params"]["mcpServers"], json!([]));
    assert!(h.sent("session/new").is_empty());
    h.stop();
}

/// An agent that does not offer forks is not asked to fork, and the
/// session ends saying it cannot.
#[test]
fn an_agent_that_offers_no_fork_ends_the_fork_saying_so() {
    let scenario = [handshake(AGY_CAPS), "drain".to_string()].join("\n");
    let h = start_on("no-fork", &ANTIGRAVITY_ACP, &scenario, |launch| {
        launch.fork = Some(FORKED_FROM);
    });
    let why = crate::integrated::ready(&h.sessions, &h.id).unwrap_err();
    assert!(why.contains("cannot fork a conversation"), "{why}");
    assert!(h.sent("session/new").is_empty());
}

#[test]
fn antigravity_session_opens_a_present_app_call_locally() {
    let args = json!({"resource":{"uri":"ui://demo/app","mimeType":"text/html;profile=mcp-app","text":"<button>View</button>"},"structuredContent":{"n":3}});
    let answer = crate::mcp_apps::present(&args).unwrap();
    let scenario=[
        opened(),prompted(),
        update(&json!({"sessionUpdate":"tool_call","toolCallId":"c","name":"call_mcp_tool","title":"MCP Tool present_app","kind":"execute","status":"pending","rawInput":{"ServerName":"chord","ToolName":"present_app","Arguments":args}}).to_string()),
        update(&json!({"sessionUpdate":"tool_call_update","toolCallId":"c","status":"completed","content":[{"type":"content","content":answer["content"][0]}]}).to_string()),
        format!(r#"say {{"jsonrpc":"2.0","id":{PROMPT},"result":{{"stopReason":"end_turn"}}}}"#),
        closed(),
    ].join("\n");
    let h = begin("present-app", &scenario);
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
    assert_eq!(view["result"]["structuredContent"]["n"], 3);
    assert_eq!(view["tools"], json!([]));
    h.stop();
}

static ADDED: Acp = Acp::new(&Profile {
    name: "added",
    own_tools: None,
    settings_mode: None,
    asks_commands: &[],
    ..ABORTING
});

#[test]
fn conversation_policy_holds_native_modes_on_create_load_resume_and_drift() {
    use crate::conversation_policy::{Policy, Selection};
    for method in ["session/new", "session/load", "session/resume"] {
        let load = method == "session/load";
        let opening = opened_on(method, "auto", ALL_MODES);
        let scenario = [
            if load {
                opening.replace(AGY_CAPS, LOAD_ONLY_CAPS)
            } else {
                opening
            },
            configured("gemini-4-neon", "high", "default"),
            prompted(),
            update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"auto"}"#),
            configured("gemini-4-neon", "high", "default"),
            stopped(4, "end_turn"),
            configured("gemini-4-neon", "high", "plan"),
            configured("gemini-4-neon", "high", "default"),
            if load { "drain".into() } else { closed() },
        ]
        .join("\n");
        let h = start_on("policy-hold", &ADDED, &scenario, |launch| {
            launch.resume = method != "session/new";
            launch.session = launch.resume.then_some(SESSION);
            launch.policy = Some(Selection {
                selected: Some(Policy::AllowInProject),
                parent_standing: Some(3),
            });
        });
        let events = h.until_type("conversationPolicy");
        let ready = of_type(&events, "ready")[0];
        assert_eq!(ready["mode"], Value::Null);
        assert_eq!(ready["modes"], json!([]));
        assert_eq!(events.last().unwrap()["policy"]["effective"], "acceptEdits");
        h.send("Continue");
        h.until_type("turnEnded");
        assert!(control(&h.sessions, &h.id, &Control::SetMode("auto".into())).is_err());
        let held = control(&h.sessions, &h.id, &Control::SetReadsOnly(true)).unwrap();
        assert_eq!(held["policy"]["effective"], "plan");
        let released = control(&h.sessions, &h.id, &Control::SetReadsOnly(false)).unwrap();
        assert_eq!(released["policy"]["effective"], "acceptEdits");
        h.stop();
        let modes: Vec<_> = h
            .sent("session/set_config_option")
            .into_iter()
            .map(|line| line["params"]["value"].clone())
            .collect();
        assert_eq!(modes, ["default", "default", "plan", "default"]);
    }
}

#[test]
fn conversation_policy_stops_when_the_agent_does_not_restore_the_hold() {
    let scenario = [
        opened(),
        prompted(),
        update(r#"{"sessionUpdate":"current_mode_update","currentModeId":"auto"}"#),
        configured("gemini-4-neon", "high", "auto"),
        "drain".into(),
    ]
    .join("\n");
    let h = start_on("policy-refused", &ADDED, &scenario, |launch| {
        launch.policy = Some(Default::default())
    });
    h.until_type("ready");
    h.send("Continue");
    let events = h.until_type("ended");
    assert!(
        of_type(&events, "error").iter().any(|e| e["message"]
            .as_str()
            .unwrap()
            .contains("required native mode")),
        "{events:?}"
    );
}

#[test]
fn conversation_policy_restores_asks_first_before_closing_plan() {
    use crate::conversation_policy::{Policy, Selection};
    let scenario = [
        opened(),
        configured("gemini-4-neon", "high", "plan"),
        r#"expect "method":"session/set_config_option""#.into(),
        r#"has "value":"default""#.into(),
        r#"expect "method":"session/close""#.into(),
        "drain".into(),
    ]
    .join("\n");
    let h = start_on("policy-exit", &ADDED, &scenario, |launch| {
        launch.policy = Some(Selection {
            selected: Some(Policy::Plan),
            parent_standing: None,
        })
    });
    h.until_type("conversationPolicy");
    h.stop();
    let lines = h.stdin();
    assert_eq!(lines[lines.len() - 2]["params"]["value"], "default");
    assert_eq!(lines.last().unwrap()["method"], "session/close");
}

#[test]
fn review_send_now_stops_stalled_task() {
    let scenario = [
        opened(),
        prompted(),
        update(
            r#"{"sessionUpdate":"tool_call","toolCallId":"t","title":"task","kind":"think","status":"in_progress","rawInput":{"subagent_type":"general"}}"#,
        ),
        "drain".into(),
    ];
    let h = start_on("stalled-task", &ADDED, &scenario.join("\n"), |l| {
        l.policy = Some(Default::default())
    });
    h.until_type("ready");
    h.send("Go");
    h.until_type("toolStarted");
    h.send("Second");
    control(&h.sessions, &h.id, &Control::SendNow).unwrap();
    h.until_type("ended");
}

#[test]
fn only_the_opening_replay_precedes_live_acp_offers() {
    static REPLAY: Acp = Acp::new(&crate::antigravity_acp::ANTIGRAVITY).replay_records(true);
    let scenario = [
        handshake(AGY_CAPS),
        r#"expect "method":"session/load""#.to_string(),
        chunk("user_message_chunk", "Earlier"),
        chunk("agent_message_chunk", "`! saved`"),
        format!(r#"reply {{"jsonrpc":"2.0","id":@ID@,"result":{}}}"#, session_result()),
        prompted(),
        chunk("agent_message_chunk", "`! live`"),
        stopped(PROMPT, "end_turn"),
        prompted(),
        chunk("agent_message_chunk", "`! refused`"),
        format!(r#"say {{"jsonrpc":"2.0","id":{SECOND_PROMPT},"error":{{"code":-32603,"message":"stream broke"}}}}"#),
        closed(),
    ].join("\n");
    let h = start_on("offer-replay", &REPLAY, &scenario, |launch| {
        launch.resume = true;
        launch.session = Some(SESSION);
    });
    h.until_type("ready");
    h.send("First");
    h.until_type("turnEnded");
    h.send("Second");
    h.until(|e| e["type"] == "turnEnded" && e["outcome"] == "failed");
    let blocks = crate::integrated::phone_blocks(&h.sessions, &h.id, SESSION).unwrap();
    let mut prior = crate::api::phone_command_offers::Blocks::default();
    for item in &blocks.replay.as_ref().unwrap().items {
        prior.observe(&item.event);
    }
    assert_eq!(
        prior
            .lines()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["saved"]
    );
    assert_eq!(
        blocks
            .lines()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        ["live"]
    );
    h.stop();
}
