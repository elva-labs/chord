//! The sessions a machine holds, as its core answers `sessions_held` and
//! tells of them in the `sessions_held` event.
//!
//! The rows are read as the core writes them, camelCase, keeping only what
//! the phone's list shows. A field the phone does not read is passed over,
//! and one a later build adds is too.

use chord_link::wait_line::{self, WaitLine};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The event a machine's core sends each time the sessions it holds change.
pub const SESSIONS_HELD: &str = "sessions_held";

/// What a session waits on from the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Waits {
    Question,
    Permission,
    #[serde(other)]
    Unknown,
}

/// One session a machine holds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldRow {
    #[serde(default)]
    pub team_run: Option<Value>,
    #[serde(default)]
    pub conduct: Vec<Value>,
    /// The token of the session that started this one, when known.
    #[serde(default)]
    pub starter: Option<String>,
    /// The life of the daemon that told the row; see `Machine::instance`.
    #[serde(default)]
    pub instance: Option<String>,
    pub token: String,
    /// The project's folder on that machine.
    pub project: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub harness: String,
    /// The harness's id for its conversation, which its history is read
    /// by and which starting it again goes on from.
    #[serde(default)]
    pub conversation: Option<String>,
    /// The machine resolves history and image reads by this row's token.
    #[serde(default)]
    pub history_by_token: bool,
    /// The name of the harness account it runs under there, none for the
    /// harness's own.
    #[serde(default)]
    pub harness_account: Option<String>,
    /// The folder it works in, where that is not the project's.
    #[serde(default)]
    pub cwd: Option<String>,
    /// In milliseconds, by that machine's clock.
    #[serde(default)]
    pub started: Option<u64>,
    #[serde(default)]
    pub last_turn: Option<u64>,
    /// A turn runs; none where that is not known.
    #[serde(default)]
    pub running: Option<bool>,
    /// The id of its run, while one is up.
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub unread: bool,
    /// Moved into Earlier there. An older machine does not say.
    #[serde(default)]
    pub earlier: bool,
    /// Whether its project stands under Inactive there. An older machine
    /// does not say.
    #[serde(default)]
    pub inactive: Option<bool>,
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub waits: Option<Waits>,
    /// What it waits for, in one line. An older machine does not say.
    #[serde(default, deserialize_with = "wait_line::read")]
    pub waits_for: Option<WaitLine>,
}

/// The rows of an answer to `sessions_held`, `{ rows }`. A row that does
/// not read is left out.
pub fn answered(answer: &Value) -> Vec<HeldRow> {
    rows_of(&answer["rows"])
}

fn rows_of(rows: &Value) -> Vec<HeldRow> {
    rows.as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| serde_json::from_value(row.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// What changed among the sessions a machine holds: each row that is new
/// or differs, and the tokens of those that went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub rows: Vec<HeldRow>,
    pub gone: Vec<String>,
}

impl Changes {
    /// The changes a `sessions_held` event carries.
    pub fn read(payload: &Value) -> Self {
        Changes {
            rows: rows_of(&payload["rows"]),
            gone: payload["gone"]
                .as_array()
                .map(|gone| {
                    gone.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// Applies the changes to `held`: each row goes in place of the one with
    /// its token, or at the end, and each gone token's row leaves.
    pub fn apply(&self, held: &mut Vec<HeldRow>) {
        held.retain(|row| !self.gone.contains(&row.token));
        for row in &self.rows {
            match held.iter_mut().find(|held| held.token == row.token) {
                Some(held) => *held = row.clone(),
                None => held.push(row.clone()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(token: &str, title: &str) -> Value {
        json!({
            "token": token, "project": "/work/chord", "title": title, "harness": "claude-code",
            "conversation": "c-1", "harnessAccount": null, "started": 1, "lastTurn": 2,
            "running": true, "cwd": null, "starter": null, "run": "r-1", "model": "opus",
            "mode": "default", "unread": true, "terminal": false, "waits": "permission",
            "waitsFor": "Wants to run cargo test",
            "effort": null, "profile": null, "readsOnly": null,
        })
    }

    #[test]
    fn an_unfamiliar_request_keeps_the_session_in_the_list() {
        let mut pending = row("t-1", "Check it");
        pending["waits"] = json!("future");
        let rows = answered(&json!({"rows": [pending]}));
        assert_eq!(rows[0].waits, Some(Waits::Unknown));
    }

    #[test]
    fn reads_the_rows_a_core_answers_and_passes_over_one_that_does_not_read() {
        let rows = answered(&json!({ "rows": [row("t-1", "Fix it"), { "token": 4 }] }));
        assert_eq!(
            rows,
            vec![HeldRow {
                instance: None,
                starter: None,
                token: "t-1".into(),
                project: "/work/chord".into(),
                title: Some("Fix it".into()),
                harness: "claude-code".into(),
                conversation: Some("c-1".into()),
                history_by_token: false,
                harness_account: None,
                cwd: None,
                started: Some(1),
                last_turn: Some(2),
                running: Some(true),
                run: Some("r-1".into()),
                unread: true,
                earlier: false,
                inactive: None,
                terminal: false,
                waits: Some(Waits::Permission),
                team_run: None,
                conduct: vec![],
                waits_for: WaitLine::of("Wants to run cargo test"),
            }]
        );
        assert!(answered(&json!(null)).is_empty());
    }

    #[test]
    fn reads_the_starters_token_when_present() {
        let mut value = row("child", "Review");
        value["starter"] = json!("parent");
        let rows = answered(&json!({ "rows": [value] }));
        assert_eq!(rows[0].starter.as_deref(), Some("parent"));
    }

    #[test]
    fn a_row_from_an_older_build_reads_with_what_it_has() {
        let rows = answered(&json!({ "rows": [{ "token": "t", "project": "/p" }] }));
        assert_eq!(rows[0].running, None);
        assert!(
            !rows[0].unread && !rows[0].earlier && !rows[0].terminal && rows[0].waits.is_none()
        );
        assert!(rows[0].waits_for.is_none());
    }

    #[test]
    fn changes_replace_rows_by_token_add_new_ones_and_drop_gone_ones() {
        let mut held = answered(&json!({ "rows": [row("a", "A"), row("b", "B")] }));
        Changes::read(&json!({ "rows": [row("b", "B2"), row("c", "C")], "gone": ["a"] }))
            .apply(&mut held);
        let titles: Vec<_> = held.iter().map(|row| row.title.clone().unwrap()).collect();
        assert_eq!(titles, ["B2", "C"]);
    }
}
