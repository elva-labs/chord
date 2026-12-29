use super::*;
use crate::hook::tests::{
    claude_json_path, fixture, many_projects, settings_of, with_daemon, work_account,
};
use crate::hook::{
    hears_commands_path, set_hears_commands, test_install, test_status, test_status_many,
    test_tool_server, test_uninstall, ToolServer,
};

thread_local! {
    /// How many account states `read_servers` has read on this thread.
    pub(super) static STATE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn the_server_is_read_and_written_in_the_directory_the_launch_environment_names() {
    let (home, project) = fixture("launch-dir");
    let daemon = daemon_path(&home);
    std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
    std::fs::write(&daemon, "").unwrap();
    let shell = home.join("shell-claude");
    let env = HashMap::from([(
        "CLAUDE_CONFIG_DIR".to_string(),
        shell.to_string_lossy().to_string(),
    )]);
    let state = shell.join(".claude.json");

    test_install(&home, &project, &[], &env).unwrap();
    assert!(state.exists(), "written where the agent reads it");
    assert!(
        !home.join(".claude.json").exists(),
        "nothing under the home"
    );
    assert!(test_status(&home, &project, &[], &env).installed);
    assert_eq!(
        test_tool_server(&home, &project, "claude-code", None, &env),
        ToolServer::Configured
    );
    // Under the app's own environment the same project is not set up.
    let none = HashMap::new();
    assert!(!test_status(&home, &project, &[], &none).installed);
    assert_eq!(
        test_tool_server(&home, &project, "claude-code", None, &none),
        ToolServer::Named(daemon_path(&home))
    );

    test_uninstall(&home, &project, &[], &env).unwrap();
    assert!(!test_status(&home, &project, &[], &env).installed);
}

#[test]
fn a_folder_is_trusted_by_its_own_record_or_one_above_it() {
    let (home, project) = fixture("claude-trust");
    let state = home.join(".claude.json");
    let inner = project.join("src");
    std::fs::create_dir_all(&inner).unwrap();
    assert!(!claude_trusts(&state, &project), "no state file, no trust");

    std::fs::write(&state, r#"{"numStartups": 3, "projects": {}}"#).unwrap();
    assert!(!claude_trusts(&state, &project));
    claude_trust(&state, &project).unwrap();
    assert!(claude_trusts(&state, &project));
    assert!(
        claude_trusts(&state, &inner),
        "a folder inside a trusted one"
    );
    assert!(!claude_trusts(&state, &home), "nothing above it");

    let written: Value = serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(written["numStartups"], 3, "the rest of the file stays");
    let key = dunce::canonicalize(&project)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    assert_eq!(written["projects"][&key]["hasTrustDialogAccepted"], true);

    // Claude Code creates entries with false before the user answers.
    let child = dunce::canonicalize(&inner)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    std::fs::write(
        &state,
        json!({"projects": {
            &key: {"hasTrustDialogAccepted": true},
            child: {"hasTrustDialogAccepted": false}
        }})
        .to_string(),
    )
    .unwrap();
    assert!(claude_trusts(&state, &inner));
    assert!(!claude_trusts_apart_from(&state, &inner, Some(&project)));

    std::fs::write(
        &state,
        json!({"projects": {key: {"hasTrustDialogAccepted": false}}}).to_string(),
    )
    .unwrap();
    assert!(!claude_trusts(&state, &inner));
}

#[test]
fn copying_claude_trust_replaces_the_default_false_and_keeps_other_settings() {
    let (home, project) = fixture("claude-trust-copy");
    let state = home.join(".claude.json");
    let tree = home.join("tree");
    let key = tree.to_str().unwrap();
    let from = project.to_str().unwrap();
    let initial = json!({"projects":{
        from:{"hasTrustDialogAccepted":true},
        key:{"hasTrustDialogAccepted":false,"allowedTools":["Read"]}
    }})
    .to_string();
    std::fs::write(&state, &initial).unwrap();
    trust_claude(&state, from, key).unwrap();
    assert_eq!(
        read_settings(&state)["projects"][key],
        json!({"hasTrustDialogAccepted":true,"allowedTools":["Read"]})
    );
}

// The untracked settings file, so nobody finds this in a diff.
#[test]
fn writes_to_settings_local_not_the_shared_one() {
    let (home, project) = fixture("local");
    test_install(&home, &project, &[], &HashMap::new()).unwrap();

    assert!(project.join(".claude/settings.local.json").exists());
    assert!(!project.join(".claude/settings.json").exists());
}

#[test]
fn only_reacts_to_tools_that_change_files() {
    let (home, project) = fixture("matcher");
    test_install(&home, &project, &[], &HashMap::new()).unwrap();

    let entry = &settings_of(&project)["hooks"]["PostToolUse"][0];
    assert_eq!(entry["matcher"], MATCHER);
    assert!(!MATCHER.contains("Read"));
}

// The hook on the shell tool is there only while an enabled plugin
// listens for commands: an install without it is current until one
// does, and one with it is out of date once none does.
#[test]
fn hears_the_shell_commands_a_session_runs_only_while_a_plugin_listens() {
    let (home, project) = fixture("commands");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(
        settings_path(&project),
        r#"{"hooks":{"PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo hi"}]}]}}"#,
    )
    .unwrap();
    let shell_entries = |project: &Path| {
        settings_of(project)["hooks"]["PostToolUse"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["hooks"][0]["command"] == activity_command(&home))
            .cloned()
            .collect::<Vec<_>>()
    };
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(shell_entries(&project).is_empty());
    let without = test_status(&home, &project, &[], &HashMap::new());
    assert!(without.installed && !without.outdated);

    assert!(set_hears_commands(&home, true));
    assert!(!set_hears_commands(&home, true));
    assert!(test_status(&home, &project, &[], &HashMap::new()).outdated);
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    let shell = shell_entries(&project);
    assert_eq!(shell.len(), 1);
    assert_eq!(shell[0]["matcher"], COMMAND_MATCHER);
    assert!(!test_status(&home, &project, &[], &HashMap::new()).outdated);

    set_hears_commands(&home, false);
    assert!(!hears_commands_path(&home).exists());
    let lingering = test_status(&home, &project, &[], &HashMap::new());
    assert!(lingering.installed && lingering.outdated);
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(shell_entries(&project).is_empty());
    assert!(!test_status(&home, &project, &[], &HashMap::new()).outdated);
    let others: Vec<_> = settings_of(&project)["hooks"]["PostToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["hooks"][0]["command"] == "echo hi")
        .cloned()
        .collect();
    assert_eq!(others.len(), 1);
}

// Somebody else's settings are not ours to rearrange.
#[test]
fn leaves_unrelated_settings_alone() {
    let (home, project) = fixture("merge");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(
        settings_path(&project),
        r#"{"model":"opus","permissions":{"allow":["Bash(ls:*)"]}}"#,
    )
    .unwrap();

    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    let settings = settings_of(&project);
    assert_eq!(settings["model"], "opus");
    assert_eq!(settings["permissions"]["allow"][0], "Bash(ls:*)");
}

#[test]
fn leaves_someone_elses_post_tool_use_hook_alone() {
    let (home, project) = fixture("other-hook");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(
        settings_path(&project),
        r#"{"hooks":{"PostToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo hi"}]}]}}"#,
    )
    .unwrap();

    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    let entries = settings_of(&project)["hooks"]["PostToolUse"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(entries.len(), 2);

    test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
    let after = settings_of(&project)["hooks"]["PostToolUse"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0]["hooks"][0]["command"], "echo hi");
}

#[test]
fn refuses_a_settings_file_that_is_not_json_rather_than_replace_it() {
    let (home, project) = fixture("broken");
    std::fs::create_dir_all(project.join(".claude")).unwrap();
    std::fs::write(settings_path(&project), "{ not json").unwrap();

    // The file may be one being written, or one the user is mid-way
    // through: it is theirs, and not ours to start over.
    let error = test_install(&home, &project, &[], &HashMap::new()).unwrap_err();
    assert!(error.contains("leaving it alone"), "{error}");
    assert_eq!(
        std::fs::read_to_string(settings_path(&project)).unwrap(),
        "{ not json"
    );
    assert!(!test_status(&home, &project, &[], &HashMap::new()).installed);
}

/// An environment whose PATH holds a Claude Code that says this version.
#[cfg(unix)]
pub(crate) fn claude_saying(dir: &Path, version: &str) -> HashMap<String, String> {
    std::fs::create_dir_all(dir).unwrap();
    let bin = dir.join("claude");
    crate::executable::write(&bin, format!("#!/bin/sh\necho '{version} (Claude Code)'\n")).unwrap();
    HashMap::from([("PATH".to_string(), dir.to_string_lossy().to_string())])
}

/// A project given the hooks before Claude Code's failed turns were
/// heard reads as not installed where the Claude Code on the machine
/// knows them, so the next install adds that one entry and leaves the
/// rest as they are.
#[cfg(unix)]
#[test]
fn brings_a_project_without_the_failed_turn_hook_up_to_date() {
    let (home, project) = fixture("sessions-older");
    let env = claude_saying(&home.join("bin-new"), "2.1.325");
    test_install(&home, &project, &[], &env).unwrap();
    let mut older = settings_of(&project);
    assert!(older["hooks"].get("StopFailure").is_some());
    older["hooks"]
        .as_object_mut()
        .unwrap()
        .remove("StopFailure");
    std::fs::write(settings_path(&project), older.to_string()).unwrap();
    assert!(!test_status(&home, &project, &[], &env).installed);

    test_install(&home, &project, &[], &env).unwrap();
    let claude = settings_of(&project);
    assert!(test_status(&home, &project, &[], &env).installed);
    for event in ["UserPromptSubmit", "Stop", "StopFailure", "Notification"] {
        assert_eq!(
            claude["hooks"][event].as_array().unwrap().len(),
            if event == "UserPromptSubmit" {
                older["hooks"][event].as_array().unwrap().len()
            } else {
                1
            },
            "{event}"
        );
    }
    test_uninstall(&home, &project, &[], &env).unwrap();
    assert!(settings_of(&project).get("hooks").is_none());
}

/// A Claude Code before the failed-turn event would ignore the whole
/// settings file for an event it does not know, the user's permissions
/// with it: it is not given the entry, and its project reads as
/// installed without it.
#[cfg(unix)]
#[test]
fn gives_the_failed_turn_hook_only_to_a_claude_code_that_knows_it() {
    let (home, project) = fixture("sessions-old-claude");
    let old = claude_saying(&home.join("bin-old"), "2.1.77");
    test_install(&home, &project, &[], &old).unwrap();
    assert!(settings_of(&project)["hooks"].get("StopFailure").is_none());
    assert!(test_status(&home, &project, &[], &old).installed);

    let first = claude_saying(&home.join("bin-first"), "2.1.78");
    assert!(!test_status(&home, &project, &[], &first).installed);
    test_install(&home, &project, &[], &first).unwrap();
    assert!(settings_of(&project)["hooks"].get("StopFailure").is_some());
    assert!(test_status(&home, &project, &[], &first).installed);

    // Taken out whatever the Claude Code there says now.
    test_uninstall(&home, &project, &[], &old).unwrap();
    assert!(settings_of(&project).get("hooks").is_none());

    // One that says no version is taken for one that does not know it.
    let mute = claude_saying(&home.join("bin-mute"), "claude");
    test_install(&home, &project, &[], &mute).unwrap();
    assert!(settings_of(&project)["hooks"].get("StopFailure").is_none());
}

fn reads_during(run: impl FnOnce()) -> usize {
    let before = STATE_READS.with(|reads| reads.get());
    run();
    STATE_READS.with(|reads| reads.get()) - before
}

// Thirty projects, two accounts: alone each project reads both states,
// in a batch each is read once.
#[test]
fn a_batch_parses_each_accounts_state_once() {
    let (home, projects) = many_projects("batch-reads", 30);
    with_daemon(&home);
    let accounts = work_account();
    for project in projects.iter() {
        test_install(&home, project, &accounts, &HashMap::new()).unwrap();
    }

    let alone = reads_during(|| {
        for project in projects.iter() {
            assert!(test_status(&home, project, &accounts, &HashMap::new()).installed);
        }
    });
    let batch = reads_during(|| {
        let answers = test_status_many(&home, &projects, &accounts, &HashMap::new());
        assert!(answers.iter().all(|answer| answer.installed));
    });
    assert_eq!(alone, 60);
    assert_eq!(batch, 2);
}

// Nothing that is not needed is read, and nothing is ever written.
#[test]
fn a_batch_reads_no_state_when_no_project_has_the_hooks() {
    let (home, projects) = many_projects("batch-none", 5);
    with_daemon(&home);
    let reads = reads_during(|| {
        let answers = test_status_many(&home, &projects, &[], &HashMap::new());
        assert!(answers.iter().all(|answer| !answer.installed));
    });
    assert_eq!(reads, 0);
    assert!(!claude_json_path(&home).exists());
    for project in projects.iter() {
        assert!(!settings_path(project).exists());
    }
}

#[cfg(unix)]
#[test]
fn review_migration_resolves_symlink_names() {
    let home = crate::scratch::Scratch::new("migration-links");
    let from = home.join("from");
    let to = home.join("to");
    let real_from = home.join("real-from");
    let real_to = home.join("real-to");
    std::fs::create_dir_all(&real_from).unwrap();
    std::fs::create_dir_all(&real_to).unwrap();
    std::os::unix::fs::symlink(&real_from, &from).unwrap();
    std::os::unix::fs::symlink(&real_to, &to).unwrap();
    let env = HashMap::new();
    let ctx = InstallCtx {
        home: &home,
        accounts: &[],
        env: &env,
    };
    let records = ClaudeCodeInstaller.records(&ctx, &from, &to);
    let target = crate::claude_records::folder_name(&dunce::canonicalize(real_to).unwrap());
    let source = crate::claude_records::folder_name(&dunce::canonicalize(real_from).unwrap());
    assert!(records.iter().any(|(_, a, b)| a == &source && b == &target));
    assert!(records
        .iter()
        .any(|(_, a, b)| a == &crate::claude_records::folder_name(&from) && b == &target));
}

#[test]
fn resolved_identity_still_lists_the_transcript_migration_directory() {
    let scratch = crate::scratch::Scratch::new("migration-identity-directory");
    let home = dunce::canonicalize(&*scratch).unwrap();
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let project = dunce::canonicalize(project).unwrap();
    let env = HashMap::new();
    let ctx = InstallCtx {
        home: &home,
        accounts: &[],
        env: &env,
    };
    let name = crate::claude_records::writing_name(&project);
    assert_eq!(
        ClaudeCodeInstaller.records(&ctx, &project, &project),
        vec![(home.join(".claude/projects"), name.clone(), name)]
    );
}

#[cfg(unix)]
#[test]
fn a_backslash_in_a_place_does_not_grant_trust_across_directories() {
    let home = crate::scratch::Scratch::new("claude-backslash");
    let root = dunce::canonicalize(&home).unwrap();
    let folder = root.join(r"a\b").join("notes");
    let other = root.join("a").join("b").join("notes");
    for path in [&folder, &other] {
        std::fs::create_dir_all(path).unwrap();
    }
    let state = root.join("state.json");
    record_exact(&state, &folder, &mut || Ok(())).unwrap();
    assert!(claude_trusts(&state, &folder));
    assert!(!claude_trusts(&state, &other));
}
