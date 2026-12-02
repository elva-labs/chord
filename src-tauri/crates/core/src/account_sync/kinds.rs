//! The kinds of record this build syncs, which part of the machine's sync
//! switches each falls under, and the settings fields each single record
//! holds.
//!
//! A single record's field is the settings field of the same name, with
//! the value the settings file holds for it. Every other field of the
//! settings stays on the machine: the last choices of model and mode, the
//! harness accounts, everything kept for a project by its folder, and
//! what is synced as records of other kinds.

use serde_json::{Map, Value};

use crate::account_crypto::wire::SINGLETON_ID;
use crate::settings::{self, Settings};

/// A part of what a machine syncs, which one switch turns on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// `look`, `theme`, `style` and assets.
    Look,
    /// `prefs`, `key-chords`, `plugins`, `hooks`, `project-hooks`, `agent`,
    /// `team` and `workflow`.
    AgentsAndPreferences,
}

/// A kind of record with one record per account, whose id is `main`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Single {
    pub kind: &'static str,
    pub part: Part,
    /// The settings fields it holds, by their names in the settings file.
    pub fields: &'static [&'static str],
}

/// The schema number this build writes each kind it knows at. A record of
/// a higher one is left alone.
pub const SCHEMA: u32 = 1;

pub const LOOK: Single = Single {
    kind: "look",
    part: Part::Look,
    fields: &[
        "appearance",
        "look",
        "palette",
        "terminalFont",
        "interfaceFont",
        "backgrounds",
        "cards",
        "userStyles",
    ],
};

pub const KEY_CHORDS: Single = Single {
    kind: "key-chords",
    part: Part::AgentsAndPreferences,
    fields: &["keys"],
};

pub const PREFS: Single = Single {
    kind: "prefs",
    part: Part::AgentsAndPreferences,
    fields: &[
        "notifications",
        "chime",
        "pastSessions",
        "inactiveAfter",
        "ownCompactAt",
        "startedCompactAt",
        "integrated",
        "notesOn",
        "agentsOn",
        "wordWrap",
        "autoResume",
        "askEveryStart",
        "compact",
    ],
};

pub const SINGLES: [Single; 3] = [LOOK, KEY_CHORDS, PREFS];

/// The single kind called `kind`, when this build knows it.
pub fn single(kind: &str) -> Option<&'static Single> {
    SINGLES.iter().find(|single| single.kind == kind)
}

/// The id every single record has.
pub const MAIN: &str = SINGLETON_ID;

/// Every field of the settings, by its name in the file.
pub fn values(settings: &Settings) -> Map<String, Value> {
    match serde_json::to_value(settings) {
        Ok(Value::Object(fields)) => fields,
        _ => Map::new(),
    }
}

/// The value a field takes when an entry removes it: its default.
pub fn removed_value(field: &str) -> Value {
    values(&Settings::default())
        .remove(field)
        .unwrap_or(Value::Null)
}

/// Whether `value` is one this build takes for `field` over `settings`,
/// laid over them alone.
pub fn accepts(settings: &Settings, field: &str, value: &Value) -> bool {
    let mut change = Map::new();
    change.insert(field.to_string(), value.clone());
    settings::apply(settings, &Value::Object(change)).is_ok()
}
