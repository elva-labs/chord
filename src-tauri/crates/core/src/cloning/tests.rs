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
    for bad in [".", "..", "", "a/b", "a\\b", "a\nb", ".git", "Git~1"] {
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
            parent: None,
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
    fn review_credential_rewrite() {
        let tmp = tempfile::tempdir().unwrap();
        let m = machine(tmp.path());
        fs::write(
            tmp.path().join("config"),
            "[url \"https://oauth2:fixture@forge.test/\"]\n insteadOf = https://forge.test/\n",
        )
        .unwrap();
        assert!(m
            .resolved(tmp.path(), "https://forge.test/team/demo")
            .is_ok());
    }
    #[test]
    fn agent_uses_the_captured_socket() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = machine(tmp.path());
        let socket = tmp.path().join("socket");
        m.vars
            .insert("SSH_AUTH_SOCK".into(), socket.display().to_string());
        program(
            tmp.path(),
            "ssh-add",
            r#"test "$SSH_AUTH_SOCK" = "$HOME/socket"; echo selected"#,
        );
        assert_eq!(
            run::output(m.command("ssh-add").unwrap()).unwrap().trim(),
            "selected"
        );
    }
    #[test]
    fn review_ssh_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let mut m = machine(tmp.path());
        fs::write(
            tmp.path().join("config"),
            "[core]\n sshCommand = ssh -i selected\n",
        )
        .unwrap();
        program(
            tmp.path(),
            "ssh",
            r#"case "$*" in *-G*) echo 'hostname forge.test';exit;; *selected*) exit 0;; *) exit 1;;esac"#,
        );
        for var in ["", "GIT_SSH_COMMAND", "GIT_SSH"] {
            if var == "GIT_SSH" {
                m.vars.remove("GIT_SSH_COMMAND");
                fs::write(tmp.path().join("config"), "").unwrap();
                program(tmp.path(), "selected-ssh", "echo hostname forge.test");
                m.vars.insert(var.into(), "selected-ssh".into());
            } else if !var.is_empty() {
                m.vars.insert(var.into(), "ssh -i selected".into());
            }
            let endpoint = m
                .resolved(tmp.path(), "git@forge.test:team/demo")
                .ok()
                .unwrap();
            let cmd = m.git(tmp.path(), &endpoint).ok().unwrap();
            assert!(cmd.get_envs().any(|(k, v)| k == "GIT_SSH_COMMAND"
                && v.unwrap().to_string_lossy().contains("selected")));
        }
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
case "$*" in *"config --get"*) exit 1;; *--get-url*) for last do :; done; echo "$last";;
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
        let templates = root.join("templates");
        fs::create_dir_all(templates.join("hooks")).unwrap();
        program(&templates.join("hooks"), "post-checkout", "exit 1");
        fs::write(
            root.join("config"),
            format!(
                "[init]\n templateDir = {}\n[includeIf \"gitdir:~/work/\"]\n path = ~/included\n",
                templates.display()
            ),
        )
        .unwrap();
        let parent = root.join("work");
        fs::create_dir(&parent).unwrap();
        let machine = machine.under(parent.clone()).unwrap();
        fs::write(
            root.join("included"),
            "[core]\n sshCommand = ssh -i $HOME/selected\n",
        )
        .unwrap();
        program(
            root,
            "ssh",
            r#"case "$*" in *"ControlMaster=no"*"-i $HOME/selected"*) exec git upload-pack "$HOME/source";; *) exit 1;; esac"#,
        );
        let url = "git@forge.test:team/demo";
        assert!(matches!(machine.probe(url), check::Check::Readable { .. }));
        let jobs = Jobs::default();
        let (send, recv) = mpsc::channel();
        jobs.start(
            machine,
            Arc::new(Events(send)),
            jobs::Plan {
                path: parent.clone(),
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
        assert!(parent.join("demo/.git/config").is_file());
        assert!(parent.join("demo/.git/hooks/post-checkout").is_file());
    }

    #[test]
    fn second_round_control_master() {
        let t = tempfile::tempdir().unwrap();
        let m = machine(t.path());
        let git = m
            .git(
                t.path(),
                &m.resolved(t.path(), "git@forge.test:x").ok().unwrap(),
            )
            .ok()
            .unwrap();
        assert!(git.get_envs().any(|(k, v)| k == "GIT_SSH_COMMAND"
            && v.unwrap().to_string_lossy().contains("ControlMaster=no")));
    }

    #[test]
    fn an_ssh_setting_git_gives_no_answer_for_is_not_taken_as_unset() {
        let t = tempfile::tempdir().unwrap();
        let m = machine(t.path());
        program(t.path(), "git", "exit 1");
        assert!(m.ssh_command(t.path()).is_ok());
        // More than is read of an answer ends the program without one.
        program(t.path(), "git", "exec head -c 100000 /dev/zero");
        assert!(matches!(
            m.ssh_command(t.path()),
            Err(run::Failure::Refused(said)) if said == "Git gave no answer on this machine"
        ));
        assert!(matches!(
            m.resolved(t.path(), "git@forge.test:x"),
            Err(run::Failure::Refused(said)) if said == "Git gave no answer on this machine"
        ));
    }

    #[test]
    fn second_round_shell_expands_options_and_command() {
        let t = tempfile::tempdir().unwrap();
        let mut m = machine(t.path());
        program(
            t.path(),
            "wrap",
            r#"case "$*" in *"-F $HOME/config"*) echo hostname forge.test;; *) exit 1;; esac"#,
        );
        m.vars.insert(
            "GIT_SSH_COMMAND".into(),
            "~/wrap -F \"$HOME/config\"".into(),
        );
        let words = m.ssh_command(t.path()).ok().unwrap();
        assert!(m.settings(&words, &["forge.test".into()]).is_ok());
    }

    #[test]
    fn second_round_folder_settings() {
        let t = tempfile::tempdir().unwrap();
        let m = machine(t.path());
        let parent = t.path().join("work");
        fs::create_dir(&parent).unwrap();
        fs::write(
            t.path().join("config"),
            "[includeIf \"gitdir:~/work/\"]\n path = ~/included\n",
        )
        .unwrap();
        fs::write(t.path().join("included"),"[core]\n sshCommand = ssh -i selected\n[url \"git@forge.test:\"]\n insteadOf = https://forge.test/\n").unwrap();
        let m = m.under(parent).unwrap();
        let stage = m.scratch().unwrap();
        let endpoint = m
            .resolved(stage.path(), "https://forge.test/team/demo")
            .ok()
            .unwrap();
        assert!(endpoint.ssh.is_some());
        assert!(m
            .git(stage.path(), &endpoint)
            .ok()
            .unwrap()
            .get_envs()
            .any(|(k, v)| k == "GIT_SSH_COMMAND"
                && v.unwrap().to_string_lossy().contains("selected")));
    }

    #[test]
    fn second_round_linked_private_key() {
        let t = tempfile::tempdir().unwrap();
        let m = machine(t.path());
        let key = m.make_key().unwrap();
        let path = t.path().join(".ssh/id_ed25519");
        fs::rename(&path, t.path().join("private")).unwrap();
        symlink(t.path().join("private"), &path).unwrap();
        assert_eq!(m.key(), Some(ssh::Key::Ready(key)));
    }

    #[test]
    fn second_round_permissions_name_the_file() {
        let t = tempfile::tempdir().unwrap();
        let m = machine(t.path());
        m.make_key().unwrap();
        let path = t.path().join(".ssh/id_ed25519");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let answer = json!(m.key());
        assert_eq!(answer["path"], json!(path));
    }
    #[test]
    fn second_round_known_hosts_with_spaces() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let m = machine(root);
        let dir = root.join("keys");
        fs::create_dir(&dir).unwrap();
        symlink(&dir, root.join(".ssh")).unwrap();
        let mut create = m.command("ssh-keygen").unwrap();
        create
            .args(["-t", "ed25519", "-C", "fixture", "-N", "locked", "-f"])
            .arg(dir.join("id_ed25519"));
        run::output(create).unwrap();
        let Some(ssh::Key::Locked {
            public_key: Some(line),
            ..
        }) = m.key()
        else {
            panic!("expected a locked key")
        };
        assert!(line.ends_with(" fixture"));
        assert!(m.make_key().is_err());
        let stored = root.join("store");
        fs::write(&stored, "previous\n").unwrap();
        symlink(&stored, dir.join("my keys")).unwrap();
        program(
            root,
            "ssh",
            r#"
case "$*" in
*-G*) echo 'hostname internal';echo "userknownhostsfile $HOME/.ssh/my keys";echo 'hostkeyalias alias';exit 0;;
esac
for arg do
case "$arg" in
UserKnownHostsFile=*) file=$(printf '%s' "$arg" | cut -d '"' -f 2);echo "alias $(cat "$HOME/keys/id_ed25519.pub")" > "$file";;
esac
done
exit 255"#,
        );
        use base64::{
            engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
            Engine,
        };
        use sha2::{Digest, Sha256};
        let fp = STANDARD_NO_PAD.encode(Sha256::digest(
            STANDARD
                .decode(line.split_whitespace().nth(1).unwrap())
                .unwrap(),
        ));
        let trust = |fingerprint, allowed| {
            m.trust(
                "git@forge.test:team/demo",
                ssh::Unknown {
                    host: "alias".into(),
                    port: 22,
                    fingerprint,
                },
                || allowed,
            )
        };
        assert!(trust("wrong".into(), true).is_err());
        assert!(trust(format!("SHA256:{fp}"), false).is_err());
        assert_eq!(fs::read_to_string(&stored).unwrap(), "previous\n");
        trust(format!("SHA256:{fp}"), true).unwrap();
        assert!(fs::read_to_string(stored)
            .unwrap()
            .contains(&format!("alias {line}")));
    }

    #[test]
    fn unknown_jump_is_named_before_the_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let m = machine(tmp.path());
        program(
            tmp.path(),
            "ssh",
            r#"
case "$*" in
*-G*) echo 'hostname forge.test'; echo 'proxyjump gateway'; exit 0;;
*ssh://gateway*) echo 'debug1: Server host key: ssh-ed25519 SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU' >&2
echo 'No ED25519 host key is known for gateway and you have requested strict checking.' >&2;;
esac
echo 'Host key verification failed.' >&2
exit 255"#,
        );
        assert!(
            matches!(m.probe("git@forge.test:team/demo"),check::Check::UnknownKey{host,..} if host=="gateway")
        );
    }

    struct Events(mpsc::Sender<Value>);
    impl crate::Sink for Events {
        fn emit(&self, _: &str, payload: Value) {
            self.0.send(payload).unwrap();
        }
    }

    #[test]
    fn background_clone_reports_progress_and_cleans_only_its_staging_folder() {
        for action in ["complete", "cancel", "fail", "race", "stop"] {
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
case "$*" in *"config --get"*) exit 1;; *--get-url*) for last do :; done; echo "$last";exit 0;; esac
test -z "${GIT_LFS_SKIP_SMUDGE-}"
case "$*" in *--template=*) exit 7;; esac
mkdir -p checkout/sub
ln -s "$HOME/safe" checkout/link
printf 'Receiving objects:  64%%\r' >&2
case "$ACTION" in
cancel|stop) exec sleep 120;;
fail) i=0; while [ "$i" -lt 2500 ]; do echo "remote: Counting objects: 1%" >&2; i=$((i+1)); done; echo fatal: failed >&2; exit 1;;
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
            if action == "stop" {
                assert!(!jobs.retire());
                jobs.stop();
                jobs.wait();
                assert!(!jobs.active());
            }
            if action == "cancel" {
                assert_eq!(jobs.list()[0], update);
                jobs.cancel(job["id"].as_str().unwrap()).unwrap();
            }
            let end = next();
            assert_eq!(
                end["state"],
                match action {
                    "complete" => "complete",
                    "cancel" | "stop" => "cancelled",
                    _ => "failed",
                },
                "{end}"
            );
            assert_eq!(jobs.list()[0], end);
            if action == "fail" {
                assert_eq!(end["message"], "fatal: failed");
            }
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

#[test]
fn review_protects_the_parent() {
    for name in [".git", ".GiT", "git~1", "GIT~1"] {
        assert!(folder_name(name).is_err());
    }
}

#[test]
fn second_round_invisible_names() {
    for name in [".g\u{200c}it", "a\u{feff}b", "a\u{200b}"] {
        assert!(folder_name(name).is_err());
    }
}
#[test]
fn second_round_failure_omits_staging_name() {
    assert_eq!(
        check::diagnostic("Cloning into 'checkout'...\nfatal: failed"),
        "fatal: failed"
    );
}
