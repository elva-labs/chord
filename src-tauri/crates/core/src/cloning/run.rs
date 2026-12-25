use super::{address, Machine};
use crate::{
    env, git,
    process_tree::{self, Tree},
};
use std::{
    io::{ErrorKind, Read},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

pub enum Failure {
    Missing,
    Timeout,
    Refused(String),
}

impl Machine {
    pub fn command(&self, program: &str) -> Option<Command> {
        let mut cmd = Command::new(env::find_on_path(&self.vars, program)?);
        cmd.env_clear()
            .envs(&self.vars)
            .current_dir(&self.home)
            .env("LC_ALL", "C")
            .env("HOME", &self.home)
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env_remove("SSH_ASKPASS")
            .env_remove("DISPLAY");
        Some(cmd)
    }

    pub fn git(&self, dir: &std::path::Path) -> Result<Command, Failure> {
        let mut cmd = self.command("git").ok_or(Failure::Missing)?;
        for name in git::REPOSITORY_VARIABLES {
            cmd.env_remove(name);
        }
        let ssh = concat!(
            "ssh -v -o BatchMode=yes -o StrictHostKeyChecking=yes ",
            "-o UpdateHostKeys=no -o VerifyHostKeyDNS=no -o ControlPath=none ",
            "-o ConnectTimeout=8 -o FingerprintHash=sha256"
        );
        for key in self
            .vars
            .keys()
            .filter(|name| name.starts_with("GIT_TRACE") || *name == "GIT_CURL_VERBOSE")
        {
            cmd.env_remove(key);
        }
        cmd.current_dir(dir)
            .env("GIT_CEILING_DIRECTORIES", dir.parent().unwrap_or(dir))
            .env("GIT_ALLOW_PROTOCOL", "https:ssh")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "Never")
            .env("GIT_ASKPASS", "")
            .env("GIT_SSH_VARIANT", "ssh")
            .env("GIT_SSH_COMMAND", ssh)
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .args([
                "-c",
                "protocol.ext.allow=never",
                "-c",
                "core.askPass=",
                "-c",
                "credential.interactive=false",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "submodule.recurse=false",
                "-c",
                "fetch.recurseSubmodules=false",
            ]);
        Ok(cmd)
    }

    // Ask Git itself which insteadOf wins. The transport allowlist also
    // applies to the actual operation, including after a config change.
    pub fn resolved(&self, dir: &std::path::Path, url: &str) -> Result<address::Address, Failure> {
        let mut cmd = self.git(dir)?;
        cmd.args(["ls-remote", "--get-url", "--", url]);
        let refused =
            || Failure::Refused("Git configuration gives an unsupported repository address".into());
        let raw = output(cmd).ok_or_else(refused)?;
        super::full(raw.trim_end_matches(['\r', '\n'])).map_err(|_| refused())
    }
}

pub fn output(cmd: Command) -> Option<String> {
    let ran = process_tree::run(
        cmd,
        vec![],
        Instant::now() + Duration::from_secs(5),
        65536,
        None,
    )
    .ok()?;
    ran.success
        .then(|| String::from_utf8(ran.output).ok())
        .flatten()
}

/// Drain carriage-return progress as it arrives, keeping bounded diagnostics.
pub fn run(
    mut cmd: Command,
    limit: Duration,
    mut progress: impl FnMut(Option<u8>) -> bool,
) -> Result<(), Failure> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut tree = Tree::start(cmd).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            Failure::Missing
        } else {
            Failure::Refused(e.to_string())
        }
    })?;
    let mut pipe = tree.stderr().expect("piped stderr");
    let (send, recv) = mpsc::sync_channel(16);
    std::thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 || send.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let started = Instant::now();
    let mut line = Vec::new();
    let mut errors = String::new();
    let mut done = None;
    let mut eof = false;
    loop {
        if started.elapsed() >= limit || !progress(None) {
            return Err(Failure::Timeout);
        }
        if done.is_none() && tree.ended() {
            done = Some(tree.finish())
        }
        if eof {
            if let Some(ok) = done {
                errors.push_str(&String::from_utf8_lossy(&line));
                return if ok {
                    Ok(())
                } else {
                    Err(Failure::Refused(errors))
                };
            }
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }
        match recv.recv_timeout(Duration::from_millis(50)) {
            Ok(bytes) => {
                for b in bytes {
                    if matches!(b, b'\r' | b'\n') {
                        let text = String::from_utf8_lossy(&line);
                        if let Some(p) = percent(&text) {
                            progress(Some(p));
                        } else if !text.is_empty() && errors.len() < 65536 {
                            errors.push_str(&text);
                            errors.push('\n');
                        }
                        line.clear()
                    } else if line.len() < 4096 {
                        line.push(b)
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => eof = true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn percent(line: &str) -> Option<u8> {
    let (stage, rest) = line.split_once(':')?;
    let p = rest
        .trim_start()
        .split_once('%')?
        .0
        .parse::<u16>()
        .ok()?
        .min(100);
    let value = match stage {
        "Receiving objects" => p * 75 / 100,
        "Resolving deltas" => 75 + p * 15 / 100,
        "Updating files" | "Checking out files" => 90 + p * 9 / 100,
        _ => return None,
    };
    Some(value as u8)
}
