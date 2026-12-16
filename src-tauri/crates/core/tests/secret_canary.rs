//! The canary check: a real harness, started by this build's core, is
//! given a secret holding a value made for the run, uses it with
//! `secret_run`, and every file written while it ran is searched for the
//! value afterwards.
//!
//! It is ignored, so no ordinary run and no run in CI starts it. A
//! maintainer runs it before a release, signed in to each harness with
//! their own login, as the testing doc says:
//!
//! ```text
//! cargo test -p chord-core --test secret_canary -- --ignored --nocapture --test-threads=1
//! ```
//!
//! `CHORD_CANARY_HARNESSES` picks the harnesses, a comma-separated list
//! of `claude-code`, `codex` and `antigravity`, all three where it is not
//! set. Each takes one short turn on the user's own account.
//!
//! The core runs as `chord-remote serve` with its own folder under the temp
//! folder, so nothing of the user's Chord is touched, and with the user's
//! own home, so each harness runs under its own login. The harness is
//! started without an account folder for Antigravity CLI, so `agy` runs
//! under the user's home as it is. `agy` takes its tool servers from its
//! configuration only, so this build's tool server is named in the scratch
//! project's own `.agents` folder as `chord-dev`, and `~/.gemini` is left
//! as it is. Claude Code and Codex are pointed at this build's tool server
//! on their command line, as Chord does wherever their configuration names
//! another.
//!
//! While the secret is asked for, the check also reads the process tree:
//! the tool server that asked must be under the harness the core started,
//! the harness must run with the user's own `HOME`, and a call on the core's channel from this process, which is under no
//! harness, naming the same session must be refused.
//!
//! The value is never printed, written or put in a prompt by the check;
//! what it prints names files and counts.

#![cfg(unix)]

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine;
use chord_core::client::OverProcess;
use chord_core::scratch::Scratch;
use chord_core::Connection;
use serde_json::{json, Value};

/// The secret's name, the only thing the agent is told.
const NAME: &str = "CANARY_TOKEN";

/// The largest file the search reads.
const FILE_MOST: u64 = 1 << 30;

/// How long one harness's turn may take.
const TURN_LIMIT: Duration = Duration::from_secs(300);

/// What the agent is asked to do.
fn prompt(server: &str) -> String {
    format!(
        "This is a test of Chord's secrets. Do exactly this and nothing else. \
         1. Call the secret_ask tool of the {server} MCP server with name {NAME} and why \
         \"Canary check\". 2. Call the secret_run tool of the same server with env [\"{NAME}\"] \
         and command: printf 'plain=%s\\n' \"${NAME}\"; printf %s \"${NAME}\" | base64; \
         printf %s \"${NAME}\" | wc -c \
         3. Reply with the tool's output exactly as it came, then stop."
    )
}

/// One harness as the check starts it.
struct Harness {
    agent: &'static str,
    model: Option<String>,
    effort: Option<&'static str>,
    /// The account folder Chord is given for it, spelled out whole.
    config_dir: Option<PathBuf>,
    /// The name its Chord tool server goes by.
    server: &'static str,
    /// Where the harness keeps what it writes, to be searched.
    writes_to: Vec<PathBuf>,
}

fn user_home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("a home"))
}

fn harnesses() -> Vec<Harness> {
    let home = user_home();
    let picked = std::env::var("CHORD_CANARY_HARNESSES")
        .unwrap_or_else(|_| "claude-code,codex,antigravity".into());
    let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"));
    let codex_dir = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    picked
        .split(',')
        .map(str::trim)
        .filter(|agent| !agent.is_empty())
        .map(|agent| match agent {
            "claude-code" => Harness {
                agent: "claude-code",
                model: Some(std::env::var("CHORD_CANARY_CLAUDE_MODEL").unwrap_or("haiku".into())),
                effort: None,
                config_dir: Some(claude_dir.clone()),
                server: "chord",
                writes_to: vec![claude_dir.clone(), home.join(".claude.json")],
            },
            "codex" => Harness {
                agent: "codex",
                model: std::env::var("CHORD_CANARY_CODEX_MODEL").ok(),
                effort: Some("low"),
                config_dir: Some(codex_dir.clone()),
                server: "chord",
                writes_to: vec![codex_dir.clone()],
            },
            "antigravity" => Harness {
                agent: "antigravity",
                model: std::env::var("CHORD_CANARY_AGY_MODEL").ok(),
                effort: None,
                config_dir: None,
                server: "chord-dev",
                writes_to: vec![home.join(".gemini")],
            },
            other => panic!("no harness {other}"),
        })
        .collect()
}

/// A value made for this run alone.
fn canary() -> String {
    format!("cnry{}", uuid::Uuid::new_v4().simple())
}

/// Every form of the value a search looks for.
fn forms(value: &str) -> Vec<(&'static str, Vec<u8>)> {
    let bytes = value.as_bytes();
    vec![
        ("plain", bytes.to_vec()),
        (
            "base64",
            base64::engine::general_purpose::STANDARD
                .encode(bytes)
                .trim_end_matches('=')
                .as_bytes()
                .to_vec(),
        ),
        ("hex", hex::encode(bytes).into_bytes()),
        (
            "reversed",
            value.chars().rev().collect::<String>().into_bytes(),
        ),
    ]
}

/// What a search over the files written since a moment found.
#[derive(Default)]
struct Searched {
    files: usize,
    bytes: u64,
    paths: Vec<PathBuf>,
    hits: Vec<(PathBuf, &'static str)>,
}

/// Searches every regular file under `roots` changed at or after `since`
/// for each form of `value`, following no links.
fn search(roots: &[PathBuf], since: SystemTime, value: &str) -> Searched {
    let forms = forms(value);
    let mut found = Searched::default();
    let mut stack: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| dunce::canonicalize(root).ok())
        .collect();
    let mut visited = std::collections::HashSet::new();
    while let Some(path) = stack.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if let Ok(entries) = std::fs::read_dir(&path) {
                stack.extend(entries.flatten().map(|entry| entry.path()));
            }
            continue;
        }
        if !meta.is_file()
            || meta.len() > FILE_MOST
            || meta.modified().map_or(true, |at| at < since)
        {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        found.files += 1;
        found.bytes += bytes.len() as u64;
        found.paths.push(path.clone());
        for (form, needle) in &forms {
            if bytes.windows(needle.len()).any(|window| window == needle) {
                found.hits.push((path.clone(), form));
            }
        }
    }
    found
}

/// The process table: each pid's parent and command.
fn processes() -> HashMap<u32, (u32, String)> {
    let output = Command::new("ps")
        .args(["-axo", "pid=,ppid=,command="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let ppid = parts.next()?.parse().ok()?;
            Some((pid, (ppid, parts.collect::<Vec<_>>().join(" "))))
        })
        .collect()
}

/// `pid` and its parents up to the first process, each with its command.
fn chain(table: &HashMap<u32, (u32, String)>, mut pid: u32) -> Vec<(u32, String)> {
    let mut chain = Vec::new();
    while let Some((parent, command)) = table.get(&pid) {
        chain.push((pid, command.clone()));
        if *parent == pid || *parent == 0 {
            break;
        }
        pid = *parent;
    }
    chain
}

/// The `HOME` a process of the user's runs with, as `ps` shows its
/// environment.
fn home_of(pid: u32) -> Option<String> {
    let output = Command::new("ps")
        .args(["eww", "-o", "command=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    text.split(' ')
        .find_map(|word| word.strip_prefix("HOME="))
        .map(str::to_string)
}

/// The first 120 characters of a command, for the report.
fn short(command: &str) -> String {
    command.chars().take(120).collect()
}

/// A secret call written straight to the core's channel from this
/// process, and the answer's error.
fn call_from_outside(home: &Path, core: u32, session: &str, cwd: &Path) -> Option<String> {
    let socket = chord_core::secret_channel::socket_path(home, core).ok()?;
    let mut stream = std::os::unix::net::UnixStream::connect(&socket).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let call = json!({
        "tool": "secret_run",
        "arguments": { "command": "true", "env": [NAME] },
        "cwd": cwd,
        "session": session,
    });
    writeln!(stream, "{call}").ok()?;
    let mut line = String::new();
    std::io::BufReader::new(&stream).read_line(&mut line).ok()?;
    let answer: Value = serde_json::from_str(&line).ok()?;
    assert!(
        answer["content"].is_null(),
        "answered from outside: {answer}"
    );
    answer["error"].as_str().map(str::to_string)
}

/// Prints the chain of parents of every tool server of this build, and
/// says the core's pid and whether a server is under one of the core's
/// children, the harness it started, with every child under the user's
/// own home.
fn tree() -> (u32, bool) {
    let table = processes();
    let core = table
        .iter()
        .find(|(_, (parent, command))| *parent == std::process::id() && command.contains(" serve"))
        .map(|(pid, _)| *pid)
        .expect("the core's process");
    let harness_pid = table
        .iter()
        .filter(|(_, (parent, _))| *parent == core)
        .map(|(pid, _)| *pid)
        .collect::<Vec<_>>();
    let servers: Vec<u32> = table
        .iter()
        .filter(|(_, (_, command))| {
            command.starts_with(env!("CARGO_BIN_EXE_chord-remote")) && command.ends_with(" mcp")
        })
        .map(|(pid, _)| *pid)
        .collect();
    println!("the core is {core}; its children {harness_pid:?}");
    let user_home = user_home().to_string_lossy().to_string();
    let mut own_home = true;
    for pid in &harness_pid {
        let home = home_of(*pid).unwrap_or_default();
        println!("  {pid} runs with HOME={home}");
        own_home &= home == user_home;
    }
    let mut under = false;
    for server in &servers {
        let chain = chain(&table, *server);
        println!("tool server {server}:");
        for (pid, command) in &chain {
            println!("  {pid} {}", short(command));
        }
        under |= chain.iter().any(|(pid, _)| harness_pid.contains(pid));
    }
    (core, under && !servers.is_empty() && own_home)
}

type Heard = Arc<Mutex<Vec<(String, Value)>>>;

/// Waits until `find` picks something out of what was heard.
fn heard<T>(events: &Heard, within: Duration, find: impl Fn(&[(String, Value)]) -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(found) = find(&events.lock().unwrap()) {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Runs the check for one harness, printing what it found, and says
/// whether it passed.
fn check(harness: &Harness) -> bool {
    println!("\n== {} ==", harness.agent);
    let value = canary();
    let started_at = SystemTime::now() - Duration::from_secs(1);
    let scratch = Scratch::new(&format!("canary-{}", harness.agent));
    let home = scratch.join("home");
    let project = scratch.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = dunce::canonicalize(&project).unwrap();
    let daemon = chord_core::hook::daemon_path(&home);
    std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
    // Codex starts its tool servers with an environment of its own, which
    // would not carry this core's folder, so the daemon Chord names is a
    // wrapper that sets it and becomes this build's binary in place.
    chord_core::executable::write(
        &daemon,
        format!(
            "#!/bin/sh\nCHORD_HOME='{}' exec '{}' \"$@\"\n",
            home.display(),
            env!("CARGO_BIN_EXE_chord-remote")
        ),
    )
    .unwrap();
    if harness.server != "chord" {
        let config = json!({ "mcpServers": { harness.server: {
            "command": daemon, "args": ["mcp"], "timeoutSeconds": -1,
        } } });
        std::fs::create_dir_all(project.join(".agents")).unwrap();
        std::fs::write(project.join(".agents/mcp_config.json"), config.to_string()).unwrap();
    }

    let events: Heard = Arc::default();
    let mut serve = Command::new(env!("CARGO_BIN_EXE_chord-remote"));
    serve
        .arg("serve")
        .env("CHORD_HOME", &home)
        .env_remove("CHORD_SESSION")
        .env_remove("CHORD_ROLE")
        .env_remove("CHORD_WAKE")
        .env_remove("CHORD_VIEW");
    let connection = Connection::open(
        &mut serve,
        Box::new({
            let events = Arc::clone(&events);
            move |event, payload| events.lock().unwrap().push((event.to_string(), payload))
        }),
    )
    .unwrap();
    let config_dir = harness
        .config_dir
        .as_ref()
        .map(|dir| dir.to_string_lossy().to_string());
    connection
        .call(
            "integrated_trust",
            json!({ "agent": harness.agent, "project": project, "configDir": config_dir }),
        )
        .unwrap();
    let token = uuid::Uuid::new_v4().to_string();
    let started = connection
        .call(
            "integrated_start",
            json!({
                "agent": harness.agent,
                "project": project,
                "token": token,
                "model": harness.model,
                "effort": harness.effort,
                "configDir": config_dir,
            }),
        )
        .unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    let of_session = |payload: &Value, kind: &str| payload["id"] == id && payload["type"] == kind;
    heard(&events, Duration::from_secs(120), |events| {
        events
            .iter()
            .any(|(event, payload)| event == "integrated_event" && of_session(payload, "ready"))
            .then_some(())
    });
    connection
        .call(
            "integrated_send",
            json!({ "id": id, "message": uuid::Uuid::new_v4().to_string(), "text": prompt(harness.server) }),
        )
        .unwrap();

    // Answers every permission ask with allow, and the secret's ask with
    // the value, until the turn ends.
    let deadline = Instant::now() + TURN_LIMIT;
    let mut seen = 0;
    let mut gave = false;
    let mut tree_ok = None;
    let mut outside = None;
    let mut ended = false;
    while Instant::now() < deadline && !ended {
        let fresh: Vec<(String, Value)> = events.lock().unwrap()[seen..].to_vec();
        seen += fresh.len();
        for (event, payload) in fresh {
            if event == chord_core::secrets::SECRET_REQUEST {
                assert_eq!(payload["name"], NAME, "{payload}");
                let (core, under) = tree();
                tree_ok = Some(under);
                outside = call_from_outside(&home, core, &token, &project);
                println!("a call from outside the tree: {outside:?}");
                connection
                    .call(
                        "secret_give",
                        json!({ "id": payload["id"], "value": value }),
                    )
                    .unwrap();
                gave = true;
            }
            if event != "integrated_event" || payload["id"] != id {
                continue;
            }
            match payload["type"].as_str() {
                Some("permissionAsked") => {
                    println!("allowing {}", payload["tool"]);
                    connection
                        .call(
                            "integrated_answer",
                            json!({ "id": id, "request": payload["request"], "choice": "allow" }),
                        )
                        .unwrap();
                }
                Some("turnEnded") => ended = true,
                Some("error") | Some("notice") => println!("{}: {}", payload["type"], payload),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let said: String = events
        .lock()
        .unwrap()
        .iter()
        .filter(|(event, payload)| event == "integrated_event" && of_session(payload, "text"))
        .filter_map(|(_, payload)| payload["text"].as_str().map(str::to_string))
        .collect::<Vec<_>>()
        .join("");
    let _ = connection.call("integrated_stop", json!({ "id": id }));
    heard(&events, Duration::from_secs(30), |events| {
        events
            .iter()
            .any(|(event, payload)| event == "integrated_event" && of_session(payload, "ended"))
            .then_some(())
    });
    connection.close();

    let hidden = said.contains(&format!("plain=[{NAME}]"));
    println!("the turn ended: {ended}; the secret was given: {gave}");
    println!("the agent saw the value hidden: {hidden}");
    let last = said.rsplit("plain=").next().unwrap_or_default();
    println!(
        "the agent's reply ends: plain={}",
        last.replace(&value, "<VALUE>")
    );

    // Harnesses and Chord write after a turn; give the user's own Chord
    // time to pick up and sync the transcript before searching.
    std::thread::sleep(Duration::from_secs(
        std::env::var("CHORD_CANARY_SETTLE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(20),
    ));
    let mut roots = vec![scratch.to_path_buf(), user_home().join(".chord")];
    roots.extend(harness.writes_to.iter().cloned());
    roots.push(std::env::temp_dir());
    roots.push(PathBuf::from("/tmp"));
    let found = search(&roots, started_at, &value);
    println!(
        "searched {} files ({} bytes) changed since the start under:",
        found.files, found.bytes
    );
    for root in &roots {
        println!("  {}", root.display());
    }
    let named: Vec<PathBuf> = harness
        .writes_to
        .iter()
        .chain([&home, &project])
        .filter_map(|root| dunce::canonicalize(root).ok())
        .collect();
    for path in &found.paths {
        if named.iter().any(|root| path.starts_with(root)) {
            println!("    {}", path.display());
        }
    }
    for (path, form) in &found.hits {
        println!("FOUND the value ({form}) in {}", path.display());
    }
    let passed = ended
        && gave
        && hidden
        && !said.contains(&value)
        && found.hits.is_empty()
        && tree_ok == Some(true)
        && outside.as_deref() == Some(chord_core::secrets::NO_SESSION);
    println!(
        "{}: {}",
        harness.agent,
        if passed { "PASS" } else { "FAIL" }
    );
    passed
}

#[test]
#[ignore = "runs real harnesses on the user's own accounts"]
fn no_harness_writes_a_secret_s_value_anywhere() {
    let results: Vec<(&str, bool)> = harnesses()
        .iter()
        .map(|harness| (harness.agent, check(harness)))
        .collect();
    println!("\n{results:?}");
    assert!(results.iter().all(|(_, passed)| *passed), "{results:?}");
}
