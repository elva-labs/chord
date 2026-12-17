//! Durable local checkpoints and atomic publication of conversation heads.

use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::collections::BTreeMap;

use super::items;
use super::kinds;
use super::projects;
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
    #[serde(with = "digest")]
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
    #[serde(with = "parts")]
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
    /// The requests waiting on the user published with the head, as
    /// written out.
    pub asks: String,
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
                && m.body
                    .fields
                    .get("project")
                    .and_then(|e| e.value.as_str())
                    .is_some_and(|held| projects::same(state, ids, held, project))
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

    /// Publishes the complete head and its cursor together, with `asks`, the
    /// requests the conversation waits on the user for (see
    /// [`crate::kept_asks::carried`]); none clears them. A concurrent
    /// archive or project switch cannot resurrect the session. None means the
    /// session is no longer eligible; Some says whether record fields changed
    /// and the sync runner needs waking.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_conversation(
        &self,
        token: &str,
        project: &str,
        checkpoint: &Checkpoint,
        conversation: &Conversation,
        version: &Version,
        origin: &Origin,
        asks: &[serde_json::Value],
        now: u64,
    ) -> Result<Option<bool>, Error> {
        let ids = self.ids()?;
        let device = self.this_device()?;
        let id = ids.id(&kinds::SESSION, token);
        let mut locked = self.folder.lock()?;
        if !eligible(&locked.state, &id, device, project, &ids) {
            return Ok(None);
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
            locked.state.keep_stream(&stream);
            locked.state.removed_streams.remove(&stream);
            if let Some(old) = old.filter(|old| *old != stream) {
                locked.state.pending_delete_streams.insert(old);
            }
        }
        let asks = fitting(&locked.state, &id, &fields, device, asks);
        fields.insert(
            "asks".into(),
            if asks.is_empty() {
                serde_json::Value::Null
            } else {
                serde_json::Value::Array(asks.to_vec())
            },
        );
        let changed = stamp(&mut locked.state, &kinds::SESSION, &id, fields, device, now);
        locked.state.conversations.insert(id, checkpoint.clone());
        locked.save()?;
        Ok(Some(changed))
    }
}

/// The newest of `asks` that the session record `id`, with `fields` set,
/// holds and still seals under [`MOST_BODY`](super::engine::MOST_BODY); a
/// record too large is not written at all.
fn fitting<'a>(
    state: &State,
    id: &str,
    fields: &Map<String, serde_json::Value>,
    device: Id,
    asks: &'a [serde_json::Value],
) -> &'a [serde_json::Value] {
    use super::body::{Entry, Stamp};
    let mut body = state
        .mirror(kinds::SESSION.kind, id)
        .map(|mirror| mirror.body.clone())
        .unwrap_or_default();
    // The widest stamp, so that the one written takes no more.
    let stamp = Stamp::new(u64::MAX, u16::MAX);
    for (name, value) in fields {
        body.set(name, Entry::new(value.clone(), stamp, device));
    }
    let mut from = 0;
    while from < asks.len() {
        body.set(
            "asks",
            Entry::new(
                serde_json::Value::Array(asks[from..].to_vec()),
                stamp,
                device,
            ),
        );
        let sealed = crate::account_crypto::envelope::sealed_record_len(body.to_json().len());
        if sealed <= super::engine::MOST_BODY {
            break;
        }
        from += 1;
    }
    &asks[from..]
}

mod digest {
    use serde::{Deserialize, Deserializer, Serializer};
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Hex(String),
        Bytes([u8; 32]),
    }
    pub fn serialize<S: Serializer>(hash: &[u8; 32], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex(hash))
    }
    pub fn hex(hash: &[u8; 32]) -> String {
        hash.iter().map(|b| format!("{b:02x}")).collect()
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 32], D::Error> {
        match Stored::deserialize(deserializer)? {
            Stored::Bytes(hash) => Ok(hash),
            Stored::Hex(text) => {
                if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(serde::de::Error::custom("invalid SHA-256 digest"));
                }
                let mut hash = [0; 32];
                for (i, byte) in hash.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)
                        .map_err(serde::de::Error::custom)?;
                }
                Ok(hash)
            }
        }
    }
}

mod parts {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    #[derive(Deserialize)]
    struct Hash(#[serde(with = "super::digest")] [u8; 32]);
    pub fn serialize<S: Serializer>(
        parts: &[(u32, [u8; 32])],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        parts
            .iter()
            .map(|(seq, hash)| (*seq, super::digest::hex(hash)))
            .collect::<Vec<_>>()
            .serialize(serializer)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<(u32, [u8; 32])>, D::Error> {
        Ok(Vec::<(u32, Hash)>::deserialize(deserializer)?
            .into_iter()
            .map(|(seq, hash)| (seq, hash.0))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkpoints_write_compact_hashes_and_read_the_previous_arrays() {
        let mut checkpoint = Checkpoint {
            parts: vec![(1, [42; 32])],
            ..Default::default()
        };
        checkpoint.files.insert(
            "chat.jsonl".into(),
            FileCursor {
                length: 1,
                observed_length: 1,
                sha256: [42; 32],
                growth: Growth::Append,
                signature: String::new(),
            },
        );
        let mut value = serde_json::to_value(&checkpoint).unwrap();
        assert_eq!(value["parts"][0][1].as_str().unwrap().len(), 64);
        assert_eq!(value["files"]["chat.jsonl"]["sha256"], value["parts"][0][1]);
        assert_eq!(
            serde_json::from_value::<Checkpoint>(value.clone()).unwrap(),
            checkpoint
        );
        value["parts"][0][1] = serde_json::json!([42; 32].to_vec());
        value["files"]["chat.jsonl"]["sha256"] = serde_json::json!([42; 32].to_vec());
        assert_eq!(
            serde_json::from_value::<Checkpoint>(value).unwrap(),
            checkpoint
        );
    }
}
