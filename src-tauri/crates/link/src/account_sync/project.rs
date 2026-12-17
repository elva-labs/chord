//! Which project a `project` record is of: its git remote in the canonical
//! form every machine writes, and the folder inside the repository.
//!
//! An identity is read with its syntax checked, so one read from a record
//! never holds a credential. Finding the identity of a folder, and bringing
//! a remote's URL to the canonical form, are the desktop's.

use std::net::Ipv6Addr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A project's validated structured identity across machines: its canonical
/// normalised git remote, and the folder's POSIX path from the repository root
/// when opened in a subfolder.
///
/// Fields are private and deserialisation validates through [`Self::new`], so
/// callers outside this module cannot build an unchecked or credential-bearing
/// identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "RawProjectIdentity")]
pub struct ProjectIdentity {
    /// The canonical normalised remote (`host[:port][/path]`, or
    /// `user@host[:port][/path]` for non-forge SSH hosts).
    remote: String,
    /// The folder's POSIX path from the repository root when it is a subfolder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subpath: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawProjectIdentity {
    remote: String,
    #[serde(default)]
    subpath: Option<String>,
}

impl TryFrom<RawProjectIdentity> for ProjectIdentity {
    type Error = &'static str;

    fn try_from(raw: RawProjectIdentity) -> Result<Self, Self::Error> {
        ProjectIdentity::new(raw.remote, raw.subpath).ok_or("invalid canonical project identity")
    }
}

impl ProjectIdentity {
    /// Builds a validated identity, returning `None` when `remote` is not a
    /// canonical credential-free remote or `subpath` is empty or contains
    /// invalid path segments.
    pub fn new(remote: impl Into<String>, subpath: Option<String>) -> Option<Self> {
        let identity = ProjectIdentity {
            remote: remote.into(),
            subpath,
        };
        identity.is_valid().then_some(identity)
    }

    /// The canonical normalised remote string.
    pub fn remote(&self) -> &str {
        &self.remote
    }

    /// The POSIX subpath from the repository root, when opened in a subfolder.
    pub fn subpath(&self) -> Option<&str> {
        self.subpath.as_deref()
    }

    /// Whether both `remote` and any `subpath` satisfy canonical syntax.
    pub fn is_valid(&self) -> bool {
        if !is_valid_canonical_remote(&self.remote) {
            return false;
        }
        if let Some(sub) = &self.subpath {
            if !is_valid_subpath(sub) {
                return false;
            }
        }
        true
    }

    /// Parses and validates a structured identity from a JSON record field
    /// value.
    pub fn from_value(value: &Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }

    /// Length-delimited encoding hashed to derive the `project` record id:
    /// `u32_be(remote.len()) || remote || u8(has_subpath) || [u32_be(subpath.len()) || subpath]`.
    pub fn hash_input(&self) -> Vec<u8> {
        let sub = self.subpath.as_deref().map(str::as_bytes);
        let cap = 4 + self.remote.len() + 1 + sub.map_or(0, |b| 4 + b.len());
        let mut out = Vec::with_capacity(cap);
        out.extend_from_slice(
            &u32::try_from(self.remote.len())
                .expect("remote fits in u32")
                .to_be_bytes(),
        );
        out.extend_from_slice(self.remote.as_bytes());
        match sub {
            None => out.push(0),
            Some(bytes) => {
                out.push(1);
                out.extend_from_slice(
                    &u32::try_from(bytes.len())
                        .expect("subpath fits in u32")
                        .to_be_bytes(),
                );
                out.extend_from_slice(bytes);
            }
        }
        out
    }

    /// Human-readable display form shown in Settings.
    pub fn display(&self) -> String {
        match &self.subpath {
            Some(sub) => format!("{} · {sub}", self.remote),
            None => self.remote.clone(),
        }
    }

    /// Fallback project name when a `project` record carries no explicit name.
    pub fn default_name(&self) -> String {
        if let Some(sub) = &self.subpath {
            if let Some(last) = sub.rsplit('/').next().filter(|s| !s.is_empty()) {
                return last.to_string();
            }
        }
        self.remote
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.remote)
            .to_string()
    }
}

/// One verified git forge transport endpoint mapped to its canonical forge host.
///
/// Hosts are matched exactly (never by suffix), together with the effective
/// non-default port (`None` for a transport's default port or SCP syntax).
/// Alternate transport aliases apply to SSH transports only.
struct ForgeEndpoint {
    host: &'static str,
    port: Option<u16>,
    ssh_only: bool,
    canonical: &'static str,
}

/// Verified git forge endpoints mapped to their canonical forge host:
/// - Plain hosts: `github.com`, `gitlab.com`, `bitbucket.org`, `codeberg.org`
/// - Verified alternate SSH endpoints:
///   - `ssh.github.com:443` -> `github.com`
///   - `altssh.gitlab.com:443` -> `gitlab.com`
///   - `ssh.bitbucket.org` (default/SCP port) -> `bitbucket.org`
///   - `altssh.bitbucket.org:443` -> `bitbucket.org`
const FORGE_ENDPOINTS: &[ForgeEndpoint] = &[
    ForgeEndpoint {
        host: "github.com",
        port: None,
        ssh_only: false,
        canonical: "github.com",
    },
    ForgeEndpoint {
        host: "gitlab.com",
        port: None,
        ssh_only: false,
        canonical: "gitlab.com",
    },
    ForgeEndpoint {
        host: "bitbucket.org",
        port: None,
        ssh_only: false,
        canonical: "bitbucket.org",
    },
    ForgeEndpoint {
        host: "codeberg.org",
        port: None,
        ssh_only: false,
        canonical: "codeberg.org",
    },
    ForgeEndpoint {
        host: "ssh.github.com",
        port: Some(443),
        ssh_only: true,
        canonical: "github.com",
    },
    ForgeEndpoint {
        host: "altssh.gitlab.com",
        port: Some(443),
        ssh_only: true,
        canonical: "gitlab.com",
    },
    ForgeEndpoint {
        host: "ssh.bitbucket.org",
        port: None,
        ssh_only: true,
        canonical: "bitbucket.org",
    },
    ForgeEndpoint {
        host: "altssh.bitbucket.org",
        port: Some(443),
        ssh_only: true,
        canonical: "bitbucket.org",
    },
];

/// The canonical host of the forge reached at `host` and `port`, none when
/// it is no forge's endpoint. `is_ssh` says the transport is SSH.
pub fn canonical_forge_host(host: &str, port: Option<u16>, is_ssh: bool) -> Option<&'static str> {
    FORGE_ENDPOINTS
        .iter()
        .find(|entry| entry.host == host && entry.port == port && (!entry.ssh_only || is_ssh))
        .map(|entry| entry.canonical)
}

/// Validates a canonical, credential-free remote identity of the form
/// `[user@]host[:port][/path]`. Rejects raw scheme URLs, credentials
/// (`user:pass@`), raw SCP syntax, malformed authorities, unmapped verified
/// forge aliases, forge usernames, and non-canonical path bytes.
pub fn is_valid_canonical_remote(remote: &str) -> bool {
    if remote.is_empty()
        || remote.trim() != remote
        || remote.contains("://")
        || remote.bytes().any(|b| {
            b < 0x20 || b == 0x7f || b.is_ascii_whitespace() || matches!(b, b'\\' | b'?' | b'#')
        })
    {
        return false;
    }

    let (authority, path_opt) = match remote.split_once('/') {
        Some((auth, path)) => (auth, Some(path)),
        None => (remote, None),
    };
    if authority.is_empty() {
        return false;
    }

    let (user, host_port) = match authority.split_once('@') {
        Some((u, rest)) => {
            if u.is_empty() || rest.contains('@') || !is_valid_canonical_user(u) {
                return false;
            }
            (Some(u), rest)
        }
        None => (None, authority),
    };

    let Some((host, port)) = parse_canonical_host_port(host_port) else {
        return false;
    };

    let forge_match = canonical_forge_host(host, port, true);
    if let Some(canonical) = forge_match {
        // Unmapped forge alias (e.g. `ssh.github.com:443`) or retained forge username.
        if canonical != host || user.is_some() {
            return false;
        }
    }
    let is_forge = forge_match == Some(host);

    if let Some(path) = path_opt {
        if path.is_empty() || path.ends_with('/') {
            return false;
        }
        if is_forge && path.ends_with(".git") {
            return false;
        }
        if !path
            .split('/')
            .all(|seg| is_valid_canonical_path_segment(seg, is_forge))
        {
            return false;
        }
    }

    true
}

fn is_valid_canonical_user(user: &str) -> bool {
    let bytes = user.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            if i + 2 >= bytes.len() {
                return false;
            }
            let (Some(hi), Some(lo)) = (upper_hex_val(bytes[i + 1]), upper_hex_val(bytes[i + 2]))
            else {
                return false;
            };
            let decoded = (hi << 4) | lo;
            if decoded == 0 || is_canonical_user_byte(decoded) {
                return false;
            }
            i += 3;
        } else if is_canonical_user_byte(b) {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn parse_canonical_host_port(host_port: &str) -> Option<(&str, Option<u16>)> {
    if host_port.is_empty() {
        return None;
    }
    if let Some(after_open) = host_port.strip_prefix('[') {
        let close = after_open.find(']')?;
        let ip_str = &after_open[..close];
        let addr: Ipv6Addr = ip_str.parse().ok()?;
        if addr.to_string() != ip_str {
            return None;
        }
        let host = &host_port[..close + 2];
        let rest = &after_open[close + 1..];
        if rest.is_empty() {
            return Some((host, None));
        }
        let port_str = rest.strip_prefix(':')?;
        let port = parse_canonical_port(port_str)?;
        return Some((host, Some(port)));
    }

    if host_port.contains(['[', ']']) {
        return None;
    }
    let (host, port) = match host_port.split_once(':') {
        Some((h, port_str)) => (h, Some(parse_canonical_port(port_str)?)),
        None => (host_port, None),
    };
    if !is_valid_canonical_host(host) {
        return None;
    }
    Some((host, port))
}

fn parse_canonical_port(port_str: &str) -> Option<u16> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port_str.parse().ok()?;
    if port == 0 || port.to_string() != port_str {
        return None;
    }
    Some(port)
}

fn is_valid_canonical_host(host: &str) -> bool {
    if host.is_empty()
        || host.starts_with(['.', '-'])
        || host.ends_with(['.', '-'])
        || host.contains("..")
    {
        return false;
    }
    host.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}

fn is_valid_canonical_path_segment(segment: &str, fold_case: bool) -> bool {
    let bytes = segment.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            if i + 2 >= bytes.len() {
                return false;
            }
            let (Some(hi), Some(lo)) = (upper_hex_val(bytes[i + 1]), upper_hex_val(bytes[i + 2]))
            else {
                return false;
            };
            let decoded = (hi << 4) | lo;
            if decoded == 0 || is_unreserved(decoded) {
                return false;
            }
            i += 3;
        } else if is_canonical_literal(b) {
            if fold_case && b.is_ascii_uppercase() {
                return false;
            }
            i += 1;
        } else {
            return false;
        }
    }
    true
}

fn is_valid_subpath(sub: &str) -> bool {
    !sub.is_empty()
        && !sub.contains('\\')
        && !sub.bytes().any(|b| b < 0x20 || b == 0x7f)
        && !sub
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
}

/// RFC 3986 unreserved bytes: safe to percent-decode without changing URI
/// semantics.
pub fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

/// Bytes kept literal in a canonical path segment.
pub fn is_canonical_literal(b: u8) -> bool {
    is_unreserved(b)
        || matches!(
            b,
            b'!' | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
        )
}

/// Bytes kept literal in a canonical username. Excludes `:` (password
/// separator), `@` (host separator), and `/` (path separator).
pub fn is_canonical_user_byte(b: u8) -> bool {
    is_unreserved(b)
        || matches!(
            b,
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
        )
}

fn upper_hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_encodes_as_the_account_design_names() {
        let root = ProjectIdentity::new("github.com/elva-labs/chord", None).unwrap();
        let mut expected = 26u32.to_be_bytes().to_vec();
        expected.extend_from_slice(b"github.com/elva-labs/chord");
        expected.push(0);
        assert_eq!(root.hash_input(), expected);

        let sub =
            ProjectIdentity::new("github.com/elva-labs/chord", Some("apps/web".into())).unwrap();
        expected.pop();
        expected.push(1);
        expected.extend_from_slice(&8u32.to_be_bytes());
        expected.extend_from_slice(b"apps/web");
        assert_eq!(sub.hash_input(), expected);
    }

    #[test]
    fn rejects_credentials_raw_urls_and_malformed_authorities_at_deserialisation() {
        // Legitimate canonical identities (including non-forge SSH usernames
        // and bracketed IPv6) round-trip cleanly.
        for valid in [
            serde_json::json!({ "remote": "github.com/elva-labs/chord" }),
            serde_json::json!({ "remote": "github.com/elva-labs/chord", "subpath": "apps/web" }),
            serde_json::json!({ "remote": "alice@host/srv/repo.git" }),
            serde_json::json!({ "remote": "alice@host/~/repo.git" }),
            serde_json::json!({ "remote": "git@[2001:db8::1]:2222/team/repo.git" }),
            serde_json::json!({ "remote": "alice@host/srv/a@b.git" }),
        ] {
            let parsed: ProjectIdentity = serde_json::from_value(valid.clone())
                .unwrap_or_else(|e| panic!("expected valid {valid}: {e}"));
            assert!(parsed.is_valid());
            assert_eq!(ProjectIdentity::from_value(&valid), Some(parsed));
        }

        // Credentials, raw scheme URLs, SCP syntax, malformed authorities,
        // unmapped forge aliases, and un-normalised forge paths are rejected
        // both by `ProjectIdentity::new` and serde deserialisation.
        for bad_remote in [
            "",
            "   ",
            "ssh://alice:secret@host/repo",
            "https://user:token@github.com/acme/repo.git",
            "https://github.com/acme/repo",
            "alice:secret@host/repo",
            "alice@bob@host/repo",
            "git@github.com:acme/repo.git",
            "alice@host:/srv/repo",
            "git@github.com/acme/repo",
            "ssh.github.com:443/acme/repo",
            "altssh.gitlab.com:443/acme/repo",
            "ssh.bitbucket.org/acme/repo",
            "altssh.bitbucket.org:443/acme/repo",
            "github.com/Acme/Repo",
            "github.com/acme/repo.git",
            "host:/srv/repo",
            "host:",
            "host:0/repo",
            "host:022/repo",
            "HOST/repo",
            "[2001:0db8::1]/repo",
            "[::1]:repo",
            "host/a#b",
            "host/a?b",
            "host/a b",
            "host/repo/",
            "host/%41",
            "host/%2f",
            "host/%00",
        ] {
            assert_eq!(
                ProjectIdentity::new(bad_remote, None),
                None,
                "new() must reject {bad_remote}"
            );
            let json = serde_json::json!({ "remote": bad_remote });
            assert!(
                serde_json::from_value::<ProjectIdentity>(json.clone()).is_err(),
                "serde must reject {bad_remote}"
            );
            assert_eq!(
                ProjectIdentity::from_value(&json),
                None,
                "from_value must reject {bad_remote}"
            );
        }

        // Unknown fields on the wire are rejected as well.
        let extra = serde_json::json!({ "remote": "github.com/acme/repo", "password": "secret" });
        assert!(serde_json::from_value::<ProjectIdentity>(extra).is_err());
    }
}
