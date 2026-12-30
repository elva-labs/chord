use std::collections::HashMap;

use super::*;
use crate::adapter::{LaunchCtx, Start};
use crate::installer::{InstallCtx, LogKind};
use crate::manifest::{
    parse,
    tests::{FULL, GROK, TERMINAL_ONLY},
};
use crate::scratch::Scratch;

fn harness(text: &str, id: &str) -> ManifestHarness {
    ManifestHarness::new(&format!("{id}.toml"), parse(text, id).unwrap())
}

/// A folder holding a program under `binary` that prints a version, and the
/// environment that finds it. On Windows the program is a `.cmd`, which is
/// what PATHEXT finds and the core runs through the command interpreter.
fn with_program(dir: &Path, binary: &str) -> HashMap<String, String> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    #[cfg(windows)]
    crate::executable::write(
        bin.join(format!("{binary}.cmd")),
        format!("@echo off\r\necho {binary} 0.2.5\r\n"),
    )
    .unwrap();
    #[cfg(not(windows))]
    crate::executable::write(
        bin.join(binary),
        format!("#!/bin/sh\necho \"{binary} 0.2.5\"\n"),
    )
    .unwrap();
    HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())])
}

fn ctx<'a>(project: &'a Path, env: &'a HashMap<String, String>, start: &'a Start) -> LaunchCtx<'a> {
    LaunchCtx {
        project,
        env,
        session: None,
        token: Some("token"),
        prompt: None,
        model: None,
        effort: None,
        mode: None,
        config_dir: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        server: None,
        wakes: false,
        start,
    }
}

/// The arguments the program is given. On Windows the program is a `.cmd`
/// the interpreter runs by the line in [`crate::cmd_shim::LINE_VAR`], so
/// they are that line's after the script.
fn args(surface: Surface) -> Vec<String> {
    let Surface::Pty(command) = surface;
    if let Some(line) = command.get_env(crate::cmd_shim::LINE_VAR) {
        return crate::cmd_shim::tests::split(&line.to_string_lossy())
            .into_iter()
            .skip(1)
            .collect();
    }
    command
        .get_argv()
        .iter()
        .skip(1)
        .map(|arg| arg.to_string_lossy().to_string())
        .collect()
}

#[test]
fn a_terminal_start_fills_each_template_in_order() {
    let dir = Scratch::new("manifest-terminal");
    let kestrel = harness(FULL, "kestrel");
    let env = with_program(&dir, "kestrel");
    let start = Start::empty();
    let mut asked = ctx(&dir, &env, &start);
    asked.mode = Some("accept-edits");
    asked.model = Some("kestrel-large");
    asked.effort = Some("high");
    asked.prompt = Some("Say hello");
    assert_eq!(
        args(kestrel.launch(&asked, "ignored").unwrap()),
        [
            "--permission-mode",
            "accept-edits",
            "--model",
            "kestrel-large",
            "--effort=high",
            "Say hello"
        ]
    );
    asked.effort = Some("max");
    asked.prompt = None;
    assert_eq!(
        args(kestrel.resume(&asked, "abc").unwrap()),
        [
            "--resume",
            "abc",
            "--permission-mode",
            "accept-edits",
            "--model",
            "kestrel-large"
        ],
        "an effort it does not list is left out"
    );
    asked.mode = Some("yolo");
    assert!(kestrel
        .launch(&asked, "x")
        .unwrap_err()
        .contains("not a mode"));
}

#[test]
fn grok_takes_a_prompt_that_names_a_subcommand_as_the_prompt() {
    let dir = Scratch::new("manifest-grok-terminal");
    let grok = harness(GROK, "grok");
    let env = with_program(&dir, "grok");
    let start = Start::empty();
    let mut asked = ctx(&dir, &env, &start);
    asked.mode = Some("auto");
    asked.effort = Some("high");
    asked.prompt = Some("login");
    assert_eq!(
        args(grok.launch(&asked, "ignored").unwrap()),
        [
            "--permission-mode",
            "auto",
            "--effort",
            "high",
            "--",
            "login"
        ]
    );
    asked.prompt = None;
    assert_eq!(
        args(
            grok.resume(&asked, "0199aaaa-0000-7000-8000-000000000001")
                .unwrap()
        ),
        [
            "-r",
            "0199aaaa-0000-7000-8000-000000000001",
            "--permission-mode",
            "auto",
            "--effort",
            "high"
        ]
    );
}

#[test]
fn a_terminal_only_harness_says_what_its_manifest_does_not_give() {
    let dir = Scratch::new("manifest-terminal-only");
    let wren = harness(TERMINAL_ONLY, "wren");
    let env = with_program(&dir, "wren");
    let start = Start::empty();
    let mut asked = ctx(&dir, &env, &start);
    assert_eq!(
        args(wren.launch(&asked, "s1").unwrap()),
        ["--session", "s1"]
    );
    asked.prompt = Some("hi");
    assert!(wren
        .launch(&asked, "s1")
        .unwrap_err()
        .contains("gives no terminal.prompt"));
    let nowhere = HashMap::new();
    assert!(wren
        .launch(&ctx(&dir, &nowhere, &start), "s1")
        .unwrap_err()
        .contains("was not found on your PATH"));
    assert!(wren.integrated().is_none() && wren.installer().is_none() && wren.records().is_none());
}

#[test]
fn its_hooks_go_in_the_named_file_and_come_out_again() {
    let home = Scratch::new("manifest-hooks");
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let kestrel = harness(FULL, "kestrel");
    let installer = kestrel.installer().unwrap();
    assert_eq!(installer.files(), [".kestrel/hooks/chord.json"]);
    let env = HashMap::new();
    let ctx = InstallCtx {
        home: &home,
        accounts: &[],
        env: &env,
    };
    let file = project.join(".kestrel/hooks/chord.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, r#"{"theirs": true, "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "echo own"}]}]}}"#).unwrap();
    assert!(!installer.hears_turns(&home, &project));
    installer.add_hooks(&ctx, &project, &[]).unwrap();
    assert!(installer.hears_turns(&home, &project));
    assert!(installer.status(&ctx, std::slice::from_ref(&project))[0].installed);
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for event in ["UserPromptSubmit", "Stop", "StopFailure", "PermissionAsked"] {
        assert!(written["hooks"][event].is_array(), "{event}: {written}");
    }
    assert_eq!(written["hooks"]["Stop"].as_array().unwrap().len(), 2);

    installer.remove_hooks(&home, &project, &[]).unwrap();
    let left: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(left["theirs"], true);
    assert_eq!(
        left["hooks"]["Stop"].as_array().unwrap().len(),
        1,
        "the user's own entry stays"
    );
    assert!(left["hooks"].get("UserPromptSubmit").is_none());

    let line = serde_json::json!({});
    assert_eq!(
        installer.log_kind("PermissionAsked", &line),
        Some(LogKind::Permission)
    );
    assert_eq!(
        installer.log_kind("StopFailure", &line),
        Some(LogKind::Failed)
    );
    assert_eq!(installer.log_kind("Elsewhere", &line), None);
}

/// Writes the ACP stand-in under `binary` with `scenario`, and the
/// environment that finds it.
#[cfg(unix)]
fn stand_in(dir: &Path, binary: &str, scenario: &[&str]) -> HashMap<String, String> {
    crate::executable::write(dir.join(binary), crate::acp::stand_in::STAND_IN).unwrap();
    std::fs::write(dir.join("scenario"), scenario.join("\n")).unwrap();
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

#[cfg(unix)]
const INITIALIZED: [&str; 2] = [
    r#"expect "method":"initialize""#,
    r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true,"sessionCapabilities":{"list":{}}}}}"#,
];

#[test]
fn an_agent_that_cannot_start_leaves_each_project_unread() {
    let dir = Scratch::new("manifest-list-missing");
    let kestrel = harness(FULL, "kestrel");
    let held = crate::rewind::Held::new(None);
    let registry = crate::adapter::Registry::default();
    let description = kestrel.describe().clone();
    let vars = HashMap::from([("PATH".into(), dir.to_string_lossy().to_string())]);
    let ctx = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &vars, &held);
    let lists = kestrel
        .records()
        .unwrap()
        .listings(&ctx, &[dir.join("a"), dir.join("b")]);
    assert_eq!(
        serde_json::to_value(lists).unwrap(),
        serde_json::json!([{"unread":[]},{"unread":[]}])
    );
}

#[cfg(unix)]
#[test]
fn an_empty_listing_and_a_failed_listing_are_distinct_in_one_batch() {
    let dir = Scratch::new("manifest-list-failed");
    let kestrel = harness(FULL, "kestrel");
    let held = crate::rewind::Held::new(None);
    let registry = crate::adapter::Registry::default();
    let description = kestrel.describe().clone();
    let vars = stand_in(
        &dir,
        "kestrel",
        &[
            INITIALIZED[0],
            INITIALIZED[1],
            r#"expect "method":"session/list""#,
            r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"sessions":[]}}"#,
            r#"expect "method":"session/list""#,
            r#"reply {"jsonrpc":"2.0","id":@ID@,"error":{"code":-1,"message":"failed"}}"#,
            "drain",
        ],
    );
    let ctx = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &vars, &held);
    let lists = kestrel
        .records()
        .unwrap()
        .listings(&ctx, &[dir.to_path_buf(), dir.join("b")]);
    assert_eq!(
        serde_json::to_value(lists).unwrap(),
        serde_json::json!([{"complete":[]},{"unread":[]}])
    );
}

#[cfg(unix)]
#[test]
fn its_records_are_listed_and_replayed_through_acp() {
    use crate::integrated::Event;

    let dir = Scratch::new("manifest-records");
    let project = dunce::canonicalize(&*dir).unwrap();
    let kestrel = harness(FULL, "kestrel");
    let records = kestrel.records().unwrap();
    let held = crate::rewind::Held::new(None);
    let registry = crate::adapter::Registry::default();
    let description = kestrel.describe().clone();

    let listing = [
        INITIALIZED[0],
        INITIALIZED[1],
        r#"expect "method":"session/list""#,
        r#"has "cwd""#,
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"sessions":[{"sessionId":"older","cwd":"/elsewhere","title":"First","updatedAt":"2026-12-01T10:00:00Z"},{"sessionId":"newer","title":"Second","updatedAt":"2026-12-08T10:00:00Z"}]}}"#,
        "drain",
    ];
    let vars = stand_in(&dir, "kestrel", &listing);
    let ctx = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &vars, &held);
    let listed = records.list(&ctx, &project);
    let ids: Vec<&str> = listed.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["newer", "older"]);
    assert_eq!(listed[0].title.as_deref(), Some("Second"));
    assert_eq!(listed[1].cwd.as_deref(), Some("/elsewhere"));

    let update = |kind: &str, text: &str| {
        format!(
            r#"say {{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"newer","update":{{"sessionUpdate":"{kind}","content":{{"type":"text","text":"{text}"}}}}}}}}"#
        )
    };
    let loading = [
        INITIALIZED[0].to_string(),
        INITIALIZED[1].to_string(),
        r#"expect "method":"session/load""#.to_string(),
        r#"has "sessionId":"newer""#.to_string(),
        update("user_message_chunk", "Say "),
        update("user_message_chunk", "hello"),
        update("agent_thought_chunk", "Easy."),
        update("agent_message_chunk", "`! child`").replace("newer", "child"),
        update("agent_message_chunk", "`! missing`").replace(r#""sessionId":"newer","#, ""),
        update("agent_message_chunk", "`! resource`")
            .replace(r#""type":"text""#, r#""type":"resource""#),
        update("agent_message_chunk", "Hello"),
        update("user_message_chunk", "Again"),
        update("agent_message_chunk", "Hello again"),
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{}}"#.to_string(),
        "drain".to_string(),
    ];
    let loading: Vec<&str> = loading.iter().map(String::as_str).collect();
    let vars = stand_in(&dir, "kestrel", &loading);
    let ctx = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &vars, &held);
    let history = records.history(&ctx, &project, None, "newer").unwrap();
    let told: Vec<String> = history
        .items
        .iter()
        .map(|said| match &said.event {
            Event::Message { text, .. } => format!("user: {}", text.clone().unwrap_or_default()),
            Event::TurnStarted { .. } => "turn".into(),
            Event::Thinking { text, .. } => format!("thought: {text}"),
            Event::Text { text, .. } => format!("said: {text}"),
            Event::TurnEnded { .. } => "ended".into(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        told,
        [
            "user: Say hello",
            "turn",
            "thought: Easy.",
            "said: Hello",
            "ended",
            "user: Again",
            "turn",
            "said: Hello again",
            "ended"
        ]
    );
}

#[cfg(unix)]
#[test]
fn an_agent_that_lists_nothing_has_no_past_conversations() {
    let dir = Scratch::new("manifest-records-none");
    let kestrel = harness(FULL, "kestrel");
    let held = crate::rewind::Held::new(None);
    let registry = crate::adapter::Registry::default();
    let description = kestrel.describe().clone();
    let vars = stand_in(
        &dir,
        "kestrel",
        &[
            r#"expect "method":"initialize""#,
            r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"protocolVersion":1,"agentCapabilities":{}}}"#,
            "drain",
        ],
    );
    let ctx = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &vars, &held);
    assert!(kestrel.records().unwrap().list(&ctx, &dir).is_empty());
    let said = kestrel.records().unwrap().history(&ctx, &dir, None, "x");
    assert!(said.is_err());
}

#[cfg(unix)]
#[test]
fn its_records_are_read_from_the_account_the_read_names() {
    let dir = Scratch::new("manifest-records-account");
    let kestrel = harness(FULL, "kestrel");
    let held = crate::rewind::Held::new(None);
    let registry = crate::adapter::Registry::default();
    let description = kestrel.describe().clone();
    let listing = [
        INITIALIZED[0],
        INITIALIZED[1],
        r#"expect "method":"session/list""#,
        r#"reply {"jsonrpc":"2.0","id":@ID@,"result":{"sessions":[]}}"#,
        "drain",
    ];
    let vars = stand_in(&dir, "kestrel", &listing);
    let account = dir.join("work-kestrel");
    let ctx = crate::records::RecordsCtx::new(
        &registry,
        &description,
        &dir,
        Some(&account.to_string_lossy()),
        &vars,
        &held,
    );
    kestrel.records().unwrap().list(&ctx, &dir);
    let env = std::fs::read_to_string(dir.join("env")).unwrap();
    assert!(
        env.lines()
            .any(|line| line == format!("KESTREL_HOME={}", account.display())),
        "{env}"
    );

    let vars = stand_in(&dir, "kestrel", &listing);
    let own = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &vars, &held);
    kestrel.records().unwrap().list(&own, &dir);
    let env = std::fs::read_to_string(dir.join("env")).unwrap();
    assert!(
        !env.contains("KESTREL_HOME="),
        "the harness's own account leaves its variable as the environment has it: {env}"
    );
}

#[test]
fn a_filled_value_never_becomes_one_of_the_programs_options() {
    let dir = Scratch::new("manifest-filled-flags");
    let env = with_program(&dir, "kestrel");
    let start = Start::empty();
    let kestrel = harness(FULL, "kestrel");
    let mut asked = ctx(&dir, &env, &start);
    asked.prompt = Some("--dangerously-skip-permissions and fix it");
    let said = kestrel.launch(&asked, "s1").unwrap_err();
    assert!(
        said.starts_with("The first prompt starts with `-`, so Kestrel Code would take it as one of its own options"),
        "{said}"
    );

    // After a `--` in the template the prompt is the program's text, as the
    // built-in harnesses pass it.
    let ended = harness(
        &FULL.replace("prompt = [\"{prompt}\"]", "prompt = [\"--\", \"{prompt}\"]"),
        "kestrel",
    );
    assert_eq!(
        args(ended.launch(&asked, "s1").unwrap()),
        ["--", "--dangerously-skip-permissions and fix it"]
    );

    // Glued into an option of its own, a dash is only the value.
    let glued = harness(
        &FULL.replace(
            "prompt = [\"{prompt}\"]",
            "prompt = [\"--prompt={prompt}\"]",
        ),
        "kestrel",
    );
    assert_eq!(
        args(glued.launch(&asked, "s1").unwrap()),
        ["--prompt=--dangerously-skip-permissions and fix it"]
    );
}

#[test]
fn a_model_it_does_not_list_is_left_out() {
    let dir = Scratch::new("manifest-filled-model");
    let env = with_program(&dir, "kestrel");
    let start = Start::empty();
    let kestrel = harness(FULL, "kestrel");
    let mut asked = ctx(&dir, &env, &start);
    asked.model = Some("--yolo");
    assert!(args(kestrel.launch(&asked, "s1").unwrap()).is_empty());
    asked.model = Some("kestrel-huge");
    assert!(args(kestrel.launch(&asked, "s1").unwrap()).is_empty());
    asked.model = Some("kestrel-large");
    assert_eq!(
        args(kestrel.launch(&asked, "s1").unwrap()),
        ["--model", "kestrel-large"]
    );
}

#[test]
fn a_session_id_is_checked_where_a_template_takes_one() {
    let dir = Scratch::new("manifest-filled-session");
    let start = Start::empty();
    let kestrel = harness(FULL, "kestrel");
    let env = with_program(&dir, "kestrel");
    let asked = ctx(&dir, &env, &start);
    for bad in ["--yolo", "-x", "a b", "a;b", "", "$(id)"] {
        let said = kestrel.resume(&asked, bad).unwrap_err();
        assert!(said.contains("is not a session id"), "{bad:?}: {said}");
    }
    assert_eq!(
        args(kestrel.resume(&asked, "sess_01J9:a.b-c").unwrap()),
        ["--resume", "sess_01J9:a.b-c"]
    );
    // A start whose template names no session takes no id from it.
    assert!(args(kestrel.launch(&asked, "").unwrap()).is_empty());
    let wren = harness(TERMINAL_ONLY, "wren");
    let env = with_program(&dir, "wren");
    let asked = ctx(&dir, &env, &start);
    assert!(wren
        .launch(&asked, "-rf")
        .unwrap_err()
        .contains("is not a session id"));
}

/// A folder holding a `grok` that prints a bare version, as the community
/// grok-cli does, and leaves `started` beside it when run with anything
/// else.
#[cfg(unix)]
fn other_grok(dir: &Path) -> HashMap<String, String> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::executable::write(
        bin.join("grok"),
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.1.7; exit 0; fi\ntouch \"$(dirname \"$0\")/started\"\n",
    )
    .unwrap();
    HashMap::from([("PATH".to_string(), bin.to_string_lossy().to_string())])
}

#[cfg(unix)]
#[test]
fn a_program_that_is_another_one_is_never_started() {
    let dir = Scratch::new("manifest-other-program");
    let env = other_grok(&dir);
    let started = dir.join("bin/started");
    let grok = harness(GROK, "grok");
    assert_eq!(grok.detect(&env), None);
    let said = "is not Grok Build: its version does not match what Grok Build prints";

    let start = Start::empty();
    let Err(refused) = grok.launch(&ctx(&dir, &env, &start), "s") else {
        panic!("a terminal session of another program started");
    };
    assert!(
        refused.contains(said) && refused.ends_with("on the PATH."),
        "{refused}"
    );
    assert!(!refused.contains("was not found"), "{refused}");

    let launch = crate::integrated::Launch {
        policy: None,
        registry: crate::adapter::test_registry(),
        project: &dir,
        env: &env,
        session: None,
        token: None,
        resume: false,
        fork: None,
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
        start: &start,
        agent: &crate::integrated::NO_AGENT_SETTINGS,
    };
    let Err(refused) = grok.integrated().unwrap().command(&launch) else {
        panic!("a conversation with another program started");
    };
    assert!(refused.contains(said), "{refused}");

    let held = crate::rewind::Held::new(None);
    let registry = crate::adapter::Registry::default();
    let description = grok.describe().clone();
    let ctx = crate::records::RecordsCtx::new(&registry, &description, &dir, None, &env, &held);
    assert!(grok.records().unwrap().list(&ctx, &dir).is_empty());
    assert!(grok
        .records()
        .unwrap()
        .history(&ctx, &dir, None, "s")
        .is_err());
    assert!(
        !started.exists(),
        "another program was started with `agent stdio`"
    );
}
