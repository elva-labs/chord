use super::{
    run::{output, SshLine},
    Machine,
};
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
    Engine,
};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::PathBuf};

/// A trust request consumes the exact offer made by this core.
#[derive(Default)]
pub(crate) struct Offers(std::sync::Mutex<std::collections::VecDeque<(String, Unknown)>>);

impl Offers {
    pub fn remember(&self, url: &str, host: &str, port: u16, fingerprint: &str) {
        let mut keys = self.0.lock().unwrap();
        keys.retain(|(u, _)| u != url);
        keys.truncate(31);
        keys.push_front((
            url.into(),
            Unknown {
                host: host.into(),
                port,
                fingerprint: fingerprint.into(),
            },
        ));
    }

    pub fn take(&self, url: &str, host: &str, port: u16, fingerprint: &str) -> bool {
        let mut keys = self.0.lock().unwrap();
        let Some(i) = keys.iter().position(|(u, k)| {
            u == url && k.host == host && k.port == port && k.fingerprint == fingerprint
        }) else {
            return false;
        };
        keys.remove(i);
        true
    }
}

#[test]
fn an_offer_is_bound_to_the_endpoint_and_consumed_once() {
    let offers = Offers::default();
    offers.remember("url", "forge.test", 22, "shown");
    assert!(!offers.take("url", "another.test", 22, "shown"));
    assert!(!offers.take("url", "forge.test", 22, "different"));
    assert!(offers.take("url", "forge.test", 22, "shown"));
    assert!(!offers.take("url", "forge.test", 22, "shown"));
}

pub fn published(host: &str, fp: &str) -> Option<bool> {
    let keys: &[&str] = match host {
        "github.com" | "ssh.github.com" => &[
            "uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
            "p2QAMXNIC1TJYWeIOttrVc98/R1BUFWu3/LiyKgUfQM",
            "+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU",
        ],
        "gitlab.com" | "altssh.gitlab.com" => &[
            "HbW3g8zUjNSksFbqTiUWPWg2Bq1x8xdGUrliXFzSnUw",
            "eUXGGm1YGsMAS7vkcx6JOJdOGHPem5gQp4taiCfCLB8",
            "GPQejtZppT30ZIAkUg/zDhPJ8CDF7Zrn7bBE0EJO+co",
            "ROQFvPThGrW4RuWLoL9tq9I9zJ42fK4XywyRtbOz/EQ",
        ],
        "bitbucket.org" | "ssh.bitbucket.org" | "altssh.bitbucket.org" => &[
            "FC73VB6C4OQLSCrjEayhMp9UMxS97caD/Yyi2bhW/J0",
            "ybgmFkzwOSotHTHLJgHO0QN8L0xErw6vd0VhFA9m3SM",
            "46OSHA1Rmj8E8ERTC6xkNcmGOw9oFxYr0WF6zWW8l1E",
        ],
        "codeberg.org" => &[
            "6QQmYi4ppFS4/+zSZ5S4IU+4sa6rwvQ4PbhCtPEBekQ",
            "T9FYDEHELhVkulEKKwge5aVhVTbqCW0MIRwAfpARs/E",
            "mIlxA9k46MmM6qdJOdMnAQpzGxF4WIVVL+fj+wZbw0g",
            "3PFfeqF2HP1uaeJWdpcWMMRLsNy4TtcU0sdOZuJVgVo",
        ],
        _ => return None,
    };
    Some(keys.contains(&fp.strip_prefix("SHA256:")?))
}

#[derive(PartialEq, Debug)]
pub struct Unknown {
    pub host: String,
    pub fingerprint: String,
    pub port: u16,
}

pub fn unknown(stderr: &str) -> Option<Unknown> {
    let mut fingerprint = None;
    for line in stderr.lines().map(str::trim) {
        if let Some(key) = line.strip_prefix("debug1: Server host key: ") {
            fingerprint = key
                .split_whitespace()
                .nth(1)?
                .strip_prefix("SHA256:")
                .filter(|fp| STANDARD_NO_PAD.decode(fp).is_ok_and(|b| b.len() == 32));
        }
        if line.starts_with("No ") && line.ends_with(" and you have requested strict checking.") {
            let name = line
                .split_once(" host key is known for ")?
                .1
                .split_whitespace()
                .next()?;
            let (host, port) = match name.strip_prefix('[').and_then(|n| n.rsplit_once("]:")) {
                Some((h, p)) => (h, p.parse().ok()?),
                None => (name, 22),
            };
            if host.is_empty()
                || host.starts_with('-')
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b))
            {
                return None;
            }
            return Some(Unknown {
                host: host.into(),
                port,
                fingerprint: format!("SHA256:{}", fingerprint?),
            });
        }
    }
    None
}

fn public(line: &str) -> Option<(String, String)> {
    let mut fields = line.split_whitespace();
    let kind = fields.next()?;
    if !matches!(
        kind,
        "ssh-ed25519"
            | "ssh-rsa"
            | "sk-ssh-ed25519@openssh.com"
            | "sk-ecdsa-sha2-nistp256@openssh.com"
            | "ecdsa-sha2-nistp256"
            | "ecdsa-sha2-nistp384"
            | "ecdsa-sha2-nistp521"
    ) {
        return None;
    }
    let data = fields.next()?;
    let bytes = STANDARD.decode(data).ok()?;
    let mut blob = bytes.as_slice();
    let mut field = || {
        let n = u32::from_be_bytes(blob.get(..4)?.try_into().ok()?) as usize;
        let (part, rest) = blob.get(4..)?.split_at_checked(n)?;
        blob = rest;
        Some(part)
    };
    if field()? != kind.as_bytes() {
        return None;
    }
    if kind.contains("ed25519") {
        if field()?.len() != 32 {
            return None;
        }
    } else {
        field()?;
        field()?;
    }
    if kind.starts_with("sk-") {
        field()?;
    }
    if !blob.is_empty() {
        return None;
    }
    Some((
        line.trim().to_owned(),
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&bytes))),
    ))
}

fn setting<'a>(config: &'a str, key: &str) -> Option<&'a str> {
    config
        .lines()
        .filter_map(|s| s.split_once(' '))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.trim())
}
// OpenSSH prints a space-separated list without quoting paths.
fn first_host_file(list: &str) -> &str {
    for (i, _) in list.match_indices(' ') {
        let next = &list[i + 1..];
        if next.starts_with("~/") || std::path::Path::new(next).is_absolute() {
            return &list[..i];
        }
    }
    list
}

fn jump_target(config: &str) -> Option<Vec<String>> {
    let jump = setting(config, "proxyjump")?.split(',').next()?;
    if jump == "none" || jump.starts_with('-') {
        return None;
    }
    Some(vec![format!("ssh://{}", jump.trim_start_matches("ssh://"))])
}

#[derive(serde::Serialize, Debug, PartialEq)]
#[serde(untagged)]
pub enum Key {
    Ready(String),
    #[cfg(unix)]
    Permissions {
        state: &'static str,
        path: PathBuf,
    },
    Locked {
        state: &'static str,
        #[serde(rename = "publicKey")]
        public_key: Option<String>,
    },
}

impl Machine {
    fn ssh_dir(&self) -> Result<PathBuf, String> {
        let dir = self.home.join(".ssh");
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };

        match builder.create(&dir) {
            Ok(()) => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    && dir.metadata().is_ok_and(|m| m.is_dir()) => {}
            Err(e) => return Err(e.to_string()),
        }
        Ok(dir)
    }

    fn ssh_run(
        &self,
        words: &SshLine,
        opts: &[&str],
        target: &[String],
    ) -> Result<std::process::Command, String> {
        #[cfg(not(windows))]
        let shell = "/bin/sh";
        #[cfg(windows)]
        let shell_path = {
            let mut git = self.command("git").ok_or("Git is unavailable")?;
            git.arg("--exec-path");
            let path = output(git).ok_or("Git installation is unavailable")?;
            std::path::Path::new(path.trim())
                .ancestors()
                .map(|base| base.join("usr/bin/sh.exe"))
                .find(|path| path.is_file())
                .ok_or("Git shell is unavailable")?
        };
        #[cfg(windows)]
        let shell = shell_path.to_str().ok_or("Invalid Git shell path")?;
        let mut cmd = self.command(shell).ok_or("Git shell is unavailable")?;
        cmd.arg("-c")
            .arg(format!(r#"{} "$@""#, words.with_options(opts)))
            .arg("ssh")
            .args(target);
        Ok(cmd)
    }

    pub fn settings(&self, words: &SshLine, target: &[String]) -> Result<String, String> {
        output(self.ssh_run(words, &["-G"], target)?)
            .filter(|s| setting(s, "hostname").is_some())
            .ok_or_else(|| "Cloning requires an OpenSSH-compatible command".into())
    }

    // ProxyJump starts another SSH client. Ask that client for a strict
    // diagnostic when the outer one only reports a verification failure.
    pub fn jump_key(&self, words: &SshLine, target: &[String]) -> Option<Unknown> {
        let config = self.settings(words, target).ok()?;
        let jump = jump_target(&config)?;
        let cmd = self
            .ssh_run(
                words,
                &[
                    "-v",
                    "-T",
                    "-o",
                    "StrictHostKeyChecking=yes",
                    "-o",
                    "BatchMode=yes",
                    "-o",
                    "PreferredAuthentications=none",
                    "-o",
                    "UpdateHostKeys=no",
                    "-o",
                    "FingerprintHash=sha256",
                    "-o",
                    "ConnectTimeout=8",
                ],
                &jump,
            )
            .ok()?;
        match super::run::run(cmd, std::time::Duration::from_secs(12), |_| true) {
            Err(super::run::Failure::Refused(raw)) => unknown(&raw),
            _ => None,
        }
    }

    pub fn trust(
        &self,
        url: &str,
        key: Unknown,
        allowed: impl FnOnce() -> bool,
    ) -> Result<(), String> {
        let tmp = self.scratch().map_err(|e| e.to_string())?;
        let dir = tmp.path();
        let mut target = self
            .resolved(dir, url)
            .ok()
            .and_then(|e| e.ssh)
            .ok_or("SSH address changed")?;
        let words = self
            .ssh_command(dir)
            .map_err(|_| "Cloning requires OpenSSH")?;
        let mut config = self.settings(&words, &target)?;
        if let Some(jump) = jump_target(&config) {
            let name = setting(&config, "hostkeyalias").or_else(|| setting(&config, "hostname"));
            if name != Some(&key.host) {
                target = jump;
                config = self.settings(&words, &target)?;
            }
        }
        let name = setting(&config, "userknownhostsfile")
            .map(first_host_file)
            .filter(|s| *s != "none")
            .ok_or("No SSH known hosts file configured")?;
        let default = self.home.join(".ssh").join("known_hosts");
        let path = if name == "~/.ssh/known_hosts" || std::path::Path::new(name) == default {
            default
        } else if let Some(rest) = name.strip_prefix("~/") {
            self.home.join(rest)
        } else {
            PathBuf::from(name)
        };
        if !path.is_absolute() {
            return Err("Expected an absolute known hosts path".into());
        }
        if path.parent() == Some(&self.home.join(".ssh")) {
            self.ssh_dir()?;
        }
        let capture = dir.join("known_hosts");
        let file = format!(
            "UserKnownHostsFile=\"{}\"",
            capture.to_string_lossy().replace('\\', "/")
        );
        let cmd = self.ssh_run(
            &words,
            &[
                "-T",
                "-o",
                &file,
                "-o",
                "StrictHostKeyChecking=accept-new",
                "-o",
                "GlobalKnownHostsFile=none",
                "-o",
                "BatchMode=yes",
                "-o",
                "PreferredAuthentications=none",
                "-o",
                "UpdateHostKeys=no",
                "-o",
                "VerifyHostKeyDNS=no",
                "-o",
                "ConnectTimeout=8",
                "-o",
                "ClearAllForwardings=yes",
                "-o",
                "PermitLocalCommand=no",
            ],
            &target,
        )?;
        // Authentication is deliberately disabled. Only the public host key
        // line written by OpenSSH is used, including any hashed host name.
        let _ = super::run::run(cmd, std::time::Duration::from_secs(15), |_| true);
        let scanned = fs::read_to_string(capture).map_err(|_| "Could not read the server key")?;
        let line = scanned
            .lines()
            .find(|line| {
                line.split_once(char::is_whitespace)
                    .and_then(|(_, k)| public(k))
                    .is_some_and(|(_, fp)| fp == key.fingerprint)
            })
            .ok_or("The server key changed")?;
        let mut opts = fs::OpenOptions::new();
        opts.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        if path.metadata().is_ok_and(|m| !m.is_file()) {
            return Err("Expected a regular known hosts file".into());
        }
        if !allowed() {
            return Err("Phone access ended".into());
        }
        opts.open(&path)
            .and_then(|mut f| f.write_all(format!("\n{line}\n").as_bytes()))
            .map_err(|e| e.to_string())?;
        let lookup = if key.port == 22 {
            key.host
        } else {
            format!("[{}]:{}", key.host, key.port)
        };
        let mut verify = self
            .command("ssh-keygen")
            .ok_or("ssh-keygen is unavailable")?;
        verify.arg("-F").arg(lookup).arg("-f").arg(&path);
        if !output(verify).is_some_and(|s| s.lines().any(|entry| entry == line)) {
            return Err(format!(
                "Could not verify the server key in {}",
                path.display()
            ));
        }
        Ok(())
    }

    pub fn key(&self) -> Option<Key> {
        if self.vars.contains_key("SSH_AUTH_SOCK")
            || cfg!(windows) && self.vars.contains_key("USERPROFILE")
        {
            if let Some(mut cmd) = self.command("ssh-add") {
                cmd.arg("-L");
                if let Some((key, _)) = output(cmd).and_then(|s| s.lines().find_map(public)) {
                    return Some(Key::Ready(key));
                }
            }
        }
        let mut locked = None;
        for name in [
            "id_ed25519",
            "id_ecdsa",
            "id_rsa",
            "id_ed25519_sk",
            "id_ecdsa_sk",
        ] {
            let path = self.home.join(".ssh").join(name);
            let Ok(metadata) = path.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o077 != 0 {
                    locked.get_or_insert(Key::Permissions {
                        state: "permissions",
                        path,
                    });
                    continue;
                }
            }
            let public_key = fs::read_to_string(path.with_extension("pub"))
                .ok()
                .and_then(|s| public(s.lines().next()?));
            if let Some(mut cmd) = self.command("ssh-keygen") {
                cmd.args(["-y", "-P", "", "-f"]).arg(path);
                if let Some((key, fp)) = output(cmd).as_deref().and_then(public) {
                    let text = public_key
                        .filter(|(_, id)| id == &fp)
                        .map_or(key, |(text, _)| text);
                    return Some(Key::Ready(text));
                }
            }
            locked.get_or_insert(Key::Locked {
                state: "locked",
                public_key: public_key.map(|(key, _)| key),
            });
        }
        locked
    }

    pub fn make_key(&self) -> Result<String, String> {
        match self.key() {
            Some(Key::Ready(key)) => return Ok(key),
            #[cfg(unix)]
            Some(Key::Permissions { path, .. }) => {
                return Err(format!("Permissions are too open on {}", path.display()))
            }
            Some(Key::Locked { .. }) => {
                return Err("Unlock the existing SSH key in the agent".into())
            }
            None => {}
        }
        let dir = self.ssh_dir()?;
        let scratch = tempfile::tempdir_in(&dir).map_err(|e| e.to_string())?;
        let private = scratch.path().join("id_ed25519");
        let mut cmd = self
            .command("ssh-keygen")
            .ok_or("ssh-keygen is unavailable")?;
        cmd.args(["-q", "-t", "ed25519", "-N", "", "-C", "Chord", "-f"])
            .arg(&private);
        output(cmd).ok_or("Could not make an SSH key")?;
        let pubfile = private.with_extension("pub");
        let (key, _) = fs::read_to_string(&pubfile)
            .ok()
            .as_deref()
            .and_then(public)
            .ok_or("Invalid public key")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&private, fs::Permissions::from_mode(0o600))
                .map_err(|e| e.to_string())?;
        }
        let dest = dir.join("id_ed25519");
        if dest
            .with_extension("pub")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Err("Public key already exists".into());
        }
        fs::hard_link(private, &dest).map_err(|e| e.to_string())?;
        fs::hard_link(pubfile, dest.with_extension("pub")).map_err(|e| e.to_string())?;
        Ok(key)
    }
}

#[test]
fn hardware_public_key_keeps_its_comment() {
    let kind = "sk-ssh-ed25519@openssh.com";
    let mut blob = vec![];
    for field in [kind.as_bytes(), &[5; 32], b"ssh:"] {
        blob.extend((field.len() as u32).to_be_bytes());
        blob.extend(field);
    }
    let line = format!("{kind} {} workstation", STANDARD.encode(blob));
    assert_eq!(public(&line).unwrap().0, line);
}
