use super::*;
use crate::scratch::Scratch;
use std::borrow::Cow;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A home with an install under the earlier name, holding `settings.json`.
fn old_home(label: &str) -> (Scratch, PathBuf) {
    let scratch = Scratch::new(label);
    let home = dunce::canonicalize(&*scratch).unwrap();
    write(
        &home.join(OLD_DIR).join("settings.json"),
        "{\"theme\":\"mine\"}",
    );
    (scratch, home)
}

#[test]
fn a_rule_for_the_old_server_names_the_new_one() {
    assert_eq!(
        renamed_rule("mcp__agent-workbench").as_deref(),
        Some("mcp__chord")
    );
    assert_eq!(
        renamed_rule("mcp__agent-workbench__start").as_deref(),
        Some("mcp__chord__start")
    );
    assert_eq!(
        renamed_rule("mcp__agent-workbench__*").as_deref(),
        Some("mcp__chord__*")
    );
    assert_eq!(renamed_rule("mcp__agent-workbench-plugins__x"), None);
    assert_eq!(renamed_rule("Bash(agent-workbench)"), None);
}

/// A rule that names a path into the old folder, a deny most of all, has
/// to name the new one to go on matching what it did.
#[test]
fn a_rule_with_a_path_into_the_old_folder_names_the_new_one() {
    assert_eq!(
        renamed_rule("Read(~/.agent-workbench/keys/**)").as_deref(),
        Some("Read(~/.chord/keys/**)")
    );
    assert_eq!(
        renamed_rule("Edit(//home/ada/.agent-workbench)").as_deref(),
        Some("Edit(//home/ada/.chord)")
    );
    assert_eq!(renamed_rule("Read(~/.agent-workbench-old/**)"), None);
}

#[test]
fn a_path_is_renamed_only_where_the_old_folder_is_a_whole_segment() {
    let from = "/home/ada/.agent-workbench";
    let to = "/home/ada/.chord";
    assert_eq!(
        replace_segment(
            "{\"a\":\"/home/ada/.agent-workbench/orchestrator\",\"b\":\"/home/ada/.agent-workbench\",\"other\":\"/home/ada/.agent-workbench-old/x\"}",
            from,
            to
        ),
        "{\"a\":\"/home/ada/.chord/orchestrator\",\"b\":\"/home/ada/.chord\",\"other\":\"/home/ada/.agent-workbench-old/x\"}"
    );
}

#[cfg(unix)]
fn renames(home: &Path) -> Renames {
    Renames {
        settings: hook::SettingsScope::Account,
        commands: Vec::new(),
        daemons: Daemons::of(home, &home.join(".chord/bin/chord-remote")),
    }
}

/// The server's entry keeps a folder the user chose, and a list that only
/// happens to hold the old name is left alone.
#[cfg(unix)]
#[test]
fn a_server_of_the_users_own_keeps_its_folder_and_other_lists_are_left() {
    let home = Path::new("/home/ada");
    let mut state = serde_json::json!({
        "projects": {
            "/home/ada/a": {
                "mcpServers": { "agent-workbench": { "command": "/opt/homebrew/bin/agent-workbench-remote", "args": ["mcp"] } },
                "disabledMcpServers": ["agent-workbench"],
                "exampleFiles": ["agent-workbench", "main.rs"],
            },
            "/home/ada/b": { "mcpServers": { "agent-workbench": { "command": "agent-workbench-remote" } } },
            "/home/ada/c": { "mcpServers": { "agent-workbench": { "command": "/home/ada/.agent-workbench/bin/agent-workbench-remote" } } },
            "/home/ada/d": { "mcpServers": { "chord": { "command": "/home/ada/.agent-workbench/bin/chord-remote" } } },
        },
    });
    assert!(rename_value(&mut state, &renames(home)));
    let projects = &state["projects"];
    assert_eq!(
        projects["/home/ada/a"]["mcpServers"],
        serde_json::json!({ "chord": { "command": "/opt/homebrew/bin/chord-remote", "args": ["mcp"] } })
    );
    assert_eq!(
        projects["/home/ada/a"]["disabledMcpServers"],
        serde_json::json!(["chord"])
    );
    assert_eq!(
        projects["/home/ada/a"]["exampleFiles"],
        serde_json::json!(["agent-workbench", "main.rs"])
    );
    assert_eq!(
        projects["/home/ada/b"]["mcpServers"]["chord"]["command"],
        "chord-remote"
    );
    for project in ["/home/ada/c", "/home/ada/d"] {
        assert_eq!(
            projects[project]["mcpServers"]["chord"]["command"],
            "/home/ada/.chord/bin/chord-remote"
        );
    }
}

/// A line that does more than run the daemon is the user's and still runs the old
/// daemon, so the daemon stays and the note says why.
#[cfg(unix)]
#[test]
fn the_old_daemon_stays_while_a_line_still_runs_it() {
    let (_scratch, home) = old_home("migrate-daemon-kept");
    write(
        &home.join(OLD_DIR).join("bin").join(OLD_DAEMON),
        "old daemon\n",
    );
    write(
        &home.join(".ssh/authorized_keys"),
        "command=\"agent-workbench-remote serve --weird\" ssh-ed25519 AAAA agent-workbench\n",
    );
    let note = test_run(&home, &HashMap::new()).unwrap().unwrap();
    assert_eq!(
        read(&home.join(".chord/bin").join(OLD_DAEMON)),
        "old daemon\n"
    );
    assert!(read(&note).contains("still runs it"));
}

#[test]
fn a_shared_file_has_only_the_old_names_changed_in_place() {
    let text = "{\n  \"mcpServers\": {\"agent-workbench\":   {\"command\": \"/home/ada/.agent-workbench/bin/agent-workbench-remote\"}},\n  \"zz\": [\"mcp__agent-workbench__start\", \"say \\\"agent-workbench\\\"\", \"mcp__agent-workbench-plugins__x\"]\n}\n";
    assert_eq!(
        renamed_strings(text),
        "{\n  \"mcpServers\": {\"chord\":   {\"command\": \"/home/ada/.agent-workbench/bin/agent-workbench-remote\"}},\n  \"zz\": [\"mcp__chord__start\", \"say \\\"agent-workbench\\\"\", \"mcp__agent-workbench-plugins__x\"]\n}\n"
    );
}

/// A folder that is a link, as dotfiles make it, moves as a link, and the
/// orchestrator folder keeps its resolved path, so nothing is carried.
#[cfg(unix)]
#[test]
fn a_folder_that_is_a_link_moves_as_a_link() {
    let scratch = Scratch::new("migrate-dotfiles");
    let home = dunce::canonicalize(&*scratch).unwrap();
    let target = home.join("dotfiles/workbench");
    std::fs::create_dir_all(target.join("orchestrator")).unwrap();
    std::fs::write(target.join("settings.json"), "{}").unwrap();
    std::os::unix::fs::symlink(&target, home.join(OLD_DIR)).unwrap();
    let transcripts = home
        .join(".claude/projects")
        .join(crate::claude_records::mangle(&target.join("orchestrator")));
    std::fs::create_dir_all(&transcripts).unwrap();

    let note = test_run(&home, &HashMap::new()).unwrap();
    assert!(note.is_some());
    assert_eq!(std::fs::read_link(home.join(".chord")).unwrap(), target);
    assert_eq!(
        std::fs::read_link(home.join(OLD_DIR)).unwrap(),
        Path::new(".chord")
    );
    assert!(transcripts.is_dir());
    assert!(!needed(&home));
    assert!(!target.join(MOVING).exists());
}

/// A dotfiles link and a `.chord` made by something that ran first: what
/// `.chord` holds goes into the folder the link leads to, whose own files
/// win, and `.chord` becomes the link.
#[cfg(unix)]
#[test]
fn a_folder_that_is_a_link_takes_in_a_chord_folder_made_first() {
    let scratch = Scratch::new("migrate-dotfiles-early");
    let home = dunce::canonicalize(&*scratch).unwrap();
    let target = home.join("dotfiles/workbench");
    write(&target.join("settings.json"), "mine");
    std::os::unix::fs::symlink(&target, home.join(OLD_DIR)).unwrap();
    std::fs::create_dir_all(home.join(".chord/answers")).unwrap();
    write(&home.join(".chord/settings.json"), "stand-in");
    assert_eq!(crate::home::dir(&home), home.join(OLD_DIR));

    test_run(&home, &HashMap::new()).unwrap();
    assert_eq!(std::fs::read_link(home.join(".chord")).unwrap(), target);
    assert_eq!(read(&target.join("settings.json")), "mine");
    assert_eq!(read(&target.join(KEPT).join("settings.json")), "stand-in");
    assert!(target.join("answers").is_dir());
    assert_eq!(crate::home::dir(&home), home.join(".chord"));
}

/// Until the move is made, every process uses the old folder, even with a
/// `.chord` that something made first.
#[test]
fn the_old_folder_is_in_use_until_it_is_moved() {
    let (_scratch, home) = old_home("migrate-unmoved");
    std::fs::create_dir_all(home.join(".chord/answers")).unwrap();
    assert_eq!(crate::home::dir(&home), home.join(OLD_DIR));
    assert_eq!(
        crate::settings::settings_path(&home),
        home.join(OLD_DIR).join("settings.json")
    );
}

#[cfg(unix)]
#[test]
fn a_move_that_fails_leaves_the_old_folder_in_use() {
    use std::os::unix::fs::PermissionsExt;
    let (_scratch, home) = old_home("migrate-in-use");
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o555)).unwrap();
    let failed = test_run(&home, &HashMap::new());
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(failed.unwrap_err().contains("goes on using"));
    assert_eq!(crate::home::dir(&home), home.join(OLD_DIR));
    assert_eq!(
        crate::hook::daemon_path(&home).parent().unwrap(),
        home.join(OLD_DIR).join("bin")
    );
    assert!(!home.join(OLD_DIR).join(MOVING).exists());

    test_run(&home, &HashMap::new()).unwrap();
    assert_eq!(crate::home::dir(&home), home.join(".chord"));
}

/// A `.chord` that is not a folder of its own stops the move, and the app
/// stays on the old folder with nothing lost.
#[test]
fn a_chord_that_is_not_a_folder_leaves_the_old_one_in_use() {
    let (_scratch, home) = old_home("migrate-not-a-folder");
    write(&home.join(".chord"), "a file");
    let error = test_run(&home, &HashMap::new()).unwrap_err();
    assert!(error.contains("not a folder"), "{error}");
    assert_eq!(crate::home::dir(&home), home.join(OLD_DIR));
    assert_eq!(
        read(&home.join(OLD_DIR).join("settings.json")),
        "{\"theme\":\"mine\"}"
    );
    assert!(needed(&home));
}

/// The folder of the earlier name made again after the move, by a hook
/// from before it: `.chord` stays the install, and takes in the rest.
#[cfg(unix)]
#[test]
fn an_old_folder_made_again_after_the_move_is_taken_in() {
    let (_scratch, home) = old_home("migrate-made-again");
    write(&home.join(OLD_DIR).join("sessions.jsonl"), "real\n");
    test_run(&home, &HashMap::new()).unwrap();
    std::fs::remove_file(home.join(OLD_DIR)).unwrap();
    write(&home.join(OLD_DIR).join("sessions.jsonl"), "stray\n");
    write(&home.join(OLD_DIR).join("last-tool-use.json"), "{}");
    assert_eq!(crate::home::dir(&home), home.join(".chord"));
    assert!(needed(&home));

    test_run(&home, &HashMap::new()).unwrap();
    assert_eq!(read(&home.join(".chord/sessions.jsonl")), "real\n");
    assert_eq!(
        read(&home.join(".chord").join(KEPT).join("sessions.jsonl")),
        "stray\n"
    );
    assert_eq!(read(&home.join(".chord/last-tool-use.json")), "{}");
    assert_eq!(
        std::fs::read_link(home.join(OLD_DIR)).unwrap(),
        Path::new(".chord")
    );
    assert!(!needed(&home));
}

/// A file outside a project that cannot be changed is noted, keeps the
/// move under way, and is changed by the next run. The note keeps both
/// runs' lines.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_changed_is_tried_again() {
    let (_scratch, home) = old_home("migrate-retry");
    let state = home.join(".claude.json");
    write(&state, "[\"mcp__agent-workbench__start\"]");
    let error = test_run(&home, &HashMap::new()).unwrap_err();
    assert!(error.contains("migration.md"), "{error}");
    let note = read(&home.join(".chord").join(NOTE));
    assert!(note.contains("### Not changed"), "{note}");
    assert!(note.contains(&format!("`{}`", state.display())), "{note}");
    assert!(home.join(".chord").join(MOVING).exists());
    assert!(needed(&home));

    write(
        &state,
        "{\"allowedTools\":[\"mcp__agent-workbench__start\"]}",
    );
    test_run(&home, &HashMap::new()).unwrap();
    assert!(read(&state).contains("mcp__chord__start"));
    assert!(!needed(&home));
    let note = read(&home.join(".chord").join(NOTE));
    assert!(note.contains("moved here from"), "{note}");
    assert_eq!(note.matches("\n## ").count(), 2, "{note}");
    assert_eq!(note.matches("# Moved from").count(), 1, "{note}");
}

/// A project's files that git tracks are not written; the note names them.
#[test]
fn a_project_keeps_the_files_git_tracks() {
    let (_scratch, home) = old_home("migrate-tracked");
    test_run(&home, &HashMap::new()).unwrap();
    let project = Scratch::new("migrate-tracked-project");
    let project = dunce::canonicalize(&*project).unwrap();
    let repo = git2::Repository::init(&project).unwrap();
    let shared = "{ \"mcpServers\": { \"agent-workbench\": { \"command\": \"agent-workbench-remote\" } } }\n";
    let local = "{ \"permissions\": { \"allow\": [\"mcp__agent-workbench__show\"] } }\n";
    write(&project.join(".mcp.json"), shared);
    write(&project.join(".claude/settings.local.json"), local);
    let mut index = repo.index().unwrap();
    index.add_path(Path::new(".mcp.json")).unwrap();
    index.write().unwrap();

    project_files_now(&home, &project);
    assert_eq!(read(&project.join(".mcp.json")), shared);
    assert!(read(&project.join(".claude/settings.local.json")).contains("mcp__chord__show"));
    let note = read(&home.join(".chord").join(NOTE));
    assert!(note.contains(&format!(
        "`{}`: names the earlier tool server, daemon or folder, and git tracks it",
        project.join(".mcp.json").display()
    )));
}

#[test]
fn a_stalled_project_rename_allows_another_settings_write() {
    use std::sync::mpsc;
    use std::time::Duration;

    for file in [".claude/settings.local.json", ".codex/hooks.json"] {
        let home = Scratch::new("rename-stalled");
        let folder = home.join("project");
        let path = folder.join(file);
        let state = home.join(".claude.json");
        write(
            &path,
            r#"{"permissions":{"allow":["mcp__agent-workbench__show"]}}"#,
        );
        let (waiting, release) = crate::trust::tests::pause(&path);
        let (done, completion) = mpsc::channel();
        std::thread::scope(|scope| {
            let rename = scope.spawn(|| project_files_now(&home, &folder));
            waiting.recv_timeout(Duration::from_secs(30)).unwrap();
            scope.spawn(|| {
                done.send(hook::update_settings(&state, |settings| {
                    settings.insert("saved".into(), Value::Bool(true));
                    Ok(true)
                }))
                .unwrap();
            });
            let result = completion.recv_timeout(Duration::from_secs(30));
            release.send(()).unwrap();
            rename.join().unwrap();
            result
                .expect("the settings write waited for the project read")
                .unwrap();
        });
        assert_eq!(hook::read_settings(&state)["saved"], true);
        assert!(read(&path).contains("mcp__chord__show"));
    }
}

#[test]
fn a_late_rename_keeps_the_agents_edit_and_chords_hooks() {
    let home = Scratch::new("rename-late");
    let folder = home.join("project");
    let path = folder.join(".codex/hooks.json");
    let note = home.join(".chord").join(NOTE);
    write(&note, "Earlier changes\n");
    write(
        &path,
        r#"{"permissions":{"allow":["mcp__agent-workbench__show"]}}"#,
    );
    let (waiting, release) = crate::trust::tests::pause(&path);
    crate::trust::tests::EXPIRE_ON_START.set(true);
    project(&crate::adapter::Registry::default(), &home, &folder);
    waiting
        .recv_timeout(std::time::Duration::from_secs(30))
        .unwrap();

    write(
        &path,
        r#"{"permissions":{"deny":["mcp__agent-workbench__start"]},"agent":true}"#,
    );
    crate::codex_install::add_codex_hooks(&home, &folder, &[]).unwrap();
    release.send(()).unwrap();
    crate::trust::tests::wait_for_exit(&folder);

    let settings = hook::read_settings(&path);
    assert_eq!(settings["agent"], true);
    assert_eq!(
        settings["permissions"],
        serde_json::json!({"deny":["mcp__chord__start"]})
    );
    assert_eq!(settings["hooks"]["Stop"][0], hook::session_entry(&home));
    let note = read(&note);
    assert!(note.starts_with("Earlier changes"));
    assert!(note.contains(&path.display().to_string()));
}

/// What [`project`] does on opening, without its memory of the folders it
/// has checked in this process.
fn project_files_now(home: &Path, folder: &Path) {
    let mut changes = Changes::default();
    project_files(
        &crate::adapter::Registry::default(),
        home,
        folder,
        &mut changes,
    );
    write_note(&crate::home::dir(home).join(NOTE), home, &changes).unwrap();
}

/// A harness Chord does not drive, whose installer keeps a settings file
/// in a project, a state file under the home and a folder of records named
/// after each folder it ran in.
struct Moved;
const MOVED_HARNESS: crate::adapter::Description = crate::adapter::Description {
    id: Cow::Borrowed("moved"),
    product: Cow::Borrowed("Moved"),
    name: Cow::Borrowed("Moved"),
    binary: Cow::Borrowed("moved"),
    dir_var: Cow::Borrowed("MOVED_HOME"),
    default_dir: Cow::Borrowed(".moved"),
    setup: crate::adapter::Setup {
        command: None,
        link: Cow::Borrowed("https://example.test/install"),
        oldest: None,
    },
    sign_in: crate::adapter::SignIn {
        terminal: Cow::Borrowed("moved"),
        ..crate::adapter::SignIn::GENERIC
    },
    conversation_policies: None,
    modes: Cow::Borrowed(&[]),
    caps: crate::adapter::Caps {
        resumable: false,
        titles: false,
        acp: false,
        integrated: false,
        ..crate::adapter::Caps::NONE
    },
    models: std::borrow::Cow::Borrowed(&[]),
    efforts: std::borrow::Cow::Borrowed(&[]),
    model_list_complete: false,
    model_prefix: std::borrow::Cow::Borrowed(""),
    judge_models: std::borrow::Cow::Borrowed(&[]),
    profiles: crate::adapter::ProfileWords::NONE,
    agent_alias: false,
    trust_scope: None,
    goal_check: Cow::Borrowed(""),
    goal_met_checked: false,
    reads_only: crate::adapter::ReadsOnlyHold::Edits,
};
static MOVED: Moved = Moved;
const MOVED_SETTINGS: &str = ".moved/settings.json";

/// The name `Moved` files a folder's records under.
fn moved_name(folder: &Path) -> String {
    folder.to_string_lossy().replace(['/', '\\', ':'], "_")
}

impl crate::adapter::Harness for Moved {
    fn describe(&self) -> &crate::adapter::Description {
        &MOVED_HARNESS
    }
    fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
        None
    }
    fn launch(
        &self,
        _ctx: &crate::adapter::LaunchCtx,
        _session: &str,
    ) -> Result<crate::adapter::Surface, String> {
        Err("not started here".into())
    }
    fn resume(
        &self,
        _ctx: &crate::adapter::LaunchCtx,
        _session: &str,
    ) -> Result<crate::adapter::Surface, String> {
        Err("not started here".into())
    }
    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        Some(&MOVED)
    }
}

impl crate::installer::Installer for Moved {
    fn files(&self) -> &'static [&'static str] {
        &[MOVED_SETTINGS]
    }
    fn settings(&self, folder: &Path) -> PathBuf {
        folder.join(MOVED_SETTINGS)
    }
    fn add_hooks(&self, _ctx: &InstallCtx, _folder: &Path, _leave: &[&str]) -> Result<(), String> {
        Ok(())
    }
    fn has_hooks(&self, _home: &Path, _folder: &Path) -> bool {
        true
    }
    fn status(&self, _ctx: &InstallCtx, _projects: &[PathBuf]) -> Vec<crate::installer::Part> {
        Vec::new()
    }
    fn hears_turns(&self, _home: &Path, _folder: &Path) -> bool {
        false
    }
    fn points_at(
        &self,
        _home: &Path,
        _env: &HashMap<String, String>,
        _dir: &Path,
        _config_dir: Option<&str>,
        _command: &str,
    ) -> bool {
        false
    }
    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[(MOVED_SETTINGS, Edit::Json)]
    }
    fn account_states(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        vec![(ctx.home.join(".moved/state.json"), Edit::Json)]
    }
    fn account_settings(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        vec![(ctx.home.join(".moved/rules.json"), Edit::Json)]
    }
    fn records(&self, ctx: &InstallCtx, from: &Path, to: &Path) -> Vec<(PathBuf, String, String)> {
        vec![(
            ctx.home.join(".moved/records"),
            moved_name(from),
            moved_name(to),
        )]
    }
}

/// A third harness's files are found and edited as its installer says,
/// with nothing in the migration naming it: its state and the project it
/// has a record of, its account's rules, and its records of the
/// orchestrator folder.
#[test]
fn a_harness_s_files_move_to_chords_names_as_its_installer_says() {
    let mut registry = crate::adapter::Registry::default();
    let (_scratch, home) = old_home("migrate-third-harness");
    registry.register(std::sync::Arc::new(Moved)).unwrap();
    let project = home.join("dev").join("demo");
    let settings = project.join(MOVED_SETTINGS);
    write(
        &settings,
        r#"{"permissions":{"allow":["mcp__agent-workbench__show"]}}"#,
    );
    let state = home.join(".moved/state.json");
    write(
        &state,
        &serde_json::json!({
            "projects": {
                project.to_string_lossy(): {"allowedTools": ["mcp__agent-workbench__start"]}
            }
        })
        .to_string(),
    );
    let rules = home.join(".moved/rules.json");
    write(&rules, r#"{"deny":["mcp__agent-workbench__stop"]}"#);
    let records = home.join(".moved/records");
    let kept = records.join(moved_name(&home.join(OLD_DIR).join("orchestrator")));
    write(&kept.join("a"), "kept");

    let note = run(&registry, &home, &HashMap::new()).unwrap().unwrap();
    assert!(read(&note).contains("Moved's transcripts, moved from"));
    assert!(!read(&note).contains("Claude Code's transcripts"));
    assert!(read(&state).contains("mcp__chord__start"));
    assert!(read(&settings).contains("mcp__chord__show"));
    assert!(read(&rules).contains("mcp__chord__stop"));
    let moved = records.join(moved_name(&home.join(".chord").join("orchestrator")));
    assert_eq!(read(&moved.join("a")), "kept");
    assert!(!kept.exists());
}

/// A harness that names files the built-in installers name too: a
/// project's `.mcp.json`, the default account's state and its settings.
/// It edits them as TOML, which a JSON file cannot be, so a second edit
/// of a file that its first installer already edited shows as a failure.
struct Twin;
const TWIN_HARNESS: crate::adapter::Description = crate::adapter::Description {
    id: Cow::Borrowed("twin"),
    product: Cow::Borrowed("Twin"),
    name: Cow::Borrowed("Twin"),
    binary: Cow::Borrowed("twin"),
    dir_var: Cow::Borrowed("TWIN_HOME"),
    default_dir: Cow::Borrowed(".twin"),
    setup: crate::adapter::Setup {
        command: None,
        link: Cow::Borrowed("https://example.test/install"),
        oldest: None,
    },
    sign_in: crate::adapter::SignIn {
        terminal: Cow::Borrowed("twin"),
        ..crate::adapter::SignIn::GENERIC
    },
    conversation_policies: None,
    modes: Cow::Borrowed(&[]),
    caps: crate::adapter::Caps {
        resumable: false,
        titles: false,
        acp: false,
        integrated: false,
        ..crate::adapter::Caps::NONE
    },
    models: std::borrow::Cow::Borrowed(&[]),
    efforts: std::borrow::Cow::Borrowed(&[]),
    model_list_complete: false,
    model_prefix: std::borrow::Cow::Borrowed(""),
    judge_models: std::borrow::Cow::Borrowed(&[]),
    profiles: crate::adapter::ProfileWords::NONE,
    agent_alias: false,
    trust_scope: None,
    goal_check: Cow::Borrowed(""),
    goal_met_checked: false,
    reads_only: crate::adapter::ReadsOnlyHold::Edits,
};
static TWIN: Twin = Twin;

impl crate::adapter::Harness for Twin {
    fn describe(&self) -> &crate::adapter::Description {
        &TWIN_HARNESS
    }
    fn detect(&self, _vars: &HashMap<String, String>) -> Option<PathBuf> {
        None
    }
    fn launch(
        &self,
        _ctx: &crate::adapter::LaunchCtx,
        _session: &str,
    ) -> Result<crate::adapter::Surface, String> {
        Err("not started here".into())
    }
    fn resume(
        &self,
        _ctx: &crate::adapter::LaunchCtx,
        _session: &str,
    ) -> Result<crate::adapter::Surface, String> {
        Err("not started here".into())
    }
    fn installer(&self) -> Option<&dyn crate::installer::Installer> {
        Some(&TWIN)
    }
}

impl crate::installer::Installer for Twin {
    fn files(&self) -> &'static [&'static str] {
        &[]
    }
    fn settings(&self, folder: &Path) -> PathBuf {
        folder.join(".twin/settings.json")
    }
    fn add_hooks(&self, _ctx: &InstallCtx, _folder: &Path, _leave: &[&str]) -> Result<(), String> {
        Ok(())
    }
    fn has_hooks(&self, _home: &Path, _folder: &Path) -> bool {
        false
    }
    fn status(&self, _ctx: &InstallCtx, _projects: &[PathBuf]) -> Vec<crate::installer::Part> {
        Vec::new()
    }
    fn hears_turns(&self, _home: &Path, _folder: &Path) -> bool {
        false
    }
    fn points_at(
        &self,
        _home: &Path,
        _env: &HashMap<String, String>,
        _dir: &Path,
        _config_dir: Option<&str>,
        _command: &str,
    ) -> bool {
        false
    }
    fn renamed_in_project(&self) -> &'static [(&'static str, Edit)] {
        &[(".mcp.json", Edit::Own)]
    }
    fn account_states(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        vec![(ctx.home.join(".claude.json"), Edit::Own)]
    }
    fn account_settings(&self, ctx: &InstallCtx) -> Vec<(PathBuf, Edit)> {
        vec![(ctx.home.join(".claude/settings.json"), Edit::Own)]
    }
}

/// A file that two installers name is edited as the first installer in
/// the order the harnesses are offered says, and noted once.
#[test]
fn a_file_two_installers_name_is_edited_and_noted_once() {
    let mut registry = crate::adapter::Registry::default();
    let (_scratch, home) = old_home("migrate-twin-harness");
    registry.register(std::sync::Arc::new(Twin)).unwrap();
    let project = home.join("dev").join("demo");
    let mcp = project.join(".mcp.json");
    write(
        &mcp,
        r#"{"mcpServers":{"agent-workbench":{"command":"theirs"}}}"#,
    );
    let state = home.join(".claude.json");
    write(
        &state,
        &serde_json::json!({
            "projects": {
                (project.to_string_lossy().to_string()): {"allowedTools": ["mcp__agent-workbench__start"]}
            }
        })
        .to_string(),
    );
    let settings = home.join(".claude").join("settings.json");
    write(
        &settings,
        r#"{"permissions":{"deny":["mcp__agent-workbench__stop"]}}"#,
    );

    let note = run(&registry, &home, &HashMap::new()).unwrap().unwrap();
    assert!(read(&mcp).contains("\"chord\""));
    assert!(read(&state).contains("mcp__chord__start"));
    assert!(read(&settings).contains("mcp__chord__stop"));
    let note = read(&note);
    assert!(!note.contains("### Not changed"), "{note}");
    for file in [&mcp, &state, &settings] {
        let line = format!("`{}`:", file.display());
        assert_eq!(note.matches(&line).count(), 1, "{line}\n{note}");
    }
}

/// The directory an account the migration reads names for a harness.
fn given<'a>(dirs: &'a Dirs, harness: &str) -> Option<&'a str> {
    dirs.of(harness)
}

/// The accounts the migration reads from a settings file beta 14 wrote,
/// each with the directory it names for each harness that takes one, in the
/// file's order.
#[test]
fn the_accounts_a_migration_reads_are_as_pinned() {
    let registry = crate::adapter::Registry::default();
    let scratch = Scratch::new("migrate-accounts-pin");
    let file = crate::home::dir(&scratch).join("settings.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, include_str!("../fixtures/accounts/beta-14.json")).unwrap();
    let read: Vec<String> = accounts(&scratch)
        .iter()
        .map(|dirs| {
            registry
                .harnesses()
                .iter()
                .filter(|harness| harness.takes_account_dir() && !harness.moves_home())
                .map(|harness| format!("{}={:?}", harness.id, given(dirs, &harness.id)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(
        read,
        [
            r#"claude-code=Some("~/.claude-work") codex=Some("~/.codex-work")"#,
            r#"claude-code=Some("~/.claude-solo") codex=None"#,
            r#"claude-code=None codex=Some("~/.codex-solo")"#,
            r#"claude-code=Some("~") codex=Some("~/.codex-home")"#,
            r#"claude-code=Some("C:\\Users\\ada\\.claude-win") codex=Some("D:\\codex")"#,
        ]
    );
}

#[test]
fn sessions_json_paths_move_with_the_folder() {
    let home = Scratch::new("migrate-sessions-json");
    let old_orch = home.join(OLD_DIR).join("orchestrator");
    let new_orch = home.join(".chord").join("orchestrator");
    let old_str = old_orch.to_string_lossy().to_string();
    let new_str = new_orch.to_string_lossy().to_string();
    write(
        &home.join(OLD_DIR).join("sessions.json"),
        &serde_json::json!({
            "version": 1,
            "mine": { &old_str: ["s1"] },
            "names": { "s1": "Run" },
            "ownNames": [],
            "placeholderNames": [],
            "tokens": { "s1": { "token": "tok-1", "project": &old_str } }
        })
        .to_string(),
    );

    test_run(&home, &HashMap::new()).unwrap();

    let moved: serde_json::Value =
        serde_json::from_str(&read(&home.join(".chord").join("sessions.json"))).unwrap();
    assert_eq!(moved["mine"][&new_str], serde_json::json!(["s1"]));
    assert!(moved["mine"].get(&old_str).is_none());
    assert_eq!(moved["tokens"]["s1"]["project"], serde_json::json!(new_str));
}

#[test]
fn transcript_migration_preserves_identity_and_moves_distinct_folders() {
    let scratch = Scratch::new("migration-transcript-identity");
    let home = dunce::canonicalize(&*scratch).unwrap();
    let from = home.join("from");
    let to = home.join("to");
    std::fs::create_dir_all(&from).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    let from = dunce::canonicalize(from).unwrap();
    let to = dunce::canonicalize(to).unwrap();
    let projects = home.join(".claude/projects");
    let source = projects.join(crate::claude_records::writing_name(&from));
    write(&source.join("session.jsonl"), "conversation\n");
    std::fs::create_dir_all(source.join("session/empty")).unwrap();
    let registry = crate::adapter::Registry::default();
    let env = HashMap::new();
    let ctx = InstallCtx {
        home: &home,
        accounts: &[],
        env: &env,
    };
    let mut changes = Changes::default();
    carry_orchestrator(&registry, &ctx, &from, &from, &mut changes);
    assert!(source.join("session/empty").is_dir());
    assert_eq!(read(&source.join("session.jsonl")), "conversation\n");
    assert!(changes.done.is_empty());
    assert!(!changes.retry);
    carry_orchestrator(&registry, &ctx, &from, &to, &mut changes);
    let target = projects.join(crate::claude_records::writing_name(&to));
    assert_eq!(read(&target.join("session.jsonl")), "conversation\n");
    assert!(target.join("session/empty").is_dir());
    assert!(!source.exists());
    assert!(changes
        .done
        .iter()
        .any(|change| change.contains("transcripts, moved from")));
    assert!(!changes.retry);
}
