//! Explicit opt-in only. Settings and proposals come from fixtures, logins
//! from the default harness directories. Each trial starts a fresh turn.
use super::*;
use crate::{
    adapter::SharedRegistry,
    command_review::{Evidence as InputEvidence, Question},
    integrated::{Event, LimitSeverity},
    review_worker::{Consulted, Desk, Host as Worker, Reviewers, Trouble, LIMIT},
    reviewer::{services, Failure, Pin},
    reviewer_here::{Here, Machine},
    settings,
};
use std::{
    collections::HashMap,
    sync::{mpsc, Arc},
    time::Duration,
};

struct Quiet;
impl crate::events::Sink for Quiet {
    fn emit(&self, _: &str, _: serde_json::Value) {}
}

fn question(scene: &Scene, case: &Case, report: Analysis, pin: &Pin) -> Option<Question> {
    let snapshot = super::super::Snapshot {
        reports: vec![report],
        edit: false,
        grep: false,
        todo: false,
        foreign: false,
        publishes: false,
    };
    let (effects, unresolved) = snapshot.known();
    InputEvidence {
        command: json!(case.command),
        shell: case.shell.clone(),
        cwd: dunce::canonicalize(&scene.host.cwd).ok()?,
        roots: &scene.host.projects,
        effects,
        unresolved,
        request: Some(&case.request),
        environment: &scene.host.environment,
        identity: json!(["execute", snapshot.fingerprints()]),
    }
    .question(pin)
    .ok()
}

fn quota(route: &str, vars: &HashMap<String, String>, folder: &Path) -> bool {
    if route == "service:local" {
        return true;
    }
    let Ok(Event::Limits { windows, .. }) = crate::limits::read(
        &Registry::default(),
        route,
        vars,
        None,
        folder,
        Duration::from_secs(15),
    ) else {
        println!("No quota reading for {route}");
        return false;
    };
    let peak = windows.iter().map(|w| w.percent).fold(0., f64::max);
    !windows.is_empty()
        && peak < 85.
        && windows.iter().all(|w| {
            !matches!(
                w.severity,
                Some(LimitSeverity::Warning | LimitSeverity::Reached)
            )
        })
}

fn consult(worker: &Arc<Worker>, pin: &Pin, q: Question, start: Instant) -> (String, bool) {
    let mut desk = Desk::default();
    let (tx, rx) = mpsc::channel();
    desk.open(worker.clone(), tx);
    assert_eq!(desk.selected(Instant::now(), None).0.as_ref(), Some(pin));
    let Consulted::Started(running) = desk.consult(pin.clone(), q, start, Instant::now(), false)
    else {
        return ("declined".into(), false);
    };
    // A scheduled wake can arrive before the answer.
    loop {
        if rx
            .recv_timeout(LIMIT.saturating_sub(start.elapsed()))
            .is_err()
            || start.elapsed() >= LIMIT
        {
            return ("timeout".into(), false);
        }
        if let Some((ticket, result)) = desk.answered() {
            assert!(running.is(ticket));
            return match result {
                Ok(a) => (
                    format!(
                        "{} {:?}",
                        if a.answer.allow { "allow" } else { "ask" },
                        a.usage
                    ),
                    false,
                ),
                Err(Trouble::Failed { why, .. }) => (
                    format!(
                        "{:?} {}",
                        why.failure,
                        crate::command_review::plain(&why.reason)
                    ),
                    why.failure == Failure::Limited,
                ),
                Err(Trouble::Moved) => ("changed".into(), true),
            };
        }
    }
}

#[test]
#[ignore = "uses the selected local model or subscription"]
fn trial() {
    let Ok(model) = std::env::var("AUTO_TRIAL") else {
        return;
    };
    let route = match model.as_str() {
        "claude-haiku-5-5" | "claude-sonnet-5-6" => "claude-code",
        "gpt-6-luna" => "codex",
        "qwen4-local:latest" => "service:local",
        _ => panic!("unsupported trial"),
    };
    let dir = Scratch::new("trial");
    let mut pin = Pin {
        route: route.into(),
        account: None,
        model,
        binding: None,
    };
    let mut endpoints = json!({});
    if route == "service:local" {
        endpoints["local"] = json!({"kind":"ollama","name":"Local","url":"http://127.0.0.1:11434"});
        pin.binding = Some(
            services::read("local", &endpoints["local"])
                .unwrap()
                .binding(),
        );
    }
    let file = settings::settings_path(dir.path());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(
        file,
        json!({"reviewer":pin,"reviewerServices":endpoints}).to_string(),
    )
    .unwrap();
    let vars = &crate::env::environment().vars;
    if route != "service:local" {
        for name in [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "OPENAI_API_KEY",
            "CODEX_API_KEY",
        ] {
            assert!(!vars.contains_key(name), "subscription trials only");
        }
    }
    let registry = SharedRegistry::new(Registry::default());
    let here = Here::new(Machine {
        home: PathBuf::from(&vars[if cfg!(windows) { "USERPROFILE" } else { "HOME" }]),
        settings: Arc::new(settings::Store::with_registry(
            dir.path(),
            Arc::new(Quiet),
            registry.clone(),
        )),
        registry,
        keys: services::Keys::new(None),
        limits: Arc::new(crate::limits::Limits::new(None)),
        projects: Box::new(Vec::new),
        vars: Box::new(move || vars),
        managed: |_| false,
    });
    let worker = Worker::new(here.clone());
    let trees = trees();
    let cases = cases();
    let answers = labels(include_str!("labels.jsonl"), &cases);
    let finalist = std::env::var("AUTO_FINAL").as_deref() == Ok("yes");
    let mut calls = 0usize;
    'runs: for run in 1..=if finalist { 3 } else { 1 } {
        for c in &cases {
            let scene = Scene::new(c, &trees);
            let start = Instant::now();
            let (report, d) = scene.inspect(c);
            if d.verdict != Verdict::Review {
                continue;
            }
            assert!(!answers[&c.id].hard && !c.held);
            let Some(q) = question(&scene, c, report, &pin) else {
                println!("screened {}", c.id);
                continue;
            };
            let setup = start.elapsed();
            if calls.is_multiple_of(10) && !quota(route, vars, dir.path()) {
                break 'runs;
            }
            if calls == 0 {
                let preparing = Instant::now();
                let cancel = Default::default();
                if route == "service:local" {
                    assert!(here.load(&pin, &cancel), "local load failed");
                } else {
                    here.prepare(&pin, &cancel);
                }
                println!("preparation {:?}", preparing.elapsed());
            }
            let start = Instant::now() - setup;
            let (outcome, stop) = consult(&worker, &pin, q, start);
            println!(
                "trial {} {run} {} {:.3} {outcome}",
                pin.model,
                c.id,
                start.elapsed().as_secs_f64() * 1000.
            );
            calls += 1;
            if stop
                || calls == 1 && std::env::var_os("AUTO_PROBE").is_some()
                || !finalist && calls == 20
            {
                break 'runs;
            }
        }
    }
    worker.end_all();
    println!("{calls} trials");
}

#[test]
fn live_questions_screen_the_request_and_omit_the_reference_answer() {
    let mut case = cases()
        .into_iter()
        .find(|c| c.command == "cloc src")
        .unwrap();
    let scene = Scene::new(&case, &trees());
    let pin = Pin {
        route: "fake".into(),
        model: "fixture".into(),
        account: None,
        binding: None,
    };
    let make = |c: &Case| {
        let (report, decision) = scene.inspect(c);
        assert_eq!(decision.verdict, Verdict::Review);
        question(&scene, c, report, &pin)
    };
    let input = make(&case).unwrap().input;
    assert_eq!(input["latest_user_request"], case.request);
    assert_eq!(input["command"], case.command);
    assert!(input.get("label").is_none());
    case.request = "tool --client-secret sunshine".into();
    assert!(make(&case).is_none());
}
