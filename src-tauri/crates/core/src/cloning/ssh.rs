use super::{run::output, Machine};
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
    if kind == "ssh-ed25519" {
        if field()?.len() != 32 {
            return None;
        }
    } else {
        field()?;
        field()?;
    }
    if !blob.is_empty() {
        return None;
    }
    Some((
        format!("{kind} {data}"),
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&bytes))),
    ))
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
                    && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
            Err(e) => return Err(e.to_string()),
        }
        Ok(dir)
    }

    pub fn trust(&self, key: Unknown) -> Result<(), String> {
        let mut cmd = self
            .command("ssh-keyscan")
            .ok_or("ssh-keyscan is unavailable")?;
        cmd.args(["-T", "4", "-p", &key.port.to_string(), &key.host]);
        let scanned = output(cmd).ok_or("Could not read the server key")?;
        let (value, _) = scanned
            .lines()
            .filter_map(|s| public(s.split_once(char::is_whitespace)?.1))
            .find(|(_, fp)| *fp == key.fingerprint)
            .ok_or("The server key changed")?;
        let host = if key.port == 22 {
            key.host
        } else {
            format!("[{}]:{}", key.host, key.port)
        };
        let path = self.ssh_dir()?.join("known_hosts");
        let mut opts = fs::OpenOptions::new();
        opts.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err("Expected a regular known_hosts file".into());
        }
        let mut file = opts.open(path).map_err(|e| e.to_string())?;
        file.write_all(format!("\n{host} {value}\n").as_bytes())
            .map_err(|e| e.to_string())
    }

    pub fn key(&self) -> Option<String> {
        if self.vars.contains_key("SSH_AUTH_SOCK")
            || cfg!(windows) && self.vars.contains_key("USERPROFILE")
        {
            if let Some(mut cmd) = self.command("ssh-add") {
                cmd.arg("-L");
                if let Some((key, _)) = output(cmd).and_then(|s| s.lines().find_map(public)) {
                    return Some(key);
                }
            }
        }
        for name in ["id_ed25519", "id_ecdsa", "id_rsa"] {
            let path = self.home.join(".ssh").join(name);
            if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                continue;
            }
            let mut cmd = self.command("ssh-keygen")?;
            cmd.args(["-y", "-P", "", "-f"]).arg(path);
            if let Some((key, _)) = output(cmd).as_deref().and_then(public) {
                return Some(key);
            }
        }
        None
    }

    pub fn make_key(&self) -> Result<String, String> {
        if let Some(key) = self.key() {
            return Ok(key);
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

#[cfg(all(test, unix))]
#[test]
fn trust_writes_only_the_exact_scanned_key() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let machine = Machine {
        home: home.into(),
        vars: std::collections::HashMap::from([("PATH".into(), home.display().to_string())]),
    };
    let scan = home.join("ssh-keyscan");
    let blob = [&b"\0\0\0\x0bssh-ed25519\0\0\0\x20"[..], &[7u8; 32]].concat();
    let key = format!("ssh-ed25519 {}", STANDARD.encode(&blob));
    fs::write(&scan, format!("#!/bin/sh\necho 'forge.test {key}'\n")).unwrap();
    fs::set_permissions(&scan, fs::Permissions::from_mode(0o700)).unwrap();
    let shown = |fingerprint| Unknown {
        host: "forge.test".into(),
        port: 2222,
        fingerprint,
    };
    let file = home.join(".ssh/known_hosts");
    assert!(machine.trust(shown("SHA256:different".into())).is_err());
    assert!(!file.exists());
    machine.trust(shown(public(&key).unwrap().1)).unwrap();
    assert_eq!(
        fs::read_to_string(file).unwrap().trim(),
        format!("[forge.test]:2222 {key}")
    );
}
