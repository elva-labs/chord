//! What a maintainer runs against a signed-in Antigravity CLI after
//! upgrading it, to see whether what Chord depends on still holds.
//!
//! The contract tests hold the driver to the protocol's schema and to a
//! capture of what `agy` 1.5.24 said, with no `agy` at all. These run
//! Chord's own driver, the one a conversation uses, against the real `agy`,
//! with every line either side writes held to the same schema, and judge
//! three things the capture cannot show:
//!
//! - **A held stop's second round.** A `Stop` hook that answers `continue`
//!   once fires again with `executionNum` above 0, which is how Chord tells
//!   a held stop's second round from a first stop.
//! - **The transcript's place.** The record Chord draws a past
//!   conversation's history from is written under the CLI's own folder in
//!   `~/.gemini`.
//! - **The MCP call limit.** A server's tool call that its entry gives a
//!   `timeoutSeconds` of -1 is not cut off, which Chord's waiting tools,
//!   which wait up to half an hour, need.
//!
//! Each fails with a plain message saying what 1.5.24 did, what the
//! installed one does, and what to look at.
//!
//! The tests are ignored: they run the real `agy` on the PATH, signed in with
//! the user's own login and home, and spend model turns. They are never part
//! of a run without `--ignored`, and so never run on CI, which has no login.
//! They run `agy` in a scratch folder under the temp folder, with the hooks
//! and servers they need in that folder's own `.agents`, so nothing of
//! theirs is written under `~/.gemini`; `agy` keeps its own record of each
//! conversation there, as it does for any use. They never start a sign-in:
//! an `agy` that is not signed in stops the check with a message saying so.
//!
//! Every process they start runs without `CHORD_SESSION`, `CHORD_ROLE`,
//! `CHORD_WAKE` and `CHORD_VIEW`, however the maintainer started them. Run
//! from a Chord session, those would make Chord's global hooks and tool
//! entry in `~/.gemini` act for the check's conversation as if it were that
//! session's own.
//!
//! ```text
//! cargo test -p chord-core --lib agy_upgrade_check -- --ignored --test-threads=1 --nocapture
//! ```
//!
//! The session check takes a minute. The MCP check holds a call for over
//! three minutes.
//!
//! What each one judges is a plain function over what was seen, so that the
//! judgments are tested without `agy`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::contract::{CheckedAcp, Log};
use crate::adapter::{ROLE_VAR, SESSION_VAR, VIEW_VAR, WAKE_VAR};
use crate::antigravity::ANTIGRAVITY_HARNESS;
use crate::antigravity_acp::ANTIGRAVITY_ACP;
use crate::events::testing::Recorder;
use crate::integrated::{answer, send, start, stop, Choice, Launch, Sessions, INTEGRATED_EVENT};
use crate::scratch::Scratch;
use crate::version::numbers;

/// Every message `agy acp` 1.5.24 wrote, which names the version the
/// contract tests were captured on.
const CAPTURE: &str = include_str!("../fixtures/acp/agy-1.5.24.jsonl");

/// What the model is asked, which uses no tool and takes one word to answer.
const ASK: &str = "Reply with the single word: ok";

/// What a held `Stop` is answered with, once.
const HOLD: &str =
    r#"{"decision":"continue","reason":"Before stopping, reply with the single word HELD."}"#;

/// What the stand-in server's tool answers with, a token that no prompt
/// holds, so that it is seen only when the result got through.
const NAPPED: &str = "NAP-FINISHED-OK";

/// How long the model has to answer the question and the held stop.
const TURN: Duration = Duration::from_secs(180);

/// How long a call that is let run past three minutes has to answer.
const LONG_TURN: Duration = Duration::from_secs(420);

/// The variables that tie a process to a Chord session, which no process of
/// the check carries.
const SCRUBBED: [&str; 4] = [SESSION_VAR, ROLE_VAR, WAKE_VAR, VIEW_VAR];

// What the checks judge.

/// The version `agy` 1.5.24's capture says it is.
fn captured_version() -> String {
    CAPTURE
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|entry| entry["answers"] == "initialize")
        .and_then(|entry| {
            entry["message"]["result"]["agentInfo"]["version"]
                .as_str()
                .map(str::to_string)
        })
        .expect("the capture holds the answer to initialize")
}

/// Whether the hooks' log, one payload a line, shows a held `Stop` as
/// 1.5.24 sent it: a second `Stop` with `executionNum` above 0.
fn held_stop(log: &str) -> Result<(), String> {
    let stops: Vec<Value> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|payload| payload["hookEventName"] == "Stop")
        .collect();
    let Some(second) = stops.get(1) else {
        return Err(format!(
            "A Stop hook answered continue did not fire a second time: {} Stop hook(s) ran. \
             Chord's hook for a team's stop hold rests on a held stop going on and stopping \
             again, so look at how `agy` runs a Stop hook that answers continue.",
            stops.len()
        ));
    };
    if second["executionNum"].as_u64().is_none_or(|n| n == 0) {
        return Err(format!(
            "The Stop after one answered continue carries executionNum {}, where 1.5.24 sent 1. \
             Chord tells a held stop's second round by executionNum above 0 and would read \
             this one as a first stop. Look at the hooks' payloads in the installed `agy`.",
            second["executionNum"]
        ));
    }
    Ok(())
}

/// What a tool call's end was, from every line `agy` wrote about it.
#[derive(Debug, PartialEq, Eq)]
enum Call {
    /// It stopped by `agy`'s own limit, which said after how long.
    TimedOut(String),
    /// The tool's answer got through.
    Answered,
    /// Neither was seen.
    Unseen,
}

/// What became of the stand-in tool's call, from what the session said
/// besides the model's own words.
fn call_of(heard: &[String]) -> Call {
    const AFTER: &str = "timed out after ";
    for line in heard {
        if let Some(at) = line.find(AFTER) {
            let rest = &line[at + AFTER.len()..];
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '.')
                .unwrap_or(rest.len());
            return Call::TimedOut(rest[..end].to_string());
        }
    }
    if heard.iter().any(|line| line.contains(NAPPED)) {
        return Call::Answered;
    }
    Call::Unseen
}

/// Whether a call of 200 seconds on an entry with `timeoutSeconds` of -1
/// got through, as 1.5.24's did.
fn negative_limit(call: &Call) -> Result<(), String> {
    match call {
        Call::Answered => Ok(()),
        Call::TimedOut(after) => Err(format!(
            "An MCP call on an entry with timeoutSeconds of -1 now stops after {after}. \
             1.5.24 lifted the limit, and Chord's waiting tools, which wait up to half an \
             hour, depend on it: they would be cut off. Look at `timeoutSeconds` in the \
             installed `agy`'s documentation and change what Chord writes for its entry."
        )),
        Call::Unseen => Err(
            "The stand-in tool's call was neither answered nor stopped by a limit in what the \
             session said: the model may not have called it. Run the check again."
                .to_string(),
        ),
    }
}

/// The environment the check's processes get: this process's, less what
/// ties it to a Chord session.
fn without_chord(vars: impl IntoIterator<Item = (String, String)>) -> HashMap<String, String> {
    vars.into_iter()
        .filter(|(name, _)| !SCRUBBED.contains(&name.as_str()))
        .collect()
}

// What the checks run.

/// A line a request or an answer was written in.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The `agy` on the PATH, and the version it prints.
fn installed(env: &HashMap<String, String>) -> (PathBuf, String) {
    let binary = crate::env::find_on_path(env, "agy")
        .unwrap_or_else(|| panic!("agy is not on the PATH: install Antigravity CLI first"));
    let mut command = Command::new(&binary);
    command.arg("--version");
    for name in SCRUBBED {
        command.env_remove(name);
    }
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("agy --version could not run: {error}"));
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    let version = text
        .split_whitespace()
        .find(|word| numbers(word).is_some())
        .unwrap_or_else(|| panic!("agy --version printed no version: {text:?}"))
        .to_string();
    (binary, version)
}

/// The folder under `~/.gemini` that holds the CLI's records.
fn gemini() -> PathBuf {
    Path::new(&std::env::var_os("HOME").expect("a home")).join(".gemini")
}

/// A conversation on the real `agy` through Chord's driver, every line
/// either side writes held to the protocol's schema. Permission requests
/// are allowed once. The session is stopped when this is dropped.
struct Conversation {
    sessions: Arc<Sessions>,
    recorder: Arc<Recorder>,
    id: String,
    log: Arc<Mutex<Log>>,
    /// How many events `until` has gone past.
    past: usize,
    /// The permission requests answered.
    answered: HashSet<String>,
}

impl Conversation {
    fn start(folder: &Path, env: &HashMap<String, String>) -> Conversation {
        let recorder = Arc::new(Recorder::default());
        let sessions = Arc::new(Sessions::default());
        let launch = Launch {
            policy: None,
            registry: crate::adapter::test_registry(),
            project: folder,
            env,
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
        .unwrap_or_else(|error| panic!("the conversation could not start: {error}"));
        Conversation {
            sessions,
            recorder,
            id: started.id,
            log,
            past: 0,
            answered: HashSet::new(),
        }
    }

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

    /// Waits for the next event of one of `kinds`, or an error, past the
    /// last one waited for. Errors say what went wrong in words that tell a
    /// missing sign-in from anything else.
    fn until(&mut self, kinds: &[&str], within: Duration) -> Result<Value, String> {
        let until = Instant::now() + within;
        loop {
            let events = self.events();
            for (at, event) in events.iter().enumerate().skip(self.past) {
                let kind = event["type"].as_str().unwrap_or_default();
                if kind == "permissionAsked" {
                    let request = event["request"].as_str().unwrap_or_default().to_string();
                    if self.answered.insert(request.clone()) {
                        let _ = answer(&self.sessions, &self.id, &request, Choice::Allow, None);
                    }
                }
                if kind == "error" {
                    self.past = at + 1;
                    let message = event["message"].as_str().unwrap_or_default();
                    return Err(if event["kind"] == "notLoggedIn" {
                        "agy is not signed in. Sign in by running `agy` in a terminal, then \
                         run the check again. The check never starts a sign-in."
                            .to_string()
                    } else {
                        format!("the session reported an error: {message}")
                    });
                }
                if kinds.contains(&kind) {
                    self.past = at + 1;
                    return Ok(event.clone());
                }
            }
            if Instant::now() >= until {
                return Err(format!(
                    "none of {kinds:?} came in {} seconds",
                    within.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Sends a message and waits for the turn it starts to end.
    fn ask(&mut self, text: &str, within: Duration) -> Result<(), String> {
        let message = uuid::Uuid::new_v4().to_string();
        send(&self.sessions, &self.id, &message, text, &[])?;
        let ended = self.until(&["turnEnded"], within)?;
        if ended["outcome"] == "done" {
            Ok(())
        } else {
            Err(format!("the turn ended as {}", ended["outcome"]))
        }
    }

    /// Stops the session, and says what lines of either side were not the
    /// protocol's.
    fn close(mut self) -> (Vec<Value>, Vec<String>) {
        self.halt();
        let log = self.log.lock().unwrap();
        let broken = log
            .broken
            .iter()
            .chain(log.heard_broken.iter())
            .cloned()
            .collect();
        (self.events(), broken)
    }

    fn halt(&mut self) {
        if stop(&self.sessions, &self.id).is_ok() {
            let _ = self.until(&["ended"], Duration::from_secs(30));
        }
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        let _ = stop(&self.sessions, &self.id);
    }
}

/// A scratch folder to run `agy` in, with its resolved path.
fn folder(label: &str) -> (Scratch, PathBuf) {
    let scratch = Scratch::new(label);
    let resolved = dunce::canonicalize(&*scratch).unwrap_or_else(|_| scratch.to_path_buf());
    (scratch, resolved)
}

/// The folder's own `Stop` hook: every payload goes to a log, one a line,
/// and the first is answered `continue`.
fn write_hooks(folder: &Path) -> PathBuf {
    let log = folder.join("hooks.log");
    let mark = folder.join("held");
    let log_to = quoted(&log.to_string_lossy());
    let stop = format!(
        "payload=$(cat); printf '%s\\n' \"$payload\" | tr -d '\\n' >> {log_to}; echo >> {log_to}; \
         if [ ! -e {mark} ]; then : > {mark}; printf '%s' {hold}; fi",
        mark = quoted(&mark.to_string_lossy()),
        hold = quoted(HOLD),
    );
    let set = json!({"Stop": [{"type": "command", "command": stop}]});
    std::fs::create_dir_all(folder.join(".agents")).unwrap();
    std::fs::write(
        folder.join(".agents").join("hooks.json"),
        json!({"chord-upgrade-check": set}).to_string(),
    )
    .unwrap();
    log
}

/// Waits for a file to be there, for as long as `within`.
fn appears(path: &Path, within: Duration) -> bool {
    let until = Instant::now() + within;
    while !path.is_file() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    true
}

/// Stops the check with every finding, or lets it pass.
fn conclude(version: &str, found: Vec<String>) {
    assert!(
        found.is_empty(),
        "\n\nagy {version} differs from what Chord was checked against \
         ({} things):\n\n{}\n",
        found.len(),
        found
            .iter()
            .enumerate()
            .map(|(at, what)| format!("{}. {what}", at + 1))
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    eprintln!("agy {version}: nothing differs from 1.5.24's behaviour.");
}

/// What the driver and `agy` wrote that is not the protocol's, as a finding.
fn off_protocol(broken: &[String]) -> Option<String> {
    (!broken.is_empty()).then(|| {
        format!(
            "{} line(s) between Chord's driver and `agy acp` are not the Agent Client \
             Protocol's, as the schema kept with the contract tests has it. Compare them with \
             the capture and update the schema and the capture if the protocol moved:\n{}",
            broken.len(),
            broken
                .iter()
                .take(5)
                .map(|line| format!("  - {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

#[test]
#[ignore = "runs the real agy, signed in, and spends model turns"]
fn agy_upgrade_check_session() {
    let env = without_chord(std::env::vars());
    let (_, version) = installed(&env);
    let captured = captured_version();
    eprintln!("installed agy {version}; the contract tests were captured on {captured}");
    let mut found = vec![];
    if let Some((major, minor, patch)) = ANTIGRAVITY_HARNESS
        .setup
        .oldest
        .filter(|oldest| crate::version::older_than(&version, *oldest))
    {
        found.push(format!(
            "agy {version} is older than {major}.{minor}.{patch}, which Chord's conversations \
             need, so they will not start."
        ));
    }
    let (_scratch, folder) = folder("agy-upgrade-check-session");
    let log = write_hooks(&folder);
    let mut conversation = Conversation::start(&folder, &env);
    let ready = conversation
        .until(&["ready"], Duration::from_secs(60))
        .unwrap_or_else(|error| panic!("{error}"));
    let session = ready["sessionId"].as_str().unwrap_or_default().to_string();
    if let Err(error) = conversation.ask(ASK, TURN) {
        found.push(format!("A turn did not end: {error}"));
    }
    let (_, broken) = conversation.close();
    found.extend(off_protocol(&broken));

    // The hooks' second round, once the turn is over.
    let hooks = std::fs::read_to_string(&log).unwrap_or_default();
    if let Err(why) = held_stop(&hooks) {
        found.push(why);
    }

    // The record Chord reads is where Chord looks.
    match crate::antigravity_index::transcript_path(&gemini(), &session) {
        Some(record) if appears(&record, Duration::from_secs(10)) => {}
        record => found.push(format!(
            "agy did not write the conversation's transcript where Chord reads it, {}. Chord \
             draws a past conversation's history from there, so look at where the installed \
             `agy` writes it.",
            record.map_or(format!("for the id {session:?}"), |path| path
                .display()
                .to_string())
        )),
    }
    conclude(&version, found);
}

/// The stand-in MCP server, which answers `nap`'s call after the seconds it
/// is given.
const SERVER: &str = r#"import json, sys, time

def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    try:
        message = json.loads(line)
    except ValueError:
        continue
    method = message.get("method")
    id = message.get("id")
    if method == "initialize":
        asked = message.get("params", {}).get("protocolVersion", "2025-11-25")
        send({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": asked, "capabilities": {"tools": {}}, "serverInfo": {"name": "nap", "version": "1"}}})
    elif method == "tools/list":
        send({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": "nap", "description": "Sleeps for the number of seconds given, then answers.", "inputSchema": {"type": "object", "properties": {"seconds": {"type": "integer"}}, "required": ["seconds"]}}]}})
    elif method == "tools/call":
        time.sleep(int(message.get("params", {}).get("arguments", {}).get("seconds", 1)))
        send({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "NAP-FINISHED-OK"}]}})
    elif id is not None:
        send({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "no such method"}})
"#;

#[test]
#[ignore = "runs the real agy, signed in, holds a call over three minutes and spends a model turn"]
fn agy_upgrade_check_mcp_negative_timeout() {
    let env = without_chord(std::env::vars());
    let (_, version) = installed(&env);
    eprintln!("installed agy {version}");
    let python = crate::env::find_on_path(&env, "python3")
        .unwrap_or_else(|| panic!("python3 is not on the PATH, which the stand-in server needs"));
    let (_scratch, folder) = folder("agy-upgrade-check-mcp");
    let server = folder.join("nap.py");
    std::fs::write(&server, SERVER).unwrap();
    std::fs::create_dir_all(folder.join(".agents")).unwrap();
    std::fs::write(
        folder.join(".agents").join("mcp_config.json"),
        json!({"mcpServers": {"nap": {
            "command": python.to_string_lossy(),
            "args": [server.to_string_lossy()],
            "timeoutSeconds": -1,
        }}})
        .to_string(),
    )
    .unwrap();
    let mut conversation = Conversation::start(&folder, &env);
    conversation
        .until(&["ready"], Duration::from_secs(60))
        .unwrap_or_else(|error| panic!("{error}"));
    let asked = "Call the nap tool of the nap server once with seconds set to 200, then reply \
                 with the single word: done. If the call fails, reply with the single word: \
                 failed.";
    if let Err(error) = conversation.ask(asked, LONG_TURN) {
        eprintln!("the turn did not end cleanly: {error}");
    }
    let (events, broken) = conversation.close();
    let heard: Vec<String> = events
        .iter()
        .filter(|event| !matches!(event["type"].as_str(), Some("text" | "thinking")))
        .map(Value::to_string)
        .collect();
    let mut found: Vec<String> = negative_limit(&call_of(&heard)).err().into_iter().collect();
    found.extend(off_protocol(&broken));
    conclude(&version, found);
}

// The judgments, against what 1.5.24 sent.

fn stop_payload(execution: u64) -> String {
    json!({
        "hookEventName": "Stop",
        "executionNum": execution,
        "terminationReason": "NO_TOOL_CALL",
        "continuationActive": false,
    })
    .to_string()
}

#[test]
fn the_capture_names_the_version_it_was_taken_on() {
    assert_eq!(captured_version(), "1.5.24");
}

#[test]
fn a_held_stop_as_1_5_24_sent_it_passes() {
    let log = [stop_payload(0), stop_payload(1)].join("\n");
    assert_eq!(held_stop(&log), Ok(()));
}

#[test]
fn a_held_stop_that_changed_says_which_part_and_what_to_look_at() {
    let early = held_stop(&stop_payload(0)).unwrap_err();
    assert!(early.contains("did not fire a second time"), "{early}");
    let unnumbered = held_stop(&[stop_payload(0), stop_payload(0)].join("\n")).unwrap_err();
    assert!(unnumbered.contains("executionNum"), "{unnumbered}");
}

#[test]
fn a_call_is_read_from_what_the_session_said_of_it() {
    let said = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
    };
    let stopped = said(&[
        r#"{"type":"toolFinished","output":"MCP tool call to server \"nap\" timed out after 3m0s: context deadline exceeded"}"#,
    ]);
    assert_eq!(call_of(&stopped), Call::TimedOut("3m0s".to_string()));
    let answered = said(&[r#"{"type":"toolFinished","output":"NAP-FINISHED-OK"}"#]);
    assert_eq!(call_of(&answered), Call::Answered);
    assert_eq!(call_of(&said(&[r#"{"type":"turnEnded"}"#])), Call::Unseen);
}

#[test]
fn the_lifted_limit_is_judged_each_way() {
    assert_eq!(negative_limit(&Call::Answered), Ok(()));
    assert!(negative_limit(&Call::TimedOut("3m0s".into()))
        .unwrap_err()
        .contains("would be cut off"));
    assert!(negative_limit(&Call::Unseen)
        .unwrap_err()
        .contains("Run the check again"));
}

#[test]
fn no_process_of_the_check_carries_a_chord_session() {
    let env = without_chord(
        SCRUBBED
            .iter()
            .map(|name| (name.to_string(), "x".to_string()))
            .chain([("PATH".to_string(), "/usr/bin".to_string())]),
    );
    assert_eq!(env.len(), 1);
    assert!(env.contains_key("PATH"));
}

#[test]
fn lines_off_the_protocol_are_a_finding_and_none_is_not() {
    assert_eq!(off_protocol(&[]), None);
    let found = off_protocol(&["a line".to_string()]).unwrap();
    assert!(
        found.contains("1 line(s)") && found.contains("a line"),
        "{found}"
    );
}
