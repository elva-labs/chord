//! The project the workbench is pointed at.
//!
//! One window, one project, one agent, one worktree. Everything else reads
//! from here: the agent spawns in this directory, the changes pane watches it,
//! and the session index is keyed by it. Before this existed the three each
//! answered "which directory" separately, and the answer was `"."`.

use std::net::Ipv6Addr;
use std::path::{Component, Path, PathBuf};

use git2::Repository;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Why a project has no identity for syncing across machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IdentityWhy {
    /// Not a git repository, or has no remote.
    NoRemote,
    /// Has several remotes and none is named `origin`.
    MultipleRemotes,
    /// Its remote points at a folder on this machine rather than a host.
    LocalRemote,
    /// The folder's path inside the repository cannot be represented as a
    /// portable UTF-8 subpath.
    UnsupportedPath,
    /// An SSH remote names a host, but its path holds characters or segments
    /// that cannot be matched safely across machines.
    UnsupportedRemotePath,
}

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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    /// The directory that was opened, absolute.
    pub path: String,
    /// The last segment, for the window title and the pane header.
    pub name: String,
    /// The worktree root, when the directory is inside a repository. Opening a
    /// subdirectory of a repository should still show the whole repository's
    /// changes, so this is what the changes pane watches.
    pub repository: Option<String>,
    /// False for a folder that is not in a repository at all. The changes pane
    /// says so rather than sitting there empty.
    pub is_git: bool,
    /// The branch the repository has checked out, short; None outside a
    /// repository and on a detached HEAD.
    pub branch: Option<String>,
    /// The project's structured identity across machines: its normalised git
    /// remote, and the folder's path from the repository root when it is a
    /// subfolder.
    pub identity: Option<ProjectIdentity>,
    /// Why `identity` is none, when the project cannot sync across machines.
    pub identity_why: Option<IdentityWhy>,
}

pub fn describe(path: &Path) -> Result<ProjectInfo, String> {
    if !path.is_dir() {
        return Err(format!("{} is not a directory", path.display()));
    }

    // The plain form of the path. Windows' own canonical form carries the
    // verbatim \\?\ prefix, which cmd.exe does not accept as a directory:
    // an agent started there lands in the Windows directory instead.
    let path = dunce::canonicalize(path)
        .map_err(|e| format!("could not resolve {}: {e}", path.display()))?;

    let repository = find_repository(&path);
    let (identity, identity_why) = match identify(&path) {
        Ok(id) => (Some(id), None),
        Err(why) => (None, Some(why)),
    };

    Ok(ProjectInfo {
        name: project_name(&path),
        path: path.to_string_lossy().to_string(),
        is_git: repository.is_some(),
        branch: repository.as_deref().and_then(branch),
        repository: repository.map(|p| p.to_string_lossy().to_string()),
        identity,
        identity_why,
    })
}

/// The project's structured identity across machines: the normalised URL of the
/// remote named `origin`, or of the only remote when there is one and it has
/// another name, together with the folder's POSIX subpath when `path` is inside
/// the repository.
pub fn identify(path: &Path) -> Result<ProjectIdentity, IdentityWhy> {
    identify_through(path, str::to_string)
}

/// [`identify`], with the remote's URL passed through `rewrite` before it is
/// normalised.
pub fn identify_through(
    path: &Path,
    rewrite: impl FnOnce(&str) -> String,
) -> Result<ProjectIdentity, IdentityWhy> {
    let repo = Repository::discover(path).map_err(|_| IdentityWhy::NoRemote)?;
    let url = rewrite(&chosen_remote_url(&repo)?);
    let refused = std::cell::Cell::new(false);
    let remote = normalise_remote(&url, &refused).ok_or(if refused.get() {
        IdentityWhy::UnsupportedRemotePath
    } else {
        IdentityWhy::LocalRemote
    })?;
    let workdir = repo.workdir().ok_or(IdentityWhy::LocalRemote)?;
    let subpath = relative_posix(workdir, path)?;
    ProjectIdentity::new(remote, subpath).ok_or(IdentityWhy::UnsupportedPath)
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

pub(crate) fn canonical_forge_host(
    host: &str,
    port: Option<u16>,
    is_ssh: bool,
) -> Option<&'static str> {
    FORGE_ENDPOINTS
        .iter()
        .find(|entry| entry.host == host && entry.port == port && (!entry.ssh_only || is_ssh))
        .map(|entry| entry.canonical)
}

/// The URL of `origin`, or of the only remote when there is one.
fn chosen_remote_url(repo: &Repository) -> Result<String, IdentityWhy> {
    if let Ok(remote) = repo.find_remote("origin") {
        let url = remote.url().unwrap_or("").trim();
        return if url.is_empty() {
            Err(IdentityWhy::NoRemote)
        } else {
            Ok(url.to_string())
        };
    }
    let names = repo.remotes().map_err(|_| IdentityWhy::NoRemote)?;
    let mut urls: Vec<String> = Vec::new();
    for name in names.iter() {
        let Some(name) = name.ok().flatten() else {
            continue;
        };
        if let Ok(remote) = repo.find_remote(name) {
            if let Some(url) = remote.url().ok().map(str::trim).filter(|u| !u.is_empty()) {
                urls.push(url.to_string());
            }
        }
    }
    match urls.len() {
        0 => Err(IdentityWhy::NoRemote),
        1 => Ok(urls.pop().unwrap()),
        _ => Err(IdentityWhy::MultipleRemotes),
    }
}

/// Normalises a git remote URL to `[user@]host[:port][/path]`.
///
/// - Drops the scheme, default ports, passwords/tokens, trailing slashes, and
///   lowercases the host.
/// - Maps verified forge transport endpoints (`ssh.github.com:443`,
///   `altssh.gitlab.com:443`, `ssh.bitbucket.org`, `altssh.bitbucket.org:443`, and
///   the four plain forge
///   hosts) to their canonical forge host, then strips the SSH transport user,
///   folds path ASCII case, and strips a trailing `.git` only for those known
///   forges.
/// - For all other hosts, keeps the SSH username (never a password), keeps
///   non-default ports, preserves exact `.git` suffixes and path case, and
///   keeps home-relative paths (`~/` or SCP relative paths) distinct from
///   absolute paths.
/// - Canonicalises SSH URL and SCP paths from the raw path bytes Git actually
///   sends to `git-upload-pack`, while keeping RFC 3986 reserved escapes intact
///   on non-SSH URLs (`http`/`https`/`git`).
/// - Handles bracketed IPv6 hosts in both URL and SCP forms.
/// - Returns `None` for local paths (`file://`, bare paths, Windows drive
///   paths) or malformed remotes.
pub fn normalise_remote_url(raw: &str) -> Option<String> {
    normalise_remote(raw, &std::cell::Cell::new(false))
}

/// [`normalise_remote_url`], setting `refused` when an SSH remote is turned
/// away because of its path.
fn normalise_remote(raw: &str, refused: &std::cell::Cell<bool>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let result = if trimmed.contains("://") {
        normalise_scheme_url(trimmed, refused)?
    } else {
        normalise_scp_url(trimmed, refused)?
    };
    is_valid_canonical_remote(&result).then_some(result)
}

fn normalise_scheme_url(trimmed: &str, refused: &std::cell::Cell<bool>) -> Option<String> {
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme == "file" {
        return None;
    }
    let raw_host = parsed.host_str()?.to_ascii_lowercase();
    if raw_host.is_empty() {
        return None;
    }
    let is_ssh = matches!(scheme.as_str(), "ssh" | "git+ssh" | "ssh+git");
    let default_port = match scheme.as_str() {
        "ssh" | "git+ssh" | "ssh+git" => Some(22),
        "git" => Some(9418),
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    let effective_port = parsed.port().filter(|port| Some(*port) != default_port);

    // Map verified forge endpoints first, then strip user / fold case / strip `.git`.
    let (host, port, is_forge) = match canonical_forge_host(&raw_host, effective_port, is_ssh) {
        Some(canonical) => (canonical.to_string(), None, true),
        None => (raw_host, effective_port, false),
    };
    let host_port = match port {
        Some(port) => format!("{host}:{port}"),
        None => host,
    };
    let authority = if is_ssh && !is_forge && !parsed.username().is_empty() {
        // `username()` excludes any password component.
        let user_bytes = decode_ssh_url_bytes(parsed.username())?;
        let user = canonical_user_bytes(&user_bytes);
        format!("{user}@{host_port}")
    } else {
        host_port
    };

    let path = if is_ssh {
        let decoded = decode_ssh_url_bytes(raw_scheme_url_path(trimmed))?;
        if !ssh_path_is_representable(raw_scheme_url_path(trimmed)) {
            refused.set(true);
            return None;
        }
        let trimmed_bytes = strip_leading_slashes(&decoded);
        finish_remote_path(canonical_bytes_path(trimmed_bytes, is_forge), is_forge)
    } else {
        let raw_path = parsed.path().trim_start_matches('/');
        finish_remote_path(canonical_url_path(raw_path, is_forge)?, is_forge)
    };
    Some(if path.is_empty() {
        authority
    } else {
        format!("{authority}/{path}")
    })
}

/// The path of a `scheme://authority/path` URL exactly as written, including
/// any `?` or `#` part. Empty when the authority runs to the end of the input.
fn raw_scheme_url_path(input: &str) -> &str {
    let after_scheme = input.find("://").map_or(0, |i| i + 3);
    let rest = &input[after_scheme..];
    match rest.find(['/', '?', '#']) {
        Some(i) => &rest[i..],
        None => "",
    }
}

/// Whether an SSH path can be identified without ambiguity. Git sends the path
/// to the remote untouched, so a `?` or `#`, a `.` or `..` segment, or any
/// percent-encoded form of these cannot be told apart from a path that URL
/// parsing would have rewritten. Such remotes get no identity.
fn ssh_path_is_representable(raw: &str) -> bool {
    let Some(decoded) = decode_ssh_url_bytes(raw) else {
        return false;
    };
    [raw.as_bytes(), decoded.as_slice()].iter().all(|bytes| {
        !bytes
            .iter()
            .any(|&b| matches!(b, b'?' | b'#') || b.is_ascii_control())
            && bytes
                .split(|&b| b == b'/')
                .all(|segment| segment != b"." && segment != b"..")
    })
}

fn normalise_scp_url(trimmed: &str, refused: &std::cell::Cell<bool>) -> Option<String> {
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || trimmed.starts_with('.') {
        return None;
    }
    let first = trimmed.find(['/', '\\', ':', '[', '@'])?;
    let (user, rest) = match trimmed.as_bytes()[first] {
        b'/' | b'\\' => return None,
        b'@' => {
            let u = &trimmed[..first];
            if u.is_empty()
                || u.bytes()
                    .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
            {
                return None;
            }
            (Some(u), &trimmed[first + 1..])
        }
        _ => (None, trimmed),
    };
    let (raw_host, raw_path) = if let Some(after_open) = rest.strip_prefix('[') {
        let close = after_open.find(']')?;
        let ip_str = &after_open[..close];
        let addr: Ipv6Addr = ip_str.parse().ok()?;
        let after_bracket = &after_open[close + 1..];
        let path_part = after_bracket.strip_prefix(':')?;
        (format!("[{addr}]"), path_part)
    } else {
        let (host_str, path_part) = rest.split_once(':')?;
        if host_str.is_empty()
            || host_str.contains(['/', '\\', '@', '[', ']'])
            || host_str
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return None;
        }
        // Reject Windows drive letters (`C:\...`, `C:/...`, `C:repo`).
        if user.is_none() && host_str.len() == 1 {
            return None;
        }
        (host_str.to_ascii_lowercase(), path_part)
    };
    if raw_path.as_bytes().contains(&0) {
        return None;
    }
    if !ssh_path_is_representable(raw_path) {
        refused.set(true);
        return None;
    }

    // Map verified forge endpoints first, then strip user / fold case / strip `.git`.
    let (host, is_forge) = match canonical_forge_host(&raw_host, None, true) {
        Some(canonical) => (canonical.to_string(), true),
        None => (raw_host, false),
    };
    let authority = match user {
        Some(u) if !is_forge => format!("{}@{host}", canonical_user_bytes(u.as_bytes())),
        _ => host,
    };

    let raw_bytes = raw_path.as_bytes();
    let path = if is_forge {
        let stripped = strip_leading_slashes(raw_bytes);
        finish_remote_path(canonical_bytes_path(stripped, true), true)
    } else if raw_bytes.starts_with(b"/") {
        let stripped = strip_leading_slashes(raw_bytes);
        finish_remote_path(canonical_bytes_path(stripped, false), false)
    } else if raw_bytes.starts_with(b"~") {
        finish_remote_path(canonical_bytes_path(raw_bytes, false), false)
    } else {
        let rel = finish_remote_path(canonical_bytes_path(raw_bytes, false), false);
        if rel.is_empty() {
            String::new()
        } else {
            format!("~/{rel}")
        }
    };

    Some(if path.is_empty() {
        authority
    } else {
        format!("{authority}/{path}")
    })
}

fn strip_leading_slashes(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b != b'/').unwrap_or(bytes.len());
    &bytes[start..]
}

/// Percent-decodes an SSH URL component the way Git's `url_decode_mem` does
/// before passing the path bytes to `git-upload-pack`. Rejects NUL bytes.
fn decode_ssh_url_bytes(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                i += 3;
                (hi << 4) | lo
            } else {
                let literal = bytes[i];
                i += 1;
                literal
            }
        } else {
            let literal = bytes[i];
            i += 1;
            literal
        };
        if b == 0 {
            return None;
        }
        out.push(b);
    }
    Some(out)
}

/// RFC 3986 unreserved bytes: safe to percent-decode without changing URI
/// semantics.
fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

/// Bytes kept literal in a canonical path segment.
fn is_canonical_literal(b: u8) -> bool {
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
fn is_canonical_user_byte(b: u8) -> bool {
    is_unreserved(b)
        || matches!(
            b,
            b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
        )
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn upper_hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn push_pct(out: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(HEX[(byte >> 4) as usize] as char);
    out.push(HEX[(byte & 0x0f) as usize] as char);
}

fn push_literal(out: &mut String, byte: u8, fold_case: bool) {
    let ch = if fold_case {
        byte.to_ascii_lowercase()
    } else {
        byte
    };
    out.push(ch as char);
}

/// Canonicalises username bytes so the resulting authority never contains `:`
/// (credentials), `@`, or `/`.
fn canonical_user_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if is_canonical_user_byte(b) {
            out.push(b as char);
        } else {
            push_pct(&mut out, b);
        }
    }
    out
}

/// Canonicalises one non-SSH URL path segment under RFC 3986: decodes
/// percent-encoded unreserved bytes, normalises remaining percent-escapes to
/// uppercase hex, encodes non-canonical bytes, and folds ASCII case only when
/// `fold_case`. Rejects NUL (`%00`).
fn canonical_url_segment(segment: &str, fold_case: bool) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                let decoded = (hi << 4) | lo;
                if decoded == 0 {
                    return None;
                }
                if is_unreserved(decoded) {
                    push_literal(&mut out, decoded, fold_case);
                } else {
                    push_pct(&mut out, decoded);
                }
                i += 3;
                continue;
            }
        }
        let b = bytes[i];
        if b == 0 {
            return None;
        }
        if is_canonical_literal(b) {
            push_literal(&mut out, b, fold_case);
        } else {
            push_pct(&mut out, b);
        }
        i += 1;
    }
    Some(out)
}

/// Canonicalises one raw path segment (from SCP or a percent-decoded SSH URL).
fn canonical_bytes_segment(segment: &[u8], fold_case: bool) -> String {
    let mut out = String::with_capacity(segment.len());
    for &b in segment {
        if is_canonical_literal(b) {
            push_literal(&mut out, b, fold_case);
        } else {
            push_pct(&mut out, b);
        }
    }
    out
}

fn canonical_url_path(path: &str, fold_case: bool) -> Option<String> {
    let mut segments = Vec::new();
    for seg in path.split('/') {
        segments.push(canonical_url_segment(seg, fold_case)?);
    }
    Some(segments.join("/"))
}

fn canonical_bytes_path(path: &[u8], fold_case: bool) -> String {
    path.split(|&b| b == b'/')
        .map(|seg| canonical_bytes_segment(seg, fold_case))
        .collect::<Vec<_>>()
        .join("/")
}

/// Drops trailing slashes, and strips a trailing `.git` only when
/// `strip_git_suffix` is true (verified forges only).
fn finish_remote_path(path: String, strip_git_suffix: bool) -> String {
    let trimmed = path.trim_end_matches('/');
    if strip_git_suffix {
        trimmed
            .strip_suffix(".git")
            .unwrap_or(trimmed)
            .trim_end_matches('/')
            .to_string()
    } else {
        trimmed.to_string()
    }
}

/// Validates a canonical, credential-free remote identity of the form
/// `[user@]host[:port][/path]`. Rejects raw scheme URLs, credentials
/// (`user:pass@`), raw SCP syntax, malformed authorities, unmapped verified
/// forge aliases, forge usernames, and non-canonical path bytes.
fn is_valid_canonical_remote(remote: &str) -> bool {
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

/// The relative path of `path` under `root` joined with `/`, or `Ok(None)` when
/// `path` is `root` itself. Fails closed with [`IdentityWhy::UnsupportedPath`]
/// when either path cannot be resolved, `path` is outside `root`, or any
/// component is not valid UTF-8.
fn relative_posix(root: &Path, path: &Path) -> Result<Option<String>, IdentityWhy> {
    let root = dunce::canonicalize(root).map_err(|_| IdentityWhy::UnsupportedPath)?;
    let path = dunce::canonicalize(path).map_err(|_| IdentityWhy::UnsupportedPath)?;
    let rel = path
        .strip_prefix(&root)
        .map_err(|_| IdentityWhy::UnsupportedPath)?;
    posix_subpath(rel)
}

/// Converts a relative path into a UTF-8 POSIX subpath, rejecting any non-UTF-8
/// or traversal component rather than substituting lossy characters.
fn posix_subpath(rel: &Path) -> Result<Option<String>, IdentityWhy> {
    let mut parts: Vec<&str> = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_str().ok_or(IdentityWhy::UnsupportedPath)?;
                if text.is_empty() || text.contains('/') || text.contains('\\') {
                    return Err(IdentityWhy::UnsupportedPath);
                }
                parts.push(text);
            }
            Component::CurDir => {}
            _ => return Err(IdentityWhy::UnsupportedPath),
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

/// The branch a repository has checked out, read from its HEAD: in `.git`
/// for a clone, and in the directory a `.git` file names for a worktree.
/// None for a detached HEAD or one that cannot be read.
fn branch(repository: &Path) -> Option<String> {
    let dot = repository.join(".git");
    let git = if dot.is_file() {
        let pointer = std::fs::read_to_string(&dot).ok()?;
        let named = pointer.trim().strip_prefix("gitdir:")?.trim();
        repository.join(named)
    } else {
        dot
    };
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let name = head.trim().strip_prefix("ref: refs/heads/")?;
    (!name.is_empty()).then(|| name.to_string())
}

/// Walks up looking for `.git`. It is a directory in a normal clone and a file
/// in a worktree or a submodule, so the check is existence rather than kind.
///
/// Phase 2 hands this to `Repository::discover`, which knows about ceiling
/// directories and bare repositories. This is the part that has to work now.
fn find_repository(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

/// The last segment, falling back to the whole path for a root directory.
fn project_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn temp(name: &str) -> Scratch {
        Scratch::new(name)
    }

    #[test]
    fn names_a_plain_directory() {
        let scratch = temp("workbench-project-plain");
        let dir = scratch.join("plain-project");
        std::fs::create_dir_all(&dir).unwrap();
        let info = describe(&dir).unwrap();
        assert_eq!(info.name, "plain-project");
        assert!(!info.is_git);
        assert_eq!(info.repository, None);
    }

    #[test]
    fn refuses_something_that_is_not_a_directory() {
        let dir = temp("workbench-project-file");
        let file = dir.join("a-file");
        std::fs::write(&file, b"x").unwrap();
        assert!(describe(&file).is_err());
    }

    #[test]
    fn refuses_a_directory_that_is_not_there() {
        assert!(describe(Path::new("/no/such/directory/anywhere")).is_err());
    }

    #[test]
    fn finds_a_repository_at_the_directory_itself() {
        let dir = temp("workbench-project-repo");
        std::fs::create_dir_all(dir.join(".git")).unwrap();

        let info = describe(&dir).unwrap();
        assert!(info.is_git);
        assert_eq!(info.repository, Some(info.path.clone()));
    }

    // Opening a subdirectory should still show the whole repository's changes.
    #[test]
    fn finds_a_repository_above_the_directory() {
        let dir = temp("workbench-project-nested");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        let inner = dir.join("src/deep");
        std::fs::create_dir_all(&inner).unwrap();

        let info = describe(&inner).unwrap();
        assert!(info.is_git);
        assert_eq!(info.name, "deep");
        assert_eq!(
            info.repository,
            Some(
                dunce::canonicalize(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .to_string()
            )
        );
    }

    // What the agent is started in has to be a path every program takes.
    #[test]
    fn gives_a_path_without_the_verbatim_prefix() {
        let dir = temp("workbench-project-verbatim");
        let info = describe(&dir).unwrap();
        assert!(!info.path.starts_with(r"\\?\"), "{}", info.path);
        assert!(Path::new(&info.path).is_dir());
    }

    // A worktree and a submodule both carry .git as a file, not a directory.
    #[test]
    fn accepts_a_git_file_as_well_as_a_directory() {
        let dir = temp("workbench-project-worktree");
        std::fs::write(dir.join(".git"), b"gitdir: /elsewhere/.git/worktrees/x").unwrap();

        assert!(describe(&dir).unwrap().is_git);
    }

    #[test]
    fn names_the_branch_checked_out() {
        let dir = temp("workbench-project-branch");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/HEAD"), b"ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(describe(&dir).unwrap().branch.as_deref(), Some("feature/x"));

        std::fs::write(
            dir.join(".git/HEAD"),
            b"0123456789abcdef0123456789abcdef01234567\n",
        )
        .unwrap();
        assert_eq!(describe(&dir).unwrap().branch, None);

        let plain = temp("workbench-project-branch-plain");
        assert_eq!(describe(&plain).unwrap().branch, None);
    }

    #[test]
    fn names_a_worktree_s_branch_from_the_directory_its_git_file_names() {
        let dir = temp("workbench-project-branch-worktree");
        let gitdir = dir.join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(gitdir.join("HEAD"), b"ref: refs/heads/wt\n").unwrap();
        let tree = dir.join("wt");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), b"gitdir: ../main/.git/worktrees/wt\n").unwrap();
        assert_eq!(describe(&tree).unwrap().branch.as_deref(), Some("wt"));
    }

    #[test]
    fn returns_an_absolute_path() {
        let dir = temp("workbench-project-absolute");
        let info = describe(&dir).unwrap();
        assert!(Path::new(&info.path).is_absolute());
    }

    #[test]
    fn normalises_known_forge_remotes_and_verified_aliases_against_https() {
        let want = Some("github.com/elva-labs/chord".to_string());
        for raw in [
            "https://github.com/elva-labs/chord.git",
            "https://GitHub.COM/Elva-Labs/Chord/",
            "https://github.com/Elva-Labs/Ch%6Frd.git",
            "https://github.com:443/elva-labs/chord.git",
            "https://user@github.com/elva-labs/chord.git/",
            "https://user:token@github.com/elva-labs/chord.git",
            "http://github.com:80/ELVA-LABS/CHORD",
            "ssh://git@github.com/Elva-Labs/Chord.git",
            "ssh://git@github.com:22/elva-labs/chord.git",
            "ssh://git@ssh.github.com:443/Elva-Labs/Chord.git",
            "git://github.com/elva-labs/chord.git",
            "git://github.com:9418/Elva-Labs/Chord.git",
            "git@github.com:elva-labs/chord.git",
            "git@GitHub.com:Elva-Labs/Chord/",
            "git@github.com:/Elva-Labs/Chord.git",
            "github.com:elva-labs/chord.git",
        ] {
            let norm = normalise_remote_url(raw);
            assert_eq!(norm, want, "{raw}");
            assert!(
                ProjectIdentity::new(norm.unwrap(), None).is_some(),
                "canonical output must validate: {raw}"
            );
        }

        // Every verified forge alias maps to the same canonical host as HTTPS,
        // then drops the SSH user, folds ASCII path case, and strips `.git`.
        for (https, ssh_alias, expected) in [
            (
                "https://github.com/Acme/Repo.git",
                "ssh://git@ssh.github.com:443/Acme/Repo.git",
                "github.com/acme/repo",
            ),
            (
                "https://gitlab.com/Acme/Repo.git",
                "git@gitlab.com:acme/repo.git",
                "gitlab.com/acme/repo",
            ),
            (
                "https://gitlab.com/Acme/Repo.git",
                "ssh://git@altssh.gitlab.com:443/Acme/Repo.git",
                "gitlab.com/acme/repo",
            ),
            (
                "https://bitbucket.org/Acme/Repo.git",
                "git@bitbucket.org:acme/repo.git",
                "bitbucket.org/acme/repo",
            ),
            (
                "https://bitbucket.org/Acme/Repo.git",
                "git@ssh.bitbucket.org:Acme/Repo.git",
                "bitbucket.org/acme/repo",
            ),
            (
                "https://bitbucket.org/Acme/Repo.git",
                "ssh://git@altssh.bitbucket.org:443/Acme/Repo.git",
                "bitbucket.org/acme/repo",
            ),
            (
                "https://codeberg.org/Acme/Repo.git",
                "git@codeberg.org:acme/repo.git",
                "codeberg.org/acme/repo",
            ),
        ] {
            assert_eq!(
                normalise_remote_url(https).as_deref(),
                Some(expected),
                "{https}"
            );
            assert_eq!(
                normalise_remote_url(ssh_alias).as_deref(),
                Some(expected),
                "{ssh_alias}"
            );
        }

        // Unverified aliases, non-default ports, and suffix lookalikes never fold
        // into a forge identity and keep user, case, port, and `.git`.
        for (raw, expected) in [
            (
                "git@ssh.gitlab.com:Acme/Repo.git",
                "git@ssh.gitlab.com/~/Acme/Repo.git",
            ),
            (
                "ssh://git@ssh.bitbucket.org:443/Acme/Repo.git",
                "git@ssh.bitbucket.org:443/Acme/Repo.git",
            ),
            (
                "ssh://git@altssh.bitbucket.org/Acme/Repo.git",
                "git@altssh.bitbucket.org/Acme/Repo.git",
            ),
            (
                "ssh://git@altssh.bitbucket.org:2222/Acme/Repo.git",
                "git@altssh.bitbucket.org:2222/Acme/Repo.git",
            ),
            (
                "ssh://git@ssh.codeberg.org:443/Acme/Repo.git",
                "git@ssh.codeberg.org:443/Acme/Repo.git",
            ),
            (
                "ssh://git@ssh.github.com:2222/Acme/Repo.git",
                "git@ssh.github.com:2222/Acme/Repo.git",
            ),
            (
                "ssh://git@github.com:2222/Acme/Repo.git",
                "git@github.com:2222/Acme/Repo.git",
            ),
            (
                "git@github.com.evil:Acme/Repo.git",
                "git@github.com.evil/~/Acme/Repo.git",
            ),
        ] {
            assert_eq!(
                normalise_remote_url(raw).as_deref(),
                Some(expected),
                "{raw}"
            );
        }
    }

    #[test]
    fn normalises_non_forge_ssh_users_relative_vs_absolute_ipv6_ports_and_escaping() {
        // Equivalent pairs that must normalise identically.
        let equivalents: &[(&[&str], &str)] = &[
            // Home-relative SCP and ssh://~/ spellings match for the same user.
            (
                &[
                    "alice@build.example:repo.git",
                    "alice@build.example:~/repo.git",
                    "ssh://alice@build.example/~/repo.git",
                    "ssh://alice@build.example/%7E/repo.git",
                    "ssh://alice:secret-pass@build.example:22/~/repo.git",
                ],
                "alice@build.example/~/repo.git",
            ),
            // Absolute SCP and ssh:// spellings match for the same user.
            (
                &[
                    "alice@build.example:/srv/repo.git",
                    "ssh://alice@build.example/srv/repo.git",
                    "ssh://alice:secret@build.example:22/srv/repo.git/",
                ],
                "alice@build.example/srv/repo.git",
            ),
            // Bracket-aware IPv6 in SCP and URL forms (home-relative and absolute).
            (
                &[
                    "git@[2001:db8::1]:team/repo.git",
                    "git@[2001:0db8::1]:~/team/repo.git",
                    "ssh://git@[2001:0db8::1]/~/team/repo.git",
                ],
                "git@[2001:db8::1]/~/team/repo.git",
            ),
            (
                &[
                    "git@[2001:db8::1]:/team/repo.git",
                    "ssh://git@[2001:0db8::1]/team/repo.git",
                    "ssh://git@[2001:db8::1]:22/team/repo.git",
                ],
                "git@[2001:db8::1]/team/repo.git",
            ),
            // Canonical path escaping on HTTP/HTTPS decodes unreserved bytes.
            (
                &[
                    "https://git.example.com/team/%72epo.git",
                    "https://git.example.com/team/repo.git",
                ],
                "git.example.com/team/repo.git",
            ),
            // SSH URL and SCP paths canonicalise from the path bytes Git sends:
            // reserved characters `@`, `:`, `+`, and escaped `/` match SCP.
            (
                &[
                    "alice@host:/srv/a@b.git",
                    "ssh://alice@host/srv/a%40b.git",
                    "ssh://alice@host/srv/a@b.git",
                ],
                "alice@host/srv/a@b.git",
            ),
            (
                &[
                    "alice@host:/srv/a:b.git",
                    "ssh://alice@host/srv/a%3Ab.git",
                    "ssh://alice@host/srv/a:b.git",
                ],
                "alice@host/srv/a:b.git",
            ),
            (
                &[
                    "alice@host:/srv/a+b.git",
                    "ssh://alice@host/srv/a%2Bb.git",
                    "ssh://alice@host/srv/a+b.git",
                ],
                "alice@host/srv/a+b.git",
            ),
            (
                &[
                    "alice@host:/srv/a/b.git",
                    "ssh://alice@host/srv/a%2Fb.git",
                    "ssh://alice@host/srv/a/b.git",
                ],
                "alice@host/srv/a/b.git",
            ),
            (
                &[
                    "alice@host:/srv/a%40b.git",
                    "ssh://alice@host/srv/a%2540b.git",
                ],
                "alice@host/srv/a%2540b.git",
            ),
            (
                &[
                    "alice@build.example:/team/100%.git",
                    "ssh://alice@build.example/team/100%25.git",
                ],
                "alice@build.example/team/100%25.git",
            ),
            (
                &[
                    "alice@build.example:/team/100%25.git",
                    "ssh://alice@build.example/team/100%2525.git",
                ],
                "alice@build.example/team/100%2525.git",
            ),
            (
                &[
                    "alice@build.example:/team/café.git",
                    "ssh://alice@build.example/team/caf%c3%a9.git",
                    "ssh://alice@build.example/team/caf%C3%A9.git",
                ],
                "alice@build.example/team/caf%C3%A9.git",
            ),
            // Non-default ports preserved.
            (
                &["ssh://git@Git.Example.COM:2222/Team/MyRepo.git"],
                "git@git.example.com:2222/Team/MyRepo.git",
            ),
            (
                &["https://Git.Example.COM:8443/Team/MyRepo.git"],
                "git.example.com:8443/Team/MyRepo.git",
            ),
        ];
        for (inputs, expected) in equivalents {
            for raw in *inputs {
                let norm = normalise_remote_url(raw);
                assert_eq!(norm.as_deref(), Some(*expected), "{raw}");
                assert!(
                    ProjectIdentity::new(norm.unwrap(), None).is_some(),
                    "canonical output must validate: {raw}"
                );
            }
        }

        // Deliberately distinct pairs that must NOT collapse.
        let distinct: &[(&str, &str)] = &[
            // Non-forge `.git` suffix is preserved: `/srv/repo` and `/srv/repo.git`
            // are distinct bare directories on general hosts.
            ("alice@host:/srv/repo", "alice@host:/srv/repo.git"),
            ("ssh://alice@host/srv/repo", "ssh://alice@host/srv/repo.git"),
            (
                "https://git.example.com/team/repo",
                "https://git.example.com/team/repo.git",
            ),
            // Literal `%40` versus literal `@` in SCP stay distinct.
            ("alice@host:/srv/a%40b.git", "alice@host:/srv/a@b.git"),
            // HTTP/HTTPS keeps escaped `%2F` distinct from path separator `/`.
            (
                "https://git.example.com/group%2Fsub/repo",
                "https://git.example.com/group/sub/repo",
            ),
            // Different SSH users on a non-forge host.
            ("alice@build.example:repo.git", "bob@build.example:repo.git"),
            (
                "ssh://alice@build.example/~/repo.git",
                "ssh://bob@build.example/~/repo.git",
            ),
            // Relative (~/) vs absolute (/) on a non-forge SSH host.
            (
                "alice@build.example:repo.git",
                "alice@build.example:/repo.git",
            ),
            (
                "ssh://alice@build.example/~/repo.git",
                "ssh://alice@build.example/repo.git",
            ),
            // Path case preserved on non-forge hosts.
            (
                "https://git.example.com/Team/MyRepo.git",
                "https://git.example.com/team/myrepo.git",
            ),
            (
                "ssh://git@git.example.com/Team/MyRepo.git",
                "ssh://git@git.example.com/team/myrepo.git",
            ),
            // Non-default port vs default port.
            (
                "ssh://git@git.example.com:2222/team/repo.git",
                "ssh://git@git.example.com/team/repo.git",
            ),
            (
                "https://github.com:8443/acme/repo.git",
                "https://github.com/acme/repo.git",
            ),
            // Literal % vs literal %25 in SCP.
            (
                "alice@build.example:/team/100%.git",
                "alice@build.example:/team/100%25.git",
            ),
        ];
        for (a, b) in distinct {
            let na = normalise_remote_url(a).expect(a);
            let nb = normalise_remote_url(b).expect(b);
            assert_ne!(na, nb, "{a} vs {b} both became {na}");
        }

        // Local paths have no remote host.
        for local in [
            "",
            "   ",
            "file:///tmp/repo.git",
            "/Users/sam/repos/chord.git",
            "../other.git",
            "./other:repo.git",
            r"C:\repos\chord.git",
            "C:/repos/chord.git",
            "C:repo.git",
            r"\\server\share\repo.git",
            "@host:repo.git",
            "[not-ipv6]:repo.git",
            "ssh://alice@host/srv/a%00b.git",
            // SSH paths Git would send differently from what URL parsing
            // leaves behind are never identified.
            "ssh://alice@host/srv/repo#backup.git",
            "ssh://alice@host/srv/repo?backup.git",
            "ssh://alice@host/srv/repo%23backup.git",
            "ssh://alice@host/srv/repo%3Fbackup.git",
            "ssh://alice@host/srv/repo%3fbackup.git",
            "ssh://alice@host?x/srv/repo.git",
            "ssh://alice@host#x/srv/repo.git",
            "ssh://alice@host/srv/link/../repo.git",
            "ssh://alice@host/srv/./repo.git",
            "ssh://alice@host/srv/repo.git/..",
            "ssh://alice@host/srv/link/%2e%2e/repo.git",
            "ssh://alice@host/srv/link/%2E%2E/repo.git",
            "ssh://alice@host/srv/link/.%2e/repo.git",
            "ssh://alice@host/srv/%2e/repo.git",
            "ssh://alice@host/srv/link%2F..%2Frepo.git",
            "ssh://alice@host/srv/link%2f%2e%2e%2frepo.git",
            "alice@host:/srv/repo#backup.git",
            "alice@host:/srv/repo?backup.git",
            "alice@host:/srv/link/../repo.git",
            "alice@host:/srv/./repo.git",
            "alice@host:srv/%2e%2e/repo.git",
            "git@github.com:acme/../repo.git",
            "ssh://git@github.com/acme/repo.git?x",
        ] {
            assert_eq!(normalise_remote_url(local), None, "{local}");
        }
    }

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
    fn structured_identity_prevents_hash_and_delimiter_collisions() {
        // Subfolder `apps/web` inside `team/repo.git` versus a remote whose
        // path literally continues with `/apps/web.git`.
        let sub_id = ProjectIdentity::new(
            normalise_remote_url("git@host:team/repo.git").unwrap(),
            Some("apps/web".into()),
        )
        .unwrap();
        let hash_in_remote = ProjectIdentity::new(
            normalise_remote_url("git@host:team/repo/apps/web.git").unwrap(),
            None,
        )
        .unwrap();
        assert_ne!(sub_id, hash_in_remote);
        assert_ne!(sub_id.hash_input(), hash_in_remote.hash_input());
        assert_eq!(sub_id.display(), "git@host/~/team/repo.git · apps/web");
        assert_eq!(
            hash_in_remote.display(),
            "git@host/~/team/repo/apps/web.git"
        );

        // Length-delimited encoding separates literal `#`, `%`, and `/`
        // boundaries between remote and subpath.
        let a = ProjectIdentity::new("host/a%23b", Some("c%23d".into())).unwrap();
        let b = ProjectIdentity::new("host/a", Some("b#c%23d".into())).unwrap();
        let c = ProjectIdentity::new("host/a%23b%23c%23d", None).unwrap();
        assert_ne!(a.hash_input(), b.hash_input());
        assert_ne!(a.hash_input(), c.hash_input());
        assert_ne!(b.hash_input(), c.hash_input());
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

    #[test]
    fn rejects_invalid_and_non_utf8_subpaths() {
        // Relative paths outside root fail closed.
        let scratch = temp("workbench-project-subpath");
        let root = scratch.join("root");
        let outside = scratch.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        assert_eq!(
            relative_posix(&root, &outside),
            Err(IdentityWhy::UnsupportedPath)
        );
        assert_eq!(relative_posix(&root, &root), Ok(None));

        // Parent traversal in subpath is rejected.
        assert_eq!(
            posix_subpath(Path::new("../escape")),
            Err(IdentityWhy::UnsupportedPath)
        );
        assert_eq!(
            ProjectIdentity::new("github.com/acme/repo", Some("../escape".into())),
            None
        );
        assert_eq!(
            ProjectIdentity::new("github.com/acme/repo", Some(String::new())),
            None
        );

        #[cfg(unix)]
        {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;
            let non_utf8 = Path::new(OsStr::from_bytes(b"apps/bad-\xff-dir"));
            assert_eq!(posix_subpath(non_utf8), Err(IdentityWhy::UnsupportedPath));
        }
    }

    #[test]
    fn identifies_a_project_from_origin_or_its_only_remote() {
        let dir = temp("workbench-project-identity");
        let plain = dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let info = describe(&plain).unwrap();
        assert_eq!(info.identity, None);
        assert_eq!(info.identity_why, Some(IdentityWhy::NoRemote));

        let repo_dir = dir.join("repo");
        let repo = Repository::init(&repo_dir).unwrap();
        assert_eq!(identify(&repo_dir), Err(IdentityWhy::NoRemote));

        // A single non-origin remote works.
        repo.remote("upstream", "git@github.com:elva-labs/chord.git")
            .unwrap();
        assert_eq!(
            identify(&repo_dir),
            Ok(ProjectIdentity {
                remote: "github.com/elva-labs/chord".to_string(),
                subpath: None,
            })
        );

        // Several remotes without origin cannot sync.
        repo.remote("fork", "https://github.com/someone/chord.git")
            .unwrap();
        assert_eq!(identify(&repo_dir), Err(IdentityWhy::MultipleRemotes));

        // Adding origin settles the identity.
        repo.remote("origin", "https://GitHub.com/Elva-Labs/Chord/")
            .unwrap();
        let info = describe(&repo_dir).unwrap();
        assert_eq!(
            info.identity,
            Some(ProjectIdentity {
                remote: "github.com/elva-labs/chord".to_string(),
                subpath: None,
            })
        );
        assert_eq!(info.identity_why, None);

        // A subfolder inside a repository carries its relative path separately.
        let sub = repo_dir.join("apps/web");
        std::fs::create_dir_all(&sub).unwrap();
        let sub_info = describe(&sub).unwrap();
        assert_eq!(
            sub_info.identity,
            Some(ProjectIdentity {
                remote: "github.com/elva-labs/chord".to_string(),
                subpath: Some("apps/web".to_string()),
            })
        );
        assert_eq!(sub_info.identity_why, None);

        // A local-only remote cannot match across machines.
        let local_dir = dir.join("local-remote");
        let local_repo = Repository::init(&local_dir).unwrap();
        local_repo.remote("origin", "/tmp/bare.git").unwrap();
        assert_eq!(identify(&local_dir), Err(IdentityWhy::LocalRemote));

        // A remote host with a path that cannot be matched safely has its own reason.
        for (name, url) in [
            ("dotdot", "ssh://alice@host/srv/link/../repo.git"),
            ("pct", "ssh://alice@host/srv/repo%23backup.git"),
            ("scp", "alice@host:srv/repo?x.git"),
        ] {
            let dir_x = dir.join(name);
            let repo_x = Repository::init(&dir_x).unwrap();
            repo_x.remote("origin", url).unwrap();
            assert_eq!(
                identify(&dir_x),
                Err(IdentityWhy::UnsupportedRemotePath),
                "{url}"
            );
        }
    }
}
