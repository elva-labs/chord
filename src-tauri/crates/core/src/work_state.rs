//! How the work in a checkout stands, as the `work` record carries it to
//! the user's other machines: the branch and its commit, the last commit
//! of its upstream as this machine knows it, how many commits no remote
//! branch has, and the files that differ from the commit, the first of
//! them by path with a mark each. Read with git alone; nothing is written.
//!
//! An untracked folder counts as one changed path, as `git status` lists
//! it, so a large folder nobody ignored costs one entry. Commits not
//! pushed are counted up to [`UNPUSHED_MOST`], and only in a repository
//! with a remote it has fetched from. When git fails to say how the files
//! or the commits stand, the state says it is unavailable instead of
//! counting none.
//!
//! [`fingerprint`] reads the times git's own files last changed, so a
//! caller can tell a checkout whose commits, refs and index did not move.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use git2::{Repository, Status, StatusOptions};
use serde::{Deserialize, Serialize};

/// The most changed files named by path; the rest are counted.
pub const NAMED_MOST: usize = 50;

/// The most commits not pushed that are counted; more read as this many.
pub const UNPUSHED_MOST: u64 = 999;

/// How a changed file differs from the commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mark {
    Added,
    Changed,
    Removed,
    Staged,
}

/// One changed file, by its path from the checkout's root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedPath {
    pub path: String,
    pub mark: Mark,
}

/// The files that differ from the commit: how many, and the first
/// [`NAMED_MOST`] of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    pub count: u64,
    pub files: Vec<ChangedPath>,
}

/// How the work in a checkout stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkState {
    /// The branch checked out, also before its first commit; none for a
    /// commit checked out alone.
    pub branch: Option<String>,
    /// The commit checked out; none before the first commit.
    pub head: Option<String>,
    /// The last commit of the branch's upstream as this machine knows it;
    /// none when the branch has no upstream.
    pub upstream: Option<String>,
    /// The repository has a remote.
    #[serde(default)]
    pub remote: bool,
    /// It has a remote-tracking branch: some remote was fetched from.
    #[serde(default = "yes")]
    pub fetched: bool,
    /// Git failed to say how the files or the commits stand.
    #[serde(default)]
    pub unavailable: bool,
    /// How many commits of what is checked out no remote branch has, at
    /// most [`UNPUSHED_MOST`]; none are counted without a remote.
    pub unpushed: u64,
    pub changed: Changed,
}

/// How the work in the checkout at `dir` stands. None when `dir` is not
/// in a repository.
pub fn read(dir: &Path) -> Option<WorkState> {
    let repo = Repository::discover(dir).ok()?;
    if repo.is_bare() {
        return None;
    }
    let head_ref = repo.head().ok();
    let branch = match &head_ref {
        Some(head) => head
            .is_branch()
            .then(|| head.shorthand().ok().map(str::to_string))
            .flatten(),
        None => unborn_branch(&repo),
    };
    let head = head_ref
        .as_ref()
        .and_then(|head| head.peel_to_commit().ok())
        .map(|commit| commit.id().to_string());
    let upstream = branch.as_ref().and_then(|name| {
        let local = repo.find_branch(name, git2::BranchType::Local).ok()?;
        let upstream = local.upstream().ok()?;
        upstream
            .get()
            .peel_to_commit()
            .ok()
            .map(|commit| commit.id().to_string())
    });
    let remote = repo.remotes().is_ok_and(|remotes| !remotes.is_empty());
    let fetched = repo
        .references_glob("refs/remotes/*")
        .is_ok_and(|mut references| references.next().is_some());
    let unpushed = match &head {
        Some(head) if remote && fetched => unpushed(&repo, head),
        _ => Some(0),
    };
    let changed = changed(&repo);
    Some(WorkState {
        branch,
        head,
        upstream,
        remote,
        fetched,
        unavailable: unpushed.is_none() || changed.is_none(),
        unpushed: unpushed.unwrap_or(0),
        changed: changed.unwrap_or_default(),
    })
}

fn yes() -> bool {
    true
}

/// When git's own files of the checkout at `dir` last changed: HEAD and
/// its log, the index, the packed refs and every folder of remote-tracking
/// branches. None when `dir` is not in a repository. Equal answers say no
/// commit, checkout, staging, fetch or push happened between them; edits
/// to files not staged do not show here.
pub fn fingerprint(dir: &Path) -> Option<Vec<Option<SystemTime>>> {
    let repo = Repository::discover(dir).ok()?;
    let git = repo.path().to_path_buf();
    let common = repo.commondir().to_path_buf();
    let mut paths: Vec<PathBuf> = vec![
        git.join("HEAD"),
        git.join("index"),
        git.join("logs/HEAD"),
        common.join("packed-refs"),
    ];
    let mut folders = vec![common.join("refs/remotes")];
    while let Some(folder) = folders.pop() {
        if let Ok(entries) = std::fs::read_dir(&folder) {
            folders.extend(
                entries
                    .flatten()
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                    .map(|entry| entry.path()),
            );
        }
        paths.push(folder);
    }
    let times = paths
        .iter()
        .map(|path| {
            std::fs::metadata(path)
                .and_then(|meta| meta.modified())
                .ok()
        })
        .collect();
    Some(times)
}

/// The branch HEAD names before its first commit.
fn unborn_branch(repo: &Repository) -> Option<String> {
    let head = repo.find_reference("HEAD").ok()?;
    let target = head.symbolic_target().ok().flatten()?;
    target.strip_prefix("refs/heads/").map(str::to_string)
}

/// How many commits reachable from `head` no remote-tracking branch has,
/// as `git rev-list --count <head> --not --remotes` counts them, at most
/// [`UNPUSHED_MOST`]. None when the walk fails.
fn unpushed(repo: &Repository, head: &str) -> Option<u64> {
    let oid = git2::Oid::from_str(head).ok()?;
    let mut walk = repo.revwalk().ok()?;
    walk.push(oid).ok()?;
    if let Ok(references) = repo.references_glob("refs/remotes/*") {
        for reference in references.flatten() {
            if let Ok(commit) = reference.peel_to_commit() {
                let _ = walk.hide(commit.id());
            }
        }
    }
    let mut count = 0u64;
    for step in walk.take(UNPUSHED_MOST as usize) {
        step.ok()?;
        count += 1;
    }
    Some(count)
}

fn changed(repo: &Repository) -> Option<Changed> {
    let mut options = StatusOptions::new();
    options
        .include_untracked(true)
        .recurse_untracked_dirs(false)
        .include_ignored(false)
        .exclude_submodules(true);
    let statuses = repo.statuses(Some(&mut options)).ok()?;
    let mut count = 0u64;
    let mut files = Vec::new();
    for entry in statuses.iter() {
        if entry.status() == Status::CURRENT {
            continue;
        }
        count += 1;
        if files.len() < NAMED_MOST {
            files.push(ChangedPath {
                path: String::from_utf8_lossy(entry.path_bytes()).into_owned(),
                mark: mark(entry.status()),
            });
        }
    }
    Some(Changed { count, files })
}

fn mark(status: Status) -> Mark {
    let staged = Status::INDEX_NEW
        | Status::INDEX_MODIFIED
        | Status::INDEX_DELETED
        | Status::INDEX_RENAMED
        | Status::INDEX_TYPECHANGE;
    // A change in the working tree is the newer one, so it wins over what
    // was staged before it.
    if status.contains(Status::WT_NEW) {
        Mark::Added
    } else if status.contains(Status::WT_DELETED) {
        Mark::Removed
    } else if status.intersects(Status::WT_MODIFIED | Status::WT_RENAMED | Status::WT_TYPECHANGE) {
        Mark::Changed
    } else if status.intersects(staged) {
        Mark::Staged
    } else {
        Mark::Changed
    }
}

#[cfg(test)]
#[path = "work_state_tests.rs"]
mod tests;
