//! What the core hands each harness when it starts an integrated session:
//! the arguments and the environment of the process, and the compaction the
//! start reports, and the first line it writes to the harness. It runs `Core::integrated_start` against stand-ins for
//! `claude` and `codex` that write down how they were started, and speaks
//! only to the core's own API.
//!
//! The core reads the environment once for the process, so this is one test
//! in a binary of its own, and it settles the environment before the first
//! core is made.
// Helpers used only by the unix tests are dead code in a Windows test build, which CI compiles with warnings denied.
#![cfg_attr(all(test, not(unix)), allow(dead_code))]
#![cfg(unix)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chord_core::api::Core;
use chord_core::events::Sink;
use chord_core::integrated::Started;
use chord_core::scratch::Scratch;

struct Silent;

impl Sink for Silent {
    fn emit(&self, _event: &str, _payload: serde_json::Value) {}
}

/// Writes its environment, the first line the core writes to it and its
/// arguments into its folder's `out`, numbered by start, and ends. The
/// arguments are written last, to a scratch name moved into place, so the
/// rest is whole once `args.<n>` exists.
const STAND_IN: &str = r#"#!/bin/sh
out="$(dirname "$0")/out"
n=$(( $(ls "$out" | grep -c '^args\.') + 1 ))
env > "$out/env.$n"
head -n 1 > "$out/opening.$n"
printf '%s\n' "$@" > "$out/writing.$n"
mv "$out/writing.$n" "$out/args.$n"
"#;

/// Variables the spending measures and the compaction read from the
/// environment, which the machine running the test must not set.
const READ_FROM_ENVIRONMENT: &[&str] = &[
    "ENABLE_TOOL_SEARCH",
    "CLAUDE_CODE_PROMPT_CACHE_TTL",
    "ENABLE_PROMPT_CACHING_1H",
    "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
    "CLAUDE_CODE_USE_VERTEX",
    "ANTHROPIC_MODEL",
    "CLAUDECODE",
];

struct Recorded {
    args: Vec<String>,
    env: HashMap<String, String>,
    opening: serde_json::Value,
}

struct Bench {
    home: Scratch,
    folder: PathBuf,
    core: Core,
    starts: usize,
    token: Option<String>,
    /// The figure the next start is given to wrap up at.
    wrap_up_at: Option<u64>,
    /// The harness's own agent the next start runs as.
    harness_agent: Option<String>,
}

impl Bench {
    fn new() -> Bench {
        let home = Scratch::new("integrated-start-assembly");
        let bin = home.join("bin");
        std::fs::create_dir_all(bin.join("out")).unwrap();
        for program in ["claude", "codex", "agy"] {
            chord_core::executable::write(bin.join(program), STAND_IN).unwrap();
        }
        let folder = home.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        // Before the first core, which reads the environment for good.
        chord_core::scratch::isolate();
        for name in READ_FROM_ENVIRONMENT {
            std::env::remove_var(name);
        }
        std::env::set_var("HOME", home.path());
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        let core = Core::new(Arc::new(Silent));
        Bench {
            home,
            folder,
            core,
            starts: 0,
            token: None,
            wrap_up_at: None,
            harness_agent: None,
        }
    }

    /// An account's directory, made with `files` in it.
    fn account(&self, name: &str, files: &[(&str, &str)]) -> String {
        let dir = self.home.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        format!("~/{name}")
    }

    /// Starts a session and reads what the stand-in wrote down of it.
    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        agent: &str,
        session: Option<&str>,
        model: Option<&str>,
        config_dir: Option<&str>,
        profile: Option<&str>,
        afresh: bool,
        compact_at: Option<u64>,
        cache_ttl: Option<&str>,
    ) -> Result<(Started, Recorded), String> {
        let wrap_up_at = self.wrap_up_at.take();
        let harness_agent = self.harness_agent.take();
        let launch = || {
            self.core.integrated_start(
                None,
                agent,
                &self.folder,
                None,
                session.map(str::to_string),
                self.token.as_deref(),
                model,
                None,
                None,
                config_dir,
                profile,
                None,
                false,
                afresh,
                compact_at,
                cache_ttl,
                None,
                None,
                false,
                None,
                None,
                None,
                None,
                false,
                false,
                Default::default(),
                None,
                wrap_up_at,
                None,
                None,
                harness_agent.as_deref(),
                Default::default(),
                None,
                Default::default(),
            )
        };
        let started = match launch() {
            Err(error) if error.starts_with("untrusted:") => {
                // Leaving the question unanswered does not change the next
                // start. Only an explicit answer lets the same request run.
                assert_eq!(launch().err().as_deref(), Some(error.as_str()));
                self.core
                    .integrated_trust(agent, &self.folder, config_dir, None)?;
                launch()?
            }
            result => result?,
        };
        self.starts += 1;
        Ok((started, self.recorded(self.starts)))
    }

    fn recorded(&self, number: usize) -> Recorded {
        let out = self.home.join("bin").join("out");
        let args = out.join(format!("args.{number}"));
        let deadline = Instant::now() + Duration::from_secs(30);
        // The stand-in publishes its arguments before it exits. A resume
        // with the same token needs the core to have seen the exit too.
        while !args.exists() || self.core.integrated_running() {
            assert!(
                Instant::now() < deadline,
                "stand-in {number} did not finish"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let env = std::fs::read_to_string(out.join(format!("env.{number}"))).unwrap();
        let opening = std::fs::read_to_string(out.join(format!("opening.{number}"))).unwrap();
        Recorded {
            args: std::fs::read_to_string(&args)
                .unwrap()
                .lines()
                .map(str::to_string)
                .collect(),
            env: env
                .lines()
                .filter_map(|line| line.split_once('='))
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            opening: serde_json::from_str(&opening).unwrap(),
        }
    }
}

fn has_pair(args: &[String], first: &str, second: &str) -> bool {
    args.windows(2)
        .any(|pair| pair[0] == first && pair[1] == second)
}

const SESSION: &str = "5f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";

#[test]
fn a_start_is_given_what_its_harness_asks_for_and_reports_where_it_compacts() {
    let mut bench = Bench::new();
    let home = bench.home.path().to_path_buf();
    let account = |name: &str| -> PathBuf { home.join(name) };

    // Claude Code under an account whose settings give a compaction figure
    // and a tool search choice of the user's own, resumed afresh with a
    // model and a cache lifetime asked for.
    let own = bench.account(
        ".claude-own",
        &[(
            "settings.json",
            r#"{"autoCompactWindow":150000,"env":{"ENABLE_TOOL_SEARCH":"auto"}}"#,
        )],
    );
    bench.wrap_up_at = Some(200_000);
    let (started, run) = bench
        .start(
            "claude-code",
            Some(SESSION),
            Some("sonnet"),
            Some(&own),
            None,
            true,
            Some(200_000),
            Some("1h"),
        )
        .unwrap();
    assert!(has_pair(&run.args, "--resume", SESSION), "{:?}", run.args);
    assert!(has_pair(&run.args, "--system-prompt-snapshot", "off"));
    assert!(!run.args.contains(&"--autocompact".to_string()));
    assert_eq!(
        run.env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        account(".claude-own").to_str()
    );
    // The user's own choice is left to Claude Code to read from its file.
    assert!(!run.env.contains_key("ENABLE_TOOL_SEARCH"));
    assert_eq!(run.env["CLAUDE_CODE_PROMPT_CACHE_TTL"], "1h");
    let compaction = started.compaction.unwrap();
    assert_eq!(compaction.compact_at, None);
    assert!(compaction.compacts_as_set);
    // Where the user's own figure holds, nothing goes on from notes, so
    // the session is not told to wrap up.
    assert!(run.opening["request"]["hooks"].get("PostToolUse").is_none());

    // The same start under an account that says nothing of either: the
    // figure asked is passed, tool search is turned on, and the session
    // is told to wrap up at the figure it was given.
    bench.wrap_up_at = Some(200_000);
    let plain = bench.account(".claude-plain", &[]);
    let (started, run) = bench
        .start(
            "claude-code",
            Some(SESSION),
            Some("sonnet"),
            Some(&plain),
            None,
            true,
            Some(200_000),
            Some("1h"),
        )
        .unwrap();
    assert!(has_pair(&run.args, "--autocompact", "200000"));
    assert!(has_pair(&run.args, "--system-prompt-snapshot", "off"));
    assert_eq!(run.env["ENABLE_TOOL_SEARCH"], "true");
    assert_eq!(run.env["CLAUDE_CODE_PROMPT_CACHE_TTL"], "1h");
    let compaction = started.compaction.unwrap();
    assert_eq!(compaction.compact_at, Some(200_000));
    assert!(!compaction.compacts_as_set);
    let hooks = &run.opening["request"]["hooks"];
    for event in ["PostToolUse", "PostToolUseFailure"] {
        assert_eq!(
            hooks[event][0]["hookCallbackIds"],
            serde_json::json!(["chord_wrap_up"]),
            "{event}"
        );
    }

    // A resume that is not afresh keeps the snapshot, and a model that
    // takes no tool search is not given it.
    let (_, run) = bench
        .start(
            "claude-code",
            Some(SESSION),
            Some("claude-3-opus-20240229"),
            Some(&plain),
            None,
            false,
            None,
            None,
        )
        .unwrap();
    assert!(has_pair(&run.args, "--resume", SESSION));
    assert!(!run.args.contains(&"--system-prompt-snapshot".to_string()));
    assert!(!run.env.contains_key("ENABLE_TOOL_SEARCH"));
    assert!(!run.env.contains_key("CLAUDE_CODE_PROMPT_CACHE_TTL"));
    // A start given no figure to wrap up at is not told to.
    assert!(run.opening["request"]["hooks"].get("PostToolUse").is_none());

    // Afresh on a start that resumes nothing changes nothing, and a start
    // asked for nothing is given tool search only.
    let (started, run) = bench
        .start("claude-code", None, None, None, None, true, None, None)
        .unwrap();
    assert!(has_pair(
        &run.args,
        "--session-id",
        run.args
            .iter()
            .skip_while(|arg| *arg != "--session-id")
            .nth(1)
            .unwrap()
    ));
    assert!(!run.args.contains(&"--resume".to_string()));
    assert!(!run.args.contains(&"--system-prompt-snapshot".to_string()));
    assert!(!run.args.contains(&"--autocompact".to_string()));
    assert_eq!(run.env["ENABLE_TOOL_SEARCH"], "true");
    assert!(!run.env.contains_key("CLAUDE_CODE_PROMPT_CACHE_TTL"));
    assert!(!run.env.contains_key("CLAUDE_CONFIG_DIR"));
    let compaction = started.compaction.unwrap();
    assert_eq!(compaction.compact_at, None);
    assert!(!compaction.compacts_as_set);

    // Codex under an account whose home holds a profile: its settings are
    // given as overrides, the home is named, and the figure asked is the
    // one reported. The afresh it is told of reaches nothing.
    let codex = bench.account(
        ".codex-own",
        &[(
            "fast.config.toml",
            "model = \"gpt-6.1-terra\"\napproval_policy = \"never\"\n",
        )],
    );
    let (started, run) = bench
        .start(
            "codex",
            Some(SESSION),
            Some("gpt-a"),
            Some(&codex),
            Some("fast"),
            true,
            Some(200_000),
            Some("1h"),
        )
        .unwrap();
    assert_eq!(
        run.args,
        ["app-server", "-c", "model=gpt-6.1-terra"].map(String::from)
    );
    assert_eq!(
        run.env.get("CODEX_HOME").map(String::as_str),
        account(".codex-own").to_str()
    );
    assert!(!run.env.contains_key("ENABLE_TOOL_SEARCH"));
    assert!(!run.env.contains_key("CLAUDE_CODE_PROMPT_CACHE_TTL"));
    let compaction = started.compaction.unwrap();
    assert_eq!(compaction.compact_at, Some(200_000));
    assert!(!compaction.compacts_as_set);

    // A profile the home does not hold refuses the start, and no stand-in
    // is run for it.
    let before = bench.starts;
    let refused = bench
        .start(
            "codex",
            Some(SESSION),
            None,
            Some(&codex),
            Some("slow"),
            false,
            None,
            None,
        )
        .err()
        .unwrap();
    assert!(
        refused.starts_with("there is no Codex profile"),
        "{refused}"
    );
    assert_eq!(bench.starts, before);

    // A Codex start asked for nothing has nothing but its subcommand and
    // reports no figure.
    let (started, run) = bench
        .start("codex", None, None, None, None, false, None, None)
        .unwrap();
    assert_eq!(run.args, ["app-server".to_string()]);
    assert!(!run.env.contains_key("CODEX_HOME"));
    let compaction = started.compaction.unwrap();
    assert_eq!(compaction.compact_at, None);
    assert!(!compaction.compacts_as_set);

    // Antigravity CLI run as one of the user's own agents is started as
    // `agy acp --agent <name>`, by the name the CLI reads, and as its
    // default agent with no `--agent`. One a project's agent stands for is
    // refused before anything is started.
    let own = home.join(".gemini").join("config").join("agents");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(
        own.join("reviewer.md"),
        "---\nname: Reviewer\ndescription: Reviews.\n---\n",
    )
    .unwrap();
    std::fs::write(
        own.join("tester.md"),
        "---\nname: Tester\ndescription: Tests.\n---\n",
    )
    .unwrap();
    let project_s = bench.folder.join(".agents").join("agents");
    std::fs::create_dir_all(&project_s).unwrap();
    std::fs::write(
        project_s.join("tester.md"),
        "---\nname: Tester\ndescription: Tests here.\n---\n",
    )
    .unwrap();
    bench.harness_agent = Some("reviewer".into());
    let (_, run) = bench
        .start("antigravity", None, None, None, None, false, None, None)
        .unwrap();
    assert_eq!(run.args, ["acp", "--agent=Reviewer"]);
    let (_, run) = bench
        .start("antigravity", None, None, None, None, false, None, None)
        .unwrap();
    assert_eq!(run.args, ["acp"]);
    let before = bench.starts;
    bench.harness_agent = Some("Tester".into());
    let refused = bench
        .start("antigravity", None, None, None, None, false, None, None)
        .err()
        .unwrap();
    assert!(refused.contains("an agent of the project's"), "{refused}");
    assert_eq!(bench.starts, before);

    // Default keeps the absence of an override through resume and an account edit.
    let default_session = "7f0c2b1e-7a4d-4c1b-9e3f-2a6b8c0d1e2f";
    for (harness, variable) in [
        ("claude-code", "CLAUDE_CONFIG_DIR"),
        ("codex", "CODEX_HOME"),
    ] {
        bench.token = Some(format!("default-{harness}"));
        bench
            .core
            .session_login(
                harness,
                Some(default_session),
                bench.token.as_deref(),
                None,
                Some("Work"),
                false,
            )
            .unwrap();
        let (_, first) = bench
            .start(
                harness,
                Some(default_session),
                None,
                None,
                None,
                false,
                None,
                None,
            )
            .unwrap();
        assert!(
            !first.env.contains_key(variable),
            "{harness}: {:?}",
            first.env
        );
        bench.core.settings_set(&serde_json::json!({"accounts":{"list":{"Work":{"directories":{"claude-code":"~/.claude-plain","codex":"~/.codex-own"}}}}})).unwrap();
        let (_, resumed) = bench
            .start(
                harness,
                Some(default_session),
                None,
                Some(&plain),
                None,
                false,
                None,
                None,
            )
            .unwrap();
        assert!(
            !resumed.env.contains_key(variable),
            "{harness}: {:?}",
            resumed.env
        );
    }

    // The path's spelling is part of the harness's credential identity.
    let alias = bench.home.join("linked-login");
    std::os::unix::fs::symlink(bench.home.join(".claude-plain"), &alias).unwrap();
    bench.token = Some("linked-login".into());
    let (_, linked) = bench
        .start(
            "claude-code",
            None,
            None,
            Some("~/linked-login"),
            None,
            false,
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        linked.env.get("CLAUDE_CONFIG_DIR"),
        Some(&alias.display().to_string())
    );
}
