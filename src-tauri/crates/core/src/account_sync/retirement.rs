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
fn protect_local(state: &State, record: &Record, protected: &mut BTreeSet<Id>) {
    if let Some(mirror) = state.mirror(&record.kind, &record.id) {
        protected.extend(stream_ids(&mirror.body));
        protect_offer(&mirror.body, protected);
    }
    if record.kind == "session" {
        if let Some(id) = state
            .rest
            .get("conversations")
            .and_then(|rows| rows[&record.id]["stream"].as_str()?.parse::<Id>().ok())
        {
            protected.insert(id);
        }
    }
}

fn protect_offer(body: &Body, protected: &mut BTreeSet<Id>) {
    let offer = field(body, "transfer");
    for value in [&offer["stream"]["id"], &offer["snapshot"]["stream"]] {
        if let Some(id) = value.as_str().and_then(|s| s.parse::<Id>().ok()) {
            protected.insert(id);
        }
    }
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
        let _guard = self
            .archive_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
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
            locked.state.archived_here.insert(id.clone());
            locked.state.archived_homes.insert(id, version);
            changed = true;
        }
        if changed {
            locked.save()?;
        }
        Ok(())
    }

    /// Claims the homes of archived sessions that are open here again. One
    /// the account cannot be asked about now is tried at the next list.
    pub(crate) fn resume_homes(&self, tokens: &[String], now: u64) -> Result<(), Error> {
        let state = self.folder.peek()?;
        if state.archived_here.is_empty() && state.archived_homes.is_empty() {
            return Ok(());
        }
        let ids = self.ids()?;
        for token in tokens {
            let id = ids.id(&kinds::SESSION, token);
            if !state.archived_here.contains(&id) && !state.archived_homes.contains_key(&id) {
                continue;
            }
            // Wait out any deletion already sent, then cancel its next attempt
            // before checking who owns the session in the account.
            let _guard = self
                .archive_lock
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            {
                let mut locked = self.folder.lock()?;
                if locked.state.archived_homes.remove(&id).is_some() {
                    locked.state.archive_retries.remove(&id);
                    locked.state.archived_here.insert(id.clone());
                    locked.save()?;
                } else if !locked.state.archived_here.contains(&id) {
                    continue;
                }
            }
            // Any other refusal means another machine has the session.
            if let Err(Error::Api(error)) = self.reclaim_home(token, now) {
                return Err(error.into());
            }
            let mut locked = self.folder.lock()?;
            locked.state.archived_here.remove(&id);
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
    fn retired_body(&self, keys: &EpochKeys, record: &Record) -> Option<Body> {
        let place = RecordPlace {
            account: &self.account,
            kind: &record.kind,
            id: &record.id,
            version: record.version,
            schema: record.schema,
        };
        if record.schema != SCHEMA {
            return None;
        }
        let bytes = record.body.as_ref()?;
        let json = open_record(keys, &place, bytes.as_slice()).ok()?;
        let body = Body::read(&json).ok()?;
        (body.unread.is_empty() && !body.fields.is_empty()).then_some(body)
    }

    fn compact_home(&self, r: &Record, mut body: Body) -> Result<(), Error> {
        self.go_on()?;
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
        let written = self.api.put_record(
            &r.kind,
            &r.id,
            &PutRecord {
                if_version: r.version,
                schema: SCHEMA,
                body: sealed.into(),
                deleted: false,
            },
        )?;
        let mut locked = self.folder.lock()?;
        if locked
            .state
            .mirror("session", &r.id)
            .is_some_and(|m| m.version == r.version)
        {
            locked.state.mirror_mut("session", &r.id).version = written.version;
            locked.save()?;
        }
        Ok(())
    }

    fn retire_archive(
        &self,
        id: &str,
        device: Id,
        keys: &EpochKeys,
        now: u64,
    ) -> Result<(), Error> {
        self.go_on()?;
        let r = match self.api.record("session", id) {
            Ok(r) if !r.deleted => r,
            Ok(_) | Err(account_api::Error::NotFound) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let Some(body) = self.retired_body(keys, &r) else {
            let mut locked = self.folder.lock()?;
            locked
                .state
                .retirement_skipped
                .insert(format!("session/{id}"));
            locked.save()?;
            return Ok(());
        };
        if !active(&body) && field(&body, "home") == &device.to_string() {
            self.retire_record(&r, &body, now)?;
        }
        Ok(())
    }

    pub(crate) fn retire_copies(&self, now: u64) -> Result<Option<u64>, Error> {
        let state = self.folder.peek()?;
        let copies_due = !state.retired_copies
            && (state.retirement_retries.is_empty()
                || state.retirement_retries.values().any(|(at, _)| *at <= now));
        let next = |state: &State| {
            state
                .retirement_retries
                .values()
                .chain(state.archive_retries.values())
                .map(|r| r.0)
                .min()
        };
        let due = |id: &String| {
            state
                .archive_retries
                .get(id)
                .is_none_or(|(at, _)| *at <= now)
        };
        if !copies_due && !state.archived_homes.keys().any(due) {
            return Ok(next(&state));
        }
        let device = self.this_device()?;
        let keys = self.keys_for_writing()?;
        for (id, version) in &state.archived_homes {
            if !due(id) {
                continue;
            }
            let _guard = self
                .archive_lock
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if self.folder.peek()?.archived_homes.get(id) != Some(version) {
                continue;
            }
            let result = self.retire_archive(id, device, &keys, now);
            let mut locked = self.folder.lock()?;
            if locked.state.archived_homes.get(id) == Some(version) {
                let wait = retry_record(result, now, state.archive_retries.get(id))?;
                if let Some(wait) = wait.filter(|w| !exhausted(w)) {
                    locked.state.archive_retries.insert(id.clone(), wait);
                } else {
                    if wait.is_some() {
                        locked
                            .state
                            .retirement_skipped
                            .insert(format!("session/{id}"));
                    }
                    locked.state.archived_homes.remove(id);
                    locked.state.archive_retries.remove(id);
                }
                locked.save()?;
            }
        }
        if copies_due {
            self.retire_listing(&state, device, &keys, now)?;
        }
        Ok(next(&*self.folder.peek()?))
    }

    fn retire_listing(
        &self,
        state: &State,
        device: Id,
        keys: &EpochKeys,
        now: u64,
    ) -> Result<(), Error> {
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
        let mut writes = Vec::new();
        let mut skipped = BTreeSet::new();
        let mut uncertain = false;
        let mut confirmed = BTreeSet::new();
        loop {
            self.go_on()?;
            let page = self.api.records(None, after.as_deref())?;
            for r in page.records {
                let kind = r.kind.as_str();
                if r.deleted || !matches!(kind, "session" | "project" | "work" | "note") {
                    continue;
                }
                let Some(body) = self.retired_body(keys, &r) else {
                    skipped.insert(format!("{kind}/{}", r.id));
                    protect_local(state, &r, &mut protected);
                    uncertain |= matches!(kind, "work" | "session");
                    continue;
                };
                let ours = owned(kind, &body, &here);
                if kind == "session" {
                    protect_offer(&body, &mut protected);
                }
                if !ours
                    || active(&body)
                    || (kind == "session" && state.archived_homes.contains_key(&r.id))
                    || (!state.retirement_retries.is_empty()
                        && !state
                            .retirement_retries
                            .contains_key(&format!("{kind}/{}", r.id)))
                {
                    protected.extend(stream_ids(&body));
                    continue;
                }
                if matches!(kind, "work" | "session") {
                    streams.extend(stream_ids(&body));
                }
                let compact = kind == "session" && moved(&body);
                if !compact || body.fields.keys().any(|k| !items::owns(&kinds::SESSION, k)) {
                    writes.push((r, body, compact));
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

        let mut retries = BTreeMap::new();
        for (r, body, compact) in writes {
            let key = format!("{}/{}", r.kind, r.id);
            let previous = state.retirement_retries.get(&key);
            let ids: Vec<_> = stream_ids(&body).collect();
            let wait = if let Some(wait) = previous.filter(|(at, _)| *at > now) {
                Some(*wait)
            } else {
                let result = if compact {
                    self.compact_home(&r, body)
                } else {
                    self.retire_record(&r, &body, now)
                };
                retry_record(result, now, previous)?
            };
            if let Some(wait) = wait {
                if exhausted(&wait) {
                    skipped.insert(key);
                } else {
                    retries.insert(key, wait);
                }
                protect_local(state, &r, &mut protected);
                protected.extend(ids);
                uncertain |= matches!(r.kind.as_str(), "work" | "session");
            } else if matches!(r.kind.as_str(), "work" | "session") {
                confirmed.extend(ids);
            }
        }
        let mut lock = self.folder.lock()?;
        let s = &mut lock.state;
        s.retirement_skipped.extend(skipped);
        s.retirement_retries = retries;
        // A checkpoint or old mirror alone cannot establish that an
        // unreadable record is finished with its stream.
        if uncertain {
            protected.extend(
                s.stream_delete_not_before
                    .keys()
                    .copied()
                    .filter(|id| !confirmed.contains(id)),
            );
            protected.extend(s.retiring_streams.difference(&confirmed).copied());
        }
        for id in std::mem::take(&mut s.retiring_streams) {
            if !protected.contains(&id) {
                s.pending_delete_streams.insert(id);
            }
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
        s.retired_copies = s.retirement_retries.is_empty();
        lock.save()?;
        Ok(())
    }
}

// Record waits double from five seconds. The fifth refusal is final.
// A rate limit or broken connection delays the step and consumes no attempt.
fn exhausted(wait: &(u64, u64)) -> bool {
    wait.1 >= super::super::run::FIRST_BACKOFF_MS * 16
}

fn retry_record(
    result: Result<(), Error>,
    now: u64,
    previous: Option<&(u64, u64)>,
) -> Result<Option<(u64, u64)>, Error> {
    match result {
        Ok(()) => Ok(None),
        Err(error)
            if stops(&error)
                || matches!(
                    error,
                    Error::Api(
                        account_api::Error::Unreachable(_)
                            | account_api::Error::SessionChanged
                            | account_api::Error::RateLimited { .. }
                    )
                ) =>
        {
            Err(error)
        }
        Err(error) => Ok(Some(super::super::run::retry(
            now,
            previous.map_or(0, |r| r.1),
            &error,
        ))),
    }
}
