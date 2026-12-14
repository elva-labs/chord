//! A `secret_run` with `askpass`, through the real `chord-remote askpass`
//! helper: a stand-in for ssh asks for the password the way OpenSSH does,
//! through `SSH_ASKPASS`, and gets the secret only for a password prompt,
//! with the run's own token, from under the run's shell, and once. The
//! value is never in the command's environment.
//!
//! With `CHORD_REAL_SSH` set, one more test logs in with the real `ssh`
//! client to a throwaway `sshd` in a container on localhost, run by
//! `podman` or by the program `CHORD_CONTAINER` names.

#![cfg(unix)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use chord_core::events::Sink;
use chord_core::scratch::Scratch;
use chord_core::secret_channel::Call;
use chord_core::secrets::Secrets;
use serde_json::{json, Value};
use sha2::Digest;
use zeroize::Zeroizing;

const CANARY: &str = "c4n4ry-ssh-p4ssw0rd!";

#[derive(Default)]
struct Heard(Mutex<Vec<(String, Value)>>);

impl Sink for Heard {
    fn emit(&self, event: &str, payload: Value) {
        self.0.lock().unwrap().push((event.to_string(), payload));
    }
}

/// A core's secrets holding the canary for the session `tok`, with the
/// askpass wrapper pointed at the helper built with these tests.
fn holding(home: &Path) -> Arc<Secrets> {
    holding_value(home, CANARY)
}

/// A core's secrets holding `value` as `SSH_PASSWORD` for the session
/// `tok`.
fn holding_value(home: &Path, value: &str) -> Arc<Secrets> {
    let secrets = Arc::new(Secrets::new(home, Arc::new(Heard::default())));
    secrets.set_helper(env!("CARGO_BIN_EXE_chord-remote").into());
    let asked = secrets
        .open_ask(
            "k-1",
            "tok",
            &Call {
                tool: "secret_ask".into(),
                arguments: json!({ "name": "SSH_PASSWORD", "why": "To log in to the lab" }),
                cwd: "/p".into(),
                session: None,
                wait: None,
            },
        )
        .unwrap();
    secrets
        .give("k-1", Some(Zeroizing::new(value.to_string())))
        .unwrap();
    asked.recv().unwrap();
    secrets
}

/// A stand-in for ssh in a folder of its own: it writes its environment
/// beside itself, asks `$SSH_ASKPASS` with the prompt it is given, and
/// prints the SHA-256 of the answer, or `refused` and the helper's status.
fn fake_ssh(bin: &Path) {
    let script = r#"#!/bin/sh
here=$(dirname "$0")
env > "$here/env"
if answer=$("$SSH_ASKPASS" "$FAKE_PROMPT"); then
  if command -v sha256sum >/dev/null 2>&1; then
    printf %s "$answer" | sha256sum | cut -d' ' -f1
  else
    printf %s "$answer" | shasum -a 256 | cut -d' ' -f1
  fi
else
  status=$?
  printf 'refused %s [%s]\n' "$status" "$answer"
  exit 255
fi
"#;
    chord_core::executable::write(bin.join("ssh"), script).unwrap();
}

fn run(secrets: &Secrets, bin: &Path, prompt: &str, before: &str) -> String {
    run_command(
        secrets,
        bin,
        &format!(
            "{before}FAKE_PROMPT=\"{prompt}\" PATH='{}':\"$PATH\" ssh lab true",
            bin.display()
        ),
    )
}

fn run_command(secrets: &Secrets, bin: &Path, command: &str) -> String {
    let answer = secrets.run(
        &uuid::Uuid::new_v4().to_string(),
        "tok",
        &Call {
            tool: "secret_run".into(),
            arguments: json!({ "command": command, "askpass": "SSH_PASSWORD", "timeout": 30 }),
            cwd: bin.to_string_lossy().to_string(),
            session: None,
            wait: None,
        },
    );
    assert!(answer.error.is_none(), "{:?}", answer.error);
    answer.content.unwrap()
}

#[test]
fn a_password_prompt_gets_the_secret_through_the_helper() {
    let home = Scratch::new("askpass-home");
    let bin = Scratch::new("askpass-bin");
    fake_ssh(&bin);
    let secrets = holding(&home);
    let hash = hex::encode(sha2::Sha256::digest(CANARY.as_bytes()));
    let answer = run(&secrets, &bin, "user@lab's password:", "");
    assert_eq!(answer, format!("{hash}\nexit 0"));
    let env = std::fs::read_to_string(bin.join("env")).unwrap();
    assert!(!env.contains(CANARY), "the value is in the environment");
    assert!(env.contains("SSH_ASKPASS_REQUIRE=force"));
    assert!(env.contains("CHORD_ASKPASS_TOKEN="));
}

#[test]
fn a_host_key_question_gets_nothing() {
    let home = Scratch::new("askpass-host-key");
    let bin = Scratch::new("askpass-host-key-bin");
    fake_ssh(&bin);
    let secrets = holding(&home);
    let answer = run(
        &secrets,
        &bin,
        "Are you sure you want to continue connecting (yes/no/[fingerprint])?",
        "",
    );
    assert_eq!(answer, "refused 1 []\nexit 255");
}

#[test]
fn another_token_gets_nothing() {
    let home = Scratch::new("askpass-token");
    let bin = Scratch::new("askpass-token-bin");
    fake_ssh(&bin);
    let secrets = holding(&home);
    let answer = run(
        &secrets,
        &bin,
        "user@lab's password:",
        &format!("CHORD_ASKPASS_TOKEN={} ", "0".repeat(64)),
    );
    assert_eq!(answer, "refused 1 []\nexit 255");
}

#[test]
fn the_helper_answers_once_per_run() {
    let home = Scratch::new("askpass-once");
    let bin = Scratch::new("askpass-once-bin");
    fake_ssh(&bin);
    let secrets = holding(&home);
    let hash = hex::encode(sha2::Sha256::digest(CANARY.as_bytes()));
    let first = format!(
        "FAKE_PROMPT='user@lab'\\''s password:' PATH='{}':\"$PATH\" ssh lab true",
        bin.display()
    );
    let answer = run_command(&secrets, &bin, &format!("{first}; {first}"));
    assert_eq!(answer, format!("{hash}\nrefused 1 []\nexit 255"));
}

#[test]
fn a_process_outside_the_run_gets_nothing_with_the_run_s_socket_and_token() {
    let home = Scratch::new("askpass-outside");
    let bin = Scratch::new("askpass-outside-bin");
    let secrets = holding(&home);
    // The command hands its socket and token to this test, which is no
    // process under the run, and waits for it to try.
    let command = format!(
        "printf '%s %s' \"$CHORD_ASKPASS_SOCKET\" \"$CHORD_ASKPASS_TOKEN\" > '{0}/handed'; while [ ! -f '{0}/tried' ]; do sleep 0.05; done",
        bin.display()
    );
    let tried = {
        let bin = bin.to_path_buf();
        std::thread::spawn(move || {
            let handed = loop {
                if let Ok(text) = std::fs::read_to_string(bin.join("handed")) {
                    if text.contains(' ') {
                        break text;
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            let (socket, token) = handed.split_once(' ').unwrap();
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_chord-remote"))
                .args(["askpass", "user@lab's password:"])
                .env("CHORD_ASKPASS_SOCKET", socket)
                .env("CHORD_ASKPASS_TOKEN", token)
                .output()
                .unwrap();
            std::fs::write(bin.join("tried"), "").unwrap();
            output
        })
    };
    assert_eq!(run_command(&secrets, &bin, &command), "exit 0");
    let output = tried.join().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn the_helper_gets_nothing_once_the_run_is_over() {
    let home = Scratch::new("askpass-over");
    let bin = Scratch::new("askpass-over-bin");
    fake_ssh(&bin);
    let secrets = holding(&home);
    run(&secrets, &bin, "user@lab's password:", "");
    let env = std::fs::read_to_string(bin.join("env")).unwrap();
    let var = |name: &str| {
        env.lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap()
            .to_string()
    };
    let (socket, token) = (var("CHORD_ASKPASS_SOCKET"), var("CHORD_ASKPASS_TOKEN"));
    assert!(!Path::new(&socket).exists());
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_chord-remote"))
        .args(["askpass", "user@lab's password:"])
        .env("CHORD_ASKPASS_SOCKET", &socket)
        .env("CHORD_ASKPASS_TOKEN", &token)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn askpass_without_a_run_prints_nothing_and_fails() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_chord-remote"))
        .args(["askpass", "Password:"])
        .env_remove("CHORD_ASKPASS_SOCKET")
        .env_remove("CHORD_ASKPASS_TOKEN")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

/// A container running `sshd` with password logins for the user `lab`,
/// removed when this is dropped.
struct Sshd {
    runtime: String,
    name: String,
}

impl Sshd {
    /// Starts the container with `password` for `lab`, handed over in the
    /// runtime's environment rather than on its command line, and waits
    /// until `sshd` listens.
    fn start(password: &str) -> Sshd {
        let runtime = std::env::var("CHORD_CONTAINER").unwrap_or_else(|_| "podman".into());
        let name = format!("chord-sshd-{}", uuid::Uuid::new_v4().simple());
        let script = "set -e\n\
            apk add --no-cache openssh-server >/dev/null\n\
            ssh-keygen -A >/dev/null\n\
            adduser -D lab\n\
            echo \"lab:$LAB_PASSWORD\" | chpasswd\n\
            unset LAB_PASSWORD\n\
            exec /usr/sbin/sshd -D -e -o PasswordAuthentication=yes \
            -o KbdInteractiveAuthentication=no -o PermitRootLogin=no";
        let status = std::process::Command::new(&runtime)
            .args(["run", "-d", "--rm", "--name", &name])
            .args(["-p", "127.0.0.1::22", "-e", "LAB_PASSWORD"])
            .args([SSHD_IMAGE, "sh", "-c", script])
            .env("LAB_PASSWORD", password)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap_or_else(|e| panic!("could not run {runtime}: {e}"));
        assert!(status.success(), "{runtime} run failed");
        let sshd = Sshd { runtime, name };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        while !sshd.log().contains("Server listening") {
            assert!(
                std::time::Instant::now() < deadline,
                "sshd never listened: {}",
                sshd.log()
            );
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        sshd
    }

    /// The port on localhost that reaches the container's sshd.
    fn port(&self) -> u16 {
        let output = std::process::Command::new(&self.runtime)
            .args(["port", &self.name, "22"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .find_map(|line| line.trim().rsplit(':').next()?.parse().ok())
            .unwrap_or_else(|| panic!("no port for sshd: {text}"))
    }

    /// What sshd has written so far.
    fn log(&self) -> String {
        let output = std::process::Command::new(&self.runtime)
            .args(["logs", &self.name])
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = std::process::Command::new(&self.runtime)
            .args(["rm", "-f", "-t", "0", &self.name])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// The image the throwaway sshd runs in.
const SSHD_IMAGE: &str = "docker.io/library/alpine:3.25";

/// The options that keep `ssh` off the user's own configuration, keys,
/// agent and known hosts, so the password is the only way in.
const SSH_OPTIONS: &str = "-F /dev/null -o StrictHostKeyChecking=no \
    -o UserKnownHostsFile=/dev/null -o GlobalKnownHostsFile=/dev/null \
    -o PubkeyAuthentication=no -o PreferredAuthentications=password \
    -o IdentityAgent=none -o LogLevel=ERROR -o ConnectTimeout=20";

#[test]
fn real_openssh_logs_in_with_the_password_through_askpass() {
    if std::env::var_os("CHORD_REAL_SSH").is_none() {
        eprintln!("skipped: set CHORD_REAL_SSH to log in to a throwaway sshd");
        return;
    }
    let password = format!("c4n4ry-{}", uuid::Uuid::new_v4().simple());
    let sshd = Sshd::start(&password);
    let port = sshd.port();
    let home = Scratch::new("askpass-real-ssh");
    let bin = Scratch::new("askpass-real-ssh-bin");
    let secrets = holding_value(&home, &password);

    // Without the password, the same login is refused.
    let refused = std::process::Command::new("ssh")
        .args(SSH_OPTIONS.split_whitespace())
        .args(["-o", "BatchMode=yes", "-p", &port.to_string()])
        .args(["lab@127.0.0.1", "true"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!refused.status.success(), "logged in with no password");

    // The command writes down its environment, then puts a wrapper in front
    // of the askpass Chord gave it that notes each prompt ssh asks with.
    let dir = bin.display();
    let command = format!(
        "env > '{dir}/env'\n\
         printf '#!/bin/sh\\nprintf \"%s\\\\n\" \"$1\" >> \"%s/asked\"\\nexec \"%s\" \"$@\"\\n' '%s' '{dir}' \"$SSH_ASKPASS\" > '{dir}/askpass'\n\
         chmod +x '{dir}/askpass'\n\
         SSH_ASKPASS='{dir}/askpass' ssh {SSH_OPTIONS} -p {port} lab@127.0.0.1 'echo logged in as $(whoami)'"
    );
    let answer = run_command(&secrets, &bin, &command);
    assert_eq!(answer, "logged in as lab\nexit 0", "{}", sshd.log());
    assert!(!answer.contains(&password));

    let asked = std::fs::read_to_string(bin.join("asked")).unwrap();
    assert_eq!(asked.lines().count(), 1, "{asked}");
    assert!(asked.contains("password:"), "{asked}");
    let env = std::fs::read_to_string(bin.join("env")).unwrap();
    assert!(!env.contains(&password), "the value is in the environment");
    assert!(env.contains("SSH_ASKPASS_REQUIRE=force"));
    assert!(sshd.log().contains("Accepted password for lab"));
}
