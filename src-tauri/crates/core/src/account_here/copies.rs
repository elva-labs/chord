//! The last copy of another machine's session, for reading while its
//! machine cannot be opened.
//!
//! The copy is the conversation the session's record published, fetched
//! and checked as continuing the session here does it. It is laid out by
//! its harness's own `place` in a folder of its own under the system's
//! temporary folder, never in an account's folder on this machine, and its
//! history and images are read from there as any conversation's are.
//! Nothing is claimed and no record is written: the session stays its
//! home's.
//!
//! The folder goes once the window lets go of the copy. It goes as well
//! when the window closes or loads its page again, when this machine signs
//! out and when Chord ends, whatever the window said. One left by a Chord
//! that could not end so is removed as Chord starts and as the next copy
//! is read, which a lock its owner holds tells from one in use.
//!
//! A copy let go of while it is laid out is emptied at once, and a file
//! takes the place of the folder it was laid in, so what lays it out can
//! write no more of it. The rest goes as that ends.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::continuing::folder_here;
use super::conversations::{fetch_carried, Unfetched, Unread};
use super::streams::FetchError;
use super::{AccountHere, Inner};
use crate::account_signin::Cancel;
use crate::carry::{CarryCtx, Error as CarryError, Platform, Target};

/// What the copies' folders are named from.
const PREFIX: &str = "chord-copy-";

/// The file in a copy's folder its owner holds locked.
const LOCK: &str = "lock";

/// The longest letting go of a copy goes on emptying it while what lays it
/// out still writes in it.
const EMPTYING: Duration = Duration::from_millis(500);

/// The newest version of a harness's handle on a conversation that the
/// harnesses here read.
const HANDLE_NEWEST: u32 = 1;

/// The last copy of a session, or why there is none to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "state"
)]
pub enum LastCopy {
    /// Whose history it reads as, the head of the conversation it is, and
    /// when its machine published it, in milliseconds, where that is known.
    Here {
        agent: String,
        project: String,
        cwd: String,
        session: String,
        config_dir: String,
        head: String,
        at: Option<u64>,
    },
    /// `reason` says it in the words of what failed, where something did.
    None { why: NoCopy, reason: Option<String> },
}

/// Why a session has no copy to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoCopy {
    /// Its conversation never reached the account.
    NotSynced,
    /// The account no longer holds it.
    Removed,
    /// What the account holds does not check or is not whole.
    Damaged,
    /// A newer Chord or agent wrote it in a way this one does not read.
    Newer,
    /// What the account holds is not what the session's record names, as
    /// while a newer copy is on its way.
    Changing,
    /// Its agent is not one whose conversations are read here, or cannot
    /// be run here to read it, or cannot go on with it on this machine.
    Agent,
    /// The account could not be asked.
    Unreached,
    /// Reading was let go of before it ended.
    Cancelled,
    /// It could not be laid out on this machine.
    Failed,
}

/// A copy's folder, removed with what is in it once dropped.
struct CopyFolder {
    at: PathBuf,
    /// The folder in it that holds all of the copy.
    files: PathBuf,
    /// Held locked for as long as the folder is in use.
    lock: Option<File>,
}

impl CopyFolder {
    fn new(temp: &Path) -> std::io::Result<Self> {
        sweep(temp);
        let at = temp.join(format!("{PREFIX}{}", uuid::Uuid::new_v4()));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&at)?;
        let mut folder = CopyFolder {
            files: at.join("files"),
            at,
            lock: None,
        };
        // It takes its name once it is locked, so a lock by its name that
        // is free is one whose owner is gone.
        let made = folder.at.join("lock.new");
        let lock = File::create(&made)?;
        lock.lock()?;
        folder.lock = Some(lock);
        std::fs::rename(&made, folder.at.join(LOCK))?;
        // Agents name a folder by its resolved path.
        folder.at = dunce::canonicalize(&folder.at)?;
        folder.files = folder.at.join("files");
        Ok(folder)
    }

    /// Removes the copy and keeps more of it from being written, by what
    /// may still lay it out: a file stands where its folder was, so none
    /// is made there again.
    fn empty(&self) {
        let gone = self.at.join("gone");
        let until = Instant::now() + EMPTYING;
        let bar = || File::create_new(&self.files).is_ok() || self.files.is_file();
        loop {
            // Moved away first, nothing new finds it by its path, and the
            // file takes that path at once. Windows moves no folder with a
            // file open in it.
            let barred = bar()
                || match std::fs::rename(&self.files, &gone) {
                    Ok(()) => bar(),
                    Err(_) => std::fs::remove_dir_all(&self.files).is_ok() && bar(),
                };
            let left = std::fs::remove_dir_all(&gone)
                .is_err_and(|error| error.kind() != std::io::ErrorKind::NotFound);
            if (barred && !left) || Instant::now() > until {
                return;
            }
            std::thread::yield_now();
        }
    }
}

impl Drop for CopyFolder {
    fn drop(&mut self) {
        // Windows removes no file that is open.
        self.lock = None;
        let _ = std::fs::remove_dir_all(&self.at);
    }
}

/// Removes the copies in `temp` that no Chord holds any more. One with no
/// lock is being made, or is no copy's.
pub(super) fn sweep(temp: &Path) {
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        if !is_copy(&entry) {
            continue;
        }
        let Ok(lock) = File::options().write(true).open(entry.path().join(LOCK)) else {
            continue;
        };
        if lock.try_lock().is_ok() {
            // Windows removes no file that is open.
            drop(lock);
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether `entry` is a folder [`CopyFolder::new`] made for this user: a
/// folder of its exact name, no link, and the user's own.
fn is_copy(entry: &std::fs::DirEntry) -> bool {
    let name = entry.file_name();
    let named = name
        .to_str()
        .and_then(|name| name.strip_prefix(PREFIX))
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|read| read.to_string() == id));
    // The metadata is the entry's own, never that of what a link names.
    named
        && entry
            .metadata()
            .is_ok_and(|meta| meta.is_dir() && is_own(&meta))
}

#[cfg(unix)]
fn is_own(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions and cannot fail.
    meta.uid() == unsafe { libc::geteuid() }
}

/// The temporary folder is the user's own there.
#[cfg(not(unix))]
fn is_own(_: &std::fs::Metadata) -> bool {
    true
}

/// A copy the window reads, by the id the window gave it.
pub(super) struct Held {
    id: String,
    cancel: Cancel,
    /// None while it is fetched. What lays the copy out has it too, until
    /// it is done.
    folder: Option<Arc<CopyFolder>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(folder) = &self.folder {
            folder.empty();
        }
    }
}

impl AccountHere {
    /// Reads the last copy the account holds of the session `token` of
    /// another machine, to be read under `id` until
    /// [`AccountHere::last_copy_done`] lets go of it. Its paths are mapped
    /// to `project`, the folder of its project here, where there is one.
    /// The session stays where it is.
    ///
    /// `page` is what [`AccountHere::last_copy_page`] told the page that
    /// asks. A page that is gone reads none, however late it is heard.
    pub fn last_copy(&self, id: &str, token: &str, project: Option<&Path>, page: u64) -> LastCopy {
        self.inner
            .last_copy(id, token, project, page)
            .unwrap_or_else(|(why, reason)| LastCopy::None { why, reason })
    }

    /// Lets go of the copy `id`: its folder goes, and fetching it stops.
    pub fn last_copy_done(&self, id: &str) {
        let gone: Vec<Held> = {
            let mut slot = self.inner.slot();
            let (gone, kept) = std::mem::take(&mut slot.copies)
                .into_iter()
                .partition(|held| held.id == id);
            slot.copies = kept;
            gone
        };
        // The folder is removed with the slot free.
        drop(gone);
    }

    /// The window's page now, told to the page itself, which hands it back
    /// with each copy it asks for.
    pub fn last_copy_page(&self) -> u64 {
        self.inner.slot().copies_page
    }

    /// Lets go of every copy: the window that read them is gone, or loads
    /// its page again, or Chord ends. What that page asked for and is not
    /// heard yet is refused.
    pub fn last_copies_done(&self) {
        let gone = {
            let mut slot = self.inner.slot();
            slot.copies_page += 1;
            std::mem::take(&mut slot.copies)
        };
        drop(gone);
    }
}

type Refused = (NoCopy, Option<String>);

impl Inner {
    /// Where the copies' folders are made.
    pub(super) fn copies_in(&self) -> PathBuf {
        self.copies_in
            .get()
            .cloned()
            .unwrap_or_else(std::env::temp_dir)
    }

    /// Removes the copies an earlier Chord left behind.
    pub(super) fn sweep_copies(&self) {
        sweep(&self.copies_in());
    }

    fn last_copy(
        &self,
        id: &str,
        token: &str,
        project: Option<&Path>,
        page: u64,
    ) -> Result<LastCopy, Refused> {
        let cancel = Cancel::new();
        let replaced = {
            let mut slot = self.slot();
            if slot.copies_over || slot.copies_page != page {
                return Err((NoCopy::Cancelled, None));
            }
            let (replaced, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut slot.copies)
                .into_iter()
                .partition(|held| held.id == id);
            slot.copies = kept;
            slot.copies.push(Held {
                id: id.into(),
                cancel: cancel.clone(),
                folder: None,
            });
            replaced
        };
        drop(replaced);
        let read = self.lay_copy(id, token, project, &cancel);
        let mut slot = self.slot();
        // Let go of meanwhile, or read again under its id.
        if cancel.is_cancelled() {
            return Err((NoCopy::Cancelled, None));
        }
        let gone = match &read {
            Ok(_) => None,
            Err(_) => slot
                .copies
                .iter()
                .position(|held| held.id == id)
                .map(|at| slot.copies.remove(at)),
        };
        // The folder is removed with the slot free.
        drop(slot);
        drop(gone);
        read
    }

    /// A folder for the copy `id`, known to its hold before anything is
    /// written in it, so whoever lets go of the hold removes it.
    fn held_folder(&self, id: &str, cancel: &Cancel) -> Result<Arc<CopyFolder>, Refused> {
        let folder = CopyFolder::new(&self.copies_in())
            .map_err(|e| (NoCopy::Failed, Some(e.to_string())))?;
        let folder = Arc::new(folder);
        let mut slot = self.slot();
        let held = slot.copies.iter_mut().find(|held| held.id == id);
        match held {
            Some(held) if !cancel.is_cancelled() => held.folder = Some(folder.clone()),
            _ => {
                drop(slot);
                return Err((NoCopy::Cancelled, None));
            }
        }
        drop(slot);
        Ok(folder)
    }

    fn lay_copy(
        &self,
        id: &str,
        token: &str,
        project: Option<&Path>,
        cancel: &Cancel,
    ) -> Result<LastCopy, Refused> {
        let said = |why: NoCopy| move |reason: String| (why, Some(reason));
        let engine = self.engine_now().map_err(said(NoCopy::Unreached))?;
        let carrying = engine
            .carrying(token)
            .map_err(|e| (NoCopy::Failed, Some(e.to_string())))?
            .ok_or((NoCopy::NotSynced, None))?;
        let Some(stream) = carrying.stream.clone() else {
            return Err((NoCopy::NotSynced, None));
        };
        // The fields beside a published conversation are written with it, so
        // one missing was written in a way that does not read here.
        let (Some(origin), Some(handle)) = (&carrying.origin, &carrying.conversation) else {
            return Err((NoCopy::Newer, None));
        };
        if handle.version() > HANDLE_NEWEST {
            return Err((NoCopy::Newer, None));
        }
        let harness = carrying.harness.clone().unwrap_or_default();
        let registry = self.settings.registry();
        let adapter = registry
            .adapter_for(&harness)
            .ok_or((NoCopy::Agent, None))?;
        let carry = adapter.carry().ok_or((NoCopy::Agent, None))?;

        let carried =
            fetch_carried(&engine, &carrying, &|_, _| cancel.is_cancelled()).map_err(refused)?;

        let folder = self.held_folder(id, cancel)?;
        // The account's own directory as the settings name one, and the
        // harness's folder in it, which some keep a level below.
        let config_dir = folder.files.join("account");
        let state_dir = folder.files.join("state");
        let vars = &crate::env::environment().vars;
        let account_dir = crate::account::harness_dir(
            adapter.describe(),
            &self.home,
            Some(&config_dir.to_string_lossy()),
            vars,
        );
        // One that nothing moves keeps its conversations in the user's own
        // folder, where no copy goes.
        if !account_dir.starts_with(&folder.files) {
            return Err((NoCopy::Agent, None));
        }
        for dir in [&account_dir, &state_dir] {
            std::fs::create_dir_all(dir).map_err(|e| (NoCopy::Failed, Some(e.to_string())))?;
        }
        let ctx = CarryCtx {
            account_dir: &account_dir,
            state_dir: &state_dir,
            vars,
        };
        // Files the conversation names open from the project here. A harness
        // that keeps a conversation to its folder has it as it was there.
        let listed = self.elsewhere().into_iter().find(|one| one.token == token);
        // The listing may name a newer copy than the one fetched.
        let at = listed
            .as_ref()
            .and_then(|one| one.copy.as_ref())
            .filter(|copy| copy.head == stream.head)
            .map(|copy| copy.at);
        let mapped = project.map(|project| {
            let repo = crate::git::workdir(project).unwrap_or_else(|_| project.to_path_buf());
            let worktree = listed.as_ref().and_then(|one| one.worktree.as_deref());
            folder_here(origin, worktree, project, &repo, &repo, false)
        });
        let (project_root, cwd) = mapped
            .filter(|(_, folder)| carry.goes_on_in(&carried.conversation, folder).is_ok())
            .unwrap_or_else(|| {
                (
                    PathBuf::from(&origin.project_root),
                    PathBuf::from(&origin.folder),
                )
            });
        let target = Target {
            project_root: project_root.clone(),
            folder: cwd.clone(),
            home: self.home.clone(),
            platform: Platform::current(),
            agreed: Vec::new(),
        };
        let placed = carry
            .place(&ctx, &carried, origin, &target, &mut |_| {
                if cancel.is_cancelled() {
                    return Err(CarryError::Failed("the copy was let go of".into()));
                }
                Ok(())
            })
            .map_err(|error| {
                let why = match &error {
                    CarryError::Incompatible(_) => NoCopy::Newer,
                    CarryError::Malformed(_) | CarryError::InvalidPath { .. } => NoCopy::Damaged,
                    CarryError::Unavailable(_) | CarryError::NotHere(_) => NoCopy::Agent,
                    CarryError::NotFound(_)
                    | CarryError::Conflict(_)
                    | CarryError::Io(_)
                    | CarryError::Failed(_) => NoCopy::Failed,
                };
                (why, Some(error.to_string()))
            })?;
        let said = |path: &Path| path.to_string_lossy().to_string();
        Ok(LastCopy::Here {
            agent: harness,
            project: said(&project_root),
            cwd: said(&cwd),
            session: placed.session,
            config_dir: said(&config_dir),
            head: stream.head,
            at,
        })
    }
}

/// Why a copy that did not come is not there, as the window is told.
fn refused(error: Unfetched) -> Refused {
    match error {
        Unfetched::NotThere => (NoCopy::NotSynced, None),
        Unfetched::Stream(FetchError::Gone) => (NoCopy::Removed, None),
        Unfetched::Stream(FetchError::Cancelled) => (NoCopy::Cancelled, None),
        Unfetched::Stream(FetchError::Api(error)) => (NoCopy::Unreached, Some(error.to_string())),
        Unfetched::Stream(FetchError::Stale) => (NoCopy::Changing, None),
        Unfetched::Stream(FetchError::Broken(why)) => (NoCopy::Damaged, Some(why.into())),
        Unfetched::Unread(Unread::Newer) => (NoCopy::Newer, None),
        Unfetched::Unread(Unread::Broken(why)) => (NoCopy::Damaged, Some(why)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn only_a_copys_own_folder_left_behind_goes() {
        let temp = Scratch::new("copies-sweep");
        let make = |name: &str| {
            let at = temp.join(name);
            std::fs::create_dir(&at).unwrap();
            let lock = File::create(at.join(LOCK)).unwrap();
            (at, lock)
        };
        let id = || uuid::Uuid::new_v4().to_string();
        let used = CopyFolder::new(&temp).unwrap();
        let (left, _) = make(&format!("{PREFIX}{}", id()));
        let kept: Vec<_> = [
            format!("{PREFIX}notes"),
            format!("{PREFIX}{}", id().to_uppercase()),
            format!("{PREFIX}{}", id().replace('-', "")),
            format!("{PREFIX}{}-old", id()),
            format!("chord-continue-{}", id()),
        ]
        .iter()
        .map(|name| make(name).0)
        .collect();
        let making = temp.join(format!("{PREFIX}{}", id()));
        std::fs::create_dir(&making).unwrap();
        let linked = temp.join("elsewhere");
        std::fs::create_dir(&linked).unwrap();
        File::create(linked.join(LOCK)).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&linked, temp.join(format!("{PREFIX}{}", id()))).unwrap();
        sweep(&temp);
        assert!(!left.exists());
        assert!(used.at.exists() && making.exists());
        assert!(kept.iter().all(|at| at.exists()), "{kept:?}");
        assert!(linked.join(LOCK).exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_is_the_users_alone_and_goes_when_dropped() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Scratch::new("copies-own");
        let folder = CopyFolder::new(&temp).unwrap();
        let at = folder.at.clone();
        let mode = std::fs::metadata(&at).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        drop(folder);
        assert!(!at.exists());
    }

    #[test]
    fn a_copy_let_go_of_while_it_is_laid_out_is_emptied_and_takes_no_more() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let temp = Scratch::new("copies-laid");
        let folder = Arc::new(CopyFolder::new(&temp).unwrap());
        let inner = folder.files.join("account").join("projects");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("said"), "plain").unwrap();
        let held = Held {
            id: "one".into(),
            cancel: Cancel::new(),
            folder: Some(folder.clone()),
        };
        // What lays it out makes the folders it writes in, all along.
        let (ends, begun) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let writer = {
            let (ends, begun, inner) = (ends.clone(), begun.clone(), inner.clone());
            std::thread::spawn(move || {
                let mut n = 0;
                while !ends.load(Ordering::SeqCst) {
                    let _ = std::fs::create_dir_all(&inner);
                    let _ = std::fs::write(inner.join(n.to_string()), "plain");
                    n = (n + 1) % 50;
                    begun.store(true, Ordering::SeqCst);
                }
            })
        };
        while !begun.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        drop(held);
        let names = || -> Vec<_> {
            let mut names: Vec<_> = std::fs::read_dir(&folder.at)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        let left = names();
        ends.store(true, Ordering::SeqCst);
        writer.join().unwrap();
        assert_eq!(left, ["files", LOCK]);
        assert_eq!(names(), left);
        assert!(
            folder.files.is_file(),
            "{:?}",
            std::fs::symlink_metadata(&folder.files)
        );
        let at = folder.at.clone();
        drop(folder);
        assert!(!at.exists());
    }
}
