//! The kinds of record this build syncs, which part of the machine's sync
//! switches each falls under, whether a change to it from another machine
//! waits for the user's approval, and what of the machine each holds.
//!
//! A single kind has one record per account, whose id is `main`. The
//! `look`, `key-chords` and `prefs` records hold settings fields by their
//! names in the settings file, with the values the file holds for them;
//! `hooks` holds whether hooks are on for every project, and `plugins`
//! which plugins are on, by plugin id, and `hints` which one-time hints
//! were shown and their switch. A named kind has one record per
//! thing the user names: a saved theme, the style sheet, an agent of the
//! user's own, a team, a workflow or a harness manifest. How each maps onto the machine is in
//! [`super::items`]. A `session` holds the home and any active move offer.
//!
//! Everything else stays on the machine: the last choices of model and
//! mode, everything kept for a project by its folder
//! (hook and workflow choices among them), the default workflow, plugin
//! sources and their paths, the shipped agents, and the entries the
//! settings file holds that do not read, and which harness manifests are
//! turned on: each machine has its own switches.

use serde_json::{Map, Value};

use crate::account_crypto::wire::SINGLETON_ID;
use crate::settings::{self, Settings};

/// A part of what a machine syncs. One switch turns each on and off, but
/// for those that are always on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// `look`, `theme`, `style` and assets.
    Look,
    /// `prefs`, `key-chords`, `plugins`, `hooks`, `project-hooks`, `agent`,
    /// `team`, `workflow` and `harness`.
    AgentsAndPreferences,
    /// `session`. It has no switch and is always on.
    Moves,
    /// `hints`. It has no switch and is always on, so a hint shown on one
    /// machine shows on no other.
    Hints,
}

/// What a kind's records hold of the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// One record of these settings fields, by their names in the file.
    Fields(&'static [&'static str]),
    /// One record of whether hooks are on for every project.
    Hooks,
    /// Harness account bundles, with snapshot directory choices.
    Accounts,
    /// One record of which plugins are on, by plugin id.
    Plugins,
    /// One record of the one-time hints shown and their switch, joined
    /// rather than chosen between: see [`super::hints`].
    Hints,
    /// A record per saved theme.
    Theme,
    /// A record per style sheet.
    Style,
    /// A record per agent of the user's own.
    Agent,
    /// A record per team.
    Team,
    /// A record per workflow.
    Workflow,
    /// A record per harness manifest, by its id.
    Harness,
    /// Ownership and temporary offers for a moved session.
    Session,
}

/// A kind of record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub kind: &'static str,
    pub part: Part,
    pub shape: Shape,
    /// Whether a change from another machine is applied only once the
    /// user approves it here.
    pub approval: bool,
}

impl Kind {
    /// Whether the kind has a record per named thing rather than one.
    pub fn named(&self) -> bool {
        matches!(
            self.shape,
            Shape::Theme
                | Shape::Style
                | Shape::Agent
                | Shape::Team
                | Shape::Workflow
                | Shape::Harness
                | Shape::Session
        )
    }

    /// Whether the kind's records are kept in the mirror alone and never
    /// laid over the machine's settings: what they hold is read from the
    /// mirror where it is shown.
    pub fn mirrored(&self) -> bool {
        matches!(self.shape, Shape::Session)
    }

    /// The settings fields of a kind of [`Shape::Fields`], none for the
    /// others.
    pub fn fields(&self) -> &'static [&'static str] {
        match self.shape {
            Shape::Fields(fields) => fields,
            _ => &[],
        }
    }
}

/// The schema number this build writes each kind it knows at. A record of
/// a higher one is left alone.
pub const SCHEMA: u32 = 1;

pub const LOOK: Kind = Kind {
    kind: "look",
    part: Part::Look,
    shape: Shape::Fields(&[
        "appearance",
        "look",
        "palette",
        "terminalFont",
        "interfaceFont",
        "backgrounds",
        "cards",
        "userStyles",
    ]),
    approval: false,
};

pub const KEY_CHORDS: Kind = Kind {
    kind: "key-chords",
    part: Part::AgentsAndPreferences,
    shape: Shape::Fields(&["keys"]),
    approval: false,
};

pub const PREFS: Kind = Kind {
    kind: "prefs",
    part: Part::AgentsAndPreferences,
    shape: Shape::Fields(&[
        "notifications",
        "chime",
        "pastSessions",
        "inactiveAfter",
        "ownCompactAt",
        "startedCompactAt",
        "integrated",
        "notesOn",
        "agentsOn",
        "stepTools",
        "wordWrap",
        "autoResume",
        "askEveryStart",
        "compact",
    ]),
    approval: false,
};

pub const ACCOUNTS: Kind = Kind {
    kind: "harness-accounts",
    part: Part::AgentsAndPreferences,
    shape: Shape::Accounts,
    approval: true,
};

pub const PLUGINS: Kind = Kind {
    kind: "plugins",
    part: Part::AgentsAndPreferences,
    shape: Shape::Plugins,
    approval: true,
};

pub const HOOKS: Kind = Kind {
    kind: "hooks",
    part: Part::AgentsAndPreferences,
    shape: Shape::Hooks,
    approval: true,
};

pub const THEME: Kind = Kind {
    kind: "theme",
    part: Part::Look,
    shape: Shape::Theme,
    approval: false,
};

pub const STYLE: Kind = Kind {
    kind: "style",
    part: Part::Look,
    shape: Shape::Style,
    approval: false,
};

pub const AGENT: Kind = Kind {
    kind: "agent",
    part: Part::AgentsAndPreferences,
    shape: Shape::Agent,
    approval: true,
};

pub const TEAM: Kind = Kind {
    kind: "team",
    part: Part::AgentsAndPreferences,
    shape: Shape::Team,
    approval: true,
};

pub const WORKFLOW: Kind = Kind {
    kind: "workflow",
    part: Part::AgentsAndPreferences,
    shape: Shape::Workflow,
    approval: true,
};

/// Harness manifests arrive off: the switch that turns one on is kept on
/// each machine apart from the file, bound to its bytes, and never syncs.
/// It is the approval, so the record does not wait for another.
pub const HARNESS: Kind = Kind {
    kind: "harness",
    part: Part::AgentsAndPreferences,
    shape: Shape::Harness,
    approval: false,
};

pub const HINTS: Kind = Kind {
    kind: "hints",
    part: Part::Hints,
    shape: Shape::Hints,
    approval: false,
};

pub const SESSION: Kind = Kind {
    kind: "session",
    part: Part::Moves,
    shape: Shape::Session,
    approval: false,
};

/// Every kind this build syncs. Themes come before the look, so a palette
/// that names a theme finds it. Agents come before teams and workflows.
pub const KINDS: [Kind; 14] = [
    THEME, STYLE, LOOK, KEY_CHORDS, PREFS, ACCOUNTS, PLUGINS, HOOKS, AGENT, TEAM, WORKFLOW,
    HARNESS, HINTS, SESSION,
];

/// The kind called `kind`, when this build knows it.
pub fn find(kind: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|known| known.kind == kind)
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
pub fn accepts(
    registry: &crate::adapter::Registry,
    settings: &Settings,
    field: &str,
    value: &Value,
) -> bool {
    let mut change = Map::new();
    change.insert(field.to_string(), value.clone());
    settings::apply(registry, settings, &Value::Object(change)).is_ok()
}
