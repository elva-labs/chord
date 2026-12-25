use super::Machine;
use crate::{
    env, git,
    process_tree::{self, Stopped, Tree},
};
use std::{
    io::{ErrorKind, Read},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

pub struct Endpoint {
    pub host: String,
    pub ssh: Option<Vec<String>>,
}

impl Endpoint {
    fn parse(raw: &str) -> Option<Self> {
        if raw.chars().any(char::is_control) {
            return None;
        }
        let https = raw.starts_with("https://");
        let (host, user, port) = if https || raw.starts_with("ssh://") {
            let parsed = url::Url::parse(raw).ok()?;
            (
                parsed.host_str()?.to_owned(),
                parsed.username().to_owned(),
                parsed.port(),
            )
        } else {
            // The scp spelling cannot name a local file or a helper.
            let a = super::full(raw).ok()?;
            let user = raw.split_once('@').map(|(u, _)| u).unwrap_or_default();
            (a.host, user.into(), None)
        };
        if host.starts_with('-')
            || (!https && (user.starts_with('-') || user.contains('%') || host.contains('%')))
        {
            return None;
        }
        let ssh = (!https).then(|| {
            let mut args = Vec::new();
            if let Some(port) = port {
                args.extend(["-p".into(), port.to_string()]);
            }
            if !user.is_empty() {
                args.extend(["-l".into(), user]);
            }
            args.push(host.trim_matches(['[', ']']).into());
            args
        });
        Some(Self { host, ssh })
    }
}

pub enum Failure {
    Missing,
    Timeout,
    Refused(String),
}

// Only the executable boundary matters. Git's shell expands the user's
// command, including quoted paths, variables and tildes.
pub struct SshLine(String);

impl SshLine {
    fn program(&self) -> &str {
        let mut quote = None;
        let mut escaped = false;
        for (i, c) in self.0.char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\\' && quote != Some('\'') {
                escaped = true;
            } else if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                if c.is_ascii_whitespace() {
                    return &self.0[..i];
                }
                if matches!(c, '\'' | '"') {
                    quote = Some(c);
                }
            }
        }
        &self.0
    }

    pub fn with_options(&self, options: &[&str]) -> String {
        let program = self.program();
        format!(
            "{program} -o ControlMaster=no {}{}",
            shell_words::join(options.iter().copied()),
            &self.0[program.len()..]
        )
    }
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

    pub fn ssh_command(&self, dir: &std::path::Path) -> Result<SshLine, Failure> {
        let mut config = self.base_git(dir)?;
        config.args(["config", "--get", "core.sshCommand"]);
        let command = match self.vars.get("GIT_SSH_COMMAND") {
            Some(command) => Some(command.clone()),
            None => answer(config)?,
        };
        let line = command.unwrap_or_else(|| {
            self.vars
                .get("GIT_SSH")
                .map(|path| shell_words::quote(path).into_owned())
                .unwrap_or_else(|| "ssh".into())
        });
        let line = line.trim_start().trim_end_matches(['\r', '\n']);
        if line.is_empty()
            || self
                .vars
                .get("GIT_SSH_VARIANT")
                .is_some_and(|s| s != "ssh" && s != "auto")
        {
            return Err(Failure::Refused("Cloning requires OpenSSH".into()));
        }
        Ok(SshLine(line.into()))
    }

    pub fn git(&self, dir: &std::path::Path, endpoint: &Endpoint) -> Result<Command, Failure> {
        let mut cmd = self.base_git(dir)?;
        let words = match self.ssh_command(dir) {
            Ok(words) => words,
            Err(_) if endpoint.ssh.is_none() => SshLine("ssh".into()),
            Err(e) => return Err(e),
        };
        if let Some(target) = &endpoint.ssh {
            let program = std::path::Path::new(words.program())
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if !program.eq_ignore_ascii_case("ssh") {
                self.settings(&words, target).map_err(Failure::Refused)?;
            }
        }
        cmd.env(
            "GIT_SSH_COMMAND",
            words.with_options(&[
                "-v",
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                "UpdateHostKeys=no",
                "-o",
                "VerifyHostKeyDNS=no",
                "-o",
                "ConnectTimeout=8",
                "-o",
                "FingerprintHash=sha256",
            ]),
        );
        Ok(cmd)
    }

    fn base_git(&self, dir: &std::path::Path) -> Result<Command, Failure> {
        let mut cmd = self.command("git").ok_or(Failure::Missing)?;
        for name in git::REPOSITORY_VARIABLES {
            cmd.env_remove(name);
        }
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
    pub fn resolved(&self, dir: &std::path::Path, url: &str) -> Result<Endpoint, Failure> {
        let mut cmd = self.base_git(dir)?;
        cmd.args(["ls-remote", "--get-url", "--", url]);
        let refused =
            || Failure::Refused("Git configuration gives an unsupported repository address".into());
        let raw = answer(cmd)?.ok_or_else(refused)?;
        Endpoint::parse(raw.trim_end_matches(['\r', '\n'])).ok_or_else(refused)
    }
}

/// How long a program that only reads or writes on this machine may take. The
/// first start of Git on a busy Mac can take more than 5 seconds.
const LOCAL: Duration = Duration::from_secs(30);

pub fn output(cmd: Command) -> Option<String> {
    answer(cmd).ok().flatten()
}

/// What a local program wrote, or none when it ended with a failure, which is
/// how Git says that a setting is not set. One that gave no answer is an error.
fn answer(cmd: Command) -> Result<Option<String>, Failure> {
    let ran = process_tree::run(cmd, vec![], Instant::now() + LOCAL, 65536, None).map_err(|e| {
        Failure::Refused(
            match e {
                Stopped::Late => "Git took too long to answer on this machine",
                _ => "Git gave no answer on this machine",
            }
            .into(),
        )
    })?;
    Ok(ran
        .success
        .then(|| String::from_utf8(ran.output).ok())
        .flatten())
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
        if done.is_none() && (started.elapsed() >= limit || !progress(None)) {
            tree.finish();
            return Err(Failure::Timeout);
        }
        if done.is_none() && tree.ended() {
            done = Some((tree.finish(), Instant::now()))
        }
        // A descendant can inherit the pipe after Git has returned.
        if let Some((ok, ended)) = done {
            if eof || ended.elapsed() >= Duration::from_millis(200) {
                errors.push_str(&String::from_utf8_lossy(&line));
                return if ok {
                    Ok(())
                } else {
                    Err(Failure::Refused(errors))
                };
            }
        }
        if eof {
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
                        } else if !text.is_empty() && !is_progress(&text) {
                            if errors.len() >= 65536 {
                                let cut = errors.ceil_char_boundary(8192);
                                errors.drain(..cut);
                            }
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

fn is_progress(line: &str) -> bool {
    let line = line.strip_prefix("remote: ").unwrap_or(line);
    line.split_once(':')
        .and_then(|(_, rest)| rest.trim_start().split_once('%'))
        .is_some_and(|(n, _)| n.parse::<u8>().is_ok())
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
