//! Placing a carried Claude Code conversation on this machine, and undoing
//! that placing.
//!
//! Claude Code transcripts only grow, so a placing only creates files or
//! appends to them. When the conversation is already here, its primary
//! transcript must be an exact prefix of the carried one: the missing tail
//! is appended and new auxiliary files are created. An equal or longer local
//! copy places nothing, and any other local copy is refused as diverged.
//!
//! Created files are written to a dot-named staging folder beside the
//! transcript inside Claude's own `projects/<folder>/`, then moved into place
//! by renames that never replace an existing file, the primary transcript
//! last. The receipt lists what was created (path, size, SHA-256) or appended
//! (path, length before and after, SHA-256 of the appended part) and holds no
//! file bytes. A copy of it is kept in the core's state folder until the
//! caller resumes the conversation and discards it, or unplaces it.
//!
//! Undoing removes a created file only while its size and hash still match
//! and truncates an appended file only while its length and the hash of the
//! appended part still match. When the primary transcript no longer matches,
//! the conversation has moved on and every file is left. The caller never
//! unplaces a conversation that was resumed.
//!
//! The next placing or unplacing of the same conversation first unplaces a
//! leftover receipt and removes a leftover staging folder. Empty directories
//! a placing created are left.

use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::carry::*;
use crate::claude_carry::handle;

/// One placing or unplacing at a time in this process.
static PLACING: Mutex<()> = Mutex::new(());
const MAX_FILES: usize = 10_000;
const MAX_DEPTH: usize = 64;

/// A file's path on this machine and the bytes to place there.
type Placeable = (RelativePath, Vec<u8>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Placing {
    conversation: Conversation,
    files: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum Change {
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
}

impl Change {
    fn path(&self) -> &RelativePath {
        match self {
            Self::Created { path, .. } | Self::Appended { path, .. } => path,
        }
    }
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

pub(crate) fn place(
    ctx: &CarryCtx,
    carried: &Carried,
    from: &Origin,
    to: &Target,
    record: &mut dyn FnMut(&Receipt) -> Result<(), Error>,
) -> Result<Placed, Error> {
    let _guard = PLACING.lock().unwrap_or_else(|e| e.into_inner());
    let (conversation, mut files) = target_files(carried, from, to)?;
    let (id, target_folder, primary) = handle(&conversation)?;
    let names: BTreeSet<String> = files
        .iter()
        .map(|(path, _)| path.as_str().to_lowercase())
        .collect();

    // A changed file left by recovery is judged by the comparison below.
    match recover(ctx, &conversation) {
        Ok(()) | Err(Error::Conflict(_)) => {}
        Err(e) => return Err(e),
    }

    let incoming = &files
        .iter()
        .find(|(path, _)| path == &primary)
        .expect("checked by target_files")
        .1;
    match read_regular_under(ctx.account_dir, &primary) {
        Ok(local) if local.starts_with(incoming) => {
            return Err(Error::Conflict("A newer or equal copy is here".into()))
        }
        Ok(local) if !incoming.starts_with(&local) => {
            return Err(Error::Conflict(
                "The copy here has diverged from this conversation".into(),
            ))
        }
        Ok(_) | Err(Error::NotFound(_)) => {}
        Err(e) => return Err(e),
    }
    let auxiliary = RelativePath::new(format!("projects/{target_folder}/{id}"))?;
    match open_directory_under(ctx.account_dir, &auxiliary) {
        Ok(directory) => check_auxiliary(&directory, &auxiliary, &names, 0)?,
        Err(Error::NotFound(_)) => {}
        Err(e) => return Err(e),
    }

    files.sort_by_key(|(path, _)| path == &primary);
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
        let (parent, name) = stage_parent(ctx.account_dir, &conversation, true)?;
        let stage = parent.ensure_child(&name)?;
        for (index, item) in plan.iter().enumerate() {
            if matches!(item.change, Change::Created { .. }) {
                stage.create_file(&index.to_string(), &item.bytes)?;
            }
        }
        Ok(stage)
    })();
    let stage = match staged {
        Ok(stage) => stage,
        Err(e) => {
            let _ = remove_stage(ctx.account_dir, &conversation);
            return Err(e);
        }
    };
    if let Err(e) = write_journal(ctx, &conversation, &receipt).and_then(|()| record(&receipt)) {
        let _ = remove_journal(ctx, &conversation);
        drop(stage);
        let _ = remove_stage(ctx.account_dir, &conversation);
        return Err(e);
    }

    let installed = plan
        .iter()
        .enumerate()
        .try_for_each(|(index, item)| install(ctx.account_dir, &stage, index, item));
    if let Err(error) = installed {
        let undone = undo(ctx.account_dir, &placing, Some(&stage));
        drop(stage);
        return Err(
            match undone.and_then(|left| finish(ctx, &conversation, left)) {
                Ok(()) => error,
                Err(undoing) => Error::Failed(format!("{error}; {undoing}")),
            },
        );
    }
    drop(stage);
    // An empty staging folder left here is removed by the next placing.
    let _ = remove_stage(ctx.account_dir, &conversation);
    let session = id.to_string();
    Ok(Placed {
        conversation,
        session,
        receipt,
    })
}

/// Undoes a placing that was not resumed. The caller never calls this for a
/// conversation that was resumed after placing, since resuming grows the
/// transcript the receipt describes.
pub(crate) fn unplace(ctx: &CarryCtx, receipt: &Receipt) -> Result<(), Error> {
    let _guard = PLACING.lock().unwrap_or_else(|e| e.into_inner());
    let placing = checked(receipt)?;
    if read_journal(ctx, &placing.conversation)?.is_some_and(|held| held != placing) {
        match recover(ctx, &placing.conversation) {
            Ok(()) | Err(Error::Conflict(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let stage = open_stage(ctx.account_dir, &placing.conversation)?;
    let left = undo(ctx.account_dir, &placing, stage.as_ref())?;
    drop(stage);
    finish(ctx, &placing.conversation, left)
}

/// Unplaces a leftover receipt for `conversation` and removes a leftover
/// staging folder.
fn recover(ctx: &CarryCtx, conversation: &Conversation) -> Result<(), Error> {
    let Some(placing) = read_journal(ctx, conversation)? else {
        return remove_stage(ctx.account_dir, conversation);
    };
    let stage = open_stage(ctx.account_dir, conversation)?;
    let left = undo(ctx.account_dir, &placing, stage.as_ref())?;
    drop(stage);
    finish(ctx, conversation, left)
}

/// Unless undoing failed, removes the staging folder and the journal; then
/// says what was left in place. After a failure both stay for the next try.
fn finish(ctx: &CarryCtx, conversation: &Conversation, left: Left) -> Result<(), Error> {
    if left.failed {
        return Err(Error::Failed(format!(
            "Could not undo placing: {}",
            left.paths.join(", ")
        )));
    }
    remove_stage(ctx.account_dir, conversation)?;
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

/// The carried files mapped to this machine's folder for `to`, with their
/// paths rewritten, after checking every path belongs to the conversation.
fn target_files(
    carried: &Carried,
    from: &Origin,
    to: &Target,
) -> Result<(Conversation, Vec<Placeable>), Error> {
    carried.check_unique_paths()?;
    let (id, folder, primary) = handle(&carried.conversation)?;
    if carried.files.len() > MAX_FILES || !carried.files.iter().any(|f| f.path == primary) {
        return Err(Error::Failed("The conversation is incomplete".into()));
    }
    let target_folder = crate::transcripts::folder_name(&to.folder);
    let conversation = Conversation::new(1, serde_json::json!({"id": id, "folder": target_folder}));
    handle(&conversation)?;
    let map = PathMap::new(from, to);
    let prefix = format!("projects/{folder}/");
    let transcript = format!("{id}.jsonl");
    let auxiliary = format!("{id}/");
    let mut files = Vec::with_capacity(carried.files.len());
    for file in &carried.files {
        let name = file
            .path
            .as_str()
            .strip_prefix(&prefix)
            .filter(|name| *name == transcript || name.starts_with(&auxiliary))
            .ok_or_else(|| Error::InvalidPath {
                path: file.path.to_string(),
                reason: "file does not belong to this conversation".into(),
            })?;
        let path = RelativePath::new(format!("projects/{target_folder}/{name}"))?;
        let bytes = if name.ends_with(".jsonl") {
            rewrite(&file.bytes, &map)?
        } else {
            file.bytes.clone()
        };
        files.push((path, bytes));
    }
    // A file cannot also be a parent directory, including on volumes that
    // fold case.
    let names: BTreeSet<String> = files
        .iter()
        .map(|(path, _)| path.as_str().to_lowercase())
        .collect();
    for name in &names {
        for (index, _) in name.match_indices('/') {
            if names.contains(&name[..index]) {
                return Err(Error::InvalidPath {
                    path: name.clone(),
                    reason: "a file is also a parent directory".into(),
                });
            }
        }
    }
    Ok((conversation, files))
}

/// Moves one staged file into place without replacing anything, or appends
/// one tail after checking the file still holds the prefix it extends.
fn install(root: &Path, stage: &Directory, index: usize, item: &Planned) -> Result<(), Error> {
    let (parent, name) = parent(root, item.change.path(), true)?;
    match &item.change {
        Change::Created { .. } => parent.rename_new(stage, &index.to_string(), &name),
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
            Ok(())
        }
    }
}

/// Undoes each change that still matches the receipt, the primary transcript
/// first. A created file whose staged copy is still in `stage` was never
/// moved into place.
fn undo(root: &Path, placing: &Placing, stage: Option<&Directory>) -> Result<Left, Error> {
    let (_, _, primary) = handle(&placing.conversation)?;
    let mut left = Left::default();
    let mut order: Vec<_> = placing.files.iter().enumerate().rev().collect();
    order.sort_by_key(|(_, change)| change.path() != &primary);
    for (index, change) in order {
        let undone = undo_one(root, change, index, stage);
        if let Err(e) = &undone {
            left.failed = true;
            left.paths.push(format!("{} ({e})", change.path()));
        } else if undone == Ok(false) {
            left.paths.push(change.path().to_string());
        }
        if change.path() == &primary && !left.paths.is_empty() {
            // The conversation has moved on since placing: leave all of it.
            left.paths.extend(
                placing
                    .files
                    .iter()
                    .filter(|c| c.path() != &primary)
                    .map(|c| c.path().to_string()),
            );
            break;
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
    }
    Ok(true)
}

/// Reads and checks a receipt: its paths must be this conversation's own.
fn checked(receipt: &Receipt) -> Result<Placing, Error> {
    let invalid = || Error::Failed("Invalid Claude Code placing receipt".into());
    if receipt.version() != 1 {
        return Err(invalid());
    }
    let placing: Placing = serde_json::from_value(receipt.data().clone()).map_err(|_| invalid())?;
    let (id, folder, primary) = handle(&placing.conversation)?;
    if placing.files.len() > MAX_FILES {
        return Err(invalid());
    }
    let auxiliary = format!("projects/{folder}/{id}/");
    let mut seen = std::collections::HashSet::new();
    for change in &placing.files {
        let path = change.path();
        if (path != &primary && !path.as_str().starts_with(&auxiliary))
            || !seen.insert(path.as_str().to_lowercase())
        {
            return Err(invalid());
        }
        let digest = match change {
            Change::Created { sha256, .. } => sha256,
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
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(invalid());
        }
    }
    Ok(placing)
}

fn read_journal(ctx: &CarryCtx, conversation: &Conversation) -> Result<Option<Placing>, Error> {
    let path = ctx.receipt_path(conversation)?;
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io("read the placing receipt", e)),
    };
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(json_error)?;
    let placing = checked(&receipt)?;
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
        .and_then(|()| std::fs::rename(&temporary, &path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(Error::io("write the placing receipt", e));
    }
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
fn parent(root: &Path, path: &RelativePath, create: bool) -> Result<(Directory, String), Error> {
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

/// The conversation's `projects/<folder>/` and the staging folder's name in it.
fn stage_parent(
    root: &Path,
    conversation: &Conversation,
    create: bool,
) -> Result<(Directory, String), Error> {
    let (id, _, primary) = handle(conversation)?;
    let (directory, _) = parent(root, &primary, create)?;
    Ok((directory, format!(".chord-place-{id}")))
}

fn open_stage(root: &Path, conversation: &Conversation) -> Result<Option<Directory>, Error> {
    match stage_parent(root, conversation, false).and_then(|(parent, name)| parent.child(&name)) {
        Ok(stage) => Ok(Some(stage)),
        Err(Error::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove_stage(root: &Path, conversation: &Conversation) -> Result<(), Error> {
    let (parent, name) = match stage_parent(root, conversation, false) {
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

/// Refuses when the conversation's auxiliary folder here holds a file the
/// carried conversation lacks.
fn check_auxiliary(
    directory: &Directory,
    path: &RelativePath,
    incoming: &BTreeSet<String>,
    depth: usize,
) -> Result<(), Error> {
    if depth > MAX_DEPTH {
        return Err(Error::Failed("The conversation folder is too deep".into()));
    }
    for (name, is_dir) in directory.entries(MAX_FILES)? {
        let child = RelativePath::new(format!("{path}/{name}"))?;
        if is_dir {
            check_auxiliary(&directory.child(&name)?, &child, incoming, depth + 1)?;
        } else if !incoming.contains(&child.as_str().to_lowercase()) {
            return Err(Error::Conflict(format!(
                "The copy here has a file this conversation lacks: {child}"
            )));
        }
    }
    Ok(())
}

fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(bytes: &[u8]) -> String {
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

/// Rewrites the paths in each entry's `cwd` and tool inputs from the origin's
/// to this machine's. Only the rewritten string values change; every other
/// byte of a line, its key order among them, stays as Claude Code wrote it,
/// so a conversation carried there and back again matches its prefix here.
fn rewrite(bytes: &[u8], map: &PathMap) -> Result<Vec<u8>, Error> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| Error::Failed("The conversation is not UTF-8".into()))?;
    let mut output = Vec::with_capacity(bytes.len());
    for line in text.split_inclusive('\n') {
        if line.trim().is_empty() {
            output.extend_from_slice(line.as_bytes());
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line)
            .map_err(|e| Error::Failed(format!("Invalid Claude Code conversation: {e}")))?;
        let mut paths = std::collections::HashMap::new();
        if let Some(cwd) = value.get("cwd") {
            collect_paths(cwd, map, &mut paths);
        }
        if let Some(content) = value.pointer("/message/content").and_then(|v| v.as_array()) {
            for block in content {
                if block.get("type").and_then(|v| v.as_str()) == Some("tool_use") {
                    if let Some(input) = block.get("input") {
                        collect_paths(input, map, &mut paths);
                    }
                }
            }
        }
        if paths.is_empty() {
            output.extend_from_slice(line.as_bytes());
        } else {
            replace_strings(line, &paths, &mut output)?;
        }
    }
    Ok(output)
}

fn collect_paths(
    value: &serde_json::Value,
    map: &PathMap,
    paths: &mut std::collections::HashMap<String, String>,
) {
    match value {
        serde_json::Value::String(text) => {
            if let Some(rewritten) = map.rewrite_path(text) {
                paths.insert(text.clone(), rewritten);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| collect_paths(v, map, paths)),
        serde_json::Value::Object(fields) => {
            fields.values().for_each(|v| collect_paths(v, map, paths))
        }
        _ => {}
    }
}

/// Copies one JSON line, replacing each string value (never a key) found in
/// `paths` with its rewritten form.
fn replace_strings(
    line: &str,
    paths: &std::collections::HashMap<String, String>,
    output: &mut Vec<u8>,
) -> Result<(), Error> {
    let bytes = line.as_bytes();
    let mut copied = 0;
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'"' {
            at += 1;
            continue;
        }
        let start = at;
        at += 1;
        while at < bytes.len() && bytes[at] != b'"' {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        at += 1;
        let token = line
            .get(start..at)
            .ok_or_else(|| Error::Failed("Invalid Claude Code conversation".into()))?;
        let is_key = bytes[at.min(bytes.len())..]
            .iter()
            .find(|b| !b.is_ascii_whitespace())
            == Some(&b':');
        if is_key {
            continue;
        }
        let text: String = serde_json::from_str(token).map_err(json_error)?;
        if let Some(rewritten) = paths.get(&text) {
            output.extend_from_slice(&bytes[copied..start]);
            serde_json::to_writer(&mut *output, rewritten).map_err(json_error)?;
            copied = at;
        }
    }
    output.extend_from_slice(&bytes[copied..]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use super::*;
    use crate::scratch::Scratch;

    const ID: &str = "00000000-0000-4000-8000-000000000001";
    const FIRST: &str =
        "{\"type\":\"user\",\"cwd\":\"/Users/a/repo\",\"message\":{\"content\":\"hi\"}}\n";
    const SECOND: &str = "{\"message\":{\"content\":[{\"type\":\"tool_use\",\"input\":{\"file_path\":\"/Users/a/repo/src/x.rs\",\"note\":\"/Users/a/repo\"}}]},\"cwd\":\"/Users/a/repo\"}\n";
    const THIRD: &str =
        "{\"type\":\"user\",\"cwd\":\"/Users/a/repo\",\"message\":{\"content\":\"more\"}}\n";

    struct Machine {
        account: Scratch,
        state: Scratch,
        vars: HashMap<String, String>,
    }

    impl Machine {
        fn new() -> Self {
            Self {
                account: Scratch::new("claude-place-account"),
                state: Scratch::new("claude-place-state"),
                vars: HashMap::new(),
            }
        }

        fn ctx(&self) -> CarryCtx<'_> {
            CarryCtx {
                account_dir: &self.account,
                state_dir: &self.state,
                vars: &self.vars,
            }
        }

        fn folder(&self) -> PathBuf {
            self.account.join("projects").join("-work-repo")
        }

        fn primary(&self) -> PathBuf {
            self.folder().join(format!("{ID}.jsonl"))
        }

        fn subagent(&self) -> PathBuf {
            self.folder().join(ID).join("subagents/agent-one.jsonl")
        }

        fn stage(&self) -> PathBuf {
            self.folder().join(format!(".chord-place-{ID}"))
        }

        fn read(&self, path: PathBuf) -> String {
            std::fs::read_to_string(path).unwrap()
        }

        fn journal(&self) -> bool {
            self.state
                .join("carry")
                .read_dir()
                .is_ok_and(|mut d| d.next().is_some())
        }

        fn place(&self, carried: &Carried) -> Result<Placed, Error> {
            let mut recorded = Vec::new();
            let placed = place(&self.ctx(), carried, &origin(), &target(), &mut |r| {
                recorded.push(r.clone());
                Ok(())
            });
            if let Ok(placed) = &placed {
                assert_eq!(recorded, std::slice::from_ref(&placed.receipt));
            }
            placed
        }
    }

    fn origin() -> Origin {
        Origin {
            project_root: "/Users/a/repo".into(),
            folder: "/Users/a/repo".into(),
            home: "/Users/a".into(),
            platform: Platform::Linux,
        }
    }

    fn target() -> Target {
        Target {
            project_root: "/work/repo".into(),
            folder: "/work/repo".into(),
            home: "/home/b".into(),
            platform: Platform::Linux,
        }
    }

    fn carried(transcript: &str, subagent: Option<&str>) -> Carried {
        let folder = "projects/-Users-a-repo";
        let mut files = vec![CarriedFile {
            path: RelativePath::new(format!("{folder}/{ID}.jsonl")).unwrap(),
            bytes: transcript.into(),
        }];
        if let Some(subagent) = subagent {
            files.push(CarriedFile {
                path: RelativePath::new(format!("{folder}/{ID}/subagents/agent-one.jsonl"))
                    .unwrap(),
                bytes: subagent.into(),
            });
        }
        Carried {
            conversation: Conversation::new(
                1,
                serde_json::json!({"id": ID, "folder": "-Users-a-repo"}),
            ),
            version: Version::new("2.1.0"),
            files,
        }
    }

    /// The text as placed on the target machine.
    fn here(text: &str) -> String {
        text.replace("/Users/a/repo", "/work/repo")
    }

    #[test]
    fn places_a_new_conversation_with_its_paths_rewritten_and_unplaces_it() {
        let machine = Machine::new();
        let incoming = format!("{FIRST}{SECOND}");
        let placed = machine.place(&carried(&incoming, Some(SECOND))).unwrap();
        assert_eq!(placed.session, ID);
        assert_eq!(
            placed.conversation.data(),
            &serde_json::json!({"id": ID, "folder": "-work-repo"})
        );
        // Only path values change; key order and every other byte stay.
        assert_eq!(machine.read(machine.primary()), here(&incoming));
        assert_eq!(machine.read(machine.subagent()), here(SECOND));
        assert!(!machine.stage().exists());
        assert!(machine.journal());
        let receipt = serde_json::to_string(&placed.receipt).unwrap();
        assert!(receipt.contains("created") && !receipt.contains("tool_use"));

        unplace(&machine.ctx(), &placed.receipt).unwrap();
        assert!(!machine.primary().exists());
        assert!(!machine.subagent().exists());
        assert!(!machine.journal());
        // Undoing again finds nothing to undo.
        unplace(&machine.ctx(), &placed.receipt).unwrap();
    }

    #[test]
    fn appends_the_missing_tail_to_a_prefix_copy_and_unplace_truncates_it() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        let placed = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), Some(THIRD)))
            .unwrap();
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(THIRD));
        let data = placed.receipt.data().to_string();
        assert!(data.contains("appended"), "{data}");

        unplace(&machine.ctx(), &placed.receipt).unwrap();
        assert_eq!(machine.read(machine.primary()), here(FIRST));
        assert!(!machine.subagent().exists());
    }

    #[test]
    fn a_conversation_carried_there_and_back_extends_the_copy_it_came_from() {
        let home = Machine::new();
        let folder = home.account.join("projects/-Users-a-repo");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{ID}.jsonl")), FIRST).unwrap();
        let back = Carried {
            conversation: Conversation::new(
                1,
                serde_json::json!({"id": ID, "folder": "-work-repo"}),
            ),
            version: Version::new("2.1.0"),
            files: vec![CarriedFile {
                path: RelativePath::new(format!("projects/-work-repo/{ID}.jsonl")).unwrap(),
                bytes: here(&format!("{FIRST}{SECOND}")).into(),
            }],
        };
        let from = Origin {
            project_root: "/work/repo".into(),
            folder: "/work/repo".into(),
            home: "/home/b".into(),
            platform: Platform::Linux,
        };
        let to = Target {
            project_root: "/Users/a/repo".into(),
            folder: "/Users/a/repo".into(),
            home: "/Users/a".into(),
            platform: Platform::Linux,
        };
        let placed = place(&home.ctx(), &back, &from, &to, &mut |_| Ok(())).unwrap();
        assert!(placed.receipt.data().to_string().contains("appended"));
        assert_eq!(
            std::fs::read_to_string(folder.join(format!("{ID}.jsonl"))).unwrap(),
            format!("{FIRST}{SECOND}")
        );
    }

    #[test]
    fn an_equal_or_newer_copy_here_places_nothing() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        for local in [here(FIRST), here(&format!("{FIRST}{SECOND}"))] {
            std::fs::write(machine.primary(), &local).unwrap();
            let error = machine.place(&carried(FIRST, Some(SECOND))).unwrap_err();
            assert_eq!(
                error,
                Error::Conflict("A newer or equal copy is here".into())
            );
            assert_eq!(machine.read(machine.primary()), local);
            assert!(!machine.subagent().exists());
            assert!(!machine.stage().exists());
            assert!(!machine.journal());
        }
    }

    #[test]
    fn a_diverged_copy_here_is_refused() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(THIRD)).unwrap();
        let error = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), None))
            .unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("diverged")),
            "{error}"
        );
        assert_eq!(machine.read(machine.primary()), here(THIRD));
    }

    #[test]
    fn an_existing_different_file_at_a_target_is_refused_untouched() {
        let machine = Machine::new();
        std::fs::create_dir_all(machine.subagent().parent().unwrap()).unwrap();
        std::fs::write(machine.subagent(), "local\n").unwrap();
        let error = machine.place(&carried(FIRST, Some(SECOND))).unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(machine.read(machine.subagent()), "local\n");
        assert!(!machine.primary().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());

        // A file the carried conversation lacks is refused the same way.
        std::fs::remove_file(machine.subagent()).unwrap();
        std::fs::write(machine.subagent().with_file_name("agent-two.jsonl"), "x\n").unwrap();
        assert!(matches!(
            machine.place(&carried(FIRST, Some(SECOND))),
            Err(Error::Conflict(_))
        ));
        assert!(!machine.primary().exists());
    }

    #[test]
    fn unplace_leaves_what_changed_since_placing() {
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, Some(SECOND))).unwrap();
        std::fs::write(machine.subagent(), "edited\n").unwrap();
        let error = unplace(&machine.ctx(), &placed.receipt).unwrap_err();
        assert!(
            matches!(error, Error::Conflict(ref m) if m.contains("agent-one")),
            "{error}"
        );
        assert!(!machine.primary().exists());
        assert_eq!(machine.read(machine.subagent()), "edited\n");
        assert!(!machine.journal());

        // A primary transcript that grew means the conversation moved on:
        // nothing is removed, not even unchanged files beside it.
        let machine = Machine::new();
        std::fs::create_dir_all(machine.folder()).unwrap();
        std::fs::write(machine.primary(), here(FIRST)).unwrap();
        let placed = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), Some(SECOND)))
            .unwrap();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(machine.primary())
            .unwrap();
        file.write_all(here(THIRD).as_bytes()).unwrap();
        drop(file);
        let error = unplace(&machine.ctx(), &placed.receipt).unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error}");
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}{THIRD}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(SECOND));
    }

    #[test]
    fn the_next_placing_recovers_a_leftover_staging_folder_and_receipt() {
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, Some(SECOND))).unwrap();
        // As if interrupted before the primary transcript was moved in: its
        // staged copy is still there and the auxiliary file is in place.
        let index = checked(&placed.receipt)
            .unwrap()
            .files
            .iter()
            .position(|c| {
                c.path().as_str().ends_with(".jsonl") && !c.path().as_str().contains("subagents")
            })
            .unwrap();
        std::fs::create_dir_all(machine.stage()).unwrap();
        std::fs::rename(machine.primary(), machine.stage().join(index.to_string())).unwrap();
        assert!(machine.journal());

        let again = machine
            .place(&carried(&format!("{FIRST}{SECOND}"), Some(SECOND)))
            .unwrap();
        assert_eq!(
            machine.read(machine.primary()),
            here(&format!("{FIRST}{SECOND}"))
        );
        assert_eq!(machine.read(machine.subagent()), here(SECOND));
        assert!(!machine.stage().exists());
        assert!(checked(&again.receipt)
            .unwrap()
            .files
            .iter()
            .all(|c| matches!(c, Change::Created { .. })));

        // Unplacing with a leftover staging folder removes it too.
        std::fs::create_dir_all(machine.stage().join("deep")).unwrap();
        std::fs::write(machine.stage().join("deep/0"), "x").unwrap();
        unplace(&machine.ctx(), &again.receipt).unwrap();
        assert!(!machine.stage().exists());
        assert!(!machine.primary().exists());
        assert!(!machine.subagent().exists());
        assert!(!machine.journal());
    }

    #[test]
    fn a_resumed_placing_forgets_only_its_own_receipt() {
        let machine = Machine::new();
        let placed = machine.place(&carried(FIRST, None)).unwrap();
        let other = Placed {
            receipt: Receipt::new(1, serde_json::json!({})),
            ..placed.clone()
        };
        assert!(matches!(
            machine.ctx().discard_receipt(&other),
            Err(Error::Conflict(_))
        ));
        assert!(machine.journal());
        machine.ctx().discard_receipt(&placed).unwrap();
        assert!(!machine.journal());
        assert_eq!(machine.read(machine.primary()), here(FIRST));
    }

    #[test]
    fn a_failed_record_leaves_nothing_behind() {
        let machine = Machine::new();
        let error = place(
            &machine.ctx(),
            &carried(FIRST, Some(SECOND)),
            &origin(),
            &target(),
            &mut |_| Err(Error::Failed("no".into())),
        )
        .unwrap_err();
        assert_eq!(error, Error::Failed("no".into()));
        assert!(!machine.primary().exists());
        assert!(!machine.subagent().exists());
        assert!(!machine.stage().exists());
        assert!(!machine.journal());
    }

    #[test]
    fn foreign_paths_and_receipts_are_refused() {
        let machine = Machine::new();
        let mut foreign = carried(FIRST, None);
        foreign.files.push(CarriedFile {
            path: RelativePath::new("projects/-Users-a-repo/other.jsonl").unwrap(),
            bytes: b"{}\n".to_vec(),
        });
        assert!(matches!(
            machine.place(&foreign),
            Err(Error::InvalidPath { .. })
        ));
        assert!(!machine.folder().exists());
        let forged = Receipt::new(
            1,
            serde_json::json!({
                "conversation": {"version": 1, "data": {"id": ID, "folder": "-work-repo"}},
                "files": [{"kind": "created", "path": "projects/-work-repo/other.jsonl",
                           "size": 1, "sha256": "0".repeat(64)}],
            }),
        );
        assert!(unplace(&machine.ctx(), &forged).is_err());
    }
}
