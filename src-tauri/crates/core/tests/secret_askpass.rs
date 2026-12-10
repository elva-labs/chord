//! A `secret_run` with `askpass`, through the real `chord-remote askpass`
//! helper: a stand-in for ssh asks for the password the way OpenSSH does,
//! through `SSH_ASKPASS`, and gets the secret only for a password prompt,
//! with the run's own token, from under the run's shell, and once. The
//! value is never in the command's environment.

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
        .give("k-1", Some(Zeroizing::new(CANARY.to_string())))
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
