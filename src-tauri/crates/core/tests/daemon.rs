//! The daemon that outlives its connection, through `serve` with a hello
//! that asks for the daemon: each test runs its own daemon in a scratch home, and stops it with `chord-remote stop` when it is done,
//! whatever happened.
#![cfg(unix)]
// Helpers used only by the unix tests are dead code in a Windows test build, which CI compiles with warnings denied.
#![cfg_attr(all(test, not(unix)), allow(dead_code))]

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use chord_core::daemon::{wait_gone, Lock, Place, Record};
use chord_core::protocol::{PROTOCOL, PROTOCOL_OLDEST};
use chord_core::scratch::Scratch;
use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_chord-remote");

/// A scratch home with a stand-in `claude` on the path, whose daemon is
/// stopped when it goes.
struct Home {
    dir: Scratch,
    /// Seconds for the idle limit and for the daemon to stay empty.
    limits: Option<(u64, u64)>,
}

/// A stand-in for `claude` that answers the opening and the read of the
/// account's limits, holds a turn for each message until its stdin closes,
/// and then says it has gone into the fifo `GONE` names, where one does.
/// It never says it took a message, so one sent stays waiting, and the
/// session counts as at work. A message saying "ask me" puts a question
/// first and ends its turn once it is answered.
const CLAUDE: &str = r#"#!/bin/sh
for request in initialize get_settings get_usage; do
  read -r line
  id=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
  case "$request" in
    get_usage) body='{"subscription_type":"pro","rate_limits":{"limits":[]}}' ;;
    *) body='{}' ;;
  esac
  printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":%s}}\n' "$id" "$body"
done
while read -r line; do
  case "$line" in
    *'ask me'*)
      printf '%s\n' '{"type":"system","subtype":"init","model":"m"}'
      printf '%s\n' '{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which colour?","header":"Colour","options":[{"label":"Red"},{"label":"Blue"}],"multiSelect":false}]}}}'
      read -r line
      printf '%s\n' '{"type":"result","subtype":"success","is_error":false}'
      ;;
    *'"type":"user"'*)
      printf '%s\n' '{"type":"system","subtype":"init","model":"m"}'
      printf '%s\n' '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"from afar"}]},"parent_tool_use_id":null}'
      printf '%s\n' '{"type":"result","subtype":"success","is_error":false}'
      ;;
  esac
done
if [ -p "$GONE" ]; then echo gone > "$GONE"; fi
"#;

impl Home {
    fn new(label: &str) -> Home {
        let dir = Scratch::new(label);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        chord_core::executable::write(dir.join("claude"), CLAUDE).unwrap();
        Home { dir, limits: None }
    }

    fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    fn place(&self) -> Place {
        Place::of(&self.home()).unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        command
            .args(args)
            // No login shell to ask: the daemon's own PATH, with the
            // stand-in first, is the one agents are looked up on, and a
            // terminal runs the system's sh.
            .env_remove("SHELL")
            .env("HOME", self.home())
            .env("PATH", format!("{}:/usr/bin:/bin", self.dir.display()))
            .env("GONE", self.dir.join("gone"));
        if let Some((idle, empty)) = self.limits {
            command
                .env(chord_core::daemon::IDLE_VAR, idle.to_string())
                .env(chord_core::daemon::EMPTY_VAR, empty.to_string());
        }
        command
    }

    /// A connection as a desktop makes one: `serve`, lines in and out.
    fn front(&self) -> Front {
        let mut child = self
            .command(&["serve"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("serve starts");
        let stdin = child.stdin.take();
        let heard = Heard::default();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn({
            let heard = heard.clone();
            move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    heard.push(serde_json::from_str(&line).expect("a line of JSON"));
                }
                heard.close();
            }
        });
        Front {
            child,
            stdin,
            heard,
            next: 1,
        }
    }

    /// `chord-remote stop`, waiting until the daemon has gone.
    fn stop(&self) -> String {
        let output = self.command(&["stop"]).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// Makes the fifo a stand-in writes into once it has gone.
    fn fifo(&self) -> PathBuf {
        let path = self.dir.join("gone");
        let made = Command::new("mkfifo").arg(&path).status().unwrap();
        assert!(made.success());
        path
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let log = std::fs::read_to_string(self.place().log()).unwrap_or_default();
            eprintln!("the daemon's log:\n{log}");
        }
        let _ = self.command(&["stop"]).output();
    }
}

/// What a front printed, for a test to wait on.
#[derive(Clone, Default)]
struct Heard(Arc<(Mutex<Lines>, Condvar)>);

/// The lines so far, and whether the front's stdout has ended.
type Lines = (Vec<Value>, bool);

impl Heard {
    fn push(&self, value: Value) {
        self.0 .0.lock().unwrap().0.push(value);
        self.0 .1.notify_all();
    }

    fn close(&self) {
        self.0 .0.lock().unwrap().1 = true;
        self.0 .1.notify_all();
    }

    /// Waits until the lines satisfy `done`, or the front's stdout ends.
    fn until(&self, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let heard = self.0 .0.lock().unwrap();
        let (heard, _) = self
            .0
             .1
            .wait_timeout_while(heard, Duration::from_secs(120), |(lines, closed)| {
                !*closed && !done(lines)
            })
            .unwrap();
        let shown: Vec<String> = heard
            .0
            .iter()
            .map(|l| {
                let mut s = l.to_string();
                s.truncate(300);
                s
            })
            .collect();
        assert!(done(&heard.0), "never came; heard {shown:#?}");
        heard.0.clone()
    }
}

struct Front {
    child: Child,
    stdin: Option<ChildStdin>,
    heard: Heard,
    next: u64,
}

impl Front {
    /// Sends a request and waits for its answer.
    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.answer(id)
    }

    /// Sends a request, and hands back its id.
    fn send(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next;
        self.next += 1;
        let request = json!({ "id": id, "method": method, "params": params });
        writeln!(self.stdin.as_mut().unwrap(), "{request}").unwrap();
        id
    }

    /// Waits for the answer to request `id`.
    fn answer(&self, id: u64) -> Value {
        let heard = self
            .heard
            .until(|lines| lines.iter().any(|l| l["id"] == id));
        heard.into_iter().find(|l| l["id"] == id).unwrap()
    }

    fn hello(&mut self, resume: Option<(&str, u64)>) -> Value {
        let id = self.send_hello(resume);
        self.answer(id)["result"].clone()
    }

    fn send_hello(&mut self, resume: Option<(&str, u64)>) -> u64 {
        self.send_hello_as("test", resume)
    }

    /// A hello from the computer named `label`, with an id of its own.
    fn hello_as(&mut self, label: &str) -> Value {
        let id = self.send_hello_as(label, None);
        self.answer(id)["result"].clone()
    }

    fn send_hello_as(&mut self, label: &str, resume: Option<(&str, u64)>) -> u64 {
        let mut params = json!({
            "client": format!("client-{label}"),
            "label": label,
            "protocol": [PROTOCOL_OLDEST, PROTOCOL],
            "daemon": true,
            "conducts": true,
        });
        if let Some((instance, seq)) = resume {
            params["resume"] = json!({ "instance": instance, "seq": seq });
        }
        self.send("hello", params)
    }

    /// The number of the latest event heard.
    fn latest(&self) -> u64 {
        self.heard
            .until(|_| true)
            .iter()
            .filter_map(|line| line["seq"].as_u64())
            .max()
            .unwrap_or(0)
    }

    /// Closes stdin, as a dropped connection does, and waits for the
    /// front to end.
    fn close(mut self) -> ExitStatus {
        drop(self.stdin.take());
        self.child.wait().unwrap()
    }
}

/// Runs `wait` on a thread of its own and fails the test where it has not
/// come back in two minutes, so a daemon that never does what is waited
/// for fails the test rather than hanging it.
fn within<T: Send + 'static>(what: &str, wait: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, came) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(wait());
    });
    came.recv_timeout(Duration::from_secs(120))
        .unwrap_or_else(|_| panic!("{what} never came"))
}

/// Waits for whoever opens the fifo at `path` to write `gone` into it.
fn read_gone(path: PathBuf) -> String {
    within("a stand-in's end", move || {
        let mut said = String::new();
        std::fs::File::open(&path)
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        said.trim().to_string()
    })
}

/// Every byte heard of `pty`, in the order heard.
fn bytes_of(lines: &[Value], pty: &str) -> String {
    let mut all = Vec::new();
    for line in lines {
        if let Some((id, bytes)) = chord_core::protocol::output_bytes(
            line["event"].as_str().unwrap_or(""),
            &line["payload"],
        ) {
            if id == pty {
                all.extend(bytes);
            }
        }
    }
    String::from_utf8_lossy(&all).to_string()
}

fn shell(front: &mut Front, dir: &Path) -> String {
    let answer = front.call(
        "pty_shell",
        json!({ "project": dir, "cols": 80, "rows": 24 }),
    );
    answer["result"]
        .as_str()
        .unwrap_or_else(|| panic!("pty_shell answered {answer}"))
        .to_string()
}

/// An integrated session on the stand-in, ready, and through a turn where
/// `turn` says.
fn agent(front: &mut Front, dir: &Path, turn: bool) -> String {
    let mut trust = json!({ "agent": "claude-code", "project": dir });
    let status = front.call("integrated_trust_status", trust.clone());
    trust["expected"] = status["result"]["target"].clone();
    assert!(front.call("integrated_trust", trust).get("error").is_none());
    let start = json!({ "agent": "claude-code", "project": dir, "model": "haiku" });
    let started = front.call("integrated_start", start);
    let id = started["result"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("integrated_start answered {started}"))
        .to_string();
    // The stand-in reads its opening requests first, then the message.
    front.heard.until(|lines| {
        lines.iter().any(|l| {
            l["event"] == "integrated_event"
                && l["payload"]["id"] == id
                && l["payload"]["type"] == "limits"
        })
    });
    if !turn {
        return id;
    }
    let send =
        json!({ "id": id, "message": "11111111-1111-4111-8111-111111111111", "text": "hello" });
    let sent = front.call("integrated_send", send);
    assert!(sent.get("error").is_none(), "{sent}");
    front.heard.until(|lines| {
        lines.iter().any(|l| {
            l["event"] == "integrated_event"
                && l["payload"]["id"] == id
                && l["payload"]["type"] == "turnEnded"
        })
    });
    id
}

#[test]
fn sessions_outlive_the_connection_and_the_next_one_resumes_or_is_told_what_runs() {
    let home = Home::new("daemon-outlives");
    let mut first = home.front();
    let hello = first.hello(None);
    let instance = hello["instance"].as_str().unwrap().to_string();
    assert_eq!(hello["resumed"], false);
    let pty = shell(&mut first, &home.dir);
    first.call(
        "pty_write",
        json!({ "id": pty, "data": "echo marker-$((40+2))\n" }),
    );
    first
        .heard
        .until(|lines| bytes_of(lines, &pty).contains("marker-42"));
    let int = agent(&mut first, &home.dir, true);
    let seq = first.latest();
    assert!(first.close().success());

    // The same daemon, with what it ran, and nothing missed.
    let mut again = home.front();
    let hello = again.hello(Some((&instance, seq)));
    assert_eq!(hello["instance"], instance.as_str());
    assert_eq!(hello["resumed"], true);
    let attached = again.call("pty_attach", json!({ "id": pty, "from": 0 }));
    assert_eq!(attached["result"]["truncated"], false);
    again
        .heard
        .until(|lines| bytes_of(lines, &pty).contains("marker-42"));
    again.call(
        "pty_write",
        json!({ "id": pty, "data": "echo still-$((6*7))\n" }),
    );
    again
        .heard
        .until(|lines| bytes_of(lines, &pty).contains("still-42"));
    let snapshot = again.call("integrated_snapshot", json!({ "id": int }));
    assert_eq!(snapshot["result"]["turn"], false, "{snapshot}");
    assert!(again.close().success());

    // One that was never here is told what runs.
    let mut other = home.front();
    let hello = other.hello(Some(("another-instance", seq)));
    assert_eq!(hello["resumed"], false);
    let sessions = &hello["sessions"];
    assert_eq!(sessions["integrated"][0]["id"], int.as_str(), "{hello}");
    assert_eq!(sessions["ptys"][0]["id"], pty.as_str(), "{hello}");
    assert_eq!(sessions["ptys"][0]["start"], 0);
    assert!(other.close().success());

    assert_eq!(home.stop(), "stopped the daemon and its sessions");
    assert_eq!(home.stop(), "no daemon runs");
}

#[test]
fn a_message_from_a_second_computer_reaches_the_first_named_by_its_hello() {
    let home = Home::new("daemon-two-computers");
    let mut studio = home.front();
    studio.hello_as("studio");
    let int = agent(&mut studio, &home.dir, false);
    let mut laptop = home.front();
    laptop.hello_as("laptop");
    let message = "22222222-2222-4222-8222-222222222222";
    let sent = laptop.call(
        "integrated_send",
        json!({ "id": int, "message": message, "text": "from the laptop" }),
    );
    assert!(sent.get("error").is_none(), "{sent}");
    let first_of = |lines: &[Value]| {
        lines
            .iter()
            .find(|l| {
                l["event"] == "integrated_event"
                    && l["payload"]["type"] == "message"
                    && l["payload"]["message"] == message
            })
            .cloned()
    };
    for front in [&studio, &laptop] {
        let heard = front.heard.until(|lines| first_of(lines).is_some());
        let told = first_of(&heard).unwrap();
        assert_eq!(told["payload"]["text"], "from the laptop");
        assert_eq!(
            told["payload"]["by"],
            json!({ "client": "client-laptop", "label": "laptop" })
        );
    }
    assert!(laptop.close().success());
    assert!(studio.close().success());
    assert_eq!(home.stop(), "stopped the daemon and its sessions");
}

/// The first event of `kind` from session `id`, where one was heard.
fn event_of(lines: &[Value], id: &str, kind: &str) -> Option<Value> {
    lines
        .iter()
        .find(|l| {
            l["event"] == "integrated_event"
                && l["payload"]["id"] == id
                && l["payload"]["type"] == kind
        })
        .map(|l| l["payload"].clone())
}

#[test]
fn two_computers_share_one_session_and_one_terminal() {
    let home = Home::new("daemon-two-share");
    let mut studio = home.front();
    studio.hello_as("studio");
    let int = agent(&mut studio, &home.dir, false);
    let pty = shell(&mut studio, &home.dir);

    // The second finds both where the first left them.
    let mut laptop = home.front();
    let hello = laptop.hello_as("laptop");
    assert_eq!(
        hello["sessions"]["integrated"][0]["id"],
        int.as_str(),
        "{hello}"
    );
    assert_eq!(hello["sessions"]["ptys"][0]["id"], pty.as_str(), "{hello}");
    let attached = laptop.call("pty_attach", json!({ "id": pty, "from": 0 }));
    assert!(attached.get("error").is_none(), "{attached}");

    // Both write into one terminal and read one ring, in one order.
    studio.call(
        "pty_write",
        json!({ "id": pty, "data": "echo first-$((40+1))\n" }),
    );
    studio
        .heard
        .until(|lines| bytes_of(lines, &pty).contains("first-41"));
    laptop.call(
        "pty_write",
        json!({ "id": pty, "data": "echo second-$((40+2))\n" }),
    );
    for front in [&studio, &laptop] {
        let heard = front.heard.until(|lines| {
            let bytes = bytes_of(lines, &pty);
            bytes.contains("first-41") && bytes.contains("second-42")
        });
        let bytes = bytes_of(&heard, &pty);
        assert!(bytes.find("first-41") < bytes.find("second-42"), "{bytes}");
    }

    // The terminal runs at the size of the window used last; one that
    // only measured is told whose it runs at.
    let resize = |front: &mut Front, cols: u16, rows: u16, active: bool| {
        front.call(
            "pty_resize",
            json!({ "id": pty, "cols": cols, "rows": rows, "active": active }),
        )["result"]
            .clone()
    };
    resize(&mut studio, 100, 30, true);
    let runs = resize(&mut laptop, 80, 24, false);
    assert_eq!(
        (runs["cols"].as_u64(), runs["rows"].as_u64()),
        (Some(100), Some(30))
    );
    assert_eq!(runs["by"]["label"], "studio");
    resize(&mut laptop, 80, 24, true);
    studio.heard.until(|lines| {
        lines.iter().any(|l| {
            l["event"] == "pty_sized"
                && l["payload"]["by"]["label"] == "laptop"
                && l["payload"]["cols"] == 80
        })
    });

    // The first asks; the second answers; the first hears who did.
    let message = "33333333-3333-4333-8333-333333333333";
    let sent = studio.call(
        "integrated_send",
        json!({ "id": int, "message": message, "text": "ask me" }),
    );
    assert!(sent.get("error").is_none(), "{sent}");
    let heard = laptop
        .heard
        .until(|lines| event_of(lines, &int, "questionAsked").is_some());
    let asked = event_of(&heard, &int, "questionAsked").unwrap();
    let request = asked["request"].as_str().unwrap().to_string();
    let replied = laptop.call(
        "integrated_reply",
        json!({ "id": int, "request": request, "mark": asked["mark"], "answers": [["Blue"]] }),
    );
    assert!(replied.get("error").is_none(), "{replied}");
    let heard = studio
        .heard
        .until(|lines| event_of(lines, &int, "answered").is_some());
    let answered = event_of(&heard, &int, "answered").unwrap();
    assert_eq!(answered["answers"], json!([["Blue"]]));
    assert_eq!(
        answered["by"],
        json!({ "client": "client-laptop", "label": "laptop" })
    );
    // The first's own answer, too late, is refused.
    let late = studio.call(
        "integrated_reply",
        json!({ "id": int, "request": request, "mark": asked["mark"], "answers": [["Red"]] }),
    );
    assert!(late.get("error").is_some(), "{late}");
    studio
        .heard
        .until(|lines| event_of(lines, &int, "turnEnded").is_some());

    assert!(laptop.close().success());
    assert!(studio.close().success());
    assert_eq!(home.stop(), "stopped the daemon and its sessions");
}

#[test]
fn a_second_computer_is_told_what_the_first_started_with_what_its_start_said() {
    let home = Home::new("daemon-started-elsewhere");
    let mut studio = home.front();
    studio.hello_as("studio");
    let dir = home.dir.to_path_buf();
    let mut trust = json!({ "agent": "claude-code", "project": dir });
    let status = studio.call("integrated_trust_status", trust.clone());
    trust["expected"] = status["result"]["target"].clone();
    assert!(studio
        .call("integrated_trust", trust)
        .get("error")
        .is_none());
    let about = json!({ "token": "tok-1", "project": dir, "title": "Write the tests" });
    let start = json!({ "agent": "claude-code", "project": dir, "about": about });
    let started = studio.call("integrated_start", start);
    let int = started["result"]["id"].as_str().unwrap().to_string();

    let mut laptop = home.front();
    let hello = laptop.hello_as("laptop");
    let listed = &hello["sessions"]["integrated"][0];
    assert_eq!(listed["id"], int.as_str(), "{hello}");
    assert_eq!(listed["about"]["token"], "tok-1");
    assert_eq!(listed["startedBy"]["label"], "studio");
    let labels: Vec<&str> = hello["clients"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["studio", "laptop"]);
    let running = laptop.call("running", json!({}));
    assert_eq!(running["result"][0]["about"]["title"], "Write the tests");

    // A shell the first starts now reaches the second as it starts.
    let shell = json!({ "project": dir, "cols": 80, "rows": 24, "about": { "kind": "shell" } });
    let pty = studio.call("pty_shell", shell)["result"]
        .as_str()
        .unwrap()
        .to_string();
    let heard = laptop.heard.until(|lines| {
        lines
            .iter()
            .any(|l| l["event"] == "started" && l["payload"]["id"] == pty.as_str())
    });
    let told = heard
        .iter()
        .find(|l| l["event"] == "started" && l["payload"]["id"] == pty.as_str())
        .unwrap();
    assert_eq!(told["payload"]["kind"], "pty");
    assert_eq!(told["payload"]["about"]["kind"], "shell");
    assert_eq!(told["payload"]["startedBy"]["label"], "studio");

    // The first hears the second leave.
    assert!(laptop.close().success());
    studio.heard.until(|lines| {
        lines.iter().any(|l| {
            l["event"] == "clients"
                && l["payload"]["clients"]
                    .as_array()
                    .is_some_and(|c| c.len() == 1 && c[0]["label"] == "studio")
        })
    });
    assert!(studio.close().success());
    assert_eq!(home.stop(), "stopped the daemon and its sessions");
}

#[test]
fn fronts_starting_at_once_start_one_daemon() {
    let home = Home::new("daemon-once");
    let mut fronts: Vec<Front> = (0..4).map(|_| home.front()).collect();
    let instances: Vec<String> = fronts
        .iter_mut()
        .map(|front| front.hello(None)["instance"].as_str().unwrap().to_string())
        .collect();
    assert!(
        instances.iter().all(|i| *i == instances[0]),
        "{instances:?}"
    );
    let record = Record::read(&home.place()).expect("the daemon's record");
    assert_eq!(record.instance, instances[0]);
    assert_eq!(record.version, env!("CARGO_PKG_VERSION"));
    for front in fronts {
        assert!(front.close().success());
    }
}

#[test]
fn idle_sessions_stop_after_the_limit_and_then_the_daemon_ends() {
    let mut home = Home::new("daemon-idle");
    home.limits = Some((1, 1));
    let gone = home.fifo();
    let mut front = home.front();
    front.hello(None);
    let pty = shell(&mut front, &home.dir);
    agent(&mut front, &home.dir, false);
    // At its prompt, as the agent is between turns.
    front.call("pty_write", json!({ "id": pty, "data": "echo ok\n" }));
    front
        .heard
        .until(|lines| bytes_of(lines, &pty).contains("ok"));
    assert!(front.close().success());
    // Nothing else stops them: the agent's stdin closes for the idle limit,
    // and the daemon ends only once nothing runs.
    assert_eq!(read_gone(gone), "gone");
    let place = home.place();
    within("the daemon's end", move || wait_gone(&place)).unwrap();
    assert!(Record::read(&home.place()).is_none());
    assert_eq!(home.stop(), "no daemon runs");
}

#[test]
fn an_agent_expiring_while_away_is_not_a_requested_stop() {
    let mut home = Home::new("daemon-idle-news");
    home.limits = Some((1, 600));
    let gone = home.fifo();
    let mut front = home.front();
    let instance = front.hello(None)["instance"].as_str().unwrap().to_string();
    let run = agent(&mut front, &home.dir, false);
    let seq = front.latest();
    assert!(front.close().success());
    assert_eq!(read_gone(gone), "gone");
    let mut back = home.front();
    assert_eq!(back.hello(Some((&instance, seq)))["resumed"], true);
    let ended = |line: &&Value| {
        line["event"] == "integrated_event"
            && line["payload"]["id"] == run
            && line["payload"]["type"] == "ended"
    };
    let heard = back
        .heard
        .until(|lines| lines.iter().any(|line| ended(&line)));
    assert_ne!(
        heard.iter().find(ended).unwrap()["payload"]["stopped"],
        true
    );
    assert!(back.close().success());
    let mut fresh = home.front();
    assert_eq!(fresh.hello(None)["sessions"]["requestedStops"], json!([]));
    assert!(fresh.close().success());
}

#[test]
fn a_terminal_running_a_command_outlasts_the_idle_limit_and_its_prompt_does_not() {
    let mut home = Home::new("daemon-busy");
    home.limits = Some((1, 1));
    let fifo = home.fifo();
    // Reads what the idle shell writes into the fifo, until the shell has
    // gone and with it the fifo's writing end.
    let held = std::thread::spawn(move || {
        let mut said = String::new();
        std::fs::File::open(&fifo)
            .unwrap()
            .read_to_string(&mut said)
            .unwrap();
        said
    });
    let mut front = home.front();
    let instance = front.hello(None)["instance"].as_str().unwrap().to_string();
    let idle = shell(&mut front, &home.dir);
    let busy = shell(&mut front, &home.dir);
    // The idle one ignores the hangup and stays at its prompt, so it has
    // to be killed outright, and holds the fifo open until then.
    let data = format!(
        "trap '' HUP; exec 3>{}; echo held >&3; echo set\n",
        home.dir.join("gone").display()
    );
    front.call("pty_write", json!({ "id": idle, "data": data }));
    front
        .heard
        .until(|lines| bytes_of(lines, &idle).contains("set"));
    front.call(
        "pty_write",
        json!({ "id": busy, "data": "echo working; sleep 600\n" }),
    );
    front
        .heard
        .until(|lines| bytes_of(lines, &busy).contains("working"));
    let seq = front.latest();
    assert!(front.close().success());
    let said = within("the idle shell's end", move || held.join().unwrap());
    assert_eq!(said.trim(), "held");

    // Both were past the limit on the same reading; only the one at its
    // prompt was closed, and a client back from away hears why.
    let mut back = home.front();
    let hello = back.hello(Some((&instance, seq)));
    assert_eq!(hello["resumed"], true);
    let heard = back.heard.until(|lines| {
        lines
            .iter()
            .any(|l| l["event"] == "session_ended" && l["payload"]["id"] == idle.as_str())
    });
    assert!(heard
        .iter()
        .any(|l| l["event"] == "idle_stopped" && l["payload"]["id"] == idle.as_str()));
    assert!(!heard
        .iter()
        .any(|l| l["event"] == "idle_stopped" && l["payload"]["id"] == busy.as_str()));
    assert!(!heard.iter().any(|l| l["event"] == "session_ended"
        && l["payload"]["id"] == idle
        && l["payload"]["stopped"] == true));
    let attached = back.call("pty_attach", json!({ "id": busy, "from": 0 }));
    assert!(attached["result"].is_object(), "{attached}");
    let status = home.command(&["status"]).output().unwrap();
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["ptys"], 1, "{status}");
    // `status` is not a client: the one back is all that is attached.
    assert_eq!(status["attached"], 1, "{status}");
    assert!(back.close().success());
}

#[test]
fn an_idle_agent_terminal_closes_after_the_limit_and_then_the_daemon_ends() {
    let mut home = Home::new("daemon-agent-pty");
    home.limits = Some((1, 1));
    let mut front = home.front();
    front.hello(None);
    let spawn = json!({ "agent": "claude-code", "project": *home.dir, "cols": 80, "rows": 24 });
    let answer = front.call("pty_spawn", spawn);
    assert!(answer.get("error").is_none(), "{answer}");
    assert!(front.close().success());
    // The stand-in waits on its input and writes nothing, so it is closed
    // for the idle limit, and the daemon ends with nothing left running.
    let place = home.place();
    within("the daemon's end", move || wait_gone(&place)).unwrap();
    assert!(Record::read(&home.place()).is_none());
}

#[test]
fn a_daemon_killed_outright_is_replaced_by_the_next_login() {
    let home = Home::new("daemon-killed");
    let mut front = home.front();
    let first = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert!(front.close().success());
    let record = Record::read(&home.place()).unwrap();
    let killed = Command::new("kill")
        .args(["-9", &record.pid.to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let place = home.place();
    within("the killed daemon's end", move || wait_gone(&place)).unwrap();

    // Its socket and record are left behind, and the next daemon clears them.
    let mut front = home.front();
    let second = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert_ne!(second, first);
    assert!(front.close().success());
}

#[test]
fn a_daemon_told_to_end_by_a_signal_closes_its_relay_sessions_first() {
    let home = Home::new("daemon-signalled");
    let mut front = home.front();
    front.hello(None);
    assert!(front.close().success());
    let record = Record::read(&home.place()).unwrap();
    let signalled = Command::new("kill")
        .args(["-TERM", &record.pid.to_string()])
        .status()
        .unwrap();
    assert!(signalled.success());
    let place = home.place();
    within("the signalled daemon's end", move || wait_gone(&place)).unwrap();
    let log = std::fs::read_to_string(home.place().log()).unwrap();
    assert!(
        log.contains("ending on signal 15: closing the sessions over the relay"),
        "{log}"
    );
}

#[test]
fn a_login_while_the_daemon_ends_waits_for_it_and_starts_the_next() {
    let home = Home::new("daemon-ending");
    let place = home.place();
    // As a daemon that has let go of its socket and not yet of its lock.
    let ending = Lock::take(&place.lock()).unwrap();
    let mut front = home.front();
    let id = front.send_hello(None);
    let hello = within("the front's start", {
        let start_lock = place.run.join("start.lock");
        move || {
            // The front holds the start lock while the daemon it started
            // waits for the ending one's lock.
            while Lock::try_take(&start_lock).unwrap().is_some() {
                std::thread::yield_now();
            }
            drop(ending);
            front.answer(id)
        }
    });
    assert_eq!(hello["result"]["resumed"], false, "{hello}");
    assert!(Record::read(&place).is_some());
}

#[test]
fn an_attached_client_keeps_the_daemon_with_nothing_running() {
    let mut home = Home::new("daemon-attached");
    home.limits = Some((1, 1));
    let mut front = home.front();
    let instance = front.hello(None)["instance"].as_str().unwrap().to_string();
    // What is tested is time passing with nobody leaving: several times the
    // empty limit.
    std::thread::sleep(Duration::from_secs(3));
    let status = home.command(&["status"]).output().unwrap();
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["instance"], instance.as_str(), "{status}");
    assert_eq!(status["attached"], 1, "{status}");
    assert!(front.close().success());
    // Once it leaves, the daemon ends.
    let place = home.place();
    within("the daemon's end", move || wait_gone(&place)).unwrap();
}

#[test]
fn a_front_of_another_build_replaces_an_idle_daemon_and_keeps_a_busy_one() {
    let home = Home::new("daemon-update");
    let place = home.place();
    let pretend = |version: &str| {
        let mut record = Record::read(&place).unwrap();
        record.version = version.into();
        std::fs::write(place.record(), serde_json::to_string(&record).unwrap()).unwrap();
    };
    let pretend_older = || pretend("0.0.1");

    let mut front = home.front();
    let first = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert!(front.close().success());
    pretend_older();
    // Idle: it ends, and this build's daemon starts.
    let mut front = home.front();
    let second = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert_ne!(second, first);
    shell(&mut front, &home.dir);
    assert!(front.close().success());
    pretend_older();
    // Busy: it stays.
    let mut front = home.front();
    let third = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert_eq!(third, second);
    assert!(front.close().success());
    home.stop();

    // A newer one is never replaced by this build, idle or not.
    let mut front = home.front();
    let fourth = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert!(front.close().success());
    pretend("999.0.0");
    let mut front = home.front();
    let fifth = front.hello(None)["instance"].as_str().unwrap().to_string();
    assert_eq!(fifth, fourth);
    assert!(front.close().success());
}

/// A busy daemon older than the build on the disk: the answer to a hello
/// says the newer build waits, a refused hello also says what runs, and a
/// hello that asks for a restart stops the older daemon and its sessions
/// and is answered by this build's.
#[test]
fn a_busy_older_daemon_says_an_update_waits_and_a_restart_replaces_it() {
    let home = Home::new("daemon-waiting");
    let place = home.place();
    let mut front = home.front();
    let first = front.hello(None);
    assert!(first["about"]["waiting"].is_null());
    shell(&mut front, &home.dir);
    assert!(front.close().success());
    let mut record = Record::read(&place).unwrap();
    record.version = "0.0.1".into();
    std::fs::write(place.record(), serde_json::to_string(&record).unwrap()).unwrap();

    let mut front = home.front();
    let id = front.send_hello(None);
    let answer = front.answer(id);
    assert_eq!(answer["result"]["instance"], first["instance"]);
    assert_eq!(answer["about"]["waiting"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        answer["about"]["running"],
        json!({ "integrated": 0, "ptys": 1 })
    );
    assert!(front.close().success());

    let mut front = home.front();
    let refused = front.send(
        "hello",
        json!({ "protocol": [PROTOCOL + 1, PROTOCOL + 1], "daemon": true }),
    );
    let answer = front.answer(refused);
    assert!(answer["error"].is_string(), "{answer}");
    assert_eq!(answer["about"]["waiting"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        answer["about"]["running"],
        json!({ "integrated": 0, "ptys": 1 })
    );
    let _ = front.close();

    let mut front = home.front();
    let id = front.send(
        "hello",
        json!({
            "client": "client-test",
            "label": "test",
            "protocol": [PROTOCOL_OLDEST, PROTOCOL],
            "daemon": true,
            "restart": true,
        }),
    );
    let answer = front.answer(id);
    assert_ne!(answer["result"]["instance"], first["instance"]);
    assert!(answer["about"]["waiting"].is_null());
    let ptys = answer["result"]["sessions"]["ptys"].as_array().unwrap();
    assert!(ptys.is_empty(), "{answer}");
    assert_eq!(
        Record::read(&place).unwrap().version,
        env!("CARGO_PKG_VERSION")
    );
    assert!(front.close().success());
}

#[test]
fn stop_and_status_with_no_daemon_say_so() {
    let home = Home::new("daemon-none");
    assert_eq!(home.stop(), "no daemon runs");
    let status = home.command(&["status"]).output().unwrap();
    assert!(status.status.success());
    assert_eq!(
        String::from_utf8_lossy(&status.stdout).trim(),
        "no daemon runs"
    );
}

/// The desktop's own near end through a dropped connection: its hello
/// names where it was, the daemon sends what it missed, and a terminal
/// asked for again carries on from the first byte it had not had, with
/// nothing twice.
#[test]
fn a_connection_opened_again_resumes_and_its_terminal_carries_on() {
    use chord_core::client::OverProcess;
    use chord_core::Connection;
    let home = Home::new("daemon-reconnect");
    let events = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let connection = Connection::open(
        &mut home.command(&["serve"]),
        Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }),
    )
    .unwrap();
    let hello = json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL], "daemon": true });
    let first = connection
        .hello(hello.clone(), Duration::from_secs(30))
        .unwrap();
    assert!(first["instance"].is_string(), "{first}");
    assert!(connection.keeps_sessions());
    let id = connection
        .call(
            "pty_shell",
            json!({ "project": home.dir.path(), "cols": 80, "rows": 24 }),
        )
        .unwrap();
    let id = id.as_str().unwrap().to_string();
    let seen = Arc::new(Mutex::new(Vec::<u8>::new()));
    let output: chord_core::Output = Box::new({
        let seen = Arc::clone(&seen);
        move |bytes| {
            seen.lock().unwrap().extend_from_slice(bytes);
            true
        }
    });
    connection.attach_terminal(&id, output, None);
    let text =
        |seen: &Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&seen.lock().unwrap()).to_string();
    let until = |want: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !text(&seen).contains(want) {
            assert!(
                std::time::Instant::now() < deadline,
                "no {want} in {}",
                text(&seen)
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    connection
        .call(
            "pty_write",
            json!({ "id": id, "data": "echo one-$((1+1))\n" }),
        )
        .unwrap();
    until("one-2");

    // The connection goes; the shell writes while nobody is there.
    connection.close();
    let mut other = home.front();
    other.hello(None);
    other.call(
        "pty_write",
        json!({ "id": id, "data": "echo two-$((1+2))\n" }),
    );
    other.close();

    connection.reopen(&mut home.command(&["serve"])).unwrap();
    let again = connection.hello(hello, Duration::from_secs(30)).unwrap();
    assert_eq!(again["resumed"], true, "{again}");
    assert_eq!(again["instance"], first["instance"]);
    assert!(connection.reattach_terminals(None).is_empty());
    until("two-3");
    connection
        .call(
            "pty_write",
            json!({ "id": id, "data": "echo three-$((1+3))\n" }),
        )
        .unwrap();
    until("three-4");
    let all = text(&seen);
    assert_eq!(all.matches("one-2").count(), 1, "{all}");
    assert_eq!(all.matches("two-3").count(), 1, "{all}");
    connection.close();
    home.stop();
}

/// A connection with a shell attached, as the app holds one, and what
/// reaches each output given to it.
struct Attached {
    home: Home,
    connection: Arc<chord_core::Connection>,
    id: String,
}

type Seen = Arc<Mutex<Vec<u8>>>;

fn seen_output() -> (Seen, chord_core::Output) {
    let seen = Seen::default();
    let output: chord_core::Output = Box::new({
        let seen = Arc::clone(&seen);
        move |bytes| {
            seen.lock().unwrap().extend_from_slice(bytes);
            true
        }
    });
    (seen, output)
}

fn text(seen: &Seen) -> String {
    String::from_utf8_lossy(&seen.lock().unwrap()).to_string()
}

fn until_seen(seen: &Seen, want: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !text(seen).contains(want) {
        assert!(
            std::time::Instant::now() < deadline,
            "no {want} in {}",
            text(seen)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn attached_shell(label: &str) -> (Attached, Seen) {
    use chord_core::client::OverProcess;
    use chord_core::Connection;
    let home = Home::new(label);
    let events = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let connection = Connection::open(
        &mut home.command(&["serve"]),
        Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }),
    )
    .unwrap();
    let hello = json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL], "daemon": true });
    connection.hello(hello, Duration::from_secs(30)).unwrap();
    let id = connection
        .call(
            "pty_shell",
            json!({ "project": home.dir.path(), "cols": 80, "rows": 24 }),
        )
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let (seen, output) = seen_output();
    connection.attach_terminal(&id, output, None);
    let attached = Attached {
        home,
        connection,
        id,
    };
    (attached, seen)
}

/// A window loaded again in the same run of the app takes up a terminal
/// the connection already had: the new window is sent it from the start,
/// not only what comes after what the old one was sent.
#[test]
fn a_terminal_taken_up_again_on_the_same_connection_is_sent_from_the_start() {
    let (shell, old) = attached_shell("daemon-reattach-again");
    shell
        .connection
        .call(
            "pty_write",
            json!({ "id": shell.id, "data": "echo one-$((1+1))\n" }),
        )
        .unwrap();
    until_seen(&old, "one-2");

    let (new, output) = seen_output();
    let ended = shell
        .connection
        .reattach_terminal(&shell.id, output, None)
        .unwrap();
    assert_eq!(ended, None);
    until_seen(&new, "one-2");
    shell
        .connection
        .call(
            "pty_write",
            json!({ "id": shell.id, "data": "echo two-$((1+2))\n" }),
        )
        .unwrap();
    until_seen(&new, "two-3");
    assert_eq!(text(&new).matches("one-2").count(), 1, "{}", text(&new));
    shell.connection.close();
    shell.home.stop();
}

/// A terminal that ended while no connection heard it is taken up with
/// its last output and how it ended, so the window can end it.
#[test]
fn a_terminal_that_ended_unheard_is_taken_up_with_its_end() {
    let (shell, _old) = attached_shell("daemon-reattach-ended");
    shell.connection.close();
    let mut other = shell.home.front();
    other.hello(None);
    other.call(
        "pty_write",
        json!({ "id": shell.id, "data": "echo last-$((2+2)); exit 3\n" }),
    );
    other.heard.until(|lines| {
        lines
            .iter()
            .any(|l| l["event"] == chord_core::pty::SESSION_ENDED && l["payload"]["id"] == shell.id)
    });
    other.close();

    // A connection of its own, as the app opens after a restart.
    let events = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let connection = <chord_core::Connection as chord_core::client::OverProcess>::open(
        &mut shell.home.command(&["serve"]),
        Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }),
    )
    .unwrap();
    let hello = json!({ "protocol": [PROTOCOL_OLDEST, PROTOCOL], "daemon": true });
    connection.hello(hello, Duration::from_secs(30)).unwrap();
    let (new, output) = seen_output();
    let ended = connection
        .reattach_terminal(&shell.id, output, None)
        .unwrap();
    assert_eq!(ended, Some(json!({ "code": 3, "clean": false })));
    until_seen(&new, "last-4");
    assert!(!events
        .lock()
        .unwrap()
        .iter()
        .any(|(event, _)| event == chord_core::pty::SESSION_ENDED));
    shell.home.stop();
}
