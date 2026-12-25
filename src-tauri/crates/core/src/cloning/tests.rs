use super::*;
use std::fs;

#[test]
fn addresses_keep_the_given_transport_and_reject_local_paths_and_helpers() {
    for bad in [
        "-foo/repo",
        "ext::sh",
        "foo::address",
        "file:///tmp/x",
        "/tmp/x",
        "./x",
        "../x",
        "~/x",
        "C:/x",
        "C:\\dir",
        "git://host/repo",
        "https://u:p@host/x",
        "ssh://u%3Ap@host/x",
        "git@-option:repo",
        "ssh://host/a%0ab",
        "a/b\n",
        "https://host/foo?token=bad",
        "https://host/../x",
    ] {
        assert!(address::parse(bad).is_err(), "{bad}");
    }
    for (url, first) in [
        ("team/demo", None),
        ("git@github.com:team/demo.git", Some("ssh")),
        ("ssh://git@github.com/team/demo", Some("ssh")),
        ("https://github.com/team/demo.git", Some("https")),
    ] {
        let a = address::parse(url).unwrap();
        assert_eq!(a.remote, "github.com/team/demo");
        assert_eq!(a.first.as_deref(), first);
    }
    let a = address::known("git@forge.test/~/team/X.git").unwrap();
    assert_eq!(a.ssh, "ssh://git@forge.test/~/team/X.git");
    assert_eq!(a.https, "https://forge.test/team/X.git");
}

#[test]
fn only_new_folder_names_and_matching_repository_roots() {
    crate::scratch::isolate();
    for bad in [
        ".", "..", "", "a/b", "a\\b", "a\nb", "NUL", "COM1.log", "x:stream", ".. ",
    ] {
        assert!(folder_name(bad).is_err());
    }
    let tmp = tempfile::tempdir().unwrap();
    let dest = destination(tmp.path(), "demo").unwrap();
    let remote = "github.com/team/demo";
    assert_eq!(target(&dest, remote).unwrap(), "absent");
    let repo = git2::Repository::init(&dest).unwrap();
    repo.remote("origin", "git@github.com:team/demo.git")
        .unwrap();
    assert_eq!(target(&dest, remote).unwrap(), "same");
    assert_eq!(target(&dest, "github.com/team/other").unwrap(), "other");
    fs::create_dir(dest.join("sub")).unwrap();
    assert_eq!(target(&dest.join("sub"), remote).unwrap(), "other");
}

#[test]
fn credentials_and_verbose_ssh_output_stay_local() {
    let words=check::diagnostic("debug1: identity file hidden\nfatal: https://hidden:pass@host/path?token=hidden\nAuthorization: Bearer hidden\nremote: Repository not found.");
    assert!(!words.contains("hidden"));
    assert!(words.contains("Repository not found."));
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        os::unix::fs::{symlink, PermissionsExt},
        sync::{mpsc, Arc},
        time::Duration,
    };

    fn machine(home: &Path) -> Machine {
        let vars = HashMap::from([
            ("PATH".into(), format!("{}:/usr/bin:/bin", home.display())),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            (
                "GIT_CONFIG_GLOBAL".into(),
                home.join("config").display().to_string(),
            ),
        ]);
        Machine {
            home: home.into(),
            vars,
        }
    }

    fn program(dir: &Path, name: &str, body: &str) {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn checks_try_both_and_git_rewrites_cannot_select_a_helper() {
        let temp = tempfile::tempdir().unwrap();
        let m = machine(temp.path());
        fs::write(
            temp.path().join("config"),
            "[url \"ext::bad \"]\n insteadOf = https://forge.test/\n",
        )
        .unwrap();
        assert!(m.resolved(temp.path(), "https://forge.test/a").is_err());
        program(
            temp.path(),
            "git",
            r#"
test "$GIT_ALLOW_PROTOCOL" = https:ssh
test "$GIT_TERMINAL_PROMPT" = 0
test "$SSH_ASKPASS_REQUIRE" = never
case "$*" in *--get-url*) for last do :; done; echo "$last";;
*'ls-remote -- https:'*) echo 'fatal: Repository not found' >&2; exit 1;;
*'ls-remote -- git@github.com:team/demo'*) exit 0;;
*) exit 2;; esac"#,
        );
        assert!(
            matches!(m.check(address::parse("team/demo").unwrap()),check::Check::Readable{url} if url.starts_with("git@"))
        );
    }

    #[test]
    fn a_key_is_made_only_in_the_scratch_home_and_never_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let m = machine(tmp.path());
        assert_eq!(m.key(), None);
        let key = m.make_key().unwrap();
        assert!(key.starts_with("ssh-ed25519 "));
        assert_eq!(m.make_key().unwrap(), key);
        let dest = tmp.path().join(".ssh/id_ed25519");
        assert_eq!(dest.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        fs::write(&dest, "occupied").unwrap();
        assert!(m.make_key().is_err());
        assert_eq!(fs::read_to_string(dest).unwrap(), "occupied");
    }

    #[test]
    fn git_reads_and_clones_through_a_local_upload_pack() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let machine = machine(root);
        let source = root.join("source");
        fs::create_dir(&source).unwrap();
        let mut init = machine.command("git").unwrap();
        init.args(["init", "--bare", "--template="]).arg(&source);
        assert!(run::output(init).is_some());
        program(root, "ssh", r#"exec git upload-pack "$HOME/source""#);
        let url = "git@forge.test:team/demo";
        assert!(matches!(machine.probe(url), check::Check::Readable { .. }));
        let jobs = Jobs::default();
        let (send, recv) = mpsc::channel();
        jobs.start(
            machine,
            Arc::new(Events(send)),
            jobs::Plan {
                path: root.into(),
                name: "demo".into(),
                url: url.into(),
                remote: "git@forge.test/~/team/demo".into(),
                subpath: None,
            },
        )
        .unwrap();
        loop {
            let job = recv.recv_timeout(Duration::from_secs(60)).unwrap();
            if job["state"] != "running" {
                assert_eq!(job["state"], "complete", "{job}");
                break;
            }
        }
        assert!(root.join("demo/.git/config").is_file());
    }

    struct Events(mpsc::Sender<Value>);
    impl crate::Sink for Events {
        fn emit(&self, _: &str, payload: Value) {
            self.0.send(payload).unwrap();
        }
    }

    #[test]
    fn background_clone_reports_progress_and_cleans_only_its_staging_folder() {
        for action in ["complete", "cancel", "fail", "race"] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let dest = root.join("demo");
            let outside = root.join("safe");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("keep"), "keep").unwrap();
            symlink(&outside, root.join("link")).unwrap();
            assert_eq!(target(&root.join("link"), "x").unwrap(), "other");
            program(
                root,
                "git",
                r#"
case "$*" in *--get-url*) for last do :; done; echo "$last";exit 0;; esac
mkdir -p checkout/sub
ln -s "$HOME/safe" checkout/link
printf 'Receiving objects:  64%%\r' >&2
case "$ACTION" in
cancel) exec sleep 120;;
fail) echo fatal: failed >&2; exit 1;;
race) mkdir "$HOME/demo";;
esac"#,
            );
            let mut m = machine(root);
            m.vars.insert("ACTION".into(), action.into());
            let jobs = Jobs::default();
            let (send, recv) = mpsc::channel();
            let job = jobs
                .start(
                    m,
                    Arc::new(Events(send)),
                    jobs::Plan {
                        path: root.into(),
                        name: "demo".into(),
                        url: "https://github.com/team/demo".into(),
                        remote: "github.com/team/demo".into(),
                        subpath: Some(RelativePath::new("sub").unwrap()),
                    },
                )
                .unwrap();
            let next = || recv.recv_timeout(Duration::from_secs(60)).unwrap();
            let update = next();
            assert_eq!(update["percent"], 48, "{update}");
            if action == "cancel" {
                assert_eq!(jobs.list()[0], update);
                jobs.cancel(job["id"].as_str().unwrap()).unwrap();
            }
            let end = next();
            assert_eq!(
                end["state"],
                match action {
                    "complete" => "complete",
                    "cancel" => "cancelled",
                    _ => "failed",
                },
                "{end}"
            );
            assert_eq!(jobs.list()[0], end);
            assert_eq!(dest.join("sub").is_dir(), action == "complete");
            assert_eq!(dest.exists(), matches!(action, "complete" | "race"));
            assert!(outside.join("keep").exists());
            assert!(!root.read_dir().unwrap().flatten().any(|e| e
                .file_name()
                .to_string_lossy()
                .starts_with(".chord-cloning-")));
        }
    }
}
