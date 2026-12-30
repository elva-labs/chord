//! The records inside a `data` frame: what a sender writes into frames,
//! with parts for a record too large for one and zstd where it saves a
//! unit, and what a receiver reads back out of them.

use std::collections::VecDeque;
use std::io::Read;

use crate::account_crypto::relay::SEAL_OVERHEAD;
use crate::account_crypto::wire::{
    read_records, write_record, CloseReason, Compression, RecordType, FRAME_HEADER_BYTES,
    MAX_FRAME_BYTES, MAX_FRAME_RECORDS_BYTES, MAX_RECORD_BYTES, RECORD_HEADER_BYTES,
};

/// The most bytes of records one frame carries plain: a frame less its
/// header, its tag and the compression byte.
pub const FRAME_RECORDS_CAPACITY: usize = MAX_FRAME_BYTES - FRAME_HEADER_BYTES - SEAL_OVERHEAD - 1;

/// The unit IoT meters messages in.
pub const UNIT_BYTES: usize = 5120;

/// Records over this many bytes are tried compressed.
pub const COMPRESS_ABOVE: usize = 512;

const ZSTD_LEVEL: i32 = 3;

/// The largest window, as a power of two, a receiver decompresses with:
/// 2 MiB, the most zstd's level 3 uses for input of unknown size, and
/// above the 1 MiB a frame's records reach.
const ZSTD_WINDOW_LOG_MAX: u32 = 21;

/// A record a sender sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outgoing {
    /// A request or an answer of Chord's protocol, one JSON line without
    /// its newline.
    Message(String),
    /// An event of Chord's protocol, one JSON line without its newline.
    Event(String),
    /// A terminal's output, at `offset` in the terminal's stream.
    Terminal {
        terminal: String,
        offset: u64,
        bytes: Vec<u8>,
    },
}

impl Outgoing {
    /// Whether the record may wait for others to share its frame: a
    /// terminal's output and an event. A request or an answer goes at once.
    pub fn streamed(&self) -> bool {
        !matches!(self, Outgoing::Message(_))
    }

    /// The whole record, type and length included.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Outgoing::Message(line) | Outgoing::Event(line) => {
                write_record(&mut out, RecordType::Line, line.as_bytes());
            }
            Outgoing::Terminal {
                terminal,
                offset,
                bytes,
            } => {
                let id = terminal.as_bytes();
                let id_len = u32::try_from(id.len()).expect("a terminal id fits in a u32 length");
                let mut body = Vec::with_capacity(4 + id.len() + 8 + bytes.len());
                body.extend_from_slice(&id_len.to_be_bytes());
                body.extend_from_slice(id);
                body.extend_from_slice(&offset.to_be_bytes());
                body.extend_from_slice(bytes);
                write_record(&mut out, RecordType::TerminalOutput, &body);
            }
        }
        out
    }
}

/// A record a receiver read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// One JSON line of Chord's protocol, without its newline.
    Line(String),
    /// A terminal's output, at `offset` in the terminal's stream.
    Terminal {
        terminal: String,
        offset: u64,
        bytes: Vec<u8>,
    },
}

/// Gathers whole records and cuts them into the records of frames, each
/// at most [`FRAME_RECORDS_CAPACITY`] bytes. A record that does not fit in
/// what is left of a frame starts the next frame, unless it is too large
/// for any frame, when it is cut into parts that fill each frame they are
/// in, the first beginning where the records before it end.
#[derive(Debug, Default)]
pub struct Packer {
    /// Frames' records already full, oldest first.
    full: VecDeque<Vec<u8>>,
    /// The frame being filled.
    open: Vec<u8>,
}

impl Packer {
    pub fn push(&mut self, record: &[u8]) {
        if record.len() <= FRAME_RECORDS_CAPACITY {
            if self.open.len() + record.len() > FRAME_RECORDS_CAPACITY {
                self.full.push_back(std::mem::take(&mut self.open));
            }
            self.open.extend_from_slice(record);
            return;
        }
        let mut rest = record;
        while !rest.is_empty() {
            let room = FRAME_RECORDS_CAPACITY - self.open.len();
            if room <= RECORD_HEADER_BYTES {
                self.full.push_back(std::mem::take(&mut self.open));
                continue;
            }
            let take = rest.len().min(room - RECORD_HEADER_BYTES);
            let (part, after) = rest.split_at(take);
            let kind = if after.is_empty() {
                RecordType::LastPart
            } else {
                RecordType::Part
            };
            write_record(&mut self.open, kind, part);
            rest = after;
            if !rest.is_empty() {
                self.full.push_back(std::mem::take(&mut self.open));
            }
        }
    }

    /// Whether a whole frame's records wait.
    pub fn has_full(&self) -> bool {
        !self.full.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.full.is_empty() && self.open.is_empty()
    }

    /// The frames that are full, leaving the one being filled.
    pub fn take_full(&mut self) -> Vec<Vec<u8>> {
        self.full.drain(..).collect()
    }

    /// Every frame, the one being filled included.
    pub fn take_all(&mut self) -> Vec<Vec<u8>> {
        let mut frames = self.take_full();
        if !self.open.is_empty() {
            frames.push(std::mem::take(&mut self.open));
        }
        frames
    }
}

/// The units a sealed frame of `plaintext` bytes is metered as.
pub fn units(plaintext: usize) -> usize {
    (FRAME_HEADER_BYTES + plaintext + SEAL_OVERHEAD).div_ceil(UNIT_BYTES)
}

/// A frame's plaintext from its records: the compression byte, then the
/// records plain, or zstd at level 3 when the records are over 512 bytes
/// and that makes the sealed frame fewer units.
pub fn data_plaintext(records: &[u8]) -> Vec<u8> {
    if records.len() > COMPRESS_ABOVE {
        if let Ok(compressed) = zstd::bulk::compress(records, ZSTD_LEVEL) {
            if units(1 + compressed.len()) < units(1 + records.len()) {
                return with_compression(Compression::Zstd, &compressed);
            }
        }
    }
    with_compression(Compression::None, records)
}

fn with_compression(compression: Compression, bytes: &[u8]) -> Vec<u8> {
    let mut plaintext = Vec::with_capacity(1 + bytes.len());
    plaintext.push(compression.to_byte());
    plaintext.extend_from_slice(bytes);
    plaintext
}

/// Reads frames' plaintexts in counter order and gives back the records in
/// them, joining parts. Fails with the reason the session closes for.
#[derive(Debug, Default)]
pub struct Unpacker {
    /// The parts of a record so far, while one is being joined.
    joining: Option<Vec<u8>>,
}

impl Unpacker {
    pub fn read(&mut self, plaintext: &[u8]) -> Result<Vec<Incoming>, CloseReason> {
        self.read_with(plaintext, None)
    }

    pub(super) fn read_with(
        &mut self,
        plaintext: &[u8],
        mut direct: Option<&mut Option<super::direct::records::Record>>,
    ) -> Result<Vec<Incoming>, CloseReason> {
        let (&compression, rest) = plaintext.split_first().ok_or(CloseReason::Unreadable)?;
        let decompressed;
        let records = match Compression::from_byte(compression) {
            Some(Compression::None) => rest,
            Some(Compression::Zstd) => {
                decompressed = decompress(rest)?;
                &decompressed[..]
            }
            None => return Err(CloseReason::Unreadable),
        };
        if records.len() > MAX_FRAME_RECORDS_BYTES {
            return Err(CloseReason::TooLarge);
        }
        let mut incoming = Vec::new();
        for record in read_records(records) {
            let record = record.map_err(|_| CloseReason::Unreadable)?;
            match (self.joining.as_mut(), record.kind) {
                (Some(joined), RecordType::Part) => {
                    append_part(joined, record.bytes)?;
                }
                (Some(_), RecordType::LastPart) => {
                    let mut joined = self.joining.take().expect("a record is being joined");
                    append_part(&mut joined, record.bytes)?;
                    incoming.extend(read_joined(&joined)?);
                }
                (Some(_), _) => return Err(CloseReason::Unreadable),
                (None, RecordType::Part) => {
                    let mut joined = Vec::new();
                    append_part(&mut joined, record.bytes)?;
                    self.joining = Some(joined);
                }
                (None, RecordType::LastPart) => return Err(CloseReason::Unreadable),
                (None, RecordType::Direct) => {
                    if let Some(slot) = direct.as_deref_mut() {
                        if let Some(record) = super::direct::records::Record::decode(record) {
                            *slot = Some(record);
                        }
                    }
                }
                (None, kind) => incoming.extend(read_record(kind, record.bytes)?),
            }
        }
        Ok(incoming)
    }
}

fn append_part(joined: &mut Vec<u8>, part: &[u8]) -> Result<(), CloseReason> {
    if joined.len() + part.len() > MAX_RECORD_BYTES {
        return Err(CloseReason::TooLarge);
    }
    joined.extend_from_slice(part);
    Ok(())
}

/// Decompresses one zstd frame, refusing more than a frame's records may
/// hold, and a frame whose window is larger than level 3 ever uses, since
/// the decoder allocates the window the frame declares before it has
/// decoded anything.
fn decompress(compressed: &[u8]) -> Result<Vec<u8>, CloseReason> {
    let mut decoder =
        zstd::stream::read::Decoder::new(compressed).map_err(|_| CloseReason::Unreadable)?;
    decoder
        .window_log_max(ZSTD_WINDOW_LOG_MAX)
        .map_err(|_| CloseReason::Unreadable)?;
    let limit = u64::try_from(MAX_FRAME_RECORDS_BYTES).expect("1 MiB fits in a u64") + 1;
    let mut out = Vec::new();
    decoder
        .single_frame()
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|_| CloseReason::Unreadable)?;
    if out.len() > MAX_FRAME_RECORDS_BYTES {
        return Err(CloseReason::TooLarge);
    }
    Ok(out)
}

/// The one record the parts joined into. Parts do not nest.
fn read_joined(joined: &[u8]) -> Result<Option<Incoming>, CloseReason> {
    let mut records = read_records(joined);
    let record = records
        .next()
        .ok_or(CloseReason::Unreadable)?
        .map_err(|_| CloseReason::Unreadable)?;
    if records.next().is_some() {
        return Err(CloseReason::Unreadable);
    }
    match record.kind {
        RecordType::Part | RecordType::LastPart => Err(CloseReason::Unreadable),
        kind => read_record(kind, record.bytes),
    }
}

/// A whole record; `None` for a type this Chord does not know, which is
/// skipped.
fn read_record(kind: RecordType, bytes: &[u8]) -> Result<Option<Incoming>, CloseReason> {
    match kind {
        RecordType::Line => {
            let line = std::str::from_utf8(bytes).map_err(|_| CloseReason::Unreadable)?;
            Ok(Some(Incoming::Line(line.to_owned())))
        }
        RecordType::TerminalOutput => read_terminal(bytes).map(Some),
        _ => Ok(None),
    }
}

fn read_terminal(bytes: &[u8]) -> Result<Incoming, CloseReason> {
    let (len, rest) = bytes
        .split_first_chunk::<4>()
        .ok_or(CloseReason::Unreadable)?;
    let len = usize::try_from(u32::from_be_bytes(*len)).map_err(|_| CloseReason::Unreadable)?;
    if rest.len() < len {
        return Err(CloseReason::Unreadable);
    }
    let (id, rest) = rest.split_at(len);
    let (offset, output) = rest
        .split_first_chunk::<8>()
        .ok_or(CloseReason::Unreadable)?;
    let terminal = std::str::from_utf8(id).map_err(|_| CloseReason::Unreadable)?;
    Ok(Incoming::Terminal {
        terminal: terminal.to_owned(),
        offset: u64::from_be_bytes(*offset),
        bytes: output.to_vec(),
    })
}
