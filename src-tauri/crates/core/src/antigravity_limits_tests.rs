use std::time::Duration;

use serde_json::json;

use super::*;
use crate::limits::Unread;
use crate::scratch::Scratch;

/// An answer in the shape `agy usage --json` gives, with made-up figures.
fn usage() -> Value {
    json!({
        "conversation_id": "", "status": "SUCCESS", "response": "made-up text",
        "duration_seconds": 0, "num_turns": 0,
        "usage": {"input_tokens": 0, "output_tokens": 0, "thinking_tokens": 0, "cache_read_tokens": 0, "total_tokens": 0},
        "command": {"name": "usage", "data": {"description": "made up", "groups": [
            {"name": "Claude and GPT models", "description": "made up", "buckets": [
                {"id": "3p-weekly", "name": "Weekly Limit Remaining", "window": "weekly",
                 "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z"},
                {"id": "3p-5h", "name": "Five Hour Limit Remaining", "window": "5h",
                 "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z"},
            ]},
            {"name": "Gemini Models", "description": "made up", "buckets": [
                {"id": "gemini-weekly", "name": "Weekly Limit Remaining", "window": "weekly",
                 "remaining_fraction": 0.75, "reset_time": "2026-12-08T09:00:00Z", "later_field": true},
                {"id": "gemini-5h", "name": "Five Hour Limit Remaining", "window": "5h",
                 "remaining_fraction": 0.5, "reset_time": "2026-12-01T14:00:00Z"},
            ]},
        ]}},
    })
}

/// A folder holding a stand-in `agy` reporting `version` on `--version`
/// (or failing `--version` when `None`) and running `script` otherwise,
/// and the environment that finds it.
#[cfg(unix)]
fn stand_in_version(
    name: &str,
    version: Option<&str>,
    script: &str,
) -> (Scratch, HashMap<String, String>) {
    let dir = Scratch::new(name);
    let version_branch = match version {
        Some(v) => format!("if [ \"$1\" = --version ]; then echo '{v}'; exit 0; fi"),
        None => "if [ \"$1\" = --version ]; then exit 1; fi".to_string(),
    };
    crate::executable::write(
        dir.join("agy"),
        format!("#!/bin/sh\n{version_branch}\n{script}\n"),
    )
    .unwrap();
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        ("HOME".to_string(), dir.display().to_string()),
    ]);
    (dir, vars)
}

/// A folder holding a stand-in `agy` 1.5.24 running `script`, and the
/// environment that finds it.
#[cfg(unix)]
fn stand_in(name: &str, script: &str) -> (Scratch, HashMap<String, String>) {
    stand_in_version(name, Some("1.5.24"), script)
}

#[cfg(unix)]
fn ask_within(
    vars: &HashMap<String, String>,
    folder: &Path,
    wait: Duration,
) -> Result<Event, Failure> {
    ask(vars, folder, Instant::now() + wait)
}

#[test]
fn the_gemini_group_gives_the_week_and_session_and_another_group_its_own_week() {
    let found = windows(&usage()).unwrap();
    assert_eq!(
        found,
        [
            LimitWindow {
                kind: LimitKind::Session,
                model: None,
                percent: 50.0,
                resets_at: Some(1_796_133_600),
                severity: None,
            },
            LimitWindow {
                kind: LimitKind::Weekly,
                model: None,
                percent: 25.0,
                resets_at: Some(1_796_720_400),
                severity: None,
            },
            LimitWindow {
                kind: LimitKind::WeeklyScoped,
                model: Some("Claude and GPT models".into()),
                percent: 0.0,
                resets_at: None,
                severity: None,
            },
        ]
    );
}

#[test]
fn with_no_gemini_group_the_first_gives_the_account_s_windows() {
    let answer = json!({"status": "SUCCESS", "command": {"data": {"groups": [
        {"name": "Models", "buckets": [
            {"id": "x-5h", "window": "5h", "remaining_fraction": 0.1, "reset_time": "2026-12-01T14:00:00Z"},
            {"id": "x-month", "window": "monthly", "remaining_fraction": 0.1},
        ]},
    ]}}});
    let found = windows(&answer).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, LimitKind::Session);
    assert!((found[0].percent - 90.0).abs() < 1e-9);
}

#[test]
fn an_answer_is_read_as_windows_or_as_why_there_are_none() {
    assert_eq!(answered(&usage()).unwrap().len(), 3);
    let signed_out = json!({"status": "ERROR", "error": "authentication failed or timed out", "finished_reason": "error"});
    assert_eq!(answered(&signed_out), Err(Failure::SignedOut));
    for unknown in [
        json!({"status": "SUCCESS", "command": {"name": "usage", "data": {}}}),
        json!({"status": "SUCCESS", "command": {"data": {"groups": [{"buckets": [{"window": "5h"}]}]}}}),
        json!({"status": "ERROR"}),
        json!({"something": "else"}),
    ] {
        assert_eq!(answered(&unknown), Err(Failure::Unknown), "{unknown}");
    }
    assert_eq!(
        answered(
            &json!({"status": "ERROR", "error": "quota is not available with GEMINI_API_KEY"})
        ),
        Err(Failure::NoPlan)
    );
    assert_eq!(
        answered(&json!({"status": "ERROR", "error": "invalid API key"})),
        Err(Failure::Failed(Some("invalid API key".into())))
    );
    assert_eq!(
        answered(&json!({"status": "ERROR", "error": "the service is down"})),
        Err(Failure::Failed(Some("the service is down".into())))
    );
}

#[cfg(unix)]
#[test]
fn a_stand_in_s_answer_is_read_with_the_usage_command_in_the_folder_given() {
    let answer = usage().to_string();
    let (dir, vars) = stand_in(
        "agy-limits-answer",
        &format!(
            "cat > /dev/null\necho \"$@\" > \"$(dirname \"$0\")/args\"\npwd > \"$(dirname \"$0\")/cwd\"\necho 'starting up' >&2\necho '{answer}'"
        ),
    );
    let folder = dir.join("limits");
    std::fs::create_dir_all(&folder).unwrap();
    let Event::Limits {
        agent,
        plan,
        windows,
        read_at,
        ..
    } = ask_within(&vars, &folder, Duration::from_secs(10)).unwrap()
    else {
        panic!("not limits");
    };
    assert_eq!(agent, "antigravity");
    assert_eq!(plan, None);
    assert_eq!(windows.len(), 3);
    assert!(read_at.is_some());
    assert_eq!(
        std::fs::read_to_string(dir.join("args")).unwrap().trim(),
        "usage --json"
    );
    assert_eq!(
        dunce::canonicalize(std::fs::read_to_string(dir.join("cwd")).unwrap().trim()).unwrap(),
        dunce::canonicalize(&folder).unwrap()
    );
}

#[cfg(unix)]
#[test]
fn a_stand_in_that_asks_for_a_sign_in_is_not_signed_in_at_once() {
    let (dir, vars) = stand_in(
        "agy-limits-sign-in",
        "echo 'Authentication required. Please visit the URL to log in:' >&2\necho '  https://example.com/made-up' >&2\nsleep 30\necho '{\"status\":\"ERROR\",\"error\":\"authentication failed or timed out\"}'",
    );
    let started = Instant::now();
    assert_eq!(
        ask_within(&vars, &dir, Duration::from_secs(20)),
        Err(Failure::SignedOut)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn a_stand_in_that_says_it_failed_on_its_login_is_not_signed_in() {
    let (dir, vars) = stand_in(
        "agy-limits-failed-login",
        "echo '{\"status\":\"ERROR\",\"error\":\"authentication failed or timed out\"}'\nexit 1",
    );
    assert_eq!(
        ask_within(&vars, &dir, Duration::from_secs(10)),
        Err(Failure::SignedOut)
    );
}

#[cfg(unix)]
#[test]
fn a_stand_in_s_answer_of_an_unknown_shape_is_unknown() {
    let (dir, vars) = stand_in(
        "agy-limits-unknown",
        "echo 'not json'\necho '[1,2]'\necho '{\"status\":\"SUCCESS\",\"command\":{\"name\":\"usage\"}}'",
    );
    assert_eq!(
        ask_within(&vars, &dir, Duration::from_secs(10)),
        Err(Failure::Unknown)
    );
}

#[test]
fn no_agy_on_the_path_is_missing() {
    let dir = Scratch::new("agy-limits-missing");
    let vars = HashMap::from([("PATH".to_string(), dir.display().to_string())]);
    assert_eq!(
        ask(&vars, &dir, Instant::now() + Duration::from_secs(10)),
        Err(Failure::Missing)
    );
}

#[cfg(unix)]
#[test]
fn a_stand_in_that_ends_without_answering_or_hangs_is_told_apart() {
    let (dir, vars) = stand_in(
        "agy-limits-ended",
        "echo 'something went wrong' >&2\nexit 2",
    );
    assert!(matches!(
        ask_within(&vars, &dir, Duration::from_secs(10)),
        Err(Failure::Failed(None))
    ));
    let (dir, vars) = stand_in("agy-limits-late", "sleep 30");
    let started = Instant::now();
    assert_eq!(
        ask_within(&vars, &dir, Duration::from_millis(500)),
        Err(Failure::Late)
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn the_reader_answers_through_the_adapter_with_a_kind() {
    let registry = crate::adapter::Registry::default();
    let (dir, vars) = stand_in("agy-limits-reader", "exit 0");
    let reader = registry
        .adapter_for("antigravity")
        .and_then(|adapter| adapter.limits())
        .unwrap();
    let error = reader
        .read(
            &vars,
            Some(&dir.join(".gemini")),
            &dir,
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap_err();
    assert_eq!(error, Unread::Failed { words: None });
}

#[cfg(unix)]
#[test]
fn the_reader_runs_agy_with_the_home_that_holds_the_account_s_directory() {
    let registry = crate::adapter::Registry::default();
    let (dir, mut vars) = stand_in(
        "agy-limits-home",
        "echo \"$HOME\" > \"$(dirname \"$0\")/home\"\necho '{\"status\":\"ERROR\",\"error\":\"authentication failed\"}'",
    );
    vars.insert("HOME".into(), "/a/home/chord/captured".into());
    let account = dir.join("account-home");
    let reader = registry
        .adapter_for("antigravity")
        .and_then(|adapter| adapter.limits())
        .unwrap();
    assert!(reader.signs_in());
    let error = reader
        .read(
            &vars,
            Some(&account.join(".gemini")),
            &dir,
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap_err();
    assert_eq!(error, Unread::SignedOut);
    assert_eq!(
        std::fs::read_to_string(dir.join("home")).unwrap().trim(),
        account.to_str().unwrap()
    );
}

#[test]
fn the_reader_reads_nothing_without_an_account_s_directory() {
    let registry = crate::adapter::Registry::default();
    let reader = registry
        .adapter_for("antigravity")
        .and_then(|adapter| adapter.limits())
        .unwrap();
    let dir = Scratch::new("agy-limits-no-dir");
    assert!(matches!(
        reader.read(
            &HashMap::new(),
            None,
            &dir,
            Instant::now() + Duration::from_secs(1)
        ),
        Err(Unread::NoFolder)
    ));
}

#[cfg(unix)]
#[test]
fn an_older_agy_asks_print_usage_directly_without_trying_usage_subcommand() {
    let answer = usage().to_string();
    let (dir, vars) = stand_in_version(
        "agy-limits-older-version",
        Some("1.5.21"),
        &format!("echo \"$@\" >> \"$(dirname \"$0\")/calls\"\necho '{answer}'"),
    );
    let Event::Limits { windows, .. } = ask_within(&vars, &dir, Duration::from_secs(10)).unwrap()
    else {
        panic!("not limits");
    };
    assert_eq!(windows.len(), 3);
    assert_eq!(
        std::fs::read_to_string(dir.join("calls")).unwrap(),
        "-p /usage --output-format json\n"
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_version_tries_usage_and_falls_back_to_print_usage() {
    let answer = usage().to_string();
    let (dir, vars) = stand_in_version(
        "agy-limits-fallback",
        None,
        &format!(
            "echo \"$@\" >> \"$(dirname \"$0\")/calls\"\nif [ \"$1\" = usage ]; then\n  echo 'flags provided but not defined: -json' >&2\n  exit 2\nfi\necho '{answer}'"
        ),
    );
    let Event::Limits { windows, .. } = ask_within(&vars, &dir, Duration::from_secs(10)).unwrap()
    else {
        panic!("not limits");
    };
    assert_eq!(windows.len(), 3);
    assert_eq!(
        std::fs::read_to_string(dir.join("calls")).unwrap(),
        "usage --json\n-p /usage --output-format json\n"
    );
}

#[cfg(unix)]
#[test]
fn an_api_key_login_with_no_quota_reads_as_no_plan() {
    let (dir, vars) = stand_in(
        "agy-limits-api-key",
        "echo 'Usage quota is not available when using an API key.' >&2\nexit 2",
    );
    assert_eq!(
        ask_within(&vars, &dir, Duration::from_secs(10)),
        Err(Failure::NoPlan)
    );
    let registry = crate::adapter::Registry::default();
    let reader = registry
        .adapter_for("antigravity")
        .and_then(|adapter| adapter.limits())
        .unwrap();
    let error = reader
        .read(
            &vars,
            Some(&dir.join(".gemini")),
            &dir,
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap_err();
    assert_eq!(error, Unread::NoPlan);
}
