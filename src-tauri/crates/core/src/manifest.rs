//! Harnesses described by a manifest: a TOML file per harness in the
//! `harnesses` folder under Chord's own folder on this machine.
//!
//! A manifest says in plain data what a harness is called, the program that
//! runs it, the arguments its terminal takes, and which of a few shapes
//! Chord already knows each of its other parts has: a conversation over the
//! Agent Client Protocol, hooks written as Claude Code writes them, records
//! read through ACP. It never holds code. What it cannot say stays a
//! built-in harness's.
//!
//! A manifest names a program Chord runs with the user's rights, so it is
//! off until the user turns it on, and the switch is kept per machine apart
//! from the file: it holds the file's id and a hash of its bytes. A file
//! that changes, or one that comes to this machine some other way under an
//! id the user once turned on, is off until the user turns it on again.
//! The harnesses a core offers are built once as it starts, so a file or a
//! switch that changes takes effect on the next start.
//!
//! A file is read strictly: a key not known here, a value of the wrong
//! kind, a placeholder a template does not take or a shape not known is an
//! error that names the file and what is wrong, and the file adds no
//! harness. The errors are what the settings show beside each file.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};
use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::adapter::{Caps, Description, PermissionMode, ProfileWords, SendNow, Setup, SignIn};
use crate::models::ModelEntry;

/// The folder under Chord's own folder that holds the manifests.
pub const FOLDER: &str = "harnesses";

/// The extension a manifest's file has.
const EXTENSION: &str = "toml";

/// The file under Chord's own folder that holds which manifests are on.
/// It is kept outside the manifests' folder, so what arrives in that folder
/// never turns a harness on.
pub const SWITCHES: &str = "harness-switches.json";

/// The largest manifest read. A manifest is a few dozen lines.
const LARGEST: u64 = 64 * 1024;

/// The placeholders an argument template takes, each in the templates for
/// one value.
const SESSION: &str = "{session}";
const MODEL: &str = "{model}";
const EFFORT: &str = "{effort}";
const MODE: &str = "{mode}";
const PROMPT: &str = "{prompt}";

/// A harness as its manifest describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub product: String,
    pub name: String,
    pub binary: String,
    /// The arguments that make the program print its version.
    pub version: Vec<String>,
    /// The oldest version a conversation is held to, where one is given.
    pub oldest: Option<(u64, u64, u64)>,
    pub dir_var: String,
    pub default_dir: String,
    pub install: Option<String>,
    pub docs: String,
    pub sign_in: ManifestSignIn,
    pub terminal: Terminal,
    pub conversation: Option<Conversation>,
    pub modes: Vec<Mode>,
    pub models: Vec<(String, String)>,
    pub efforts: Vec<String>,
    pub hooks: Option<Hooks>,
    /// Whether its records are read through ACP: past conversations listed
    /// by `session/list` and their history replayed by `session/load`.
    pub acp_records: bool,
}

/// How the harness is signed in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ManifestSignIn {
    pub terminal: Option<String>,
    pub browser: Vec<String>,
    pub status: Vec<String>,
    pub page: Option<String>,
}

/// The argument templates of a terminal session, each placed after the
/// program in this order: the start's or the resume's own, the mode, the
/// model, the effort, the prompt.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Terminal {
    pub new: Vec<String>,
    pub resume: Option<Vec<String>>,
    pub model: Option<Vec<String>>,
    pub effort: Option<Vec<String>>,
    pub mode: Option<Vec<String>>,
    pub prompt: Option<Vec<String>>,
}

/// A conversation in Chord, over the Agent Client Protocol.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    /// The arguments that start the program speaking ACP on its stdio.
    pub args: Vec<String>,
    /// Whether a message sent while a turn runs goes into that turn.
    pub steers: bool,
    pub compact: Option<String>,
    /// The mode that never edits the project, which reading only is held
    /// by. None holds it by refusing every edit the agent asks about.
    pub reads_only_mode: Option<String>,
    pub env: Vec<(String, String)>,
}

/// A permission mode.
#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub standing: u8,
    pub startable: bool,
    pub kept: bool,
    pub asks_first: bool,
}

/// Hooks written as Claude Code writes them: a JSON file whose `hooks`
/// maps an event's name to entries of commands, each run with the event as
/// JSON on its stdin, `session_id` and `hook_event_name` among it.
#[derive(Debug, Clone, PartialEq)]
pub struct Hooks {
    /// The file in a project the hooks go in, as a path inside it.
    pub file: String,
    /// The harness's names for the events: a prompt sent, a turn ended, a
    /// turn that failed, and a permission asked.
    pub prompt: String,
    pub stop: String,
    pub failed: Option<String>,
    pub asks: Option<String>,
}

impl Manifest {
    /// Whether a terminal start takes the id Chord chooses: its template
    /// names the session. A harness with a conversation always mints its
    /// own, as an ACP agent does.
    pub fn takes_id(&self) -> bool {
        self.terminal.new.iter().any(|arg| arg.contains(SESSION))
    }

    /// The command a conversation runs, as the settings show it.
    pub fn conversation_command(&self) -> Option<String> {
        self.conversation
            .as_ref()
            .map(|conversation| shown(&self.binary, &conversation.args))
    }

    /// The command a new terminal session runs, as the settings show it.
    pub fn terminal_command(&self) -> String {
        shown(&self.binary, &self.terminal.new)
    }

    /// The command a terminal session is resumed with, as the settings
    /// show it.
    pub fn resume_command(&self) -> Option<String> {
        self.terminal
            .resume
            .as_ref()
            .map(|args| shown(&self.binary, args))
    }

    /// The harness's description, as the core and the window know it.
    pub fn describe(&self) -> Description {
        let owned = |text: &str| Cow::Owned(text.to_string());
        let list = |items: &[String]| -> Cow<'static, [Cow<'static, str>]> {
            Cow::Owned(items.iter().map(|item| owned(item)).collect())
        };
        let page = self.sign_in.page.as_deref().unwrap_or("a sign-in page");
        let terminal = self.sign_in.terminal.as_deref().unwrap_or(&self.binary);
        Description {
            id: owned(&self.id),
            product: owned(&self.product),
            name: owned(&self.name),
            binary: owned(&self.binary),
            dir_var: owned(&self.dir_var),
            default_dir: owned(&self.default_dir),
            setup: Setup {
                command: self.install.as_deref().map(owned),
                link: owned(&self.docs),
                oldest: self.oldest,
            },
            sign_in: SignIn {
                terminal: owned(terminal),
                browser: list(&self.sign_in.browser),
                status: list(&self.sign_in.status),
                page: owned(page),
                setup_command: owned(terminal),
                ..SignIn::GENERIC
            },
            caps: self.caps(),
            models: Cow::Owned(
                self.models
                    .iter()
                    .map(|(id, label)| ModelEntry {
                        id: owned(id),
                        label: owned(label),
                        tier: None,
                    })
                    .collect(),
            ),
            efforts: list(&self.efforts),
            model_list_complete: false,
            model_prefix: Cow::Borrowed(""),
            judge_models: Cow::Borrowed(&[]),
            profiles: ProfileWords::NONE,
            agent_alias: false,
            goal_check: Cow::Borrowed(""),
            modes: Cow::Owned(self.modes.iter().map(Mode::described).collect()),
        }
    }

    /// What the harness can do, from what the manifest fills in.
    fn caps(&self) -> Caps {
        let conversation = self.conversation.is_some();
        Caps {
            resumable: self.terminal.resume.is_some(),
            titles: self.acp_records,
            acp: conversation,
            integrated: conversation,
            mints_own_id: !self.takes_id(),
            // Chord writes its hooks as commands for a POSIX shell, which a
            // harness on Windows is not known to run them through.
            heard: self.hooks.is_some() && !cfg!(windows),
            commands: conversation,
            compacts_when_asked: self
                .conversation
                .as_ref()
                .is_some_and(|conversation| conversation.compact.is_some()),
            send_now: if self
                .conversation
                .as_ref()
                .is_some_and(|conversation| conversation.steers)
            {
                SendNow::Steers
            } else {
                SendNow::Interrupts
            },
            terminal_effort: self.terminal.effort.is_some(),
            ..Caps::NONE
        }
    }
}

impl Mode {
    fn described(&self) -> PermissionMode {
        PermissionMode {
            id: Cow::Owned(self.id.clone()),
            label: Cow::Owned(self.label.clone()),
            description: self.description.clone().map(Cow::Owned),
            standing: self.standing,
            startable: self.startable,
            kept: self.kept,
            asks_first: self.asks_first,
            stored_as: None,
        }
    }
}

/// A command line as the settings show it: the program, then each argument,
/// quoted where it holds a space or is empty.
fn shown(binary: &str, args: &[String]) -> String {
    std::iter::once(binary.to_string())
        .chain(args.iter().map(|arg| {
            if arg.is_empty() || arg.chars().any(char::is_whitespace) {
                format!("{arg:?}")
            } else {
                arg.clone()
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The mode a manifest that names none has: one that asks before anything
/// changes, which a session begins in.
fn default_mode() -> Mode {
    Mode {
        id: "default".into(),
        label: "Default".into(),
        description: None,
        standing: 1,
        startable: true,
        kept: true,
        asks_first: true,
    }
}

/// Reads a manifest from its text. `stem` is its file's name without the
/// extension, which its id must be.
pub fn parse(text: &str, stem: &str) -> Result<Manifest, String> {
    let document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| plain_toml_error(&error, text))?;
    let top = Table::new(document.as_table(), "");
    top.only(&[
        "id",
        "product",
        "name",
        "binary",
        "version",
        "oldest",
        "dir_var",
        "default_dir",
        "install",
        "docs",
        "sign_in",
        "terminal",
        "conversation",
        "modes",
        "models",
        "efforts",
        "hooks",
        "records",
        "limits",
    ])?;

    let id = top.required_str("id")?;
    if !is_id(&id) {
        return Err(format!(
            "id {id:?} is not lowercase letters and digits in words joined by dashes"
        ));
    }
    if id != stem {
        return Err(format!(
            "id {id:?} differs from the file's name; name the file {id}.{EXTENSION}"
        ));
    }
    let product = top.required_str("product")?;
    let name = top.str("name")?.unwrap_or_else(|| product.clone());
    let binary = top.required_str("binary")?;
    if binary.contains(['/', '\\']) || binary.chars().any(char::is_whitespace) {
        return Err(format!(
            "binary {binary:?} is not a program's name: give the name it has on the PATH"
        ));
    }
    let version = top
        .strings("version")?
        .unwrap_or_else(|| vec!["--version".into()]);
    let oldest = match top.str("oldest")? {
        None => None,
        Some(oldest) => Some(
            crate::version::numbers(&oldest)
                .ok_or_else(|| format!("oldest {oldest:?} is not a version such as 1.2.3"))?,
        ),
    };
    let dir_var = top.str("dir_var")?.unwrap_or_default();
    if dir_var == crate::adapter::HOME_VAR {
        return Err(format!(
            "dir_var {dir_var:?} moves the whole home, which only a built-in harness can run its accounts under; name the harness's own variable, or leave it out"
        ));
    }
    let default_dir = top.str("default_dir")?.unwrap_or_else(|| format!(".{id}"));
    let install = top.str("install")?;
    let docs = top.required_str("docs")?;

    let sign_in = match top.table("sign_in")? {
        None => ManifestSignIn::default(),
        Some(table) => {
            table.only(&["terminal", "browser", "status", "page"])?;
            ManifestSignIn {
                terminal: table.str("terminal")?,
                browser: table.strings("browser")?.unwrap_or_default(),
                status: table.strings("status")?.unwrap_or_default(),
                page: table.str("page")?,
            }
        }
    };

    let terminal = top
        .table("terminal")?
        .ok_or("[terminal] is missing: every harness starts in a terminal")?;
    terminal.only(&["new", "resume", "model", "effort", "mode", "prompt"])?;
    let template = |key: &str, takes: &[&str]| -> Result<Option<Vec<String>>, String> {
        let Some(args) = terminal.strings(key)? else {
            return Ok(None);
        };
        for arg in &args {
            for placeholder in placeholders(arg) {
                if !takes.contains(&placeholder.as_str()) {
                    return Err(format!(
                        "terminal.{key} names {placeholder}, which it does not take{}",
                        match takes {
                            [] => String::new(),
                            takes => format!("; it takes {}", takes.join(" and ")),
                        }
                    ));
                }
            }
        }
        Ok(Some(args))
    };
    let needing = |key: &str, placeholder: &str| -> Result<Option<Vec<String>>, String> {
        let args = template(key, &[placeholder])?;
        if let Some(args) = &args {
            if !args.iter().any(|arg| arg.contains(placeholder)) {
                return Err(format!("terminal.{key} does not name {placeholder}"));
            }
        }
        Ok(args)
    };
    let terminal = Terminal {
        new: template("new", &[SESSION])?.unwrap_or_default(),
        resume: needing("resume", SESSION)?,
        model: needing("model", MODEL)?,
        effort: needing("effort", EFFORT)?,
        mode: needing("mode", MODE)?,
        prompt: needing("prompt", PROMPT)?,
    };

    let conversation = match top.table("conversation")? {
        None => None,
        Some(table) => {
            table.only(&[
                "protocol",
                "args",
                "busy",
                "compact",
                "reads_only_mode",
                "env",
            ])?;
            match table.required_str("protocol")?.as_str() {
                "acp" => {}
                other => {
                    return Err(format!(
                        "conversation.protocol {other:?} is not one Chord speaks; the one it takes is \"acp\""
                    ))
                }
            }
            let steers = match table.str("busy")?.as_deref() {
                None | Some("interrupts") => false,
                Some("steers") => true,
                Some(other) => {
                    return Err(format!(
                        "conversation.busy {other:?} is neither \"interrupts\" nor \"steers\""
                    ))
                }
            };
            let env = match table.table("env")? {
                None => Vec::new(),
                Some(env) => env
                    .keys()
                    .into_iter()
                    .map(|key| {
                        let value = env.required_str(&key)?;
                        Ok((key, value))
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            };
            Some(Conversation {
                args: table.strings("args")?.unwrap_or_default(),
                steers,
                compact: table.str("compact")?,
                reads_only_mode: table.str("reads_only_mode")?,
                env,
            })
        }
    };
    if conversation.is_some() && terminal.new.iter().any(|arg| arg.contains(SESSION)) {
        return Err(format!(
            "terminal.new names {SESSION}, but a harness with a conversation mints its own ids, as an ACP agent does; leave {SESSION} out of terminal.new"
        ));
    }

    let modes = match top.tables("modes")? {
        None => vec![default_mode()],
        Some(tables) => tables
            .iter()
            .map(|table| {
                table.only(&[
                    "id",
                    "label",
                    "description",
                    "standing",
                    "startable",
                    "kept",
                    "asks_first",
                ])?;
                let id = table.required_str("id")?;
                let standing = table
                    .integer("standing")?
                    .ok_or_else(|| format!("{} is missing standing", table.name))?;
                let standing = u8::try_from(standing)
                    .ok()
                    .filter(|standing| *standing <= 5)
                    .ok_or_else(|| {
                        format!("{}.standing {standing} is not from 0 to 5", table.name)
                    })?;
                let startable = table.bool("startable")?.unwrap_or(true);
                Ok(Mode {
                    label: table.str("label")?.unwrap_or_else(|| id.clone()),
                    id,
                    description: table.str("description")?,
                    standing,
                    startable,
                    kept: table
                        .bool("kept")?
                        .unwrap_or(startable && (1..5).contains(&standing)),
                    asks_first: table.bool("asks_first")?.unwrap_or(false),
                })
            })
            .collect::<Result<Vec<_>, String>>()?,
    };
    check_modes(&modes, &terminal, conversation.as_ref())?;

    let models = match top.tables("models")? {
        None => Vec::new(),
        Some(tables) => tables
            .iter()
            .map(|table| {
                table.only(&["id", "label"])?;
                let id = table.required_str("id")?;
                Ok((id.clone(), table.str("label")?.unwrap_or(id)))
            })
            .collect::<Result<Vec<_>, String>>()?,
    };
    if !models.is_empty() && terminal.model.is_none() {
        return Err(
            "models are listed but terminal.model is missing, so no start could take one".into(),
        );
    }
    let efforts = top.strings("efforts")?.unwrap_or_default();
    if terminal.effort.is_some() && efforts.is_empty() {
        return Err("terminal.effort is given but efforts lists none".into());
    }
    unique("models", models.iter().map(|(id, _)| id.as_str()))?;
    unique("efforts", efforts.iter().map(String::as_str))?;

    let hooks = match top.table("hooks")? {
        None => None,
        Some(table) => {
            table.only(&["shape", "file", "events", "trust"])?;
            let shape = table.required_str("shape")?;
            if shape != "claude" {
                return Err(format!(
                    "hooks.shape {shape:?} is not one Chord writes; the one it takes is \"claude\""
                ));
            }
            match table.str("trust")?.as_deref() {
                None | Some("none") => {}
                Some(other) => {
                    return Err(format!(
                        "hooks.trust {other:?} is not one Chord keeps; a harness whose hooks need trust is not heard, so leave it out"
                    ))
                }
            }
            let file = table.required_str("file")?;
            let inside = Path::new(&file);
            if file.contains('\\')
                || inside.is_absolute()
                || inside
                    .components()
                    .any(|part| !matches!(part, std::path::Component::Normal(_)))
            {
                return Err(format!(
                    "hooks.file {file:?} is not a path inside a project, such as .agent/hooks/chord.json"
                ));
            }
            let events = table.table("events")?.ok_or("hooks.events is missing")?;
            events.only(&["prompt", "stop", "failed", "asks"])?;
            Some(Hooks {
                file,
                prompt: events.required_str("prompt")?,
                stop: events.required_str("stop")?,
                failed: events.str("failed")?,
                asks: events.str("asks")?,
            })
        }
    };

    let acp_records = match top.table("records")? {
        None => false,
        Some(table) => {
            table.only(&["from"])?;
            match table.required_str("from")?.as_str() {
                "none" => false,
                "acp" if conversation.is_some() => true,
                "acp" => {
                    return Err(
                        "records.from \"acp\" needs a [conversation], which the records are read through".into(),
                    )
                }
                other => {
                    return Err(format!(
                        "records.from {other:?} is not one Chord reads; it takes \"acp\" or \"none\""
                    ))
                }
            }
        }
    };
    if let Some(table) = top.table("limits")? {
        table.only(&["from"])?;
        match table.required_str("from")?.as_str() {
            "none" => {}
            other => {
                return Err(format!(
                    "limits.from {other:?} is not one Chord reads; it takes \"none\""
                ))
            }
        }
    }

    Ok(Manifest {
        id,
        product,
        name,
        binary,
        version,
        oldest,
        dir_var,
        default_dir,
        install,
        docs,
        sign_in,
        terminal,
        conversation,
        modes,
        models,
        efforts,
        hooks,
        acp_records,
    })
}

/// What does not hold together in the modes: an id given twice, not one
/// mode a session begins in, one it begins in that it does not start in
/// and keep, modes that stand differently with no way to tell a start
/// which, and a mode reading only is held by that is not among them.
fn check_modes(
    modes: &[Mode],
    terminal: &Terminal,
    conversation: Option<&Conversation>,
) -> Result<(), String> {
    unique("modes", modes.iter().map(|mode| mode.id.as_str()))?;
    for mode in modes {
        if mode.id.trim().is_empty() || mode.label.trim().is_empty() {
            return Err("a mode has an empty id or label".into());
        }
        if mode.kept && !(1..5).contains(&mode.standing) {
            return Err(format!(
                "mode {} is kept but edits nothing or asks nothing; a kept mode stands from 1 to 4",
                mode.id
            ));
        }
    }
    let first: Vec<&Mode> = modes.iter().filter(|mode| mode.asks_first).collect();
    match first.as_slice() {
        [first] if first.startable && first.kept => {}
        [first] => {
            return Err(format!(
                "mode {} is the one a session begins in, so it must be startable and kept",
                first.id
            ))
        }
        _ => {
            return Err(format!(
                "{} modes say asks_first; exactly one mode is the one a session begins in",
                first.len()
            ))
        }
    }
    if terminal.mode.is_none() && modes.iter().filter(|mode| mode.startable).count() > 1 {
        return Err("more than one mode starts, but terminal.mode is missing, so a start could not say which".into());
    }
    if let Some(mode) = conversation.and_then(|conversation| conversation.reads_only_mode.as_ref())
    {
        if !modes.iter().any(|known| &known.id == mode) {
            return Err(format!(
                "conversation.reads_only_mode {mode:?} is not among the modes"
            ));
        }
    }
    Ok(())
}

/// Fails where `items` names one twice.
fn unique<'a>(what: &str, items: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for item in items {
        if !seen.insert(item) {
            return Err(format!("{what} name {item:?} twice"));
        }
    }
    Ok(())
}

/// Whether `id` is lowercase letters and digits in words joined by dashes,
/// as every harness's id is.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// Each `{word}` an argument names.
fn placeholders(arg: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = arg;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        found.push(rest[open..open + close + 1].to_string());
        rest = &rest[open + close + 1..];
    }
    found
}

/// A TOML error as one line: what is wrong and on which line.
fn plain_toml_error(error: &toml_edit::TomlError, text: &str) -> String {
    let said = error.message().trim().trim_end_matches('.');
    let line = error
        .span()
        .and_then(|span| Some(text.get(..span.start)?.matches('\n').count() + 1));
    match line {
        Some(line) => format!("not valid TOML on line {line}: {said}"),
        None => format!("not valid TOML: {said}"),
    }
}

/// A table of the manifest, read with its name for the errors.
struct Table<'a> {
    table: &'a dyn TableLike,
    name: String,
}

impl<'a> Table<'a> {
    fn new(table: &'a dyn TableLike, name: &str) -> Self {
        Self {
            table,
            name: name.to_string(),
        }
    }

    /// The name of `key` in this table, as an error gives it.
    fn path(&self, key: &str) -> String {
        if self.name.is_empty() {
            key.to_string()
        } else {
            format!("{}.{key}", self.name)
        }
    }

    fn keys(&self) -> Vec<String> {
        self.table.iter().map(|(key, _)| key.to_string()).collect()
    }

    /// Fails on a key not among `known`.
    fn only(&self, known: &[&str]) -> Result<(), String> {
        match self
            .table
            .iter()
            .map(|(key, _)| key)
            .find(|key| !known.contains(key))
        {
            None => Ok(()),
            Some(key) => Err(format!("{} is not a key Chord knows", self.path(key))),
        }
    }

    fn value(&self, key: &str) -> Option<&'a Value> {
        self.table.get(key).and_then(Item::as_value)
    }

    fn str(&self, key: &str) -> Result<Option<String>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => match item.as_str() {
                Some(text) if !text.trim().is_empty() => Ok(Some(text.to_string())),
                Some(_) => Err(format!("{} is empty", self.path(key))),
                None => Err(format!("{} is not a string", self.path(key))),
            },
        }
    }

    fn required_str(&self, key: &str) -> Result<String, String> {
        self.str(key)?
            .ok_or_else(|| format!("{} is missing", self.path(key)))
    }

    fn bool(&self, key: &str) -> Result<Option<bool>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_bool()
                .map(Some)
                .ok_or_else(|| format!("{} is not true or false", self.path(key))),
        }
    }

    fn integer(&self, key: &str) -> Result<Option<i64>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_integer()
                .map(Some)
                .ok_or_else(|| format!("{} is not a whole number", self.path(key))),
        }
    }

    fn strings(&self, key: &str) -> Result<Option<Vec<String>>, String> {
        if self.table.get(key).is_none() {
            return Ok(None);
        }
        let not = || format!("{} is not a list of strings", self.path(key));
        let array = self.value(key).and_then(Value::as_array).ok_or_else(not)?;
        array
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(not))
            .collect::<Result<Vec<_>, String>>()
            .map(Some)
    }

    fn table(&self, key: &str) -> Result<Option<Table<'a>>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_table_like()
                .map(|table| Some(Table::new(table, &self.path(key))))
                .ok_or_else(|| format!("{} is not a table", self.path(key))),
        }
    }

    /// An array of tables, `[[key]]` or a list of inline tables.
    fn tables(&self, key: &str) -> Result<Option<Vec<Table<'a>>>, String> {
        let Some(item) = self.table.get(key) else {
            return Ok(None);
        };
        let name = |at: usize| format!("{}[{at}]", self.path(key));
        if let Some(array) = item.as_array_of_tables() {
            return Ok(Some(
                array
                    .iter()
                    .enumerate()
                    .map(|(at, table)| Table::new(table, &name(at)))
                    .collect(),
            ));
        }
        let not = || format!("{} is not a list of tables", self.path(key));
        let array = item.as_array().ok_or_else(not)?;
        array
            .iter()
            .enumerate()
            .map(|(at, value)| {
                value
                    .as_inline_table()
                    .map(|table| Table::new(table, &name(at)))
                    .ok_or_else(not)
            })
            .collect::<Result<Vec<_>, String>>()
            .map(Some)
    }
}

/// The folder the manifests are kept in on the machine whose home is
/// `home`.
pub fn folder(home: &Path) -> PathBuf {
    crate::home::dir(home).join(FOLDER)
}

/// A manifest file as it was found: its name, the hash of its bytes, and
/// the harness it describes or why it describes none.
#[derive(Debug, Clone)]
pub struct Found {
    pub file: String,
    pub hash: String,
    pub manifest: Result<Manifest, String>,
}

/// Every manifest file in the folder, by name. A folder that is not there
/// holds none.
pub fn found(home: &Path) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(folder(home)) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == EXTENSION)
        })
        .collect();
    files.sort();
    files.iter().map(|path| read_one(path)).collect()
}

/// One manifest file, read.
fn read_one(path: &Path) -> Found {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    let bytes = match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => Err("it is not a file".to_string()),
        Ok(meta) if meta.len() > LARGEST => Err(format!(
            "it is larger than {} KB, which no manifest needs",
            LARGEST / 1024
        )),
        Ok(_) => std::fs::read(path).map_err(|error| format!("it could not be read: {error}")),
        Err(error) => Err(format!("it could not be read: {error}")),
    };
    let hash = bytes.as_ref().map(|bytes| hash(bytes)).unwrap_or_default();
    let manifest = bytes.and_then(|bytes| {
        let text = String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())?;
        parse(text.strip_prefix('\u{feff}').unwrap_or(&text), &stem)
    });
    Found {
        file,
        hash,
        manifest,
    }
}

/// The hash a switch keeps of a manifest's bytes.
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Which manifests are on, by id, each with the hash of the bytes it was
/// turned on with.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, Serialize)]
pub struct Switches {
    #[serde(default)]
    pub on: BTreeMap<String, String>,
}

fn switches_path(home: &Path) -> PathBuf {
    crate::home::dir(home).join(SWITCHES)
}

/// The switches on this machine. A file that is not there, or cannot be
/// read, turns nothing on.
pub fn switches(home: &Path) -> Switches {
    std::fs::read_to_string(switches_path(home))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Whether the switches turn on the manifest `found` as its bytes are now.
fn is_on(switches: &Switches, found: &Found) -> bool {
    let Ok(manifest) = &found.manifest else {
        return false;
    };
    switches.on.get(&manifest.id) == Some(&found.hash)
}

/// Turns the manifest in `file`, as it is now, on or off. Only a manifest
/// that reads without an error is turned on, and the switch holds the
/// bytes it was read with.
pub fn set(home: &Path, file: &str, on: bool) -> Result<(), String> {
    if file.contains(['/', '\\']) || !file.ends_with(&format!(".{EXTENSION}")) {
        return Err(format!("{file:?} is not a manifest's file name"));
    }
    let found = read_one(&folder(home).join(file));
    let mut switches = switches(home);
    match (&found.manifest, on) {
        (Ok(manifest), true) => {
            switches.on.insert(manifest.id.clone(), found.hash.clone());
        }
        (Ok(manifest), false) => {
            switches.on.remove(&manifest.id);
        }
        (Err(error), true) => return Err(format!("{file} cannot be turned on: {error}")),
        (Err(_), false) => {
            let stem = file.trim_end_matches(&format!(".{EXTENSION}"));
            switches.on.remove(stem);
        }
    }
    let path = switches_path(home);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(&switches).map_err(|error| error.to_string())?;
    crate::hook::write_whole(&path, &format!("{text}\n"))
}

/// A manifest as the settings list it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    /// The file's name in the manifests' folder.
    pub file: String,
    /// The harness's id, product and program, where the file reads.
    pub id: Option<String>,
    pub product: Option<String>,
    pub binary: Option<String>,
    /// The commands it runs: a conversation's, a new terminal session's and
    /// a resumed one's, where it has each.
    pub conversation: Option<String>,
    pub terminal: Option<String>,
    pub resume: Option<String>,
    /// Whether its conversations run in Chord, and whether its turns are
    /// heard.
    pub integrated: bool,
    pub heard: bool,
    /// Whether the switch is on for the file as it is now.
    pub on: bool,
    /// Whether the switch was on for this id and the file changed since.
    pub changed: bool,
    /// Whether this core offers the harness: it was on, and read without an
    /// error, as the core started. A switch that differs from it takes
    /// effect on the next start.
    pub running: bool,
    /// Where its program is on the PATH, for one that reads.
    pub found: Option<String>,
    /// Why it adds no harness: it does not read, or its id is taken.
    pub error: Option<String>,
}

/// Every manifest file on the machine whose home is `home`, as the settings
/// list it, against `registry`, the harnesses this core offers, and the
/// captured environment `vars`.
pub fn list(
    home: &Path,
    registry: &crate::adapter::Registry,
    vars: &std::collections::HashMap<String, String>,
) -> Vec<Listed> {
    let switches = switches(home);
    let all = found(home);
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    for found in &all {
        if let Ok(manifest) = &found.manifest {
            *ids.entry(manifest.id.clone()).or_default() += 1;
        }
    }
    all.into_iter()
        .map(|found| {
            let on = is_on(&switches, &found);
            let manifest = found.manifest.as_ref().ok();
            let error = match &found.manifest {
                Err(error) => Some(error.clone()),
                Ok(manifest) => taken(registry, manifest, ids[&manifest.id]),
            };
            Listed {
                id: manifest.map(|manifest| manifest.id.clone()),
                product: manifest.map(|manifest| manifest.product.clone()),
                binary: manifest.map(|manifest| manifest.binary.clone()),
                conversation: manifest.and_then(Manifest::conversation_command),
                terminal: manifest.map(Manifest::terminal_command),
                resume: manifest.and_then(Manifest::resume_command),
                integrated: manifest.is_some_and(|manifest| manifest.conversation.is_some()),
                heard: manifest.is_some_and(|manifest| manifest.caps().heard),
                on,
                changed: !on
                    && manifest.is_some_and(|manifest| switches.on.contains_key(&manifest.id)),
                running: manifest.is_some_and(|manifest| {
                    registry
                        .adapter_for(&manifest.id)
                        .is_some_and(|harness| harness.source() == Some(found.file.as_str()))
                }),
                found: manifest
                    .and_then(|manifest| crate::env::find_on_path(vars, &manifest.binary))
                    .map(|path| path.to_string_lossy().to_string()),
                error,
                file: found.file,
            }
        })
        .collect()
}

/// Why a manifest that reads adds no harness: a built-in harness has its
/// id, or another file gives the same id.
fn taken(registry: &crate::adapter::Registry, manifest: &Manifest, files: usize) -> Option<String> {
    if let Some(harness) = registry
        .adapter_for(&manifest.id)
        .filter(|harness| harness.source().is_none())
    {
        return Some(format!(
            "its id {:?} is {}'s, which is built in; give this harness an id of its own",
            manifest.id,
            harness.describe().product
        ));
    }
    (files > 1).then(|| {
        format!(
            "another file gives the id {:?} too; only one harness can have it",
            manifest.id
        )
    })
}

/// The manifests that are on and read without an error, each with its
/// file's name, for a registry to add: each whose id no other file gives
/// too.
pub fn turned_on(home: &Path) -> Vec<(String, Manifest)> {
    let switches = switches(home);
    let all = found(home);
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    for found in &all {
        if let Ok(manifest) = &found.manifest {
            *ids.entry(manifest.id.clone()).or_default() += 1;
        }
    }
    all.into_iter()
        .filter(|found| is_on(&switches, found))
        .filter_map(|found| Some((found.file, found.manifest.ok()?)))
        .filter(|(_, manifest)| ids[&manifest.id] == 1)
        .collect()
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
pub(crate) mod tests;
