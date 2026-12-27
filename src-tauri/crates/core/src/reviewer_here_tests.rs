use super::*;
use crate::{
    acp::stand_in::STAND_IN, adapter::Registry, manifest, manifest_harness::ManifestHarness,
    review_worker::Reviewers, scratch::Scratch,
};
use serde_json::json;
use std::fs;

struct Quiet;
impl crate::events::Sink for Quiet {
    fn emit(&self, _: &str, _: Value) {}
}

const OPEN: &str = r#"expect initialize
reply {"jsonrpc":"2.0","id":@ID@,"result":{"protocolVersion":1,"agentInfo":{"name":"OpenCode","version":"1.20.1"}}}
"#;

/// One review in the session `s`: opened, answered, and left behind.
fn turn(session: &str, text: &str) -> String {
    let text = json!(text).to_string();
    format!(
        r#"expect session/new
reply {{"jsonrpc":"2.0","id":@ID@,"result":{{"sessionId":"{session}","configOptions":[{{"category":"mode","currentValue":"chord-review"}},{{"category":"model","type":"select","id":"model","currentValue":"demo/small","options":[]}}]}}}}
expect session/prompt
has "sessionId":"{session}"
say {{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{session}","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":{text}}}}}}}}}
reply {{"jsonrpc":"2.0","id":@ID@,"result":{{"stopReason":"end_turn","usage":{{"totalTokens":5}}}}}}
say {{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"{session}","update":{{"sessionUpdate":"usage_update"}}}}}}
"#
    )
}

struct Bench {
    dir: Scratch,
    here: Arc<Here>,
    settings: Arc<Store>,
}

#[test]
fn scoped_limits_match_resolved_model_ids() {
    let entries = &crate::claude_harness::CLAUDE_CODE_HARNESS.models;
    assert!(matches_window("Fable", "claude-fable-5", entries));
    assert!(!matches_window("Fable", "claude-opus-5", entries));
}

/// A machine whose OpenCode follows `scenario` each time it is started.
fn bench(name: &str, scenario: &str) -> Bench {
    let dir = Scratch::new(name);
    let debug = r#"#!/bin/sh
case "$*" in
--version) echo 1.20.1; exit 0 ;;
"debug config") printf '%s' "$OPENCODE_CONFIG_CONTENT" | sed 's/^{/{"plugin":[],/'; exit 0 ;;
"debug agent chord-review") printf '{"name":"chord-review","mode":"primary","prompt":%s,"permission":[{"permission":"*","action":"deny","pattern":"*"}],"tools":{"bash":false},"model":{"providerID":"demo","modelID":"small"}}' "$(cat "$FAKE_ACP_SCENARIO.policy")"; exit 0 ;;
acp) echo $$ >> "$FAKE_ACP_SCENARIO.starts" ;;
*) exit 2 ;;
esac
"#;
    crate::executable::write(dir.join("opencode"), format!("{debug}{STAND_IN}")).unwrap();
    let login = dir.join(".local/share/opencode");
    fs::create_dir_all(&login).unwrap();
    fs::write(
        login.join("auth.json"),
        r#"{"demo":{"type":"api","key":"initial"}}"#,
    )
    .unwrap();
    let path = dir.join("scenario");
    fs::write(&path, format!("{OPEN}{scenario}drain\n")).unwrap();
    fs::write(dir.join("scenario.policy"), json!(POLICY).to_string()).unwrap();
    let mut described = manifest::parse(manifest::tests::FULL, "kestrel").unwrap();
    described.binary = "opencode".into();
    described.conversation.as_mut().unwrap().args = vec!["acp".into()];
    let registry = SharedRegistry::new(Registry::for_test(vec![Arc::new(ManifestHarness::new(
        "kestrel.toml",
        described,
    ))]));
    let vars: &'static HashMap<String, String> = Box::leak(Box::new(HashMap::from([
        (
            "PATH".into(),
            format!("{}:/usr/bin:/bin", dir.path().display()),
        ),
        (
            "FAKE_ACP_SCENARIO".into(),
            path.to_string_lossy().into_owned(),
        ),
    ])));
    let settings = Arc::new(Store::with_registry(
        dir.path(),
        Arc::new(Quiet),
        registry.clone(),
    ));
    let here = Here::new(Machine {
        home: dir.path().into(),
        registry,
        settings: settings.clone(),
        keys: Keys::new(None),
        limits: Arc::new(crate::limits::Limits::new(None)),
        projects: Box::new(Vec::new),
        vars: Box::new(move || vars),
        managed: |_| false,
    });
    let bench = Bench {
        dir,
        here,
        settings,
    };
    bench.pin(Some(pin()));
    bench
}

fn pin() -> Pin {
    Pin {
        route: "kestrel".into(),
        account: None,
        model: "demo/small".into(),
        binding: None,
    }
}

impl Bench {
    fn pin(&self, pin: Option<Pin>) {
        self.settings.set(&json!({ "reviewer": pin })).unwrap();
        self.here.refresh();
    }

    fn review(&self) -> Result<Response, AskUser> {
        self.here.review(
            &pin(),
            &Request {
                policy: POLICY,
                input: &json!({ "command": "evidence" }),
                schema: &crate::command_review::schema(),
                deadline: Instant::now() + Duration::from_secs(30),
                cancel: Some(Cancel::default()),
            },
        )
    }

    fn starts(&self) -> usize {
        fs::read_to_string(self.dir.join("scenario.starts"))
            .unwrap_or_default()
            .lines()
            .count()
    }
}

const ALLOW: &str = r#"{"verdict":"allow","reason":"Fine."}"#;

#[test]
fn one_agent_reviews_twice_in_sessions_of_their_own_and_ends_on_request() {
    let bench = bench(
        "warm-twice",
        &(turn("one", ALLOW) + &turn("two", ALLOW) + "expect session/new\n"),
    );
    assert_eq!(bench.here.selected(), Some(pin()));
    for _ in 0..2 {
        let response = bench.review().unwrap();
        assert_eq!(response.model, "demo/small");
        assert_eq!(response.answer["verdict"], "allow");
        assert_eq!(response.usage.unwrap()["totalTokens"], 5);
    }
    assert_eq!(bench.starts(), 1);
    bench.here.end_all();
    assert!(!bench.here.pool.holds_any());
}

#[test]
fn a_reviewer_no_longer_chosen_is_sent_nothing() {
    let bench = bench("warm-unchosen", &turn("one", ALLOW));
    assert!(bench.here.standing(&pin()).is_ok());
    bench.settings.set(&json!({ "reviewer": null })).unwrap();
    // It counts as soon as it is written, before anyone reads it again.
    let choice = bench.here.choice();
    assert!(bench.review().is_err());
    assert_eq!(bench.starts(), 0);
    bench.settings.set(&json!({ "reviewer": pin() })).unwrap();
    assert!(bench.here.choice() > choice);
    bench.here.refresh();
    let choice = bench.here.choice();
    bench.settings.set(&json!({ "notesOn": false })).unwrap();
    bench.here.refresh();
    assert_eq!(bench.here.choice(), choice);
}

#[test]
fn another_pin_or_login_ends_the_agent() {
    let bench = bench("warm-changed", &turn("one", ALLOW));
    bench.here.prepare(&pin(), &Cancel::default());
    assert!(bench.review().is_ok());
    let login = bench.dir.join(".local/share/opencode");
    fs::create_dir_all(&login).unwrap();
    fs::write(
        login.join("auth.json"),
        r#"{"demo":{"type":"api","key":"changed"}}"#,
    )
    .unwrap();
    // The next review runs on the login that holds now.
    assert!(bench.review().is_ok());
    assert_eq!(bench.starts(), 2);
    bench.here.refresh();
    assert!(bench.here.pool.holds_any());
    bench.pin(None);
    bench.here.refresh();
    assert!(!bench.here.pool.holds_any());
}

#[test]
fn an_agent_that_dies_fails_the_review_and_is_started_again() {
    let bench = bench("warm-dies", &turn("one", ALLOW));
    let scenario = bench.dir.join("scenario");
    let good = fs::read_to_string(&scenario).unwrap();
    fs::write(
        &scenario,
        good.replace("expect session/prompt\n", "expect session/prompt\ndie\n"),
    )
    .unwrap();
    bench.here.prepare(&pin(), &Cancel::default());
    // The agent reads its scenario as it goes, so it has to be at the prompt
    // before the next one's is put in place.
    let failed = bench.review();
    assert!(failed.is_err(), "{failed:?}");
    bench.here.end_all();
    bench.here.open();
    fs::write(&scenario, good).unwrap();
    assert!(bench.review().is_ok());
}

#[test]
fn what_a_reviewer_runs_as_changes_with_its_login_its_pin_and_its_service() {
    let bench = bench("warm-standing", "");
    let first = bench.here.standing(&pin()).unwrap();
    assert_eq!(bench.here.standing(&pin()), Ok(first.clone()));
    let login = bench.dir.join(".local/share/opencode");
    fs::create_dir_all(&login).unwrap();
    fs::write(
        login.join("auth.json"),
        r#"{"demo":{"type":"api","key":"changed"}}"#,
    )
    .unwrap();
    assert_ne!(bench.here.standing(&pin()).unwrap(), first);

    let program = bench.dir.join("bridge");
    fs::write(&program, "one").unwrap();
    let service = |args: &[&str]| json!({ "b": { "kind": "bridge", "name": "Mine", "program": program, "args": args } });
    let list = bench
        .settings
        .set(&json!({ "reviewerServices": service(&[]) }))
        .unwrap()
        .reviewer_services;
    let bridged = Pin {
        route: "service:b".into(),
        account: None,
        model: "small".into(),
        binding: Some(list["b"].binding()),
    };
    // Whoever is not the reviewer chosen has no standing at all.
    assert!(bench.here.standing(&bridged).is_err());
    bench.pin(Some(bridged.clone()));
    let first = bench.here.standing(&bridged).unwrap();
    fs::write(&program, "another").unwrap();
    assert_ne!(bench.here.standing(&bridged).unwrap(), first);
    bench
        .settings
        .set(&json!({ "reviewerServices": service(&["more"]) }))
        .unwrap();
    let changed = bench.here.standing(&bridged).unwrap_err();
    assert_eq!(changed.failure, crate::reviewer::Failure::Changed);
    assert!(bench.here.refresh());
    assert!(!bench.here.refresh());
}

#[test]
fn automatic_consent_on_an_added_route_tracks_the_login_across_models() {
    let bench = bench("review-login", "");
    let identity = |pin: &Pin| {
        bench
            .here
            .machine
            .identity(&bench.here.machine.settings(), pin)
            .unwrap()
    };
    let first = identity(&pin());
    let mut other = pin();
    other.model = "demo/large".into();
    assert_eq!(identity(&other), first);
    let login = bench.dir.join(".local/share/opencode");
    fs::create_dir_all(&login).unwrap();
    fs::write(
        login.join("auth.json"),
        r#"{"demo":{"type":"api","key":"replacement"}}"#,
    )
    .unwrap();
    assert_ne!(identity(&other), first);
}

#[test]
fn signing_in_as_another_removes_consent_even_without_a_recommendation() {
    let bench = bench("review-other-login", "");
    let group = pin();
    let grant = Grant {
        route: group.route.clone(),
        account: None,
        identity: bench
            .here
            .machine
            .identity(&bench.here.machine.settings(), &group)
            .unwrap(),
    };
    bench
        .settings
        .set(&json!({"reviewerHosted":[grant]}))
        .unwrap();
    bench.here.signed_in(&group.route);
    assert_eq!(bench.here.machine.settings().reviewer_hosted.len(), 1);
    let login = bench.dir.join(".local/share/opencode");
    fs::create_dir_all(&login).unwrap();
    fs::write(
        login.join("auth.json"),
        r#"{"demo":{"type":"api","key":"other"}}"#,
    )
    .unwrap();
    bench.here.signed_in(&group.route);
    assert!(bench.here.machine.settings().reviewer_hosted.is_empty());
}

#[test]
fn prompt_discovery_is_shared_cancellable_and_silent_while_pending() {
    let bench = bench("review-catalogue", "");
    let here = &bench.here;
    bench
        .settings
        .set(&json!({"reviewer":null,"reviewerAutomatic":true}))
        .unwrap();
    here.refresh();
    assert!(here.automatic().unwrap().pending);
    let cancel = Cancel::default();
    let first = here.discover(true, &cancel).unwrap();
    assert!(first.groups.is_empty());
    assert!(Arc::ptr_eq(&first, &here.discover(true, &cancel).unwrap()));
    bench
        .settings
        .set(&json!({"reviewerHosted":[{"route":"fixture","identity":"fixture","account":null}]}))
        .unwrap();
    let host = crate::review_worker::Host::new(here.clone());
    let mut desk = crate::review_worker::Desk::default();
    desk.open(host.clone(), std::sync::mpsc::channel().0);
    let context = crate::reviewer::automatic::Context::default();
    host.outage(&context, Some(&pin()), false);
    here.refresh();
    assert!(here.automatic().unwrap().pending);
    assert_eq!(desk.selected(Instant::now(), None), (None, false));
    assert!(!Arc::ptr_eq(&first, &here.discover(true, &cancel).unwrap()));
    assert_eq!(desk.selected(Instant::now(), None), (None, true));
    host.outage(&context, Some(&pin()), false);
    bench.settings.set(&json!({"reviewerHosted":[]})).unwrap();
    host.refresh();
    here.discover(true, &cancel).unwrap();
    assert_eq!(desk.selected(Instant::now(), None), (None, false));
    cancel.store(true, Ordering::SeqCst);
    assert!(here.discover(false, &cancel).is_err());
    assert_eq!(bench.starts(), 0);
}

#[test]
fn a_missing_program_or_an_update_keeps_consent() {
    let bench = bench("review-login-inactive", "");
    let group = pin();
    let identity = || {
        bench
            .here
            .machine
            .identity(&bench.here.machine.settings(), &group)
            .unwrap()
    };
    let grant = Grant {
        route: group.route.clone(),
        account: None,
        identity: identity(),
    };
    bench
        .settings
        .set(&json!({"reviewerHosted":[grant]}))
        .unwrap();
    let path = bench.dir.join("opencode");
    let program = fs::read(&path).unwrap();
    fs::rename(&path, bench.dir.join("offline")).unwrap();
    bench.here.signed_in(&group.route);
    assert_eq!(bench.here.machine.settings().reviewer_hosted.len(), 1);
    crate::executable::write(
        &path,
        format!("{}\n# update\n", String::from_utf8(program).unwrap()),
    )
    .unwrap();
    assert_eq!(identity(), grant.identity);
    fs::remove_file(bench.dir.join(".local/share/opencode/auth.json")).unwrap();
    bench.here.signed_in(&group.route);
    assert_eq!(bench.here.machine.settings().reviewer_hosted.len(), 1);
    assert!(bench
        .here
        .machine
        .identity(&bench.here.machine.settings(), &group)
        .is_none());
}

#[test]
fn automatic_choice_counts_every_grant_edit_and_checks_the_actual_reviewer() {
    let bench = bench("review-automatic-binding", &turn("one", ALLOW));
    let here = &bench.here;
    let mut c = crate::reviewer::automatic::tests::candidate("kestrel", None, false, 0);
    c.pin = pin();
    c.identity = here
        .machine
        .identity(&here.machine.settings(), &pin())
        .unwrap();
    let grant = json!({"route":c.pin.route,"account":null,"identity":c.identity});
    let other = json!({"route":"other","account":null,"identity":"demo"});
    bench.pin(None);
    let change = |patch: Value| {
        let before = bench.settings.reviewer_choices();
        bench.settings.set(&patch).unwrap();
        assert!(bench.settings.reviewer_choices() > before);
    };
    change(json!({"reviewer":null,"reviewerAutomatic":true}));
    change(json!({"reviewerHosted":[other,grant]}));
    change(json!({"reviewerHosted":[grant,other]}));
    here.refresh();
    *open(&here.catalogue) = Arc::new(Catalogue {
        candidates: vec![c],
        ..Default::default()
    });
    assert_eq!(bench.review().unwrap().answer["verdict"], "allow");
    let choice = here.choice();
    let original = here.automatic().unwrap();
    here.discover(true, &Cancel::default()).unwrap();
    assert!(here.choice() > choice);
    assert!(bench.review().is_err());
    *open(&here.catalogue) = original.clone();
    // The listener has not yet refreshed the catalogue. Both grants
    // are still present but the old order no longer authorizes dispatch.
    change(json!({"reviewerHosted":[other,grant]}));
    assert!(bench.review().is_err());
    *open(&here.catalogue) = original;
    change(json!({"reviewerHosted":[other]}));
    assert!(bench.review().is_err());
    assert_eq!(bench.starts(), 1);
    here.end_all();
}

#[test]
fn claude_waits_for_one_question_per_process_and_discards_a_changed_login() {
    let dir = Scratch::new("waiting-claude");
    crate::executable::write(dir.join("claude"), r#"#!/bin/sh
set -eu
[ "$CLAUDE_CODE_SAFE_MODE" = 1 ]
[ "$3" = "small" ]
read -r control
case "$control" in *initialize*) ;; *) exit 1 ;; esac
echo '{"type":"control_response","response":{"request_id":"ready","subtype":"success"}}'
read -r question
case "$question" in
  *first*second*|*second*first*) exit 1 ;;
  *first*) reason=first ;;
  *second*) reason=second ;;
  *) exit 1 ;;
esac
[ -z "$(cat)" ]
printf '{"type":"result","subtype":"success","structured_output":{"verdict":"ask","reason":"%s"},"modelUsage":{"small":{}}}\n' "$reason"
"#).unwrap();
    let vars: &'static HashMap<String, String> = Box::leak(Box::new(HashMap::from([
        (
            "PATH".into(),
            format!("{}:/usr/bin:/bin", dir.path().display()),
        ),
        ("CLAUDE_CODE_OAUTH_TOKEN".into(), "fixture".into()),
    ])));
    let registry = SharedRegistry::new(Registry::default());
    let settings = Arc::new(Store::with_registry(
        dir.path(),
        Arc::new(Quiet),
        registry.clone(),
    ));
    let pin = Pin {
        route: "claude-code".into(),
        model: "small".into(),
        account: None,
        binding: None,
    };
    settings.set(&json!({"reviewer":pin})).unwrap();
    let here = Here::new(Machine {
        home: dir.path().into(),
        registry,
        settings,
        keys: Keys::new(None),
        limits: Arc::new(crate::limits::Limits::new(None)),
        projects: Box::new(Vec::new),
        vars: Box::new(move || vars),
        managed: |_| false,
    });
    assert!(!here.pool.holds_any());
    here.prepare(&pin, &Cancel::default());
    for name in ["first", "second"] {
        here.pool.wait_ready(&pin);
        let response = here
            .review(
                &pin,
                &Request {
                    policy: POLICY,
                    input: &json!({"command":name}),
                    schema: &crate::command_review::schema(),
                    deadline: Instant::now() + Duration::from_secs(30),
                    cancel: None,
                },
            )
            .unwrap();
        assert_eq!(response.answer["reason"], name);
    }
    here.pool.wait_ready(&pin);
    fs::write(
        dir.join(".claude.json"),
        r#"{"oauthAccount":{"accountUuid":"other"}}"#,
    )
    .unwrap();
    here.refresh();
    assert!(!here.pool.holds_any());
}
