//! Shared harness-neutral conversation uploader. File bytes are read only on
//! its worker, in recorded ranges. Checkpoints and backoff survive restarts.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::streams::{fetch_stream, random_id, upload_segment, FetchError};
use super::streams::{jittered_ms, rate_limit_wait_ms, BACKOFF_MS};
use super::{Inner, Slot};
use crate::account_api;
use crate::account_crypto::envelope::SegmentPlace;
use crate::account_sync::conversations::{Checkpoint, FileCursor};
use crate::account_sync::moving::Carrying;
use crate::account_sync::Engine;
use crate::carry::{self, CarryCtx, Content, Entry, Growth, Origin, Platform, TakenOut};

const RUNNING_EVERY_MS: u64 = 3 * 60_000;
const FRAME_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

fn current(slot: &Slot, engine: &Arc<Engine>, generation: u64) -> bool {
    slot.generation == generation
        && slot
            .engine
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, engine))
}

pub(super) struct WorkerGuard {
    inner: Arc<Inner>,
    engine: Arc<Engine>,
    generation: u64,
    armed: bool,
}
impl WorkerGuard {
    pub(super) fn new(inner: Arc<Inner>, engine: Arc<Engine>, generation: u64) -> Self {
        Self {
            inner,
            engine,
            generation,
            armed: true,
        }
    }
}
impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if self.armed {
            let mut slot = self.inner.slot();
            if current(&slot, &self.engine, self.generation) {
                slot.conversations_working = false;
            }
            drop(slot);
            self.inner.poke();
        }
    }
}

impl Inner {
    pub(super) fn upload_conversations(self: &Arc<Self>) {
        let (engine, generation) = {
            let mut slot = self.slot();
            let mut rows = slot.held.rows.clone();
            rows.extend(std::mem::take(&mut slot.conversation_ending));
            if let Some(pending) = slot.conversation_rows.take() {
                rows.extend(
                    pending
                        .into_iter()
                        .filter(|old| !rows.iter().any(|new| new.token == old.token))
                        .collect::<Vec<_>>(),
                );
            }
            slot.conversation_rows = Some(rows);
            if slot.conversations_working {
                return;
            }
            let Some(engine) = slot.engine.clone() else {
                return;
            };
            slot.conversations_working = true;
            (engine, slot.generation)
        };
        let inner = self.clone();
        let expected = engine.clone();
        let spawned = std::thread::Builder::new()
            .name("account-conversations".into())
            .spawn(move || {
                let mut working = WorkerGuard::new(inner.clone(), engine.clone(), generation);
                loop {
                    let rows = {
                        let mut slot = inner.slot();
                        if !current(&slot, &engine, generation) {
                            return;
                        }
                        slot.conversation_rows.take().unwrap_or_default()
                    };
                    let mut published = false;
                    let tokens: Vec<_> = rows
                        .iter()
                        .filter(|row| {
                            inner
                                .settings
                                .registry()
                                .adapter_for(&row.harness)
                                .is_some_and(|harness| harness.carry().is_some())
                        })
                        .map(|row| row.token.as_str())
                        .collect();
                    let mut checkpoints =
                        engine.conversation_checkpoints(&tokens).unwrap_or_default();
                    let settings = inner.settings.load().settings;
                    for row in rows {
                        // A row may have been archived since the record pass started.
                        let active = || {
                            let slot = inner.slot();
                            current(&slot, &engine, generation)
                                && !slot.held.forget.contains(&row.token)
                        };
                        if !active() {
                            continue;
                        }
                        let Some((project, mut checkpoint)) = checkpoints.remove(&row.token) else {
                            continue;
                        };
                        let now = inner.time.now();
                        let result = publish(
                            &inner,
                            &engine,
                            &row,
                            &project,
                            &mut checkpoint,
                            &settings,
                            &active,
                        );
                        if let Ok(changed) = result {
                            published |= changed;
                        }
                        if let Err(failure) = result {
                            if !active() {
                                continue;
                            }
                            let delay = match failure {
                                Failure::Api(account_api::Error::RateLimited { retry_after }) => {
                                    rate_limit_wait_ms(retry_after)
                                }
                                _ => jittered_ms(
                                    BACKOFF_MS
                                        [(checkpoint.failures as usize).min(BACKOFF_MS.len() - 1)],
                                ),
                            };
                            checkpoint.retry_at = now.saturating_add(delay);
                            checkpoint.failures = checkpoint.failures.saturating_add(1);
                            let _ = engine.begin_conversation_upload(
                                &row.token,
                                &project,
                                &checkpoint,
                                None,
                            );
                        }
                    }
                    let mut slot = inner.slot();
                    if !current(&slot, &engine, generation) {
                        return;
                    }
                    if published {
                        if let Some(runner) = slot.runner.as_ref() {
                            runner.wake();
                        }
                    }
                    if slot.conversation_rows.is_none() {
                        slot.conversations_working = false;
                        working.armed = false;
                        break;
                    }
                }
            });
        if spawned.is_err() {
            let mut slot = self.slot();
            if current(&slot, &expected, generation) {
                slot.conversations_working = false;
            }
        }
    }
}

fn publish(
    inner: &Inner,
    engine: &Engine,
    row: &super::SessionRow,
    project: &str,
    checkpoint: &mut Checkpoint,
    settings: &crate::settings::Settings,
    active: &dyn Fn() -> bool,
) -> Result<bool, Failure> {
    let now = inner.time.now();
    let registry = inner.settings.registry();
    let Some(harness) = registry.adapter_for(&row.harness) else {
        return Ok(false);
    };
    let Some(carry) = harness.carry() else {
        return Ok(false);
    };
    let Some(session) = row.conversation.as_deref() else {
        return Ok(false);
    };
    let asks = crate::kept_asks::carried(&crate::kept_asks::path(&inner.home), session);
    let asks_text = if asks.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&asks).unwrap_or_default()
    };
    let asks_changed = checkpoint.asks != asks_text;
    let ended = checkpoint.was_running && !row.running;
    let turn_changed = checkpoint.last_turn != row.last_turn;
    let due = checkpoint.checked_at.is_none()
        || ended
        || turn_changed
        || asks_changed
        || ((row.running
            || checkpoint
                .files
                .values()
                .any(|f| f.observed_length > f.length))
            && checkpoint
                .checked_at
                .is_some_and(|at| now.saturating_sub(at) >= RUNNING_EVERY_MS));
    if now < checkpoint.retry_at || (!due && !checkpoint.interrupted) {
        return Ok(false);
    }
    let named = row
        .harness_account
        .as_ref()
        .and_then(|name| settings.accounts.list.get(name));
    // A named account that disappeared must never fall back to another login.
    if row.harness_account.is_some() && named.is_none() {
        return Ok(false);
    }
    let vars = &crate::env::environment().vars;
    let account_dir = crate::account::harness_dir(
        harness.describe(),
        &inner.home,
        named.and_then(|a| a.directories.of(&row.harness)),
        vars,
    );
    let ctx = CarryCtx {
        account_dir: &account_dir,
        state_dir: &crate::home::dir(&inner.home),
        vars,
    };
    let source = serde_json::to_string(&(
        session,
        &row.harness,
        account_dir.to_string_lossy(),
        row.cwd.as_deref().unwrap_or(&row.project),
    ))
    .map_err(|_| Failure::Read)?;

    let conversation = carry
        .conversation(
            &ctx,
            session,
            Path::new(row.cwd.as_deref().unwrap_or(&row.project)),
        )
        .map_err(|_| Failure::Read)?;
    let taken = carry
        .take_out(&ctx, &conversation)
        .map_err(|_| Failure::Read)?;
    let idle_partial_only = !row.running
        && !checkpoint.interrupted
        && !ended
        && !turn_changed
        && !asks_changed
        && checkpoint.checked_at.is_some();
    if idle_partial_only && source == checkpoint.source && !files_moved(&taken, checkpoint)? {
        return Ok(false);
    }
    let version = carry.version(&ctx).map_err(|_| Failure::Read)?;
    let origin = Origin {
        project_root: row.project.clone(),
        folder: row.cwd.clone().unwrap_or_else(|| row.project.clone()),
        home: inner.home.to_string_lossy().into(),
        platform: Platform::current(),
    };
    let (mut candidate, _lease) = transfer_guarded(
        engine, &row.token, project, &source, &taken, checkpoint, active, None,
    )?;
    candidate.checked_at = Some(now);
    candidate.last_turn = row.last_turn;
    candidate.was_running = row.running;
    candidate.retry_at = 0;
    candidate.failures = 0;
    candidate.interrupted = false;
    candidate.asks = asks_text.clone();
    if !active() {
        return Err(Failure::Read);
    }
    engine
        .publish_conversation(
            &row.token,
            project,
            &candidate,
            &conversation,
            &version,
            &origin,
            &asks,
            now,
        )
        .map_err(|_| Failure::Read)?
        .ok_or(Failure::Read)
}

/// A complete base, independent of the checkpoint of any standing copy.
pub(super) fn for_move(
    inner: &Inner,
    engine: &Engine,
    row: &super::SessionRow,
    identity: crate::project::ProjectIdentity,
    worktree: Option<String>,
    stream: crate::account_crypto::wire::Id,
    active: &dyn Fn() -> bool,
) -> Result<(serde_json::Value, crate::account_sync::moving::Details), String> {
    let registry = inner.settings.registry();
    let harness = registry.adapter_for(&row.harness).ok_or("Unknown agent.")?;
    let carry = harness
        .carry()
        .ok_or("This agent cannot move its conversation.")?;
    let session = row.conversation.as_deref().ok_or("Missing conversation.")?;
    let settings = inner.settings.load().settings;
    let named = row
        .harness_account
        .as_ref()
        .map(|name| {
            settings
                .accounts
                .list
                .get(name)
                .ok_or("Missing agent account.")
        })
        .transpose()?;
    let vars = &crate::env::environment().vars;
    let account_dir = crate::account::harness_dir(
        harness.describe(),
        &inner.home,
        named.and_then(|a| a.directories.of(&row.harness)),
        vars,
    );
    let ctx = CarryCtx {
        account_dir: &account_dir,
        state_dir: &crate::home::dir(&inner.home),
        vars,
    };
    let folder = row.cwd.clone().unwrap_or_else(|| row.project.clone());
    let conversation = carry
        .conversation(&ctx, session, Path::new(&folder))
        .map_err(|e| e.to_string())?;
    let taken = carry
        .take_out(&ctx, &conversation)
        .map_err(|e| e.to_string())?;
    let version = carry.version(&ctx).map_err(|e| e.to_string())?;
    let origin = Origin {
        project_root: row.project.clone(),
        folder,
        home: inner.home.to_string_lossy().into(),
        platform: Platform::current(),
    };
    let (checkpoint, _lease) = transfer_guarded(
        engine,
        &row.token,
        "",
        "",
        &taken,
        &mut Checkpoint::default(),
        active,
        Some(stream),
    )
    .map_err(|_| "Could not upload the final conversation.")?;
    let details = crate::account_sync::moving::Details {
        identity,
        worktree,
        harness: row.harness.clone(),
        account: row.harness_account.clone(),
        conversation,
        version,
        origin,
        title: row.title.clone(),
    };
    let head = crate::account_crypto::envelope::transcript_head(&stream, checkpoint.parts.clone());
    let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
    Ok((
        serde_json::json!({"id":stream,"head":hex,"seq":checkpoint.parts.last().map_or(0,|p|p.0)}),
        details,
    ))
}

#[derive(Debug)]
pub(super) enum Failure {
    Read,
    Api(account_api::Error),
}
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::Read
    }
}
impl From<carry::Error> for Failure {
    fn from(_: carry::Error) -> Self {
        Self::Read
    }
}

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

fn open<'a>(
    taken: &TakenOut,
    entry: &'a Entry,
) -> Result<(Box<dyn ReadSeek + 'a>, u64, String), Failure> {
    match &entry.content {
        Content::File => {
            let file = carry::open_regular_under(&taken.root, &entry.path)?;
            let meta = file.metadata()?;
            let signature = signature(&meta);
            Ok((Box::new(file), meta.len(), signature))
        }
        Content::Bytes(bytes) => Ok((
            Box::new(Cursor::new(bytes.as_slice())),
            bytes.len() as u64,
            String::new(),
        )),
    }
}

fn signature(meta: &std::fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!(
            "{}:{}:{}:{}:{}:{:?}",
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.ctime(),
            meta.ctime_nsec(),
            meta.modified()
        )
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        String::new()
    }
}

/// The bound is captured before scanning backwards; a concurrent append is
/// left for the next pass, including a partial final JSONL line.
fn line_bound(reader: &mut dyn ReadSeek, mut length: u64) -> Result<u64, Failure> {
    let mut buffer = [0; 65536];
    while length > 0 {
        let count = length.min(buffer.len() as u64) as usize;
        let start = length - count as u64;
        reader.seek(SeekFrom::Start(start))?;
        reader.read_exact(&mut buffer[..count])?;
        if let Some(pos) = buffer[..count].iter().rposition(|b| *b == b'\n') {
            return Ok(start + pos as u64 + 1);
        }
        length = start;
    }
    Ok(0)
}

fn hash_range(reader: &mut dyn ReadSeek, offset: u64, length: u64) -> Result<[u8; 32], Failure> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut hash = Sha256::new();
    let mut remaining = length;
    let mut buffer = [0; 65536];
    while remaining > 0 {
        let count = remaining.min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..count])?;
        hash.update(&buffer[..count]);
        remaining -= count as u64;
    }
    Ok(hash.finalize().into())
}

/// Computes the old prefix and full bound in one pass through the file.
fn hash_prefix(
    reader: &mut dyn ReadSeek,
    length: u64,
    prefix: Option<u64>,
) -> Result<([u8; 32], Option<[u8; 32]>), Failure> {
    reader.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut prefix_hash = (prefix == Some(0)).then(|| hash.clone().finalize().into());
    let mut offset = 0;
    let mut buffer = [0; 65536];
    while offset < length {
        let stop = prefix
            .filter(|at| *at > offset && *at <= length)
            .unwrap_or(length);
        let count = (stop - offset).min(buffer.len() as u64) as usize;
        reader.read_exact(&mut buffer[..count])?;
        hash.update(&buffer[..count]);
        offset += count as u64;
        if prefix == Some(offset) {
            prefix_hash = Some(hash.clone().finalize().into());
        }
    }
    Ok((hash.finalize().into(), prefix_hash))
}

/// The idle partial-line retry checks local files without touching the account.
fn files_moved(taken: &TakenOut, checkpoint: &Checkpoint) -> Result<bool, Failure> {
    if taken.entries.len() != checkpoint.files.len() {
        return Ok(true);
    }
    for entry in &taken.entries {
        let Some(old) = checkpoint.files.get(entry.path.as_str()) else {
            return Ok(true);
        };
        let (mut reader, length, stamp) = open(taken, entry)?;
        if length != old.observed_length || old.growth != entry.growth {
            return Ok(true);
        }
        if !stamp.is_empty() {
            if stamp != old.signature {
                return Ok(true);
            }
        } else {
            let bound = if entry.growth == Growth::Append && entry.path.as_str().ends_with(".jsonl")
            {
                line_bound(&mut *reader, length)?
            } else {
                length
            };
            if bound != old.length || hash_range(&mut *reader, 0, bound)? != old.sha256 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

struct Planned<'a> {
    index: usize,
    cursor: FileCursor,
    offset: u64,
    reader: Option<Box<dyn ReadSeek + 'a>>,
}

#[cfg(test)]
pub(super) fn transfer(
    engine: &Engine,
    token: &str,
    project: &str,
    source: &str,
    taken: &TakenOut,
    previous: &mut Checkpoint,
) -> Result<(Checkpoint, Option<crate::account_sync::engine::StreamLease>), Failure> {
    transfer_guarded(
        engine,
        token,
        project,
        source,
        taken,
        previous,
        &|| true,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn transfer_guarded(
    engine: &Engine,
    token: &str,
    project: &str,
    source: &str,
    taken: &TakenOut,
    previous: &mut Checkpoint,
    active: &dyn Fn() -> bool,
    temporary: Option<crate::account_crypto::wire::Id>,
) -> Result<(Checkpoint, Option<crate::account_sync::engine::StreamLease>), Failure> {
    if taken.entries.is_empty() || taken.entries.len() > MAX_ENTRIES {
        return Err(Failure::Read);
    }
    let mut base = previous.stream.is_none()
        || previous.interrupted
        || previous.source != source
        || previous.parts.len() > 128;
    if let Some(stream) = previous.stream {
        // Missing/evicted streams get a new base even if the local files stand.
        match engine.api().transcript(&stream) {
            Ok(t) if t.removed_at.is_none() => {}
            Ok(_) | Err(account_api::Error::NotFound) => base = true,
            Err(e) => return Err(Failure::Api(e)),
        }
    }
    let mut paths = BTreeSet::new();
    let mut exact_paths = BTreeSet::new();
    let mut plan = Vec::new();
    // Bound descriptor use even for exports containing thousands of files.
    let mut retained = 0;
    for (index, entry) in taken.entries.iter().enumerate() {
        if !paths.insert(entry.path.as_str().to_lowercase()) {
            return Err(Failure::Read);
        }
        let (mut reader, length, signature) = open(taken, entry)?;
        exact_paths.insert(entry.path.as_str());
        let old = previous
            .files
            .get(entry.path.as_str())
            .filter(|_| previous.source == source);
        if !base
            && !signature.is_empty()
            && old.is_some_and(|old| old.signature == signature && old.growth == entry.growth)
        {
            let old = old.unwrap();
            plan.push(Planned {
                index,
                cursor: old.clone(),
                offset: old.length,
                reader: None,
            });
            continue;
        }
        let observed_length = length;
        let length = if entry.growth == Growth::Append && entry.path.as_str().ends_with(".jsonl") {
            line_bound(&mut *reader, length)?
        } else {
            length
        };
        let (hash, prefix_hash) = hash_prefix(&mut *reader, length, old.map(|old| old.length))?;
        let mut offset = 0;
        if let Some(old) = old {
            if old.growth == entry.growth && old.length == length && old.sha256 == hash {
                offset = length;
            } else if entry.growth == Growth::Append
                && old.growth == Growth::Append
                && old.length <= length
                && prefix_hash == Some(old.sha256)
            {
                offset = old.length;
            } else {
                base = true;
            }
        }
        plan.push(Planned {
            index,
            cursor: FileCursor {
                length,
                observed_length,
                sha256: hash,
                growth: entry.growth,
                signature,
            },
            offset,
            reader: if retained < 32 {
                retained += 1;
                Some(reader)
            } else {
                None
            },
        });
    }
    if previous
        .files
        .keys()
        .any(|path| !exact_paths.contains(path.as_str()))
    {
        base = true;
    }
    if !base
        && plan.iter().all(|p| {
            p.offset == p.cursor.length
                && previous
                    .files
                    .contains_key(taken.entries[p.index].path.as_str())
        })
    {
        let mut candidate = previous.clone();
        candidate.files = plan
            .into_iter()
            .map(|p| (taken.entries[p.index].path.to_string(), p.cursor))
            .collect();
        return Ok((candidate, None));
    }
    // Preflight failures leave append cursors and orphan journals untouched.
    let keys = engine.epoch_keys().map_err(|_| Failure::Read)?;
    let account = engine.account_id();
    let limit = engine
        .api()
        .account()
        .map_err(Failure::Api)?
        .limits
        .storage_bytes;
    if !active() {
        return Err(Failure::Read);
    }
    let stream = if base {
        temporary.unwrap_or_else(random_id)
    } else {
        previous.stream.ok_or(Failure::Read)?
    };
    let lease = engine.lease_stream(stream).map_err(|_| Failure::Read)?;
    let original_interrupted = previous.interrupted;
    let existing_files: BTreeSet<_> = previous.files.keys().cloned().collect();
    let mut candidate = if base {
        Checkpoint {
            stream: Some(stream),
            source: source.into(),
            ..Checkpoint::default()
        }
    } else {
        previous.clone()
    };
    let mut frame = Vec::new();
    let mut started = false;
    let mut committed_any = false;
    let mut emit = |frame: &mut Vec<u8>, more: bool| -> Result<(), Failure> {
        let compressed = crate::stream_bytes::compress(&mut frame.as_slice(), frame.len() as u64)?;
        // The envelope holds a format byte, epoch, nonce and authentication tag.
        if candidate.bytes.saturating_add(compressed.len() as u64 + 45) > limit {
            return Err(Failure::Read);
        }
        if !active() {
            return Err(Failure::Read);
        }
        if temporary.is_none() && !started {
            let mut attempt = previous.clone();
            attempt.interrupted = true;
            if !engine
                .begin_conversation_upload(token, project, &attempt, base.then_some(stream))
                .map_err(|_| Failure::Read)?
            {
                previous.interrupted = original_interrupted;
                return Err(Failure::Read);
            }
            previous.interrupted = true;
            started = true;
        }
        let seq = candidate.parts.last().map_or(1, |(seq, _)| seq + 1);
        if temporary.is_none()
            && !engine
                .conversation_checkpoint(token)
                .map_err(|_| Failure::Read)?
                .is_some_and(|(p, _)| p == project)
        {
            return Err(Failure::Read);
        }
        let (sha, bytes, evicted) = upload_segment(
            engine.api(),
            &keys,
            SegmentPlace {
                account: &account,
                session: &stream,
                seq,
                base,
            },
            base && more,
            &compressed,
        )
        .map_err(|failure| {
            if temporary.is_none() && !failure.touched_server && !committed_any {
                previous.interrupted = original_interrupted;
                let _ = engine.begin_conversation_upload(token, project, previous, None);
                if base {
                    let _ = engine.remove_pending_delete_streams(&[stream]);
                }
            }
            Failure::Api(failure.error)
        })?;
        committed_any = true;
        engine
            .set_removed_streams(&evicted, &[])
            .map_err(|_| Failure::Read)?;
        candidate.parts.push((seq, sha));
        candidate.bytes += bytes;
        frame.clear();
        Ok(())
    };
    for p in &mut plan {
        let entry = &taken.entries[p.index];
        if !base && p.offset == p.cursor.length && existing_files.contains(entry.path.as_str()) {
            continue;
        }
        let mut reader = match p.reader.take() {
            Some(reader) => reader,
            None => open(taken, entry)?.0,
        };
        let mut offset = if base { 0 } else { p.offset };
        reader.seek(SeekFrom::Start(offset))?;
        loop {
            if frame.len() + 8192 >= FRAME_BYTES {
                emit(&mut frame, true)?;
            }
            let count =
                (p.cursor.length - offset).min((FRAME_BYTES - frame.len() - 8192) as u64) as usize;
            let header = FrameHeader {
                format: FRAME_FORMAT,
                path: entry.path.as_str().to_string(),
                growth: entry.growth,
                offset,
                length: count as u64,
                size: p.cursor.length,
            };
            put_header(&mut frame, &header)?;
            let start = frame.len();
            frame.resize(start + count, 0);
            reader.read_exact(&mut frame[start..])?;
            offset += count as u64;
            if offset == p.cursor.length {
                break;
            }
        }
        // Catch truncation/rewrite while reading without rejecting concurrent
        // appends beyond the recorded bound.
        if hash_range(&mut *reader, 0, p.cursor.length)? != p.cursor.sha256 {
            return Err(Failure::Read);
        }
    }
    if !frame.is_empty() {
        emit(&mut frame, false)?;
    }
    candidate.files = plan
        .into_iter()
        .map(|p| (taken.entries[p.index].path.to_string(), p.cursor))
        .collect::<BTreeMap<_, _>>();
    Ok((candidate, Some(lease)))
}

/// The format of the frames a conversation stream's segments hold.
const FRAME_FORMAT: u32 = 1;

/// The most bytes a frame's header takes.
const HEADER_MOST: usize = 4096;

/// What a frame says of the bytes after it: a part of one file, at
/// `offset`, `length` long, of a file `size` long once whole.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct FrameHeader {
    format: u32,
    path: String,
    growth: Growth,
    offset: u64,
    length: u64,
    size: u64,
}

fn put_header(frame: &mut Vec<u8>, header: &FrameHeader) -> Result<(), Failure> {
    let bytes = serde_json::to_vec(header).map_err(|_| Failure::Read)?;
    if bytes.len() > HEADER_MOST {
        return Err(Failure::Read);
    }
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(&bytes);
    Ok(())
}

/// Why what the account holds of a conversation does not read here.
#[derive(Debug)]
pub(super) enum Unread {
    /// It is written in a way a newer Chord introduced.
    Newer,
    /// It is not whole, with what is wrong in words.
    Broken(String),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unread::Newer => "The conversation in the account needs a newer Chord.",
            Unread::Broken(why) => why,
        })
    }
}

/// Why a conversation did not come from the account.
#[derive(Debug)]
pub(super) enum Unfetched {
    /// Its record names none, or not all that is needed to read it.
    NotThere,
    Stream(FetchError),
    Unread(Unread),
}

/// The most bytes of a conversation fetched, opened.
const CONVERSATION_MOST: u64 = 1024 * 1024 * 1024;

/// Fetches the conversation the record of `carrying` published, checked
/// against the head it names and laid together from its parts. `stop` is
/// asked before each part, as [`fetch_stream`] asks it. Only reads the
/// account.
pub(super) fn fetch_carried(
    engine: &Engine,
    carrying: &Carrying,
    stop: &dyn Fn(u64, u64) -> bool,
) -> Result<carry::Carried, Unfetched> {
    let (Some(conversation), Some(version), Some(stream)) = (
        carrying.conversation.clone(),
        carrying.version.clone(),
        carrying.stream.as_ref(),
    ) else {
        return Err(Unfetched::NotThere);
    };
    let keys = engine
        .epoch_keys()
        .map_err(|e| Unfetched::Unread(Unread::Broken(e.to_string())))?;
    let archives = fetch_stream(
        engine.api(),
        &keys,
        &engine.account_id(),
        &stream.id,
        &stream.head,
        CONVERSATION_MOST,
        stop,
    )
    .map_err(Unfetched::Stream)?;
    let carried = carry::Carried {
        conversation,
        version,
        files: unpack(&archives).map_err(Unfetched::Unread)?,
    };
    carried
        .check_unique_paths()
        .map_err(|e| Unfetched::Unread(Unread::Broken(e.to_string())))?;
    Ok(carried)
}

/// The files a conversation stream holds, from its segments' archives in
/// order: each file laid together from its parts, every part beginning
/// where the file so far ends, and every file as long as its last part
/// says it is once whole.
pub(super) fn unpack(archives: &[Vec<u8>]) -> Result<Vec<carry::CarriedFile>, Unread> {
    let broken = |why: &str| {
        Unread::Broken(format!(
            "The conversation in the account is not whole: {why}"
        ))
    };
    let mut files: Vec<(carry::RelativePath, Vec<u8>, u64)> = Vec::new();
    let mut at_path: BTreeMap<String, usize> = BTreeMap::new();
    for archive in archives {
        let mut rest = archive.as_slice();
        while !rest.is_empty() {
            let (len, after) = rest
                .split_first_chunk::<4>()
                .ok_or_else(|| broken("a frame is cut short"))?;
            let len = u32::from_be_bytes(*len) as usize;
            if len > HEADER_MOST || after.len() < len {
                return Err(broken("a frame's header is cut short"));
            }
            let header: FrameHeader = serde_json::from_slice(&after[..len])
                .map_err(|_| broken("a frame's header does not read"))?;
            if header.format != FRAME_FORMAT {
                return Err(Unread::Newer);
            }
            let after = &after[len..];
            let length = usize::try_from(header.length)
                .ok()
                .filter(|length| *length <= after.len())
                .ok_or_else(|| broken("a frame's bytes are cut short"))?;
            let index = match at_path.get(&header.path) {
                Some(index) => *index,
                None => {
                    let path = carry::RelativePath::new(header.path.clone())
                        .map_err(|_| broken("a file's path is not one it may have"))?;
                    files.push((path, Vec::new(), 0));
                    at_path.insert(header.path.clone(), files.len() - 1);
                    files.len() - 1
                }
            };
            let file = &mut files[index];
            let end = header.offset.checked_add(header.length);
            if header.offset != file.1.len() as u64 || end.is_none_or(|end| end > header.size) {
                return Err(broken("a file's parts do not follow on"));
            }
            file.1.extend_from_slice(&after[..length]);
            file.2 = header.size;
            rest = &after[length..];
        }
    }
    files
        .into_iter()
        .map(|(path, bytes, size)| {
            if bytes.len() as u64 != size {
                return Err(broken("a file is missing its end"));
            }
            Ok(carry::CarriedFile { path, bytes })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(parts: &[(&str, u64, &[u8], u64)]) -> Vec<u8> {
        let mut frame = Vec::new();
        for (path, offset, bytes, size) in parts {
            let header = FrameHeader {
                format: FRAME_FORMAT,
                path: (*path).into(),
                growth: Growth::Append,
                offset: *offset,
                length: bytes.len() as u64,
                size: *size,
            };
            put_header(&mut frame, &header).unwrap();
            frame.extend_from_slice(bytes);
        }
        frame
    }

    #[test]
    fn unpacks_a_base_and_its_appends_in_order() {
        let base = frame(&[("a.jsonl", 0, b"one\n", 4), ("a/sub.jsonl", 0, b"x", 1)]);
        let append = frame(&[("a.jsonl", 4, b"two\n", 8)]);
        let files = unpack(&[base, append]).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path.as_str(), "a.jsonl");
        assert_eq!(files[0].bytes, b"one\ntwo\n");
        assert_eq!(files[1].bytes, b"x");
    }

    #[test]
    fn a_file_split_over_frames_is_laid_together() {
        let first = frame(&[("a.jsonl", 0, b"abc", 6)]);
        let second = frame(&[("a.jsonl", 3, b"def", 6)]);
        let files = unpack(&[first, second]).unwrap();
        assert_eq!(files[0].bytes, b"abcdef");
    }

    #[test]
    fn refuses_parts_that_do_not_follow_on_or_a_missing_end() {
        assert!(unpack(&[frame(&[("a.jsonl", 2, b"x", 3)])]).is_err());
        assert!(unpack(&[frame(&[("a.jsonl", 0, b"x", 2)])]).is_err());
        assert!(unpack(&[frame(&[("../a.jsonl", 0, b"x", 1)])]).is_err());
        let mut cut = frame(&[("a.jsonl", 0, b"xyz", 3)]);
        cut.truncate(cut.len() - 1);
        assert!(unpack(&[cut]).is_err());
        assert!(unpack(&[vec![0, 0]]).is_err());
    }

    #[test]
    fn jsonl_bound_excludes_partial_lines_and_later_appends() {
        let mut reader = Cursor::new(b"complete\npartial".to_vec());
        let recorded_length = reader.get_ref().len() as u64;
        reader.get_mut().extend_from_slice(b" completed\nlater\n");
        assert_eq!(line_bound(&mut reader, recorded_length).unwrap(), 9);
        assert_eq!(line_bound(&mut Cursor::new(b"partial"), 7).unwrap(), 0);
        assert_eq!(line_bound(&mut Cursor::new(b""), 0).unwrap(), 0);
        assert_eq!(
            hash_range(&mut reader, 0, 9).unwrap(),
            <[u8; 32]>::from(Sha256::digest(b"complete\n"))
        );
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    struct Counted {
        reader: Cursor<Vec<u8>>,
        read: u64,
    }
    impl Read for Counted {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.reader.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }
    impl Seek for Counted {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.reader.seek(pos)
        }
    }
    #[test]
    fn old_prefix_and_full_hash_share_one_streaming_pass() {
        let bytes = vec![b'x'; 200_000];
        let mut reader = Counted {
            reader: Cursor::new(bytes.clone()),
            read: 0,
        };
        let (full, prefix) = hash_prefix(&mut reader, 200_000, Some(170_000)).unwrap();
        assert_eq!(reader.read, 200_000);
        assert_eq!(full, <[u8; 32]>::from(Sha256::digest(&bytes)));
        assert_eq!(
            prefix,
            Some(<[u8; 32]>::from(Sha256::digest(&bytes[..170_000])))
        );
    }
}
