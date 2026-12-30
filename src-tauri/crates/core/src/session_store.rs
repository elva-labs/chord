//! The session store kept by the core for the machine: which conversations
//! belong to Chord per project, the names kept for them, whether a name is
//! the user's own or a placeholder, and each conversation's session token.
//!
//! Kept in `sessions.json` under Chord's home, written atomically with
//! user-only permissions on Unix, serialized across processes with an
//! exclusive lock derived from the resolved target path, and served to the
//! window over the same command and event seam as settings and notes. A remote
//! machine runs its own core and keeps its own store for the projects on that
//! machine.
//!
//! Concurrency and retries use per-conversation compare-and-set versions and
//! disown tombstones. Each conversation has two independent versions:
//! `versions` for row state (membership, name, flags) and `token_versions` for
//! its identity token binding, so renames and token writes never conflict.
//! `SetToken` succeeds when no token is kept or the same token is already
//! kept, and conflicts when a different token is already bound. A same-token
//! write on a stale token version leaves the binding's metadata as it is, and
//! a guarded write (a startup replay) conflicts on any stale token version.
//! An id found for two live sessions at once is quarantined: the mark is kept
//! with the conversation and bumps its token version, whatever binding is
//! kept. While it stands every `SetToken` for the id conflicts, and only a
//! `Rebind` at the current token version replaces the kept token and lifts it.
//! `RemoveTokens` checks the token version. The first disown of a
//! conversation in a project records a tombstone and bumps the row version
//! even when the row is already absent.
//!
//! Each conversation's goal is kept here too, apart from the versions: the
//! window does not write it, and every change to it is the core's own,
//! made through [`SessionStore::edit_goal`], which tells the window of it
//! as [`crate::goals::GOAL_CHANGED`] or [`crate::goals::GOAL_CLEARED`].
//! The try of a goal line is reserved in `sessions.json.owed` before the
//! line goes, marked as gone once the session took it, and stays there
//! while the goal's new count of tries cannot be written: every write of
//! that goal, by any core on the store and after a restart, counts a try
//! that went first, and refuses while it cannot. A reservation found there
//! counts nothing and pauses its goal, since whether its line went is not
//! known.
//!
//! Forward compatibility follows the release rules: every field defaults on
//! read (a file without `versions`, `tokenVersions` or `tombstones` reads as
//! version 0 everywhere, and one without `goals` as no goals) and unknown
//! fields at the top level, inside a token entry or inside a goal are
//! preserved through writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::events::{self, Sink};
use crate::goals::{
    Checked, Goal, GoalChanged, GoalCleared, GoalGone, Owed, GOAL_CHANGED, GOAL_CLEARED,
};

/// The file's name under Chord's home directory.
pub const FILE: &str = "sessions.json";

const TOTAL_DECISION_BYTES: u64 = 64 * 1024 * 1024;
const DECISION_BYTES: u64 = 8 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
struct CallDecision {
    agent: String,
    call: String,
    decision: crate::conversation_policy::Decision,
}

/// Current schema version written to `sessions.json`.
pub const VERSION: u32 = 1;

/// Emitted whenever the session store changes on this core.
pub const SESSION_STORE_CHANGED: &str = "session_store_changed";

/// Path to `sessions.json` under Chord's home directory.
pub fn store_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(FILE)
}

/// The desktop keeps its starter list by conversation. Only a
/// non-quarantined binding on this machine can identify an account row.
pub fn desktop_starters(home: &Path) -> Option<BTreeMap<String, String>> {
    let data = match read_file(&store_path(home)) {
        Found::Whole(data) => data,
        Found::Missing | Found::Unreadable(_) => return None,
    };
    let starts = data.desktop_starts()?;
    Some(
        starts
            .filter_map(|(id, owner)| {
                let binding = data.tokens.get(id)?;
                Some((binding.token.clone(), owner.to_owned()))
            })
            .collect(),
    )
}

fn default_version() -> u32 {
    VERSION
}

/// A session's token as kept by the core, keyed by conversation id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptToken {
    pub token: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    /// Preserves fields written by a newer version of Chord.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// Where a conversation was forked from: the conversation it goes on from,
/// when, in milliseconds since the epoch, and the message of the user's it
/// was forked before, or None for the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forked {
    pub from: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Preserves fields written by a newer version of Chord.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// The earlier conversation of a row and its reversible replacements.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Continuation {
    pub from: Option<String>,
    pub back: Option<String>,
    pub took: Option<String>,
    pub extra: BTreeMap<String, Value>,
    raw: Option<Value>,
}

impl Continuation {
    /// Whether this version can read what it says.
    pub(crate) fn readable(&self) -> bool {
        self.raw.is_none()
    }

    /// Says only which conversation it went on from. One brought in from a
    /// window's own records does not say that the row took it over.
    pub(crate) fn plain(&self) -> bool {
        self.readable()
            && self.from.is_some()
            && self.back.is_none()
            && (self.took.is_none() || self.took == self.from)
    }
}

impl Serialize for Continuation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(raw) = &self.raw {
            return raw.serialize(serializer);
        }
        let mut fields = self.extra.clone();
        fields.insert("from".into(), serde_json::json!(self.from));
        fields.insert("back".into(), serde_json::json!(self.back));
        fields.insert("took".into(), serde_json::json!(self.took));
        fields.serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for Continuation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(deserializer)?;
        let parsed = (|| {
            let object = raw.as_object()?;
            let read = |key| match object.get(key) {
                None | Some(Value::Null) => Some(None),
                Some(Value::String(value)) => Some(Some(value.clone())),
                _ => None,
            };
            let mut extra: BTreeMap<_, _> = object.clone().into_iter().collect();
            for key in ["from", "back", "took"] {
                extra.remove(key);
            }
            Some(Self {
                from: read("from")?,
                back: read("back")?,
                took: read("took")?,
                extra,
                raw: None,
            })
        })();
        Ok(parsed.unwrap_or_else(|| Self {
            raw: Some(raw),
            ..Self::default()
        }))
    }
}

/// The last mode or selected policy confirmed by a run. The window
/// record at that point can be recognised even after the core restarts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunMode {
    pub harness: String,
    pub mode: String,
    pub window: Option<String>,
    pub most: Option<String>,
}

/// The full contents of `sessions.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionData {
    #[serde(default = "default_version")]
    pub version: u32,
    /// Monotonically increasing revision bumped on every write to `sessions.json`.
    #[serde(default)]
    pub revision: u64,
    /// Conversation ids Chord owns per project, in order.
    #[serde(default)]
    pub mine: BTreeMap<String, Vec<String>>,
    /// Kept display names by conversation id.
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Conversation ids whose kept name was given by the user.
    #[serde(default)]
    pub own_names: BTreeSet<String>,
    /// Conversation ids whose kept name is only a placeholder from the first message.
    #[serde(default)]
    pub placeholder_names: BTreeSet<String>,
    /// Session token, project and optional team by conversation id.
    #[serde(default)]
    pub tokens: BTreeMap<String, KeptToken>,
    /// Per-conversation row version bumped on every change to that
    /// conversation's membership, name or flags. Missing entries read as 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub versions: BTreeMap<String, u64>,
    /// Per-conversation token version bumped on every change to that
    /// conversation's token binding. Missing entries read as 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub token_versions: BTreeMap<String, u64>,
    /// Ambiguous ids whose kept token cannot be reused until a guarded rebind.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub quarantined: BTreeSet<String>,
    /// Disown tombstones per project (`project -> id -> version_at_disown`) so
    /// handover or stale retries cannot resurrect an archived row.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tombstones: BTreeMap<String, BTreeMap<String, u64>>,
    /// Each conversation's goal, by conversation id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub goals: BTreeMap<String, Goal>,
    /// Each conversation's goal that went since one was last kept, by
    /// conversation id, so that the harness's setting of it is cleared
    /// rather than taken up again as its session next starts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gone_goals: BTreeMap<String, GoalGone>,
    /// The checks of each conversation's goals, those replaced or cleared
    /// too, oldest first and bounded, by conversation id, until a while
    /// after its goal is no longer active. Written even where empty, so a
    /// window tells this core from one that keeps no checks.
    #[serde(default)]
    pub goal_checks: BTreeMap<String, Vec<Checked>>,
    /// Where each conversation forked in Chord was forked from, by its id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub forks: BTreeMap<String, Forked>,
    /// Row lineage, including explicit empty entries after undo or removal.
    #[serde(default)]
    pub continuations: BTreeMap<String, Continuation>,
    /// Whether each conversation's session reads only, as the core last
    /// ran it, by conversation id: kept by the core, so a session that
    /// ended where no window holds it starts again as it ran.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reads_only: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub run_modes: BTreeMap<String, RunMode>,
    /// Preserves top-level fields written by a newer version of Chord.
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

/// Records in `data` the checks of `goal`, conversation `id`'s, as it is
/// written in place of `before`.
fn record_checks(data: &mut SessionData, id: &str, before: Option<&Goal>, goal: &Goal) {
    let log = data.goal_checks.entry(id.to_string()).or_default();
    crate::goals::record_checks(log, before, goal);
    if log.is_empty() {
        data.goal_checks.remove(id);
    }
}

impl Default for SessionData {
    fn default() -> Self {
        Self {
            version: VERSION,
            revision: 0,
            mine: BTreeMap::new(),
            names: BTreeMap::new(),
            own_names: BTreeSet::new(),
            placeholder_names: BTreeSet::new(),
            tokens: BTreeMap::new(),
            versions: BTreeMap::new(),
            token_versions: BTreeMap::new(),
            quarantined: BTreeSet::new(),
            tombstones: BTreeMap::new(),
            goals: BTreeMap::new(),
            gone_goals: BTreeMap::new(),
            goal_checks: BTreeMap::new(),
            forks: BTreeMap::new(),
            continuations: BTreeMap::new(),
            reads_only: BTreeMap::new(),
            run_modes: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

/// The core's current state for one conversation id, returned on a
/// compare-and-set conflict so the window adopts the winning state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationEntry {
    pub id: String,
    pub version: u64,
    #[serde(default)]
    pub token_version: u64,
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub tombstoned_in: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub own: bool,
    #[serde(default)]
    pub placeholder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<KeptToken>,
    #[serde(default)]
    pub quarantined: bool,
}

/// Answer to `session_store_update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    /// True when the mutation was refused because the conversation's version
    /// changed (or a different token is already kept).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflict: bool,
    /// Store revision after the write, or current revision on conflict.
    pub revision: u64,
    /// Full store snapshot when `conflict` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<SessionData>,
    /// Current entry for the conflicting conversation when `conflict` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<ConversationEntry>,
    /// Current entries for all target conversations when a multi-id mutation conflicted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<ConversationEntry>,
}

impl SessionData {
    /// True when no sessions, names, flags or tokens are stored.
    pub fn is_empty(&self) -> bool {
        self.mine.is_empty()
            && self.names.is_empty()
            && self.own_names.is_empty()
            && self.placeholder_names.is_empty()
            && self.tokens.is_empty()
    }

    /// Current row version of `id` (membership, name, flags), defaulting to 0.
    pub fn version_of(&self, id: &str) -> u64 {
        self.versions.get(id).copied().unwrap_or(0)
    }

    /// Current token version of `id`, defaulting to 0.
    pub fn token_version_of(&self, id: &str) -> u64 {
        self.token_versions.get(id).copied().unwrap_or(0)
    }

    fn bump_version(&mut self, id: &str) -> u64 {
        let next = self.version_of(id).saturating_add(1);
        self.versions.insert(id.to_string(), next);
        next
    }

    fn bump_token_version(&mut self, id: &str) -> u64 {
        let next = self.token_version_of(id).saturating_add(1);
        self.token_versions.insert(id.to_string(), next);
        next
    }

    /// True when `id` has a disown tombstone under `project`.
    pub fn is_tombstoned(&self, project: &str, id: &str) -> bool {
        self.tombstones
            .get(project)
            .is_some_and(|ids| ids.contains_key(id))
    }

    /// Snapshot of everything currently kept for `id`.
    pub fn conversation_entry(&self, id: &str) -> ConversationEntry {
        let projects = self
            .mine
            .iter()
            .filter(|(_, ids)| ids.iter().any(|existing| existing == id))
            .map(|(project, _)| project.clone())
            .collect();
        let tombstoned_in = self
            .tombstones
            .iter()
            .filter(|(_, ids)| ids.contains_key(id))
            .map(|(project, _)| project.clone())
            .collect();
        ConversationEntry {
            id: id.to_string(),
            version: self.version_of(id),
            token_version: self.token_version_of(id),
            projects,
            tombstoned_in,
            name: self.names.get(id).cloned(),
            own: self.own_names.contains(id),
            placeholder: self.placeholder_names.contains(id),
            token: self.tokens.get(id).cloned(),
            quarantined: self.quarantined.contains(id),
        }
    }

    fn row_conversation_ids(&self) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        for list in self.mine.values() {
            for id in list {
                ids.insert(id.clone());
            }
        }
        for id in self.names.keys() {
            ids.insert(id.clone());
        }
        for id in &self.own_names {
            ids.insert(id.clone());
        }
        for id in &self.placeholder_names {
            ids.insert(id.clone());
        }
        for map in self.tombstones.values() {
            for id in map.keys() {
                ids.insert(id.clone());
            }
        }
        ids
    }

    /// Cleans up empty/duplicate entries while preserving order and unknown fields.
    pub fn sanitize(&mut self) {
        if self.version == 0 {
            self.version = VERSION;
        }
        let mut cleaned_mine = BTreeMap::new();
        for (project, ids) in std::mem::take(&mut self.mine) {
            if project.is_empty() {
                continue;
            }
            let mut seen = BTreeSet::new();
            let mut deduped = Vec::with_capacity(ids.len());
            for id in ids {
                if !id.is_empty() && seen.insert(id.clone()) {
                    deduped.push(id);
                }
            }
            if !deduped.is_empty() {
                cleaned_mine.insert(project, deduped);
            }
        }
        self.mine = cleaned_mine;

        self.quarantined.retain(|id| !id.is_empty());
        self.names.retain(|id, _| !id.is_empty());
        self.own_names.retain(|id| !id.is_empty());
        self.placeholder_names.retain(|id| !id.is_empty());
        self.tokens.retain(|id, kept| {
            !id.is_empty() && !kept.token.is_empty() && !kept.project.is_empty()
        });
        self.versions.retain(|id, ver| !id.is_empty() && *ver > 0);
        self.token_versions
            .retain(|id, ver| !id.is_empty() && *ver > 0);
        let mut cleaned_tombs = BTreeMap::new();
        for (project, ids) in std::mem::take(&mut self.tombstones) {
            if project.is_empty() {
                continue;
            }
            let mut kept = BTreeMap::new();
            for (id, ver) in ids {
                if !id.is_empty() {
                    let effective = ver.max(self.version_of(&id));
                    kept.insert(id.clone(), effective);
                    if effective > 0 && self.version_of(&id) < effective {
                        self.versions.insert(id, effective);
                    }
                }
            }
            if !kept.is_empty() {
                cleaned_tombs.insert(project, kept);
            }
        }
        self.tombstones = cleaned_tombs;
        self.goals
            .retain(|id, goal| !id.is_empty() && !goal.objective.is_empty());
    }

    /// Merges legacy window data into an existing store during handover:
    /// merges row state and token state independently per conversation, never
    /// re-adding a tombstoned id and never overwriting a conversation whose
    /// row or token version is already `> 0`.
    pub fn merge_from(&mut self, incoming: SessionData) -> bool {
        let mut changed = false;
        let existing_versions = self.versions.clone();
        let existing_token_versions = self.token_versions.clone();
        let existing_names: BTreeSet<String> = self.names.keys().cloned().collect();
        let mut touched_rows = BTreeSet::new();
        let mut touched_tokens = BTreeSet::new();

        for (project, ids) in incoming.mine {
            let tombstoned = self.tombstones.get(&project);
            let list = self.mine.entry(project.clone()).or_default();
            for id in ids {
                if tombstoned.is_some_and(|map| map.contains_key(&id)) {
                    continue;
                }
                if existing_versions.get(&id).copied().unwrap_or(0) > 0 {
                    continue;
                }
                if !list.iter().any(|existing| existing == &id) {
                    list.push(id.clone());
                    touched_rows.insert(id);
                    changed = true;
                }
            }
            if list.is_empty() {
                self.mine.remove(&project);
            }
        }

        for (id, name) in incoming.names {
            if existing_versions.get(&id).copied().unwrap_or(0) > 0 {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(slot) = self.names.entry(id.clone()) {
                slot.insert(name);
                touched_rows.insert(id);
                changed = true;
            }
        }
        for id in incoming.own_names {
            if existing_versions.get(&id).copied().unwrap_or(0) > 0 {
                continue;
            }
            if !existing_names.contains(&id) && self.own_names.insert(id.clone()) {
                touched_rows.insert(id);
                changed = true;
            }
        }
        for id in incoming.placeholder_names {
            if existing_versions.get(&id).copied().unwrap_or(0) > 0 {
                continue;
            }
            if !existing_names.contains(&id)
                && !self.own_names.contains(&id)
                && self.placeholder_names.insert(id.clone())
            {
                touched_rows.insert(id);
                changed = true;
            }
        }

        for (id, kept) in incoming.tokens {
            if existing_token_versions.get(&id).copied().unwrap_or(0) > 0 {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(slot) = self.tokens.entry(id.clone())
            {
                slot.insert(kept);
                touched_tokens.insert(id);
                changed = true;
            }
        }

        for id in touched_rows {
            if self.version_of(&id) == 0 {
                self.versions.insert(id, 1);
            }
        }
        for id in touched_tokens {
            if self.token_version_of(&id) == 0 {
                self.token_versions.insert(id, 1);
            }
        }

        changed
    }

    /// Keep a manual detachment after the row closes, only as long as
    /// this machine still holds the same conversation binding.
    fn desktop_snapshot(&self, snapshot: &Value) -> Value {
        let mut next = snapshot.clone();
        let mut detached = self
            .extra
            .get("desktop")
            .and_then(|desktop| desktop["detached"].as_object())
            .cloned()
            .unwrap_or_default();
        // The remote host owns its bindings. The viewing window checks
        // these tokens against that host's store when it loads the project.
        let mut remote = self
            .extra
            .get("desktop")
            .and_then(|desktop| desktop["remoteDetached"].as_object())
            .cloned()
            .unwrap_or_default();
        detached.retain(|id, token| {
            self.tokens
                .get(id)
                .is_some_and(|kept| token.as_str() == Some(&kept.token))
        });
        for row in snapshot["rows"]["open"].as_array().into_iter().flatten() {
            let Some(manual) = row["detached"].as_bool() else {
                continue;
            };
            let Some(id) = row["id"].as_str() else {
                continue;
            };
            let (Some(project), Some(token)) = (row["project"].as_str(), row["token"].as_str())
            else {
                continue;
            };
            if matches!(
                crate::remote_path::route(project),
                crate::remote_path::Route::Remote { .. }
            ) {
                let entries = remote
                    .entry(project)
                    .or_insert_with(|| serde_json::json!({}));
                if let Some(marks) = entries.as_object_mut() {
                    if manual {
                        marks.insert(id.to_owned(), Value::String(token.to_owned()));
                    } else if marks.get(id) == Some(&row["token"]) {
                        marks.remove(id);
                    }
                    if marks.is_empty() {
                        remote.remove(project);
                    }
                }
                continue;
            }
            let Some(binding) = self.tokens.get(id) else {
                continue;
            };
            if row["token"] != binding.token || row["project"] != binding.project {
                continue;
            }
            if manual {
                detached.insert(id.to_owned(), row["token"].clone());
            } else {
                detached.remove(id);
            }
        }
        if !remote.is_empty() {
            next["remoteDetached"] = Value::Object(remote);
        }
        if !detached.is_empty() {
            next["detached"] = Value::Object(detached);
        }
        // Whether each started conversation is still its starter's. A window
        // that has not read these marks says nothing of them, and they stand.
        let mut links = self
            .extra
            .get("desktop")
            .and_then(|desktop| desktop["links"].as_object())
            .cloned()
            .unwrap_or_default();
        links.retain(|id, _| self.tokens.contains_key(id));
        if let Some(said) = snapshot["links"].as_object() {
            links.extend(said.clone());
        }
        if !links.is_empty() {
            next["links"] = Value::Object(links);
        }
        next
    }

    /// The parts of the window's record that say something of conversations
    /// to whoever lists them: who started each, and which were opened by
    /// hand. The rest is for the window's own next start.
    fn desktop_shared(&self) -> [Option<&Value>; 3] {
        let desktop = self.extra.get("desktop");
        ["starters", "detached", "remoteDetached"].map(|part| desktop?.get(part))
    }

    fn desktop_starts(&self) -> Option<impl Iterator<Item = (&String, &str)>> {
        let starters = self.extra.get("desktop")?.get("starters")?.as_object()?;
        Some(starters.iter().filter_map(|(id, value)| {
            if self.quarantined.contains(id) || self.detached(id) {
                return None;
            }
            Some((id, value.as_str()?))
        }))
    }

    pub(crate) fn detached(&self, id: &str) -> bool {
        self.tokens.get(id).is_some_and(|kept| {
            self.extra
                .get("desktop")
                .is_some_and(|desktop| desktop["detached"][id] == kept.token)
        })
    }

    /// Applies one mutation in place, bumping the affected conversation's row
    /// or token version and updating disown tombstones. Returns whether
    /// anything changed.
    pub fn apply(&mut self, change: &Change) -> bool {
        match change {
            Change::Desktop { snapshot } => {
                if !snapshot.is_object() {
                    return false;
                }
                let next = self.desktop_snapshot(snapshot);
                if self.extra.get("desktop") == Some(&next) {
                    return false;
                }
                // A record the window has changed since is no longer the one
                // the run replaced, though it may come to say the same again.
                for (id, run) in &mut self.run_modes {
                    let limits = &next["limits"][id];
                    if run.window.is_some() && limits["mode"].as_str() != run.window.as_deref() {
                        run.window = None;
                    }
                    if run.most.is_some() && limits["most"].as_str() != run.most.as_deref() {
                        run.most = None;
                    }
                }
                self.extra.insert("desktop".into(), next);
                true
            }
            Change::Adopt { project, id } => {
                if project.is_empty() || id.is_empty() {
                    return false;
                }
                let removed_tomb = if let Some(tombs) = self.tombstones.get_mut(project) {
                    let removed = tombs.remove(id).is_some();
                    if tombs.is_empty() {
                        self.tombstones.remove(project);
                    }
                    removed
                } else {
                    false
                };
                let list = self.mine.entry(project.clone()).or_default();
                let added = if list.iter().any(|existing| existing == id) {
                    false
                } else {
                    list.push(id.clone());
                    true
                };
                if added || removed_tomb {
                    self.bump_version(id);
                    true
                } else {
                    false
                }
            }
            Change::Disown { project, id } => {
                if project.is_empty() || id.is_empty() {
                    return false;
                }
                let removed = if let Some(list) = self.mine.get_mut(project) {
                    let before = list.len();
                    list.retain(|existing| existing != id);
                    let changed = list.len() != before;
                    if list.is_empty() {
                        self.mine.remove(project);
                    }
                    changed
                } else {
                    false
                };
                // A quarantine with no token kept guards nothing once the row
                // is gone; one with a token kept still keeps a resume off it.
                if !self.tokens.contains_key(id) && self.quarantined.remove(id) {
                    self.bump_token_version(id);
                }
                if !removed && self.is_tombstoned(project, id) {
                    return false;
                }
                // Record a tombstone and version even when the row was already
                // absent so a later legacy handover cannot resurrect it.
                let ver = self.bump_version(id);
                self.tombstones
                    .entry(project.clone())
                    .or_default()
                    .insert(id.clone(), ver);
                true
            }
            Change::SetName {
                id,
                name,
                own,
                placeholder,
            } => {
                if id.is_empty() {
                    return false;
                }
                let mut changed = false;
                if self.names.get(id) != Some(name) {
                    self.names.insert(id.clone(), name.clone());
                    changed = true;
                }
                if let Some(is_own) = own {
                    let was = self.own_names.contains(id);
                    if *is_own && !was {
                        self.own_names.insert(id.clone());
                        changed = true;
                    } else if !*is_own && was {
                        self.own_names.remove(id);
                        changed = true;
                    }
                }
                if let Some(is_placeholder) = placeholder {
                    let was = self.placeholder_names.contains(id);
                    if *is_placeholder && !was {
                        self.placeholder_names.insert(id.clone());
                        changed = true;
                    } else if !*is_placeholder && was {
                        self.placeholder_names.remove(id);
                        changed = true;
                    }
                }
                if changed {
                    self.bump_version(id);
                }
                changed
            }
            Change::SetToken {
                id,
                token,
                project,
                team,
                ..
            }
            | Change::Rebind {
                id,
                token,
                project,
                team,
            } => {
                if id.is_empty() || token.is_empty() || project.is_empty() {
                    return false;
                }
                let extra = self
                    .tokens
                    .get(id)
                    .map(|existing| existing.extra.clone())
                    .unwrap_or_default();
                let next = KeptToken {
                    token: token.clone(),
                    project: project.clone(),
                    team: team.clone(),
                    extra,
                };
                let resolved =
                    matches!(change, Change::Rebind { .. }) && self.quarantined.remove(id);
                if self.tokens.get(id) == Some(&next) && !resolved {
                    return false;
                }
                self.tokens.insert(id.clone(), next);
                self.bump_token_version(id);
                true
            }
            Change::Quarantine { id } => {
                if id.is_empty() || !self.quarantined.insert(id.clone()) {
                    return false;
                }
                self.bump_token_version(id);
                true
            }
            Change::Fork {
                id,
                from,
                at,
                message,
            } => {
                if id.is_empty() || from.is_empty() || id == from || self.forks.contains_key(id) {
                    return false;
                }
                self.forks.insert(
                    id.clone(),
                    Forked {
                        from: from.clone(),
                        at: *at,
                        message: message.clone(),
                        extra: BTreeMap::new(),
                    },
                );
                self.bump_version(id);
                true
            }
            Change::Continuation {
                id,
                from,
                back,
                took,
                legacy,
                also,
            } => {
                let mut entries = also.clone();
                entries.insert(
                    id.clone(),
                    Continuation {
                        from: from.clone(),
                        back: back.clone(),
                        took: took.clone(),
                        ..Continuation::default()
                    },
                );
                let targets: Vec<_> = entries.keys().cloned().collect();
                let mut next = self.continuations.clone();
                for (id, entry) in entries {
                    if entry.raw.is_some()
                        || id.is_empty()
                        || [&entry.from, &entry.back, &entry.took]
                            .into_iter()
                            .flatten()
                            .any(|other| other.is_empty() || other == &id)
                    {
                        continue;
                    }
                    if *legacy && next.contains_key(&id) {
                        continue;
                    }
                    // A plain identification is write-once, except over one
                    // brought in from a window's own records, which is not
                    // proved. Replacements and undo move ancestry together
                    // with their back edge.
                    if entry.from.is_some()
                        && entry.from == entry.took
                        && entry.back.is_none()
                        && next.get(&id).is_some_and(|old| {
                            (old.from != entry.from || old.back.is_some())
                                && !(old.plain() && old.took.is_none())
                        })
                    {
                        continue;
                    }
                    let mut kept = next.get(&id).cloned().unwrap_or_default();
                    kept.raw = None;
                    kept.from = entry.from;
                    kept.back = entry.back;
                    kept.took = entry.took;
                    next.insert(id, kept);
                }
                for id in &targets {
                    let mut seen = BTreeSet::new();
                    let mut pending = Vec::new();
                    if let Some(entry) = next.get(id) {
                        pending.extend(entry.from.iter().chain(entry.back.iter()).cloned());
                    }
                    let mut cycle = false;
                    while let Some(here) = pending.pop() {
                        if &here == id {
                            cycle = true;
                            break;
                        }
                        if !seen.insert(here.clone()) {
                            continue;
                        }
                        if let Some(entry) = next.get(&here) {
                            pending.extend(entry.from.iter().chain(entry.back.iter()).cloned());
                        }
                    }
                    if cycle {
                        if let Some(entry) = next.get_mut(id) {
                            entry.from = None;
                            entry.back = None;
                        }
                    }
                }
                if next == self.continuations {
                    return false;
                }
                self.continuations = next;
                true
            }
            Change::RunMode { id, harness, mode } => {
                let Some(mode) = mode else {
                    return self
                        .run_modes
                        .get(id)
                        .is_some_and(|run| run.harness == *harness)
                        && self.run_modes.remove(id).is_some();
                };
                let window = self.extra.get("desktop").map(|it| &it["limits"][id]);
                let kept = RunMode {
                    harness: harness.clone(),
                    mode: mode.clone(),
                    window: window.and_then(|it| it["mode"].as_str()).map(str::to_owned),
                    most: window.and_then(|it| it["most"].as_str()).map(str::to_owned),
                };
                if id.is_empty() || self.run_modes.get(id) == Some(&kept) {
                    return false;
                }
                self.run_modes.insert(id.clone(), kept);
                true
            }
            Change::ReadsOnly { id, on } => {
                if id.is_empty() || self.reads_only.get(id) == Some(on) {
                    return false;
                }
                self.reads_only.insert(id.clone(), *on);
                true
            }
            Change::RemoveTokens { ids, expired } => {
                let mut changed = false;
                for id in ids {
                    // Only an expired conversation is gone. The row of
                    // another may be on its way back after a restart.
                    changed |= *expired && self.run_modes.remove(id).is_some();
                    let removed = self.tokens.remove(id).is_some();
                    let lifted = self.quarantined.remove(id);
                    if removed || lifted {
                        self.bump_token_version(id);
                        changed = true;
                    }
                }
                changed
            }
        }
    }
}

/// A single mutation applied to the session store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Change {
    /// The local desktop's open rows and their marks form one snapshot.
    Desktop { snapshot: Value },
    /// Marks a conversation as belonging to Chord under `project`.
    Adopt { project: String, id: String },
    /// Removes a conversation from Chord's own list under `project`, recording a tombstone.
    Disown { project: String, id: String },
    /// Sets a conversation's kept display name and optionally its `own` and
    /// `placeholder` flags.
    SetName {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<bool>,
    },
    /// Maps a conversation id to its session token, project and optional team.
    /// A guarded binding is a replay of an earlier write (startup recovery)
    /// and applies only at the token version it was based on.
    SetToken {
        id: String,
        token: String,
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        guarded: bool,
    },
    /// Marks an ambiguous id independently of concurrent token metadata edits.
    Quarantine { id: String },
    /// Replaces a quarantined binding at exactly the observed token version.
    Rebind {
        id: String,
        token: String,
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<String>,
    },
    /// Drops kept token mappings for the given conversation ids.
    RemoveTokens {
        ids: Vec<String>,
        /// A complete history no longer lists these conversations.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        expired: bool,
    },
    /// Records that a conversation was forked from another, once: a fork
    /// keeps the conversation it was forked from for good.
    Fork {
        id: String,
        from: String,
        at: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// Records whether a conversation's session reads only, as the core
    /// runs it.
    ReadsOnly { id: String, on: bool },
    /// Only the core running the conversation can confirm its mode.
    #[serde(skip)]
    RunMode {
        id: String,
        harness: String,
        /// None when the agent's terminal takes over.
        mode: Option<String>,
    },
    /// Sets a row's ancestry and reversible replacements atomically. Legacy
    /// imports fill only entries this store has never recorded.
    Continuation {
        id: String,
        from: Option<String>,
        back: Option<String>,
        took: Option<String>,
        #[serde(default)]
        legacy: bool,
        /// Other entries changed by the same reversible row transition.
        #[serde(default)]
        also: BTreeMap<String, Continuation>,
    },
}

impl Change {
    /// Conversation ids targeted by this change.
    pub fn target_ids(&self) -> Vec<&str> {
        match self {
            Change::Desktop { .. } => Vec::new(),
            Change::Adopt { id, .. }
            | Change::Disown { id, .. }
            | Change::SetName { id, .. }
            | Change::SetToken { id, .. }
            | Change::Rebind { id, .. }
            | Change::Quarantine { id }
            | Change::Fork { id, .. }
            | Change::Continuation { id, .. }
            | Change::RunMode { id, .. }
            | Change::ReadsOnly { id, .. } => vec![id.as_str()],
            Change::RemoveTokens { ids, .. } => ids.iter().map(String::as_str).collect(),
        }
    }
}

/// Answer to `session_store_get` and `session_store_hand_over`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    /// True when `sessions.json` exists on disk.
    pub stored: bool,
    /// True when `sessions.json` exists on disk but could not be read or parsed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
    pub data: SessionData,
}

/// Payload emitted with [`SESSION_STORE_CHANGED`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Changed {
    /// None for the local core; set to the remote host by the router when
    /// forwarded from a remote core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub data: SessionData,
}

enum Found {
    Whole(Box<SessionData>),
    Missing,
    Unreadable(String),
}

fn read_file(path: &Path) -> Found {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Found::Missing,
        Err(e) => return Found::Unreadable(format!("could not read {}: {e}", path.display())),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str::<SessionData>(text) {
        Ok(mut data) => {
            data.sanitize();
            Found::Whole(Box::new(data))
        }
        Err(e) => Found::Unreadable(format!("could not parse {}: {e}", path.display())),
    }
}

/// The tries owed to goals, by conversation, kept beside the store at
/// `resolved`.
type Owing = BTreeMap<String, Owed>;

/// Seconds since the epoch.
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn owed_path(resolved: &Path) -> Result<PathBuf, String> {
    sidecar_path(resolved, "owed")
}

/// The tries owed to goals beside the store at `resolved`. Read under the
/// store's lock.
fn read_owed(resolved: &Path) -> Result<Owing, String> {
    let path = owed_path(resolved)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("could not parse {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Owing::new()),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

/// Keeps `owed` beside the store at `resolved`, under the store's lock.
fn write_owed(resolved: &Path, owed: &Owing) -> Result<(), String> {
    let path = owed_path(resolved)?;
    if owed.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("could not remove {}: {e}", path.display())),
        };
    }
    let text = serde_json::to_string_pretty(owed).map_err(|e| e.to_string())?;
    write_atomic_resolved(&path, &text)
}

fn render(data: &SessionData) -> Result<String, String> {
    let text = serde_json::to_string_pretty(data)
        .map_err(|e| format!("could not format session store: {e}"))?;
    Ok(format!("{text}\n"))
}

/// Resolves symlink chains (including dangling links) and canonicalizes the
/// target or its deepest existing ancestor so aliased paths share one storage,
/// lock and staging identity.
fn resolve_path(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    for _ in 0..40 {
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => match std::fs::read_link(&current) {
                Ok(link) => {
                    current = if link.is_absolute() {
                        link
                    } else {
                        current
                            .parent()
                            .map(|parent| parent.join(&link))
                            .unwrap_or(link)
                    };
                }
                Err(_) => break,
            },
            _ => break,
        }
    }
    if let Ok(canon) = std::fs::canonicalize(&current) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut ancestor = current.as_path();
    while let Some(name) = ancestor.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = ancestor.parent() else {
            break;
        };
        ancestor = parent;
        if let Ok(mut base) = std::fs::canonicalize(ancestor) {
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return base;
        }
    }
    current
}

fn sidecar_path(resolved: &Path, suffix: &str) -> Result<PathBuf, String> {
    let name = resolved
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("path has no file name: {}", resolved.display()))?;
    Ok(resolved.with_file_name(format!("{name}.{suffix}")))
}

/// Acquires an exclusive cross-process lock derived from `resolved`.
pub(crate) fn lock_resolved(resolved: &Path) -> Result<File, String> {
    let lock = sidecar_path(resolved, "lock")?;
    if let Some(parent) = lock.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    let mut options = File::options();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&lock)
        .map_err(|e| format!("could not open {}: {e}", lock.display()))?;
    file.lock()
        .map_err(|e| format!("could not lock {}: {e}", lock.display()))?;
    Ok(file)
}

/// Writes `resolved` atomically under the caller's exclusive lock, using a
/// staging file beside `resolved`.
pub(crate) fn write_atomic_resolved(resolved: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;

    let parent = resolved
        .parent()
        .ok_or_else(|| format!("path has no parent: {}", resolved.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("could not create {}: {e}", parent.display()))?;

    let temporary = sidecar_path(resolved, "tmp")?;
    let _ = std::fs::remove_file(&temporary);

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let written = options.open(&temporary).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    written.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("could not write {}: {e}", temporary.display())
    })?;

    std::fs::rename(&temporary, resolved).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("could not write {}: {e}", resolved.display())
    })
}

fn conflict_outcome(data: &SessionData, targets: &[&str]) -> UpdateOutcome {
    let entries: Vec<ConversationEntry> = targets
        .iter()
        .filter(|id| !id.is_empty())
        .map(|id| data.conversation_entry(id))
        .collect();
    let entry = entries.first().cloned();
    UpdateOutcome {
        conflict: true,
        revision: data.revision,
        data: None,
        entry,
        entries: if entries.len() > 1 {
            entries
        } else {
            Vec::new()
        },
    }
}

/// The session store for one core instance (local or remote).
pub struct SessionStore {
    home: PathBuf,
    relay_starts: Mutex<Option<BTreeMap<String, Option<crate::usage::Start>>>>,
    path: PathBuf,
    sink: Arc<dyn Sink>,
    writing: Mutex<()>,
    /// The revision of the file this core's listeners know: the last one
    /// told, or the window's own record written since. None where the next
    /// write is to be told whatever it holds.
    known: Mutex<Option<u64>>,
}

impl SessionStore {
    pub fn new(home: &Path, sink: Arc<dyn Sink>) -> Self {
        Self {
            home: home.to_owned(),
            relay_starts: Mutex::default(),
            path: store_path(home),
            sink,
            writing: Mutex::new(()),
            known: Mutex::default(),
        }
    }

    /// Path to the backing `sessions.json` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Older versions preserve this table as an unknown top-level field.
    pub(crate) fn child_bound(
        &self,
        agent: &str,
        id: &str,
    ) -> Result<Option<(String, u8)>, String> {
        let stored = self.get()?;
        if stored.unreadable {
            return Err("cannot verify the saved child standing".into());
        }
        let Some(entry) = stored
            .data
            .extra
            .get("childBounds")
            .and_then(|table| table.get(agent))
            .and_then(|rows| rows.get(id))
        else {
            return Ok(None);
        };
        let bound = serde_json::from_value::<(String, u8)>(entry.clone())
            .map_err(|_| "invalid saved child standing")?;
        Ok(Some(bound))
    }

    /// The agent owns the ACP transcript. Chord's part of the record uses
    /// the conversation id as an opaque key, never as a path component.
    fn decision_path(&self, id: &str) -> PathBuf {
        use sha2::Digest;
        let key: String = sha2::Sha256::digest(id.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        self.path
            .with_file_name("permissions")
            .join(format!("{key}.jsonl"))
    }

    pub(crate) fn keep_decision(
        &self,
        agent: &str,
        id: &str,
        call: &str,
        decision: crate::conversation_policy::Decision,
    ) -> Result<(), String> {
        use std::io::Write;
        let mut line = serde_json::to_vec(&CallDecision {
            agent: agent.into(),
            call: call.into(),
            decision,
        })
        .map_err(|e| e.to_string())?;
        line.push(b'\n');
        // Serialize appends with removal across cores without reading or
        // announcing the session index.
        let _lock = lock_resolved(&resolve_path(&self.path))?;
        let path = self.decision_path(id);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut options = File::options();
        options.append(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|e| e.to_string())?;
        if file
            .metadata()
            .map_err(|e| e.to_string())?
            .len()
            .saturating_add(line.len() as u64)
            > DECISION_BYTES
        {
            return Err("conversation permission record is full".into());
        }
        Self::reserve_decision_bytes(&path, line.len() as u64).map_err(|e| e.to_string())?;
        file.write_all(&line).map_err(|e| e.to_string())
    }

    /// Reserve under the session lock before appending. An interrupted
    /// append can only overcount. Recount before evicting anything and
    /// whenever the fixed-width counter is absent or incomplete.
    fn reserve_decision_bytes(current: &Path, incoming: u64) -> std::io::Result<()> {
        let index = current.with_file_name("bytes");
        let reserved = std::fs::read(&index)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_le_bytes)
            .and_then(|n| n.checked_add(incoming))
            .filter(|&n| n <= TOTAL_DECISION_BYTES);
        let total = match reserved {
            Some(total) => total,
            None => Self::make_decision_room(current, incoming)?,
        };
        std::fs::write(index, total.to_le_bytes())
    }

    /// The caller holds the session lock. The current log is about to be
    /// the newest, even when several writes have the same timestamp.
    fn make_decision_room(current: &Path, incoming: u64) -> std::io::Result<u64> {
        let mut total = incoming;
        let mut logs = Vec::new();
        for entry in std::fs::read_dir(current.parent().unwrap())? {
            let entry = entry?;
            let path = entry.path();
            let Some(key) = path.file_stem().and_then(|v| v.to_str()) else {
                continue;
            };
            if path.extension().is_none_or(|ext| ext != "jsonl")
                || key.len() != 64
                || !key.bytes().all(|b| b.is_ascii_hexdigit())
                || !entry.file_type()?.is_file()
            {
                continue;
            }
            let meta = entry.metadata()?;
            total = total.saturating_add(meta.len());
            if path != current {
                logs.push((meta.modified()?, path, meta.len()));
            }
        }
        if total > TOTAL_DECISION_BYTES {
            logs.sort_unstable();
            for (_, path, bytes) in logs {
                std::fs::remove_file(path)?;
                total -= bytes;
                if total <= TOTAL_DECISION_BYTES * 9 / 10 {
                    break;
                }
            }
        }
        Ok(total)
    }

    pub(crate) fn decisions(
        &self,
        agent: &str,
        id: &str,
    ) -> BTreeMap<String, Vec<crate::conversation_policy::Decision>> {
        use std::io::{BufRead, BufReader, Read};
        let mut rows = BTreeMap::<_, Vec<_>>::new();
        let Ok(file) = File::open(self.decision_path(id)) else {
            return rows;
        };
        for line in BufReader::new(file.take(DECISION_BYTES))
            .split(b'\n')
            .map_while(Result::ok)
        {
            if let Ok(item) = serde_json::from_slice::<CallDecision>(&line) {
                if item.agent == agent {
                    rows.entry(item.call).or_default().push(item.decision);
                }
            }
        }
        rows
    }

    pub(crate) fn keep_child_bound(
        &self,
        agent: &str,
        id: &str,
        starter: &str,
        limit: u8,
    ) -> Result<(), String> {
        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let _lock = lock_resolved(&target)?;
        let mut data = match read_file(&target) {
            Found::Whole(data) => *data,
            Found::Missing => SessionData::default(),
            Found::Unreadable(reason) => return Err(reason),
        };
        let rows = data
            .extra
            .entry("childBounds".into())
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or("invalid child bounds")?
            .entry(agent)
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or("invalid harness child bounds")?;
        if let Some(entry) = rows.get(id) {
            let (_, old) = serde_json::from_value::<(String, u8)>(entry.clone())
                .map_err(|_| "invalid saved child standing")?;
            if old <= limit {
                return Ok(());
            }
        }
        rows.insert(id.to_string(), serde_json::json!([starter, limit]));
        data.revision = data.revision.saturating_add(1);
        write_atomic_resolved(&target, &render(&data)?)?;
        self.announce(&data);
        Ok(())
    }

    /// Keeps the first login for each key while its harness stays the same.
    pub fn keep_logins(
        &self,
        proposed: &[(String, crate::account_logins::Login)],
    ) -> Result<BTreeMap<String, crate::account_logins::Login>, String> {
        self.write_logins(proposed, false)
    }

    /// The placed conversation supersedes any older local copy.
    pub(crate) fn arrival_login(
        &self,
        id: &str,
        token: &str,
        login: crate::account_logins::Login,
    ) -> Result<(), String> {
        self.write_logins(
            &[
                (format!("{}:{id}", login.harness), login.clone()),
                (format!("token:{token}"), login),
            ],
            true,
        )
        .map(|_| ())
    }

    fn write_logins(
        &self,
        proposed: &[(String, crate::account_logins::Login)],
        replace: bool,
    ) -> Result<BTreeMap<String, crate::account_logins::Login>, String> {
        if proposed.is_empty() {
            return Ok(BTreeMap::new());
        }
        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let _lock = lock_resolved(&target)?;
        let mut data = match read_file(&target) {
            Found::Whole(data) => *data,
            Found::Missing => SessionData::default(),
            Found::Unreadable(reason) => return Err(reason),
        };
        let logins = data
            .extra
            .entry("sessionLogins".into())
            .or_insert_with(|| serde_json::json!({}));
        let logins = logins
            .as_object_mut()
            .ok_or("the saved session logins cannot be read")?;
        let mut result = BTreeMap::new();
        let mut changed = false;
        for (key, login) in proposed {
            let mut kept = match logins.get(key).filter(|_| !replace) {
                Some(value) => {
                    serde_json::from_value::<crate::account_logins::Login>(value.clone())
                        .map_err(|error| format!("the saved login cannot be read: {error}"))?
                }
                None => login.clone(),
            };
            if kept.harness != login.harness {
                kept = login.clone();
            }
            if !kept.existed && Path::new(&kept.folder).is_dir() {
                kept.existed = true;
            }
            let value = serde_json::to_value(&kept).map_err(|error| error.to_string())?;
            if logins.get(key) != Some(&value) {
                logins.insert(key.clone(), value);
                changed = true;
            }
            result.insert(key.clone(), kept);
        }
        if changed {
            data.revision = data.revision.saturating_add(1);
            write_atomic_resolved(&target, &render(&data)?)?;
            self.announce(&data);
        }
        Ok(result)
    }

    /// Reads or keeps a session's first resolved login under the cross-process lock.
    pub fn keep_login(
        &self,
        key: &str,
        login: &crate::account_logins::Login,
    ) -> Result<crate::account_logins::Login, String> {
        self.keep_logins(&[(key.into(), login.clone())])?
            .remove(key)
            .ok_or_else(|| "the login was not kept".into())
    }

    /// A briefing names a fresh conversation's predecessor. A repair also
    /// compares the edge inspected outside the lock. A detached row or a
    /// reversible replacement never acquires an edge from a briefing.
    pub(crate) fn link_briefing(
        &self,
        id: &str,
        from: &str,
        expected: Option<&str>,
        binding: Option<(&str, &str)>,
    ) -> Result<bool, String> {
        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let _file_lock = lock_resolved(&target)?;
        let Found::Whole(mut data) = read_file(&target) else {
            return Ok(false);
        };
        if id == from
            || id.is_empty()
            || from.is_empty()
            || data.quarantined.contains(id)
            || data.quarantined.contains(from)
        {
            return Ok(false);
        }
        let old = data.continuations.get(id);
        if let Some(link) = old {
            if !link.plain() {
                return Ok(false);
            }
        }
        if let Some(previous) = expected {
            if old.and_then(|link| link.from.as_deref()) != Some(previous) || previous == from {
                return Ok(false);
            }
        }
        if let (Some(a), Some(b)) = (data.tokens.get(id), data.tokens.get(from)) {
            if a.token != b.token || a.project != b.project {
                return Ok(false);
            }
        }
        let mut changed = old.and_then(|link| link.from.as_deref()) != Some(from);
        if changed {
            let extra = data
                .continuations
                .remove(id)
                .map(|link| link.extra)
                .unwrap_or_default();
            data.apply(&Change::Continuation {
                id: id.into(),
                from: Some(from.into()),
                took: Some(from.into()),
                back: None,
                legacy: false,
                also: BTreeMap::new(),
            });
            let Some(link) = data.continuations.get_mut(id) else {
                return Ok(false);
            };
            if link.from.is_none() {
                return Ok(false);
            }
            link.extra = extra;
        }
        if let Some((token, project)) = binding {
            if data.is_tombstoned(project, id)
                || [from, id].iter().any(|key| {
                    data.tokens
                        .get(*key)
                        .is_some_and(|kept| kept.token != token)
                })
            {
                return Ok(false);
            }
            if !data.tokens.contains_key(id) {
                changed |= data.apply(&Change::SetToken {
                    id: id.into(),
                    token: token.into(),
                    project: project.into(),
                    team: data.tokens.get(from).and_then(|kept| kept.team.clone()),
                    guarded: false,
                });
            }
            changed |= data.apply(&Change::Adopt {
                id: id.into(),
                project: project.into(),
            });
        }
        if changed {
            data.revision = data.revision.saturating_add(1);
            write_atomic_resolved(&target, &render(&data)?)?;
            self.announce(&data);
        }
        Ok(changed)
    }

    /// Reads the store fresh without creating any file.
    pub fn get(&self) -> Result<Stored, String> {
        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let lock = sidecar_path(&target, "lock")?;
        if !target.exists() && !lock.exists() {
            return Ok(Stored {
                stored: false,
                unreadable: false,
                data: SessionData::default(),
            });
        }
        let _file_lock = lock_resolved(&target)?;
        Ok(match read_file(&target) {
            Found::Whole(mut data) => {
                self.settle_owed(&target, &mut data);
                Stored {
                    stored: true,
                    unreadable: false,
                    data: *data,
                }
            }
            Found::Missing => Stored {
                stored: false,
                unreadable: false,
                data: SessionData::default(),
            },
            Found::Unreadable(reason) => {
                eprintln!("chord: {reason}");
                Stored {
                    stored: true,
                    unreadable: true,
                    data: SessionData::default(),
                }
            }
        })
    }

    /// One-time handover from a window install. Creates `sessions.json` when
    /// missing (initializing every handed-over conversation's row and token
    /// version to 1 where present), or merges `held` per conversation into an
    /// existing file without re-adding tombstoned rows or overwriting
    /// conversations that already have a version. An unreadable file is left
    /// untouched.
    pub fn hand_over(&self, mut held: SessionData) -> Result<Stored, String> {
        held.sanitize();
        held.versions.clear();
        held.token_versions.clear();
        held.quarantined.clear();
        held.tombstones.clear();
        held.goals.clear();
        held.gone_goals.clear();
        held.goal_checks.clear();
        held.revision = 0;

        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let _file_lock = lock_resolved(&target)?;
        match read_file(&target) {
            Found::Whole(mut existing) => {
                self.settle_owed(&target, &mut existing);
                if existing.merge_from(held) {
                    existing.revision = existing.revision.saturating_add(1);
                    write_atomic_resolved(&target, &render(&existing)?)?;
                    self.announce(&existing);
                }
                Ok(Stored {
                    stored: true,
                    unreadable: false,
                    data: *existing,
                })
            }
            Found::Unreadable(reason) => {
                eprintln!("chord: {reason}");
                Ok(Stored {
                    stored: true,
                    unreadable: true,
                    data: SessionData::default(),
                })
            }
            Found::Missing => {
                held.revision = 1;
                for id in held.row_conversation_ids() {
                    held.versions.insert(id, 1);
                }
                for id in held.tokens.keys().cloned().collect::<Vec<_>>() {
                    held.token_versions.insert(id, 1);
                }
                write_atomic_resolved(&target, &render(&held)?)?;
                self.announce(&held);
                Ok(Stored {
                    stored: true,
                    unreadable: false,
                    data: held,
                })
            }
        }
    }

    /// Applies one change atomically on top of a fresh read under the
    /// cross-process lock:
    /// - Row edits (`Adopt`, `Disown`, `SetName`) check `versions[id]`.
    /// - `SetToken` conflicts when a different token is already bound. With no
    ///   token kept it succeeds whatever its base. With the same token kept and
    ///   a stale base it is acknowledged with the current binding unchanged, so
    ///   team or project metadata changes need the current `token_versions[id]`.
    ///   A guarded `SetToken` also conflicts on any stale base, and every
    ///   `SetToken` conflicts while the id is quarantined.
    /// - `Quarantine` applies at any base.
    /// - `Rebind` applies only while the id is quarantined and at exactly the
    ///   current `token_versions[id]`.
    /// - `RemoveTokens` checks `token_versions[id]`.
    pub fn update(
        &self,
        change: &Change,
        base_version: Option<u64>,
    ) -> Result<UpdateOutcome, String> {
        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let _file_lock = lock_resolved(&target)?;
        let mut data = match read_file(&target) {
            Found::Whole(data) => *data,
            Found::Missing => {
                return Err(
                    "the session store has not been initialized yet; hand over first".into(),
                );
            }
            Found::Unreadable(reason) => {
                eprintln!("chord: {reason}");
                return Err(reason);
            }
        };

        let targets = change.target_ids();
        match change {
            Change::Adopt { .. } | Change::Disown { .. } | Change::SetName { .. } => {
                if let Some(expected) = base_version {
                    if targets
                        .iter()
                        .any(|id| !id.is_empty() && data.version_of(id) != expected)
                    {
                        return Ok(conflict_outcome(&data, &targets));
                    }
                }
            }
            Change::SetToken {
                id, token, guarded, ..
            } => {
                let kept = data.tokens.get(id);
                let stale = base_version.is_some_and(|base| data.token_version_of(id) != base);
                if data.quarantined.contains(id)
                    || kept.is_some_and(|existing| existing.token != *token)
                    || (*guarded && stale)
                {
                    return Ok(conflict_outcome(&data, &targets));
                }
                if kept.is_some() && stale {
                    let revision = data.revision;
                    return Ok(UpdateOutcome {
                        conflict: false,
                        revision,
                        data: Some(data),
                        entry: None,
                        entries: Vec::new(),
                    });
                }
            }
            Change::Quarantine { .. }
            | Change::Fork { .. }
            | Change::RunMode { .. }
            | Change::ReadsOnly { .. }
            | Change::Desktop { .. }
            | Change::Continuation { .. } => {}
            Change::Rebind { id, .. } => {
                // Another writer bound the id first and wins; the resumed run's token stays unsaved.
                if !data.quarantined.contains(id) || base_version != Some(data.token_version_of(id))
                {
                    return Ok(conflict_outcome(&data, &targets));
                }
            }
            Change::RemoveTokens { .. } => {
                if let Some(expected) = base_version {
                    if targets
                        .iter()
                        .any(|id| !id.is_empty() && data.token_version_of(id) != expected)
                    {
                        return Ok(conflict_outcome(&data, &targets));
                    }
                }
            }
        }

        let desktop = matches!(change, Change::Desktop { .. });
        // Another Chord on the same file tells only its own listeners, so
        // what it wrote is told here with the next write.
        let known = *self.known() == Some(data.revision);
        let shared = (desktop && known).then(|| data.desktop_shared().map(|part| part.cloned()));
        if data.apply(change) {
            data.revision = data.revision.saturating_add(1);
            write_atomic_resolved(&target, &render(&data)?)?;
            if let Change::RemoveTokens { ids, expired: true } = change {
                for id in ids {
                    let path = self.decision_path(id);
                    match std::fs::remove_file(&path) {
                        Ok(()) => {
                            let _ = std::fs::remove_file(path.with_file_name("bytes"));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => eprintln!("Could not remove permission record: {e}"),
                    }
                }
            }
            // The window writes its record many times over as sessions come
            // up, and nobody else reads it: only what it shares is told.
            if shared
                .is_none_or(|before| data.desktop_shared() != before.each_ref().map(Option::as_ref))
            {
                self.announce(&data);
            } else if let Some(known) = self.known().as_mut() {
                *known = data.revision;
            }
        }
        let revision = data.revision;
        Ok(UpdateOutcome {
            conflict: false,
            revision,
            // The window that sent its record has it, and is told the rest.
            data: (!desktop).then_some(data),
            entry: None,
            entries: Vec::new(),
        })
    }

    /// Whether a goal can be kept: the store was handed over and can be
    /// read. Says why not where it cannot.
    pub fn keeps_goals(&self) -> Result<(), String> {
        let stored = self.get()?;
        if !stored.stored || stored.unreadable {
            return Err("the session store is not there to keep a goal in".to_string());
        }
        Ok(())
    }

    /// The goal of a conversation.
    pub fn goal(&self, id: &str) -> Result<Option<Goal>, String> {
        Ok(self.get()?.data.goals.get(id).cloned())
    }

    /// The goal kept for conversation `id` as the store's file last had
    /// it, read without the store's lock and without applying what is
    /// owed to it: every write replaces the file whole, so a read sees
    /// one write or the one before it. None where the file cannot be read.
    pub fn peek_goal(&self, id: &str) -> Option<Goal> {
        match read_file(&resolve_path(&self.path)) {
            Found::Whole(data) => data.goals.get(id).cloned(),
            Found::Missing | Found::Unreadable(_) => None,
        }
    }

    /// Writes the try owed to the goal of conversation `id`, if one is.
    /// Where it cannot be written, says why.
    pub fn settle_goal(&self, id: &str) -> Result<(), String> {
        self.edit_goal(id, Ok).map(|_| ())
    }

    /// The goal of conversation `id` that went since one was last kept,
    /// if any.
    pub fn goal_gone(&self, id: &str) -> Result<Option<GoalGone>, String> {
        Ok(self.get()?.data.gone_goals.get(id).cloned())
    }

    /// Answers what `hold` makes of the goal kept for conversation `id`,
    /// read under the cross-process lock, which is held until `hold`
    /// returns and what it hands back to keep is written, so that no other
    /// Chord on the store changes the goal meanwhile. `hold` hands back a
    /// goal to keep in place of the one it was given, or None to leave the
    /// store as it is; a goal written is told to the window as
    /// [`Self::edit_goal`] tells it. A try owed to the goal is written
    /// first, as [`Self::edit_goal`] does: where it cannot be, `hold` is
    /// not run and the answer says why.
    pub fn hold_goal<R>(
        &self,
        id: &str,
        hold: impl FnOnce(Option<Goal>) -> (R, Option<Goal>),
    ) -> Result<(R, Result<(), String>), String> {
        let mut answer = None;
        let kept = self.edit_goal(id, |kept| {
            let (held, next) = hold(kept.clone());
            answer = Some(held);
            Ok(next.or(kept))
        });
        match (answer, kept) {
            (Some(held), kept) => Ok((held, kept.map(|_| ()))),
            (None, Err(error)) => Err(error),
            (None, Ok(_)) => Err("the session store did not hold the goal".into()),
        }
    }

    /// Applies the tries owed beside the store at `target` to `data`, read
    /// under the store's lock, where no goal line is on its way: a try
    /// whose line went is counted, and a reservation pauses its goal for
    /// [`crate::goals::UNKNOWN_LINE`]. Each read does it, so the window
    /// shows a goal so paused, and why, from the moment the store is read.
    /// Where the store cannot be written, `data` still shows them and the
    /// journal stays for the next read or write.
    fn settle_owed(&self, target: &Path, data: &mut SessionData) {
        let owed = match read_owed(target) {
            Ok(owed) if owed.is_empty() => return,
            Ok(owed) => owed,
            Err(error) => {
                eprintln!("chord: {error}");
                return;
            }
        };
        let now = now_secs();
        let mut settled = data.clone();
        let changed: Vec<&String> = owed
            .iter()
            .filter(|(id, debt)| {
                let before = settled.goals.get(*id).cloned();
                let applied = settled
                    .goals
                    .get_mut(*id)
                    .is_some_and(|goal| debt.apply(goal, now));
                if let Some(goal) = settled.goals.get(*id).cloned().filter(|_| applied) {
                    record_checks(&mut settled, id, before.as_ref(), &goal);
                }
                applied
            })
            .map(|(id, _)| id)
            .collect();
        if !changed.is_empty() {
            settled.revision = settled.revision.saturating_add(1);
            if let Err(error) =
                render(&settled).and_then(|text| write_atomic_resolved(target, &text))
            {
                eprintln!("chord: the tries owed to goals are not written yet: {error}");
                settled.revision = data.revision;
                *data = settled;
                return;
            }
            *data = settled;
            for id in changed {
                self.told(data, id, data.goals.get(id));
            }
        }
        if let Err(error) = write_owed(target, &Owing::new()) {
            // Kept, it changes nothing more: the goals are past it.
            eprintln!("chord: {error}");
        }
    }

    /// Changes the goal of conversation `id` on a fresh read under the
    /// cross-process lock: `edit` is given the goal kept, if any, and
    /// answers with the one to keep, None to clear it, or an error that
    /// leaves the store as it was. A try owed to the goal is written
    /// first, and while it cannot be, nothing is changed and the answer
    /// says why. A change is written and told to the window; the answer is
    /// the goal kept after it. A goal kept in place of another, or after
    /// one went, keeps the messages of that one's commands that had no
    /// answer, as [`Goal::replacing`] says.
    pub fn edit_goal(
        &self,
        id: &str,
        edit: impl FnOnce(Option<Goal>) -> Result<Option<Goal>, String>,
    ) -> Result<Option<Goal>, String> {
        self.edit_goal_owing(id, |kept, _| edit(kept))
    }

    /// As [`SessionStore::edit_goal`], with `edit` also given `owe`, which
    /// keeps the try of a goal line beside the goals, or with None drops
    /// it again, and fails where it cannot. Kept, the try stands for the
    /// change `edit` answers with until that is written: where it cannot
    /// be, or `edit` fails, it stays beside the goal, counted by the next
    /// write where it is marked as gone and pausing the goal where it is
    /// only reserved.
    pub fn edit_goal_owing(
        &self,
        id: &str,
        edit: impl FnOnce(
            Option<Goal>,
            &mut dyn FnMut(Option<&Owed>) -> Result<(), String>,
        ) -> Result<Option<Goal>, String>,
    ) -> Result<Option<Goal>, String> {
        if id.is_empty() {
            return Err("a goal belongs to a conversation, and none was named".into());
        }
        let _guard = self
            .writing
            .lock()
            .map_err(|_| "the session store is stuck")?;
        let target = resolve_path(&self.path);
        let _file_lock = lock_resolved(&target)?;
        let mut data = match read_file(&target) {
            Found::Whole(data) => *data,
            Found::Missing => {
                return Err(
                    "the session store has not been initialized yet; hand over first".into(),
                );
            }
            Found::Unreadable(reason) => {
                eprintln!("chord: {reason}");
                return Err(reason);
            }
        };
        let mut owed = read_owed(&target)?;
        if let Some(debt) = owed.remove(id) {
            // Under the lock no line is on its way, so a reservation here
            // was left by a Chord that stopped before it heard back: the
            // goal waits for the user instead of counting a try that may
            // not have gone.
            let before = data.goals.get(id).cloned();
            let changed = data
                .goals
                .get_mut(id)
                .is_some_and(|goal| debt.apply(goal, now_secs()));
            if changed {
                if let Some(goal) = data.goals.get(id).cloned() {
                    record_checks(&mut data, id, before.as_ref(), &goal);
                }
                data.revision = data.revision.saturating_add(1);
                write_atomic_resolved(&target, &render(&data)?).map_err(|error| {
                    if debt.went {
                        format!("a goal line went whose try is not counted yet: {error}")
                    } else {
                        format!(
                            "a goal line may have gone, and its goal is not paused yet: {error}"
                        )
                    }
                })?;
                self.told(&data, id, data.goals.get(id));
            }
            if let Err(error) = write_owed(&target, &owed) {
                // Kept, it changes nothing more: the goal is past it.
                eprintln!("chord: {error}");
            }
        }
        let kept = data.goals.get(id).cloned();
        let mut owing = false;
        let mut next = edit(kept.clone(), &mut |debt| {
            match debt {
                Some(debt) => owed.insert(id.to_string(), debt.clone()),
                None => owed.remove(id),
            };
            owing = debt.is_some();
            write_owed(&target, &owed)
        })?;
        if let Some(goal) = next.as_mut() {
            match &kept {
                Some(before) if before.generation != goal.generation => goal.replacing(before),
                Some(_) => {}
                None => {
                    if let Some(gone) = data.gone_goals.get(id) {
                        goal.replacing_gone(gone);
                    }
                }
            }
        }
        if let Some(goal) = &next {
            if goal.objective.is_empty() {
                return Err("a goal needs an objective".into());
            }
        }
        if next == kept {
            return Ok(next);
        }
        if let Some(goal) = &next {
            record_checks(&mut data, id, kept.as_ref(), goal);
        }
        let now = now_secs();
        let goals = &data.goals;
        data.goal_checks.retain(|conversation, log| {
            let goal = if conversation == id {
                next.as_ref()
            } else {
                goals.get(conversation)
            };
            !log.is_empty() && !crate::goals::checks_lapsed(log, goal, now)
        });
        match (&next, kept) {
            (Some(goal), _) => {
                data.goals.insert(id.to_string(), goal.clone());
                data.gone_goals.remove(id);
            }
            (None, Some(gone)) => {
                data.goals.remove(id);
                data.gone_goals.insert(
                    id.to_string(),
                    GoalGone {
                        setting: gone.native.as_ref().and_then(|native| native.setting),
                        asked: gone
                            .native
                            .as_ref()
                            .map(|native| native.messages().cloned().collect())
                            .unwrap_or_default(),
                        generation: gone.generation,
                        objective: gone.objective,
                        at: crate::integrated::now_millis(),
                    },
                );
            }
            (None, None) => {}
        }
        data.revision = data.revision.saturating_add(1);
        write_atomic_resolved(&target, &render(&data)?)?;
        self.told(&data, id, next.as_ref());
        if owing {
            owed.remove(id);
            if let Err(error) = write_owed(&target, &owed) {
                // Kept, it counts nothing more: the goal's tries are past it.
                eprintln!("chord: {error}");
            }
        }
        Ok(next)
    }

    /// The kept checks of the goals of conversation `id`, oldest first.
    pub fn goal_checks(&self, id: &str) -> Result<Vec<Checked>, String> {
        Ok(self
            .get()?
            .data
            .goal_checks
            .get(id)
            .cloned()
            .unwrap_or_default())
    }

    /// Tells the window of the store as `data` has it, and of the goal of
    /// conversation `id` there, `goal`.
    fn told(&self, data: &SessionData, id: &str, goal: Option<&Goal>) {
        self.announce(data);
        match goal {
            Some(goal) => events::emit(
                &self.sink,
                GOAL_CHANGED,
                &GoalChanged {
                    host: None,
                    conversation: id.to_string(),
                    goal: goal.clone(),
                },
            ),
            None => events::emit(
                &self.sink,
                GOAL_CLEARED,
                &GoalCleared {
                    host: None,
                    conversation: id.to_string(),
                },
            ),
        }
    }

    /// Each desktop remembers its own starts. Supplement outgoing
    /// snapshots with those logged on this machine by any desktop.
    /// Cache by token while a relay is reading the store, including misses.
    pub(crate) fn relay_history(&self, data: &mut SessionData, serving: bool) {
        let starts = self.logged_starters(data, serving);
        if !starts.is_empty() {
            data.extra.insert(
                "usageStarters".into(),
                serde_json::json!(starts.keys().collect::<Vec<_>>()),
            );
            data.extra
                .insert("usageOwners".into(), serde_json::json!(starts));
        }
    }

    /// The headless list uses the same conversation bindings as relay history.
    pub(crate) fn held_starters(&self, data: &SessionData) -> BTreeMap<String, String> {
        let mut starts = self.logged_starters(data, true);
        if let Some(desktop) = data.desktop_starts() {
            starts.extend(desktop.map(|(id, owner)| (id.clone(), owner.to_owned())));
        }
        // A successor without a transcript leaves the earlier conversation visible.
        let mut pending: Vec<_> = starts.keys().cloned().collect();
        while let Some(id) = pending.pop() {
            let Some(link) = data.continuations.get(&id) else {
                continue;
            };
            for earlier in [&link.from, &link.back].into_iter().flatten() {
                if !starts.contains_key(earlier)
                    && !data.quarantined.contains(earlier)
                    && !data.detached(earlier)
                {
                    starts.insert(earlier.clone(), starts[&id].clone());
                    pending.push(earlier.clone());
                }
            }
        }
        starts
    }

    fn logged_starters(&self, data: &SessionData, serving: bool) -> BTreeMap<String, String> {
        let mut cache = self
            .relay_starts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if serving {
            cache.get_or_insert_default();
        }
        let Some(cache) = cache.as_mut() else {
            return BTreeMap::new();
        };
        let mut bindings = BTreeMap::<&str, Vec<&str>>::new();
        for (id, kept) in &data.tokens {
            bindings.entry(&kept.token).or_default().push(id);
        }
        cache.retain(|token, _| bindings.contains_key(token.as_str()));
        let mut starts = BTreeMap::new();
        for (token, ids) in bindings {
            if !cache.contains_key(token) {
                let Ok(start) = crate::usage::start(&self.home, token) else {
                    continue;
                };
                cache.insert(token.to_owned(), start);
            }
            let Some(start) = &cache[token] else { continue };
            // A start may precede the harness assigning a conversation
            // id. A shared token alone cannot identify the child.
            let child = match start.id.as_deref() {
                Some(id) if ids.contains(&id) => id,
                None if ids.len() == 1 => ids[0],
                _ => continue,
            };
            if !data.quarantined.contains(child) {
                // Outside callers are identified by folder in the log only.
                let owner = if crate::account_crypto::wire::is_valid_record_id(&start.owner) {
                    start.owner.clone()
                } else {
                    String::new()
                };
                starts.insert(child.to_owned(), owner);
            }
        }
        // A start names the first conversation. Follow explicit fresh
        // runs and replacements even when the new id has a new token.
        let mut next = BTreeMap::<&str, Vec<&str>>::new();
        for (id, link) in &data.continuations {
            for earlier in [link.from.as_deref(), link.back.as_deref()]
                .into_iter()
                .flatten()
            {
                next.entry(earlier).or_default().push(id);
            }
        }
        let mut pending: Vec<_> = starts.keys().cloned().collect();
        while let Some(id) = pending.pop() {
            for child in next.remove(id.as_str()).unwrap_or_default() {
                if !data.quarantined.contains(child) && !starts.contains_key(child) {
                    starts.insert(child.to_owned(), starts[&id].clone());
                    pending.push(child.to_owned());
                }
            }
        }
        starts.retain(|id, _| !data.detached(id));
        starts
    }

    /// Reads the start of `token` again. Where a relay was told of the
    /// conversation without it, the next write tells whose it is.
    pub(crate) fn usage_started(&self, token: &str) {
        let told_without = self
            .relay_starts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .and_then(|cache| cache.remove(token))
            .is_some();
        if told_without {
            *self.known() = None;
        }
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Option<u64>> {
        self.known
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn announce(&self, data: &SessionData) {
        *self.known() = Some(data.revision);
        let mut data = data.clone();
        self.relay_history(&mut data, false);
        events::emit(
            &self.sink,
            SESSION_STORE_CHANGED,
            &Changed { host: None, data },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[derive(Default)]
    struct RecordingSink {
        events: Mutex<Vec<(String, Value)>>,
    }

    impl Sink for RecordingSink {
        fn emit(&self, event: &str, payload: Value) {
            self.events
                .lock()
                .unwrap()
                .push((event.to_string(), payload));
        }
    }

    impl RecordingSink {
        fn take(&self) -> Vec<(String, Value)> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    fn make_store() -> (Scratch, Arc<RecordingSink>, SessionStore) {
        let home = Scratch::new("session-store");
        let sink = Arc::new(RecordingSink::default());
        let store = SessionStore::new(home.path(), Arc::clone(&sink) as Arc<dyn Sink>);
        (home, sink, store)
    }

    #[test]
    fn decisions_survive_a_reopen_by_agent_session_and_call() {
        let (home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        sink.take();
        let before = std::fs::read(store.path()).unwrap();
        let tap = crate::conversation_policy::DecisionSink {
            sink: sink.clone(),
            store: Arc::new(store),
            agent: "added".into(),
            session: Default::default(),
        };
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            serde_json::json!({"type":"ready","sessionId":"s"}),
        );
        tap.emit(crate::integrated::INTEGRATED_EVENT,serde_json::json!({"type":"permissionDecision","call":"c","decision":{"mode":"auto","outcome":"allowed","rule":"write","targets":["src/lib.rs"],"elapsedMs":1,"command":"unused"}}));
        let store = SessionStore::new(home.path(), sink.clone());
        assert_eq!(sink.take().len(), 2);
        assert_eq!(std::fs::read(store.path()).unwrap(), before);
        let file = store.decision_path("s");
        let first = std::fs::read_to_string(&file).unwrap();
        assert!(!first.contains("unused"));
        let saved = store.decisions("added", "s")["c"][0].clone();
        assert_eq!(saved.targets, ["src/lib.rs"]);
        std::fs::write(
            &file,
            format!("{}{}", first, first.replace("allowed", "future")),
        )
        .unwrap();
        store.keep_decision("added", "s", "c", saved).unwrap();
        assert_eq!(store.decisions("added", "s")["c"].len(), 2);
        assert!(store.decisions("other", "s").is_empty());
        assert!(file.exists());
    }

    #[test]
    fn a_kept_decision_says_who_reviewed_it_and_not_what_was_reviewed() {
        let (home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let tap = crate::conversation_policy::DecisionSink {
            sink: sink.clone(),
            store: Arc::new(store),
            agent: "added".into(),
            session: Default::default(),
        };
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            serde_json::json!({"type":"ready","sessionId":"s"}),
        );
        let review = serde_json::json!({
            "route": "opencode", "account": "work", "model": "local/small",
            "reason": "Reads the test script.", "cached": false,
            "usage": {"input": 412, "output": 21, "total": 433},
        });
        let mut given = review.clone();
        given["command"] = "unused".into();
        given["request"] = "unused".into();
        for (call, outcome) in [("a", "allowed"), ("b", "asked")] {
            tap.emit(
                crate::integrated::INTEGRATED_EVENT,
                serde_json::json!({"type":"permissionDecision","call":call,"decision":{
                    "mode":"auto","outcome":outcome,"rule":"unknown","targets":[],
                    "elapsedMs":640,"review":given}}),
            );
        }
        let store = SessionStore::new(home.path(), sink.clone());
        let kept = std::fs::read_to_string(store.decision_path("s")).unwrap();
        assert!(!kept.contains("unused"));
        let saved = store.decisions("added", "s");
        for (call, outcome) in [("a", "allowed"), ("b", "asked")] {
            let shown = serde_json::to_value(&saved[call][0]).unwrap();
            assert_eq!(shown["outcome"], outcome);
            assert_eq!(shown["review"], review);
        }
    }

    fn decision() -> crate::conversation_policy::Decision {
        serde_json::from_value(serde_json::json!({"mode":"auto","outcome":"allowed","rule":"write","targets":[],"elapsedMs":1})).unwrap()
    }

    #[test]
    fn filing_stopping_and_putting_away_keep_decisions_until_history_expires() {
        let (home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        for name in ["filed", "stopped", "finished child", "changed workflow"] {
            let id = name.to_string();
            let project = "p".to_string();
            store
                .update(
                    &Change::Adopt {
                        id: id.clone(),
                        project: project.clone(),
                    },
                    None,
                )
                .unwrap();
            store
                .update(
                    &Change::SetToken {
                        id: id.clone(),
                        project: project.clone(),
                        token: name.into(),
                        team: None,
                        guarded: false,
                    },
                    None,
                )
                .unwrap();
            store.keep_decision("added", name, "c", decision()).unwrap();
            store.update(&Change::Disown { project, id }, None).unwrap();
        }
        let store = SessionStore::new(home.path(), sink);
        store
            .update(
                &Change::RemoveTokens {
                    ids: vec!["changed workflow".into()],
                    expired: false,
                },
                None,
            )
            .unwrap();
        for id in ["filed", "stopped", "finished child", "changed workflow"] {
            assert_eq!(store.decisions("added", id)["c"].len(), 1);
        }
        let gone = Change::RemoveTokens {
            ids: vec!["filed".into(), "finished child".into()],
            expired: true,
        };
        assert!(store.update(&gone, Some(0)).unwrap().conflict);
        assert!(store.decision_path("filed").exists());
        store.update(&gone, Some(1)).unwrap();
        assert!(!store.decision_path("filed").exists());
        assert!(!store.decision_path("finished child").exists());
        assert!(store.decision_path("stopped").exists());
    }

    #[test]
    fn cores_share_the_reservation_and_recount_before_eviction() {
        let (home, sink, store) = make_store();
        let other = SessionStore::new(home.path(), sink);
        let log = store.decision_path("one");
        let index = log.with_file_name("bytes");
        let count = || u64::from_le_bytes(std::fs::read(&index).unwrap().try_into().unwrap());
        store
            .keep_decision("added", "one", "c", decision())
            .unwrap();
        let size = log.metadata().unwrap().len();
        assert_eq!(count(), size);
        // A writer reserved a line but stopped before the append.
        SessionStore::reserve_decision_bytes(&log, size).unwrap();
        other
            .keep_decision("added", "two", "c", decision())
            .unwrap();
        assert_eq!(count(), 3 * size);
        std::fs::write(&index, TOTAL_DECISION_BYTES.to_le_bytes()).unwrap();
        store
            .keep_decision("added", "one", "c", decision())
            .unwrap();
        assert_eq!(count(), 3 * size);
        assert!(store.decision_path("two").exists());
        std::fs::write(&index, [0; 3]).unwrap();
        other
            .keep_decision("added", "two", "c", decision())
            .unwrap();
        assert_eq!(count(), 4 * size);
    }

    #[test]
    fn decision_limits_keep_the_current_log_and_evict_by_last_write() {
        let (_home, _, store) = make_store();
        store
            .keep_decision("added", "current", "c", decision())
            .unwrap();
        for n in 0..8 {
            let path = store.decision_path(&n.to_string());
            let file = File::create(path).unwrap();
            file.set_len(if n == 6 {
                DECISION_BYTES - 2048
            } else {
                DECISION_BYTES
            })
            .unwrap();
            file.set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000 - 10 * n),
            )
            .unwrap();
        }
        // A small oldest log alone would put the total just below the cap.
        let oldest = File::create(store.decision_path("oldest")).unwrap();
        oldest.set_len(4096).unwrap();
        oldest
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        drop(oldest);
        // The large fixtures were written outside the store.
        std::fs::remove_file(store.decision_path("current").with_file_name("bytes")).unwrap();
        assert!(store.keep_decision("added", "0", "c", decision()).is_err());
        assert!(store.decision_path("7").exists());
        store
            .keep_decision("added", "current", "c", decision())
            .unwrap();
        assert!(!store.decision_path("oldest").exists());
        assert!(!store.decision_path("7").exists());
        assert!(store.decision_path("6").exists());
        assert_eq!(store.decisions("added", "current")["c"].len(), 2);
    }

    #[test]
    fn conversation_policy_child_bound_is_saved_on_ready_and_only_tightens() {
        let (home, sink, store) = make_store();
        let tap = crate::conversation_policy::ChildSink {
            sink: sink.clone(),
            store: Arc::new(store),
            agent: "added".into(),
            starter: "parent".into(),
            limit: 2,
        };
        tap.emit(
            crate::integrated::INTEGRATED_EVENT,
            serde_json::json!({"type":"ready","sessionId":"child"}),
        );
        let reopened = SessionStore::new(home.path(), sink);
        assert_eq!(reopened.child_bound("other", "child").unwrap(), None);
        assert_eq!(
            reopened.child_bound("added", "child").unwrap(),
            Some(("parent".into(), 2))
        );
        for (limit, expected) in [(5, 2), (1, 1)] {
            reopened
                .keep_child_bound("added", "child", "parent", limit)
                .unwrap();
            assert_eq!(
                reopened.child_bound("added", "child").unwrap(),
                Some(("parent".into(), expected))
            );
        }
    }

    #[test]
    fn login_batches_write_once_and_keep_the_first_choice() {
        let (_home, sink, store) = make_store();
        let first = crate::account_logins::Login {
            existed: false,
            harness: "codex".into(),
            directory: None,
            folder: "/scratch/first".into(),
            default_folder: "/scratch/first".into(),
            account: None,
        };
        let second = crate::account_logins::Login {
            directory: Some("/scratch/second".into()),
            folder: "/scratch/second".into(),
            ..first.clone()
        };
        let mut batch = vec![
            ("codex:one".into(), first.clone()),
            ("codex:one".into(), second.clone()),
        ];
        batch.extend((0..1000).map(|id| (format!("codex:{id}"), first.clone())));
        assert_eq!(store.keep_logins(&batch).unwrap()["codex:one"], first);
        assert_eq!(store.get().unwrap().data.revision, 1);
        assert_eq!(sink.take().len(), 1);
        assert_eq!(store.keep_login("codex:one", &second).unwrap(), first);
        assert_eq!(store.get().unwrap().data.revision, 1);
        assert!(sink.take().is_empty());
    }

    #[test]
    fn get_returns_missing_without_creating_a_file() {
        let (_home, sink, store) = make_store();
        let stored = store.get().unwrap();
        assert!(!stored.stored);
        assert!(!stored.unreadable);
        assert!(stored.data.is_empty());
        assert_eq!(stored.data.revision, 0);
        assert!(!store.path().exists());
        assert!(sink.take().is_empty());
    }

    #[test]
    fn update_refuses_to_create_a_missing_store() {
        let (_home, sink, store) = make_store();
        let err = store.update(
            &Change::Adopt {
                project: "/repo".into(),
                id: "s1".into(),
            },
            Some(0),
        );
        assert!(err.is_err());
        assert!(!store.path().exists());
        assert!(sink.take().is_empty());
    }

    /// A fork's origin is kept once, through a reload, and a file that
    /// holds none reads as before.
    #[test]
    fn a_fork_keeps_where_it_was_forked_from_once() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let fork = |from: &str, at: u64| Change::Fork {
            id: "child".into(),
            from: from.into(),
            at,
            message: Some("m-2".into()),
        };
        let out = store.update(&fork("parent", 5), None).unwrap();
        assert!(!out.conflict);
        assert_eq!(out.data.unwrap().version_of("child"), 1);
        store.update(&fork("other", 9), None).unwrap();
        let kept = store.get().unwrap().data.forks;
        assert_eq!(kept.len(), 1);
        assert_eq!(kept["child"].from, "parent");
        assert_eq!(kept["child"].at, 5);
        assert_eq!(kept["child"].message.as_deref(), Some("m-2"));
        // Nor is a conversation a fork of itself.
        store
            .update(
                &Change::Fork {
                    id: "x".into(),
                    from: "x".into(),
                    at: 1,
                    message: None,
                },
                None,
            )
            .unwrap();
        assert!(!store.get().unwrap().data.forks.contains_key("x"));
        let read: SessionData = serde_json::from_str(r#"{"version":1}"#).unwrap();
        assert!(read.forks.is_empty());
    }

    #[test]
    fn held_starters_reuse_history_bindings_without_claiming_shared_tokens() {
        let (_home, _sink, store) = make_store();
        let data: SessionData = serde_json::from_value(serde_json::json!({
            "tokens": {
                "hand": {"token":"same","project":"/work"},
                "fresh": {"token":"same","project":"/work"},
                "main": {"token":"same","project":"/work"}
            },
            "quarantined":["uncertain"],
            "desktop":{"starters":{"fresh":"parent", "uncertain":"parent"}, "detached":{"hand":"same"}},
            "continuations":{"fresh":{"from":"older","back":"hand"}}
        })).unwrap();
        assert_eq!(
            store.held_starters(&data),
            BTreeMap::from([
                ("fresh".into(), "parent".into()),
                ("older".into(), "parent".into())
            ])
        );
    }

    #[test]
    fn desktop_detachments_last_until_the_conversation_binding_changes() {
        let mut data: SessionData = serde_json::from_value(serde_json::json!({
            "tokens": {"first":{"token":"kid","project":"/work"}}
        }))
        .unwrap();
        let open = Change::Desktop {
            snapshot: serde_json::json!({
                "rows":{"open":[{"project":"/work","id":"first","token":"kid","detached":true}]}
            }),
        };
        assert!(data.apply(&open));
        assert!(!data.apply(&open));
        let closed = Change::Desktop {
            snapshot: serde_json::json!({"rows":{"open":[]}}),
        };
        assert!(data.apply(&closed));
        assert_eq!(data.extra["desktop"]["detached"]["first"], "kid");
        data.tokens.get_mut("first").unwrap().token = "new".into();
        assert!(data.apply(&closed));
        assert!(data.extra["desktop"].get("detached").is_none());
    }

    #[test]
    fn a_starters_links_stand_until_a_window_says_otherwise() {
        let mut data: SessionData = serde_json::from_value(serde_json::json!({
            "tokens": {
                "held":{"token":"a","project":"/work"},
                "stopped":{"token":"b","project":"/work"}
            }
        }))
        .unwrap();
        let mut say = |links: Value| {
            data.apply(&Change::Desktop {
                snapshot: serde_json::json!({"rows":{"open":[]}, "links":links}),
            });
            data.extra["desktop"]["links"].clone()
        };
        let both = serde_json::json!({"held":true,"stopped":false});
        assert_eq!(say(both.clone()), both);
        assert_eq!(say(Value::Null), both);
        assert_eq!(
            say(serde_json::json!({"held":false})),
            serde_json::json!({"held":false,"stopped":false})
        );
        data.tokens.remove("stopped");
        data.apply(&Change::Desktop {
            snapshot: serde_json::json!({"rows":{"open":[]}}),
        });
        assert_eq!(
            data.extra["desktop"]["links"],
            serde_json::json!({"held":false})
        );
    }

    #[test]
    fn a_remote_manual_reopen_survives_close_without_a_local_token() {
        let mut data = SessionData::default();
        let project = "chord://lab/work";
        let snapshot = |open| Change::Desktop {
            snapshot: serde_json::json!({"rows":{"open":open}}),
        };
        let row = |manual| serde_json::json!([{"project":project,"id":"first","token":"kid","detached":manual}]);
        data.apply(&snapshot(row(true)));
        data.apply(&snapshot(serde_json::json!([])));
        assert_eq!(
            data.extra["desktop"]["remoteDetached"][project]["first"],
            "kid"
        );
        assert!(!data.detached("first"));
        data.apply(&snapshot(row(false)));
        assert!(data.extra["desktop"].get("remoteDetached").is_none());
    }

    #[test]
    fn resuming_the_child_whole_clears_only_the_matching_desktop_detachment() {
        let mut data: SessionData = serde_json::from_value(serde_json::json!({
            "tokens": {"first":{"token":"kid","project":"/work"}},
            "desktop":{"detached":{"first":"kid"}}
        }))
        .unwrap();
        let resume = |token: &str| Change::Desktop {
            snapshot: serde_json::json!({
                "rows":{"open":[{"project":"/work","id":"first","token":token,"detached":false}]}
            }),
        };
        data.apply(&resume("another"));
        assert!(data.detached("first"));
        data.apply(&resume("kid"));
        assert!(!data.detached("first"));
    }

    #[test]
    fn desktop_snapshot_survives_reload_and_row_updates() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let snapshot =
            serde_json::json!({"rows":{"open":[{"id":"one"}]}, "waiting":{"one":{"unread":true}}});
        let change = Change::Desktop {
            snapshot: snapshot.clone(),
        };
        store.update(&change, None).unwrap();
        store
            .update(
                &Change::Adopt {
                    project: "/p".into(),
                    id: "one".into(),
                },
                None,
            )
            .unwrap();
        let mut data = store.get().unwrap().data;
        assert_eq!(data.extra["desktop"], snapshot);
        assert!(!data.apply(&change));
    }

    #[test]
    fn a_desktop_record_is_told_only_where_it_says_something_of_conversations() {
        let (_home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        sink.take();
        let write = |rows: Value, starters: Value| {
            let snapshot =
                serde_json::json!({"rows":{"open":rows}, "waiting":{}, "starters":starters});
            store.update(&Change::Desktop { snapshot }, None).unwrap()
        };
        let row = |status: &str| serde_json::json!([{"id":"one","ran":status}]);

        let outcome = write(row("starting"), serde_json::json!({"child":"parent"}));
        assert!(outcome.data.is_none());
        assert_eq!(told(&sink.take()), [SESSION_STORE_CHANGED]);

        let outcome = write(row("running"), serde_json::json!({"child":"parent"}));
        assert!(outcome.data.is_none());
        assert!(sink.take().is_empty());
        let kept = store.get().unwrap().data;
        assert_eq!(kept.revision, outcome.revision);
        assert_eq!(kept.extra["desktop"]["rows"]["open"], row("running"));

        write(row("running"), serde_json::json!({"child":"other"}));
        assert_eq!(told(&sink.take()), [SESSION_STORE_CHANGED]);

        let by_hand = serde_json::json!([{"project":"chord://lab/work","id":"one","token":"kid","detached":true}]);
        write(by_hand, serde_json::json!({"child":"other"}));
        assert_eq!(told(&sink.take()), [SESSION_STORE_CHANGED]);
    }

    #[test]
    fn a_desktop_write_tells_what_another_chord_on_the_same_store_changed() {
        let (home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let other_sink = Arc::new(RecordingSink::default());
        let other = SessionStore::new(home.path(), Arc::clone(&other_sink) as Arc<dyn Sink>);
        let write = |store: &SessionStore, status: &str| {
            let snapshot = serde_json::json!({"rows":{"open":[{"id":"one","ran":status}]}});
            store.update(&Change::Desktop { snapshot }, None).unwrap()
        };
        write(&store, "starting");
        sink.take();

        let name = Change::SetName {
            id: "one".into(),
            name: "Named elsewhere".into(),
            own: Some(true),
            placeholder: None,
        };
        other.update(&name, None).unwrap();
        assert_eq!(told(&other_sink.take()), [SESSION_STORE_CHANGED]);
        assert!(sink.take().is_empty());

        write(&store, "running");
        let events = sink.take();
        assert_eq!(told(&events), [SESSION_STORE_CHANGED]);
        assert_eq!(events[0].1["data"]["names"]["one"], "Named elsewhere");

        write(&store, "starting");
        assert!(sink.take().is_empty());

        // A record the other wrote quietly is not known here either.
        write(&other, "elsewhere");
        write(&other, "elsewhere again");
        write(&store, "running");
        assert_eq!(told(&sink.take()), [SESSION_STORE_CHANGED]);
    }

    #[test]
    fn a_desktop_write_tells_a_relay_whose_a_conversation_is_once_its_start_is_logged() {
        let (home, sink, store) = make_store();
        let held = serde_json::json!({"tokens":{"child":{"token":"kid","project":"/work"}}});
        store
            .hand_over(serde_json::from_value(held).unwrap())
            .unwrap();
        let write = |status: &str| {
            let snapshot = serde_json::json!({"rows":{"open":[{"id":"child","ran":status}]}});
            store.update(&Change::Desktop { snapshot }, None).unwrap()
        };
        write("starting");
        let mut read = store.get().unwrap().data;
        store.relay_history(&mut read, true);
        assert!(!read.extra.contains_key("usageStarters"));
        sink.take();

        let start = serde_json::json!({"kind":"start","id":"child","starter":"lead"});
        let start = start.as_object().unwrap().clone();
        crate::usage::append(home.path(), "kid", start, 1).unwrap();
        store.usage_started("kid");
        write("running");
        let events = sink.take();
        assert_eq!(told(&events), [SESSION_STORE_CHANGED]);
        assert_eq!(
            events[0].1["data"]["usageStarters"],
            serde_json::json!(["child"])
        );

        write("done");
        assert!(sink.take().is_empty());
    }

    #[test]
    fn continuations_survive_reload_and_legacy_import_cannot_undo_removal() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let change = |from: Option<&str>, legacy| Change::Continuation {
            id: "new".into(),
            from: from.map(str::to_string),
            back: None,
            took: Some("old".into()),
            legacy,
            also: BTreeMap::new(),
        };
        store.update(&change(Some("old"), true), None).unwrap();
        assert_eq!(
            store.get().unwrap().data.continuations["new"]
                .from
                .as_deref(),
            Some("old")
        );
        store.update(&change(None, false), None).unwrap();
        store.update(&change(Some("old"), true), None).unwrap();
        assert_eq!(store.get().unwrap().data.continuations["new"].from, None);
        let old: SessionData = serde_json::from_str(r#"{"version":1}"#).unwrap();
        assert!(old.continuations.is_empty());
    }

    #[test]
    fn continuations_are_not_evicted_and_preserve_unknown_entry_fields() {
        let mut data = SessionData::default();
        for i in 0..1001 {
            data.apply(&Change::Continuation {
                id: format!("new-{i}"),
                from: Some(format!("old-{i}")),
                back: None,
                took: None,
                legacy: false,
                also: BTreeMap::new(),
            });
        }
        data.continuations
            .get_mut("new-0")
            .unwrap()
            .extra
            .insert("future".into(), serde_json::json!({"value": 7}));
        data.apply(&Change::Continuation {
            id: "new-0".into(),
            from: None,
            back: Some("replacement".into()),
            took: None,
            legacy: false,
            also: BTreeMap::new(),
        });
        let read: SessionData =
            serde_json::from_str(&serde_json::to_string(&data).unwrap()).unwrap();
        assert_eq!(read.continuations.len(), 1001);
        assert_eq!(read.continuations["new-0"].extra["future"]["value"], 7);
    }

    #[test]
    fn a_reversible_transition_is_atomic_and_refuses_ancestry_cycles() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let change = |from: &str| Change::Continuation {
            id: "new".into(),
            from: Some(from.into()),
            back: None,
            took: None,
            legacy: false,
            also: BTreeMap::new(),
        };
        store.update(&change("old"), None).unwrap();
        let replace = Change::Continuation {
            id: "new".into(),
            from: None,
            back: None,
            took: None,
            legacy: false,
            also: BTreeMap::from([(
                "replacement".into(),
                Continuation {
                    from: Some("old".into()),
                    back: Some("new".into()),
                    took: Some("new".into()),
                    ..Continuation::default()
                },
            )]),
        };
        let before = store.get().unwrap().data.revision;
        store.update(&replace, None).unwrap();
        let data = store.get().unwrap().data;
        assert_eq!(data.revision, before + 1);
        assert_eq!(data.continuations["new"].from, None);
        assert_eq!(
            data.continuations["replacement"].back.as_deref(),
            Some("new")
        );
        store.update(&change("new"), None).unwrap();
        assert_eq!(store.get().unwrap().data.revision, data.revision);
        let cycle = Change::Continuation {
            id: "old".into(),
            from: Some("replacement".into()),
            back: None,
            took: None,
            legacy: false,
            also: BTreeMap::new(),
        };
        store.update(&cycle, None).unwrap();
        assert_eq!(store.get().unwrap().data.continuations["old"].from, None);
    }

    #[test]
    fn a_proved_link_replaces_one_a_window_brought_in_and_nothing_older_undoes_it() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let change = |from: &str, took: Option<&str>, legacy| Change::Continuation {
            id: "new".into(),
            from: Some(from.into()),
            back: None,
            took: took.map(str::to_string),
            legacy,
            also: BTreeMap::new(),
        };
        let from = || store.get().unwrap().data.continuations["new"].from.clone();
        store.update(&change("older", None, true), None).unwrap();
        store
            .update(&change("old", Some("old"), false), None)
            .unwrap();
        assert_eq!(from().as_deref(), Some("old"));
        // A copy another window, or this one before it ended, still holds.
        store.update(&change("older", None, true), None).unwrap();
        store
            .update(&change("older", Some("older"), true), None)
            .unwrap();
        store
            .update(&change("older", Some("older"), false), None)
            .unwrap();
        assert_eq!(from().as_deref(), Some("old"));
    }

    #[test]
    fn review_mixed_cycle_is_settled() {
        let mut data = SessionData::default();
        data.apply(&Change::Continuation {
            id: "new".into(),
            from: Some("old".into()),
            back: None,
            took: None,
            legacy: true,
            also: BTreeMap::from([(
                "old".into(),
                Continuation {
                    back: Some("new".into()),
                    ..Continuation::default()
                },
            )]),
        });
        assert!(
            !(data
                .continuations
                .get("new")
                .and_then(|e| e.from.as_deref())
                == Some("old")
                && data
                    .continuations
                    .get("old")
                    .and_then(|e| e.back.as_deref())
                    == Some("new"))
        );
    }

    #[test]
    fn review_invalid_batch_entry_does_not_discard_valid_entries() {
        let mut data = SessionData::default();
        data.apply(&Change::Continuation {
            id: "a-bad".into(),
            from: Some("a-bad".into()),
            back: None,
            took: None,
            legacy: false,
            also: BTreeMap::from([(
                "good".into(),
                Continuation {
                    from: Some("parent".into()),
                    ..Continuation::default()
                },
            )]),
        });
        assert_eq!(data.continuations["good"].from.as_deref(), Some("parent"));
    }

    #[test]
    fn review_future_entries_are_preserved_without_losing_the_table() {
        let raw = serde_json::json!({"continuations": {"future": [1,2], "other": null, "good": {"from": "parent"}}, "continuationChecked": [1, "old"], "continuationDeferred": {"future": {"shape": 2}}});
        let data: SessionData = serde_json::from_value(raw.clone()).unwrap();
        let written = serde_json::to_value(data).unwrap();
        assert_eq!(
            written["continuations"]["future"],
            raw["continuations"]["future"]
        );
        assert_eq!(written["continuations"]["other"], Value::Null);
        assert_eq!(written["continuations"]["good"]["from"], "parent");
        assert_eq!(written["continuationDeferred"], raw["continuationDeferred"]);
    }

    #[test]
    fn adopt_disown_tombstones_and_re_adopt_advance_versions() {
        let (_home, sink, store) = make_store();
        let init = store.hand_over(SessionData::default()).unwrap();
        assert_eq!(init.data.revision, 1);
        sink.take();

        let out = store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s1".into(),
                },
                Some(0),
            )
            .unwrap();
        assert!(!out.conflict);
        let data = out.data.unwrap();
        assert_eq!(data.revision, 2);
        assert_eq!(data.version_of("s1"), 1);
        assert_eq!(data.mine.get("/repo").unwrap(), &vec!["s1".to_string()]);
        assert_eq!(sink.take().len(), 1);

        let stale = store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s1".into(),
                },
                Some(0),
            )
            .unwrap();
        assert!(stale.conflict);
        assert_eq!(stale.entry.unwrap().version, 1);
        assert!(sink.take().is_empty());

        store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s2".into(),
                },
                Some(0),
            )
            .unwrap();
        store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s3".into(),
                },
                Some(0),
            )
            .unwrap();

        let disowned = store
            .update(
                &Change::Disown {
                    project: "/repo".into(),
                    id: "s2".into(),
                },
                Some(1),
            )
            .unwrap();
        assert!(!disowned.conflict);
        let data = disowned.data.unwrap();
        assert_eq!(
            data.mine.get("/repo").unwrap(),
            &vec!["s1".to_string(), "s3".to_string()]
        );
        assert_eq!(data.version_of("s2"), 2);
        assert!(data.is_tombstoned("/repo", "s2"));

        let readopted = store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s2".into(),
                },
                Some(2),
            )
            .unwrap();
        assert!(!readopted.conflict);
        let data = readopted.data.unwrap();
        assert_eq!(
            data.mine.get("/repo").unwrap(),
            &vec!["s1".to_string(), "s3".to_string(), "s2".to_string()]
        );
        assert_eq!(data.version_of("s2"), 3);
        assert!(!data.is_tombstoned("/repo", "s2"));

        let reloaded = store.get().unwrap();
        assert!(reloaded.stored);
        assert_eq!(reloaded.data, data);
    }

    #[test]
    fn first_disown_of_absent_v0_row_records_tombstone_and_blocks_later_handover() {
        let (_home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        sink.take();

        // Disowning an absent unversioned conversation records a tombstone and version 1.
        let disowned = store
            .update(
                &Change::Disown {
                    project: "/repo".into(),
                    id: "ghost".into(),
                },
                Some(0),
            )
            .unwrap();
        assert!(!disowned.conflict);
        let data = disowned.data.unwrap();
        assert_eq!(data.version_of("ghost"), 1);
        assert!(data.is_tombstoned("/repo", "ghost"));
        assert_eq!(sink.take().len(), 1);

        // Repeating disown on an already-tombstoned row at version 1 is a no-op.
        let repeat = store
            .update(
                &Change::Disown {
                    project: "/repo".into(),
                    id: "ghost".into(),
                },
                Some(1),
            )
            .unwrap();
        assert!(!repeat.conflict);
        assert_eq!(repeat.data.unwrap().version_of("ghost"), 1);
        assert!(sink.take().is_empty());

        // A later legacy handover containing `ghost` cannot resurrect it.
        let mut legacy = SessionData::default();
        legacy
            .mine
            .insert("/repo".into(), vec!["ghost".into(), "kept".into()]);
        let merged = store.hand_over(legacy).unwrap();
        assert_eq!(
            merged.data.mine.get("/repo").unwrap(),
            &vec!["kept".to_string()]
        );
        assert!(merged.data.is_tombstoned("/repo", "ghost"));
    }

    #[test]
    fn token_and_row_versions_are_independent_and_conflicting_tokens_are_refused() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();

        // Adopt + rename bump row version to 2 while token version remains 0.
        store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "c1".into(),
                },
                Some(0),
            )
            .unwrap();
        let renamed = store
            .update(
                &Change::SetName {
                    id: "c1".into(),
                    name: "Renamed".into(),
                    own: Some(true),
                    placeholder: None,
                },
                Some(1),
            )
            .unwrap()
            .data
            .unwrap();
        assert_eq!(renamed.version_of("c1"), 2);
        assert_eq!(renamed.token_version_of("c1"), 0);

        // SetToken based on token_version 0 succeeds without conflicting with the rename.
        let bound = store
            .update(
                &Change::SetToken {
                    id: "c1".into(),
                    token: "tok-a".into(),
                    project: "/repo".into(),
                    team: None,
                    guarded: false,
                },
                Some(0),
            )
            .unwrap();
        assert!(!bound.conflict);
        let data = bound.data.unwrap();
        assert_eq!(data.version_of("c1"), 2);
        assert_eq!(data.token_version_of("c1"), 1);
        assert_eq!(data.tokens.get("c1").unwrap().token, "tok-a");

        // Re-sending the exact same token at a stale base is acknowledged unchanged.
        let same = store
            .update(
                &Change::SetToken {
                    id: "c1".into(),
                    token: "tok-a".into(),
                    project: "/repo".into(),
                    team: None,
                    guarded: false,
                },
                Some(0),
            )
            .unwrap();
        assert!(!same.conflict);

        // Sending a different token conflicts and returns the kept token entry.
        let diff = store
            .update(
                &Change::SetToken {
                    id: "c1".into(),
                    token: "tok-b".into(),
                    project: "/repo".into(),
                    team: None,
                    guarded: false,
                },
                Some(0),
            )
            .unwrap();
        assert!(diff.conflict);
        let entry = diff.entry.unwrap();
        assert_eq!(entry.token_version, 1);
        assert_eq!(entry.token.unwrap().token, "tok-a");

        // A rename based on row version 2 still succeeds without conflicting with the token write.
        let renamed2 = store
            .update(
                &Change::SetName {
                    id: "c1".into(),
                    name: "Renamed again".into(),
                    own: Some(true),
                    placeholder: None,
                },
                Some(2),
            )
            .unwrap();
        assert!(!renamed2.conflict);
        assert_eq!(renamed2.data.unwrap().version_of("c1"), 3);

        // RemoveTokens checks token_version (1) and bumps it to 2.
        let removed = store
            .update(
                &Change::RemoveTokens {
                    expired: false,
                    ids: vec!["c1".into()],
                },
                Some(1),
            )
            .unwrap();
        assert!(!removed.conflict);
        let data = removed.data.unwrap();
        assert!(!data.tokens.contains_key("c1"));
        assert_eq!(data.token_version_of("c1"), 2);
        assert_eq!(data.version_of("c1"), 3);

        // With no token kept, a binding succeeds whatever base it carries.
        let rebound = store
            .update(
                &Change::SetToken {
                    id: "c1".into(),
                    token: "tok-c".into(),
                    project: "/repo".into(),
                    team: None,
                    guarded: false,
                },
                Some(0),
            )
            .unwrap();
        assert!(!rebound.conflict);
        assert_eq!(rebound.data.unwrap().token_version_of("c1"), 3);

        // The same token with a team at the current token version updates the binding.
        let teamed = store
            .update(
                &Change::SetToken {
                    id: "c1".into(),
                    token: "tok-c".into(),
                    project: "/repo".into(),
                    team: Some("team-1".into()),
                    guarded: false,
                },
                Some(3),
            )
            .unwrap();
        assert!(!teamed.conflict);
        let data = teamed.data.unwrap();
        assert_eq!(
            data.tokens.get("c1").unwrap().team.as_deref(),
            Some("team-1")
        );
        assert_eq!(data.token_version_of("c1"), 4);
        assert_eq!(data.version_of("c1"), 3);
    }

    fn bind(id: &str, token: &str, team: Option<&str>, guarded: bool) -> Change {
        Change::SetToken {
            id: id.into(),
            token: token.into(),
            project: "/repo".into(),
            team: team.map(Into::into),
            guarded,
        }
    }

    #[test]
    fn quarantine_survives_reload_and_only_current_rebind_resolves_it() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        store
            .update(&bind("c1", "old", None, false), Some(0))
            .unwrap();
        store
            .update(&bind("c1", "old", Some("new-team"), false), Some(1))
            .unwrap();
        assert!(
            store
                .update(
                    &Change::RemoveTokens {
                        expired: false,
                        ids: vec!["c1".into()]
                    },
                    Some(1)
                )
                .unwrap()
                .conflict
        );

        // Quarantine is independent of the outdated removal base.
        store
            .update(&Change::Quarantine { id: "c1".into() }, Some(1))
            .unwrap();
        let data = store.get().unwrap().data;
        assert!(data.quarantined.contains("c1"));
        assert_eq!(data.tokens["c1"].token, "old");
        assert_eq!(data.token_version_of("c1"), 3);
        assert!(
            store
                .update(&bind("c1", "old", None, false), Some(3))
                .unwrap()
                .conflict
        );
        let fresh = Change::Rebind {
            id: "c1".into(),
            token: "fresh".into(),
            project: "/repo".into(),
            team: None,
        };
        let disk = std::fs::read(&store.path).unwrap();
        for base in [None, Some(2)] {
            let refused = store.update(&fresh, base).unwrap();
            assert!(refused.conflict);
            assert!(refused.entry.unwrap().quarantined);
            assert_eq!(std::fs::read(&store.path).unwrap(), disk);
        }
        let resolved = store.update(&fresh, Some(3)).unwrap().data.unwrap();
        assert!(!resolved.quarantined.contains("c1"));
        assert_eq!(resolved.token_version_of("c1"), 4);
        assert_eq!(resolved.tokens["c1"].token, "fresh");
        assert!(
            !store
                .update(&bind("c1", "fresh", None, false), Some(4))
                .unwrap()
                .conflict
        );
        // A later rebind cannot replace the resolved identity, even with a current base.
        assert!(store.update(&fresh, Some(4)).unwrap().conflict);
        let reloaded = store.get().unwrap().data;
        assert!(!reloaded.quarantined.contains("c1"));
        assert_eq!(reloaded.tokens["c1"].token, "fresh");
    }

    #[test]
    fn rebind_binds_a_quarantined_id_with_no_kept_token() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        store
            .update(&Change::Quarantine { id: "c1".into() }, None)
            .unwrap();
        let fresh = Change::Rebind {
            id: "c1".into(),
            token: "fresh".into(),
            project: "/repo".into(),
            team: None,
        };
        let data = store.update(&fresh, Some(1)).unwrap().data.unwrap();
        assert_eq!(data.tokens["c1"].token, "fresh");
        assert!(!data.quarantined.contains("c1"));
        assert_eq!(data.token_version_of("c1"), 2);
    }

    #[test]
    fn a_run_mode_is_forgotten_only_with_an_expired_conversation() {
        let mut data = SessionData::default();
        for id in ["a", "b"] {
            data.apply(&bind(id, "shared", None, false));
            data.apply(&Change::RunMode {
                id: id.into(),
                harness: "one".into(),
                mode: Some("plan".into()),
            });
        }
        let remove = |expired| Change::RemoveTokens {
            ids: vec!["a".into()],
            expired,
        };
        assert!(data.apply(&remove(false)));
        assert!(!data.tokens.contains_key("a"));
        assert_eq!(data.run_modes["a"].mode, "plan");
        assert!(data.apply(&remove(true)));
        assert!(!data.run_modes.contains_key("a"));
        assert_eq!(data.run_modes["b"].mode, "plan");
    }

    #[test]
    fn removing_tokens_lifts_a_quarantine_and_disown_lifts_one_with_no_token() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        store
            .update(&bind("c1", "old", None, false), Some(0))
            .unwrap();
        store
            .update(&Change::Quarantine { id: "c1".into() }, None)
            .unwrap();
        let disown = |id: &str| Change::Disown {
            project: "/repo".into(),
            id: id.into(),
        };
        // A token is still kept, so the quarantine stays through a disown.
        let data = store.update(&disown("c1"), None).unwrap().data.unwrap();
        assert!(data.quarantined.contains("c1"));
        let data = store
            .update(
                &Change::RemoveTokens {
                    expired: false,
                    ids: vec!["c1".into()],
                },
                Some(2),
            )
            .unwrap()
            .data
            .unwrap();
        assert!(!data.quarantined.contains("c1"));
        assert_eq!(data.token_version_of("c1"), 3);

        store
            .update(&Change::Quarantine { id: "c2".into() }, None)
            .unwrap();
        let data = store.update(&disown("c2"), None).unwrap().data.unwrap();
        assert!(!data.quarantined.contains("c2"));
        assert_eq!(data.token_version_of("c2"), 2);
    }

    #[test]
    fn a_stale_same_token_retry_keeps_newer_team_metadata() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();

        // A binds T at base 0 (committed, reply lost); B leads a team on T at v1.
        store
            .update(&bind("c1", "T", None, false), Some(0))
            .unwrap();
        let teamed = store
            .update(&bind("c1", "T", Some("team-b"), false), Some(1))
            .unwrap();
        assert_eq!(teamed.data.unwrap().token_version_of("c1"), 2);

        // A's retry of its original payload at base 0 is acknowledged unchanged.
        let retry = store
            .update(&bind("c1", "T", None, false), Some(0))
            .unwrap();
        assert!(!retry.conflict);
        let data = retry.data.unwrap();
        assert_eq!(data.tokens["c1"].team.as_deref(), Some("team-b"));
        assert_eq!(data.token_version_of("c1"), 2);
        assert_eq!(
            store.get().unwrap().data.tokens["c1"].team.as_deref(),
            Some("team-b")
        );
    }

    #[test]
    fn a_guarded_binding_never_restores_a_newer_removal() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();

        // T committed at v1, then another writer removes it at v2.
        store
            .update(&bind("c1", "T", None, false), Some(0))
            .unwrap();
        store
            .update(
                &Change::RemoveTokens {
                    expired: false,
                    ids: vec!["c1".into()],
                },
                Some(1),
            )
            .unwrap();

        // A startup replay based on v0 conflicts and leaves the id unbound.
        let replay = store.update(&bind("c1", "T", None, true), Some(0)).unwrap();
        assert!(replay.conflict);
        let entry = replay.entry.unwrap();
        assert_eq!(entry.token_version, 2);
        assert!(entry.token.is_none());
        let data = store.get().unwrap().data;
        assert!(!data.tokens.contains_key("c1"));
        assert_eq!(data.token_version_of("c1"), 2);

        // At the current version a guarded binding applies.
        let current = store.update(&bind("c1", "T", None, true), Some(2)).unwrap();
        assert!(!current.conflict);
        assert_eq!(current.data.unwrap().token_version_of("c1"), 3);
    }

    #[test]
    fn hand_over_merges_per_conversation_and_never_re_adds_tombstoned_or_newer_entries() {
        let (_home, sink, store) = make_store();

        let mut first_held = SessionData::default();
        first_held
            .mine
            .insert("/repo".into(), vec!["s1".into(), "s1".into(), "s2".into()]);
        first_held.names.insert("s1".into(), "Core name".into());
        first_held.own_names.insert("s1".into());
        first_held.tokens.insert(
            "s1".into(),
            KeptToken {
                token: "tok-1".into(),
                project: "/repo".into(),
                team: None,
                extra: BTreeMap::new(),
            },
        );

        let first = store.hand_over(first_held).unwrap();
        assert!(first.stored);
        assert_eq!(first.data.revision, 1);
        assert_eq!(first.data.version_of("s1"), 1);
        assert_eq!(first.data.token_version_of("s1"), 1);
        assert_eq!(first.data.version_of("s2"), 1);
        assert_eq!(first.data.token_version_of("s2"), 0);
        assert_eq!(sink.take().len(), 1);

        store
            .update(
                &Change::Disown {
                    project: "/repo".into(),
                    id: "s2".into(),
                },
                Some(1),
            )
            .unwrap();
        sink.take();

        let mut second_held = SessionData::default();
        second_held
            .mine
            .insert("/repo".into(), vec!["s2".into(), "s3".into()]);
        second_held.mine.insert("/other".into(), vec!["x1".into()]);
        second_held.names.insert("s1".into(), "Stale name".into());
        second_held.placeholder_names.insert("s1".into());
        second_held.names.insert("s3".into(), "Added name".into());
        second_held.own_names.insert("s3".into());
        second_held.names.insert("x1".into(), "Draft".into());
        second_held.placeholder_names.insert("x1".into());
        second_held.tokens.insert(
            "s1".into(),
            KeptToken {
                token: "tok-other".into(),
                project: "/repo".into(),
                team: None,
                extra: BTreeMap::new(),
            },
        );
        second_held.tokens.insert(
            "s3".into(),
            KeptToken {
                token: "tok-3".into(),
                project: "/repo".into(),
                team: None,
                extra: BTreeMap::new(),
            },
        );

        let merged = store.hand_over(second_held).unwrap();
        assert!(merged.stored);
        assert_eq!(
            merged.data.mine.get("/repo").unwrap(),
            &vec!["s1".to_string(), "s3".to_string()]
        );
        assert!(merged.data.is_tombstoned("/repo", "s2"));
        assert_eq!(
            merged.data.mine.get("/other").unwrap(),
            &vec!["x1".to_string()]
        );
        assert_eq!(
            merged.data.names.get("s1").map(String::as_str),
            Some("Core name")
        );
        assert!(merged.data.own_names.contains("s1"));
        assert!(!merged.data.placeholder_names.contains("s1"));
        assert_eq!(
            merged.data.names.get("s3").map(String::as_str),
            Some("Added name")
        );
        assert!(merged.data.own_names.contains("s3"));
        assert!(merged.data.placeholder_names.contains("x1"));
        assert_eq!(merged.data.tokens.get("s1").unwrap().token, "tok-1");
        assert_eq!(merged.data.tokens.get("s3").unwrap().token, "tok-3");
        assert_eq!(merged.data.version_of("s3"), 1);
        assert_eq!(merged.data.token_version_of("s3"), 1);
        assert_eq!(sink.take().len(), 1);

        let again = store.hand_over(merged.data.clone()).unwrap();
        assert_eq!(again.data, merged.data);
        assert!(sink.take().is_empty());
    }

    #[test]
    fn cas_conflict_refuses_stale_retry_after_lost_reply_and_newer_writer() {
        let (_home, sink, store) = make_store();

        let mut legacy = SessionData::default();
        legacy.mine.insert("/repo".into(), vec!["s1".into()]);
        legacy.names.insert("s1".into(), "Legacy title".into());
        store.hand_over(legacy.clone()).unwrap();
        sink.take();

        store
            .update(
                &Change::Disown {
                    project: "/repo".into(),
                    id: "s1".into(),
                },
                Some(1),
            )
            .unwrap();
        let after_b = store
            .update(
                &Change::SetName {
                    id: "s1".into(),
                    name: "B newer title".into(),
                    own: Some(true),
                    placeholder: None,
                },
                Some(2),
            )
            .unwrap()
            .data
            .unwrap();
        sink.take();

        let replayed_handover = store.hand_over(legacy).unwrap();
        assert!(!replayed_handover.data.mine.contains_key("/repo"));
        assert_eq!(
            replayed_handover.data.names.get("s1"),
            after_b.names.get("s1")
        );
        assert!(sink.take().is_empty());

        let after_a = store
            .update(
                &Change::SetName {
                    id: "s1".into(),
                    name: "A title".into(),
                    own: Some(true),
                    placeholder: None,
                },
                Some(3),
            )
            .unwrap()
            .data
            .unwrap();
        assert_eq!(after_a.version_of("s1"), 4);

        let after_b2 = store
            .update(
                &Change::SetName {
                    id: "s1".into(),
                    name: "B final title".into(),
                    own: Some(true),
                    placeholder: None,
                },
                Some(4),
            )
            .unwrap()
            .data
            .unwrap();
        assert_eq!(after_b2.version_of("s1"), 5);
        sink.take();

        let conflict = store
            .update(
                &Change::SetName {
                    id: "s1".into(),
                    name: "A title".into(),
                    own: Some(true),
                    placeholder: None,
                },
                Some(3),
            )
            .unwrap();
        assert!(conflict.conflict);
        assert!(conflict.data.is_none());
        let entry = conflict.entry.unwrap();
        assert_eq!(entry.id, "s1");
        assert_eq!(entry.version, 5);
        assert_eq!(entry.name.as_deref(), Some("B final title"));
        assert!(entry.tombstoned_in.contains(&"/repo".to_string()));
        assert!(sink.take().is_empty());
    }

    #[test]
    fn two_stores_on_one_path_do_not_lose_concurrent_writes() {
        let home = Scratch::new("session-store-concurrent");
        let a = Arc::new(SessionStore::new(
            home.path(),
            Arc::new(RecordingSink::default()),
        ));
        let b = Arc::new(SessionStore::new(
            home.path(),
            Arc::new(RecordingSink::default()),
        ));
        a.hand_over(SessionData::default()).unwrap();

        let a_clone = Arc::clone(&a);
        let b_clone = Arc::clone(&b);
        let t1 = std::thread::spawn(move || {
            for i in 0..25 {
                let id = format!("a-{i}");
                let out = a_clone
                    .update(
                        &Change::Adopt {
                            project: "/repo".into(),
                            id: id.clone(),
                        },
                        Some(0),
                    )
                    .unwrap();
                assert!(!out.conflict);
                let out = a_clone
                    .update(
                        &Change::SetName {
                            id,
                            name: format!("Name A {i}"),
                            own: None,
                            placeholder: None,
                        },
                        Some(1),
                    )
                    .unwrap();
                assert!(!out.conflict);
            }
        });
        let t2 = std::thread::spawn(move || {
            for i in 0..25 {
                let id = format!("b-{i}");
                let out = b_clone
                    .update(
                        &Change::Adopt {
                            project: "/repo".into(),
                            id: id.clone(),
                        },
                        Some(0),
                    )
                    .unwrap();
                assert!(!out.conflict);
                let out = b_clone
                    .update(
                        &Change::SetToken {
                            id,
                            token: format!("tok-b-{i}"),
                            project: "/repo".into(),
                            team: None,
                            guarded: false,
                        },
                        Some(0),
                    )
                    .unwrap();
                assert!(!out.conflict);
            }
        });
        t1.join().unwrap();
        t2.join().unwrap();

        let final_a = a.get().unwrap().data;
        let final_b = b.get().unwrap().data;
        assert_eq!(final_a, final_b);
        assert_eq!(final_a.revision, 101);
        let list = final_a.mine.get("/repo").unwrap();
        assert_eq!(list.len(), 50);
        for i in 0..25 {
            assert!(list.contains(&format!("a-{i}")));
            assert!(list.contains(&format!("b-{i}")));
            assert_eq!(final_a.version_of(&format!("a-{i}")), 2);
            assert_eq!(final_a.version_of(&format!("b-{i}")), 1);
            assert_eq!(final_a.token_version_of(&format!("b-{i}")), 1);
            assert_eq!(
                final_a.names.get(&format!("a-{i}")).map(String::as_str),
                Some(format!("Name A {i}").as_str())
            );
            assert_eq!(
                final_a.tokens.get(&format!("b-{i}")).unwrap().token,
                format!("tok-b-{i}")
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_homes_share_one_lock_and_lose_no_writes() {
        use std::os::unix::fs::symlink;

        let shared = Scratch::new("session-store-symlink-target");
        let home_a = Scratch::new("session-store-symlink-a");
        let home_b = Scratch::new("session-store-symlink-b");
        let target_file = shared.path().join("shared-sessions.json");

        std::fs::create_dir_all(crate::home::dir(home_a.path())).unwrap();
        std::fs::create_dir_all(crate::home::dir(home_b.path())).unwrap();
        symlink(&target_file, store_path(home_a.path())).unwrap();
        symlink(&target_file, store_path(home_b.path())).unwrap();

        let a = Arc::new(SessionStore::new(
            home_a.path(),
            Arc::new(RecordingSink::default()),
        ));
        let b = Arc::new(SessionStore::new(
            home_b.path(),
            Arc::new(RecordingSink::default()),
        ));

        a.hand_over(SessionData::default()).unwrap();
        assert!(target_file.exists());
        assert!(shared.path().join("shared-sessions.json.lock").exists());
        assert!(!crate::home::dir(home_a.path())
            .join("sessions.json.lock")
            .exists());
        assert!(!crate::home::dir(home_b.path())
            .join("sessions.json.lock")
            .exists());

        let a_clone = Arc::clone(&a);
        let b_clone = Arc::clone(&b);
        let t1 = std::thread::spawn(move || {
            for i in 0..25 {
                a_clone
                    .update(
                        &Change::Adopt {
                            project: "/repo".into(),
                            id: format!("sa-{i}"),
                        },
                        Some(0),
                    )
                    .unwrap();
            }
        });
        let t2 = std::thread::spawn(move || {
            for i in 0..25 {
                b_clone
                    .update(
                        &Change::Adopt {
                            project: "/repo".into(),
                            id: format!("sb-{i}"),
                        },
                        Some(0),
                    )
                    .unwrap();
            }
        });
        t1.join().unwrap();
        t2.join().unwrap();

        let final_data = a.get().unwrap().data;
        assert_eq!(final_data.mine.get("/repo").unwrap().len(), 50);
        assert_eq!(final_data.revision, 51);
    }

    #[test]
    fn corrupt_file_reports_unreadable_and_is_not_overwritten() {
        let (_home, _sink, store) = make_store();
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(store.path(), "{not valid json").unwrap();

        let got = store.get().unwrap();
        assert!(got.stored);
        assert!(got.unreadable);

        let handed = store.hand_over(SessionData::default()).unwrap();
        assert!(handed.stored);
        assert!(handed.unreadable);

        let err = store.update(
            &Change::Adopt {
                project: "/repo".into(),
                id: "s1".into(),
            },
            Some(0),
        );
        assert!(err.is_err());
        assert_eq!(
            std::fs::read_to_string(store.path()).unwrap(),
            "{not valid json"
        );
    }

    #[test]
    fn v1_file_without_versions_reads_as_zero_and_unknown_fields_survive() {
        let (_home, _sink, store) = make_store();
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(
            store.path(),
            r#"{
                "version": 1,
                "futureFlag": true,
                "mine": { "/repo": ["s1"] },
                "names": { "s1": "Old" },
                "ownNames": [],
                "placeholderNames": [],
                "tokens": {
                    "s1": {
                        "token": "tok-1",
                        "project": "/repo",
                        "harness": "claude-code"
                    }
                }
            }"#,
        )
        .unwrap();

        let got = store.get().unwrap();
        assert!(got.stored);
        assert!(!got.unreadable);
        assert_eq!(got.data.version_of("s1"), 0);
        assert_eq!(got.data.token_version_of("s1"), 0);

        let out = store
            .update(
                &Change::SetToken {
                    id: "s1".into(),
                    token: "tok-1".into(),
                    project: "/repo".into(),
                    team: Some("review".into()),
                    guarded: false,
                },
                Some(0),
            )
            .unwrap();
        assert!(!out.conflict);
        let data = out.data.unwrap();
        assert_eq!(data.token_version_of("s1"), 1);
        assert_eq!(data.version_of("s1"), 0);

        let raw: Value =
            serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!(raw["futureFlag"], Value::Bool(true));
        assert_eq!(raw["tokenVersions"]["s1"], Value::from(1));
        assert_eq!(
            raw["tokens"]["s1"]["harness"],
            Value::String("claude-code".into())
        );
        assert_eq!(raw["tokens"]["s1"]["team"], Value::String("review".into()));
    }

    #[cfg(unix)]
    #[test]
    fn store_file_is_readable_only_by_owner_on_unix() {
        use std::os::unix::fs::PermissionsExt;

        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s1".into(),
                },
                Some(0),
            )
            .unwrap();
        let mode = std::fs::metadata(store.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    fn goal(objective: &str) -> Goal {
        Goal {
            generation: format!("g-{objective}"),
            streak: format!("s-{objective}"),
            ..Goal::new(objective, None, crate::goals::GoalEngine::Chord, 10).unwrap()
        }
    }

    fn told(events: &[(String, Value)]) -> Vec<&str> {
        events.iter().map(|(event, _)| event.as_str()).collect()
    }

    #[test]
    fn a_goal_is_not_kept_before_the_store_is() {
        let (_home, sink, store) = make_store();
        assert!(store.edit_goal("s1", |_| Ok(Some(goal("ship")))).is_err());
        assert!(!store.path().exists());
        assert!(sink.take().is_empty());
    }

    #[test]
    fn a_goal_is_kept_changed_and_cleared_and_each_change_is_told() {
        let (_home, sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        sink.take();

        let kept = store.edit_goal("s1", |_| Ok(Some(goal("ship")))).unwrap();
        assert_eq!(kept, Some(goal("ship")));
        let events = sink.take();
        assert_eq!(told(&events), [SESSION_STORE_CHANGED, GOAL_CHANGED]);
        assert_eq!(
            events[1].1,
            serde_json::json!({ "conversation": "s1", "goal": goal("ship") })
        );
        let stored = store.get().unwrap().data;
        assert_eq!(stored.revision, 2);
        assert_eq!(stored.goals.get("s1"), Some(&goal("ship")));
        // A goal moves no row or token version.
        assert_eq!(stored.version_of("s1"), 0);
        assert_eq!(stored.token_version_of("s1"), 0);

        let paused = store
            .edit_goal("s1", |kept| {
                let mut goal = kept.unwrap();
                goal.pause(11);
                Ok(Some(goal))
            })
            .unwrap()
            .unwrap();
        assert!(paused.paused);
        assert_eq!(store.goal("s1").unwrap(), Some(paused.clone()));
        assert_eq!(told(&sink.take()), [SESSION_STORE_CHANGED, GOAL_CHANGED]);

        // Nothing changed is nothing written or told.
        store.edit_goal("s1", Ok).unwrap();
        assert!(sink.take().is_empty());
        assert_eq!(store.get().unwrap().data.revision, 3);

        // An edit that fails leaves the goal as it was.
        assert!(store
            .edit_goal("s1", |_| Err("refused".to_string()))
            .is_err());
        assert!(store
            .edit_goal("s1", |_| Ok(Some(Goal::default())))
            .is_err());
        assert_eq!(store.goal("s1").unwrap(), Some(paused));
        assert!(sink.take().is_empty());

        assert_eq!(store.edit_goal("s1", |_| Ok(None)).unwrap(), None);
        let events = sink.take();
        assert_eq!(told(&events), [SESSION_STORE_CHANGED, GOAL_CLEARED]);
        assert_eq!(events[1].1, serde_json::json!({ "conversation": "s1" }));
        assert!(store.get().unwrap().data.goals.is_empty());
        assert!(store.edit_goal("", |_| Ok(Some(goal("ship")))).is_err());
    }

    #[test]
    fn the_checks_of_a_conversation_s_goals_outlast_a_goal_set_again_or_cleared() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        store.edit_goal("s1", |_| Ok(Some(goal("ship")))).unwrap();
        let checked = |reason: &'static str, at: u64| {
            store
                .edit_goal("s1", |kept| {
                    let mut goal = kept.unwrap();
                    goal.not_met(reason, at, &crate::goals::Anchor::default());
                    Ok(Some(goal))
                })
                .unwrap();
        };
        let now = now_secs();
        checked("no tests", now);
        checked("one fails", now);
        let words = |store: &SessionStore| -> Vec<(u32, String)> {
            store
                .goal_checks("s1")
                .unwrap()
                .into_iter()
                .map(|check| (check.n, check.reason))
                .collect()
        };
        assert_eq!(
            words(&store),
            [(1, "no tests".to_string()), (2, "one fails".to_string())]
        );
        // A goal set in its place keeps them, and its own follow.
        store.edit_goal("s1", |_| Ok(Some(goal("other")))).unwrap();
        checked("still none", now);
        assert_eq!(words(&store).len(), 3);
        assert_eq!(words(&store)[2], (1, "still none".to_string()));
        // Cleared, they stay too.
        store.edit_goal("s1", |_| Ok(None)).unwrap();
        assert_eq!(words(&store).len(), 3);
    }

    #[test]
    fn the_checks_of_a_goal_no_longer_active_go_after_a_while() {
        let (_home, _sink, store) = make_store();
        store.hand_over(SessionData::default()).unwrap();
        let old = now_secs() - crate::goals::CHECKS_LINGER - 10;
        store
            .edit_goal("s1", |_| {
                let mut goal = goal("ship");
                goal.not_met("no tests", old, &crate::goals::Anchor::default());
                Ok(Some(goal))
            })
            .unwrap();
        assert_eq!(store.goal_checks("s1").unwrap().len(), 1);
        store.edit_goal("s1", |_| Ok(None)).unwrap();
        // The next write of any goal lets them go.
        store.edit_goal("s2", |_| Ok(Some(goal("other")))).unwrap();
        assert!(store.goal_checks("s1").unwrap().is_empty());
    }

    #[test]
    fn a_store_kept_before_goals_reads_with_none() {
        let (_home, _sink, store) = make_store();
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(
            store.path(),
            r#"{"version":1,"revision":3,"mine":{"/repo":["s1"]},"names":{},"ownNames":[],"placeholderNames":[],"tokens":{}}"#,
        )
        .unwrap();
        let stored = store.get().unwrap();
        assert!(!stored.unreadable);
        assert!(stored.data.goals.is_empty());
        let raw: Value = serde_json::from_str(&render(&stored.data).unwrap()).unwrap();
        assert!(raw.get("goals").is_none());
    }

    #[test]
    fn a_kept_goal_reads_with_its_fields_defaulted_and_keeps_what_it_does_not_know() {
        let (_home, _sink, store) = make_store();
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(
            store.path(),
            r#"{"version":1,"revision":3,"mine":{},"names":{},"ownNames":[],"placeholderNames":[],"tokens":{},
               "goals":{"s1":{"objective":"ship","reviewer":"lead","origin":"workflow","engine":"remote",
                        "lastCheck":{"reason":"no","at":4,"judge":{"model":"small"}}},
                        "s2":{"status":"active"}}}"#,
        )
        .unwrap();
        let kept = store.goal("s1").unwrap().unwrap();
        assert_eq!(kept.objective, "ship");
        assert_eq!(kept.status, crate::goals::GoalStatus::Active);
        assert_eq!((kept.tries, kept.paused, kept.budget), (0, false, None));
        store.hand_over(SessionData::default()).unwrap();
        store
            .update(
                &Change::Adopt {
                    project: "/repo".into(),
                    id: "s3".into(),
                },
                Some(0),
            )
            .unwrap();
        let raw: Value =
            serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap();
        let written = &raw["goals"]["s1"];
        assert_eq!(written["reviewer"], serde_json::json!("lead"));
        assert_eq!(written["origin"], serde_json::json!("workflow"));
        assert_eq!(written["engine"], serde_json::json!("remote"));
        assert_eq!(
            written["lastCheck"],
            serde_json::json!({ "reason": "no", "at": 4, "judge": { "model": "small" } })
        );
        // One with no objective is no goal.
        let mut data = store.get().unwrap().data;
        data.sanitize();
        assert!(!data.goals.contains_key("s2"));
    }

    /// The store as the version before goals reads it: every field it
    /// knows, and the rest kept as it came.
    #[derive(Serialize, Deserialize)]
    struct BeforeGoals {
        #[serde(default)]
        mine: BTreeMap<String, Vec<String>>,
        #[serde(flatten)]
        extra: BTreeMap<String, Value>,
    }

    #[test]
    fn the_version_before_goals_reads_a_store_with_goals_and_writes_them_back() {
        let mut data = SessionData::default();
        data.mine.insert("/repo".into(), vec!["s1".into()]);
        data.goals.insert("s1".into(), goal("ship"));
        let written = render(&data).unwrap();
        let before: BeforeGoals = serde_json::from_str(&written).unwrap();
        assert_eq!(before.mine.get("/repo").unwrap(), &vec!["s1".to_string()]);
        let rewritten = serde_json::to_string(&before).unwrap();
        let after: SessionData = serde_json::from_str(&rewritten).unwrap();
        assert_eq!(after.goals.get("s1"), Some(&goal("ship")));
    }

    #[test]
    fn a_hand_over_brings_no_goal() {
        let (_home, _sink, store) = make_store();
        let mut held = SessionData::default();
        held.goals.insert("s1".into(), goal("ship"));
        let stored = store.hand_over(held).unwrap();
        assert!(stored.data.goals.is_empty());
    }
}
