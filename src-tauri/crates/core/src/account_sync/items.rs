//! What a record of each kind holds of this machine, and how a record's
//! values are laid back over it.
//!
//! An item is a record's fields as this machine holds them: a map from
//! field name to value. A single kind has one item, under `main`. A named
//! kind has one per thing, each a JSON object's keys as the settings file
//! holds the thing, with keys of no value left out:
//!
//! - a theme: its `name` and its `label`, `light`, `dark` and `shape`;
//! - the style sheet: the `name` `user` and its `css`, when there is one;
//! - an agent of the user's own: its keys, a newer Chord's among them;
//! - a team the settings file holds: its keys, a newer Chord's among them.
//!   The teams made from the workflows for a file that holds none are not
//!   synced; the first team laid over such a file makes them its own,
//!   beside the one laid;
//! - a workflow: its `name`, `orchestrator`, `steps` and `startOnly`;
//! - a harness manifest: its id as `name` and its file's text as `toml`,
//!   for a file that reads and whose id is not a built-in harness's. One
//!   that does not read is not sent, and its record keeps the text it had.
//!
//! A field a record holds that is none of these, for a kind that keeps no
//! fields it does not know, stays in the record and is never laid over the
//! machine.
//!
//! # Record ids
//!
//! A named thing's record id is drawn from its kind and its name, keyed
//! with the account's epoch 1 key, which every machine of the account
//! holds for as long as the account has keys: 16 bytes of HKDF-SHA256,
//! in hex. A machine that does not hold epoch 1 draws no ids. So a name has
//! the same record on every machine, two machines that create the same name
//! write the one record and merge by field, and the server, which sees ids,
//! cannot tell names apart from them. A rename is the old name's record
//! deleted and the new name's created. Names are taken as the settings
//! compare them: an agent's title, a team's name and a workflow's name
//! without ASCII case or the space around them, a theme's name as it is.
//!
//! The ids of `session`, `note` and `work` records are drawn the same way,
//! from the session's token and the checkout. A `project` record's id is
//! drawn from its identity with the account key, which a new account key
//! replaces, and stays the record's id from then on. Once the account has
//! had a new key, an id no longer tells which identity it was drawn from,
//! so a `project` record is known by the identity in its sealed body; see
//! [`projects`](super::projects).

use std::collections::BTreeMap;

use hkdf::Hkdf;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::body::Body;
use super::kinds::{Kind, Shape, MAIN};
use crate::account_crypto::key::AccountKey;
use crate::account_crypto::keyring::EpochKeys;
use crate::account_crypto::wire::Id;
use crate::account_crypto::ProjectIdKey;
use crate::project::ProjectIdentity;
use crate::settings::{self, Settings};

/// A record's fields as this machine holds them.
pub type Fields = Map<String, Value>;

/// What a record id is drawn with.
const ID_INFO: &[u8] = b"chord record id v1";

/// The name the one style sheet goes by.
pub const STYLE_NAME: &str = "user";

/// A plugin installed on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    /// Its source's id and its name, as `<source>/<name>`.
    pub id: String,
    pub on: bool,
    /// The repository its source was cloned from, for a source the app's
    /// list does not name. A source that is a folder on the machine is not
    /// synced.
    pub location: Option<String>,
    pub reference: Option<String>,
}

/// A harness manifest file in the folder, by the id its name gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessFile {
    /// The hash of its bytes, none where they could not be read.
    pub hash: Option<String>,
    /// Its text, a byte order mark dropped, where it reads as a manifest.
    pub text: Option<String>,
}

/// The harness manifests in this machine's folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Harnesses {
    /// Whether the folder is there.
    pub folder: bool,
    /// Each file whose name is an id and the manifest extension, by id.
    pub files: BTreeMap<String, HarnessFile>,
}

/// What this machine holds of everything that syncs.
#[derive(Debug, Clone)]
pub struct Here {
    pub registry: crate::adapter::Registry,
    pub settings: Settings,
    /// Whether the settings are the file's rather than the defaults.
    pub stored: bool,
    /// The style sheet, empty for none, or none when this machine does not
    /// offer it to sync.
    pub style: Option<String>,
    /// The plugins installed, or none when this machine does not offer
    /// them to sync.
    pub plugins: Option<Vec<Plugin>>,
    /// The harness manifests, or none when this machine does not offer
    /// them to sync.
    pub harnesses: Option<Harnesses>,
}

/// A synced project record, read from its mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    /// The record id, a keyed hash of `identity` under the account key the
    /// record was made with.
    pub id: String,
    /// The structured normalised remote and optional subfolder path.
    pub identity: ProjectIdentity,
    /// The human-readable display form shown in Settings.
    pub display: String,
    /// The project name shown when the project was switched on.
    pub name: String,
    /// Whether the project syncs across machines.
    pub sync: bool,
    /// Name patterns this project never carries in its work snapshot.
    pub never: Vec<String>,
}

/// Draws named records' ids.
pub struct Ids {
    key: [u8; 32],
    project: Option<ProjectIdKey>,
    /// Whether the account has had a new account key since its first, so
    /// that its `project` records can be under ids this machine's key does
    /// not draw.
    rekeyed: bool,
}

impl Ids {
    /// None when `keys` do not hold epoch 1, which every settings-named id is
    /// drawn from.
    pub fn new(keys: &EpochKeys, account: &Id) -> Option<Self> {
        let first = keys.iter().find(|key| key.epoch() == 1)?;
        let mut key = [0u8; 32];
        Hkdf::<Sha256>::new(Some(account.as_bytes()), first.as_bytes())
            .expand(ID_INFO, &mut key)
            .expect("32 bytes is a valid HKDF-SHA256 length");
        Some(Ids {
            key,
            project: None,
            rekeyed: keys.latest().epoch() > 1,
        })
    }

    /// Named ids together with the project id key derived from `account_key`.
    pub fn with_account_key(
        keys: &EpochKeys,
        account_key: &AccountKey,
        account: &Id,
    ) -> Option<Self> {
        let mut ids = Self::new(keys, account)?;
        ids.project = Some(account_key.project_id_key(account));
        Some(ids)
    }

    /// The id a new `project` record for `identity` is made under, derived
    /// from the account key over a length-delimited encoding of its parts.
    pub fn project_id(&self, identity: &ProjectIdentity) -> String {
        self.project
            .as_ref()
            .expect("project ids require the account key")
            .id_bytes(&identity.hash_input())
    }

    /// The record id of the thing of `kind` called `name`.
    pub fn id(&self, kind: &Kind, name: &str) -> String {
        debug_assert!(kind.shape != Shape::Project);
        let name = same_name(kind, name);
        let mut info = Vec::with_capacity(ID_INFO.len() + kind.kind.len() + name.len() + 8);
        info.extend_from_slice(ID_INFO);
        for part in [kind.kind.as_bytes(), name.as_bytes()] {
            info.extend_from_slice(&(part.len() as u32).to_be_bytes());
            info.extend_from_slice(part);
        }
        let mut out = [0u8; 16];
        Hkdf::<Sha256>::from_prk(&self.key)
            .expect("32 bytes is a valid HKDF-SHA256 key")
            .expand(&info, &mut out)
            .expect("16 bytes is a valid HKDF-SHA256 length");
        out.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl Drop for Ids {
    fn drop(&mut self) {
        self.key = [0u8; 32];
    }
}

/// A name as the settings compare it: ASCII case only, so two names the
/// settings tell apart draw two ids.
pub fn same_name(kind: &Kind, name: &str) -> String {
    match kind.shape {
        Shape::Theme
        | Shape::Harness
        | Shape::Project
        | Shape::Session
        | Shape::Note
        | Shape::Work => name.to_string(),
        _ => name.trim().to_ascii_lowercase(),
    }
}

/// The field a named kind's name is in.
pub fn name_field(kind: &Kind) -> Option<&'static str> {
    match kind.shape {
        Shape::Theme | Shape::Style | Shape::Team | Shape::Workflow | Shape::Harness => {
            Some("name")
        }
        Shape::Agent => Some("title"),
        Shape::Project => Some("identity"),
        _ => None,
    }
}

/// Whether this build lays `field` of a record of `kind` over the machine.
pub fn owns(kind: &Kind, field: &str) -> bool {
    match kind.shape {
        Shape::Fields(fields) => fields.contains(&field),
        Shape::Hooks => field == "everywhere",
        Shape::Plugins => true,
        Shape::Theme => matches!(field, "name" | "label" | "light" | "dark" | "shape"),
        Shape::Style => matches!(field, "name" | "css"),
        Shape::Agent => field != "shipped",
        Shape::Team => true,
        Shape::Workflow => matches!(field, "name" | "orchestrator" | "steps" | "startOnly"),
        Shape::Harness => matches!(field, "name" | "toml"),
        Shape::Project => matches!(field, "identity" | "name" | "sync" | "never"),
        Shape::Session => SESSION_FIELDS.contains(&field),
        Shape::Note => NOTE_FIELDS.contains(&field),
        Shape::Work => WORK_FIELDS.contains(&field),
    }
}

/// The name of an item, for a named kind.
pub fn name_of(kind: &Kind, item: &Fields) -> Option<String> {
    let field = name_field(kind)?;
    item.get(field).and_then(Value::as_str).map(str::to_string)
}

/// An object's keys that hold a value.
fn keys_of(value: Value) -> Fields {
    match value {
        Value::Object(object) => object.into_iter().filter(|(_, v)| !v.is_null()).collect(),
        _ => Fields::new(),
    }
}

/// The items of `kind` this machine holds, by record id. None when this
/// machine does not offer the kind to sync.
pub fn items(kind: &Kind, here: &Here, ids: &Ids) -> Option<BTreeMap<String, Fields>> {
    let settings = &here.settings;
    let mut items = BTreeMap::new();
    let mut named = |item: Fields| {
        if let Some(name) = name_of(kind, &item) {
            items.insert(ids.id(kind, &name), item);
        }
    };
    match kind.shape {
        Shape::Fields(fields) => {
            let values = super::kinds::values(settings);
            let item = fields
                .iter()
                .map(|field| {
                    let value = values.get(*field).cloned().unwrap_or(Value::Null);
                    (field.to_string(), value)
                })
                .collect();
            items.insert(MAIN.to_string(), item);
        }
        Shape::Hooks => {
            let mut item = Fields::new();
            item.insert("everywhere".into(), Value::Bool(settings.hooks.everywhere));
            items.insert(MAIN.to_string(), item);
        }
        Shape::Plugins => {
            let plugins = here.plugins.as_ref()?;
            let item = plugins
                .iter()
                .map(|plugin| (plugin.id.clone(), plugin_value(plugin)))
                .collect();
            items.insert(MAIN.to_string(), item);
        }
        Shape::Theme => {
            for (name, theme) in &settings.themes {
                let mut item = keys_of(serde_json::to_value(theme).unwrap_or_default());
                item.insert("name".into(), Value::String(name.clone()));
                named(item);
            }
        }
        Shape::Style => {
            let css = here.style.as_ref()?;
            if !css.trim().is_empty() {
                let mut item = Fields::new();
                item.insert("name".into(), Value::String(STYLE_NAME.into()));
                item.insert("css".into(), Value::String(css.clone()));
                named(item);
            }
        }
        Shape::Agent => {
            for agent in settings.agents.iter().filter(|a| a.shipped.is_none()) {
                named(keys_of(serde_json::to_value(agent).unwrap_or_default()));
            }
        }
        Shape::Team => {
            for team in settings.teams.iter().flatten() {
                named(keys_of(crate::team::for_file(team)));
            }
        }
        Shape::Workflow => {
            for workflow in &settings.workflows.list {
                named(keys_of(serde_json::to_value(workflow).unwrap_or_default()));
            }
        }
        Shape::Harness => {
            for (name, file) in &here.harnesses.as_ref()?.files {
                if let Some(text) = file.text.as_ref().filter(|_| !built_in(here, name)) {
                    let mut item = Fields::new();
                    item.insert("name".into(), Value::String(name.clone()));
                    item.insert("toml".into(), Value::String(text.clone()));
                    named(item);
                }
            }
        }
        Shape::Project | Shape::Session | Shape::Note | Shape::Work => return None,
    }
    Some(items)
}

/// Whether `id` is a built-in harness's, whose id no manifest takes.
fn built_in(here: &Here, id: &str) -> bool {
    here.registry
        .adapter_for(id)
        .is_some_and(|harness| harness.source().is_none())
}

/// The manifest file here whose record is `id`, with its id.
pub fn harness_file<'a>(here: &'a Here, ids: &Ids, id: &str) -> Option<(&'a str, &'a HarnessFile)> {
    here.harnesses
        .as_ref()?
        .files
        .iter()
        .find(|(name, _)| ids.id(&super::kinds::HARNESS, name) == id)
        .map(|(name, file)| (name.as_str(), file))
}

/// Whether the manifest file here whose record is `id` is held back from
/// the sync: it is there and is not sent, because it does not read or its
/// id is a built-in harness's. Nothing is stamped from it and nothing laid
/// over it, so a file being edited is neither sent nor overwritten, and
/// its record keeps the last text that read.
pub fn harness_held_back(here: &Here, ids: &Ids, id: &str) -> bool {
    harness_file(here, ids, id)
        .is_some_and(|(name, file)| file.text.is_none() || built_in(here, name))
}

/// The valid structured identity a `project` record body carries.
pub fn identity_in(body: &Body) -> Option<ProjectIdentity> {
    ProjectIdentity::from_value(&body.fields.get("identity")?.value)
}

/// Whether `id` can be the id of a `project` record of `identity`: the one
/// the account key draws or, once the account has had a new key, any well
/// formed one, since an earlier key may have drawn it.
pub fn draws(id: &str, identity: &ProjectIdentity, ids: &Ids) -> bool {
    if ids.rekeyed {
        is_project_id(id)
    } else {
        ids.project_id(identity) == id
    }
}

/// The identity of the `project` record `id` with `body`, when it carries a
/// valid one that [`draws`] its id.
pub fn project_identity(id: &str, body: &Body, ids: &Ids) -> Option<ProjectIdentity> {
    identity_in(body).filter(|identity| draws(id, identity, ids))
}

/// The fields of a `session` record, as the sessions design names them.
pub const SESSION_FIELDS: &[&str] = &[
    "token",
    "project",
    "title",
    "harness",
    "harness_version",
    "conversation",
    "harness_account",
    "started",
    "last_turn",
    "home",
    "state",
    "origin",
    "work",
    "last_exchanges",
    "stream",
    "moved",
    "asks",
    "starter",
];

/// The fields of a `note` record.
pub const NOTE_FIELDS: &[&str] = &["project", "brief", "notes", "items"];

/// The fields of a `work` record.
pub const WORK_FIELDS: &[&str] = &[
    "device",
    "project",
    "worktree",
    "branch",
    "head",
    "upstream",
    "remote",
    "fetched",
    "unavailable",
    "unpushed",
    "changed",
    "snapshot",
    "since",
    "kept",
];

/// Whether a project record id is well formed: 32 lowercase hex digits.
pub fn is_project_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether a record of a kind kept in the mirror alone reads as one: a
/// `project` record's identity [`draws`] its id, and a `session`, `note` or
/// `work` record names a project by a well formed id.
pub fn valid_mirrored_body(kind: &Kind, id: &str, body: &Body, ids: &Ids) -> bool {
    match kind.shape {
        Shape::Project => project_identity(id, body, ids).is_some(),
        Shape::Session | Shape::Note | Shape::Work => body
            .fields
            .get("project")
            .and_then(|entry| entry.value.as_str())
            .is_some_and(is_project_id),
        _ => false,
    }
}

/// Reads a [`ProjectRecord`] from the winning fields of a `project` record.
pub fn project_record(id: &str, item: &Fields) -> Option<ProjectRecord> {
    let identity = ProjectIdentity::from_value(item.get("identity")?)?;
    let display = identity.display();
    let name = item
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| identity.default_name());
    let sync = item.get("sync").and_then(Value::as_bool).unwrap_or(false);
    let never = item
        .get("never")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some(ProjectRecord {
        id: id.to_string(),
        identity,
        display,
        name,
        sync,
        never,
    })
}

/// A plugin's value in the `plugins` record.
pub fn plugin_value(plugin: &Plugin) -> Value {
    let mut value = Map::new();
    value.insert("on".into(), Value::Bool(plugin.on));
    if let Some(location) = &plugin.location {
        value.insert("location".into(), Value::String(location.clone()));
    }
    if let Some(reference) = &plugin.reference {
        value.insert("reference".into(), Value::String(reference.clone()));
    }
    Value::Object(value)
}

/// The item a record's body holds for this machine: its fields this build
/// lays over the machine that hold a value. None for a named record with
/// no name, or whose name is not the one its id is drawn from.
pub fn winning(kind: &Kind, id: &str, body: &Body, ids: &Ids) -> Option<Fields> {
    let item: Fields = body
        .fields
        .iter()
        .filter(|(field, entry)| owns(kind, field) && !entry.value.is_null())
        .map(|(field, entry)| (field.clone(), entry.value.clone()))
        .collect();
    if kind.mirrored() {
        if !valid_mirrored_body(kind, id, body, ids) {
            return None;
        }
        return Some(item);
    }
    if kind.named() {
        let name = name_of(kind, &item)?;
        if ids.id(kind, &name) != id {
            return None;
        }
    }
    Some(item)
}

/// An item as this build compares and lays it. A team an earlier version
/// wrote has its `startOnly` carried over into `build`, asking this
/// machine's agents which member may change files, and is then as this
/// version writes it, so a team no one changed reads the same whichever
/// version wrote it. Any other item is as it is.
pub fn normal(kind: &Kind, here: &Here, item: Fields) -> Fields {
    match kind.shape {
        Shape::Team => keys_of(crate::team::as_written(
            &Value::Object(item),
            &here.settings.agents,
        )),
        _ => item,
    }
}

/// [`winning`], as [`normal`] makes it for this machine.
pub fn winning_here(kind: &Kind, id: &str, body: &Body, ids: &Ids, here: &Here) -> Option<Fields> {
    winning(kind, id, body, ids).map(|item| normal(kind, here, item))
}

/// Whether two items are the same as this build lays them.
pub fn same(kind: &Kind, a: Option<&Fields>, b: Option<&Fields>) -> bool {
    let owned = |item: Option<&Fields>| -> Option<Fields> {
        item.map(|item| {
            item.iter()
                .filter(|(field, value)| owns(kind, field) && !value.is_null())
                .map(|(field, value)| (field.clone(), value.clone()))
                .collect()
        })
    };
    owned(a) == owned(b)
}

/// The SHA-256 of an item of a record, in hex: what an approval is pinned
/// to. Only the fields this build lays count. A removal is pinned to the
/// version that deleted the record, `deleted`, so approving one removal
/// approves no later one.
pub fn digest(kind: &Kind, id: &str, item: Option<&Fields>, deleted: u64) -> String {
    let item: Option<Fields> = item.map(|item| {
        item.iter()
            .filter(|(field, value)| owns(kind, field) && !value.is_null())
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect()
    });
    let content = match &item {
        Some(item) => serde_json::json!({ "kind": kind.kind, "id": id, "item": item }),
        None => serde_json::json!({ "kind": kind.kind, "id": id, "deleted": deleted }),
    };
    let bytes = serde_json::to_vec(&content).unwrap_or_default();
    Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// How a record's item is laid over the machine.
#[derive(Debug, Clone, PartialEq)]
pub enum Lay {
    /// A change of the settings, as [`settings::apply`] takes it.
    Settings(Value),
    /// The style sheet, empty to take it away.
    Style(String),
    /// Plugins to turn on or off, by id.
    Plugins(Vec<(String, bool)>),
    /// The harness manifest of id `id` written with `text`, or removed for
    /// none, where its file's bytes still hash as `was`, none for no file.
    Harness {
        id: String,
        text: Option<String>,
        was: Option<String>,
    },
}

/// How `item`, or its absence, as the record `id` of `kind`, is laid over
/// the machine `here`. None when there is nothing this machine can lay;
/// an error when the settings do not take it.
pub fn lay(
    kind: &Kind,
    here: &Here,
    ids: &Ids,
    id: &str,
    item: Option<&Fields>,
) -> Result<Option<Lay>, String> {
    lay_checked(kind, here, ids, id, item, true)
}

/// [`lay`], with a settings change checked against the settings only when
/// `check`: a caller that adds to the change checks the whole.
pub fn lay_checked(
    kind: &Kind,
    here: &Here,
    ids: &Ids,
    id: &str,
    item: Option<&Fields>,
    check: bool,
) -> Result<Option<Lay>, String> {
    let settings = &here.settings;
    let object = |item: &Fields, leave: &[&str]| -> Value {
        Value::Object(
            item.iter()
                .filter(|(field, _)| !leave.contains(&field.as_str()))
                .map(|(field, value)| (field.clone(), value.clone()))
                .collect(),
        )
    };
    let change = |field: &str, value: Value| -> Result<Option<Lay>, String> {
        let mut change = Map::new();
        change.insert(field.to_string(), value);
        let change = Value::Object(change);
        if check {
            settings::apply(&here.registry, settings, &change)?;
        }
        Ok(Some(Lay::Settings(change)))
    };
    match kind.shape {
        Shape::Fields(_) | Shape::Project | Shape::Session | Shape::Note | Shape::Work => Ok(None),
        Shape::Hooks => {
            let Some(everywhere) = item.and_then(|item| item.get("everywhere")) else {
                return Ok(None);
            };
            let mut hooks = serde_json::to_value(&settings.hooks).unwrap_or_default();
            if let Some(object) = hooks.as_object_mut() {
                object.insert("everywhere".into(), everywhere.clone());
            }
            change("hooks", hooks)
        }
        Shape::Plugins => {
            let Some(plugins) = &here.plugins else {
                return Ok(None);
            };
            let item = item.cloned().unwrap_or_default();
            let turns: Vec<(String, bool)> = plugins
                .iter()
                .filter_map(|plugin| {
                    let on = item.get(&plugin.id)?.get("on")?.as_bool()?;
                    (on != plugin.on).then(|| (plugin.id.clone(), on))
                })
                .collect();
            Ok((!turns.is_empty()).then_some(Lay::Plugins(turns)))
        }
        Shape::Style => {
            if here.style.is_none() {
                return Ok(None);
            }
            let css = item
                .and_then(|item| item.get("css"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(problem) = crate::styles::problem(css) {
                return Err(problem);
            }
            Ok(Some(Lay::Style(css.to_string())))
        }
        Shape::Harness => {
            if here.harnesses.is_none() || harness_held_back(here, ids, id) {
                return Ok(None);
            }
            let here_file = harness_file(here, ids, id);
            let Some(item) = item else {
                return Ok(here_file.map(|(name, file)| Lay::Harness {
                    id: name.to_string(),
                    text: None,
                    was: file.hash.clone(),
                }));
            };
            let name = name_of(kind, item).ok_or("a harness has its id")?;
            if let Some(problem) = crate::manifest::synced_id_problem(&name) {
                return Err(problem);
            }
            if built_in(here, &name) {
                return Err(format!("the id {name} is a built-in harness's"));
            }
            let text = item
                .get("toml")
                .and_then(Value::as_str)
                .ok_or("a harness has its file's text")?;
            if text.len() as u64 > crate::manifest::LARGEST {
                return Err(format!(
                    "the manifest is larger than {} KB",
                    crate::manifest::LARGEST / 1024
                ));
            }
            if here_file.is_some_and(|(_, file)| file.text.as_deref() == Some(text)) {
                return Ok(None);
            }
            Ok(Some(Lay::Harness {
                id: name,
                text: Some(text.to_string()),
                was: here_file.and_then(|(_, file)| file.hash.clone()),
            }))
        }
        Shape::Theme => {
            let mut themes = Map::new();
            for (name, theme) in &settings.themes {
                if ids.id(kind, name) != id {
                    themes.insert(
                        name.clone(),
                        serde_json::to_value(theme).unwrap_or_default(),
                    );
                }
            }
            if let Some(item) = item {
                let name = name_of(kind, item).ok_or("a theme has a name")?;
                themes.insert(name, object(item, &["name"]));
            }
            change("themes", Value::Object(themes))
        }
        Shape::Agent => {
            let list = settings
                .agents
                .iter()
                .map(|agent| serde_json::to_value(agent).unwrap_or_default())
                .collect();
            let own = |value: &Value| value.get("shipped").is_none_or(Value::is_null);
            let list = replaced(kind, ids, id, list, item, own)?;
            change("agents", Value::Array(list))
        }
        Shape::Team => {
            // A file with no teams of its own shows the ones its workflows
            // give; they become its own with the first team laid, so none
            // the user saw is lost.
            let list = settings
                .teams_in_use(&here.registry)
                .iter()
                .map(|team| serde_json::to_value(team).unwrap_or_default())
                .collect();
            let item = item.map(|item| normal(kind, here, item.clone()));
            let list = replaced(kind, ids, id, list, item.as_ref(), |_| true)?;
            change("teams", Value::Array(list))
        }
        Shape::Workflow => {
            let mut workflows = serde_json::to_value(&settings.workflows).unwrap_or_default();
            let list = workflows
                .get("list")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let named_before: Option<String> = list
                .iter()
                .find(|value| value_id(kind, ids, value).as_deref() == Some(id))
                .and_then(|value| value.get("name")?.as_str().map(str::to_string));
            let list = replaced(kind, ids, id, list, item, |_| true)?;
            let Some(object) = workflows.as_object_mut() else {
                return Ok(None);
            };
            let default_gone = item.is_none()
                && named_before.is_some()
                && object.get("default").and_then(Value::as_str) == named_before.as_deref();
            if default_gone {
                object.insert("default".into(), Value::Null);
            }
            if let (Some(item), Some(before)) = (item, &named_before) {
                // The default follows a change of case in the name.
                if object.get("default").and_then(Value::as_str) == Some(before.as_str()) {
                    if let Some(name) = name_of(kind, item) {
                        object.insert("default".into(), Value::String(name));
                    }
                }
            }
            object.insert("list".into(), Value::Array(list));
            change("workflows", workflows)
        }
    }
}

/// A workflow's content without its name, which a rename keeps.
fn content_key(item: &Fields) -> String {
    let kind = &super::kinds::WORKFLOW;
    let rest: Fields = item
        .iter()
        .filter(|(field, value)| *field != "name" && owns(kind, field) && !value.is_null())
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect();
    serde_json::to_string(&rest).unwrap_or_default()
}

/// Makes the default workflow follow a workflow renamed elsewhere, which
/// arrives as the removal of one record and a new one, in either order.
/// `change` is what [`lay`] made of the workflow record `id` and `item`
/// over `settings`. A removal of the default with another workflow of the
/// same content in the list makes that one the default; with none,
/// `gone` keeps the content, and a new workflow of that content laid
/// while there is no default becomes it.
pub fn follow_default(
    settings: &Settings,
    ids: &Ids,
    id: &str,
    item: Option<&Fields>,
    change: &mut Value,
    gone: &mut Option<String>,
) {
    let kind = &super::kinds::WORKFLOW;
    let Some(workflows) = change.get_mut("workflows").and_then(Value::as_object_mut) else {
        return;
    };
    let before: Option<Fields> = settings
        .workflows
        .list
        .iter()
        .map(|workflow| keys_of(serde_json::to_value(workflow).unwrap_or_default()))
        .find(|value| name_of(kind, value).is_some_and(|name| ids.id(kind, &name) == id));
    let default = settings.workflows.default.as_deref();
    match (item, before) {
        (None, Some(before)) if name_of(kind, &before).as_deref() == default => {
            let key = content_key(&before);
            let twin = workflows
                .get("list")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|value| keys_of(value.clone()))
                .find(|other| content_key(other) == key)
                .and_then(|other| name_of(kind, &other));
            match twin {
                Some(name) => {
                    workflows.insert("default".into(), Value::String(name));
                }
                None => *gone = Some(key),
            }
        }
        (Some(item), None) => {
            let no_default = workflows.get("default").is_none_or(Value::is_null);
            if no_default && gone.as_deref() == Some(content_key(item).as_str()) {
                if let Some(name) = name_of(kind, item) {
                    workflows.insert("default".into(), Value::String(name));
                    *gone = None;
                }
            }
        }
        _ => {}
    }
}

/// The id of a thing as the settings file holds it.
fn value_id(kind: &Kind, ids: &Ids, value: &Value) -> Option<String> {
    let field = name_field(kind)?;
    Some(ids.id(kind, value.get(field)?.as_str()?))
}

/// `list` with the thing whose record is `id` replaced by `item` where it
/// stands, taken out when there is no item, or added at the end when it
/// was not there. Only the entries `own` says are synced are matched.
fn replaced(
    kind: &Kind,
    ids: &Ids,
    id: &str,
    list: Vec<Value>,
    item: Option<&Fields>,
    own: impl Fn(&Value) -> bool,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::with_capacity(list.len() + 1);
    let mut placed = false;
    for value in list {
        if own(&value) && value_id(kind, ids, &value).as_deref() == Some(id) {
            if let (Some(item), false) = (item, placed) {
                out.push(Value::Object(item.clone()));
                placed = true;
            }
        } else {
            out.push(value);
        }
    }
    if let (Some(item), false) = (item, placed) {
        out.push(Value::Object(item.clone()));
    }
    Ok(out)
}

/// The item of record `id` in `items`, as a reference.
pub fn item_of<'a>(items: &'a Option<BTreeMap<String, Fields>>, id: &str) -> Option<&'a Fields> {
    items.as_ref()?.get(id)
}
