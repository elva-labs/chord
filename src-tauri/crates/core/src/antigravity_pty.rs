//! What a terminal session of Antigravity CLI says that its hooks do not:
//! the conversation's id it minted, and the turns no hook marks.
//!
//! - The id. The `SessionStart` hook writes it to a file named by the
//!   session's token as the first prompt goes in, as
//!   [`crate::antigravity_install`] sets out. A thread watches for that file
//!   while the session's process runs, and tells the window the id once, as
//!   Codex's finder does. A resumed session's id is known from the start.
//!   Each watch that starts clears the files older than a day, which a
//!   session that ended before its file was read leaves behind.
//! - A permission. Started with `notifications` on, `agy` writes the OSC 9
//!   message `Antigravity CLI needs tool confirmation` when it waits on a
//!   permission or a question, and no hook fires for either. It is read
//!   from the bytes the terminal writes, and told as a permission.
//! - A cancelled turn. Escape ends a turn with no hook at all, and `agy`
//!   then writes `Antigravity CLI is ready for input`, as it does after any
//!   turn. `Stop` runs before that message, and its command has written the
//!   line by the time the message comes, so the session log is read up to
//!   it: where the last word for the conversation is a prompt and no stop
//!   or failure came after it, the turn was cut short, and a stop that
//!   says so is told.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::activity::SessionEvent;
use crate::adapter::{Watch, WatchCtx};
use crate::antigravity_install::{id_path, ids_dir, ANTIGRAVITY_INSTALLER};
use crate::installer::{Installer, LogKind};

/// The messages `agy` writes as OSC 9.
const NEEDS_CONFIRMATION: &str = "Antigravity CLI needs tool confirmation";
const READY: &str = "Antigravity CLI is ready for input";

/// How long a message still being read is held for its end: longer is
/// not one of these.
const PENDING_MOST: usize = 256;

/// How often the id's file is looked for.
const ID_EVERY: Duration = Duration::from_millis(300);

/// How old an id's file is when no watch will read it any more.
const ID_STALE: Duration = Duration::from_secs(24 * 60 * 60);

/// A session's watch: the id once known, the session log's offset, and
/// whether the conversation's last word there began a turn.
struct State {
    id: Option<String>,
    offset: u64,
    turn_open: bool,
}

/// Follows a terminal session of Antigravity CLI: looks for its id where
/// it has none yet, and gives back what the terminal's bytes are handed to.
pub fn watch(ctx: WatchCtx) -> Watch {
    let log = crate::hook::activity_path(&ctx.home);
    let state = Arc::new(Mutex::new(State {
        id: ctx.session.clone(),
        offset: std::fs::metadata(&log).map(|meta| meta.len()).unwrap_or(0),
        turn_open: false,
    }));
    clear_stale_ids(&ids_dir(&ctx.home), ID_STALE);
    if ctx.session.is_none() {
        if let Some(token) = ctx.token.clone().filter(|token| !token.trim().is_empty()) {
            let file = id_path(&ctx.home, &token);
            // What an earlier run under the same token left is not this one's.
            let _ = std::fs::remove_file(&file);
            let state = Arc::clone(&state);
            let sink = Arc::clone(&ctx.sink);
            let pty_id = ctx.pty_id.clone();
            let alive = ctx.alive;
            std::thread::spawn(move || {
                while alive() {
                    if let Some(id) = read_id(&file) {
                        let _ = std::fs::remove_file(&file);
                        state.lock().unwrap_or_else(|p| p.into_inner()).id = Some(id.clone());
                        crate::events::emit(
                            &sink,
                            crate::api::SESSION_IDENTIFIED,
                            &crate::api::SessionIdentified {
                                pty_id,
                                session_id: id,
                                title: None,
                            },
                        );
                        return;
                    }
                    std::thread::sleep(ID_EVERY);
                }
            });
        }
    }
    let mut pending: Vec<u8> = Vec::new();
    let sink = ctx.sink;
    Box::new(move |bytes| {
        for message in messages(&mut pending, bytes) {
            let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(event) = heard(&mut state, &log, &message) {
                crate::events::emit(&sink, crate::activity::SESSION_EVENT, &event);
            }
        }
    })
}

/// Removes the files in the ids folder last changed longer ago than
/// `stale`.
fn clear_stale_ids(dir: &Path, stale: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .ok()
            .filter(std::fs::Metadata::is_file)
            .and_then(|meta| meta.modified().ok())
            .and_then(|changed| changed.elapsed().ok())
            .is_some_and(|age| age > stale);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The id in the id's file, once the line is whole.
fn read_id(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let id = text.strip_suffix('\n')?.trim();
    let fit = !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    fit.then(|| id.to_string())
}

/// The OSC 9 messages whole in what has come so far, with `pending` the
/// start of one still being written, carried to the next bytes.
fn messages(pending: &mut Vec<u8>, bytes: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut text = std::mem::take(pending);
    text.extend_from_slice(bytes);
    let opener = b"\x1b]9;";
    let mut at = 0;
    while let Some(start) = find(&text[at..], opener).map(|start| at + start) {
        let body = start + opener.len();
        let end = text[body..]
            .iter()
            .position(|&b| b == 0x07 || b == 0x1b)
            .map(|end| body + end);
        match end {
            Some(end) if text[end] == 0x07 || text.get(end + 1).is_some() => {
                found.push(String::from_utf8_lossy(&text[body..end]).to_string());
                at = end + 1;
            }
            _ => {
                if text.len() - start <= PENDING_MOST {
                    *pending = text[start..].to_vec();
                }
                return found;
            }
        }
    }
    // The start of an opener may end these bytes.
    let keep = (1..opener.len())
        .rev()
        .find(|&n| text.len() >= n && text[text.len() - n..] == opener[..n]);
    if let Some(n) = keep {
        *pending = text[text.len() - n..].to_vec();
    }
    found
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// What a message says of the session, given what its log says since it
/// was last read.
fn heard(state: &mut State, log: &Path, message: &str) -> Option<SessionEvent> {
    let id = state.id.clone()?;
    let (lines, offset) = crate::activity::read_new(log, state.offset);
    state.offset = offset;
    for line in lines {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let Some((session, event)) = ANTIGRAVITY_INSTALLER.log_ids(&value) else {
            continue;
        };
        if session != id {
            continue;
        }
        match ANTIGRAVITY_INSTALLER.log_kind(event, &value) {
            Some(LogKind::Prompt) => state.turn_open = true,
            Some(LogKind::Stop | LogKind::Failed) => state.turn_open = false,
            _ => {}
        }
    }
    let event = |kind: &str, cut: bool| SessionEvent {
        automatic: false,
        session_id: id.clone(),
        kind: kind.to_string(),
        note: None,
        cut,
        error: None,
        background: Vec::new(),
        mode: None,
        model: None,
    };
    match message.trim() {
        NEEDS_CONFIRMATION => Some(event("permission", false)),
        READY if state.turn_open => {
            state.turn_open = false;
            Some(event("stop", true))
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "antigravity_pty_tests.rs"]
mod tests;
