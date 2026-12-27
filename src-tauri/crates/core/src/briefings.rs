//! A run owns its briefing. The copy on disk follows its conversation across
//! stops, including the message that took it so a stale window cannot rearm it.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Briefing {
    pub from: String,
    pub context: Option<u64>,
    pub briefing: String,
    #[serde(default)]
    pub spoken: bool,
    #[serde(default)]
    pub lost: bool,
    #[serde(default)]
    pub alone: bool,
    pub message: Option<String>,
}

impl Briefing {
    pub(crate) fn reset(&mut self) {
        self.message = None;
        self.spoken = false;
    }

    /// A harness can assign its own ids. Match the complete briefing in
    /// this conversation, after the optional delivery and move notices.
    pub(crate) fn carrier(&self, history: &crate::integrated::History) -> Option<String> {
        history.items.iter().find_map(|item| {
            let crate::integrated::Event::Message {
                message,
                text: Some(text),
                ..
            } = &item.event
            else {
                return None;
            };
            let (_, words) = split_move(crate::late::without_note(text));
            words
                .strip_prefix(&self.briefing)
                .filter(|tail| tail.is_empty() || tail.starts_with("\n\n"))
                .map(|_| message.clone())
        })
    }

    pub(crate) fn join(&self, words: &str) -> String {
        // A move is announced before the briefing, and both are folded.
        let (before, words) = split_move(words);
        format!("{before}{}\n\n{words}", self.briefing)
    }
}

fn split_move(words: &str) -> (&str, &str) {
    if words.starts_with("From Chord, not the user: this session continued on ") {
        if let Some(at) = words.find("\n\n") {
            return words.split_at(at + 2);
        }
    }
    ("", words)
}

static WRITING: Mutex<()> = Mutex::new(());

// Keep unknown fields and tolerate an entry written in a newer shape.
fn read(home: &Path) -> Vec<Value> {
    let mut entries: Vec<Value> = std::fs::read(home.join("briefings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let oldest = crate::integrated::now_millis().saturating_sub(30 * 86_400_000);
    entries.retain(|entry| entry["at"].as_u64().is_none_or(|at| at >= oldest));
    entries
}

pub(crate) fn load(home: &Path, token: &str, id: &str) -> Option<Briefing> {
    let entry = read(home)
        .into_iter()
        .find(|e| e["token"] == token && e["id"] == id)?;
    serde_json::from_value(entry).ok()
}

pub(crate) fn keep(home: &Path, token: &str, id: &str, state: &Briefing) {
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let mut entries = read(home);
    let mut entry = entries
        .iter()
        .position(|e| e["token"] == token && e["id"] == id)
        .map(|at| entries.remove(at))
        .unwrap_or_default();
    entry["token"] = token.into();
    entry["id"] = id.into();
    entry["at"] = crate::integrated::now_millis().into();
    for (key, value) in serde_json::json!(state)
        .as_object()
        .expect("briefing object")
    {
        entry[key] = value.clone();
    }
    entries.insert(0, entry);
    entries.truncate(100);
    let text = serde_json::to_string(&entries).expect("serializable briefings");
    if let Err(error) = crate::kept_asks::write_own(&home.join("briefings.json"), &text) {
        eprintln!("chord: {error}");
    }
}
