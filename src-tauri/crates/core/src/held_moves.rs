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
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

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
/// stands in the runs that wait until its claim is answered.
pub(crate) fn check_claimed(home: &Path, token: &str) -> Result<(), String> {
    let Ok(bytes) = std::fs::read(crate::home::dir(home).join("continuing.json")) else {
        return Ok(());
    };
    let runs: serde_json::Map<String, Value> = serde_json::from_slice(&bytes).unwrap_or_default();
    let waits = runs
        .get(token)
        .is_some_and(|run| run["continued"]["transfer"]["id"].is_string());
    if waits {
        return Err("The move is waiting for the account.".into());
    }
    Ok(())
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
    crate::hook::write_whole_at(&file(home, &mark.token), &text, None).map(|_| ())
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

pub(crate) fn save_queue(home: &Path, token: &str, queue: &[Value]) -> Result<(), String> {
    let data = serde_json::to_string(queue).map_err(|e| e.to_string())?;
    crate::hook::write_whole_at(&queue_file(home, token), &data, None).map(|_| ())
}

pub(crate) fn queued(home: &Path, token: &str) -> Result<Vec<Value>, String> {
    let path = queue_file(home, token);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("{}: {e}", path.display())),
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
