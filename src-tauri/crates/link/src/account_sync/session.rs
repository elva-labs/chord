//! What a `session` record says of a session, read the same on every
//! device.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::account_crypto::wire::{is_valid_record_id, Id};

/// The most characters of a session's title that are written and read.
pub const TITLE_MOST: usize = 200;

/// A session, as its record holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub token: String,
    /// The `project` record id of the session's project.
    pub project: String,
    pub title: Option<String>,
    /// The harness, by the name its adapter registers under.
    pub harness: Option<String>,
    /// The harness account it runs under, by the name the user gave it.
    pub harness_account: Option<String>,
    /// The harness's own handle on the conversation.
    pub conversation: Option<String>,
    /// When it started and when its last turn was, in milliseconds.
    pub started: Option<u64>,
    pub last_turn: Option<u64>,
    /// The machine the session lives on.
    pub home: Id,
    /// The home said a turn is under way, and when it said so, in
    /// milliseconds.
    pub running: bool,
    pub state_at: Option<u64>,
    /// The `work` record id of the checkout it runs in.
    pub work: Option<String>,
    /// The token of the session that started it, when another did.
    pub starter: Option<String>,
}

impl Session {
    /// Reads the fields of a `session` record that hold a value. None when
    /// they do not read as a session: it has a token and names a project
    /// and its machine, its state names that machine, and its fields have
    /// their shapes. A conversation of another shape reads as none, and a
    /// title is cut to [`TITLE_MOST`].
    pub fn read(item: &Map<String, Value>) -> Option<Session> {
        let text = |field: &str| item.get(field).and_then(Value::as_str);
        let optional_text = |field: &str| -> Option<Option<String>> {
            match item.get(field) {
                None => Some(None),
                Some(Value::String(text)) => Some(Some(text.clone())),
                Some(_) => None,
            }
        };
        let optional_number = |field: &str| -> Option<Option<u64>> {
            match item.get(field) {
                None => Some(None),
                Some(value) => value.as_u64().map(Some),
            }
        };
        let token = text("token").filter(|token| is_valid_record_id(token))?;
        let home: Id = text("home")?.parse().ok()?;
        let state = item.get("state");
        if let Some(state) = state {
            if state.get("device").and_then(Value::as_str)? != home.to_string() {
                return None;
            }
        }
        Some(Session {
            token: token.to_string(),
            project: text("project")?.to_string(),
            title: optional_text("title")?.map(|title| title.chars().take(TITLE_MOST).collect()),
            harness: optional_text("harness")?,
            harness_account: optional_text("harness_account")?,
            conversation: text("conversation").map(str::to_string),
            started: optional_number("started")?,
            last_turn: optional_number("last_turn")?,
            home,
            running: state
                .and_then(|state| state.get("state"))
                .and_then(Value::as_str)
                == Some("running"),
            state_at: state
                .and_then(|state| state.get("at"))
                .and_then(Value::as_u64),
            work: optional_text("work")?,
            starter: optional_text("starter")?,
        })
    }

    /// When it was last used: its last turn, or its start before the first.
    pub fn used(&self) -> u64 {
        self.last_turn.or(self.started).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn whole() -> Map<String, Value> {
        let home = Id::from([7; 16]).to_string();
        fields(json!({
            "token": "tok-1", "project": "p", "home": home, "title": "Fix it",
            "harness": "claude", "harness_account": "Work", "conversation": "c-1",
            "started": 5, "last_turn": 9, "work": "w", "starter": "tok-0",
            "state": {"state": "running", "device": home, "at": 8},
        }))
    }

    #[test]
    fn a_record_reads_as_its_session() {
        let one = Session::read(&whole()).unwrap();
        assert_eq!(
            one,
            Session {
                token: "tok-1".into(),
                project: "p".into(),
                title: Some("Fix it".into()),
                harness: Some("claude".into()),
                harness_account: Some("Work".into()),
                conversation: Some("c-1".into()),
                started: Some(5),
                last_turn: Some(9),
                home: Id::from([7; 16]),
                running: true,
                state_at: Some(8),
                work: Some("w".into()),
                starter: Some("tok-0".into()),
            }
        );
        assert_eq!(one.used(), 9);
    }

    #[test]
    fn what_is_not_a_session_does_not_read() {
        let other = Id::from([8; 16]).to_string();
        for (field, value) in [
            ("token", json!("not a token")),
            ("project", json!(3)),
            ("home", json!("nowhere")),
            ("state", json!({"state": "running", "device": other})),
            ("state", json!("running")),
            ("title", json!(["Fix it"])),
            ("last_turn", json!("yesterday")),
        ] {
            let mut item = whole();
            item.insert(field.into(), value);
            assert_eq!(Session::read(&item), None, "{field}");
        }
        for field in ["token", "project", "home"] {
            let mut item = whole();
            item.remove(field);
            assert_eq!(Session::read(&item), None, "{field}");
        }
    }

    #[test]
    fn a_conversation_of_another_shape_reads_as_none_and_a_title_is_cut() {
        let mut item = whole();
        item.insert("conversation".into(), json!({"id": 1}));
        item.insert("title".into(), json!("é".repeat(TITLE_MOST + 5)));
        let one = Session::read(&item).unwrap();
        assert_eq!(one.conversation, None);
        assert_eq!(one.title.unwrap().chars().count(), TITLE_MOST);
    }
}
