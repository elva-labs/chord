//! The sessions a machine holds, as another device of the account is told
//! of them: a phone that follows them, or another desktop.
//!
//! A desktop's window tells its core every session row it holds, for the
//! account's sync and for this. The core answers `sessions_held` with the
//! rows of this machine's own projects, as the window last told them, and
//! sends [`SESSIONS_HELD`] each time they change, with the rows that
//! changed and the tokens of those that went. A machine with
//! no window, such as `chord-remote`, has no rows told: it answers from
//! what runs there and the conversations its session store keeps, those
//! that no longer run with no run, and sends the event when that changes,
//! as its daemon looks every [`CHECK_EVERY_MS`].
//!
//! Read marks are shared. Another device marks a held session read with
//! `sessions_held_read`, naming the last turn it saw by when it was: the
//! core sends [`SESSIONS_HELD_READ`] with the session's token and that
//! time, every window that holds the session marks it read unless it had a
//! turn since, and the rows say so at once. A session read in a window is
//! told as read in the window's next report, and a window that reads a
//! session of a project on another machine sends that machine the mark.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::session_store::SessionData;

/// Sent with [`Changes`] each time the sessions held change.
pub const SESSIONS_HELD: &str = "sessions_held";

/// Sent with `{ token, turn }` when another device marked the session
/// read as of its turn at `turn`.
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
}

/// One session a machine holds, as the window reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldRow {
    pub token: String,
    /// The project's folder.
    pub project: String,
    pub title: Option<String>,
    pub harness: String,
    pub conversation: Option<String>,
    pub harness_account: Option<String>,
    /// In milliseconds.
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    /// A turn runs.
    pub running: bool,
    /// The folder it works in, when it is not the project's.
    pub cwd: Option<String>,
    /// The id of its run, while one is up: the pty's, or the integrated
    /// session's.
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The permission mode it runs in, where it is known.
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub unread: bool,
    /// It runs in a terminal, not integrated.
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub waits: Option<Waits>,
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
}

/// A conversation the session store keeps, as its harness's records say
/// it: which harness holds it, when it last had a turn, in milliseconds,
/// and the folder it ran in when that is not the project's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredConversation {
    pub harness: String,
    pub last_turn: Option<u64>,
    pub cwd: Option<String>,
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
/// neither is left out, as no device could follow it, and so is a kept
/// conversation whose harness is not in `found`, as none could start it
/// again.
pub fn headless(
    runs: Vec<RunHere>,
    store: &SessionData,
    found: &BTreeMap<String, StoredConversation>,
) -> Vec<HeldRow> {
    let mut rows: Vec<HeldRow> = runs
        .into_iter()
        .filter_map(|run| {
            let conversation = run.conversation.clone().or_else(|| {
                let token = run.token.as_deref()?;
                store
                    .tokens
                    .iter()
                    .find(|(_, kept)| kept.token == token)
                    .map(|(id, _)| id.clone())
            });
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
                token,
                project,
                title,
                harness: run.harness.unwrap_or_default(),
                conversation,
                harness_account: run.account,
                started: run.started,
                last_turn: None,
                running: run.working,
                cwd: run.cwd,
                run: Some(run.id),
                model: run.model,
                mode: run.mode,
                unread: false,
                terminal: run.terminal,
                waits: run.waits,
            })
        })
        .collect();
    for (project, ids) in &store.mine {
        for id in ids {
            let (Some(kept), Some(conversation)) = (store.tokens.get(id), found.get(id)) else {
                continue;
            };
            let held = rows.iter().any(|row| {
                row.token == kept.token || row.conversation.as_deref() == Some(id.as_str())
            });
            if held {
                continue;
            }
            rows.push(HeldRow {
                token: kept.token.clone(),
                project: project.clone(),
                title: store.names.get(id).cloned(),
                harness: conversation.harness.clone(),
                conversation: Some(id.clone()),
                harness_account: None,
                started: None,
                last_turn: conversation.last_turn,
                running: false,
                cwd: conversation.cwd.clone(),
                run: None,
                model: None,
                mode: None,
                unread: false,
                terminal: false,
                waits: None,
            });
        }
    }
    rows.sort_by(|a, b| {
        a.started
            .cmp(&b.started)
            .then_with(|| a.token.cmp(&b.token))
    });
    rows
}

/// What changed among the sessions held since other devices were last
/// told: each row that is new or differs, and the tokens of the rows that
/// went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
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

/// What the core keeps of the sessions held: the rows the window last
/// told, none where no window told any, and the rows last sent to other
/// devices.
#[derive(Default)]
pub struct Kept {
    window: Mutex<Option<Vec<HeldRow>>>,
    told: Mutex<Option<Vec<HeldRow>>>,
}

impl Kept {
    /// Takes the rows the window holds.
    pub fn window(&self, rows: Vec<HeldRow>) {
        *self.window.lock().expect("held lock") = Some(rows);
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
        if let Some(rows) = self.window.lock().expect("held lock").as_mut() {
            for row in rows.iter_mut().filter(|row| row.token == token) {
                if covers(turn, row.last_turn) {
                    row.unread = false;
                }
            }
        }
    }

    /// Builds the rows held with `build`, and has `send` send what changed
    /// since they were last sent, if anything did. Both run under one
    /// lock, so changes go out in the order they were found.
    pub fn tell(&self, build: impl FnOnce() -> Vec<HeldRow>, send: impl FnOnce(&Changes)) {
        let mut told = self.told.lock().expect("held lock");
        let rows = build();
        let changes = Changes::between(told.as_deref().unwrap_or_default(), &rows);
        if !changes.is_empty() {
            send(&changes);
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
            token: token.into(),
            project: project.into(),
            title: None,
            harness: "claude".into(),
            conversation: None,
            harness_account: None,
            started: None,
            last_turn: None,
            running: false,
            cwd: None,
            run: None,
            model: None,
            mode: None,
            unread: false,
            terminal: false,
            waits: None,
        }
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
        assert!(!read.unread && !read.terminal);
        assert_eq!(read.waits, None);
        let mut both = row("t", "/p");
        both.waits = Some(Waits::Permission);
        let written = serde_json::to_value(&both).unwrap();
        assert_eq!(written["waits"], "permission");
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
        assert!(integrated.running && !integrated.terminal);
        assert_eq!(integrated.waits, Some(Waits::Question));
        let terminal = rows
            .iter()
            .find(|r| r.run.as_deref() == Some("pty-1"))
            .unwrap();
        assert_eq!(terminal.conversation.as_deref(), Some("conv-1"));
        assert!(terminal.terminal);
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
                    harness: "claude".into(),
                    last_turn: Some(9_000),
                    cwd: None,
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
        assert!(!ended.running && !ended.terminal);
        assert_eq!(ended.conversation.as_deref(), Some("conv-2"));
        assert_eq!(ended.title.as_deref(), Some("Ended one"));
        assert_eq!(ended.harness, "claude");
        assert_eq!(ended.last_turn, Some(9_000));
        let running = rows.iter().find(|row| row.token == "tok-1").unwrap();
        assert_eq!(running.run.as_deref(), Some("int-1"));

        let unknown = headless(Vec::new(), &data, &BTreeMap::new());
        assert!(unknown.is_empty(), "no harness found, none could start it");
    }

    /// What `kept` sends of the rows the window told, if anything.
    fn told(kept: &Kept) -> Option<Changes> {
        let mut sent = None;
        kept.tell(
            || kept.told_by_window().unwrap_or_default(),
            |changes| sent = Some(changes.clone()),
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
    fn a_row_that_went_is_told_by_its_token() {
        let kept = Kept::default();
        kept.window(vec![row("a", "/p"), row("b", "/p")]);
        told(&kept).unwrap();
        kept.window(vec![row("b", "/p")]);
        let changes = told(&kept).unwrap();
        assert!(changes.rows.is_empty());
        assert_eq!(changes.gone, vec!["a".to_string()]);
    }
}
