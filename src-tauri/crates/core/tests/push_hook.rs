//! Exercise Git's hook discovery and the installed helper across a live waiver.
use chord_core::{adapter::Registry, push_hook, run, scratch::Scratch, team};
use std::{collections::HashMap, fs, path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn push_waits_for_a_live_waiver_then_runs_the_original_hook() {
    let home = Scratch::new("push-home");
    let repo = Scratch::new("push-work");
    let remote = Scratch::new("push-target");
    git(&remote, &["init", "--bare"]);
    git(&repo, &["init", "-b", "main"]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "test: start",
        ],
    );
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let team = team::shipped()
        .into_iter()
        .find(|t| t.name == team::QUICK_FIX)
        .unwrap();
    run::begin(&Registry::default(), &home, "lead", &team, &repo, false).unwrap();
    let hooks = repo.join(".git/own hooks");
    fs::create_dir_all(&hooks).unwrap();
    script(
        &hooks.join("pre-push"),
        r#"printf '%s\n' "$@" > .git/args
cat > .git/refs-seen"#,
    );
    script(&hooks.join("pre-commit"), "exit 23");
    let vars = HashMap::from([
        ("GIT_CONFIG_COUNT".into(), "1".into()),
        ("GIT_CONFIG_KEY_0".into(), "core.hooksPath".into()),
        ("GIT_CONFIG_VALUE_0".into(), ".git/own hooks".into()),
    ]);
    let command = || {
        let mut cmd = Command::new("git");
        cmd.current_dir(&repo)
            .envs(&vars)
            .env("CHORD_SESSION", "lead");
        push_hook::install(
            &mut cmd,
            &vars,
            &home,
            Path::new(env!("CARGO_BIN_EXE_chord-remote")),
        )
        .unwrap();
        cmd
    };
    let mut push = command();
    push.args(["push", "origin", "main"]);
    let held = push.output().unwrap();
    assert!(
        !held.status.success()
            && String::from_utf8_lossy(&held.stderr).contains("Handing over is held"),
        "{held:?}"
    );
    assert!(!repo.join(".git/args").exists());
    assert_eq!(git(&remote, &["for-each-ref", "refs/heads"]), "");
    let seen = run::state(&home, "lead").unwrap().unwrap().seen();
    run::waive(&home, "lead", 1, "Checked it", &seen).unwrap();
    #[cfg(unix)]
    let restore = {
        use std::os::unix::fs::PermissionsExt;
        let dir = run::folder(&home);
        let db = dir.join(run::FILE);
        fs::set_permissions(&db, fs::Permissions::from_mode(0o400)).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        move || {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
            fs::set_permissions(db, fs::Permissions::from_mode(0o600)).unwrap();
        }
    };
    let allowed = push.output().unwrap();
    #[cfg(unix)]
    restore();
    assert!(allowed.status.success(), "{allowed:?}");
    assert_eq!(git(&remote, &["rev-parse", "main"]), head);
    assert_eq!(
        fs::read_to_string(repo.join(".git/args")).unwrap(),
        format!(
            "origin\n{}\n",
            git(&repo, &["remote", "get-url", "--push", "origin"])
        )
    );
    assert_eq!(
        fs::read_to_string(repo.join(".git/refs-seen")).unwrap(),
        format!(
            "refs/heads/main {head} refs/heads/main {}\n",
            "0".repeat(head.len())
        )
    );
    assert_eq!(
        command()
            .args(["hook", "run", "pre-commit"])
            .status()
            .unwrap()
            .code(),
        Some(23)
    );

    script(
        &hooks.join("post-merge"),
        r#"git config --get wrapper.setting"#,
    );
    let wrapped = command()
        .env("GIT_CONFIG_COUNT", "3")
        .env("GIT_CONFIG_KEY_2", "wrapper.setting")
        .env("GIT_CONFIG_VALUE_2", "after Chord")
        .args(["hook", "run", "post-merge"])
        .output()
        .unwrap();
    assert!(wrapped.status.success(), "{wrapped:?}");
    assert!(
        String::from_utf8_lossy(&wrapped.stderr).contains("after Chord"),
        "{wrapped:?}"
    );
    #[cfg(unix)]
    {
        fs::write(hooks.join("post-commit"), "exit 1").unwrap();
        let ignored = command()
            .args(["hook", "run", "post-commit"])
            .output()
            .unwrap();
        assert!(
            ignored.status.success()
                && String::from_utf8_lossy(&ignored.stderr).contains("was ignored"),
            "{ignored:?}"
        );
    }

    // A changed tree holds again. Ending the run releases the same process
    // environment, including when Git uses the default hook directory.
    fs::write(repo.join("work"), "new work").unwrap();
    let mut plain = Command::new("git");
    plain
        .current_dir(&repo)
        .env("CHORD_SESSION", "lead")
        .args(["push", "origin", "main"]);
    push_hook::install(
        &mut plain,
        &HashMap::new(),
        &home,
        Path::new(env!("CARGO_BIN_EXE_chord-remote")),
    )
    .unwrap();
    let default = repo.join(".git/hooks");
    fs::create_dir_all(&default).unwrap();
    script(
        &default.join("pre-push"),
        "echo repository-refusal >&2\nexit 1",
    );
    let held = plain.output().unwrap();
    assert!(
        String::from_utf8_lossy(&held.stderr).contains("held"),
        "{held:?}"
    );
    assert!(run::end(&home, "lead").unwrap());
    let refused = plain.output().unwrap();
    assert!(
        !refused.status.success()
            && String::from_utf8_lossy(&refused.stderr).contains("repository-refusal"),
        "{refused:?}"
    );
}

#[test]
fn the_hook_checks_the_git_directory_even_from_an_outside_checkout() {
    let home = Scratch::new("git-dir-home");
    let repo = Scratch::new("git-dir-work");
    let out = Scratch::new("git-dir-outside");
    let remote = Scratch::new("git-dir-target");
    let linked = Scratch::new("git-dir-linked");
    git(&remote, &["init", "--bare"]);
    for r in [&repo, &out] {
        git(r, &["init", "-b", "main"]);
        git(
            r,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.com",
                "commit",
                "--allow-empty",
                "-m",
                "start",
            ],
        );
    }
    let team = team::shipped()
        .into_iter()
        .find(|t| t.name == team::QUICK_FIX)
        .unwrap();
    run::begin(&Registry::default(), &home, "lead", &team, &repo, false).unwrap();
    fs::write(repo.join("work"), "work").unwrap();
    git(&repo, &["add", "-A"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-m",
            "work",
        ],
    );
    git(
        &repo,
        &["worktree", "add", "-b", "linked", linked.to_str().unwrap()],
    );
    let check = |cwd: &Path, git_dir: Option<&Path>, work_tree: Option<&Path>, held: bool| {
        let mut cmd = Command::new("git");
        cmd.current_dir(&repo)
            .env("CHORD_SESSION", "lead")
            .arg("-C")
            .arg(cwd);
        if let Some(dir) = git_dir {
            cmd.arg(format!("--git-dir={}", dir.display()));
        }
        if let Some(tree) = work_tree {
            cmd.env("GIT_WORK_TREE", tree);
        }
        push_hook::install(
            &mut cmd,
            &HashMap::new(),
            &home,
            Path::new(env!("CARGO_BIN_EXE_chord-remote")),
        )
        .unwrap();
        let result = cmd
            .arg("push")
            .arg(&*remote)
            .arg("HEAD:refs/heads/sent")
            .output()
            .unwrap();
        assert_eq!(result.status.success(), !held, "{cmd:?} {result:?}");
        if held {
            assert!(
                String::from_utf8_lossy(&result.stderr).contains("Handing over is held"),
                "{result:?}"
            );
        }
    };
    check(&repo, None, None, true);
    check(&out, Some(&repo.join(".git")), None, true);
    let relative = Path::new("..").join(repo.file_name().unwrap()).join(".git");
    check(&out, Some(&relative), None, true);
    check(&repo, None, Some(&out), true);
    check(&linked, None, Some(&out), true);
    check(&out, Some(&linked.join(".git")), None, true);
    check(&out, None, None, false);
}
