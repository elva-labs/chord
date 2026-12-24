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
//! Owner-approved changes update the running registry when no session uses
//! the entry. External file and switch changes wait until the next start.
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
pub(crate) const EXTENSION: &str = "toml";

/// The file under Chord's own folder that holds which manifests are on.
/// It is kept outside the manifests' folder, so what arrives in that folder
/// never turns a harness on.
pub const SWITCHES: &str = "harness-switches.json";

/// The longest `version_pattern` read, in characters.
const MAX_PATTERN: usize = 200;

/// The largest manifest read. A manifest is a few dozen lines.
pub(crate) const LARGEST: u64 = 64 * 1024;

/// The placeholders an argument template takes, each in the templates for
/// one value.
const SESSION: &str = "{session}";
const MODEL: &str = "{model}";
const EFFORT: &str = "{effort}";
const MODE: &str = "{mode}";
const PROMPT: &str = "{prompt}";

/// Environment variables that change which program runs, what a program
/// loads as it starts, or the shell it runs under. A manifest sets none of
/// them, in `conversation.env` or as `dir_var`, since the command the user
/// approved would then run something else. An entry ending in `*` names
/// every variable that begins with what comes before it. Names are
/// compared without regard to case, as Windows compares them.
const REFUSED_VARS: &[&str] = &[
    "PATH",
    "PATHEXT",
    "COMSPEC",
    "HOME",
    "USERPROFILE",
    "SHELL",
    "ENV",
    "BASH_ENV",
    "BASH_FUNC_*",
    "ZDOTDIR",
    "PROMPT_COMMAND",
    "IFS",
    "LD_*",
    "DYLD_*",
    "NODE_OPTIONS",
    "NODE_PATH",
    "ELECTRON_RUN_AS_NODE",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "PYTHONHOME",
    "PYTHONUSERBASE",
    "PERL5LIB",
    "PERL5OPT",
    "PERLLIB",
    "PERL5DB",
    "RUBYOPT",
    "RUBYLIB",
    "GEM_HOME",
    "GEM_PATH",
    "LUA_PATH*",
    "LUA_CPATH*",
    "LUA_INIT*",
    "CLASSPATH",
    "JAVA_TOOL_OPTIONS",
    "_JAVA_OPTIONS",
    "JDK_JAVA_OPTIONS",
    "GIT_*",
    "EDITOR",
    "VISUAL",
    "PAGER",
    "BROWSER",
    "SSH_ASKPASS",
    "SUDO_ASKPASS",
];

/// Whether a manifest may not set the variable `name`: it is among
/// [`REFUSED_VARS`].
fn refused_var(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    REFUSED_VARS
        .iter()
        .any(|refused| match refused.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == *refused,
        })
}

/// Whether `name` is an environment variable's name: letters, digits and
/// `_`, not beginning with a digit.
fn is_var_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `c` is a character that does not show as itself: a control
/// character, or one that changes the direction or joins of the text
/// around it without being seen.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// `text` with each hidden character written as its code, `\u{202e}`.
pub(crate) fn escaped(text: &str) -> String {
    text.chars()
        .map(|c| {
            if hidden(c) {
                format!("\\u{{{:x}}}", u32::from(c))
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// `text` from the file as an error quotes it: in backticks, which the
/// settings draw as code, with each hidden character written as its code.
pub(crate) fn code(text: &str) -> String {
    format!("`{}`", escaped(text).replace('`', "'"))
}

/// The error a switch turned on gives when the file's bytes are not the
/// ones the settings listed.
pub const CHANGED: &str = "the file changed; check it again";

/// How a program's version output tells it from another of the same name:
/// the arguments that print the version, and what the output must match.
#[derive(Debug, Clone)]
pub struct Identity {
    pub args: Vec<String>,
    pub pattern: regex::Regex,
}

impl Identity {
    /// The identity for `pattern`, or what is wrong with it. The expression
    /// is bounded in length and in compiled size.
    pub fn new(args: &[String], pattern: &str) -> Result<Self, (String, Option<String>)> {
        if pattern.chars().count() > MAX_PATTERN {
            return Err((format!("is longer than {MAX_PATTERN} characters"), None));
        }
        let pattern = regex::RegexBuilder::new(pattern)
            .size_limit(1 << 20)
            .build()
            .map_err(|error| {
                let said = error.to_string();
                let said = said.lines().last().unwrap_or("").trim();
                let said = said.strip_prefix("error: ").unwrap_or(said);
                (
                    "is not a regular expression".to_string(),
                    Some(said.to_string()),
                )
            })?;
        Ok(Self {
            args: args.to_vec(),
            pattern,
        })
    }
}

/// What is on the PATH under a manifest's program name.
#[derive(Debug, Clone, PartialEq)]
pub enum Located {
    None,
    /// The program, which is the harness's.
    Is(PathBuf),
    /// A program whose version output does not match the manifest's
    /// pattern, so it is another program of the same name.
    Other(PathBuf),
    /// A program whose version could not be read: it did not start or did
    /// not answer in time.
    Unchecked(PathBuf),
}

impl Located {
    /// The program, or why it is not to be started: `product` names the
    /// harness and `binary` the program it looks for.
    pub fn program(self, binary: &str, product: &str) -> Result<PathBuf, String> {
        match self {
            Located::Is(path) => Ok(path),
            Located::None => Err(format!(
                "{binary} was not found on your PATH. Install {product}, or check that it is on the PATH \
                 your login shell sets up."
            )),
            Located::Other(path) => Err(format!(
                "`{}` is not {product}: its version does not match what {product} prints. \
                 Remove or rename it, or put {product} ahead of it on the PATH.",
                path.display()
            )),
            Located::Unchecked(path) => Err(format!(
                "`{}` could not be run to check that it is {product}: it did not start or did not print its \
                 version in time. Try again.",
                path.display()
            )),
        }
    }
}

type Verdicts =
    std::collections::HashMap<(PathBuf, Option<std::time::SystemTime>, u64, String), bool>;

/// Finds `binary` on the PATH. Given an identity, the program found must
/// print a version that matches it. A verdict from a run that finished is
/// kept for as long as the file is the same, so the program runs once; a
/// run that failed to start or to answer is not kept.
pub fn locate(
    vars: &std::collections::HashMap<String, String>,
    binary: &str,
    identity: Option<&Identity>,
) -> Located {
    locate_with_timeout(
        vars,
        binary,
        identity,
        std::time::Duration::from_secs(5),
        None,
    )
}

pub(crate) fn locate_with_timeout(
    vars: &std::collections::HashMap<String, String>,
    binary: &str,
    identity: Option<&Identity>,
    timeout: std::time::Duration,
    cancel: Option<&crate::short_lived::Cancel>,
) -> Located {
    static KEPT: std::sync::OnceLock<std::sync::Mutex<Verdicts>> = std::sync::OnceLock::new();
    let Some(path) = crate::env::find_on_path(vars, binary) else {
        return Located::None;
    };
    let Some(identity) = identity else {
        return Located::Is(path);
    };
    let meta = std::fs::metadata(&path).ok();
    let key = (
        path.clone(),
        meta.as_ref().and_then(|meta| meta.modified().ok()),
        meta.as_ref().map_or(0, std::fs::Metadata::len),
        format!(
            "{}\n{}",
            identity.pattern.as_str(),
            identity.args.join("\n")
        ),
    );
    let kept = KEPT.get_or_init(Default::default);
    let known = kept.lock().ok().and_then(|kept| kept.get(&key).copied());
    let Some(matches) = known.or_else(|| {
        let matches = prints(&path, identity, vars, timeout, cancel)?;
        if let Ok(mut kept) = kept.lock() {
            kept.insert(key, matches);
        }
        Some(matches)
    }) else {
        return Located::Unchecked(path);
    };
    if matches {
        Located::Is(path)
    } else {
        Located::Other(path)
    }
}

/// Whether `program` run with the identity's arguments prints a version
/// that matches, or None where the run did not finish. What it prints to
/// standard output is matched as one text, with `\r\n` as `\n` and the
/// end trimmed.
fn prints(
    program: &Path,
    identity: &Identity,
    vars: &std::collections::HashMap<String, String>,
    timeout: std::time::Duration,
    cancel: Option<&crate::short_lived::Cancel>,
) -> Option<bool> {
    let folder = ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|key| vars.get(*key))
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let mut command = crate::adapter::process(program, vars);
    crate::adapter::prepare_process(&mut command, &folder, vars);
    command
        .args(&identity.args)
        .stdout(std::process::Stdio::piped());
    let (status, text) = crate::setup::run_cancellable(&mut command, timeout, cancel)?;
    let text = text.replace("\r\n", "\n");
    Some(status.success() && identity.pattern.is_match(text.trim_end()))
}

/// A harness as its manifest describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub product: String,
    pub name: String,
    pub binary: String,
    /// The arguments that make the program print its version.
    pub version: Vec<String>,
    /// A regular expression the output of the version command must match
    /// for the program found to be this harness's, where one is given.
    pub version_pattern: Option<String>,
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
    /// The arguments after the program that sign in at its own prompt in a
    /// terminal, where they differ from none.
    pub terminal: Option<Vec<String>>,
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
    /// Project-relative settings and plugin paths that require approval.
    pub config_paths: Vec<String>,
    /// The arguments that start the program speaking ACP on its stdio.
    pub args: Vec<String>,
    /// Whether a message sent while a turn runs goes into that turn.
    pub steers: bool,
    pub compact: Option<String>,
    /// The mode that never edits the project, which reading only is held
    /// by. None holds it by refusing every edit the agent asks about.
    pub reads_only_mode: Option<String>,
    /// Whether the agent offers its modes over ACP. One that offers none
    /// is taken to run in the asks-first mode, which its arguments must
    /// hold it in, and a conversation of it is put in no other.
    pub modes: bool,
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

    /// What its conversation sets in the environment, as the settings show
    /// it: each entry as `KEY=value`, the value as [`shown_args`] shows an
    /// argument. None where it sets nothing.
    pub fn env_line(&self) -> Option<String> {
        let env = &self.conversation.as_ref()?.env;
        (!env.is_empty()).then(|| {
            env.iter()
                .map(|(key, value)| format!("{key}={}", shown_args(std::slice::from_ref(value))))
                .collect::<Vec<_>>()
                .join(" ")
        })
    }

    /// How the program's version output is held to `version_pattern`,
    /// where there is one.
    pub fn identity(&self) -> Option<Identity> {
        self.version_pattern
            .as_deref()
            .and_then(|pattern| Identity::new(&self.version, pattern).ok())
    }

    /// The program on the PATH, held to `version_pattern` where there is one.
    pub fn locate(&self, vars: &std::collections::HashMap<String, String>) -> Located {
        locate(vars, &self.binary, self.identity().as_ref())
    }

    /// The shell or interpreter that runs code from the arguments of one of
    /// the manifest's commands, as the manifest names it: its program, or
    /// the one `env` starts. None where every command runs a plain program.
    pub fn interpreter(&self) -> Option<String> {
        let sign_in = [
            self.sign_in.terminal.as_deref(),
            Some(self.sign_in.browser.as_slice()),
            Some(self.sign_in.status.as_slice()),
        ];
        let terminal = [
            Some(self.terminal.new.as_slice()),
            self.terminal.resume.as_deref(),
        ];
        let conversation = self.conversation.as_ref().map(|c| c.args.as_slice());
        std::iter::once(Some(self.version.as_slice()))
            .chain(sign_in)
            .chain(terminal)
            .chain(std::iter::once(conversation))
            .flatten()
            .find_map(|args| code_runner(&self.binary, args))
    }

    /// The command its version is checked with, as the settings show it.
    pub fn version_command(&self) -> String {
        shown(&self.binary, &self.version)
    }

    /// The command its sign-in terminal runs, as the settings show it.
    pub fn sign_in_command(&self) -> String {
        shown(
            &self.binary,
            self.sign_in.terminal.as_deref().unwrap_or_default(),
        )
    }

    /// The command line its sign-in terminal types into the shell: the
    /// program, then each argument quoted for the shell the terminal runs
    /// where it holds anything but plain characters, in single quotes for a
    /// POSIX shell and in double quotes for the Windows command
    /// interpreter. The loader refuses an argument with a quote, `%`, `!`
    /// or a hidden character in it, so the quoted form holds nothing either
    /// shell reads as its own.
    pub fn sign_in_line(&self) -> String {
        sign_in_line_for(
            &self.binary,
            self.sign_in.terminal.as_deref(),
            cfg!(windows),
        )
    }

    /// The command that signs in through the browser, as the settings show
    /// it, where the manifest gives one.
    pub fn sign_in_browser_command(&self) -> Option<String> {
        (!self.sign_in.browser.is_empty()).then(|| shown(&self.binary, &self.sign_in.browser))
    }

    /// The command that says whether it is signed in, as the settings show
    /// it, where the manifest gives one.
    pub fn status_command(&self) -> Option<String> {
        (!self.sign_in.status.is_empty()).then(|| shown(&self.binary, &self.sign_in.status))
    }

    /// The harness's description, as the core and the window know it.
    pub fn describe(&self) -> Description {
        self.describe_with_policies(crate::conversation_policy::ENABLED)
    }

    fn describe_with_policies(&self, enabled: bool) -> Description {
        let owned = |text: &str| Cow::Owned(text.to_string());
        let list = |items: &[String]| -> Cow<'static, [Cow<'static, str>]> {
            Cow::Owned(items.iter().map(|item| owned(item)).collect())
        };
        let page = self.sign_in.page.as_deref().unwrap_or("a sign-in page");
        let terminal = self.sign_in_line();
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
                terminal: owned(&terminal),
                browser: list(&self.sign_in.browser),
                status: list(&self.sign_in.status),
                page: owned(page),
                setup_command: owned(&terminal),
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
            trust_scope: None,
            goal_check: Cow::Borrowed(""),
            goal_met_checked: false,
            reads_only: self.reads_only_hold(),
            conversation_policies: (enabled && self.conversation.is_some())
                .then_some(crate::conversation_policy::MODES),
            modes: Cow::Owned(self.modes.iter().map(Mode::described).collect()),
        }
    }

    /// How a conversation of it is held to reading only: by the mode the
    /// manifest names for it, else by refusing the edits it asks about.
    fn reads_only_hold(&self) -> crate::adapter::ReadsOnlyHold {
        let mode = self
            .conversation
            .as_ref()
            .and_then(|conversation| conversation.reads_only_mode.as_deref());
        match mode {
            Some(mode) => crate::adapter::ReadsOnlyHold::Mode {
                mode: Cow::Owned(mode.to_string()),
            },
            None => crate::adapter::ReadsOnlyHold::Asks,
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
            // A manifest says nothing of forking, so a conversation of an
            // added harness is never forked in Chord and its terminal names
            // no command for it.
            forks: false,
            forks_at_message: false,
            fork_command: None,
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

/// A command line as the settings show it: the program, then its
/// arguments as [`shown_args`] shows them.
fn shown(binary: &str, args: &[String]) -> String {
    let args = shown_args(args);
    if args.is_empty() {
        escaped(binary)
    } else {
        format!("{} {args}", escaped(binary))
    }
}

/// Arguments as the settings show them, each in double quotes where it is
/// empty or holds a space, a quote, a backslash or a hidden character.
/// Within the quotes a quote and a backslash are escaped and a hidden
/// character is written as its code, so what is shown cannot read
/// differently from what runs.
fn shown_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            let plain = !arg.is_empty()
                && !arg
                    .chars()
                    .any(|c| c.is_whitespace() || hidden(c) || c == '"' || c == '\\');
            if plain {
                arg.clone()
            } else {
                let inside = escaped(&arg.replace('\\', "\\\\").replace('"', "\\\""));
                format!("\"{inside}\"")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sign-in line for `binary` and its arguments, for the Windows
/// command interpreter where `windows` holds and a POSIX shell otherwise.
pub(crate) fn sign_in_line_for(binary: &str, args: Option<&[String]>, windows: bool) -> String {
    std::iter::once(binary.to_string())
        .chain(
            args.into_iter()
                .flatten()
                .map(|arg| quoted_for_shell(arg, windows)),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

/// `arg` as the shell reads it as one word: as it is where it holds only
/// plain characters, else in single quotes for a POSIX shell or double
/// quotes for the Windows command interpreter. It holds no quote, `%` or
/// `!`, which the loader refuses in an argument typed into a shell, and
/// the interpreter reads every other character inside double quotes as
/// itself. Backslashes at its end are doubled there, so that the program
/// reads them as they are and the closing quote as the end.
fn quoted_for_shell(arg: &str, windows: bool) -> String {
    let plain_too = if windows { "_@+:./-" } else { "_@%+=:,./-" };
    let plain = !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || plain_too.contains(c));
    if plain {
        arg.to_string()
    } else if windows {
        let trailing = arg.len() - arg.trim_end_matches('\\').len();
        format!("\"{arg}{}\"", "\\".repeat(trailing))
    } else {
        format!("'{arg}'")
    }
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
        "version_pattern",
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
            "the id {} is not lowercase letters and digits in words joined by dashes",
            code(&id)
        ));
    }
    if is_device(&id) {
        return Err(format!(
            "the id {} is a name Windows keeps for a device, so its file cannot be written there; pick another",
            code(&id)
        ));
    }
    if id != stem {
        return Err(format!(
            "the id {} differs from the file's name; name the file {}",
            code(&id),
            code(&format!("{id}.{EXTENSION}"))
        ));
    }
    let product = top.required_str("product")?;
    let name = top.str("name")?.unwrap_or_else(|| product.clone());
    for (key, text) in [("product", &product), ("name", &name)] {
        if text.chars().any(hidden) {
            return Err(format!(
                "{} has a hidden character in {}, so it could read as another harness's name",
                code(key),
                code(text)
            ));
        }
    }
    let binary = top.required_str("binary")?;
    if !is_program_name(&binary) {
        return Err(format!(
            "{} {} is not a program's name: give the name it has on the PATH, in letters, digits and {}",
            code("binary"),
            code(&binary),
            code("._+-")
        ));
    }
    let version = top
        .arguments("version")?
        .unwrap_or_else(|| vec!["--version".into()]);
    let version_pattern = top.str("version_pattern")?;
    if let Some(pattern) = &version_pattern {
        if let Err((said, detail)) = Identity::new(&version, pattern) {
            let line = text
                .lines()
                .position(|line| {
                    let key = line.trim_start().trim_start_matches(['"', '\'']);
                    key.starts_with("version_pattern")
                })
                .map_or(String::new(), |index| format!(" on line {}", index + 1));
            let detail = detail.map_or(String::new(), |detail| format!(": {detail}"));
            return Err(format!("{} {said}{line}{detail}", code("version_pattern")));
        }
    }
    let oldest = match top.str("oldest")? {
        None => None,
        Some(oldest) => Some(crate::version::numbers(&oldest).ok_or_else(|| {
            format!(
                "{} {} is not a version such as 1.2.3",
                code("oldest"),
                code(&oldest)
            )
        })?),
    };
    let dir_var = top.str("dir_var")?.unwrap_or_default();
    if dir_var == crate::adapter::HOME_VAR {
        return Err(format!(
            "{} {} moves the whole home, which only a built-in harness can run its accounts under; name the harness's own variable, or leave it out",
            code("dir_var"),
            code(&dir_var)
        ));
    }
    if !dir_var.is_empty() && !is_var_name(&dir_var) {
        return Err(format!(
            "{} {} is not a variable's name: letters, digits and {}, not beginning with a digit",
            code("dir_var"),
            code(&dir_var),
            code("_")
        ));
    }
    if refused_var(&dir_var) {
        return Err(format!(
            "{} {} changes how a program is found or loaded, so Chord does not set it for a manifest; name the harness's own variable",
            code("dir_var"),
            code(&dir_var)
        ));
    }
    let default_dir = top.str("default_dir")?.unwrap_or_else(|| format!(".{id}"));
    if !is_inside(&default_dir) {
        return Err(format!(
            "{} {} is not a folder inside the home, such as {}",
            code("default_dir"),
            code(&default_dir),
            code(&format!(".{id}"))
        ));
    }
    let install = top.str("install")?;
    let docs = top.required_str("docs")?;

    let sign_in = match top.table("sign_in")? {
        None => ManifestSignIn::default(),
        Some(table) => {
            table.only(&["terminal", "browser", "status", "page"])?;
            if table.table.get("terminal").and_then(Item::as_str).is_some() {
                return Err(format!(
                    "{} is a list of the arguments after {}, such as {}, never a shell line",
                    code("sign_in.terminal"),
                    code("binary"),
                    code("[\"login\"]")
                ));
            }
            let terminal = table.arguments("terminal")?;
            if let Some(arg) = terminal
                .iter()
                .flatten()
                .find(|arg| arg.contains(['\'', '"']))
            {
                return Err(format!(
                    "{} has a quote in {}, which a terminal's shell would read as its own",
                    code("sign_in.terminal"),
                    code(arg)
                ));
            }
            if let Some(arg) = terminal
                .iter()
                .flatten()
                .find(|arg| arg.contains(['%', '!']))
            {
                return Err(format!(
                    "{} has a `%` or `!` in {}, which the Windows command interpreter would read as its own",
                    code("sign_in.terminal"),
                    code(arg)
                ));
            }
            ManifestSignIn {
                terminal,
                browser: table.arguments("browser")?.unwrap_or_default(),
                status: table.arguments("status")?.unwrap_or_default(),
                page: table.str("page")?,
            }
        }
    };

    let terminal = top.table("terminal")?.ok_or_else(|| {
        format!(
            "{} is missing: every harness starts in a terminal",
            code("[terminal]")
        )
    })?;
    terminal.only(&["new", "resume", "model", "effort", "mode", "prompt"])?;
    let template = |key: &str, takes: &[&str]| -> Result<Option<Vec<String>>, String> {
        let Some(args) = terminal.arguments(key)? else {
            return Ok(None);
        };
        for arg in &args {
            for placeholder in placeholders(arg) {
                if !takes.contains(&placeholder.as_str()) {
                    return Err(format!(
                        "{} names {}, which it does not take{}",
                        code(&format!("terminal.{key}")),
                        code(&placeholder),
                        match takes {
                            [] => String::new(),
                            takes => format!(
                                "; it takes {}",
                                takes
                                    .iter()
                                    .map(|take| code(take))
                                    .collect::<Vec<_>>()
                                    .join(" and ")
                            ),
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
                return Err(format!(
                    "{} does not name {}",
                    code(&format!("terminal.{key}")),
                    code(placeholder)
                ));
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
                "config_paths",
                "modes",
                "env",
            ])?;
            match table.required_str("protocol")?.as_str() {
                "acp" => {}
                other => {
                    return Err(format!(
                        "{} is {}, which Chord does not speak; it takes {}",
                        code("conversation.protocol"),
                        code(other),
                        code("acp")
                    ))
                }
            }
            let steers = match table.str("busy")?.as_deref() {
                None | Some("interrupts") => false,
                Some("steers") => true,
                Some(other) => {
                    return Err(format!(
                        "{} is {}, which is neither {} nor {}",
                        code("conversation.busy"),
                        code(other),
                        code("interrupts"),
                        code("steers")
                    ))
                }
            };
            let env = match table.table("env")? {
                None => Vec::new(),
                Some(env) => env
                    .keys()
                    .into_iter()
                    .map(|key| {
                        if !is_var_name(&key) {
                            return Err(format!(
                                "{} sets {}, which is not a variable's name",
                                code("conversation.env"),
                                code(&key)
                            ));
                        }
                        if refused_var(&key) {
                            return Err(format!(
                                "{} sets {}, which changes how a program is found or loaded, so Chord does not set it for a manifest",
                                code("conversation.env"),
                                code(&key)
                            ));
                        }
                        let value = env.required_str(&key)?;
                        if value.chars().any(hidden) {
                            return Err(format!(
                                "{} has a hidden character in its value, so what is shown would differ from what is set",
                                code(&format!("conversation.env.{key}"))
                            ));
                        }
                        Ok((key, value))
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            };
            let config_paths = table.arguments("config_paths")?.unwrap_or_default();
            if config_paths.iter().any(|path| {
                path.split('/').any(|part| {
                    matches!(part, "" | "." | "..")
                        || part.contains([':', '\\', '*', '?', '~', '$'])
                })
            }) {
                return Err(
                    "conversation.config_paths must contain literal project-relative paths".into(),
                );
            }
            Some(Conversation {
                config_paths,
                args: table.arguments("args")?.unwrap_or_default(),
                steers,
                compact: table.str("compact")?,
                reads_only_mode: table.str("reads_only_mode")?,
                modes: table.bool("modes")?.unwrap_or(true),
                env,
            })
        }
    };
    if conversation.is_some() && terminal.new.iter().any(|arg| arg.contains(SESSION)) {
        return Err(format!(
            "{new} names {session}, but a harness with a conversation mints its own ids, as an ACP agent does; leave {session} out of {new}",
            new = code("terminal.new"),
            session = code(SESSION)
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
                    .ok_or_else(|| format!("{} is missing", code(&table.path("standing"))))?;
                let standing = u8::try_from(standing)
                    .ok()
                    .filter(|standing| *standing <= 5)
                    .ok_or_else(|| {
                        format!(
                            "{} is {standing}, which is not from 0 to 5",
                            code(&table.path("standing"))
                        )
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
        return Err(format!(
            "{} lists models but {} is missing, so no start could take one",
            code("models"),
            code("terminal.model")
        ));
    }
    let efforts = top.strings("efforts")?.unwrap_or_default();
    if terminal.effort.is_some() && efforts.is_empty() {
        return Err(format!(
            "{} is given but {} lists none",
            code("terminal.effort"),
            code("efforts")
        ));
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
                    "{} is {}, which Chord does not write; it takes {}",
                    code("hooks.shape"),
                    code(&shape),
                    code("claude")
                ));
            }
            match table.str("trust")?.as_deref() {
                None | Some("none") => {}
                Some(other) => {
                    return Err(format!(
                        "{} is {}, which Chord does not keep; a harness whose hooks need trust is not heard, so leave it out",
                        code("hooks.trust"),
                        code(other)
                    ))
                }
            }
            let file = table.required_str("file")?;
            check_hooks_file(&file, &id)?;
            let events = table
                .table("events")?
                .ok_or_else(|| format!("{} is missing", code("hooks.events")))?;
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
                    return Err(format!(
                        "{} is {}, which needs a {} the records are read through",
                        code("records.from"),
                        code("acp"),
                        code("[conversation]")
                    ))
                }
                other => {
                    return Err(format!(
                        "{} is {}, which Chord does not read; it takes {} or {}",
                        code("records.from"),
                        code(other),
                        code("acp"),
                        code("none")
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
                    "{} is {}, which Chord does not read; it takes {}",
                    code("limits.from"),
                    code(other),
                    code("none")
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
        version_pattern,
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
                "the mode {} is kept but edits nothing or asks nothing; a kept mode stands from 1 to 4",
                code(&mode.id)
            ));
        }
    }
    let first: Vec<&Mode> = modes.iter().filter(|mode| mode.asks_first).collect();
    match first.as_slice() {
        [first] if first.startable && first.kept => {}
        [first] => {
            return Err(format!(
                "the mode {} is the one a session begins in, so it must be startable and kept",
                code(&first.id)
            ))
        }
        _ => {
            return Err(format!(
                "{} modes say {}; exactly one mode is the one a session begins in",
                first.len(),
                code("asks_first")
            ))
        }
    }
    if terminal.mode.is_none() && modes.iter().filter(|mode| mode.startable).count() > 1 {
        return Err(format!(
            "more than one mode starts, but {} is missing, so a start could not say which",
            code("terminal.mode")
        ));
    }
    if let Some(mode) = conversation.and_then(|conversation| conversation.reads_only_mode.as_ref())
    {
        if conversation.is_some_and(|conversation| !conversation.modes) {
            return Err(format!(
                "{} is set, but {} is false, so the agent could not be put in it",
                code("conversation.reads_only_mode"),
                code("conversation.modes")
            ));
        }
        if !modes.iter().any(|known| &known.id == mode) {
            return Err(format!(
                "{} is {}, which is not among the modes",
                code("conversation.reads_only_mode"),
                code(mode)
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
            return Err(format!("{} name {} twice", code(what), code(item)));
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

/// Whether `id` is a name Windows keeps for a device, which opens the
/// device for a file of that name whatever its extension.
fn is_device(id: &str) -> bool {
    matches!(id, "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|prefix| {
            id.strip_prefix(prefix).is_some_and(|digit| {
                digit.len() == 1 && digit != "0" && digit.as_bytes()[0].is_ascii_digit()
            })
        })
}

/// Whether `binary` is a program's name a shell reads as one plain word:
/// letters, digits and `._+-`, not beginning with `-`.
fn is_program_name(binary: &str) -> bool {
    !binary.is_empty()
        && !binary.starts_with('-')
        && binary
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
}

/// Shells and script interpreters, by the name they run under. A program
/// named here reads some of its arguments as code, so a manifest that names
/// one holds code in its commands.
const INTERPRETERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ash",
    "ksh",
    "csh",
    "tcsh",
    "nu",
    "elvish",
    "xonsh",
    "cmd",
    "powershell",
    "pwsh",
    "python",
    "pypy",
    "node",
    "nodejs",
    "deno",
    "bun",
    "osascript",
    "ruby",
    "perl",
    "php",
    "lua",
    "luajit",
    "tclsh",
    "wish",
    "rscript",
    "julia",
    "wscript",
    "cscript",
    "mshta",
    "awk",
    "gawk",
    "mawk",
    "expect",
    "groovy",
    "swift",
];

/// Whether `program` is a shell or script interpreter: its name, with any
/// directory and a Windows `.exe`, `.cmd`, `.bat` or `.com` ending removed
/// and a version such as `python3.12` or `ruby3.2` read as the name alone,
/// is one of those in [`INTERPRETERS`]. Case does not matter.
pub fn is_interpreter(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let lower = name.to_ascii_lowercase();
    let stem = [".exe", ".cmd", ".bat", ".com"]
        .iter()
        .find_map(|ending| lower.strip_suffix(ending))
        .unwrap_or(&lower);
    let base = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    INTERPRETERS.contains(&base)
}

/// The shell or interpreter that runs code from `args` when `program` is
/// run with them: `program` itself where it is one, or where it is `env`,
/// the program `env` starts (after its options, the values of `-u` and
/// `-C`, and its `NAME=value` settings, or the first word of `-S`), where
/// that is one.
pub fn code_runner(program: &str, args: &[String]) -> Option<String> {
    if is_interpreter(program) {
        return Some(program.to_string());
    }
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.to_ascii_lowercase();
    if name != "env" && name != "env.exe" {
        return None;
    }
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let split = match arg.as_str() {
            "--" => return rest.next().and_then(|started| code_runner(started, &[])),
            "-u" | "--unset" | "-C" | "--chdir" => {
                rest.next();
                continue;
            }
            "-S" | "--split-string" => rest.next().map(String::as_str),
            _ => arg
                .strip_prefix("--split-string=")
                .or_else(|| arg.strip_prefix("-S").filter(|value| !value.is_empty())),
        };
        if let Some(split) = split {
            let words: Vec<String> = split.split_whitespace().map(str::to_string).collect();
            let (first, more) = words.split_first()?;
            return code_runner(first, more);
        }
        if arg.starts_with('-') || arg.contains('=') {
            continue;
        }
        return code_runner(arg, &[]);
    }
    None
}

/// Whether `path` is a relative path that stays inside the folder it is
/// joined to: only names, with no `..`, root, drive or backslash.
fn is_inside(path: &str) -> bool {
    let inside = Path::new(path);
    !path.contains('\\')
        && !inside.is_absolute()
        && inside.components().next().is_some()
        && inside
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Fails unless `file` is a JSON file in a project under a folder whose
/// name begins with a dot, and none of a built-in harness's: not in a
/// folder a built-in installer reads as its own, nor a file one writes.
/// Names are compared without regard to case, as a Mac's disk does.
fn check_hooks_file(file: &str, id: &str) -> Result<(), String> {
    let example = code(&format!(".{id}/hooks.json"));
    if !is_inside(file) {
        return Err(format!(
            "{} {} is not a path inside a project, such as {example}",
            code("hooks.file"),
            code(file)
        ));
    }
    let path = Path::new(file);
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let json = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
    if parts.len() < 2 || !parts[0].starts_with('.') || !json {
        return Err(format!(
            "{} {} is not a JSON file under a folder whose name begins with a dot, such as {example}",
            code("hooks.file"),
            code(file)
        ));
    }
    let same = |other: &Path| {
        let other: Vec<String> = other
            .components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        other == parts
    };
    let registry = crate::adapter::Registry::default();
    for harness in registry.adapters() {
        let Some(installer) = harness.installer() else {
            continue;
        };
        let theirs = installer
            .own_folders()
            .iter()
            .any(|folder| folder.to_lowercase() == parts[0])
            || installer
                .files()
                .iter()
                .any(|theirs| same(Path::new(theirs)))
            || same(&installer.settings(Path::new("")));
        if theirs {
            return Err(format!(
                "{} {} is among {}'s own files, which Chord writes or reads for it; name a file under a folder of this harness's own, such as {example}",
                code("hooks.file"),
                code(file),
                harness.describe().product
            ));
        }
    }
    Ok(())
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
            Some(key) => Err(format!(
                "{} is not a key Chord knows",
                code(&self.path(key))
            )),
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
                Some(_) => Err(format!("{} is empty", code(&self.path(key)))),
                None => Err(format!("{} is not a string", code(&self.path(key)))),
            },
        }
    }

    fn required_str(&self, key: &str) -> Result<String, String> {
        self.str(key)?
            .ok_or_else(|| format!("{} is missing", code(&self.path(key))))
    }

    fn bool(&self, key: &str) -> Result<Option<bool>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_bool()
                .map(Some)
                .ok_or_else(|| format!("{} is not true or false", code(&self.path(key)))),
        }
    }

    fn integer(&self, key: &str) -> Result<Option<i64>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_integer()
                .map(Some)
                .ok_or_else(|| format!("{} is not a whole number", code(&self.path(key)))),
        }
    }

    fn strings(&self, key: &str) -> Result<Option<Vec<String>>, String> {
        if self.table.get(key).is_none() {
            return Ok(None);
        }
        let not = || format!("{} is not a list of strings", code(&self.path(key)));
        let array = self.value(key).and_then(Value::as_array).ok_or_else(not)?;
        array
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(not))
            .collect::<Result<Vec<_>, String>>()
            .map(Some)
    }

    /// A list of a command's arguments: strings with no control
    /// character, which no argument a harness takes needs.
    fn arguments(&self, key: &str) -> Result<Option<Vec<String>>, String> {
        let args = self.strings(key)?;
        if let Some(arg) = args.iter().flatten().find(|arg| arg.chars().any(hidden)) {
            return Err(format!(
                "{} has a hidden character in {}, so what is shown would differ from what runs",
                code(&self.path(key)),
                code(arg)
            ));
        }
        Ok(args)
    }

    fn table(&self, key: &str) -> Result<Option<Table<'a>>, String> {
        match self.table.get(key) {
            None => Ok(None),
            Some(item) => item
                .as_table_like()
                .map(|table| Some(Table::new(table, &self.path(key))))
                .ok_or_else(|| format!("{} is not a table", code(&self.path(key)))),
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
        let not = || format!("{} is not a list of tables", code(&self.path(key)));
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

/// A manifest file as it was found: its name, the hash of its bytes where
/// they could be read, and the harness it describes or why it describes
/// none.
#[derive(Debug, Clone)]
pub struct Found {
    pub file: String,
    pub hash: Option<String>,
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
pub(crate) fn read_one(path: &Path) -> Found {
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
    let hash = bytes.as_ref().ok().map(|bytes| hash(bytes));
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
pub(crate) fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Which manifests are on, by id, each with the hash of the bytes it was
/// turned on with.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize, Serialize)]
pub struct Switches {
    #[serde(default, deserialize_with = "crate::newer_keys::table")]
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
pub(crate) fn is_on(switches: &Switches, found: &Found) -> bool {
    let Ok(manifest) = &found.manifest else {
        return false;
    };
    found
        .hash
        .as_ref()
        .is_some_and(|hash| switches.on.get(&manifest.id) == Some(hash))
}

/// The stem of `file`, a manifest's file name in the folder, or why it is
/// not one. The name is a single plain component ending in the extension:
/// no separator, no drive or stream (`:`), and not `.` or `..`, so joined
/// to the folder it names a file in the folder on every platform.
pub(crate) fn file_stem(file: &str) -> Result<&str, String> {
    file.strip_suffix(&format!(".{EXTENSION}"))
        .filter(|stem| {
            !stem.is_empty()
                && *stem != "."
                && *stem != ".."
                && !file.contains(['/', '\\', ':', '\0'])
                && Path::new(file).file_name() == Some(std::ffi::OsStr::new(file))
        })
        .ok_or_else(|| format!("{} is not a manifest's file name", code(file)))
}

/// Why `id`, the name of a manifest that arrives through the account, is
/// not one this machine writes: it is not an id a manifest can have, or
/// its file's name is not a plain name in the folder. None when it is.
pub(crate) fn synced_id_problem(id: &str) -> Option<String> {
    if !is_id(id) {
        return Some(format!("{} is not a harness's id", code(id)));
    }
    if is_device(id) {
        return Some(format!("{} is a name Windows keeps for a device", code(id)));
    }
    file_stem(&format!("{id}.{EXTENSION}")).err()
}

/// Turns the manifest in `file` on or off. A manifest is turned on only
/// as it was shown: `hash` is the hash its listing gave, and bytes that
/// hash differently now are refused with [`CHANGED`]. Only a manifest that
/// reads without an error, and whose program is on the PATH in `vars`, is
/// turned on, and the switch holds the hash of the bytes it was read with.
/// The PATH is only searched; nothing is run.
pub fn set(
    home: &Path,
    file: &str,
    on: bool,
    hash: Option<&str>,
    vars: &std::collections::HashMap<String, String>,
) -> Result<(), String> {
    file_stem(file)?;
    let found = read_one(&folder(home).join(file));
    if on && (hash.is_none() || found.hash.as_deref() != hash) {
        return Err(CHANGED.into());
    }
    let mut switches = switches(home);
    match (&found.manifest, on) {
        (Ok(manifest), true) if crate::env::find_on_path(vars, &manifest.binary).is_none() => {
            return Err(format!(
                "{} is not on this machine's PATH, so there is nothing to turn on; install it, then check again",
                code(&manifest.binary)
            ));
        }
        (Ok(manifest), true) => {
            let hash = found.hash.clone().unwrap_or_default();
            switches.on.insert(manifest.id.clone(), hash);
        }
        (Ok(manifest), false) => {
            switches.on.remove(&manifest.id);
        }
        (Err(error), true) => return Err(format!("{} cannot be turned on: {error}", code(file))),
        (Err(_), false) => {
            let stem = file.trim_end_matches(&format!(".{EXTENSION}"));
            switches.on.remove(stem);
        }
    }
    save_switches(home, &switches)
}

/// Removes the manifest in `file` from this machine: deletes the file,
/// where its bytes still hash as `hash`, the hash its listing gave, and
/// drops its switch, so the same bytes put back later are off. A file that
/// changed or went since it was listed is left as it is and refused with
/// [`CHANGED`]; a link or anything but a plain file is refused. A harness
/// the running core offers from the file stays until the next start.
pub fn remove(home: &Path, file: &str, hash: &str) -> Result<(), String> {
    let stem = file_stem(file)?;
    let path = folder(home).join(file);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(format!(
                "{} is a link or not a plain file, so Chord does not remove it",
                code(file)
            ))
        }
        Ok(_) => {}
        Err(_) => return Err(CHANGED.into()),
    }
    if read_one(&path).hash.as_deref() != Some(hash) {
        return Err(CHANGED.into());
    }
    std::fs::remove_file(&path)
        .map_err(|error| format!("could not remove {}: {error}", path.display()))?;
    // A manifest's id is its file's stem, so the stem names its switch
    // whether or not the file read.
    let mut switches = switches(home);
    if switches.on.remove(stem).is_some() {
        save_switches(home, &switches)?;
    }
    Ok(())
}

/// Writes the switches on the machine whose home is `home`. A switch that
/// does not read is not kept: turning a manifest off or removing it could
/// not take it away, and another version would find it on.
pub(crate) fn save_switches(home: &Path, switches: &Switches) -> Result<(), String> {
    let path = switches_path(home);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    }
    let text = crate::newer_keys::kept(&path, &[&[]], switches)
        .and_then(|kept| serde_json::to_string_pretty(&kept))
        .map_err(|error| error.to_string())?;
    crate::hook::write_whole(&path, &format!("{text}\n"))
}

/// A manifest as the settings list it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub loaded: Option<Loaded>,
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
    /// Whether this file differs from an adapter retained for a running session.
    /// Absent on daemons that require a restart for every change.
    pub pending: Option<bool>,
    /// A removed file whose adapter remains in use.
    pub removed: bool,
    /// The hex SHA-256 of the bytes this listing read, which turning it on
    /// gives back. None where the file could not be read.
    pub hash: Option<String>,
    /// The other commands it runs, as the settings show them: its version
    /// check, its sign-in terminal, its sign-in through the browser and
    /// its sign-in status, where it has each.
    pub version: Option<String>,
    pub sign_in: Option<String>,
    pub sign_in_browser: Option<String>,
    pub status: Option<String>,
    /// The arguments each start adds for a model, an effort, a mode and a
    /// first prompt, as the settings show them, where it has each.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub prompt: Option<String>,
    /// The file in each project its hooks are written into, where it has
    /// hooks.
    pub hooks_file: Option<String>,
    /// What its conversation sets in the environment, as `KEY=value`
    /// entries, where it sets anything.
    pub env: Option<String>,
    /// The shell or interpreter its commands start, as the file names it,
    /// whose arguments are code that program runs.
    pub interpreter: Option<String>,
    /// Where its program is on the PATH, for one that reads.
    pub found: Option<String>,
    /// Where a program of its name is on the PATH when its version output
    /// does not match `version_pattern`, so it is another program's.
    pub other: Option<String>,
    /// Why it adds no harness: it does not read, or its id is taken.
    pub error: Option<String>,
    /// The name of the machine the file came from through the account,
    /// for a file that is off and holds the text another machine wrote
    /// last. Empty where that machine's name is not known. A label only:
    /// records are not signed per machine.
    pub from: Option<String>,
    /// For a harness the running core offers whose file a removal from
    /// the account deleted, the name of the machine it was removed on,
    /// empty where it is not known. The file is gone, so nothing else is
    /// listed of it but its name.
    pub removed_by: Option<String>,
    /// How many other machines of the account a removal reaches, where the
    /// manifests sync.
    pub others: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Loaded {
    pub product: String,
    pub binary: String,
    pub terminal: String,
    pub conversation: Option<String>,
    pub resume: Option<String>,
    pub version: String,
    pub sign_in: String,
    pub sign_in_browser: Option<String>,
    pub status: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub prompt: Option<String>,
    pub hooks_file: Option<String>,
    pub env: Option<String>,
    pub interpreter: Option<String>,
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
    let mut listed: Vec<Listed> = all
        .into_iter()
        .map(|found| {
            let on = is_on(&switches, &found);
            let manifest = found.manifest.as_ref().ok();
            // Only the exact loaded file may run an identity check. Switches
            // written outside Chord do not approve commands for this core.
            let located = manifest.map(|manifest| {
                if registry.manifest_hash(&manifest.id) == found.hash.as_deref()
                    && found.hash.is_some()
                    && registry
                        .adapter_for(&manifest.id)
                        .is_some_and(|h| h.source() == Some(found.file.as_str()))
                {
                    manifest.locate(vars)
                } else {
                    crate::env::find_on_path(vars, &manifest.binary)
                        .map_or(Located::None, Located::Is)
                }
            });
            let located = located.as_slice();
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
                pending: Some(manifest.is_some_and(|manifest| {
                    registry
                        .adapter_for(&manifest.id)
                        .is_some_and(|h| h.source() == Some(found.file.as_str()))
                        && (!on || registry.manifest_hash(&manifest.id) != found.hash.as_deref())
                })),
                changed: manifest.is_some_and(|manifest| {
                    switches.on.contains_key(&manifest.id)
                        && (!on || registry.manifest_hash(&manifest.id) != found.hash.as_deref())
                }),
                running: registry
                    .adapters()
                    .any(|harness| harness.source() == Some(found.file.as_str())),
                found: located.iter().find_map(|located| match located {
                    Located::Is(path) => Some(path.to_string_lossy().to_string()),
                    _ => None,
                }),
                other: located.iter().find_map(|located| match located {
                    Located::Other(path) => Some(path.to_string_lossy().to_string()),
                    _ => None,
                }),
                version: manifest.map(Manifest::version_command),
                sign_in: manifest.map(Manifest::sign_in_command),
                sign_in_browser: manifest.and_then(Manifest::sign_in_browser_command),
                status: manifest.and_then(Manifest::status_command),
                model: template(manifest, |terminal| &terminal.model),
                effort: template(manifest, |terminal| &terminal.effort),
                mode: template(manifest, |terminal| &terminal.mode),
                prompt: template(manifest, |terminal| &terminal.prompt),
                hooks_file: manifest
                    .and_then(|manifest| manifest.hooks.as_ref())
                    .map(|hooks| hooks.file.clone()),
                env: manifest.and_then(Manifest::env_line),
                interpreter: manifest.and_then(Manifest::interpreter),
                error,
                hash: found.hash,
                file: found.file,
                ..Listed::default()
            }
        })
        .collect();
    for harness in registry.adapters() {
        let Some(file) = harness.source() else {
            continue;
        };
        if !listed.iter().any(|row| row.file == file) {
            listed.push(Listed {
                file: file.to_string(),
                id: Some(harness.id().to_string()),
                product: Some(harness.describe().product.to_string()),
                running: true,
                pending: Some(true),
                removed: true,
                ..Default::default()
            });
        }
    }
    listed
}

/// The arguments a terminal template of `manifest` adds to a start, as the
/// settings show them, where it has the template.
pub(crate) fn template(
    manifest: Option<&Manifest>,
    pick: impl Fn(&Terminal) -> &Option<Vec<String>>,
) -> Option<String> {
    pick(&manifest?.terminal).as_deref().map(shown_args)
}

/// Why a manifest that reads adds no harness: a built-in harness has its
/// id, or another file gives the same id.
pub(crate) fn taken(
    registry: &crate::adapter::Registry,
    manifest: &Manifest,
    files: usize,
) -> Option<String> {
    if let Some(harness) = registry
        .adapter_for(&manifest.id)
        .filter(|harness| harness.source().is_none())
    {
        return Some(format!(
            "the id {} is {}'s, which is built in; give this harness an id of its own",
            code(&manifest.id),
            harness.describe().product
        ));
    }
    (files > 1).then(|| {
        format!(
            "another file gives the id {} too; only one harness can have it",
            code(&manifest.id)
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
