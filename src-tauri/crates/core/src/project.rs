//! The project the workbench is pointed at.
//!
//! One window, one project, one agent, one worktree. Everything else reads
//! from here: the agent spawns in this directory, the changes pane watches it,
//! and the session index is keyed by it. Before this existed the three each
//! answered "which directory" separately, and the answer was `"."`.

use std::path::{Component, Path, PathBuf};

use git2::Repository;
use serde::Serialize;

/// Why a project has no identity for syncing across machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IdentityWhy {
    /// Not a git repository, or has no remote.
    NoRemote,
    /// Has several remotes and none is named `origin`.
    MultipleRemotes,
    /// Its remote points at a folder on this machine rather than a host.
    LocalRemote,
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
    /// The project's identity across machines: its normalised git remote, and
    /// the folder's path from the repository root when it is a subfolder.
    pub identity: Option<String>,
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

/// The project's identity across machines: the normalised URL of the remote
/// named `origin`, or of the only remote when there is one and it has another
/// name, with `#<relative/path>` appended when `path` is a folder inside the
/// repository.
pub fn identify(path: &Path) -> Result<String, IdentityWhy> {
    let repo = Repository::discover(path).map_err(|_| IdentityWhy::NoRemote)?;
    let url = chosen_remote_url(&repo)?;
    let normalised = normalise_remote_url(&url).ok_or(IdentityWhy::LocalRemote)?;
    let subfolder = repo.workdir().and_then(|root| relative_posix(root, path));
    match subfolder {
        Some(sub) => Ok(format!("{normalised}#{sub}")),
        None => Ok(normalised),
    }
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

/// Normalises a git remote URL to `host[/path]`: drops the scheme, any user
/// info, a trailing `.git` and trailing slashes, converts `git@host:path` to
/// `host/path`, and lowercases the host. Returns `None` for local paths with
/// no remote host (`file://`, bare paths, Windows drive paths).
pub fn normalise_remote_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        let parsed = url::Url::parse(trimmed).ok()?;
        if parsed.scheme().eq_ignore_ascii_case("file") {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        if host.is_empty() {
            return None;
        }
        let default_port = match parsed.scheme() {
            "ssh" => Some(22),
            "git" => Some(9418),
            _ => None,
        };
        let authority = match parsed.port().filter(|port| Some(*port) != default_port) {
            Some(port) => format!("{host}:{port}"),
            None => host,
        };
        let path = clean_remote_path(parsed.path());
        return Some(if path.is_empty() {
            authority
        } else {
            format!("{authority}/{path}")
        });
    }
    // SCP-like syntax: `[user@]host:path`. Exclude Windows drive letters
    // (`C:\...`, `C:/...`) and local paths with a slash before `:`.
    let (left, right) = trimmed.split_once(':')?;
    if left.contains('/') || left.contains('\\') || left.len() < 2 {
        return None;
    }
    let host_part = match left.rsplit_once('@') {
        Some((_, host)) => host,
        None => left,
    };
    let host = host_part.trim().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let path = clean_remote_path(right);
    Some(if path.is_empty() {
        host
    } else {
        format!("{host}/{path}")
    })
}

/// Drops leading and trailing slashes and a trailing `.git` from a remote path.
fn clean_remote_path(path: &str) -> &str {
    let trimmed = path.trim_start_matches('/').trim_end_matches('/');
    let without_git = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    without_git.trim_end_matches('/')
}

/// The relative path of `path` under `root` joined with `/`, or `None` when
/// `path` is `root` itself or not under it.
fn relative_posix(root: &Path, path: &Path) -> Option<String> {
    let root = dunce::canonicalize(root).ok()?;
    let path = dunce::canonicalize(path).ok()?;
    let rel = path.strip_prefix(&root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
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
    fn normalises_remote_urls_across_schemes_users_and_suffixes() {
        let want = Some("github.com/elva-labs/chord".to_string());
        for raw in [
            "https://github.com/elva-labs/chord.git",
            "https://GitHub.COM/elva-labs/chord/",
            "https://user@github.com/elva-labs/chord.git/",
            "https://user:token@github.com/elva-labs/chord.git",
            "http://github.com/elva-labs/chord",
            "ssh://git@github.com/elva-labs/chord.git",
            "ssh://git@github.com:22/elva-labs/chord.git",
            "git://github.com/elva-labs/chord.git",
            "git@github.com:elva-labs/chord.git",
            "git@GitHub.com:elva-labs/chord/",
            "git@github.com:/elva-labs/chord.git",
            "github.com:elva-labs/chord.git",
        ] {
            assert_eq!(normalise_remote_url(raw), want, "{raw}");
        }
        // Path case and non-default ports are preserved; host is lowercased.
        assert_eq!(
            normalise_remote_url("ssh://git@Git.Example.COM:2222/Team/MyRepo.git"),
            Some("git.example.com:2222/Team/MyRepo".to_string())
        );
        // Local paths have no remote host.
        for local in [
            "",
            "   ",
            "file:///tmp/repo.git",
            "/Users/sam/repos/chord.git",
            "../other.git",
            r"C:\repos\chord.git",
            "C:/repos/chord.git",
        ] {
            assert_eq!(normalise_remote_url(local), None, "{local}");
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
            Ok("github.com/elva-labs/chord".to_string())
        );

        // Several remotes without origin cannot sync.
        repo.remote("fork", "https://github.com/someone/chord.git")
            .unwrap();
        assert_eq!(identify(&repo_dir), Err(IdentityWhy::MultipleRemotes));

        // Adding origin settles the identity.
        repo.remote("origin", "https://GitHub.com/elva-labs/chord/")
            .unwrap();
        let info = describe(&repo_dir).unwrap();
        assert_eq!(info.identity.as_deref(), Some("github.com/elva-labs/chord"));
        assert_eq!(info.identity_why, None);

        // A subfolder inside a repository carries its relative path.
        let sub = repo_dir.join("apps/web");
        std::fs::create_dir_all(&sub).unwrap();
        let sub_info = describe(&sub).unwrap();
        assert_eq!(
            sub_info.identity.as_deref(),
            Some("github.com/elva-labs/chord#apps/web")
        );
        assert_eq!(sub_info.identity_why, None);

        // A local-only remote cannot match across machines.
        let local_dir = dir.join("local-remote");
        let local_repo = Repository::init(&local_dir).unwrap();
        local_repo.remote("origin", "/tmp/bare.git").unwrap();
        assert_eq!(identify(&local_dir), Err(IdentityWhy::LocalRemote));
    }
}
