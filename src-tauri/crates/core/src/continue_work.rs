//! Laying a session's work from another machine into a checkout here: the
//! work snapshot's bundle checked, its objects taken in, and the branch,
//! the staged state and the working tree laid into this checkout or into
//! a new worktree, with an undo for each step.
//!
//! A bundle is taken only when it holds what a snapshot holds and nothing
//! else: the working tree commit and the staged commit, each on top of the
//! branch tip when there is one, and the tip itself. Its trees may hold no
//! `.git` entry under the spellings case folding, trailing dots and spaces,
//! and short names make of it; NTFS stream names are left to git's own
//! `core.protectNTFS`, which refuses them when the tree is read. Its objects
//! are taken in with `git bundle unbundle`, which writes objects and no
//! ref.
//!
//! Every git run here runs no hooks (the hooks folder is an empty one of
//! its own, and fsmonitor is off) and never asks at a terminal.
//!
//! Laying never loses work here. A checkout with changes of its own is
//! kept first on a local branch, `chord/kept/<branch>-<machine>-<time>`:
//! its working tree as a commit on top of its staged state as a commit on
//! top of `HEAD`. A branch of the session's name is moved only forward and
//! only when no other checkout has it out; otherwise the work lands on a
//! new branch named for the machine it came from. The files are laid by a
//! two-way `read-tree` from what the checkout holds to the snapshot's
//! working tree, into an index of its own, which refuses to overwrite a
//! file it does not know; the index of the staged state is moved into
//! place last. Undoing lays the checkout back to what it held, puts back
//! its index, `HEAD` and branches, and drops the kept branch once the
//! checkout holds its changes again. A new worktree is removed on undo.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::{Deserialize, Serialize};

use crate::work_snapshot::{REF_HEAD, REF_STAGED, REF_WORKTREE};

/// Why work could not be laid, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkError {
    /// The bundle is not a snapshot of work, or its trees hold what no
    /// checkout may.
    Refused(String),
    /// The bundle needs commits this repository does not have.
    Lacks,
    /// Git failed; the text says what.
    Git(String),
    Io(String),
}

impl std::fmt::Display for WorkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkError::Refused(text) | WorkError::Git(text) | WorkError::Io(text) => {
                f.write_str(text)
            }
            WorkError::Lacks => f.write_str("This checkout lacks commits the work is built on"),
        }
    }
}

/// The commits a snapshot holds, taken in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// The branch tip, none on a branch with no commit.
    pub head: Option<String>,
    /// The commit of the staged state.
    pub staged: String,
    /// The commit of the working tree.
    pub worktree: String,
}

/// Where the work goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Destination {
    /// The project's own checkout here.
    Checkout,
    /// A new worktree of the project, named for the branch.
    Worktree,
}

/// What becomes of the session's branch here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "how")]
pub enum Reuse {
    /// No branch of that name is here; it is made.
    Create,
    /// The branch here is at the same commit.
    Same,
    /// The branch here is behind; it is moved forward.
    Forward { from: String },
    /// The branch here has commits the work lacks, or another checkout
    /// has it out; the work lands on a new branch beside it.
    Beside { wanted: String },
    /// The session was on no branch; the checkout is left on none.
    Detached,
}

/// Where and onto what branch the work would go, as read now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub into: Destination,
    /// The checkout's folder, or the new worktree's.
    pub dir: PathBuf,
    /// The branch the work lands on.
    pub branch: Option<String>,
    pub reuse: Reuse,
    /// The checkout has changes of its own, which are kept on a branch
    /// before anything is laid.
    pub changes_here: bool,
    /// What git is in the middle of in the checkout (a rebase, a merge,
    /// a cherry-pick, a revert or a bisect), which nothing is laid over.
    pub under_way: Option<String>,
}

/// The repository's folder for `dir`, with no hooks and no prompts.
pub(crate) struct Git {
    hooks: PathBuf,
}

impl Git {
    pub(crate) fn new() -> Result<Self, WorkError> {
        let hooks = std::env::temp_dir().join(format!("chord-nohooks-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&hooks).map_err(|e| WorkError::Io(format!("{e}")))?;
        Ok(Git { hooks })
    }

    pub(crate) fn command(&self, dir: &Path) -> Command {
        let mut command = crate::git::command(dir);
        command
            .arg("-c")
            .arg(format!("core.hooksPath={}", self.hooks.to_string_lossy()))
            .args(["-c", "core.fsmonitor=false"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(std::process::Stdio::null());
        command
    }

    pub(crate) fn output(&self, mut command: Command) -> Result<Output, WorkError> {
        command.output().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => WorkError::Git("git is not installed".into()),
            _ => WorkError::Git(format!("could not run git: {e}")),
        })
    }

    /// Runs git in `dir` with `index` as its index, when given, and
    /// answers its output trimmed.
    fn run_with(
        &self,
        dir: &Path,
        index: Option<&Path>,
        args: &[&str],
    ) -> Result<String, WorkError> {
        let mut command = self.command(dir);
        command.args(args);
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        let output = self.output(command)?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(WorkError::Git(
                stderr
                    .lines()
                    .map(str::trim)
                    .rfind(|line| !line.is_empty())
                    .unwrap_or("git failed")
                    .to_string(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    pub(crate) fn run(&self, dir: &Path, args: &[&str]) -> Result<String, WorkError> {
        self.run_with(dir, None, args)
    }

    pub(crate) fn ok(&self, dir: &Path, args: &[&str]) -> bool {
        self.run(dir, args).is_ok()
    }
}

impl Drop for Git {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.hooks);
    }
}

fn is_oid(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64)
        && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The commit `name` names in the repository at `dir`, if it has it.
fn commit_of(git: &Git, dir: &Path, name: &str) -> Option<String> {
    git.run(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &format!("{name}^{{commit}}"),
        ],
    )
    .ok()
    .filter(|oid| is_oid(oid))
}

/// Whether the repository at `dir` has the commit `oid`.
pub fn has_commit(dir: &Path, oid: &str) -> bool {
    is_oid(oid) && Git::new().is_ok_and(|git| commit_of(&git, dir, oid).as_deref() == Some(oid))
}

/// The heads a snapshot bundle names, checked for a snapshot's shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heads {
    pub head: Option<String>,
    pub staged: String,
    pub worktree: String,
}

/// Reads the heads of the bundle at `bundle`, refusing one that names
/// anything but a snapshot's refs.
pub fn bundle_heads(dir: &Path, bundle: &Path) -> Result<Heads, WorkError> {
    let git = Git::new()?;
    let bundle = bundle.to_string_lossy();
    let listed = git
        .run(dir, &["bundle", "list-heads", &bundle])
        .map_err(|_| {
            WorkError::Refused("The work in the account is not a bundle git reads".into())
        })?;
    let (mut head, mut staged, mut worktree) = (None, None, None);
    for line in listed.lines() {
        let (oid, name) = line
            .split_once(' ')
            .ok_or_else(|| WorkError::Refused("The work's bundle lists a head it cannot".into()))?;
        if !is_oid(oid) {
            return Err(WorkError::Refused(
                "The work's bundle names no commit".into(),
            ));
        }
        let slot = match name {
            REF_HEAD => &mut head,
            REF_STAGED => &mut staged,
            REF_WORKTREE => &mut worktree,
            _ => {
                return Err(WorkError::Refused(
                    "The work's bundle holds more than a snapshot".into(),
                ))
            }
        };
        if slot.replace(oid.to_string()).is_some() {
            return Err(WorkError::Refused(
                "The work's bundle names a head twice".into(),
            ));
        }
    }
    match (staged, worktree) {
        (Some(staged), Some(worktree)) => Ok(Heads {
            head,
            staged,
            worktree,
        }),
        _ => Err(WorkError::Refused(
            "The work's bundle lacks the working tree".into(),
        )),
    }
}

/// The most bytes of a bundle's header read for what it is built on.
const BUNDLE_HEADER_MOST: usize = 1024 * 1024;

/// The commits a bundle is built on, from its header.
fn prerequisites(bundle: &Path) -> Result<Vec<String>, WorkError> {
    use std::io::Read as _;
    let refused = || WorkError::Refused("The work in the account is not a bundle git reads".into());
    let file = std::fs::File::open(bundle).map_err(|e| WorkError::Io(format!("{e}")))?;
    let mut header = Vec::new();
    file.take(BUNDLE_HEADER_MOST as u64)
        .read_to_end(&mut header)
        .map_err(|e| WorkError::Io(format!("{e}")))?;
    let end = header
        .windows(2)
        .position(|pair| pair == b"\n\n")
        .ok_or_else(refused)?;
    let text = std::str::from_utf8(&header[..end]).map_err(|_| refused())?;
    let mut lines = text.lines();
    match lines.next() {
        Some("# v2 git bundle") | Some("# v3 git bundle") => {}
        _ => return Err(refused()),
    }
    let mut found = Vec::new();
    for line in lines {
        if let Some(rest) = line.strip_prefix('-') {
            let oid = rest.split(' ').next().unwrap_or("");
            if !is_oid(oid) {
                return Err(refused());
            }
            found.push(oid.to_string());
        }
    }
    Ok(found)
}

/// Whether this repository has every commit the bundle is built on.
pub fn bundle_fits(dir: &Path, bundle: &Path) -> Result<bool, WorkError> {
    let git = Git::new()?;
    for oid in prerequisites(bundle)? {
        if !git.ok(dir, &["cat-file", "-e", &format!("{oid}^{{commit}}")]) {
            return Ok(false);
        }
    }
    if !git.ok(
        dir,
        &["bundle", "verify", "--quiet", &bundle.to_string_lossy()],
    ) {
        return Err(WorkError::Refused(
            "The work in the account is not a bundle git reads".into(),
        ));
    }
    Ok(true)
}

/// The remote a repository pushes to: the one `remote.pushDefault`
/// names, else `origin`, else its only remote.
pub fn remote_name(dir: &Path) -> Option<String> {
    let repo = git2::Repository::open(dir).ok()?;
    let named = repo
        .config()
        .ok()
        .and_then(|config| config.get_string("remote.pushDefault").ok());
    if let Some(name) = named.or_else(|| Some("origin".into())) {
        if repo.find_remote(&name).is_ok() {
            return Some(name);
        }
    }
    let remotes = repo.remotes().ok()?;
    match remotes.len() {
        1 => remotes
            .iter()
            .flatten()
            .flatten()
            .next()
            .map(str::to_string),
        _ => None,
    }
}

/// Stops a git: asked to end first, so that it takes its ref locks away,
/// and killed when it has not ended after a short wait.
fn end(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        if let Ok(pid) = libc::pid_t::try_from(child.id()) {
            // SAFETY: kill with a pid of a child not yet waited on, which
            // is still this process's to signal.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
            let asked = std::time::Instant::now();
            while asked.elapsed() < std::time::Duration::from_secs(2) {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// How long a fetch may take before it is stopped.
const FETCH_LIMIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Fetches from `remote`, with no hooks and no prompt at a terminal; a
/// key or credential helper may still ask. The fetch is stopped once
/// `cancelled` answers true, or after [`FETCH_LIMIT`].
pub fn fetch(dir: &Path, remote: &str, cancelled: &dyn Fn() -> bool) -> Result<(), WorkError> {
    if remote.is_empty() || remote.starts_with('-') {
        return Err(WorkError::Git("No remote to fetch from".into()));
    }
    let git = Git::new()?;
    let mut command = git.command(dir);
    command
        .args(["fetch", "--quiet", "--no-tags", "--end-of-options", remote])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => WorkError::Git("git is not installed".into()),
        _ => WorkError::Git(format!("could not run git: {e}")),
    })?;
    // Read on a thread of its own, so a full pipe never holds git up.
    let stderr = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut pipe, &mut text);
            text
        })
    });
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| WorkError::Git(format!("could not wait on git: {e}")))?
        {
            break status;
        }
        let stop = if cancelled() {
            Some("Cancelled")
        } else if started.elapsed() > FETCH_LIMIT {
            Some("The fetch took too long")
        } else {
            None
        };
        if let Some(why) = stop {
            end(&mut child);
            return Err(WorkError::Git(why.into()));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    if status.success() {
        return Ok(());
    }
    let text = stderr
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    Err(WorkError::Git(
        text.lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .unwrap_or("git fetch failed")
            .to_string(),
    ))
}

/// Takes the bundle's objects into the repository at `dir`, writing no
/// ref, then checks the commits have a snapshot's shape and the trees
/// hold nothing a checkout may not.
pub fn take_in(dir: &Path, bundle: &Path, heads: &Heads) -> Result<Work, WorkError> {
    let git = Git::new()?;
    if !bundle_fits(dir, bundle)? {
        return Err(WorkError::Lacks);
    }
    git.run(dir, &["bundle", "unbundle", &bundle.to_string_lossy()])?;
    let mut work = Work {
        head: heads.head.clone(),
        staged: heads.staged.clone(),
        worktree: heads.worktree.clone(),
    };
    work.head = check_work(&git, dir, &work)?;
    Ok(work)
}

/// The work of a checkout with nothing uncommitted: its branch tip, which
/// this repository must have.
pub fn work_at(dir: &Path, head: &str) -> Result<Work, WorkError> {
    if !has_commit(dir, head) {
        return Err(WorkError::Lacks);
    }
    let work = Work {
        head: Some(head.to_string()),
        staged: head.to_string(),
        worktree: head.to_string(),
    };
    let git = Git::new()?;
    check_tree(&git, dir, head)?;
    Ok(work)
}

/// Checks the commits have a snapshot's shape: the working tree and the
/// staged state each a commit on top of the branch tip, or of nothing on
/// a branch with no commit. A bundle leaves out a tip a remote has, so a
/// tip it does not name is read from their parent. Answers the tip.
fn check_work(git: &Git, dir: &Path, work: &Work) -> Result<Option<String>, WorkError> {
    let mut tip: Option<Option<String>> = work.head.clone().map(Some);
    for commit in [&work.staged, &work.worktree] {
        if commit_of(git, dir, commit).as_deref() != Some(commit.as_str()) {
            return Err(WorkError::Refused(
                "The work's bundle lacks its commits".into(),
            ));
        }
        let parents = git.run(dir, &["rev-list", "--parents", "-n", "1", commit])?;
        let parents: Vec<String> = parents
            .split_whitespace()
            .skip(1)
            .map(str::to_string)
            .collect();
        let parent = match parents.as_slice() {
            [] => None,
            [one] => Some(one.clone()),
            _ => {
                return Err(WorkError::Refused(
                    "The work's commits are not on top of its branch".into(),
                ))
            }
        };
        match &tip {
            None => tip = Some(parent),
            Some(held) if *held == parent => {}
            Some(_) => {
                return Err(WorkError::Refused(
                    "The work's commits are not on top of its branch".into(),
                ))
            }
        }
        check_tree(git, dir, commit)?;
    }
    let tip = tip.flatten();
    if let Some(head) = &tip {
        if commit_of(git, dir, head).as_deref() != Some(head.as_str()) {
            return Err(WorkError::Lacks);
        }
    }
    Ok(tip)
}

/// Refuses a tree with an entry a file system takes for `.git`.
fn check_tree(git: &Git, dir: &Path, commit: &str) -> Result<(), WorkError> {
    let mut command = git.command(dir);
    command.args([
        "ls-tree",
        "-r",
        "-t",
        "-z",
        "--name-only",
        "--full-tree",
        commit,
    ]);
    let output = git.output(command)?;
    if !output.status.success() {
        return Err(WorkError::Git("Could not read the work's files".into()));
    }
    for path in output.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let path = String::from_utf8_lossy(path);
        for part in path.split(['/', '\\']) {
            let folded = part.trim_end_matches([' ', '.']).to_ascii_lowercase();
            if folded == ".git" || folded == "git~1" || part == ".." {
                return Err(WorkError::Refused(format!(
                    "The work holds a file no checkout may: {path}"
                )));
            }
        }
    }
    Ok(())
}

/// A branch name git takes, from a name the session's record carries.
fn branch_name(git: &Git, dir: &Path, name: &str) -> Option<String> {
    if name.is_empty() || name.starts_with('-') || name.len() > 200 {
        return None;
    }
    git.run(dir, &["check-ref-format", "--branch", name])
        .ok()
        .filter(|checked| checked == name)
}

/// The branches checked out in the repository's worktrees, with where.
fn checked_out(git: &Git, dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(listed) = git.run(dir, &["worktree", "list", "--porcelain"]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut paths = Vec::new();
    for line in listed.lines() {
        if let Some(at) = line.strip_prefix("worktree ") {
            paths.push(canonical(Path::new(at)));
        } else if let Some(branch) = line.strip_prefix("branch ") {
            if let Some(path) = paths.last() {
                found.push((path.clone(), branch.to_string()));
            }
        }
    }
    // A worktree in the middle of a rebase or a bisect lists itself as
    // detached, but its branch is still its own: git moves it at the end.
    for path in paths {
        for branch in branch_under_way(&path) {
            found.push((path.clone(), branch));
        }
    }
    found
}

/// The branches a rebase or a bisect in the worktree at `dir` holds, as
/// full ref names. Read from its git folder's files, without running git,
/// since a repository can have hundreds of worktrees.
fn branch_under_way(dir: &Path) -> Vec<String> {
    let Some(git_dir) = git_dir_of(dir) else {
        return Vec::new();
    };
    let mut held = Vec::new();
    for name in [
        "rebase-merge/head-name",
        "rebase-apply/head-name",
        "BISECT_START",
    ] {
        let Ok(text) = std::fs::read_to_string(git_dir.join(name)) else {
            continue;
        };
        let text = text.trim();
        if text.starts_with("refs/heads/") {
            held.push(text.to_string());
        } else if !text.is_empty() && !is_oid(text) {
            held.push(format!("refs/heads/{text}"));
        }
    }
    held
}

/// The git folder of the worktree at `dir`: its `.git` folder, the folder
/// its `.git` file names, or `dir` itself for a bare repository.
fn git_dir_of(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    if dot.is_file() {
        let text = std::fs::read_to_string(&dot).ok()?;
        let named = Path::new(text.lines().next()?.strip_prefix("gitdir:")?.trim());
        return Some(if named.is_absolute() {
            named.to_path_buf()
        } else {
            dir.join(named)
        });
    }
    dir.join("HEAD").is_file().then(|| dir.to_path_buf())
}

fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// A name made plain for a folder or a branch's part: letters, digits,
/// dashes and underscores.
pub fn plain(name: &str) -> String {
    let mut plain = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            plain.push(c.to_ascii_lowercase());
        } else if !plain.ends_with('-') {
            plain.push('-');
        }
    }
    let plain: String = plain.trim_matches('-').chars().take(50).collect();
    plain.trim_matches('-').to_string()
}

fn ref_exists(git: &Git, dir: &Path, name: &str) -> bool {
    git.ok(
        dir,
        &["rev-parse", "--verify", "--quiet", "--end-of-options", name],
    )
}

/// What becomes of the branch `wanted` when the work lands in `dir` at
/// `head`: made, kept, moved forward, or a new branch beside it named for
/// `machine`.
fn branch_for(
    git: &Git,
    repo: &Path,
    dir: &Path,
    wanted: Option<&str>,
    head: Option<&str>,
    machine: &str,
) -> (Option<String>, Reuse) {
    let (Some(wanted), Some(head)) = (wanted.and_then(|w| branch_name(git, repo, w)), head) else {
        return (None, Reuse::Detached);
    };
    let full = format!("refs/heads/{wanted}");
    let dir = canonical(dir);
    let elsewhere = checked_out(git, repo)
        .into_iter()
        .any(|(path, branch)| branch == full && path != dir);
    match commit_of(git, repo, &full) {
        None => return (Some(wanted), Reuse::Create),
        Some(at) if !elsewhere && at == head => return (Some(wanted), Reuse::Same),
        Some(at)
            if !elsewhere
                && git.ok(
                    repo,
                    &["merge-base", "--is-ancestor", "--end-of-options", &at, head],
                ) =>
        {
            return (Some(wanted), Reuse::Forward { from: at })
        }
        Some(_) => {}
    }
    let suffix = match plain(machine) {
        empty if empty.is_empty() => "continued".to_string(),
        named => named,
    };
    let beside = (1..100)
        .map(|n| match n {
            1 => format!("{wanted}-{suffix}"),
            n => format!("{wanted}-{suffix}-{n}"),
        })
        .filter_map(|name| branch_name(git, repo, &name))
        .find(|name| !ref_exists(git, repo, &format!("refs/heads/{name}")));
    match beside {
        Some(name) => (Some(name), Reuse::Beside { wanted }),
        None => (None, Reuse::Detached),
    }
}

/// Whether the checkout at `dir` has changes of its own: staged,
/// unstaged or untracked files git does not ignore, or a merge under way.
pub fn has_changes(dir: &Path) -> Result<bool, WorkError> {
    let git = Git::new()?;
    let listed = git.run(
        dir,
        &[
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ],
    )?;
    Ok(!listed.is_empty())
}

/// What git is in the middle of in the checkout at `dir`, if anything.
pub fn under_way(dir: &Path) -> Result<Option<&'static str>, WorkError> {
    let git = Git::new()?;
    under_way_with(&git, dir)
}

fn under_way_with(git: &Git, dir: &Path) -> Result<Option<&'static str>, WorkError> {
    for (name, what) in [
        ("rebase-merge", "a rebase"),
        ("rebase-apply", "a rebase"),
        ("MERGE_HEAD", "a merge"),
        ("CHERRY_PICK_HEAD", "a cherry-pick"),
        ("REVERT_HEAD", "a revert"),
        ("sequencer", "a cherry-pick or a revert"),
        ("BISECT_LOG", "a bisect"),
    ] {
        if git_path(git, dir, name)?.exists() {
            return Ok(Some(what));
        }
    }
    Ok(None)
}

/// Where the work of a session on `branch` at `head` would go in the
/// project at `project`, as read now.
pub fn plan(
    project: &Path,
    into: Destination,
    branch: Option<&str>,
    head: Option<&str>,
    machine: &str,
) -> Result<Plan, WorkError> {
    let git = Git::new()?;
    let repo = crate::git::workdir(project).map_err(WorkError::Git)?;
    let (dir, changes_here, under_way) = match into {
        Destination::Checkout => (
            canonical(&repo),
            has_changes(&repo)?,
            under_way_with(&git, &repo)?.map(str::to_string),
        ),
        Destination::Worktree => {
            let name = branch
                .map(plain)
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| "continued".into());
            let base = project.join(crate::git::WORKTREES);
            let listed: Vec<PathBuf> = checked_out(&git, &repo)
                .into_iter()
                .map(|(path, _)| path)
                .collect();
            let free = (1..100)
                .map(|n| match n {
                    1 => name.clone(),
                    n => format!("{name}-{n}"),
                })
                .map(|name| base.join(name))
                .find(|path| !path.exists() && !listed.contains(&canonical(path)))
                .ok_or_else(|| {
                    WorkError::Git(format!(
                        "a hundred worktrees are named after {name} already"
                    ))
                })?;
            (free, false, None)
        }
    };
    let (branch, reuse) = branch_for(&git, &repo, &dir, branch, head, machine);
    Ok(Plan {
        into,
        dir,
        branch,
        reuse,
        changes_here,
        under_way,
    })
}

/// What was done laying work, for undoing it. It is written down while
/// a run waits on the user, so that undoing it outlives a restart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Laid {
    pub plan: Plan,
    /// The folder the work is in.
    pub dir: PathBuf,
    /// The branch the checkout's own changes were kept on.
    pub kept: Option<String>,
    repo: PathBuf,
    work: Work,
    /// The tree the checkout held, for laying it back.
    from_tree: Option<String>,
    /// The tree laid over it.
    to_tree: Option<String>,
    kept_commit: Option<String>,
    head_was: Option<HeadWas>,
    #[serde(with = "index_bytes")]
    index_was: Option<Option<Vec<u8>>>,
    index_path: Option<PathBuf>,
    branch_moved: bool,
    files_laid: bool,
    worktree_made: bool,
    /// An undo of it has run, whole or in part.
    undoing: bool,
}

impl Laid {
    /// Whether no undo of it has run, so that the work is as laid.
    pub fn whole(&self) -> bool {
        !self.undoing
    }

    /// Where an undo puts this checkout's HEAD back: the branch it was
    /// on, or the commit it was at. None for a new worktree.
    pub fn was_on(&self) -> Option<String> {
        match self.head_was.as_ref()? {
            HeadWas::Branch(name) => Some(name.strip_prefix("refs/heads/").unwrap_or(name).into()),
            HeadWas::Detached(oid) => Some(oid.chars().take(7).collect()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum HeadWas {
    Branch(String),
    Detached(String),
}

/// The index a checkout held, written as base64 text: `null` when there
/// is nothing to put back, `[null]` when the checkout had no index.
mod index_bytes {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        index: &Option<Option<Vec<u8>>>,
        out: S,
    ) -> Result<S::Ok, S::Error> {
        index
            .as_ref()
            .map(|held| [held.as_ref().map(|bytes| STANDARD.encode(bytes))])
            .serialize(out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<Option<Vec<u8>>>, D::Error> {
        let text = Option::<[Option<String>; 1]>::deserialize(from)?;
        text.map(|[held]| {
            held.map(|text| STANDARD.decode(text).map_err(serde::de::Error::custom))
                .transpose()
        })
        .transpose()
    }
}

/// Names the branch keeping a checkout's own changes, for the branch the
/// checkout is on.
pub type KeptName<'a> = dyn Fn(Option<&str>) -> String + 'a;

/// The name of a branch keeping a checkout's own changes.
pub fn kept_name(branch: Option<&str>, machine: &str, at_ms: u64) -> String {
    format!("{}{}", kept_prefix(branch, machine), stamp(at_ms))
}

/// The start of [`kept_name`], before the time it was kept.
pub fn kept_prefix(branch: Option<&str>, machine: &str) -> String {
    let branch = branch.unwrap_or("detached");
    let machine = match plain(machine) {
        empty if empty.is_empty() => "here".to_string(),
        named => named,
    };
    format!("chord/kept/{branch}-{machine}-")
}

/// `yyyymmdd-hhmm` in UTC.
fn stamp(at_ms: u64) -> String {
    let secs = at_ms / 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Lays `work` as `plan` says, keeping the checkout's own changes on the
/// branch `kept` names first, under the index lock, so nothing changed
/// before the lock is laid over unkept. A failure undoes what this call
/// did and answers why; when the undo could not finish, the error says so.
pub fn lay(
    project: &Path,
    plan: &Plan,
    work: &Work,
    kept: &KeptName<'_>,
) -> Result<Laid, WorkError> {
    lay_unless_taken(project, plan, work, kept, None)
}

/// Lays `work` as [`lay`] does, but keeps nothing when the working tree
/// and staged state read under the lock are still `taken`, the trees
/// another machine already holds: anything else is kept first.
pub fn lay_unless_taken(
    project: &Path,
    plan: &Plan,
    work: &Work,
    kept: &KeptName<'_>,
    taken: Option<(&str, &str)>,
) -> Result<Laid, WorkError> {
    let git = Git::new()?;
    let repo = canonical(&crate::git::workdir(project).map_err(WorkError::Git)?);
    let mut laid = Laid {
        plan: plan.clone(),
        dir: plan.dir.clone(),
        kept: None,
        repo,
        work: work.clone(),
        from_tree: None,
        to_tree: None,
        kept_commit: None,
        head_was: None,
        index_was: None,
        index_path: None,
        branch_moved: false,
        files_laid: false,
        worktree_made: false,
        undoing: false,
    };
    let done = match plan.into {
        Destination::Checkout => lay_checkout(&git, &mut laid, kept, taken),
        Destination::Worktree => lay_worktree(&git, &mut laid),
    };
    match done {
        Ok(()) => Ok(laid),
        Err(error) => match undo_with(&git, &mut laid) {
            Ok(()) => Err(error),
            Err(left) => Err(WorkError::Git(format!("{error}; and undoing it: {left}"))),
        },
    }
}

fn git_path(git: &Git, dir: &Path, name: &str) -> Result<PathBuf, WorkError> {
    let path = PathBuf::from(git.run(dir, &["rev-parse", "--git-path", name])?);
    Ok(if path.is_absolute() {
        path
    } else {
        dir.join(path)
    })
}

/// How many times, and how far apart, taking the index's lock is tried.
const LOCK_TRIES: u32 = 100;
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

/// The lock on a checkout's index, held as git holds it while writing
/// one: the file `index.lock`, made only when it is not there.
struct IndexLock {
    lock: PathBuf,
    index: PathBuf,
    held: bool,
}

impl IndexLock {
    /// Takes the lock, waiting about five seconds for one held a moment, as
    /// an editor's git holds it.
    fn take(index: &Path) -> Result<Self, WorkError> {
        let mut lock = index.as_os_str().to_os_string();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        for _ in 0..LOCK_TRIES {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock)
            {
                Ok(_) => {
                    return Ok(IndexLock {
                        lock,
                        index: index.to_path_buf(),
                        held: true,
                    })
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    std::thread::sleep(LOCK_WAIT);
                }
                Err(e) => return Err(WorkError::Io(format!("Could not lock the index: {e}"))),
            }
        }
        Err(WorkError::Git(
            "Another git is working in this checkout".into(),
        ))
    }

    /// Puts the index at `from` in place, through the lock, and lets the
    /// lock go.
    fn put(mut self, from: &Path) -> Result<(), WorkError> {
        std::fs::rename(from, &self.lock)
            .and_then(|()| std::fs::rename(&self.lock, &self.index))
            .map_err(|e| WorkError::Io(format!("Could not move the index into place: {e}")))?;
        self.held = false;
        Ok(())
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        if self.held {
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}

/// A temporary index beside the real one, removed when dropped.
struct TempIndex(PathBuf);

impl TempIndex {
    fn beside(index: &Path, label: &str) -> Self {
        let mut name = index.as_os_str().to_os_string();
        name.push(format!(".chord-{label}-{}", uuid::Uuid::new_v4().simple()));
        TempIndex(PathBuf::from(name))
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn empty_tree(git: &Git, dir: &Path) -> Result<String, WorkError> {
    let mut command = git.command(dir);
    command.args(["mktree"]).stdin(std::process::Stdio::null());
    let output = git.output(command)?;
    let tree = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() || !is_oid(&tree) {
        return Err(WorkError::Git("Could not make an empty tree".into()));
    }
    Ok(tree)
}

fn tree_of(git: &Git, dir: &Path, commit: &str) -> Result<String, WorkError> {
    git.run(
        dir,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    )
}

fn lay_checkout(
    git: &Git,
    laid: &mut Laid,
    kept: &KeptName,
    taken: Option<(&str, &str)>,
) -> Result<(), WorkError> {
    let dir = laid.dir.clone();
    if let Some(what) = under_way_with(git, &dir)? {
        return Err(WorkError::Refused(format!(
            "This checkout is in the middle of {what}"
        )));
    }
    let index = git_path(git, &dir, "index")?;
    let lock = IndexLock::take(&index)?;
    let index_was = match std::fs::read(&index) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(WorkError::Io(format!("Could not read the index: {e}"))),
    };
    let head = commit_of(git, &dir, "HEAD");
    let head_ref = git.run(&dir, &["symbolic-ref", "-q", "HEAD"]).ok();
    let head_was = match (&head_ref, &head) {
        (Some(name), _) => HeadWas::Branch(name.clone()),
        (None, Some(oid)) => HeadWas::Detached(oid.clone()),
        (None, None) => return Err(WorkError::Git("This checkout has no HEAD".into())),
    };
    let head_tree = match &head {
        Some(head) => tree_of(git, &dir, head)?,
        None => empty_tree(git, &dir)?,
    };
    let copy = TempIndex::beside(&index, "now");
    if let Some(bytes) = &index_was {
        std::fs::write(&copy.0, bytes).map_err(|e| WorkError::Io(format!("{e}")))?;
    }
    let staged_tree = git
        .run_with(&dir, Some(&copy.0), &["write-tree"])
        .map_err(|_| WorkError::Git("This checkout is in the middle of a merge".into()))?;
    git.run_with(&dir, Some(&copy.0), &["add", "-A", "--", "."])?;
    let work_tree = git.run_with(&dir, Some(&copy.0), &["write-tree"])?;
    drop(copy);
    let target_tree = tree_of(git, &dir, &laid.work.worktree)?;
    if let Some(path) = in_the_way(git, &dir, &work_tree, &target_tree)?.first() {
        return Err(WorkError::Refused(format!(
            "A file here that git ignores is where the work has one: {path}"
        )));
    }

    laid.index_was = Some(index_was);
    laid.index_path = Some(index.clone());
    laid.head_was = Some(head_was.clone());
    laid.from_tree = Some(work_tree.clone());
    laid.to_tree = Some(target_tree.clone());

    let held_elsewhere = taken == Some((work_tree.as_str(), staged_tree.as_str()));
    if (work_tree != head_tree || staged_tree != head_tree) && !held_elsewhere {
        let branch = head_ref
            .as_deref()
            .and_then(|name| name.strip_prefix("refs/heads/"));
        let (name, commit) = keep_branch(
            git,
            &dir,
            head.as_deref(),
            &staged_tree,
            &work_tree,
            &kept(branch),
        )?;
        laid.kept = Some(name);
        laid.kept_commit = Some(commit);
    }

    let target_staged = tree_of(git, &dir, &laid.work.staged)?;
    let next = TempIndex::beside(&index, "lay");
    git.run_with(&dir, Some(&next.0), &["read-tree", &work_tree])?;
    let _ = git.run_with(&dir, Some(&next.0), &["update-index", "-q", "--refresh"]);
    git.run_with(
        &dir,
        Some(&next.0),
        &["read-tree", "-m", "-u", &work_tree, &target_tree],
    )?;
    laid.files_laid = true;
    git.run_with(&dir, Some(&next.0), &["read-tree", "-m", &target_staged])?;
    move_branch(git, laid)?;
    match (&laid.plan.branch, &laid.work.head) {
        (Some(branch), _) => {
            git.run(
                &dir,
                &["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")],
            )?;
        }
        (None, Some(head)) => {
            git.run(&dir, &["update-ref", "--no-deref", "HEAD", head])?;
        }
        (None, None) => {
            return Err(WorkError::Refused(
                "The work has no commit to stand on".into(),
            ))
        }
    }
    lock.put(&next.0)
}

/// Makes the branch keeping a checkout's own changes, named `base` or
/// `base` with a number after it when that is taken: its working tree as
/// a commit on top of its staged state as a commit on top of `head`.
/// Touches no file, the index and no other branch. Answers its name and
/// commit.
fn keep_branch(
    git: &Git,
    dir: &Path,
    head: Option<&str>,
    staged_tree: &str,
    work_tree: &str,
    base: &str,
) -> Result<(String, String), WorkError> {
    let mut staged_args = vec!["commit-tree", staged_tree];
    if let Some(head) = head {
        staged_args.extend(["-p", head]);
    }
    staged_args.extend(["-m", "Staged changes Chord kept"]);
    let staged_commit = git.run(dir, &staged_args)?;
    let kept_commit = git.run(
        dir,
        &[
            "commit-tree",
            work_tree,
            "-p",
            &staged_commit,
            "-m",
            "Changes Chord kept",
        ],
    )?;
    let name = free_branch(git, dir, base)?;
    git.run(
        dir,
        &[
            "update-ref",
            &format!("refs/heads/{name}"),
            &kept_commit,
            "",
        ],
    )?;
    Ok((name, kept_commit))
}

/// `base`, or `base` with a number after it, whichever is the first
/// branch name free in the repository of `dir`.
fn free_branch(git: &Git, dir: &Path, base: &str) -> Result<String, WorkError> {
    (1..100)
        .map(|n| match n {
            1 => base.to_string(),
            n => format!("{base}-{n}"),
        })
        .filter_map(|name| branch_name(git, dir, &name))
        .find(|name| !ref_exists(git, dir, &format!("refs/heads/{name}")))
        .ok_or_else(|| WorkError::Git("No name is free to keep this checkout's changes".into()))
}

/// Keeps what the checkout at `dir` holds on a local branch named by
/// `kept` for the branch it is on, without touching a file, the index or
/// any other branch: its changes as two commits on top of `HEAD`, as
/// laying keeps them, or `HEAD` itself when it has none. Answers the
/// branch's name.
pub fn keep(dir: &Path, kept: &dyn Fn(Option<&str>) -> String) -> Result<String, WorkError> {
    let git = Git::new()?;
    let index = git_path(&git, dir, "index")?;
    let head = commit_of(&git, dir, "HEAD");
    let head_ref = git.run(dir, &["symbolic-ref", "-q", "HEAD"]).ok();
    let branch = head_ref
        .as_deref()
        .and_then(|name| name.strip_prefix("refs/heads/"));
    let base = kept(branch);
    let head_tree = match &head {
        Some(head) => tree_of(&git, dir, head)?,
        None => empty_tree(&git, dir)?,
    };
    let copy = TempIndex::beside(&index, "keep");
    match std::fs::read(&index) {
        Ok(bytes) => std::fs::write(&copy.0, bytes).map_err(|e| WorkError::Io(format!("{e}")))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(WorkError::Io(format!("Could not read the index: {e}"))),
    }
    let staged_tree = git
        .run_with(dir, Some(&copy.0), &["write-tree"])
        .map_err(|_| WorkError::Git("This checkout is in the middle of a merge".into()))?;
    git.run_with(dir, Some(&copy.0), &["add", "-A", "--", "."])?;
    let work_tree = git.run_with(dir, Some(&copy.0), &["write-tree"])?;
    drop(copy);
    if work_tree != head_tree || staged_tree != head_tree {
        return keep_branch(&git, dir, head.as_deref(), &staged_tree, &work_tree, &base)
            .map(|(name, _)| name);
    }
    let head = head.ok_or_else(|| WorkError::Git("This checkout has nothing to keep".into()))?;
    let name = free_branch(&git, dir, &base)?;
    git.run(
        dir,
        &["update-ref", &format!("refs/heads/{name}"), &head, ""],
    )?;
    Ok(name)
}

/// The trees of `work`'s working tree and staged state, in the repository
/// of `dir`, which holds its objects.
pub fn trees_of(dir: &Path, work: &Work) -> Result<(String, String), WorkError> {
    let git = Git::new()?;
    Ok((
        tree_of(&git, dir, &work.worktree)?,
        tree_of(&git, dir, &work.staged)?,
    ))
}

/// The commit `HEAD` of the checkout at `dir` is at and its tree, none on
/// a branch with no commit.
pub fn head_and_tree(dir: &Path) -> Result<Option<(String, String)>, WorkError> {
    let git = Git::new()?;
    match commit_of(&git, dir, "HEAD") {
        Some(head) => {
            let tree = tree_of(&git, dir, &head)?;
            Ok(Some((head, tree)))
        }
        None => Ok(None),
    }
}

/// The paths the work adds over what the checkout holds where a file git
/// ignores, or a file in place of a folder, stands now: laying would
/// overwrite them.
fn in_the_way(git: &Git, dir: &Path, from: &str, to: &str) -> Result<Vec<String>, WorkError> {
    let mut command = git.command(dir);
    command.args([
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        "--no-renames",
        "--diff-filter=A",
        from,
        to,
    ]);
    let output = git.output(command)?;
    if !output.status.success() {
        return Err(WorkError::Git(
            "Could not compare the work with this checkout".into(),
        ));
    }
    let mut found = Vec::new();
    for path in output.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let path = String::from_utf8_lossy(path).to_string();
        let parts: Vec<&str> = path.split('/').collect();
        let mut at = dir.to_path_buf();
        for (n, part) in parts.iter().enumerate() {
            at.push(part);
            let Ok(meta) = std::fs::symlink_metadata(&at) else {
                break;
            };
            if n + 1 == parts.len() || !meta.is_dir() {
                found.push(path.clone());
                break;
            }
        }
    }
    Ok(found)
}

/// Makes or moves the branch the work lands on.
fn move_branch(git: &Git, laid: &mut Laid) -> Result<(), WorkError> {
    let (Some(branch), Some(head)) = (&laid.plan.branch, &laid.work.head) else {
        return Ok(());
    };
    let full = format!("refs/heads/{branch}");
    match &laid.plan.reuse {
        Reuse::Create | Reuse::Beside { .. } => {
            git.run(&laid.repo, &["update-ref", &full, head, ""])?;
        }
        Reuse::Forward { from } => {
            git.run(&laid.repo, &["update-ref", &full, head, from])?;
        }
        Reuse::Same => {
            if commit_of(git, &laid.repo, &full).as_deref() != Some(head.as_str()) {
                return Err(WorkError::Git(format!(
                    "The branch {branch} moved meanwhile"
                )));
            }
            return Ok(());
        }
        Reuse::Detached => return Ok(()),
    }
    laid.branch_moved = true;
    Ok(())
}

fn lay_worktree(git: &Git, laid: &mut Laid) -> Result<(), WorkError> {
    let dir = laid.dir.clone();
    if dir.exists() {
        return Err(WorkError::Git(format!(
            "{} is there already",
            dir.to_string_lossy()
        )));
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| WorkError::Io(format!("{e}")))?;
    }
    move_branch(git, laid)?;
    let path = dir.to_string_lossy().to_string();
    match (&laid.plan.branch, &laid.work.head) {
        (Some(branch), _) => {
            git.run(
                &laid.repo,
                &["worktree", "add", "--no-checkout", "--", &path, branch],
            )?;
        }
        (None, Some(head)) => {
            git.run(
                &laid.repo,
                &[
                    "worktree",
                    "add",
                    "--no-checkout",
                    "--detach",
                    "--",
                    &path,
                    head,
                ],
            )?;
        }
        (None, None) => {
            return Err(WorkError::Refused(
                "The work has no commit to stand on".into(),
            ))
        }
    }
    laid.worktree_made = true;
    laid.dir = canonical(&dir);
    let dir = laid.dir.clone();
    let index = git_path(git, &dir, "index")?;
    let next = TempIndex::beside(&index, "lay");
    laid.files_laid = true;
    git.run_with(
        &dir,
        Some(&next.0),
        &["read-tree", "--reset", "-u", &laid.work.worktree],
    )?;
    let staged = tree_of(git, &dir, &laid.work.staged)?;
    git.run_with(&dir, Some(&next.0), &["read-tree", "-m", &staged])?;
    std::fs::rename(&next.0, &index)
        .map_err(|e| WorkError::Io(format!("Could not move the index into place: {e}")))?;
    Ok(())
}

/// Undoes what [`lay`] did. Each step that goes through is cleared from
/// `laid`, so that when undo stops, `laid` holds only what is still to
/// undo and trying again does only that.
pub fn undo(laid: &mut Laid) -> Result<(), WorkError> {
    let git = Git::new()?;
    undo_with(&git, laid)
}

fn undo_with(git: &Git, laid: &mut Laid) -> Result<(), WorkError> {
    laid.undoing = true;
    let mut left = Vec::new();
    if laid.worktree_made {
        let path = laid.dir.to_string_lossy().to_string();
        let removed = git.run(
            &laid.repo,
            &["worktree", "remove", "--force", "--force", "--", &path],
        );
        match removed {
            Ok(_) => laid.worktree_made = false,
            // Removed by hand since: only git's record of it is left.
            Err(_) if !laid.dir.exists() => {
                let _ = git.run(&laid.repo, &["worktree", "prune"]);
                laid.worktree_made = false;
            }
            Err(error) => left.push(format!("the worktree at {path} ({error})")),
        }
    } else if laid.plan.into == Destination::Checkout {
        let dir = laid.dir.clone();
        let dir = &dir;
        let mut tree_back = true;
        let lock = (laid.files_laid || laid.index_was.is_some())
            .then_some(laid.index_path.as_deref())
            .flatten()
            .map(IndexLock::take);
        if laid.files_laid {
            if let (Some(from), Some(to), Some(index)) =
                (&laid.from_tree, &laid.to_tree, &laid.index_path)
            {
                // The mirror of laying: only files git laid are touched, and
                // one changed since is refused rather than overwritten.
                tree_back = (|| {
                    if let Some(Err(error)) = &lock {
                        return Err(error.clone());
                    }
                    let back = TempIndex::beside(index, "undo");
                    git.run_with(dir, Some(&back.0), &["read-tree", to])?;
                    let _ = git.run_with(dir, Some(&back.0), &["update-index", "-q", "--refresh"]);
                    git.run_with(dir, Some(&back.0), &["read-tree", "-m", "-u", to, from])?;
                    Ok::<(), WorkError>(())
                })()
                .map_err(|error| {
                    left.push(format!("the files ({error})"));
                })
                .is_ok();
            }
            laid.files_laid = !tree_back;
        }
        if !tree_back {
            // With the files where the work put them, the index, HEAD and
            // the session's branch stay as laid too, so that the checkout
            // is still the session's, and undo can be tried again or
            // finished by hand.
            let on = match (&laid.plan.branch, &laid.work.head) {
                (Some(branch), _) => format!("on the branch {branch}"),
                (None, Some(head)) => format!("at {head}"),
                (None, None) => "where it was laid".into(),
            };
            let kept = laid
                .kept
                .as_deref()
                .map(|name| format!("; this checkout's own changes are on {name}"))
                .unwrap_or_default();
            let was = match &laid.head_was {
                Some(HeadWas::Branch(name)) => format!(
                    "; this checkout was on the branch {}",
                    name.strip_prefix("refs/heads/").unwrap_or(name)
                ),
                Some(HeadWas::Detached(oid)) => format!("; this checkout was at {oid}"),
                None => String::new(),
            };
            return Err(WorkError::Git(format!(
                "Could not put back {}. The work is left laid, {on}{kept}{was}",
                left.join(", ")
            )));
        }
        if let (Some(Some(bytes)), Some(index)) = (&laid.index_was, &laid.index_path) {
            let back = TempIndex::beside(index, "was");
            let put = match lock {
                Some(Ok(lock)) => std::fs::write(&back.0, bytes)
                    .map_err(|e| WorkError::Io(format!("{e}")))
                    .and_then(|()| lock.put(&back.0)),
                Some(Err(error)) => Err(error),
                None => Ok(()),
            };
            if put.is_err() {
                left.push("the index".into());
            } else {
                laid.index_was = None;
            }
        } else {
            laid.index_was = None;
        }
        let head_back = match &laid.head_was {
            Some(HeadWas::Branch(name)) => git.run(dir, &["symbolic-ref", "HEAD", name]).is_ok(),
            Some(HeadWas::Detached(oid)) => git
                .run(dir, &["update-ref", "--no-deref", "HEAD", oid])
                .is_ok(),
            None => true,
        };
        if head_back {
            laid.head_was = None;
        } else {
            left.push("HEAD".into());
        }
        if let (Some(name), Some(commit)) = (&laid.kept, &laid.kept_commit) {
            // The checkout's own changes are back in it; a kept branch the
            // user has moved since is theirs and stays.
            let _ = git.run(
                dir,
                &["update-ref", "-d", &format!("refs/heads/{name}"), commit],
            );
            laid.kept_commit = None;
        }
    }
    if laid.branch_moved {
        if let (Some(branch), Some(head)) = (&laid.plan.branch, &laid.work.head) {
            let full = format!("refs/heads/{branch}");
            // A session branch gone, or no longer at the head laid, has
            // been changed by the user since, and is theirs.
            let back = match commit_of(git, &laid.repo, &full) {
                Some(at) if &at == head => match &laid.plan.reuse {
                    Reuse::Forward { from } => {
                        git.run(&laid.repo, &["update-ref", &full, from, head])
                    }
                    _ => git.run(&laid.repo, &["update-ref", "-d", &full, head]),
                }
                .is_ok(),
                _ => true,
            };
            if back {
                laid.branch_moved = false;
            } else {
                left.push(format!("the branch {branch}"));
            }
        } else {
            laid.branch_moved = false;
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        let kept = laid
            .kept
            .as_deref()
            .filter(|_| laid.kept_commit.is_some())
            .map(|name| format!("; this checkout's own changes are on {name}"))
            .unwrap_or_default();
        Err(WorkError::Git(format!(
            "Could not put back {}{kept}",
            left.join(", ")
        )))
    }
}

/// Reads what is in the folder `laid` names now against what its
/// receipt says is left to undo, before an undo acts on a receipt that may
/// be old: one read back after a restart, or one whose undo was stopped
/// before what it did was written down. A step found already undone is
/// struck off. Answers why the undo must not go on when the checkout,
/// worktree, HEAD or index holds something that is neither as laid nor as
/// it was, since undoing over it would take the user's later work.
pub fn reconcile(laid: &mut Laid) -> Result<(), WorkError> {
    let git = Git::new()?;
    reconcile_with(&git, laid)
}

/// HEAD of the checkout at `dir`: the branch it is on, or the commit.
fn head_now(git: &Git, dir: &Path) -> Option<HeadWas> {
    match git.run(dir, &["symbolic-ref", "-q", "HEAD"]) {
        Ok(name) => Some(HeadWas::Branch(name)),
        Err(_) => commit_of(git, dir, "HEAD").map(HeadWas::Detached),
    }
}

/// The tree of the index at `index`, read from a copy so the index itself
/// is not touched; with `all`, of the working tree as `git add -A` takes
/// it.
fn tree_now(git: &Git, dir: &Path, index: &Path, all: bool) -> Result<String, WorkError> {
    let copy = TempIndex::beside(index, "read");
    match std::fs::read(index) {
        Ok(bytes) => std::fs::write(&copy.0, bytes).map_err(|e| WorkError::Io(format!("{e}")))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(WorkError::Io(format!("Could not read the index: {e}"))),
    }
    if all {
        git.run_with(dir, Some(&copy.0), &["add", "-A", "--", "."])?;
    }
    git.run_with(dir, Some(&copy.0), &["write-tree"])
}

/// The tree an index written as `bytes` holds.
fn tree_of_index(git: &Git, dir: &Path, index: &Path, bytes: &[u8]) -> Result<String, WorkError> {
    let copy = TempIndex::beside(index, "was");
    std::fs::write(&copy.0, bytes).map_err(|e| WorkError::Io(format!("{e}")))?;
    git.run_with(dir, Some(&copy.0), &["write-tree"])
}

/// Whether the folder `laid` names is still a worktree of its repository,
/// at its own top.
fn same_worktree(git: &Git, laid: &Laid) -> bool {
    let at = |dir: &Path, what: &str| {
        git.run(dir, &["rev-parse", "--path-format=absolute", what])
            .ok()
            .and_then(|path| dunce::canonicalize(path).ok())
    };
    let top = at(&laid.dir, "--show-toplevel");
    let common = at(&laid.dir, "--git-common-dir");
    top.is_some()
        && top == dunce::canonicalize(&laid.dir).ok()
        && common.is_some()
        && common == at(&laid.repo, "--git-common-dir")
}

/// The first file or folder ignored by git in the worktree at `dir` that
/// the tree `files` it was laid from does not hold, if any.
fn ignored_not_laid(git: &Git, dir: &Path, files: &str) -> Result<Option<String>, WorkError> {
    let ignored = git.run(
        dir,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ],
    )?;
    let laid = git.run(dir, &["ls-tree", "-r", "--name-only", "-z", files])?;
    let laid: Vec<&str> = laid.split('\0').filter(|p| !p.is_empty()).collect();
    Ok(ignored
        .split('\0')
        .filter(|p| !p.is_empty())
        .find(|path| match path.strip_suffix('/') {
            // A folder is the run's only when everything under it is.
            Some(_) => true,
            None => !laid.contains(path),
        })
        .map(str::to_string))
}

fn reconcile_with(git: &Git, laid: &mut Laid) -> Result<(), WorkError> {
    let head_laid = match (&laid.plan.branch, &laid.work.head) {
        (Some(branch), _) => Some(HeadWas::Branch(format!("refs/heads/{branch}"))),
        (None, Some(head)) => Some(HeadWas::Detached(head.clone())),
        (None, None) => None,
    };
    let staged = tree_of(git, &laid.repo, &laid.work.staged)?;
    let shown = laid.dir.to_string_lossy().to_string();
    if laid.worktree_made {
        if !laid.dir.exists() {
            return Ok(());
        }
        if !same_worktree(git, laid) {
            return Err(WorkError::Refused(format!(
                "{shown} is no longer the worktree the work was laid in, so undo leaves it. Remove it by hand, or keep it as it is"
            )));
        }
        let index = git_path(git, &laid.dir, "index")?;
        let files = tree_of(git, &laid.repo, &laid.work.worktree)?;
        if let Some(path) = ignored_not_laid(git, &laid.dir, &files)? {
            return Err(WorkError::Refused(format!(
                "The worktree at {shown} holds {path}, which the work did not bring, so undo leaves it. Remove it by hand, or keep it as it is"
            )));
        }
        let as_laid = head_now(git, &laid.dir) == head_laid
            && tree_now(git, &laid.dir, &index, false)? == staged
            && tree_now(git, &laid.dir, &index, true)? == files;
        if !as_laid {
            return Err(WorkError::Refused(format!(
                "The worktree at {shown} has changed since the work was laid there, so undo leaves it. Remove it by hand, or keep it as it is"
            )));
        }
        return Ok(());
    }
    if laid.plan.into != Destination::Checkout {
        return Ok(());
    }
    let changed = |what: &str| {
        WorkError::Refused(format!(
            "{what} in {shown} changed since the work was laid, so undo leaves the checkout as it is. Put it back by hand, or keep it as it is"
        ))
    };
    let head = head_now(git, &laid.dir);
    let Some(index) = laid.index_path.clone() else {
        return Ok(());
    };
    let index_tree = tree_now(git, &laid.dir, &index, false)?;
    let index_back = match &laid.index_was {
        Some(Some(bytes)) => Some(tree_of_index(git, &laid.dir, &index, bytes)?),
        _ => None,
    };
    if laid.files_laid {
        if let (Some(from), Some(to)) = (&laid.from_tree, &laid.to_tree) {
            // Files that were never changed by laying have nothing to put
            // back.
            if from == to || tree_now(git, &laid.dir, &index, true)? == *from {
                laid.files_laid = false;
            }
        }
    }
    if laid.files_laid && (head != head_laid || index_tree != staged) {
        return Err(changed(if head != head_laid {
            "HEAD"
        } else {
            "The index"
        }));
    }
    if laid.index_was.is_some() && index_tree != staged {
        if index_back.as_ref() == Some(&index_tree) {
            laid.index_was = None;
        } else if laid.index_was != Some(None) {
            return Err(changed("The index"));
        }
    }
    if laid.head_was.is_some() && head != head_laid {
        if head == laid.head_was {
            laid.head_was = None;
        } else {
            return Err(changed("HEAD"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "continue_work_tests.rs"]
mod tests;
