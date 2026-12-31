//! The sessions a machine holds, as another device of the account is told
//! of them: a phone that follows them, or another desktop.
//!
//! A desktop's window tells its core every session row it holds. The core answers `sessions_held` with the
//! rows of this machine's own projects, as the window last told them, and
//! sends [`SESSIONS_HELD`] each time they change, with the rows that
//! changed and the tokens of those that went. A machine with
//! no window, such as `chord-remote`, has no rows told: it answers from
//! what runs there and the conversations its session store keeps, those
//! that no longer run with no run, and sends the event when that changes,
//! as its daemon looks every [`CHECK_EVERY_MS`].
//!
//! Read marks are shared. Another device marks a held session read with
//! `sessions_held_read`, naming the last turn it saw by when it was, as
//! this machine's rows said it and so by this machine's clock: the core
//! sends [`SESSIONS_HELD_READ`] with the session's token and that time,
//! every window that holds the session marks it read unless it had a turn
//! since, and the rows say so at once. A session read in a window is told
//! as read in the window's next report, and a window that reads a session
//! of a project on another machine sends that machine the mark, and marks
//! one read that machine's [`SESSIONS_HELD`] says was read there.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::ThreadId;
use std::time::SystemTime;

use chord_link::wait_line::{self, WaitLine};
use serde::{Deserialize, Serialize};

use crate::one_row::Turns;
use crate::session_store::SessionData;

/// Sent with [`Changes`] each time the sessions held change.
pub const SESSIONS_HELD: &str = "sessions_held";

/// Sent with `{ token, turn }` when another device marked the session
/// read as of its turn at `turn`.
pub const SESSIONS_HELD_UNREAD: &str = "sessions_held_unread";

/// Another device marked a session read.
pub const SESSIONS_HELD_READ: &str = "sessions_held_read";

/// How often a machine with no window looks whether what it holds
/// changed, in milliseconds.
pub const CHECK_EVERY_MS: u64 = 2_000;

/// What a session waits on from the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Waits {
    Question,
    Permission,
    #[serde(other)]
    Unknown,
}

pub(crate) const UNREADABLE: &str = "A conversation could not be read.";

pub const PROJECTS_HELD: &str = "projects_held";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldProject {
    pub path: String,
    pub name: String,
    pub identity: Option<crate::project::ProjectIdentity>,
    pub inactive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WaitingApproval {
    pub id: i64,
    pub who: String,
    pub when: crate::team::When,
    pub asks: u32,
    pub rounds: u32,
    pub allowed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalSummary {
    pub id: i64,
    pub who: String,
    pub when: crate::team::When,
    pub standing: crate::run::Standing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TeamHandOver {
    pub line: String,
    pub at: i64,
}

/// The core owns standings. A window may supply the step and member words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamRun {
    pub team: String,
    pub planner: Option<String>,
    pub builder: Option<String>,
    pub has_plan: bool,
    pub has_change: bool,
    pub handed_over: Option<TeamHandOver>,
    pub approvals: Vec<ApprovalSummary>,
    pub lead: String,
    pub agent: Option<String>,
    pub step: Option<String>,
    pub words: Option<String>,
    pub when: crate::team::When,
    pub passed: usize,
    pub of: usize,
    pub round: Option<u32>,
    pub waiting: Vec<WaitingApproval>,
    pub revision: String,
    pub at: i64,
}

/// Only the prompt is shared. Values go directly to the secret service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretPrompt {
    pub id: String,
    pub name: String,
    pub why: String,
}

/// One session a machine holds, as the window reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_trust: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust_gate: Option<String>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub team_run: Option<TeamRun>,
    #[serde(default, skip_serializing)]
    pub team_step: Option<String>,
    #[serde(default, skip_serializing)]
    pub team_words: Option<String>,
    #[serde(skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub conduct: Vec<crate::conduct_questions::Open>,
    #[serde(skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub desktop_questions: Vec<crate::conduct_questions::Open>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secret_asks: Vec<SecretPrompt>,
    #[serde(default, skip_serializing)]
    pub briefing_from: Option<String>,
    pub token: String,
    /// The project's folder.
    pub project: String,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_line: Option<String>,
    pub harness: String,
    pub conversation: Option<String>,
    pub harness_account: Option<String>,
    /// In milliseconds.
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen_requests: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_turn: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_event_turn: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_turn: Option<u64>,
    /// A turn runs; null where that is not known, as for a terminal on a
    /// machine with no window.
    pub running: Option<bool>,
    /// The folder it works in, when it is not the project's.
    pub cwd: Option<String>,
    /// The starter token, empty for an outside caller with no Chord row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starter: Option<String>,
    /// True for a manual reopen, false when the child resumes whole.
    /// A row without a decision leaves the stored link alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached: Option<bool>,
    /// The id of its run, while one is up: the pty's, or the integrated
    /// session's.
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The permission mode it runs in, where it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default)]
    pub unread: bool,
    /// The user moved it into Earlier, and it was not active since. Only a
    /// window knows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    /// Whether the project it is drawn under stands under Inactive. Only a
    /// window knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive: Option<bool>,
    /// It runs in a terminal, not integrated.
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub waits: Option<Waits>,
    /// What it waits for, in words. It may hold a command or a path, so it
    /// goes to other devices only over the encrypted connection, never
    /// into a record the account's service keeps, nor into a log.
    #[serde(
        default,
        deserialize_with = "wait_line::read",
        skip_serializing_if = "Option::is_none"
    )]
    pub waits_for: Option<WaitLine>,
    /// The effort it runs at, where it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The Codex profile it runs under.
    #[serde(default)]
    pub profile: Option<String>,
    /// Whether it starts reading only; null leaves it to the core, which
    /// keeps a member of a team's run that reads only reading only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reads_only: Option<bool>,
    /// The history on this row may be read, but its latest conversation
    /// could not be established for a start.
    #[serde(skip)]
    pub(crate) unsettled: bool,
    /// It reads only because nothing kept says whether it does.
    #[serde(skip)]
    pub precaution: bool,
}

/// A run on a machine with no window, as the core knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunHere {
    pub id: String,
    pub terminal: bool,
    pub harness: Option<String>,
    pub project: Option<String>,
    pub token: Option<String>,
    pub conversation: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub account: Option<String>,
    pub started: Option<u64>,
    pub working: bool,
    pub waits: Option<Waits>,
    pub waits_for: Option<WaitLine>,
    pub effort: Option<String>,
    pub profile: Option<String>,
    pub reads_only: Option<bool>,
    /// It reads only because nothing said whether it does as it started.
    pub precaution: bool,
}

/// A conversation the session store keeps, as its harness's records say
/// it: which harness holds it, the account whose directory it is under
/// where that is not the harness's own, when it last had a turn, in
/// milliseconds, and the folder it ran in when that is not the project's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredConversation {
    pub starter: Option<String>,
    pub harness: String,
    pub account: Option<String>,
    pub last_turn: Option<u64>,
    /// When it had its first, in milliseconds as the last.
    pub began: Option<u64>,
    pub cwd: Option<String>,
    /// Whether nothing says which conversation its session has now, as
    /// while one that may be the latest cannot be read.
    pub unsettled: bool,
}

/// The rows of this machine's own projects among those a window told:
/// a row of a project on another machine is that machine's to tell.
pub fn here(rows: &[HeldRow]) -> Vec<HeldRow> {
    rows.iter()
        .filter(|row| {
            matches!(
                crate::remote_path::route(&row.project),
                crate::remote_path::Route::Local(_)
            )
        })
        .cloned()
        .collect()
}

/// The rows of a machine with no window: each agent that runs, with its
/// token, project and title from the session store where its start did
/// not say them, then each conversation the store keeps for a project that
/// no run holds, with no run. A run whose token or project is known from
/// neither is left out, as no device could follow it. A token kept with
/// more than one conversation is listed once, with the reason where the
/// latest could not be read. A kept conversation starts again reading only
/// as the store says it ran, and reading only where the store does not say.
pub fn headless(
    runs: Vec<RunHere>,
    store: &SessionData,
    found: &BTreeMap<String, StoredConversation>,
) -> Vec<HeldRow> {
    let mut rows: Vec<HeldRow> = runs
        .into_iter()
        .filter_map(|run| {
            let conversation = run
                .conversation
                .clone()
                .or_else(|| newest_with_token(store, run.token.as_deref()?));
            let kept = conversation.as_ref().and_then(|id| store.tokens.get(id));
            let token = run.token.or_else(|| kept.map(|kept| kept.token.clone()))?;
            let project = run
                .project
                .or_else(|| kept.map(|kept| kept.project.clone()))?;
            let title = conversation
                .as_ref()
                .and_then(|id| store.names.get(id))
                .cloned();
            Some(HeldRow {
                team_run: None,
                team_step: None,
                team_words: None,
                start_error: None,
                needs_trust: false,
                trust_gate: None,
                conduct: vec![],
                desktop_questions: vec![],
                secret_asks: vec![],
                briefing_from: None,
                last_line: None,
                requests: vec![],
                seen_requests: vec![],
                event_turn: None,
                seen_event_turn: None,
                token,
                project,
                title,
                harness: run.harness.unwrap_or_default(),
                conversation,
                harness_account: run.account,
                started: run.started,
                last_turn: None,
                seen_turn: None,
                running: (!run.terminal).then_some(run.working),
                cwd: run.cwd,
                starter: None,
                detached: None,
                run: Some(run.id),
                model: run.model,
                mode: run.mode,
                unread: false,
                earlier: false,
                inactive: None,
                terminal: run.terminal,
                waits: run.waits,
                waits_for: run.waits_for,
                effort: run.effort,
                profile: run.profile,
                reads_only: run.reads_only,
                unsettled: false,
                precaution: run.precaution,
            })
        })
        .collect();
    let mut shared = std::collections::HashMap::<(&str, &str), usize>::new();
    for kept in store.tokens.values() {
        *shared.entry((&kept.token, &kept.project)).or_default() += 1;
    }
    for (project, ids) in &store.mine {
        // A session that went on in more than one is listed by the one it
        // has now.
        for id in ids.iter().rev() {
            let (Some(kept), Some(conversation)) = (store.tokens.get(id), found.get(id)) else {
                continue;
            };
            let held = rows.iter().any(|row| {
                row.token == kept.token || row.conversation.as_deref() == Some(id.as_str())
            });
            if held {
                continue;
            }
            if shared[&(kept.token.as_str(), kept.project.as_str())] > 1 {
                let current = crate::one_row::current(
                    store,
                    &kept.token,
                    project,
                    &|id| ids.iter().any(|mine| mine == id) && found.contains_key(id),
                    &|id| {
                        found.get(id).map_or_else(Default::default, |kept| Turns {
                            last: kept.last_turn,
                            began: kept.began,
                        })
                    },
                );
                if current.is_some_and(|current| current != *id) {
                    continue;
                }
            }
            rows.push(HeldRow {
                team_run: None,
                team_step: None,
                team_words: None,
                start_error: None,
                needs_trust: false,
                trust_gate: None,
                conduct: vec![],
                desktop_questions: vec![],
                secret_asks: vec![],
                briefing_from: None,
                last_line: None,
                requests: vec![],
                seen_requests: vec![],
                event_turn: None,
                seen_event_turn: None,
                token: kept.token.clone(),
                project: project.clone(),
                title: store.names.get(id).cloned(),
                harness: conversation.harness.clone(),
                conversation: Some(id.clone()),
                harness_account: conversation.account.clone(),
                started: None,
                last_turn: conversation.last_turn,
                seen_turn: None,
                running: Some(false),
                cwd: conversation.cwd.clone(),
                starter: None,
                detached: None,
                run: None,
                model: None,
                mode: None,
                unread: false,
                earlier: false,
                inactive: None,
                terminal: false,
                waits: None,
                unsettled: conversation.unsettled,
                waits_for: if conversation.unsettled {
                    WaitLine::of(UNREADABLE)
                } else {
                    None
                },
                effort: None,
                profile: None,
                reads_only: Some(store.reads_only.get(id).copied().unwrap_or(true)),
                precaution: !store.reads_only.contains_key(id),
            });
        }
    }
    for row in &mut rows {
        if let Some(conversation) = row.conversation.as_ref().and_then(|id| found.get(id)) {
            row.starter.clone_from(&conversation.starter);
        }
    }
    rows.sort_by(|a, b| {
        a.started
            .cmp(&b.started)
            .then_with(|| a.token.cmp(&b.token))
    });
    rows
}

/// Whether each integrated run reads only, by its conversation, where the
/// store does not keep it so already. One that does so as a precaution says
/// nothing of its conversation.
pub fn reads_only_unkept(runs: &[RunHere], store: &SessionData) -> Vec<(String, bool)> {
    runs.iter()
        .filter(|run| !run.terminal && !run.precaution)
        .filter_map(|run| Some((run.conversation.clone()?, run.reads_only?)))
        .filter(|(id, on)| store.reads_only.get(id) != Some(on))
        .collect()
}

/// A chat's children in real projects stand on their own on a phone. A
/// member's row says nothing of a team whose lead the phone is not given.
pub(crate) fn for_phone<'a>(
    rows: &'a [HeldRow],
    chats: Option<&std::path::Path>,
    host: Option<&crate::notifications::Host>,
) -> std::borrow::Cow<'a, [HeldRow]> {
    let chat_tokens: std::collections::HashSet<_> = rows
        .iter()
        .filter(|row| Some(std::path::Path::new(&row.project)) == chats)
        .map(|row| row.token.as_str())
        .collect();
    let is_chat =
        |token: &str| chat_tokens.contains(token) || host.is_some_and(|h| h.was_chat(token));
    let listed: std::collections::HashSet<_> = rows
        .iter()
        .map(|row| row.token.as_str())
        .filter(|token| !chat_tokens.contains(token))
        .collect();
    let led_unseen = |row: &HeldRow| {
        row.team_run
            .as_ref()
            .is_some_and(|run| !listed.contains(run.lead.as_str()))
    };
    if chat_tokens.is_empty()
        && !rows.iter().any(|row| {
            !row.desktop_questions.is_empty()
                || !row.secret_asks.is_empty()
                || row.starter.as_deref().is_some_and(is_chat)
                || led_unseen(row)
        })
    {
        return std::borrow::Cow::Borrowed(rows);
    }
    std::borrow::Cow::Owned(
        rows.iter()
            .filter(|row| !chat_tokens.contains(row.token.as_str()))
            .cloned()
            .map(|mut row| {
                if !row.desktop_questions.is_empty() && row.conduct.is_empty() {
                    row.waits_for = chord_link::wait_line::WaitLine::of(
                        "Answer on the computer running this session.",
                    );
                }
                row.desktop_questions.clear();
                row.secret_asks.clear();
                if row.starter.as_deref().is_some_and(is_chat) {
                    row.starter = None;
                }
                if led_unseen(&row) {
                    row.team_run = None;
                }
                row
            })
            .collect(),
    )
}

/// What changed among the sessions held since other devices were last
/// told: each row that is new or differs, and the tokens of the rows that
/// went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub rows: Vec<HeldRow>,
    pub gone: Vec<String>,
}

impl Changes {
    /// What changed from `before`, the rows last told, to `now`.
    pub fn between(before: &[HeldRow], now: &[HeldRow]) -> Self {
        let rows = now
            .iter()
            .filter(|row| !before.contains(row))
            .cloned()
            .collect();
        let gone = before
            .iter()
            .filter(|was| !now.iter().any(|row| row.token == was.token))
            .map(|was| was.token.clone())
            .collect();
        Changes { rows, gone }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.gone.is_empty()
    }
}

/// The conversation the session `token` has now, as the store keeps it.
fn newest_with_token(store: &SessionData, token: &str) -> Option<String> {
    let project = store
        .tokens
        .iter()
        .filter(|(_, kept)| kept.token == token)
        .max_by_key(|(id, kept)| {
            store
                .mine
                .get(&kept.project)
                .and_then(|ids| ids.iter().position(|mine| mine == *id))
        })
        .map(|(_, kept)| kept.project.as_str())?;
    // One the project holds comes before one it no longer does, and one it
    // does not hold still names the row where there is no other.
    let current = |stored: &dyn Fn(&str) -> bool| {
        crate::one_row::current(store, token, project, stored, &|_| Turns::default())
    };
    current(&|id| crate::one_row::held(store, id)).or_else(|| current(&|_| true))
}

/// One row for each session: other devices know a row by its token, so of
/// rows with one token in one project they are told the one that runs, else
/// one the user did not open by hand, else one no other of them went on
/// from, else the one with the latest turn.
pub(crate) fn one_each(rows: &mut Vec<HeldRow>, store: impl FnOnce() -> SessionData) {
    let mut seen = std::collections::HashSet::new();
    if rows
        .iter()
        .all(|row| seen.insert((&row.token, &row.project)))
    {
        return;
    }
    let store = store();
    let ids: Vec<_> = rows
        .iter()
        .filter_map(|row| row.conversation.clone())
        .collect();
    let behind = crate::one_row::behind(&store, ids.iter());
    let went_on = |row: &HeldRow| {
        let id = row.conversation.as_deref();
        id.is_some_and(|id| behind.contains(id))
    };
    let rank = |row: &HeldRow| {
        (
            row.run.is_some(),
            row.detached != Some(true),
            !went_on(row),
            row.last_turn.or(row.started),
        )
    };
    let mut best = std::collections::HashMap::<(String, String), usize>::new();
    for (at, row) in rows.iter().enumerate() {
        best.entry((row.token.clone(), row.project.clone()))
            .and_modify(|kept| {
                if rank(row) > rank(&rows[*kept]) {
                    *kept = at;
                }
            })
            .or_insert(at);
    }
    if best.len() < rows.len() {
        let kept: std::collections::HashSet<_> = best.into_values().collect();
        let mut at = 0;
        rows.retain(|_| {
            at += 1;
            kept.contains(&(at - 1))
        });
    }
}

/// What a machine with no window looks at to tell whether what it holds
/// may have changed: whether anything runs, and when its session store or
/// settings were last written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recheck {
    ran: bool,
    stamp: Option<Option<SystemTime>>,
}

impl Recheck {
    /// Whether to look again, as `runs` says whether anything runs now and
    /// `stamp` when the store or settings were last written: while anything
    /// runs or ran at the last look, and when either changed. Nothing
    /// changes the sessions held when nothing runs and both stand still.
    pub fn due(&mut self, runs: bool, stamp: Option<SystemTime>) -> bool {
        let due = runs || self.ran || self.stamp != Some(stamp);
        self.ran = runs;
        self.stamp = Some(stamp);
        due
    }
}

/// The session store as a machine with no window last read it, and the
/// conversations found for it, kept while the store is not written and the
/// same runs run.
type StoredRead = (SessionData, BTreeMap<String, StoredConversation>);

/// How long a session whose latest conversation could not be read is left
/// before it is looked for again.
const UNSETTLED_FOR: std::time::Duration = std::time::Duration::from_secs(30);

/// What the core keeps of the sessions held: the rows the window last
/// told, none where no window told any, the rows last sent to other
/// devices, and the tokens of those another device is starting again,
/// each with the thread that starts it.
#[derive(Default)]
pub struct Kept {
    pub(crate) projects: Mutex<Vec<HeldProject>>,
    marks: Mutex<BTreeMap<String, Mark>>,
    window: Mutex<Option<Vec<HeldRow>>>,
    /// The window that told the rows went, so they say nothing of what the
    /// machine has.
    closed: AtomicBool,
    told: Mutex<Option<Vec<HeldRow>>>,
    stored: Mutex<Option<(StoredKey, StoredRead, std::time::Instant)>>,
    resuming: Mutex<BTreeMap<String, ThreadId>>,
}

/// A held session being started again, by its token, for as long as the
/// guard lives.
pub struct Resuming<'a> {
    kept: &'a Kept,
    token: String,
}

impl Drop for Resuming<'_> {
    fn drop(&mut self) {
        self.kept
            .resuming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.token);
    }
}

/// When the session store or settings were last written, and the ids of
/// what ran, as a read of the store was made.
pub type StoredKey = (Option<SystemTime>, Vec<String>);

enum Mark {
    Unread { acknowledged: bool },
    Seen(u64),
}

impl Kept {
    /// Holds the session `token` as being started again until the guard
    /// goes, or None where a start of it is under way already.
    pub fn resuming(&self, token: &str) -> Option<Resuming<'_>> {
        let mut resuming = self
            .resuming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if resuming.contains_key(token) {
            return None;
        }
        resuming.insert(token.to_string(), std::thread::current().id());
        Some(Resuming {
            kept: self,
            token: token.to_string(),
        })
    }

    /// Whether another device's start of the session `token` is under
    /// way on a thread other than this one: the start a device asked for
    /// runs on the thread that holds its guard.
    pub fn resumed_elsewhere(&self, token: &str) -> bool {
        self.resuming
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(token)
            .is_some_and(|thread| *thread != std::thread::current().id())
    }

    /// The session store and the conversations found for it, read again
    /// with `read` only where `key` differs from the last read's, or where
    /// that left a session unsettled and [`UNSETTLED_FOR`] has passed.
    pub fn stored(&self, key: StoredKey, read: impl FnOnce() -> StoredRead) -> StoredRead {
        let mut stored = self.stored.lock().expect("held lock");
        match stored.as_ref() {
            Some((kept, read, at))
                if *kept == key
                    && (at.elapsed() < UNSETTLED_FOR
                        || !read.1.values().any(|found| found.unsettled)) =>
            {
                read.clone()
            }
            _ => {
                let fresh = read();
                *stored = Some((key, fresh.clone(), std::time::Instant::now()));
                fresh
            }
        }
    }

    /// Place ordering uses the latest available activity. Looking up
    /// transcripts can resolve every project path, even on a dead drive.
    pub fn recent_projects(&self) -> Vec<(String, u64)> {
        if let Some(rows) = self.told_by_window() {
            return rows
                .into_iter()
                .map(|row| {
                    (
                        row.project,
                        row.last_turn.or(row.started).unwrap_or_default(),
                    )
                })
                .collect();
        }
        let Ok(stored) = self.stored.try_lock() else {
            return vec![];
        };
        let Some((_, (store, found), _)) = stored.as_ref() else {
            return vec![];
        };
        store
            .mine
            .iter()
            .filter_map(|(project, ids)| {
                let time = ids.iter().filter_map(|id| found.get(id)?.last_turn).max()?;
                Some((project.clone(), time))
            })
            .collect()
    }

    /// Takes the rows the window holds.
    pub fn window(&self, rows: Vec<HeldRow>) {
        let mut marks = self.marks.lock().expect("marks lock");
        marks.retain(|token, mark| {
            let Some(row) = rows.iter().find(|row| row.token == *token) else {
                return false;
            };
            match mark {
                Mark::Seen(_) => !row.unread,
                Mark::Unread { acknowledged } => {
                    *acknowledged |= row.unread;
                    row.unread || !*acknowledged
                }
            }
        });
        for row in &rows {
            if let Some(turn) = row.seen_turn.filter(|_| !row.unread) {
                marks.insert(row.token.clone(), Mark::Seen(turn));
            }
        }
        *self.window.lock().expect("held lock") = Some(rows);
        self.closed.store(false, Ordering::SeqCst);
    }

    /// The window went, and holds no sessions.
    pub fn window_closed(&self) {
        self.window(Vec::new());
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Whether a window is there that told every session it holds.
    pub fn window_tells(&self) -> bool {
        !self.closed.load(Ordering::SeqCst) && self.window.lock().expect("held lock").is_some()
    }

    /// The rows of this machine's projects the window last told, or none
    /// where no window told any.
    pub fn told_by_window(&self) -> Option<Vec<HeldRow>> {
        self.window.lock().expect("held lock").as_deref().map(here)
    }

    /// Marks the session `token` read among the rows the window told, as
    /// of its turn at `turn`: a row whose last turn came after stays
    /// unread. With no `turn`, whatever its last turn.
    pub fn mark_read(&self, token: &str, turn: Option<u64>) {
        let mut marks = self.marks.lock().expect("marks lock");
        if let Some(turn) = turn {
            marks.insert(token.to_owned(), Mark::Seen(turn));
        } else {
            marks.remove(token);
        }
        if let Some(rows) = self.window.lock().expect("held lock").as_mut() {
            for row in rows.iter_mut().filter(|row| row.token == token) {
                if covers(turn, row.last_turn) {
                    row.unread = false;
                    row.seen_turn = turn.or(row.last_turn);
                }
            }
        }
    }

    /// Keeps unread marks even on a machine without a window.
    pub fn mark_unread(&self, token: &str) {
        self.marks.lock().expect("marks lock").insert(
            token.to_string(),
            Mark::Unread {
                acknowledged: false,
            },
        );
    }

    pub fn with_marks(&self, mut rows: Vec<HeldRow>) -> Vec<HeldRow> {
        let marks = self.marks.lock().expect("marks lock");
        for row in &mut rows {
            match marks.get(&row.token) {
                Some(Mark::Unread { .. }) => {
                    row.unread = true;
                    row.seen_turn = None;
                }
                Some(Mark::Seen(turn)) => row.seen_turn = Some(*turn),
                None => {}
            }
        }
        rows
    }

    /// Builds the rows held with `build`, and has `send` send what changed
    /// since they were last sent, if anything did. Both run under one
    /// lock, so changes go out in the order they were found.
    pub fn tell(
        &self,
        build: impl FnOnce() -> Vec<HeldRow>,
        send: impl FnOnce(&Changes, &[HeldRow], &[HeldRow]),
    ) {
        let mut told = self.told.lock().expect("held lock");
        let rows = build();
        let changes = Changes::between(told.as_deref().unwrap_or_default(), &rows);
        if !changes.is_empty() {
            send(&changes, told.as_deref().unwrap_or_default(), &rows);
        }
        *told = Some(rows);
    }
}

/// Whether a read mark as of the turn at `turn` covers a session whose
/// last turn was at `last`.
pub fn covers(turn: Option<u64>, last: Option<u64>) -> bool {
    match (turn, last) {
        (Some(turn), Some(last)) => last <= turn,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_store::KeptToken;

    fn row(token: &str, project: &str) -> HeldRow {
        HeldRow {
            team_run: None,
            team_step: None,
            team_words: None,
            start_error: None,
            needs_trust: false,
            trust_gate: None,
            conduct: vec![],
            desktop_questions: vec![],
            secret_asks: vec![],
            briefing_from: None,
            last_line: None,
            requests: vec![],
            seen_requests: vec![],
            event_turn: None,
            seen_event_turn: None,
            token: token.into(),
            project: project.into(),
            title: None,
            harness: "claude".into(),
            conversation: None,
            harness_account: None,
            started: None,
            last_turn: None,
            seen_turn: None,
            running: Some(false),
            cwd: None,
            starter: None,
            detached: None,
            run: None,
            model: None,
            mode: None,
            unread: false,
            earlier: false,
            inactive: None,
            terminal: false,
            waits: None,
            waits_for: None,
            effort: None,
            profile: None,
            reads_only: None,
            unsettled: false,
            precaution: false,
        }
    }

    #[test]
    fn large_project_snapshot_keeps_every_token_and_omits_absent_options() {
        let rows: Vec<_> = (0..1165)
            .map(|i| {
                let mut item = row(&format!("session-{i:04}"), "/work/store");
                item.conversation = Some(format!("conversation-{i:04}"));
                item.title = Some(format!("Review checkout change {i}"));
                item.last_turn = Some(1_800_000_000_000 - i * 60_000);
                item.starter = (i >= 1000).then(|| "former-starter".to_owned());
                item
            })
            .collect();
        let wire = serde_json::json!({"rows":rows});
        assert_eq!(wire["rows"].as_array().unwrap().len(), 1165);
        assert!(wire["rows"][0].get("effort").is_none());
        let bytes = serde_json::to_vec(&wire).unwrap().len();
        let restored: Vec<HeldRow> = serde_json::from_value(wire["rows"].clone()).unwrap();
        assert_eq!(restored, rows);
        eprintln!("sessions_held JSON bytes: {bytes}");
    }

    fn store() -> SessionData {
        let mut data = SessionData::default();
        data.tokens.insert(
            "conv-1".into(),
            KeptToken {
                token: "tok-1".into(),
                project: "/work/chord".into(),
                team: None,
                extra: Default::default(),
            },
        );
        data.names.insert("conv-1".into(), "Fix the relay".into());
        data
    }

    #[test]
    fn a_report_without_the_grown_fields_reads_with_none_of_them() {
        let read: HeldRow = serde_json::from_value(serde_json::json!({
            "token": "t", "project": "/p", "title": null, "harness": "codex",
            "conversation": null, "harnessAccount": null, "started": null,
            "lastTurn": null, "running": true, "cwd": null
        }))
        .unwrap();
        assert_eq!(read.run, None);
        assert!(read.start_error.is_none() && !read.needs_trust);
        assert!(!read.unread && !read.terminal);
        assert_eq!((read.waits, &read.waits_for), (None, &None));
        assert!(!serde_json::to_string(&read).unwrap().contains("waitsFor"));
        let mut both = row("t", "/p");
        both.start_error = Some("Trust this folder".into());
        both.needs_trust = true;
        both.waits = Some(Waits::Permission);
        both.waits_for = WaitLine::of("Wants to run cargo test");
        let written = serde_json::to_value(&both).unwrap();
        assert_eq!(written["waits"], "permission");
        assert_eq!(written["startError"], "Trust this folder");
        assert_eq!(written["needsTrust"], true);
        assert_eq!(written["waitsFor"], "Wants to run cargo test");
        assert_eq!(written["harnessAccount"], serde_json::Value::Null);
    }

    #[test]
    fn rows_of_projects_on_other_machines_are_left_to_them() {
        let rows = vec![row("a", "/work/chord"), row("b", "chord://m-2/work/chord")];
        let kept = here(&rows);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].token, "a");
    }

    #[test]
    fn a_run_with_no_start_said_takes_its_token_project_and_title_from_the_store() {
        let runs = vec![
            RunHere {
                id: "int-1".into(),
                conversation: Some("conv-1".into()),
                harness: Some("claude".into()),
                working: true,
                waits: Some(Waits::Question),
                waits_for: WaitLine::of("Go on?"),
                ..Default::default()
            },
            RunHere {
                id: "pty-1".into(),
                terminal: true,
                token: Some("tok-1".into()),
                ..Default::default()
            },
            RunHere {
                id: "pty-2".into(),
                terminal: true,
                ..Default::default()
            },
        ];
        let rows = headless(runs, &store(), &BTreeMap::new());
        assert_eq!(rows.len(), 2, "{rows:?}");
        let integrated = rows
            .iter()
            .find(|r| r.run.as_deref() == Some("int-1"))
            .unwrap();
        assert_eq!(integrated.token, "tok-1");
        assert_eq!(integrated.project, "/work/chord");
        assert_eq!(integrated.title.as_deref(), Some("Fix the relay"));
        assert_eq!(integrated.running, Some(true));
        assert!(!integrated.terminal);
        assert_eq!(integrated.waits, Some(Waits::Question));
        assert_eq!(integrated.waits_for, WaitLine::of("Go on?"));
        let terminal = rows
            .iter()
            .find(|r| r.run.as_deref() == Some("pty-1"))
            .unwrap();
        assert_eq!(terminal.conversation.as_deref(), Some("conv-1"));
        assert!(terminal.terminal);
        assert_eq!(terminal.running, None, "a terminal's turn is not known");
    }

    #[test]
    fn a_kept_conversation_no_run_holds_is_listed_with_no_run() {
        let mut data = store();
        data.mine
            .insert("/work/chord".into(), vec!["conv-1".into(), "conv-2".into()]);
        data.tokens.insert(
            "conv-2".into(),
            KeptToken {
                token: "tok-2".into(),
                project: "/work/chord".into(),
                team: None,
                extra: Default::default(),
            },
        );
        data.names.insert("conv-2".into(), "Ended one".into());
        let found: BTreeMap<String, StoredConversation> = ["conv-1", "conv-2"]
            .into_iter()
            .map(|id| {
                let conversation = StoredConversation {
                    starter: None,
                    harness: "claude".into(),
                    account: (id == "conv-2").then(|| "Work".into()),
                    began: None,
                    last_turn: Some(9_000),
                    cwd: None,
                    unsettled: false,
                };
                (id.to_string(), conversation)
            })
            .collect();
        let runs = vec![RunHere {
            id: "int-1".into(),
            conversation: Some("conv-1".into()),
            harness: Some("claude".into()),
            ..Default::default()
        }];
        let rows = headless(runs, &data, &found);
        assert_eq!(rows.len(), 2, "{rows:?}");
        let ended = rows.iter().find(|row| row.token == "tok-2").unwrap();
        assert_eq!(ended.run, None);
        assert_eq!(ended.running, Some(false));
        assert!(!ended.terminal);
        assert_eq!(ended.conversation.as_deref(), Some("conv-2"));
        assert_eq!(ended.title.as_deref(), Some("Ended one"));
        assert_eq!(ended.harness, "claude");
        assert_eq!(ended.harness_account.as_deref(), Some("Work"));
        assert_eq!(ended.last_turn, Some(9_000));
        assert_eq!(ended.reads_only, Some(true), "not kept, so reading only");
        data.reads_only.insert("conv-2".into(), false);
        let again = headless(Vec::new(), &data, &found);
        let ended = again.iter().find(|row| row.token == "tok-2").unwrap();
        assert_eq!(ended.reads_only, Some(false));
        let running = rows.iter().find(|row| row.token == "tok-1").unwrap();
        assert_eq!(running.run.as_deref(), Some("int-1"));

        let unknown = headless(Vec::new(), &data, &BTreeMap::new());
        assert!(unknown.is_empty(), "no harness found, none could start it");
    }

    #[test]
    fn a_token_kept_with_more_than_one_conversation_is_listed_with_its_newest() {
        let mut data = store();
        data.tokens.insert(
            "conv-2".into(),
            KeptToken {
                token: "tok-1".into(),
                project: "/work/chord".into(),
                team: None,
                extra: Default::default(),
            },
        );
        data.mine
            .insert("/work/chord".into(), vec!["conv-1".into(), "conv-2".into()]);
        let found: BTreeMap<String, StoredConversation> = ["conv-1", "conv-2"]
            .into_iter()
            .map(|id| {
                let conversation = StoredConversation {
                    harness: "claude".into(),
                    ..Default::default()
                };
                (id.to_string(), conversation)
            })
            .collect();
        let rows = headless(Vec::new(), &data, &found);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].conversation.as_deref(), Some("conv-2"));
    }

    fn kept_under_one_token(ids: &[&str], links: serde_json::Value) -> SessionData {
        let tokens: BTreeMap<_, _> = ids
            .iter()
            .map(|id| (*id, serde_json::json!({"token":"t","project":"/p"})))
            .collect();
        serde_json::from_value(serde_json::json!({
            "mine": {"/p": ids}, "tokens": tokens, "continuations": links,
        }))
        .unwrap()
    }

    fn found(turns: &[(&str, u64)]) -> BTreeMap<String, StoredConversation> {
        turns
            .iter()
            .map(|(id, turn)| {
                let conversation = StoredConversation {
                    harness: "claude".into(),
                    last_turn: Some(*turn),
                    ..Default::default()
                };
                (id.to_string(), conversation)
            })
            .collect()
    }

    #[test]
    fn a_session_resumed_whole_is_listed_with_the_conversation_it_went_back_to() {
        let data = kept_under_one_token(
            &["a", "b"],
            serde_json::json!({"a":{"back":"b","took":"b"},"b":{"took":"a"}}),
        );
        let rows = headless(Vec::new(), &data, &found(&[("a", 1), ("b", 2)]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].conversation.as_deref(), Some("a"));
        assert_eq!(newest_with_token(&data, "t").as_deref(), Some("a"));
    }

    #[test]
    fn a_wrong_or_missing_link_lists_one_row_with_the_last_turn() {
        for links in [
            serde_json::json!({}),
            serde_json::json!({"b":{"from":"a","took":"a"},"c":{"from":"a","took":"a"}}),
        ] {
            let data = kept_under_one_token(&["a", "b", "c"], links);
            let rows = headless(Vec::new(), &data, &found(&[("a", 1), ("b", 2), ("c", 3)]));
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].conversation.as_deref(), Some("c"));
            // One whose transcript has gone leaves the one before it.
            let rows = headless(Vec::new(), &data, &found(&[("a", 1), ("b", 2)]));
            assert_eq!(rows[0].conversation.as_deref(), Some("b"));
        }
    }

    #[test]
    fn other_devices_are_told_one_row_for_each_session() {
        let of = |conversation: &str, turn: u64| {
            let mut item = row("t", "/p");
            item.conversation = Some(conversation.into());
            item.last_turn = Some(turn);
            item
        };
        let told = |mut rows: Vec<HeldRow>| {
            rows.push(row("other", "/p"));
            rows.push(row("t", "/q"));
            one_each(&mut rows, SessionData::default);
            assert_eq!(rows.len(), 3);
            rows.swap_remove(0).conversation.unwrap()
        };
        assert_eq!(told(vec![of("a", 1), of("b", 2)]), "b");
        assert_eq!(told(vec![of("b", 2), of("a", 1)]), "b");
        let mut by_hand = of("a", 3);
        by_hand.detached = Some(true);
        assert_eq!(told(vec![by_hand.clone(), of("b", 2)]), "b");
        by_hand.run = Some("run".into());
        assert_eq!(told(vec![by_hand, of("b", 2)]), "a");
    }

    #[test]
    fn a_run_whose_reading_only_the_store_does_not_keep_is_kept() {
        let run = |id: &str, conversation: &str, reads_only, terminal| RunHere {
            id: id.into(),
            conversation: Some(conversation.into()),
            reads_only,
            terminal,
            ..Default::default()
        };
        let mut data = store();
        data.reads_only.insert("conv-1".into(), true);
        let runs = vec![
            run("int-1", "conv-1", Some(true), false),
            run("int-2", "conv-2", Some(false), false),
            run("int-3", "conv-3", None, false),
            run("pty-1", "conv-4", Some(true), true),
        ];
        assert_eq!(
            reads_only_unkept(&runs, &data),
            vec![("conv-2".to_string(), false)]
        );
    }

    /// What `kept` sends of the rows the window told, if anything.
    fn told(kept: &Kept) -> Option<Changes> {
        let mut sent = None;
        kept.tell(
            || kept.told_by_window().unwrap_or_default(),
            |changes, _, _| sent = Some(changes.clone()),
        );
        sent
    }

    #[test]
    fn rows_are_told_once_until_they_change_and_a_read_mark_changes_them() {
        let kept = Kept::default();
        assert_eq!(kept.told_by_window(), None);
        assert_eq!(told(&kept), None, "nothing held, nothing to tell");
        let mut unread = row("a", "/p");
        unread.unread = true;
        kept.window(vec![unread, row("b", "/p")]);
        assert_eq!(told(&kept).unwrap().rows.len(), 2);
        assert_eq!(told(&kept), None);
        kept.mark_read("a", None);
        let changes = told(&kept).unwrap();
        assert_eq!(changes.rows.len(), 1, "only the row read");
        assert_eq!(changes.rows[0].token, "a");
        assert!(!changes.rows[0].unread);
        assert!(changes.gone.is_empty());
    }

    #[test]
    fn a_turn_after_the_one_a_mark_names_stays_unread() {
        let kept = Kept::default();
        let mut unread = row("a", "/p");
        unread.unread = true;
        unread.last_turn = Some(2_000);
        kept.window(vec![unread]);
        kept.mark_read("a", Some(1_000));
        assert!(kept.told_by_window().unwrap()[0].unread);
        kept.mark_read("a", Some(2_000));
        assert!(!kept.told_by_window().unwrap()[0].unread);
    }

    #[test]
    fn a_terminal_with_no_conversation_takes_the_newest_kept_under_its_token() {
        let mut data = store();
        data.tokens.insert(
            "conv-0".into(),
            KeptToken {
                token: "tok-1".into(),
                project: "/work/chord".into(),
                team: None,
                extra: Default::default(),
            },
        );
        data.mine
            .insert("/work/chord".into(), vec!["conv-1".into(), "conv-0".into()]);
        let runs = vec![RunHere {
            id: "pty-1".into(),
            terminal: true,
            token: Some("tok-1".into()),
            ..Default::default()
        }];
        let rows = headless(runs, &data, &BTreeMap::new());
        assert_eq!(rows[0].conversation.as_deref(), Some("conv-0"));
    }

    #[test]
    fn a_machine_with_no_window_looks_again_only_while_something_runs_or_its_store_changed() {
        let mut recheck = Recheck::default();
        let then = SystemTime::UNIX_EPOCH;
        let later = then + std::time::Duration::from_secs(1);
        assert!(recheck.due(false, Some(then)), "the first look");
        assert!(
            !recheck.due(false, Some(then)),
            "nothing runs, nothing changed"
        );
        assert!(recheck.due(true, Some(then)));
        assert!(recheck.due(false, Some(then)), "what ran ended");
        assert!(!recheck.due(false, Some(then)));
        assert!(recheck.due(false, Some(later)), "the store was written");
        assert!(!recheck.due(false, Some(later)));
    }

    #[test]
    fn the_store_is_read_again_only_when_it_was_written_or_the_runs_changed() {
        let kept = Kept::default();
        let reads = std::cell::Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            (store(), BTreeMap::new())
        };
        let then = Some(SystemTime::UNIX_EPOCH);
        kept.stored((then, vec![]), read);
        kept.stored((then, vec![]), read);
        assert_eq!(reads.get(), 1);
        kept.stored((then, vec!["int-1".into()]), read);
        kept.stored((None, vec!["int-1".into()]), read);
        assert_eq!(reads.get(), 3);
    }

    #[test]
    fn a_row_that_went_is_told_by_its_token() {
        let kept = Kept::default();
        kept.window(vec![row("a", "/p"), row("b", "/p")]);
        told(&kept).unwrap();
        kept.window(vec![row("b", "/p")]);
        let changes = told(&kept).unwrap();
        assert!(changes.rows.is_empty());
        assert_eq!(changes.gone, vec!["a".to_string()]);
    }
    #[test]
    fn only_a_read_reports_a_seen_turn() {
        let kept = Kept::default();
        let held = || kept.with_marks(vec![row("a", "/p")])[0].seen_turn;
        assert_eq!(held(), None);
        kept.mark_read("a", Some(42));
        assert_eq!(held(), Some(42));
        kept.mark_unread("a");
        assert_eq!(held(), None);
    }

    #[test]
    fn unread_marks_survive_headless_rebuilds_and_clear_on_read() {
        let kept = Kept::default();
        kept.mark_unread("a");
        assert!(kept.with_marks(vec![row("a", "/p")])[0].unread);
        assert!(!kept.with_marks(vec![row("b", "/p")])[0].unread);
        kept.mark_read("a", None);
        assert!(!kept.with_marks(vec![row("a", "/p")])[0].unread);
    }
    #[test]
    fn a_window_can_read_a_shared_unread_mark_after_showing_it() {
        let kept = Kept::default();
        kept.mark_unread("a");
        kept.window(vec![row("a", "/p")]);
        assert!(kept.with_marks(kept.told_by_window().unwrap())[0].unread);
        let mut unread = row("a", "/p");
        unread.unread = true;
        kept.window(vec![unread]);
        kept.window(vec![row("a", "/p")]);
        assert!(!kept.with_marks(kept.told_by_window().unwrap())[0].unread);
    }
}
