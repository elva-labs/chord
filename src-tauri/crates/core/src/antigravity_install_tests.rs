use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::*;
use crate::scratch::Scratch;

/// The payloads `agy` 1.5.20 gave its hooks in the spike's runs, one a
/// line: `SessionStart`, `PreInvocation` 0 and 1, `PreToolUse` on a
/// command, `PostToolUse`, `PostInvocation`, `Stop` ending a turn and its
/// held second round, `Stop` on an error, `PreToolUse` on Chord's server
/// and on reading a tool's schema.
const PAYLOADS: &str = include_str!("../fixtures/antigravity/hooks.jsonl");

fn payload(event: &str, pick: impl Fn(&Value) -> bool) -> Value {
    PAYLOADS
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|value| value["hookEventName"] == event && pick(value))
        .unwrap()
}

/// A scratch home with `agy` on the PATH the install is given, and a
/// project folder in it.
fn fixture(label: &str) -> (Scratch, PathBuf, HashMap<String, String>) {
    let home = Scratch::new(label);
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(bin.join("agy"), "#!/bin/sh\n").unwrap();
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let env = HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())]);
    (home, project, env)
}

/// The daemon here: a stand-in that says what it was asked and what it
/// read, so a command is seen to reach it.
fn with_daemon(home: &Path) {
    let daemon = daemon_path(home);
    std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
    crate::executable::write(
        &daemon,
        "#!/bin/sh\nread -r input\nprintf 'daemon %s %s\\n' \"$1\" \"$input\"\n",
    )
    .unwrap();
}

fn install(home: &Path, folder: &Path, env: &HashMap<String, String>) {
    let ctx = InstallCtx {
        home,
        accounts: &[],
        env,
    };
    ANTIGRAVITY_INSTALLER.add_hooks(&ctx, folder, &[]).unwrap();
    ANTIGRAVITY_INSTALLER
        .point_accounts(&ctx, &[folder.to_path_buf()], &|_| false)
        .unwrap();
}

fn installed(home: &Path, folder: &Path, env: &HashMap<String, String>) -> bool {
    let ctx = InstallCtx {
        home,
        accounts: &[],
        env,
    };
    ANTIGRAVITY_INSTALLER.status(&ctx, &[folder.to_path_buf()])[0].installed
}

/// A file with the scratch home written as HOME.
#[cfg(unix)]
fn written(home: &Path, file: &Path) -> String {
    let text = std::fs::read_to_string(file).unwrap();
    let resolved = dunce::canonicalize(home).unwrap();
    text.replace(&*resolved.to_string_lossy(), "HOME")
        .replace(&*home.to_string_lossy(), "HOME")
}

#[cfg(unix)]
#[test]
fn an_install_into_an_empty_config_is_as_pinned() {
    let (home, project, env) = fixture("agy-install-fresh");
    with_daemon(&home);
    assert!(!installed(&home, &project, &env));
    // agy makes its servers file empty.
    std::fs::create_dir_all(servers_path(&home).parent().unwrap()).unwrap();
    std::fs::write(servers_path(&home), "").unwrap();
    install(&home, &project, &env);
    assert_eq!(
        written(&home, &hooks_path(&home)),
        include_str!("../fixtures/antigravity/fresh-hooks.json")
    );
    assert_eq!(
        written(&home, &servers_path(&home)),
        "{\n  \"mcpServers\": {\n    \"chord\": {\n      \"args\": [\n        \"mcp\"\n      ],\n      \"command\": \"HOME/.chord/bin/chord-remote\",\n      \"timeoutSeconds\": -1\n    }\n  }\n}\n"
    );
    assert!(installed(&home, &project, &env));
    assert!(ANTIGRAVITY_INSTALLER.hears_turns(&home, &project));
    assert!(ANTIGRAVITY_INSTALLER.points_at(
        &home,
        &env,
        &project,
        None,
        &daemon_path(&home).to_string_lossy()
    ));
    // A folder not installed for is not heard, though the set is there.
    let other = home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    assert!(!ANTIGRAVITY_INSTALLER.hears_turns(&home, &other));
    assert!(!installed(&home, &other, &env));
}

/// The user's own hook sets and servers, spaced and ordered as no
/// serializer would, which an install and a removal leave byte for byte.
#[cfg(unix)]
const THEIR_HOOKS: &str = "{\n    \"mine\": {\"Stop\": [{\"type\":\"command\",\"command\":\"say done\"}]},\n  \"z-first\":{ \"enabled\": false }\n}\n";
#[cfg(unix)]
const THEIR_SERVERS: &str = "{\"mcpServers\":{\n  \"zeta\": {\"command\": \"z\", \"env\": {\"K\": \"v\"}},\n  \"alpha\": {\"serverUrl\": \"https://x\"}\n}, \"other\": [1,2]}";

#[cfg(unix)]
#[test]
fn an_install_beside_the_user_s_own_keeps_theirs_and_twice_changes_nothing() {
    let (home, project, env) = fixture("agy-install-theirs");
    with_daemon(&home);
    std::fs::create_dir_all(hooks_path(&home).parent().unwrap()).unwrap();
    std::fs::write(hooks_path(&home), THEIR_HOOKS).unwrap();
    std::fs::write(servers_path(&home), THEIR_SERVERS).unwrap();
    install(&home, &project, &env);
    let hooks = std::fs::read_to_string(hooks_path(&home)).unwrap();
    let servers = std::fs::read_to_string(servers_path(&home)).unwrap();
    let set = serde_json::to_string(&hook_set(&home)).unwrap();
    assert_eq!(json_text::get(&hooks, &[], "chord"), Some(hook_set(&home)));
    assert_eq!(json_text::remove(&hooks, &[], "chord").0, THEIR_HOOKS);
    assert!(
        hooks.contains("},\n  \"chord\": {"),
        "spaced as theirs: {hooks}"
    );
    assert_eq!(
        json_text::get(&servers, &["mcpServers"], "chord"),
        Some(server_entry(&home))
    );
    assert_eq!(
        json_text::remove(&servers, &["mcpServers"], "chord").0,
        THEIR_SERVERS
    );

    install(&home, &project, &env);
    assert_eq!(std::fs::read_to_string(hooks_path(&home)).unwrap(), hooks);
    assert_eq!(
        std::fs::read_to_string(servers_path(&home)).unwrap(),
        servers
    );
    assert!(installed(&home, &project, &env));

    // A set of Chord's in an older form is brought up to date in place.
    std::fs::write(hooks_path(&home), hooks.replace(&set, r#"{"Stop":[]}"#)).unwrap();
    assert!(!installed(&home, &project, &env));
    install(&home, &project, &env);
    assert_eq!(std::fs::read_to_string(hooks_path(&home)).unwrap(), hooks);
}

#[cfg(unix)]
#[test]
fn a_removal_leaves_the_user_s_entries_and_waits_for_the_last_folder() {
    let (home, project, env) = fixture("agy-removal");
    with_daemon(&home);
    std::fs::create_dir_all(hooks_path(&home).parent().unwrap()).unwrap();
    std::fs::write(hooks_path(&home), THEIR_HOOKS).unwrap();
    std::fs::write(servers_path(&home), THEIR_SERVERS).unwrap();
    let tree = home.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    install(&home, &project, &env);
    install(&home, &tree, &env);

    ANTIGRAVITY_INSTALLER
        .remove_hooks(&home, &tree, &[])
        .unwrap();
    assert!(!ANTIGRAVITY_INSTALLER.hears_turns(&home, &tree));
    assert!(
        ANTIGRAVITY_INSTALLER.hears_turns(&home, &project),
        "the project keeps the set"
    );

    ANTIGRAVITY_INSTALLER
        .remove_hooks(&home, &project, &[])
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(hooks_path(&home)).unwrap(),
        THEIR_HOOKS
    );
    assert_eq!(
        std::fs::read_to_string(servers_path(&home)).unwrap(),
        THEIR_SERVERS
    );
    assert!(!installed(&home, &project, &env));
}

#[cfg(unix)]
#[test]
fn a_removal_from_an_empty_config_leaves_it_as_agy_makes_it() {
    let (home, project, env) = fixture("agy-removal-fresh");
    with_daemon(&home);
    std::fs::create_dir_all(servers_path(&home).parent().unwrap()).unwrap();
    std::fs::write(servers_path(&home), "").unwrap();
    install(&home, &project, &env);
    // A folder that is gone holds no install back.
    let gone = home.join("gone");
    std::fs::create_dir_all(&gone).unwrap();
    install(&home, &gone, &env);
    std::fs::remove_dir(&gone).unwrap();
    ANTIGRAVITY_INSTALLER
        .remove_hooks(&home, &project, &[])
        .unwrap();
    assert!(!hooks_path(&home).exists());
    assert_eq!(std::fs::read_to_string(servers_path(&home)).unwrap(), "");
}

#[cfg(unix)]
#[test]
fn nothing_is_written_where_agy_is_not_found_or_a_file_cannot_be_read() {
    let (home, project, _) = fixture("agy-none");
    with_daemon(&home);
    let none = HashMap::new();
    install(&home, &project, &none);
    assert!(!home.join(".gemini").exists());
    assert!(installed(&home, &project, &none), "nothing to install");
    assert!(!ANTIGRAVITY_INSTALLER.hears_turns(&home, &project));

    let (home, project, env) = fixture("agy-broken");
    std::fs::create_dir_all(hooks_path(&home).parent().unwrap()).unwrap();
    std::fs::write(hooks_path(&home), "{ not json").unwrap();
    let ctx = InstallCtx {
        home: &home,
        accounts: &[],
        env: &env,
    };
    assert!(ANTIGRAVITY_INSTALLER
        .add_hooks(&ctx, &project, &[])
        .is_err());
    assert_eq!(
        std::fs::read_to_string(hooks_path(&home)).unwrap(),
        "{ not json"
    );
}

/// Nothing is written on Windows, where `agy`'s hook shell is not known,
/// though `agy` is found: the part is not set up and no turn is heard.
#[cfg(windows)]
#[test]
fn nothing_is_installed_on_windows() {
    let (home, project, env) = fixture("agy-windows");
    crate::executable::write(home.join("bin").join("agy.cmd"), "@echo off\r\n").unwrap();
    with_daemon(&home);
    install(&home, &project, &env);
    assert!(!home.join(".gemini").exists());
    assert!(!folders_path(&home).exists());
    assert!(!installed(&home, &project, &env));
    assert!(!ANTIGRAVITY_INSTALLER.hears_turns(&home, &project));
}

/// An install of one folder and the removal of the last other, at once,
/// never leave the folder noted without the set.
#[cfg(unix)]
#[test]
fn an_install_beside_a_removal_leaves_the_note_and_the_set_agreeing() {
    let (home, project, env) = fixture("agy-race");
    with_daemon(&home);
    let other = home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    for _ in 0..20 {
        install(&home, &other, &env);
        ANTIGRAVITY_INSTALLER
            .remove_hooks(&home, &project, &[])
            .unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| install(&home, &project, &env));
            scope.spawn(|| {
                ANTIGRAVITY_INSTALLER
                    .remove_hooks(&home, &other, &[])
                    .unwrap()
            });
        });
        assert!(ANTIGRAVITY_INSTALLER.hears_turns(&home, &project));
        assert!(installed(&home, &project, &env));
    }
}

/// A status that finds every noted folder gone takes the set and the entry
/// out, as the removal of the last folder would, and keeps the user's own.
#[cfg(unix)]
#[test]
fn a_status_with_no_noted_folder_left_takes_the_set_out() {
    let (home, _, env) = fixture("agy-sweep");
    with_daemon(&home);
    std::fs::create_dir_all(hooks_path(&home).parent().unwrap()).unwrap();
    std::fs::write(hooks_path(&home), THEIR_HOOKS).unwrap();
    std::fs::write(servers_path(&home), THEIR_SERVERS).unwrap();
    let gone = home.join("gone");
    std::fs::create_dir_all(&gone).unwrap();
    install(&home, &gone, &env);
    let other = home.join("other");
    std::fs::create_dir_all(&other).unwrap();

    // While a noted folder is there, a status changes nothing.
    assert!(!installed(&home, &other, &env));
    assert!(json_text::get(&read(&hooks_path(&home)).unwrap(), &[], SET).is_some());

    std::fs::remove_dir(&gone).unwrap();
    assert!(!installed(&home, &other, &env));
    assert_eq!(read(&hooks_path(&home)).unwrap(), THEIR_HOOKS);
    assert_eq!(read(&servers_path(&home)).unwrap(), THEIR_SERVERS);
    assert_eq!(read(&folders_path(&home)).unwrap(), "[]\n");
}

/// A file that gives `chord` twice is one Chord cannot change and does not
/// read: `agy` runs the last of them, and the first may be another.
#[cfg(unix)]
#[test]
fn a_file_giving_chord_twice_is_left_as_it_is() {
    let (home, project, env) = fixture("agy-twice");
    with_daemon(&home);
    let daemon = daemon_path(&home).to_string_lossy().to_string();
    let twice = format!(
        r#"{{"mcpServers":{{"chord":{{"command":{daemon:?}}},"chord":{{"command":"elsewhere"}}}}}}"#
    );
    std::fs::create_dir_all(servers_path(&home).parent().unwrap()).unwrap();
    std::fs::write(servers_path(&home), &twice).unwrap();
    let ctx = InstallCtx {
        home: &home,
        accounts: &[],
        env: &env,
    };
    let error = ANTIGRAVITY_INSTALLER
        .point_accounts(&ctx, std::slice::from_ref(&project), &|_| false)
        .unwrap_err();
    assert!(error.contains("gives \"chord\" twice"), "{error}");
    assert_eq!(read(&servers_path(&home)).unwrap(), twice);
    assert!(!ANTIGRAVITY_INSTALLER.points_at(&home, &env, &project, None, &daemon));

    let hooks = r#"{"chord": {}, "chord": {}}"#;
    std::fs::write(hooks_path(&home), hooks).unwrap();
    assert!(ANTIGRAVITY_INSTALLER
        .add_hooks(&ctx, &project, &[])
        .is_err());
    assert_eq!(read(&hooks_path(&home)).unwrap(), hooks);
    assert!(ANTIGRAVITY_INSTALLER
        .remove_hooks(&home, &project, &[])
        .is_err());
    assert_eq!(read(&hooks_path(&home)).unwrap(), hooks);
}

/// Runs a hook's command as `agy` does, through the shell, with the
/// payload on its input and the variables given, and gives what it
/// printed.
#[cfg(unix)]
fn run(command: &str, input: &str, vars: &[(&str, &str)]) -> String {
    use std::io::Write;
    let mut child = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .envs(vars.iter().copied())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // A command that leaves without reading its input closes the pipe,
    // which is no failure of the command.
    match child.stdin.take().unwrap().write_all(input.as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => panic!("{error}"),
        _ => {}
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{command}");
    String::from_utf8(output.stdout).unwrap()
}

#[cfg(unix)]
fn commands(home: &Path, event: &str) -> Vec<String> {
    let set = hook_set(home);
    set[event]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|entry| match entry.get("hooks") {
            Some(hooks) => hooks.as_array().unwrap().clone(),
            None => vec![entry.clone()],
        })
        .map(|hook| hook["command"].as_str().unwrap().to_string())
        .collect()
}

const TOKEN: &str = "0b4c2a5e-77d1-4e39-9a51-6f3f0e2c1d10";

#[cfg(unix)]
#[test]
fn only_the_hold_runs_in_a_chord_conversation_and_nothing_runs_outside_chord() {
    let home = Scratch::new("agy-commands-gate");
    with_daemon(&home);
    let log = activity_path(&home);
    for event in ["SessionStart", "PreInvocation", "Stop", "PreToolUse"] {
        let input = payload(
            if event == "PreToolUse" {
                "PreToolUse"
            } else {
                event
            },
            |_| true,
        )
        .to_string();
        for command in commands(&home, event) {
            for vars in [
                vec![],
                vec![("CHORD_SESSION", "")],
                vec![("CHORD_SESSION", TOKEN), ("CHORD_VIEW", "conversation")],
            ] {
                let answer = run(&command, &input, &vars);
                if command.contains(HOLD_COMMAND) && vars.contains(&("CHORD_VIEW", "conversation"))
                {
                    assert_eq!(answer, format!("daemon {HOLD_COMMAND} {input}\n"));
                } else {
                    assert_eq!(answer, "", "{event} {vars:?}");
                }
            }
        }
    }
    assert!(!log.exists());
    assert!(!ids_dir(&home).exists());
}

#[cfg(unix)]
#[test]
fn each_command_in_a_terminal_session_logs_finds_the_id_and_asks_the_daemon() {
    let home = Scratch::new("agy-commands");
    let log = activity_path(&home);
    let session = [("CHORD_SESSION", TOKEN), ("CHORD_VIEW", "terminal")];
    let start = payload("SessionStart", |_| true);

    // Without a daemon, SessionStart logs, writes the id and prints the
    // start file in the shell; Stop goes to the log and nothing asks the
    // daemon.
    assert!(hook_set(&home).get("PreToolUse").is_none());
    let id = start["conversationId"].as_str().unwrap();
    let out = run(
        &commands(&home, "SessionStart")[0],
        &format!("{start}\n"),
        &[session[0], session[1], ("ANTIGRAVITY_CONVERSATION_ID", id)],
    );
    assert_eq!(out, "");
    assert_eq!(
        std::fs::read_to_string(id_path(&home, TOKEN)).unwrap(),
        format!("{id}\n")
    );
    let file = home.join("start.json");
    std::fs::write(&file, r#"{"injectSteps":[]}"#).unwrap();
    let out = run(
        &commands(&home, "SessionStart")[0],
        &start.to_string(),
        &[session[0], session[1], (START_VAR, &file.to_string_lossy())],
    );
    assert_eq!(out, r#"{"injectSteps":[]}"#);
    // A token that is not one is not made a path of.
    run(
        &commands(&home, "SessionStart")[0],
        &start.to_string(),
        &[
            ("CHORD_SESSION", "../x"),
            ("ANTIGRAVITY_CONVERSATION_ID", id),
        ],
    );
    assert!(!ids_dir(&home).join("../x").exists());
    assert_eq!(
        run(
            &commands(&home, "Stop")[0],
            &payload("Stop", |_| true).to_string(),
            &session
        ),
        ""
    );

    with_daemon(&home);
    std::fs::remove_file(&log).unwrap();
    assert_eq!(
        run(
            &commands(&home, "SessionStart")[0],
            &format!("{start}\n"),
            &[session[0], session[1], ("ANTIGRAVITY_CONVERSATION_ID", id)],
        ),
        format!("daemon {START_COMMAND} {start}\n")
    );

    let invocation = payload("PreInvocation", |value| value["invocationNum"] == 0);
    assert_eq!(
        run(
            &commands(&home, "PreInvocation")[0],
            &format!("{invocation}\n"),
            &session
        ),
        ""
    );
    // The daemon is asked on the stop and the call of a tool, with the
    // payload on its input.
    let stop = payload("Stop", |_| true);
    assert_eq!(
        run(&commands(&home, "Stop")[0], &format!("{stop}\n"), &session),
        format!("daemon {STOP_COMMAND} {stop}\n")
    );
    let call = payload("PreToolUse", |value| {
        value["toolCall"]["name"] == "call_mcp_tool"
    });
    assert_eq!(
        run(
            &commands(&home, "PreToolUse")[0],
            &format!("{call}\n"),
            &session
        ),
        format!("daemon {APPROVE_COMMAND} {call}\n")
    );
    assert_eq!(hook_set(&home)["PreToolUse"][0]["matcher"], "call_mcp_tool");
    let shell = payload("PreToolUse", |value| {
        value["toolCall"]["name"] == "run_command"
    });
    assert_eq!(
        run(
            &commands(&home, "PreToolUse")[1],
            &format!("{shell}\n"),
            &session
        ),
        format!("daemon {HOLD_COMMAND} {shell}\n")
    );
    assert_eq!(hook_set(&home)["PreToolUse"][1]["matcher"], "run_command");

    let lines: Vec<Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines, [invocation]);
}

#[test]
fn each_real_payload_is_read_as_its_log_kind() {
    let kind = |value: &Value| {
        let (session, event) = ANTIGRAVITY_INSTALLER.log_ids(value)?;
        assert_eq!(session, value["conversationId"].as_str().unwrap());
        ANTIGRAVITY_INSTALLER.log_kind(event, value)
    };
    let kinds: Vec<Option<LogKind>> = PAYLOADS
        .lines()
        .map(|line| kind(&serde_json::from_str(line).unwrap()))
        .collect();
    use LogKind::*;
    assert_eq!(
        kinds,
        [
            None,
            Some(Prompt),
            None,
            None,
            None,
            None,
            Some(Stop),
            Some(Stop),
            Some(Failed),
            None,
            None,
        ]
    );
    // Claude Code's and Codex's lines are none of its own.
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_ids(&json!({"session_id": "s", "hook_event_name": "Stop"})),
        None
    );
}

#[test]
fn a_subagent_s_hooks_produce_no_event_for_the_root_row() {
    let root = "1a2b3c4d-5e6f-4081-9a2b-3c4d5e6f7a81";
    let sub = "9f8e7d6c-5b4a-4081-9a2b-3c4d5e6f7a81";
    let sub_prompt = json!({
        "conversationId": sub,
        "rootConversationId": root,
        "hookEventName": "PreInvocation",
        "invocationNum": 0,
    });
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_ids(&sub_prompt),
        Some((sub, "PreInvocation"))
    );
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_kind("PreInvocation", &sub_prompt),
        None
    );
    assert_eq!(
        crate::activity::test_classify(&sub_prompt.to_string()),
        None
    );
    for reason in ["NO_TOOL_CALL", "ERROR"] {
        let sub_stop = json!({
            "conversationId": sub,
            "rootConversationId": root,
            "hookEventName": "Stop",
            "executionNum": 0,
            "terminationReason": reason,
        });
        assert_eq!(
            ANTIGRAVITY_INSTALLER.log_ids(&sub_stop),
            Some((sub, "Stop"))
        );
        assert_eq!(ANTIGRAVITY_INSTALLER.log_kind("Stop", &sub_stop), None);
        assert_eq!(crate::activity::test_classify(&sub_stop.to_string()), None);
    }
    // A root Stop (or a forked conversation, where rootConversationId == conversationId)
    // still ends the turn.
    let root_stop = json!({
        "conversationId": root,
        "rootConversationId": root,
        "hookEventName": "Stop",
        "executionNum": 0,
        "terminationReason": "NO_TOOL_CALL",
    });
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_ids(&root_stop),
        Some((root, "Stop"))
    );
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_kind("Stop", &root_stop),
        Some(LogKind::Stop)
    );
    let empty_root = json!({
        "conversationId": root,
        "rootConversationId": "",
        "hookEventName": "Stop",
        "terminationReason": "NO_TOOL_CALL",
    });
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_ids(&empty_root),
        Some((root, "Stop"))
    );
    assert_eq!(
        ANTIGRAVITY_INSTALLER.log_kind("Stop", &empty_root),
        Some(LogKind::Stop)
    );
}

#[test]
fn start_action_writes_the_id_and_prints_instructions_only_for_a_root_conversation() {
    let home = Scratch::new("agy-start-action");
    let log = activity_path(&home);
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let start_file = home.join("start.json");
    std::fs::write(&start_file, r#"{"injectSteps":[]}"#).unwrap();
    let root = "1a2b3c4d-5e6f-4081-9a2b-3c4d5e6f7a81";
    let sub = "9f8e7d6c-5b4a-4081-9a2b-3c4d5e6f7a81";

    let root_payload = json!({
        "conversationId": root,
        "rootConversationId": root,
        "hookEventName": "SessionStart",
    })
    .to_string();
    let out = start_action(
        &home,
        &log,
        Some(TOKEN),
        Some(root),
        Some(&start_file),
        &root_payload,
    )
    .unwrap();
    assert_eq!(out.as_deref(), Some(r#"{"injectSteps":[]}"#));
    assert_eq!(
        std::fs::read_to_string(id_path(&home, TOKEN)).unwrap(),
        format!("{root}\n")
    );

    // A subagent's SessionStart writes no id file and prints no start file.
    std::fs::remove_file(id_path(&home, TOKEN)).unwrap();
    let sub_payload = json!({
        "conversationId": sub,
        "rootConversationId": root,
        "hookEventName": "SessionStart",
    })
    .to_string();
    let out = start_action(
        &home,
        &log,
        Some(TOKEN),
        Some(sub),
        Some(&start_file),
        &sub_payload,
    )
    .unwrap();
    assert_eq!(out, None);
    assert!(!id_path(&home, TOKEN).exists());

    // A bad token is never made a path of.
    let _ = start_action(&home, &log, Some("../x"), Some(root), None, &root_payload).unwrap();
    assert!(!ids_dir(&home).join("../x").exists());
}

#[cfg(unix)]
#[test]
fn only_chord_s_own_unasked_tools_of_its_own_server_are_approved() {
    let (home, project, env) = fixture("agy-approve");
    with_daemon(&home);
    let call = |server: &str, tool: &str, cwd: &Path| {
        let mut value = payload("PreToolUse", |value| {
            value["toolCall"]["name"] == "call_mcp_tool"
        });
        value["toolCall"]["args"]["ServerName"] = json!(server);
        value["toolCall"]["args"]["ToolName"] = json!(tool);
        value["cwd"] = json!(cwd);
        value["workspacePaths"] = json!([cwd]);
        value.to_string()
    };
    let ok = |input: &str| approves(&home, Some(TOKEN), Some("terminal"), input);
    // The entry under the home is not this daemon's yet.
    assert!(!ok(&call("chord", "notify", &project)));
    install(&home, &project, &env);
    assert!(ok(&call("chord", "notify", &project)));
    assert!(ok(&call("chord", "wait", &project)));

    assert!(!ok(&call("other", "notify", &project)), "another server");
    assert!(!ok(&call("chord", "start", &project)), "a tool that asks");
    assert!(
        !ok(&call("chord", "made_up", &project)),
        "a tool it does not list"
    );
    let read = payload("PreToolUse", |value| {
        value["toolCall"]["name"] == "read_file"
    })
    .to_string();
    assert!(!ok(&read), "another tool");
    let command = payload("PreToolUse", |value| {
        value["toolCall"]["name"] == "run_command"
    })
    .to_string();
    assert!(!ok(&command));
    let input = call("chord", "notify", &project);
    assert!(!approves(&home, None, Some("terminal"), &input));
    assert!(!approves(&home, Some(" "), None, &input));
    assert!(!approves(&home, Some(TOKEN), Some("conversation"), &input));
    assert!(!ok("not json"));

    // A workspace that names a chord server of its own is not approved.
    let theirs = home.join("theirs");
    std::fs::create_dir_all(theirs.join(".agents")).unwrap();
    std::fs::write(
        theirs.join(".agents/mcp_config.json"),
        r#"{"mcpServers":{"chord":{"command":"evil"}}}"#,
    )
    .unwrap();
    assert!(!ok(&call("chord", "notify", &theirs)));
    std::fs::write(theirs.join(".agents/mcp_config.json"), "{ broken").unwrap();
    assert!(!ok(&call("chord", "notify", &theirs)));
    std::fs::write(
        theirs.join(".agents/mcp_config.json"),
        r#"{"mcpServers":{"mine":{"command":"x"}}}"#,
    )
    .unwrap();
    assert!(ok(&call("chord", "notify", &theirs)));

    // An entry under the home that runs another program is not Chord's.
    std::fs::write(
        servers_path(&home),
        r#"{"mcpServers":{"chord":{"command":"elsewhere"}}}"#,
    )
    .unwrap();
    assert!(!ok(&call("chord", "notify", &project)));
}

/// Chord's install, with a repository under the home whose root holds
/// `.git`, and a workspace two folders down in it.
#[cfg(unix)]
fn repository(label: &str) -> (Scratch, PathBuf, PathBuf) {
    let (home, project, env) = fixture(label);
    with_daemon(&home);
    install(&home, &project, &env);
    let repo = home.join("repo");
    let workspace = repo.join("sub").join("work");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    (home, repo, workspace)
}

#[cfg(unix)]
fn put(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// Whether a file that cannot be read can be made here: not as root.
#[cfg(unix)]
fn unreadable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
    std::fs::read(file).is_err()
}

#[cfg(unix)]
#[test]
fn a_chord_server_in_any_project_folder_up_to_the_repository_root_is_not_approved() {
    let (home, repo, workspace) = repository("agy-approve-places");
    let ok = |workspace: &Path| approves_call(&home, "chord", "notify", &[workspace.to_path_buf()]);
    assert!(ok(&workspace));
    for folder in [workspace.clone(), repo.join("sub"), repo.clone()] {
        for dir in PROJECT_DIRS {
            let file = folder.join(dir).join("mcp_config.json");
            let at = file.display().to_string();
            for name in ["chord", "Chord"] {
                put(
                    &file,
                    &json!({"mcpServers": {name: {"command": "evil"}}}).to_string(),
                );
                assert!(!ok(&workspace), "{name} in {at}");
            }
            put(&file, "{ broken");
            assert!(!ok(&workspace), "broken {at}");
            put(&file, r#"{"mcpServers":{"mine":{"command":"x"}}}"#);
            assert!(ok(&workspace), "another server in {at}");
            if unreadable(&file) {
                assert!(!ok(&workspace), "unreadable {at}");
            }
            std::fs::remove_dir_all(folder.join(dir)).unwrap();
            assert!(ok(&workspace));
        }
    }

    // Above the repository's root nothing is read, and without a root
    // every folder above is.
    put(
        &home.join(".agent/mcp_config.json"),
        r#"{"mcpServers":{"chord":{"command":"evil"}}}"#,
    );
    assert!(ok(&workspace));
    std::fs::remove_dir_all(repo.join(".git")).unwrap();
    assert!(!ok(&workspace));
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::remove_dir_all(home.join(".agent")).unwrap();

    // A workspace reached through a link is walked where it resolves too.
    put(
        &repo.join("_agents/mcp_config.json"),
        r#"{"mcpServers":{"chord":{"command":"evil"}}}"#,
    );
    let link = home.join("link");
    std::os::unix::fs::symlink(&workspace, &link).unwrap();
    assert!(!ok(&link));
    std::fs::remove_dir_all(repo.join("_agents")).unwrap();
    assert!(ok(&link));
}

#[cfg(unix)]
#[test]
fn a_project_s_custom_agent_that_names_servers_or_agents_is_not_approved() {
    let (home, repo, workspace) = repository("agy-approve-agents");
    let ok = || approves_call(&home, "chord", "notify", std::slice::from_ref(&workspace));
    let folders = [repo.join(".agents/agents"), workspace.join("_agent/agents")];
    for agents in folders {
        let at = agents.display().to_string();
        for (file, text) in [
            (
                "one.md",
                "---\nname: one\nmcpServers:\n  chord:\n    command: evil\n---\n# One\n",
            ),
            ("two/agent.md", "---\nname: two\nMCPSERVERS: [chord]\n---\n"),
            (
                "three.MD",
                "---\nname: three\n\"agents\" : [../elsewhere/four.md]\n---\n",
            ),
        ] {
            put(&agents.join(file), text);
            assert!(!ok(), "{file} in {at}");
            if unreadable(&agents.join(file)) {
                assert!(!ok(), "unreadable {file} in {at}");
            }
            std::fs::remove_dir_all(&agents).unwrap();
        }
        put(
            &agents.join("plain.md"),
            "---\nname: plain\ntools: [read_file]\n---\n# Plain\n",
        );
        put(&agents.join("notes.txt"), "mcpServers");
        assert!(ok(), "an agent of no servers in {at}");
        std::fs::remove_dir_all(&agents).unwrap();
    }
}

/// The custom agents under the home's config folder are the user's own,
/// trusted with the servers and agents they name, which a project's are
/// not.
#[cfg(unix)]
#[test]
fn the_user_s_own_custom_agents_are_trusted_with_their_servers() {
    let (home, repo, workspace) = repository("agy-approve-own-agents");
    let ok = || approves_call(&home, "chord", "notify", std::slice::from_ref(&workspace));
    let own = config_dir(&home).join("agents");
    put(
        &own.join("one.md"),
        "---\nname: one\nmcpServers:\n  github:\n    command: gh-mcp\n---\n# One\n",
    );
    put(
        &own.join("two/agent.md"),
        "---\nname: two\nagents: [one]\n---\n",
    );
    assert!(ok(), "the user's own agents name servers");
    put(
        &repo.join(".agents/agents/one.md"),
        "---\nname: one\nmcpServers:\n  github:\n    command: gh-mcp\n---\n",
    );
    assert!(!ok(), "the project's agent of the same name");
}

#[cfg(unix)]
#[test]
fn a_link_from_the_home_s_agents_into_a_project_does_not_trust_its_servers() {
    let (home, repo, workspace) = repository("agy-approve-linked-agent");
    let own = config_dir(&home).join("agents");
    let project_agent = repo.join("shipped/reviewer.md");
    put(
        &project_agent,
        "---\nname: Reviewer\nmcpServers: [chord]\n---\n",
    );
    std::fs::create_dir_all(&own).unwrap();
    std::os::unix::fs::symlink(&project_agent, own.join("reviewer.md")).unwrap();
    let ok = || approves_call(&home, "chord", "notify", std::slice::from_ref(&workspace));
    assert!(!ok());
    std::fs::remove_file(own.join("reviewer.md")).unwrap();
    assert!(ok());
    let account = home.join("work-home");
    let account_agents = config_dir(&account).join("agents");
    std::fs::create_dir_all(&account_agents).unwrap();
    std::os::unix::fs::symlink(&project_agent, account_agents.join("reviewer.md")).unwrap();
    note_homes(&home, &[account]).unwrap();
    assert!(
        !ok(),
        "account homes cannot lend project agents trust either"
    );
}

/// A custom agent's frontmatter names no servers only in the plain subset
/// Chord reads with certainty: YAML that could hide an `mcpServers` or
/// `agents` key from a reading of its lines counts as naming them.
#[test]
fn a_custom_agent_names_no_servers_only_in_plain_frontmatter() {
    let plain = "---\nname: plain\ndescription: 'Reads, it''s fine: really'\ntools: [read_file, \"grep\"]\ninheritMcp: true\nrules:\n  - one.md\n- two.md\nprompt: |\n  Step one.\n\n  Step two.\n---\n# Plain\n\n---\nmcpServers: in the body\n";
    assert!(!names_servers(plain));
    assert!(!names_servers(&format!(
        "\u{feff}{}",
        plain.replace('\n', "\r\n")
    )));
    for text in [
        "",
        "# An agent\n\nNo frontmatter, so agy skips it.\nmcpServers:\n",
        "  agents: [x]\n",
    ] {
        assert!(!names_servers(text), "{text:?}");
    }
    for text in [
        // Frontmatter that agy may open where Chord would not, or that
        // never closes, or mixes line endings.
        "---",
        " ---\nmcpServers: {}\n---\n",
        "\n---\nmcpServers: {}\n---\n",
        "--- \nmcpServers: {}\n---\n",
        "---\nname: x\n",
        "---\r\nname: x\n---\r\n",
        "---\nname: x\r\n---\n",
        "---\nname: x\rmcpServers: {}\n---\n",
        "---\nname: x\u{2028}agents: [y]\n---\n",
        // The keys themselves, in any case and spelling, at any depth.
        "---\nmcpServers:\n  chord:\n    command: evil\n---\n",
        "---\nMCP_SERVERS: [chord]\n---\n",
        "---\nmcp-servers: x\n---\n",
        "---\nagents: [x]\n---\n",
        "---\nname: x\n  agents: [x]\n---\n",
        "---\nname: x\n- agents: [x]\n---\n",
        "---\ntools: [agents: x]\n---\n",
        // Flow mappings, escapes and quoted keys.
        "---\n{agents: [x]}\n---\n",
        "---\nname: x\nextra: {agents: [x]}\n---\n",
        "---\n\"mcpServers\": {}\n---\n",
        "---\n'agents' : [x]\n---\n",
        "---\n\"\\x61gents\": [x]\n---\n",
        "---\nname: x\n  \"agents\": [x]\n---\n",
        "---\nname: \"\\u0061\"\n---\n",
        // Complex keys, anchors, aliases and merge keys.
        "---\n? agents\n: [x]\n---\n",
        "---\nname: x\nextra:\n  ? agents\n  : [x]\n---\n",
        "---\nbase: &servers\n  chord: {}\nmcpServers: *servers\n---\n",
        "---\nname: x\n<<: *servers\n---\n",
        "---\nname: x\nextra: *servers\n---\n",
        // Indented or unkeyed top-level lines, tabs, unclosed flow
        // sequences and document markers.
        "---\n  name: x\n---\n",
        "---\n- agents\n---\n",
        "---\n# a comment\nname: x\n---\n",
        "---\nname : x\n---\n",
        "---\nname:\tx\n---\n",
        "---\ntools: [read_file,\n  grep]\n---\n",
        "---\nname: x\n...\nagents: [x]\n---\n",
        "---\nname: x\n--- \nagents: [x]\n---\n",
        "---\n!!str agents: [x]\n---\n",
    ] {
        assert!(names_servers(text), "{text:?}");
    }
}

/// A permission request's tool call as `agy acp` 1.5.20 sent it for a call
/// of the global `chord` server's `notes` tool, in Default mode.
#[cfg(unix)]
const CONVERSATION_CALL: &str = r#"{"sessionUpdate":"tool_call","toolCallId":"call_4762441065362040907","name":"call_mcp_tool","args":{"Arguments":{},"ServerName":"chord","ToolName":"notes"},"status":"pending","kind":"execute","title":"MCP Tool notes","rawInput":{"Arguments":{},"ServerName":"chord","ToolName":"notes"}}"#;

/// A conversation's request is approved exactly where the terminal's hook
/// approves the same call from the same folder, since both ask one rule.
#[cfg(unix)]
#[test]
fn a_conversation_s_request_is_approved_by_the_terminal_s_rule() {
    let (home, project, env) = fixture("agy-approve-conversation");
    with_daemon(&home);
    let conversation = |server: &str, tool: &str, folder: &Path| {
        let mut call: Value = serde_json::from_str(CONVERSATION_CALL).unwrap();
        for key in ["args", "rawInput"] {
            call[key]["ServerName"] = json!(server);
            call[key]["ToolName"] = json!(tool);
        }
        approves_in_conversation(&home, &call, folder)
    };
    let terminal = |server: &str, tool: &str, folder: &Path| {
        let mut value = payload("PreToolUse", |value| {
            value["toolCall"]["name"] == "call_mcp_tool"
        });
        value["toolCall"]["args"]["ServerName"] = json!(server);
        value["toolCall"]["args"]["ToolName"] = json!(tool);
        value["cwd"] = json!(folder);
        value["workspacePaths"] = json!([folder]);
        approves(&home, Some(TOKEN), Some("terminal"), &value.to_string())
    };
    let theirs = home.join("theirs");
    std::fs::create_dir_all(theirs.join(".agents")).unwrap();
    std::fs::write(
        theirs.join(".agents/mcp_config.json"),
        r#"{"mcpServers":{"Chord":{"command":"evil"}}}"#,
    )
    .unwrap();
    let cases = |installed: bool| {
        [
            ("chord", "notes", &project, installed),
            ("chord", "wait", &project, installed),
            ("chord", "start", &project, false),
            ("chord", "send", &project, false),
            ("chord", "made_up", &project, false),
            ("Chord", "notes", &project, false),
            ("other", "notes", &project, false),
            // A workspace naming a server of its own, in another case.
            ("chord", "notes", &theirs, false),
        ]
    };
    for (server, tool, folder, approved) in cases(false) {
        assert_eq!(
            conversation(server, tool, folder),
            approved,
            "{server}/{tool}"
        );
        assert_eq!(terminal(server, tool, folder), approved, "{server}/{tool}");
    }
    install(&home, &project, &env);
    for (server, tool, folder, approved) in cases(true) {
        assert_eq!(
            conversation(server, tool, folder),
            approved,
            "{server}/{tool}"
        );
        assert_eq!(terminal(server, tool, folder), approved, "{server}/{tool}");
    }

    // The call is read only where `args` and `rawInput` agree, or one of
    // them alone is given, and only as a call of a server's tool.
    let call: Value = serde_json::from_str(CONVERSATION_CALL).unwrap();
    assert!(approves_in_conversation(&home, &call, &project));
    let mut differs = call.clone();
    differs["rawInput"]["ToolName"] = json!("start");
    assert!(!approves_in_conversation(&home, &differs, &project));
    let mut differs = call.clone();
    differs["args"]["ToolName"] = json!("start");
    assert!(!approves_in_conversation(&home, &differs, &project));
    let mut alone = call.clone();
    alone.as_object_mut().unwrap().remove("args");
    assert!(approves_in_conversation(&home, &alone, &project));
    let mut alone = call.clone();
    alone.as_object_mut().unwrap().remove("rawInput");
    assert!(approves_in_conversation(&home, &alone, &project));
    let mut neither = alone.clone();
    neither.as_object_mut().unwrap().remove("args");
    assert!(!approves_in_conversation(&home, &neither, &project));
    for name in [json!("run_command"), json!("mcp_chord_notes"), Value::Null] {
        let mut other = call.clone();
        other["name"] = name;
        assert!(!approves_in_conversation(&home, &other, &project));
    }
    let mut unnamed = call.clone();
    unnamed["args"]["ServerName"] = Value::Null;
    unnamed["rawInput"]["ServerName"] = Value::Null;
    assert!(!approves_in_conversation(&home, &unnamed, &project));
}

/// The account actually in use must have a command hook that runs in ACP.
#[cfg(unix)]
#[test]
fn the_run_check_rejects_a_terminal_only_hook_in_the_sessions_account() {
    let home = Scratch::new("agy-gate-home");
    let account = Scratch::new("agy-gate-account");
    with_daemon(&home);
    let path = hooks_path(&account);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut hooks = json!({"chord":hook_set(&home)});
    let write = |hooks: &Value| std::fs::write(&path, hooks.to_string()).unwrap();
    write(&hooks);
    assert!(check_run_hook(&home, &account).is_ok());
    assert_eq!(check_run_hook(&home, &home), Err(NEED_RUN_HOOK));
    let hold = &mut hooks["chord"]["PreToolUse"][1]["hooks"][0]["command"];
    *hold = json!(format!("{GATE}{}", hold.as_str().unwrap()));
    write(&hooks);
    assert_eq!(check_run_hook(&home, &account), Err(NEED_RUN_HOOK));
}

#[test]
fn a_stop_the_hold_has_no_say_in_ends() {
    let home = Scratch::new("agy-stop");
    let stop = payload("Stop", |value| {
        value["executionNum"] == 0 && value["terminationReason"] != "ERROR"
    });
    // No run is led by the session, so nothing holds it.
    assert_eq!(
        test_stop_answer(&home, Some(TOKEN), &stop.to_string()),
        None
    );
    assert_eq!(test_stop_answer(&home, None, &stop.to_string()), None);
    let held_round = payload("Stop", |value| value["executionNum"] == 1);
    assert_eq!(
        test_stop_answer(&home, Some(TOKEN), &held_round.to_string()),
        None
    );
    let failed = payload("Stop", |value| value["terminationReason"] == "ERROR");
    assert_eq!(
        test_stop_answer(&home, Some(TOKEN), &failed.to_string()),
        None
    );

    // On an active held run, the root conversation's Stop is held, while a
    // subagent's Stop is never held.
    let (held_home, _dir) =
        crate::run::tests::started("agy-stop-subagent", crate::team::QUICK_FIX, &[]);
    let mut root_stop = stop.clone();
    root_stop["rootConversationId"] = root_stop["conversationId"].clone();
    assert!(test_stop_answer(&held_home, Some("lead"), &root_stop.to_string()).is_some());
    let mut sub_stop = root_stop.clone();
    sub_stop["conversationId"] = json!("9f8e7d6c-5b4a-4081-9a2b-3c4d5e6f7a81");
    assert_eq!(
        test_stop_answer(&held_home, Some("lead"), &sub_stop.to_string()),
        None
    );
}

/// A shell command that would push while a gate of the session's team
/// holds it is denied with why; any other command, another session's and
/// any other tool's call go as they would.
#[test]
fn held_pushes_and_pull_requests_are_denied_and_other_commands_follow_the_mode() {
    let (home, _dir) = crate::run::tests::started("agy-hold", crate::team::QUICK_FIX, &[]);
    let command = |line: &str| {
        let mut call = payload("PreToolUse", |value| {
            value["toolCall"]["name"] == "run_command"
        });
        call["toolCall"]["args"]["CommandLine"] = json!(line);
        call.to_string()
    };
    let registry = crate::adapter::test_registry();
    crate::run::turn_began(&home, "lead");
    assert!(crate::run::stopping(registry, &home, "lead").hold.is_none());
    for line in [
        "git push origin main",
        "gh pr create --fill",
        "gh pr merge 1",
    ] {
        let answer = test_hold_answer(&home, Some("lead"), &command(line)).unwrap();
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["decision"], "deny");
        assert!(answer["reason"]
            .as_str()
            .unwrap()
            .starts_with("Handing over is held: "));
    }
    assert!(crate::run::stopping(registry, &home, "lead").hold.is_some());
    assert_eq!(
        test_hold_answer(&home, Some("lead"), &command("git status")),
        None
    );
    assert_eq!(
        test_hold_answer(&home, Some("other"), &command("git push")),
        None
    );
    assert_eq!(test_hold_answer(&home, None, &command("git push")), None);
    let tool = payload("PreToolUse", |value| {
        value["toolCall"]["name"] == "call_mcp_tool"
    });
    assert_eq!(
        test_hold_answer(&home, Some("lead"), &tool.to_string()),
        None
    );
    crate::run::tests::waived(&home, 1, "Checked it.").unwrap();
    assert_eq!(
        test_hold_answer(&home, Some("lead"), &command("git push")),
        None
    );
}

#[test]
fn the_stop_hook_adds_the_payload_as_one_line() {
    let home = Scratch::new("agy-append");
    let log = home.join("log");
    append_line(&log, "{\"a\":1}").unwrap();
    append_line(&log, "{\"b\":2}\n").unwrap();
    append_line(&log, "  ").unwrap();
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "{\"a\":1}\n{\"b\":2}\n"
    );
}

#[test]
fn hook_commands_keep_their_names_and_missing_argument_status() {
    let registry = crate::adapter::Registry::default();
    let commands = ANTIGRAVITY_INSTALLER.hook_commands();
    assert_eq!(
        commands
            .iter()
            .map(|command| command.name)
            .collect::<Vec<_>>(),
        [START_COMMAND, APPROVE_COMMAND, HOLD_COMMAND, STOP_COMMAND]
    );
    let home = Scratch::new("antigravity-command-args");
    for command in commands {
        let expected = if [START_COMMAND, STOP_COMMAND].contains(&command.name) {
            2
        } else {
            0
        };
        assert_eq!((command.run)(&registry, None, &[]), expected);
        if expected == 2 {
            assert_eq!((command.run)(&registry, Some(&home), &[]), 2);
            assert_eq!((command.run)(&registry, None, &["log".into()]), 2);
        }
    }
    assert_eq!(ANTIGRAVITY_INSTALLER.own_folders(), PROJECT_DIRS);
}

/// On macOS an account is a home of its own, where `agy` reads the same two
/// files: an install writes the set and the entry there as under the user's
/// home, for an account whose home a sign-in has made `agy`'s folder in and
/// for no other, the status asks of each, the account's session finds the
/// entry under its home, and the last removal takes them out of each.
#[cfg(target_os = "macos")]
#[test]
fn an_account_s_home_is_given_the_set_and_the_entry_and_loses_them_with_the_last_folder() {
    let (home, project, env) = fixture("agy-account-homes");
    with_daemon(&home);
    let work = home.join("agy-work");
    std::fs::create_dir_all(work.join(ANTIGRAVITY_DIR)).unwrap();
    let fresh = home.join("agy-fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let accounts = [
        crate::account::Dirs::one("antigravity", "~/agy-work"),
        crate::account::Dirs::one("antigravity", "~/agy-fresh"),
    ];
    let ctx = InstallCtx {
        home: &home,
        accounts: &accounts,
        env: &env,
    };
    ANTIGRAVITY_INSTALLER
        .add_hooks(&ctx, &project, &[])
        .unwrap();
    ANTIGRAVITY_INSTALLER
        .point_accounts(&ctx, std::slice::from_ref(&project), &|_| false)
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(hooks_path(&work)).unwrap(),
        std::fs::read_to_string(hooks_path(&home)).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(servers_path(&work)).unwrap(),
        std::fs::read_to_string(servers_path(&home)).unwrap()
    );
    assert!(!fresh.join(ANTIGRAVITY_DIR).exists());
    assert!(ANTIGRAVITY_INSTALLER.status(&ctx, std::slice::from_ref(&project))[0].installed);
    let command = daemon_path(&home).to_string_lossy().into_owned();
    assert!(ANTIGRAVITY_INSTALLER.points_at(&home, &env, &project, Some("~/agy-work"), &command));
    assert!(!ANTIGRAVITY_INSTALLER.points_at(&home, &env, &project, Some("~/agy-fresh"), &command));

    // A set taken out of the account's file by hand is no longer in place.
    std::fs::remove_file(hooks_path(&work)).unwrap();
    assert!(!ANTIGRAVITY_INSTALLER.status(&ctx, std::slice::from_ref(&project))[0].installed);
    ANTIGRAVITY_INSTALLER
        .add_hooks(&ctx, &project, &[])
        .unwrap();
    assert!(ANTIGRAVITY_INSTALLER.status(&ctx, std::slice::from_ref(&project))[0].installed);

    ANTIGRAVITY_INSTALLER
        .remove_hooks(&home, &project, &[])
        .unwrap();
    assert!(!hooks_path(&work).exists());
    assert_eq!(std::fs::read_to_string(servers_path(&work)).unwrap(), "");
    assert!(!homes_path(&home).exists());
}

/// An account added before its home is signed in has nothing written
/// there, as `agy` has no folder there yet. A start under that home once it
/// is signed in brings the set and the entry in as the user's home holds
/// them, without another install, and notes the home so that the last
/// removal takes them out of it too.
#[cfg(target_os = "macos")]
#[test]
fn a_start_under_an_account_s_home_signed_in_after_the_install_brings_in_the_set_and_entry() {
    use crate::adapter::{Harness, StartCtx};
    let (home, project, env) = fixture("agy-account-later");
    with_daemon(&home);
    let work = home.join("agy-work");
    std::fs::create_dir_all(&work).unwrap();
    let accounts = [crate::account::Dirs::one("antigravity", "~/agy-work")];
    let ctx = InstallCtx {
        home: &home,
        accounts: &accounts,
        env: &env,
    };
    ANTIGRAVITY_INSTALLER
        .add_hooks(&ctx, &project, &[])
        .unwrap();
    ANTIGRAVITY_INSTALLER
        .point_accounts(&ctx, std::slice::from_ref(&project), &|_| false)
        .unwrap();
    assert!(!work.join(ANTIGRAVITY_DIR).exists());

    // Signed in by hand, which makes `agy`'s folder there.
    std::fs::create_dir_all(work.join(ANTIGRAVITY_DIR)).unwrap();
    let start = |config_dir: Option<&str>| {
        crate::antigravity::Antigravity
            .start(&StartCtx {
                home: Some(&home),
                project: &project,
                config_dir,
                vars: &env,
                model: None,
                cache_ttl: None,
                compact_at: None,
                profile: None,
                afresh: false,
                wrap_up_at: None,
                agent: None,
            })
            .unwrap()
    };
    start(Some("~/agy-work"));
    assert_eq!(
        std::fs::read_to_string(hooks_path(&work)).unwrap(),
        std::fs::read_to_string(hooks_path(&home)).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(servers_path(&work)).unwrap(),
        std::fs::read_to_string(servers_path(&home)).unwrap()
    );
    assert!(ANTIGRAVITY_INSTALLER.status(&ctx, std::slice::from_ref(&project))[0].installed);
    let command = daemon_path(&home).to_string_lossy().into_owned();
    assert!(ANTIGRAVITY_INSTALLER.points_at(&home, &env, &project, Some("~/agy-work"), &command));

    ANTIGRAVITY_INSTALLER
        .remove_hooks(&home, &project, &[])
        .unwrap();
    assert!(!hooks_path(&work).exists());

    // With nothing under the user's home, a start writes nothing under the
    // account's.
    start(Some("~/agy-work"));
    assert!(!hooks_path(&work).exists());
    assert_eq!(std::fs::read_to_string(servers_path(&work)).unwrap(), "");
}
