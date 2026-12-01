use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, PtySize};

use super::*;
use crate::adapter::{adapter_for, Surface, NO_EXTRAS};
use crate::scratch::Scratch;

/// A stand-in for `agy` that writes its arguments, one a line, and its
/// environment beside itself, then exits.
#[cfg(unix)]
const STAND_IN: &str = r#"#!/bin/sh
dir=$(dirname "$0")
printf '%s\n' "$@" > "$dir/args.part"
env > "$dir/env"
mv "$dir/args.part" "$dir/args"
"#;

#[cfg(unix)]
fn stand_in(label: &str) -> Scratch {
    let dir = Scratch::new(label);
    crate::executable::write(dir.join("agy"), STAND_IN).unwrap();
    dir
}

/// The captured environment: the stand-in's folder first on the PATH, then
/// the system's own for the programs it runs.
fn vars_with_path(dir: &Path) -> HashMap<String, String> {
    HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        ("KEEP_ME".to_string(), "yes".to_string()),
    ])
}

fn ctx<'a>(project: &'a Path, vars: &'a HashMap<String, String>) -> LaunchCtx<'a> {
    LaunchCtx {
        project,
        env: vars,
        config_dir: None,
        session: None,
        token: None,
        prompt: None,
        model: None,
        mode: None,
        orchestrator: false,
        instructions: None,
        start_only: false,
        server: None,
        wakes: false,
        extras: &NO_EXTRAS,
    }
}

/// Runs the surface in a pty of its own, as a session is run, and gives the
/// arguments and the environment the stand-in wrote.
#[cfg(unix)]
fn run(surface: Surface, dir: &Path) -> (Vec<String>, HashMap<String, String>) {
    let Surface::Pty(command) = surface;
    let _ = std::fs::remove_file(dir.join("args"));
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut child = pair.slave.spawn_command(command).unwrap();
    drop(pair.slave);
    let args = dir.join("args");
    let until = Instant::now() + Duration::from_secs(10);
    while !args.is_file() {
        assert!(
            Instant::now() < until,
            "the stand-in never wrote its arguments"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.wait();
    let args = std::fs::read_to_string(args)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let env = std::fs::read_to_string(dir.join("env"))
        .unwrap()
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    (args, env)
}

/// The session's own settings, with Default's mode where `default` says.
#[cfg(unix)]
fn settings(default: bool) -> String {
    let mode = if default { r#""agentMode":"","# } else { "" };
    format!(r#"--settings={{{mode}"notifications":true}}"#)
}

#[test]
fn it_is_described_and_found_by_its_id() {
    let adapter = adapter_for("antigravity").unwrap();
    assert_eq!(adapter.harness().product, "Antigravity CLI");
    assert_eq!(adapter.harness().binary, "agy");
    assert!(!adapter.takes_id());
    assert!(adapter.integrated().is_none());
    assert!(adapter.records().is_none());
    assert!(adapter.installer().is_none());
    assert!(adapter.limits().is_none());
    assert!(adapter.agents().is_none());
    let caps = adapter.caps();
    assert!(caps.mints_own_id);
    // Nothing tells Chord the id it minted, so nothing it starts resumes.
    assert!(!caps.resumable);
    assert!(!caps.integrated && !caps.acp && !caps.titles && !caps.title_from_terminal);
    assert!(!adapter.harness().takes_account_dir());
}

#[test]
fn it_is_found_on_the_captured_path_and_not_elsewhere() {
    let dir = Scratch::new("antigravity-detect");
    assert_eq!(Antigravity.detect(&vars_with_path(&dir)), None);
    crate::executable::write(dir.join("agy"), "#!/bin/sh\n").unwrap();
    assert_eq!(
        Antigravity.detect(&vars_with_path(&dir)),
        Some(dir.join("agy"))
    );
}

#[cfg(unix)]
#[test]
fn a_start_names_default_and_a_resume_names_the_conversation() {
    let dir = stand_in("antigravity-start");
    let vars = vars_with_path(&dir);
    let ctx = ctx(&dir, &vars);
    // The id a start is handed is none of its own: agy mints one.
    let (args, env) = run(Antigravity.launch(&ctx, "unused").unwrap(), &dir);
    assert_eq!(args, [settings(true)]);
    assert_eq!(env.get("KEEP_ME").map(String::as_str), Some("yes"));
    assert_eq!(env.get("TERM").map(String::as_str), Some("xterm-256color"));

    let (args, _) = run(Antigravity.resume(&ctx, "0f9e-77ab").unwrap(), &dir);
    assert_eq!(
        args,
        ["--conversation=0f9e-77ab".to_string(), settings(true)]
    );
}

#[cfg(unix)]
#[test]
fn each_mode_goes_as_its_flag_and_any_other_is_refused() {
    let dir = stand_in("antigravity-modes");
    let vars = vars_with_path(&dir);
    for (mode, flags) in [
        ("default", vec![settings(true)]),
        (
            "accept-edits",
            vec![settings(false), "--mode=accept-edits".into()],
        ),
        ("auto", vec![settings(false), "--mode=auto".into()]),
        ("plan", vec![settings(false), "--mode=plan".into()]),
    ] {
        let ctx = LaunchCtx {
            mode: Some(mode),
            ..ctx(&dir, &vars)
        };
        let (args, _) = run(Antigravity.launch(&ctx, "s-1").unwrap(), &dir);
        assert_eq!(args, flags, "{mode}");
        let (args, _) = run(Antigravity.resume(&ctx, "c-1").unwrap(), &dir);
        assert_eq!(args[0], "--conversation=c-1", "{mode}");
        assert_eq!(args[1..], flags[..], "{mode}");
    }
    for mode in [
        "acceptEdits",
        "yolo",
        "bypassPermissions",
        "dangerously-skip-permissions",
        "Auto",
    ] {
        let ctx = LaunchCtx {
            mode: Some(mode),
            ..ctx(&dir, &vars)
        };
        let error = Antigravity.launch(&ctx, "s-1").unwrap_err();
        assert!(
            error.contains("not a mode Antigravity CLI starts in"),
            "{error}"
        );
        assert!(Antigravity.resume(&ctx, "c-1").is_err());
    }
}

#[cfg(unix)]
#[test]
fn a_model_goes_as_its_flag_and_no_effort_is_sent() {
    let dir = stand_in("antigravity-model");
    let vars = vars_with_path(&dir);
    let launched = |model: Option<&str>| {
        let ctx = LaunchCtx {
            model,
            mode: Some("plan"),
            ..ctx(&dir, &vars)
        };
        run(Antigravity.launch(&ctx, "s-1").unwrap(), &dir).0[1..].to_vec()
    };
    assert_eq!(
        launched(Some("gemini-4-neon")),
        ["--mode=plan", "--model=gemini-4-neon"]
    );
    assert_eq!(
        launched(Some("gemini-4-neon-high")),
        ["--mode=plan", "--model=gemini-4-neon-high"]
    );
    assert_eq!(launched(None), ["--mode=plan"]);
}

#[cfg(unix)]
#[test]
fn the_first_prompt_follows_and_cannot_be_a_flag() {
    let dir = stand_in("antigravity-prompt");
    let vars = vars_with_path(&dir);
    let ctx = LaunchCtx {
        model: Some("gemini-4-neon-high"),
        mode: Some("accept-edits"),
        prompt: Some("--dangerously-skip-permissions and fix it\non two lines"),
        ..ctx(&dir, &vars)
    };
    let (args, _) = run(Antigravity.launch(&ctx, "s-1").unwrap(), &dir);
    assert_eq!(args[0], settings(false));
    assert_eq!(
        args[1..],
        [
            "--mode=accept-edits",
            "--model=gemini-4-neon-high",
            "--prompt-interactive=--dangerously-skip-permissions and fix it",
            "on two lines",
        ]
    );
    let (resumed, _) = run(Antigravity.resume(&ctx, "c-1").unwrap(), &dir);
    assert_eq!(resumed[0], "--conversation=c-1");
    assert_eq!(resumed[1..], args[..]);
}

#[cfg(unix)]
#[test]
fn an_account_s_directory_moves_nothing_and_the_session_is_named() {
    let dir = stand_in("antigravity-account");
    let vars = vars_with_path(&dir);
    let own = PathBuf::from("/home/ada/.agy-work");
    let ctx = LaunchCtx {
        config_dir: Some(&own),
        token: Some("the-token"),
        ..ctx(&dir, &vars)
    };
    let (args, env) = run(Antigravity.launch(&ctx, "s-1").unwrap(), &dir);
    assert_eq!(args, [settings(true)]);
    assert_eq!(
        env.get(crate::adapter::SESSION_VAR).map(String::as_str),
        Some("the-token")
    );
    assert!(!env.values().any(|value| value.contains(".agy-work")));
    assert!(!env.contains_key(crate::adapter::CLAUDE_CONFIG_VAR));
    assert!(!env.contains_key(crate::adapter::CODEX_HOME_VAR));
}

#[test]
fn a_session_that_follows_a_workflow_or_has_no_agy_is_refused() {
    let dir = Scratch::new("antigravity-refused");
    let vars = vars_with_path(&dir);
    let error = Antigravity.launch(&ctx(&dir, &vars), "s-1").unwrap_err();
    assert!(error.starts_with("agy was not found"), "{error}");
    crate::executable::write(dir.join("agy"), "#!/bin/sh\n").unwrap();
    let ctx = LaunchCtx {
        instructions: Some("1. Direct the work."),
        orchestrator: true,
        ..ctx(&dir, &vars)
    };
    assert_eq!(
        Antigravity.launch(&ctx, "s-1").unwrap_err(),
        ANTIGRAVITY_NO_WORKFLOW
    );
    assert_eq!(
        Antigravity.resume(&ctx, "c-1").unwrap_err(),
        ANTIGRAVITY_NO_WORKFLOW
    );
}
