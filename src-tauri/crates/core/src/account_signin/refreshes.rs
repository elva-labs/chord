//! A local log of the refreshes of the account's tokens: for each attempt,
//! when it was made and how it ended. It holds no token, nor anything the
//! issuer sent. It is kept in the app's folder beside the account's sync
//! state, one JSON object per line, and nothing shows it.
//!
//! Each line has `at`, in milliseconds since the epoch, `outcome`, and for
//! every outcome but `save_failed`, `attempt`, which is 2 for the retry
//! made at once after an attempt that read no answer:
//!
//! - `rotated`: the issuer sent new tokens, and they are to be saved;
//! - `rotated_not_kept`: the issuer sent new tokens that are not kept, for
//!   another account or device, so the refresh token kept is spent;
//! - `save_failed`: the new tokens of the line before could not be saved,
//!   so the refresh token kept is spent;
//! - `network`: no answer was read, so the issuer may or may not have
//!   taken the refresh token;
//! - `invalid_grant`: the issuer refused the refresh token, and the
//!   machine is signed out;
//! - `refused`: the issuer refused with another OAuth error, in `code`;
//! - `status`: the issuer answered with a status that carries no answer, in
//!   `status`;
//! - `invalid`: the answer was not what the protocol says;
//! - `asleep`: no request was made, because the system is going to sleep;
//!   as attempt 2, the retry after a `network` attempt was not made.
//!
//! A log that reaches [`MOST`] bytes is moved aside to one older file,
//! which it replaces, so the two never hold more than twice that.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use super::oauth::Refusal;

/// The size from which the log is moved aside.
pub const MOST: u64 = 64 * 1024;

/// The log's file under `home`.
pub fn path(home: &Path) -> PathBuf {
    crate::home::dir(home)
        .join("account")
        .join("refreshes.jsonl")
}

/// How one attempt ended.
pub(super) enum Outcome<'a> {
    Rotated,
    NotKept,
    SaveFailed,
    Refused(&'a Refusal),
    Asleep,
}

/// Adds a line for one attempt. A log that cannot be written is left; the
/// refresh goes on without it.
pub(super) fn note(home: &Path, attempt: Option<u8>, outcome: Outcome<'_>) {
    let mut line = Map::new();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or(0);
    line.insert("at".into(), json!(at));
    if let Some(attempt) = attempt {
        line.insert("attempt".into(), json!(attempt));
    }
    let (outcome, detail) = match outcome {
        Outcome::Asleep => ("asleep", None),
        Outcome::Rotated => ("rotated", None),
        Outcome::NotKept => ("rotated_not_kept", None),
        Outcome::SaveFailed => ("save_failed", None),
        Outcome::Refused(refusal) => match refusal {
            Refusal::Network(_) => ("network", None),
            Refusal::Grant => ("invalid_grant", None),
            Refusal::Other(code) => ("refused", Some(("code", json!(code)))),
            Refusal::Status(status) => ("status", Some(("status", json!(status)))),
            Refusal::Invalid(_) => ("invalid", None),
        },
    };
    line.insert("outcome".into(), json!(outcome));
    if let Some((key, value)) = detail {
        line.insert(key.into(), value);
    }
    let _ = append(&path(home), &Value::Object(line));
}

fn append(path: &Path, line: &Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= MOST) {
        let _ = std::fs::rename(path, path.with_extension("1.jsonl"));
    }
    let mut text = line.to_string();
    text.push('\n');
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}
