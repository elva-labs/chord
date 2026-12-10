//! Placing the files of a carried conversation, and undoing that placing,
//! for any harness that keeps its conversations as files.
//!
//! A placing creates files, appends to them, or, for a file the harness's
//! [`Layout`] says it rewrites, replaces them. A file already here is left
//! alone when equal, has its missing tail appended when it is a transcript
//! of which it is an exact prefix, is replaced when the layout rewrites it,
//! and is refused otherwise. The harness judges, before placing, whether the
//! conversation here is older than the carried one.
//!
//! Created files are written to a dot-named staging folder inside the
//! harness's own folders, named by the harness's [`Layout`], then moved into
//! place by renames that never replace an existing file, the primary file
//! last. The receipt lists what was created (path, size, SHA-256) or
//! appended (path, length before and after, SHA-256 of the appended part)
//! or replaced (path, size and SHA-256 before and after), and holds no file
//! bytes. A replaced file's earlier copy is kept in the staging folder,
//! named for its place in the receipt, until the placing is kept or undone.
//! A copy of the receipt is kept in the core's state folder until the
//! caller resumes the conversation and keeps the placing, or unplaces it.
//!
//! Undoing removes a created file only while its size and hash still match
//! and truncates an appended file only while its length and the hash of the
//! appended part still match, and puts a replaced file's earlier copy back
//! only while the file here is the one placed. When the primary file no
//! longer matches, the conversation has moved on and every file is left.
//! The caller never unplaces a conversation that was resumed.
//!
//! The next placing of the same conversation first unplaces a leftover
//! receipt and removes a leftover staging folder. Unplacing acts only on the
//! receipt kept for the conversation. Empty directories a placing created
//! are left.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::carry::*;

/// One placing or unplacing at a time in this process.
static PLACING: Mutex<()> = Mutex::new(());
pub(crate) const MAX_FILES: usize = 10_000;
const MAX_DEPTH: usize = 64;

/// Held for the whole of a placing or an unplacing.
pub(crate) fn lock() -> MutexGuard<'static, ()> {
    PLACING.lock().unwrap_or_else(|e| e.into_inner())
}

/// A file's path on this machine and the bytes to place there.
pub(crate) type Placeable = (RelativePath, Vec<u8>);

/// Where a harness keeps one conversation's files.
pub(crate) trait Layout {
    /// The harness's name, for what is said about its receipts.
    const NAME: &'static str;

    /// The conversation's primary file among `paths`: the one placed last
    /// and undone first, whose change means the conversation has moved on.
    /// None when it is not among them.
    fn primary(
        conversation: &Conversation,
        paths: &[&RelativePath],
    ) -> Result<Option<RelativePath>, Error>;

    /// The folder the staging folder is made in, inside the harness's own
    /// folders (None for the account's folder itself), and the staging
    /// folder's name.
    fn stage(conversation: &Conversation) -> Result<(Option<RelativePath>, String), Error>;

    /// Whether a receipt for the conversation may name `path`.
    fn owns(conversation: &Conversation, path: &RelativePath) -> bool;

    /// Whether the harness rewrites the file at `path` rather than only
    /// appending to it, so a different file here is replaced, not refused.
    fn replaces(_path: &RelativePath) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Placing {
    pub(crate) conversation: Conversation,
    pub(crate) files: Vec<Change>,
}

impl Placing {
    fn primary<L: Layout>(&self) -> Result<Option<RelativePath>, Error> {
        let paths: Vec<_> = self.files.iter().map(Change::path).collect();
        L::primary(&self.conversation, &paths)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Change {
    Created {
        path: RelativePath,
        size: u64,
        sha256: String,
    },
    Appended {
        path: RelativePath,
        before: u64,
        after: u64,
        sha256: String,
    },
    Replaced {
        path: RelativePath,
        size: u64,
        sha256: String,
        before_size: u64,
        before_sha256: String,
    },
}

impl Change {
    pub(crate) fn path(&self) -> &RelativePath {
        match self {
            Self::Created { path, .. }
            | Self::Appended { path, .. }
            | Self::Replaced { path, .. } => path,
        }
    }

    /// Whether the placing writes the whole file from the staging folder.
    fn staged(&self) -> bool {
        matches!(self, Self::Created { .. } | Self::Replaced { .. })
    }
}

/// The name a replaced file's earlier copy is kept under in the staging
/// folder.
fn kept(index: usize) -> String {
    format!("kept-{index}")
}

/// A change and the bytes it writes: a whole file, or an appended tail with
/// the hash of the prefix it extends.
struct Planned {
    change: Change,
    bytes: Vec<u8>,
    prefix: Option<String>,
}

/// What undoing left in place, and whether anything failed rather than
/// having changed since the placing.
#[derive(Default)]
struct Left {
    paths: Vec<String>,
    failed: bool,
}

/// Refuses when the primary file here is equal to or newer than the
/// carried one, or has diverged from it.
pub(crate) fn compare_primary(
    root: &Path,
    primary: &RelativePath,
    incoming: &[u8],
) -> Result<(), Error> {
    match read_regular_under(root, primary) {
        Ok(local) if local.starts_with(incoming) => {
            Err(Error::Conflict("A newer or equal copy is here".into()))
        }
        Ok(local) if !incoming.starts_with(&local) => Err(Error::Conflict(
            "The copy here has diverged from this conversation".into(),
        )),
        Ok(_) | Err(Error::NotFound(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Places `files` for `conversation`, the primary file last: plans each
/// against what is here, stages what it creates, keeps and records the
/// receipt, then moves and appends. Once every file is in, `after` runs; a
/// failure there undoes the placing as a failure to move a file does. The
/// caller holds [`lock`] and has run [`recover`].
pub(crate) fn place_files<L: Layout>(
    ctx: &CarryCtx,
    conversation: &Conversation,
    mut files: Vec<Placeable>,
    primary: &RelativePath,
    record: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
    after: &mut dyn FnMut() -> Result<(), Error>,
) -> Result<Receipt, Error> {
    files.sort_by_key(|(path, _)| path == primary);
    let mut plan = Vec::new();
    for (path, bytes) in files {
        match read_regular_under(ctx.account_dir, &path) {
            Ok(local) if local == bytes => {}
            Ok(local) if path.as_str().ends_with(".jsonl") && bytes.starts_with(&local) => {
                let tail = bytes[local.len()..].to_vec();
                plan.push(Planned {
                    change: Change::Appended {
                        path,
                        before: local.len() as u64,
                        after: bytes.len() as u64,
                        sha256: hash(&tail),
                    },
                    bytes: tail,
                    prefix: Some(hash(&local)),
                });
            }
            Ok(local) if L::replaces(&path) => plan.push(Planned {
                change: Change::Replaced {
                    size: bytes.len() as u64,
                    sha256: hash(&bytes),
                    before_size: local.len() as u64,
                    before_sha256: hash(&local),
                    path,
                },
                bytes,
                prefix: None,
            }),
            Ok(_) => {
                return Err(Error::Conflict(format!(
                    "A different file is already here: {path}"
                )))
            }
            Err(Error::NotFound(_)) => plan.push(Planned {
                change: Change::Created {
                    path,
                    size: bytes.len() as u64,
                    sha256: hash(&bytes),
                },
                bytes,
                prefix: None,
            }),
            Err(e) => return Err(e),
        }
    }
    let placing = Placing {
        conversation: conversation.clone(),
        files: plan.iter().map(|p| p.change.clone()).collect(),
    };
    let receipt = Receipt::new(1, serde_json::to_value(&placing).map_err(json_error)?);

    let staged = (|| {
        let (parent, name) = stage_parent::<L>(ctx.account_dir, conversation, true)?;
        let stage = parent.ensure_child(&name)?;
        for (index, item) in plan.iter().enumerate() {
            if item.change.staged() {
                stage.create_file(&index.to_string(), &item.bytes)?;
            }
        }
        Ok(stage)
    })();
    let stage = match staged {
        Ok(stage) => stage,
        Err(e) => {
            let _ = remove_stage::<L>(ctx.account_dir, conversation);
            return Err(e);
        }
    };
    if let Err(e) = write_journal(ctx, conversation, &receipt).and_then(|()| record(&receipt)) {
        let _ = remove_journal(ctx, conversation);
        drop(stage);
        let _ = remove_stage::<L>(ctx.account_dir, conversation);
        return Err(e);
    }

    let mut made = 0;
    let installed = plan
        .iter()
        .enumerate()
        .try_for_each(|(index, item)| {
            let moved_into = install(ctx.account_dir, &stage, index, item)?;
            // A file moved in is made, so undone on failure, even when making
            // its folder durable then fails.
            made = index + 1;
            moved_into.map_or(Ok(()), |folder| folder.sync())
        })
        .and_then(|()| after());
    if let Err(error) = installed {
        let undone = undo_made(ctx.account_dir, &placing, made, &stage);
        drop(stage);
        return Err(
            match undone.and_then(|left| finish::<L>(ctx, conversation, left)) {
                Ok(()) => error,
                Err(undoing) => Error::Failed(format!("{error}; {undoing}")),
            },
        );
    }
    drop(stage);
    // The earlier copies of replaced files stay for an undo, until the
    // placing is kept or undone.
    if !placing
        .files
        .iter()
        .any(|change| matches!(change, Change::Replaced { .. }))
    {
        let _ = remove_stage::<L>(ctx.account_dir, conversation);
    }
    Ok(receipt)
}

/// Undoes a placing that was not resumed. Only the receipt kept in the
/// state folder is acted on: once it is discarded after resuming, or when
/// another placing's receipt is kept, this undoes nothing, so a resumed
/// conversation is never unplaced. The caller holds [`lock`].
pub(crate) fn unplace<L: Layout>(ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
    let placing = checked::<L>(receipt)?;
    if !ctx.account_dir.exists() {
        return Ok(());
    }
    match read_journal::<L>(ctx, &placing.conversation)? {
        None => return remove_stage::<L>(ctx.account_dir, &placing.conversation),
        Some(held) if held != placing => {
            return Err(Error::Conflict(
                "Another placing of this conversation is pending".into(),
            ))
        }
        Some(_) => {}
    }
    let stage = open_stage::<L>(ctx.account_dir, &placing.conversation)?;
    let left = undo::<L>(ctx.account_dir, &placing, stage.as_ref())?;
    drop(stage);
    finish::<L>(ctx, &placing.conversation, left)
}

/// Keeps a placing for good: discards its receipt and removes the staging
/// folder with the earlier copies of the files it replaced. A receipt held
/// for another placing of the conversation is refused, and its staging
/// folder stays. The caller holds [`lock`].
pub(crate) fn keep<L: Layout>(ctx: &CarryCtx, placed: &Placed) -> Result<(), Error> {
    ctx.discard_receipt(placed)?;
    if !ctx.account_dir.exists() {
        return Ok(());
    }
    remove_stage::<L>(ctx.account_dir, &placed.conversation)
}

/// Unplaces a leftover receipt for `conversation` and removes a leftover
/// staging folder.
pub(crate) fn recover<L: Layout>(ctx: &CarryCtx, conversation: &Conversation) -> Result<(), Error> {
    let Some(placing) = read_journal::<L>(ctx, conversation)? else {
        return remove_stage::<L>(ctx.account_dir, conversation);
    };
    let stage = open_stage::<L>(ctx.account_dir, conversation)?;
    let left = undo::<L>(ctx.account_dir, &placing, stage.as_ref())?;
    drop(stage);
    finish::<L>(ctx, conversation, left)
}

/// Unless undoing failed, removes the staging folder and the journal; then
/// says what was left in place. After a failure both stay for the next try.
fn finish<L: Layout>(ctx: &CarryCtx, conversation: &Conversation, left: Left) -> Result<(), Error> {
    if left.failed {
        return Err(Error::Failed(format!(
            "Could not undo placing: {}",
            left.paths.join(", ")
        )));
    }
    remove_stage::<L>(ctx.account_dir, conversation)?;
    remove_journal(ctx, conversation)?;
    if left.paths.is_empty() {
        Ok(())
    } else {
        Err(Error::Conflict(format!(
            "Left in place because it changed: {}",
            left.paths.join(", ")
        )))
    }
}

/// Moves one staged file into place without replacing anything, answering
/// the folder it moved into; for a replaced file, first moves the file here
/// into the staging folder after checking it is still the one planned
/// against. Or appends one tail after checking the file still holds the
/// prefix it extends.
fn install(
    root: &Path,
    stage: &Directory,
    index: usize,
    item: &Planned,
) -> Result<Option<Directory>, Error> {
    let (parent, name) = parent(root, item.change.path(), true)?;
    match &item.change {
        Change::Created { .. } => {
            parent.rename_new(stage, &index.to_string(), &name)?;
            Ok(Some(parent))
        }
        Change::Replaced {
            before_size,
            before_sha256,
            ..
        } => {
            let mut file = parent.file(&name, false)?;
            if length(&file)? != *before_size
                || hash_file(&mut file, 0, *before_size)? != *before_sha256
            {
                return Err(Error::Conflict(format!(
                    "{} changed while placing",
                    item.change.path()
                )));
            }
            drop(file);
            stage.rename_new(&parent, &name, &kept(index))?;
            if let Err(error) = parent.rename_new(stage, &index.to_string(), &name) {
                let _ = parent.rename_new(stage, &kept(index), &name);
                return Err(error);
            }
            stage.sync()?;
            Ok(Some(parent))
        }
        Change::Appended { before, .. } => {
            let mut file = parent.file(&name, true)?;
            if length(&file)? != *before || Some(hash_file(&mut file, 0, *before)?) != item.prefix {
                return Err(Error::Conflict(format!(
                    "{} changed while placing",
                    item.change.path()
                )));
            }
            let written = file
                .seek(SeekFrom::End(0))
                .and_then(|_| file.write_all(&item.bytes))
                .and_then(|()| file.sync_all());
            if let Err(e) = written {
                let _ = file.set_len(*before).and_then(|()| file.sync_all());
                return Err(Error::io("append to the transcript", e));
            }
            Ok(None)
        }
    }
}

/// Undoes each change that still matches the receipt, the primary file
/// first. A created file whose staged copy is still in `stage` was never
/// moved into place.
fn undo<L: Layout>(
    root: &Path,
    placing: &Placing,
    stage: Option<&Directory>,
) -> Result<Left, Error> {
    let primary = placing.primary::<L>()?;
    let is_primary = |change: &Change| Some(change.path()) == primary.as_ref();
    let mut left = Left::default();
    let mut order: Vec<_> = placing.files.iter().enumerate().rev().collect();
    order.sort_by_key(|(_, change)| !is_primary(change));
    for (index, change) in order {
        let undone = undo_one(root, change, index, stage);
        if let Err(e) = &undone {
            left.failed = true;
            left.paths.push(format!("{} ({e})", change.path()));
        } else if undone == Ok(false) {
            left.paths.push(change.path().to_string());
        }
        if is_primary(change) && !left.paths.is_empty() {
            // The conversation has moved on since placing: leave all of it.
            left.paths.extend(
                placing
                    .files
                    .iter()
                    .filter(|c| !is_primary(c))
                    .map(|c| c.path().to_string()),
            );
            break;
        }
    }
    Ok(left)
}

/// Undoes the first `made` changes of a placing that failed before it was
/// whole. The conversation here is the one that was planned against, so
/// each change that still matches is undone whatever the primary file
/// holds.
fn undo_made(
    root: &Path,
    placing: &Placing,
    made: usize,
    stage: &Directory,
) -> Result<Left, Error> {
    let mut left = Left::default();
    for (index, change) in placing.files[..made].iter().enumerate().rev() {
        match undo_one(root, change, index, Some(stage)) {
            Ok(true) => {}
            Ok(false) => left.paths.push(change.path().to_string()),
            Err(e) => {
                left.failed = true;
                left.paths.push(format!("{} ({e})", change.path()));
            }
        }
    }
    Ok(left)
}

/// Undoes one change, answering whether it is undone (or was never made).
fn undo_one(
    root: &Path,
    change: &Change,
    index: usize,
    stage: Option<&Directory>,
) -> Result<bool, Error> {
    if let Change::Replaced { .. } = change {
        return undo_replaced(root, change, index, stage);
    }
    if let (Change::Created { .. }, Some(stage)) = (change, stage) {
        match stage.file(&index.to_string(), false) {
            Ok(_) => return Ok(true),
            Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let (parent, name) = match parent(root, change.path(), false) {
        Ok(found) => found,
        Err(Error::NotFound(_)) => return Ok(true),
        Err(e) => return Err(e),
    };
    let mut file = match parent.file(&name, matches!(change, Change::Appended { .. })) {
        Ok(file) => file,
        Err(Error::NotFound(_)) => return Ok(true),
        Err(e) => return Err(e),
    };
    let length = length(&file)?;
    match change {
        Change::Created { size, sha256, .. } => {
            if length != *size || hash_file(&mut file, 0, length)? != *sha256 {
                return Ok(false);
            }
            drop(file);
            parent.remove_file(&name)?;
        }
        Change::Appended {
            before,
            after,
            sha256,
            ..
        } => {
            if length == *before {
                return Ok(true);
            }
            if length != *after || hash_file(&mut file, *before, after - before)? != *sha256 {
                return Ok(false);
            }
            file.set_len(*before)
                .and_then(|()| file.sync_all())
                .map_err(|e| Error::io("truncate the transcript", e))?;
        }
        Change::Replaced { .. } => unreachable!("undone by undo_replaced"),
    }
    Ok(true)
}

/// Puts a replaced file's earlier copy back while the file here is the one
/// placed, or is gone. With no earlier copy kept, the file here was never
/// moved, or was put back already.
fn undo_replaced(
    root: &Path,
    change: &Change,
    index: usize,
    stage: Option<&Directory>,
) -> Result<bool, Error> {
    let Change::Replaced { size, sha256, .. } = change else {
        unreachable!("only a replaced file")
    };
    let Some(stage) = stage else {
        return Ok(false);
    };
    match stage.file(&kept(index), false) {
        Ok(_) => {}
        Err(Error::NotFound(_)) => return Ok(true),
        Err(e) => return Err(e),
    }
    let (parent, name) = parent(root, change.path(), true)?;
    match parent.file(&name, false) {
        Ok(mut file) => {
            let length = length(&file)?;
            if length != *size || hash_file(&mut file, 0, length)? != *sha256 {
                return Ok(false);
            }
            drop(file);
            parent.remove_file(&name)?;
        }
        Err(Error::NotFound(_)) => {}
        Err(e) => return Err(e),
    }
    parent.rename_new(stage, &kept(index), &name)?;
    parent.sync()?;
    Ok(true)
}

/// Reads and checks a receipt: its paths must be this conversation's own.
pub(crate) fn checked<L: Layout>(receipt: &Receipt) -> Result<Placing, Error> {
    let invalid = || Error::Failed(format!("Invalid {} placing receipt", L::NAME));
    if receipt.version() != 1 {
        return Err(invalid());
    }
    let placing: Placing = serde_json::from_value(receipt.data().clone()).map_err(|_| invalid())?;
    L::stage(&placing.conversation)?;
    if placing.files.len() > MAX_FILES {
        return Err(invalid());
    }
    let mut seen = std::collections::HashSet::new();
    for change in &placing.files {
        let path = change.path();
        if !L::owns(&placing.conversation, path) || !seen.insert(path.as_str().to_lowercase()) {
            return Err(invalid());
        }
        let digest = match change {
            Change::Created { sha256, .. } => sha256,
            Change::Replaced {
                sha256,
                before_sha256,
                ..
            } => {
                if !L::replaces(path) || !is_digest(before_sha256) {
                    return Err(invalid());
                }
                sha256
            }
            Change::Appended {
                before,
                after,
                sha256,
                ..
            } => {
                if before >= after || !path.as_str().ends_with(".jsonl") {
                    return Err(invalid());
                }
                sha256
            }
        };
        if !is_digest(digest) {
            return Err(invalid());
        }
    }
    Ok(placing)
}

fn is_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn read_journal<L: Layout>(
    ctx: &CarryCtx,
    conversation: &Conversation,
) -> Result<Option<Placing>, Error> {
    let path = ctx.receipt_path(conversation)?;
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io("read the placing receipt", e)),
    };
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(json_error)?;
    let placing = checked::<L>(&receipt)?;
    if placing.conversation != *conversation {
        return Err(Error::Failed(
            "The placing receipt belongs to another conversation".into(),
        ));
    }
    Ok(Some(placing))
}

fn write_journal(
    ctx: &CarryCtx,
    conversation: &Conversation,
    receipt: &Receipt,
) -> Result<(), Error> {
    let path = ctx.receipt_path(conversation)?;
    let folder = path.parent().expect("receipt path has a folder");
    std::fs::create_dir_all(folder).map_err(|e| Error::io("create the carry state folder", e))?;
    let temporary = folder.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let written = std::fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(&serde_json::to_vec(receipt).map_err(std::io::Error::other)?)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temporary, &path))
        .and_then(|()| sync_folder(folder));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(Error::io("write the placing receipt", e));
    }
    Ok(())
}

/// Makes a renamed journal durable before any harness file changes.
fn sync_folder(folder: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(folder)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

fn remove_journal(ctx: &CarryCtx, conversation: &Conversation) -> Result<(), Error> {
    match std::fs::remove_file(ctx.receipt_path(conversation)?) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io("remove the placing receipt", e)),
    }
}

/// The directory holding `path` under `root` and the path's last name,
/// creating missing directories when `create` is set.
pub(crate) fn parent(
    root: &Path,
    path: &RelativePath,
    create: bool,
) -> Result<(Directory, String), Error> {
    let mut directory = Directory::root(root)?;
    let mut parts = path.as_str().split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return Ok((directory, part.into()));
        }
        directory = if create {
            directory.ensure_child(part)?
        } else {
            directory.child(part)?
        };
    }
    Err(Error::Failed("Empty conversation path".into()))
}

/// The folder the staging folder is made in, and the staging folder's name.
fn stage_parent<L: Layout>(
    root: &Path,
    conversation: &Conversation,
    create: bool,
) -> Result<(Directory, String), Error> {
    let (folder, name) = L::stage(conversation)?;
    let Some(folder) = folder else {
        return Ok((Directory::root(root)?, name));
    };
    let (parent, last) = parent(root, &folder, create)?;
    let directory = if create {
        parent.ensure_child(&last)?
    } else {
        parent.child(&last)?
    };
    Ok((directory, name))
}

fn open_stage<L: Layout>(
    root: &Path,
    conversation: &Conversation,
) -> Result<Option<Directory>, Error> {
    match stage_parent::<L>(root, conversation, false)
        .and_then(|(parent, name)| parent.child(&name))
    {
        Ok(stage) => Ok(Some(stage)),
        Err(Error::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove_stage<L: Layout>(root: &Path, conversation: &Conversation) -> Result<(), Error> {
    let (parent, name) = match stage_parent::<L>(root, conversation, false) {
        Ok(found) => found,
        Err(Error::NotFound(_)) => return Ok(()),
        Err(e) => return Err(e),
    };
    let stage = match parent.child(&name) {
        Ok(stage) => stage,
        Err(Error::NotFound(_)) => return Ok(()),
        Err(e) => return Err(e),
    };
    clear(&stage, 0)?;
    drop(stage);
    parent.remove_directory(&name)
}

fn clear(directory: &Directory, depth: usize) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(Error::Failed("The staging folder is too deep".into()));
    }
    for (name, is_dir) in directory.entries(MAX_FILES)? {
        if is_dir {
            clear(&directory.child(&name)?, depth + 1)?;
            directory.remove_directory(&name)?;
        } else {
            directory.remove_file(&name)?;
        }
    }
    Ok(())
}

fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes))
}

fn hash_file(file: &mut std::fs::File, offset: u64, length: u64) -> Result<String, Error> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| Error::io("read a placed file", e))?;
    let mut limited = file.take(length);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut read = 0;
    loop {
        let count = limited
            .read(&mut buffer)
            .map_err(|e| Error::io("read a placed file", e))?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        read += count as u64;
    }
    if read != length {
        return Err(Error::Conflict(
            "A placed file changed while reading".into(),
        ));
    }
    Ok(hex(hasher.finalize()))
}

fn length(file: &std::fs::File) -> Result<u64, Error> {
    Ok(file
        .metadata()
        .map_err(|e| Error::io("read a placed file", e))?
        .len())
}

fn json_error(error: serde_json::Error) -> Error {
    Error::Failed(error.to_string())
}

/// One step from a JSON line's root to a value in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    Key(String),
    Index(usize),
}

impl Step {
    /// Whether this step is the object key `name`.
    pub(crate) fn is(&self, name: &str) -> bool {
        matches!(self, Step::Key(key) if key == name)
    }
}

/// Whether `steps` are the keys given, with `[]` standing for any array
/// index.
pub(crate) fn at(steps: &[Step], keys: &[&str]) -> bool {
    steps.len() == keys.len()
        && steps.iter().zip(keys).all(|(step, key)| match *key {
            "[]" => matches!(step, Step::Index(_)),
            key => step.is(key),
        })
}

/// Rewrites, in each JSON line, the paths in the string values `eligible`
/// picks, given the parsed line and the steps from its root to the value.
/// Only those string values change; every other byte of a line stays as the
/// harness wrote it, so a conversation carried there and back again matches
/// its prefix here. A line that does not parse, such as one holding a lone
/// surrogate or padding after a power cut, is copied unchanged.
pub(crate) fn rewrite_lines(
    bytes: &[u8],
    map: &PathMap,
    eligible: &dyn Fn(&Value, &[Step]) -> bool,
) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let parsed = std::str::from_utf8(line)
            .ok()
            .and_then(|text| Some((text, serde_json::from_str(text).ok()?)));
        match parsed {
            Some((text, value)) => rewrite_line(text, &value, map, eligible, &mut output),
            None => output.extend_from_slice(line),
        }
    }
    output
}

/// Copies one parsed JSON line, replacing the eligible string values that
/// the map rewrites.
fn rewrite_line(
    line: &str,
    value: &Value,
    map: &PathMap,
    eligible: &dyn Fn(&Value, &[Step]) -> bool,
    output: &mut Vec<u8>,
) {
    edit_line(
        line,
        &mut |steps, token| {
            if !token.starts_with('"') || !eligible(value, steps) {
                return None;
            }
            let text = serde_json::from_str::<String>(token).ok()?;
            let rewritten = map.rewrite_path(&text)?;
            Some(serde_json::to_vec(&rewritten).expect("a string always serialises"))
        },
        output,
    );
}

/// The line with the one value at `keys` replaced by `text`, every other
/// byte kept. None when the line is not text or holds no single value
/// there.
pub(crate) fn set_at(line: &[u8], keys: &[&str], text: &str) -> Option<Vec<u8>> {
    let line = std::str::from_utf8(line).ok()?;
    let mut found = 0;
    let mut output = Vec::with_capacity(line.len());
    edit_line(
        line,
        &mut |steps, _| {
            at(steps, keys).then(|| {
                found += 1;
                text.as_bytes().to_vec()
            })
        },
        &mut output,
    );
    (found == 1).then_some(output)
}

/// Answers a value, given the steps to it and its JSON text, with the bytes
/// that replace it, or None to keep it.
type Edit<'a> = dyn FnMut(&[Step], &str) -> Option<Vec<u8>> + 'a;

/// Copies one JSON line, offering `edit` each string and number value with
/// the steps from the line's root to it; a value `edit` answers with bytes
/// is replaced by them. A key that is not valid text is matched by no step.
fn edit_line(line: &str, edit: &mut Edit<'_>, output: &mut Vec<u8>) {
    let bytes = line.as_bytes();
    // The steps to where the scanner is, and for each whether a key comes
    // next.
    let mut steps: Vec<Step> = Vec::new();
    let mut at_key: Vec<bool> = Vec::new();
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let end = match bytes[at] {
            b'{' => {
                steps.push(Step::Key(String::new()));
                at_key.push(true);
                None
            }
            b'[' => {
                steps.push(Step::Index(0));
                at_key.push(false);
                None
            }
            b'}' | b']' => {
                steps.pop();
                at_key.pop();
                None
            }
            b',' => {
                match steps.last_mut() {
                    Some(Step::Index(index)) => *index += 1,
                    Some(Step::Key(_)) => *at_key.last_mut().expect("kept with steps") = true,
                    None => {}
                }
                None
            }
            b':' => {
                if let Some(key) = at_key.last_mut() {
                    *key = false;
                }
                None
            }
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                Some((at + 1).min(bytes.len()))
            }
            b'-' | b'0'..=b'9' => {
                while at + 1 < bytes.len()
                    && matches!(
                        bytes[at + 1],
                        b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'
                    )
                {
                    at += 1;
                }
                Some(at + 1)
            }
            _ => None,
        };
        if let Some(end) = end {
            let token = line.get(start..end).unwrap_or_default();
            if at_key.last() == Some(&true) {
                if let Some(Step::Key(key)) = steps.last_mut() {
                    *key = serde_json::from_str::<String>(token).unwrap_or_default();
                }
            } else if let Some(replacement) = edit(&steps, token) {
                output.extend_from_slice(&bytes[copied..start]);
                output.extend_from_slice(&replacement);
                copied = end;
            }
        }
        at += 1;
    }
    output.extend_from_slice(&bytes[copied.min(bytes.len())..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_at_replaces_the_one_value_there_and_keeps_every_other_byte() {
        let line = br#"{"a":{"n": -1.5e3,"m":[1,"x"]},"n":7}"#;
        assert_eq!(
            set_at(line, &["a", "n"], "42").unwrap(),
            br#"{"a":{"n": 42,"m":[1,"x"]},"n":7}"#
        );
        assert_eq!(
            set_at(line, &["a", "m", "[]"], "0"),
            None,
            "two values there"
        );
        assert_eq!(set_at(line, &["b"], "0"), None);
        assert_eq!(
            set_at(br#"{"k":"\"n\":1","n":2}"#, &["n"], "3").unwrap(),
            br#"{"k":"\"n\":1","n":3}"#
        );
    }
}
