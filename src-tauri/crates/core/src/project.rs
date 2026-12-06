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
}

/// A project's structured identity across machines: its normalised git remote,
/// and the folder's POSIX path from the repository root when opened in a
/// subfolder.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIdentity {
    /// The normalised remote (`host[:port]/path`, or `user@host[:port]/path`
    /// for non-forge SSH hosts).
    pub remote: String,
    /// The folder's POSIX path from the repository root when it is a subfolder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subpath: Option<String>,
}

impl ProjectIdentity {
    /// Builds a validated identity, returning `None` when `remote` is empty or
    /// malformed, or `subpath` is empty or contains invalid path segments.
    pub fn new(remote: impl Into<String>, subpath: Option<String>) -> Option<Self> {
        let identity = ProjectIdentity {
            remote: remote.into(),
            subpath,
        };
        identity.is_valid().then_some(identity)
    }

    /// Whether both `remote` and any `subpath` are well formed.
    pub fn is_valid(&self) -> bool {
        if self.remote.is_empty()
            || self.remote.trim() != self.remote
            || self.remote.bytes().any(|b| b < 0x20 || b == 0x7f)
        {
            return false;
        }
        if let Some(sub) = &self.subpath {
            if sub.is_empty()
                || sub.contains('\\')
                || sub.bytes().any(|b| b < 0x20 || b == 0x7f)
                || sub
                    .split('/')
                    .any(|seg| seg.is_empty() || seg == "." || seg == "..")
            {
                return false;
            }
        }
        true
    }

    /// Parses a structured identity from a JSON record field value.
    pub fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let remote = object.get("remote")?.as_str()?.to_string();
        let subpath = match object.get("subpath") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => return None,
        };
        ProjectIdentity::new(remote, subpath)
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
    let repo = Repository::discover(path).map_err(|_| IdentityWhy::NoRemote)?;
    let url = chosen_remote_url(&repo)?;
    let remote = normalise_remote_url(&url).ok_or(IdentityWhy::LocalRemote)?;
    let workdir = repo.workdir().ok_or(IdentityWhy::LocalRemote)?;
    let subpath = relative_posix(workdir, path)?;
    ProjectIdentity::new(remote, subpath).ok_or(IdentityWhy::UnsupportedPath)
}

/// Known git forges where the SSH transport user is shared (`git`) rather than
/// a per-user filesystem namespace, and repository paths are ASCII
/// case-insensitive.
const KNOWN_FORGES: &[&str] = &[
    "github.com",
    "ssh.github.com",
    "gitlab.com",
    "ssh.gitlab.com",
    "bitbucket.org",
    "ssh.bitbucket.org",
    "codeberg.org",
    "ssh.codeberg.org",
];

fn is_known_forge(host: &str) -> bool {
    KNOWN_FORGES.contains(&host)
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
/// - Drops the scheme, default ports, passwords/tokens, trailing slashes and a
///   trailing `.git`, and lowercases the host.
/// - Drops the SSH transport user and folds path ASCII case only for known
///   forges (`github.com`, `gitlab.com`, `bitbucket.org`, `codeberg.org`, and
///   their `ssh.` hosts).
/// - For all other SSH hosts, keeps the username (never a password) and keeps
///   home-relative paths (`~/` or SCP relative paths) distinct from absolute
///   paths.
/// - Applies one canonical path escaping to URL and SCP inputs (percent-decoding
///   RFC 3986 unreserved characters and encoding reserved/non-ASCII bytes as
///   uppercase `%XX`).
/// - Handles bracketed IPv6 hosts in both URL and SCP forms.
/// - Returns `None` for local paths (`file://`, bare paths, Windows drive
///   paths).
pub fn normalise_remote_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        return normalise_scheme_url(trimmed);
    }
    normalise_scp_url(trimmed)
}

fn normalise_scheme_url(trimmed: &str) -> Option<String> {
    let parsed = url::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme == "file" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let is_ssh = matches!(scheme.as_str(), "ssh" | "git+ssh" | "ssh+git");
    let forge = is_known_forge(&host);
    let default_port = match scheme.as_str() {
        "ssh" | "git+ssh" | "ssh+git" => Some(22),
        "git" => Some(9418),
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    let host_port = match parsed.port().filter(|port| Some(*port) != default_port) {
        Some(port) => format!("{host}:{port}"),
        None => host,
    };
    let authority = if is_ssh && !forge && !parsed.username().is_empty() {
        // `username()` excludes any password component.
        let user = canonical_url_segment(parsed.username(), false);
        format!("{user}@{host_port}")
    } else {
        host_port
    };
    let raw_path = parsed.path().trim_start_matches('/');
    let path = finish_remote_path(canonical_url_path(raw_path, forge));
    Some(if path.is_empty() {
        authority
    } else {
        format!("{authority}/{path}")
    })
}

fn normalise_scp_url(trimmed: &str) -> Option<String> {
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
    let (host, raw_path) = if let Some(after_open) = rest.strip_prefix('[') {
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

    let forge = is_known_forge(&host);
    let authority = match user {
        Some(u) if !forge => format!("{}@{host}", canonical_scp_segment(u, false)),
        _ => host,
    };

    let path = if forge {
        let stripped = raw_path.trim_start_matches('/');
        finish_remote_path(canonical_scp_path(stripped, true))
    } else if let Some(abs) = raw_path.strip_prefix('/') {
        finish_remote_path(canonical_scp_path(abs.trim_start_matches('/'), false))
    } else if raw_path.starts_with('~') {
        finish_remote_path(canonical_scp_path(raw_path, false))
    } else {
        let rel = finish_remote_path(canonical_scp_path(raw_path, false));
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

/// RFC 3986 unreserved bytes: safe to percent-decode without changing URI
/// semantics.
fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~')
}

/// Bytes kept literal in a canonical path segment across URL and SCP inputs.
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

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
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

/// Canonicalises one URL path segment: decodes percent-encoded unreserved
/// bytes, normalises remaining percent-escapes to uppercase hex, encodes
/// non-canonical bytes, and folds ASCII case only when `fold_case`.
fn canonical_url_segment(segment: &str, fold_case: bool) -> String {
    let bytes = segment.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                let decoded = (hi << 4) | lo;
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
        if is_canonical_literal(b) {
            push_literal(&mut out, b, fold_case);
        } else {
            push_pct(&mut out, b);
        }
        i += 1;
    }
    out
}

/// Canonicalises one literal SCP path segment into the same canonical escaping
/// as URL path segments.
fn canonical_scp_segment(segment: &str, fold_case: bool) -> String {
    let mut out = String::with_capacity(segment.len());
    for &b in segment.as_bytes() {
        if is_canonical_literal(b) {
            push_literal(&mut out, b, fold_case);
        } else {
            push_pct(&mut out, b);
        }
    }
    out
}

fn canonical_url_path(path: &str, fold_case: bool) -> String {
    path.split('/')
        .map(|seg| canonical_url_segment(seg, fold_case))
        .collect::<Vec<_>>()
        .join("/")
}

fn canonical_scp_path(path: &str, fold_case: bool) -> String {
    path.split('/')
        .map(|seg| canonical_scp_segment(seg, fold_case))
        .collect::<Vec<_>>()
        .join("/")
}

/// Drops trailing slashes and a trailing `.git` from a canonicalised path.
fn finish_remote_path(path: String) -> String {
    let trimmed = path.trim_end_matches('/');
    let without_git = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    without_git.trim_end_matches('/').to_string()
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
    fn normalises_known_forge_remotes_across_schemes_users_case_and_escaping() {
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
            "git://github.com/elva-labs/chord.git",
            "git://github.com:9418/Elva-Labs/Chord.git",
            "git@github.com:elva-labs/chord.git",
            "git@GitHub.com:Elva-Labs/Chord/",
            "git@github.com:/Elva-Labs/Chord.git",
            "github.com:elva-labs/chord.git",
        ] {
            assert_eq!(normalise_remote_url(raw), want, "{raw}");
        }

        // All four known forges and their ssh. hosts drop the SSH user and fold path case.
        for (a, b, expected) in [
            (
                "https://gitlab.com/Acme/Repo.git",
                "git@gitlab.com:acme/repo.git",
                "gitlab.com/acme/repo",
            ),
            (
                "https://bitbucket.org/Acme/Repo.git",
                "git@bitbucket.org:acme/repo.git",
                "bitbucket.org/acme/repo",
            ),
            (
                "https://codeberg.org/Acme/Repo.git",
                "git@codeberg.org:acme/repo.git",
                "codeberg.org/acme/repo",
            ),
            (
                "ssh://git@ssh.github.com:443/Acme/Repo.git",
                "ssh://other@ssh.github.com:443/acme/repo",
                "ssh.github.com:443/acme/repo",
            ),
            (
                "ssh://git@ssh.gitlab.com:443/Acme/Repo.git",
                "ssh://someone@ssh.gitlab.com:443/acme/repo.git",
                "ssh.gitlab.com:443/acme/repo",
            ),
            (
                "ssh://git@ssh.bitbucket.org:443/Acme/Repo.git",
                "ssh://someone@ssh.bitbucket.org:443/acme/repo.git",
                "ssh.bitbucket.org:443/acme/repo",
            ),
            (
                "ssh://git@ssh.codeberg.org:443/Acme/Repo.git",
                "ssh://someone@ssh.codeberg.org:443/acme/repo.git",
                "ssh.codeberg.org:443/acme/repo",
            ),
        ] {
            assert_eq!(normalise_remote_url(a).as_deref(), Some(expected), "{a}");
            assert_eq!(normalise_remote_url(b).as_deref(), Some(expected), "{b}");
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
                "alice@build.example/~/repo",
            ),
            // Absolute SCP and ssh:// spellings match for the same user.
            (
                &[
                    "alice@build.example:/srv/repo.git",
                    "ssh://alice@build.example/srv/repo.git",
                    "ssh://alice:secret@build.example:22/srv/repo.git/",
                ],
                "alice@build.example/srv/repo",
            ),
            // Bracket-aware IPv6 in SCP and URL forms (home-relative and absolute).
            (
                &[
                    "git@[2001:db8::1]:team/repo.git",
                    "git@[2001:0db8::1]:~/team/repo.git",
                    "ssh://git@[2001:0db8::1]/~/team/repo.git",
                ],
                "git@[2001:db8::1]/~/team/repo",
            ),
            (
                &[
                    "git@[2001:db8::1]:/team/repo.git",
                    "ssh://git@[2001:0db8::1]/team/repo.git",
                    "ssh://git@[2001:db8::1]:22/team/repo.git",
                ],
                "git@[2001:db8::1]/team/repo",
            ),
            // Canonical path escaping shared between URL and SCP inputs.
            (
                &[
                    "https://git.example.com/team/%72epo.git",
                    "https://git.example.com/team/repo.git",
                ],
                "git.example.com/team/repo",
            ),
            (
                &[
                    "alice@build.example:/team/repo#apps.git",
                    "ssh://alice@build.example/team/repo%23apps.git",
                ],
                "alice@build.example/team/repo%23apps",
            ),
            (
                &[
                    "alice@build.example:/team/100%.git",
                    "ssh://alice@build.example/team/100%25.git",
                ],
                "alice@build.example/team/100%25",
            ),
            (
                &[
                    "alice@build.example:/team/100%25.git",
                    "ssh://alice@build.example/team/100%2525.git",
                ],
                "alice@build.example/team/100%2525",
            ),
            (
                &[
                    "alice@build.example:/team/café.git",
                    "ssh://alice@build.example/team/caf%c3%a9.git",
                    "ssh://alice@build.example/team/caf%C3%A9.git",
                ],
                "alice@build.example/team/caf%C3%A9",
            ),
            // Non-default ports preserved.
            (
                &["ssh://git@Git.Example.COM:2222/Team/MyRepo.git"],
                "git@git.example.com:2222/Team/MyRepo",
            ),
            (
                &["https://Git.Example.COM:8443/Team/MyRepo.git"],
                "git.example.com:8443/Team/MyRepo",
            ),
        ];
        for (inputs, expected) in equivalents {
            for raw in *inputs {
                assert_eq!(
                    normalise_remote_url(raw).as_deref(),
                    Some(*expected),
                    "{raw}"
                );
            }
        }

        // Deliberately distinct pairs that must NOT collapse.
        let distinct: &[(&str, &str)] = &[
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
        ] {
            assert_eq!(normalise_remote_url(local), None, "{local}");
        }
    }

    #[test]
    fn structured_identity_prevents_hash_and_delimiter_collisions() {
        // Review M2 colliding pair: subfolder `apps/web` inside `team/repo`
        // versus a remote whose path literally contains `#apps/web`.
        let sub_id = ProjectIdentity::new(
            normalise_remote_url("git@host:team/repo.git").unwrap(),
            Some("apps/web".into()),
        )
        .unwrap();
        let hash_in_remote = ProjectIdentity::new(
            normalise_remote_url("git@host:team/repo#apps/web.git").unwrap(),
            None,
        )
        .unwrap();
        assert_ne!(sub_id, hash_in_remote);
        assert_ne!(sub_id.hash_input(), hash_in_remote.hash_input());
        assert_eq!(sub_id.display(), "git@host/~/team/repo · apps/web");
        assert_eq!(hash_in_remote.display(), "git@host/~/team/repo%23apps/web");

        // Even raw length-delimited encoding separates literal `#`, `%`, and `/`
        // boundaries between remote and subpath.
        let a = ProjectIdentity::new("host/a#b", Some("c%23d".into())).unwrap();
        let b = ProjectIdentity::new("host/a", Some("b#c%23d".into())).unwrap();
        let c = ProjectIdentity::new("host/a#b#c%23d", None).unwrap();
        assert_ne!(a.hash_input(), b.hash_input());
        assert_ne!(a.hash_input(), c.hash_input());
        assert_ne!(b.hash_input(), c.hash_input());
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
    }
}
