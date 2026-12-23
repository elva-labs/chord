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
//! The folder goes once the window lets go of the copy, when this machine
//! signs out, or when newer copies take its place. One left by a Chord
//! that ended without letting go is removed as the next copy is read,
//! which a lock its owner holds tells from one in use.

use std::fs::File;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::continuing::folder_here;
use super::conversations::{fetch_carried, Unfetched, Unread};
use super::streams::FetchError;
use super::{AccountHere, Inner};
use crate::account_signin::Cancel;
use crate::carry::{CarryCtx, Error as CarryError, Platform, Target};

/// The most copies held at once; past it the oldest goes. The window lets
/// go of each as it leaves it, but for one that is loaded again.
const HELD_MOST: usize = 4;

/// What the copies' folders are named from.
const PREFIX: &str = "chord-copy-";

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
    /// Whose history it reads as, and the head of the conversation it is.
    Here {
        agent: String,
        project: String,
        cwd: String,
        session: String,
        config_dir: String,
        head: String,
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
    /// Its agent is not one whose conversations are read here, or cannot
    /// be run here to read it.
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
    /// Held locked for as long as the folder is in use.
    lock: Option<File>,
}

impl CopyFolder {
    fn new() -> std::io::Result<Self> {
        sweep(&std::env::temp_dir());
        let at = std::env::temp_dir().join(format!("{PREFIX}{}", uuid::Uuid::new_v4()));
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&at)?;
        let mut folder = CopyFolder { at, lock: None };
        let lock = File::create(folder.at.join("lock"))?;
        lock.lock()?;
        folder.lock = Some(lock);
        // Agents name a folder by its resolved path.
        folder.at = dunce::canonicalize(&folder.at)?;
        Ok(folder)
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
/// lock file is being made, or is no copy's.
fn sweep(temp: &Path) {
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        if !entry.file_name().to_string_lossy().starts_with(PREFIX)
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        let Ok(lock) = File::options().write(true).open(entry.path().join("lock")) else {
            continue;
        };
        if lock.try_lock().is_ok() && is_old(&lock) {
            drop(lock);
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether the lock was made long enough ago that its owner has taken it.
fn is_old(lock: &File) -> bool {
    lock.metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age > std::time::Duration::from_secs(60))
}

/// A copy the window reads, by the id the window gave it.
pub(super) struct Held {
    id: String,
    cancel: Cancel,
    /// None while it is fetched.
    folder: Option<CopyFolder>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl AccountHere {
    /// Reads the last copy the account holds of the session `token` of
    /// another machine, to be read under `id` until
    /// [`AccountHere::last_copy_done`] lets go of it. Its paths are mapped
    /// to `project`, the folder of its project here, where there is one.
    /// The session stays where it is.
    pub fn last_copy(&self, id: &str, token: &str, project: Option<&Path>) -> LastCopy {
        self.inner
            .last_copy(id, token, project)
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
}

type Refused = (NoCopy, Option<String>);

impl Inner {
    fn last_copy(
        &self,
        id: &str,
        token: &str,
        project: Option<&Path>,
    ) -> Result<LastCopy, Refused> {
        let cancel = Cancel::new();
        let dropped = {
            let mut slot = self.slot();
            slot.copies.retain(|held| held.id != id);
            slot.copies.push(Held {
                id: id.into(),
                cancel: cancel.clone(),
                folder: None,
            });
            let over = slot.copies.len().saturating_sub(HELD_MOST);
            slot.copies.drain(..over).collect::<Vec<_>>()
        };
        drop(dropped);
        let read = self.lay_copy(token, project, &cancel);
        let mut slot = self.slot();
        let at = slot.copies.iter().position(|held| held.id == id);
        match (read, at) {
            (Ok((folder, copy)), Some(at)) => {
                slot.copies[at].folder = Some(folder);
                Ok(copy)
            }
            (Err(refused), at) => {
                let gone = at.map(|at| slot.copies.remove(at));
                drop(slot);
                drop(gone);
                Err(refused)
            }
            // Let go of meanwhile: the folder goes with the slot free.
            (Ok(laid), None) => {
                drop(slot);
                drop(laid);
                Err((NoCopy::Cancelled, None))
            }
        }
    }

    fn lay_copy(
        &self,
        token: &str,
        project: Option<&Path>,
        cancel: &Cancel,
    ) -> Result<(CopyFolder, LastCopy), Refused> {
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

        let folder = CopyFolder::new().map_err(|e| (NoCopy::Failed, Some(e.to_string())))?;
        // The account's own directory as the settings name one, and the
        // harness's folder in it, which some keep a level below.
        let config_dir = folder.at.join("account");
        let state_dir = folder.at.join("state");
        let vars = &crate::env::environment().vars;
        let account_dir = crate::account::harness_dir(
            adapter.describe(),
            &self.home,
            Some(&config_dir.to_string_lossy()),
            vars,
        );
        // One that nothing moves keeps its conversations in the user's own
        // folder, where no copy goes.
        if !account_dir.starts_with(&folder.at) {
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
        let mapped = project.map(|project| {
            let repo = crate::git::workdir(project).unwrap_or_else(|_| project.to_path_buf());
            let worktree = self
                .elsewhere()
                .into_iter()
                .find(|one| one.token == token)
                .and_then(|one| one.worktree);
            folder_here(origin, worktree.as_deref(), project, &repo, &repo, false)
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
            .place(&ctx, &carried, origin, &target, &mut |_| Ok(()))
            .map_err(|error| {
                let why = match &error {
                    CarryError::Incompatible(_) => NoCopy::Newer,
                    CarryError::Unavailable(_) => NoCopy::Agent,
                    CarryError::Io(_) => NoCopy::Failed,
                    _ => NoCopy::Damaged,
                };
                (why, Some(error.to_string()))
            })?;
        let said = |path: &Path| path.to_string_lossy().to_string();
        Ok((
            folder,
            LastCopy::Here {
                agent: harness,
                project: said(&project_root),
                cwd: said(&cwd),
                session: placed.session,
                config_dir: said(&config_dir),
                head: stream.head,
            },
        ))
    }
}

/// Why a copy that did not come is not there, as the window is told.
fn refused(error: Unfetched) -> Refused {
    match error {
        Unfetched::NotThere => (NoCopy::NotSynced, None),
        Unfetched::Stream(FetchError::Gone) => (NoCopy::Removed, None),
        Unfetched::Stream(FetchError::Cancelled) => (NoCopy::Cancelled, None),
        Unfetched::Stream(FetchError::Api(error)) => (NoCopy::Unreached, Some(error.to_string())),
        Unfetched::Stream(FetchError::Stale) => (NoCopy::Damaged, None),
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
    fn a_folder_in_use_is_kept_and_one_left_behind_goes() {
        let temp = Scratch::new("copies-sweep");
        let make = |name: &str| {
            let at = temp.join(name);
            std::fs::create_dir(&at).unwrap();
            let lock = File::create(at.join("lock")).unwrap();
            lock.set_modified(std::time::SystemTime::UNIX_EPOCH)
                .unwrap();
            (at, lock)
        };
        let (used, held) = make("chord-copy-used");
        held.lock().unwrap();
        let (left, _) = make("chord-copy-left");
        let (other, _) = make("chord-continue-other");
        let making = temp.join("chord-copy-making");
        std::fs::create_dir(&making).unwrap();
        sweep(&temp);
        assert!(used.exists() && other.exists() && making.exists());
        assert!(!left.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_is_the_users_alone_and_goes_when_dropped() {
        use std::os::unix::fs::PermissionsExt;
        let folder = CopyFolder::new().unwrap();
        let at = folder.at.clone();
        let mode = std::fs::metadata(&at).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        drop(folder);
        assert!(!at.exists());
    }
}
