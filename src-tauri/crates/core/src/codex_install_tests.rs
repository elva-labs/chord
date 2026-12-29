use super::*;
use crate::account::Dirs;
use crate::claude_install::claude_has_hooks;
use crate::hook::tests::{codex_hooks_of, fixture, repository, settings_of, with_daemon};
use crate::hook::{
    test_add_hooks, test_forget, test_install, test_status, test_trust_like, test_uninstall,
};
use crate::scratch::Scratch;
use serde_json::json;

#[test]
fn codex_records_a_folder_s_trust_and_keeps_the_rest_of_the_file() {
    let (home, project) = fixture("codex-trust");
    let config = home.join(".codex").join("config.toml");
    let inner = project.join("src");
    std::fs::create_dir_all(&inner).unwrap();
    assert!(
        !codex_trusts(&config, &project),
        "no configuration, no trust"
    );

    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "# mine\nmodel = \"o3\"\n").unwrap();
    assert!(!codex_trusts(&config, &project));
    codex_trust(&config, &project).unwrap();
    assert!(codex_trusts(&config, &project));
    assert!(
        !codex_trusts(&config, &inner),
        "a folder inside a trusted one that is no repository"
    );
    assert!(!codex_trusts(&config, &home), "nothing above it");

    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.starts_with("# mine\nmodel = \"o3\"\n"), "{text}");
    let document = text.parse::<toml_edit::DocumentMut>().unwrap();
    let key = dunce::canonicalize(&project)
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert_eq!(
        document["projects"][key.as_str()]["trust_level"].as_str(),
        Some("trusted")
    );
    codex_trust(&config, &project).unwrap();
    assert_eq!(std::fs::read_to_string(&config).unwrap(), text, "once");

    // A record that says otherwise is no, and trusting keeps the rest of
    // the folder's table.
    std::fs::write(
        &config,
        format!("[projects.'{key}']\ntrust_level = \"untrusted\"\nnote = 1\n"),
    )
    .unwrap();
    assert!(!codex_trusts(&config, &project));
    codex_trust(&config, &project).unwrap();
    let document = std::fs::read_to_string(&config)
        .unwrap()
        .parse::<toml_edit::DocumentMut>()
        .unwrap();
    assert_eq!(
        document["projects"][key.as_str()]["trust_level"].as_str(),
        Some("trusted")
    );
    assert_eq!(
        document["projects"][key.as_str()]["note"].as_integer(),
        Some(1)
    );

    // A file that is not TOML is left alone.
    std::fs::write(&config, "[[[ half").unwrap();
    assert!(codex_trust(&config, &project).is_err());
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "[[[ half");
}

#[test]
fn codex_is_given_a_folders_trust_for_one_session_under_its_resolved_key() {
    let home = Scratch::new("codex-trust-setting");
    // Windows allows no quote in a file name; its backslashes are
    // what the setting has to escape there.
    let odd = if cfg!(windows) {
        "odd name.d"
    } else {
        "odd \"name\".d"
    };
    let folder = home.join(odd);
    std::fs::create_dir_all(&folder).unwrap();
    let key = codex_keys(&folder).remove(0);
    let setting = codex_trust_setting(&folder);
    let value = setting.strip_prefix("projects=").unwrap();
    let table = format!("projects = {value}")
        .parse::<toml_edit::DocumentMut>()
        .unwrap();
    assert_eq!(
        table["projects"][key.as_str()]["trust_level"].as_str(),
        Some("trusted")
    );
}

#[test]
fn codex_trusts_a_folder_by_its_own_record_then_its_repository_s() {
    let (home, base) = fixture("codex-trust-records");
    let config = home.join(".codex").join("config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let key = |path: &Path| {
        dunce::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .to_string()
    };
    let records = |records: &[(&Path, &str)]| {
        let text: String = records
            .iter()
            .map(|(path, record)| format!("[projects.'{}']\n{record}\n", key(path)))
            .collect();
        std::fs::write(&config, text).unwrap();
    };
    let trusted = "trust_level = \"trusted\"";
    let untrusted = "trust_level = \"untrusted\"";

    // A folder above that is no repository counts for nothing.
    let plain = base.join("plain");
    let child = plain.join("child");
    std::fs::create_dir_all(&child).unwrap();
    records(&[(&plain, trusted)]);
    assert!(codex_trusts(&config, &plain));
    assert!(!codex_trusts(&config, &child));

    // The repository's record covers what is in it, its worktrees too,
    // wherever they are, but not a repository of its own inside it.
    let repo_dir = base.join("repo");
    let sub = repo_dir.join("sub");
    let deeper = sub.join("deeper");
    let nested = repo_dir.join("nested");
    std::fs::create_dir_all(&deeper).unwrap();
    let repo = repository(&repo_dir);
    repository(&nested);
    let inside = repo_dir.join(".claude").join("worktrees").join("w");
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    repo.worktree("w", &inside, None).unwrap();
    let outside = base.join("outside");
    repo.worktree("o", &outside, None).unwrap();
    records(&[(&repo_dir, trusted)]);
    for folder in [&repo_dir, &sub, &deeper, &inside, &outside] {
        assert!(codex_trusts(&config, folder), "{folder:?}");
    }
    assert!(!codex_trusts(&config, &nested));

    // The folder's own record decides, whatever it says.
    records(&[(&repo_dir, trusted), (&sub, untrusted)]);
    assert!(!codex_trusts(&config, &sub));
    records(&[(&repo_dir, trusted), (&sub, "note = 1")]);
    assert!(!codex_trusts(&config, &sub), "a record with no level");
    records(&[(&repo_dir, untrusted), (&sub, trusted)]);
    assert!(codex_trusts(&config, &sub));
    assert!(
        !codex_trusts(&config, &deeper),
        "a folder between is no record"
    );
    records(&[(&sub, trusted)]);
    assert!(!codex_trusts(&config, &deeper));
}

/// A bare repository with one commit and a worktree of it at `tree`.
fn bare_with_worktree(bare: &Path, tree: &Path) {
    let repo = git2::Repository::init_bare(bare).unwrap();
    let empty = repo.treebuilder(None).unwrap().write().unwrap();
    let empty = repo.find_tree(empty).unwrap();
    let signature = git2::Signature::now("workbench", "workbench@example.invalid").unwrap();
    repo.commit(Some("HEAD"), &signature, &signature, "one", &empty, &[])
        .unwrap();
    drop(empty);
    let name = tree.file_name().unwrap().to_str().unwrap();
    repo.worktree(name, tree, None).unwrap();
}

#[test]
fn codex_takes_a_repository_root_only_from_a_worktree_s_main_checkout() {
    let (home, base) = fixture("codex-trust-layouts");
    let config = home.join(".codex").join("config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let trusting = |folders: &[&Path]| {
        let text: String = folders
            .iter()
            .map(|folder| {
                let key = dunce::canonicalize(folder).unwrap();
                format!(
                    "[projects.'{}']\ntrust_level = \"trusted\"\n",
                    key.to_string_lossy()
                )
            })
            .collect();
        std::fs::write(&config, text).unwrap();
    };

    // A worktree of a bare repository whose folder has no `.git` of its
    // own: the folder is no repository root. With a `.git` file naming
    // the bare repository, it is.
    let proj = base.join("proj");
    let feature = proj.join("feature");
    bare_with_worktree(&proj.join(".bare"), &feature);
    trusting(&[&proj]);
    assert!(!codex_trusts(&config, &feature), "no proj/.git");
    std::fs::write(proj.join(".git"), "gitdir: ./.bare\n").unwrap();
    assert!(codex_trusts(&config, &feature), "proj/.git names .bare");
    std::fs::write(proj.join(".git"), "gitdir: ./elsewhere\n").unwrap();
    assert!(!codex_trusts(&config, &feature), "proj/.git names another");

    let w = base.join("w");
    let bwt = w.join("bwt");
    bare_with_worktree(&w.join("bare.git"), &bwt);
    trusting(&[&w]);
    assert!(!codex_trusts(&config, &bwt), "no w/.git");
    std::fs::write(w.join(".git"), "gitdir: bare.git\n").unwrap();
    assert!(codex_trusts(&config, &bwt), "w/.git names bare.git");

    // A checkout whose git directory is kept elsewhere has no repository
    // root, even where that elsewhere is a repository itself; its own
    // record still counts.
    let store = base.join("store");
    let sep = base.join("sep");
    let inside = sep.join("inside");
    std::fs::create_dir_all(&store).unwrap();
    let mut options = git2::RepositoryInitOptions::new();
    options.workdir_path(&sep);
    git2::Repository::init_opts(store.join("sep.git"), &options).unwrap();
    assert!(sep.join(".git").is_file());
    std::fs::create_dir_all(&inside).unwrap();
    trusting(&[&store]);
    assert!(!codex_trusts(&config, &sep), "the folder holding it");
    repository(&store);
    assert!(!codex_trusts(&config, &sep), "a repository holding it");
    trusting(&[&sep]);
    assert!(codex_trusts(&config, &sep), "its own record");
    assert!(!codex_trusts(&config, &inside), "a folder inside it");

    // A submodule is a checkout of that kind too.
    let super2 = base.join("super2");
    let modules = super2.join(".git").join("modules");
    let module = super2.join("m");
    let outer = repository(&super2);
    let url = format!("file://{}", base.join("elsewhere").display());
    let submodule = outer.submodule(&url, Path::new("m"), true).unwrap();
    submodule.open().unwrap();
    assert!(module.join(".git").is_file());
    trusting(&[&modules]);
    assert!(!codex_trusts(&config, &module), "super2/.git/modules");
    trusting(&[&super2]);
    assert!(!codex_trusts(&config, &module), "super2");
    trusting(&[&module]);
    assert!(codex_trusts(&config, &module), "its own record");

    std::fs::write(&config, "").unwrap();
    for folder in [base.path(), &sep, &module, &inside] {
        assert_eq!(
            codex_trust_target(&home, &config, folder),
            dunce::canonicalize(folder).unwrap()
        );
    }
}

#[test]
fn a_worktrees_codex_trust_goes_to_the_home_the_launch_environment_names() {
    let (home, project) = fixture("trust-launch-home");
    let worktree = project.join(".claude").join("worktrees").join("fix");
    std::fs::create_dir_all(&worktree).unwrap();
    let key = |path: &Path| {
        dunce::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .to_string()
    };
    let shell = home.join("shell-codex");
    std::fs::create_dir_all(&shell).unwrap();
    let env = HashMap::from([(
        "CODEX_HOME".to_string(),
        shell.to_string_lossy().to_string(),
    )]);
    let trusting = format!(
        "[projects.'{}']\ntrust_level = \"trusted\"\n",
        key(&project)
    );
    std::fs::write(shell.join("config.toml"), &trusting).unwrap();
    let own = home.join(".codex");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("config.toml"), &trusting).unwrap();

    test_trust_like(&home, &project, &worktree, &[], &env).unwrap();
    assert!(codex_trusts(&shell.join("config.toml"), &worktree));

    // A worktree path may have a decision from an earlier checkout.
    let own_record = format!("{trusting}[projects.'{}']\nnote = 1\n", key(&worktree));
    std::fs::write(shell.join("config.toml"), &own_record).unwrap();
    test_trust_like(&home, &project, &worktree, &[], &env).unwrap();
    assert_eq!(
        std::fs::read_to_string(shell.join("config.toml")).unwrap(),
        own_record
    );
    assert!(
        !codex_trusts(&own.join("config.toml"), &worktree),
        "nothing under the user's own home"
    );
}

#[test]
fn a_codex_config_of_only_the_server_goes_with_it() {
    let (home, project) = fixture("server-only");
    with_daemon(&home);
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(project.join(".codex/config.toml").exists());
    test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(!project.join(".codex/config.toml").exists());
}

// An entry without the approvals the hooks write reads as installed and
// out of date. The next install gives each listed tool its own approval,
// leaving the rest of the file as the user has it, whatever its form,
// and every approval of the user's own as it is. An entry with an
// approval for the whole server is the user's, and is left alone.
#[test]
fn an_older_codex_entry_gets_its_tools_approvals_and_nothing_else() {
    let (home, project) = fixture("codex-approval");
    with_daemon(&home);
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(test_status(&home, &project, &[], &HashMap::new()).installed);

    let daemon = toml_edit::Value::from(daemon_path(&home).to_string_lossy().as_ref());
    let older = |entry: &str| {
        format!(
            "# the user's own\n\
             approval_policy = \"on-request\"\n\n\
             [mcp_servers.chord]\n\
             command = {daemon}\n\
             args = [\"mcp\"]\n{entry}\n\
             [mcp_servers.other] # theirs\n\
             command = \"other\"\n"
        )
    };
    let config = project.join(".codex/config.toml");
    let checked = || test_status(&home, &project, &[], &HashMap::new());
    // The file before is read as installed and out of date, the install
    // makes it the file after, and it is then up to date and stays so.
    let brought = |before: &str, after: &str| {
        std::fs::write(&config, before).unwrap();
        let was = checked();
        assert!(was.installed && was.outdated, "{before}");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), after);
        let now = checked();
        assert!(now.installed && !now.outdated, "{after}");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), after);
    };
    // A file with nothing of the hooks' to bring up to date reads as
    // current, and the install leaves it as it is.
    let left = |file: &str| {
        std::fs::write(&config, file).unwrap();
        let was = checked();
        assert!(was.installed && !was.outdated, "{file}");
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), file);
    };
    // The approvals the hooks write, as dotted keys under `prefix`,
    // leaving out the tools in `but`.
    let approvals = |prefix: &str, but: &[&str]| -> String {
        RUN_UNASKED
            .iter()
            .filter(|tool| !but.contains(tool))
            .map(|tool| format!("{prefix}{tool}.approval_mode = \"approve\"\n"))
            .collect()
    };
    let approve = approvals("tools.", &[]);
    // From before there were approvals.
    brought(&older(""), &older(&approve));

    // An approval for the whole server is the user's, whatever it says,
    // and the entry is left as it is, run after run.
    for mode in ["approve", "prompt", "writes", "auto"] {
        left(&older(&format!(
            "default_tools_approval_mode = \"{mode}\"\n"
        )));
    }
    // So does a tool's own, listed or not, and the rest are added.
    let theirs = "tools.notify.approval_mode = \"prompt\"\n\
                  tools.git_commit.approval_mode = \"approve\"\n";
    brought(
        &older(theirs),
        &older(&format!("{theirs}{}", approvals("tools.", &["notify"]))),
    );
    left(&older(&format!(
        "{theirs}{}",
        approvals("tools.", &["notify"])
    )));

    // Line breaks of a carriage return and a line feed, and a byte
    // order mark, are written back as they were.
    let crlf = |text: &str| text.replace('\n', "\r\n");
    brought(&crlf(&older("")), &crlf(&older(&approve)));
    brought(
        &format!("\u{feff}{}", older("")),
        &format!("\u{feff}{}", older(&approve)),
    );

    // A table of servers the user wrote out keeps its header and the
    // comment above it, with or without the entry in it yet.
    let header = format!(
        "model = \"o3\"\n\n\
         # My MCP servers, keep this comment\n\
         [mcp_servers]\n\n\
         [mcp_servers.chord]\n\
         command = {daemon}\n\
         args = [\"mcp\"]\n"
    );
    brought(&header, &format!("{header}{approve}"));
    let empty = "model = \"o3\"\n\n# My MCP servers, keep this comment\n[mcp_servers]\n";
    std::fs::write(&config, empty).unwrap();
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        format!(
            "{empty}\n[mcp_servers.chord]\ncommand = {daemon}\n\
             args = [\"mcp\"]\n{approve}"
        )
    );

    // Dotted keys, at the top and under the servers' header.
    let dotted = format!(
        "mcp_servers.chord.command = {daemon}\n\
         mcp_servers.chord.args = [\"mcp\"]\n"
    );
    brought(
        &dotted,
        &format!("{dotted}{}", approvals("mcp_servers.chord.tools.", &[])),
    );
    let under = format!(
        "[mcp_servers]\n\
         chord.command = {daemon}\n\
         chord.args = [\"mcp\"]\n"
    );
    brought(
        &under,
        &format!("{under}{}", approvals("chord.tools.", &[])),
    );

    // A tool's approval the user wrote under a header of its own: the
    // others go under headers of their own beside it.
    let headed = format!(
        "{}\n[mcp_servers.chord.tools.notify]\napproval_mode = \"prompt\"\n",
        older("").trim_end()
    );
    let headers: String = RUN_UNASKED
        .iter()
        .filter(|tool| **tool != "notify")
        .map(|tool| format!("\n[mcp_servers.chord.tools.{tool}]\napproval_mode = \"approve\"\n"))
        .collect();
    brought(&headed, &format!("{headed}{headers}"));

    // An entry the user wrote inline gains it inline, a comment inside
    // it kept.
    // The approvals as dotted keys inside an inline table.
    let inline_approvals: String = RUN_UNASKED
        .iter()
        .map(|tool| format!(", tools.{tool}.approval_mode = \"approve\""))
        .collect();
    brought(
        &format!("[mcp_servers]\nchord = {{ command = {daemon}, args = [\"mcp\"] }}\n"),
        &format!(
            "[mcp_servers]\nchord = {{ command = {daemon}, args = [\"mcp\"]{inline_approvals} }}\n"
        ),
    );
    std::fs::write(
        &config,
        format!(
            "[mcp_servers]\nchord = {{ command = {daemon}, args = [\n  \"mcp\", # the subcommand\n] }}\n"
        ),
    )
    .unwrap();
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    let written = std::fs::read_to_string(&config).unwrap();
    assert!(written.contains("# the subcommand"), "{written}");
    assert!(written.contains(&inline_approvals), "{written}");

    // So do servers the user wrote inline, the entry in them or not; the
    // install can write to them, so they are never read as out of date
    // with no way to bring them up to date.
    brought(
        &format!("mcp_servers = {{ chord = {{ command = {daemon}, args = [\"mcp\"] }} }}\n"),
        &format!(
            "mcp_servers = {{ chord = {{ command = {daemon}, args = [\"mcp\"]{inline_approvals} }} }}\n"
        ),
    );
    let inline_servers = "mcp_servers = { other = { command = \"other\" } }\n";
    std::fs::write(&config, inline_servers).unwrap();
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        format!(
            "mcp_servers = {{ other = {{ command = \"other\" }}, chord = {{ command = {daemon}, \
             args = [\"mcp\"]{inline_approvals} }} }}\n"
        )
    );
    test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
    let written = std::fs::read_to_string(&config).unwrap();
    let document = written.parse::<toml_edit::DocumentMut>().unwrap();
    assert!(document["mcp_servers"].get("chord").is_none(), "{written}");
    assert_eq!(
        document["mcp_servers"]["other"]["command"].as_str(),
        Some("other")
    );

    // Servers that are not a table at all cannot be written to, and are
    // not read as out of date either.
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    std::fs::write(&config, "mcp_servers = 3\n").unwrap();
    let was = checked();
    assert!(was.installed && !was.outdated);
    assert!(test_install(&home, &project, &[], &HashMap::new()).is_err());
}

// Taking the hooks away takes their entry out of a servers table the
// user wrote and leaves the table's header and the comment above it,
// so the file is as it was before the install.
#[test]
fn removing_the_codex_entry_keeps_the_user_s_servers_header() {
    let (home, project) = fixture("codex-header");
    with_daemon(&home);
    let config = project.join(".codex/config.toml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    for theirs in [
        "model = \"o3\"\n\n# My MCP servers, keep this comment\n[mcp_servers]\n",
        "# My MCP servers, keep this comment\r\n[mcp_servers]\r\n",
    ] {
        std::fs::write(&config, theirs).unwrap();
        test_install(&home, &project, &[], &HashMap::new()).unwrap();
        assert!(std::fs::read_to_string(&config)
            .unwrap()
            .contains("[mcp_servers.chord]"));
        test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), theirs);
    }
    // A table the hooks made goes with their entry, and the file too
    // when nothing else is in it.
    std::fs::remove_file(&config).unwrap();
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(!config.exists());
}

#[test]
fn uninstalling_takes_the_session_hooks_too_and_an_empty_codex_file_with_them() {
    let (home, project) = fixture("sessions-off");
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
    assert!(settings_of(&project).get("hooks").is_none());
    assert!(!codex_hooks_path(&project).exists());
    assert!(!test_status(&home, &project, &[], &HashMap::new()).installed);
}

#[test]
fn leaves_someone_elses_codex_hooks_alone() {
    let (home, project) = fixture("codex-theirs");
    std::fs::create_dir_all(project.join(".codex")).unwrap();
    std::fs::write(
        codex_hooks_path(&project),
        r#"{"description":"mine","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}]}}"#,
    )
    .unwrap();
    test_install(&home, &project, &[], &HashMap::new()).unwrap();
    let hooks = codex_hooks_of(&project);
    assert_eq!(hooks["hooks"]["Stop"].as_array().unwrap().len(), 2);
    test_uninstall(&home, &project, &[], &HashMap::new()).unwrap();
    let hooks = codex_hooks_of(&project);
    assert_eq!(hooks["description"], "mine");
    assert_eq!(hooks["hooks"]["Stop"].as_array().unwrap().len(), 1);
    assert_eq!(hooks["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
}

/// The hash Codex files a hook's trust under. The algorithm matches the
/// hashes Codex 0.173.0 wrote when a user trusted Chord's hooks in its
/// review; these are its answers for a home of `/home/ada`.
#[test]
fn codex_trusts_a_hook_by_the_hash_it_gives_it() {
    let session = "mkdir -p '/home/ada/.chord' && cat >> '/home/ada/.chord/sessions.jsonl'";
    assert_eq!(
        codex_hook_hash("stop", session),
        "sha256:038d04a626b4701274ca18c7a6fb86a5633c25eebdf602daf53d9518d0a00f1e"
    );
    assert_eq!(
        codex_hook_hash("permission_request", session),
        "sha256:605f3002b0ec34116e354f6434a9f7f7b1c56ec8e0aeb02e00e36307e65d7b6a"
    );
    assert_eq!(
        codex_hook_hash("user_prompt_submit", session),
        "sha256:a2ad299d6c581bbee2796859c07faafae713e8cc2ae0291fe63b9dabcd374417"
    );
}

/// An install gives each account whose Codex directory is there the
/// trust of the hooks Chord wrote, at the place each holds in the
/// hooks file, and none to the user's own hook or to Chord's command
/// with a setting the user added. Until then the status says the hooks
/// are untrusted, and so out of date. The command the user changed
/// keeps the status untrusted, but not out of date, since no install
/// trusts it.
#[test]
fn an_install_trusts_only_the_codex_hooks_chord_wrote() {
    let (home, project) = fixture("codex-hook-trust");
    let accounts = [
        Dirs::each(&[("codex", "~/codex-work")]),
        Dirs::each(&[("codex", "~/codex-never")]),
    ];
    let none = HashMap::new();
    let codex = home.join(".codex/config.toml");
    std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
    std::fs::write(&codex, "# mine\nmodel = \"o3\"\n").unwrap();
    std::fs::create_dir_all(home.join("codex-work")).unwrap();
    let session = activity_command(&home);
    std::fs::create_dir_all(project.join(".codex")).unwrap();
    std::fs::write(
        codex_hooks_path(&project),
        json!({"hooks": {
            "Stop": [{"hooks": [{"type": "command", "command": "echo mine"}]}],
            "PermissionRequest": [
                {"hooks": [{"type": "command", "command": session, "timeout": 5}]}
            ],
        }})
        .to_string(),
    )
    .unwrap();

    test_install(&home, &project, &accounts, &none).unwrap();

    let file = Path::new(&codex_keys(&project).remove(0))
        .join(".codex")
        .join("hooks.json");
    let key = |place: &str| format!("{}:{place}", file.display());
    let trusted = |config: &Path| -> Vec<(String, String)> {
        let text = std::fs::read_to_string(config).unwrap();
        let document: toml_edit::DocumentMut = text.parse().unwrap();
        let mut found: Vec<(String, String)> = document["hooks"]["state"]
            .as_table()
            .unwrap()
            .iter()
            .filter(|(held, _)| held.starts_with(&key("")))
            .map(|(held, entry)| {
                let hash = entry["trusted_hash"].as_str().unwrap().to_string();
                (held.to_string(), hash)
            })
            .collect();
        found.sort();
        found
    };
    let mut expected = vec![
        (key("stop:1:0"), codex_hook_hash("stop", &session)),
        (
            key("user_prompt_submit:0:0"),
            codex_hook_hash("user_prompt_submit", &session),
        ),
    ];
    expected.sort();
    assert_eq!(trusted(&codex), expected);
    assert_eq!(trusted(&home.join("codex-work/config.toml")), expected);
    assert!(!home.join("codex-never").exists());
    let text = std::fs::read_to_string(&codex).unwrap();
    assert!(text.starts_with("# mine\nmodel = \"o3\"\n"), "{text}");
    let status = test_status(&home, &project, &accounts, &none);
    assert!(status.installed && status.untrusted && !status.outdated);

    std::fs::write(&codex, "model = \"o3\"\n").unwrap();
    let status = test_status(&home, &project, &accounts, &none);
    assert!(status.installed && status.untrusted && status.outdated);
    let status = test_install(&home, &project, &accounts, &none).unwrap();
    assert!(status.untrusted && !status.outdated);
}

/// The keys of the Codex hook trust a config holds for a folder's hooks
/// file, with their hashes, in order.
fn hook_trust_in(config: &Path, folder: &Path) -> Vec<(String, String)> {
    let file = Path::new(&codex_keys(folder).remove(0))
        .join(".codex")
        .join("hooks.json");
    let prefix = format!("{}:", file.display());
    let text = std::fs::read_to_string(config).unwrap_or_default();
    let document: toml_edit::DocumentMut = text.parse().unwrap();
    let mut found: Vec<(String, String)> = document
        .get("hooks")
        .and_then(|hooks| hooks.get("state"))
        .and_then(|state| state.as_table_like())
        .into_iter()
        .flat_map(|state| state.iter())
        .filter_map(|(key, entry)| {
            let place = key.strip_prefix(&prefix)?.to_string();
            Some((place, entry["trusted_hash"].as_str()?.to_string()))
        })
        .collect();
    found.sort();
    found
}

/// An install changes only the trust entries of Chord's hooks in a
/// Codex config. Another hook's entry keeps its own settings, its
/// comments and its place, hooks the user defined in the config are
/// left as written, and an entry of Chord's whose hash is no longer the
/// hook's is changed where it stands, its other settings kept. A
/// reinstall after Chord's hooks change, here the daemon's prompt hook
/// going in, adds that hook's entry and repeats none.
#[test]
fn an_install_changes_only_the_trust_of_chord_s_codex_hooks() {
    let (home, project) = fixture("codex-hook-trust-kept");
    let none = HashMap::new();
    let codex = home.join(".codex/config.toml");
    std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
    let file = Path::new(&codex_keys(&project).remove(0))
        .join(".codex")
        .join("hooks.json");
    let stop = format!("{}:stop:0:0", file.display());
    let before = format!(
        "# mine\nmodel = \"o3\"\n\n[[hooks.Stop]]\n[[hooks.Stop.hooks]]\ntype = \"command\"\ncommand = \"echo user\"\n\n# the other one\n[hooks.state.\"/other/.codex/hooks.json:stop:0:0\"]\nenabled = false # off\n\n[hooks.state.'{stop}']\nenabled = true # kept\ntrusted_hash = \"sha256:old\"\n\n[mcp_servers.other]\ncommand = \"other\"\n"
    );
    std::fs::write(&codex, &before).unwrap();

    test_install(&home, &project, &[], &none).unwrap();

    let session = activity_command(&home);
    let text = std::fs::read_to_string(&codex).unwrap();
    let expected_head = before.replace(
        "trusted_hash = \"sha256:old\"",
        &format!("trusted_hash = \"{}\"", codex_hook_hash("stop", &session)),
    );
    let (head, _) = expected_head.split_once("[mcp_servers.other]").unwrap();
    assert!(text.starts_with(head), "{text}");
    assert!(
        text.contains("[mcp_servers.other]\ncommand = \"other\"\n"),
        "{text}"
    );
    assert_eq!(
        hook_trust_in(&codex, &project),
        [
            (
                "permission_request:0:0".to_string(),
                codex_hook_hash("permission_request", &session)
            ),
            ("stop:0:0".to_string(), codex_hook_hash("stop", &session)),
            (
                "user_prompt_submit:0:0".to_string(),
                codex_hook_hash("user_prompt_submit", &session)
            ),
        ]
    );

    let daemon = daemon_path(&home);
    std::fs::create_dir_all(daemon.parent().unwrap()).unwrap();
    std::fs::write(&daemon, "").unwrap();
    let status = test_install(&home, &project, &[], &none).unwrap();
    assert!(!status.untrusted, "{status:?}");
    let trust = hook_trust_in(&codex, &project);
    assert_eq!(
        trust,
        [
            (
                "permission_request:0:0".to_string(),
                codex_hook_hash("permission_request", &session)
            ),
            ("stop:0:0".to_string(), codex_hook_hash("stop", &session)),
            (
                "user_prompt_submit:0:0".to_string(),
                codex_hook_hash("user_prompt_submit", &session)
            ),
            (
                "user_prompt_submit:1:0".to_string(),
                codex_hook_hash("user_prompt_submit", &reports_command(&home))
            ),
        ]
    );
    let text = std::fs::read_to_string(&codex).unwrap();
    let tables: Vec<String> = text
        .lines()
        .filter_map(|line| line.strip_prefix("[hooks.state.")?.strip_suffix(']'))
        .map(|key| key.parse::<toml_edit::Key>().unwrap().get().to_string())
        .collect();
    for (place, _) in &trust {
        let key = format!("{}:{place}", file.display());
        let count = tables.iter().filter(|table| **table == key).count();
        assert_eq!(count, 1, "{key} in {text}");
    }
}

/// A Codex config Chord cannot change, one that is not TOML or one
/// whose hooks are an inline table, is left as it is while every other
/// account's is given the trust and the rest of the install goes on.
/// The install then fails, saying that Codex will not run the hooks
/// until they are trusted and naming each config left alone, and the
/// status says the hooks are untrusted.
#[test]
fn a_codex_config_chord_cannot_change_is_named_and_the_rest_installed() {
    let (home, project) = fixture("codex-hook-trust-bad");
    let accounts = [
        Dirs::each(&[("codex", "~/codex-inline")]),
        Dirs::each(&[("codex", "~/codex-good")]),
    ];
    let none = HashMap::new();
    let broken = home.join(".codex").join("config.toml");
    let inline = home.join("codex-inline").join("config.toml");
    let good = home.join("codex-good").join("config.toml");
    for (config, text) in [
        (&broken, "model = [[[\n"),
        (&inline, "hooks = { state = {} }\n"),
        (&good, "model = \"o3\"\n"),
    ] {
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(config, text).unwrap();
    }

    let error = test_install(&home, &project, &accounts, &none).unwrap_err();

    assert!(
        error.contains("Codex will not run Chord's hooks")
            && error.contains("until they are trusted"),
        "{error}"
    );
    for config in [&broken, &inline] {
        assert!(error.contains(&config.display().to_string()), "{error}");
    }
    assert!(!error.contains(&good.display().to_string()), "{error}");
    assert_eq!(std::fs::read_to_string(&broken).unwrap(), "model = [[[\n");
    assert_eq!(
        std::fs::read_to_string(&inline).unwrap(),
        "hooks = { state = {} }\n"
    );
    assert_eq!(hook_trust_in(&good, &project).len(), 3);
    assert!(claude_has_hooks(&home, &project), "the rest went in");
    let status = test_status(&home, &project, &accounts, &none);
    assert!(status.installed && status.untrusted && status.outdated);
}

/// Forgetting a worktree takes the trust of its hooks out of each
/// account's Codex config, and leaves every other entry.
#[test]
fn forgetting_a_worktree_takes_its_codex_hook_trust_away() {
    let (home, tree) = fixture("codex-hook-trust-forget");
    let other = Scratch::new("hook-codex-hook-trust-forget-other");
    let accounts = [Dirs::each(&[("codex", "~/codex-work")])];
    let none = HashMap::new();
    let ctx = InstallCtx {
        home: &home,
        accounts: &accounts,
        env: &none,
    };
    let configs = [
        home.join(".codex/config.toml"),
        home.join("codex-work/config.toml"),
    ];
    for config in &configs {
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(config, "# mine\nmodel = \"o3\"\n").unwrap();
    }
    for folder in [&tree, &other] {
        test_add_hooks(&ctx, folder, &[]).unwrap();
    }
    for config in &configs {
        assert_eq!(hook_trust_in(config, &tree).len(), 3);
    }

    test_forget(&home, &tree, &accounts, &none).unwrap();

    for config in &configs {
        assert!(hook_trust_in(config, &tree).is_empty());
        assert_eq!(hook_trust_in(config, &other).len(), 3);
        let text = std::fs::read_to_string(config).unwrap();
        assert!(text.starts_with("# mine\nmodel = \"o3\"\n"), "{text}");
    }
}

/// A hook running Chord's command that the user changed gets no trust
/// from Chord, and the status says it is untrusted, though not out of
/// date, until the user trusts it as it now stands: while there is no
/// trust for it, or the trust is the hash of the hook as Chord wrote
/// it. Trust by the hash Codex gives the changed hook counts.
#[test]
fn a_chord_hook_the_user_changed_is_untrusted_until_trusted_as_it_stands() {
    let (home, project) = fixture("codex-hook-trust-edited");
    let none = HashMap::new();
    let codex = home.join(".codex/config.toml");
    std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
    std::fs::write(&codex, "").unwrap();
    let session = activity_command(&home);
    std::fs::create_dir_all(project.join(".codex")).unwrap();
    let edited = json!({"hooks": [{"type": "command", "command": session, "timeout": 5}]});
    std::fs::write(
        codex_hooks_path(&project),
        json!({"hooks": {"Stop": [edited]}}).to_string(),
    )
    .unwrap();
    test_install(&home, &project, &[], &none).unwrap();
    let file = Path::new(&codex_keys(&project).remove(0))
        .join(".codex")
        .join("hooks.json");
    let key = format!("{}:stop:0:0", file.display());
    assert!(
        !hook_trust_in(&codex, &project)
            .iter()
            .any(|(place, _)| place == "stop:0:0"),
        "no trust for the changed hook"
    );
    let with = |hash: &str| {
        let mut document: toml_edit::DocumentMut =
            std::fs::read_to_string(&codex).unwrap().parse().unwrap();
        document["hooks"]["state"][&key] = toml_edit::table();
        document["hooks"]["state"][&key]["trusted_hash"] = toml_edit::value(hash);
        std::fs::write(&codex, document.to_string()).unwrap();
        test_status(&home, &project, &[], &none)
    };
    let unasked = test_status(&home, &project, &[], &none);
    assert!(unasked.untrusted && !unasked.outdated, "{unasked:?}");
    let before_the_change = with(&codex_hook_hash("stop", &session));
    assert!(before_the_change.untrusted && !before_the_change.outdated);
    let as_it_stands = codex_command_hash("stop", &session, 5, false);
    assert_eq!(
        codex_group_hash("stop", &edited).as_deref(),
        Some(&*as_it_stands)
    );
    let trusted = with(&as_it_stands);
    assert!(!trusted.untrusted && !trusted.outdated, "{trusted:?}");
}

#[test]
fn the_run_hook_denies_only_held_bash_commands_and_records_the_refusal() {
    let (home, _dir) = crate::run::tests::started("codex-hold", crate::team::QUICK_FIX, &[]);
    let registry = crate::adapter::test_registry();
    let answer = |name: &str, command: &str| {
        hold_answer(
            registry,
            &home,
            "lead",
            &json!({
                "hook_event_name":"PreToolUse","tool_name":name,"tool_input":{"command":command}
            }),
        )
    };
    crate::run::turn_began(&home, "lead");
    assert!(answer("Bash", "npm run check").is_none());
    assert!(answer("Read", "git push").is_none());
    assert!(crate::run::stopping(registry, &home, "lead").hold.is_none());
    for command in [
        "git push --no-verify",
        "gh pr create --fill",
        "gh pr merge 1",
    ] {
        let response = answer("Bash", command).unwrap();
        let decision = &response["hookSpecificOutput"];
        assert_eq!(decision["permissionDecision"], "deny");
        assert_eq!(
            decision["permissionDecisionReason"],
            crate::run::command_held(registry, &home, "lead", command).unwrap()
        );
    }
    assert!(crate::run::stopping(registry, &home, "lead").hold.is_some());
    crate::run::tests::waived(&home, 1, "Checked it.").unwrap();
    assert!(answer("Bash", "git push").is_none());
}

#[test]
fn codex_run_hook_trust_is_scoped_to_the_session_command() {
    let [hook, trust] = run_hook_settings(Path::new("/opt/Chord Tools/chord-remote"));
    let parsed = hook.parse::<toml_edit::DocumentMut>().unwrap();
    let group = &parsed["hooks"]["PreToolUse"][0];
    assert_eq!(group["matcher"].as_str(), Some("^Bash$"));
    assert_eq!(
        group["hooks"][0]["command"].as_str(),
        Some("'/opt/Chord Tools/chord-remote' codex-hold")
    );
    let parsed = trust.parse::<toml_edit::DocumentMut>().unwrap();
    assert!(
        parsed["hooks"]["state"]["/<session-flags>/config.toml:pre_tool_use:0:0"]["trusted_hash"]
            .is_str()
    );
    assert!(
        trust.contains("572f6dd1b1e14f4590ca9c27e352860d56e7b734999d2620b7ef79519a734c79"),
        "{trust}"
    );
}

#[test]
#[cfg(unix)]
fn copying_worktree_trust_preserves_either_spelling() {
    let home = Scratch::new("trust-alias");
    let config = home.join("config.toml");
    let tree = home.join("tree");
    std::fs::create_dir(&tree).unwrap();
    let tree = dunce::canonicalize(tree).unwrap();
    let alias = home.join("link");
    std::os::unix::fs::symlink(&tree, &alias).unwrap();
    for (record, to) in [(&alias, &tree), (&tree, &alias)] {
        let initial = format!(
            "[projects.repo]\ntrust_level='trusted'\n[projects.'{}']\ntrust_level='untrusted'\n",
            record.display()
        );
        std::fs::write(&config, &initial).unwrap();
        trust_codex(&config, "repo", to.to_str().unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(&config).unwrap(), initial);
    }
}

#[test]
fn windows_worktree_trust_prefers_lowercase_then_the_first_ascii_match() {
    let mut doc = r#"[projects.'C:\REPO']
trust_level='untrusted'
[projects.'C:\Repo']
trust_level='trusted'
"#
    .parse::<toml_edit::DocumentMut>()
    .unwrap();
    let key = |doc: &toml_edit::DocumentMut| lookup_key(doc, r"C:\Repo", true);
    assert_eq!(key(&doc).unwrap(), r"C:\REPO");
    doc["projects"][r"c:\repo"] = toml_edit::table();
    assert_eq!(key(&doc).unwrap(), r"c:\repo");
    assert_eq!(lookup_key(&doc, r"C:\Repo", false).unwrap(), r"C:\Repo");
}

#[cfg(windows)]
#[test]
fn exact_trust_updates_the_lowercase_record_codex_uses() {
    let home = Scratch::new("codex-lower");
    let config = home.join("config.toml");
    let folder = home.join("Project");
    std::fs::create_dir(&folder).unwrap();
    let folder = dunce::canonicalize(folder).unwrap();
    let lower = folder.to_str().unwrap().to_ascii_lowercase();
    let key = serde_json::Value::String(lower).to_string();
    std::fs::write(
        &config,
        format!("[projects.{key}]\ntrust_level='untrusted'\n"),
    )
    .unwrap();
    record_exact(&config, &folder, &mut || Ok(())).unwrap();
    assert!(codex_trusts(&config, &folder));
}
