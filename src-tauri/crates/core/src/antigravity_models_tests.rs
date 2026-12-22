use std::time::Duration;

use super::*;
use crate::scratch::Scratch;

/// Lines in the shape `agy models` 1.5.20 prints, with made-up models.
fn printed() -> Vec<String> {
    [
        "model-a-high\tModel A (High)",
        "model-a-xhigh\tModel A (XHigh)",
        "model-a-low\tModel A (Low)",
        "model-b-medium\tModel B (Medium)",
        "planner\tPlanner (Carbon)",
        "planner-neon\tPlanner (Neon)",
        "model-c-high\tModel C",
        "model-a-medium\tModel A (Medium)",
        "Fetching available models...",
        "",
        "not a slug\tName",
        "12:00:01\tINFO started",
        "Warning\tsomething",
        "model-d\t",
        "model-e\tModel E\textra",
    ]
    .map(str::to_string)
    .to_vec()
}

#[test]
fn reviewer_offers_keep_exact_effort_suffixes() {
    let lines = printed();
    let ids: Vec<_> = offers(&lines).map(|(id, _)| id).collect();
    assert_eq!(
        ids,
        [
            "model-a-high",
            "model-a-xhigh",
            "model-a-low",
            "model-b-medium",
            "planner",
            "planner-neon",
            "model-c-high",
            "model-a-medium"
        ]
    );
}

#[test]
fn a_family_s_efforts_are_one_model_and_others_stand_alone() {
    let models = listed(&printed());
    let told: Vec<(&str, Option<&str>, Vec<&str>)> = models
        .iter()
        .map(|model| {
            (
                model.value.as_str(),
                model.name.as_deref(),
                model.efforts.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (
                "model-a",
                Some("Model A"),
                vec!["low", "medium", "high", "xhigh"]
            ),
            ("model-b", Some("Model B"), vec!["medium"]),
            ("planner", Some("Planner (Carbon)"), vec![]),
            ("planner-neon", Some("Planner (Neon)"), vec![]),
            ("model-c-high", Some("Model C"), vec![]),
        ]
    );
}

#[test]
fn nothing_listed_is_no_model() {
    assert!(listed(&[]).is_empty());
    assert!(listed(&["Error: made up".to_string()]).is_empty());
}

#[test]
fn no_agy_on_the_path_says_so() {
    let dir = Scratch::new("agy-models-missing");
    let vars = HashMap::from([("PATH".to_string(), dir.display().to_string())]);
    assert_eq!(
        read(&vars, None, &dir, Instant::now() + Duration::from_secs(10)),
        Err("Antigravity CLI is not on the PATH".to_string())
    );
}

/// A folder holding a stand-in `agy` running `script`, and the
/// environment that finds it.
#[cfg(unix)]
fn stand_in(name: &str, script: &str) -> (Scratch, HashMap<String, String>) {
    let dir = Scratch::new(name);
    crate::executable::write(dir.join("agy"), format!("#!/bin/sh\n{script}\n")).unwrap();
    let vars = HashMap::from([
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", dir.display()),
        ),
        ("HOME".to_string(), dir.display().to_string()),
    ]);
    (dir, vars)
}

#[cfg(unix)]
#[test]
fn a_stand_in_s_list_is_read_with_the_models_command_in_the_folder_given() {
    let (dir, vars) = stand_in(
        "agy-models-answer",
        "echo \"$@\" > \"$(dirname \"$0\")/args\"\npwd > \"$(dirname \"$0\")/cwd\"\necho 'Fetching available models...' >&2\nprintf 'model-a-low\\tModel A (Low)\\nmodel-a-high\\tModel A (High)\\n'",
    );
    let folder = dir.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let catalog = read(
        &vars,
        None,
        &folder,
        Instant::now() + Duration::from_secs(10),
    )
    .unwrap();
    assert_eq!(catalog.models.len(), 1);
    assert_eq!(catalog.models[0].efforts, ["low", "high"]);
    assert_eq!(
        std::fs::read_to_string(dir.join("args")).unwrap().trim(),
        "models"
    );
    assert_eq!(
        dunce::canonicalize(std::fs::read_to_string(dir.join("cwd")).unwrap().trim()).unwrap(),
        dunce::canonicalize(&folder).unwrap()
    );
}

/// Under an account's home, `agy` is asked with that home, which holds the
/// account's login.
#[cfg(unix)]
#[test]
fn a_stand_in_is_asked_under_the_account_s_home_where_one_is_given() {
    let (dir, vars) = stand_in(
        "agy-models-account",
        "printf '%s' \"$HOME\" > \"$(dirname \"$0\")/home\"\nprintf 'model-a-low\\tModel A (Low)\\n'",
    );
    let account = dir.join("agy-work");
    read(
        &vars,
        Some(&account),
        &dir,
        Instant::now() + Duration::from_secs(10),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("home")).unwrap(),
        account.to_string_lossy()
    );
}

#[cfg(unix)]
#[test]
fn a_stand_in_without_a_login_or_a_list_or_in_time_lists_nothing() {
    let read_in = |name: &str, script: &str, wait: u64| {
        let (dir, vars) = stand_in(name, script);
        read(
            &vars,
            None,
            &dir,
            Instant::now() + Duration::from_secs(wait),
        )
    };
    assert_eq!(
        read_in(
            "agy-models-signed-out",
            "echo 'Error: Please sign in to view available models.'\nsleep 30",
            10
        ),
        Err("Antigravity CLI is not signed in".to_string())
    );
    assert_eq!(
        read_in("agy-models-none", "echo 'nothing here'", 10),
        Err("Antigravity CLI listed no models".to_string())
    );
    assert_eq!(
        read_in("agy-models-late", "sleep 30", 1),
        Err("Antigravity CLI did not list its models in time".to_string())
    );
}
