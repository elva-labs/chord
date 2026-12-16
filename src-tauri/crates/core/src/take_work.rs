//! Taking the work of a session another session started into a checkout of
//! the starter's, so the starter commits, pushes and opens the pull request
//! from its own machine, and the machine the work ran on needs no
//! credentials for the remote.
//!
//! Taking runs in two halves, which may be on two machines. On the machine
//! the session runs on, its checkout is packed: a work snapshot is built of
//! it as one is for continuing a session elsewhere (see
//! [`crate::work_snapshot`]), with the same files left out and the same
//! bounds, and its compressed bundle is kept in a file of its own under the
//! temporary folder. Packing reads the checkout and writes nothing to it.
//! The pack is read in parts and written in pieces where the other half
//! runs on another machine. A part is small enough that its answer is one
//! frame of the relay, so carrying a pack sends no burst of frames, and a
//! part whose connection broke off is read again once it is back.
//!
//! On the starter's machine the pack is taken: the bundle's objects are
//! taken into the starter's repository, which writes no ref, and a new
//! worktree of the starter's project is made on a new branch named after
//! the session, at the session's branch tip. The session's uncommitted
//! changes are left out, laid into the worktree staged, or made one more
//! commit there, as asked. The starter's own checkout, its branch and its
//! remote are never touched, and nothing is fetched or pushed. A pack is
//! refused when it comes from another repository than the starter's, by
//! the identity of their remotes, and when the starter's repository lacks
//! commits the bundle is built on. An SSH host alias in a remote is resolved
//! through the ssh configuration of the machine whose remote names it (see
//! [`crate::ssh_alias`]), so a clone that reaches the forge through an alias
//! is told apart by the repository it leads to.
//!
//! Packs are kept in a folder open to this user alone, which is refused
//! when it is a link, another user's, or open to others. A pack is
//! removed once taken or dropped, and any left in the folder an hour after
//! it was made is removed the next time one is made.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::continue_work::{self, Git, WorkError};
use crate::ssh_alias;
use crate::work_snapshot::{
    self, BuildError, LeftOutFile, LeftOutReason, SnapshotLimits, SnapshotOutcome,
    DEFAULT_MAX_SNAPSHOT_BYTES,
};
use crate::work_state::{ChangedPath, Mark};

/// The most bytes of a pack one read answers with.
pub const PIECE_BYTES: usize = 512 * 1024;

/// The most bytes of a pack one part answers with: few enough that the
/// answer, the part base64 in one line of Chord's protocol, fits in one
/// frame of the relay.
pub const PART_BYTES: usize = 64 * 1024;

/// How many times in a row carrying reads a part again after the
/// connection to the session's machine broke off.
pub const CARRY_TRIES: u32 = 3;

/// The most bytes a pack's bundle may come to once uncompressed: what a
/// snapshot's raw bundle may come to before it is refused as too large.
const BUNDLE_MOST: u64 = 4 * DEFAULT_MAX_SNAPSHOT_BYTES;

/// The largest window a pack's compression may ask for.
const WINDOW_LOG_MOST: u32 = 27;

/// How long a pack nobody took or dropped is kept.
const PACK_KEPT: Duration = Duration::from_secs(60 * 60);

/// The most commits and files an answer names; the rest are counted.
pub const NAMED_MOST: usize = 50;

/// A session's checkout packed for taking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Packed {
    /// The pack's id on the machine that holds it.
    pub pack: String,
    /// The compressed bundle's size in bytes.
    pub bytes: u64,
    /// The identity of the checkout's remote, when it has one, with an SSH
    /// host alias resolved on the machine that holds the checkout.
    pub remote: Option<String>,
    /// The identity of the checkout's remote as written, an SSH host alias
    /// left as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_as_written: Option<String>,
    /// The branch the session's checkout is on.
    pub branch: Option<String>,
    /// Files held back from the pack, as a work snapshot holds them back.
    #[serde(default)]
    pub left_out: Vec<LeftOutFile>,
    #[serde(default)]
    pub left_out_more: u64,
}

/// What becomes of the session's uncommitted changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Uncommitted {
    /// Left out of the worktree.
    Leave,
    /// Laid into the worktree and staged, not committed.
    Stage,
    /// One more commit on the branch.
    Commit,
}

/// What taking is asked to do with a pack.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Take {
    pub pack: Packed,
    /// The session's name, which the branch and the worktree are named
    /// after.
    pub name: String,
    pub uncommitted: Uncommitted,
    /// The message of the commit of the uncommitted changes.
    #[serde(default)]
    pub message: Option<String>,
}

/// One commit taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TakenCommit {
    pub id: String,
    pub subject: String,
}

/// What was taken, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    /// The new branch.
    pub branch: String,
    /// The new worktree, absolute.
    pub worktree: String,
    /// The branch the session's checkout is on.
    pub session_branch: Option<String>,
    /// The commits on the new branch that the starter's remote-tracking
    /// branches lack, oldest first, the first [`NAMED_MOST`] of them.
    pub commits: Vec<TakenCommit>,
    pub commits_more: u64,
    /// The files those commits change, and the uncommitted changes where
    /// they were laid in, the first [`NAMED_MOST`] by path.
    pub files: Vec<ChangedPath>,
    pub files_more: u64,
    /// What became of the uncommitted changes.
    pub uncommitted: Uncommitted,
    /// The files the session had uncommitted, the first [`NAMED_MOST`].
    pub uncommitted_files: Vec<ChangedPath>,
    pub uncommitted_more: u64,
    pub left_out: Vec<LeftOutFile>,
    pub left_out_more: u64,
}

/// The folder packs are kept in.
fn packs() -> PathBuf {
    std::env::temp_dir().join("chord-take")
}

/// The file of the pack `id`, refusing an id that is not one this module
/// makes.
fn pack_file(id: &str) -> Result<PathBuf, String> {
    let made = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !made {
        return Err("That is not a pack of work".into());
    }
    Ok(packs().join(format!("{id}.zst")))
}

/// Makes the folder packs are kept in, open to this user alone, and removes
/// the packs in it older than [`PACK_KEPT`].
fn ready_packs() -> Result<PathBuf, String> {
    let dir = packs();
    let builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    match builder.create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("Could not make a folder for the work: {e}")),
    }
    private_folder(&dir)?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|at| at.elapsed().ok())
                .is_some_and(|age| age > PACK_KEPT);
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(dir)
}

/// Refuses a folder for packs another user could have made or can reach:
/// a link, one owned by another user, or one others may open.
fn private_folder(dir: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(dir)
        .map_err(|e| format!("Could not read the folder for the work: {e}"))?;
    if !meta.is_dir() {
        return Err("The folder for the work is not a folder".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: getuid has no preconditions and cannot fail.
        let me = unsafe { libc::getuid() };
        if meta.uid() != me || meta.mode() & 0o077 != 0 {
            return Err(format!(
                "The folder for the work, {}, is not this user's alone",
                dir.display()
            ));
        }
    }
    Ok(())
}

/// Opens a new pack file, open to this user alone, refusing one that is
/// there already.
fn create_pack(file: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// A list of held-back files as an answer names them.
fn listed(files: &[LeftOutFile], more: u64) -> String {
    let mut names: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    names.join(", ")
}

/// Packs the work of the checkout at `checkout`, reading it and writing
/// nothing to it.
pub fn pack(checkout: &Path) -> Result<Packed, String> {
    pack_resolving(checkout, &ssh_alias::resolve_with_ssh)
}

/// [`pack`], with SSH host aliases resolved by `resolve`.
fn pack_resolving(checkout: &Path, resolve: &Resolve) -> Result<Packed, String> {
    let remote = unaliased(checkout, resolve)
        .ok()
        .map(|identity| identity.remote().to_string());
    let remote_as_written = crate::project::identify(checkout)
        .ok()
        .map(|identity| identity.remote().to_string());
    let branch = crate::work_state::read(checkout).and_then(|state| state.branch);
    let outcome = work_snapshot::build(checkout, &[], SnapshotLimits::default(), None).map_err(
        |e| match e {
            BuildError::NotARepo(_) => "The session's checkout is not a git repository".to_string(),
            BuildError::Transient(text) => format!("The session's work could not be read: {text}"),
        },
    )?;
    let built = match outcome {
        SnapshotOutcome::Ready(built) => built,
        SnapshotOutcome::NothingToCarry | SnapshotOutcome::Unchanged => {
            return Err("The session has no work to take: its commits are all on a remote, and nothing is uncommitted".into())
        }
        SnapshotOutcome::HeldBack {
            left_out,
            left_out_more,
            ..
        } => {
            let scan = left_out
                .iter()
                .any(|file| file.reason == LeftOutReason::ScanLimit);
            return Err(if scan {
                "The session's commits that no remote has are too many to check for files Chord never carries, so nothing was taken".into()
            } else {
                format!(
                    "A commit of the session's that no remote has holds {}, which Chord never carries off a machine, so nothing was taken",
                    listed(&left_out, left_out_more)
                )
            });
        }
        SnapshotOutcome::TooLarge {
            compressed_size, ..
        } => {
            return Err(format!(
                "The session's work is too large to take: {} MB compressed, more than {} MB",
                compressed_size.div_ceil(1024 * 1024),
                DEFAULT_MAX_SNAPSHOT_BYTES / (1024 * 1024)
            ))
        }
    };
    ready_packs()?;
    let id = new_id();
    let file = pack_file(&id)?;
    let mut out = create_pack(&file).map_err(|e| format!("Could not keep the work: {e}"))?;
    for segment in &built.segments {
        if let Err(e) = out.write_all(segment) {
            let _ = std::fs::remove_file(&file);
            return Err(format!("Could not keep the work: {e}"));
        }
    }
    Ok(Packed {
        pack: id,
        bytes: built.compressed_size,
        remote,
        remote_as_written,
        branch,
        left_out: built.left_out,
        left_out_more: built.left_out_more,
    })
}

/// A piece of the pack `id` from byte `from`, base64, at most
/// [`PIECE_BYTES`] of it; empty past its end.
pub fn read_piece(id: &str, from: u64) -> Result<String, String> {
    read_at(id, from, PIECE_BYTES)
}

/// A part of the pack `id` from byte `from`, base64, at most
/// [`PART_BYTES`] of it; empty past its end.
pub fn read_part(id: &str, from: u64) -> Result<String, String> {
    read_at(id, from, PART_BYTES)
}

/// At most `most` bytes of the pack `id` from byte `from`, base64.
fn read_at(id: &str, from: u64, most: usize) -> Result<String, String> {
    let mut file =
        std::fs::File::open(pack_file(id)?).map_err(|_| "That pack of work is gone".to_string())?;
    file.seek(SeekFrom::Start(from))
        .map_err(|e| format!("Could not read the work: {e}"))?;
    let mut piece = Vec::with_capacity(most);
    file.take(most as u64)
        .read_to_end(&mut piece)
        .map_err(|e| format!("Could not read the work: {e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(piece))
}

/// Adds a piece, base64, to the end of the pack `id`, or to a new pack
/// when none is named. Answers the pack's id.
pub fn write_piece(id: Option<&str>, data: &str) -> Result<String, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "A piece of the work is not base64".to_string())?;
    let (id, file, new) = match id {
        Some(id) => {
            let file = pack_file(id)?;
            if !file.is_file() {
                return Err("That pack of work is gone".into());
            }
            (id.to_string(), file, false)
        }
        None => {
            ready_packs()?;
            let id = new_id();
            let file = pack_file(&id)?;
            (id, file, true)
        }
    };
    let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    if size + bytes.len() as u64 > DEFAULT_MAX_SNAPSHOT_BYTES {
        let _ = std::fs::remove_file(&file);
        return Err("The work is larger than a snapshot may be".into());
    }
    let opened = if new {
        create_pack(&file)
    } else {
        std::fs::OpenOptions::new().append(true).open(&file)
    };
    opened
        .and_then(|mut out| out.write_all(&bytes))
        .map_err(|e| format!("Could not keep the work: {e}"))?;
    Ok(id)
}

/// Carries the pack `pack`, of `bytes`, from the session's machine part by
/// part: `read` calls a method on that machine, and `write` takes each
/// part, base64, in order. After a read fails, `broke_off` says whether the
/// connection broke off rather than the machine refusing, and `back`
/// waits for it to be back; a part is read once more after it is, at most
/// [`CARRY_TRIES`] times in a row. A machine whose Chord has no parts is
/// read in pieces of [`PIECE_BYTES`], which the relay may not carry: when
/// the connection breaks off on one of those for a pack larger than a
/// part, the error says to update Chord there without waiting for it. What
/// comes across has to add up to `bytes` exactly.
pub fn carry(
    pack: &str,
    bytes: u64,
    read: &dyn Fn(&str, serde_json::Value) -> Result<serde_json::Value, String>,
    broke_off: &dyn Fn(&str) -> bool,
    back: &dyn Fn() -> bool,
    write: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    let mut at = 0u64;
    let mut parts = true;
    let mut tries = 0;
    loop {
        let (method, most) = if parts {
            ("work_pack_part", PART_BYTES)
        } else {
            ("work_pack_read", PIECE_BYTES)
        };
        let piece = match read(method, serde_json::json!({ "pack": pack, "from": at })) {
            Ok(piece) => piece,
            Err(error) if parts && crate::protocol::unknown_method(&error) => {
                parts = false;
                continue;
            }
            Err(error) if tries < CARRY_TRIES && broke_off(&error) => {
                if !parts && bytes > PART_BYTES as u64 {
                    return Err(format!(
                        "The Chord on the other machine is too old to hand over work of {} KB; update it there and take the work again ({error})",
                        bytes.div_ceil(1024)
                    ));
                }
                if !back() {
                    return Err(error);
                }
                tries += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
        tries = 0;
        let Some(piece) = piece.as_str() else {
            return Err("The session's work came across garbled: a piece of it is not data".into());
        };
        if piece.is_empty() {
            if at != bytes {
                return Err(format!(
                    "The session's work came across short: {at} of its {bytes} bytes"
                ));
            }
            return Ok(());
        }
        let size = base64::engine::general_purpose::STANDARD
            .decode(piece)
            .map_err(|_| "A piece of the work is not base64".to_string())?
            .len() as u64;
        if size > most as u64 || at + size > bytes {
            return Err(format!(
                "The session's work came across long: more than its {bytes} bytes"
            ));
        }
        at += size;
        write(piece)?;
    }
}

/// Removes the pack `id`, if it is still there.
pub fn drop_pack(id: &str) -> Result<(), String> {
    let file = pack_file(id)?;
    match std::fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not remove the work: {e}")),
    }
}

/// The pack `id` uncompressed into a bundle file in `folder`.
fn unpack(id: &str, folder: &Path) -> Result<PathBuf, String> {
    let malformed = |_| "The work is not a pack Chord made".to_string();
    let file =
        std::fs::File::open(pack_file(id)?).map_err(|_| "That pack of work is gone".to_string())?;
    let mut decoder = zstd::stream::read::Decoder::new(file).map_err(malformed)?;
    decoder.window_log_max(WINDOW_LOG_MOST).map_err(malformed)?;
    let bundle = folder.join("work.bundle");
    let mut out = create_pack(&bundle).map_err(|e| format!("Could not lay out the work: {e}"))?;
    let copied = std::io::copy(&mut decoder.take(BUNDLE_MOST + 1), &mut out).map_err(malformed)?;
    if copied > BUNDLE_MOST {
        return Err("The work is larger than a snapshot may be".into());
    }
    Ok(bundle)
}

/// Removes a folder on drop.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Takes the pack into a new worktree of the project at `into`, and drops
/// the pack whatever comes of it.
pub fn take(into: &Path, wanted: &Take) -> Result<Taken, String> {
    take_resolving(into, wanted, &ssh_alias::resolve_with_ssh)
}

/// [`take`], with SSH host aliases resolved by `resolve`.
fn take_resolving(into: &Path, wanted: &Take, resolve: &Resolve) -> Result<Taken, String> {
    let taken = take_kept(into, wanted, resolve);
    let _ = drop_pack(&wanted.pack.pack);
    taken
}

fn take_kept(into: &Path, wanted: &Take, resolve: &Resolve) -> Result<Taken, String> {
    let repo = crate::git::workdir(into)
        .map_err(|_| "Your project is not a git repository".to_string())?;
    let written = crate::project::identify(into)
        .map_err(|_| "Your project has no remote Chord can tell its repository by".to_string())?;
    let ours = unaliased(into, resolve).unwrap_or_else(|_| written.clone());
    match &wanted.pack.remote {
        None => {
            return Err(
                "The session's project has no remote Chord can tell its repository by".into(),
            )
        }
        Some(theirs)
            if !same_repository(
                (theirs, wanted.pack.remote_as_written.as_deref().unwrap_or(theirs)),
                (ours.remote(), written.remote()),
            ) =>
        {
            return Err(format!(
                "The session's project is another repository than yours: its remote is {theirs}, yours is {}",
                ours.remote()
            ))
        }
        Some(_) => {}
    }
    let folder = std::env::temp_dir().join(format!("chord-taking-{}", new_id()));
    let builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder
        .create(&folder)
        .map_err(|e| format!("Could not lay out the work: {e}"))?;
    let folder = Scratch(folder);
    let bundle = unpack(&wanted.pack.pack, &folder.0)?;
    let heads = continue_work::bundle_heads(&repo, &bundle).map_err(|e| e.to_string())?;
    let work = continue_work::take_in(&repo, &bundle, &heads).map_err(|e| match e {
        WorkError::Lacks => "Your repository lacks commits the session's work is built on. Fetch from the remote, then take it again".to_string(),
        other => other.to_string(),
    })?;
    let Some(tip) = work.head.clone() else {
        return Err(
            "The session's branch has no commit yet, so there is nothing to put a branch on".into(),
        );
    };
    let git = Git::new().map_err(|e| e.to_string())?;
    let base = format!("{}-taken", plain_or_session(&wanted.name));
    let name = crate::git::free_worktree_name(into, &base)?;
    let path = into.join(crate::git::WORKTREES).join(&name);
    let target = path.to_string_lossy().to_string();
    git.run(
        into,
        &[
            "worktree", "add", "--quiet", "-b", &name, "--", &target, &tip,
        ],
    )
    .map_err(|e| format!("Could not make the worktree: {e}"))?;
    let made = dunce::canonicalize(&path).unwrap_or(path);
    match fill(&git, &repo, &made, &name, &tip, &work.worktree, wanted) {
        Ok(taken) => Ok(taken),
        Err(error) => {
            // Nothing is left behind of a take that did not finish.
            let _ = git.run(
                &repo,
                &[
                    "worktree",
                    "remove",
                    "--force",
                    "--",
                    &made.to_string_lossy(),
                ],
            );
            let _ = git.run(&repo, &["branch", "-D", "--", &name]);
            Err(error)
        }
    }
}

/// Whether two remotes, each a pair of its identity with any SSH host alias
/// resolved and as written, name one repository. Where both sides resolved
/// an alias, the resolved identities alone decide, since one alias may lead
/// to different repositories on two machines. Otherwise a match of either
/// form with either is enough, so two clones naming the same alias match on
/// a machine whose ssh cannot resolve it.
fn same_repository(theirs: (&str, &str), ours: (&str, &str)) -> bool {
    let (their_resolved, their_written) = theirs;
    let (our_resolved, our_written) = ours;
    if their_resolved == our_resolved {
        return true;
    }
    if their_resolved != their_written && our_resolved != our_written {
        return false;
    }
    [their_resolved, their_written]
        .iter()
        .any(|theirs| [our_resolved, our_written].contains(theirs))
}

/// Resolves an SSH remote's host to where ssh connects for it.
type Resolve = dyn Fn(&ssh_alias::Lookup) -> Option<ssh_alias::Endpoint>;

/// The identity of the project at `path`, with an SSH host alias in its
/// remote resolved by `resolve`.
fn unaliased(
    path: &Path,
    resolve: &Resolve,
) -> Result<crate::project::ProjectIdentity, crate::project::IdentityWhy> {
    crate::project::identify_through(path, |url| ssh_alias::unalias(url, resolve))
}

fn plain_or_session(name: &str) -> String {
    let plain = continue_work::plain(name);
    if plain.is_empty() {
        "session".into()
    } else {
        plain
    }
}

/// Lays the uncommitted changes into the new worktree as asked, and reads
/// what it holds.
fn fill(
    git: &Git,
    repo: &Path,
    tree: &Path,
    branch: &str,
    tip: &str,
    worktree: &str,
    wanted: &Take,
) -> Result<Taken, String> {
    let failed = |e: WorkError| e.to_string();
    let (uncommitted_files, uncommitted_more) = changed(
        git,
        tree,
        &["diff", "--name-status", "--no-renames", tip, worktree],
    )?;
    if wanted.uncommitted == Uncommitted::Leave && !uncommitted_files.is_empty() {
        let own = git
            .run(tree, &["rev-list", "--count", tip, "--not", "--remotes"])
            .map_err(failed)?;
        if own.trim() == "0" {
            return Err("The session has no commits of its own, only uncommitted changes, and uncommitted is leave, so the worktree would hold nothing of its work. Take it with uncommitted set to commit or stage".into());
        }
    }
    let uncommitted = if uncommitted_files.is_empty() {
        Uncommitted::Leave
    } else {
        wanted.uncommitted
    };
    if uncommitted != Uncommitted::Leave {
        git.run(tree, &["read-tree", "-m", "-u", "HEAD", worktree])
            .map_err(failed)?;
    }
    if uncommitted == Uncommitted::Commit {
        let message = wanted
            .message
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Uncommitted work of {}", wanted.name.trim()));
        git.run(tree, &["commit", "--quiet", "--no-verify", "-m", &message])
            .map_err(|e| format!("Could not commit the uncommitted changes: {e}"))?;
    }
    let head = git.run(tree, &["rev-parse", "HEAD"]).map_err(failed)?;
    let listed = git
        .run(
            tree,
            &[
                "log",
                "--reverse",
                "--format=%H%x09%s",
                &head,
                "--not",
                "--remotes",
            ],
        )
        .map_err(failed)?;
    let all: Vec<TakenCommit> = listed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, subject)| TakenCommit {
            id: id.to_string(),
            subject: subject.to_string(),
        })
        .collect();
    let base = match all.first() {
        Some(oldest) => {
            let parent = format!("{}^", oldest.id);
            if git.ok(tree, &["rev-parse", "--verify", "--quiet", &parent]) {
                parent
            } else {
                continue_work::empty_tree(git, repo).map_err(failed)?
            }
        }
        None => head.clone(),
    };
    // Staged changes are part of what is taken; the diff of the index
    // against the base covers the commits and them alike.
    let (files, files_more) = if uncommitted == Uncommitted::Stage {
        changed(
            git,
            tree,
            &["diff", "--cached", "--name-status", "--no-renames", &base],
        )?
    } else {
        changed(
            git,
            tree,
            &["diff", "--name-status", "--no-renames", &base, &head],
        )?
    };
    let commits_more = all.len().saturating_sub(NAMED_MOST) as u64;
    let commits = all.into_iter().take(NAMED_MOST).collect();
    Ok(Taken {
        branch: branch.to_string(),
        worktree: tree.to_string_lossy().to_string(),
        session_branch: wanted.pack.branch.clone(),
        commits,
        commits_more,
        files,
        files_more,
        uncommitted,
        uncommitted_files,
        uncommitted_more,
        left_out: wanted.pack.left_out.clone(),
        left_out_more: wanted.pack.left_out_more,
    })
}

/// The files a `--name-status` diff names, the first [`NAMED_MOST`] of
/// them, and how many more.
fn changed(git: &Git, dir: &Path, args: &[&str]) -> Result<(Vec<ChangedPath>, u64), String> {
    let quiet = [&["-c", "core.quotePath=false"], args].concat();
    let text = git.run(dir, &quiet).map_err(|e| e.to_string())?;
    let all: Vec<ChangedPath> = text
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(status, path)| ChangedPath {
            path: path.to_string(),
            mark: match status.chars().next() {
                Some('A') => Mark::Added,
                Some('D') => Mark::Removed,
                _ => Mark::Changed,
            },
        })
        .collect();
    let more = all.len().saturating_sub(NAMED_MOST) as u64;
    Ok((all.into_iter().take(NAMED_MOST).collect(), more))
}

#[cfg(test)]
#[path = "take_work_tests.rs"]
mod tests;
