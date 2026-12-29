//! The sessions held for a move to another machine, one file each, and the
//! gate every start of a session passes.
//!
//! A hold is a file in the state folder named for the session's token. While
//! the file is there nothing starts the session, whichever process of Chord
//! on this machine is asked, the daemon included. A file that cannot be
//! read, damaged or written by a later version, holds back the session it is
//! named for and no other.
#![cfg_attr(target_env = "musl", allow(dead_code))]

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const MOVING: &str = "This session is moving.";

/// A session held for a move.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Mark {
    pub token: String,
    pub claim: String,
    pub target: String,
    pub conversation: String,
    pub account: String,
    pub source: String,
    pub queue: Vec<Value>,
    /// The machine that claimed the session, once the account named it. The
    /// queue is settled then, and the mark only stands until the move is
    /// listed among those that went elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// The machine that claimed the session deleted its record. The account
    /// says nothing of the move any more, so the mark stands until the
    /// session is back here, with the queue it held, which is not sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

/// The messages that wait for a session's next start here.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Queue {
    /// The claims made here whose messages were taken in, so that none is
    /// taken in twice.
    #[serde(default)]
    pub claims: Vec<String>,
    #[serde(default)]
    pub messages: Vec<Value>,
}

/// The most claims a queue names.
const CLAIMS_MOST: usize = 32;

fn folder(home: &Path) -> PathBuf {
    crate::home::dir(home).join("moving")
}

pub(crate) fn file(home: &Path, token: &str) -> PathBuf {
    let digest: String = Sha256::digest(token.trim().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    folder(home).join(format!("{digest}.json"))
}

/// Refuses a session held for a move.
pub(crate) fn check(home: &Path, token: &str) -> Result<(), String> {
    if file(home, token).try_exists().map_err(|e| e.to_string())? {
        return Err(MOVING.into());
    }
    Ok(())
}

/// Refuses a conversation whose session is held for a move. A mark that
/// does not read names no conversation, so its session is found by token.
pub(crate) fn check_conversation(home: &Path, conversation: &str) -> Result<(), String> {
    if marks(home).iter().any(|m| m.conversation == conversation) {
        return Err(MOVING.into());
    }
    Ok(())
}

/// Refuses a session whose move here the account has not confirmed. It
/// stands in the runs that wait until its claim is answered and its queue
/// taken in.
pub(crate) fn check_claimed(home: &Path, token: &str) -> Result<(), String> {
    let Ok(bytes) = std::fs::read(crate::home::dir(home).join("continuing.json")) else {
        return Ok(());
    };
    let runs: serde_json::Map<String, Value> = serde_json::from_slice(&bytes).unwrap_or_default();
    let Some(claim) = runs
        .get(token)
        .and_then(|run| run["continued"]["transfer"]["id"].as_str())
    else {
        return Ok(());
    };
    if took_in(home, token, claim)? {
        return Ok(());
    }
    Err("The move is waiting for the account.".into())
}

/// The file in the state folder of the moves here that have not gone on
/// yet, by token.
pub(crate) const MOVED_HERE: &str = "moved-here.json";

/// The file beside [`MOVED_HERE`] of the moves here that brought messages,
/// which are not undone.
pub(crate) const STAYS_HERE: &str = "stays-here.json";

/// The claim an entry of [`MOVED_HERE`] moved here under, where its machine
/// offered it under one.
pub(crate) fn claim_of(entry: &Value) -> Option<&str> {
    entry["continued"]["transfer"]["id"].as_str()
}

/// Whether an entry of [`MOVED_HERE`] is of a session on its way back to
/// the machine it came from, or back there with no window told yet.
pub(crate) fn returning(entry: &Value) -> bool {
    entry["goingBack"] == true
}

/// Whether an entry is of a session that brought messages, which is not
/// moved back and is kept in [`STAYS_HERE`].
pub(crate) fn stays(entry: &Value) -> bool {
    entry["stays"] == true
}

/// Whether the account may have the session of an entry of [`MOVED_HERE`]
/// back where it came from: the write that says so was sent.
pub(crate) fn asked_back(entry: &Value) -> bool {
    entry["asked"] == true
}

/// How the way back of an entry of [`MOVED_HERE`] ended, kept until a
/// window was told.
pub(crate) fn went_back(entry: &Value) -> Option<&Value> {
    entry.get("went")
}

/// Why a session on its way back takes no start and no message here.
pub(crate) fn returning_words(entry: &Value) -> String {
    let machine = entry["continued"]["machine"]
        .as_str()
        .unwrap_or("another machine");
    format!(
        "The session is going back to {machine}. It cannot go on here until your account answers."
    )
}

/// Refuses a session on its way back to the machine it came from, found by
/// its token or its conversation. The account may have it there already.
pub(crate) fn check_returning(
    home: &Path,
    token: Option<&str>,
    conversation: Option<&str>,
) -> Result<(), String> {
    let Ok(bytes) = std::fs::read(crate::home::dir(home).join(MOVED_HERE)) else {
        return Ok(());
    };
    let all: serde_json::Map<String, Value> = serde_json::from_slice(&bytes).unwrap_or_default();
    all.iter()
        .find(|(held, entry)| {
            returning(entry)
                && (token == Some(held.as_str())
                    || conversation.is_some()
                        && entry["continued"]["placed"]["session"].as_str() == conversation)
        })
        .map_or(Ok(()), |(_, entry)| Err(returning_words(entry)))
}

/// Whether the account's answer about the session's home is still waited
/// for: to a claim of it made here, or to giving it back. The account may
/// name either machine already, so its record stays. Runs that cannot be
/// read may hold one.
pub(crate) fn claim_waits(home: &Path, token: &str) -> bool {
    if check_returning(home, Some(token), None).is_err() {
        return true;
    }
    let bytes = match std::fs::read(crate::home::dir(home).join("continuing.json")) {
        Ok(bytes) => bytes,
        Err(e) => return e.kind() != std::io::ErrorKind::NotFound,
    };
    let Ok(runs) = serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes) else {
        return true;
    };
    runs.get(token).is_some_and(|run| {
        !run["continued"]["transfer"]["id"]
            .as_str()
            .is_some_and(|claim| took_in(home, token, claim).unwrap_or(false))
    })
}

pub(crate) fn read(home: &Path, token: &str) -> Result<Option<Mark>, String> {
    let path = file(home, token);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("The record of this move cannot be read, so the session stays held. It is in {} ({e}).", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

pub(crate) fn save(home: &Path, mark: &Mark) -> Result<(), String> {
    let text = serde_json::to_string(mark).map_err(|e| e.to_string())?;
    crate::kept_asks::write_own(&file(home, &mark.token), &text)
}

/// Every mark that reads.
pub(crate) fn marks(home: &Path) -> Vec<Mark> {
    std::fs::read_dir(folder(home))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .filter_map(|path| {
            let mark: Mark = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            (file(home, &mark.token) == path).then_some(mark)
        })
        .collect()
}

fn queue_file(home: &Path, token: &str) -> PathBuf {
    file(home, token).with_extension("queue")
}

pub(crate) fn queue(home: &Path, token: &str) -> Result<Queue, String> {
    let path = queue_file(home, token);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            format!(
                "The messages waiting for this session cannot be read. They are in {} ({e}).",
                path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Queue::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_queue(home: &Path, token: &str, queue: &Queue) -> Result<(), String> {
    let path = queue_file(home, token);
    if queue.claims.is_empty() && queue.messages.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let data = serde_json::to_string(queue).map_err(|e| e.to_string())?;
    crate::kept_asks::write_own(&path, &data)
}

/// The messages that wait for the session's next start here.
pub(crate) fn queued(home: &Path, token: &str) -> Result<Vec<Value>, String> {
    queue(home, token).map(|queue| queue.messages)
}

/// Puts `messages` in place of those that wait.
pub(crate) fn save_queue(home: &Path, token: &str, messages: &[Value]) -> Result<(), String> {
    let queue = Queue {
        messages: messages.to_vec(),
        ..queue(home, token)?
    };
    write_queue(home, token, &queue)
}

/// `first` and then those of `then` it does not hold, by message id.
pub(crate) fn joined(first: &[Value], then: &[Value]) -> Vec<Value> {
    let mut all = first.to_vec();
    for message in then {
        if !holds(&all, message) {
            all.push(message.clone());
        }
    }
    all
}

fn holds(messages: &[Value], message: &Value) -> bool {
    messages
        .iter()
        .any(|held| held["message"] == message["message"])
}

/// Whether the messages of the claim `claim` were taken in here.
pub(crate) fn took_in(home: &Path, token: &str, claim: &str) -> Result<bool, String> {
    Ok(queue(home, token)?.claims.iter().any(|held| held == claim))
}

/// Takes in the messages a claim made here brought, once for each claim.
pub(crate) fn take_in(
    home: &Path,
    token: &str,
    claim: &str,
    messages: &[Value],
) -> Result<(), String> {
    let mut queue = queue(home, token)?;
    if queue.claims.iter().any(|held| held == claim) {
        return Ok(());
    }
    queue.messages = joined(&queue.messages, messages);
    queue.claims.push(claim.to_string());
    let over = queue.claims.len().saturating_sub(CLAIMS_MOST);
    queue.claims.drain(..over);
    write_queue(home, token, &queue)
}

/// Results are durable before the claim is acknowledged. A retry of an
/// acknowledged claim must not put a consumed result back.
pub(crate) fn take_transfer(
    home: &Path,
    token: &str,
    harness: &str,
    conversation: &str,
    claim: &str,
    queue: &[Value],
) -> Result<(), String> {
    if took_in(home, token, claim)? {
        return Ok(());
    }
    let (results, messages): (Vec<_>, Vec<_>) =
        queue.iter().cloned().partition(crate::acp::results::result);
    crate::acp::results::import(
        &crate::acp::results::file(home, harness, conversation),
        &results,
    )?;
    take_in(home, token, claim, &messages)
}

/// Settles the messages a mark holds: those that went with a claim no
/// longer wait here, and the others wait for the next start here. Done
/// again it changes nothing.
pub(crate) fn settle_queue(home: &Path, mark: &Mark, carried: bool) -> Result<(), String> {
    if mark.queue.is_empty() {
        return Ok(());
    }
    let mut queue = queue(home, &mark.token)?;
    if let Some(harness) = mark.extra.get("resultsHarness").and_then(Value::as_str) {
        use crate::acp::results;
        let path = results::file(home, harness, &mark.conversation);
        if carried {
            let takes = mark.extra.get("takesCommandResults") == Some(&Value::Bool(true));
            results::moved(&path, &mark.queue, takes)?;
        } else {
            let saved: Vec<_> = mark
                .queue
                .iter()
                .filter(|e| results::result(e))
                .cloned()
                .collect();
            results::import(&path, &saved)?;
        }
    }
    if carried {
        queue.messages.retain(|held| !holds(&mark.queue, held));
    } else {
        queue.messages = joined(&mark.queue, &queue.messages);
        queue.messages.retain(|e| !crate::acp::results::result(e));
    }
    write_queue(home, &mark.token, &queue)
}

pub(crate) fn remove(home: &Path, token: &str) -> Result<(), String> {
    match std::fs::remove_file(file(home, token)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(all(test, unix))]
pub(crate) fn mark_for_test(home: &Path, token: &str) {
    save(
        home,
        &Mark {
            token: token.into(),
            claim: "in progress".into(),
            target: "there".into(),
            conversation: "held-conversation".into(),
            account: "account".into(),
            source: "here".into(),
            queue: vec![],
            left: None,
            deleted: false,
            extra: Default::default(),
        },
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_that_does_not_read_holds_only_its_own_session() {
        let home = crate::scratch::Scratch::new("held-moves-damaged");
        save(
            &home,
            &Mark {
                token: "held".into(),
                claim: "claim".into(),
                target: "there".into(),
                conversation: "held-conversation".into(),
                account: "account".into(),
                source: "here".into(),
                queue: vec![],
                left: None,
                deleted: false,
                extra: Default::default(),
            },
        )
        .unwrap();
        std::fs::write(file(&home, "damaged"), "{").unwrap();
        assert!(check(&home, "damaged").is_err());
        assert!(check(&home, "other").is_ok());
        assert!(check_conversation(&home, "other-conversation").is_ok());
        assert!(check_conversation(&home, "held-conversation").is_err());
        assert_eq!(marks(&home).len(), 1);
        let why = read(&home, "damaged").err().unwrap();
        assert!(why.contains(&file(&home, "damaged").display().to_string()));
    }
}
