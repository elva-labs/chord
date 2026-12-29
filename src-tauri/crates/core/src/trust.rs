//! Repository ownership for folder trust. Git configuration, including
//! core.worktree, cannot establish a relationship between two checkouts.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// Folder reads can outlive a request. Only the caller edits settings.
/// All attempts at the same edit share one deadline and one destination.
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

    pub(crate) fn read<T: Send + 'static>(
        &mut self,
        folder: &Path,
        read: impl FnOnce(&Path) -> T + Send + 'static,
    ) -> Result<T, String> {
        // A retry cannot leave another stuck worker on the same folder.
        static PENDING: Mutex<Vec<(PathBuf, Weak<AtomicBool>)>> = Mutex::new(Vec::new());
        let no_answer = || {
            format!(
                "{} did not answer in time. Check the drive and try again.",
                folder.display()
            )
        };
        let timed_out = Arc::new(AtomicBool::new(false));
        {
            let mut pending = PENDING.lock().unwrap();
            pending.retain(|(_, worker)| worker.strong_count() > 0);
            if Instant::now() >= self.deadline
                || pending.len() >= 64
                || pending.iter().any(|(path, worker)| {
                    path == folder
                        && worker
                            .upgrade()
                            .is_some_and(|flag| flag.load(Ordering::Relaxed))
                })
            {
                return Err(no_answer());
            }
            pending.push((folder.to_owned(), Arc::downgrade(&timed_out)));
        }
        let (send, receive) = mpsc::channel();
        let path = folder.to_owned();
        let worker = timed_out.clone();
        std::thread::Builder::new()
            .spawn(move || {
                let before = resolved(&path);
                let result = read(&path);
                let after = resolved(&path);
                drop(worker);
                let _ = send.send((before, result, after));
            })
            .map_err(|why| format!("Could not check the folder to trust: {why}"))?;
        let (before, result, after) = receive
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| {
                timed_out.store(true, Ordering::Relaxed);
                no_answer()
            })?;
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
mod tests {
    use super::*;

    type Pause = (PathBuf, mpsc::Sender<()>, mpsc::Receiver<()>);
    static PAUSES: Mutex<Vec<Pause>> = Mutex::new(Vec::new());

    pub(super) fn before_lookup(folder: &Path) {
        let pause = {
            let mut pauses = PAUSES.lock().unwrap();
            pauses
                .iter()
                .position(|p| p.0 == folder)
                .map(|i| pauses.swap_remove(i))
        };
        if let Some((_, entered, resume)) = pause {
            entered.send(()).unwrap();
            resume.recv().unwrap();
        }
    }

    #[test]
    fn an_expired_lookup_cannot_start_a_retry() {
        let home = crate::scratch::Scratch::new("trust-deadline");
        let mut lookup = Lookup {
            deadline: Instant::now(),
            destination: None,
        };
        let why = lookup
            .read(&home, |_| panic!("unexpected lookup"))
            .unwrap_err();
        assert!(why.contains("did not answer in time"), "{why}");
        assert!(why.contains(home.to_str().unwrap()), "{why}");
    }

    #[test]
    fn a_stalled_lookup_allows_another_folder_to_be_trusted() {
        use crate::{claude_install, codex_install};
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
            let (entered, waiting) = mpsc::channel();
            let (release, resume) = mpsc::channel();
            let (done, completion) = mpsc::channel();
            PAUSES.lock().unwrap().push((slow.clone(), entered, resume));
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
