use std::collections::HashMap;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
use portable_pty::{native_pty_system, PtySize};

use super::*;
#[cfg(unix)]
use crate::adapter::StartCtx;
#[cfg(unix)]
use crate::adapter::Surface;
use crate::adapter::NO_START;
use crate::scratch::Scratch;

#[test]
fn the_oldest_version_run_against_is_the_floor() {
    let older_than_oldest = |version: &str| {
        crate::version::older_than(version, ANTIGRAVITY_HARNESS.setup.oldest.unwrap())
    };
    assert!(older_than_oldest("1.5.19"));
    assert!(older_than_oldest("0.9.9"));
    assert!(older_than_oldest("1.4.99"));
    assert!(!older_than_oldest("1.5.20"));
    assert!(!older_than_oldest("1.5.21"));
    assert!(!older_than_oldest("1.6.0"));
    assert!(!older_than_oldest("2.0.0"));
    // What cannot be read as a version is not older.
    assert!(!older_than_oldest(""));
    assert!(!older_than_oldest("dev"));
}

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
            std::env::join_paths([dir, Path::new("/usr/bin"), Path::new("/bin")])
                .unwrap()
                .to_string_lossy()
                .into_owned(),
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
        effort: None,
        start: &NO_START,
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
    // A loaded machine can take many seconds to start a shell in a pty;
    // a stand-in that ended without writing is told at once.
    let until = Instant::now() + Duration::from_secs(60);
    while !args.is_file() {
        if let Ok(Some(status)) = child.try_wait() {
            assert!(
                args.is_file(),
                "the stand-in ended ({status:?}) without writing its arguments"
            );
            break;
        }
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

/// The session's own settings for a session the user's settings do not
/// trust, with Default's mode where `default` says.
#[cfg(unix)]
fn settings(default: bool) -> String {
    let mode = if default { r#""agentMode":"","# } else { "" };
    format!(r#"--settings={{{mode}"notifications":true}}"#)
}

/// What a start knows of the folder's trust, as the adapter makes it for
/// the folder under the home.
#[cfg(unix)]
fn extras_for(home: &Path, project: &Path, vars: &HashMap<String, String>) -> Start {
    Antigravity
        .start(&StartCtx {
            home: Some(home),
            project,
            config_dir: None,
            vars,
            model: None,
            cache_ttl: None,
            compact_at: None,
            profile: None,
            afresh: false,
            wrap_up_at: None,
            agent: None,
        })
        .unwrap()
}

/// The user's own settings for Antigravity CLI under the home, as text.
#[cfg(unix)]
fn user_settings(home: &Path, text: &str) {
    let path = home.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// What `trustedWorkspaces` a start in `project` gives, read off the
/// stand-in's arguments.
#[cfg(unix)]
fn trust_given(dir: &Path, project: &Path, extras: &Start) -> serde_json::Value {
    let vars = vars_with_path(dir);
    let ctx = LaunchCtx {
        start: extras,
        ..ctx(project, &vars)
    };
    let (args, _) = run(Antigravity.launch(&ctx, "s-1").unwrap(), dir);
    let given: serde_json::Value =
        serde_json::from_str(args[0].strip_prefix("--settings=").unwrap()).unwrap();
    assert_eq!(given["notifications"], true);
    assert!(given.get("permissions").is_none());
    given["trustedWorkspaces"].clone()
}

#[test]
fn it_is_described_and_found_by_its_id() {
    let registry = crate::adapter::Registry::default();
    let adapter = registry.adapter_for("antigravity").unwrap();
    assert_eq!(adapter.describe().product, "Antigravity CLI");
    assert_eq!(adapter.describe().binary, "agy");
    assert!(!adapter.takes_id());
    assert_eq!(adapter.integrated().unwrap().name(), "antigravity");
    assert!(adapter.records().is_some());
    assert!(adapter.installer().is_some());
    assert!(adapter.limits().is_some());
    assert!(adapter.agents().is_some());
    let caps = adapter.caps();
    // Its hooks tell Chord the id it minted, so what it starts resumes.
    assert!(caps.mints_own_id && caps.resumable);
    // No hooks are installed for it on Windows, so its turns are not heard.
    assert_eq!(caps.heard, !cfg!(windows));
    assert!(!caps.forgets_instructions && !caps.reports_mode);
    // It runs as a conversation over ACP, which titles it and takes a
    // message into a running turn.
    assert!(caps.integrated && caps.acp && caps.titles && !caps.title_from_terminal);
    assert!(caps.turn_models);
    assert_eq!(caps.send_now, crate::adapter::SendNow::Steers);
    assert_eq!(caps.cold_after_minutes, None);
    // An account is a home of its own on macOS, and moves nothing elsewhere.
    assert_eq!(
        adapter.describe().takes_account_dir(),
        cfg!(target_os = "macos")
    );
    assert_eq!(adapter.describe().moves_home(), cfg!(target_os = "macos"));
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
fn a_model_goes_as_its_flag() {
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

/// A session that runs as one of the user's own agents names it with
/// `--agent`, on a start and on a resume; one that runs as the CLI's
/// default agent names none.
#[cfg(unix)]
#[test]
fn the_agent_a_session_runs_as_goes_as_its_flag_on_a_start_and_a_resume() {
    let dir = stand_in("antigravity-agent");
    let vars = vars_with_path(&dir);
    let start_as = |agent: Option<&str>| {
        Antigravity
            .start(&StartCtx {
                home: None,
                project: &dir,
                config_dir: None,
                vars: &vars,
                model: None,
                cache_ttl: None,
                compact_at: None,
                profile: None,
                afresh: false,
                wrap_up_at: None,
                agent,
            })
            .unwrap()
    };
    let named = start_as(Some("Reviewer"));
    let as_reviewer = LaunchCtx {
        mode: Some("plan"),
        start: &named,
        ..ctx(&dir, &vars)
    };
    let agents = |args: Vec<String>| -> Vec<String> {
        args.into_iter()
            .filter(|arg| arg.starts_with("--agent"))
            .collect()
    };
    let started = run(Antigravity.launch(&as_reviewer, "s-1").unwrap(), &dir).0;
    assert_eq!(agents(started), ["--agent=Reviewer"]);
    let resumed = run(Antigravity.resume(&as_reviewer, "s-1").unwrap(), &dir).0;
    assert_eq!(agents(resumed), ["--agent=Reviewer"]);
    for name in [
        "Reviewer --mode=auto",
        "Reviewer;$(echo injected)",
        "Reviewer \"quoted\"",
    ] {
        let named = start_as(Some(name));
        let launch = LaunchCtx {
            mode: Some("plan"),
            start: &named,
            ..ctx(&dir, &vars)
        };
        let expected = vec![format!("--agent={name}")];
        assert_eq!(
            agents(run(Antigravity.launch(&launch, "s-1").unwrap(), &dir).0),
            expected
        );
        assert_eq!(
            agents(run(Antigravity.resume(&launch, "s-1").unwrap(), &dir).0),
            expected
        );
    }
    let unnamed = start_as(None);
    let plain = LaunchCtx {
        mode: Some("plan"),
        start: &unnamed,
        ..ctx(&dir, &vars)
    };
    assert!(agents(run(Antigravity.launch(&plain, "s-1").unwrap(), &dir).0).is_empty());
}

#[cfg(unix)]
#[test]
fn an_effort_goes_as_its_flag_on_a_start_and_a_resume() {
    let dir = stand_in("antigravity-effort");
    let vars = vars_with_path(&dir);
    let named = LaunchCtx {
        model: Some("gemini-4-neon"),
        effort: Some("high"),
        mode: Some("plan"),
        ..ctx(&dir, &vars)
    };
    let started = run(Antigravity.launch(&named, "s-1").unwrap(), &dir).0[1..].to_vec();
    assert_eq!(
        started,
        ["--mode=plan", "--model=gemini-4-neon", "--effort=high"]
    );
    let resumed = run(Antigravity.resume(&named, "s-1").unwrap(), &dir).0[1..].to_vec();
    assert!(resumed.contains(&"--effort=high".to_string()));
    for other in ["minimal", "-xhigh", "", "High"] {
        let odd = LaunchCtx {
            effort: Some(other),
            mode: Some("plan"),
            ..ctx(&dir, &vars)
        };
        let args = run(Antigravity.launch(&odd, "s-1").unwrap(), &dir).0;
        assert!(
            !args.iter().any(|arg| arg.starts_with("--effort")),
            "{other:?}"
        );
    }
    assert!(Antigravity.caps().terminal_effort);
}

#[test]
fn the_modes_stand_where_the_users_tool_permission_puts_them() {
    let registry = crate::adapter::Registry::default();
    let home = Scratch::new("antigravity-tool-permission");
    let path = home.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let standings = |text: &str| {
        std::fs::write(&path, text).unwrap();
        let described = registry.harnesses_at(Some(&home));
        let modes = &described
            .iter()
            .find(|h| h.id == "antigravity")
            .unwrap()
            .modes;
        modes.iter().map(|mode| mode.standing).collect::<Vec<_>>()
    };
    assert_eq!(standings("{}"), [1, 2, 4, 0]);
    assert_eq!(
        standings(r#"{"toolPermission":"request-review"}"#),
        [1, 2, 4, 0]
    );
    assert_eq!(standings(r#"{"toolPermission":"strict"}"#), [1, 1, 1, 0]);
    assert_eq!(
        standings(r#"{"toolPermission":"always-proceed"}"#),
        [4, 4, 4, 0]
    );
    assert_eq!(
        standings(r#"{"toolPermission":"proceed-in-sandbox"}"#),
        [1, 3, 4, 0]
    );
    assert_eq!(standings(r#"{"toolPermission":"nonsense"}"#), [1, 2, 4, 0]);
    assert_eq!(standings("not json"), [1, 2, 4, 0]);
    for permission in [
        ToolPermission::RequestReview,
        ToolPermission::Strict,
        ToolPermission::AlwaysProceed,
        ToolPermission::ProceedInSandbox,
    ] {
        let modes = modes_for(permission);
        for mode in modes.iter().filter(|mode| mode.kept) {
            assert!(
                0 < mode.standing && mode.standing < 5,
                "{permission:?} {}",
                mode.id
            );
        }
        assert_eq!(modes.iter().filter(|mode| mode.asks_first).count(), 1);
        assert_eq!(
            modes
                .iter()
                .map(|mode| mode.id.as_ref())
                .collect::<Vec<_>>(),
            ANTIGRAVITY_MODES
                .iter()
                .map(|mode| mode.id.as_ref())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_workflow_is_refused_in_a_terminal_under_always_proceed() {
    let mut extras = Start::new(AntigravityStart {
        permission: ToolPermission::AlwaysProceed,
        ..AntigravityStart::default()
    });
    let check = crate::antigravity_acp::ANTIGRAVITY
        .own_tools
        .unwrap()
        .run_hook;
    assert_eq!(
        (check.supported)(&extras, None),
        Err(ANTIGRAVITY_ALWAYS_PROCEEDS)
    );
    let told = |extras: &mut Start| {
        Antigravity.terminal_start(
            extras,
            TerminalCtx {
                settings: &crate::integrated::NO_AGENT_SETTINGS,
                instructions: Some("Direct."),
                server: None,
                configured: Some(Path::new("/home/ada/.chord/bin/chord-remote")),
                write: None,
                env: None,
            },
        )
    };
    assert_eq!(
        told(&mut extras),
        Err(ANTIGRAVITY_ALWAYS_PROCEEDS.to_string())
    );
}

#[cfg(unix)]
#[test]
fn a_workflow_is_refused_in_a_terminal_on_an_agy_older_than_the_hold_unless_strict() {
    let dir = Scratch::new("antigravity-old-hold");
    let project = Scratch::new("antigravity-old-hold-project");
    let versioned = |version: &str| {
        crate::executable::write(
            dir.join("agy"),
            format!("#!/bin/sh\necho 'agy version {version}'\n").as_bytes(),
        )
        .unwrap();
        vars_with_path(&dir)
    };
    let told = |permission: ToolPermission, vars: &HashMap<String, String>| {
        let mut extras = Start::new(AntigravityStart {
            permission,
            // A loaded machine can take many seconds to run the stand-in.
            version_within: Duration::from_secs(120),
            ..AntigravityStart::default()
        });
        let mut write = |_: &str, _: &str| Ok(PathBuf::from("/tmp/start.json"));
        let check = crate::antigravity_acp::ANTIGRAVITY
            .own_tools
            .unwrap()
            .run_hook;
        let conversation = (check.supported)(&extras, Some((&project, vars)));
        let terminal = Antigravity.terminal_start(
            &mut extras,
            TerminalCtx {
                settings: &crate::integrated::NO_AGENT_SETTINGS,
                instructions: Some("Direct."),
                server: None,
                configured: Some(Path::new("/home/ada/.chord/bin/chord-remote")),
                write: Some(&mut write),
                env: Some((&project, vars)),
            },
        );
        assert_eq!(
            terminal.as_ref().map_err(String::as_str),
            conversation.as_ref().map_err(|e| *e)
        );
        terminal
    };
    let old = versioned("1.5.23");
    assert_eq!(
        told(ToolPermission::RequestReview, &old),
        Err(ANTIGRAVITY_HOLD_TOO_OLD.to_string())
    );
    assert_eq!(told(ToolPermission::Strict, &old), Ok(()));
    let current = versioned("1.5.24");
    assert_eq!(told(ToolPermission::RequestReview, &current), Ok(()));
    assert_eq!(
        told(ToolPermission::AlwaysProceed, &current),
        Err(ANTIGRAVITY_ALWAYS_PROCEEDS.to_string())
    );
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

/// On macOS a session under an account runs under the account's home,
/// names the user's to Chord's daemon and gives zsh Chord's startup folder,
/// which hands the user's home back to the agent's commands. Elsewhere an
/// account moves nothing. Either way the session is named.
#[cfg(unix)]
#[test]
fn an_account_s_directory_is_the_home_it_runs_under_and_the_session_is_named() {
    let dir = stand_in("antigravity-account");
    let vars = vars_with_path(&dir);
    let home = dir.join("ada");
    let account = dir.join("agy-work");
    let account_text = account.to_string_lossy().into_owned();
    let settings_file = account.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
    std::fs::write(&settings_file, r#"{"toolPermission":"strict"}"#).unwrap();
    let start = Antigravity
        .start(&StartCtx {
            home: Some(&home),
            project: &dir,
            config_dir: Some(&account_text),
            vars: &vars,
            model: None,
            cache_ttl: None,
            compact_at: None,
            profile: None,
            afresh: false,
            wrap_up_at: None,
            agent: None,
        })
        .unwrap();
    // The tool permission is the account's, under the home it runs under.
    let permission = AntigravityStart::of(&start).permission;
    assert_eq!(
        permission == ToolPermission::Strict,
        cfg!(target_os = "macos"),
        "{permission:?}"
    );
    let ctx = LaunchCtx {
        config_dir: Some(&account),
        token: Some("the-token"),
        start: &start,
        ..ctx(&dir, &vars)
    };
    let (args, env) = run(Antigravity.launch(&ctx, "s-1").unwrap(), &dir);
    assert_eq!(args, [settings(true)]);
    assert_eq!(
        env.get(crate::adapter::SESSION_VAR).map(String::as_str),
        Some("the-token")
    );
    let named = |key: &str| env.get(key).map(String::as_str);
    if cfg!(target_os = "macos") {
        assert_eq!(named("HOME"), Some(&*account.to_string_lossy()));
        assert_eq!(named("CHORD_HOME"), Some(&*home.to_string_lossy()));
        assert_eq!(
            named("ZDOTDIR"),
            Some(&*crate::account_home::zdotdir(&home).to_string_lossy())
        );
    } else {
        assert!(!env.values().any(|value| value.contains("agy-work")));
        assert!(!env.contains_key("CHORD_HOME") && !env.contains_key("ZDOTDIR"));
    }
    assert!(!env.contains_key(crate::adapter::CLAUDE_CONFIG_VAR));
    assert!(!env.contains_key(crate::adapter::CODEX_HOME_VAR));
}

/// A folder the user never trusted is given no trust, so `agy` asks before
/// it runs the folder's own hooks and servers, however the user's settings
/// are missing or shaped.
#[cfg(unix)]
#[test]
fn a_folder_the_user_never_trusted_is_given_no_trust() {
    let dir = stand_in("antigravity-untrusted");
    let home = dir.join("home");
    let cloned = dir.join("cloned");
    std::fs::create_dir_all(&cloned).unwrap();
    let vars = vars_with_path(&dir);
    let other = serde_json::json!({ "trustedWorkspaces": [dir.join("elsewhere")] });
    for settings in [
        None,
        Some(String::new()),
        Some("{ not json".to_string()),
        Some(r#"{"trustedWorkspaces": "everything"}"#.to_string()),
        Some(r#"{"trustedWorkspaces": [true, ""]}"#.to_string()),
        Some(other.to_string()),
    ] {
        if let Some(text) = &settings {
            user_settings(&home, text);
        }
        assert!(!user_trusts(&home, &cloned), "{settings:?}");
        let extras = extras_for(&home, &cloned, &vars);
        assert!(!AntigravityStart::of(&extras).trusted, "{settings:?}");
        assert_eq!(
            trust_given(&dir, &cloned, &extras),
            serde_json::Value::Null,
            "{settings:?}"
        );
    }
    let before = std::fs::read_to_string(home.join(".gemini/antigravity-cli/settings.json"));
    assert_eq!(before.unwrap(), other.to_string(), "the file is only read");
}

/// A folder the user trusts is trusted by the path it resolves to, reached
/// through a link or listed through one, and a fresh worktree of a trusted
/// project is given the project's trust.
#[cfg(unix)]
#[test]
fn a_trusted_folder_and_a_trusted_project_s_fresh_worktree_are_trusted() {
    let dir = stand_in("antigravity-trust");
    let home = dir.join("home");
    let vars = vars_with_path(&dir);

    let real = dir.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    user_settings(
        &home,
        &serde_json::json!({ "trustedWorkspaces": [link] }).to_string(),
    );
    let extras = extras_for(&home, &link, &vars);
    assert!(AntigravityStart::of(&extras).trusted);
    assert_eq!(
        trust_given(&dir, &link, &extras),
        serde_json::json!([dunce::canonicalize(&real).unwrap()])
    );

    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .args(args)
            .current_dir(&project)
            .output()
            .unwrap();
        assert!(done.status.success(), "git {args:?}: {done:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "first",
    ]);
    let tree = PathBuf::from(crate::git::worktree_add(&project, "fix").unwrap());
    assert!(!AntigravityStart::of(&extras_for(&home, &tree, &vars)).trusted);

    user_settings(
        &home,
        &serde_json::json!({ "trustedWorkspaces": [project] }).to_string(),
    );
    let extras = extras_for(&home, &tree, &vars);
    assert!(AntigravityStart::of(&extras).trusted);
    assert_eq!(
        trust_given(&dir, &tree, &extras),
        serde_json::json!([dunce::canonicalize(&tree).unwrap()])
    );
}

#[test]
fn a_start_without_agy_is_refused() {
    let dir = Scratch::new("antigravity-refused");
    let vars = vars_with_path(&dir);
    let error = Antigravity.launch(&ctx(&dir, &vars), "s-1").unwrap_err();
    assert!(error.starts_with("agy was not found"), "{error}");
}

/// A session that follows a workflow: a new conversation is given the
/// instructions by its `SessionStart` hook from the file named, a resumed
/// one with its first prompt, and none starts where `agy` is not pointed
/// at Chord's tool server.
#[cfg(unix)]
#[test]
fn a_workflow_s_instructions_reach_a_new_and_a_resumed_conversation() {
    let dir = stand_in("antigravity-workflow");
    let vars = vars_with_path(&dir);
    let told = "1. Direct the work.\n2. Say \"done\".";
    let mut written = Vec::new();
    let mut write = |extension: &str, text: &str| {
        let file = dir.join(format!("start.{extension}"));
        std::fs::write(&file, text).unwrap();
        written.push(file.clone());
        Ok(file)
    };
    let mut extras = Start::empty();
    Antigravity
        .terminal_start(
            &mut extras,
            TerminalCtx {
                settings: &crate::integrated::NO_AGENT_SETTINGS,
                instructions: Some(told),
                server: None,
                configured: Some(Path::new("/home/ada/.chord/bin/chord-remote")),
                write: Some(&mut write),
                env: None,
            },
        )
        .unwrap();
    let file = AntigravityStart::of(&extras).start_file.clone().unwrap();
    let printed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        printed,
        serde_json::json!({"injectSteps": [{"systemMessage": {"systemMessage": told}}]})
    );

    let ctx = LaunchCtx {
        instructions: Some(told),
        orchestrator: true,
        prompt: Some("Begin."),
        effort: None,
        start: &extras,
        ..ctx(&dir, &vars)
    };
    let (args, env) = run(Antigravity.launch(&ctx, "").unwrap(), &dir);
    assert_eq!(args.last().unwrap(), "--prompt-interactive=Begin.");
    assert_eq!(env[START_VAR], file.to_string_lossy());

    let (args, _) = run(Antigravity.resume(&ctx, "c-1").unwrap(), &dir);
    let prompt = args[args.len() - 4..].join("\n");
    assert_eq!(prompt, format!("--prompt-interactive={told}\n\nBegin."));
    let alone = LaunchCtx {
        prompt: None,
        ..ctx
    };
    let (args, _) = run(Antigravity.resume(&alone, "c-1").unwrap(), &dir);
    assert_eq!(
        args[args.len() - 2..].join("\n"),
        format!("--prompt-interactive={told}")
    );

    // Named on no command line, the server has to be in its configuration.
    let mut refused = Start::empty();
    let error = Antigravity
        .terminal_start(
            &mut refused,
            TerminalCtx {
                settings: &crate::integrated::NO_AGENT_SETTINGS,
                instructions: Some(told),
                server: Some(Path::new("/home/ada/.chord/bin/chord-remote")),
                configured: None,
                write: Some(&mut write),
                env: None,
            },
        )
        .unwrap_err();
    assert_eq!(error, ANTIGRAVITY_NO_TOOLS);
    assert!(AntigravityStart::of(&refused).start_file.is_none());

    // With no home to write the file in, the instructions could not reach
    // a new conversation, so it does not start.
    let mut unwritten = Start::empty();
    let error = Antigravity
        .terminal_start(
            &mut unwritten,
            TerminalCtx {
                settings: &crate::integrated::NO_AGENT_SETTINGS,
                instructions: Some(told),
                server: None,
                configured: Some(Path::new("/home/ada/.chord/bin/chord-remote")),
                write: None,
                env: None,
            },
        )
        .unwrap_err();
    assert_eq!(error, ANTIGRAVITY_NO_TOOLS);

    // The file is added to what the start knew of the folder's trust.
    let mut trusted = Start::new(AntigravityStart {
        trusted: true,
        ..AntigravityStart::default()
    });
    Antigravity
        .terminal_start(
            &mut trusted,
            TerminalCtx {
                settings: &crate::integrated::NO_AGENT_SETTINGS,
                instructions: Some(told),
                server: None,
                configured: Some(Path::new("/home/ada/.chord/bin/chord-remote")),
                write: Some(&mut write),
                env: None,
            },
        )
        .unwrap();
    assert!(AntigravityStart::of(&trusted).trusted);
    assert!(AntigravityStart::of(&trusted).start_file.is_some());
}

#[cfg(unix)]
#[test]
fn trusting_a_folder_adds_it_resolved_and_leaves_the_rest_as_it_was() {
    let home = Scratch::new("antigravity-trust-folder");
    let folder = home.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let resolved = dunce::canonicalize(&folder).unwrap();
    assert!(!user_trusts(&home, &folder));
    trust_folder(&home, &folder).unwrap();
    assert!(user_trusts(&home, &folder));

    let before =
        "{\n  \"theme\":   \"dark\",\n  \"trustedWorkspaces\": [\n    \"/elsewhere\"\n  ]\n}\n";
    user_settings(&home, before);
    trust_folder(&home, &folder).unwrap();
    let after = std::fs::read_to_string(user_settings_path(&home)).unwrap();
    // The folder goes last in the list, spaced as the entry before it.
    assert_eq!(
        after,
        format!(
            "{{\n  \"theme\":   \"dark\",\n  \"trustedWorkspaces\": [\n    \"/elsewhere\",\n    {}\n  ]\n}}\n",
            serde_json::Value::String(resolved.to_string_lossy().to_string())
        )
    );
    assert!(user_trusts(&home, &folder));
    // Trusted already, the file is not written again.
    trust_folder(&home, &folder).unwrap();
    assert_eq!(
        std::fs::read_to_string(user_settings_path(&home)).unwrap(),
        after
    );

    // A path the file cannot name is refused, and nothing is written.
    let unnamed =
        home.join(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"caf\xe9"));
    let error = trust_folder(&home, &unnamed).unwrap_err();
    assert!(error.contains("not valid Unicode"), "{error}");
    assert_eq!(
        std::fs::read_to_string(user_settings_path(&home)).unwrap(),
        after
    );

    for (text, why) in [
        ("[1]", "not an object"),
        (r#"{"trustedWorkspaces": "/w"}"#, "not a list"),
        (
            r#"{"trustedWorkspaces": [], "trustedWorkspaces": []}"#,
            "twice",
        ),
    ] {
        user_settings(&home, text);
        let error = trust_folder(&home, &folder).unwrap_err();
        assert!(error.contains("left as it is"), "{why}: {error}");
        assert_eq!(
            std::fs::read_to_string(user_settings_path(&home)).unwrap(),
            text,
            "{why}"
        );
    }
}

#[test]
fn the_mode_the_user_s_settings_give_is_their_agent_mode_and_auto_where_none() {
    let home = Scratch::new("antigravity-user-mode");
    assert_eq!(user_mode(&home), Some("auto"), "no settings file");
    let path = home.join(".gemini/antigravity-cli/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let given = |text: &str| {
        std::fs::write(&path, text).unwrap();
        user_mode(&home)
    };
    assert_eq!(given(r#"{"model":"m"}"#), Some("auto"));
    assert_eq!(given(r#"{"agentMode":null}"#), Some("auto"));
    assert_eq!(given(r#"{"agentMode":""}"#), Some("default"));
    assert_eq!(
        given(r#"{"agentMode":"accept-edits"}"#),
        Some("accept-edits")
    );
    assert_eq!(given("\u{feff}{\"agentMode\":\"plan\"}"), Some("plan"));
    assert_eq!(given(r#"{"agentMode":"yolo"}"#), None);
    assert_eq!(given(r#"{"agentMode":4}"#), None);
    assert_eq!(given("not json"), None);
}

/// A resume whose home holds no conversation of the id is refused, since
/// `agy` would open a new, empty one in its place; one it holds resumes.
#[cfg(unix)]
#[test]
fn a_resume_is_refused_where_the_home_holds_no_conversation_of_the_id() {
    let dir = stand_in("antigravity-resume-missing");
    let vars = vars_with_path(&dir);
    let home = dir.join("home");
    let start = extras_for(&home, &dir, &vars);
    let ctx = LaunchCtx {
        start: &start,
        ..ctx(&dir, &vars)
    };
    let id = "4d299e02-9fd9-49f6-9679-78b5961194d6";
    let Err(refused) = Antigravity.resume(&ctx, id) else {
        panic!("resumed a conversation that is not there");
    };
    assert!(
        refused.contains(&format!("no conversation {id}")),
        "{refused}"
    );
    assert!(refused.contains("new, empty one"), "{refused}");

    let conversations = home.join(".gemini/antigravity-cli/conversations");
    std::fs::create_dir_all(&conversations).unwrap();
    std::fs::write(conversations.join(format!("{id}.db")), b"").unwrap();
    let (args, _) = run(Antigravity.resume(&ctx, id).unwrap(), &dir);
    assert_eq!(args[0], format!("--conversation={id}"));
    assert!(Antigravity.resume(&ctx, "../escape").is_err());
}

#[test]
#[cfg(unix)]
fn antigravity_records_the_checked_path_without_following_a_replacement_link() {
    let home = Scratch::new("trust-checked");
    let checked = home.join("checked");
    let other = home.join("other");
    std::fs::create_dir(&other).unwrap();
    std::os::unix::fs::symlink(&other, &checked).unwrap();
    record_folder(&home, &checked).unwrap();
    let text = std::fs::read_to_string(user_settings_path(&home)).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["trustedWorkspaces"],
        serde_json::json!([checked])
    );
}
