//! Durable local checkpoints and atomic publication of conversation heads.

use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::BTreeMap;

use super::items;
use super::kinds;
use super::sessions::{project_syncs, stamp};
use super::state::State;
use super::{Engine, Error};
use crate::account_crypto::wire::Id;
use crate::carry::{Conversation, Growth, Origin, Version};

/// The exact prefix of a file represented by the published stream head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCursor {
    pub length: u64,
    #[serde(default)]
    pub observed_length: u64,
    pub sha256: [u8; 32],
    pub growth: Growth,
    /// A size and modification-time hint; correctness uses the prefix hash.
    pub signature: String,
}

/// Local state survives restarts, including an unfinished append transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checkpoint {
    pub source: String,
    pub stream: Option<Id>,
    pub parts: Vec<(u32, [u8; 32])>,
    pub bytes: u64,
    pub files: BTreeMap<String, FileCursor>,
    /// Set before touching the server; a restart replaces the unfinished run
    /// on a fresh stream rather than appending behind unknown segments.
    pub interrupted: bool,
    pub checked_at: Option<u64>,
    pub last_turn: Option<u64>,
    pub was_running: bool,
    pub retry_at: u64,
    pub failures: u32,
}

fn eligible(state: &State, id: &str, device: Id, project: &str, ids: &items::Ids) -> bool {
    super::engine::switched_on(state, kinds::Part::Sessions)
        && project_syncs(state, ids, project)
        && state.mirror(kinds::SESSION.kind, id).is_some_and(|m| {
            !m.gone
                && !m.deleting
                && !m.held_newer()
                && m.body.fields.get("home").and_then(|e| e.value.as_str())
                    == Some(device.to_string().as_str())
                && m.body.fields.get("project").and_then(|e| e.value.as_str()) == Some(project)
        })
}

impl Engine {
    /// Reads a local checkpoint only for a live session of a synced project.
    pub fn conversation_checkpoint(
        &self,
        token: &str,
    ) -> Result<Option<(String, Checkpoint)>, Error> {
        Ok(self.conversation_checkpoints(&[token])?.remove(token))
    }

    /// Reads the mirror once for a batch, so many idle sessions cost one
    /// state-file read rather than one per row on every record pass.
    pub fn conversation_checkpoints(
        &self,
        tokens: &[&str],
    ) -> Result<BTreeMap<String, (String, Checkpoint)>, Error> {
        let ids = self.ids()?;
        let device = self.this_device()?;
        let state = self.folder.peek()?;
        let mut found = BTreeMap::new();
        for token in tokens {
            let id = ids.id(&kinds::SESSION, token);
            let Some(project) = state
                .mirror(kinds::SESSION.kind, &id)
                .and_then(|m| m.body.fields.get("project"))
                .and_then(|e| e.value.as_str())
            else {
                continue;
            };
            if eligible(&state, &id, device, project, &ids) {
                found.insert(
                    (*token).into(),
                    (
                        project.into(),
                        state.conversations.get(&id).cloned().unwrap_or_default(),
                    ),
                );
            }
        }
        Ok(found)
    }

    /// Persists an attempt before any segment can leave the machine. A fresh
    /// stream is queued for cleanup until publication adopts it.
    pub fn begin_conversation_upload(
        &self,
        token: &str,
        project: &str,
        checkpoint: &Checkpoint,
        fresh: Option<Id>,
    ) -> Result<bool, Error> {
        let ids = self.ids()?;
        let device = self.this_device()?;
        let id = ids.id(&kinds::SESSION, token);
        let mut locked = self.folder.lock()?;
        if !eligible(&locked.state, &id, device, project, &ids) {
            return Ok(false);
        }
        locked.state.conversations.insert(id, checkpoint.clone());
        if let Some(stream) = fresh {
            locked.state.pending_delete_streams.insert(stream);
        }
        locked.save()?;
        Ok(true)
    }

    /// Publishes the complete head and its cursor together. A concurrent
    /// archive or project switch cannot resurrect the session.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_conversation(
        &self,
        token: &str,
        project: &str,
        checkpoint: &Checkpoint,
        conversation: &Conversation,
        version: &Version,
        origin: &Origin,
        now: u64,
    ) -> Result<bool, Error> {
        let ids = self.ids()?;
        let device = self.this_device()?;
        let id = ids.id(&kinds::SESSION, token);
        let mut locked = self.folder.lock()?;
        if !eligible(&locked.state, &id, device, project, &ids) {
            return Ok(false);
        }
        let old = locked.state.conversations.get(&id).and_then(|c| c.stream);
        let mut fields = Map::new();
        fields.insert(
            "conversation".into(),
            serde_json::to_value(conversation).unwrap(),
        );
        fields.insert(
            "harness_version".into(),
            serde_json::to_value(version).unwrap(),
        );
        fields.insert("origin".into(), serde_json::to_value(origin).unwrap());
        if let Some(stream) = checkpoint.stream {
            let head =
                crate::account_crypto::envelope::transcript_head(&stream, checkpoint.parts.clone());
            let head: String = head.iter().map(|b| format!("{b:02x}")).collect();
            fields.insert(
                "stream".into(),
                serde_json::json!({"id": stream, "head": head,
                "seq": checkpoint.parts.last().map(|(seq, _)| *seq).unwrap_or(0)}),
            );
            locked.state.pending_delete_streams.remove(&stream);
            locked.state.removed_streams.remove(&stream);
            if let Some(old) = old.filter(|old| *old != stream) {
                locked.state.pending_delete_streams.insert(old);
            }
        }
        stamp(&mut locked.state, &kinds::SESSION, &id, fields, device, now);
        locked.state.conversations.insert(id, checkpoint.clone());
        locked.save()?;
        Ok(true)
    }
}
