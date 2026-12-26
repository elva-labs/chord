//! The `session`, `note` and `work` records: this machine's sessions of
//! projects that sync written to the account, and the sessions of the
//! user's other machines read back from the mirror.
//!
//! The ids are drawn from the account's keys, so the server learns
//! neither tokens nor folders: a `session` record's and its `note`
//! record's from the session's token, which the `session` record carries
//! inside its body, and a `work` record's, one checkout on one machine,
//! from the machine and the checkout's folder.
//!
//! Nothing is written for a session whose project has no `project` record
//! with `sync` on, and the records of a project are read back only while
//! it has. Records that arrive for a project that does not sync are kept
//! in the mirror, so switching the project on shows them at once. Switching
//! a project off here deletes this machine's records of it.
//!
//! A field is stamped only when its value differs from the one the record
//! holds, so a pass over sessions that did not change writes nothing.
//!
//! Records read back are checked before they are shown: the session's id
//! is drawn from the token it carries, its state names its own machine,
//! its work record is of the same project and machine, and its title,
//! notes, items and changed files are held to [`TITLE_MOST`],
//! [`NOTES_MOST`], [`ITEMS_MOST`] and [`NAMED_MOST`]. A record that fails
//! a check is left out, and a `note` or `work` record that fails one
//! leaves its session without notes or work.

use std::collections::BTreeSet;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::body::Entry;
use super::engine::{held_newer, switched_on, Engine, Error};
use super::items::{self, Fields, Ids};
use super::kinds::{self, Kind};
use super::projects;
use super::run::{FEED_EVERY_MS, MOST_BACKOFF_MS};
use super::state::State;
use crate::account_crypto::wire::{is_valid_record_id, Id};
use crate::work_snapshot::{WorkSnapshot, LEFT_OUT_MOST};
use crate::work_state::{WorkState, NAMED_MOST};

use chord_link::account_sync::session::Session;
pub use chord_link::account_sync::session::TITLE_MOST;

#[derive(Default)]
pub(super) struct StarterChecks {
    // A headless core has no desktop snapshot. Only look again when
    // the store changes, in case a desktop has since opened it.
    without_desktop: Option<(SystemTime, u64)>,
    // Unreadable logs and repairs overwritten by another version get
    // another chance on the next run without holding up this one.
    deferred: BTreeSet<String>,
}

/// How long since a machine was last seen by the account that a turn it
/// said was running still reads as running there, in seconds.
pub const SEEN_MARGIN_SECS: u64 = 12 * 60;

/// The least time a work snapshot stream stays in the account after the
/// `work` record stops naming it, in milliseconds, counted from when the
/// record naming its replacement is published. The machine a session moved
/// away from lays back the stream the other machine took once it sees the
/// move. Unasked, it reads the feed every [`FEED_EVERY_MS`], and a failed
/// read is tried again within [`MOST_BACKOFF_MS`] unless the account asks
/// for a longer wait, so the move is usually seen within the sum. Deleting
/// also waits for a feed read begun after this time to have its moves acted
/// on, and for no move to be under way, so a stream can stay longer. The
/// journal has no cap on how many streams it holds; the account's storage
/// limit and retention bound their bytes.
pub const SUPERSEDED_KEPT_MS: u64 = FEED_EVERY_MS + MOST_BACKOFF_MS;

/// The most notes of a session that are written and read: the newest.
pub const NOTES_MOST: usize = 200;

/// The most open items of a session that are written and read: the
/// newest.
pub const ITEMS_MOST: usize = 50;

/// The most backup branches a `work` record names in `kept`: the newest.
pub const KEPT_MOST: usize = 20;

/// One session of this machine, as the window holds its row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHere {
    pub token: String,
    /// The `project` record id of the session's project.
    pub project: String,
    pub title: Option<String>,
    /// The harness, by the name its adapter registers under.
    pub harness: String,
    /// The harness's own handle on the conversation.
    pub conversation: Option<String>,
    /// The harness account it runs under, by the name the user gave it.
    pub harness_account: Option<String>,
    /// When it started and when its last turn was, in milliseconds.
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    /// A turn is under way.
    pub running: bool,
    /// The `work` record id of the checkout it runs in.
    pub work: Option<String>,
    /// The token of the session that started it, for one another session
    /// started.
    pub starter: Option<String>,
    /// True for a manual reopen, false when the child resumes whole.
    /// A row without a decision leaves the stored link alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached: Option<bool>,
}

/// One checkout of this machine and how its work stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkHere {
    pub id: String,
    pub project: String,
    /// The worktree's path from the project root; none for the project
    /// folder.
    pub worktree: Option<String>,
    pub state: WorkState,
}

/// One note as the `note` record carries it: what is listed of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteLine {
    pub id: i64,
    pub title: String,
    pub summary: String,
    /// When it was kept, in seconds.
    pub at: i64,
}

/// One open item as the `note` record carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemLine {
    pub id: i64,
    pub text: String,
    /// When it was opened, in seconds.
    pub at: i64,
}

/// The brief as the `note` record carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BriefLine {
    pub text: String,
    /// When it was written, in seconds.
    pub at: i64,
}

/// A session's brief, listed notes and open items.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesHere {
    pub brief: Option<BriefLine>,
    pub notes: Vec<NoteLine>,
    pub items: Vec<ItemLine>,
}

impl NotesHere {
    pub fn is_empty(&self) -> bool {
        self.brief.is_none() && self.notes.is_empty() && self.items.is_empty()
    }
}

/// A session of another machine, as its records hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Elsewhere {
    pub token: String,
    pub project: String,
    pub title: Option<String>,
    pub harness: Option<String>,
    pub harness_account: Option<String>,
    pub conversation: Option<String>,
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    /// The machine the session lives on.
    pub home: Id,
    /// The token of the session that started it there, for one another
    /// session started.
    pub starter: Option<String>,
    /// The home said a turn is under way, and when it said so, in
    /// milliseconds.
    pub running: bool,
    pub state_at: Option<u64>,
    /// How its checkout stands there, when a `work` record names it.
    pub work: Option<WorkState>,
    /// When the work there last changed as its record says, in
    /// milliseconds.
    pub work_at: Option<u64>,
    /// The worktree's path from the project root, none for the project
    /// folder.
    pub worktree: Option<String>,
    /// What the account holds for this checkout's work snapshot, when one
    /// has been taken or marked too large to carry.
    pub snapshot: Option<WorkSnapshot>,
    /// True when the snapshot's stream was removed from the account (for
    /// example evicted at the storage limit).
    pub snapshot_removed: bool,
    /// When the home machine first saw a file change after the snapshot was
    /// taken, in milliseconds.
    pub work_since: Option<u64>,
    pub notes: NotesHere,
    /// The head of the conversation the account holds, and when its home
    /// published it, in milliseconds.
    pub copy: Option<(String, u64)>,
}

impl Engine {
    /// The `work` record id of the checkout at `folder` on this machine.
    pub fn work_id(&self, folder: &str) -> Result<String, Error> {
        let device = self.this_device()?;
        Ok(self.ids()?.id(&kinds::WORK, &format!("{device}\n{folder}")))
    }

    /// Whether the project `id` has a `project` record with `sync` on.
    pub fn project_syncs(&self, id: &str) -> Result<bool, Error> {
        let ids = self.ids()?;
        Ok(project_syncs(&*self.folder.peek()?, &ids, id))
    }

    /// The `never` patterns of the synced project `id`, empty when none.
    pub fn project_never(&self, id: &str) -> Result<Vec<String>, Error> {
        let ids = self.ids()?;
        let state = self.folder.peek()?;
        Ok(projects::fields_of(&state, &ids, id)
            .and_then(|item| items::project_record(id, &item))
            .map(|project| project.never)
            .unwrap_or_default())
    }

    /// Reads the `snapshot` and `since` fields currently mirrored for `work_id`.
    pub fn work_snapshot_state(
        &self,
        work_id: &str,
    ) -> Result<(Option<WorkSnapshot>, Option<u64>), Error> {
        let ids = self.ids()?;
        let state = self.folder.peek()?;
        let Some(mirror) = state
            .mirror(kinds::WORK.kind, work_id)
            .filter(|mirror| !mirror.gone && !mirror.deleting && !mirror.held_newer())
        else {
            return Ok((None, None));
        };
        let Some(item) = items::winning(&kinds::WORK, work_id, &mirror.body, &ids) else {
            return Ok((None, None));
        };
        let snapshot = snapshot_of(&item);
        let since = item.get("since").and_then(Value::as_u64);
        Ok((snapshot, since))
    }

    /// Stamps the `snapshot` field (and clears `since` when `clear_since`)
    /// onto this machine's `work` record `work_id` when its project syncs and
    /// the Sessions switch is on. Answers whether any field was stamped.
    /// The stream the record named before is journaled for deletion after
    /// [`SUPERSEDED_KEPT_MS`].
    pub fn set_work_snapshot(
        &self,
        work_id: &str,
        project: &str,
        worktree: Option<&str>,
        snapshot: Option<&WorkSnapshot>,
        clear_since: bool,
        now: u64,
    ) -> Result<bool, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, kinds::WORK.part)
            || !is_valid_record_id(work_id)
            || !project_syncs(&locked.state, &ids, project)
        {
            return Ok(false);
        }
        let stream = snapshot
            .and_then(|snap| snap.stream.as_deref())
            .and_then(|s| s.parse::<Id>().ok());
        let old = locked
            .state
            .mirror(kinds::WORK.kind, work_id)
            .and_then(|m| m.body.fields.get("snapshot"))
            .and_then(|e| e.value.get("stream"))
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<Id>().ok());
        if let Some(stream) = stream {
            locked.state.keep_stream(&stream);
        }
        // The stream this record named stays in the account for a grace
        // period, since another machine may have continued a session from it.
        if let Some(old) = old.filter(|old| Some(*old) != stream) {
            locked
                .state
                .delete_stream_after(old, now.saturating_add(SUPERSEDED_KEPT_MS));
        }
        let mut fields = Map::new();
        fields.insert("device".into(), Value::String(device.to_string()));
        fields.insert("project".into(), Value::String(project.to_string()));
        if let Some(worktree) = worktree {
            fields.insert("worktree".into(), Value::String(worktree.to_string()));
        }
        fields.insert(
            "snapshot".into(),
            match snapshot {
                Some(snap) => serde_json::to_value(snap).unwrap_or(Value::Null),
                None => Value::Null,
            },
        );
        if clear_since {
            fields.insert("since".into(), Value::Null);
        }
        let stamped = stamp(
            &mut locked.state,
            &kinds::WORK,
            work_id,
            fields,
            device,
            now,
        );
        if stamped {
            locked.save()?;
        }
        Ok(stamped)
    }

    /// Stamps `since` onto this machine's `work` record `work_id` once after
    /// a snapshot was taken: writes nothing if `since` is already set or no
    /// snapshot exists on the record.
    pub fn set_work_since(&self, work_id: &str, since: u64, now: u64) -> Result<bool, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, kinds::WORK.part) || !is_valid_record_id(work_id) {
            return Ok(false);
        }
        let Some(mirror) = locked
            .state
            .mirror(kinds::WORK.kind, work_id)
            .filter(|mirror| !mirror.gone && !mirror.deleting && !mirror.held_newer())
        else {
            return Ok(false);
        };
        let Some(item) = items::winning(&kinds::WORK, work_id, &mirror.body, &ids) else {
            return Ok(false);
        };
        let project = match text(&item, "project") {
            Some(project) if project_syncs(&locked.state, &ids, &project) => project,
            _ => return Ok(false),
        };
        let _ = project;
        if item.get("since").and_then(Value::as_u64).is_some() {
            return Ok(false);
        }
        let has_snap =
            snapshot_of(&item).is_some_and(|snap| !snap.too_large && snap.stream.is_some());
        if !has_snap {
            return Ok(false);
        }
        let mut fields = Map::new();
        fields.insert("since".into(), Value::from(since));
        let stamped = stamp(
            &mut locked.state,
            &kinds::WORK,
            work_id,
            fields,
            device,
            now,
        );
        if stamped {
            locked.save()?;
        }
        Ok(stamped)
    }

    /// Adds `name` to the backup branches this machine's `work` record
    /// `work_id` names in `kept`, made when a session of the checkout went
    /// on elsewhere. Answers whether it was stamped.
    pub fn add_work_kept(
        &self,
        work_id: &str,
        project: &str,
        name: &str,
        now: u64,
    ) -> Result<bool, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, kinds::WORK.part)
            || !is_valid_record_id(work_id)
            || !project_syncs(&locked.state, &ids, project)
        {
            return Ok(false);
        }
        let mut kept: Vec<String> = locked
            .state
            .mirror(kinds::WORK.kind, work_id)
            .filter(|mirror| !mirror.gone && !mirror.deleting)
            .and_then(|mirror| items::winning(&kinds::WORK, work_id, &mirror.body, &ids))
            .and_then(|item| item.get("kept").cloned())
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        if kept.iter().any(|held| held == name) {
            return Ok(false);
        }
        kept.push(name.to_string());
        kept.drain(..kept.len().saturating_sub(KEPT_MOST));
        let mut fields = Map::new();
        fields.insert("device".into(), Value::String(device.to_string()));
        fields.insert("project".into(), Value::String(project.to_string()));
        fields.insert(
            "kept".into(),
            serde_json::to_value(&kept).unwrap_or_default(),
        );
        let stamped = stamp(
            &mut locked.state,
            &kinds::WORK,
            work_id,
            fields,
            device,
            now,
        );
        if stamped {
            locked.save()?;
        }
        Ok(stamped)
    }

    /// The backup branches this machine's `work` record `work_id` names.
    #[cfg(test)]
    pub(crate) fn work_kept(&self, work_id: &str) -> Vec<String> {
        let (Ok(ids), Ok(state)) = (self.ids(), self.folder.peek()) else {
            return Vec::new();
        };
        state
            .mirror(kinds::WORK.kind, work_id)
            .and_then(|mirror| items::winning(&kinds::WORK, work_id, &mirror.body, &ids))
            .and_then(|item| item.get("kept").cloned())
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    }

    /// Snapshot stream ids belonging to this machine's `work` records that
    /// are marked for deletion, so their server streams can be removed too.
    pub fn deleting_work_streams(&self) -> Result<Vec<Id>, Error> {
        self.deleting_work_streams_in(&*self.folder.peek()?)
    }

    pub(super) fn deleting_work_streams_in(&self, state: &State) -> Result<Vec<Id>, Error> {
        let mut candidates = state
            .records
            .get(kinds::WORK.kind)
            .into_iter()
            .flatten()
            .filter(|(_, mirror)| mirror.deleting && !mirror.gone)
            .peekable();
        if candidates.peek().is_none() {
            return Ok(Vec::new());
        }
        let (device, ids) = self.device_and_ids()?;
        let device = device.to_string();
        let streams = candidates
            .filter_map(|(key, mirror)| {
                let item = items::winning(&kinds::WORK, key, &mirror.body, &ids)?;
                (text(&item, "device").as_deref() == Some(device.as_str()))
                    .then(|| snapshot_of(&item)?.stream?.parse::<Id>().ok())
                    .flatten()
            })
            .collect();
        Ok(streams)
    }

    /// Writes this machine's sessions, their notes and the work of their
    /// checkouts to the mirror, for each project whose `project` record has
    /// `sync` on. Answers whether anything was stamped; the runner writes
    /// it after its debounce.
    pub fn sessions_here(
        &self,
        sessions: &[SessionHere],
        notes: &[(String, NotesHere)],
        work: &[WorkHere],
        now: u64,
    ) -> Result<bool, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, kinds::SESSION.part) {
            return Ok(false);
        }
        let mut stamped = false;
        let home = Value::String(device.to_string());
        // A session another machine became the home of goes on there: this
        // machine writes nothing of it, its notes included, until it is
        // continued here again. Nor does it write anew the deleted record of
        // one held for a move, whose claim may have come before, or of one
        // on its way back, which may have been there.
        let away = |state: &State, token: &str| {
            let id = ids.id(&kinds::SESSION, token);
            if state
                .mirror(kinds::SESSION.kind, &id)
                .is_some_and(|mirror| mirror.gone)
                && (crate::held_moves::check(&self.home, token).is_err()
                    || crate::held_moves::check_returning(&self.home, Some(token), None).is_err())
            {
                return true;
            }
            state
                .mirror(kinds::SESSION.kind, &id)
                .filter(|mirror| !mirror.gone && !mirror.deleting)
                .and_then(|mirror| items::winning(&kinds::SESSION, &id, &mirror.body, &ids))
                .and_then(|item| text(&item, "home"))
                .is_some_and(|held| held != device.to_string())
        };
        for session in sessions {
            if !is_valid_record_id(&session.token)
                || !project_syncs(&locked.state, &ids, &session.project)
                || away(&locked.state, &session.token)
            {
                continue;
            }
            let id = ids.id(&kinds::SESSION, &session.token);
            let title = session
                .title
                .as_ref()
                .map(|title| title.chars().take(TITLE_MOST).collect::<String>());
            let mut fields = Map::new();
            fields.insert("token".into(), Value::String(session.token.clone()));
            fields.insert("project".into(), Value::String(session.project.clone()));
            fields.insert("title".into(), opt_str(&title));
            fields.insert("harness".into(), Value::String(session.harness.clone()));
            let has_handle = locked
                .state
                .mirror(kinds::SESSION.kind, &id)
                .and_then(|m| m.body.fields.get("conversation"))
                .is_some_and(|e| e.value.is_object());
            if !has_handle {
                fields.insert("conversation".into(), opt_str(&session.conversation));
            }
            fields.insert("harness_account".into(), opt_str(&session.harness_account));
            fields.insert("started".into(), opt_u64(session.started));
            fields.insert("last_turn".into(), opt_u64(session.last_turn));
            fields.insert("home".into(), home.clone());
            fields.insert("work".into(), opt_str(&session.work));
            // Only a child explicitly taking its conversation back can
            // undo a manual detachment. A claim always takes precedence.
            let held = locked.state.mirror(kinds::SESSION.kind, &id);
            let detached = held
                .and_then(|m| m.body.fields.get("detached"))
                .is_some_and(|entry| entry.value == true);
            let moved = held.is_some_and(|m| m.body.fields.contains_key("moved"));
            let starter = session.starter.as_ref().filter(|_| !moved);
            let rejoining = session.detached == Some(false) && starter.is_some();
            if session.detached == Some(true) || (detached && !rejoining) {
                fields.insert("detached".into(), Value::Bool(true));
                fields.insert("starter".into(), Value::Null);
            } else if let Some(starter) = starter {
                if detached {
                    fields.insert("detached".into(), Value::Bool(false));
                }
                fields.insert("starter".into(), Value::String(starter.clone()));
            }
            let state_now = if session.running { "running" } else { "idle" };
            let held_state = locked
                .state
                .mirror(kinds::SESSION.kind, &id)
                .and_then(|mirror| mirror.body.fields.get("state"))
                .map(|entry| entry.value.clone());
            let same_state = held_state.as_ref().is_some_and(|held| {
                held.get("state").and_then(Value::as_str) == Some(state_now)
                    && held.get("device").and_then(Value::as_str) == Some(&device.to_string())
            });
            if !same_state {
                fields.insert(
                    "state".into(),
                    serde_json::json!({ "state": state_now, "device": device.to_string(), "at": now }),
                );
            }
            stamped |= stamp(&mut locked.state, &kinds::SESSION, &id, fields, device, now);
        }
        for (token, held) in notes {
            let Some(session) = sessions.iter().find(|session| &session.token == token) else {
                continue;
            };
            if !is_valid_record_id(token)
                || !project_syncs(&locked.state, &ids, &session.project)
                || away(&locked.state, token)
            {
                continue;
            }
            let newest = |count: usize, most: usize| count.saturating_sub(most);
            let mut fields = Map::new();
            fields.insert("project".into(), Value::String(session.project.clone()));
            fields.insert(
                "brief".into(),
                serde_json::to_value(&held.brief).unwrap_or(Value::Null),
            );
            fields.insert(
                "notes".into(),
                serde_json::to_value(&held.notes[newest(held.notes.len(), NOTES_MOST)..])
                    .unwrap_or(Value::Null),
            );
            fields.insert(
                "items".into(),
                serde_json::to_value(&held.items[newest(held.items.len(), ITEMS_MOST)..])
                    .unwrap_or(Value::Null),
            );
            let id = ids.id(&kinds::NOTE, token);
            stamped |= stamp(&mut locked.state, &kinds::NOTE, &id, fields, device, now);
        }
        for checkout in work {
            if !is_valid_record_id(&checkout.id)
                || !project_syncs(&locked.state, &ids, &checkout.project)
            {
                continue;
            }
            let state = &checkout.state;
            let mut fields = Map::new();
            fields.insert("device".into(), Value::String(device.to_string()));
            fields.insert("project".into(), Value::String(checkout.project.clone()));
            fields.insert("worktree".into(), opt_str(&checkout.worktree));
            fields.insert("branch".into(), opt_str(&state.branch));
            fields.insert("head".into(), opt_str(&state.head));
            fields.insert("upstream".into(), opt_str(&state.upstream));
            fields.insert("remote".into(), Value::Bool(state.remote));
            fields.insert("fetched".into(), Value::Bool(state.fetched));
            fields.insert("unavailable".into(), Value::Bool(state.unavailable));
            fields.insert("unpushed".into(), Value::from(state.unpushed));
            fields.insert(
                "changed".into(),
                serde_json::to_value(&state.changed).unwrap_or(Value::Null),
            );
            stamped |= stamp(
                &mut locked.state,
                &kinds::WORK,
                &checkout.id,
                fields,
                device,
                now,
            );
        }
        if stamped {
            locked.save()?;
        }
        Ok(stamped)
    }

    /// Check a bounded batch even when the window has no rows. A miss is
    /// remembered in the local mirror only, never sent as a null starter.
    /// A positive check keeps the exact stamp so an incoming deletion or
    /// claim can cancel this write without dropping a later window edit.
    pub(super) fn repair_starters(&self, now: u64) -> Result<bool, Error> {
        const BATCH: usize = 32;
        let kind = &kinds::SESSION;
        let state = self.folder.peek()?;
        if !switched_on(&state, kind.part) || held_newer(&state, kind.kind) {
            return Ok(false);
        }
        let Some(records) = state.records.get(kind.kind) else {
            return Ok(false);
        };
        let mut checks = self
            .starter_checks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let checks = &mut *checks;
        let store = std::fs::metadata(crate::session_store::store_path(&self.home))
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        let waiting = store == checks.without_desktop;
        let unchecked = |mirror: &super::state::Mirror| {
            !mirror.gone
                && !mirror.deleting
                && !mirror.too_large
                && mirror
                    .body
                    .fields
                    .get("starter")
                    .is_none_or(|entry| entry.value.is_null())
                && !mirror.body.unread.contains_key("starter")
                && mirror
                    .body
                    .fields
                    .get("detached")
                    .is_none_or(|entry| entry.value != true)
                && !mirror.body.unread.contains_key("detached")
                && !mirror.body.fields.contains_key("moved")
                && !mirror.body.unread.contains_key("moved")
                && match mirror.rest.get("starterChecked") {
                    None => true,
                    Some(Value::Bool(done)) => !done && !waiting,
                    Some(Value::String(stamp)) => mirror
                        .body
                        .fields
                        .get("starter")
                        .is_none_or(|field| field.stamp.to_string() != *stamp),
                    _ => false,
                }
        };
        if !records.values().any(unchecked) {
            return Ok(false);
        }
        let (device, ids) = self.device_and_ids()?;
        let home = device.to_string();
        let eligible = |state: &State, id: &str| {
            let mirror = state.mirror(kind.kind, id)?;
            let original = mirror.body.fields.get("home")?;
            if checks.deferred.contains(id)
                || !unchecked(mirror)
                || original.value != home
                || original.device != device
            {
                return None;
            }
            // A window can lose a known link and write null later. A
            // claim also writes moved and changes home in the same write.
            if let Some(clear) = mirror.body.fields.get("starter") {
                if clear.device != device || clear.stamp <= original.stamp {
                    return None;
                }
            }
            let item = items::winning(kind, id, &mirror.body, &ids)?;
            let (session, _) = session_of(&item, id, &ids)?;
            project_syncs(state, &ids, &session.project).then_some(session.token)
        };
        // The window can still be restoring its starts. A false marker
        // means only the log has been checked. Neither read holds the lock.
        let mut candidates = records
            .iter()
            .filter_map(|(id, mirror)| {
                let token = eligible(&state, id)?;
                Some((
                    id.clone(),
                    token,
                    mirror.rest.get("starterChecked") == Some(&Value::Bool(false)),
                ))
            })
            .peekable();
        if candidates.peek().is_none() {
            return Ok(false);
        }
        let desktop = if waiting {
            None
        } else {
            crate::session_store::desktop_starters(&self.home)
        };
        checks.without_desktop = if desktop.is_none() { store } else { None };
        let mut candidates = candidates.filter(|(_, _, logged)| !logged || desktop.is_some());
        let batch: Vec<_> = candidates.by_ref().take(BATCH).collect();
        let more = candidates.next().is_some();
        let mut checked = Vec::new();
        let mut defer = Vec::new();
        for (id, token, logged) in batch {
            let owner = if logged {
                None
            } else {
                let Ok(start) = crate::usage::start(&self.home, &token) else {
                    defer.push(id);
                    continue;
                };
                start.map(|start| start.owner)
            };
            let owner = owner.or_else(|| desktop.as_ref()?.get(&token).cloned());
            checked.push((id, token, owner));
        }
        if checked.is_empty() {
            checks.deferred.extend(defer);
            return Ok(more);
        }
        let mut locked = self.folder.lock()?;
        if !switched_on(&locked.state, kind.part) || held_newer(&locked.state, kind.kind) {
            return Ok(false);
        }
        let mut changed = false;
        for (id, token, starter) in checked {
            if eligible(&locked.state, &id).as_ref() != Some(&token) {
                continue;
            }
            if locked
                .state
                .mirror_mut(kind.kind, &id)
                .rest
                .get("starterChecked")
                .is_some_and(Value::is_string)
            {
                defer.push(id.clone());
            }
            let marker =
                if let Some(owner) = starter.filter(|s| is_valid_record_id(s) && *s != token) {
                    let mut fields = Map::new();
                    fields.insert("starter".into(), Value::String(owner));
                    stamp(&mut locked.state, kind, &id, fields, device, now);
                    let mirror = locked.state.mirror_mut(kind.kind, &id);
                    Value::String(mirror.body.fields["starter"].stamp.to_string())
                } else {
                    Value::Bool(desktop.is_some())
                };
            locked
                .state
                .mirror_mut(kind.kind, &id)
                .rest
                .insert("starterChecked".into(), marker);
            changed = true;
        }
        if changed {
            locked.save()?;
        }
        checks.deferred.extend(defer);
        Ok(more)
    }

    /// The sessions of the user's other machines in projects whose
    /// `project` record has `sync` on, newest turn first. Outside starts
    /// have no starter row and appear here while running.
    pub fn elsewhere(&self) -> Result<Vec<Elsewhere>, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let state = self.folder.peek()?;
        if !switched_on(&state, kinds::SESSION.part) {
            return Ok(Vec::new());
        }
        let mut found: Vec<Elsewhere> = state
            .records
            .get(kinds::SESSION.kind)
            .into_iter()
            .flatten()
            .filter(|(_, mirror)| !mirror.gone && !mirror.deleting && !mirror.held_newer())
            .filter_map(|(id, mirror)| {
                let item = items::winning(&kinds::SESSION, id, &mirror.body, &ids)?;
                let (one, work) = session_of(&item, id, &ids)?;
                if one
                    .starter
                    .as_ref()
                    .is_some_and(|s| !s.is_empty() || !one.running)
                    || one.home == device
                    || state.earlier_devices.contains(&one.home)
                    || !project_syncs(&state, &ids, &one.project)
                {
                    return None;
                }
                let mut one = one.with_records(work.as_deref(), &state, &ids);
                one.project = projects::id_now(&state, &ids, &one.project);
                one.copy = mirror.body.fields.get("stream").and_then(|entry| {
                    let head = entry.value.get("head")?.as_str()?;
                    Some((head.to_string(), entry.stamp.ms))
                });
                Some(one)
            })
            .collect();
        found.sort_by(|a, b| {
            let at = |one: &Elsewhere| one.last_turn.or(one.started).unwrap_or(0);
            at(b).cmp(&at(a)).then_with(|| a.token.cmp(&b.token))
        });
        Ok(found)
    }

    /// Deletes this machine's `session`, `note` and `work` records of every
    /// project whose `project` record says it does not sync, whether it
    /// was switched off here or the switch arrived from another machine.
    /// Answers whether any was marked; the runner writes them.
    pub fn forget_switched_off(&self, now: u64) -> Result<bool, Error> {
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        let any = self.forget_unsynced(&mut locked.state, &ids, now)?;
        if any {
            locked.save()?;
        }
        Ok(any)
    }

    /// Whether the session of the record `item` is moving from here, or here
    /// with its claim not answered yet. Its record stays until the move is
    /// settled, since the machines read from it where the session is.
    fn holds(&self, item: &Fields) -> bool {
        text(item, "token").is_some_and(|token| {
            crate::held_moves::check(&self.home, &token).is_err()
                || crate::held_moves::claim_waits(&self.home, &token)
        })
    }

    /// Takes back the deletion of the session record `id` that waits in
    /// `state` when the record names another machine as the home: only the
    /// home deletes a session. Its note and its conversation's stream go on
    /// with it. Answers whether it did.
    pub(super) fn leave_to_its_home(
        &self,
        state: &mut State,
        ids: &Ids,
        device: Id,
        id: &str,
    ) -> bool {
        let Some(item) = state
            .mirror(kinds::SESSION.kind, id)
            .filter(|mirror| mirror.deleting && !mirror.gone)
            .and_then(|mirror| items::winning(&kinds::SESSION, id, &mirror.body, ids))
        else {
            return false;
        };
        let here = ids_here(state, device);
        if text(&item, "home").is_none_or(|home| here.contains(&home)) {
            return false;
        }
        state.mirror_mut(kinds::SESSION.kind, id).deleting = false;
        if let Some(note) = text(&item, "token").map(|token| ids.id(&kinds::NOTE, &token)) {
            if state.mirror(kinds::NOTE.kind, &note).is_some() {
                state.mirror_mut(kinds::NOTE.kind, &note).deleting = false;
            }
        }
        if let Some(stream) = item
            .get("stream")
            .and_then(|stream| stream["id"].as_str())
            .and_then(|stream| stream.parse::<Id>().ok())
        {
            state.keep_stream(&stream);
        }
        true
    }

    /// Marks this machine's records of projects switched off for deletion
    /// in `state`; see [`Engine::forget_switched_off`].
    pub(super) fn forget_unsynced(
        &self,
        state: &mut State,
        ids: &Ids,
        now: u64,
    ) -> Result<bool, Error> {
        let here = ids_here(state, self.this_device()?);
        let off = |item: &Fields| {
            text(item, "project").is_some_and(|project| projects::off(state, ids, &project))
        };
        let mut marked: Vec<(&Kind, String)> = Vec::new();
        let mut work_held = Vec::new();
        let mut compact = Vec::new();
        for (key, item) in ours(state, ids, &kinds::SESSION, "home", &here, off) {
            if self.holds(&item) {
                work_held.extend(text(&item, "work"));
                continue;
            }
            if item.contains_key("movedSession") {
                compact.push((key, item.clone()));
            } else {
                marked.push((&kinds::SESSION, key));
            }
            if let Some(token) = text(&item, "token") {
                marked.push((&kinds::NOTE, ids.id(&kinds::NOTE, &token)));
            }
        }
        for (key, _) in ours(state, ids, &kinds::WORK, "device", &here, off) {
            if !work_held.contains(&key) {
                marked.push((&kinds::WORK, key));
            }
        }
        let mut changed = mark_deleting(state, marked, now);
        for (key, item) in compact {
            let mut clear = Map::new();
            for field in item.keys() {
                if !matches!(
                    field.as_str(),
                    "token"
                        | "project"
                        | "home"
                        | "state"
                        | "movedSession"
                        | "moved"
                        | "carried"
                        | "transfer"
                ) {
                    clear.insert(field.clone(), Value::Null);
                }
            }
            if let Some(stream) = item
                .get("stream")
                .and_then(|v| v["id"].as_str())
                .and_then(|id| id.parse().ok())
            {
                state.pending_delete_streams.insert(stream);
            }
            changed |= stamp(
                state,
                &kinds::SESSION,
                &key,
                clear,
                self.this_device()?,
                now,
            );
        }
        Ok(changed)
    }

    /// Deletes this machine's `session` and `note` records of the sessions
    /// `tokens`, archived or pruned off the list, and the `work` records
    /// only they named, leaving those of a session that is moving. Answers
    /// whether any was marked; the runner writes them.
    pub fn forget_sessions_here(&self, tokens: &[String], now: u64) -> Result<bool, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        let state = &mut locked.state;
        let here = ids_here(state, device);
        let wanted: Vec<String> = tokens
            .iter()
            .filter(|token| is_valid_record_id(token))
            .map(|token| ids.id(&kinds::SESSION, token))
            .collect();
        let sessions = ours(state, &ids, &kinds::SESSION, "home", &here, |_| true);
        let (gone, kept): (Vec<_>, Vec<_>) = sessions
            .into_iter()
            .partition(|(key, item)| wanted.contains(key) && !self.holds(item));
        let still_named: Vec<String> = kept
            .iter()
            .filter_map(|(_, item)| text(item, "work"))
            .collect();
        let mut marked: Vec<(&Kind, String)> = Vec::new();
        for (key, item) in &gone {
            marked.push((&kinds::SESSION, key.clone()));
            if let Some(token) = text(item, "token") {
                marked.push((&kinds::NOTE, ids.id(&kinds::NOTE, &token)));
            }
            if let Some(work) = text(item, "work").filter(|work| !still_named.contains(work)) {
                if !marked
                    .iter()
                    .any(|(kind, key)| kind.kind == kinds::WORK.kind && *key == work)
                {
                    marked.push((&kinds::WORK, work));
                }
            }
        }
        let any = mark_deleting(state, marked, now);
        if any {
            locked.save()?;
        }
        Ok(any)
    }

    /// Writes an ended turn into this machine's `session` records that say
    /// one is running: those of `tokens`, or every one when `tokens` is
    /// none. Answers whether any was stamped.
    pub fn end_turns_here(&self, tokens: Option<&[String]>, now: u64) -> Result<bool, Error> {
        let device = self.this_device()?;
        let ids = self.ids()?;
        let mut locked = self.folder.lock()?;
        let wanted: Option<Vec<String>> = tokens.map(|tokens| {
            tokens
                .iter()
                .map(|token| ids.id(&kinds::SESSION, token))
                .collect()
        });
        let running: Vec<String> = locked
            .state
            .records
            .get(kinds::SESSION.kind)
            .into_iter()
            .flatten()
            .filter(|(id, mirror)| {
                !mirror.gone
                    && !mirror.deleting
                    && wanted.as_ref().is_none_or(|wanted| wanted.contains(id))
            })
            .filter(|(_, mirror)| {
                mirror.body.fields.get("state").is_some_and(|entry| {
                    entry.value.get("state").and_then(Value::as_str) == Some("running")
                        && entry.value.get("device").and_then(Value::as_str)
                            == Some(device.to_string().as_str())
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut stamped = false;
        for id in running {
            let mut fields = Map::new();
            fields.insert(
                "state".into(),
                serde_json::json!({ "state": "idle", "device": device.to_string(), "at": now }),
            );
            stamped |= stamp(&mut locked.state, &kinds::SESSION, &id, fields, device, now);
        }
        if stamped {
            locked.save()?;
        }
        Ok(stamped)
    }
}

/// A session of another machine from its record's winning fields, when it
/// reads as one: its id is drawn from the token it carries, it names a
/// project and its machine, its state names that machine, and its fields
/// have their shapes. With it, the id of the `work` record it names.
fn session_of(item: &Fields, id: &str, ids: &Ids) -> Option<(Elsewhere, Option<String>)> {
    let read = Session::read(item)?;
    if ids.id(&kinds::SESSION, &read.token) != id {
        return None;
    }
    let one = Elsewhere {
        token: read.token,
        project: read.project,
        title: read.title,
        harness: read.harness,
        harness_account: read.harness_account,
        conversation: read.conversation,
        started: read.started,
        last_turn: read.last_turn,
        home: read.home,
        starter: read
            .starter
            .filter(|_| item.get("detached") != Some(&Value::Bool(true))),
        running: read.running,
        state_at: read.state_at,
        work: None,
        work_at: None,
        worktree: None,
        snapshot: None,
        snapshot_removed: false,
        work_since: None,
        notes: NotesHere::default(),
        copy: None,
    };
    Some((one, read.work))
}

impl Elsewhere {
    /// Adds the session's work, when its `work` record is of the same
    /// project and machine, and its notes, when its `note` record reads.
    fn with_records(mut self, work_id: Option<&str>, state: &State, ids: &Ids) -> Self {
        let live = |kind: &Kind, id: &str| {
            state
                .mirror(kind.kind, id)
                .filter(|mirror| !mirror.gone && !mirror.deleting && !mirror.held_newer())
        };
        if let Some((item, at)) = work_id.and_then(|work| {
            let mirror = live(&kinds::WORK, work)?;
            let item = items::winning(&kinds::WORK, work, &mirror.body, ids)?;
            let same = text(&item, "project")
                .is_some_and(|project| projects::same(state, ids, &project, &self.project))
                && text(&item, "device").as_deref() == Some(self.home.to_string().as_str());
            let at = mirror
                .body
                .fields
                .values()
                .map(|entry| entry.stamp.ms)
                .max();
            same.then_some((item, at))
        }) {
            if let Some(work) = work_of(&item) {
                self.worktree = text(&item, "worktree");
                self.work = Some(work);
                self.work_at = at;
                self.snapshot = snapshot_of(&item);
                self.snapshot_removed = self
                    .snapshot
                    .as_ref()
                    .and_then(|snap| snap.stream.as_deref())
                    .and_then(|stream| stream.parse::<Id>().ok())
                    .is_some_and(|id| state.removed_streams.contains(&id));
                self.work_since = item.get("since").and_then(Value::as_u64);
            }
        }
        let note_id = ids.id(&kinds::NOTE, &self.token);
        self.notes = live(&kinds::NOTE, &note_id)
            .and_then(|mirror| items::winning(&kinds::NOTE, &note_id, &mirror.body, ids))
            .filter(|note| {
                text(note, "project")
                    .is_some_and(|project| projects::same(state, ids, &project, &self.project))
            })
            .and_then(|note| notes_of(&note))
            .unwrap_or_default();
        self
    }
}

/// The device ids that name this machine in a record: `device`, the one it
/// syncs under, and those it had before it signed out.
fn ids_here(state: &State, device: Id) -> Vec<String> {
    std::iter::once(&device)
        .chain(&state.earlier_devices)
        .map(Id::to_string)
        .collect()
}

/// This machine's records of `kind` not deleted, with their winning fields,
/// whose `field` names one of `here` and that `keep` takes.
fn ours(
    state: &State,
    ids: &Ids,
    kind: &Kind,
    field: &str,
    here: &[String],
    keep: impl Fn(&Fields) -> bool,
) -> Vec<(String, Fields)> {
    state
        .records
        .get(kind.kind)
        .into_iter()
        .flatten()
        .filter(|(_, mirror)| !mirror.gone && !mirror.deleting)
        .filter_map(|(key, mirror)| {
            let item = items::winning(kind, key, &mirror.body, ids)?;
            let mine = text(&item, field).is_some_and(|id| here.contains(&id)) && keep(&item);
            mine.then(|| (key.clone(), item))
        })
        .collect()
}

/// Marks each of `marked` held here for deletion. Answers whether any was.
fn mark_deleting(state: &mut State, marked: Vec<(&Kind, String)>, now: u64) -> bool {
    let mut any = false;
    for (kind, key) in marked {
        if held_newer(state, kind.kind) {
            continue;
        }
        let Some(mirror) = state
            .records
            .get_mut(kind.kind)
            .and_then(|records| records.get_mut(&key))
        else {
            continue;
        };
        if mirror.gone || mirror.deleting {
            continue;
        }
        // Queue before the record tombstone can be sent and its body lost.
        if kind.kind == kinds::SESSION.kind {
            if let Some(stream) = mirror
                .body
                .fields
                .get("stream")
                .and_then(|entry| entry.value.get("id"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<Id>().ok())
            {
                state.pending_delete_streams.insert(stream);
            }
            if let Some(stream) = state
                .conversations
                .remove(&key)
                .and_then(|checkpoint| checkpoint.stream)
            {
                state.pending_delete_streams.insert(stream);
            }
        }
        if kind.kind == kinds::WORK.kind {
            if let Some(stream) = mirror
                .body
                .fields
                .get("snapshot")
                .and_then(|entry| entry.value.get("stream"))
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<Id>().ok())
            {
                state.pending_delete_streams.insert(stream);
            }
        }
        mirror.pending.clear();
        mirror.deleting = true;
        mirror.too_large = false;
        mirror.changed_at = now;
        any = true;
    }
    any
}

/// Whether the project `id` has a `project` record with `sync` on.
pub(super) fn project_syncs(state: &State, ids: &Ids, id: &str) -> bool {
    projects::sync_of(state, ids, id) == Some(true)
}

/// Stamps each of `fields` whose value differs from the one the record
/// holds. Answers whether any was.
pub(super) fn stamp(
    state: &mut State,
    kind: &Kind,
    id: &str,
    fields: Map<String, Value>,
    device: Id,
    now: u64,
) -> bool {
    if held_newer(state, kind.kind) {
        return false;
    }
    let State { clock, records, .. } = state;
    let mirror = records
        .entry(kind.kind.to_string())
        .or_default()
        .entry(id.to_string())
        .or_default();
    let mut stamped = false;
    for (field, value) in fields {
        let held = mirror.body.fields.get(&field);
        let same = match held {
            Some(entry) => entry.value == value,
            None => value.is_null(),
        };
        if same && !mirror.gone && !mirror.deleting {
            continue;
        }
        let stamp = clock.stamp_over(held, now);
        mirror.body.set(&field, Entry::new(value, stamp, device));
        mirror.pending.insert(field);
        stamped = true;
    }
    if stamped {
        mirror.gone = false;
        mirror.deleting = false;
        mirror.too_large = false;
        mirror.changed_at = now;
    }
    stamped
}

fn opt_str(value: &Option<String>) -> Value {
    value.clone().map(Value::String).unwrap_or(Value::Null)
}

fn opt_u64(value: Option<u64>) -> Value {
    value.map(Value::from).unwrap_or(Value::Null)
}

fn text(item: &Fields, field: &str) -> Option<String> {
    item.get(field).and_then(Value::as_str).map(str::to_string)
}

/// How a checkout stands from its `work` record, when its fields have
/// their shapes; the changed files named are held to [`NAMED_MOST`].
fn work_of(item: &Fields) -> Option<WorkState> {
    let optional_text = |field: &str| -> Option<Option<String>> {
        match item.get(field) {
            None => Some(None),
            Some(Value::String(text)) => Some(Some(text.clone())),
            Some(_) => None,
        }
    };
    let mut changed: crate::work_state::Changed = match item.get("changed") {
        None => Default::default(),
        Some(changed) => serde_json::from_value(changed.clone()).ok()?,
    };
    changed.files.truncate(NAMED_MOST);
    Some(WorkState {
        branch: optional_text("branch")?,
        head: optional_text("head")?,
        upstream: optional_text("upstream")?,
        remote: item.get("remote").and_then(Value::as_bool).unwrap_or(true),
        fetched: item.get("fetched").and_then(Value::as_bool).unwrap_or(true),
        unavailable: item
            .get("unavailable")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        unpushed: match item.get("unpushed") {
            None => 0,
            Some(value) => value.as_u64()?,
        },
        changed,
    })
}

/// Reads and bounds a `work` record's `snapshot` field.
fn snapshot_of(item: &Fields) -> Option<WorkSnapshot> {
    let raw = item.get("snapshot")?;
    if raw.is_null() {
        return None;
    }
    let mut snapshot: WorkSnapshot = serde_json::from_value(raw.clone()).ok()?;
    if let Some(stream) = &snapshot.stream {
        if stream.parse::<Id>().is_err() {
            return None;
        }
    }
    if let Some(head) = &snapshot.head {
        let valid_hex =
            head.len() == 64 && head.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !valid_hex {
            return None;
        }
    }
    let held_back = snapshot.left_out.iter().any(|file| {
        matches!(
            file.reason,
            crate::work_snapshot::LeftOutReason::InCommit
                | crate::work_snapshot::LeftOutReason::ScanLimit
        )
    });
    if !snapshot.too_large && !held_back && (snapshot.stream.is_none() || snapshot.head.is_none()) {
        return None;
    }
    if snapshot.left_out.len() > LEFT_OUT_MOST {
        let extra = (snapshot.left_out.len() - LEFT_OUT_MOST) as u64;
        snapshot.left_out.truncate(LEFT_OUT_MOST);
        snapshot.left_out_more = snapshot.left_out_more.saturating_add(extra);
    }
    Some(snapshot)
}

/// A session's notes from its `note` record, when its fields have their
/// shapes; the newest [`NOTES_MOST`] notes and [`ITEMS_MOST`] items.
fn notes_of(item: &Fields) -> Option<NotesHere> {
    let read = |field: &str| item.get(field).cloned().unwrap_or(Value::Null);
    let mut notes: Vec<NoteLine> = match read("notes") {
        Value::Null => Vec::new(),
        value => serde_json::from_value(value).ok()?,
    };
    let mut held: Vec<ItemLine> = match read("items") {
        Value::Null => Vec::new(),
        value => serde_json::from_value(value).ok()?,
    };
    notes.drain(..notes.len().saturating_sub(NOTES_MOST));
    held.drain(..held.len().saturating_sub(ITEMS_MOST));
    Some(NotesHere {
        brief: serde_json::from_value(read("brief")).ok()?,
        notes,
        items: held,
    })
}
