//! One complete encrypted export per move.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::streams::{fetch_stream, upload_sealed, FetchError};
use super::Inner;
use crate::account_crypto::envelope::SegmentPlace;
use crate::account_sync::moving::{Carrying, Earlier, MoveNotes};
use crate::account_sync::Engine;
use crate::carry::{self, CarryCtx, Content, Entry, Growth, Origin, Platform, TakenOut};

const FRAME_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

pub(super) struct Upload<'a> {
    pub stream: crate::account_crypto::wire::Id,
    pub notes: Option<crate::account_crypto::wire::Id>,
    pub arrival_details: bool,
    pub work_bytes: u64,
    pub active: &'a dyn Fn() -> bool,
}

/// A pending briefing belongs to the earlier conversation. The destination
/// rebuilds it with local note numbers and the path of the placed transcript.
fn with_conversation<T>(
    inner: &Inner,
    row: &super::SessionRow,
    use_found: impl FnOnce(
        &dyn carry::Carry,
        &CarryCtx,
        carry::Conversation,
        Option<Earlier>,
    ) -> Result<T, String>,
) -> Result<T, String> {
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
    let folder = Path::new(row.cwd.as_deref().unwrap_or(&row.project));
    let find = |id: &str| match carry.conversation(&ctx, id, folder) {
        Ok(found) => Ok(Some(found)),
        Err(carry::Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error.to_string()),
    };
    let mut history = None;
    let mut seen = BTreeSet::new();
    let mut id = session.to_owned();
    let mut earlier = None;
    let mut fallback = None;
    while seen.insert(id.clone()) {
        let pending = match crate::briefings::load(&inner.home, &row.token, &id) {
            Some(state) => state.message.is_none().then_some(state.from),
            None if id == session => row.briefing_from.clone(),
            None => None,
        }
        .filter(|from| from != &id);
        if let Some(found) = find(&id)? {
            if pending.is_none() {
                return use_found(carry, &ctx, found, earlier);
            }
            // A command may be all that remains after the parent was lost.
            fallback.get_or_insert((found, earlier));
            earlier = Some(Earlier::Command);
        }
        if history.is_none() {
            let store =
                crate::session_store::SessionStore::new(&inner.home, inner.sink.clone()).get()?;
            if store.unreadable {
                return Err("The session history could not be checked.".into());
            }
            history = Some(store.data);
        }
        let data = history.as_ref().unwrap();
        let from = if let Some(from) = pending {
            earlier.get_or_insert(Earlier::Briefing);
            from
        } else if let Some(from) = data
            .continuations
            .get(&id)
            .and_then(|link| link.from.clone())
        {
            earlier = Some(Earlier::Missing);
            from
        } else {
            break;
        };
        if data.quarantined.contains(&from) {
            break;
        }
        id = from;
    }
    if let Some((found, reason)) = fallback {
        return use_found(carry, &ctx, found, reason);
    }
    Err("No stored conversation was found for this session.".into())
}

pub(super) fn check(inner: &Inner, row: &super::SessionRow) -> Result<(), String> {
    with_conversation(inner, row, |_, _, _, _| Ok(()))
}

pub(super) fn for_move(
    inner: &Inner,
    engine: &Engine,
    row: &super::SessionRow,
    identity: crate::project::ProjectIdentity,
    worktree: Option<String>,
    upload: Upload<'_>,
) -> Result<(serde_json::Value, crate::account_sync::moving::Details), String> {
    let (conversation, taken, version, earlier) =
        with_conversation(inner, row, |carry, ctx, conversation, earlier| {
            let taken = carry
                .take_out(ctx, &conversation)
                .map_err(|e| e.to_string())?;
            let version = carry.version(ctx).map_err(|e| e.to_string())?;
            Ok((conversation, taken, version, earlier))
        })?;
    let folder = row.cwd.clone().unwrap_or_else(|| row.project.clone());
    let origin = Origin {
        project_root: row.project.clone(),
        folder,
        home: inner.home.to_string_lossy().into(),
        platform: Platform::current(),
    };
    let stream = upload.stream;
    let (parts, used) = transfer(engine, &taken, upload.active, stream, upload.work_bytes)
        .map_err(|error| {
            format!(
                "Could not upload the final conversation. {}",
                error.reason()
            )
        })?;
    let details = crate::account_sync::moving::Details {
        earlier: earlier.filter(|_| upload.arrival_details),
        notes: upload
            .notes
            .filter(|_| inner.settings.load().settings.notes_on)
            .map(|id| {
                send_notes(inner, engine, &row.token, id, used, upload.active)
                    .unwrap_or(MoveNotes::Unavailable)
            }),
        identity,
        worktree,
        harness: row.harness.clone(),
        account: row.harness_account.clone(),
        conversation,
        version,
        origin,
        title: row.title.clone(),
    };
    let head = crate::account_crypto::envelope::transcript_head(&stream, parts.clone());
    let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
    Ok((
        serde_json::json!({"id":stream,"head":hex,"seq":parts.last().map_or(0,|p|p.0)}),
        details,
    ))
}

#[derive(Debug)]
pub(super) enum Failure {
    TooLarge,
    Read,
    Reason(String),
}
impl Failure {
    fn reason(self) -> String {
        match self {
            Self::TooLarge => {
                "The conversation and work together exceed the account’s storage limit.".into()
            }
            Self::Read => "The conversation could not be read or changed while being read.".into(),
            Self::Reason(reason) => reason,
        }
    }

    fn because(error: impl std::fmt::Display) -> Self {
        Self::Reason(error.to_string())
    }
}
impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::because(error)
    }
}
impl From<carry::Error> for Failure {
    fn from(error: carry::Error) -> Self {
        Self::because(error)
    }
}

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

fn open<'a>(taken: &TakenOut, entry: &'a Entry) -> Result<(Box<dyn ReadSeek + 'a>, u64), Failure> {
    match &entry.content {
        Content::File => {
            let file = carry::open_regular_under(&taken.root, &entry.path)?;
            let meta = file.metadata()?;

            Ok((Box::new(file), meta.len()))
        }
        Content::Bytes(bytes) => Ok((Box::new(Cursor::new(bytes.as_slice())), bytes.len() as u64)),
    }
}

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

fn send_notes(
    inner: &Inner,
    engine: &Engine,
    token: &str,
    id: crate::account_crypto::wire::Id,
    used: u64,
    active: &dyn Fn() -> bool,
) -> Option<MoveNotes> {
    let notes = crate::notes::Notes::existing(&inner.home)
        .ok()??
        .snapshot(token)
        .ok()?;
    let taken = TakenOut {
        root: inner.home.clone(),
        entries: vec![Entry {
            path: carry::RelativePath::new("notes.json").ok()?,
            growth: Growth::Replace,
            content: Content::Bytes(serde_json::to_vec(&notes).ok()?),
        }],
    };
    let (parts, _) = match transfer(engine, &taken, active, id, used) {
        Ok(result) => result,
        Err(Failure::TooLarge) => return Some(MoveNotes::TooLarge),
        Err(_) => return None,
    };
    let head = crate::account_crypto::envelope::transcript_head(&id, parts);
    Some(MoveNotes::Stream {
        id: id.to_string(),
        head: head.iter().map(|b| format!("{b:02x}")).collect(),
    })
}

pub(super) fn fetch_notes(engine: &Engine, notes: &MoveNotes) -> Option<crate::notes::Snapshot> {
    let MoveNotes::Stream { id, head } = notes else {
        return None;
    };
    let archives = fetch_stream(
        engine.api(),
        &engine.epoch_keys().ok()?,
        &engine.account_id(),
        &id.parse().ok()?,
        head,
        CONVERSATION_MOST,
        &|_, _| false,
    )
    .ok()?;
    let files = unpack(&archives).ok()?;
    serde_json::from_slice(&files.first()?.bytes).ok()
}

type Parts = Vec<(u32, [u8; 32])>;

pub(super) fn transfer(
    engine: &Engine,
    taken: &TakenOut,
    active: &dyn Fn() -> bool,
    stream: crate::account_crypto::wire::Id,
    work_bytes: u64,
) -> Result<(Parts, u64), Failure> {
    if taken.entries.is_empty() || taken.entries.len() > MAX_ENTRIES {
        return Err(Failure::Read);
    }
    let keys = engine.epoch_keys().map_err(Failure::because)?;
    let account = engine.account_id();
    let limit = engine
        .api()
        .account()
        .map_err(Failure::because)?
        .limits
        .storage_bytes;
    let place = |seq| SegmentPlace {
        account: &account,
        session: &stream,
        seq,
        base: true,
    };
    // Spool only ciphertext. This bounds memory and measures the exact export
    // before either stream can evict the other.
    let mut spool = tempfile::tempfile()?;
    let mut sizes = Vec::new();
    let mut bytes = work_bytes;
    let mut frame = Vec::new();
    let mut emit = |frame: &mut Vec<u8>| -> Result<(), Failure> {
        if !active() {
            return Err(Failure::Reason("The move was taken back.".into()));
        }
        let compressed = crate::stream_bytes::compress(&mut frame.as_slice(), frame.len() as u64)?;
        let sealed = crate::account_crypto::envelope::seal_compressed_segment(
            &keys,
            &place(sizes.len() as u32 + 1),
            &compressed,
        )
        .map_err(|_| Failure::Reason("Could not encrypt the conversation.".into()))?;
        bytes = bytes.saturating_add(sealed.len() as u64);
        if bytes > limit {
            return Err(Failure::TooLarge);
        }
        spool.write_all(&sealed)?;
        sizes.push(sealed.len());
        frame.clear();
        Ok(())
    };
    let mut paths = BTreeSet::new();
    for entry in &taken.entries {
        if !paths.insert(entry.path.as_str().to_lowercase()) {
            return Err(Failure::Read);
        }
        let (mut reader, length) = open(taken, entry)?;
        let length = if entry.growth == Growth::Append && entry.path.as_str().ends_with(".jsonl") {
            line_bound(&mut *reader, length)?
        } else {
            length
        };
        let hash = hash_range(&mut *reader, 0, length)?;
        let mut offset = 0;
        reader.seek(SeekFrom::Start(offset))?;
        loop {
            if frame.len() + 8192 >= FRAME_BYTES {
                emit(&mut frame)?;
            }
            let count = (length - offset).min((FRAME_BYTES - frame.len() - 8192) as u64) as usize;
            let header = FrameHeader {
                format: FRAME_FORMAT,
                path: entry.path.as_str().to_string(),
                growth: entry.growth,
                offset,
                length: count as u64,
                size: length,
            };
            put_header(&mut frame, &header)?;
            let start = frame.len();
            frame.resize(start + count, 0);
            reader.read_exact(&mut frame[start..])?;
            offset += count as u64;
            if offset == length {
                break;
            }
        }
        // Catch truncation/rewrite while reading without rejecting concurrent
        // appends beyond the recorded bound.
        if hash_range(&mut *reader, 0, length)? != hash {
            return Err(Failure::Read);
        }
    }
    if !frame.is_empty() {
        emit(&mut frame)?;
    }
    spool.rewind()?;
    let _lease = engine.lease_stream(stream).map_err(Failure::because)?;
    let mut parts = Vec::new();
    for (index, &size) in sizes.iter().enumerate() {
        if !active() {
            return Err(Failure::Reason("The move was taken back.".into()));
        }
        frame.resize(size, 0);
        spool.read_exact(&mut frame)?;
        let seq = index as u32 + 1;
        let (sha, _) = upload_sealed(
            engine.api(),
            &keys,
            place(seq),
            index + 1 < sizes.len(),
            &frame,
        )
        .map_err(Failure::because)?;
        parts.push((seq, sha));
    }
    Ok((parts, bytes))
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
