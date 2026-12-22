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
reply {"jsonrpc":"2.0","id":@ID@,"result":{"sessionId":"s","configOptions":[{"category":"model","type":"select","id":"engine","currentValue":"default","options":[{"value":"live"}]}]}}"#;

    const SELECT: &str = r#"expect session/set_config_option
has "configId":"engine"
has "value":"manual"
reply {"jsonrpc":"2.0","id":@ID@,"result":{"configOptions":[{"category":"model","currentValue":"manual"}]}}
expect session/prompt
has policy words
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
            },
        );
        (result, fs::read_to_string(dir.join("stdin")).unwrap())
    }

    #[test]
    fn discovery_stops_before_prompt() {
        let dir = Scratch::new("review-list");
        let mut list = vec!["first".to_owned()];
        discover(start(&dir, ""), &dir, deadline(), &mut list).unwrap();
        assert_eq!(list, ["first", "live"]);
        assert!(!fs::read_to_string(dir.join("stdin"))
            .unwrap()
            .contains("session/prompt"));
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
        crate::executable::write(&binary, STAND_IN).unwrap();
        let scenario = dir.join("scenario");
        fs::write(&scenario, format!("{OPEN}\n{SELECT}\n{ANSWER}\ndrain\n")).unwrap();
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
            home: &dir,
            registry: &registry,
            vars: &vars,
            accounts: &Default::default(),
        };
        let pin = Pin {
            route: "kestrel".into(),
            account: None,
            model: "manual".into(),
        };
        let response = review(
            &transport,
            &pin,
            &Request {
                policy: "policy words",
                input: &json!({"command":"evidence"}),
                schema: &json!({"type":"object"}),
                deadline: deadline(),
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
        assert_eq!(response.model, "manual");
        assert_eq!(response.answer, json!({}));
        assert_eq!(response.usage.unwrap()["totalTokens"], 5);
        assert_eq!(lines.matches("session/prompt").count(), 1);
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
            assert!(run(&format!("{SELECT}\nsay {notice}\n{ANSWER}")).0.is_err());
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
        let (mut session, _) = Session::start(start(&dir, "drain"), &dir, deadline()).unwrap();
        session.deadline = Instant::now();
        let pid = session.process.review_pid();
        assert_eq!(
            session
                .call("session/prompt", json!({}), Some("manual"))
                .unwrap_err(),
            gone(Gone::Late)
        );
        drop(session);
        // SAFETY: waitpid with WNOHANG only checks this child's status.
        assert_eq!(
            unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) },
            -1
        );
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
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
