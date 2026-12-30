//! Repository ownership for folder trust. Git configuration, including
//! core.worktree, cannot establish a relationship between two checkouts.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_READS: usize = 64;

#[derive(Clone, PartialEq)]
struct Pending {
    path: PathBuf,
    deadline: Instant,
    alias: bool,
}

#[derive(Default)]
struct Reads {
    pending: Mutex<Vec<Pending>>,
    available: Condvar,
}

static READS: std::sync::LazyLock<Reads> = std::sync::LazyLock::new(Reads::default);

struct Worker<'a> {
    reads: &'a Reads,
    request: Pending,
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        let mut pending = self.reads.pending.lock().unwrap();
        let index = pending.iter().position(|p| *p == self.request).unwrap();
        pending.swap_remove(index);
        self.reads.available.notify_all();
    }
}

impl Reads {
    /// A stuck worker keeps its slot until the filesystem answers. Alias
    /// scans share at most half the slots so direct lookups can proceed.
    fn reserve(&self, path: &Path, deadline: Instant, alias: bool) -> Option<Worker<'_>> {
        let mut pending = self.pending.lock().unwrap();
        loop {
            let now = Instant::now();
            if (alias && now >= deadline)
                || pending
                    .iter()
                    .any(|p| (alias || !p.alias) && p.path == path && now >= p.deadline)
            {
                return None;
            }
            if pending.len() < MAX_READS
                && (!alias || pending.iter().filter(|p| p.alias).count() < MAX_READS / 2)
            {
                let read = Pending {
                    path: path.to_owned(),
                    deadline,
                    alias,
                };
                pending.push(read.clone());
                return Some(Worker {
                    reads: self,
                    request: read,
                });
            }
            if !alias {
                return None;
            }
            pending = self
                .available
                .wait_timeout(pending, deadline - now)
                .unwrap()
                .0;
        }
    }
}

/// Each project name in the config may be on a different drive. Resolve
/// them concurrently with one deadline for the entire list.
pub(crate) fn has_alias<'a>(names: impl Iterator<Item = &'a Path>, targets: &[PathBuf]) -> bool {
    #[cfg(not(test))]
    let wait = Duration::from_millis(500);
    #[cfg(test)]
    let wait = tests::ALIAS_WAIT.get();
    let deadline = Instant::now() + wait;
    let (send, receive) = mpsc::channel();
    for name in names
        .filter(|name| name.is_absolute())
        .take_while(|_| Instant::now() < deadline)
    {
        let Some(worker) = READS.reserve(name, deadline, true) else {
            continue;
        };
        let send = send.clone();
        let _ = std::thread::Builder::new().spawn(move || {
            #[cfg(test)]
            tests::before_lookup(&worker.request.path);
            if let Ok(real) = dunce::canonicalize(&worker.request.path) {
                let _ = send.send(real);
            }
            drop(worker);
        });
    }
    drop(send);
    while let Ok(real) = receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if targets.contains(&real) {
            return true;
        }
    }
    false
}

/// Folder reads can outlive a request. All attempts at the same trust
/// edit share one deadline and one destination. Only the caller grants trust.
pub(crate) struct Lookup {
    deadline: Instant,
    destination: Option<PathBuf>,
}

impl Lookup {
    pub(crate) fn new() -> Self {
        Self {
            deadline: Instant::now() + Duration::from_secs(if cfg!(test) { 60 } else { 5 }),
            destination: None,
        }
    }

    fn no_answer(folder: &Path) -> String {
        format!(
            "{} did not answer in time. Check the drive and try again.",
            folder.display()
        )
    }

    /// The caller can stop waiting at the deadline. The worker keeps its
    /// slot until the filesystem answers and its work is complete.
    pub(crate) fn start(
        &mut self,
        folder: &Path,
        work: impl FnOnce(&Path) + Send + 'static,
    ) -> Result<Instant, String> {
        if Instant::now() >= self.deadline {
            return Err(Self::no_answer(folder));
        }
        #[cfg(test)]
        if tests::EXPIRE_ON_START.take() {
            self.deadline = Instant::now();
        }
        let worker = READS
            .reserve(folder, self.deadline, false)
            .ok_or_else(|| Self::no_answer(folder))?;
        #[cfg(test)]
        let alias_wait = tests::ALIAS_WAIT.get();
        std::thread::Builder::new()
            .spawn(move || {
                #[cfg(test)]
                tests::ALIAS_WAIT.set(alias_wait);
                work(&worker.request.path);
                drop(worker);
            })
            .map_err(|why| format!("Could not check the folder: {why}"))?;
        Ok(self.deadline)
    }

    pub(crate) fn read<T: Send + 'static>(
        &mut self,
        folder: &Path,
        read: impl FnOnce(&Path) -> T + Send + 'static,
    ) -> Result<T, String> {
        let (send, receive) = mpsc::channel();
        let deadline = self.start(folder, move |path| {
            let before = resolved(path);
            let result = read(path);
            let after = resolved(path);
            let _ = send.send((before, result, after));
        })?;
        let (before, result, after) = receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| Self::no_answer(folder))?;
        crate::integrated::check_trust_target(&before, &after)?;
        crate::integrated::check_trust_target(&after, self.destination.get_or_insert(before))?;
        Ok(result)
    }
}

pub(crate) struct Checkout<'a> {
    pub path: &'a Path,
    pub root: PathBuf,
}

/// A linked checkout and its main checkout, including for a folder inside it.
pub(crate) fn linked(folder: &Path) -> Option<Checkout<'_>> {
    checkout(folder).filter(|repo| repo.path != repo.root)
}

pub(crate) fn resolved(folder: &Path) -> PathBuf {
    dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_owned())
}

pub(crate) fn chats(home: &Path, folder: &Path) -> bool {
    let chats = crate::chats::path(home);
    folder == chats || resolved(folder) == resolved(&chats)
}

/// A worktree grant cannot expand to Chord's own folder, its contents
/// or its ancestors. The home stays protected even when Chord's folder
/// is a link to another location.
pub(crate) fn offer<'a>(home: &Path, folder: &'a Path) -> Option<Checkout<'a>> {
    #[cfg(test)]
    tests::before_lookup(folder);
    let mut repo = linked(folder)?;
    repo.root = dunce::canonicalize(repo.root).ok()?;
    let home_path = dunce::canonicalize(home).ok()?;
    let chord = resolved(&crate::home::dir(&home_path));
    if home_path.starts_with(&repo.root)
        || chord.starts_with(&repo.root)
        || repo.root.starts_with(&chord)
        || chats(home, &repo.root)
    {
        return None;
    }
    Some(repo)
}

/// The most of a git metadata file Codex reads.
const GIT_FILE_LIMIT: u64 = 64 * 1024;

/// A git metadata file's text, as Codex reads one: a plain file, not a
/// link, and no larger than its limit.
fn git_file(path: &Path) -> Option<String> {
    let link = std::fs::symlink_metadata(path).ok()?;
    let metadata = std::fs::metadata(path).ok()?;
    if link.file_type().is_symlink() || !metadata.is_file() || metadata.len() > GIT_FILE_LIMIT {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    (bytes.len() as u64 <= GIT_FILE_LIMIT)
        .then(|| String::from_utf8_lossy(&bytes).trim_ascii().to_string())
        .filter(|text| !text.is_empty())
}

/// Where a `.git` file points, from the folder it is in.
fn gitdir(dot_git: &Path) -> Option<PathBuf> {
    let text = git_file(dot_git)?;
    let target = text.strip_prefix("gitdir:")?.trim_ascii();
    if target.is_empty() {
        return None;
    }
    Some(lexical(&dot_git.parent()?.join(target)))
}

/// A path with its `.` and `..` parts worked out by name alone.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(part);
                }
            }
            _ => out.push(part),
        }
    }
    out
}

/// The repository root Codex takes a folder's trust from when the folder
/// has no record of its own, or None, by Codex's own rule:
///
/// - The checkout is the nearest folder, the given one or above, with a
///   `.git`; a `.git` folder with no `HEAD` in it is passed over.
/// - A checkout with a `.git` folder is its own root.
/// - A checkout with a `.git` file is a root only through a linked
///   worktree: its git directory is in a `worktrees` folder of a common
///   directory, records this checkout and that common directory, and the
///   folder holding the common directory has a `.git` that leads to it.
///   That folder is the root. A checkout whose git directory is kept
///   elsewhere, a submodule among them, has none.
pub(crate) fn checkout(folder: &Path) -> Option<Checkout<'_>> {
    let canonical = |path: &Path| dunce::canonicalize(path).ok();
    let mut from = if folder.is_dir() {
        folder
    } else {
        folder.parent()?
    };
    let checkout = loop {
        let found = from.ancestors().find(|at| at.join(".git").exists())?;
        let dot_git = found.join(".git");
        if !dot_git.is_dir() || dot_git.join("HEAD").exists() {
            break found;
        }
        from = found.parent()?;
    };
    let dot_git = checkout.join(".git");
    if dot_git.is_dir() {
        return Some(Checkout {
            path: checkout,
            root: checkout.to_path_buf(),
        });
    }
    let git_dir = gitdir(&dot_git)?;
    if !std::fs::metadata(&git_dir).ok()?.is_dir()
        || std::fs::symlink_metadata(&git_dir)
            .ok()?
            .file_type()
            .is_symlink()
    {
        return None;
    }
    let resolved = canonical(&git_dir)?;
    let worktrees = resolved.parent()?;
    if worktrees.file_name()? != "worktrees" {
        return None;
    }
    let common = worktrees.parent()?;
    let registered = lexical(&resolved.join(git_file(&resolved.join("gitdir"))?));
    if registered.file_name()? != ".git" {
        return None;
    }
    let linked = resolved.join(git_file(&resolved.join("commondir"))?);
    if canonical(registered.parent()?)? != canonical(checkout)?
        || canonical(&linked)?.as_path() != common
    {
        return None;
    }
    let root = git_dir.parent()?.parent()?.parent()?;
    let main = root.join(".git");
    let main_git_dir = if main.is_dir() { main } else { gitdir(&main)? };
    (canonical(&main_git_dir)?.as_path() == common).then(|| Checkout {
        path: checkout,
        root: root.to_path_buf(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{claude_install, codex_install};
    use std::sync::Arc;

    thread_local! {
        pub(crate) static EXPIRE_ON_START: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        pub(super) static ALIAS_WAIT: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::from_secs(30)) };
    }

    type Pause = (PathBuf, mpsc::Sender<()>, mpsc::Receiver<()>);
    static PAUSES: Mutex<Vec<Pause>> = Mutex::new(Vec::new());

    pub(crate) fn before_lookup(folder: &Path) {
        let pause = {
            let mut pauses = PAUSES.lock().unwrap();
            pauses
                .iter()
                .position(|p| p.0 == folder)
                .map(|i| pauses.swap_remove(i))
        };
        if let Some((_, entered, resume)) = pause {
            entered.send(()).unwrap();
            resume.recv_timeout(Duration::from_secs(60)).unwrap();
        }
    }

    pub(crate) fn pause(path: &Path) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (entered, waiting) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        PAUSES
            .lock()
            .unwrap()
            .push((path.to_owned(), entered, resume));
        (waiting, release)
    }

    pub(crate) fn wait_for_exit(path: &Path) {
        let (pending, _) = READS
            .available
            .wait_timeout_while(
                READS.pending.lock().unwrap(),
                Duration::from_secs(30),
                |pending| pending.iter().any(|p| p.path == path),
            )
            .unwrap();
        let still_waiting = pending.iter().any(|p| p.path == path);
        drop(pending);
        assert!(!still_waiting);
    }

    #[test]
    fn a_late_lookup_cannot_grant_trust_or_start_another_worker_while_stuck() {
        let (home, project) = crate::hook::tests::fixture("trust-late");
        let folder = resolved(&project);
        let config = home.join("config.toml");
        let (waiting, release) = pause(&folder);
        let grant = || codex_install::record_trust(&config, &folder, Some((&home, &folder)));
        EXPIRE_ON_START.set(true);
        assert!(grant().unwrap_err().contains("did not answer in time"));
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(grant().unwrap_err().contains("did not answer in time"));
        release.send(()).unwrap();
        wait_for_exit(&folder);
        assert!(!config.exists());
        grant().unwrap();
        assert!(codex_install::codex_trusts(&config, &folder));
    }

    #[test]
    fn trust_reads_reserve_capacity_for_direct_lookups_and_stop_at_64() {
        let reads = Reads::default();
        let path = Path::new("project");
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut slots: Vec<_> = (0..32)
            .map(|_| reads.reserve(path, deadline, true).unwrap())
            .collect();
        slots.extend((0..32).map(|_| reads.reserve(path, deadline, false).unwrap()));
        assert!(reads.reserve(path, deadline, false).is_none());
        slots.pop();
        assert!(reads.reserve(path, deadline, false).is_some());
    }

    #[test]
    fn a_codex_record_added_before_the_locked_read_invalidates_the_preview() {
        let (home, project) = crate::hook::tests::fixture("trust-preview");
        let root = resolved(&project);
        let tree = home.join("tree");
        crate::hook::tests::repository(&root)
            .worktree("tree", &tree, None)
            .unwrap();
        let tree = resolved(&tree);
        let config = home.join("config.toml");
        let changed = format!(
            "[projects.'{}']\ntrust_level = 'untrusted'\n",
            root.display()
        );
        // A retry for a busy lock must not refresh the preview after this write.
        crate::hook::tests::WRITE_BEFORE_LOCKED_READ.set(Some(changed.clone()));
        assert!(
            codex_install::record_trust(&config, &tree, Some((&home, &root)))
                .unwrap_err()
                .contains("folder to trust changed")
        );
        assert_eq!(std::fs::read_to_string(config).unwrap(), changed);
    }

    #[test]
    fn a_dead_codex_project_does_not_block_worktree_trust_or_copying_it() {
        let (home, project) = crate::hook::tests::fixture("trust-dead-alias");
        let root = resolved(&project);
        let tree = home.join("tree");
        crate::hook::tests::repository(&root)
            .worktree("tree", &tree, None)
            .unwrap();
        let tree = resolved(&tree);
        let dead = home.join("offline");
        let (waiting, release) = pause(&dead);
        let config = home.join(".codex/config.toml");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(
            &config,
            format!(
                "[projects.'{}']\ntrust_level = 'untrusted'\n",
                dead.display()
            ),
        )
        .unwrap();
        let core = crate::api::Core::in_home(
            Arc::new(crate::events::testing::Recorder::default()),
            home.to_path_buf(),
        );
        let usual = ALIAS_WAIT.replace(Duration::from_millis(500));
        let status = core.integrated_trust_status("codex", &tree, None).unwrap();
        ALIAS_WAIT.set(usual);
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(status["target"], serde_json::json!(root));
        let mut direct = Lookup::new();
        assert!(READS.reserve(&dead, direct.deadline, true).is_none());
        direct.read(&dead, |_| ()).unwrap();
        core.integrated_trust("codex", &tree, None, Some(&root))
            .unwrap();
        core.integrated_trust("claude-code", &tree, None, Some(&root))
            .unwrap();
        let made = core.worktree_add(&root, "another", &[]).unwrap();
        let text = std::fs::read_to_string(&config).unwrap();
        let document = text.parse::<toml_edit::DocumentMut>().unwrap();
        assert_eq!(
            document["projects"][&made]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(
            document["projects"][dead.to_str().unwrap()]["trust_level"].as_str(),
            Some("untrusted")
        );
        release.send(()).unwrap();
        wait_for_exit(&dead);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_changed_during_the_read_invalidates_the_answer() {
        let (home, project) = crate::hook::tests::fixture("trust-during");
        let link = home.join("link");
        std::os::unix::fs::symlink(&project, &link).unwrap();
        let target = home.to_path_buf();
        let result = Lookup::new().read(&link, move |path| {
            std::fs::remove_file(path).unwrap();
            std::os::unix::fs::symlink(target, path).unwrap();
        });
        assert!(result.unwrap_err().contains("folder to trust changed"));
    }

    #[test]
    fn an_expired_lookup_cannot_start_a_retry() {
        let home = crate::scratch::Scratch::new("trust-deadline");
        let mut lookup = Lookup {
            deadline: Instant::now(),
            destination: None,
        };
        let (ran, check) = mpsc::channel();
        let why = lookup
            .read(&home, move |_| ran.send(()).unwrap())
            .unwrap_err();
        assert_eq!(
            check.recv_timeout(Duration::from_secs(30)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        assert!(why.contains("did not answer in time"), "{why}");
        assert!(why.contains(home.to_str().unwrap()), "{why}");
    }

    #[test]
    fn a_stalled_lookup_allows_another_folder_to_be_trusted() {
        for claude in [true, false] {
            let (home, project) = crate::hook::tests::fixture("trust-lookup");
            let slow = resolved(&project);
            let fast = home.join("fast");
            std::fs::create_dir(&fast).unwrap();
            let fast = resolved(&fast);
            let state = home.join("settings");
            let trust = |folder: &Path| {
                if claude {
                    claude_install::confirm_trust(&home, &state, folder, folder)
                } else {
                    codex_install::record_trust(&state, folder, Some((&home, folder)))
                }
            };
            let trusted = |folder: &Path| {
                if claude {
                    claude_install::claude_trusts(&state, folder)
                } else {
                    codex_install::codex_trusts(&state, folder)
                }
            };
            let (waiting, release) = pause(&slow);
            let (done, completion) = mpsc::channel();
            std::thread::scope(|scope| {
                let first = scope.spawn(|| trust(&slow));
                waiting.recv_timeout(Duration::from_secs(30)).unwrap();
                scope.spawn(|| done.send(trust(&fast)).unwrap());
                let result = completion.recv_timeout(Duration::from_secs(30));
                release.send(()).unwrap();
                first.join().unwrap().unwrap();
                result
                    .expect("the other trust waited for the stalled lookup")
                    .unwrap();
            });
            assert!(trusted(&fast));
            assert!(trusted(&slow));
        }
    }
}
