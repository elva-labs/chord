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

/// Current schema version written to `sessions.json`.
pub const VERSION: u32 = 1;

/// Emitted whenever the session store changes on this core.
pub const SESSION_STORE_CHANGED: &str = "session_store_changed";

/// Path to `sessions.json` under Chord's home directory.
pub fn store_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(FILE)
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
    /// Whether each conversation's session reads only, as the core last
    /// ran it, by conversation id: kept by the core, so a session that
    /// ended where no window holds it starts again as it ran.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reads_only: BTreeMap<String, bool>,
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
            reads_only: BTreeMap::new(),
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

    /// Applies one mutation in place, bumping the affected conversation's row
    /// or token version and updating disown tombstones. Returns whether
    /// anything changed.
    pub fn apply(&mut self, change: &Change) -> bool {
        match change {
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
            Change::ReadsOnly { id, on } => {
                if id.is_empty() || self.reads_only.get(id) == Some(on) {
                    return false;
                }
                self.reads_only.insert(id.clone(), *on);
                true
            }
            Change::RemoveTokens { ids } => {
                let mut changed = false;
                for id in ids {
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
    RemoveTokens { ids: Vec<String> },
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
}

impl Change {
    /// Conversation ids targeted by this change.
    pub fn target_ids(&self) -> Vec<&str> {
        match self {
            Change::Adopt { id, .. }
            | Change::Disown { id, .. }
            | Change::SetName { id, .. }
            | Change::SetToken { id, .. }
            | Change::Rebind { id, .. }
            | Change::Quarantine { id }
            | Change::Fork { id, .. }
            | Change::ReadsOnly { id, .. } => vec![id.as_str()],
            Change::RemoveTokens { ids } => ids.iter().map(String::as_str).collect(),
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
fn lock_resolved(resolved: &Path) -> Result<File, String> {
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
fn write_atomic_resolved(resolved: &Path, text: &str) -> Result<(), String> {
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
    path: PathBuf,
    sink: Arc<dyn Sink>,
    writing: Mutex<()>,
}

impl SessionStore {
    pub fn new(home: &Path, sink: Arc<dyn Sink>) -> Self {
        Self {
            path: store_path(home),
            sink,
            writing: Mutex::new(()),
        }
    }

    /// Path to the backing `sessions.json` file.
    pub fn path(&self) -> &Path {
        &self.path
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
            Change::Quarantine { .. } | Change::Fork { .. } | Change::ReadsOnly { .. } => {}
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

        if data.apply(change) {
            data.revision = data.revision.saturating_add(1);
            write_atomic_resolved(&target, &render(&data)?)?;
            self.announce(&data);
        }
        let revision = data.revision;
        Ok(UpdateOutcome {
            conflict: false,
            revision,
            data: Some(data),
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

    /// The goal kept for conversation `id`, if any, with what is owed to
    /// it applied, as [`SessionStore::get`] does.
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

    fn announce(&self, data: &SessionData) {
        events::emit(
            &self.sink,
            SESSION_STORE_CHANGED,
            &Changed {
                host: None,
                data: data.clone(),
            },
        );
    }
}
