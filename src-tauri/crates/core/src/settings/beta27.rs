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

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<usize>,
}

/// What the user last chose for one harness's sessions, each left out where
/// nothing was chosen.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Chosen {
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

/// The choices a value holds for the harnesses described.
fn last_chosen_among(
    harnesses: &[Description],
    value: &Value,
) -> Result<BTreeMap<String, Chosen>, String> {
    let table = value.as_object().ok_or(CHOSEN_SHAPE)?;
    if table.len() > MOST_CHOSEN {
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
    for (agent, entry) in table {
        let read = if kept.len() >= MOST_CHOSEN {
            Err(format!("lastChosen names {MOST_CHOSEN} harnesses at most"))
        } else {
            chosen(&harnesses, agent, entry)
        };
        match read {
            Ok(chosen) => {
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
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Account {
    pub directories: Dirs,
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
    Ok(Account {
        directories: Dirs(directories),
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
        for (harness, key) in EARLIER_KEYS {
            let dir = account.directories.0.get(harness);
            written.insert(
                key.into(),
                dir.map_or(Value::Null, |dir| dir.as_str().into()),
            );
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
    /// others run in a terminal.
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
    /// What the file holds that is not used. Not a setting: it is read from the file and written back to it.
    #[serde(default)]
    pub unread_entries: Vec<UnreadEntry>,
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
            notes_on: true,
            agents_on: true,
            compact: false,
            auto_resume: false,
            word_wrap: false,
            own_compact_at: None,
            started_compact_at: None,
            last_chosen: BTreeMap::new(),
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
    let account = stored_account(value, true).map_err(|_| account_shape(registry, name))?;
    for dir in account.directories.0.values() {
        if !is_directory(dir) {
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
        for dir in account.directories.0.values() {
            if !is_directory(dir) {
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
        "agentsOn" => settings.agents_on = value.as_bool().ok_or("agentsOn is true or false")?,
        "compact" => settings.compact = value.as_bool().ok_or("compact is true or false")?,
        "autoResume" => {
            settings.auto_resume = value.as_bool().ok_or("autoResume is true or false")?;
        }
        "wordWrap" => settings.word_wrap = value.as_bool().ok_or("wordWrap is true or false")?,
        "ownCompactAt" => settings.own_compact_at = compact_at(field, value)?,
        "startedCompactAt" => settings.started_compact_at = compact_at(field, value)?,
        "lastChosen" => {
            let before = settings.clone();
            settings.last_chosen = last_chosen(registry, value)?;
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
    let fields: Map<String, Value> = serde_json::from_str(text).ok()?;
    let mut settings = Settings {
        workflows: Workflows::for_registry(registry),
        ..Settings::default()
    };
    let mut unread = Vec::new();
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
        set_field(registry, &mut next, field, value)?;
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
        Some((file, for_file(&parse(registry, text)?)))
    });
    if let Some((file, read)) = earlier {
        newer_keys::keep(NEWER, &file, &read, &mut value);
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
    registry: crate::adapter::Registry,
    home: PathBuf,
    path: PathBuf,
    sink: Arc<dyn Sink>,
    /// The settings last announced, so a change is announced once whether
    /// the store made it or the watcher saw it, and a write that changes
    /// nothing is not announced at all.
    announced: Mutex<Option<Settings>>,
    /// The same, for the stylesheet.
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
    fn defaults(&self) -> Settings {
        Settings {
            workflows: Workflows::for_registry(&self.registry),
            ..Settings::default()
        }
    }

    #[cfg(test)]
    pub fn new(home: &Path, sink: Arc<dyn Sink>) -> Self {
        Self::with_registry(home, sink, crate::adapter::Registry::default())
    }

    pub fn with_registry(
        home: &Path,
        sink: Arc<dyn Sink>,
        registry: crate::adapter::Registry,
    ) -> Self {
        Self {
            registry,
            home: home.to_path_buf(),
            path: settings_path(home),
            sink,
            announced: Mutex::new(None),
            styles_announced: Mutex::new(None),
            writing: Mutex::new(()),
            existed: AtomicBool::new(false),
            gone: AtomicBool::new(false),
            whole: Mutex::new(None),
            listeners: Mutex::new(Vec::new()),
            next_listener: AtomicU64::new(0),
        }
    }

    pub fn registry(&self) -> &crate::adapter::Registry {
        &self.registry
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
    fn look_at(&self) -> (Found, Option<String>) {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => {
                self.found_there();
                let found = parse(&self.registry, &text)
                    .map_or(Found::Unreadable, |s| Found::Whole(Box::new(s)));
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

    fn look(&self) -> Found {
        self.look_at().0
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
    fn look_settled(&self, between: &mut dyn FnMut()) -> (Found, Option<String>) {
        let mut found = self.look_at();
        for _ in 1..MOST_LOOKS {
            if !self.passing(&found.0) {
                break;
            }
            between();
            found = self.look_at();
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
        let _writing = self.writing.lock();
        match self.look() {
            Found::Whole(settings) => Stored {
                stored: true,
                unreadable: false,
                settings: *settings,
            },
            Found::Missing => Stored {
                stored: false,
                unreadable: false,
                settings: self.defaults(),
            },
            Found::Unreadable | Found::Denied(_) => {
                self.forget_announced();
                Stored {
                    stored: true,
                    unreadable: true,
                    settings: self.defaults(),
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
        let _writing = self.writing.lock().map_err(|_| "the settings are stuck")?;
        for _ in 0..MOST_LOOKS {
            let (found, seen) = self.look_settled(between);
            let stored = matches!(found, Found::Whole(_));
            let current = match found {
                Found::Whole(settings) => *settings,
                Found::Missing
                    if self.existed.load(Ordering::SeqCst) || self.gone.load(Ordering::SeqCst) =>
                {
                    self.note_missing();
                    return Err(GONE.into());
                }
                Found::Missing => self.defaults(),
                unreadable => {
                    self.forget_announced();
                    return Err(self.unreadable_reason(&unreadable));
                }
            };
            let change = change(&current, stored)?;
            let next = apply(&self.registry, &current, &change)?;
            if unchanged_unwritten && seen.is_some() && next == current {
                return Ok(next);
            }
            if self.put_in_place(&next, &seen, before_move)? {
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
        let (found, seen) = self.look_settled(&mut || std::thread::sleep(BETWEEN_LOOKS));
        match found {
            Found::Whole(settings) => {
                let next = with_shipped(&self.registry, &settings, &due);
                if next != *settings
                    && !matches!(self.put_in_place(&next, &seen, &mut || {}), Ok(true))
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
    /// what it has. Answers with what is stored now.
    pub fn hand_over(&self, held: &Value) -> Result<Stored, String> {
        self.hand_over_between(held, &mut || std::thread::sleep(BETWEEN_LOOKS), &mut || {})
    }

    fn hand_over_between(
        &self,
        held: &Value,
        between: &mut dyn FnMut(),
        before_move: &mut dyn FnMut(),
    ) -> Result<Stored, String> {
        let held = handed_over(&self.registry, held)?;
        let _writing = self.writing.lock().map_err(|_| "the settings are stuck")?;
        for _ in 0..MOST_LOOKS {
            let (found, seen) = self.look_settled(between);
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
                        settings: self.defaults(),
                    });
                }
                Found::Missing => {}
            }
            if self.put_in_place(&held, &seen, before_move)? {
                return Ok(Stored {
                    stored: true,
                    unreadable: false,
                    settings: held,
                });
            }
        }
        Err(KEEPS_CHANGING.into())
    }

    /// Writes the settings and moves them into place if the file is still
    /// as `seen` found it, and announces them. Answers false, having written
    /// nothing, when the file changed since: it was edited meanwhile, and
    /// what is there now is to be read again.
    fn put_in_place(
        &self,
        next: &Settings,
        seen: &Option<String>,
        before_move: &mut dyn FnMut(),
    ) -> Result<bool, String> {
        let path = target_of(&self.path);
        // Where the file went missing, the last whole one is written over.
        let earlier = seen
            .clone()
            .or_else(|| self.whole.lock().ok().and_then(|whole| whole.clone()));
        let text = render_over(&self.registry, earlier.as_deref(), next);
        let staged = stage(&path, &text)?;
        before_move();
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
        let Ok(_writing) = self.writing.lock() else {
            return true;
        };
        match self.look() {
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
        let Some(directory) = self.path.parent() else {
            return Ok(());
        };
        std::fs::create_dir_all(directory)
            .map_err(|e| format!("could not create {}: {e}", directory.display()))?;
        if let Ok(mut announced) = self.announced.lock() {
            *announced = match self.look() {
                Found::Whole(settings) => Some(*settings),
                Found::Missing => Some(self.defaults()),
                Found::Unreadable | Found::Denied(_) => None,
            };
        }
        if let Ok(mut announced) = self.styles_announced.lock() {
            *announced = Some(self.styles());
        }
        let sheet = styles::styles_path(&self.home);
        let (sender, receiver) = channel::<notify::Result<notify::Event>>();
        let mut watcher = notify::recommended_watcher(move |event| {
            let _ = sender.send(event);
        })
        .map_err(|e| format!("could not watch the settings: {e}"))?;
        watcher
            .watch(directory, RecursiveMode::NonRecursive)
            .map_err(|e| format!("could not watch {}: {e}", directory.display()))?;
        let store = Arc::clone(self);
        std::thread::spawn(move || {
            // The watcher lives on this thread; dropping it would end the watch.
            let _watcher = watcher;
            while let Ok(event) = receiver.recv() {
                let mut touched = concerns(&event, &store.path);
                let mut restyled = concerns(&event, &sheet);
                // Coalesce a burst: whatever arrived is read in one go.
                while let Ok(event) = receiver.try_recv() {
                    touched |= concerns(&event, &store.path);
                    restyled |= concerns(&event, &sheet);
                }
                if touched {
                    store.reread();
                }
                if restyled {
                    store.restyle();
                }
            }
        });
        Ok(())
    }
}

/// Whether an event in the directory is about this file.
fn concerns(event: &notify::Result<notify::Event>, path: &Path) -> bool {
    let Ok(event) = event else {
        return false;
    };
    let name = path.file_name();
    event
        .paths
        .iter()
        .any(|touched| touched.file_name() == name)
}
