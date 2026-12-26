//! Retiring account copies and relinquishing archived session homes.
use super::*;
use std::collections::BTreeSet;

fn field<'a>(body: &'a Body, name: &str) -> &'a serde_json::Value {
    body.fields
        .get(name)
        .map_or(&serde_json::Value::Null, |e| &e.value)
}
fn stream_ids(body: &Body) -> impl Iterator<Item = Id> + '_ {
    [
        &field(body, "stream")["id"],
        &field(body, "snapshot")["stream"],
    ]
    .into_iter()
    .filter_map(|s| s.as_str()?.parse().ok())
}
fn active(body: &Body) -> bool {
    !field(body, "transfer").is_null()
}
fn moved(body: &Body) -> bool {
    active(body)
        || field(body, "movedSession") == true
        || !field(body, "moved").is_null()
        || !field(body, "carried").is_null()
}
fn owned(kind: &str, body: &Body, here: &BTreeSet<Id>) -> bool {
    match kind {
        "session" | "work" => field(body, if kind == "work" { "device" } else { "home" })
            .as_str()
            .and_then(|v| v.parse::<Id>().ok())
            .is_some_and(|id| here.contains(&id)),
        "project" | "note" => {
            !body.fields.is_empty() && body.fields.values().all(|e| here.contains(&e.device))
        }
        _ => false,
    }
}
impl Engine {
    pub(crate) fn home_deleted(&self, token: &str) -> bool {
        let Ok(ids) = self.ids() else { return false };
        self.folder.peek().is_ok_and(|s| {
            s.mirror("session", &ids.id(&kinds::SESSION, token))
                .is_some_and(|m| m.gone && !m.kept)
        })
    }
    pub(crate) fn archive_homes(&self, tokens: &[String]) -> Result<(), Error> {
        let (device, ids) = self.device_and_ids()?;
        let mut locked = self.folder.lock()?;
        let mut changed = false;
        for token in tokens {
            let id = ids.id(&kinds::SESSION, token);
            let Some(m) = locked.state.mirror("session", &id) else {
                continue;
            };
            if m.gone
                || m.held_newer()
                || active(&m.body)
                || field(&m.body, "token") != token
                || field(&m.body, "home") != &device.to_string()
            {
                continue;
            }
            let version = m.version;
            locked.state.archived_homes.insert(id, version);
            changed = true;
        }
        if changed {
            locked.save()?;
        }
        Ok(())
    }

    // A version conflict invalidates the decision to delete. Never merge a
    // deletion over a newer home or an invitation.
    fn retire_record(&self, record: &Record, body: &Body, now: u64) -> Result<(), Error> {
        let mut clock = Clock::default();
        let t = deletion_time(&mut clock, body, now);
        let place = RecordPlace {
            account: &self.account,
            kind: &record.kind,
            id: &record.id,
            version: record
                .version
                .checked_add(1)
                .ok_or(Error::KeepsChanging("session"))?,
            schema: TOMBSTONE_SCHEMA,
        };
        let sealed = seal_tombstone(&self.keys_for_writing()?, &place, &tombstone_json(t))
            .map_err(|e| Error::Seal(e.to_string()))?;
        let put = PutRecord {
            if_version: record.version,
            schema: TOMBSTONE_SCHEMA,
            body: sealed.into(),
            deleted: true,
        };
        self.go_on()?;
        self.api.put_record(&record.kind, &record.id, &put)?;
        Ok(())
    }
    fn retired_body(&self, keys: &EpochKeys, record: &Record) -> Result<Body, Error> {
        let place = RecordPlace {
            account: &self.account,
            kind: &record.kind,
            id: &record.id,
            version: record.version,
            schema: record.schema,
        };
        let bytes = record.body.as_ref().ok_or(Error::KeysNotHeld)?;
        let json =
            open_record(keys, &place, bytes.as_slice()).map_err(|e| Error::Seal(e.to_string()))?;
        Body::read(&json).map_err(|_| Error::Settings("Cannot read the account record.".into()))
    }
    pub(crate) fn retire_copies(&self, now: u64) -> Result<(), Error> {
        let state = self.folder.peek()?;
        if state.retired_copies && state.archived_homes.is_empty() {
            return Ok(());
        }
        let device = self.this_device()?;
        let keys = self.keys_for_writing()?;
        for (id, version) in &state.archived_homes {
            match self.api.record("session", id) {
                Ok(r) if !r.deleted && r.schema == SCHEMA && r.version == *version => {
                    let body = self.retired_body(&keys, &r)?;
                    if !active(&body) && field(&body, "home") == &device.to_string() {
                        self.retire_record(&r, &body, now)?;
                    }
                }
                Ok(_) | Err(account_api::Error::NotFound) => (),
                Err(e) => return Err(e.into()),
            }
            let mut locked = self.folder.lock()?;
            if locked.state.archived_homes.get(id) == Some(version) {
                locked.state.archived_homes.remove(id);
                locked.save()?;
            }
        }
        if state.retired_copies {
            return Ok(());
        }
        let mut here = state.earlier_devices.clone();
        here.insert(device);
        let mut streams = state.retiring_streams.clone();
        if let Some(checkpoints) = state.rest.get("conversations").and_then(|v| v.as_object()) {
            streams.extend(
                checkpoints
                    .values()
                    .filter_map(|v| v["stream"].as_str()?.parse::<Id>().ok()),
            );
        }
        for kind in ["session", "work"] {
            for m in state.records.get(kind).into_iter().flat_map(|m| m.values()) {
                if owned(kind, &m.body, &here) {
                    streams.extend(stream_ids(&m.body));
                }
            }
        }
        // Read all pages before changing the collection. Sessions can have
        // been switched off for the entire lifetime of this installation.
        let mut after = None;
        let mut protected = BTreeSet::new();
        let mut remove = Vec::new();
        let mut compact = Vec::new();
        loop {
            self.go_on()?;
            let page = self.api.records(None, after.as_deref())?;
            for r in page.records {
                let kind = r.kind.as_str();
                if r.deleted || !matches!(kind, "session" | "project" | "work" | "note") {
                    continue;
                }
                if r.schema != SCHEMA {
                    continue;
                }
                let body = self.retired_body(&keys, &r)?;
                let ours = owned(kind, &body, &here);
                if kind == "session" {
                    let offer = field(&body, "transfer");
                    for v in [&offer["stream"]["id"], &offer["snapshot"]["stream"]] {
                        if let Some(id) = v.as_str().and_then(|s| s.parse::<Id>().ok()) {
                            protected.insert(id);
                        }
                    }
                }
                if !ours || active(&body) {
                    protected.extend(stream_ids(&body));
                    continue;
                }
                if matches!(kind, "work" | "session") {
                    streams.extend(stream_ids(&body));
                }
                if kind != "session" || !moved(&body) {
                    remove.push((r, body));
                } else if body.fields.keys().any(|k| !items::owns(&kinds::SESSION, k)) {
                    compact.push((r, body));
                }
            }
            after = page.next;
            if after.is_none() {
                break;
            }
        }
        // A crash after the first tombstone must not lose the only pointer
        // to the stream. Publish to the deletion worker only after the pass.
        {
            let mut lock = self.folder.lock()?;
            lock.state.retiring_streams.extend(streams);
            lock.save()?;
        }
        for (r, body) in remove {
            self.retire_record(&r, &body, now)?;
        }
        for (r, mut body) in compact {
            body.fields
                .retain(|name, _| items::owns(&kinds::SESSION, name));
            let place = RecordPlace {
                account: &self.account,
                kind: &r.kind,
                id: &r.id,
                version: r
                    .version
                    .checked_add(1)
                    .ok_or(Error::KeepsChanging("session"))?,
                schema: SCHEMA,
            };
            let sealed = seal_record(&self.keys_for_writing()?, &place, &body.to_json())
                .map_err(|e| Error::Seal(e.to_string()))?;
            self.api.put_record(
                &r.kind,
                &r.id,
                &PutRecord {
                    if_version: r.version,
                    schema: SCHEMA,
                    body: sealed.into(),
                    deleted: false,
                },
            )?;
        }
        let mut lock = self.folder.lock()?;
        let s = &mut lock.state;
        for id in std::mem::take(&mut s.retiring_streams) {
            s.pending_delete_streams.insert(id);
        }
        for id in protected {
            s.keep_stream(&id);
        }
        for k in ["project", "work", "note"] {
            s.records.remove(k);
        }
        if let Some(rows) = s.records.get_mut("session") {
            for m in rows.values_mut().filter(|m| !m.held_newer()) {
                m.body
                    .fields
                    .retain(|name, _| items::owns(&kinds::SESSION, name));
                m.pending.clear();
                m.seen.clear();
                m.deleting = false;
            }
        }
        s.rest.remove("conversations");
        s.retired_copies = true;
        lock.save()?;
        Ok(())
    }
}
