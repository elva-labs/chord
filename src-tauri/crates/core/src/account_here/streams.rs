//! Encrypted transcript stream transport shared by work and conversations.
use crate::account_api::{self, Api};
use crate::account_crypto::envelope::{
    seal_compressed_segment, segment_sha256, transcript_head, SegmentPlace,
};
use crate::account_crypto::wire::{BeginSegment, Bytes, Id};
use std::time::Duration;

pub(super) struct UploadedBase {
    pub head_hex: String,
    pub ciphertext_bytes: u64,
    pub evicted: Vec<Id>,
}

#[derive(Debug)]
pub(super) struct UploadBaseError {
    pub error: account_api::Error,
    pub touched_server: bool,
}

pub(super) fn upload_base(
    api: &Api,
    epoch_keys: &crate::account_crypto::keyring::EpochKeys,
    account: &Id,
    stream: &Id,
    start_seq: u32,
    compressed_segments: &[Vec<u8>],
) -> Result<UploadedBase, UploadBaseError> {
    let mut head_parts = Vec::new();
    let mut total_bytes = 0;
    let mut evicted = Vec::new();
    for (idx, compressed) in compressed_segments.iter().enumerate() {
        let seq = start_seq + idx as u32;
        let (sha, size, removed) = upload_segment(
            api,
            epoch_keys,
            SegmentPlace {
                account,
                session: stream,
                seq,
                base: true,
            },
            idx + 1 < compressed_segments.len(),
            compressed,
        )
        .map_err(|mut failure| {
            failure.touched_server |= idx > 0;
            failure
        })?;
        head_parts.push((seq, sha));
        total_bytes += size;
        evicted.extend(removed);
    }

    let head = transcript_head(stream, head_parts);
    let head_hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
    Ok(UploadedBase {
        head_hex,
        ciphertext_bytes: total_bytes,
        evicted,
    })
}

/// Seals and commits one bounded compressed frame on a transcript stream.
pub(super) fn upload_segment(
    api: &Api,
    keys: &crate::account_crypto::keyring::EpochKeys,
    place: SegmentPlace<'_>,
    more: bool,
    compressed: &[u8],
) -> Result<([u8; 32], u64, Vec<Id>), UploadBaseError> {
    let sealed =
        seal_compressed_segment(keys, &place, compressed).map_err(|_| UploadBaseError {
            error: account_api::Error::NotSent("could not seal stream segment"),
            touched_server: false,
        })?;
    let sha = segment_sha256(&sealed);
    let size = sealed.len() as u64;
    let begin = BeginSegment {
        seq: place.seq,
        size,
        sha256: Bytes(sha.to_vec()),
        epoch: keys.latest().epoch(),
        base: place.base,
        more,
    };
    let upload = api
        .begin_segment(place.session, &begin)
        .map_err(|error| UploadBaseError {
            error,
            touched_server: false,
        })?;
    api.upload(upload, &sealed)
        .map_err(|error| UploadBaseError {
            error,
            touched_server: true,
        })?;
    let committed = api
        .commit_segment(place.session, place.seq)
        .map_err(|error| UploadBaseError {
            error,
            touched_server: true,
        })?;
    Ok((sha, size, committed.evicted))
}

pub(super) fn random_id() -> Id {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS randomness");
    Id::from(bytes)
}

/// Exponential backoff ladder for transient snapshot and delete failures, in
/// milliseconds: 1, 2, 4, 8, then 15 minutes.
pub(super) const BACKOFF_MS: &[u64] = &[60_000, 120_000, 240_000, 480_000, 900_000];

/// Default backoff after a `429 RateLimited` without `retry_after`, in ms.
const RATE_LIMIT_DEFAULT_MS: u64 = 60_000;

pub(super) fn rate_limit_wait_ms(retry_after: Option<Duration>) -> u64 {
    match retry_after {
        Some(d) => {
            let base = u64::try_from(d.as_millis()).unwrap_or(RATE_LIMIT_DEFAULT_MS);
            // Honour at least the server's `retry_after` plus a small positive
            // jitter (0..10%) so multiple machines do not retry in lockstep.
            base.saturating_add(positive_jitter_ms(base / 10))
        }
        None => jittered_ms(RATE_LIMIT_DEFAULT_MS),
    }
}

/// Applies symmetric `±20%` jitter around `base_ms` so multiple machines do not
/// retry together.
pub(super) fn jittered_ms(base_ms: u64) -> u64 {
    if base_ms == 0 {
        return 0;
    }
    let mut raw = [0u8; 4];
    let _ = getrandom::fill(&mut raw);
    let unit = u32::from_le_bytes(raw) as f64 / (u32::MAX as f64);
    let factor = 0.8 + unit * 0.4;
    ((base_ms as f64) * factor).round().max(1.0) as u64
}

fn positive_jitter_ms(max_ms: u64) -> u64 {
    if max_ms == 0 {
        return 0;
    }
    let mut raw = [0u8; 4];
    let _ = getrandom::fill(&mut raw);
    let unit = u32::from_le_bytes(raw) as f64 / (u32::MAX as f64);
    ((max_ms as f64) * unit).round() as u64
}
