use super::*;

fn entry(route: &'static str, model: &'static str, ms: u32, cost: u32) -> Recommendation {
    Recommendation {
        route,
        model,
        digest: None,
        policy: VERSION,
        rules: PROFILE_VERSION,
        p95_ms: ms,
        micro_usd: cost,
    }
}

pub(crate) fn candidate(
    route: &'static str,
    account: Option<&str>,
    local: bool,
    order: usize,
) -> Candidate {
    Candidate {
        pin: Pin {
            route: route.into(),
            account: account.map(String::from),
            model: "tiny".into(),
            binding: None,
        },
        local,
        order: Some(order),
        score: entry(route, "tiny", 10, 2),
        identity: "login".into(),
        limited: false,
    }
}

#[test]
fn badges_require_the_exact_route_model_and_current_evaluation() {
    let mut row = entry("a", "tiny", 10, 2);
    assert!(badge(&[row], "a", "tiny").is_some());
    assert!(badge(&[row], "b", "tiny").is_none());
    assert!(badge(&[row], "a", "tiny-2").is_none());
    row.policy += 1;
    assert!(badge(&[row], "a", "tiny").is_none());
    row.policy = VERSION;
    row.rules += 1;
    assert!(badge(&[row], "a", "tiny").is_none());
    assert_eq!(
        Catalogue::default()
            .pick(&Context::default(), |_| None)
            .reason,
        "No model is recommended yet."
    );
}

#[test]
fn locality_session_and_consent_order_precede_measurements() {
    let context = Context {
        route: "own".into(),
        account: Some("Work".into()),
    };
    let mut work = candidate("other", Some("Work"), false, 1);
    work.order = None;
    let mut catalogue = Catalogue {
        candidates: vec![candidate("a", Some("First"), false, 0), work],
        ..Default::default()
    };
    let take = |c: &Catalogue| c.pick(&context, |_| None).pin.unwrap().route;
    assert_eq!(take(&catalogue), "a");
    catalogue.candidates[1].order = Some(1);
    assert_eq!(take(&catalogue), "other");
    catalogue.candidates.push(candidate("b", None, true, 0));
    assert_eq!(take(&catalogue), "b");
    catalogue.candidates.push(candidate("own", None, true, 0));
    catalogue.candidates[3].score.p95_ms = 500;
    assert_eq!(take(&catalogue), "own");
    catalogue.candidates[3].pin.route = "c".into();
    assert_eq!(take(&catalogue), "b");
    catalogue.candidates[3].score.p95_ms = 10;
    catalogue.candidates[3].score.micro_usd = 1;
    assert_eq!(take(&catalogue), "c");
    catalogue.candidates[3].score.micro_usd = 2;
    assert_eq!(take(&catalogue), "b");
}

#[test]
fn a_pause_can_move_the_next_command_but_a_limit_cannot_spend_another_subscription() {
    let mut c = Catalogue {
        candidates: vec![
            candidate("a", None, false, 0),
            candidate("b", None, false, 1),
        ],
        ..Default::default()
    };
    let context = Context::default();
    let pick = |failure| {
        c.pick(&context, |p| (p.route == "a").then_some(failure))
            .pin
    };
    assert_eq!(pick(Failure::Offline).unwrap().route, "b");
    assert_eq!(pick(Failure::Limited), None);
    c.candidates[0].limited = true;
    assert_eq!(c.pick(&context, |_| None).pin, None);
}

#[test]
fn an_outage_is_shared_and_recovery_rearms_it() {
    let mut outages = Outages::default();
    let context = Context::default();
    let pin = candidate("a", None, false, 0).pin;
    let mut check = |p: Option<&Pin>, announce| outages.observe(&context, p, announce);
    assert!(!check(None, true).1);
    for _ in 0..2 {
        assert!(!check(Some(&pin), true).1);
        assert!(check(None, false).0.is_some());
        assert!(check(None, true).1);
        assert!(!check(None, true).1);
    }
}

#[test]
fn only_the_matching_login_can_use_a_grant_and_removal_forgets_it() {
    use serde_json::json;
    let grant = json!({"route":"codex","account":"Work","identity":"first"});
    let route = || Route {
        route: "codex".into(),
        account: Some("Work".into()),
        name: "Demo".into(),
        models: vec!["tiny".into(), "other".into()],
        local: false,
        ollama: None,
        local_models: Vec::new(),
        binding: None,
        unavailable: None,
        failure: None,
    };
    for (identity, enabled) in [("first", true), ("second", false)] {
        let mut c = Catalogue::default();
        c.add(
            route(),
            Some(identity.into()),
            std::slice::from_ref(&grant),
            vec![],
            &[entry("codex", "tiny", 10, 2)],
        );
        assert_eq!(c.groups[0].recommended, ["tiny"]);
        assert_eq!(c.pick(&Context::default(), |_| None).pin.is_some(), enabled);
    }
    let old = crate::settings::test_parse(
        &json!({
            "reviewer":{"route":"codex","account":"Work","model":"tiny"},
            "accounts":{"list":{"Work":{"directories":{"codex":"~/demo"}}}}
        })
        .to_string(),
    )
    .unwrap();
    assert!(matches!(Choice::of(&old), Choice::Pinned { .. }));
    let auto = crate::settings::test_apply(
        &old,
        &json!({"reviewer":null,"reviewerAutomatic":true,"reviewerHosted":[grant,{"future":true}]}),
    )
    .unwrap();
    assert!(serde_json::to_value(&auto)
        .unwrap()
        .get("reviewer")
        .is_none());
    let removed = crate::settings::test_apply(&auto, &json!({"accounts":{"list":{}}})).unwrap();
    assert_eq!(removed.reviewer_hosted, [json!({"future":true})]);
}

#[test]
fn the_sessions_account_can_name_a_login_only_on_the_reviewers_route() {
    use crate::{
        account::Dirs,
        settings::{Account, Accounts},
    };
    let mut accounts = Accounts::default();
    let dirs = Dirs::one("codex", "~/work");
    accounts.list.insert(
        "Work".into(),
        Account {
            directories: dirs.clone(),
            ..Default::default()
        },
    );
    assert_eq!(
        session_account(&accounts, "added", Some(&dirs), None).as_deref(),
        Some("Work")
    );
    assert_eq!(session_account(&accounts, "added", None, None), None);
    assert_eq!(
        session_account(&accounts, "codex", Some(&dirs), Some("~/other")),
        None
    );
}

#[test]
fn the_worker_shares_pauses_and_only_rearms_after_a_successful_trial() {
    use crate::{
        review_worker::{Desk, Host, Reviewers},
        reviewer::{AskUser, Request, Response},
    };
    use std::{
        sync::{mpsc, Arc},
        time::{Duration, Instant},
    };
    struct List(Arc<Catalogue>);
    impl Reviewers for List {
        fn automatic(&self) -> Option<Arc<Catalogue>> {
            Some(self.0.clone())
        }
        fn selected(&self) -> Option<Pin> {
            unreachable!()
        }
        fn standing(&self, _: &Pin) -> Result<String, AskUser> {
            Err(AskUser::new(Failure::Limited, "quota"))
        }
        fn review(&self, _: &Pin, _: &Request) -> Result<Response, AskUser> {
            unreachable!()
        }
    }
    let one = candidate("first", None, false, 0);
    let pin = one.pin.clone();
    let host = Host::new(Arc::new(List(Arc::new(Catalogue {
        candidates: vec![one, candidate("second", None, false, 1)],
        ..Default::default()
    }))));
    let session = || {
        let mut desk = Desk::default();
        desk.open(host.clone(), mpsc::channel().0);
        desk
    };
    let (mut a, mut b) = (session(), session());
    let now = Instant::now();
    let limited = || AskUser::new(Failure::Limited, "quota");
    assert_eq!(a.selected(now, None).0, Some(pin.clone()));
    assert!(a.fails(&pin, limited(), None, now));
    assert_eq!(b.selected(now, Some(&pin)).0, Some(pin.clone()));
    assert_eq!(a.selected(now, None), (None, true));
    assert_eq!(b.selected(now, None), (None, false));
    let trial = now + Duration::from_secs(31);
    assert_eq!(b.selected(trial, None).0, Some(pin.clone()));
    let question = crate::command_review::Question {
        input: Value::Null,
        key: [1; 32],
    };
    let started = b.consult(pin.clone(), question, trial, trial, false);
    assert!(matches!(
        started,
        crate::review_worker::Consulted::Started(_)
    ));
    assert_eq!(a.selected(trial, None), (None, false));
    assert_eq!(b.selected(trial, Some(&pin)).0, Some(pin.clone()));
    b.fails(&pin, limited(), None, trial);
    assert_eq!(b.selected(trial, None), (None, false));
    let later = trial + Duration::from_secs(61);
    a.succeeds(&pin);
    b.fails(&pin, limited(), None, later);
    assert_eq!(b.selected(later, None), (None, true));
    b.succeeds(&pin);
    a.fails(&pin, AskUser::timed_out(), None, later);
    assert!(b.selected(later, None).0.is_none());
    assert_eq!(
        b.selected(later + Duration::from_secs(31), None).0,
        Some(pin)
    );
}

#[test]
fn a_builtin_grant_survives_token_renewal_but_never_a_different_login() {
    let home = crate::scratch::Scratch::new("automatic-identity");
    let dir = home.join(".codex");
    std::fs::create_dir_all(&dir).unwrap();
    let routes = crate::reviewer::Harnesses {
        home: home.path(),
        registry: &crate::adapter::Registry::default(),
        vars: &HashMap::new(),
        accounts: &Default::default(),
        managed: |_| false,
    };
    let pin = candidate("codex", None, false, 0).pin;
    let read = |account: Option<&str>, token: &str| {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let claims = serde_json::json!({"https://api.openai.com/auth":{"chatgpt_user_id":if token=="member"{"b"}else{"a"}}});
        let jwt = format!("e30.{}.fixture", URL_SAFE_NO_PAD.encode(claims.to_string()));
        let login = serde_json::json!({"tokens":{"id_token":jwt,"account_id":account,"access_token":token}});
        std::fs::write(dir.join("auth.json"), login.to_string()).unwrap();
        routes.identity(&pin)
    };
    assert!(read(None, "unknown").is_none());
    let first = read(Some("one"), "first").unwrap();
    assert_eq!(read(Some("one"), "renewed"), Some(first.clone()));
    assert_ne!(read(Some("one"), "member"), Some(first.clone()));
    assert_ne!(read(Some("two"), "second"), Some(first));
}

#[test]
fn older_pin_and_clear_and_unreadable_pins_choose_rules() {
    for file in [
        r#"{"reviewerAutomatic":true}"#,
        r#"{"reviewerAutomatic":true,"reviewer":{"bad":1}}"#,
    ] {
        assert!(matches!(
            Choice::of(&crate::settings::test_parse(file).unwrap()),
            Choice::Rules
        ));
    }
}

#[test]
fn unknown_hosted_failures_stop_the_search() {
    let c = Catalogue {
        candidates: vec![
            candidate("a", None, false, 0),
            candidate("b", None, false, 1),
        ],
        ..Default::default()
    };
    assert!(c
        .pick(&Context::default(), |p| (p.route == "a")
            .then_some(Failure::Unavailable))
        .pin
        .is_none());
}

fn service_route() -> Route {
    Route {
        route: "service:123".into(),
        account: None,
        name: "Demo".into(),
        models: vec!["tiny".into()],
        local: true,
        local_models: vec!["tiny".into()],
        binding: Some("binding".into()),
        unavailable: None,
        failure: None,
        ollama: None,
    }
}

#[test]
fn ollama_badges_follow_the_digest_not_the_endpoint_name() {
    let mut row = entry("ollama", "tiny", 1, 1);
    row.digest = Some("evaluated");
    for (id, digest, expected) in [
        ("service:123", "evaluated", true),
        ("service:ollama", "replacement", false),
    ] {
        let mut route = service_route();
        route.route = id.into();
        route.ollama = Some(HashMap::from([("tiny".into(), digest.into())]));
        let mut c = Catalogue::default();
        c.add(
            route,
            Some("demo".into()),
            &[],
            vec![],
            &[row, entry("service:ollama", "tiny", 1, 1)],
        );
        assert_eq!(
            c.pick(&Context::default(), |_| None).pin.is_some(),
            expected
        );
    }
}

#[test]
fn a_rate_limited_listing_blocks_other_subscriptions_even_without_models() {
    let mut route = service_route();
    route.models.clear();
    route.route = "first".into();
    route.local = false;
    route.local_models.clear();
    route.failure = Some(Failure::Limited);
    let mut c = Catalogue::default();
    c.add(
        route,
        Some("demo".into()),
        &[serde_json::json!({"route":"first","account":null,"identity":"demo"})],
        vec![],
        &[entry("first", "tiny", 1, 1)],
    );
    c.candidates.push(candidate("second", None, false, 1));
    let limited = c.pick(&Context::default(), |_| None);
    assert!(limited.pin.is_none());
    c.groups[0].route.failure = Some(Failure::Unavailable);
    let unknown = c.pick(&Context::default(), |_| None);
    assert!(unknown.pin.is_none());
    assert_ne!(unknown.reason, limited.reason);
}

#[test]
fn claude_consent_changes_with_the_provider_environment() {
    let home = crate::scratch::Scratch::new("automatic-environment");
    let identity = |name: &str| {
        let vars = HashMap::from([
            ("ANTHROPIC_API_KEY".into(), "fixture".into()),
            (name.to_string(), "changed".into()),
        ]);
        crate::reviewer::Harnesses {
            home: home.path(),
            registry: &crate::adapter::Registry::default(),
            vars: &vars,
            accounts: &Default::default(),
            managed: |_| false,
        }
        .identity(&candidate("claude-code", None, false, 0).pin)
        .unwrap()
    };
    for key in [
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_CUSTOM_HEADERS",
        "AWS_PROFILE",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "VERTEX_REGION",
    ] {
        assert_ne!(identity("PATH"), identity(key));
    }
}

#[test]
fn consent_boundary_codex_ignores_trust_but_follows_the_inherited_destination() {
    let home = crate::scratch::Scratch::new("review-codex-trust");
    let dir = home.join(".codex");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("auth.json"), r#"{"OPENAI_API_KEY":"fixture"}"#).unwrap();
    let identity = |url: &str| {
        crate::reviewer::Harnesses {
            home: home.path(),
            registry: &crate::adapter::Registry::default(),
            vars: &HashMap::from([("OPENAI_BASE_URL".into(), url.into())]),
            accounts: &Default::default(),
            managed: |_| false,
        }
        .identity(&candidate("codex", None, false, 0).pin)
        .unwrap()
    };
    let first = identity("https://one.invalid");
    std::fs::write(
        dir.join("config.toml"),
        "[projects.'worktree']\ntrust_level = 'trusted'\n",
    )
    .unwrap();
    assert_eq!(identity("https://one.invalid"), first);
    assert_ne!(identity("https://two.invalid"), first);
}

#[test]
fn consent_boundary_claude_ignores_session_and_ui_but_checks_provider_settings() {
    use serde_json::json;
    let home = crate::scratch::Scratch::new("review-claude-settings");
    let dir = home.join(".claude");
    std::fs::create_dir_all(&dir).unwrap();
    let identity = |session: &str, settings: Value| {
        std::fs::write(dir.join("settings.json"), settings.to_string()).unwrap();
        crate::reviewer::Harnesses {
            home: home.path(),
            registry: &crate::adapter::Registry::default(),
            vars: &HashMap::from([
                ("ANTHROPIC_API_KEY".into(), "demo".into()),
                ("CLAUDE_CODE_SESSION_ID".into(), session.into()),
            ]),
            accounts: &Default::default(),
            managed: |_| false,
        }
        .identity(&candidate("claude-code", None, false, 0).pin)
        .unwrap()
    };
    let first = identity("one", json!({}));
    assert_eq!(identity("two", json!({})), first);
    assert_eq!(
        identity(
            "one",
            json!({"theme":"dark","env":{"EDITOR":"vi","CLAUDE_CODE_SESSION_ID":"new"}})
        ),
        first
    );
    for change in [
        json!({"env":{"ANTHROPIC_BASE_URL":"https://other.invalid"}}),
        json!({"apiKeyHelper":"fixture"}),
        json!({"awsAuthRefresh":"fixture"}),
    ] {
        assert_ne!(identity("one", change), first);
    }
}

#[test]
fn consent_boundary_unrecommended_groups_cannot_block_a_recommended_account() {
    let mut list = Catalogue::default();
    let mut group = service_route();
    group.route = "unscored".into();
    group.failure = Some(Failure::Unavailable);
    list.add(
        group,
        Some("demo".into()),
        &[serde_json::json!({"route":"unscored","account":null,"identity":"demo"})],
        vec![],
        &[entry("second", "tiny", 1, 1)],
    );
    let second = candidate("second", None, false, 1);
    let pin = second.pin.clone();
    list.candidates.push(second);
    assert_eq!(list.pick(&Context::default(), |_| None).pin, Some(pin));
}

#[test]
fn consent_boundary_only_local_timeouts_allow_another_route() {
    for local in [true, false] {
        let list = Catalogue {
            candidates: vec![
                candidate("one", None, local, 0),
                candidate("two", None, false, 1),
            ],
            ..Default::default()
        };
        let pick = list.pick(&Context::default(), |pin| {
            (pin.route == "one").then_some(Failure::TimedOut)
        });
        assert_eq!(pick.pin.is_some(), local);
    }
}
