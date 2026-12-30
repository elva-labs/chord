//! The user's preferences for the workbench, kept in one file per machine.
//!
//! The appearance, the look, the palette, the two fonts, the chords the app
//! claims, the answer on agent hooks, the workflows, the user's own agents,
//! the teams and the user's own themes are the user's, not a window's, so
//! they live here under the app's home and every window on the machine
//! reads the same ones. A change is written whole and moved into place, and
//! announced as an event carrying the settings as they now are. The file is
//! watched as well, so an edit made by hand, or by anything else that
//! writes it, reaches the windows the same way.
//!
//! The file is read leniently: a value that is not one the app knows is
//! left out, and the default stands for it. A change is checked strictly:
//! one bad value refuses the whole change, and says which.
//!
//! A file a newer version wrote keeps what this one does not know through
//! every save. An entry, a value or a whole field that is not used is set
//! aside and written back; see [`UnreadEntry`]. A key inside a table or an
//! entry that is used stays in the file alone; see [`NEWER`].
//!
//! The user's own stylesheet sits beside the file, and is watched with it;
//! what it may hold is in [`crate::styles`], and whether it is laid over
//! the app's is a setting like the rest.
//!
//! A theme of the user's own is a palette by another name: colours for the
//! light appearance and the dark, and a few measures of the chrome's shape,
//! each a token the stylesheets are written in. Only those tokens are taken,
//! colours only as hex and measures only as pixels, so what a theme can do
//! to the window is recolour and reshape it and nothing else.
//!
//! Each palette and each theme may keep a background of the user's own,
//! by its name: one to three dots, each a hue and how much colour, a
//! harmony, a strength and grain. Only numbers within their ranges are
//! taken; how light it paints is the window's, for each appearance.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::watch::Backend;
use notify::RecursiveMode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::account::Dirs;
use crate::adapter::Description;
use crate::events::{self, Sink};
use crate::newer_keys::{self, Place, EACH};
use crate::styles::{self, Styles, USER_STYLES_CHANGED};
use crate::workflow::{self, Workflows};

pub const SETTINGS_CHANGED: &str = "settings_changed";
/// The settings file was there and is gone. A window hands over the
/// settings it holds, so the next change is laid over them and not over the
/// defaults.
pub const SETTINGS_MISSING: &str = "settings_missing";

pub const APPEARANCES: &[&str] = &["system", "light", "dark"];
pub const LOOKS: &[&str] = &["modern", "terminal"];
pub const PALETTES: &[&str] = &["teal", "indigo", "amber", "rose", "mono"];
pub const TERMINAL_FONTS: &[&str] = &["system", "plex", "jetbrains"];
pub const INTERFACE_FONTS: &[&str] = &["system", "plex", "inter"];
/// How long a past session stays listed under its project before it goes
/// behind the fold with the rest of the history.
pub const PAST_SESSIONS: &[&str] = &["forever", "month", "week", "day"];
/// How long a project goes unused before the sessions pane folds it under
/// Inactive. Never keeps every project in the list.
pub const INACTIVE_AFTER: &[&str] = &["day", "week", "month", "never"];

/// How many chords the table may hold, and how long a key or an action's
/// name may be: far past what the app has, and short of what a file can
/// make the window chew on.
const MOST_CHORDS: usize = 64;
const LONGEST_NAME: usize = 64;

/// The colour tokens a theme may set, for each appearance.
pub const COLOUR_TOKENS: &[&str] = &[
    "bg",
    "surface",
    "surface-2",
    "ink",
    "ink-2",
    "ink-3",
    "rule",
    "rule-strong",
    "accent",
    "accent-soft",
    "add",
    "del",
    "ansi-black",
    "ansi-red",
    "ansi-green",
    "ansi-yellow",
    "ansi-blue",
    "ansi-magenta",
    "ansi-cyan",
    "ansi-white",
    "ansi-bright-black",
    "ansi-bright-red",
    "ansi-bright-green",
    "ansi-bright-yellow",
    "ansi-bright-blue",
    "ansi-bright-magenta",
    "ansi-bright-cyan",
    "ansi-bright-white",
];

/// The measures of the chrome's shape a theme may set, the same in either
/// appearance, with the most each may be, in pixels.
pub const SHAPE_TOKENS: &[(&str, u32)] = &[
    ("radius", 16),
    ("radius-sm", 12),
    ("radius-tag", 12),
    ("pane-pad", 24),
];

/// How many themes the file may hold, and how long a theme's label may be.
const MOST_THEMES: usize = 32;
const LONGEST_LABEL: usize = 40;

/// How a background's dots stand to one another: each harmony with the
/// number of dots it holds, and free, which holds any number.
pub const HARMONIES: &[(&str, Option<usize>)] = &[
    ("single", Some(1)),
    ("complementary", Some(2)),
    ("analogous", Some(3)),
    ("triad", Some(3)),
    ("free", None),
];
/// How many dots a background has at most, and the least strength it
/// shows at.
const MOST_DOTS: usize = 3;
const LEAST_STRENGTH: f64 = 0.1;
/// What a background left without a strength or grain starts with.
const FIRST_STRENGTH: f64 = 0.6;
const FIRST_GRAIN: f64 = 0.25;
/// How many backgrounds the file may hold: one for each palette and each
/// theme, with room to spare.
const MOST_BACKGROUNDS: usize = 64;
/// The most of a background's strength the cards let through.
const MOST_CARDS: f64 = 0.25;

pub fn settings_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("settings.json")
}

/// The names of the workflows offered once to a settings file that held
/// a list of workflows before they shipped. A file of its own beside the
/// settings, which a version before this one never reads.
fn offered_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("offered-workflows.json")
}

/// The note of the settings file a new install wrote by itself, as the hash
/// of its text. It goes with the first change made through Chord.
fn untouched_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join("settings-untouched")
}

/// The workflows that shipped after a settings file could hold workflows:
/// a list written before them lacks them unless the user added one of the
/// name. Build and review shipped with workflows, so a list without it is
/// one the user took it out of, and it is not offered again.
const OFFERED_LATER: [&str; 1] = [workflow::DIRECT_NAME];

/// A chord the app claims: the platform modifier is implied, and Shift and
/// Alt may join it. The key is spelled as a browser's key event spells it.
///
/// A sequence is a chord with a second step to follow it. Its first step
/// may be held with Ctrl in place of Cmd on macOS, and its second is a key
/// alone or held with the first step's modifier. The file holds a one-step
/// chord as its key, Shift and Alt, and a sequence as its `first` step and
/// its `then` with no key of its own, so a version that reads one step only
/// sets a sequence aside whole rather than reading its first step alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredChord", into = "StoredChord")]
pub struct Chord {
    pub key: String,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub then: Option<Step>,
}

/// A sequence's second step: a key, with Shift and Alt when they join it,
/// and the first step's modifier when `modifier` says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub key: String,
    pub shift: bool,
    pub alt: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub modifier: bool,
}

/// A sequence's first step as the file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct First {
    key: String,
    shift: bool,
    alt: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    ctrl: bool,
}

/// A chord as the file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredChord {
    Sequence { first: First, then: Step },
    One { key: String, shift: bool, alt: bool },
}

impl From<StoredChord> for Chord {
    fn from(stored: StoredChord) -> Self {
        match stored {
            StoredChord::Sequence { first, then } => Chord {
                key: first.key,
                shift: first.shift,
                alt: first.alt,
                ctrl: first.ctrl,
                then: Some(then),
            },
            StoredChord::One { key, shift, alt } => Chord {
                key,
                shift,
                alt,
                ctrl: false,
                then: None,
            },
        }
    }
}

impl From<Chord> for StoredChord {
    fn from(chord: Chord) -> Self {
        match chord.then {
            Some(then) => StoredChord::Sequence {
                first: First {
                    key: chord.key,
                    shift: chord.shift,
                    alt: chord.alt,
                    ctrl: chord.ctrl,
                },
                then,
            },
            None => StoredChord::One {
                key: chord.key,
                shift: chord.shift,
                alt: chord.alt,
            },
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// A theme of the user's own: what it is called, its colours for each
/// appearance and its shape, each by token.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Theme {
    pub label: String,
    #[serde(default)]
    pub light: BTreeMap<String, String>,
    #[serde(default)]
    pub dark: BTreeMap<String, String>,
    #[serde(default)]
    pub shape: BTreeMap<String, String>,
}

/// Whether the agents' hooks go into every project, and the projects that
/// say otherwise, by path.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Hooks {
    pub everywhere: bool,
    pub overrides: BTreeMap<String, bool>,
}

/// What the file holds and the app does not use, with the rule it breaks: an
/// entry of the keys, the hooks, the accounts or the themes, one of the
/// user's agents, a choice of account that names one, a value of a
/// setting, or a field that is not a setting. It is written back where it
/// stood by every save, until a change names the entry again, sets the
/// choice to something else, sets the setting, or replaces the field it
/// belongs to.
///
/// An entry about the permission reviewers may hold a key written in the
/// wrong place. Serialized, as the windows and other machines are sent it,
/// it is null.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UnreadEntry {
    /// The field of the file it is in, as the file spells it.
    pub field: String,
    /// The part of the field it sits in: empty for the field's own entries.
    #[serde(default)]
    pub section: String,
    /// The entry's name: an action, a project path, an account. Empty when
    /// the whole field is not the shape it should be.
    pub name: String,
    pub reason: String,
    /// The entry as the file holds it.
    pub entry: Value,
    /// Where it stands in the field's list, for an entry of a list: an
    /// agent, whose name is its title.
    #[serde(default)]
    pub at: Option<usize>,
}

impl UnreadEntry {
    fn is_withheld(&self) -> bool {
        matches!(
            self.field.as_str(),
            "reviewer" | "reviewerServices" | "reviewerHosted"
        )
    }
}

impl Serialize for UnreadEntry {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Told<'a> {
            field: &'a str,
            section: &'a str,
            name: &'a str,
            reason: &'a str,
            entry: &'a Value,
            #[serde(skip_serializing_if = "Option::is_none")]
            at: Option<usize>,
        }
        Told {
            field: &self.field,
            section: &self.section,
            name: &self.name,
            reason: &self.reason,
            entry: if self.is_withheld() {
                &Value::Null
            } else {
                &self.entry
            },
            at: self.at,
        }
        .serialize(serializer)
    }
}

/// What the user last chose for one harness's sessions, each left out where
/// nothing was chosen.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Chosen {
    #[serde(
        default,
        rename = "conversationPolicy",
        skip_serializing_if = "Option::is_none"
    )]
    conversation_policy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Who answers approvals in the mode, where it is not the user: Codex's
    /// Auto review is kept as Auto with Codex's reviewer here, so a version
    /// that reads only the mode begins in Auto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    /// The agent's own settings, such as Codex's speed, by key.
    #[serde(
        default,
        rename = "agentSettings",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub agent_settings: BTreeMap<String, String>,
}

impl Chosen {
    pub(crate) fn policy(&self) -> Option<crate::conversation_policy::Policy> {
        serde_json::from_value(Value::String(self.conversation_policy.clone()?)).ok()
    }
}

/// How many agents the choices may name, and how long a name or a value
/// may be.
const MOST_CHOSEN: usize = 16;
const LONGEST_CHOSEN: usize = 100;

/// Whether a new session of the agent begins in a mode the user last
/// chose, as the file holds it: a mode its harness keeps, under its own
/// id. A mode or an agent not described is not known well enough to begin
/// in.
fn carried_over(harnesses: &[Description], agent: &str, mode: &str) -> bool {
    harnesses
        .iter()
        .find(|harness| harness.id == agent)
        .is_some_and(|harness| harness.keeps(mode))
}

/// The choices a value holds, or why it will not do: a table by harness of
/// a model, an effort and a mode, each a short line of text.
#[cfg(test)]
fn test_last_chosen(value: &Value) -> Result<BTreeMap<String, Chosen>, String> {
    last_chosen(&crate::adapter::Registry::default(), value)
}

fn last_chosen(
    registry: &crate::adapter::Registry,
    value: &Value,
) -> Result<BTreeMap<String, Chosen>, String> {
    last_chosen_among(&registry.harnesses(), value)
}

const CHOSEN_SHAPE: &str =
    "lastChosen is a table by harness of the model, the effort and the mode last chosen";

// A native picker may send a full table while the core keeps policies
// for other harnesses. Those entries have no native choices to count.
fn policy_only(entry: &Value) -> bool {
    entry
        .as_object()
        .is_some_and(|fields| fields.len() == 1 && fields.contains_key("conversationPolicy"))
}

/// The choices a value holds for the harnesses described.
fn last_chosen_among(
    harnesses: &[Description],
    value: &Value,
) -> Result<BTreeMap<String, Chosen>, String> {
    let table = value.as_object().ok_or(CHOSEN_SHAPE)?;
    if table.values().filter(|entry| !policy_only(entry)).count() > MOST_CHOSEN {
        return Err(format!("lastChosen names {MOST_CHOSEN} harnesses at most"));
    }
    table
        .iter()
        .map(|(agent, entry)| Ok((agent.clone(), chosen(harnesses, agent, entry)?)))
        .collect()
}

/// The choices that read, each harness's on their own; the rest are unread.
fn last_chosen_lenient(
    registry: &crate::adapter::Registry,
    value: &Value,
    unread: &mut Vec<UnreadEntry>,
) -> BTreeMap<String, Chosen> {
    let mut kept = BTreeMap::new();
    let Some(table) = value.as_object() else {
        unused(unread, "lastChosen", "", "", CHOSEN_SHAPE.into(), value);
        return kept;
    };
    let harnesses = registry.harnesses();
    let mut native = 0;
    for (agent, entry) in table {
        let read = if native >= MOST_CHOSEN && !policy_only(entry) {
            Err(format!("lastChosen names {MOST_CHOSEN} harnesses at most"))
        } else {
            chosen(&harnesses, agent, entry)
        };
        match read {
            Ok(chosen) => {
                if !policy_only(entry) {
                    native += 1;
                }
                kept.insert(agent.clone(), chosen);
            }
            Err(reason) => unused(unread, "lastChosen", "", agent, reason, entry),
        }
    }
    kept
}

/// What one harness's entry of the choices holds, or why it will not do.
fn chosen(harnesses: &[Description], agent: &str, entry: &Value) -> Result<Chosen, String> {
    let line = |text: &Value| -> Result<Option<String>, String> {
        match text {
            Value::Null => Ok(None),
            Value::String(text)
                if !text.is_empty()
                    && text.chars().count() <= LONGEST_CHOSEN
                    && !text.chars().any(char::is_control) =>
            {
                Ok(Some(text.clone()))
            }
            _ => Err(CHOSEN_SHAPE.into()),
        }
    };
    if agent.is_empty() || agent.chars().count() > LONGEST_CHOSEN {
        return Err(CHOSEN_SHAPE.into());
    }
    let entry = entry.as_object().ok_or(CHOSEN_SHAPE)?;
    let none = Value::Null;
    let field = |name: &str| line(entry.get(name).unwrap_or(&none));
    let mode = field("mode")?;
    if let Some(mode) = &mode {
        if !carried_over(harnesses, agent, mode) {
            return Err(format!(
                "{mode:?} is not a mode a new {agent} session begins in"
            ));
        }
    }
    let agent_settings = match entry.get("agentSettings") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(table)) => {
            let values = table
                .iter()
                .map(|(key, value)| Some((key.clone(), value.as_str()?.to_string())))
                .collect::<Option<BTreeMap<_, _>>>()
                .ok_or(CHOSEN_SHAPE)?;
            crate::integrated::agent_values_ok(&values)?;
            values
        }
        Some(_) => return Err(CHOSEN_SHAPE.into()),
    };
    Ok(Chosen {
        conversation_policy: field("conversationPolicy")?.filter(|id| id != "plan"),
        model: field("model")?,
        effort: field("effort")?,
        mode,
        reviewer: field("reviewer")?,
        agent_settings,
    })
}

/// A login kept apart from the others: for each harness, a directory of its
/// own, by harness id. A harness with none runs on its own directory under
/// the home.
///
/// In the file, an account's `directories` table alone holds its
/// directories. An account without one is read from the keys the earlier
/// versions read, which is what those versions leave when they save the
/// file. Written, each account also holds those keys beside the table, as
/// copies of its entries, so the earlier versions read the same account.
/// Entries for a harness this version does not know are kept as they are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Account {
    pub directories: Dirs,
    pub extra: BTreeMap<String, Value>,
}

impl Serialize for Account {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let directories: BTreeMap<_, _> = self
            .directories
            .0
            .iter()
            .filter(|(_, dir)| !dir.trim().is_empty())
            .collect();
        let own: Vec<_> = self
            .directories
            .0
            .iter()
            .filter(|(_, dir)| dir.trim().is_empty())
            .map(|(harness, _)| harness)
            .collect();
        let mut value = serde_json::to_value(&self.extra).map_err(serde::ser::Error::custom)?;
        value["directories"] = serde_json::json!(directories);
        if !own.is_empty() {
            value["own"] = serde_json::json!(own);
        }
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Account {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        stored_account(&value, true).map_err(serde::de::Error::custom)
    }
}

/// The keys of an account in the settings file that the versions before
/// its `directories` table read, by harness id, and the only ones they
/// read: Claude Code's and Codex's. No later harness has one.
const EARLIER_KEYS: [(&str, &str); 2] = [
    (
        crate::claude_harness::ID,
        crate::claude_harness::EARLIER_KEY,
    ),
    (crate::codex_harness::ID, crate::codex_harness::EARLIER_KEY),
];

/// An account as the file or the window gives it, by the rule [`Account`]
/// describes. Read `strict`, a value that is not an object, a `directories`
/// that is not a table or a directory that is not text does not read;
/// otherwise the account reads with no directories, or the entry is passed
/// over.
fn stored_account(value: &Value, strict: bool) -> Result<Account, String> {
    let mut directories = BTreeMap::new();
    let Some(fields) = value.as_object() else {
        return match strict {
            true => Err("an account is a table of directories".into()),
            false => Ok(Account::default()),
        };
    };
    let mut take = |harness: &str, dir: &Value| match dir {
        Value::String(dir) => {
            if dir.trim().is_empty() {
                return Err("a directory is a nonempty path; Default choices belong in own".into());
            }
            directories.insert(harness.to_string(), dir.clone());
            Ok(())
        }
        Value::Null => Ok(()),
        _ if strict => Err(format!("the directory for {harness} is a path")),
        _ => Ok(()),
    };
    match fields.get("directories") {
        Some(Value::Object(given)) => {
            for (harness, dir) in given {
                take(harness, dir)?;
            }
        }
        Some(_) if strict => return Err("directories is a table by harness".into()),
        Some(_) => return Ok(Account::default()),
        None => {
            for (harness, key) in EARLIER_KEYS {
                if let Some(dir) = fields.get(key) {
                    take(harness, dir)?;
                }
            }
        }
    }
    if let Some(own) = fields.get("own") {
        let own = own.as_array().ok_or("own is a list of harness ids")?;
        for harness in own {
            let harness = harness.as_str().ok_or("own is a list of harness ids")?;
            if directories.contains_key(harness) {
                return Err(format!("{harness} has both a directory and an own login"));
            }
            directories.insert(harness.to_string(), String::new());
        }
    }
    Ok(Account {
        directories: Dirs(directories),
        extra: fields
            .iter()
            .filter(|(key, _)| {
                !["directories", "own"].contains(&key.as_str())
                    && !EARLIER_KEYS
                        .iter()
                        .any(|(_, mirror)| key.as_str() == *mirror)
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    })
}

/// The directories of an account as the settings file holds it, each that
/// reads taken by the rule [`Account`] describes. For a reader of the file
/// that reads it before the settings do.
pub(crate) fn account_dirs(value: &Value) -> Dirs {
    stored_account(value, false)
        .map(|account| account.directories)
        .unwrap_or_default()
}

/// The words for what an account holds, from the harnesses described that
/// an account names a directory for: a directory for the first, and one for
/// each other.
fn account_shape(registry: &crate::adapter::Registry, name: &str) -> String {
    let described = registry.harnesses();
    let products: Vec<&str> = described
        .iter()
        .filter(|harness| harness.takes_account_dir())
        .map(|harness| harness.product.as_ref())
        .collect();
    let mut words = String::new();
    for (n, product) in products.iter().enumerate() {
        let joint = match n {
            0 => "a directory for ",
            n if n + 1 == products.len() => " and one for ",
            _ => ", one for ",
        };
        words.push_str(joint);
        words.push_str(product);
    }
    format!("{name} is {words}")
}

/// Writes beside each account's directories by harness id each of the
/// [`EARLIER_KEYS`], holding the account's directory for its harness or
/// none, as the earlier versions read it.
fn with_earlier_keys(fields: &mut Map<String, Value>, settings: &Settings) {
    let Some(list) = fields
        .get_mut("accounts")
        .and_then(|accounts| accounts.get_mut("list"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    for (name, written) in list.iter_mut() {
        let (Some(account), Some(written)) =
            (settings.accounts.list.get(name), written.as_object_mut())
        else {
            continue;
        };
        if !account.directories.0.values().any(|dir| dir.is_empty()) {
            written.remove("own");
        }
        for (harness, key) in EARLIER_KEYS {
            let dir = account.directories.0.get(harness);
            match dir {
                Some(dir) if dir.trim().is_empty() => {
                    written.remove(key);
                }
                Some(dir) => {
                    written.insert(key.into(), dir.as_str().into());
                }
                None => {
                    written.insert(key.into(), Value::Null);
                }
            }
        }
    }
}

/// The user's own accounts by name, the one every project uses, and the
/// projects that say otherwise, by path. No name is the harnesses' own
/// directories, which every setup has without naming them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Accounts {
    #[serde(default)]
    pub list: BTreeMap<String, Account>,
    #[serde(default)]
    pub everywhere: Option<String>,
    #[serde(default)]
    pub overrides: BTreeMap<String, Option<String>>,
}

/// How many accounts the file may hold, and how long a name may be.
const MOST_ACCOUNTS: usize = 16;
const LONGEST_ACCOUNT: usize = 40;

/// A machine-local answer. Both nullable fields must be explicit, since
/// omitting either would grant starts under a different login.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartAnswer {
    from: String,
    to: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    account: Option<String>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    bare: Option<String>,
}

impl StartAnswer {
    // A general answer covers every harness with a separate login.
    // Adding, replacing or removing one changes what the answer covers.
    fn unchanged(&self, before: &Accounts, after: &Accounts) -> bool {
        if !self.valid(after) {
            return false;
        }
        let Some(id) = &self.account else { return true };
        if self.bare.is_some() {
            return true;
        }
        fn logins<'a>(
            accounts: &'a Accounts,
            id: &str,
        ) -> Option<impl Iterator<Item = (&'a String, &'a String)>> {
            let account = accounts
                .list
                .values()
                .find(|a| a.extra.get("startId").and_then(Value::as_str) == Some(id))?;
            Some(
                account
                    .directories
                    .0
                    .iter()
                    .filter(|(_, dir)| !dir.trim().is_empty()),
            )
        }
        match (logins(before, id), logins(after, id)) {
            (Some(old), Some(new)) => old.eq(new),
            _ => false,
        }
    }

    fn valid(&self, accounts: &Accounts) -> bool {
        if [&self.from, &self.to]
            .iter()
            .any(|path| path.trim().is_empty() || path.contains('\0'))
        {
            return false;
        }
        let Some(id) = &self.account else {
            return self.bare.is_none();
        };
        if !uuid::Uuid::try_parse(id).is_ok_and(|uuid| uuid.to_string() == *id) {
            return false;
        }
        let mut matches = accounts
            .list
            .values()
            .filter(|a| a.extra.get("startId").and_then(Value::as_str) == Some(id));
        let Some(account) = matches.next() else {
            return false;
        };
        matches.next().is_none()
            && self.bare.as_ref().is_none_or(|agent| {
                !agent.trim().is_empty() && account.directories.of(agent).is_none()
            })
    }
}

/// Apply just the user's edit under the settings lock. A stale window
/// cannot restore an answer removed by another window.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum StartEdit {
    Allow {
        answer: StartAnswer,
        name: Option<String>,
    },
    Remove(StartAnswer),
    Revoke {
        from: String,
        to: String,
    },
    Forget(String),
}

impl StartEdit {
    fn apply(self, settings: &mut Settings) -> Result<(), String> {
        let answers = &mut settings.start_answers;
        match self {
            Self::Allow { answer, name } => {
                if settings.ask_every_start {
                    return Err("Every start needs an answer".into());
                }
                match (&answer.account, name) {
                    (Some(id), Some(name)) => {
                        let account = settings
                            .accounts
                            .list
                            .get_mut(&name)
                            .ok_or("The account was removed")?;
                        // Accounts without an id get one with their first answer.
                        if account
                            .extra
                            .entry("startId".to_owned())
                            .or_insert_with(|| Value::String(id.clone()))
                            != id
                        {
                            return Err("The account changed".into());
                        }
                    }
                    (None, None) => (),
                    _ => return Err("The start names a different account".into()),
                }
                if !answer.valid(&settings.accounts) {
                    return Err("Invalid start answer".into());
                }
                if !answers.contains(&answer) {
                    answers.push(answer);
                }
            }
            Self::Remove(answer) => answers.retain(|a| a != &answer),
            Self::Revoke { from, to } => answers.retain(|a| a.from != from || a.to != to),
            Self::Forget(path) => answers.retain(|a| a.from != path && a.to != path),
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub appearance: String,
    pub look: String,
    pub palette: String,
    pub terminal_font: String,
    pub interface_font: String,
    /// The whole chord table, by action. Empty is the default preset: the
    /// window fills in whatever an action has no chord for.
    pub keys: BTreeMap<String, Chord>,
    pub hooks: Hooks,
    /// The harnesses' logins kept apart, and which project runs under which.
    pub accounts: Accounts,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reviewer_automatic: bool,
    /// Ordered grants. Entries a later version understands survive edits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewer_hosted: Vec<Value>,
    /// The machine's explicit reviewer, independent of synced harnesses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<crate::reviewer::Pin>,
    /// The machine's reviewers that are no harness, by id: endpoints and
    /// bridges. Like the reviewer chosen, they stay on the machine.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reviewer_services: BTreeMap<String, crate::reviewer::services::Service>,
    /// The workflows sessions can follow, the one new sessions start with,
    /// and which project chooses another.
    pub workflows: Workflows,
    /// The user's own agents, in the order the user keeps them. A file
    /// from before has none.
    #[serde(default)]
    pub agents: Vec<crate::agents::Agent>,
    /// The teams a lead may be started with, in the order the user keeps
    /// them. None for a file that has no `teams`, which is written without
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teams: Option<Vec<crate::team::Team>>,
    /// How long a past session stays listed under its project.
    pub past_sessions: String,
    /// The harnesses whose sessions run integrated, drawn by the window; the
    /// others run in a terminal. Every one that can does on a new install.
    pub integrated: Vec<String>,
    /// How long a project goes unused before the sessions pane folds it.
    pub inactive_after: String,
    /// The user's own themes, by name. A palette may name one.
    pub themes: BTreeMap<String, Theme>,
    /// The background each palette or theme keeps, by its name, with
    /// every field filled in.
    pub backgrounds: BTreeMap<String, Value>,
    /// How much of its background each palette or theme lets through the
    /// cards, by its name, from none at 0 to the most at 0.25. Kept
    /// beside the backgrounds rather than in one, so a version that knows
    /// no such field still reads the background.
    #[serde(default)]
    pub cards: BTreeMap<String, Value>,
    /// Whether the user's own stylesheet is laid over the app's.
    pub user_styles: bool,
    /// Whether a session that starts waiting for the user while the window
    /// is in the background says so with a system notification.
    pub notifications: bool,
    /// Whether it says so with a chime as well.
    pub chime: bool,
    /// Whether the user is asked before every session another session
    /// starts, one in the starter's own project included. Off, a start in
    /// the starter's own project on its agent and account is not asked.
    #[serde(default)]
    pub ask_every_start: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub start_answers: Vec<StartAnswer>,
    /// Whether a session keeps notes with the note tool and a cold, large
    /// conversation goes on from them. Off, the agent is not told to keep
    /// notes, the note tools are not offered, and a conversation is always
    /// resumed whole. A file from before has none, which reads as on.
    #[serde(default = "on")]
    pub notes_on: bool,
    /// Whether agents, teams and their gates are offered at all. Off, no
    /// session starts as an agent or leads a team, and a team's run already
    /// going on holds nothing until they are on again. A file from before
    /// has none, which reads as on.
    #[serde(default = "on")]
    pub agents_on: bool,
    /// Give models the tools to keep a list of steps where optional.
    #[serde(default = "on")]
    pub step_tools: bool,
    /// Whether the sessions pane leaves the layout and slides in over the
    /// panes from the window's left edge. A file from before has none,
    /// which reads as off.
    #[serde(default)]
    pub compact: bool,
    /// Whether a new conversation goes on by itself once the usage limit
    /// that cut it short resets: the user's last choice on a conversation,
    /// which the next new one starts with. A file from before has none,
    /// which reads as off.
    #[serde(default)]
    pub auto_resume: bool,
    /// Whether the editor wraps a long line at its edge rather than letting
    /// it run on past it. A file from before has none, which reads as off.
    #[serde(default)]
    pub word_wrap: bool,
    /// Where the user's own Claude Code sessions compact, or None where the
    /// user never chose, which is the harness's own choice. A file from
    /// before has none, which reads as None.
    #[serde(default)]
    pub own_compact_at: Option<CompactAt>,
    /// Where a Claude Code session another session starts compacts, or None
    /// where the user never chose, which the window takes as
    /// 300,000 tokens. A file from before has none, which reads as None.
    #[serde(default)]
    pub started_compact_at: Option<CompactAt>,
    /// The model, the effort and the permission mode the user last chose
    /// for each harness's sessions, by the harness's id, which a new session
    /// on that harness starts on. A file from before has none.
    #[serde(default)]
    pub last_chosen: BTreeMap<String, Chosen>,
    /// Whether one-time hints may show, or None where the user never chose,
    /// which is on. Kept as None so that a default never answers for a
    /// choice made on another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hints: Option<bool>,
    /// The one-time hints that were shown, or whose feature was used, on any
    /// machine of the user's. It only grows: a change adds to it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hints_shown: BTreeSet<String>,
    /// What the file holds that is not used. Not a setting: it is read from the file and written back to it.
    #[serde(default)]
    pub unread_entries: Vec<UnreadEntry>,
}

/// Whether `id` can name a one-time hint: one this version knows or one a
/// newer version added.
pub fn is_hint_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn on() -> bool {
    true
}

/// The fewest tokens a session may compact at: Claude Code takes no fewer.
pub const FEWEST_COMPACT_AT: u64 = 100_000;
/// The most tokens a session may compact at: the largest context a model
/// holds.
pub const MOST_COMPACT_AT: u64 = 1_000_000;

/// Where a kind of Claude Code session compacts, as the user chose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactAt {
    /// At this many tokens of context, from [`FEWEST_COMPACT_AT`] to
    /// [`MOST_COMPACT_AT`].
    Tokens(u64),
    /// Where the harness's own limit says, written as [`NO_COMPACT_AT`].
    Harness,
}

/// How the file writes the choice of the harness's own limit.
pub const NO_COMPACT_AT: &str = "none";

impl Serialize for CompactAt {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            CompactAt::Tokens(tokens) => serializer.serialize_u64(*tokens),
            CompactAt::Harness => serializer.serialize_str(NO_COMPACT_AT),
        }
    }
}

impl<'de> Deserialize<'de> for CompactAt {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        compact_at("the figure to compact at", &value)
            .map_err(serde::de::Error::custom)?
            .ok_or_else(|| serde::de::Error::custom("the figure to compact at is not null"))
    }
}

/// Where to compact from a value: a whole number of tokens from
/// [`FEWEST_COMPACT_AT`] to [`MOST_COMPACT_AT`], [`NO_COMPACT_AT`] for the
/// harness's own limit, or null for no choice made.
fn compact_at(field: &str, value: &Value) -> Result<Option<CompactAt>, String> {
    if value.is_null() {
        return Ok(None);
    }
    if value.as_str() == Some(NO_COMPACT_AT) {
        return Ok(Some(CompactAt::Harness));
    }
    value
        .as_u64()
        .filter(|tokens| (FEWEST_COMPACT_AT..=MOST_COMPACT_AT).contains(tokens))
        .map(|tokens| Some(CompactAt::Tokens(tokens)))
        .ok_or_else(|| {
            format!(
                "{field} is a whole number of tokens from {FEWEST_COMPACT_AT} to {MOST_COMPACT_AT}, \"{NO_COMPACT_AT}\" for the harness's own limit, or null"
            )
        })
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: "system".into(),
            look: "modern".into(),
            palette: "teal".into(),
            terminal_font: "system".into(),
            interface_font: "system".into(),
            keys: BTreeMap::new(),
            hooks: Hooks {
                everywhere: true,
                overrides: BTreeMap::new(),
            },
            accounts: Accounts::default(),
            reviewer: None,
            reviewer_automatic: false,
            reviewer_hosted: Vec::new(),
            reviewer_services: BTreeMap::new(),
            workflows: Workflows::default(),
            agents: Vec::new(),
            teams: None,
            past_sessions: "forever".into(),
            integrated: Vec::new(),
            inactive_after: "week".into(),
            themes: BTreeMap::new(),
            backgrounds: BTreeMap::new(),
            cards: BTreeMap::new(),
            user_styles: false,
            notifications: true,
            chime: false,
            ask_every_start: false,
            start_answers: Vec::new(),
            notes_on: true,
            agents_on: true,
            step_tools: true,
            compact: false,
            auto_resume: false,
            word_wrap: false,
            own_compact_at: None,
            started_compact_at: None,
            last_chosen: BTreeMap::new(),
            hints: None,
            hints_shown: BTreeSet::new(),
            unread_entries: Vec::new(),
        }
    }
}

impl Settings {
    /// The teams a lead may be started with: the file's own, or for a file
    /// without `teams`, and for no file, the ones its workflows give (see
    /// [`crate::team::from_workflows`]). They are made each time they are
    /// asked for and never written: the file keeps no `teams` until the
    /// user changes them, and its `workflows` stay as written, so the
    /// version before reads it as it did.
    #[cfg(test)]
    pub(crate) fn test_teams_in_use(&self) -> Vec<crate::team::Team> {
        self.teams_in_use(&crate::adapter::Registry::default())
    }

    pub fn teams_in_use(&self, registry: &crate::adapter::Registry) -> Vec<crate::team::Team> {
        match &self.teams {
            Some(teams) => teams.clone(),
            None => crate::team::from_workflows(registry, &self.workflows),
        }
    }

    /// The team in use with the name, in any case.
    #[cfg(test)]
    pub(crate) fn test_team_named(&self, name: &str) -> Option<crate::team::Team> {
        self.team_named(&crate::adapter::Registry::default(), name)
    }

    pub fn team_named(
        &self,
        registry: &crate::adapter::Registry,
        name: &str,
    ) -> Option<crate::team::Team> {
        let name = name.trim();
        self.teams_in_use(registry)
            .into_iter()
            .find(|team| team.name.trim().eq_ignore_ascii_case(name))
    }
}

/// What the settings file holds, as one look at it found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// There is no file.
    Missing,
    /// The file is whole: a JSON object, read leniently.
    Whole(Box<Settings>),
    /// There is a file and it is not a JSON object: empty, cut short, or
    /// not settings at all. The defaults are not what it holds.
    Unreadable,
    /// There is a file and the app may not read it, or the system would
    /// not hand it over; the text says which.
    Denied(String),
}

/// The settings, and what the file held. `stored` is false when there is
/// no file, which means the window has not handed over what it kept before
/// there was a file. `unreadable` is true when there is a file that does
/// not parse; `settings` is then the defaults and says nothing about the
/// file, and a window keeps what it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stored {
    pub stored: bool,
    pub unreadable: bool,
    pub settings: Settings,
}

/// How many times a save looks at a file that does not parse before it
/// refuses, and how long it waits between looks. A writer that empties the
/// file first is usually done within a few milliseconds.
const MOST_LOOKS: usize = 5;
const BETWEEN_LOOKS: Duration = Duration::from_millis(40);

/// How long the watcher waits before it looks again at a file it found
/// missing, and only then tells the windows it is gone. An editor that saves
/// by moving the old file aside writes the new one within moments.
const BEFORE_GONE: Duration = Duration::from_millis(250);

const GONE: &str = "the settings file is gone. The window is putting its settings back, and the change can be made again";
const KEEPS_CHANGING: &str = "the settings file keeps changing. Try again in a moment";

fn one_of(field: &str, value: &Value, allowed: &[&str]) -> Result<String, String> {
    match value.as_str() {
        Some(text) if allowed.contains(&text) => Ok(text.to_string()),
        _ => Err(format!(
            "{field} is one of {}, not {value}",
            allowed.join(", ")
        )),
    }
}

fn chord(action: &str, value: &Value) -> Result<Chord, String> {
    let chord: Chord = serde_json::from_value(value.clone())
        .map_err(|_| format!("the chord for {action} is not a key with shift and alt"))?;
    if chord.key.is_empty() || chord.key.chars().count() > LONGEST_NAME {
        return Err(format!("the chord for {action} has no key"));
    }
    if let Some(then) = &chord.then {
        if then.key.is_empty() || then.key.chars().count() > LONGEST_NAME {
            return Err(format!(
                "the second step of the chord for {action} has no key"
            ));
        }
    }
    Ok(chord)
}

fn keys(value: &Value) -> Result<BTreeMap<String, Chord>, String> {
    let table = value
        .as_object()
        .ok_or("keys is a table of chords by action")?;
    if table.len() > MOST_CHORDS {
        return Err(format!("keys holds {MOST_CHORDS} chords at most"));
    }
    let mut keys = BTreeMap::new();
    for (action, value) in table {
        if action.is_empty() || action.chars().count() > LONGEST_NAME {
            return Err(format!("{action:?} is not an action"));
        }
        keys.insert(action.clone(), chord(action, value)?);
    }
    Ok(keys)
}

/// What one entry of the file is not: kept with the rule it breaks.
fn unused(
    unread: &mut Vec<UnreadEntry>,
    field: &str,
    section: &str,
    name: &str,
    reason: String,
    entry: &Value,
) {
    unread.push(UnreadEntry {
        field: field.into(),
        section: section.into(),
        name: name.into(),
        reason,
        entry: entry.clone(),
        at: None,
    });
}

/// The user's agents that read, each on its own; the rest are unread.
fn agents_lenient(
    registry: &crate::adapter::Registry,
    value: &Value,
    unread: &mut Vec<UnreadEntry>,
) -> Vec<crate::agents::Agent> {
    let Some(list) = value.as_array() else {
        let reason = "agents is a list of agents".into();
        unused(unread, "agents", "", "", reason, value);
        return Vec::new();
    };
    let (agents, aside) = crate::agents::read_lenient(registry, list);
    for entry in aside {
        unread.push(UnreadEntry {
            field: "agents".into(),
            section: String::new(),
            name: entry.title,
            reason: entry.reason,
            entry: entry.entry,
            at: Some(entry.at),
        });
    }
    agents
}

/// The teams that read, each on its own; the rest are unread.
fn teams_lenient(
    registry: &crate::adapter::Registry,
    value: &Value,
    own_agents: &[crate::agents::Agent],
    carry_over_missing: bool,
    unread: &mut Vec<UnreadEntry>,
) -> Vec<crate::team::Team> {
    let Some(list) = value.as_array() else {
        let reason = "teams is a list of teams".into();
        unused(unread, "teams", "", "", reason, value);
        return Vec::new();
    };
    let (teams, aside) =
        crate::team::read_lenient_with(registry, list, own_agents, carry_over_missing);
    for entry in aside {
        unread.push(UnreadEntry {
            field: "teams".into(),
            section: String::new(),
            name: entry.name,
            reason: entry.reason,
            entry: entry.entry,
            at: Some(entry.at),
        });
    }
    teams
}

/// The chords that read, each entry on its own; the rest are unread.
fn keys_lenient(value: &Value, unread: &mut Vec<UnreadEntry>) -> BTreeMap<String, Chord> {
    let mut keys = BTreeMap::new();
    let Some(table) = value.as_object() else {
        let reason = "keys is a table of chords by action".to_string();
        unused(unread, "keys", "", "", reason, value);
        return keys;
    };
    for (action, value) in table {
        let read = if keys.len() >= MOST_CHORDS {
            Err(format!("keys holds {MOST_CHORDS} chords at most"))
        } else if action.is_empty() || action.chars().count() > LONGEST_NAME {
            Err(format!("{action:?} is not an action"))
        } else {
            chord(action, value)
        };
        match read {
            Ok(chord) => {
                keys.insert(action.clone(), chord);
            }
            Err(reason) => unused(unread, "keys", "", action, reason, value),
        }
    }
    keys
}

/// The hooks that read, each entry on its own.
fn hooks_lenient(value: &Value, unread: &mut Vec<UnreadEntry>) -> Hooks {
    let mut hooks = Settings::default().hooks;
    let Some(table) = value.as_object() else {
        let reason = "hooks is everywhere, on or off, and the projects that say otherwise".into();
        unused(unread, "hooks", "", "", reason, value);
        return hooks;
    };
    for (name, value) in table {
        match (name.as_str(), value) {
            ("everywhere", Value::Bool(on)) => hooks.everywhere = *on,
            ("everywhere", _) => {
                let reason = "everywhere is on or off".into();
                unused(unread, "hooks", "", name, reason, value);
            }
            ("overrides", Value::Object(projects)) => {
                for (project, value) in projects {
                    match value {
                        Value::Bool(on) => {
                            hooks.overrides.insert(project.clone(), *on);
                        }
                        _ => {
                            let reason = format!("the choice for {project} is on or off");
                            unused(unread, "hooks", "overrides", project, reason, value);
                        }
                    }
                }
            }
            ("overrides", _) => {
                let reason = "overrides is the projects that say otherwise, by path".into();
                unused(unread, "hooks", "", name, reason, value);
            }
            _ => {}
        }
    }
    hooks
}

/// The accounts that read, each entry on its own. A choice that names an
/// account that is not used is unread with it.
fn accounts_lenient(
    registry: &crate::adapter::Registry,
    value: &Value,
    unread: &mut Vec<UnreadEntry>,
) -> Accounts {
    let mut accounts = Accounts::default();
    let Some(table) = value.as_object() else {
        let reason = "accounts is a table of accounts by name, the one every project uses, and the projects that say otherwise".into();
        unused(unread, "accounts", "", "", reason, value);
        return accounts;
    };
    if let Some(list) = table.get("list") {
        match list.as_object() {
            Some(list) => {
                for (name, value) in list {
                    let read = if accounts.list.len() >= MOST_ACCOUNTS {
                        Err(format!(
                            "the settings hold {MOST_ACCOUNTS} accounts at most"
                        ))
                    } else {
                        account(registry, name, value)
                    };
                    match read {
                        Ok(account) => {
                            accounts.list.insert(name.clone(), account);
                        }
                        Err(reason) => unused(unread, "accounts", "list", name, reason, value),
                    }
                }
            }
            None => {
                let reason = "list is the accounts by name".into();
                unused(unread, "accounts", "", "list", reason, list);
            }
        }
    }
    let choice = |value: &Value, accounts: &Accounts| -> Result<Option<String>, String> {
        match value {
            Value::Null => Ok(None),
            Value::String(name) if accounts.list.contains_key(name) => Ok(Some(name.clone())),
            Value::String(name) => Err(format!("there is no account called {name} in use")),
            _ => Err("a choice is an account's name or none".into()),
        }
    };
    if let Some(value) = table.get("everywhere") {
        match choice(value, &accounts) {
            Ok(choice) => accounts.everywhere = choice,
            Err(reason) => unused(unread, "accounts", "", "everywhere", reason, value),
        }
    }
    if let Some(overrides) = table.get("overrides") {
        match overrides.as_object() {
            Some(projects) => {
                for (project, value) in projects {
                    match choice(value, &accounts) {
                        Ok(choice) => {
                            accounts.overrides.insert(project.clone(), choice);
                        }
                        Err(reason) => {
                            unused(unread, "accounts", "overrides", project, reason, value)
                        }
                    }
                }
            }
            None => {
                let reason = "overrides is the projects that say otherwise, by path".into();
                unused(unread, "accounts", "", "overrides", reason, overrides);
            }
        }
    }
    accounts
}

/// The name the agents' own directories go by, which the start tool takes
/// for them: no account of the user's is called so, in any case.
pub const OWN_ACCOUNT: &str = "Default";

/// Why an account's name will not do: empty, too long, or the name the
/// harnesses' own login goes by.
fn account_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > LONGEST_ACCOUNT {
        return Err(format!(
            "an account's name is a few words, {LONGEST_ACCOUNT} characters at most"
        ));
    }
    if name.trim().eq_ignore_ascii_case(OWN_ACCOUNT) {
        return Err(format!(
            "{OWN_ACCOUNT} is the harnesses' own login, so no account can be called that"
        ));
    }
    Ok(())
}

/// One account of the file: a name that will do, and directories that will.
fn account(
    registry: &crate::adapter::Registry,
    name: &str,
    value: &Value,
) -> Result<Account, String> {
    account_name(name)?;
    let raw: Vec<_> = match value.get("directories") {
        Some(Value::Object(directories)) => directories.values().collect(),
        None => EARLIER_KEYS
            .iter()
            .filter_map(|(_, key)| value.get(key))
            .collect(),
        _ => Vec::new(),
    };
    if let Some(dir) = raw
        .iter()
        .filter_map(|value| value.as_str())
        .find(|dir| dir.trim().is_empty())
    {
        return Err(format!("a directory of {name} is a path, not {dir:?}"));
    }
    let account = stored_account(value, true).map_err(|_| account_shape(registry, name))?;
    for dir in account.directories.0.values() {
        if !dir.is_empty() && !is_directory(dir) {
            return Err(format!("a directory of {name} is a path, not {dir:?}"));
        }
    }
    Ok(account)
}

/// The settings that are tables of entries, read one entry at a time. The
/// rest are single values.
const TABLES: &[&str] = &[
    "keys",
    "hooks",
    "accounts",
    "themes",
    "backgrounds",
    "cards",
    "workflows",
    "agents",
    "teams",
    "lastChosen",
    "integrated",
    "reviewerServices",
];

/// The tables and entries of the file a later version could add a key to,
/// that would otherwise lose it here. A field that is not a setting is an
/// [`UnreadEntry`], as is an entry with a key its setting does not take, and
/// the agents and the teams hold the keys not known here themselves.
const NEWER: &[Place] = &[
    &["keys", EACH],
    &["keys", EACH, "first"],
    &["keys", EACH, "then"],
    &["hooks"],
    &["accounts"],
    &["accounts", "list", EACH],
    &["workflows"],
    &["lastChosen", EACH],
    &["reviewerServices", EACH],
];

/// Whether the settings hold again the entry an unread one stands for. A
/// whole field that was not the shape it should be is held by any value of
/// that field.
fn holds(settings: &Settings, entry: &UnreadEntry) -> bool {
    let name = &entry.name;
    match (entry.field.as_str(), entry.section.as_str()) {
        ("keys", "") if !name.is_empty() => settings.keys.contains_key(name),
        ("themes", "") if !name.is_empty() => settings.themes.contains_key(name),
        ("backgrounds", "") if !name.is_empty() => settings.backgrounds.contains_key(name),
        ("cards", "") if !name.is_empty() => settings.cards.contains_key(name),
        ("lastChosen", "") if !name.is_empty() => settings.last_chosen.contains_key(name),
        ("reviewerServices", "") if !name.is_empty() => {
            settings.reviewer_services.contains_key(name)
        }
        ("integrated", "") if entry.at.is_some() => settings.integrated.contains(name),
        ("hooks", "overrides") => settings.hooks.overrides.contains_key(name),
        ("accounts", "list") => settings.accounts.list.contains_key(name),
        ("accounts", "overrides") => settings.accounts.overrides.contains_key(name),
        ("agents", "") if entry.at.is_some() => {
            !name.is_empty()
                && settings
                    .agents
                    .iter()
                    .any(|agent| agent.title.eq_ignore_ascii_case(name))
        }
        ("teams", "") if entry.at.is_some() => {
            !name.is_empty()
                && settings
                    .teams
                    .iter()
                    .flatten()
                    .any(|team| team.name.eq_ignore_ascii_case(name))
        }
        _ => true,
    }
}

/// Drops the unread entries a change to `field` has mended: the field's own
/// shape when it is replaced whole, an entry the change names again, and a
/// choice of every project's the change sets to something other than it
/// was. `before` is the settings the change was laid over.
fn mend(before: &Settings, settings: &mut Settings, field: &str) {
    let after = settings.clone();
    settings.unread_entries.retain(|entry| {
        if entry.field != field {
            return true;
        }
        match (field, entry.section.as_str(), entry.name.as_str()) {
            ("hooks", "", "everywhere") => before.hooks.everywhere == after.hooks.everywhere,
            ("accounts", "", "everywhere") => {
                before.accounts.everywhere == after.accounts.everywhere
            }
            _ => !holds(&after, entry),
        }
    });
}

fn hooks(value: &Value) -> Result<Hooks, String> {
    serde_json::from_value(value.clone())
        .map_err(|_| "hooks is everywhere, on or off, and the projects that say otherwise".into())
}

/// A directory as an account gives it: a few words of path, not empty.
fn is_directory(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.len() <= 512 && !text.contains('\0')
}

/// The accounts a value holds, each with a name that will do and
/// directories that will, and every project and the default naming one of
/// them or none.
fn accounts(value: &Value) -> Result<Accounts, String> {
    let shape = "accounts is a table of accounts by name, the one every project uses, and the projects that say otherwise";
    if !value.is_object() {
        return Err(shape.to_string());
    }
    let accounts: Accounts =
        serde_json::from_value(value.clone()).map_err(|_| shape.to_string())?;
    if accounts.list.len() > MOST_ACCOUNTS {
        return Err(format!(
            "the settings hold {MOST_ACCOUNTS} accounts at most"
        ));
    }
    for (name, account) in &accounts.list {
        account_name(name)?;
        if !account
            .directories
            .0
            .values()
            .any(|dir| !dir.trim().is_empty())
        {
            return Err(format!(
                "{name} needs at least one login that is not Default’s."
            ));
        }
        for dir in account.directories.0.values() {
            if !dir.is_empty() && !is_directory(dir) {
                return Err(format!("a directory of {name} is a path, not {dir:?}"));
            }
        }
    }
    let named = |choice: &Option<String>| match choice {
        Some(name) if !accounts.list.contains_key(name) => Err(format!(
            "there is no account called {name}; the accounts are {}",
            accounts
                .list
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        )),
        _ => Ok(()),
    };
    named(&accounts.everywhere)?;
    for choice in accounts.overrides.values() {
        named(choice)?;
    }
    Ok(accounts)
}

/// A colour as a theme gives it: `#` and three or six hex digits.
pub fn is_colour(text: &str) -> bool {
    let Some(digits) = text.strip_prefix('#') else {
        return false;
    };
    (digits.len() == 3 || digits.len() == 6) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// A measure as a theme gives it: whole pixels, `6px`, no more than `most`.
fn is_pixels(text: &str, most: u32) -> bool {
    text.strip_suffix("px")
        .filter(|digits| !digits.is_empty() && digits.len() <= 3)
        .and_then(|digits| digits.parse::<u32>().ok())
        .is_some_and(|pixels| pixels <= most)
}

/// A theme's name: what the palette names it by, and what the window marks
/// the page with, so lower-case letters, digits and dashes, and never one of
/// the palettes the app has.
pub fn is_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !PALETTES.contains(&name)
}

fn colours(
    name: &str,
    appearance: &str,
    value: Option<&Value>,
) -> Result<BTreeMap<String, String>, String> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let table = value.as_object().ok_or(format!(
        "the {appearance} colours of {name} are a table of tokens"
    ))?;
    let mut colours = BTreeMap::new();
    for (token, colour) in table {
        if !COLOUR_TOKENS.contains(&token.as_str()) {
            return Err(format!(
                "{token} is not a colour a theme sets; it sets {}",
                COLOUR_TOKENS.join(", ")
            ));
        }
        match colour.as_str() {
            Some(text) if is_colour(text) => {
                colours.insert(token.clone(), text.to_ascii_lowercase());
            }
            _ => {
                return Err(format!(
                    "{token} in the {appearance} colours of {name} is a hex colour such as #1a2b3c, not {colour}"
                ))
            }
        }
    }
    Ok(colours)
}

fn shape(name: &str, value: Option<&Value>) -> Result<BTreeMap<String, String>, String> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let table = value
        .as_object()
        .ok_or(format!("the shape of {name} is a table of tokens"))?;
    let mut shape = BTreeMap::new();
    for (token, measure) in table {
        let Some((_, most)) = SHAPE_TOKENS.iter().find(|(known, _)| known == token) else {
            let known: Vec<&str> = SHAPE_TOKENS.iter().map(|(token, _)| *token).collect();
            return Err(format!(
                "{token} is not a measure a theme sets; it sets {}",
                known.join(", ")
            ));
        };
        match measure.as_str() {
            Some(text) if is_pixels(text, *most) => {
                shape.insert(token.clone(), text.to_string());
            }
            _ => {
                return Err(format!(
                    "{token} in the shape of {name} is whole pixels up to {most}px, such as 6px, not {measure}"
                ))
            }
        }
    }
    Ok(shape)
}

fn theme(name: &str, value: &Value) -> Result<Theme, String> {
    if !is_theme_name(name) {
        return Err(format!(
            "{name:?} is not a theme's name: lower-case letters, digits and dashes, starting with a letter, and none of {}",
            PALETTES.join(", ")
        ));
    }
    let fields = value.as_object().ok_or(format!(
        "the theme {name} is a table of a label, colours and a shape"
    ))?;
    if let Some(other) = fields
        .keys()
        .find(|field| !["label", "light", "dark", "shape"].contains(&field.as_str()))
    {
        return Err(format!(
            "a theme has a label, light, dark and shape, not {other}"
        ));
    }
    let label = match fields.get("label") {
        None => name.to_string(),
        Some(Value::String(label))
            if !label.trim().is_empty() && label.chars().count() <= LONGEST_LABEL =>
        {
            label.trim().to_string()
        }
        Some(_) => {
            return Err(format!(
                "the label of {name} is a few words, {LONGEST_LABEL} characters at most"
            ))
        }
    };
    Ok(Theme {
        label,
        light: colours(name, "light", fields.get("light"))?,
        dark: colours(name, "dark", fields.get("dark"))?,
        shape: shape(name, fields.get("shape"))?,
    })
}

/// The themes a value holds: all of them, or the reason one will not do.
fn themes(value: &Value) -> Result<BTreeMap<String, Theme>, String> {
    let table = value
        .as_object()
        .ok_or("themes is a table of themes by name")?;
    if table.len() > MOST_THEMES {
        return Err(format!("the settings hold {MOST_THEMES} themes at most"));
    }
    table
        .iter()
        .map(|(name, value)| Ok((name.clone(), theme(name, value)?)))
        .collect()
}

/// The themes that read, each entry on its own; the rest are unread.
fn themes_lenient(value: &Value, unread: &mut Vec<UnreadEntry>) -> BTreeMap<String, Theme> {
    let mut themes = BTreeMap::new();
    let Some(table) = value.as_object() else {
        let reason = "themes is a table of themes by name".to_string();
        unused(unread, "themes", "", "", reason, value);
        return themes;
    };
    for (name, value) in table {
        let read = if themes.len() >= MOST_THEMES {
            Err(format!("the settings hold {MOST_THEMES} themes at most"))
        } else {
            theme(name, value)
        };
        match read {
            Ok(theme) => {
                themes.insert(name.clone(), theme);
            }
            Err(reason) => unused(unread, "themes", "", name, reason, value),
        }
    }
    themes
}

/// A number a background holds, within its range.
fn within(value: Option<&Value>, least: f64, most: f64) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite() && (least..=most).contains(number))
}

/// A background as the settings keep it, with what it leaves out filled
/// in, or the reason it will not do. It is kept by the name of a palette
/// or of a theme.
fn background(name: &str, value: &Value) -> Result<Value, String> {
    if !PALETTES.contains(&name) && !is_theme_name(name) {
        return Err(format!(
            "{name:?} is not a palette's or a theme's name, which a background is kept by"
        ));
    }
    let fields = value.as_object().ok_or(format!(
        "the background of {name} is a table of dots, a harmony, a strength and grain"
    ))?;
    if let Some(other) = fields
        .keys()
        .find(|field| !["dots", "harmony", "strength", "grain"].contains(&field.as_str()))
    {
        return Err(format!(
            "a background has dots, harmony, strength and grain, not {other}"
        ));
    }
    let dots = fields
        .get("dots")
        .and_then(Value::as_array)
        .filter(|dots| (1..=MOST_DOTS).contains(&dots.len()))
        .ok_or(format!(
            "the background of {name} has one to {MOST_DOTS} dots"
        ))?;
    let mut kept = Vec::new();
    for dot in dots {
        let shape = "a dot is a hue from 0 up to 360 degrees and a chroma from 0 to 1";
        let table = dot.as_object().filter(|table| {
            table.len() == 2 && table.contains_key("hue") && table.contains_key("chroma")
        });
        let hue = table.and_then(|table| within(table.get("hue"), 0.0, 360.0));
        let chroma = table.and_then(|table| within(table.get("chroma"), 0.0, 1.0));
        match (table, hue, chroma) {
            (Some(table), Some(hue), Some(_)) if hue < 360.0 => {
                kept.push(serde_json::json!({ "hue": table["hue"], "chroma": table["chroma"] }))
            }
            _ => return Err(shape.to_string()),
        }
    }
    let harmony = match fields.get("harmony") {
        None => "free",
        Some(value) => {
            let named = value.as_str().unwrap_or_default();
            HARMONIES
                .iter()
                .find(|(known, _)| *known == named)
                .map(|(known, _)| *known)
                .ok_or(format!(
                    "harmony is one of {}, not {value}",
                    HARMONIES
                        .iter()
                        .map(|(known, _)| *known)
                        .collect::<Vec<_>>()
                        .join(", ")
                ))?
        }
    };
    let holds = HARMONIES
        .iter()
        .find(|(known, _)| *known == harmony)
        .and_then(|(_, holds)| *holds);
    if let Some(count) = holds.filter(|count| *count != kept.len()) {
        return Err(format!(
            "a {harmony} harmony holds {count} {}; free holds any number",
            if count == 1 { "dot" } else { "dots" }
        ));
    }
    let strength = match fields.get("strength") {
        None => serde_json::json!(FIRST_STRENGTH),
        Some(given) => within(Some(given), LEAST_STRENGTH, 1.0)
            .map(|_| given.clone())
            .ok_or(format!("strength is from {LEAST_STRENGTH} to 1"))?,
    };
    let grain = match fields.get("grain") {
        None => serde_json::json!(FIRST_GRAIN),
        Some(given) => within(Some(given), 0.0, 1.0)
            .map(|_| given.clone())
            .ok_or("grain is from 0 to 1")?,
    };
    Ok(serde_json::json!({
        "dots": kept,
        "harmony": harmony,
        "strength": strength,
        "grain": grain,
    }))
}

/// The backgrounds a value holds: all of them, or the reason one will not do.
fn backgrounds(value: &Value) -> Result<BTreeMap<String, Value>, String> {
    let table = value
        .as_object()
        .ok_or("backgrounds is a table of backgrounds by palette or theme")?;
    if table.len() > MOST_BACKGROUNDS {
        return Err(format!(
            "the settings hold {MOST_BACKGROUNDS} backgrounds at most"
        ));
    }
    table
        .iter()
        .map(|(name, value)| Ok((name.clone(), background(name, value)?)))
        .collect()
}

/// The backgrounds that read, each entry on its own; the rest are unread.
fn backgrounds_lenient(value: &Value, unread: &mut Vec<UnreadEntry>) -> BTreeMap<String, Value> {
    let mut kept = BTreeMap::new();
    let Some(table) = value.as_object() else {
        let reason = "backgrounds is a table of backgrounds by palette or theme".to_string();
        unused(unread, "backgrounds", "", "", reason, value);
        return kept;
    };
    for (name, value) in table {
        let read = if kept.len() >= MOST_BACKGROUNDS {
            Err(format!(
                "the settings hold {MOST_BACKGROUNDS} backgrounds at most"
            ))
        } else {
            background(name, value)
        };
        match read {
            Ok(background) => {
                kept.insert(name.clone(), background);
            }
            Err(reason) => unused(unread, "backgrounds", "", name, reason, value),
        }
    }
    kept
}

/// How much a palette or a theme lets through its cards, or the reason it
/// will not do. It is kept by the name of a palette or of a theme.
fn card_share(name: &str, value: &Value) -> Result<Value, String> {
    if !PALETTES.contains(&name) && !is_theme_name(name) {
        return Err(format!(
            "{name:?} is not a palette's or a theme's name, which cards are kept by"
        ));
    }
    within(Some(value), 0.0, MOST_CARDS)
        .map(|_| value.clone())
        .ok_or(format!(
            "the cards of {name} are kept from 0 to {MOST_CARDS}"
        ))
}

/// The cards' shares a value holds: all of them, or the reason one will not do.
fn cards(value: &Value) -> Result<BTreeMap<String, Value>, String> {
    let table = value
        .as_object()
        .ok_or("cards is a table of shares by palette or theme")?;
    if table.len() > MOST_BACKGROUNDS {
        return Err(format!(
            "the settings hold {MOST_BACKGROUNDS} cards' shares at most"
        ));
    }
    table
        .iter()
        .map(|(name, value)| Ok((name.clone(), card_share(name, value)?)))
        .collect()
}

/// The cards' shares that read, each entry on its own; the rest are unread.
fn cards_lenient(value: &Value, unread: &mut Vec<UnreadEntry>) -> BTreeMap<String, Value> {
    let mut kept = BTreeMap::new();
    let Some(table) = value.as_object() else {
        let reason = "cards is a table of shares by palette or theme".to_string();
        unused(unread, "cards", "", "", reason, value);
        return kept;
    };
    for (name, value) in table {
        let read = if kept.len() >= MOST_BACKGROUNDS {
            Err(format!(
                "the settings hold {MOST_BACKGROUNDS} cards' shares at most"
            ))
        } else {
            card_share(name, value)
        };
        match read {
            Ok(share) => {
                kept.insert(name.clone(), share);
            }
            Err(reason) => unused(unread, "cards", "", name, reason, value),
        }
    }
    kept
}

/// The endpoints and bridges that read, each on its own; the rest are
/// unread.
fn reviewer_services_lenient(
    value: &Value,
    unread: &mut Vec<UnreadEntry>,
) -> BTreeMap<String, crate::reviewer::services::Service> {
    use crate::reviewer::services;
    let mut kept = BTreeMap::new();
    let Some(table) = value.as_object() else {
        let reason = "the reviewers are a table of endpoints and bridges by id".to_string();
        unused(unread, services::FIELD, "", "", reason, value);
        return kept;
    };
    for (id, value) in table {
        let read = if services::is_full(&kept) {
            Err(services::too_many())
        } else {
            services::read(id, value)
        };
        match read {
            Ok(service) => {
                kept.insert(id.clone(), service);
            }
            Err(reason) => unused(unread, services::FIELD, "", id, reason, value),
        }
    }
    kept
}

/// The harnesses a value names as running integrated, each once, in the
/// order the adapters list them, or why it will not do. Which harnesses
/// can is the adapters' to say.
fn integrated(registry: &crate::adapter::Registry, value: &Value) -> Result<Vec<String>, String> {
    let named = value
        .as_array()
        .ok_or("integrated is a list of the harnesses whose sessions run integrated")?;
    let able = registry.integrated_agents();
    for agent in named {
        match agent.as_str() {
            Some(agent) if able.contains(&agent) => {}
            _ => {
                return Err(format!(
                    "only {} can run integrated, not {agent}",
                    able.join(", ")
                ))
            }
        }
    }
    Ok(able
        .iter()
        .filter(|known| named.iter().any(|agent| agent.as_str() == Some(known)))
        .map(|known| known.to_string())
        .collect())
}

/// Every harness that can run integrated.
fn every_integrated(registry: &crate::adapter::Registry) -> Vec<String> {
    registry
        .integrated_agents()
        .iter()
        .map(|agent| agent.to_string())
        .collect()
}

/// The harnesses named that can run integrated; the rest are unread, each
/// where it stands in the list.
fn integrated_lenient(
    registry: &crate::adapter::Registry,
    value: &Value,
    unread: &mut Vec<UnreadEntry>,
) -> Vec<String> {
    let Some(list) = value.as_array() else {
        if let Err(reason) = integrated(registry, value) {
            unused(unread, "integrated", "", "", reason, value);
        }
        return Vec::new();
    };
    let mut named = Vec::new();
    for (at, entry) in list.iter().enumerate() {
        match integrated(registry, &Value::Array(vec![entry.clone()])) {
            Ok(_) => named.push(entry.clone()),
            Err(reason) => unread.push(UnreadEntry {
                field: "integrated".into(),
                section: String::new(),
                name: entry.as_str().unwrap_or_default().into(),
                reason,
                entry: entry.clone(),
                at: Some(at),
            }),
        }
    }
    integrated(registry, &Value::Array(named)).unwrap_or_default()
}

/// Sets one field from a value, or says why the value will not do. A name
/// the settings do not have is refused too, so a misspelling is not lost.
/// A palette is checked against the themes the settings hold, so it is set
/// after them.
fn set_field(
    registry: &crate::adapter::Registry,
    settings: &mut Settings,
    field: &str,
    value: &Value,
) -> Result<(), String> {
    if !TABLES.contains(&field) {
        // A value of this setting the file holds and the app does not use
        // stays until a change sets the setting.
        settings.unread_entries.retain(|entry| entry.field != field);
    }
    match field {
        "appearance" => settings.appearance = one_of(field, value, APPEARANCES)?,
        "look" => settings.look = one_of(field, value, LOOKS)?,
        "palette" => {
            let named = value.as_str().unwrap_or_default();
            if !settings.themes.contains_key(named) {
                let mut known: Vec<&str> = PALETTES.to_vec();
                known.extend(settings.themes.keys().map(String::as_str));
                settings.palette = one_of(field, value, &known)?;
            } else {
                settings.palette = named.to_string();
            }
        }
        "themes" => {
            let before = settings.clone();
            settings.themes = themes(value)?;
            mend(&before, settings, "themes");
        }
        "backgrounds" => {
            let before = settings.clone();
            settings.backgrounds = backgrounds(value)?;
            mend(&before, settings, "backgrounds");
        }
        "cards" => {
            let before = settings.clone();
            settings.cards = cards(value)?;
            mend(&before, settings, "cards");
        }
        "userStyles" => {
            settings.user_styles = value.as_bool().ok_or("userStyles is true or false")?;
        }
        "notifications" => {
            settings.notifications = value.as_bool().ok_or("notifications is true or false")?;
        }
        "chime" => settings.chime = value.as_bool().ok_or("chime is true or false")?,
        "askEveryStart" => {
            settings.ask_every_start = value.as_bool().ok_or("askEveryStart is true or false")?;
        }
        "notesOn" => settings.notes_on = value.as_bool().ok_or("notesOn is true or false")?,
        "stepTools" => settings.step_tools = value.as_bool().ok_or("stepTools is true or false")?,
        "agentsOn" => settings.agents_on = value.as_bool().ok_or("agentsOn is true or false")?,
        "compact" => settings.compact = value.as_bool().ok_or("compact is true or false")?,
        "autoResume" => {
            settings.auto_resume = value.as_bool().ok_or("autoResume is true or false")?;
        }
        "hints" => {
            settings.hints = match value {
                Value::Null => None,
                _ => Some(value.as_bool().ok_or("hints is true or false")?),
            };
        }
        "hintsShown" => {
            let ids = value.as_array().ok_or("hintsShown is a list of hints")?;
            for id in ids {
                let id = id.as_str().filter(|id| is_hint_id(id));
                let id = id.ok_or("hintsShown holds the names of hints")?;
                settings.hints_shown.insert(id.to_string());
            }
        }
        "wordWrap" => settings.word_wrap = value.as_bool().ok_or("wordWrap is true or false")?,
        "ownCompactAt" => settings.own_compact_at = compact_at(field, value)?,
        "startedCompactAt" => settings.started_compact_at = compact_at(field, value)?,
        "lastChosen" => {
            let before = settings.clone();
            let mut next = last_chosen(registry, value)?;
            // Native pickers replace the entire table and can omit even the
            // harness when its only preference is a conversation policy.
            for (agent, old) in &settings.last_chosen {
                if old.conversation_policy.is_some()
                    && value[agent].get("conversationPolicy").is_none()
                {
                    next.entry(agent.clone())
                        .or_default()
                        .conversation_policy
                        .clone_from(&old.conversation_policy);
                }
            }
            settings.last_chosen = next;
            mend(&before, settings, "lastChosen");
        }
        "terminalFont" => settings.terminal_font = one_of(field, value, TERMINAL_FONTS)?,
        "interfaceFont" => settings.interface_font = one_of(field, value, INTERFACE_FONTS)?,
        "keys" => {
            let before = settings.clone();
            settings.keys = keys(value)?;
            mend(&before, settings, "keys");
        }
        "hooks" => {
            let before = settings.clone();
            settings.hooks = hooks(value)?;
            mend(&before, settings, "hooks");
        }
        "reviewerAutomatic" => {
            settings.reviewer_automatic = value.as_bool().ok_or("reviewerAutomatic is a switch")?
        }
        "reviewerHosted" => {
            settings.reviewer_hosted = value
                .as_array()
                .ok_or("reviewerHosted is an ordered list")?
                .clone()
        }
        "reviewer" => {
            let pin: Option<crate::reviewer::Pin> = serde_json::from_value(value.clone())
                .map_err(|_| "the reviewer is a route, an account, a model and a binding")?;
            if let Some(pin) = &pin {
                pin.check()?;
            }
            settings.reviewer = pin;
        }
        "reviewerServices" => {
            let before = settings.clone();
            settings.reviewer_services = crate::reviewer::services::read_all(value)?;
            mend(&before, settings, "reviewerServices");
        }
        "accounts" => {
            let before = settings.clone();
            settings.accounts = accounts(value)?;
            mend(&before, settings, "accounts");
        }
        "workflows" => {
            let before = settings.clone();
            settings.workflows = workflow::read(registry, value)?;
            mend(&before, settings, "workflows");
        }
        "agents" => {
            let before = settings.clone();
            settings.agents = crate::agents::read(registry, value)?;
            mend(&before, settings, "agents");
        }
        "teams" => {
            let before = settings.clone();
            let kept = settings.teams_in_use(registry);
            settings.teams = Some(crate::team::read_with(
                registry,
                value,
                &settings.agents,
                &kept,
            )?);
            mend(&before, settings, "teams");
        }
        "pastSessions" => settings.past_sessions = one_of(field, value, PAST_SESSIONS)?,
        "integrated" => {
            let before = settings.clone();
            settings.integrated = integrated(registry, value)?;
            mend(&before, settings, "integrated");
        }
        "inactiveAfter" => settings.inactive_after = one_of(field, value, INACTIVE_AFTER)?,
        other => return Err(format!("there is no setting called {other}")),
    }
    Ok(())
}

/// A change's fields in the order they are set: teams after agents, since
/// teams check against the user's agents, and the palette last, since it
/// may name a theme the same change brings.
fn in_order(fields: &Map<String, Value>) -> impl Iterator<Item = (&String, &Value)> {
    let teams = fields.iter().filter(|(field, _)| *field == "teams");
    let palette = fields.iter().filter(|(field, _)| *field == "palette");
    fields
        .iter()
        .filter(|(field, _)| *field != "teams" && *field != "palette")
        .chain(teams)
        .chain(palette)
}

/// A palette that names a theme the settings no longer hold is the default.
/// A palette the file names and that was set aside while its theme did not
/// read is the palette again once the settings hold that theme.
fn settle_palette(settings: &mut Settings) {
    let set_aside = settings
        .unread_entries
        .iter()
        .position(|entry| entry.field == "palette")
        .and_then(|at| {
            let named = settings.unread_entries[at].entry.as_str()?;
            settings
                .themes
                .contains_key(named)
                .then(|| (at, named.to_string()))
        });
    if let Some((at, named)) = set_aside {
        settings.unread_entries.remove(at);
        settings.palette = named;
    }
    if !PALETTES.contains(&settings.palette.as_str())
        && !settings.themes.contains_key(&settings.palette)
    {
        settings.palette = Settings::default().palette;
    }
}

/// The settings as the file under `home` holds them, for a process that
/// keeps no store: the defaults where there is no file or it does not
/// read, so a switch that cannot be read is on.
pub fn read_from(registry: &crate::adapter::Registry, home: &Path) -> Settings {
    std::fs::read_to_string(settings_path(home))
        .ok()
        .and_then(|text| parse(registry, &text))
        .unwrap_or_default()
}

/// Whether sessions keep notes and go on from them. See
/// [`Settings::notes_on`].
#[cfg(test)]
pub(crate) fn test_notes_on(home: &Path) -> bool {
    notes_on(crate::adapter::test_registry(), home)
}

pub fn notes_on(registry: &crate::adapter::Registry, home: &Path) -> bool {
    read_from(registry, home).notes_on
}

/// Whether agents, teams and gates are on. See [`Settings::agents_on`].
#[cfg(test)]
pub(crate) fn test_agents_on(home: &Path) -> bool {
    agents_on(crate::adapter::test_registry(), home)
}

pub fn agents_on(registry: &crate::adapter::Registry, home: &Path) -> bool {
    read_from(registry, home).agents_on
}

/// The settings a file's text holds. Each value that does not read is left
/// at its default and set aside with the rule it breaks, as is each key,
/// hook, account, theme entry, agent or team that does not read, each
/// choice of account that names one, and each field that is not a setting;
/// each workflow that does not read is left out and kept by the workflows.
/// None when the text is not a JSON object at all.
#[cfg(test)]
pub(crate) fn test_parse(text: &str) -> Option<Settings> {
    parse(&crate::adapter::Registry::default(), text)
}

pub fn parse(registry: &crate::adapter::Registry, text: &str) -> Option<Settings> {
    parse_with(registry, text, true)
}

fn parse_with(
    registry: &crate::adapter::Registry,
    text: &str,
    carry_over_missing: bool,
) -> Option<Settings> {
    let mut fields: Map<String, Value> = serde_json::from_str(text).ok()?;
    // Older windows can drop entire lastChosen entries. Older cores keep
    // unknown top-level settings across those writes.
    if let Some(Value::Object(policies)) = fields.remove("conversationPolicies") {
        let choices = fields
            .entry("lastChosen")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(choices) = choices.as_object_mut() {
            for (agent, id) in policies {
                if let Some(entry) = choices
                    .entry(agent)
                    .or_insert_with(|| serde_json::json!({}))
                    .as_object_mut()
                {
                    entry.entry("conversationPolicy").or_insert(id);
                }
            }
        }
    }
    let mut settings = Settings {
        workflows: Workflows::for_registry(registry),
        ..Settings::default()
    };
    let mut unread = Vec::new();
    let answers = fields.remove("startAnswers");
    for (field, value) in in_order(&fields) {
        if field == "keys" {
            settings.keys = keys_lenient(value, &mut unread);
        } else if field == "hooks" {
            settings.hooks = hooks_lenient(value, &mut unread);
        } else if field == "accounts" {
            settings.accounts = accounts_lenient(registry, value, &mut unread);
        } else if field == "themes" {
            settings.themes = themes_lenient(value, &mut unread);
        } else if field == "backgrounds" {
            settings.backgrounds = backgrounds_lenient(value, &mut unread);
        } else if field == "cards" {
            settings.cards = cards_lenient(value, &mut unread);
        } else if field == "reviewerServices" {
            settings.reviewer_services = reviewer_services_lenient(value, &mut unread);
        } else if field == "lastChosen" {
            settings.last_chosen = last_chosen_lenient(registry, value, &mut unread);
        } else if field == "integrated" {
            settings.integrated = integrated_lenient(registry, value, &mut unread);
        } else if field == "agents" {
            settings.agents = agents_lenient(registry, value, &mut unread);
        } else if field == "teams" {
            settings.teams = Some(teams_lenient(
                registry,
                value,
                &settings.agents,
                carry_over_missing,
                &mut unread,
            ));
        } else if field == "workflows" {
            if value.is_object() && value.get("list").is_none_or(Value::is_array) {
                settings.workflows = workflow::read_lenient(registry, value);
            } else {
                let reason =
                    "workflows is a list of workflows, the default and the projects' choices"
                        .into();
                unused(&mut unread, "workflows", "", "", reason, value);
            }
        } else if let Err(reason) = set_field(registry, &mut settings, field, value) {
            // A value the app does not use, or a setting it does not have,
            // is kept as written. A palette naming a theme that did not read
            // says so.
            let named = value.as_str().unwrap_or_default();
            let reason = if field == "palette"
                && unread
                    .iter()
                    .any(|entry| entry.field == "themes" && entry.name == named)
            {
                format!("it is {named}, a theme that is not used")
            } else {
                reason
            };
            unused(&mut unread, field, "", "", reason, value);
        }
    }
    if let Some(Value::Array(entries)) = answers {
        for entry in entries.into_iter().filter(Value::is_object) {
            if let Ok(answer) = serde_json::from_value::<StartAnswer>(entry) {
                if answer.valid(&settings.accounts) && !settings.start_answers.contains(&answer) {
                    settings.start_answers.push(answer);
                }
            }
        }
    }
    // Older writers omit a cleared pin. Only an explicit null paired
    // with the switch survives as Automatic.
    settings.reviewer_automatic &= fields.get("reviewer") == Some(&Value::Null);
    settings.unread_entries = unread;
    Some(settings)
}

/// The settings with a change laid over them. The change names only the
/// fields it changes; keys, hooks, accounts, workflows, themes,
/// backgrounds and the cards' shares are replaced whole.
#[cfg(test)]
pub(crate) fn test_apply(settings: &Settings, change: &Value) -> Result<Settings, String> {
    apply(&crate::adapter::Registry::default(), settings, change)
}

pub fn apply(
    registry: &crate::adapter::Registry,
    settings: &Settings,
    change: &Value,
) -> Result<Settings, String> {
    let fields = change
        .as_object()
        .ok_or("a change is an object of settings by name")?;
    let mut next = settings.clone();
    for (field, value) in in_order(fields) {
        if field == "startEdit" {
            serde_json::from_value::<StartEdit>(value.clone())
                .map_err(|_| "Invalid start edit")?
                .apply(&mut next)?;
        } else {
            set_field(registry, &mut next, field, value)?;
        }
    }
    if fields.contains_key("accounts") {
        next.start_answers
            .retain(|a| a.unchanged(&settings.accounts, &next.accounts));
    }
    if fields.contains_key("reviewer") && !fields.contains_key("reviewerAutomatic")
        || next.reviewer.is_some()
    {
        next.reviewer_automatic = false;
    }
    if fields.contains_key("accounts") || fields.contains_key("reviewerServices") {
        let mut grants = std::mem::take(&mut next.reviewer_hosted);
        grants.retain(|v| {
            serde_json::from_value::<crate::reviewer::automatic::Grant>(v.clone())
                .map_or(true, |g| g.unchanged(settings, &next))
        });
        next.reviewer_hosted = grants;
    }
    settle_palette(&mut next);
    Ok(next)
}

/// The settings with each shipped workflow named added at the end of the
/// list, unless a workflow of that name is there, used or set aside, or
/// the list is full.
fn with_shipped(
    registry: &crate::adapter::Registry,
    settings: &Settings,
    names: &[&str],
) -> Settings {
    let mut next = settings.clone();
    let shipped = Workflows::for_registry(registry);
    for name in names {
        let workflows = &mut next.workflows;
        let taken = workflows
            .list
            .iter()
            .any(|kept| kept.name.eq_ignore_ascii_case(name))
            || workflows.unread.iter().any(|aside| {
                aside
                    .name
                    .as_deref()
                    .is_some_and(|own| own.eq_ignore_ascii_case(name))
            });
        if taken || workflows.list.len() >= workflow::MOST_WORKFLOWS {
            continue;
        }
        if let Some(found) = shipped
            .list
            .iter()
            .find(|candidate| candidate.name == *name)
        {
            workflows.list.push(found.clone());
        }
    }
    next
}

/// The settings a window hands over for a file that is not there: what it
/// holds laid over the defaults, read a field at a time the way a file is
/// read, so a value the app does not accept is set aside and kept as written
/// and the rest is handed over. The entries the window knows the file held
/// and did not use come with them, less any it holds again.
fn handed_over(registry: &crate::adapter::Registry, held: &Value) -> Result<Settings, String> {
    let mut fields = held
        .as_object()
        .ok_or("the settings handed over are an object of settings by name")?
        .clone();
    let unread = fields.remove("unreadEntries");
    let mut settings = parse_with(registry, &Value::Object(fields).to_string(), false)
        .ok_or("the settings handed over are an object of settings by name")?;
    if let Some(Value::Array(entries)) = unread {
        let own = std::mem::take(&mut settings.unread_entries);
        let carried: Vec<UnreadEntry> = entries
            .into_iter()
            .filter_map(|entry| serde_json::from_value::<UnreadEntry>(entry).ok())
            // The window was not told what these hold.
            .filter(|entry| !entry.is_withheld())
            .filter(|entry| !holds(&settings, entry) || is_choice(entry))
            .filter(|entry| {
                !own.iter().any(|own| {
                    (&own.field, &own.section, &own.name)
                        == (&entry.field, &entry.section, &entry.name)
                })
            })
            .collect();
        settings.unread_entries = carried.into_iter().chain(own).collect();
    }
    Ok(settings)
}

/// Whether an unread entry is a single value, a whole field that is not the
/// shape it should be, or a choice of every project's, which a window that
/// could not read it holds only as the default.
fn is_choice(entry: &UnreadEntry) -> bool {
    entry.section.is_empty()
        && entry.at.is_none()
        && (entry.name.is_empty() || entry.name == "everywhere")
}

/// Writes an unread entry back where the file had it.
fn put_back(fields: &mut Map<String, Value>, entry: &UnreadEntry) {
    if let Some(at) = entry.at {
        let field = fields
            .entry(entry.field.clone())
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = field.as_array_mut() {
            list.insert(at.min(list.len()), entry.entry.clone());
        }
        return;
    }
    if entry.section.is_empty() && entry.name.is_empty() {
        fields.insert(entry.field.clone(), entry.entry.clone());
        return;
    }
    let field = fields
        .entry(entry.field.clone())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(table) = field.as_object_mut() else {
        return;
    };
    let table = if entry.section.is_empty() {
        table
    } else {
        let part = table
            .entry(entry.section.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        match part.as_object_mut() {
            Some(part) => part,
            None => return,
        }
    };
    table.insert(entry.name.clone(), entry.entry.clone());
}

/// The settings as the file holds them, with the workflows that are not
/// used written back where they stood.
fn for_file(settings: &Settings) -> Value {
    let mut value = serde_json::to_value(settings).unwrap_or(Value::Null);
    if let Some(fields) = value.as_object_mut() {
        fields.insert("workflows".into(), workflow::for_file(&settings.workflows));
        if let Some(teams) = &settings.teams {
            fields.insert(
                "teams".into(),
                Value::Array(teams.iter().map(crate::team::for_file).collect()),
            );
        }
        fields.remove("unreadEntries");
        if settings.reviewer_automatic && settings.reviewer.is_none() {
            fields.insert("reviewer".into(), Value::Null);
        }
        let policies: Map<_, _> = settings
            .last_chosen
            .iter()
            .filter_map(|(agent, entry)| {
                Some((
                    agent.clone(),
                    Value::String(entry.conversation_policy.clone()?),
                ))
            })
            .collect();
        if !policies.is_empty() {
            fields.insert("conversationPolicies".into(), Value::Object(policies));
        }
        with_earlier_keys(fields, settings);
        // An entry of a list goes back in order, so each lands where it
        // stood.
        let mut entries: Vec<&UnreadEntry> = settings.unread_entries.iter().collect();
        entries.sort_by_key(|entry| entry.at);
        for entry in entries {
            put_back(fields, entry);
        }
    }
    value
}

/// The text of the settings file, written over one that held `earlier`: the
/// settings, and the keys of `earlier` this version does not know, at
/// [`NEWER`].
fn render_over(
    registry: &crate::adapter::Registry,
    earlier: Option<&str>,
    settings: &Settings,
) -> String {
    let mut value = for_file(settings);
    let earlier = earlier.and_then(|text| {
        let file = serde_json::from_str::<Value>(text).ok()?;
        let mut read = parse(registry, text)?;
        for account in read.accounts.list.values_mut() {
            account.extra.clear();
        }
        Some((file, for_file(&read)))
    });
    if let Some((file, read)) = earlier {
        newer_keys::keep(NEWER, &file, &read, &mut value);
        // A file without the opt-in already gives the tools to the model.
        if settings.step_tools && file.get("stepTools").is_none() {
            if let Some(fields) = value.as_object_mut() {
                fields.remove("stepTools");
            }
        }
    }
    if let Some(fields) = value.as_object_mut() {
        with_earlier_keys(fields, settings);
    }
    let text = serde_json::to_string_pretty(&value).unwrap_or_default();
    format!("{text}\n")
}

/// The text of a settings file written where there was none.
#[cfg(test)]
fn render(settings: &Settings) -> String {
    render_over(&crate::adapter::Registry::default(), None, settings)
}

/// Where a write to the settings file lands: the file itself, or what a
/// link at its place points at, so a settings file that is a link stays one.
fn target_of(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Writes the text to a temporary file beside the file it is for, and on to
/// disk. Answers with where it is.
fn stage(path: &Path, text: &str) -> Result<PathBuf, String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    let temporary = path.with_extension("json.tmp");
    // A temporary file left behind may be a second name of the settings
    // file itself, which creating it would empty in place.
    let _ = std::fs::remove_file(&temporary);
    let written = std::fs::File::create(&temporary).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    written.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("could not write {}: {e}", temporary.display())
    })?;
    Ok(temporary)
}

fn commit(temporary: &Path, path: &Path) -> Result<(), String> {
    std::fs::rename(temporary, path).map_err(|e| {
        let _ = std::fs::remove_file(temporary);
        format!("could not write {}: {e}", path.display())
    })
}

/// Puts the staged file in place of one that is not there, and never over
/// one that is: a file written there meanwhile stands, and the answer is
/// false. A file system without links, or a link at the place, takes the
/// move instead.
fn commit_new(temporary: &Path, path: &Path) -> Result<bool, String> {
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    if is_link {
        return commit(temporary, path).map(|()| true);
    }
    match std::fs::hard_link(temporary, path) {
        Ok(()) => {
            let _ = std::fs::remove_file(temporary);
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(temporary);
            Ok(false)
        }
        Err(_) => commit(temporary, path).map(|()| true),
    }
}

/// Writes the file whole and moves it into place, so a reader finds the
/// old settings or the new, never half of either. The text goes to a
/// temporary file beside the settings file and is on disk before the move.
#[cfg(test)]
fn write(path: &Path, text: &str) -> Result<(), String> {
    let path = target_of(path);
    let temporary = stage(&path, text)?;
    commit(&temporary, &path)
}

/// Called when new settings are announced; see [`Store::listen`].
pub type Listener = Arc<dyn Fn() + Send + Sync>;

/// The settings file of one machine, the stylesheet beside it, and the
/// windows' news of both.
pub struct Store {
    registry: crate::adapter::SharedRegistry,
    home: PathBuf,
    path: PathBuf,
    sink: Arc<dyn Sink>,
    /// The settings last announced, so a change is announced once whether
    /// the store made it or the watcher saw it, and a write that changes
    /// nothing is not announced at all.
    announced: Mutex<Option<Settings>>,
    /// How often who reviews commands was announced as another.
    reviewer_choices: AtomicU64,
    /// The same as `announced`, for the stylesheet.
    styles_announced: Mutex<Option<Styles>>,
    /// Held while a change is read, laid over and written, so two changes
    /// at once both land.
    writing: Mutex<()>,
    /// Whether the file was there when last looked at, so its going missing
    /// is told to the windows once.
    existed: AtomicBool,
    /// Whether the windows were told the file is gone and none has handed
    /// its settings over yet. A change is not laid over the defaults then.
    gone: AtomicBool,
    /// The text of the last whole file, whose keys not known here the next
    /// write keeps. The windows are not sent those, so a file that went
    /// missing has them from here when a window hands its settings over.
    whole: Mutex<Option<String>>,
    /// Told each time new settings are announced, with the write lock held,
    /// so each must return at once and must not call the store. Each is
    /// kept under the number [`Store::listen`] answered with.
    listeners: Mutex<Vec<(u64, Listener)>>,
    /// The number the next listener is kept under.
    next_listener: AtomicU64,
}

impl Store {
    fn defaults(&self, registry: &crate::adapter::Registry) -> Settings {
        Settings {
            workflows: Workflows::for_registry(registry),
            ..Settings::default()
        }
    }

    /// Whether nobody has used Chord on this machine: its welcome was not
    /// gone through and it keeps no session. One whose sessions cannot be
    /// read has been used.
    fn new_install(&self) -> bool {
        if self.existed.load(Ordering::SeqCst)
            || self.gone.load(Ordering::SeqCst)
            || crate::setup::welcome_gone_through(&self.home)
        {
            return false;
        }
        crate::session_store::SessionStore::new(&self.home, Arc::clone(&self.sink))
            .get()
            .is_ok_and(|kept| !kept.unreadable && kept.data.is_empty())
    }

    /// Whether the settings are only what a new install wrote by itself:
    /// the file is that text still, and nothing was changed through Chord
    /// since. One that cannot be read says it is not.
    pub fn untouched(&self) -> bool {
        let Ok(noted) = std::fs::read_to_string(untouched_path(&self.home)) else {
            return false;
        };
        std::fs::read(&self.path).is_ok_and(|text| crate::carry_files::hash(&text) == noted)
    }

    #[cfg(test)]
    pub fn new(home: &Path, sink: Arc<dyn Sink>) -> Self {
        Self::with_registry(home, sink, crate::adapter::Registry::default())
    }

    pub fn with_registry(
        home: &Path,
        sink: Arc<dyn Sink>,
        registry: impl Into<crate::adapter::SharedRegistry>,
    ) -> Self {
        Self {
            registry: registry.into(),
            home: home.to_path_buf(),
            path: settings_path(home),
            sink,
            announced: Mutex::new(None),
            reviewer_choices: AtomicU64::new(0),
            styles_announced: Mutex::new(None),
            writing: Mutex::new(()),
            existed: AtomicBool::new(false),
            gone: AtomicBool::new(false),
            whole: Mutex::new(None),
            listeners: Mutex::new(Vec::new()),
            next_listener: AtomicU64::new(0),
        }
    }

    pub fn registry(&self) -> Arc<crate::adapter::Registry> {
        self.registry.snapshot()
    }

    /// Calls `listener` each time new settings or a new stylesheet are
    /// announced, whether a change made them or the watcher read them from
    /// the file. It runs with the write lock held, so it must return at
    /// once and must not call the store. Answers the number to stop it with in
    /// [`unlisten`](Self::unlisten).
    pub fn listen(&self, listener: Listener) -> u64 {
        let number = self.next_listener.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.push((number, listener));
        }
        number
    }

    /// Grows each time another reviewer or another setting of one is
    /// announced, before the listeners are told. It takes no lock, so a
    /// listener may read it.
    pub(crate) fn reviewer_choices(&self) -> u64 {
        self.reviewer_choices.load(Ordering::SeqCst)
    }

    /// Stops calling the listener [`listen`](Self::listen) answered
    /// `number` for.
    pub fn unlisten(&self, number: u64) {
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.retain(|(kept, _)| *kept != number);
        }
    }

    /// How many listeners are called.
    #[cfg(test)]
    pub(crate) fn listening(&self) -> usize {
        self.listeners.lock().map_or(0, |listeners| listeners.len())
    }

    /// The user's stylesheet, or none and why.
    pub fn styles(&self) -> Styles {
        styles::read(&self.home)
    }

    /// Writes the user's stylesheet once it passes, and announces it.
    pub fn set_styles(&self, css: &str) -> Result<Styles, String> {
        let _writing = self.writing.lock().map_err(|_| "the settings are stuck")?;
        let written = styles::write(&self.home, css)?;
        self.announce_styles(&written);
        Ok(written)
    }

    /// Reads the stylesheet again after something touched it, under the
    /// write lock for the same reason as the settings file.
    fn restyle(&self) {
        let Ok(_writing) = self.writing.lock() else {
            return;
        };
        self.announce_styles(&self.styles());
    }

    fn announce_styles(&self, styles: &Styles) {
        let Ok(mut announced) = self.styles_announced.lock() else {
            return;
        };
        if announced.as_ref() == Some(styles) {
            return;
        }
        *announced = Some(styles.clone());
        events::emit(&self.sink, USER_STYLES_CHANGED, styles);
        drop(announced);
        self.tell_listeners();
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// One look at the file, and the text it held when there was one.
    fn look_at(&self, registry: &crate::adapter::Registry) -> (Found, Option<String>) {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                self.found_there();
                let found =
                    parse(registry, &text).map_or(Found::Unreadable, |s| Found::Whole(Box::new(s)));
                if let (Found::Whole(_), Ok(mut whole)) = (&found, self.whole.lock()) {
                    *whole = Some(text.clone());
                }
                (found, Some(text))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Found::Missing, None),
            Err(e) => {
                self.found_there();
                let found = match e.kind() {
                    std::io::ErrorKind::InvalidData => Found::Unreadable,
                    std::io::ErrorKind::PermissionDenied => {
                        Found::Denied("the app is not allowed to read the settings file".into())
                    }
                    _ => Found::Denied(format!("the settings file could not be read: {e}")),
                };
                (found, None)
            }
        }
    }

    fn look(&self, registry: &crate::adapter::Registry) -> Found {
        self.look_at(registry).0
    }

    /// Notes that the file is there.
    fn found_there(&self) {
        self.existed.store(true, Ordering::SeqCst);
        self.gone.store(false, Ordering::SeqCst);
    }

    /// Whether a look found the file in a state that may pass in a moment:
    /// not readable, or gone after it was there, as an editor that saves by
    /// moving the old file aside leaves it until the new one is written.
    fn passing(&self, found: &Found) -> bool {
        match found {
            Found::Whole(_) => false,
            Found::Missing => self.existed.load(Ordering::SeqCst),
            Found::Unreadable | Found::Denied(_) => true,
        }
    }

    /// Looks until the file is whole, or missing when it never was there, up
    /// to `MOST_LOOKS` times, and calls `between` before each look after the
    /// first.
    fn look_settled(
        &self,
        registry: &crate::adapter::Registry,
        between: &mut dyn FnMut(),
    ) -> (Found, Option<String>) {
        let mut found = self.look_at(registry);
        for _ in 1..MOST_LOOKS {
            if !self.passing(&found.0) {
                break;
            }
            between();
            found = self.look_at(registry);
        }
        found
    }

    /// Why a change was not saved over a file that could not be read.
    fn unreadable_reason(&self, found: &Found) -> String {
        let path = self.path.display();
        match found {
            Found::Denied(why) => {
                format!("{why}. Check that the app may read and write {path}")
            }
            _ => format!(
                "the settings file is empty or not valid settings, perhaps because something is writing it. Try again in a moment, or mend {path}"
            ),
        }
    }

    /// The settings as they are, and what the file held. A file that does
    /// not parse is answered as unreadable, not as the defaults, and the
    /// next look the watcher takes at a whole file is announced even when
    /// it matches what was announced before. The look and the forgetting
    /// happen under the write lock, so a look of the watcher's cannot fall
    /// between them.
    pub fn load(&self) -> Stored {
        let registry = self.registry.snapshot();
        let _writing = self.writing.lock();
        match self.look(&registry) {
            Found::Whole(settings) => Stored {
                stored: true,
                unreadable: false,
                settings: *settings,
            },
            Found::Missing => Stored {
                stored: false,
                unreadable: false,
                settings: self.defaults(&registry),
            },
            Found::Unreadable | Found::Denied(_) => {
                self.forget_announced();
                Stored {
                    stored: true,
                    unreadable: true,
                    settings: self.defaults(&registry),
                }
            }
        }
    }

    /// Forgets what was last announced, so the next whole file is news.
    fn forget_announced(&self) {
        if let Ok(mut announced) = self.announced.lock() {
            *announced = None;
        }
    }

    /// Tells the windows the file that was there is gone, once.
    fn note_missing(&self) {
        if self.existed.swap(false, Ordering::SeqCst) {
            self.gone.store(true, Ordering::SeqCst);
            self.forget_announced();
            events::emit(&self.sink, SETTINGS_MISSING, &Value::Null);
        }
    }

    /// Only explicit choices persist. Plan leaves the previous preference intact.
    pub(crate) fn remember_policy(
        &self,
        agent: &str,
        policy: crate::conversation_policy::Policy,
    ) -> Result<(), String> {
        if policy != crate::conversation_policy::Policy::Plan {
            self.update(&mut |settings, _| {
                let mut choices = settings.last_chosen.clone();
                choices
                    .entry(agent.to_string())
                    .or_default()
                    .conversation_policy = serde_json::json!(policy).as_str().map(str::to_owned);
                Ok(serde_json::json!({"lastChosen": choices}))
            })?;
        }
        Ok(())
    }

    /// Lays a change over the settings, writes them and announces them.
    /// Answers with the settings as they now are. A file that does not
    /// parse, or that is gone after it was there, is looked at again a few
    /// times; if it still is not whole, nothing is written and the answer
    /// says why.
    pub fn set(&self, change: &Value) -> Result<Settings, String> {
        self.set_between(
            change,
            &mut || std::thread::sleep(BETWEEN_LOOKS),
            &mut || {},
        )
    }

    /// `between` runs before each further look at a file that is not whole,
    /// and `before_move` once the new text is staged and before it is moved
    /// into place.
    fn set_between(
        &self,
        change: &Value,
        between: &mut dyn FnMut(),
        before_move: &mut dyn FnMut(),
    ) -> Result<Settings, String> {
        self.update_between(&mut |_, _| Ok(change.clone()), false, between, before_move)
    }

    /// Like [`set`](Self::set), with the change made from the settings as
    /// they are once the write lock is held, so no other change falls
    /// between reading them and writing. `change` may be called more than
    /// once, each time with the settings as they are then, when the file
    /// changes before the write. `change` is also told whether the settings
    /// are the file's, or the defaults when there is no file. A change that
    /// leaves the settings as they are writes nothing.
    pub fn update(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
    ) -> Result<Settings, String> {
        self.update_between(
            change,
            true,
            &mut || std::thread::sleep(BETWEEN_LOOKS),
            &mut || {},
        )
    }

    /// `unchanged_unwritten` leaves a file that the change would not alter
    /// as it is.
    fn update_between(
        &self,
        change: &mut dyn FnMut(&Settings, bool) -> Result<Value, String>,
        unchanged_unwritten: bool,
        between: &mut dyn FnMut(),
        before_move: &mut dyn FnMut(),
    ) -> Result<Settings, String> {
        let registry = self.registry.snapshot();
        let _writing = self.writing.lock().map_err(|_| "the settings are stuck")?;
        for _ in 0..MOST_LOOKS {
            let (found, seen) = self.look_settled(&registry, between);
            let stored = matches!(found, Found::Whole(_));
            let current = match found {
                Found::Whole(settings) => *settings,
                Found::Missing
                    if self.existed.load(Ordering::SeqCst) || self.gone.load(Ordering::SeqCst) =>
                {
                    self.note_missing();
                    return Err(GONE.into());
                }
                Found::Missing => self.defaults(&registry),
                unreadable => {
                    self.forget_announced();
                    return Err(self.unreadable_reason(&unreadable));
                }
            };
            let change = change(&current, stored)?;
            let next = apply(&registry, &current, &change)?;
            if change.get("accounts").is_some() {
                for (name, account) in &next.accounts.list {
                    if !crate::account_logins::has_nondefault(
                        &self.home,
                        &registry,
                        &account.directories,
                    ) {
                        return Err(format!(
                            "{name} needs at least one login that is not Default’s."
                        ));
                    }
                }
            }
            if current.accounts.list.iter().any(|(name, account)| {
                next.accounts
                    .list
                    .get(name)
                    .is_none_or(|next| next.directories != account.directories)
            }) {
                let accounts = current
                    .accounts
                    .list
                    .iter()
                    .map(|(name, account)| (name.clone(), account.directories.clone()))
                    .collect();
                let sessions =
                    crate::session_store::SessionStore::new(&self.home, Arc::clone(&self.sink));
                crate::account_logins::capture_at(&self.home, &registry, &sessions, &accounts)?;
            }
            if unchanged_unwritten && seen.is_some() && next == current {
                return Ok(next);
            }
            if self.put_in_place(&registry, &next, &seen, before_move)? {
                return Ok(next);
            }
        }
        Err(KEEPS_CHANGING.into())
    }

    /// Adds each workflow that shipped after the file's list was written,
    /// once: to a list that holds no workflow of that name, used or set
    /// aside, and has room for one more. What has been offered is noted,
    /// so a workflow the user deletes stays deleted. A missing file is
    /// noted only, since the defaults hold them all. A file that cannot be
    /// read, or that changes while this looks at it, is left alone and
    /// offered to on the next look.
    pub fn offer_shipped(&self) {
        let registry = self.registry.snapshot();
        let noted = offered_path(&self.home);
        let offered: Vec<String> = std::fs::read_to_string(&noted)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let due: Vec<&str> = OFFERED_LATER
            .into_iter()
            .filter(|name| !offered.iter().any(|done| done == name))
            .collect();
        if due.is_empty() {
            return;
        }
        let Ok(_writing) = self.writing.lock() else {
            return;
        };
        let (found, seen) = self.look_settled(&registry, &mut || std::thread::sleep(BETWEEN_LOOKS));
        match found {
            Found::Whole(settings) => {
                let next = with_shipped(&registry, &settings, &due);
                if next != *settings
                    && !matches!(
                        self.put_in_place(&registry, &next, &seen, &mut || {}),
                        Ok(true)
                    )
                {
                    return;
                }
            }
            Found::Missing => {}
            Found::Unreadable | Found::Denied(_) => return,
        }
        let names: Vec<String> = offered
            .into_iter()
            .chain(due.into_iter().map(str::to_string))
            .collect();
        if let Some(parent) = noted.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&noted, Value::from(names).to_string());
    }

    /// Hands over the settings a window holds, for a file that is not
    /// there: they are written only if the file is still missing once the
    /// write lock is held, and still missing just before they are moved into
    /// place. A file that is there by then, written by an editor that saves
    /// by moving the old file aside, by another window, or put back by hand,
    /// is what stands: it is announced and nothing is written. A file that
    /// is there and cannot be read is left alone too, and the window keeps
    /// what it has. On an install nobody has used yet, a window that names no
    /// harness to run in Chord has made no choice: every one that can does,
    /// and that is written, with a note of it while the window holds nothing
    /// but the defaults, its key chords aside: see [`Store::untouched`].
    /// Answers with what is stored now.
    pub fn hand_over(&self, held: &Value) -> Result<Stored, String> {
        self.hand_over_between(held, &mut || std::thread::sleep(BETWEEN_LOOKS), &mut || {})
    }

    fn hand_over_between(
        &self,
        held: &Value,
        between: &mut dyn FnMut(),
        before_move: &mut dyn FnMut(),
    ) -> Result<Stored, String> {
        let registry = self.registry.snapshot();
        let mut held = handed_over(&registry, held)?;
        // A window names every key chord it has, its defaults too, which only
        // the window knows.
        let only_defaults = Settings {
            keys: BTreeMap::new(),
            ..held.clone()
        } == self.defaults(&registry);
        let _writing = self.writing.lock().map_err(|_| "the settings are stuck")?;
        for _ in 0..MOST_LOOKS {
            let (found, seen) = self.look_settled(&registry, between);
            match found {
                Found::Whole(settings) => {
                    self.announce(&settings);
                    return Ok(Stored {
                        stored: true,
                        unreadable: false,
                        settings: *settings,
                    });
                }
                Found::Unreadable | Found::Denied(_) => {
                    self.forget_announced();
                    return Ok(Stored {
                        stored: true,
                        unreadable: true,
                        settings: self.defaults(&registry),
                    });
                }
                Found::Missing => {}
            }
            let new_install = held.integrated.is_empty() && self.new_install();
            if new_install {
                held.integrated = every_integrated(&registry);
            }
            if self.put_in_place(&registry, &held, &seen, before_move)? {
                if new_install && only_defaults {
                    self.note_untouched();
                }
                return Ok(Stored {
                    stored: true,
                    unreadable: false,
                    settings: held,
                });
            }
        }
        Err(KEEPS_CHANGING.into())
    }

    /// Notes the file just written as a new install's own. Without the note
    /// the settings count as the user's.
    fn note_untouched(&self) {
        let Some(text) = self.whole.lock().ok().and_then(|whole| whole.clone()) else {
            return;
        };
        let hash = crate::carry_files::hash(text.as_bytes());
        let _ = std::fs::write(untouched_path(&self.home), hash);
    }

    /// Writes the settings and moves them into place if the file is still
    /// as `seen` found it, and announces them. Answers false, having written
    /// nothing, when the file changed since: it was edited meanwhile, and
    /// what is there now is to be read again.
    fn put_in_place(
        &self,
        registry: &crate::adapter::Registry,
        next: &Settings,
        seen: &Option<String>,
        before_move: &mut dyn FnMut(),
    ) -> Result<bool, String> {
        let path = target_of(&self.path);
        // Where the file went missing, the last whole one is written over.
        let earlier = seen
            .clone()
            .or_else(|| self.whole.lock().ok().and_then(|whole| whole.clone()));
        let text = render_over(registry, earlier.as_deref(), next);
        let staged = stage(&path, &text)?;
        before_move();
        let _ = std::fs::remove_file(untouched_path(&self.home));
        let now = std::fs::read_to_string(&self.path).ok();
        if now != *seen {
            let _ = std::fs::remove_file(&staged);
            return Ok(false);
        }
        if seen.is_none() {
            if !commit_new(&staged, &path)? {
                return Ok(false);
            }
        } else {
            commit(&staged, &path)?;
        }
        if let Ok(mut whole) = self.whole.lock() {
            *whole = Some(text);
        }
        self.found_there();
        self.announce(next);
        Ok(true)
    }

    fn announce(&self, settings: &Settings) {
        let Ok(mut announced) = self.announced.lock() else {
            return;
        };
        if announced.as_ref() == Some(settings) {
            return;
        }
        if announced.as_ref().is_none_or(|before| {
            before.reviewer != settings.reviewer
                || before.reviewer_automatic != settings.reviewer_automatic
                || before.reviewer_hosted != settings.reviewer_hosted
                || before.accounts.list != settings.accounts.list
                || before.reviewer_services != settings.reviewer_services
        }) {
            self.reviewer_choices.fetch_add(1, Ordering::SeqCst);
        }
        *announced = Some(settings.clone());
        events::emit(&self.sink, SETTINGS_CHANGED, settings);
        drop(announced);
        self.tell_listeners();
    }

    fn tell_listeners(&self) {
        let listeners = self
            .listeners
            .lock()
            .map(|listeners| listeners.clone())
            .unwrap_or_default();
        for (_, listener) in listeners {
            listener();
        }
    }

    /// Reads the file again after something touched it, and announces what
    /// it holds if that is news. A file that does not parse is left alone:
    /// the windows keep what they have, and the next whole file is
    /// announced even when it matches what was last announced. A file that
    /// is missing is looked at again after a moment, since an editor that
    /// saves by moving the old file aside leaves it missing until the new
    /// one is written; if it is still missing, the windows are told it is
    /// gone and hand over what they hold. Each look and what follows from it
    /// happen under the write lock, so what is announced is never older than
    /// a change the store has already announced.
    fn reread(&self) {
        self.reread_between(&mut || std::thread::sleep(BEFORE_GONE));
    }

    /// `wait` runs, with the write lock let go, between a look that finds
    /// the file missing and the look that decides it is gone.
    fn reread_between(&self, wait: &mut dyn FnMut()) {
        if self.reread_once(false) {
            return;
        }
        wait();
        self.reread_once(true);
    }

    /// One look of the watcher's. Answers false when the file was missing
    /// and `last` is false, having told no one.
    fn reread_once(&self, last: bool) -> bool {
        let registry = self.registry.snapshot();
        let Ok(_writing) = self.writing.lock() else {
            return true;
        };
        match self.look(&registry) {
            Found::Whole(settings) => self.announce(&settings),
            Found::Unreadable | Found::Denied(_) => self.forget_announced(),
            Found::Missing if !last => return false,
            Found::Missing => self.note_missing(),
        }
        true
    }

    /// Watches the file for the life of the core. The directory is what is
    /// watched, since a write moves a new file into place and a watch on
    /// the old one would end with it.
    pub fn watch(self: &Arc<Self>) -> Result<(), String> {
        self.watch_between(Backend::Native, || {})
    }

    fn watch_between(
        self: &Arc<Self>,
        backend: Backend,
        before_registration: impl FnOnce(),
    ) -> Result<(), String> {
        let registry = self.registry.snapshot();
        let Some(directory) = self.path.parent() else {
            return Ok(());
        };
        std::fs::create_dir_all(directory)
            .map_err(|e| format!("could not create {}: {e}", directory.display()))?;
        if let Ok(mut announced) = self.announced.lock() {
            *announced = match self.look(&registry) {
                Found::Whole(settings) => Some(*settings),
                Found::Missing => Some(self.defaults(&registry)),
                Found::Unreadable | Found::Denied(_) => None,
            };
        }
        if let Ok(mut announced) = self.styles_announced.lock() {
            *announced = Some(self.styles());
        }
        before_registration();
        let (sender, receiver) = channel::<notify::Result<notify::Event>>();
        let watcher = backend
            .subscribe(directory, RecursiveMode::NonRecursive, move |event| {
                let _ = sender.send(event);
            })
            .map_err(|e| format!("could not watch {}: {e}", directory.display()))?;
        let store = Arc::clone(self);
        std::thread::spawn(move || {
            // The watcher lives on this thread; dropping it would end the watch.
            let _watcher = watcher;
            // Reconcile edits between the initial reads and registration.
            // A missing file needs a second look only if it was there.
            if !store.reread_once(false) && store.existed.load(Ordering::SeqCst) {
                std::thread::sleep(BEFORE_GONE);
                store.reread_once(true);
            }
            store.restyle();
            while let Ok(event) = receiver.recv() {
                // Coalesce the events already queued, then read disk once.
                store.heed(std::iter::once(event).chain(receiver.try_iter()));
            }
        });
        Ok(())
    }

    fn heed(&self, events: impl Iterator<Item = notify::Result<notify::Event>>) {
        let sheet = styles::styles_path(&self.home);
        let mut touched = false;
        let mut restyled = false;
        for event in events {
            touched |= crate::watch::concerns(&event, &self.path);
            restyled |= crate::watch::concerns(&event, &sheet);
        }
        if touched {
            self.reread();
        }
        if restyled {
            self.restyle();
        }
    }
}

#[cfg(test)]
#[path = "settings/newer_tests.rs"]
mod newer_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::testing::Recorder;
    use crate::scratch::Scratch;

    #[test]
    fn default_login_has_its_own_answer_and_login_edits_end_affected_answers() {
        let id = uuid::Uuid::new_v4().to_string();
        let change = |claude: &str, codex: Option<&str>| {
            let mut work = json!({"startId":id,"directories":{"claude-code":claude}});
            if let Some(dir) = codex {
                work["directories"]["codex"] = json!(dir);
            } else {
                work["own"] = json!(["codex"]);
            }
            json!({"accounts":{"list":{"Work":work}}})
        };
        let mut settings = test_apply(&Settings::default(), &change("~/.work", None)).unwrap();
        for bare in [None, Some("codex")] {
            settings = test_apply(
                &settings,
                &json!({"startEdit":{"allow":{"name":"Work","answer":{
                    "from":"/one","to":"/two","account":id,"bare":bare
                }}}}),
            )
            .unwrap();
        }
        let read = test_parse(&render(&settings)).unwrap();
        assert_eq!(read.start_answers.len(), 2);
        let edited = test_apply(&read, &change("~/.other", None)).unwrap();
        assert_eq!(edited.start_answers, read.start_answers[1..]);
        let both = test_apply(&read, &change("~/.work", Some("~/.codex"))).unwrap();
        assert!(both.start_answers.is_empty());
        let mut both = both;
        both.start_answers.push(read.start_answers[0].clone());
        assert!(test_apply(&both, &change("~/.work", None))
            .unwrap()
            .start_answers
            .is_empty());
    }

    #[test]
    fn start_answers_require_the_whole_login_and_follow_the_account_id() {
        let id = uuid::Uuid::new_v4().to_string();
        let work = json!({"directories":{"codex":"~/.work"}});
        let answer = json!({"from":"/one","to":"/two","account":id,"bare":null});
        let edit = json!({"startEdit":{"allow":{"answer":answer,"name":"Work"}}});
        let settings = test_parse(&json!({"accounts":{"list":{"Work":work}}}).to_string()).unwrap();
        let kept = test_apply(&settings, &edit).unwrap();
        assert_eq!(kept.start_answers.len(), 1);
        let mut file = for_file(&kept);
        file["startAnswers"] = json!([answer,answer,null,["/one","/two",null,null],{"from":"/one","to":"/two","bare":null},
            {"from":"/one","to":"/two","account":null},
            {"from":"/one","to":"/two","account":"Work","bare":null},
            {"from":"/one","to":"/two","account":null,"bare":"codex"},
            {"from":"/one","to":"/two","account":id,"bare":"codex"},
            {"from":"/one","to":"/two","account":null,"bare":null,"scope":1}]);
        let read = test_parse(&file.to_string()).unwrap();
        assert_eq!(read.start_answers, kept.start_answers);
        let renamed = test_apply(
            &read,
            &json!({"accounts":{"list":{"Home":file["accounts"]["list"]["Work"]}}}),
        )
        .unwrap();
        assert_eq!(renamed.start_answers, kept.start_answers);
        for change in [
            json!({"accounts":{"list":{"Work":work}}}),
            json!({"startEdit":{"remove":answer}}),
            json!({"startEdit":{"forget":"/one"}}),
            json!({"startEdit":{"forget":"/two"}}),
            json!({"startEdit":{"revoke":{"from":"/one","to":"/two"}}}),
        ] {
            assert!(test_apply(&renamed, &change)
                .unwrap()
                .start_answers
                .is_empty());
        }
        assert!(test_apply(&renamed, &edit).is_err());
        assert!(test_apply(
            &test_apply(&settings, &json!({"askEveryStart":true})).unwrap(),
            &edit
        )
        .is_err());
    }

    #[test]
    fn an_update_keeps_one_registry_snapshot_across_retries_and_writing() {
        let home = Scratch::new("settings-registry-operation");
        let owner = crate::adapter::SharedRegistry::new(crate::adapter::Registry::default());
        let store = Store::with_registry(
            &home,
            Arc::new(crate::events::testing::Recorder::default()),
            owner.clone(),
        );
        std::fs::create_dir_all(store.path.parent().unwrap()).unwrap();
        std::fs::write(&store.path, "{").unwrap();
        let mut next = crate::adapter::Registry::default();
        let manifest = crate::manifest::parse(crate::manifest::tests::FULL, "kestrel").unwrap();
        next.register(Arc::new(crate::manifest_harness::ManifestHarness::new(
            "kestrel.toml",
            manifest,
        )))
        .unwrap();
        let settings = store
            .set_between(
                &json!({"notesOn": false}),
                &mut || {
                    owner.publish(next.clone());
                    std::fs::write(&store.path, r#"{"integrated":["kestrel"]}"#).unwrap();
                },
                &mut || {},
            )
            .unwrap();
        assert!(!settings.integrated.iter().any(|id| id == "kestrel"));
        assert!(!settings.notes_on);
    }

    use serde_json::json;
    use std::time::{Duration, Instant};

    fn home(name: &str) -> Scratch {
        let home = Scratch::new(&format!("settings-{name}"));
        home
    }

    fn changes(recorder: &Recorder) -> Vec<Value> {
        recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == SETTINGS_CHANGED)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    #[test]
    fn a_machine_without_a_file_has_the_defaults_and_says_none_was_stored() {
        let home = home("fresh");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load();
        assert!(!loaded.stored);
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.settings.hooks.everywhere);
    }

    #[test]
    fn a_change_is_written_announced_and_read_back() {
        let home = home("change");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        let next = store
            .set(&json!({ "palette": "amber", "look": "terminal" }))
            .unwrap();
        assert_eq!(next.palette, "amber");
        assert_eq!(next.look, "terminal");
        assert_eq!(
            next.appearance, "system",
            "untouched fields keep their value"
        );

        let loaded = store.load();
        assert!(loaded.stored);
        assert_eq!(loaded.settings, next);

        let announced = changes(&recorder);
        assert_eq!(announced.len(), 1);
        assert_eq!(announced[0]["palette"], "amber");
        assert_eq!(announced[0]["terminalFont"], "system");
    }

    #[test]
    fn the_file_is_camel_cased_json_a_person_can_read() {
        let home = home("shape");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store
            .set(&json!({
                "terminalFont": "jetbrains",
                "keys": { "review": { "key": "g", "shift": false, "alt": false } },
                "hooks": { "everywhere": false, "overrides": { "/p": true } }
            }))
            .unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["terminalFont"], "jetbrains");
        assert_eq!(value["keys"]["review"]["key"], "g");
        assert_eq!(value["hooks"]["overrides"]["/p"], true);
        assert!(text.contains("\n  \""), "indented for reading: {text}");
    }

    #[test]
    fn one_bad_value_refuses_the_whole_change_and_says_which() {
        let home = home("refused");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        let error = store
            .set(&json!({ "palette": "amber", "look": "baroque" }))
            .unwrap_err();
        assert!(error.contains("look"), "{error}");
        assert!(error.contains("modern"), "names what it takes: {error}");
        assert!(!store.load().stored, "nothing was written");
        assert!(changes(&recorder).is_empty());

        let error = store.set(&json!({ "colour": "red" })).unwrap_err();
        assert!(error.contains("colour"), "{error}");
        assert!(store.set(&json!("amber")).is_err());
    }

    #[test]
    fn chords_and_hooks_are_checked_for_shape() {
        let settings = Settings::default();
        assert!(test_apply(
            &settings,
            &json!({ "keys": { "review": { "key": "", "shift": false, "alt": false } } })
        )
        .is_err());
        assert!(test_apply(&settings, &json!({ "keys": { "review": { "key": "g" } } })).is_err());
        assert!(test_apply(&settings, &json!({ "keys": [1, 2] })).is_err());
        assert!(test_apply(&settings, &json!({ "hooks": { "everywhere": "yes" } })).is_err());
        let many: Map<String, Value> = (0..=MOST_CHORDS)
            .map(|n| {
                (
                    format!("a{n}"),
                    json!({ "key": "x", "shift": false, "alt": false }),
                )
            })
            .collect();
        assert!(test_apply(&settings, &json!({ "keys": many })).is_err());
    }

    #[test]
    fn a_sequence_is_kept_and_a_one_step_chord_is_written_as_before() {
        let home = home("sequence");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let sequence = json!({
            "first": { "key": "x", "shift": false, "alt": false, "ctrl": true },
            "then": { "key": "s", "shift": false, "alt": false }
        });
        store
            .set(&json!({ "keys": {
                "send.now": sequence,
                "review": { "key": "g", "shift": false, "alt": false }
            } }))
            .unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["keys"]["send.now"], sequence);
        assert_eq!(
            value["keys"]["review"],
            json!({ "key": "g", "shift": false, "alt": false }),
            "no field a version before sequences lacks: {text}"
        );
        let read = store.load().settings.keys;
        let then = read["send.now"].then.as_ref().unwrap();
        assert!(read["send.now"].ctrl);
        assert_eq!((then.key.as_str(), then.modifier), ("s", false));
    }

    /// The version before sequences reads a chord as a key with Shift and
    /// Alt, and sets aside an entry that is not one, writing it back as the
    /// file held it until a change names its action again. A sequence has
    /// no key of its own, so it is set aside whole rather than read as its
    /// first step.
    #[test]
    fn a_version_that_reads_one_step_sets_a_sequence_aside_whole() {
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct OneStep {
            key: String,
            shift: bool,
            alt: bool,
        }
        let sequence = serde_json::to_value(Chord {
            key: "x".into(),
            shift: false,
            alt: false,
            ctrl: true,
            then: Some(Step {
                key: "s".into(),
                shift: false,
                alt: false,
                modifier: false,
            }),
        })
        .unwrap();
        assert!(serde_json::from_value::<OneStep>(sequence.clone()).is_err());
        let one = json!({ "key": "g", "shift": false, "alt": false });
        assert!(serde_json::from_value::<OneStep>(one.clone()).is_ok());

        // An entry the reader cannot read, the way that version sees a
        // sequence, goes through its saves as the file held it.
        let dir = home("sequence-set-aside");
        let unreadable = json!({ "steps": ["x", "s"] });
        put(
            &dir,
            &json!({ "keys": { "send.now": unreadable, "review": one } }).to_string(),
        );
        let store = Store::new(&dir, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert!(!loaded.keys.contains_key("send.now"));
        assert_eq!(loaded.unread_entries[0].name, "send.now");
        store.set(&json!({ "appearance": "dark" })).unwrap();
        assert_eq!(file_of(&dir)["keys"]["send.now"], unreadable);
        store
            .set(&json!({ "keys": { "review": { "key": "d", "shift": false, "alt": false } } }))
            .unwrap();
        assert_eq!(file_of(&dir)["keys"]["send.now"], unreadable);
        // A change that names the action again replaces it.
        store.set(&json!({ "keys": { "send.now": one } })).unwrap();
        assert_eq!(file_of(&dir)["keys"]["send.now"], one);
    }

    #[test]
    fn a_sequence_is_checked_for_shape() {
        let settings = Settings::default();
        let with = |chord: Value| test_apply(&settings, &json!({ "keys": { "send.now": chord } }));
        assert!(with(json!({
            "first": { "key": "k", "shift": false, "alt": false },
            "then": { "key": "s", "shift": false, "alt": false, "modifier": true }
        }))
        .is_ok());
        let empty = with(json!({
            "first": { "key": "x", "shift": false, "alt": false },
            "then": { "key": "", "shift": false, "alt": false }
        }))
        .unwrap_err();
        assert!(empty.contains("second step"), "{empty}");
        assert!(with(json!({
            "first": { "key": "x", "shift": false, "alt": false }, "then": { "key": "s" }
        }))
        .is_err());
        assert!(with(
            json!({ "first": { "key": "", "shift": false, "alt": false },
            "then": { "key": "s", "shift": false, "alt": false } })
        )
        .is_err());
    }

    #[test]
    fn accounts_name_directories_and_every_choice_names_an_account() {
        let settings = Settings::default();
        let next = test_apply(
            &settings,
            &json!({ "accounts": {
                "list": { "work": { "claude": "~/.claude-work", "codex": "~/.codex-work" }, "lab": { "claude": "/srv/claude" } },
                "everywhere": "work",
                "overrides": { "/home/ada/toy": null, "/home/ada/lab": "lab" }
            } }),
        )
        .unwrap();
        assert_eq!(
            next.accounts.list["work"].directories.of("claude-code"),
            Some("~/.claude-work")
        );
        assert_eq!(next.accounts.list["lab"].directories.of("codex"), None);
        assert_eq!(next.accounts.everywhere.as_deref(), Some("work"));
        assert_eq!(next.accounts.overrides["/home/ada/toy"], None);
        assert_eq!(
            next.accounts.overrides["/home/ada/lab"].as_deref(),
            Some("lab")
        );

        // A choice has to name an account the list holds.
        let error = test_apply(
            &settings,
            &json!({ "accounts": { "list": {}, "everywhere": "work" } }),
        )
        .unwrap_err();
        assert!(error.contains("no account called work"), "{error}");
        assert!(test_apply(
            &settings,
            &json!({ "accounts": { "list": { "work": {} }, "overrides": { "/p": "home" } } }),
        )
        .is_err());
        // A directory is a path, and a name is a few words.
        assert!(test_apply(
            &settings,
            &json!({ "accounts": { "list": { "work": { "claude": "" } } } }),
        )
        .is_err());
        assert!(test_apply(
            &settings,
            &json!({ "accounts": { "list": { "": { "claude": "~/.c" } } } }),
        )
        .is_err());
        assert!(test_apply(&settings, &json!({ "accounts": [] })).is_err());
        // The name the agents' own login goes by is no account's, in any
        // case.
        for own in ["Default", "default", " DEFAULT "] {
            let error = test_apply(
                &settings,
                &json!({ "accounts": { "list": { own: { "claude": "~/.claude-x" } } } }),
            )
            .unwrap_err();
            assert!(
                error.contains("Default is the harnesses' own login"),
                "{error}"
            );
        }

        // Read leniently, a bad value leaves the default, which is no
        // accounts at all.
        let parsed = test_parse(r#"{ "accounts": { "list": {}, "everywhere": "gone" } }"#).unwrap();
        assert!(parsed.accounts.list.is_empty());
        assert_eq!(parsed.accounts.everywhere, None);
        let parsed =
            test_parse(r#"{ "accounts": { "list": { "work": { "claude": "~/.claude-work" } } } }"#)
                .unwrap();
        assert_eq!(parsed.accounts.list.len(), 1);
    }

    #[test]
    fn how_long_a_project_stays_active_is_one_of_a_few_spans() {
        let settings = Settings::default();
        assert_eq!(settings.inactive_after, "week");
        let next = test_apply(&settings, &json!({ "inactiveAfter": "never" })).unwrap();
        assert_eq!(next.inactive_after, "never");
        let error = test_apply(&settings, &json!({ "inactiveAfter": "fortnight" })).unwrap_err();
        assert!(error.contains("day, week, month, never"), "{error}");
        assert_eq!(
            test_parse(r#"{ "inactiveAfter": 7 }"#)
                .unwrap()
                .inactive_after,
            "week"
        );
    }

    #[test]
    fn a_fresh_machine_has_the_default_workflow_and_no_workflow_for_new_sessions() {
        let home = home("workflows-fresh");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load();
        assert!(!loaded.stored);
        let workflows = &loaded.settings.workflows;
        let names: Vec<&str> = workflows.list.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, [workflow::DEFAULT_NAME, workflow::DIRECT_NAME]);
        assert_eq!(workflows.default, None);
        assert!(workflows.overrides.is_empty());
    }

    /// A settings file whose list of workflows a version before Direct
    /// wrote: Build and review alone.
    fn before_direct(home: &Path, list: Value) {
        std::fs::create_dir_all(settings_path(home).parent().unwrap()).unwrap();
        let file = json!({ "look": "terminal", "workflows": { "list": list, "default": null, "overrides": {} } });
        std::fs::write(settings_path(home), file.to_string()).unwrap();
    }

    fn names(store: &Store) -> Vec<String> {
        store
            .load()
            .settings
            .workflows
            .list
            .iter()
            .map(|workflow| workflow.name.clone())
            .collect()
    }

    fn offered(home: &Path) -> Option<Value> {
        std::fs::read_to_string(offered_path(home))
            .ok()
            .map(|text| serde_json::from_str(&text).unwrap())
    }

    #[test]
    fn a_list_from_before_direct_is_offered_it_once() {
        let home = home("offer-direct");
        let shipped = serde_json::to_value(&Workflows::default().list[0]).unwrap();
        before_direct(&home, json!([shipped]));
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        store.offer_shipped();
        assert_eq!(
            names(&store),
            [workflow::DEFAULT_NAME, workflow::DIRECT_NAME]
        );
        assert_eq!(store.load().settings.workflows.default, None);
        assert_eq!(store.load().settings.look, "terminal");
        assert_eq!(offered(&home), Some(json!([workflow::DIRECT_NAME])));
        let told = recorder.events.lock().unwrap().clone();
        assert_eq!(
            told.iter()
                .filter(|(name, _)| name == SETTINGS_CHANGED)
                .count(),
            1
        );

        // Deleted by the user, it stays deleted.
        store
            .set(&json!({ "workflows": { "list": [shipped], "default": null, "overrides": {} } }))
            .unwrap();
        store.offer_shipped();
        assert_eq!(names(&store), [workflow::DEFAULT_NAME]);
    }

    #[test]
    fn a_workflow_of_the_name_already_there_is_kept_as_it_is() {
        let home = home("offer-own-direct");
        let own = json!({
            "name": "direct",
            "orchestrator": { "agent": "claude-code", "model": "opus" },
            "steps": [{ "kind": "work", "name": "Build", "models": [], "parallel": 2 }],
        });
        before_direct(&home, json!([own]));
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let before = std::fs::read_to_string(settings_path(&home)).unwrap();
        store.offer_shipped();
        assert_eq!(
            std::fs::read_to_string(settings_path(&home)).unwrap(),
            before
        );
        assert_eq!(names(&store), ["direct"]);
        assert_eq!(offered(&home), Some(json!([workflow::DIRECT_NAME])));

        // One of the name set aside, unread, counts as there too.
        let aside = self::home("offer-unread-direct");
        before_direct(&aside, json!([{ "name": "Direct", "steps": "not steps" }]));
        let store = Store::new(&aside, Arc::new(Recorder::default()));
        store.offer_shipped();
        let loaded = store.load().settings.workflows;
        assert!(loaded.list.is_empty());
        assert_eq!(loaded.unread[0].name.as_deref(), Some("Direct"));
    }

    #[test]
    fn a_full_list_is_not_offered_more() {
        let home = home("offer-full");
        let full: Vec<Value> = (0..workflow::MOST_WORKFLOWS)
            .map(|at| {
                let mut one = serde_json::to_value(&Workflows::default().list[0]).unwrap();
                one["name"] = json!(format!("Flow {at}"));
                one
            })
            .collect();
        before_direct(&home, Value::from(full));
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store.offer_shipped();
        assert_eq!(names(&store).len(), workflow::MOST_WORKFLOWS);
        assert!(!names(&store)
            .iter()
            .any(|name| name == workflow::DIRECT_NAME));
        assert_eq!(offered(&home), Some(json!([workflow::DIRECT_NAME])));
    }

    #[test]
    fn a_missing_file_is_not_written_and_one_that_cannot_be_read_waits() {
        let home = home("offer-missing");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store.offer_shipped();
        assert!(!settings_path(&home).exists());
        assert_eq!(offered(&home), Some(json!([workflow::DIRECT_NAME])));

        let broken = self::home("offer-unreadable");
        std::fs::create_dir_all(settings_path(&broken).parent().unwrap()).unwrap();
        std::fs::write(settings_path(&broken), "{ not json").unwrap();
        let store = Store::new(&broken, Arc::new(Recorder::default()));
        store.offer_shipped();
        assert_eq!(
            std::fs::read_to_string(settings_path(&broken)).unwrap(),
            "{ not json"
        );
        assert_eq!(offered(&broken), None);
        // Mended, it is offered then.
        let shipped = serde_json::to_value(&Workflows::default().list[0]).unwrap();
        before_direct(&broken, json!([shipped]));
        store.offer_shipped();
        assert_eq!(
            names(&store),
            [workflow::DEFAULT_NAME, workflow::DIRECT_NAME]
        );
    }

    #[test]
    fn a_file_from_before_workflows_loads_and_gets_the_default() {
        let parsed = test_parse(r#"{ "palette": "rose", "accounts": { "list": {} } }"#).unwrap();
        assert_eq!(parsed.palette, "rose");
        assert_eq!(parsed.workflows, Workflows::default());
        let home = home("workflows-old");
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        std::fs::write(settings_path(&home), r#"{ "look": "terminal" }"#).unwrap();
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load();
        assert!(loaded.stored);
        assert_eq!(loaded.settings.workflows, Workflows::default());
        // The next write puts them in the file.
        store.set(&json!({ "palette": "mono" })).unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["workflows"]["default"], Value::Null);
        assert_eq!(
            value["workflows"]["list"][0]["name"],
            workflow::DEFAULT_NAME
        );
        assert_eq!(value["workflows"]["list"][0]["steps"][1]["kind"], "review");
        assert_eq!(value["workflows"]["list"][1]["name"], workflow::DIRECT_NAME);
        assert_eq!(
            value["workflows"]["list"][1]["steps"][0]["models"],
            json!([])
        );
    }

    #[test]
    fn workflows_are_replaced_whole_and_checked_before_anything_is_written() {
        let home = home("workflows-change");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        let next = store
            .set(&json!({ "workflows": {
                "list": [{
                    "name": "Quick",
                    "orchestrator": { "agent": "claude-code", "model": "opus" },
                    "steps": [{ "kind": "work", "name": "Do", "models": [], "parallel": 2 }]
                }],
                "default": null,
                "overrides": { "/p": "Quick" }
            } }))
            .unwrap();
        assert_eq!(next.workflows.list[0].name, "Quick");
        assert_eq!(next.workflows.default, None);
        assert_eq!(store.load().settings, next);

        let error = store
            .set(&json!({ "workflows": { "list": [], "default": "Gone" } }))
            .unwrap_err();
        assert!(error.contains("no workflow called Gone"), "{error}");
        assert!(store.set(&json!({ "workflows": "none" })).is_err());
        assert_eq!(store.load().settings, next, "nothing was written");
        assert_eq!(changes(&recorder).len(), 1);
    }

    #[test]
    fn a_workflow_in_the_file_that_does_not_read_is_set_aside_and_survives_every_write() {
        let home = home("workflows-partly");
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        let mut good = serde_json::to_value(&Workflows::default().list[0]).unwrap();
        good["name"] = json!("Mine");
        let mut bad = good.clone();
        bad["name"] = json!("Hand edited");
        bad["steps"][1]["limit"] = json!(11);
        let file = json!({ "workflows": {
            "list": [bad, good],
            "default": "Hand edited",
            "overrides": { "/p": "Mine", "/q": "Hand edited" }
        } });
        std::fs::write(settings_path(&home), file.to_string()).unwrap();
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings.workflows;
        assert_eq!(loaded.list.len(), 1);
        assert_eq!(loaded.list[0].name, "Mine");
        assert_eq!(loaded.default, None);
        assert_eq!(loaded.unread.len(), 1);
        assert_eq!(loaded.unread[0].name.as_deref(), Some("Hand edited"));

        // An unrelated change writes the file with the entry as it was.
        store.set(&json!({ "palette": "mono" })).unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["workflows"], file["workflows"]);

        // So does a change to the workflows that carries it.
        let mut carried = serde_json::to_value(&loaded).unwrap();
        carried["list"][0]["orchestrator"]["model"] = json!("opus");
        store.set(&json!({ "workflows": carried })).unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["workflows"]["list"][0], bad);
        assert_eq!(
            value["workflows"]["list"][1]["orchestrator"]["model"],
            "opus"
        );
        assert_eq!(value["workflows"]["default"], "Hand edited");

        // Removing it removes it, with the choices that named it.
        carried["unread"] = json!([]);
        store.set(&json!({ "workflows": carried })).unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["workflows"]["list"].as_array().unwrap().len(), 1);
        assert_eq!(value["workflows"]["default"], Value::Null);
        assert_eq!(value["workflows"]["overrides"], json!({ "/p": "Mine" }));

        let parsed = test_parse(r#"{ "workflows": "none" }"#).unwrap();
        assert_eq!(parsed.workflows, Workflows::default());
        let parsed = test_parse(r#"{ "workflows": { "list": [], "default": null } }"#).unwrap();
        assert!(parsed.workflows.list.is_empty());
        assert_eq!(parsed.workflows.default, None);
    }

    #[test]
    fn how_long_a_past_session_stays_listed_is_one_of_a_few_spans() {
        let settings = Settings::default();
        assert_eq!(settings.past_sessions, "forever");
        let next = test_apply(&settings, &json!({ "pastSessions": "week" })).unwrap();
        assert_eq!(next.past_sessions, "week");
        let error = test_apply(&settings, &json!({ "pastSessions": "fortnight" })).unwrap_err();
        assert!(error.contains("forever, month, week, day"), "{error}");
        assert_eq!(
            test_parse(r#"{ "pastSessions": 7 }"#)
                .unwrap()
                .past_sessions,
            "forever"
        );
    }

    #[test]
    fn only_an_agent_that_can_run_integrated_is_taken() {
        let settings = Settings::default();
        assert!(settings.integrated.is_empty());
        let next = test_apply(
            &settings,
            &json!({ "integrated": ["claude-code", "claude-code"] }),
        )
        .unwrap();
        assert_eq!(next.integrated, vec!["claude-code".to_string()]);
        let back = test_apply(&next, &json!({ "integrated": [] })).unwrap();
        assert!(back.integrated.is_empty());
        // Codex runs integrated as its adapter says, and the order is the
        // adapters'.
        let both = test_apply(
            &settings,
            &json!({ "integrated": ["codex", "claude-code"] }),
        )
        .unwrap();
        assert_eq!(
            both.integrated,
            vec!["claude-code".to_string(), "codex".to_string()]
        );
        let error = test_apply(&settings, &json!({ "integrated": ["gemini"] })).unwrap_err();
        assert!(error.contains("only claude-code, codex"), "{error}");
        assert!(test_apply(&settings, &json!({ "integrated": "claude-code" })).is_err());
        assert_eq!(
            test_parse(r#"{ "integrated": ["codex"] }"#)
                .unwrap()
                .integrated,
            vec!["codex".to_string()]
        );
        assert!(test_parse(r#"{ "integrated": ["gemini"] }"#)
            .unwrap()
            .integrated
            .is_empty());
        assert_eq!(
            test_parse(r#"{ "integrated": ["claude-code"] }"#)
                .unwrap()
                .integrated,
            vec!["claude-code".to_string()]
        );
    }

    #[test]
    fn a_span_the_file_holds_that_is_not_used_is_kept_through_saves_and_hand_overs() {
        let dir = home("bad-spans");
        put(
            &dir,
            r#"{ "pastSessions": "fortnight", "inactiveAfter": "fortnight" }"#,
        );
        let store = Store::new(&dir, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert_eq!(loaded.past_sessions, "forever");
        assert_eq!(loaded.inactive_after, "week");
        let fields: Vec<_> = loaded
            .unread_entries
            .iter()
            .map(|u| u.field.as_str())
            .collect();
        assert_eq!(fields, ["inactiveAfter", "pastSessions"]);
        assert!(loaded.unread_entries[0]
            .reason
            .contains("day, week, month, never"));

        store.set(&json!({ "appearance": "dark" })).unwrap();
        let file = file_of(&dir);
        assert_eq!(file["inactiveAfter"], "fortnight");
        assert_eq!(file["pastSessions"], "fortnight");

        // Choosing the span replaces the one the file held.
        store.set(&json!({ "inactiveAfter": "never" })).unwrap();
        let file = file_of(&dir);
        assert_eq!(file["inactiveAfter"], "never");
        assert_eq!(file["pastSessions"], "fortnight");

        let home = home("bad-spans-hand-over");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let mut held = serde_json::to_value(Settings::default()).unwrap();
        held["inactiveAfter"] = json!("fortnight");
        let stored = store.hand_over(&held).unwrap();
        assert_eq!(stored.settings.inactive_after, "week");
        assert!(stored
            .settings
            .unread_entries
            .iter()
            .any(|entry| entry.field == "inactiveAfter" && entry.entry == json!("fortnight")));
        assert_eq!(file_of(&home)["inactiveAfter"], "fortnight");
    }

    #[test]
    fn a_file_is_read_leniently_field_by_field() {
        let settings = test_parse(
            r#"{ "palette": "rose", "look": "baroque", "appearance": 7, "keys": "none", "extra": true }"#,
        )
        .unwrap();
        assert_eq!(settings.palette, "rose");
        assert_eq!(settings.look, "modern");
        assert_eq!(settings.appearance, "system");
        assert!(settings.keys.is_empty());
        assert!(test_parse("not json").is_none());
        assert!(test_parse("[1]").is_none());
    }

    fn dusk() -> Value {
        json!({
            "label": "Dusk",
            "light": { "accent": "#7A4A8C", "surface": "#fff" },
            "dark": { "accent": "#c39ad4", "bg": "#101014" },
            "shape": { "radius": "10px", "pane-pad": "16px" }
        })
    }

    #[test]
    fn a_theme_and_the_palette_naming_it_arrive_in_one_change() {
        let next = test_apply(
            &Settings::default(),
            &json!({ "palette": "dusk", "themes": { "dusk": dusk() } }),
        )
        .unwrap();
        assert_eq!(next.palette, "dusk");
        let theme = &next.themes["dusk"];
        assert_eq!(theme.label, "Dusk");
        assert_eq!(
            theme.light["accent"], "#7a4a8c",
            "colours are kept in lower case"
        );
        assert_eq!(theme.dark["bg"], "#101014");
        assert_eq!(theme.shape["radius"], "10px");
    }

    #[test]
    fn a_palette_names_a_theme_the_settings_hold_or_one_the_app_has() {
        let error = test_apply(&Settings::default(), &json!({ "palette": "dusk" })).unwrap_err();
        assert!(error.contains("palette is one of teal"), "{error}");
        let with = test_apply(
            &Settings::default(),
            &json!({ "themes": { "dusk": dusk() } }),
        )
        .unwrap();
        assert!(test_apply(&with, &json!({ "palette": "dusk" })).is_ok());
        let error = test_apply(&with, &json!({ "palette": "night" })).unwrap_err();
        assert!(error.contains("dusk"), "names the themes too: {error}");
    }

    #[test]
    fn taking_away_the_theme_in_use_goes_back_to_the_default_palette() {
        let with = test_apply(
            &Settings::default(),
            &json!({ "palette": "dusk", "themes": { "dusk": dusk() } }),
        )
        .unwrap();
        let without = test_apply(&with, &json!({ "themes": {} })).unwrap();
        assert!(without.themes.is_empty());
        assert_eq!(without.palette, "teal");
    }

    #[test]
    fn a_theme_sets_only_the_tokens_it_may_and_only_in_their_form() {
        let bad = |theme: Value| {
            test_apply(
                &Settings::default(),
                &json!({ "themes": { "dusk": theme } }),
            )
            .unwrap_err()
        };
        assert!(bad(json!({ "light": { "font": "#fff" } })).contains("not a colour a theme sets"));
        assert!(bad(json!({ "light": { "accent": "red" } })).contains("hex colour"));
        assert!(bad(json!({ "light": { "accent": "#12345" } })).contains("hex colour"));
        assert!(bad(json!({ "dark": { "accent": "#fff; }" } })).contains("hex colour"));
        assert!(bad(json!({ "light": { "accent": "url(x)" } })).contains("hex colour"));
        assert!(bad(json!({ "shape": { "radius": "100px" } })).contains("up to 16px"));
        assert!(bad(json!({ "shape": { "radius": "4em" } })).contains("whole pixels"));
        assert!(bad(json!({ "shape": { "margin": "4px" } })).contains("not a measure"));
        assert!(bad(json!({ "label": "" })).contains("label"));
        assert!(bad(json!({ "css": "body{}" })).contains("not css"));
        assert!(bad(json!("#fff")).contains("table"));
    }

    #[test]
    fn a_theme_s_name_is_one_the_page_can_carry() {
        assert!(is_theme_name("dusk"));
        assert!(is_theme_name("solar-2"));
        for name in [
            "",
            "Dusk",
            "2dusk",
            "dusk night",
            "dusk\"]",
            "teal",
            "a".repeat(33).as_str(),
        ] {
            assert!(!is_theme_name(name), "{name:?}");
        }
        let error = test_apply(
            &Settings::default(),
            &json!({ "themes": { "teal": dusk() } }),
        )
        .unwrap_err();
        assert!(error.contains("not a theme's name"), "{error}");
    }

    fn lagoon() -> Value {
        json!({
            "dots": [{ "hue": 192, "chroma": 0.9 }, { "hue": 252, "chroma": 0.8 }],
            "harmony": "free",
            "strength": 0.6,
            "grain": 0.25
        })
    }

    #[test]
    fn a_palette_and_a_theme_each_keep_a_background_with_every_field_filled_in() {
        let next = test_apply(
            &Settings::default(),
            &json!({
                "themes": { "dusk": dusk() },
                "backgrounds": {
                    "teal": lagoon(),
                    "dusk": { "dots": [{ "hue": 10.5, "chroma": 0 }] }
                }
            }),
        )
        .unwrap();
        assert_eq!(next.backgrounds["teal"], lagoon());
        assert_eq!(
            next.backgrounds["dusk"],
            json!({
                "dots": [{ "hue": 10.5, "chroma": 0 }],
                "harmony": "free",
                "strength": 0.6,
                "grain": 0.25
            })
        );
        let text = serde_json::to_string(&next).unwrap();
        assert_eq!(test_parse(&text).unwrap().backgrounds, next.backgrounds);
    }

    #[test]
    fn a_background_takes_only_what_it_may_and_says_why() {
        let bad = |background: Value| {
            test_apply(
                &Settings::default(),
                &json!({ "backgrounds": { "teal": background } }),
            )
            .unwrap_err()
        };
        assert!(bad(json!("blue")).contains("table of dots"));
        assert!(bad(json!({ "dots": [] })).contains("one to 3 dots"));
        assert!(
            bad(json!({ "dots": [{ "hue": 360, "chroma": 1 }] })).contains("hue from 0 up to 360")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1.5 }] })).contains("chroma from 0 to 1")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1, "light": 2 }] })).contains("a dot is")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1 }], "colour": 1 })).contains("not colour")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1 }], "harmony": "tetrad" }))
                .contains("harmony is one of")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1 }], "harmony": "triad" }))
                .contains("triad harmony holds 3 dots")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1 }], "strength": 0.05 }))
                .contains("strength is from 0.1 to 1")
        );
        assert!(
            bad(json!({ "dots": [{ "hue": 1, "chroma": 1 }], "grain": -1 }))
                .contains("grain is from 0 to 1")
        );
        let error = test_apply(
            &Settings::default(),
            &json!({ "backgrounds": { "Not A Name": lagoon() } }),
        )
        .unwrap_err();
        assert!(
            error.contains("not a palette's or a theme's name"),
            "{error}"
        );
    }

    #[test]
    fn a_file_keeps_the_backgrounds_that_read_and_sets_the_rest_aside() {
        let settings = test_parse(
            r#"{ "backgrounds": { "teal": { "dots": [{ "hue": 30, "chroma": 1 }] }, "rose": { "dots": "pink" } } }"#,
        )
        .unwrap();
        assert_eq!(settings.backgrounds.keys().collect::<Vec<_>>(), ["teal"]);
        let set_aside = &settings.unread_entries[0];
        assert_eq!(
            (set_aside.field.as_str(), set_aside.name.as_str()),
            ("backgrounds", "rose")
        );
        assert_eq!(set_aside.entry, json!({ "dots": "pink" }));
        // Writing the backgrounds again mends the entry it names.
        let next = test_apply(
            &settings,
            &json!({ "backgrounds": { "teal": lagoon(), "rose": lagoon() } }),
        )
        .unwrap();
        assert!(next.unread_entries.is_empty());
        // A file from before backgrounds has none.
        assert!(test_parse(r#"{ "palette": "rose" }"#)
            .unwrap()
            .backgrounds
            .is_empty());
    }

    #[test]
    fn the_cards_share_is_kept_beside_the_backgrounds_by_palette_or_theme() {
        let next = test_apply(
            &Settings::default(),
            &json!({
                "themes": { "dusk": dusk() },
                "backgrounds": { "teal": lagoon(), "dusk": lagoon() },
                "cards": { "teal": 0.25, "dusk": 0 }
            }),
        )
        .unwrap();
        assert_eq!(next.cards["teal"], json!(0.25));
        assert_eq!(next.cards["dusk"], json!(0));
        // The background itself is untouched by it.
        assert_eq!(next.backgrounds["teal"], lagoon());
        let text = serde_json::to_string(&next).unwrap();
        assert_eq!(test_parse(&text).unwrap().cards, next.cards);
        // A file from before has none.
        assert!(test_parse(r#"{ "palette": "rose" }"#)
            .unwrap()
            .cards
            .is_empty());
    }

    #[test]
    fn a_cards_share_takes_only_what_it_may_and_says_why() {
        let bad = |cards: Value| {
            test_apply(&Settings::default(), &json!({ "cards": cards })).unwrap_err()
        };
        assert!(bad(json!([0.1])).contains("table of shares"));
        assert!(bad(json!({ "teal": 0.3 })).contains("from 0 to 0.25"));
        assert!(bad(json!({ "teal": -0.1 })).contains("from 0 to 0.25"));
        assert!(bad(json!({ "teal": "some" })).contains("from 0 to 0.25"));
        assert!(bad(json!({ "Not A Name": 0.1 })).contains("not a palette's or a theme's name"));
    }

    #[test]
    fn a_file_keeps_the_cards_shares_that_read_and_sets_the_rest_aside() {
        let settings = test_parse(r#"{ "cards": { "teal": 0.2, "rose": 0.9 } }"#).unwrap();
        assert_eq!(settings.cards.keys().collect::<Vec<_>>(), ["teal"]);
        let set_aside = &settings.unread_entries[0];
        assert_eq!(
            (set_aside.field.as_str(), set_aside.name.as_str()),
            ("cards", "rose")
        );
        assert_eq!(set_aside.entry, json!(0.9));
        let next =
            test_apply(&settings, &json!({ "cards": { "teal": 0.2, "rose": 0.1 } })).unwrap();
        assert!(next.unread_entries.is_empty());
    }

    #[test]
    fn a_version_without_cards_keeps_them_in_the_file_and_the_background_whole() {
        // Read as a field that is not a setting, the shares are written back
        // as they stood and the background beside them still reads.
        let mut fields: Map<String, Value> = serde_json::from_value(json!({
            "backgrounds": { "teal": lagoon() },
            "cards": { "teal": 0.2 }
        }))
        .unwrap();
        let shares = fields.remove("cards").unwrap();
        fields.insert("cardsFromALaterVersion".into(), shares.clone());
        let settings = test_parse(&Value::Object(fields).to_string()).unwrap();
        assert_eq!(settings.backgrounds["teal"], lagoon());
        let kept = settings
            .unread_entries
            .iter()
            .find(|entry| entry.field == "cardsFromALaterVersion")
            .unwrap();
        assert_eq!(kept.entry, shares);
    }

    #[test]
    fn a_theme_without_a_label_is_called_by_its_name() {
        let next = test_apply(
            &Settings::default(),
            &json!({ "themes": { "dusk": { "light": { "accent": "#123456" } } } }),
        )
        .unwrap();
        assert_eq!(next.themes["dusk"].label, "dusk");
        assert!(next.themes["dusk"].dark.is_empty());
    }

    #[test]
    fn a_file_keeps_the_themes_that_read_and_leaves_out_the_rest() {
        let settings = test_parse(
            r##"{
                "palette": "dusk",
                "themes": {
                    "dusk": { "label": "Dusk", "light": { "accent": "#7a4a8c" } },
                    "broken": { "light": { "accent": "red" } },
                    "Bad Name": {}
                }
            }"##,
        )
        .unwrap();
        assert_eq!(settings.themes.keys().collect::<Vec<_>>(), ["dusk"]);
        assert_eq!(
            settings.palette, "dusk",
            "the palette is read after the themes"
        );
        let settings = test_parse(
            r#"{ "palette": "broken", "themes": { "broken": { "light": { "accent": "red" } } } }"#,
        )
        .unwrap();
        assert_eq!(settings.palette, "teal");
    }

    fn put(home: &Path, text: &str) {
        std::fs::create_dir_all(settings_path(home).parent().unwrap()).unwrap();
        std::fs::write(settings_path(home), text).unwrap();
    }

    fn whole_text() -> String {
        render(&Settings {
            palette: "rose".into(),
            look: "terminal".into(),
            ..Settings::default()
        })
    }

    #[test]
    fn the_file_is_missing_whole_or_unreadable_and_a_read_says_which() {
        let home = home("three-states");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        assert_eq!(store.look(&store.registry.snapshot()), Found::Missing);
        let loaded = store.load();
        assert!(!loaded.stored && !loaded.unreadable);

        put(&home, &whole_text());
        assert!(
            matches!(store.look(&store.registry.snapshot()), Found::Whole(s) if s.palette == "rose")
        );
        let loaded = store.load();
        assert!(loaded.stored && !loaded.unreadable);
        assert_eq!(loaded.settings.palette, "rose");

        for broken in ["", "   \n", "{ half", "[]", "null"] {
            put(&home, broken);
            assert_eq!(
                store.look(&store.registry.snapshot()),
                Found::Unreadable,
                "{broken:?}"
            );
            let loaded = store.load();
            assert!(loaded.stored && loaded.unreadable, "{broken:?}");
        }
    }

    #[test]
    fn an_empty_object_is_whole_and_a_file_with_one_bad_workflow_still_loads() {
        let home = home("lenient-whole");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        put(&home, "{}");
        assert!(matches!(
            store.look(&store.registry.snapshot()),
            Found::Whole(_)
        ));
        put(
            &home,
            r#"{ "palette": "mono", "workflows": { "list": [ { "name": "" } ], "default": null, "overrides": {} } }"#,
        );
        let loaded = store.load();
        assert!(!loaded.unreadable);
        assert_eq!(loaded.settings.palette, "mono");
    }

    #[test]
    fn a_save_against_an_empty_or_cut_short_file_is_refused_and_leaves_it_alone() {
        for (name, broken) in [("empty", ""), ("cut", "{ \"palette\": \"ro")] {
            let home = home(&format!("refused-{name}"));
            put(&home, broken);
            let recorder = Arc::new(Recorder::default());
            let store = Store::new(&home, recorder.clone());
            let mut looks = 0;
            let error = store
                .set_between(
                    &json!({ "appearance": "dark" }),
                    &mut || looks += 1,
                    &mut || {},
                )
                .unwrap_err();
            assert!(error.contains("empty or not valid settings"), "{error}");
            assert!(
                !error.contains("saved"),
                "the window says the change was not saved: {error}"
            );
            assert_eq!(looks, MOST_LOOKS - 1, "it looked again before refusing");
            assert_eq!(
                std::fs::read_to_string(settings_path(&home)).unwrap(),
                broken,
                "the file is untouched"
            );
            assert!(changes(&recorder).is_empty());
        }
    }

    #[test]
    fn a_save_that_finds_the_file_whole_on_the_second_look_builds_on_it() {
        let home = home("second-look");
        put(&home, "");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let whole = whole_text();
        let mut looks = 0;
        let next = store
            .set_between(
                &json!({ "appearance": "dark" }),
                &mut || {
                    looks += 1;
                    put(&home, &whole);
                },
                &mut || {},
            )
            .unwrap();
        assert_eq!(looks, 1);
        assert_eq!(next.appearance, "dark");
        assert_eq!(next.palette, "rose", "the other settings are kept");
        assert_eq!(next.look, "terminal");
        let loaded = store.load().settings;
        assert_eq!(loaded.palette, "rose");
        assert_eq!(loaded.appearance, "dark");
    }

    #[test]
    fn a_missing_file_is_built_on_as_the_defaults() {
        let home = home("save-missing");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let next = store.set(&json!({ "appearance": "dark" })).unwrap();
        assert_eq!(next.palette, Settings::default().palette);
        assert!(store.load().stored);
    }

    #[test]
    fn a_reader_never_sees_the_cores_own_write_half_done() {
        let home = home("whole-writes");
        let path = settings_path(&home);
        let short = format!("{{ \"padding\": \"{}\" }}\n", "x".repeat(10));
        let long = format!("{{ \"padding\": \"{}\" }}\n", "x".repeat(8_000_000));
        write(&path, &short).unwrap();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader = {
            let done = Arc::clone(&done);
            let path = path.clone();
            std::thread::spawn(move || {
                let mut reads = 0;
                while !done.load(std::sync::atomic::Ordering::SeqCst) {
                    let text = std::fs::read_to_string(&path).expect("the file is always there");
                    assert!(
                        test_parse(&text).is_some(),
                        "half a file of {} bytes",
                        text.len()
                    );
                    reads += 1;
                }
                reads
            })
        };
        for n in 0..40 {
            write(&path, if n % 2 == 0 { &long } else { &short }).unwrap();
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(reader.join().unwrap() > 0);
    }

    #[test]
    fn a_whole_file_after_an_unreadable_look_is_announced_even_when_it_matches_what_was() {
        let home = home("read-unreadable");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        put(&home, &whole_text());
        let settings = match store.look(&store.registry.snapshot()) {
            Found::Whole(s) => s,
            other => panic!("{other:?}"),
        };
        store.announce(&settings);
        let before = changes(&recorder).len();
        put(&home, "");
        assert!(store.load().unreadable);
        put(&home, &whole_text());
        store.reread();
        assert_eq!(changes(&recorder).len(), before + 1);
    }

    #[test]
    fn the_user_s_styles_are_off_until_turned_on() {
        assert!(!Settings::default().user_styles);
        let next = test_apply(&Settings::default(), &json!({ "userStyles": true })).unwrap();
        assert!(next.user_styles);
        assert!(test_apply(&next, &json!({ "userStyles": "yes" })).is_err());
    }

    #[test]
    fn a_figure_to_compact_at_is_kept_apart_from_none_and_from_no_choice() {
        let defaults = Settings::default();
        assert_eq!(defaults.own_compact_at, None);
        assert_eq!(defaults.started_compact_at, None);
        // A file from before has neither, and one written before with no
        // choice made holds null for each.
        let before = test_parse(r#"{ "chime": true }"#).unwrap();
        assert_eq!(before.own_compact_at, None);
        assert_eq!(before.started_compact_at, None);
        let nulls = test_parse(r#"{ "ownCompactAt": null, "startedCompactAt": null }"#).unwrap();
        assert_eq!(nulls.started_compact_at, None);
        assert!(nulls.unread_entries.is_empty());
        // No choice made is written as null, and stays one.
        assert!(render(&defaults).contains(r#""startedCompactAt": null"#));
        assert_eq!(
            test_parse(&render(&defaults)).unwrap().started_compact_at,
            None
        );
        // A figure the user sets is kept.
        let set = test_apply(&defaults, &json!({ "startedCompactAt": 200_000 })).unwrap();
        assert_eq!(
            test_parse(&render(&set)).unwrap().started_compact_at,
            Some(CompactAt::Tokens(200_000))
        );
        // The harness's own limit is a choice of its own, written as "none"
        // and read back as one, never as no choice.
        let none = test_apply(
            &set,
            &json!({ "ownCompactAt": 400_000, "startedCompactAt": "none" }),
        )
        .unwrap();
        assert_eq!(none.own_compact_at, Some(CompactAt::Tokens(400_000)));
        assert_eq!(none.started_compact_at, Some(CompactAt::Harness));
        let text = render(&none);
        assert!(text.contains(r#""startedCompactAt": "none""#), "{text}");
        let read = test_parse(&text).unwrap();
        assert_eq!(read.own_compact_at, Some(CompactAt::Tokens(400_000)));
        assert_eq!(read.started_compact_at, Some(CompactAt::Harness));
        assert!(read.unread_entries.is_empty());
        // Null takes the choice back.
        let cleared = test_apply(&none, &json!({ "startedCompactAt": null })).unwrap();
        assert_eq!(cleared.started_compact_at, None);
        // The window is sent each as the file holds it.
        let sent = serde_json::to_value(&none).unwrap();
        assert_eq!(sent["startedCompactAt"], json!("none"));
        assert_eq!(sent["ownCompactAt"], json!(400_000));
        // The ends of the range are taken; past them, a fraction, a string
        // other than "none" or another value is not.
        for tokens in [FEWEST_COMPACT_AT, MOST_COMPACT_AT] {
            assert!(test_apply(&defaults, &json!({ "ownCompactAt": tokens })).is_ok());
        }
        for odd in [
            json!(99_999),
            json!(1_000_001),
            json!(150_000.5),
            json!(-150_000),
            json!("150000"),
            json!("None"),
            json!(false),
        ] {
            let refused = test_apply(&defaults, &json!({ "startedCompactAt": odd })).unwrap_err();
            assert!(refused.contains("100000 to 1000000"), "{refused}");
        }
        // A figure in the file that does not fit is no choice, kept as
        // written.
        let odd = test_parse(r#"{ "startedCompactAt": 50000 }"#).unwrap();
        assert_eq!(odd.started_compact_at, None);
        assert_eq!(odd.unread_entries[0].field, "startedCompactAt");
        assert!(render(&odd).contains(r#""startedCompactAt": 50000"#));
    }

    #[test]
    fn hints_shown_only_grow_and_the_switch_is_unchosen_at_first() {
        let defaults = Settings::default();
        assert_eq!(defaults.hints, None);
        let plain = serde_json::to_value(&defaults).unwrap();
        assert!(plain.get("hints").is_none() && plain.get("hintsShown").is_none());
        let one = test_apply(&defaults, &json!({ "hintsShown": ["team"] })).unwrap();
        let two = test_apply(&one, &json!({ "hintsShown": ["browser"] })).unwrap();
        let none = test_apply(&two, &json!({ "hintsShown": [], "hints": false })).unwrap();
        assert_eq!(none.hints_shown.len(), 2);
        assert_eq!(none.hints, Some(false));
        let read = test_parse(&serde_json::to_string(&none).unwrap()).unwrap();
        assert_eq!(
            (read.hints, read.hints_shown),
            (none.hints, none.hints_shown)
        );
        for odd in [json!("team"), json!([1]), json!([""]), json!(["a b"])] {
            assert!(test_apply(&defaults, &json!({ "hintsShown": odd })).is_err());
        }
        assert!(test_apply(&defaults, &json!({ "hints": 1 })).is_err());
    }

    #[test]
    fn word_wrap_is_off_until_turned_on() {
        let defaults = Settings::default();
        assert!(!defaults.word_wrap);
        let next = test_apply(&defaults, &json!({ "wordWrap": true })).unwrap();
        assert!(next.word_wrap);
        assert!(test_apply(&next, &json!({ "wordWrap": "yes" })).is_err());
        assert!(test_parse(r#"{ "wordWrap": true }"#).unwrap().word_wrap);
        assert!(!test_parse(r#"{ "chime": true }"#).unwrap().word_wrap);
        let odd = test_parse(r#"{ "wordWrap": 1 }"#).unwrap();
        assert!(!odd.word_wrap);
        assert_eq!(odd.unread_entries[0].field, "wordWrap");
    }

    #[test]
    fn compact_mode_is_off_until_turned_on() {
        let defaults = Settings::default();
        assert!(!defaults.compact);
        let next = test_apply(&defaults, &json!({ "compact": true })).unwrap();
        assert!(next.compact);
        assert!(test_apply(&next, &json!({ "compact": "yes" })).is_err());
        assert!(test_parse(r#"{ "compact": true }"#).unwrap().compact);
        // A file from before the setting reads as off, and a value that is
        // not one is set aside and kept as written.
        assert!(!test_parse(r#"{ "chime": true }"#).unwrap().compact);
        let odd = test_parse(r#"{ "compact": "yes" }"#).unwrap();
        assert!(!odd.compact);
        assert_eq!(odd.unread_entries[0].field, "compact");
    }

    #[test]
    fn going_on_after_a_usage_limit_is_off_until_chosen() {
        let defaults = Settings::default();
        assert!(!defaults.auto_resume);
        let next = test_apply(&defaults, &json!({ "autoResume": true })).unwrap();
        assert!(next.auto_resume);
        assert!(test_apply(&next, &json!({ "autoResume": "yes" })).is_err());
        assert!(test_parse(r#"{ "autoResume": true }"#).unwrap().auto_resume);
        assert!(!test_parse(r#"{ "chime": true }"#).unwrap().auto_resume);
        let odd = test_parse(r#"{ "autoResume": 1 }"#).unwrap();
        assert!(!odd.auto_resume);
        assert_eq!(odd.unread_entries[0].field, "autoResume");
    }

    #[test]
    fn a_full_native_table_and_policy_only_choices_survive_repeated_writes() {
        let home = home("full-choices");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        use crate::conversation_policy::Policy;
        store.remember_policy("added", Policy::Auto).unwrap();
        let mut table: Map<_, _> = (0..MOST_CHOSEN)
            .map(|i| (format!("h{i}"), json!({"model":"m"})))
            .collect();
        for policy in [Policy::AcceptEdits, Policy::Auto] {
            store.set(&json!({"lastChosen":table})).unwrap();
            store.remember_policy("added", policy).unwrap();
            let kept = store.load().settings.last_chosen;
            assert_eq!(kept.len(), MOST_CHOSEN + 1);
            assert_eq!(kept["added"].policy(), Some(policy));
        }
        table.insert("extra".into(), json!({"model":"m"}));
        assert!(store.set(&json!({"lastChosen":table})).is_err());
        for invalid in ["", "auto\n", "\u{0}auto"] {
            assert!(test_last_chosen(&json!({"added":{"conversationPolicy":invalid}})).is_err());
        }
    }

    #[test]
    fn conversation_policy_preferences_round_trip_separately_from_native_choices() {
        use crate::conversation_policy::{Policy::*, Selection};
        let home = home("conversation-policies");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store.set(&json!({"lastChosen":{"added":{"model":"m"},"other":{"conversationPolicy":"future"},"codex":{"mode":"auto"}}})).unwrap();
        let initial = |agent: &str| {
            Selection::default()
                .resolve(store.load().settings.last_chosen[agent].policy(), false)
                .effective
        };
        for agent in ["added", "other", "codex"] {
            assert_eq!(initial(agent), AskFirst);
        }
        for policy in [Auto, AllowInProject, AcceptEdits, AskFirst] {
            store.remember_policy("added", policy).unwrap();
            store.remember_policy("added", Plan).unwrap();
            assert_eq!(initial("added"), policy);
            let settings = store.load().settings;
            assert_eq!(settings.last_chosen["added"].model.as_deref(), Some("m"));
            assert!(settings.last_chosen["added"].mode.is_none());
            assert_eq!(initial("other"), AskFirst);
            assert_eq!(settings.last_chosen["codex"].mode.as_deref(), Some("auto"));
        }
    }

    #[test]
    fn the_last_choices_are_kept_by_agent_and_a_file_from_before_has_none() {
        let defaults = Settings::default();
        assert!(defaults.last_chosen.is_empty());
        let next = test_apply(
            &defaults,
            &json!({ "lastChosen": { "claude-code": { "model": "opus", "mode": "acceptEdits" } } }),
        )
        .unwrap();
        let kept = &next.last_chosen["claude-code"];
        assert_eq!(kept.model.as_deref(), Some("opus"));
        assert_eq!(kept.effort, None);
        assert_eq!(kept.mode.as_deref(), Some("acceptEdits"));
        // Written as chosen, with nothing for what was not.
        let written: Value = serde_json::from_str(&render(&next)).unwrap();
        assert_eq!(
            written["lastChosen"],
            json!({ "claude-code": { "model": "opus", "mode": "acceptEdits" } })
        );
        assert!(test_apply(&next, &json!({ "lastChosen": { "codex": { "model": 5 } } })).is_err());
        assert!(test_apply(&next, &json!({ "lastChosen": ["opus"] })).is_err());
        // A mode a new session is not begun in is refused, whoever wrote it.
        for (agent, mode) in [
            ("claude-code", "plan"),
            ("claude-code", "bypassPermissions"),
            ("codex", "full-access"),
            ("later", "auto"),
        ] {
            assert!(
                test_apply(&next, &json!({ "lastChosen": { agent: { "mode": mode } } })).is_err(),
                "{agent} {mode}"
            );
        }
        let refused =
            test_parse(r#"{ "lastChosen": { "claude-code": { "mode": "bypassPermissions" } } }"#)
                .unwrap();
        assert!(refused.last_chosen.is_empty());
        assert!(test_apply(
            &next,
            &json!({ "lastChosen": { "codex": { "mode": "read-only" } } })
        )
        .is_ok());
        // Codex's Auto review is kept as Auto with its reviewer beside it,
        // and both shapes read.
        let reviewed = test_apply(
            &next,
            &json!({ "lastChosen": { "codex": { "mode": "auto", "reviewer": "auto_review" } } }),
        )
        .unwrap();
        let kept = &reviewed.last_chosen["codex"];
        assert_eq!(kept.mode.as_deref(), Some("auto"));
        assert_eq!(kept.reviewer.as_deref(), Some("auto_review"));
        let written: Value = serde_json::from_str(&render(&reviewed)).unwrap();
        assert_eq!(
            written["lastChosen"]["codex"],
            json!({ "mode": "auto", "reviewer": "auto_review" })
        );
        let plain = test_apply(
            &next,
            &json!({ "lastChosen": { "codex": { "mode": "auto" } } }),
        )
        .unwrap();
        assert_eq!(plain.last_chosen["codex"].reviewer, None);
        // The version before checks a kept mode as this does, and so
        // begins what this one writes in Auto rather than setting every
        // choice aside.
        let before = |agent: &str, mode: &str| match agent {
            "claude-code" => matches!(mode, "default" | "dontAsk" | "acceptEdits" | "auto"),
            "codex" => matches!(mode, "read-only" | "auto"),
            _ => false,
        };
        let mode = written["lastChosen"]["codex"]["mode"].as_str().unwrap();
        assert!(before("codex", mode));
        assert!(test_apply(
            &next,
            &json!({ "lastChosen": { "codex": { "mode": "auto-review" } } })
        )
        .is_err());
        assert!(test_apply(
            &next,
            &json!({ "lastChosen": { "codex": { "mode": "a\nb" } } })
        )
        .is_err());
        // A file from before has none, and one that does not read is kept
        // as written.
        assert!(test_parse(r#"{ "chime": true }"#)
            .unwrap()
            .last_chosen
            .is_empty());
        let unread = test_parse(r#"{ "lastChosen": "opus" }"#).unwrap();
        assert!(unread.last_chosen.is_empty());
        assert_eq!(unread.unread_entries[0].field, "lastChosen");
        let written: Value = serde_json::from_str(&render(&unread)).unwrap();
        assert_eq!(written["lastChosen"], "opus");
    }

    /// A settings file as a version before teams wrote it: the shipped
    /// workflows, one of the user's own on Codex with its own limit, one
    /// that does not read, a default and the projects' choices.
    fn before_teams() -> Value {
        json!({
            "look": "terminal",
            "chime": true,
            "workflows": {
                "list": [
                    {
                        "name": "Build and review",
                        "orchestrator": { "agent": "claude-code", "model": "fable" },
                        "steps": [
                            { "kind": "work", "name": "Work", "models": [{ "agent": "claude-code", "model": "sonnet" }], "parallel": 1 },
                            { "kind": "review", "name": "Review", "models": [{ "agent": "claude-code", "model": "opus" }], "reviewerApproves": true, "orchestratorAgrees": true, "backTo": "Work", "limit": 3 }
                        ]
                    },
                    {
                        "name": "Careful",
                        "orchestrator": { "agent": "codex", "model": "gpt-5.5" },
                        "steps": [
                            { "kind": "work", "name": "Build", "models": [{ "agent": "codex", "model": "gpt-5.5" }], "parallel": 2 },
                            { "kind": "review", "name": "Look", "models": [{ "agent": "claude-code", "model": "opus" }], "reviewerApproves": true, "orchestratorAgrees": false, "backTo": "Build", "limit": 5 }
                        ],
                        "startOnly": false
                    },
                    { "name": "Odd", "steps": "none" },
                    {
                        "name": "Direct",
                        "orchestrator": { "agent": "claude-code", "model": "fable" },
                        "steps": [{ "kind": "work", "name": "Work", "models": [], "parallel": 8 }]
                    }
                ],
                "default": "Careful",
                "overrides": { "/Users/someone/site": "Direct", "/Users/someone/notes": null }
            }
        })
    }

    fn team_names(settings: &Settings) -> Vec<&str> {
        settings
            .teams
            .iter()
            .flatten()
            .map(|team| team.name.as_str())
            .collect()
    }

    #[test]
    fn a_file_with_no_teams_is_read_and_written_without_them() {
        let file = before_teams();
        let read = test_parse(&file.to_string()).unwrap();
        assert_eq!(read.teams, None);
        let written: Value = serde_json::from_str(&render(&read)).unwrap();
        assert!(written.get("teams").is_none(), "{written}");
        assert_eq!(written["workflows"], file["workflows"]);
        assert_eq!(written["look"], json!("terminal"));
        assert_eq!(test_parse(&render(&read)).unwrap(), read);
        assert_eq!(Settings::default().teams, None);
        let fresh: Value = serde_json::from_str(&render(&Settings::default())).unwrap();
        assert!(fresh.get("teams").is_none(), "{fresh}");
    }

    #[test]
    fn a_file_with_teams_keeps_them_as_written() {
        let mut file = before_teams();
        file["teams"] = json!([]);
        let read = test_parse(&file.to_string()).unwrap();
        assert_eq!(read.teams, Some(Vec::new()));
        let written: Value = serde_json::from_str(&render(&read)).unwrap();
        assert_eq!(written["teams"], json!([]));
        assert_eq!(written["workflows"], file["workflows"]);
    }

    #[test]
    fn a_change_to_the_settings_writes_no_teams_the_file_did_not_have() {
        let home = home("teams-written");
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        let file = before_teams();
        std::fs::write(settings_path(&home), file.to_string()).unwrap();
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store.set(&json!({ "chime": false })).unwrap();
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(written["workflows"], file["workflows"]);
        assert!(written.get("teams").is_none(), "{written}");
        assert_eq!(written["chime"], json!(false));
    }

    #[test]
    fn teams_are_set_by_a_change_whole_and_kept_as_written() {
        let quick = json!({
            "name": "Quick fix",
            "build": "Developer",
            "members": [{ "agent": "Developer", "count": 2 }, { "agent": "Reviewer" }],
            "gates": [{ "who": "Reviewer", "when": "change", "touches": ["src/**"], "rounds": 4 }],
        });
        let next = test_apply(&Settings::default(), &json!({ "teams": [quick.clone()] })).unwrap();
        assert_eq!(team_names(&next), ["Quick fix"]);
        let written: Value = serde_json::from_str(&render(&next)).unwrap();
        assert_eq!(written["teams"], json!([quick]));
        assert_eq!(test_parse(&render(&next)).unwrap(), next);
        // A team with no builder writes startOnly: false for earlier versions
        // and reads back with no builder even when a member may change files.
        let solo = json!({
            "name": "Lead builds",
            "members": [{ "agent": "Tester" }, { "agent": "Reviewer" }],
            "gates": [{ "who": "Reviewer", "when": "change" }],
        });
        let solo_next =
            test_apply(&Settings::default(), &json!({ "teams": [solo.clone()] })).unwrap();
        assert_eq!(solo_next.teams.as_ref().unwrap()[0].build, None);
        let solo_written: Value = serde_json::from_str(&render(&solo_next)).unwrap();
        assert_eq!(solo_written["teams"][0]["startOnly"], json!(false));
        assert!(solo_written["teams"][0].get("build").is_none());
        assert_eq!(test_parse(&render(&solo_next)).unwrap(), solo_next);
        // A change that will not do is refused whole.
        let mut wrong = quick.clone();
        wrong["gates"][0]["who"] = json!("Tester");
        assert!(test_apply(&next, &json!({ "teams": [wrong] })).is_err());
        assert!(test_apply(&next, &json!({ "teams": {} })).is_err());
        // A field this version does not know survives a round trip.
        let mut later = quick.clone();
        later["goal"] = json!("small fixes");
        later["gates"][0]["letter"] = json!("A");
        let read = test_parse(&json!({ "teams": [later.clone()] }).to_string()).unwrap();
        assert!(read.unread_entries.is_empty());
        let written: Value = serde_json::from_str(&render(&read)).unwrap();
        assert_eq!(written["teams"], json!([later]));
    }

    #[test]
    fn teams_stay_in_use_when_an_agent_they_name_comes_to_only_read() {
        let teams: Vec<Value> = crate::team::shipped()
            .iter()
            .map(crate::team::for_file)
            .collect();
        let saved = test_apply(&Settings::default(), &json!({ "teams": teams })).unwrap();
        let read_only = json!([
            { "shipped": "Developer", "title": "Developer", "description": "Read only.", "readsOnly": true }
        ]);
        // Made read only by a change, then read back from the file.
        let after = test_apply(&saved, &json!({ "agents": read_only })).unwrap();
        let reread = test_parse(&render(&after)).unwrap();
        assert_eq!(
            team_names(&reread),
            ["Solo with a review", "Ship with checks", "Quick fix"]
        );
        assert!(
            reread.unread_entries.is_empty(),
            "{:?}",
            reread.unread_entries
        );
        // Saving the teams as they are still works; changing one that has
        // the read-only agent build is refused.
        let same = serde_json::to_value(reread.teams.as_ref().unwrap()).unwrap();
        test_apply(&reread, &json!({ "teams": same })).unwrap();
        let mut changed = same.clone();
        changed[2]["gates"] = json!([]);
        assert!(test_apply(&reread, &json!({ "teams": changed }))
            .unwrap_err()
            .contains("only reads"));
    }

    #[test]
    fn earlier_teams_carry_over_on_read_without_writing_the_file() {
        let home = home("teams-carry-over");
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        let file = json!({
            "agents": [
                { "shipped": "Developer", "title": "Developer", "description": "Read only.", "readsOnly": true }
            ],
            "teams": [
                {
                    "name": "Delegated",
                    "members": [{ "agent": "Researcher" }, { "agent": "Developer" }, { "agent": "Tester" }],
                    "gates": [{ "who": "Researcher", "when": "plan" }]
                },
                {
                    "name": "Lead edits",
                    "members": [{ "agent": "Tester" }, { "agent": "Reviewer" }],
                    "gates": [],
                    "startOnly": false
                }
            ]
        });
        std::fs::write(settings_path(&home), file.to_string()).unwrap();
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let read = store.load().settings;
        let teams = read.test_teams_in_use();
        // Developer was changed to readsOnly: true, so Tester carries over as build.
        assert_eq!(teams[0].build.as_deref(), Some("Tester"));
        assert_eq!(teams[1].build, None);
        // Nothing was written to the file on read.
        let on_disk: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(on_disk, file);
    }

    #[test]
    fn a_team_that_does_not_read_is_kept_where_it_stood_until_mended() {
        let good = serde_json::to_value(&crate::team::shipped()[2]).unwrap();
        let broken = json!({ "name": "Night", "build": "Tester", "members": [{ "agent": "Tester" }], "gates": [{ "who": "Nobody", "when": "change" }] });
        let file = json!({ "teams": [broken.clone(), good.clone()] });
        let read = test_parse(&file.to_string()).unwrap();
        assert_eq!(team_names(&read), ["Quick fix"]);
        assert_eq!(read.unread_entries.len(), 1);
        assert_eq!(read.unread_entries[0].name, "Night");
        assert!(read.unread_entries[0]
            .reason
            .contains("not one of its agents"));
        // The window reads it among the unread entries, under its field and
        // at its place, beside the teams that read.
        let seen = serde_json::to_value(&read).unwrap();
        assert_eq!(seen["teams"], json!([good.clone()]));
        let aside = &seen["unreadEntries"][0];
        assert_eq!(
            (&aside["field"], &aside["at"]),
            (&json!("teams"), &json!(0))
        );
        assert_eq!(aside["entry"], broken);
        let written: Value = serde_json::from_str(&render(&read)).unwrap();
        assert_eq!(written["teams"], file["teams"]);
        // A save of the teams that read keeps the other where it stood.
        let saved = test_apply(&read, &json!({ "teams": [good.clone()] })).unwrap();
        let written: Value = serde_json::from_str(&render(&saved)).unwrap();
        assert_eq!(written["teams"], file["teams"]);
        // A team of its name mends it.
        let mut mended = broken.clone();
        mended["gates"][0]["who"] = json!("Tester");
        let next = test_apply(&saved, &json!({ "teams": [mended.clone(), good.clone()] })).unwrap();
        assert!(next.unread_entries.is_empty());
        let written: Value = serde_json::from_str(&render(&next)).unwrap();
        assert_eq!(written["teams"], json!([mended, good]));
        // A whole field of another shape is kept as written.
        let whole = test_parse(r#"{ "teams": { "Quick fix": {} } }"#).unwrap();
        assert_eq!(whole.teams, Some(Vec::new()));
        let written: Value = serde_json::from_str(&render(&whole)).unwrap();
        assert_eq!(written["teams"], json!({ "Quick fix": {} }));
    }

    #[test]
    fn a_file_without_teams_is_given_its_workflows_teams_and_nothing_is_written() {
        let shipped: Vec<String> = crate::team::shipped()
            .into_iter()
            .map(|team| team.name)
            .collect();
        let named = |teams: Vec<crate::team::Team>| -> Vec<String> {
            teams.into_iter().map(|team| team.name).collect()
        };
        // No file, and an untouched install: the shipped teams.
        assert_eq!(named(Settings::default().test_teams_in_use()), shipped);
        // A file from before teams: its own workflows first, then the
        // shipped teams, made on each read and written nowhere.
        let home = home("teams-in-use");
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        let file = before_teams();
        std::fs::write(settings_path(&home), file.to_string()).unwrap();
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let read = store.load().settings;
        let in_use = named(read.test_teams_in_use());
        assert_eq!(in_use[0], "Careful");
        assert!(
            shipped.iter().all(|name| in_use.contains(name)),
            "{in_use:?}"
        );
        assert_eq!(
            read.test_team_named("  careful ").map(|team| team.name),
            Some("Careful".to_string())
        );
        assert_eq!(read.test_team_named("Odd"), None);
        let after: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(after, file);
        // A file with teams has those and no others, none at all included.
        let mut own = file.clone();
        own["teams"] = json!([]);
        assert!(test_parse(&own.to_string())
            .unwrap()
            .test_teams_in_use()
            .is_empty());
    }

    #[test]
    fn the_users_own_agents_are_set_by_a_change_whole_and_kept_as_written() {
        assert!(Settings::default().agents.is_empty());
        let agent = json!({
            "title": "Migrations",
            "description": "Checks migrations for locks.\n\nYou read them.",
            "model": { "harness": "claude-code", "model": "opus" },
            "effort": "high",
            "readsOnly": true,
        });
        let next = test_apply(&Settings::default(), &json!({ "agents": [agent.clone()] })).unwrap();
        assert_eq!(next.agents.len(), 1);
        assert_eq!(next.agents[0].title, "Migrations");
        let written: Value = serde_json::from_str(&render(&next)).unwrap();
        assert_eq!(written["agents"], json!([agent]));
        assert_eq!(test_parse(&render(&next)).unwrap(), next);
        // A change that will not do is refused whole.
        assert!(test_apply(
            &next,
            &json!({ "agents": [{ "title": "Developer", "description": "x" }] })
        )
        .is_err());
        assert!(test_apply(&next, &json!({ "agents": {} })).is_err());
        assert!(test_parse(r#"{ "chime": true }"#)
            .unwrap()
            .agents
            .is_empty());
        // A field this version does not know survives a round trip.
        let mut later = agent.clone();
        later["colour"] = json!("red");
        let read = test_parse(&json!({ "agents": [later.clone()] }).to_string()).unwrap();
        assert!(read.unread_entries.is_empty());
        let written: Value = serde_json::from_str(&render(&read)).unwrap();
        assert_eq!(written["agents"], json!([later]));
    }

    #[test]
    fn an_agent_in_the_file_that_does_not_read_is_set_aside_and_kept_across_a_save() {
        let good = json!({ "title": "Migrations", "description": "Checks migrations." });
        let shipped = json!({ "title": "Tester", "description": "Mine." });
        let broken = json!({ "title": "Broken", "description": "Mine.", "model": "opus" });
        let file = json!({ "agents": [shipped.clone(), good.clone(), broken.clone()] });
        let read = test_parse(&file.to_string()).unwrap();
        assert_eq!(read.agents.len(), 1);
        assert_eq!(read.agents[0].title, "Migrations");
        let aside: Vec<(&str, Option<usize>)> = read
            .unread_entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.at))
            .collect();
        assert_eq!(aside, [("Tester", Some(0)), ("Broken", Some(2))]);
        assert!(read.unread_entries[0].reason.contains("Chord ships"));
        // A save of the agents that read keeps the others where they stood.
        let added = json!({ "title": "Docs", "description": "Writes docs." });
        let saved = test_apply(&read, &json!({ "agents": [good.clone(), added.clone()] })).unwrap();
        assert_eq!(saved.unread_entries.len(), 2);
        let written: Value = serde_json::from_str(&render(&saved)).unwrap();
        let titles: Vec<&str> = written["agents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|agent| agent["title"].as_str().unwrap())
            .collect();
        assert_eq!(titles, ["Tester", "Migrations", "Broken", "Docs"]);
        assert_eq!(written["agents"][2], broken);
        // An agent the change names again takes the place of the one set
        // aside, and a list that is not a list is set aside whole.
        let mended = json!({ "title": "broken", "description": "Mended." });
        let next = test_apply(&saved, &json!({ "agents": [good, mended] })).unwrap();
        assert_eq!(next.unread_entries.len(), 1);
        assert_eq!(next.unread_entries[0].name, "Tester");
        let whole = test_parse(r#"{ "agents": { "Tester": {} } }"#).unwrap();
        assert_eq!(whole.unread_entries[0].at, None);
        let written: Value = serde_json::from_str(&render(&whole)).unwrap();
        assert_eq!(written["agents"], json!({ "Tester": {} }));
        assert!(test_apply(&whole, &json!({ "agents": [] }))
            .unwrap()
            .unread_entries
            .is_empty());
    }

    #[test]
    fn notes_and_agents_are_on_until_switched_off() {
        let defaults = Settings::default();
        assert!(defaults.notes_on && defaults.agents_on);
        assert!(defaults.step_tools);
        let off = test_apply(
            &defaults,
            &json!({ "notesOn": false, "agentsOn": false, "stepTools": false }),
        )
        .unwrap();
        assert!(!test_parse(&render(&off)).unwrap().step_tools);
        assert!(!off.notes_on && !off.agents_on);
        assert!(test_apply(&off, &json!({ "notesOn": "no" })).is_err());
        assert!(test_apply(&off, &json!({ "agentsOn": 0 })).is_err());
        let read = test_parse(r#"{ "notesOn": false, "agentsOn": true }"#).unwrap();
        assert!(!read.notes_on && read.agents_on);
        // A file from before the switches reads as both on, and a value
        // that is not true or false is set aside, leaving the switch on.
        let before = test_parse(r#"{ "chime": true }"#).unwrap();
        assert!(before.notes_on && before.agents_on);
        let odd = test_parse(r#"{ "agentsOn": "off" }"#).unwrap();
        assert!(odd.agents_on);
        assert_eq!(odd.unread_entries.len(), 1);
        // Written and read back, they stay as they were.
        let text = serde_json::to_string(&off).unwrap();
        assert!(text.contains(r#""notesOn":false"#) && text.contains(r#""agentsOn":false"#));
        let back = test_parse(&text).unwrap();
        assert!(!back.notes_on && !back.agents_on);
    }

    #[test]
    fn the_switches_read_from_home_are_on_without_a_file_that_reads() {
        let home = crate::scratch::Scratch::new("switches");
        assert!(test_notes_on(home.path()) && test_agents_on(home.path()));
        std::fs::create_dir_all(settings_path(home.path()).parent().unwrap()).unwrap();
        std::fs::write(settings_path(home.path()), "{ cut sh").unwrap();
        assert!(test_notes_on(home.path()) && test_agents_on(home.path()));
        std::fs::write(
            settings_path(home.path()),
            r#"{ "notesOn": false, "agentsOn": false }"#,
        )
        .unwrap();
        assert!(!test_notes_on(home.path()) && !test_agents_on(home.path()));
    }

    #[test]
    fn every_start_is_asked_only_once_turned_on() {
        let defaults = Settings::default();
        assert!(!defaults.ask_every_start);
        let next = test_apply(&defaults, &json!({ "askEveryStart": true })).unwrap();
        assert!(next.ask_every_start);
        assert!(test_apply(&next, &json!({ "askEveryStart": "yes" })).is_err());
        assert!(
            test_parse(r#"{ "askEveryStart": true }"#)
                .unwrap()
                .ask_every_start
        );
        // A file from before the setting reads as off.
        assert!(!test_parse(r#"{ "chime": true }"#).unwrap().ask_every_start);
    }

    #[test]
    fn notifications_are_on_and_the_chime_off_until_changed() {
        let defaults = Settings::default();
        assert!(defaults.notifications);
        assert!(!defaults.chime);
        let next =
            test_apply(&defaults, &json!({ "notifications": false, "chime": true })).unwrap();
        assert!(!next.notifications);
        assert!(next.chime);
        assert!(test_apply(&next, &json!({ "chime": "loud" })).is_err());
        assert!(test_apply(&next, &json!({ "notifications": 1 })).is_err());
        let read = test_parse(r#"{ "chime": true }"#).unwrap();
        assert!(read.notifications && read.chime);
    }

    #[test]
    fn a_stylesheet_is_written_and_announced_once() {
        let home = home("styles");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        assert!(store.set_styles("@import 'x';").is_err());
        store.set_styles("header { color: red; }").unwrap();
        store.set_styles("header { color: red; }").unwrap();
        let events = recorder.events.lock().unwrap().clone();
        let styled: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == USER_STYLES_CHANGED)
            .collect();
        assert_eq!(styled.len(), 1);
        assert_eq!(styled[0].1["css"], "header { color: red; }");
        assert!(styled[0].1["problem"].is_null());
        assert_eq!(store.styles().css, "header { color: red; }");
    }

    #[test]
    fn a_directory_rescan_rereads_settings_and_styles() {
        let home = home("rescan");
        let file = settings_path(&home);
        let event = Ok(crate::watch::rescan(file.parent().unwrap()));
        assert!(crate::watch::concerns(&event, &file));
        assert!(crate::watch::concerns(&event, &styles::styles_path(&home)));
        assert!(!crate::watch::concerns(
            &event,
            &home.join("elsewhere/settings.json")
        ));
    }

    #[test]
    fn opening_settings_to_reread_them_does_not_request_another_read() {
        use notify::event::{AccessKind, AccessMode};
        let path = Path::new("settings.json");
        for access in [
            AccessKind::Open(AccessMode::Read),
            AccessKind::Close(AccessMode::Read),
        ] {
            let event = notify::Event::new(notify::EventKind::Access(access)).add_path(path.into());
            assert!(!crate::watch::concerns(&Ok(event), path));
        }
    }

    #[test]
    fn an_edit_to_both_files_during_registration_reaches_the_windows() {
        let home = home("registration");
        let recorder = Arc::new(Recorder::default());
        let store = Arc::new(Store::new(&home, recorder.clone()));
        store
            .watch_between(Backend::Polling, || {
                write(&settings_path(&home), &whole_text()).unwrap();
                write(&styles::styles_path(&home), "body { color: red; }").unwrap();
            })
            .unwrap();
        let waits = crate::events::testing::Waits::default();
        waits.until(
            || {
                recorder
                    .events
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(_, payload)| payload.clone())
                    .collect()
            },
            |value| value["css"] == "body { color: red; }",
        );
        assert_eq!(changes(&recorder)[0]["palette"], "rose");
        assert_eq!(
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == USER_STYLES_CHANGED)
                .count(),
            1
        );
    }

    #[test]
    fn lost_and_coalesced_settings_events_reconcile_without_duplicates() {
        let home = home("watch-rescan");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        store.set(&json!({"palette":"rose"})).unwrap();
        store.set_styles("header { color: red; }").unwrap();
        recorder.events.lock().unwrap().clear();
        std::fs::write(&store.path, r#"{"palette":"indigo"}"#).unwrap();
        std::fs::write(styles::styles_path(&home), "body { background: url(x); }").unwrap();
        let rescan = || {
            Ok(notify::Event::new(notify::EventKind::Other).set_flag(notify::event::Flag::Rescan))
        };
        store.heed([rescan(), rescan()].into_iter());
        assert_eq!(changes(&recorder).len(), 1);
        assert_eq!(changes(&recorder)[0]["palette"], "indigo");
        let events = recorder.events.lock().unwrap();
        let styled: Vec<_> = events
            .iter()
            .filter(|(name, _)| name == USER_STYLES_CHANGED)
            .collect();
        assert_eq!(styled.len(), 1);
        assert_eq!(styled[0].1["css"], "");
        assert!(styled[0].1["problem"].as_str().unwrap().contains("url()"));
        drop(events);
        std::fs::write(&store.path, r#"{"palette":"amber"}"#).unwrap();
        let access = notify::Event::new(notify::EventKind::Access(notify::event::AccessKind::Read))
            .add_path(store.path.clone());
        store.heed([Ok(access)].into_iter());
        assert_eq!(changes(&recorder).len(), 1);
        let directory = notify::Event::new(notify::EventKind::Modify(
            notify::event::ModifyKind::Metadata(notify::event::MetadataKind::Any),
        ))
        .add_path(store.path.parent().unwrap().to_path_buf());
        store.heed([Ok(directory)].into_iter());
        assert_eq!(changes(&recorder).len(), 2);
        std::fs::write(&store.path, r#"{"palette":"mono"}"#).unwrap();
        store.heed([Err(notify::Error::generic("events lost"))].into_iter());
        assert_eq!(changes(&recorder).len(), 3);
        assert_eq!(changes(&recorder)[1]["palette"], "amber");
        assert_eq!(changes(&recorder)[2]["palette"], "mono");
        store.set(&json!({"palette":"rose"})).unwrap();
        store.heed([rescan()].into_iter());
        assert_eq!(changes(&recorder).len(), 4);
    }

    #[test]
    fn an_edit_to_the_stylesheet_reaches_the_windows_with_its_problem() {
        let home = home("styles-watched");
        let recorder = Arc::new(Recorder::default());
        let store = Arc::new(Store::new(&home, recorder.clone()));
        store.watch_between(Backend::Polling, || {}).unwrap();
        write(
            &styles::styles_path(&home),
            "body { background: url(https://x.example/p.png); }",
        )
        .unwrap();
        let until = Instant::now() + Duration::from_secs(120);
        let styled = || {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == USER_STYLES_CHANGED)
                .map(|(_, payload)| payload.clone())
                .collect::<Vec<_>>()
        };
        while styled().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        let announced = styled();
        assert_eq!(announced.len(), 1, "{announced:?}");
        assert_eq!(announced[0]["css"], "");
        assert!(announced[0]["problem"].as_str().unwrap().contains("url()"));
        assert!(changes(&recorder).is_empty(), "the settings did not change");
    }

    #[test]
    fn a_change_that_changes_nothing_is_not_announced_twice() {
        let home = home("same");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        store.set(&json!({ "palette": "mono" })).unwrap();
        store.set(&json!({ "palette": "mono" })).unwrap();
        assert_eq!(changes(&recorder).len(), 1);
    }

    #[test]
    fn an_edit_to_the_file_reaches_the_windows_once() {
        settings_registration(crate::watch::Backend::Polling);
    }

    #[test]
    fn native_settings_registration() {
        settings_registration(crate::watch::Backend::Native);
    }

    fn settings_registration(backend: crate::watch::Backend) {
        let home = home("watched");
        let recorder = Arc::new(Recorder::default());
        let store = Arc::new(Store::new(&home, recorder.clone()));
        store.watch_between(backend, || {}).unwrap();

        // The first edit can be seen by the startup reread. The second
        // needs a notification.
        for palette in ["indigo", "mono"] {
            let edited = Settings {
                palette: palette.into(),
                ..Settings::default()
            };
            let text = render(&edited);
            crate::watch::write_until(
                backend,
                palette,
                |n| {
                    // Distinct bytes with the same settings must be announced once.
                    write(&settings_path(&home), &format!("{text}{}", " ".repeat(n))).unwrap();
                },
                || {
                    changes(&recorder)
                        .iter()
                        .any(|value| value["palette"] == palette)
                },
            );
        }

        // The store's own write is announced by the store, and the watcher
        // seeing it after does not announce it again.
        store.set(&json!({ "palette": "rose" })).unwrap();
        store.reread();
        let announced = changes(&recorder);
        assert_eq!(announced.len(), 3, "{announced:?}");
        assert_eq!(announced[2]["palette"], "rose");
    }

    fn keyed(extra: &str) -> String {
        format!(r#"{{ "palette": "rose", {extra} }}"#)
    }

    #[test]
    fn one_bad_key_costs_that_key_and_is_carried_through_writes() {
        let home = home("bad-key");
        put(
            &home,
            &keyed(
                r#""keys": { "review": { "key": "g", "shift": false, "alt": false }, "find": { "key": 3 } }"#,
            ),
        );
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert_eq!(loaded.palette, "rose");
        assert!(loaded.keys.contains_key("review"));
        assert!(!loaded.keys.contains_key("find"));
        assert_eq!(loaded.unread_entries.len(), 1);
        assert_eq!(loaded.unread_entries[0].name, "find");
        assert!(loaded.unread_entries[0].reason.contains("find"));

        store.set(&json!({ "appearance": "dark" })).unwrap();
        let text = std::fs::read_to_string(settings_path(&home)).unwrap();
        let file: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["keys"]["find"], json!({ "key": 3 }), "carried: {text}");
        assert_eq!(file["keys"]["review"]["key"], "g");
        assert!(file.get("unreadEntries").is_none());

        // Naming the entry again mends it.
        store
            .set(&json!({ "keys": {
                "review": { "key": "g", "shift": false, "alt": false },
                "find": { "key": "f", "shift": true, "alt": false }
            } }))
            .unwrap();
        let loaded = store.load().settings;
        assert!(loaded.unread_entries.is_empty());
        assert_eq!(loaded.keys["find"].key, "f");
    }

    #[test]
    fn one_bad_hook_choice_or_account_costs_that_entry_only() {
        let home = home("bad-hooks-accounts");
        put(
            &home,
            &keyed(
                r#""hooks": { "everywhere": false, "overrides": { "/a": true, "/b": "yes" } },
                   "accounts": {
                     "list": { "Work": { "claude": "~/.claude-work" }, "": {}, "Bad": { "claude": 4 } },
                     "everywhere": "Work",
                     "overrides": { "/a": "Work", "/b": "Bad", "/c": "Nobody" }
                   }"#,
            ),
        );
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert!(!loaded.hooks.everywhere);
        assert_eq!(loaded.hooks.overrides.len(), 1);
        assert_eq!(loaded.accounts.list.len(), 1);
        assert_eq!(loaded.accounts.everywhere.as_deref(), Some("Work"));
        assert_eq!(loaded.accounts.overrides.len(), 1);
        let names: Vec<_> = loaded
            .unread_entries
            .iter()
            .map(|u| format!("{}/{}/{}", u.field, u.section, u.name))
            .collect();
        assert_eq!(names.len(), 5, "{names:?}");
        assert!(
            names.contains(&"hooks/overrides//b".to_string()),
            "{names:?}"
        );

        store.set(&json!({ "chime": true })).unwrap();
        let file: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(file["hooks"]["overrides"]["/b"], "yes");
        assert_eq!(file["accounts"]["list"]["Bad"], json!({ "claude": 4 }));
        assert_eq!(file["accounts"]["overrides"]["/c"], "Nobody");
        assert_eq!(file["accounts"]["overrides"]["/a"], "Work");
    }

    #[test]
    fn a_field_that_is_not_the_shape_at_all_is_unread_whole_and_replaced_by_a_change() {
        let home = home("bad-field");
        put(&home, &keyed(r#""keys": [1, 2], "hooks": 7"#));
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert_eq!(loaded.unread_entries.len(), 2);
        assert!(loaded.keys.is_empty());
        store.set(&json!({ "chime": true })).unwrap();
        let file: Value =
            serde_json::from_str(&std::fs::read_to_string(settings_path(&home)).unwrap()).unwrap();
        assert_eq!(file["keys"], json!([1, 2]));
        assert_eq!(file["hooks"], json!(7));
        store
            .set(&json!({ "hooks": { "everywhere": false, "overrides": {} } }))
            .unwrap();
        let loaded = store.load().settings;
        assert_eq!(loaded.unread_entries.len(), 1);
        assert_eq!(loaded.unread_entries[0].field, "keys");
    }

    #[test]
    fn a_file_going_missing_is_told_once_and_a_save_before_that_is_refused() {
        let home = home("goes-missing");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        let count = |recorder: &Recorder| {
            recorder
                .events
                .lock()
                .unwrap()
                .iter()
                .filter(|(name, _)| name == SETTINGS_MISSING)
                .count()
        };
        store.set(&json!({ "palette": "rose" })).unwrap();
        std::fs::remove_file(settings_path(&home)).unwrap();
        store.reread_between(&mut || {});
        store.reread_between(&mut || {});
        assert_eq!(count(&recorder), 1);

        // Until a window hands its settings over, a change is not laid over
        // the defaults.
        let error = store.set(&json!({ "look": "terminal" })).unwrap_err();
        assert!(error.contains("is gone"), "{error}");
        assert!(!settings_path(&home).exists(), "nothing was written");
        assert_eq!(count(&recorder), 1);
        let held = serde_json::to_value(Settings {
            palette: "rose".into(),
            ..Settings::default()
        })
        .unwrap();
        store.hand_over(&held).unwrap();
        assert_eq!(
            store.set(&json!({ "look": "terminal" })).unwrap().palette,
            "rose"
        );

        // A save that finds it gone before the watcher did refuses, and tells.
        std::fs::remove_file(settings_path(&home)).unwrap();
        let error = store.set(&json!({ "look": "terminal" })).unwrap_err();
        assert!(error.contains("is gone"), "{error}");
        assert_eq!(count(&recorder), 2);
        assert!(!settings_path(&home).exists(), "nothing was written");

        // A machine that never had a file does not say it went missing.
        let fresh = home_of("never-had");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&fresh, recorder.clone());
        store.reread();
        assert_eq!(count(&recorder), 0);
        store.set(&json!({ "palette": "rose" })).unwrap();
    }

    fn home_of(name: &str) -> Scratch {
        home(name)
    }

    #[test]
    fn the_refusal_to_save_over_an_unreadable_file_says_to_mend_it_not_to_remove_it() {
        let home = home("mend-message");
        put(&home, "{ half");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let error = store
            .set_between(&json!({ "chime": true }), &mut || {}, &mut || {})
            .unwrap_err();
        assert!(error.contains("mend"), "{error}");
        assert!(!error.contains("remove"), "{error}");
        assert!(error.contains(&settings_path(&home).display().to_string()));
    }

    #[test]
    fn a_hand_edit_saved_while_a_change_is_being_written_is_not_lost() {
        let home = home("edit-during-write");
        put(&home, &whole_text());
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let mut edits = 0;
        let edited = render(&Settings {
            palette: "mono".into(),
            look: "terminal".into(),
            ..Settings::default()
        });
        let next = store
            .set_between(&json!({ "appearance": "dark" }), &mut || {}, &mut || {
                edits += 1;
                if edits == 1 {
                    put(&home, &edited);
                }
            })
            .unwrap();
        assert_eq!(edits, 2, "the change was laid over the edited file");
        assert_eq!(next.palette, "mono");
        assert_eq!(next.appearance, "dark");
        assert_eq!(store.load().settings.palette, "mono");
    }

    #[cfg(unix)]
    #[test]
    fn a_settings_file_that_is_a_link_stays_a_link() {
        let home = home("link");
        let elsewhere = home.join("elsewhere.json");
        std::fs::write(&elsewhere, whole_text()).unwrap();
        std::fs::create_dir_all(settings_path(&home).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&elsewhere, settings_path(&home)).unwrap();
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store.set(&json!({ "appearance": "dark" })).unwrap();
        assert!(std::fs::symlink_metadata(settings_path(&home))
            .unwrap()
            .file_type()
            .is_symlink());
        let text = std::fs::read_to_string(&elsewhere).unwrap();
        assert!(text.contains("\"appearance\": \"dark\""), "{text}");
        assert!(text.contains("\"rose\""));
    }

    #[test]
    fn a_load_waits_for_a_change_in_progress() {
        let home = home("load-lock");
        put(&home, &whole_text());
        let store = Arc::new(Store::new(&home, Arc::new(Recorder::default())));
        let held = store.writing.lock().unwrap();
        let reader = {
            let store = Arc::clone(&store);
            std::thread::spawn(move || store.load())
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(!reader.is_finished(), "the load holds the write lock");
        drop(held);
        assert!(reader.join().unwrap().stored);
    }

    fn missing_told(recorder: &Recorder) -> usize {
        recorder
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == SETTINGS_MISSING)
            .count()
    }

    fn file_of(home: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(settings_path(home)).unwrap()).unwrap()
    }

    #[test]
    fn a_new_install_runs_every_harness_that_can_in_chord_and_writes_it_down() {
        let home = home("integrated-new-install");
        let held = serde_json::to_value(Settings::default()).unwrap();
        let every = json!(["claude-code", "codex", "antigravity"]);
        let store = Store::new(&home, Arc::new(Recorder::default()));
        assert!(crate::setup::welcome_due(&home));
        // Only what is written down is a choice: a look before that is the
        // defaults, so nothing changes by itself once a session is kept.
        assert!(store.load().settings.integrated.is_empty());
        let stored = store.hand_over(&held).unwrap();
        assert_eq!(json!(stored.settings.integrated), every);
        assert_eq!(file_of(&home)["integrated"], every);
        // The choice is the file's from then on.
        crate::setup::welcome_seen(&home);
        assert_eq!(
            store
                .set(&json!({ "integrated": [] }))
                .unwrap()
                .integrated
                .len(),
            0
        );
        let again = Store::new(&home, Arc::new(Recorder::default()));
        assert!(again.load().settings.integrated.is_empty());
    }

    #[test]
    fn a_new_installs_settings_are_untouched_until_one_is_changed() {
        let mut defaults = serde_json::to_value(Settings::default()).unwrap();
        // A window hands over every chord it has.
        defaults["keys"] = json!({ "view": { "key": "e", "shift": false, "alt": false } });
        let new = |name: &str, held: &Value| {
            let home = home(name);
            let store = Store::new(&home, Arc::new(Recorder::default()));
            assert!(!store.untouched(), "no file yet");
            store.hand_over(held).unwrap();
            (home, store)
        };

        let (home_a, store) = new("untouched-changed", &defaults);
        assert!(store.untouched());
        assert!(Store::new(&home_a, Arc::new(Recorder::default())).untouched());
        let file = std::fs::read_to_string(settings_path(&home_a)).unwrap();
        store.set(&json!({ "wordWrap": true })).unwrap();
        assert!(!store.untouched());
        store.set(&json!({ "wordWrap": false })).unwrap();
        std::fs::write(settings_path(&home_a), &file).unwrap();
        assert!(!store.untouched(), "changed and changed back is a choice");

        let (home_b, store) = new("untouched-by-hand", &defaults);
        std::fs::write(settings_path(&home_b), file.replace("teal", "rose")).unwrap();
        assert!(!store.untouched());

        let mut chosen = defaults.clone();
        chosen["palette"] = json!("rose");
        let (_home, store) = new("untouched-window-held", &chosen);
        assert!(!store.untouched(), "the window held a choice");

        let used = home("untouched-used");
        crate::setup::welcome_seen(&used);
        let store = Store::new(&used, Arc::new(Recorder::default()));
        store.hand_over(&defaults).unwrap();
        assert!(!store.untouched());
    }

    #[test]
    fn a_used_install_without_a_settings_file_keeps_its_harnesses_in_a_terminal() {
        let held = serde_json::to_value(Settings::default()).unwrap();
        let terminal = |home: &Path, why: &str| {
            let store = Store::new(home, Arc::new(Recorder::default()));
            assert!(store.load().settings.integrated.is_empty(), "{why}");
            let stored = store.hand_over(&held).unwrap();
            assert!(stored.settings.integrated.is_empty(), "{why}");
        };

        let welcomed = home("integrated-welcomed");
        crate::setup::welcome_seen(&welcomed);
        terminal(&welcomed, "the welcome was gone through");

        let sessions = home("integrated-sessions");
        crate::session_store::SessionStore::new(&sessions, Arc::new(Recorder::default()))
            .hand_over(serde_json::from_value(json!({ "mine": { "/demo": ["one"] } })).unwrap())
            .unwrap();
        terminal(&sessions, "a session is kept");

        let unreadable = home("integrated-unreadable");
        std::fs::create_dir_all(crate::home::dir(&unreadable)).unwrap();
        std::fs::write(crate::session_store::store_path(&unreadable), "[").unwrap();
        terminal(&unreadable, "its sessions cannot be read");
    }

    #[test]
    fn a_settings_file_that_goes_missing_is_no_new_install() {
        let home = home("integrated-went-missing");
        put(&home, &whole_text());
        let store = Store::new(&home, Arc::new(Recorder::default()));
        assert!(store.load().stored);
        std::fs::remove_file(settings_path(&home)).unwrap();
        store.reread_between(&mut || {});
        let held = serde_json::to_value(Settings::default()).unwrap();
        assert!(store
            .hand_over(&held)
            .unwrap()
            .settings
            .integrated
            .is_empty());
    }

    #[test]
    fn a_hand_over_after_the_file_went_missing_leaves_a_new_file_standing() {
        let home = home("hand-over-after-editor");
        put(&home, &whole_text());
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        assert!(store.load().stored);
        // An editor moves the old file aside; the watcher looks twice and
        // tells the windows it is gone.
        std::fs::remove_file(settings_path(&home)).unwrap();
        store.reread_between(&mut || {});
        assert_eq!(missing_told(&recorder), 1);
        // The editor writes the new file before the window's copy arrives.
        let edited = render(&Settings {
            palette: "mono".into(),
            appearance: "dark".into(),
            ..Settings::default()
        });
        put(&home, &edited);
        let held = serde_json::to_value(Settings {
            palette: "amber".into(),
            ..Settings::default()
        })
        .unwrap();
        let stored = store
            .hand_over_between(&held, &mut || {}, &mut || {})
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(settings_path(&home)).unwrap(),
            edited,
            "the hand edit stands"
        );
        assert!(stored.stored && !stored.unreadable);
        assert_eq!(stored.settings.palette, "mono");
        let announced = changes(&recorder);
        assert_eq!(announced.last().unwrap()["palette"], "mono");
    }

    #[test]
    fn a_hand_over_writes_nothing_when_the_file_comes_back_before_the_move() {
        let home = home("hand-over-before-move");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let edited = render(&Settings {
            palette: "mono".into(),
            ..Settings::default()
        });
        let held = serde_json::to_value(Settings {
            palette: "amber".into(),
            ..Settings::default()
        })
        .unwrap();
        let mut moves = 0;
        let stored = store
            .hand_over_between(&held, &mut || {}, &mut || {
                moves += 1;
                put(&home, &edited);
            })
            .unwrap();
        assert_eq!(moves, 1, "it looked again and found the file there");
        assert_eq!(stored.settings.palette, "mono");
        assert_eq!(
            std::fs::read_to_string(settings_path(&home)).unwrap(),
            edited
        );
    }

    #[test]
    fn a_hand_over_leaves_a_file_it_cannot_read_alone() {
        let home = home("hand-over-unreadable");
        put(&home, "{ half");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let held = serde_json::to_value(Settings::default()).unwrap();
        let stored = store
            .hand_over_between(&held, &mut || {}, &mut || {})
            .unwrap();
        assert!(stored.unreadable);
        assert_eq!(
            std::fs::read_to_string(settings_path(&home)).unwrap(),
            "{ half"
        );
    }

    #[test]
    fn consent_boundary_an_open_window_restores_rules_after_settings_deletion() {
        let home = home("automatic-missing");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let automatic = store
            .set(&json!({"reviewer":null,"reviewerAutomatic":true}))
            .unwrap();
        assert!(automatic.reviewer_automatic);
        let held = serde_json::to_value(automatic).unwrap();
        std::fs::remove_file(settings_path(&home)).unwrap();
        let restored = store.hand_over(&held).unwrap().settings;
        assert!(!restored.reviewer_automatic && restored.reviewer.is_none());
    }

    #[test]
    fn a_hand_over_to_a_missing_file_writes_what_the_window_holds_and_what_it_could_not_use() {
        let home = home("hand-over-missing");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        let mut held = serde_json::to_value(Settings {
            palette: "amber".into(),
            ..Settings::default()
        })
        .unwrap();
        held["unreadEntries"] = json!([
            { "field": "keys", "section": "", "name": "find", "reason": "not a key", "entry": { "key": 3 } },
            { "field": "accounts", "section": "", "name": "everywhere", "reason": "no such account", "entry": "Bad" },
            { "field": "keys", "section": "", "name": "lost", "reason": "an entry the window could not say" }
        ]);
        let stored = store.hand_over(&held).unwrap();
        assert!(stored.stored && !stored.unreadable);
        assert_eq!(stored.settings.palette, "amber");
        let file = file_of(&home);
        assert_eq!(file["palette"], "amber");
        assert_eq!(file["keys"]["find"], json!({ "key": 3 }));
        assert_eq!(file["accounts"]["everywhere"], "Bad");
        assert!(file["keys"].get("lost").is_none());
        assert_eq!(changes(&recorder).len(), 1);
    }

    #[test]
    fn a_leftover_temporary_name_of_the_file_does_not_turn_a_save_into_an_in_place_write() {
        let home = home("leftover-temporary");
        put(&home, &whole_text());
        let path = settings_path(&home);
        // The temporary name and a witness are both second names of the
        // settings file, as when the app died after linking it into place.
        std::fs::hard_link(&path, path.with_extension("json.tmp")).unwrap();
        let witness = path.with_extension("witness");
        std::fs::hard_link(&path, &witness).unwrap();
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        assert!(store.load().stored);
        store.set(&json!({ "palette": "amber" })).unwrap();
        assert_eq!(file_of(&home)["palette"], "amber");
        assert_eq!(
            std::fs::read_to_string(&witness).unwrap(),
            whole_text(),
            "the old file was never written into"
        );
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_hand_over_sets_aside_a_value_that_does_not_apply_and_hands_over_the_rest() {
        let home = home("hand-over-stale-value");
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        let mut held = serde_json::to_value(Settings {
            palette: "amber".into(),
            ..Settings::default()
        })
        .unwrap();
        held["terminalFont"] = json!("Gone Mono");
        let stored = store.hand_over(&held).unwrap();
        assert!(stored.stored && !stored.unreadable);
        assert_eq!(stored.settings.palette, "amber");
        assert_eq!(
            stored.settings.terminal_font,
            Settings::default().terminal_font
        );
        assert!(stored
            .settings
            .unread_entries
            .iter()
            .any(|entry| entry.field == "terminalFont" && entry.entry == json!("Gone Mono")));
        let file = file_of(&home);
        assert_eq!(file["palette"], "amber");
        assert_eq!(file["terminalFont"], "Gone Mono");
        // Saves are not refused afterwards.
        store.set(&json!({ "look": "terminal" })).unwrap();
        assert_eq!(file_of(&home)["look"], "terminal");
    }

    #[test]
    fn a_file_missing_only_for_a_moment_is_not_told_as_gone() {
        let home = home("missing-a-moment");
        put(&home, &whole_text());
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        assert!(store.load().stored);
        std::fs::remove_file(settings_path(&home)).unwrap();
        let edited = render(&Settings {
            palette: "indigo".into(),
            ..Settings::default()
        });
        store.reread_between(&mut || put(&home, &edited));
        assert_eq!(missing_told(&recorder), 0);
        assert_eq!(changes(&recorder).last().unwrap()["palette"], "indigo");
    }

    #[test]
    fn a_save_that_finds_the_file_missing_for_a_moment_builds_on_the_new_one() {
        let home = home("save-missing-a-moment");
        put(&home, &whole_text());
        let recorder = Arc::new(Recorder::default());
        let store = Store::new(&home, recorder.clone());
        assert!(store.load().stored);
        std::fs::remove_file(settings_path(&home)).unwrap();
        let edited = render(&Settings {
            palette: "indigo".into(),
            ..Settings::default()
        });
        let next = store
            .set_between(
                &json!({ "appearance": "dark" }),
                &mut || put(&home, &edited),
                &mut || {},
            )
            .unwrap();
        assert_eq!(next.palette, "indigo");
        assert_eq!(next.appearance, "dark");
        assert_eq!(missing_told(&recorder), 0);
    }

    #[test]
    fn one_bad_theme_costs_that_theme_and_is_carried_through_writes() {
        let home = home("bad-theme");
        put(
            &home,
            r##"{
                "palette": "broken",
                "themes": {
                    "dusk": { "label": "Dusk", "light": { "accent": "#7a4a8c" } },
                    "broken": { "light": { "accent": "red" } }
                }
            }"##,
        );
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert_eq!(loaded.themes.keys().collect::<Vec<_>>(), ["dusk"]);
        assert_eq!(loaded.palette, "teal");
        let names: Vec<_> = loaded
            .unread_entries
            .iter()
            .map(|u| format!("{}/{}", u.field, u.name))
            .collect();
        assert_eq!(names, ["themes/broken", "palette/"]);

        // A change of something else, and one of the themes that leaves the
        // bad one out, both keep it and the palette that names it.
        store.set(&json!({ "chime": true })).unwrap();
        let dusk = json!({ "dusk": { "label": "Dusk", "light": { "accent": "#7a4a8c" } } });
        store.set(&json!({ "themes": dusk })).unwrap();
        let file = file_of(&home);
        assert_eq!(
            file["themes"]["broken"],
            json!({ "light": { "accent": "red" } })
        );
        assert_eq!(file["palette"], "broken");
        assert_eq!(file["themes"]["dusk"]["label"], "Dusk");

        // Writing the theme again mends it, and the palette is its own again.
        let mended = json!({
            "dusk": { "label": "Dusk", "light": { "accent": "#7a4a8c" } },
            "broken": { "label": "Mended", "light": { "accent": "#aa0000" } }
        });
        let next = store.set(&json!({ "themes": mended })).unwrap();
        assert!(next.unread_entries.is_empty(), "{:?}", next.unread_entries);
        assert_eq!(next.palette, "broken");
        assert_eq!(store.load().settings.palette, "broken");

        // Choosing another palette replaces the one the file named.
        put(
            &home,
            r#"{ "palette": "broken", "themes": { "broken": { "light": { "accent": "red" } } } }"#,
        );
        store.set(&json!({ "palette": "rose" })).unwrap();
        assert_eq!(file_of(&home)["palette"], "rose");
    }

    #[test]
    fn the_choices_every_project_uses_are_kept_when_they_did_not_read() {
        let home = home("bad-everywhere");
        put(
            &home,
            r#"{
                "hooks": { "everywhere": "yes", "overrides": {} },
                "accounts": { "list": { "Bad": { "claude": 4 } }, "everywhere": "Bad" }
            }"#,
        );
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert_eq!(loaded.accounts.everywhere, None);
        // The window sends the accounts and the hooks whole, as it holds them.
        let work = json!({ "claude": "~/.claude-work" });
        store
            .set(&json!({
                "accounts": { "list": { "Work": work }, "everywhere": null, "overrides": {} },
                "hooks": { "everywhere": true, "overrides": { "/p": true } }
            }))
            .unwrap();
        let file = file_of(&home);
        assert_eq!(file["accounts"]["everywhere"], "Bad");
        assert_eq!(file["accounts"]["list"]["Bad"], json!({ "claude": 4 }));
        assert_eq!(file["accounts"]["list"]["Work"]["claude"], "~/.claude-work");
        assert_eq!(file["hooks"]["everywhere"], "yes");

        // Choosing an account for every project replaces it.
        store
            .set(&json!({
                "accounts": { "list": { "Work": work }, "everywhere": "Work", "overrides": {} },
                "hooks": { "everywhere": false, "overrides": {} }
            }))
            .unwrap();
        let file = file_of(&home);
        assert_eq!(file["accounts"]["everywhere"], "Work");
        assert_eq!(file["hooks"]["everywhere"], false);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_the_app_may_not_read_is_refused_saying_so() {
        use std::os::unix::fs::PermissionsExt;
        let home = home("denied");
        put(&home, &whole_text());
        let path = settings_path(&home);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&path).is_ok() {
            // Run with the power to read anything, as root is: nothing to see.
            return;
        }
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let error = store
            .set_between(&json!({ "chime": true }), &mut || {}, &mut || {})
            .unwrap_err();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(error.contains("not allowed to read"), "{error}");
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(!error.contains("not valid settings"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), whole_text());
    }

    #[test]
    fn a_value_the_app_does_not_use_and_a_field_it_does_not_have_are_kept() {
        let home = home("bad-scalars");
        put(
            &home,
            r#"{ "look": "termnal", "chime": "loud", "fromANewerApp": { "on": true }, "workflows": [] }"#,
        );
        let store = Store::new(&home, Arc::new(Recorder::default()));
        let loaded = store.load().settings;
        assert_eq!(loaded.look, "modern");
        let fields: Vec<_> = loaded
            .unread_entries
            .iter()
            .map(|u| u.field.as_str())
            .collect();
        assert_eq!(fields, ["chime", "fromANewerApp", "look", "workflows"]);
        assert!(loaded.unread_entries[2].reason.contains("modern, terminal"));

        store.set(&json!({ "appearance": "dark" })).unwrap();
        let file = file_of(&home);
        assert_eq!(file["look"], "termnal");
        assert_eq!(file["chime"], "loud");
        assert_eq!(file["fromANewerApp"], json!({ "on": true }));
        assert_eq!(file["workflows"], json!([]));
        assert_eq!(file["appearance"], "dark");

        // Setting the look replaces the one the file held.
        store.set(&json!({ "look": "terminal" })).unwrap();
        let file = file_of(&home);
        assert_eq!(file["look"], "terminal");
        assert_eq!(file["chime"], "loud");
    }

    #[test]
    fn a_new_file_is_never_put_over_one_written_meanwhile() {
        let home = home("no-clobber");
        let path = settings_path(&home);
        let staged = stage(&path, "{ \"palette\": \"amber\" }\n").unwrap();
        put(&home, "{ \"palette\": \"mono\" }\n");
        assert!(!commit_new(&staged, &path).unwrap());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{ \"palette\": \"mono\" }\n"
        );
        assert!(!staged.exists(), "the staged file is cleared away");
        std::fs::remove_file(&path).unwrap();
        let staged = stage(&path, "{ \"palette\": \"amber\" }\n").unwrap();
        assert!(commit_new(&staged, &path).unwrap());
        assert!(std::fs::read_to_string(&path).unwrap().contains("amber"));
        assert!(!staged.exists());
    }

    #[test]
    fn a_harness_s_kept_modes_come_from_its_description() {
        use crate::adapter::MADE_UP_HARNESS;
        let mut described = crate::adapter::Registry::default().harnesses();
        described.push(MADE_UP_HARNESS);
        let kept = |agent: &str, mode: &str| {
            last_chosen_among(&described, &json!({ agent: { "mode": mode } })).is_ok()
        };
        for mode in ["default", "auto_edit"] {
            assert!(kept("gemini", mode), "{mode}");
        }
        for mode in ["plan", "yolo", "acceptEdits"] {
            assert!(!kept("gemini", mode), "{mode}");
        }
        // As the core describes them, the harnesses it drives keep what they
        // keep.
        for (agent, mode) in [
            ("claude-code", "default"),
            ("claude-code", "dontAsk"),
            ("claude-code", "acceptEdits"),
            ("claude-code", "auto"),
            ("codex", "read-only"),
            ("codex", "auto"),
            ("antigravity", "default"),
            ("antigravity", "accept-edits"),
            ("antigravity", "auto"),
        ] {
            assert!(kept(agent, mode), "{agent} {mode}");
        }
        for (agent, mode) in [
            ("claude-code", "plan"),
            ("claude-code", "bypassPermissions"),
            ("codex", "auto-review"),
            ("codex", "full-access"),
            ("antigravity", "plan"),
        ] {
            assert!(!kept(agent, mode), "{agent} {mode}");
        }
        // A harness not described keeps nothing.
        assert!(test_last_chosen(&json!({ "gemini": { "mode": "default" } })).is_err());
    }

    #[test]
    fn the_agent_s_own_settings_are_kept_as_short_tokens() {
        let kept = test_last_chosen(&json!({
            "codex": { "effort": "high", "agentSettings": { "speed": "priority", "search": "live" } }
        }))
        .unwrap();
        assert_eq!(kept["codex"].agent_settings["speed"], "priority");
        assert_eq!(
            serde_json::to_value(&kept["codex"]).unwrap(),
            json!({ "effort": "high", "agentSettings": { "speed": "priority", "search": "live" } })
        );
        for bad in [
            json!("fast"),
            json!({ "speed": 1 }),
            json!({ "speed": "a b" }),
        ] {
            let value = json!({ "codex": { "agentSettings": bad } });
            assert!(test_last_chosen(&value).is_err(), "{value}");
        }
        // What none is set for leaves nothing in the file.
        let none = test_last_chosen(&json!({ "codex": { "effort": "high" } })).unwrap();
        assert!(serde_json::to_value(&none["codex"])
            .unwrap()
            .get("agentSettings")
            .is_none());
    }

    /// The directory an account names for a harness, as the core reads it.
    fn given<'a>(account: &'a Account, harness: &str) -> Option<&'a str> {
        account.directories.of(harness)
    }

    /// Each account of the settings by name, with the directory it names
    /// for each harness the core describes that takes one, or none.
    fn accounts_read(settings: &Settings) -> String {
        let mut out = String::new();
        for (name, account) in &settings.accounts.list {
            out.push_str(name);
            // The harnesses each platform describes alike: an Antigravity
            // CLI account is a home of its own on macOS alone.
            for harness in crate::adapter::Registry::default()
                .harnesses()
                .into_iter()
                .filter(|harness| harness.takes_account_dir() && !harness.moves_home())
            {
                out.push_str(&format!(
                    " {}={:?}",
                    harness.id,
                    given(account, &harness.id)
                ));
            }
            out.push('\n');
        }
        out.push_str(&format!(
            "everywhere={:?} overrides={:?}\n",
            settings.accounts.everywhere, settings.accounts.overrides
        ));
        out
    }

    /// The accounts the pins write: none, then one with both directories,
    /// one with Claude Code's alone, one with Codex's alone, one under the
    /// home itself and one with Windows paths, as the window sends them.
    fn pinned_accounts() -> Vec<(&'static str, Value)> {
        vec![
            (
                "default only",
                json!({ "list": {}, "everywhere": null, "overrides": {} }),
            ),
            (
                "named",
                json!({
                    "list": {
                        "Both": { "claude": "~/.claude-work", "codex": "~/.codex-work" },
                        "Claude alone": { "claude": "~/.claude-solo", "codex": null },
                        "Codex alone": { "claude": null, "codex": "~/.codex-solo" },
                        "Home": { "claude": "~", "codex": "~/.codex-home" },
                        "Windows": { "claude": "C:\\Users\\ada\\.claude-win", "codex": "D:\\codex" }
                    },
                    "everywhere": "Both",
                    "overrides": { "/home/ada/toy": null, "/home/ada/win": "Windows" }
                }),
            ),
        ]
    }

    /// The settings file each set of accounts is written as, whole, and the
    /// accounts it reads back as.
    #[test]
    fn the_file_written_for_each_set_of_accounts_is_as_pinned() {
        let mut out = String::new();
        for (case, accounts) in pinned_accounts() {
            let home = home("accounts-pin");
            let store = Store::new(&home, Arc::new(Recorder::default()));
            store.set(&json!({ "accounts": accounts })).unwrap();
            let text = std::fs::read_to_string(store.path()).unwrap();
            out.push_str(&format!("== {case}\n{text}-- read back\n"));
            out.push_str(&accounts_read(&test_parse(&text).unwrap()));
        }
        assert_eq!(out, include_str!("../fixtures/accounts/written.txt"));
    }

    /// A file as beta 14 writes it reads with the accounts and directories
    /// it names, and nothing set aside.
    #[test]
    fn a_file_beta_14_wrote_reads_with_its_accounts_as_pinned() {
        let read = test_parse(include_str!("../fixtures/accounts/beta-14.json")).unwrap();
        assert!(read.unread_entries.is_empty(), "{:?}", read.unread_entries);
        assert_eq!(
            accounts_read(&read),
            include_str!("../fixtures/accounts/beta-14-read.txt")
        );
    }

    /// An account as beta 14 reads and writes it, field for field: a
    /// directory for Claude Code and one for Codex, any other key passed
    /// over.
    #[derive(Debug, PartialEq, Deserialize, Serialize)]
    struct Beta14Account {
        #[serde(default)]
        claude: Option<String>,
        #[serde(default)]
        codex: Option<String>,
    }

    /// The accounts of a settings file as beta 14 reads them.
    fn beta_14_reads(text: &str) -> BTreeMap<String, Beta14Account> {
        let file: Value = serde_json::from_str(text).unwrap();
        serde_json::from_value(file["accounts"]["list"].clone()).unwrap()
    }

    /// A file a version before this one wrote, with each key there or
    /// left out, reads with the same accounts and directories.
    #[test]
    fn a_file_an_earlier_version_wrote_reads_with_its_directories() {
        let read = test_parse(
            r#"{ "accounts": { "list": {
                "Claude": { "claude": "~/.claude-work" },
                "Codex": { "codex": "~/.codex-work" },
                "Both": { "claude": "/srv/claude", "codex": null },
                "None": {}
            } } }"#,
        )
        .unwrap();
        assert!(read.unread_entries.is_empty(), "{:?}", read.unread_entries);
        let dirs = |name: &str| read.accounts.list[name].directories.clone();
        assert_eq!(
            dirs("Claude"),
            Dirs::each(&[("claude-code", "~/.claude-work")])
        );
        assert_eq!(dirs("Codex"), Dirs::each(&[("codex", "~/.codex-work")]));
        assert_eq!(dirs("Both"), Dirs::each(&[("claude-code", "/srv/claude")]));
        assert_eq!(dirs("None"), Dirs::default());
    }

    /// The file this version writes reads in beta 14 with the same
    /// accounts and the same directories for Claude Code and Codex, an
    /// entry for a harness it does not know among them.
    #[test]
    fn beta_14_reads_the_file_written_here_with_the_same_directories() {
        let home = home("accounts-for-beta-14");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        store
            .set(&json!({ "accounts": { "list": {
                "Both": { "directories": { "claude-code": "~/.claude-work", "codex": "D:\\codex" } },
                "Codex alone": { "directories": { "codex": "~/.codex-solo" } },
                "Third too": { "directories": { "claude-code": "~", "gemini": "~/.gemini-work" } }
            } } }))
            .unwrap();
        let text = std::fs::read_to_string(store.path()).unwrap();
        let account = |claude: Option<&str>, codex: Option<&str>| Beta14Account {
            claude: claude.map(str::to_string),
            codex: codex.map(str::to_string),
        };
        assert_eq!(
            beta_14_reads(&text),
            BTreeMap::from([
                (
                    "Both".to_string(),
                    account(Some("~/.claude-work"), Some("D:\\codex"))
                ),
                (
                    "Codex alone".to_string(),
                    account(None, Some("~/.codex-solo"))
                ),
                ("Third too".to_string(), account(Some("~"), None)),
            ])
        );
    }

    /// Reading the file and writing it again, whole or after a change to
    /// something else, keeps the directory of a harness this version does
    /// not know, as does a change to the accounts from the window.
    #[test]
    fn a_directory_for_a_harness_not_known_here_is_kept() {
        let home = home("accounts-unknown-harness");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        std::fs::write(
            store.path(),
            r#"{ "accounts": { "list": { "Work": {
                "claude": "~/.claude-work", "codex": null,
                "directories": { "claude-code": "~/.claude-work", "gemini": "~/.gemini-work" }
            } } } }"#,
        )
        .unwrap();
        let read = store.load().settings;
        assert_eq!(
            read.accounts.list["Work"].directories,
            Dirs::each(&[
                ("claude-code", "~/.claude-work"),
                ("gemini", "~/.gemini-work")
            ])
        );
        assert_eq!(test_parse(&render(&read)).unwrap().accounts, read.accounts);
        store.set(&json!({ "palette": "amber" })).unwrap();
        let file: Value =
            serde_json::from_str(&std::fs::read_to_string(store.path()).unwrap()).unwrap();
        assert_eq!(
            file["accounts"]["list"]["Work"]["directories"]["gemini"],
            "~/.gemini-work"
        );
        let window = serde_json::to_value(&store.load().settings.accounts).unwrap();
        assert_eq!(
            window["list"]["Work"],
            json!({ "directories": { "claude-code": "~/.claude-work", "gemini": "~/.gemini-work" } })
        );
        let next = store.set(&json!({ "accounts": window })).unwrap();
        assert_eq!(next.accounts, read.accounts);
    }

    /// The lines of a settings file that hold its accounts, as written.
    fn accounts_part(text: &str) -> String {
        let mut lines = text.lines().skip_while(|line| *line != "  \"accounts\": {");
        let mut part = String::new();
        for line in lines.by_ref() {
            part.push_str(line);
            part.push('\n');
            if line == "  }," {
                break;
            }
        }
        part
    }

    /// What a store reads from a file: each account's directories by
    /// harness id, and each account set aside with its reason.
    fn accounts_loaded(settings: &Settings) -> String {
        let mut out = String::new();
        for (name, account) in &settings.accounts.list {
            out.push_str(&format!("{name} {:?}\n", account.directories.0));
        }
        for entry in &settings.unread_entries {
            out.push_str(&format!(
                "set aside {}: {} ({})\n",
                entry.name, entry.entry, entry.reason
            ));
        }
        out
    }

    /// A file with the accounts given, as read by a store, and its accounts
    /// as the store writes them after a change to something else.
    fn read_and_written(case: &str, accounts: &str) -> String {
        let home = home("accounts-read-and-written");
        let store = Store::new(&home, Arc::new(Recorder::default()));
        std::fs::create_dir_all(store.path().parent().unwrap()).unwrap();
        let text = format!("{{\n  \"accounts\": {{ \"list\": {{ {accounts} }} }}\n}}\n");
        std::fs::write(store.path(), &text).unwrap();
        let read = store.load().settings;
        store.set(&json!({ "palette": "amber" })).unwrap();
        let written = std::fs::read_to_string(store.path()).unwrap();
        format!(
            "== {case}\n{text}-- read\n{}-- written\n{}",
            accounts_loaded(&read),
            accounts_part(&written)
        )
    }

    /// An account's `directories` table alone holds its directories, so a
    /// hand edit of the table counts and the keys the earlier versions read
    /// are written back to match it. An entry that is none is no
    /// directory, one that is empty or not text sets the account aside, and
    /// one for a harness not known here is kept.
    #[test]
    fn an_account_edited_by_hand_reads_and_writes_as_pinned() {
        let cases = [
            (
                "a directory changed in the table",
                r#""Work": { "claude": "~/.a", "codex": null, "directories": { "claude-code": "~/.b" } }"#,
            ),
            (
                "a directory removed from the table",
                r#""Work": { "claude": "~/.a", "codex": "~/.c", "directories": { "codex": "~/.c" } }"#,
            ),
            (
                "the table emptied",
                r#""Work": { "claude": "~/.a", "codex": "~/.c", "directories": {} }"#,
            ),
            (
                "the earlier key cleared, the table left",
                r#""Work": { "claude": null, "codex": null, "directories": { "claude-code": "~/.a" } }"#,
            ),
            (
                "an entry that is none",
                r#""Work": { "directories": { "claude-code": null, "codex": "~/.c" } }"#,
            ),
            (
                "an entry that is empty",
                r#""Work": { "claude": "~/.a", "directories": { "claude-code": "" } }"#,
            ),
            (
                "an entry that is not text",
                r#""Work": { "claude": "~/.a", "directories": { "codex": 3 } }"#,
            ),
            (
                "an entry for a harness not known here",
                r#""Work": { "directories": { "claude-code": "~/.a", "gemini": "~/.g" } }"#,
            ),
            (
                "a table that is none",
                r#""Work": { "claude": "~/.a", "codex": null, "directories": null }"#,
            ),
            (
                "a table that is text",
                r#""Work": { "claude": "~/.a", "codex": null, "directories": "~/.b" }"#,
            ),
            (
                "a table that is a list",
                r#""Work": { "claude": "~/.a", "codex": null, "directories": ["~/.b"] }"#,
            ),
        ];
        let out: String = cases
            .iter()
            .map(|(case, accounts)| read_and_written(case, accounts))
            .collect();
        // The pinned words name the harnesses every platform describes; on
        // macOS an Antigravity CLI account is a directory as well.
        let out = out.replace(
            "Claude Code, one for Codex and one for Antigravity CLI",
            "Claude Code and one for Codex",
        );
        assert_eq!(out, include_str!("../fixtures/accounts/hand-edits.txt"));
    }

    /// The accounts this version writes, saved by beta 14 after it changes,
    /// clears or adds a directory, read here again: each is what beta 14
    /// left, and a directory for any other harness is gone.
    #[test]
    fn a_file_beta_14_saved_over_reads_as_pinned() {
        type Edit = fn(&mut BTreeMap<String, Beta14Account>);
        let cases: [(&str, Edit); 3] = [
            ("a directory changed", |accounts| {
                accounts.get_mut("Work").unwrap().claude = Some("~/.claude-moved".into());
            }),
            ("a directory cleared", |accounts| {
                accounts.get_mut("Work").unwrap().codex = None;
            }),
            ("a directory added", |accounts| {
                accounts.insert(
                    "Lab".into(),
                    Beta14Account {
                        claude: None,
                        codex: Some("~/.codex-lab".into()),
                    },
                );
            }),
        ];
        let mut out = String::new();
        for (case, edit) in cases {
            let home = home("accounts-beta-14-saved");
            let store = Store::new(&home, Arc::new(Recorder::default()));
            store
                .set(&json!({ "accounts": { "list": { "Work": { "directories": {
                    "claude-code": "~/.claude-work",
                    "codex": "~/.codex-work",
                    "gemini": "~/.gemini-work"
                } } } } }))
                .unwrap();
            let ours = std::fs::read_to_string(store.path()).unwrap();
            let mut file: Value = serde_json::from_str(&ours).unwrap();
            let mut accounts = beta_14_reads(&ours);
            edit(&mut accounts);
            file["accounts"]["list"] = serde_json::to_value(&accounts).unwrap();
            let theirs = format!("{}\n", serde_json::to_string_pretty(&file).unwrap());
            std::fs::write(store.path(), &theirs).unwrap();
            let read = store.load().settings;
            store.set(&json!({ "palette": "amber" })).unwrap();
            let written = std::fs::read_to_string(store.path()).unwrap();
            out.push_str(&format!(
                "== {case}\n-- written here\n{}-- saved by beta 14\n{}-- read\n{}-- written\n{}",
                accounts_part(&ours),
                accounts_part(&theirs),
                accounts_loaded(&read),
                accounts_part(&written)
            ));
        }
        assert_eq!(out, include_str!("../fixtures/accounts/beta-14-saved.txt"));
    }

    /// The words for an account that does not read name each harness the
    /// core describes, and the account is set aside as it was written.
    #[test]
    fn an_account_that_does_not_read_says_what_it_holds() {
        let read = test_parse(
            r#"{ "accounts": { "list": {
                "Work": { "claude": 3 },
                "Lab": { "directories": { "gemini": "" } }
            } } }"#,
        )
        .unwrap();
        assert!(read.accounts.list.is_empty());
        let reasons: Vec<(&str, &str)> = read
            .unread_entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.reason.as_str()))
            .collect();
        assert_eq!(
            reasons,
            [
                ("Lab", "a directory of Lab is a path, not \"\""),
                (
                    "Work",
                    if cfg!(target_os = "macos") {
                        "Work is a directory for Claude Code, one for Codex and one for Antigravity CLI"
                    } else {
                        "Work is a directory for Claude Code and one for Codex"
                    }
                ),
            ]
        );
        assert_eq!(read.unread_entries[1].entry, json!({ "claude": 3 }));
    }
}
