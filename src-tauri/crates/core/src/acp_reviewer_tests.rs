use super::*;

#[test]
fn discovery_merges_manifest_legacy_and_grouped_config_models() {
    let mut list = vec!["manifest".to_owned()];
    models(
        &json!({"models":{"availableModels":[{"modelId":"legacy"},{"modelId":"manifest"}]},
        "configOptions":[{"category":"model","options":[{"value":"legacy"},{"options":[{"value":"live"}]}]},
        {"category":"mode","options":[{"value":"ignored"}]}]}),
        &mut list,
    );
    assert_eq!(list, ["manifest", "legacy", "live"]);
}

#[cfg(unix)]
mod agent {
    use super::*;
    use crate::{acp::stand_in::STAND_IN, scratch::Scratch};
    use std::{fs, time::Duration};

    const OPEN: &str = r#"expect initialize
has "clientCapabilities":{}
reply {"jsonrpc":"2.0","id":@ID@,"result":{"protocolVersion":1,"agentInfo":{"name":"OpenCode","version":"1.19.6"}}}
expect session/new
has "mcpServers":[]
reply {"jsonrpc":"2.0","id":@ID@,"result":{"sessionId":"s","configOptions":[{"category":"mode","currentValue":"chord-review"},{"category":"model","type":"select","id":"engine","currentValue":"default","options":[{"value":"live"}]}]}}"#;

    const SELECT: &str = r#"expect session/set_config_option
has "configId":"engine"
has "value":"manual"
reply {"jsonrpc":"2.0","id":@ID@,"result":{"configOptions":[{"category":"model","currentValue":"manual"}]}}
expect session/prompt
has evidence"#;

    const ANSWER: &str = r#"say {"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"{"}}}}
say {"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"}"}}}}
reply {"jsonrpc":"2.0","id":@ID@,"result":{"stopReason":"end_turn","usage":{"totalTokens":5}}}"#;

    fn start(dir: &Path, steps: &str) -> Command {
        let path = dir.join("scenario");
        fs::write(&path, format!("{OPEN}\n{steps}\ndrain\n")).unwrap();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", STAND_IN])
            .current_dir(dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("FAKE_ACP_SCENARIO", path);
        cmd
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(30)
    }

    fn run(steps: &str) -> (Result<Response, String>, String) {
        let dir = Scratch::new("review-run");
        let result = send(
            start(&dir, steps),
            &dir,
            "manual",
            &Request {
                policy: "policy words",
                input: &json!({"command":"evidence"}),
                schema: &json!({}),
                deadline: deadline(),
                cancel: None,
            },
        );
        (result, fs::read_to_string(dir.join("stdin")).unwrap())
    }

    #[test]
    fn reviewer_reports_quota_without_echoing_provider_output() {
        let error = run(&format!(
            r#"{SELECT}
reply {{"jsonrpc":"2.0","id":@ID@,"error":{{"code":429,"message":"busy"}}}}"#
        ))
        .0
        .err()
        .unwrap();
        let why = crate::reviewer::AskUser::from(error);
        assert_eq!(why.failure, crate::reviewer::Failure::Limited);
        assert_eq!(why.reason, crate::reviewer::QUOTA);
    }

    #[test]
    fn discovery_stops_before_prompt() {
        let dir = Scratch::new("review-list");
        let mut list = vec!["first".to_owned()];
        discover(start(&dir, ""), &dir, deadline(), None, &mut list).unwrap();
        assert_eq!(list, ["first", "live"]);
        assert!(!fs::read_to_string(dir.join("stdin"))
            .unwrap()
            .contains("session/prompt"));
    }

    #[test]
    fn discovery_reuses_only_an_unchanged_profile() {
        use crate::{
            adapter::Registry,
            manifest,
            manifest_harness::ManifestHarness,
            reviewer::{Harnesses, Transport},
        };
        let dir = Scratch::new("cached-review");
        let binary = dir.join("opencode");
        let debug = r#"#!/bin/sh
case "$*" in
--version) echo 1.19.6; exit 0 ;;
"debug config") printf '%s' "$OPENCODE_CONFIG_CONTENT" | sed 's/^{/{"plugin":[],/'; exit 0 ;;
"debug agent chord-review") echo '{"name":"chord-review","mode":"primary","prompt":"Review only.","permission":[{"permission":"*","action":"deny","pattern":"*"}],"tools":{"bash":false}}'; exit 0 ;;
acp) echo "$XDG_CONFIG_HOME|$HOME" >> "$FAKE_ACP_SCENARIO.log" ;;
*) exit 2 ;;
esac
"#;
        crate::executable::write(&binary, format!("{debug}{STAND_IN}")).unwrap();
        let scenario = dir.join("scenario");
        fs::write(&scenario, format!("{OPEN}\ndrain\n")).unwrap();
        let mut m = manifest::parse(manifest::tests::FULL, "kestrel").unwrap();
        m.binary = "opencode".into();
        m.conversation.as_mut().unwrap().args = vec!["acp".into()];
        let registry = Registry::for_test(vec![std::sync::Arc::new(ManifestHarness::new(
            "kestrel.toml",
            m,
        ))]);
        let config = dir.join("custom.jsonc");
        let mut vars = std::collections::HashMap::from([
            (
                "PATH".into(),
                format!("{}:/usr/bin:/bin", dir.path().display()),
            ),
            (
                "FAKE_ACP_SCENARIO".into(),
                scenario.to_string_lossy().to_string(),
            ),
            (
                "OPENCODE_CONFIG".into(),
                config.to_string_lossy().to_string(),
            ),
        ]);
        let list = |vars: &std::collections::HashMap<String, String>| {
            let transport = Harnesses {
                managed: |_| false,
                home: &dir,
                registry: &registry,
                vars,
                accounts: &Default::default(),
            };
            let routes = transport.routes();
            assert_eq!(routes[0].unavailable, None);
            assert_eq!(routes[0].models, ["kestrel-large", "live"]);
        };
        list(&vars);
        list(&vars);
        fs::write(config, r#"{"provider":{"local":{},},}"#).unwrap();
        list(&vars);
        vars.insert(
            "OPENCODE_AUTH_CONTENT".into(),
            r#"{"local":{"type":"api"}}"#.into(),
        );
        list(&vars);
        crate::executable::write(&binary, format!("{debug}{STAND_IN}\n# changed size\n")).unwrap();
        list(&vars);
        let launches = fs::read_to_string(dir.join("scenario.log")).unwrap();
        assert_eq!(launches.lines().count(), 4);
        let mut homes = std::collections::HashSet::new();
        for line in launches.lines() {
            let (config, home) = line.split_once('|').unwrap();
            assert_eq!(
                Path::new(config),
                crate::home::dir(&dir).join("reviewer-opencode")
            );
            assert!(homes.insert(home));
        }
    }

    #[test]
    fn exact_manual_review() {
        use crate::{
            adapter::Registry,
            manifest,
            manifest_harness::ManifestHarness,
            reviewer::{review, Harnesses, Pin},
        };
        let dir = Scratch::new("review-manifest");
        let binary = dir.join("opencode");
        let debug = r#"#!/bin/sh
case "$*" in
--version) echo 1.20.1; exit 0 ;;
"debug config") echo probe >> "$FAKE_ACP_SCENARIO.log"; printf '%s' "$OPENCODE_CONFIG_CONTENT" | sed 's/^{/{"plugin":[],/'; exit 0 ;;
"debug agent chord-review") echo '{"name":"chord-review","mode":"primary","prompt":"policy words","permission":[{"permission":"*","action":"deny","pattern":"*"}],"tools":{"bash":false},"model":{"providerID":"demo","modelID":"manual"}}'; exit 0 ;;
acp) ;;
*) exit 2 ;;
esac
"#;
        crate::executable::write(&binary, format!("{debug}{STAND_IN}")).unwrap();
        let scenario = dir.join("scenario");
        fs::write(
            &scenario,
            format!("{OPEN}\n{SELECT}\n{ANSWER}\ndrain\n")
                .replace("manual", "demo/manual")
                .replace("1.19.6", "1.20.1"),
        )
        .unwrap();
        let mut m = manifest::parse(manifest::tests::FULL, "kestrel").unwrap();
        m.binary = "opencode".into();
        m.conversation.as_mut().unwrap().args = vec!["acp".into()];
        let registry = Registry::for_test(vec![std::sync::Arc::new(ManifestHarness::new(
            "kestrel.toml",
            m,
        ))]);
        let vars = std::collections::HashMap::from([
            (
                "PATH".into(),
                format!("{}:/usr/bin:/bin", dir.path().display()),
            ),
            (
                "FAKE_ACP_SCENARIO".into(),
                scenario.to_string_lossy().to_string(),
            ),
            ("OPENCODE_PERMISSION".into(), r#"{"*":"allow"}"#.into()),
        ]);
        assert_eq!(
            registry
                .adapter_for("kestrel")
                .unwrap()
                .detect(&vars)
                .unwrap(),
            binary
        );
        let transport = Harnesses {
            managed: |_| false,
            home: &dir,
            registry: &registry,
            vars: &vars,
            accounts: &Default::default(),
        };
        let pin = Pin {
            route: "kestrel".into(),
            account: None,
            model: "demo/manual".into(),
            binding: None,
        };
        let response = review(
            &transport,
            &pin,
            &Request {
                policy: "policy words",
                input: &json!({"command":"evidence"}),
                schema: &json!({"type":"object"}),
                deadline: deadline(),
                cancel: None,
            },
        )
        .unwrap();
        let lines = fs::read_to_string(dir.join("stdin")).unwrap();
        let environment = fs::read_to_string(dir.join("env")).unwrap();
        assert!(!environment.contains("OPENCODE_PERMISSION="));
        assert!(environment.contains("OPENCODE_PURE=1"));
        assert!(environment.contains("OPENCODE_DISABLE_DEFAULT_PLUGINS=1"));
        let opened: Value = serde_json::from_str(lines.lines().nth(1).unwrap()).unwrap();
        let cwd = Path::new(opened["params"]["cwd"].as_str().unwrap());
        assert_ne!(cwd, dir.path());
        assert!(!cwd.exists());
        assert_eq!(response.model, "demo/manual");
        assert!(!lines.contains("policy words"));
        let prompt: Value = serde_json::from_str(lines.lines().last().unwrap()).unwrap();
        assert_eq!(
            prompt["params"]["prompt"][0]["text"],
            r#"{"command":"evidence"}"#
        );
        let config: Value = serde_json::from_str(
            environment
                .lines()
                .find_map(|s| s.strip_prefix("OPENCODE_CONFIG_CONTENT="))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(config["agent"]["chord-review"]["prompt"], "policy words");
        assert_eq!(config["agent"]["chord-review"]["model"], pin.model);
        for policy in ["policy words", "{env:KEY}", "{file:secret}"] {
            let result = review(
                &transport,
                &pin,
                &Request {
                    policy,
                    input: &json!({"command":"evidence"}),
                    schema: &json!({}),
                    deadline: deadline(),
                    cancel: None,
                },
            );
            if policy == "policy words" {
                result.unwrap();
            } else {
                assert!(result.unwrap_err().reason.contains("substitutions"));
            }
        }
        assert_eq!(
            fs::read_to_string(dir.join("scenario.log")).unwrap(),
            "probe\n"
        );
        assert_eq!(response.answer, json!({}));
        assert_eq!(response.usage.unwrap()["totalTokens"], 5);
        assert_eq!(lines.matches("session/prompt").count(), 1);
    }

    #[test]
    fn variant_suffix_is_not_silently_removed() {
        let dir = Scratch::new("review-variant");
        let (mut session, _) =
            Session::start(start(&dir, "drain"), &dir, deadline(), None).unwrap();
        let err = session
            .observe(&json!({"currentModelId":"demo/manual"}), "demo/manual/high")
            .unwrap_err();
        assert!(err.contains("variant suffix"));
    }

    #[test]
    fn selection_must_confirm_the_pin() {
        let (result, lines) =
            run(&SELECT.replace(r#""currentValue":"manual""#, r#""currentValue":"wrong""#));
        assert!(result.unwrap_err().contains("another model"));
        assert!(!lines.contains("session/prompt"));
    }

    #[test]
    fn model_drift_and_tools_invalidate_an_otherwise_valid_answer() {
        for update in [
            json!({"sessionUpdate":"config_option_update","configOptions":[{"id":"model","currentValue":"wrong"}]}),
            json!({"sessionUpdate":"current_model_update","currentModelId":"wrong"}),
            json!({"sessionUpdate":"tool_call","toolCallId":"t"}),
        ] {
            let notice = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s","update":update}});
            let expected = if update["sessionUpdate"] == "tool_call" {
                "tool or unexpected review update"
            } else {
                "another model reported during review"
            };
            assert_eq!(
                run(&format!("{SELECT}\nsay {notice}\n{ANSWER}"))
                    .0
                    .unwrap_err(),
                expected
            );
        }
        for method in [
            "session/request_permission",
            "terminal/create",
            "fs/read_text_file",
        ] {
            let request =
                json!({"jsonrpc":"2.0","method":method,"id":6,"params":{"sessionId":"s"}});
            assert!(run(&format!("{SELECT}\nsay {request}\n{ANSWER}"))
                .0
                .unwrap_err()
                .contains("capability"));
        }
    }

    #[test]
    fn expired_review_reaps_the_agent() {
        let dir = Scratch::new("review-timeout");
        // The grandchild emits the session id and keeps stdout open even
        // after stdin closes. EOF therefore witnesses the whole tree ending.
        let mut command = Command::new("/bin/sh");
        let script=STAND_IN.replace("case \"$step\" in",r#"case "$step" in
    "hold") (printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}'; exec tail -f /dev/null) & ;;"#);
        let (handshake, _) = OPEN.rsplit_once('\n').unwrap();
        fs::write(dir.join("scenario"), format!("{handshake}\nhold\ndrain\n")).unwrap();
        command
            .args(["-c", &script])
            .current_dir(&dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("FAKE_ACP_SCENARIO", dir.join("scenario"));
        let (mut session, _) = Session::start(command, &dir, deadline(), None).unwrap();
        session.deadline = Instant::now() + Duration::from_millis(50);
        let error = session
            .call("session/prompt", json!({}), Some("manual"))
            .unwrap_err();
        assert_eq!(error, gone(Gone::Late));
        assert!(Instant::now() >= session.deadline);
        let output = session.process.take_test_output();
        drop(session);
        assert!(matches!(
            output.recv_timeout(Duration::from_secs(30)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}

#[test]
fn unknown_launch_lists_each_account_without_running_it() {
    use crate::{
        adapter::Registry,
        manifest,
        manifest_harness::ManifestHarness,
        reviewer::{Harnesses, Transport},
        settings::{Account, Accounts},
    };
    let home = tempfile::tempdir().unwrap();
    let m = manifest::parse(manifest::tests::FULL, "kestrel").unwrap();
    let registry = Registry::for_test(vec![std::sync::Arc::new(ManifestHarness::new(
        "kestrel.toml",
        m,
    ))]);
    let mut accounts = Accounts::default();
    accounts.list.insert(
        "second".into(),
        Account {
            directories: crate::account::Dirs::one("kestrel", "~/second"),
            extra: Default::default(),
        },
    );
    let transport = Harnesses {
        managed: |_| false,
        home: home.path(),
        registry: &registry,
        vars: &Default::default(),
        accounts: &accounts,
    };
    let routes = transport.routes();
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].account, None);
    assert_eq!(routes[1].account.as_deref(), Some("second"));
    for route in routes {
        assert_eq!(route.route, "kestrel");
        assert_eq!(route.models, ["kestrel-large"]);
        assert!(route.unavailable.unwrap().contains("bridge"));
    }
}

#[test]
fn supported_releases_and_required_review_mode() {
    for v in ["1.19.6", "1.19.7", "1.20.0", "1.100.0"] {
        assert!(supported(v));
    }
    for v in ["1.19.5", "2.0.0", "1.19", "1.19.6-pre", "1.19.6.1"] {
        assert!(!supported(v));
    }
    for data in [
        json!({}),
        json!({"configOptions":[{"category":"mode","currentValue":"build"}]}),
    ] {
        assert!(check_mode(&data, true).is_err());
    }
    assert!(check_mode(&json!({"modes":{"currentModeId":"chord-review"}}), true).is_ok());
}
